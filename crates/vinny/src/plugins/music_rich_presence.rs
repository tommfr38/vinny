//! MusicRichPresence (port of Vencord's): what Last.fm or ListenBrainz says you are listening to,
//! as your status. The settings, what is asked, what the answers mean and the status are decided
//! here; asking and showing are the loader's (`music_presence.rs`).
//! Research: `vault/Research/MusicRichPresence.md`.

use serde_json::{json, Map, Value};

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};
use crate::drive::percent_encode;

pub const NAME: &str = "MusicRichPresence";
pub const TWEAK: &str = "music-rich-presence";
/// The button that opens Last.fm's page for making a key.
pub const CREATE_KEY: &str = "createApiKey";
pub const CREATE_KEY_URL: &str = "https://www.last.fm/api/account/create";

/// Vencord's application at Discord: it has the services' logos and the placeholder.
pub const APP: u64 = 1108588077900898414;
/// Last.fm's picture for "no picture".
const NO_PICTURE: &str = "2a96cbd8b46e442fc41c2b86b821562f";
/// How often Vencord asks, and the longest wait after errors, in seconds.
pub const EVERY: u64 = 16;
const LONGEST: u64 = 300;

const LISTENING: u64 = 2;
const CUSTOM_STATUS: u64 = 4;

const BACKENDS: &[(&str, &str)] = &[("lastfm", "Last.FM"), ("listenbrainz", "ListenBrainz"), ("listenbrainz-compatible", "ListenBrainz Compatible (self-hosted)")];
const DISPLAY_TYPES: &[(&str, &str)] = &[("off", "Don't show (shows generic listening message)"), ("artist", "Show artist name"), ("track", "Show track name")];
const NAME_FORMATS: &[(&str, &str)] = &[
    ("status-name", "Use custom status name"),
    ("service-name", "Use music service name (falls back to custom status text)"),
    ("artist-first", "Use format 'artist - song'"),
    ("song-first", "Use format 'song - artist'"),
    ("artist", "Use artist name only"),
    ("song", "Use song name only"),
    ("album", "Use album name (falls back to custom status text if song has no album)"),
];

pub struct MusicRichPresence;

impl Plugin for MusicRichPresence {
    fn name(&self) -> &'static str { NAME }
    fn description(&self) -> &'static str { "Rich Presence for Last.FM/Listenbrainz" }
    fn category(&self) -> Category { Category::Fun }
    fn vencord(&self) -> Option<&'static str> { Some("musicRichPresence") }
    fn options(&self) -> Vec<Opt> {
        let text = |key, title, description| Opt { key, title, description, kind: OptKind::Text("") };
        let switch = |key, title, description, on| Opt { key, title, description, kind: OptKind::Bool(on) };
        let choice = |key, title, description, options, default| Opt { key, title, description, kind: OptKind::Select { options, default } };
        vec![
            choice("scrobblerBackend", "Scrobbler Backend", "The scrobbler backend to use.", BACKENDS, "lastfm"),
            text("instanceBaseURL", "Instance Base URL", "The base url of your ListenBrainz instance, such as https://example.org"),
            text("instanceAPIBaseUrl", "Instance API Base Url", "The base url of your ListenBrainz API, such as https://api.example.org"),
            text("apiKey", "API Key", "Last.fm API key. A Last.fm Pro account is required"),
            Opt { key: CREATE_KEY, title: "How to create an API key", description: "Set Application name and Application description to anything and leave the rest blank.", kind: OptKind::Action },
            text("username", "Username", ""),
            switch("shareUsername", "Share Username", "Show link to scrobbler profile", false),
            switch("clickableLinks", "Clickable Links", "Make track, artist and album names clickable links", true),
            switch("hideWithSpotify", "Hide With Spotify", "Hide presence if Spotify is running", true),
            switch("hideWithActivity", "Hide With Activity", "Hide presence if you have any other presence", false),
            Opt { key: "statusName", title: "Status Name", description: "Custom status text. You can use the following variables: {artist} | {album} | {title}", kind: OptKind::Text("some music") },
            choice("statusDisplayType", "Status Display Type", "Show the track / artist name in the member list", DISPLAY_TYPES, "artist"),
            choice("nameFormat", "Name Format", "Show name of song and artist in status name", NAME_FORMATS, "status-name"),
            switch("useListeningStatus", "Use Listening Status", "Show \"Listening to\" status instead of \"Playing\"", false),
            choice("missingArt", "Missing Art", "When album or album art is missing", &[("logo", "Use large scrobbler logo"), ("placeholder", "Use generic placeholder")], "logo"),
            switch("showLogo", "Show Scrobbler Logo", "Show the scrobbler service logo by the album cover", true),
            switch("showAlbumCover", "Show Album Cover", "Show album cover. Disabling this will display a placeholder. Useful if your music has inappropriate art", true),
        ]
    }
    fn option_shown_when(&self, key: &str) -> Option<(&'static str, &'static [&'static str])> {
        match key {
            "apiKey" | CREATE_KEY => Some(("scrobblerBackend", &["lastfm"])),
            "instanceBaseURL" | "instanceAPIBaseUrl" => Some(("scrobblerBackend", &["listenbrainz-compatible"])),
            _ => None,
        }
    }
    fn option_secret(&self, key: &str) -> bool { key == "apiKey" }
    /// Read each time the service is asked, as in Vencord: typing a name asks nothing.
    fn live_option(&self, _: &str) -> bool { true }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak(TWEAK) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Backend { #[default] LastFm, ListenBrainz, Compatible }

impl Backend {
    /// The name on the button, and the name of its logos.
    fn names(self) -> (&'static str, &'static str) { if self == Backend::LastFm { ("Last.FM", "lastfm") } else { ("ListenBrainz", "listenbrainz") } }
}

/// The settings. No `Debug`: they hold the user's name and key.
#[derive(Clone, PartialEq, Default)]
pub struct Settings {
    pub backend: Backend,
    pub site: String,
    pub api: String,
    pub key: String,
    pub user: String,
    pub status_name: String,
    pub display: String,
    pub format: String,
    pub placeholder: bool,
    pub share: bool,
    pub links: bool,
    pub hide_with_spotify: bool,
    pub hide_with_activity: bool,
    pub listening: bool,
    pub logo: bool,
    pub cover: bool,
}

impl Settings {
    /// `None` while the settings aren't known yet.
    pub fn read(text: impl Fn(&str) -> String, on: impl Fn(&str) -> bool) -> Option<Settings> {
        let get = |key: &str| text(key).trim().to_string();
        let backend = match text("scrobblerBackend").as_str() {
            "" => return None,
            "listenbrainz" => Backend::ListenBrainz,
            "listenbrainz-compatible" => Backend::Compatible,
            _ => Backend::LastFm,
        };
        let base = |key: &str| get(key).trim_end_matches('/').to_string();
        let (site, api) = match backend {
            Backend::LastFm => ("https://www.last.fm".into(), "https://ws.audioscrobbler.com".into()),
            Backend::ListenBrainz => ("https://listenbrainz.org".into(), "https://api.listenbrainz.org".into()),
            Backend::Compatible => (base("instanceBaseURL"), base("instanceAPIBaseUrl")),
        };
        Some(Settings {
            backend, site, api,
            key: get("apiKey"), user: get("username"), status_name: text("statusName"),
            display: text("statusDisplayType"), format: text("nameFormat"), placeholder: text("missingArt") == "placeholder",
            share: on("shareUsername"), links: on("clickableLinks"),
            hide_with_spotify: on("hideWithSpotify"), hide_with_activity: on("hideWithActivity"),
            listening: on("useListeningStatus"), logo: on("showLogo"), cover: on("showAlbumCover"),
        })
    }
    /// Whether there is anybody to ask about, and somewhere to ask.
    pub fn ready(&self) -> bool { !self.user.is_empty() && allowed(&self.site) && allowed(&self.api) }
}

/// Where Vinny may ask: https, or this computer itself (a browser draws the same line).
pub fn allowed(base: &str) -> bool {
    let host = |rest: &str| { let end = rest.find(['/', '?', '#']).unwrap_or(rest.len()); rest[..end].to_string() };
    if base.contains(|c: char| c.is_whitespace() || c.is_control()) { return false; }
    if let Some(rest) = base.strip_prefix("https://") { let h = host(rest); return !h.is_empty() && !h.contains('@'); }
    base.strip_prefix("http://").is_some_and(|rest| {
        let h = host(rest);
        ["127.0.0.1", "localhost", "[::1]"].iter().any(|me| h.strip_prefix(me).is_some_and(|port| port.is_empty() || port.strip_prefix(':').is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()))))
    })
}

/// A song. No `Debug`: it says what you listen to.
#[derive(Clone, PartialEq, Default)]
pub struct Track {
    pub name: String,
    pub album: String,
    pub artist: String,
    pub track_url: Option<String>,
    pub artist_url: Option<String>,
    pub album_url: Option<String>,
    pub image_url: Option<String>,
    pub service: Option<String>,
}

// ------------------------------------------------------------------ what is asked

/// Last.fm's API, with the user's own key.
pub fn lastfm_api(s: &Settings) -> String {
    format!("{}/2.0/?method=user.getrecenttracks&api_key={}&user={}&limit=1&format=json", s.api, percent_encode(&s.key), percent_encode(&s.user))
}

/// Without a key: the list on the user's public page. Only for a name Last.fm can have.
pub fn lastfm_page(s: &Settings) -> Option<String> {
    let fits = (2..=15).contains(&s.user.len()) && s.user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    fits.then(|| format!("{}/user/{}/partial/recenttracks", s.site, s.user))
}

pub fn listenbrainz_api(s: &Settings) -> String { format!("{}/1/user/{}/playing-now", s.api, percent_encode(&s.user)) }

/// Whether Last.fm refused the key itself (so the page is read instead), not the user.
pub fn key_refused(status: u16, body: &str) -> bool {
    const LOGIN_REQUIRED: u64 = 17;
    status == 429 || status == 403 && serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"].as_u64()) != Some(LOGIN_REQUIRED)
}

/// Seconds until the service is asked again, after `failed` failures in a row; `asked_for` is what
/// the service itself wants (`Retry-After`).
pub fn wait_after(failed: u32, asked_for: Option<u64>) -> u64 {
    let ours = EVERY.saturating_mul(1 << failed.saturating_sub(1).min(10)).min(LONGEST);
    ours.max(asked_for.unwrap_or(0).min(3600))
}

// ------------------------------------------------------------------ what the answers mean

fn text(v: &Value) -> Option<String> { v.as_str().filter(|s| !s.is_empty()).map(str::to_string) }

/// Last.fm's API: what plays now, if anything does.
pub fn from_lastfm_api(site: &str, body: &str) -> Result<Option<Track>, &'static str> {
    let v: Value = serde_json::from_str(body).map_err(|_| "the answer isn't JSON")?;
    if !v["error"].is_null() { return Err("Last.fm said no"); }
    let t = &v["recenttracks"]["track"][0];
    let playing = &t["@attr"]["nowplaying"];
    if !(playing == &Value::Bool(true) || text(playing).is_some()) { return Ok(None); }
    let (artist, album) = (text(&t["artist"]["#text"]), text(&t["album"]["#text"]).unwrap_or_default());
    let artist_url = artist.as_deref().map(|a| format!("{site}/music/{}", percent_encode(a)));
    Ok(Some(Track {
        name: text(&t["name"]).unwrap_or_else(|| "Unknown".into()),
        track_url: text(&t["url"]),
        album_url: artist_url.as_ref().map(|a| format!("{a}/{}", percent_encode(&album))),
        artist_url,
        artist: artist.unwrap_or_else(|| "Unknown".into()),
        album,
        image_url: t["image"].as_array().and_then(|all| all.iter().find(|i| i["size"] == "large")).and_then(|i| text(&i["#text"])),
        service: None,
    }))
}

/// Last.fm's page: the row marked as playing now.
pub fn from_lastfm_page(site: &str, html: &str) -> Result<Option<Track>, &'static str> {
    let tags = tags(html);
    let list = tags.iter().position(|t| t.has_class("chartlist")).ok_or("Last.fm's page has no list of songs")?;
    let Some(row) = tags[list..].iter().position(|t| t.has_class("chartlist-row--now-scrobbling")).map(|i| i + list) else { return Ok(None) };
    let end = tags[row + 1..].iter().position(|t| t.name.eq_ignore_ascii_case("tr")).map_or(tags.len(), |i| i + row + 1);
    let row = &tags[row..end];
    let after = |class: &str, name: &str| {
        let at = row.iter().position(|t| t.has_class(class))?;
        row[at..].iter().find(|t| t.name.eq_ignore_ascii_case(name))
    };
    let link = |t: &Tag| t.attr("href").and_then(|h| if h.starts_with("https://") { Some(h) } else { h.starts_with('/').then(|| format!("{site}{h}")) });
    const ODD: &str = "Last.fm's row looks different";
    let cover = after("cover-art", "a").ok_or(ODD)?;
    let picture = after("cover-art", "img").ok_or(ODD)?;
    let artist = after("chartlist-artist", "a").ok_or(ODD)?;
    let name = after("chartlist-name", "a").ok_or(ODD)?;
    Ok(Some(Track {
        name: name.attr("title").filter(|n| !n.is_empty()).ok_or(ODD)?,
        album: picture.attr("alt").unwrap_or_default(),
        artist: artist.attr("title").unwrap_or_default(),
        track_url: link(name),
        artist_url: link(artist),
        album_url: link(cover),
        image_url: picture.attr("src").map(|src| medium(&src)),
        service: None,
    }))
}

/// The 174 pixel version of a Last.fm picture: larger ones can take Discord too long.
fn medium(src: &str) -> String {
    let Some(rest) = src.strip_prefix("https://") else { return src.into() };
    let path = rest.split(['?', '#']).next().unwrap_or("");
    match (path.split_once('/'), path.rsplit_once('/')) {
        (Some((host, _)), Some((_, file))) if !file.is_empty() => format!("https://{host}/i/u/174s/{file}"),
        _ => src.into(),
    }
}

/// An opening tag of a page: its name and what is between that and its `>`.
struct Tag<'a> { name: &'a str, rest: &'a str }

impl Tag<'_> {
    fn attr(&self, name: &str) -> Option<String> {
        let mut s = self.rest.trim_start();
        while !s.is_empty() {
            let end = s.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(s.len());
            let (key, after) = s.split_at(end);
            let after = after.trim_start();
            let (value, next) = match after.strip_prefix('=').map(str::trim_start) {
                None => ("", after),
                Some(v) => match v.chars().next() {
                    Some(q @ ('"' | '\'')) => v[1..].split_once(q).unwrap_or((&v[1..], "")),
                    _ => v.split_at(v.find(char::is_whitespace).unwrap_or(v.len())),
                },
            };
            if key.eq_ignore_ascii_case(name) { return Some(unescape(value)); }
            // A stray "/" or quote: always go on.
            s = if next.len() < s.len() { next } else { s.split_at(s.chars().next().map_or(0, char::len_utf8)).1 }.trim_start();
        }
        None
    }
    fn has_class(&self, class: &str) -> bool { self.attr("class").is_some_and(|c| c.split_whitespace().any(|c| c == class)) }
}

/// The opening tags of a page, in order; comments are passed over.
fn tags(html: &str) -> Vec<Tag<'_>> {
    let (mut out, mut s) = (vec![], html);
    while let Some(at) = s.find('<') {
        s = &s[at + 1..];
        if let Some(rest) = s.strip_prefix("!--") { s = rest.split_once("-->").map_or("", |(_, after)| after); continue; }
        if !s.starts_with(|c: char| c.is_ascii_alphabetic()) { continue; }
        let mut quote = None;
        let end = s.char_indices().find(|&(_, c)| match quote {
            Some(q) => { if c == q { quote = None; } false }
            None => { if c == '"' || c == '\'' { quote = Some(c); } c == '>' }
        }).map_or(s.len(), |(i, _)| i);
        let inside = &s[..end];
        let name = inside.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(end);
        out.push(Tag { name: &inside[..name], rest: &inside[name..] });
        s = &s[end..];
    }
    out
}

/// Undoes HTML's `&amp;` and the like.
fn unescape(s: &str) -> String {
    let (mut out, mut s) = (String::with_capacity(s.len()), s);
    while let Some(at) = s.find('&') {
        out.push_str(&s[..at]);
        s = &s[at..];
        let known = s.find(';').filter(|&end| end <= 10).and_then(|end| {
            let c = match &s[1..end] {
                "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => '\u{a0}',
                n => {
                    let n = n.strip_prefix('#')?;
                    char::from_u32(match n.strip_prefix(['x', 'X']) { Some(hex) => u32::from_str_radix(hex, 16).ok()?, None => n.parse().ok()? })?
                }
            };
            Some((c, end + 1))
        });
        let (c, len) = known.unwrap_or(('&', 1));
        out.push(c);
        s = &s[len..];
    }
    out + s
}

/// What is still to be looked up about a ListenBrainz song, as Vencord does: the cover of its
/// release at the Cover Art Archive, and, for a song without MusicBrainz ids, the song itself at
/// MusicBrainz.
#[derive(Clone, PartialEq, Default)]
pub struct Wanted {
    pub release: Option<String>,
    pub group: Option<String>,
    /// MusicBrainz searches, tried in order. None: the ids are known.
    pub queries: Vec<String>,
    /// The release's name in the listen, and in its additional info (which wins over MusicBrainz's).
    pub played: String,
    pub named: Option<String>,
}

fn mbid(v: &Value) -> Option<String> { v.as_str().filter(|s| s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')).map(str::to_string) }

/// ListenBrainz's "playing now".
pub fn from_listenbrainz(site: &str, body: &str) -> Result<Option<(Track, Wanted)>, &'static str> {
    let v: Value = serde_json::from_str(body).map_err(|_| "the answer isn't JSON")?;
    let listen = &v["payload"]["listens"][0];
    let meta = &listen["track_metadata"];
    if listen["playing_now"] != true || !meta.is_object() { return Ok(None); }
    let info = &meta["additional_info"];
    let release_name = text(&meta["release_name"]);
    let mut track = Track {
        name: text(&meta["track_name"]).unwrap_or_else(|| "Unknown".into()),
        artist: text(&meta["artist_name"]).unwrap_or_default(),
        album: release_name.clone().unwrap_or_else(|| "Unknown".into()),
        service: text(&info["music_service_name"]).or_else(|| text(&info["submission_client"])),
        image_url: info["origin_url"].as_str().and_then(youtube_picture),
        ..Track::default()
    };
    let mut wanted = Wanted { played: release_name.unwrap_or_default(), named: text(&info["release_name"]), ..Wanted::default() };
    if let Some(recording) = mbid(&info["recording_mbid"]) {
        (wanted.release, wanted.group) = (mbid(&info["release_mbid"]), mbid(&info["release_group_mbid"]));
        track.track_url = Some(format!("{site}/track/{recording}"));
        track.artist_url = mbid(&info["artist_mbids"][0]).map(|id| format!("{site}/artist/{id}"));
        track.album_url = release_link(site, &wanted.release, &wanted.group);
    } else {
        if let Some(isrc) = text(&info["isrc"]) { wanted.queries.push(format!("isrc:{}", quoted(&isrc))); }
        let mut names = format!("artist:\"{}\" AND recording:\"{}\"", quoted(&track.artist), quoted(&track.name));
        if !wanted.played.is_empty() { names += &format!(" AND release:\"{}\"", quoted(&wanted.played)); }
        wanted.queries.push(names);
    }
    Ok(Some((track, wanted)))
}

fn release_link(site: &str, release: &Option<String>, group: &Option<String>) -> Option<String> {
    release.as_ref().map(|id| format!("{site}/release/{id}")).or_else(|| group.as_ref().map(|id| format!("{site}/release-group/{id}")))
}

/// A text inside a MusicBrainz search: what means something there is escaped.
fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() { if "!()*-~\"\\".contains(c) { out.push('\\'); } out.push(c); }
    out
}

pub const MUSICBRAINZ: &str = "https://musicbrainz.org";
pub const COVERS: &str = "https://coverartarchive.org";
pub fn musicbrainz(at: &str, query: &str) -> String { format!("{at}/ws/2/recording/?fmt=json&limit=1&query={}", percent_encode(query)) }

/// What MusicBrainz knows of a song. Its ids only, so it fits any ListenBrainz.
#[derive(Clone, PartialEq, Default)]
pub struct Found { recording: String, artist: Option<String>, pub release: Option<String>, pub group: Option<String>, album: Option<String> }

/// MusicBrainz's answer; `None`: it doesn't know the song.
pub fn from_musicbrainz(body: &str, wanted: &Wanted) -> Result<Option<Found>, &'static str> {
    let v: Value = serde_json::from_str(body).map_err(|_| "the answer isn't JSON")?;
    let song = &v["recordings"][0];
    let Some(recording) = mbid(&song["id"]) else { return Ok(None) };
    let releases = song["releases"].as_array().map_or(&[][..], Vec::as_slice);
    let release = releases.iter().find(|r| r["title"] == wanted.played.as_str()).or(releases.first()).unwrap_or(&Value::Null);
    Ok(Some(Found { recording, artist: mbid(&song["artist-credit"][0]["artist"]["id"]), release: mbid(&release["id"]), group: mbid(&release["release-group"]["id"]), album: text(&release["title"]) }))
}

impl Found {
    /// Puts what was found into the song.
    pub fn complete(&self, site: &str, wanted: &Wanted, t: &mut Track) {
        t.track_url = Some(format!("{site}/track/{}/", self.recording));
        t.artist_url = self.artist.as_ref().map(|id| format!("{site}/artist/{id}/"));
        t.album_url = release_link(site, &self.release, &self.group).map(|l| l + "/");
        t.album = wanted.named.clone().or_else(|| self.album.clone()).unwrap_or_else(|| "Unknown".into());
    }
}

/// Where a cover may be, in the order to ask.
pub fn cover_paths(release: &Option<String>, group: &Option<String>) -> Vec<String> {
    [("release", release), ("release-group", group)].into_iter().filter_map(|(kind, id)| Some(format!("/{kind}/{}", id.as_ref()?))).collect()
}

/// The Cover Art Archive's answer: the address of the first picture, large.
pub fn from_covers(body: &str) -> Result<Option<String>, &'static str> {
    let v: Value = serde_json::from_str(body).map_err(|_| "the answer isn't JSON")?;
    Ok(text(&v["images"][0]["thumbnails"]["large"]))
}

/// The Cover Art Archive keeps its lists at the Internet Archive and sends you there; nowhere else is followed.
pub fn is_archive(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    host == "coverartarchive.org" || host == "archive.org" || host.ends_with(".archive.org") && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// The picture of the YouTube video a song was played from.
fn youtube_picture(url: &str) -> Option<String> {
    let rest = url.split_once("//").map_or(url, |(_, r)| r);
    let rest = rest.strip_prefix("www.").or_else(|| rest.strip_prefix("m.")).unwrap_or(rest);
    let (host, path) = rest.split_once('/')?;
    if !matches!(host, "youtube.com" | "youtube-nocookie.com" | "youtu.be") { return None; }
    let id = match path.split_once("?v=") {
        Some((_, id)) => id,
        None => ["embed/", "live/", "v/"].iter().find_map(|p| path.strip_prefix(p)).unwrap_or(path),
    };
    let id = &id[..id.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(id.len())];
    (!id.is_empty()).then(|| format!("https://i.ytimg.com/vi/{id}/maxresdefault.jpg"))
}

// ------------------------------------------------------------------ your other activities

/// One of your activities: its application and its kind.
pub type Other = (Option<u64>, u64);

/// The activities in a list of sessions (READY's, SESSIONS_REPLACE).
pub fn others(sessions: &Value) -> Vec<Other> {
    sessions.as_array().into_iter().flatten().flat_map(|s| s["activities"].as_array().into_iter().flatten())
        .map(|a| (a["application_id"].as_str().and_then(|id| id.parse().ok()), a["type"].as_u64().unwrap_or(0))).collect()
}

/// Whether what you do besides hides this status.
pub fn hidden(s: &Settings, others: &[Other]) -> bool {
    others.iter().any(|&(app, kind)| app != Some(APP) && (s.hide_with_activity && kind != CUSTOM_STATUS || s.hide_with_spotify && kind == LISTENING))
}

// ------------------------------------------------------------------ the status

/// Discord takes 2 to 128 characters for most texts and refuses the whole status otherwise.
fn fit(s: &str, least: usize) -> Option<Value> {
    let mut out: String = s.chars().take(128).collect();
    if out.trim().is_empty() { return None; }
    // One letter: something that isn't seen makes it two.
    while out.chars().count() < least { out.push('\u{200b}'); }
    Some(out.into())
}

/// A link Discord takes: a web address of at most 256 characters.
fn link(url: &Option<String>) -> Option<Value> {
    url.as_ref().filter(|u| (u.starts_with("https://") || u.starts_with("http://")) && u.chars().count() <= 256 && !u.contains(char::is_whitespace)).map(|u| u.as_str().into())
}

fn status_name(s: &Settings, t: &Track) -> String {
    let custom = || s.status_name.replace("{artist}", &t.artist).replace("{album}", &t.album).replace("{title}", &t.name);
    match s.format.as_str() {
        "artist-first" => format!("{} - {}", t.artist, t.name),
        "song-first" => format!("{} - {}", t.name, t.artist),
        "artist" => t.artist.clone(),
        "song" => t.name.clone(),
        "album" if !t.album.is_empty() => t.album.clone(),
        "service-name" => t.service.clone().unwrap_or_else(custom),
        _ => custom(),
    }
}

/// The Rich Presence activity for a song, with "application_id".
pub fn activity(s: &Settings, t: &Track) -> Value {
    let (service, id) = s.backend.names();
    let mut a = Map::new();
    let put = |to: &mut Map<String, Value>, key: &str, v: Option<Value>| if let Some(v) = v { to.insert(key.into(), v); };
    a.insert("application_id".into(), APP.to_string().into());
    put(&mut a, "name", fit(&status_name(s, t), 1));
    put(&mut a, "details", fit(&t.name, 2));
    put(&mut a, "state", fit(&t.artist, 2));
    a.insert("type".into(), if s.listening { LISTENING } else { 0 }.into());
    a.insert("status_display_type".into(), match s.display.as_str() { "off" => 0, "track" => 2, _ => 1 }.into());
    a.insert("instance".into(), true.into());

    let cover = t.image_url.as_ref().filter(|u| s.cover && !u.contains(NO_PICTURE) && u.chars().count() <= 300).cloned();
    let large = cover.or_else(|| s.placeholder.then(|| "placeholder".into()));
    let mut assets = Map::new();
    if large.is_some() && s.logo {
        assets.insert("small_image".into(), format!("{id}-small").into());
        assets.insert("small_text".into(), id.into());
    }
    assets.insert("large_image".into(), large.unwrap_or_else(|| format!("{id}-large")).into());
    put(&mut assets, "large_text", fit(&t.album, 2));
    if s.links {
        put(&mut a, "details_url", link(&t.track_url));
        put(&mut a, "state_url", link(&t.artist_url));
        if !t.album.is_empty() { put(&mut assets, "large_url", link(&t.album_url)); }
    }
    a.insert("assets".into(), assets.into());
    if s.share {
        a.insert("buttons".into(), json!([{ "label": format!("{service} Profile"), "url": format!("{}/user/{}", s.site, percent_encode(&s.user)) }]));
    }
    Value::Object(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Config;

    fn with(pairs: &[(&str, Value)]) -> Settings {
        let mut c = Config::new(&MusicRichPresence.options(), None);
        for (k, v) in pairs { c.set(k, v.clone()); }
        Settings::read(|k| c.str(k).to_string(), |k| c.bool(k)).unwrap()
    }
    fn song() -> Track {
        Track {
            name: "Song".into(), album: "Record".into(), artist: "Band".into(),
            track_url: Some("https://a.test/t".into()), artist_url: Some("https://a.test/a".into()), album_url: Some("https://a.test/r".into()),
            image_url: Some("https://a.test/p.png".into()), service: None,
        }
    }

    #[test]
    fn asks_only_when_there_is_somebody_and_somewhere() {
        assert!(Settings::read(|_| String::new(), |_| false).is_none(), "settings not known yet");
        assert!(!with(&[]).ready());
        assert!(with(&[("username", " someone ".into())]).ready());
        let own = |site: &str, api: &str| with(&[("username", "u".into()), ("scrobblerBackend", "listenbrainz-compatible".into()), ("instanceBaseURL", site.into()), ("instanceAPIBaseUrl", api.into())]);
        assert!(own("https://example.org/", "http://127.0.0.1:8100").ready());
        assert!(!own("https://example.org", "").ready());
        assert!(!own("", "https://api.example.org").ready());
        for bad in ["http://example.org", "http://127.0.0.1.example.org", "http://localhost@example.org", "https://a@b.org", "https://", "ftp://a.org", "http://localhost:x"] { assert!(!allowed(bad), "{bad}"); }
        assert_eq!(listenbrainz_api(&own("https://example.org/", "https://api.example.org/")), "https://api.example.org/1/user/u/playing-now");
    }

    #[test]
    fn addresses_hold_the_name_and_the_key_only() {
        let s = with(&[("username", "a&b c".into()), ("apiKey", "k/1".into())]);
        assert_eq!(lastfm_api(&s), "https://ws.audioscrobbler.com/2.0/?method=user.getrecenttracks&api_key=k%2F1&user=a%26b%20c&limit=1&format=json");
        assert_eq!(lastfm_page(&s), None, "no Last.fm name");
        assert_eq!(lastfm_page(&with(&[("username", "some-one_1".into())])).as_deref(), Some("https://www.last.fm/user/some-one_1/partial/recenttracks"));
        assert_eq!(listenbrainz_api(&with(&[("username", "a/../b".into()), ("scrobblerBackend", "listenbrainz".into())])), "https://api.listenbrainz.org/1/user/a%2F..%2Fb/playing-now");
        assert!(key_refused(429, "") && key_refused(403, "x") && key_refused(403, r#"{"error":10}"#));
        assert!(!key_refused(403, r#"{"error":17}"#) && !key_refused(200, "{}") && !key_refused(500, ""));
    }

    #[test]
    fn waits_longer_after_each_error() {
        assert_eq!([1, 2, 3, 5, 6, 99].map(|n| wait_after(n, None)), [16, 32, 64, 256, 300, 300]);
        assert_eq!((wait_after(1, Some(90)), wait_after(6, Some(5)), wait_after(1, Some(u64::MAX))), (90, 300, 3600));
    }

    #[test]
    fn reads_lastfms_api() {
        let body = r##"{"recenttracks":{"track":[{"name":"A Song","url":"https://www.last.fm/music/x/_/y","artist":{"#text":"AC/DC"},"album":{"#text":"One Two"},
            "image":[{"size":"small","#text":"https://p.test/s"},{"size":"large","#text":"https://p.test/l"}],"@attr":{"nowplaying":"true"}},{"name":"Before"}]}}"##;
        let t = from_lastfm_api("https://www.last.fm", body).unwrap().unwrap();
        assert!(t.name == "A Song" && t.artist == "AC/DC" && t.album == "One Two");
        assert_eq!(t.artist_url.as_deref(), Some("https://www.last.fm/music/AC%2FDC"));
        assert_eq!(t.album_url.as_deref(), Some("https://www.last.fm/music/AC%2FDC/One%20Two"));
        assert_eq!(t.image_url.as_deref(), Some("https://p.test/l"));
        assert!(from_lastfm_api("", r#"{"recenttracks":{"track":[{"name":"Before"}]}}"#).unwrap().is_none());
        assert!(from_lastfm_api("", r#"{"recenttracks":{"track":[]}}"#).unwrap().is_none());
        assert!(from_lastfm_api("", r#"{"error":17,"message":"no"}"#).is_err() && from_lastfm_api("", "<html>").is_err());
    }

    const PAGE: &str = r#"<!-- <table class="chartlist"> --><p>1 < 2</p><table class="chartlist chartlist--with-image"><tbody>
        <tr class="chartlist-row chartlist-row--now-scrobbling js-x" data-a='{"b":">"}'>
        <td><a href="/music/Some+Band/Record" class="cover-art"><img src="https://pics.test/i/u/64s/abc.jpg" alt="Rock &amp; &quot;Roll&quot;" loading=lazy /></a></td>
        <td class="chartlist-name"><a href="/music/Some+Band/_/It&#39;s" title="It&#x27;s &lt;3 é">x</a></td>
        <td class="chartlist-artist"><a href="/music/Some+Band" title="Some Band">Some Band</a></td></tr>
        <tr class="chartlist-row"><td class="chartlist-name"><a href="/b" title="Before">Before</a></td></tr></tbody></table>"#;

    #[test]
    fn reads_lastfms_page() {
        let site = "https://www.last.fm";
        let t = from_lastfm_page(site, PAGE).unwrap().unwrap();
        assert!(t.name == "It's <3 é" && t.artist == "Some Band" && t.album == "Rock & \"Roll\"");
        assert_eq!(t.track_url.as_deref(), Some("https://www.last.fm/music/Some+Band/_/It's"));
        assert_eq!(t.album_url.as_deref(), Some("https://www.last.fm/music/Some+Band/Record"));
        assert_eq!(t.image_url.as_deref(), Some("https://pics.test/i/u/174s/abc.jpg"));
        assert!(from_lastfm_page(site, &PAGE.replace("--now-scrobbling", "")).unwrap().is_none());
        assert!(from_lastfm_page(site, "<html>busy</html>").is_err());
        assert!(from_lastfm_page(site, &PAGE.replace("chartlist-artist", "other")).is_err());
        // Cut off anywhere, it only fails.
        for (i, _) in PAGE.char_indices() { let _ = from_lastfm_page(site, &PAGE[..i]); }
    }

    fn id(n: u8) -> String { format!("0000000{n}-0000-0000-0000-000000000000") }
    fn listen(info: Value) -> (Track, Wanted) {
        let body = json!({"payload": {"listens": [{"playing_now": true, "track_metadata": {"track_name": "Song (Live)", "artist_name": "A \"B\"", "release_name": "Record", "additional_info": info}}]}});
        from_listenbrainz("https://lb.test", &body.to_string()).unwrap().unwrap()
    }

    #[test]
    fn reads_listenbrainz() {
        let (t, w) = listen(json!({"recording_mbid": id(1), "release_mbid": id(2), "release_group_mbid": id(3), "artist_mbids": [id(4)], "music_service_name": "Tunes"}));
        assert!(t.name == "Song (Live)" && t.album == "Record" && t.service.as_deref() == Some("Tunes"));
        assert_eq!(t.track_url, Some(format!("https://lb.test/track/{}", id(1))));
        assert_eq!(t.album_url, Some(format!("https://lb.test/release/{}", id(2))));
        assert_eq!(t.artist_url, Some(format!("https://lb.test/artist/{}", id(4))));
        assert!(w.queries.is_empty(), "its ids are known: no search");
        assert_eq!(cover_paths(&w.release, &w.group), [format!("/release/{}", id(2)), format!("/release-group/{}", id(3))]);
        let (t, w) = listen(json!({"origin_url": "https://www.youtube.com/watch?v=ab_C-1&t=3", "submission_client": "Client", "recording_mbid": "../x", "isrc": "XX1"}));
        assert_eq!(t.image_url.as_deref(), Some("https://i.ytimg.com/vi/ab_C-1/maxresdefault.jpg"));
        assert!(t.track_url.is_none() && t.service.as_deref() == Some("Client"));
        assert_eq!(w.queries, ["isrc:XX1", r#"artist:"A \"B\"" AND recording:"Song \(Live\)" AND release:"Record""#]);
        assert_eq!(musicbrainz(MUSICBRAINZ, &w.queries[0]), "https://musicbrainz.org/ws/2/recording/?fmt=json&limit=1&query=isrc%3AXX1");
        assert_eq!(youtube_picture("https://youtu.be/xyz?si=1").as_deref(), Some("https://i.ytimg.com/vi/xyz/maxresdefault.jpg"));
        assert_eq!(youtube_picture("https://example.org/watch?v=xyz"), None);
        assert!(from_listenbrainz("", r#"{"payload":{"listens":[]}}"#).unwrap().is_none());
        assert!(from_listenbrainz("", "no").is_err());
    }

    #[test]
    fn musicbrainz_completes_a_song() {
        let (mut t, w) = listen(json!({}));
        let release = |n: u8, title: &str| json!({"id": id(n), "title": title, "release-group": {"id": id(n + 1)}});
        let body = |releases: Value| json!({"recordings": [{"id": id(1), "artist-credit": [{"artist": {"id": id(2)}}], "releases": releases}]}).to_string();
        let found = from_musicbrainz(&body(json!([release(3, "Other"), release(5, "Record")])), &w).unwrap().unwrap();
        assert_eq!((found.release.clone(), found.group.clone()), (Some(id(5)), Some(id(6))), "the one with the name that plays");
        found.complete("https://lb.test", &w, &mut t);
        assert_eq!((t.track_url, t.artist_url, t.album_url), (Some(format!("https://lb.test/track/{}/", id(1))), Some(format!("https://lb.test/artist/{}/", id(2))), Some(format!("https://lb.test/release/{}/", id(5)))));
        let (mut t, w) = listen(json!({"release_name": "Named"}));
        from_musicbrainz(&body(json!([release(3, "Other")])), &w).unwrap().unwrap().complete("", &w, &mut t);
        assert!(t.album == "Named");
        assert!(from_musicbrainz(r#"{"recordings":[]}"#, &w).unwrap().is_none() && from_musicbrainz("busy", &w).is_err());
    }

    #[test]
    fn covers() {
        assert_eq!(from_covers(r#"{"images":[{"thumbnails":{"large":"http://p.test/1-500.jpg"}}]}"#), Ok(Some("http://p.test/1-500.jpg".into())));
        assert!(from_covers(r#"{"images":[]}"#) == Ok(None) && from_covers("<").is_err());
        for good in ["https://archive.org/download/x", "https://dn1.ca.archive.org/0/x", "https://coverartarchive.org/release/x"] { assert!(is_archive(good), "{good}"); }
        for bad in ["http://archive.org/x", "https://archive.org.example.org/", "https://notarchive.org/", "https://example.org/.archive.org", "https://a@b.archive.org/", "https://example.org\\.archive.org/"] { assert!(!is_archive(bad), "{bad}"); }
    }

    #[test]
    fn other_activities_hide_it_as_in_vencord() {
        let me = Some(APP);
        let sessions = json!([{"activities": [{"type": 4}, {"type": 2, "application_id": APP.to_string()}]}, {"activities": [{"type": 2}]}, {}]);
        assert_eq!(others(&sessions), [(None, 4), (me, 2), (None, 2)]);
        let default = with(&[]);
        assert!(hidden(&default, &[(None, 2)]) && !hidden(&default, &[(me, 2), (None, 4), (Some(5), 0)]));
        let any = with(&[("hideWithActivity", true.into()), ("hideWithSpotify", false.into())]);
        assert!(hidden(&any, &[(Some(5), 0)]) && hidden(&any, &[(None, 2)]) && !hidden(&any, &[(me, 0), (None, 4)]));
        assert!(!hidden(&with(&[("hideWithSpotify", false.into())]), &[(None, 2)]));
    }

    #[test]
    fn the_status_is_vencords() {
        assert_eq!(activity(&with(&[]), &song()), json!({
            "application_id": "1108588077900898414", "name": "some music", "details": "Song", "state": "Band", "type": 0, "status_display_type": 1, "instance": true,
            "details_url": "https://a.test/t", "state_url": "https://a.test/a",
            "assets": {"large_image": "https://a.test/p.png", "large_text": "Record", "large_url": "https://a.test/r", "small_image": "lastfm-small", "small_text": "lastfm"},
        }));
        let s = with(&[("scrobblerBackend", "listenbrainz".into()), ("username", "u".into()), ("shareUsername", true.into()), ("clickableLinks", false.into()), ("useListeningStatus", true.into()), ("showAlbumCover", false.into()), ("statusDisplayType", "track".into())]);
        assert_eq!(activity(&s, &song()), json!({
            "application_id": "1108588077900898414", "name": "some music", "details": "Song", "state": "Band", "type": 2, "status_display_type": 2, "instance": true,
            "assets": {"large_image": "listenbrainz-large", "large_text": "Record"},
            "buttons": [{"label": "ListenBrainz Profile", "url": "https://listenbrainz.org/user/u"}],
        }));
    }

    #[test]
    fn pictures() {
        let assets = |pairs: &[(&str, Value)], t: &Track| activity(&with(pairs), t)["assets"].clone();
        let none = Track { image_url: Some(format!("https://p.test/{NO_PICTURE}.png")), album: String::new(), ..song() };
        assert_eq!(assets(&[], &none), json!({"large_image": "lastfm-large"}));
        assert_eq!(assets(&[("missingArt", "placeholder".into())], &none), json!({"large_image": "placeholder", "small_image": "lastfm-small", "small_text": "lastfm"}));
        assert_eq!(assets(&[("showLogo", false.into())], &song()), json!({"large_image": "https://a.test/p.png", "large_text": "Record", "large_url": "https://a.test/r"}));
    }

    #[test]
    fn names() {
        let name = |format: &str, t: &Track| activity(&with(&[("nameFormat", format.into()), ("statusName", "{title} by {artist} on {album}".into())]), t)["name"].clone();
        let (full, bare) = (Track { service: Some("Tunes".into()), ..song() }, Track { album: String::new(), ..song() });
        for (format, want) in [("status-name", "Song by Band on Record"), ("service-name", "Tunes"), ("artist-first", "Band - Song"), ("song-first", "Song - Band"), ("artist", "Band"), ("song", "Song"), ("album", "Record")] { assert_eq!(name(format, &full), want); }
        assert_eq!((name("album", &bare), name("service-name", &bare)), ("Song by Band on ".into(), "Song by Band on ".into()));
    }

    #[test]
    fn texts_fit_what_discord_takes() {
        let t = Track { name: "7".into(), artist: "é".repeat(200), album: "X".into(), track_url: Some(format!("https://a.test/{}", "x".repeat(300))), ..song() };
        let a = activity(&with(&[]), &t);
        assert_eq!((a["details"].as_str().unwrap().chars().count(), a["state"].as_str().unwrap().chars().count(), a["assets"]["large_text"].as_str().unwrap().chars().count()), (2, 128, 2));
        assert!(a.get("details_url").is_none() && a.get("state_url").is_some());
        assert!(activity(&with(&[]), &Track { artist: String::new(), ..song() }).get("state").is_none());
    }

    #[test]
    fn settings_show_for_their_service_and_the_key_is_secret() {
        let p = MusicRichPresence;
        assert!(p.options().iter().all(|o| p.live_option(o.key) && p.option_secret(o.key) == (o.key == "apiKey")));
        assert_eq!(p.option_shown_when("apiKey"), Some(("scrobblerBackend", &["lastfm"][..])));
        assert_eq!(p.option_shown_when("instanceBaseURL"), Some(("scrobblerBackend", &["listenbrainz-compatible"][..])));
        assert_eq!(p.option_shown_when("username"), None);
    }
}
