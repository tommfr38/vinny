//! MusicRichPresence: asks Last.fm or ListenBrainz what you are listening to and shows it as your
//! status, over Discord's own Rich Presence (`rpc.rs`). What is asked and shown is decided in
//! `vinny::plugins::music_rich_presence`.
//!
//! Research: `vault/Research/MusicRichPresence.md`. Nothing of Discord's is hooked for it.
//! One thread: while the plugin is on and a name is set it asks every 16 s, as Vencord does, and
//! less often after errors. Only that name and the key go out. Never logged: the name, the key,
//! the song, an address (D15).

use std::collections::HashMap;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use vinny::plugins::music_rich_presence::{self as music, Backend, Other, Settings, Track, NAME};

use crate::overlay::lock;
use crate::ui;

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_ANSWER: u64 = 2 << 20;
/// Vinny's thread starts before the settings are there.
const SETTINGS_SOON: Duration = Duration::from_secs(1);

struct State {
    on: bool,
    /// Counts the switches: an answer for an earlier one is nobody's.
    run: u64,
    shown: Option<Value>,
}
static STATE: Mutex<State> = Mutex::new(State { on: false, run: 0, shown: None });
static SWITCHED: Condvar = Condvar::new();

pub fn set(on: bool) {
    static THREAD: OnceLock<()> = OnceLock::new();
    let mut s = lock(&STATE);
    if s.on == on { return; }
    s.on = on;
    s.run += 1;
    if !on { show(&mut s, None); }
    drop(s);
    SWITCHED.notify_all();
    if on { THREAD.get_or_init(|| { let _ = std::thread::Builder::new().name("vinny-music".into()).spawn(run); }); }
}

/// Tells Discord only what changed.
fn show(s: &mut State, activity: Option<Value>) {
    if s.shown == activity { return; }
    s.shown = activity.clone();
    crate::rpc::set(crate::rpc::Whose::Music, activity);
}

// ------------------------------------------------------------------ your other activities

/// Each account's activities on all its devices, as Discord last said. Kinds and applications only.
static OTHERS: Mutex<Option<HashMap<u64, Vec<Other>>>> = Mutex::new(None);

/// An event came for account `me`. Followed with the plugin off too: Discord says it only when it changes.
pub fn seen(event: &str, json: &str, me: Option<u64>) {
    if !matches!(event, "READY" | "SESSIONS_REPLACE") { return; }
    let Ok(data) = serde_json::from_str::<Value>(json) else { return };
    // Whole ({"t","s","op","d"}) or just "d".
    let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { &data };
    let (me, sessions) = if event == "READY" { (d["user"]["id"].as_str().and_then(|id| id.parse().ok()).or(me), &d["sessions"]) } else { (me, d) };
    if let Some(me) = me && sessions.is_array() { lock(&OTHERS).get_or_insert_default().insert(me, music::others(sessions)); }
}

/// Those of the account on screen.
fn others() -> Vec<Other> {
    crate::gateway::screen_account().and_then(|me| lock(&OTHERS).as_ref()?.get(&me).cloned()).unwrap_or_default()
}

// ------------------------------------------------------------------ asking

/// Why there is no answer: a word for the log, and how long the service wants to be left alone.
struct Failed { why: String, wait: Option<u64> }
impl From<&str> for Failed { fn from(why: &str) -> Failed { Failed { why: why.into(), wait: None } } }

/// Status and body of one GET. No redirects: the name and key go to the chosen service only.
fn get(url: &str) -> Result<(u16, String, Option<u64>), Failed> {
    let https = !url.starts_with("http://");
    let agent = ureq::AgentBuilder::new().https_only(https).redirects(0).timeout(TIMEOUT).user_agent(&format!("Vinny/{}", crate::updater::VERSION)).build();
    let answer = match agent.get(url).call() {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        // Its own text has the address in it.
        Err(ureq::Error::Transport(t)) => return Err(Failed { why: format!("no answer ({:?})", t.kind()), wait: None }),
    };
    let (status, wait) = (answer.status(), answer.header("retry-after").and_then(|s| s.trim().parse().ok()));
    let mut body = Vec::new();
    if answer.into_reader().take(MAX_ANSWER + 1).read_to_end(&mut body).is_err() || body.len() as u64 > MAX_ANSWER { return Err("the answer couldn't be read".into()); }
    Ok((status, String::from_utf8_lossy(&body).into_owned(), wait))
}

fn good((status, body, wait): (u16, String, Option<u64>)) -> Result<String, Failed> {
    if (200..300).contains(&status) { Ok(body) } else { Err(Failed { why: format!("status {status}"), wait }) }
}

/// What plays now. `refused`: the Last.fm key that turned out not to work; it isn't tried again.
fn playing(s: &Settings, refused: &mut Option<String>) -> Result<Option<Track>, Failed> {
    if s.backend != Backend::LastFm { return Ok(music::from_listenbrainz(&s.site, &good(get(&music::listenbrainz_api(s))?)?)?); }
    if !s.key.is_empty() && refused.as_ref() != Some(&s.key) {
        let answer = get(&music::lastfm_api(s))?;
        if !music::key_refused(answer.0, &answer.1) { return Ok(music::from_lastfm_api(&s.site, &good(answer)?)?); }
        crate::log("MusicRichPresence: Last.fm refused the API key; its public page is read instead");
        *refused = Some(s.key.clone());
    }
    let page = music::lastfm_page(s).ok_or("that can't be a Last.fm name")?;
    Ok(music::from_lastfm_page(&s.site, &good(get(&page)?)?)?)
}

/// What the thread knows between two looks.
#[derive(Default)]
struct Asker { refused: Option<String>, failed: u32, again: Option<Instant>, with: Settings }

impl Asker {
    /// One look: the status to show, if any.
    fn look(&mut self, s: &Settings, others: &[Other], now: Instant) -> Option<Value> {
        if !s.ready() || music::hidden(s, others) { return None; }
        // Changed settings may be the cure: then there is no reason to wait.
        if self.with != *s { (self.failed, self.again) = (0, None); }
        self.with = s.clone();
        if self.again.is_some_and(|at| now < at) { return None; }
        match playing(s, &mut self.refused) {
            Ok(track) => {
                (self.failed, self.again) = (0, None);
                track.map(|t| music::activity(s, &t))
            }
            Err(e) => {
                self.failed = self.failed.saturating_add(1);
                self.again = Some(now + Duration::from_secs(music::wait_after(self.failed, e.wait)));
                if self.failed == 1 { crate::log(&format!("MusicRichPresence: {}; asked again, less and less often", e.why)); }
                None
            }
        }
    }
}

fn run() {
    let (mut asker, mut last) = (Asker::default(), 0);
    loop {
        let run = {
            let s = SWITCHED.wait_while(lock(&STATE), |s| !s.on).unwrap_or_else(|e| e.into_inner());
            s.run
        };
        if run != last { (asker, last) = (Asker::default(), run); }
        let began = Instant::now();
        let settings = Settings::read(|key| crate::native::text_setting(NAME, key), |key| crate::native::named_setting(NAME, key).unwrap_or(false));
        let every = if settings.is_some() { Duration::from_secs(music::EVERY) } else { SETTINGS_SOON };
        let activity = settings.and_then(|s| catch_unwind(AssertUnwindSafe(|| asker.look(&s, &others(), began))).unwrap_or_else(|_| { crate::log("MusicRichPresence: a look failed"); None }));
        let mut s = lock(&STATE);
        if s.run != run { continue; }
        show(&mut s, activity);
        // From one question to the next, however long the answer took.
        drop(SWITCHED.wait_timeout_while(s, every.saturating_sub(began.elapsed()).max(SETTINGS_SOON), |s| s.run == run));
    }
}

// ------------------------------------------------------------------ the settings

/// What Vencord says under the plugin's settings for the chosen service, if anything.
///
/// # Safety
/// From a draw, on Discord's UI thread.
pub(crate) unsafe fn about() -> Option<ui::Div> { unsafe {
    use crate::question::line;
    let text = |key: &str| crate::native::text_setting(NAME, key);
    let (title, lines): (_, &[&str]) = match text("scrobblerBackend").as_str() {
        "lastfm" => ("About Last.fm API keys", &[
            "To get an API key, you need a Last.fm Pro subscription ($5/month). If you have Pro, make an API key and enter it into the settings.",
            "For people without Pro, Vinny tries to read the data from your public Last.fm page. This may be less reliable than using your own API key.",
        ]),
        "listenbrainz-compatible" if ["instanceBaseURL", "instanceAPIBaseUrl"].iter().any(|key| !music::allowed(text(key).trim())) => ("Invalid ListenBrainz compatible instance", &[
            "Provide both the API Base URL and the Instance Base URL for your custom ListenBrainz instance or switch back to ListenBrainz/Last.FM. Both start with https:// (http:// only for this computer).",
        ]),
        _ => return None,
    };
    let mut block = ui::column(8.0);
    ui::style(&mut block).width_fraction(1.0);
    line(&mut block, title, |s| { s.medium().text_size(16.0); });
    for text in lines { line(&mut block, text, |s| { s.text_size(14.0); }); }
    Some(block)
} }

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    /// A stand-in: `answer` gives each path its status, headers and body. Its address, and the paths asked.
    fn server(answer: impl Fn(&str) -> (u16, &'static str, String) + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        std::thread::spawn(move || for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            let path = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or_default().to_string();
            while lines.next().is_some_and(|l| !l.is_empty()) {}
            let (status, headers, body) = answer(&path);
            lock(&log).push(path);
            let _ = write!(stream, "HTTP/1.1 {status} x\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
        (at, asked)
    }
    fn settings(backend: Backend, at: &str) -> Settings {
        Settings { backend, site: at.into(), api: at.into(), user: "someone".into(), status_name: "some music".into(), hide_with_spotify: true, ..Settings::default() }
    }
    const SONG: &str = r##"{"recenttracks":{"track":[{"name":"Song","artist":{"#text":"Band"},"album":{"#text":""},"@attr":{"nowplaying":"true"}}]}}"##;

    #[test]
    fn a_song_becomes_a_status_and_a_hidden_one_isnt_asked_for() {
        let (at, asked) = server(|_| (200, "", r#"{"payload":{"listens":[{"playing_now":true,"track_metadata":{"track_name":"Song","artist_name":"Band"}}]}}"#.into()));
        let (mut a, s, now) = (Asker::default(), settings(Backend::Compatible, &at), Instant::now());
        assert!(a.look(&s, &[(None, 2)], now).is_none());
        assert!(a.look(&Settings { user: String::new(), ..s.clone() }, &[], now).is_none());
        assert!(lock(&asked).is_empty(), "nothing was asked");
        let shown = a.look(&s, &[(Some(music::APP), 2)], now).unwrap();
        assert_eq!((&shown["details"], &shown["state"], &shown["assets"]["large_image"]), (&"Song".into(), &"Band".into(), &"listenbrainz-large".into()));
        assert_eq!(*lock(&asked), ["/1/user/someone/playing-now"]);
    }

    #[test]
    fn errors_make_it_wait_and_new_settings_dont() {
        let (at, asked) = server(|_| (503, "Retry-After: 100\r\n", "busy".into()));
        let (mut a, s, now) = (Asker::default(), settings(Backend::Compatible, &at), Instant::now());
        let after = |secs| now + Duration::from_secs(secs);
        for (secs, count) in [(0, 1), (16, 1), (99, 1), (100, 2), (199, 2)] {
            assert!(a.look(&s, &[], after(secs)).is_none());
            assert_eq!(lock(&asked).len(), count, "after {secs} s");
        }
        assert!(a.look(&Settings { user: "other".into(), ..s }, &[], after(199)).is_none());
        assert_eq!(lock(&asked).len(), 3);
    }

    #[test]
    fn a_refused_key_isnt_tried_again() {
        let (at, asked) = server(|path| if path.starts_with("/2.0/") { (403, "", r#"{"error":10}"#.into()) } else { (200, "", "<table class=chartlist></table>".into()) });
        let (mut a, now) = (Asker::default(), Instant::now());
        let s = Settings { key: "k".into(), ..settings(Backend::LastFm, &at) };
        for _ in 0..2 { assert!(a.look(&s, &[], now).is_none()); }
        assert_eq!(a.failed, 0, "nothing plays, which is no error");
        let asked = lock(&asked).clone();
        assert!(asked.len() == 3 && asked[0].starts_with("/2.0/?method=user.getrecenttracks&api_key=k&user=someone&"));
        assert_eq!(asked[1..], ["/user/someone/partial/recenttracks"; 2]);
    }

    #[test]
    fn a_good_key_is_used_and_redirects_are_not_followed() {
        let (elsewhere, other) = server(|_| (200, "", SONG.into()));
        let (at, _) = server(|_| (200, "", SONG.into()));
        let s = Settings { key: "k".into(), ..settings(Backend::LastFm, &at) };
        assert_eq!(Asker::default().look(&s, &[], Instant::now()).unwrap()["details"], "Song");
        let header: &'static str = format!("Location: {elsewhere}/\r\n").leak();
        let (at, _) = server(move |_| (302, header, String::new()));
        let mut a = Asker::default();
        assert!(a.look(&Settings { site: at.clone(), api: at, ..s }, &[], Instant::now()).is_none());
        assert_eq!((a.failed, lock(&other).len()), (1, 0));
    }

    #[test]
    fn activities_of_an_account_are_followed() {
        let of = |me: u64| lock(&OTHERS).as_ref().and_then(|o| o.get(&me).cloned());
        let me = 7_700_000_000_000_001;
        seen("SESSIONS_REPLACE", r#"{"op":0,"t":"SESSIONS_REPLACE","s":1,"d":[{"activities":[{"type":2,"application_id":"5"}]}]}"#, Some(me));
        assert_eq!(of(me), Some(vec![(Some(5), 2)]));
        seen("READY", &format!(r#"{{"user":{{"id":"{me}"}},"sessions":[{{"activities":[{{"type":0}}]}}]}}"#), None);
        assert_eq!(of(me), Some(vec![(None, 0)]));
        seen("SESSIONS_REPLACE", "[]", Some(me));
        seen("PRESENCE_UPDATE", "[]", Some(me));
        assert_eq!(of(me), Some(vec![]));
    }
}
