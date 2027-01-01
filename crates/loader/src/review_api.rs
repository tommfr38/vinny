//! ReviewDB's I/O: the requests, your token in the Keychain, the card's cache and the news of
//! new reviews. What is asked and what answers mean is `vinny::plugins::review_db`.
//!
//! Requests run on at most [`WORKERS`] threads; answers come back on Discord's main thread, and
//! are dropped once the plugin is off ([`follow`]).
//!
//! The token goes in the `Authorization` header to ReviewDB's own address and nowhere else.
//! D15: ids, names, text, tokens and addresses are never logged: the kind of call and the status
//! only. `ureq`'s error text names the address, so it is never logged or shown.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use vinny::plugins::review_db::{self as r, Account, Answer, Call, Notice, Shown, Summary};

const WORKERS: usize = 4;
const TIMEOUT: Duration = Duration::from_secs(20);
/// No answer of ReviewDB's comes near this.
const MAX_ANSWER: u64 = 2 << 20;
/// A card's summary is shown this long before it is asked again.
const FRESH: Duration = Duration::from_secs(5 * 60);
/// A failed one is left alone this long.
const RETRY: Duration = Duration::from_secs(30);
const CARDS: usize = 200;
/// Your record is asked for again this long after it couldn't be had.
const ME_RETRY: Duration = Duration::from_secs(60);
/// Vencord asks for your record this long after it starts.
const START: Duration = Duration::from_secs(4);
/// Tries for the account on screen to be known.
const START_TRIES: u32 = 15;

/// A card's summary. `busy`: being asked.
struct Card { shown: Summary, at: Instant, busy: bool }

#[derive(Default)]
struct State {
    shown: Option<Shown>,
    /// The plugin runs: not touched by the restart a changed setting makes.
    on: bool,
    /// The last "Show Warning".
    warning: Option<bool>,
    /// Accounts whose token the Keychain didn't give in this run: they count as logged out.
    refused: HashSet<u64>,
    /// Goes up when the plugin goes on or off: what was asked before is dropped.
    epoch: u64,
    me: BTreeMap<u64, Account>,
    /// Accounts whose record was asked for, so drawing asks once.
    asked: HashSet<u64>,
    cards: HashMap<u64, Card>,
    /// Goes up when the cards are thrown away: answers asked before are old.
    cards_gen: u64,
    /// The file beside the settings: who is logged in, and their last review seen.
    file: Option<Map<String, Value>>,
    listeners: Vec<fn()>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The plugin is off, or was since `epoch`.
fn stale(epoch: u64) -> bool { let s = state(); !s.on || s.epoch != epoch }

fn drop_cards(s: &mut State) { s.cards.clear(); s.cards_gen += 1; }

// ------------------------------------------------------------------ on and off

/// The plugin's settings, or `None` while it doesn't run. A changed setting restarts the plugin:
/// what is being asked goes on, until [`running`] says that it is off.
pub fn follow(shown: Option<Shown>) {
    let mut s = state();
    s.shown = shown;
    let Some(now) = shown else { return };
    if s.warning.replace(now.warning).is_some_and(|was| was != now.warning) { drop_cards(&mut s); }
    if s.on { return; }
    s.on = true;
    s.epoch += 1;
    let epoch = s.epoch;
    drop(s);
    start(epoch, 0);
}

/// Whether the plugin runs, once every change is made. Off: everything asked before is dropped.
pub fn running(on: bool) {
    let mut s = state();
    if on || !s.on { return; }
    s.on = false;
    s.shown = None;
    s.epoch += 1;
    s.me.clear();
    s.asked.clear();
    s.refused.clear();
    drop_cards(&mut s);
}

/// Your record, a moment after the plugin starts: news of reviews and of ReviewDB's notices.
fn start(epoch: u64, tries: u32) {
    crate::send_wait::on_main_after(START, Box::new(move || {
        if stale(epoch) { return; }
        match crate::gateway::screen_account() {
            Some(account) => ask_me(account),
            None if tries < START_TRIES => start(epoch, tries + 1),
            None => {}
        }
    }));
}

pub fn shown() -> Option<Shown> { state().shown }

/// Called after a summary or `me` changed.
pub fn on_change(f: fn()) {
    let mut s = state();
    if !s.listeners.iter().any(|&l| l as usize == f as usize) { s.listeners.push(f); }
}

fn changed() {
    let listeners = state().listeners.clone();
    for f in listeners { f(); }
}

// ------------------------------------------------------------------ your record

/// ReviewDB's record of you, once fetched.
pub fn me(account: u64) -> Option<Account> {
    let me = state().me.get(&account).cloned();
    if me.is_none() { ask_me(account); }
    me
}

fn ask_me(account: u64) {
    if !logged_in(account) { return; }
    {
        let mut s = state();
        if s.shown.is_none() || !s.asked.insert(account) { return; }
    }
    let epoch = state().epoch;
    call(account, Call::Me, move |got| if got.is_err() {
        // Asked again later, not at once: drawing asks for it.
        crate::send_wait::on_main_after(ME_RETRY, Box::new(move || if !stale(epoch) { state().asked.remove(&account); }));
    });
}

/// ReviewDB's notice to you, once: it is marked read.
pub fn take_notice(account: u64) -> Option<Notice> {
    let notice = state().me.get_mut(&account)?.notice.take()?;
    call(account, Call::ReadNotice { id: notice.id }, |_| {});
    Some(notice)
}

/// What an answer changes here, before whoever asked sees it.
fn learn(account: u64, asked: &Call, got: &Result<Answer, String>) {
    let Ok(answer) = got else { return };
    let mut s = state();
    match (asked, answer) {
        (_, Answer::Me(me)) => {
            let saved = file(&mut s).get(&account.to_string()).and_then(Value::as_i64);
            let (tell, save) = r::news(saved, me.last_review, s.shown.is_some_and(|s| s.notify));
            if let Some(last) = save { remember(&mut s, account, Some(Value::from(last))); }
            s.me.insert(account, me.clone());
            drop(s);
            if tell { toast(r::NEW_REVIEWS); }
        }
        (&Call::Block { user, on }, _) => {
            let Some(me) = s.me.get_mut(&account) else { return };
            me.blocked.retain(|&b| b != user);
            if on { me.blocked.push(user); }
            drop(s);
        }
        (Call::Write { .. } | Call::Delete { .. }, _) => { drop_cards(&mut s); drop(s); }
        _ => return,
    }
    changed();
}

fn toast(text: &str) {
    #[cfg(test)]
    tests::TOASTS.lock().unwrap().push(text.to_string());
    #[cfg(not(test))]
    crate::notifications::plugin("Vinny".into(), Some(text.into()), Some(Duration::from_secs(3)));
}

// ------------------------------------------------------------------ the card

/// The reviews a card shows, asked for once; never waits.
pub fn summary(user: u64) -> Summary {
    let (shown, epoch, asked_at, warning) = {
        let mut s = state();
        let Some(settings) = s.shown else { return Summary::Loading };
        let shown = if let Some(card) = s.cards.get_mut(&user) {
            let age = if card.shown == Summary::Failed { RETRY } else { FRESH };
            if card.busy || card.at.elapsed() < age { return card.shown.clone(); }
            card.busy = true;
            card.shown.clone()
        } else {
            if s.cards.len() >= CARDS {
                if let Some(oldest) = s.cards.iter().min_by_key(|(_, c)| c.at).map(|(&id, _)| id) { s.cards.remove(&oldest); }
            }
            s.cards.insert(user, Card { shown: Summary::Loading, at: Instant::now(), busy: true });
            Summary::Loading
        };
        (shown, s.epoch, s.cards_gen, settings.warning)
    };
    work(move || {
        if stale(epoch) { return; }
        let page = send("card", r::card_request(user, warning), None)
            .filter(|(status, _)| (200..300).contains(status))
            .and_then(|(_, body)| r::parse_page(&serde_json::from_str(&body).ok()?));
        main_thread(move || {
            {
                let mut s = state();
                if s.epoch != epoch || s.cards_gen != asked_at { return; }
                let Some(card) = s.cards.get_mut(&user) else { return };
                card.busy = false;
                card.at = Instant::now();
                match page {
                    Some(page) => card.shown = Summary::Ready(page),
                    // What was there stays, and is tried again after the pause.
                    None if matches!(card.shown, Summary::Ready(_)) => card.at = card.at.checked_sub(FRESH - RETRY).unwrap_or(card.at),
                    None => card.shown = Summary::Failed,
                }
            }
            changed();
        });
    });
    shown
}

// ------------------------------------------------------------------ calls

/// Asks ReviewDB as `account`. Nothing is asked or answered while the plugin is off.
pub fn call(account: u64, call: Call, then: impl FnOnce(Result<Answer, String>) + Send + 'static) {
    let (epoch, warning) = {
        let s = state();
        let Some(shown) = s.shown else { return };
        (s.epoch, shown.warning)
    };
    work(move || {
        if stale(epoch) { return; }
        let got = ask(account, &call, warning, epoch);
        main_thread(move || {
            if stale(epoch) { return; }
            learn(account, &call, &got);
            then(got);
        });
    });
}

fn kind(call: &Call) -> &'static str {
    match call {
        Call::Reviews { .. } => "reviews", Call::Write { .. } => "write", Call::Delete { .. } => "delete", Call::Report { .. } => "report",
        Call::Vote { .. } => "vote", Call::Block { .. } => "block", Call::Blocked => "blocked", Call::Me => "me", Call::ReadNotice { .. } => "notice",
    }
}

fn ask(account: u64, call: &Call, warning: bool, epoch: u64) -> Result<Answer, String> {
    let token = token(account);
    if token.is_none() {
        if let Some(words) = r::logged_out(call) { return Err(words.into()); }
    }
    // The Keychain may have asked for a password: the plugin can be off by now.
    if stale(epoch) { return Err(r::NETWORK_ERROR.into()); }
    // Reading reviews needs no token, so none is sent (Vencord).
    let auth = token.as_deref().filter(|_| !matches!(call, Call::Reviews { .. }));
    let (status, body) = send(kind(call), r::request(call, warning), auth).ok_or(r::NETWORK_ERROR)?;
    let mut got = r::parse(call, status, &body)?;
    match (call, &mut got) {
        (Call::Reviews { of, .. }, Answer::Page(page)) if (200..300).contains(&status) && !page.reviews.is_empty() && !stale(epoch) => {
            let votes = token.as_deref().and_then(|t| send("votes", r::votes_request(*of), Some(t)));
            if let Some((200..=299, body)) = votes {
                r::merge_votes(&mut page.reviews, &r::parse_votes(&serde_json::from_str(&body).unwrap_or_default()));
            }
        }
        // A token of another account must not speak for this one.
        (_, Answer::Me(me)) if me.discord != account => {
            crate::log("reviewdb: a saved token is another account's; not used any more");
            tokens().insert(account, None);
            remember(&mut state(), account, None);
            return Err(r::NOT_LOGGED_IN.into());
        }
        _ => {}
    }
    Ok(got)
}

// ------------------------------------------------------------------ signing in

const OTHER_ACCOUNT: &str = "You authorized ReviewDB with another Discord account.";

/// The path to GET for ReviewDB's redirect, or `None` if this isn't it.
fn auth_path(location: &str) -> Option<String> {
    let query = location.strip_prefix(r::AUTH_URL)?.strip_prefix('?')?.split('#').next()?;
    let has_code = query.split('&').any(|p| p.strip_prefix("code=").is_some_and(|c| !c.is_empty()));
    // ReviewDB only accepts client mods it knows by name, so Vinny gives Vencord's, whose port this is.
    (has_code && query.bytes().all(|b| b.is_ascii_graphic())).then(|| format!("/auth?{query}&clientMod=vencord"))
}

/// Trades the sign-in's redirect for a token and keeps it.
pub fn finish_login(account: u64, location: String, then: impl FnOnce(Result<(), String>) + Send + 'static) {
    let epoch = { let s = state(); if s.shown.is_none() { return; } s.epoch };
    work(move || {
        if stale(epoch) { return; }
        let got = sign_in(account, &location, epoch);
        main_thread(move || {
            if stale(epoch) { return; }
            let ok = got.is_ok();
            if ok {
                { let mut s = state(); s.me.remove(&account); s.asked.remove(&account); }
                ask_me(account);
                changed();
            }
            then(got);
        });
    });
}

fn sign_in(account: u64, location: &str, epoch: u64) -> Result<(), String> {
    let path = auth_path(location).ok_or(r::AUTH_ERROR)?;
    let (status, body) = send("authorize", ("GET", path, None), None).ok_or(r::NETWORK_ERROR)?;
    let body: Value = serde_json::from_str(&body).unwrap_or_default();
    if !(200..300).contains(&status) { return Err(r::message(&body).unwrap_or_else(|| r::AUTH_ERROR.into())); }
    // It goes in a header, so visible ASCII only.
    let token = body["token"].as_str().filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic())).ok_or(r::AUTH_ERROR)?;
    // Whose it is, before it is kept: the reviews of one account must not go out as another's.
    let (status, body) = send("me", r::request(&Call::Me, true), Some(token)).ok_or(r::NETWORK_ERROR)?;
    let Answer::Me(me) = r::parse(&Call::Me, status, &body)? else { return Err(r::AUTH_ERROR.into()) };
    if me.discord != account { return Err(OTHER_ACCOUNT.into()); }
    if stale(epoch) { return Err(r::AUTH_ERROR.into()); }
    let mut tokens = tokens();
    save_token(account, token).map_err(|code| {
        crate::log(&format!("reviewdb: couldn't save to the Keychain ({code})"));
        "Couldn't save your ReviewDB sign-in to the Keychain."
    })?;
    tokens.insert(account, Some(token.to_string()));
    let mut s = state();
    s.refused.remove(&account);
    let last = file(&mut s).get(&account.to_string()).cloned().unwrap_or_default();
    remember(&mut s, account, Some(last));
    Ok(())
}

// ------------------------------------------------------------------ the token

/// Read once a run per account. The lock is held while reading, so it is read once.
fn tokens() -> MutexGuard<'static, HashMap<u64, Option<String>>> {
    static TOKENS: OnceLock<Mutex<HashMap<u64, Option<String>>>> = OnceLock::new();
    TOKENS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Never on the main thread: the Keychain may ask for a password.
fn token(account: u64) -> Option<String> {
    let mut tokens = tokens();
    // Only now: one that waited may find that the Keychain was just asked and refused.
    if !logged_in(account) { return None; }
    if let Some(known) = tokens.get(&account) { return known.clone(); }
    let token = match load_token(account) {
        Ok(token) => token,
        // Not kept: the Keychain is asked again after the plugin was off and on.
        Err(code) => { crate::log(&format!("reviewdb: couldn't read the Keychain ({code})")); state().refused.insert(account); return None }
    };
    // Deleted in Keychain Access: logged out.
    if token.is_none() { remember(&mut state(), account, None); }
    tokens.insert(account, token.clone());
    token
}

/// The Keychain item the tokens are in.
#[cfg(all(target_os = "macos", not(test)))]
const SERVICE: &str = "com.tommfr38.vinny.reviewdb";
/// What a stand-in is given instead: the real token never goes to it, and the Keychain isn't asked.
#[cfg(all(target_os = "macos", not(test)))]
const STAND_IN: &str = "stand-in-token";

#[cfg(all(target_os = "macos", not(test)))]
fn load_token(account: u64) -> Result<Option<String>, i32> {
    const NOT_FOUND: i32 = -25300; // errSecItemNotFound
    if research().is_some() { return Ok(Some(STAND_IN.into())); }
    match security_framework::passwords::get_generic_password(SERVICE, &account.to_string()) {
        Ok(data) => Ok(String::from_utf8(data).ok()),
        Err(e) if e.code() == NOT_FOUND => Ok(None),
        Err(e) => Err(e.code()),
    }
}
#[cfg(all(target_os = "macos", not(test)))]
fn save_token(account: u64, token: &str) -> Result<(), i32> {
    if research().is_some() { return Ok(()); }
    security_framework::passwords::set_generic_password(SERVICE, &account.to_string(), token.as_bytes()).map_err(|e| e.code())
}
#[cfg(all(not(target_os = "macos"), not(test)))]
fn load_token(_: u64) -> Result<Option<String>, i32> { Err(0) }
#[cfg(all(not(target_os = "macos"), not(test)))]
fn save_token(_: u64, _: &str) -> Result<(), i32> { Err(0) }
#[cfg(test)]
fn load_token(account: u64) -> Result<Option<String>, i32> {
    if tests::LOCKED.load(std::sync::atomic::Ordering::Relaxed) { return Err(-25308); }
    Ok(tests::KEYCHAIN.lock().unwrap().get(&account).cloned())
}
#[cfg(test)]
fn save_token(account: u64, token: &str) -> Result<(), i32> { tests::KEYCHAIN.lock().unwrap().insert(account, token.into()); Ok(()) }

// ------------------------------------------------------------------ the file beside the settings

fn file_path() -> Option<PathBuf> {
    #[cfg(test)]
    { Some(std::env::temp_dir().join(format!("vinny-reviewdb-test-{}", std::process::id())).join("reviewdb.json")) }
    #[cfg(not(test))]
    { crate::data_dir().map(|d| d.join(if research().is_some() { "reviewdb-research.json" } else { "reviewdb.json" })) }
}

fn file(s: &mut State) -> &mut Map<String, Value> {
    s.file.get_or_insert_with(|| file_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
}

/// `None`: logged out.
fn remember(s: &mut State, account: u64, last: Option<Value>) {
    let map = file(s);
    match last { Some(v) => map.insert(account.to_string(), v), None => map.remove(&account.to_string()) };
    let text = Value::Object(map.clone()).to_string();
    let Some(path) = file_path() else { return };
    let new = path.with_extension("new");
    if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
    if std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, &path)).is_err() { crate::log("reviewdb: couldn't write its file"); }
}

/// Whether there is a token for `account`; never touches the Keychain.
pub fn logged_in(account: u64) -> bool {
    let mut s = state();
    !s.refused.contains(&account) && file(&mut s).contains_key(&account.to_string())
}

// ------------------------------------------------------------------ threads

fn main_thread(work: impl FnOnce() + Send + 'static) {
    #[cfg(test)]
    work();
    #[cfg(not(test))]
    crate::send_wait::on_main(Box::new(work));
}

type Job = Box<dyn FnOnce() + Send>;
/// What waits, and how many threads are at it.
static QUEUE: Mutex<(VecDeque<Job>, usize)> = Mutex::new((VecDeque::new(), 0));

fn queue() -> MutexGuard<'static, (VecDeque<Job>, usize)> { QUEUE.lock().unwrap_or_else(|e| e.into_inner()) }

/// Runs `job` on one of at most [`WORKERS`] threads, which end when nothing waits.
fn work(job: impl FnOnce() + Send + 'static) {
    let mut q = queue();
    q.0.push_back(Box::new(job));
    if q.1 >= WORKERS { return; }
    let spawned = std::thread::Builder::new().name("vinny-reviewdb".into()).spawn(|| loop {
        let job = {
            let mut q = queue();
            let job = q.0.pop_front();
            if job.is_none() { q.1 -= 1; }
            job
        };
        let Some(job) = job else { break };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
    });
    if spawned.is_ok() { q.1 += 1; }
}

// ------------------------------------------------------------------ HTTP

/// `http://127.0.0.1:<port>` and nothing else.
fn local(origin: &str) -> Option<&str> {
    origin.strip_prefix("http://127.0.0.1:")?.parse::<u16>().ok().filter(|&p| p != 0).map(|_| origin)
}

/// Research only: `VINNY_RESEARCH_REVIEWDB=http://127.0.0.1:<port>` asks a stand-in on this Mac
/// instead of ReviewDB. Unset in a plain launch: nothing changes.
#[cfg(not(test))]
fn research() -> Option<&'static str> {
    static ORIGIN: OnceLock<Option<String>> = OnceLock::new();
    ORIGIN.get_or_init(|| {
        let set = std::env::var("VINNY_RESEARCH_REVIEWDB").ok()?;
        let origin = local(&set).map(String::from);
        crate::log(if origin.is_some() { "research: VINNY_RESEARCH_REVIEWDB: a stand-in on this Mac is asked instead of ReviewDB" }
            else { "research: VINNY_RESEARCH_REVIEWDB isn't http://127.0.0.1:<port>: ignored" });
        origin
    }).as_deref()
}

fn base() -> String {
    // Tests never reach ReviewDB: their server, or a closed port.
    #[cfg(test)]
    { format!("{}/api/reviewdb", tests::SERVER.lock().unwrap().as_deref().unwrap_or("http://127.0.0.1:9")) }
    #[cfg(not(test))]
    { research().map_or_else(|| r::BASE.into(), |o| format!("{o}/api/reviewdb")) }
}

/// No redirects, so the token can't be taken elsewhere.
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        #[cfg(test)]
        let https = false;
        #[cfg(not(test))]
        let https = research().is_none();
        ureq::AgentBuilder::new().redirects(0).https_only(https).timeout(TIMEOUT).user_agent(&format!("Vinny/{}", crate::updater::VERSION)).build()
    })
}

/// The status and body of an answer, whatever the status. `None`: no answer, or one too large.
fn send(what: &str, (method, path, body): (&str, String, Option<String>), token: Option<&str>) -> Option<(u16, String)> {
    let mut req = agent().request(method, &format!("{}{path}", base())).set("Accept", "application/json");
    if let Some(token) = token { req = req.set("Authorization", token); }
    let got = match body {
        Some(body) => req.set("Content-Type", "application/json").send_string(&body),
        // Sends `Content-Length: 0`, which servers want of these.
        None if matches!(method, "POST" | "PUT" | "PATCH") => req.send_bytes(&[]),
        None => req.call(),
    };
    let resp = match got {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(ureq::Error::Transport(t)) => {
            crate::log(&format!("reviewdb: {what}: no answer ({:?})", t.kind()));
            return None;
        }
    };
    let status = resp.status();
    if !(200..300).contains(&status) { crate::log(&format!("reviewdb: {what}: status {status}")); }
    let mut bytes = Vec::new();
    if resp.into_reader().take(MAX_ANSWER + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX_ANSWER {
        crate::log(&format!("reviewdb: {what}: the answer couldn't be read, or is too large (status {status})"));
        return None;
    }
    Some((status, String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::sync::Arc;

    pub(super) static SERVER: Mutex<Option<String>> = Mutex::new(None);
    pub(super) static KEYCHAIN: Mutex<BTreeMap<u64, String>> = Mutex::new(BTreeMap::new());
    /// The Keychain refuses to be read.
    pub(super) static LOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    pub(super) static TOASTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    /// The state is the process's: one test at a time.
    static ONE: Mutex<()> = Mutex::new(());

    const ME: u64 = 7;
    const SHOWN: Shown = Shown { notify: true, warning: true, hide_timestamps: false, hide_blocked: true };

    /// One request: its first line, `Authorization`, and body.
    #[derive(Clone)]
    struct Seen { line: String, auth: Option<String>, body: String }

    /// A stand-in: `answer` gives each request line its status and body.
    fn server(answer: impl Fn(&str) -> (u16, String) + Send + Sync + 'static) -> Arc<Mutex<Vec<Seen>>> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        *SERVER.lock().unwrap() = Some(format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim_end().trim_end_matches(" HTTP/1.1").to_string();
                let (mut auth, mut length) = (None, 0);
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let Some((name, value)) = header.trim_end().split_once(": ") else { break };
                    if name.eq_ignore_ascii_case("authorization") { auth = Some(value.to_string()); }
                    if name.eq_ignore_ascii_case("content-length") { length = value.parse().unwrap(); }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let (status, text) = answer(&line);
                log.lock().unwrap().push(Seen { line, auth, body: String::from_utf8(body).unwrap() });
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nLocation: http://127.0.0.1:9/elsewhere\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            }
        });
        seen
    }

    fn lines(seen: &Mutex<Vec<Seen>>) -> Vec<String> { seen.lock().unwrap().iter().map(|s| s.line.clone()).collect() }

    fn until(done: impl Fn() -> bool) {
        let by = Instant::now() + Duration::from_secs(10);
        while !done() { assert!(Instant::now() < by, "timed out"); std::thread::sleep(Duration::from_millis(5)); }
    }

    /// Everything forgotten and the plugin on; `token`: logged in already.
    fn fresh(token: bool) -> MutexGuard<'static, ()> {
        let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        until(|| queue().1 == 0);
        running(false);
        let _ = std::fs::remove_file(file_path().unwrap());
        state().file = None;
        tokens().clear();
        KEYCHAIN.lock().unwrap().clear();
        TOASTS.lock().unwrap().clear();
        *SERVER.lock().unwrap() = None;
        if token {
            save_token(ME, "tok").unwrap();
            remember(&mut state(), ME, Some(Value::Null));
        }
        follow(Some(SHOWN));
        one
    }

    fn wait_call(account: u64, c: Call) -> Result<Answer, String> {
        let (tx, rx) = mpsc::channel();
        call(account, c, move |got| { let _ = tx.send(got); });
        rx.recv_timeout(Duration::from_secs(10)).expect("no answer")
    }

    fn record(discord: u64, last: i64) -> String {
        format!(r#"{{"discordID":"{discord}","type":0,"lastReviewID":{last},"blockedUsers":["3"],"notification":{{"id":4,"title":"t","content":"c","type":0}}}}"#)
    }

    #[test]
    fn signing_in_keeps_the_token_and_asks_for_your_record() {
        let _one = fresh(false);
        let seen = server(|line| if line.contains("/auth?") { (200, r#"{"token":"tok"}"#.into()) } else { (200, record(ME, 5)) });
        let login = |location: &str| {
            let (tx, rx) = mpsc::channel();
            finish_login(ME, location.into(), move |got| { let _ = tx.send(got); });
            rx.recv_timeout(Duration::from_secs(10)).unwrap()
        };
        for bad in ["https://evil.example/api/reviewdb/auth?code=a", "https://manti.vendicated.dev/api/reviewdb/authx?code=a",
            "https://manti.vendicated.dev/api/reviewdb/auth?code=", "https://manti.vendicated.dev/api/reviewdb/auth?state=1",
            "http://manti.vendicated.dev/api/reviewdb/auth?code=a", "https://manti.vendicated.dev/api/reviewdb/auth?code=a b"] {
            assert_eq!(login(bad), Err(r::AUTH_ERROR.into()), "{bad}");
        }
        assert!(lines(&seen).is_empty() && !logged_in(ME), "none of those is asked");
        assert_eq!(login("https://manti.vendicated.dev/api/reviewdb/auth?code=abc"), Ok(()));
        assert!(logged_in(ME) && KEYCHAIN.lock().unwrap()[&ME] == "tok");
        until(|| me(ME).is_some());
        let got = seen.lock().unwrap().clone();
        assert_eq!(got[0].line, "GET /api/reviewdb/auth?code=abc&clientMod=vencord");
        assert_eq!((got[1].line.as_str(), got[1].auth.as_deref()), ("POST /api/reviewdb/users", Some("tok")));
        assert_eq!((got.len(), got[0].auth.clone()), (3, None));
        assert!(!std::fs::read_to_string(file_path().unwrap()).unwrap().contains("tok"));
        assert!(TOASTS.lock().unwrap().is_empty(), "the first sight tells nothing");
    }

    #[test]
    fn news_notice_and_blocks() {
        let _one = fresh(true);
        remember(&mut state(), ME, Some(Value::from(2)));
        let seen = server(|line| if line.ends_with("/users") { (200, record(ME, 5)) } else { (200, "{}".into()) });
        assert!(matches!(wait_call(ME, Call::Me), Ok(Answer::Me(_))));
        assert_eq!(*TOASTS.lock().unwrap(), [r::NEW_REVIEWS]);
        assert_eq!(file(&mut state())["7"], 5);
        assert_eq!(take_notice(ME).map(|n| n.id), Some(4));
        assert!(take_notice(ME).is_none() && take_notice(8).is_none());
        until(|| lines(&seen).iter().any(|l| l == "PATCH /api/reviewdb/notifications?id=4"));
        assert!(wait_call(ME, Call::Block { user: 9, on: true }).is_ok());
        assert_eq!(me(ME).unwrap().blocked, [3, 9]);
        assert!(wait_call(ME, Call::Block { user: 3, on: false }).is_ok());
        assert_eq!(me(ME).unwrap().blocked, [9]);
        assert_eq!(seen.lock().unwrap().last().unwrap().body, r#"{"action":"unblock","discordId":"3"}"#);
    }

    #[test]
    fn another_accounts_record_is_refused() {
        let _one = fresh(true);
        server(|_| (200, record(8, 5)));
        assert!(wait_call(ME, Call::Me).is_err());
        assert!(state().me.is_empty());
        assert!(!logged_in(8) && token(8).is_none());
        assert!(!logged_in(ME) && token(ME).is_none(), "nor is the token used again");
    }

    #[test]
    fn a_refusing_keychain_is_asked_again_after_off_and_on() {
        let _one = fresh(true);
        LOCKED.store(true, std::sync::atomic::Ordering::Relaxed);
        let refused = (token(ME), logged_in(ME));
        LOCKED.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(refused, (None, false));
        assert_eq!(token(ME), None, "once a run of the plugin");
        running(false);
        follow(Some(SHOWN));
        assert_eq!((token(ME).as_deref(), logged_in(ME)), (Some("tok"), true));
    }

    #[test]
    fn a_token_of_another_account_is_not_kept() {
        let _one = fresh(false);
        server(|line| if line.contains("/auth?") { (200, r#"{"token":"tok"}"#.into()) } else { (200, record(8, 5)) });
        let (tx, rx) = mpsc::channel();
        finish_login(ME, format!("{}?code=a", r::AUTH_URL), move |got| { let _ = tx.send(got); });
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), Err(OTHER_ACCOUNT.into()));
        assert!(!logged_in(ME) && !logged_in(8) && KEYCHAIN.lock().unwrap().is_empty());
    }

    #[test]
    fn a_changed_setting_keeps_what_is_being_asked() {
        let _one = fresh(true);
        let (go, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        server(move |_| { let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(10)); (200, "[]".into()) });
        let (tx, rx) = mpsc::channel();
        call(ME, Call::Blocked, move |got| { let _ = tx.send(got.is_ok()); });
        follow(None);
        follow(Some(Shown { notify: false, ..SHOWN }));
        running(true);
        go.send(()).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(10)).unwrap());
    }

    #[test]
    fn reviews_carry_your_votes_and_only_the_votes_your_token() {
        let _one = fresh(true);
        let seen = server(|line| if line.ends_with("/votes") { (200, r#"{"votes":[{"reviewID":2,"isUpvote":true}]}"#.into()) }
            else { (200, r#"{"reviewCount":1,"reviews":[{"id":2,"sender":{"discordID":"3"}}]}"#.into()) });
        let Ok(Answer::Page(page)) = wait_call(ME, Call::Reviews { of: 5, page: 1 }) else { panic!() };
        assert_eq!(page.reviews[0].vote, Some(true));
        let got = seen.lock().unwrap().clone();
        assert_eq!(got.iter().map(|s| s.auth.as_deref()).collect::<Vec<_>>(), [None, Some("tok")]);
    }

    #[test]
    fn logged_out_reads_but_does_not_write() {
        let _one = fresh(false);
        let seen = server(|_| (200, r#"{"reviews":[{"id":2}]}"#.into()));
        assert!(wait_call(ME, Call::Write { of: 5, comment: "x".into() }) == Err(r::AUTHORIZE_TO_ADD.into()));
        assert!(wait_call(ME, Call::Vote { review: 1, up: None }) == Err(r::AUTHORIZE_TO_VOTE.into()));
        assert!(lines(&seen).is_empty());
        assert!(wait_call(ME, Call::Reviews { of: 5, page: 1 }).is_ok());
        assert_eq!(lines(&seen), ["GET /api/reviewdb/users/5/reviews?limit=50"], "no votes without a login");
    }

    #[test]
    fn redirects_are_not_followed_and_huge_answers_are_dropped() {
        let _one = fresh(true);
        let seen = server(|line| if line.contains("blocks") { (200, "x".repeat(MAX_ANSWER as usize + 1)) } else { (302, String::new()) });
        assert!(wait_call(ME, Call::Report { review: 1 }) == Err("ReviewDB: Request failed with status 302".into()));
        assert_eq!(lines(&seen).len(), 1);
        assert!(wait_call(ME, Call::Blocked) == Err(r::NETWORK_ERROR.into()));
    }

    #[test]
    fn a_card_is_asked_once_and_a_failure_waits() {
        let _one = fresh(true);
        let seen = server(|line| if line.contains("/users/1/") { (200, r#"{"reviewCount":3}"#.into()) } else { (429, "{}".into()) });
        assert!(summary(1) == Summary::Loading && summary(2) == Summary::Loading);
        summary(1);
        until(|| matches!(summary(1), Summary::Ready(_)) && summary(2) == Summary::Failed);
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert!(seen.lock().unwrap().iter().all(|s| s.auth.is_none()));
        // Past the pause it is asked again, showing what it had meanwhile.
        state().cards.get_mut(&2).unwrap().at = Instant::now().checked_sub(RETRY).unwrap();
        assert!(summary(2) == Summary::Failed);
        until(|| seen.lock().unwrap().len() == 3);
        for user in 10..(10 + CARDS as u64 + 20) { summary(user); }
        assert!(state().cards.len() <= CARDS);
    }

    #[test]
    fn off_drops_late_answers_and_asks_nothing() {
        let _one = fresh(true);
        let (go, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let seen = server(move |_| { let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(10)); (200, "[]".into()) });
        let (tx, rx) = mpsc::channel();
        call(ME, Call::Blocked, move |_| { let _ = tx.send(()); });
        std::thread::sleep(Duration::from_millis(100));
        running(false);
        go.send(()).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_err(), "dropped");
        call(ME, Call::Blocked, |_| panic!("off"));
        finish_login(ME, format!("{}?code=a", r::AUTH_URL), |_| panic!("off"));
        assert!(summary(1) == Summary::Loading && shown().is_none());
        until(|| queue().1 == 0);
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn only_this_mac_stands_in() {
        assert_eq!(local("http://127.0.0.1:8123"), Some("http://127.0.0.1:8123"));
        for bad in ["http://localhost:1", "https://127.0.0.1:1", "http://127.0.0.1:1/x", "http://127.0.0.1:1@evil.example", "http://127.0.0.1:", "http://127.0.0.1:0"] {
            assert_eq!(local(bad), None, "{bad}");
        }
    }
}
