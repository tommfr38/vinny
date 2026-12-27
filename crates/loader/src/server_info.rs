//! ServerInfo: what Discord knows of a server and of the friends, blocked and ignored people in
//! it, and the "Server Info" lines in the server's menus. The window is `server_info_dialog.rs`.
//!
//! Stable 2.0.102170; research, guesses and every difference from Vencord:
//! `vault/Research/Server Plugins - Server Info.md`.
//!
//! Everything is read on a thread of Vinny's own, under the cache's lock. D15: names, ids and
//! texts are never logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use vinny::core::{MenuKind, MenuSubject};
use vinny::plugins::view_icons::Picture;
use vinny_hook::inline::safe_read;

use crate::cached_messages::cache_of;
use crate::emoji_facts::{shared_text, ChannelOf, Location, Locked, PermissionsIn, CHANNEL, CHANNELS, LOCK, PERMISSIONS, UNLOCK};
use crate::menus::{icons, HeaderLine, Line, Place, Rich};
use crate::message_row::{f, Range};
use crate::name_facts::{name, DISPLAY_NAME, MEMBER, SERVER_NICK, USERNAME};
use crate::overlay::word;
use crate::platform_status::RECORD;
use crate::raw_data::{self, Json, Of};
use crate::who_reacted::USER;

/// (&client, server, ids, how many): has the gateway send these members of any of the account's
/// servers. Those Discord has, has just asked for or was just refused are left out. No lock may be held.
const REQUEST: Range = (0xbc105c8, 0xbc107c0, 0x8fbd8657c861e3df);
/// (&client, ids, how many): fetches these users, unless Discord has them or is at it. No lock may be held.
const FETCH: Range = (0xbb7b380, 0xbb7b708, 0x8a83489324284f79);
/// Relied on: Discord's own reader of an activity's texts, and of its type; for `REQUEST` whom it
/// asks for (two readers, two builders, and what was asked already) and the retries; for `FETCH`
/// its task and what that awaits.
pub(crate) const RELIED: [Range; 10] = [(0xe872680, 0xe872a70, 0xba51158094d702fa),
    (0xb82c558, 0xb82c6f8, 0xf71b8044ec1f5e5a), (0xe0a7638, 0xe0a794c, 0xd03a8db0f4021cb6), (0xb8725a0, 0xb872820, 0x5aaa4f7d7fa16d82),
    (0xbede1c8, 0xbede49c, 0xd0620581470b1fab), (0xe0a74b4, 0xe0a7638, 0x2551cfe922f58529), (0xe1c5320, 0xe1c559c, 0x6b8e828791720e2b),
    (0xbcddfbc, 0xbcde0e0, 0x84ed37fc5d6d2171), (0xba47040, 0xba476ec, 0x9ba6880ef066b162), (0xba46a90, 0xba47040, 0x5a653ff68ca4fb9f)];
pub(crate) const CALLED: [Range; 9] = [LOCK, UNLOCK, CHANNEL, PERMISSIONS, USER, MEMBER, RECORD, REQUEST, FETCH];
/// The gateway takes no more members in one request.
const AT_ONCE: usize = 100;

const USERS: u64 = 0x3a90;
/// The account's own user, who isn't among the users: 2 is none, and its id.
const ME: u64 = 0x3870;
const ME_ID: u64 = 0x3898;
/// In the channels: the records (pointer, count); in a record, its id, server and type.
const RECORDS: u64 = 0x28;
const CHANNEL_SIZE: u64 = 0xc0;
const CHANNEL_ID: usize = 0x58;
const CHANNEL_TYPE: usize = 0xbc;
const THREADS: [u16; 3] = [10, 11, 12];
const VIEW_CHANNEL: u64 = 1 << 10;
const MOST_CHANNELS: u64 = 1 << 17;
/// In a presence record: the activities (pointer, count) and the status.
const STATUS: u64 = 0x15;
const ACTIVITY_SIZE: u64 = 0x190;
/// The activities start after their `Arc`'s two counters.
const COUNTERS: u64 = 0x10;
const MOST_ACTIVITIES: u64 = 64;
const LONGEST: u64 = 1024;

static HERE: Location = Location::of(b"vinny/server_info.rs\0");
static ON: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);

pub(crate) fn on() -> bool { ON.load(Ordering::Relaxed) }

const ID: &str = "vc-server-info";
const LABEL: &str = "Server Info";

/// The plugin's switch. From any thread.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    crate::menus::set_header_line(HeaderLine { id: ID, label: LABEL, icon: icons::INFO, act: crate::server_info_dialog::open, ready }, on);
    if !on { crate::server_info_dialog::switched_off(); }
}

fn ready() -> bool { READY.load(Ordering::Relaxed) && raw_data::ready() }

/// The line for a server's right-click menu, which has no icon there.
pub(crate) fn lines(s: &MenuSubject) -> Option<(Place, Vec<Line>)> {
    if !on() || !ready() || s.kind != MenuKind::Guild { return None; }
    let server = s.guild_id?;
    let act = Rc::new(move |window, app| crate::server_info_dialog::open(server, window, app));
    Some((Place::GroupOf("privacy"), vec![Line::Rich(Rich { id: ID, label: LABEL.into(), icon: None, act })]))
}

/// An event of Discord's gateway: members may have come that the window waits for.
pub fn seen(event: &str) { if on() && event == "GUILD_MEMBERS_CHUNK" { crate::server_info_dialog::members_came(); } }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::cached_messages::found() { return Err("Discord's cache can't be read".into()); }
    let all: Vec<Range> = CALLED.into_iter().chain(RELIED).chain(crate::server_info_dialog::RANGES).collect();
    crate::message_row::prepare(m, slide, &all)?;
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

// ------------------------------------------------------------------ the server

/// The first tab, in Vencord's words.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Info {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<Picture>,
    pub banner: Option<Picture>,
    pub owner: Option<u64>,
    /// In ms.
    pub created: u64,
    pub joined: Option<u64>,
    pub vanity: Option<String>,
    pub locale: String,
    pub verification: &'static str,
    pub boosts: String,
    pub channels: String,
    pub roles: String,
}

fn value(j: &Json, key: &str) -> Option<String> {
    match j.get(key)? { Json::Text(t) | Json::Plain(t) if !t.is_empty() && t != "null" => Some(t.clone()), _ => None }
}

/// What Discord's JSON of a server says. `channels`: how many of its channels you can see.
fn info(server: u64, j: &Json, channels: usize) -> Info {
    let p = j.get("properties").unwrap_or(j);
    let number = |key: &str| value(p, key).and_then(|v| v.parse::<u64>().ok());
    let roles = match j.get("roles") { Some(Json::List(l)) => l.len(), Some(Json::Map(m)) => m.len(), _ => 1 };
    Info {
        name: value(p, "name").unwrap_or_default(),
        description: value(p, "description"),
        icon: value(p, "icon").map(|hash| Picture::ServerIcon { server, hash }),
        banner: value(p, "banner").map(|hash| Picture::ServerBanner { server, hash }),
        owner: number("owner_id"),
        created: (server >> 22) + 1_420_070_400_000,
        joined: value(j, "joined_at_ms").and_then(|v| v.parse().ok()).filter(|ms| *ms != 0),
        vanity: value(p, "vanity_url_code"),
        locale: value(p, "preferred_locale").unwrap_or("-".into()),
        verification: number("verification_level").and_then(|n| ["None", "Low", "Medium", "High", "Highest"].get(n as usize)).copied().unwrap_or("?"),
        boosts: format!("{} (Level {})", number("premium_subscription_count").unwrap_or(0), number("premium_tier").unwrap_or(0)),
        channels: if channels == 0 { "?".into() } else { channels.to_string() },
        // Without @everyone.
        roles: roles.saturating_sub(1).to_string(),
    }
}

/// The letters shown for a server without an icon: Discord's `getGuildAcronym`.
pub(crate) fn acronym(name: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (mut out, mut inside) = (String::new(), false);
    for c in name.replace("'s ", " ").chars() {
        if !(word(c) && inside || c.is_whitespace()) { out.push(c); }
        inside = word(c);
    }
    out
}

/// Runs `then` with the locked cache of `account`'s client. On Vinny's own thread.
fn with_cache<R>(account: u64, then: impl FnOnce(u64) -> R) -> Option<R> {
    crate::forget::with_client(account, 0, |client| unsafe {
        // SAFETY: checked by `install`; the client is alive while this runs.
        let locked = Locked::new(f(LOCK), f(UNLOCK), cache_of(client as u64)?, &HERE);
        Some(then(locked.cache()))
    })?
}

/// The server's channels you can see, categories too.
unsafe fn channels(cache: u64, server: u64) -> Option<usize> {
    let (at, count) = (word(cache + CHANNELS + RECORDS)?, word(cache + CHANNELS + RECORDS + 8)?);
    if count > MOST_CHANNELS { return None; }
    let mut seen = 0;
    for i in 0..count {
        let record = at + i * CHANNEL_SIZE;
        let b = safe_read(record, CHANNEL_SIZE as usize)?;
        let n = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        if n(0) != 1 || n(8) != server || THREADS.contains(&u16::from_le_bytes([b[CHANNEL_TYPE], b[CHANNEL_TYPE + 1]])) { continue; }
        let id = n(CHANNEL_ID);
        if f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &id) == record && f::<PermissionsIn>(PERMISSIONS)(cache, id) & VIEW_CHANNEL != 0 { seen += 1; }
    }
    Some(seen)
}

pub(crate) fn read(server: u64, account: u64) -> Option<Info> {
    let json = raw_data::read(&Of::Guild(server), Some(account))?;
    let channels = with_cache(account, |cache| unsafe { channels(cache, server) }).flatten().unwrap_or(0);
    Some(info(server, &json, channels))
}

// ------------------------------------------------------------------ its people

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Person {
    pub id: u64,
    pub name: String,
    pub username: String,
    pub nick: Option<String>,
    pub status: Status,
    pub activity: Option<String>,
    pub avatar: Option<Picture>,
    pub in_server: Option<Picture>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status { Online, Idle, Dnd, Offline, Streaming }

#[derive(Clone, Debug, Default, PartialEq)]
struct Activity { kind: u8, name: String, state: Option<String>, details: Option<String>, shows: u8 }

/// What somebody is doing, as Discord's lists say it: a custom status goes before the rest.
fn doing(all: &[Activity]) -> Option<String> {
    if let Some(state) = all.iter().find(|a| a.kind == 4).and_then(|a| a.state.clone()) { return Some(state); }
    let a = all.iter().find(|a| a.kind != 4)?;
    let what = match a.shows { 1 => a.state.as_ref(), 2 => a.details.as_ref(), _ => None }.unwrap_or(&a.name);
    Some(match a.kind {
        1 => format!("Streaming {}", a.details.as_ref().unwrap_or(&a.name)),
        2 => format!("Listening to {what}"),
        3 => format!("Watching {what}"),
        5 => format!("Competing in {what}"),
        _ => format!("Playing {what}"),
    })
}

fn status(byte: u8, all: &[Activity]) -> Status {
    match byte {
        0 | 1 | 2 if all.iter().any(|a| a.kind == 1) => Status::Streaming,
        0 => Status::Online, 1 => Status::Idle, 2 => Status::Dnd,
        _ => Status::Offline,
    }
}

/// # Safety
/// `cache` is the locked cache.
unsafe fn activities(record: u64) -> Vec<Activity> {
    let (Some(at), Some(count)) = (word(record), word(record + 8)) else { return vec![] };
    let text = |at: u64| shared_text(word(at)?, word(at + 8)?, LONGEST);
    (0..count.min(MOST_ACTIVITIES)).filter_map(|i| {
        let a = at + COUNTERS + i * ACTIVITY_SIZE;
        let b = safe_read(a + 0x189, 2)?;
        Some(Activity { kind: b[1], shows: b[0], name: text(a + 0x128)?, state: text(a + 0x138), details: text(a + 0x148) })
    }).collect()
}

/// `id` as Discord knows them, with what `member` (0: no record) adds. None: Discord has no user.
unsafe fn known(cache: u64, member: u64, id: u64) -> Option<Person> {
    let user = match f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(cache + USERS, &id) {
        0 if word(cache + ME)? != 2 && word(cache + ME_ID)? == id => cache + ME,
        0 => return None,
        user => user,
    };
    let username = name(user + USERNAME)?;
    let presence = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(RECORD)(cache, id);
    let doings = if presence == 0 { vec![] } else { activities(presence) };
    let byte = if presence == 0 { None } else { safe_read(presence + STATUS, 1) };
    let status = status(byte.map_or(u8::MAX, |b| b[0]), &doings);
    let activity = if status == Status::Offline { None } else { doing(&doings) };
    let nick = if member == 0 { None } else { name(member + SERVER_NICK) };
    Some(Person { id, name: name(user + DISPLAY_NAME).unwrap_or_else(|| username.clone()), username, nick, status, activity, avatar: None, in_server: None })
}

unsafe fn member(cache: u64, server: u64, id: u64) -> u64 { f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(MEMBER)(cache, server, id) }

/// Adds their pictures. Not under the cache's lock: this takes it again.
fn with_pictures(p: &mut Person, server: u64) {
    if let Some(of) = crate::view_icons::person(p.id, Some(server)) { (p.avatar, p.in_server) = (Some(of.avatar), of.in_server); }
}

/// Those of `ids` who are members of `server`, by name, and those Discord doesn't know as such.
pub(crate) fn members(server: u64, account: u64, ids: &HashSet<u64>) -> Option<(Vec<Person>, Vec<u64>)> {
    let (mut found, mut missing) = with_cache(account, |cache| unsafe {
        let (mut found, mut missing) = (vec![], vec![]);
        for &id in ids {
            let member = member(cache, server, id);
            match if member == 0 { None } else { known(cache, member, id) } { Some(p) => found.push(p), None => missing.push(id) }
        }
        (found, missing)
    })?;
    for p in &mut found { with_pictures(p, server); }
    found.sort_by_cached_key(|p| (p.name.to_lowercase(), p.id));
    missing.sort_unstable();
    Some((found, missing))
}

/// One user, whether or not Discord knows them as a member of `server`, and whether it does.
pub(crate) fn user(server: u64, account: u64, id: u64) -> Option<(Option<Person>, bool)> {
    let (mut found, is_member) = with_cache(account, |cache| unsafe {
        let member = member(cache, server, id);
        (known(cache, member, id), member != 0)
    })?;
    if let Some(p) = &mut found { with_pictures(p, server); }
    Some((found, is_member))
}

/// Has Discord get the members `ids` of `server`; none: does nothing. `view`, or 1 if that was 0 and
/// they were asked for. On its UI thread, outside a draw.
pub(crate) unsafe fn need(view: u64, account: u64, server: u64, ids: &[u64]) -> u64 {
    if !ready() || ids.is_empty() { return view; }
    crate::forget::with_client(account, 0, |client| {
        for some in ids.chunks(AT_ONCE) { f::<unsafe extern "C-unwind" fn(*const u64, u64, *const u64, usize)>(REQUEST)(client, server, some.as_ptr(), some.len()); }
        view.max(1)
    }).unwrap_or(view)
}

/// The server `channel` is in. None: a DM, or not loaded. On Vinny's own thread.
pub(crate) fn server_of(account: u64, channel: u64) -> Option<u64> {
    if !ready() { return None; }
    with_cache(account, |cache| unsafe {
        let record = f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &channel);
        if record == 0 || word(record)? != 1 { return None; }
        word(record + 8)
    })?
}

/// Has Discord fetch the user `id`. On its UI thread, outside a draw.
pub(crate) unsafe fn fetch(account: u64, id: u64) {
    if !ready() { return; }
    crate::forget::with_client(account, 0, |client| f::<unsafe extern "C-unwind" fn(*const u64, *const u64, usize)>(FETCH)(client, &id, 1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_servers_facts_in_vencords_words() {
        let j: Json = serde_json::from_str(r#"{"properties":{"name":"Rusty","owner_id":"5","verification_level":2,"premium_tier":1,"premium_subscription_count":3,"icon":"ab","vanity_url_code":null,"preferred_locale":"en-US"},"roles":[{},{},{}],"joined_at_ms":1500000000000}"#).unwrap();
        let i = info(175928847299117063, &j, 7);
        assert_eq!((i.name.as_str(), i.owner, i.created / 1000, i.joined), ("Rusty", Some(5), 1462015105, Some(1500000000000)));
        assert_eq!((i.verification, i.boosts.as_str(), i.channels.as_str(), i.roles.as_str(), i.locale.as_str()), ("Medium", "3 (Level 1)", "7", "2", "en-US"));
        assert!(i.vanity.is_none() && i.banner.is_none() && i.description.is_none() && i.icon.is_some());
        let i = info(1, &serde_json::from_str("{}").unwrap(), 0);
        assert_eq!((i.verification, i.boosts.as_str(), i.channels.as_str(), i.roles.as_str(), i.locale.as_str()), ("?", "0 (Level 0)", "?", "0", "-"));
    }

    #[test]
    fn acronyms_are_discords() {
        for (name, short) in [("Rust Users", "RU"), ("Bob's Den", "BD"), ("a-b c_d", "a-bc"), ("Hi!", "H!"), ("", "")] { assert_eq!(acronym(name), short, "{name}"); }
    }

    #[test]
    fn a_custom_status_goes_first() {
        let a = |kind, name: &str, state: Option<&str>| Activity { kind, name: name.into(), state: state.map(Into::into), ..Activity::default() };
        assert_eq!(doing(&[a(0, "Chess", None), a(4, "Custom Status", Some("hello"))]).as_deref(), Some("hello"));
        assert_eq!(doing(&[a(2, "Spotify", Some("x"))]).as_deref(), Some("Listening to Spotify"));
        assert_eq!(doing(&[Activity { shows: 1, ..a(2, "Spotify", Some("x")) }]).as_deref(), Some("Listening to x"));
        assert_eq!(doing(&[]), None);
        assert_eq!((status(0, &[a(1, "T", None)]), status(4, &[]), status(1, &[])), (Status::Streaming, Status::Offline, Status::Idle));
    }
}
