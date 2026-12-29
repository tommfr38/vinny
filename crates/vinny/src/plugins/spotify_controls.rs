//! SpotifyControls (port of Vencord's): a Spotify player above the account panel. The loader draws
//! it and hands over what Spotify says (`spotify_controls.rs`); this has the settings, what the
//! player knows and the requests. `vault/Research/SpotifyControls.md`.
//!
//! Track names, ids, addresses and tokens are never logged.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct SpotifyControls;

impl Plugin for SpotifyControls {
    fn name(&self) -> &'static str { "SpotifyControls" }
    fn description(&self) -> &'static str { "Adds a Spotify player above the account panel" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("spotifyControls") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "hoverControls", title: "Hover Controls", description: "Show controls on hover", kind: OptKind::Bool(false) },
            Opt { key: "useSpotifyUris", title: "Use Spotify Uris",
                description: "Open Spotify URIs instead of Spotify URLs. Will only work if you have Spotify installed and might not work on all platforms", kind: OptKind::Bool(false) },
            Opt { key: "previousButtonRestartsTrack", title: "Previous Button Restarts Track",
                description: "Restart currently playing track when pressing the previous button if playtime is >3s", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (key, tweak) in [("hoverControls", "spotify-controls-hover"), ("useSpotifyUris", "spotify-controls-uris"), ("previousButtonRestartsTrack", "spotify-controls-restart")] {
            if ctx.config.bool(key) { ctx.tweak(tweak)?; }
        }
        ctx.tweak("spotify-controls")
    }
}

/// How long a paused player stays.
const PAUSED_FOR: Duration = Duration::from_secs(5 * 60);
const API: &str = "https://api.spotify.com/v1/me/player";

/// An id goes into addresses: only what Spotify's ids are made of.
fn id(v: &Value) -> Option<String> {
    let id = v.as_str()?;
    (!id.is_empty() && id.len() < 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')).then(|| id.to_owned())
}

/// An artist or album. Without an id (a local file) it has no page.
#[derive(Clone, Default, PartialEq)]
pub struct Named { pub id: Option<String>, pub name: String }
impl Named {
    fn of(v: &Value) -> Named { Named { id: id(&v["id"]), name: v["name"].as_str().unwrap_or_default().to_owned() } }
}
#[derive(Clone, PartialEq)]
pub struct Image { pub url: String, pub width: u32, pub height: u32 }
#[derive(Clone, Default, PartialEq)]
pub struct Track { pub id: Option<String>, pub name: String, pub duration: u64, pub album: Named, pub image: Option<Image>, pub artists: Vec<Named> }

impl Track {
    fn of(item: &Value) -> Option<Track> {
        if !item.is_object() { return None; }
        // An episode has no album: its picture is its own, and it isn't at /track.
        let episode = item["type"] == "episode";
        let images = if episode { &item["images"] } else { &item["album"]["images"] };
        let image = images.get(0).and_then(|i| {
            let url = i["url"].as_str().filter(|u| u.starts_with("https://"))?;
            let px = |k: &str| i[k].as_u64().map_or(640, |n| n.clamp(1, 4096) as u32);
            Some(Image { url: url.to_owned(), width: px("width"), height: px("height") })
        });
        Some(Track {
            id: id(&item["id"]).filter(|_| !episode), name: item["name"].as_str().unwrap_or_default().to_owned(), duration: item["duration_ms"].as_u64().unwrap_or(0),
            album: Named::of(&item["album"]), image,
            artists: item["artists"].as_array().into_iter().flatten().map(Named::of).filter(|a| !a.name.is_empty()).collect(),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat { #[default] Off, Context, Track }
impl Repeat {
    fn word(self) -> &'static str { match self { Repeat::Off => "off", Repeat::Context => "context", Repeat::Track => "track" } }
    pub fn next(self) -> Repeat { match self { Repeat::Off => Repeat::Context, Repeat::Context => Repeat::Track, Repeat::Track => Repeat::Off } }
}

#[derive(Clone, PartialEq)]
struct Device { id: Option<String>, active: bool }
impl Device {
    fn of(v: &Value) -> Option<Device> { v.is_object().then(|| Device { id: id(&v["id"]), active: v["is_active"] == true }) }
}

/// What Spotify's events and answers say, as Vencord's SpotifyStore keeps it.
#[derive(Clone, Default)]
pub struct Player {
    pub track: Option<Track>,
    device: Option<Device>,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub volume: f32,
    position: u64,
    /// When `position` was right.
    since: Option<Instant>,
    /// Since when nothing has played.
    paused: Option<Instant>,
    /// A seek is on its way: the next one waits for Spotify's word on it.
    pub seeking: bool,
}

/// What a click asks of Spotify.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask { Playing(bool), Previous, Next, Seek(u64), Shuffle(bool), Repeat(Repeat), Volume(u8) }

impl Player {
    /// Spotify's player state: an event's, or `GET /me/player`'s.
    pub fn state(&mut self, s: &Value, now: Instant) {
        self.track = Track::of(&s["item"]);
        self.device = Device::of(&s["device"]);
        self.volume = s["device"]["volume_percent"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0) as f32;
        self.playing = s["is_playing"] == true;
        self.paused = if self.playing { None } else { self.paused.or(Some(now)) };
        self.shuffle = s["shuffle_state"] == true;
        self.repeat = match s["repeat_state"].as_str() { Some("context") => Repeat::Context, Some("track") => Repeat::Track, _ => Repeat::Off };
        self.jump(s["progress_ms"].as_u64().unwrap_or(0), now);
        self.seeking = false;
    }
    /// The devices changed: the active one, else the first.
    pub fn devices(&mut self, devices: &[Value]) {
        self.device = devices.iter().find(|d| d["is_active"] == true).or(devices.first()).and_then(Device::of);
    }
    pub fn jump(&mut self, to: u64, now: Instant) { (self.position, self.since) = (to, Some(now)); }
    pub fn position(&self, now: Instant) -> u64 {
        let run = self.since.filter(|_| self.playing).map_or(0, |s| now.saturating_duration_since(s).as_millis() as u64);
        (self.position + run).min(self.track.as_ref().map_or(0, |t| t.duration))
    }
    /// Something is there to show: a track on an active device, not paused for five minutes.
    pub fn visible(&self, now: Instant) -> bool {
        self.track.is_some() && self.device.as_ref().is_some_and(|d| d.active) && !self.paused.is_some_and(|p| now.saturating_duration_since(p) >= PAUSED_FOR)
    }
    /// What the previous button does.
    pub fn previous(&self, restarts: bool, now: Instant) -> Ask { if restarts && self.position(now) > 3000 { Ask::Seek(0) } else { Ask::Previous } }
    /// The method and address of a request.
    pub fn request(&self, ask: Ask) -> (&'static str, String) {
        let (method, path, query) = match ask {
            Ask::Playing(true) => ("PUT", "play", None),
            Ask::Playing(false) => ("PUT", "pause", None),
            Ask::Previous => ("POST", "previous", None),
            Ask::Next => ("POST", "next", None),
            Ask::Seek(ms) => ("PUT", "seek", Some(format!("position_ms={ms}"))),
            Ask::Shuffle(on) => ("PUT", "shuffle", Some(format!("state={on}"))),
            Ask::Repeat(r) => ("PUT", "repeat", Some(format!("state={}", r.word()))),
            Ask::Volume(v) => ("PUT", "volume", Some(format!("volume_percent={}", v.min(100)))),
        };
        let device = self.device.as_ref().filter(|d| d.active).and_then(|d| d.id.as_ref()).map(|d| format!("device_id={d}"));
        let query: Vec<String> = query.into_iter().chain(device).collect();
        (method, format!("{API}/{path}{}{}", if query.is_empty() { "" } else { "?" }, query.join("&")))
    }
}

/// What asks for the player's state (it changes nothing).
pub fn state_address() -> String { format!("{API}?additional_types=track,episode") }

/// One of Spotify's events, with whose it is.
pub struct Event { pub account: Option<String>, pub what: What }
pub enum What { State(Value), Devices(Vec<Value>), /** Something changed; what must be asked. */ Unsaid }

/// The player's events in a message of Spotify's.
pub fn events(message: &str) -> Vec<Event> {
    // Most messages are answers to pings.
    if !message.contains("_STATE_CHANGED") { return vec![]; }
    let Ok(mut m) = serde_json::from_str::<Value>(message) else { return vec![] };
    let mut out = vec![];
    for payload in m["payloads"].as_array_mut().into_iter().flatten() {
        for e in payload["events"].as_array_mut().into_iter().flatten() {
            let what = match e["type"].as_str() {
                Some("PLAYER_STATE_CHANGED") if e["event"]["state"].is_object() => What::State(e["event"]["state"].take()),
                Some("DEVICE_STATE_CHANGED") => match e["event"]["devices"].take() { Value::Array(d) => What::Devices(d), _ => What::Unsaid },
                _ => continue,
            };
            out.push(Event { account: e["user"]["id"].as_str().map(str::to_owned), what });
        }
    }
    out
}

/// The Spotify accounts in Discord's answer about your connections.
pub fn accounts(connections: &str) -> Vec<String> {
    let all: Value = serde_json::from_str(connections).unwrap_or_default();
    all.as_array().into_iter().flatten().filter(|c| c["type"] == "spotify").filter_map(|c| c["id"].as_str()).map(str::to_owned).collect()
}

/// Where Discord gives an account's token. The id is escaped: it is the user's own words on old accounts.
pub fn token_path(account: &str) -> String {
    let id: String = account.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("/users/@me/connections/spotify/{id}/access-token")
}
/// The token in Discord's answer, if it can go in a header.
pub fn token(answer: &str) -> Option<String> {
    let v: Value = serde_json::from_str(answer).ok()?;
    v["access_token"].as_str().filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic())).map(str::to_owned)
}

/// Where a song, artist or album opens: `kind` is "track", "artist" or "album".
pub fn address(kind: &str, id: &str, uris: bool) -> String {
    if uris { format!("spotify:{kind}:{id}") } else { format!("https://open.spotify.com/{kind}/{id}") }
}

/// The time at `x` on a bar from `left`, `width` wide.
pub fn time_at(x: f32, left: f32, width: f32, duration: u64) -> u64 {
    if width <= 0.0 { return 0; }
    (((x - left) / width).clamp(0.0, 1.0) as f64 * duration as f64).round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn playing() -> Value {
        json!({"is_playing": true, "progress_ms": 5000, "shuffle_state": true, "repeat_state": "context",
            "device": {"id": "dev1", "is_active": true, "volume_percent": 40},
            "item": {"type": "track", "id": "t1", "name": "Song", "duration_ms": 200000,
                "album": {"id": "a1", "name": "Album", "images": [{"url": "https://pictures.example/1", "width": 640, "height": 640}]},
                "artists": [{"id": "b1", "name": "One"}, {"id": null, "name": "Two"}]}})
    }
    fn message(events: Value) -> String { json!({"type": "message", "payloads": [{"events": events}]}).to_string() }

    #[test]
    fn a_state_becomes_the_player() {
        let (mut p, now) = (Player::default(), Instant::now());
        assert!(!p.visible(now), "nothing has played");
        p.state(&playing(), now);
        let t = p.track.as_ref().unwrap();
        assert_eq!((t.name.as_str(), t.album.name.as_str(), t.artists.len(), t.duration), ("Song", "Album", 2, 200000));
        assert!(t.artists[1].id.is_none() && t.image.is_some());
        assert_eq!((p.playing, p.shuffle, p.repeat, p.volume), (true, true, Repeat::Context, 40.0));
        assert_eq!(p.position(now + Duration::from_secs(2)), 7000);
        assert_eq!(p.position(now + Duration::from_secs(900)), 200000, "not past the end");
        assert!(p.visible(now + Duration::from_secs(900)));
    }

    #[test]
    fn it_goes_when_nothing_plays() {
        let (mut p, now) = (Player::default(), Instant::now());
        let mut s = playing();
        s["is_playing"] = json!(false);
        p.state(&s, now);
        p.state(&s, now + Duration::from_secs(200));
        assert_eq!(p.position(now + Duration::from_secs(250)), 5000);
        assert!(p.visible(now + Duration::from_secs(299)) && !p.visible(now + Duration::from_secs(300)), "paused for five minutes in all");
        p.state(&playing(), now);
        p.devices(&[json!({"id": "x", "is_active": false})]);
        assert!(!p.visible(now), "no active device");
        p.devices(&[json!({"id": "x", "is_active": false}), json!({"id": "y", "is_active": true})]);
        assert!(p.visible(now));
        p.devices(&[]);
        assert!(!p.visible(now));
        p.state(&playing(), now);
        p.state(&Value::Null, now);
        assert!(!p.visible(now), "Spotify has no player");
    }

    #[test]
    fn requests_are_vencords() {
        let (mut p, now) = (Player::default(), Instant::now());
        assert_eq!(p.request(Ask::Next), ("POST", format!("{API}/next")));
        p.state(&playing(), now);
        for (ask, method, end) in [
            (Ask::Playing(true), "PUT", "play?device_id=dev1"), (Ask::Playing(false), "PUT", "pause?device_id=dev1"), (Ask::Previous, "POST", "previous?device_id=dev1"),
            (Ask::Seek(0), "PUT", "seek?position_ms=0&device_id=dev1"), (Ask::Shuffle(false), "PUT", "shuffle?state=false&device_id=dev1"),
            (Ask::Repeat(Repeat::Track), "PUT", "repeat?state=track&device_id=dev1"), (Ask::Volume(55), "PUT", "volume?volume_percent=55&device_id=dev1"),
        ] { assert_eq!(p.request(ask), (method, format!("{API}/{end}"))); }
        assert_eq!((p.previous(true, now), p.previous(false, now)), (Ask::Seek(0), Ask::Previous));
        p.jump(3000, now);
        assert_eq!(p.previous(true, now), Ask::Previous, "only after three seconds");
        assert_eq!([Repeat::Off, Repeat::Context, Repeat::Track].map(Repeat::next), [Repeat::Context, Repeat::Track, Repeat::Off]);
    }

    #[test]
    fn events_are_found_in_messages() {
        assert!(events(r#"{"type":"pong"}"#).is_empty() && events("_STATE_CHANGED").is_empty());
        let all = events(&message(json!([
            {"type": "PLAYER_STATE_CHANGED", "user": {"id": "me"}, "event": {"state": playing()}}, {"type": "PLAYER_STATE_CHANGED", "event": {"state": null}},
            {"type": "DEVICE_STATE_CHANGED", "event": {"devices": []}}, {"type": "DEVICE_STATE_CHANGED"}, {"type": "OTHER"}])));
        assert_eq!(all.len(), 3);
        assert!(all[0].account.as_deref() == Some("me") && matches!(&all[0].what, What::State(s) if s["progress_ms"] == 5000));
        assert!(matches!(&all[1].what, What::Devices(d) if d.is_empty()) && matches!(all[2].what, What::Unsaid));
    }

    #[test]
    fn what_goes_into_addresses_is_clean() {
        let mut item = playing()["item"].clone();
        item["id"] = json!("../x?y");
        item["album"]["images"][0]["url"] = json!("file:///x");
        let t = Track::of(&item).unwrap();
        assert!(t.id.is_none() && t.image.is_none());
        assert_eq!(token_path("a/b c"), "/users/@me/connections/spotify/a%2Fb%20c/access-token");
        assert_eq!((token(r#"{"access_token":"abc"}"#).as_deref(), token(r#"{"access_token":"a\nb"}"#), token("x")), (Some("abc"), None, None));
        assert_eq!(accounts(r#"[{"type":"steam","id":"1"},{"type":"spotify","id":"me"}]"#), ["me"]);
        assert_eq!((address("album", "a1", true), address("track", "t1", false)), ("spotify:album:a1".into(), "https://open.spotify.com/track/t1".into()));
    }

    #[test]
    fn a_place_on_the_bar_is_a_time() {
        assert_eq!([0.0, 10.0, 60.0, 110.0, 500.0].map(|x| time_at(x, 10.0, 100.0, 200000)), [0, 0, 100000, 200000, 200000]);
        assert_eq!(time_at(5.0, 0.0, 0.0, 1000), 0);
    }

    #[test]
    fn options_are_vencords() {
        let c = crate::core::Config::new(&SpotifyControls.options(), None);
        assert_eq!((c.bool("hoverControls"), c.bool("useSpotifyUris"), c.bool("previousButtonRestartsTrack")), (false, false, true));
    }
}
