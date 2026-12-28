//! What ViewRaw shows: a message, channel, server, user, role or profile as Discord itself
//! writes it to JSON, from its cache.
//!
//! Stable 2.0.102170; evidence, layouts and what each lacks: `vault/Research/Menu Plugins - Raw.md`.
//! Nothing here knows a record's fields. Discord's own serializers write them: the one that sends
//! a channel on ([`CHANNEL_JSON`], a message's is in `cached_messages.rs`), and those that keep
//! users, servers and profiles on disk. A server's comes from the copy Discord makes for its disk,
//! which leaves emoji and stickers out: Vinny shows no list then, not an empty one. A role is
//! taken from its server's.
//!
//! The cache's lock is taken for each read and given back before anything is parsed. Discord ends
//! itself if a thread takes it twice, so [`read`] is only called on a thread of Vinny's own.
//! Only what is missing is logged, never what is read (D15).

#![allow(unsafe_op_in_unsafe_fn)]

use std::cmp::Ordering as Order;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use vinny_hook::inline::safe_read;

use crate::cached_messages::{cache_of, CHANNELS, FREE, FREE_ERROR, LONGEST};
use crate::emoji_facts::{servers, Location, Locked, CHANNEL, LOCK, SERVER_SIZE, UNLOCK};
#[cfg(test)]
use crate::emoji_facts::LOCKED;
use crate::message_row::f;
use crate::overlay::word;
use crate::who_reacted::USER;

type Range = (u64, u64, u64);

/// `(&mut out, &Channel)`: a `String` with its JSON, or -1 and a boxed error. Threads and group DMs too.
const CHANNEL_JSON: Range = (0xb9e0e2c, 0xb9e0efc, 0xa525d0a5e19217cc);
/// `(&record, &mut Serializer) -> boxed error, or 0`: serde_json's, of a user and of a profile.
const USER_JSON: Range = (0xe6b2884, 0xe6b2ba4, 0x6ff9c9c05bc40d26);
const PROFILE_JSON: Range = (0xe671ef8, 0xe67226c, 0x6b4e23e564e765fd);
/// `(&server's record) -> its copy for the disk`, through x8; that copy's serializer; and its drop.
const SERVER_COPY: Range = (0xcace3b4, 0xcaceee4, 0x99f68b5655cd2ff4);
const SERVER_JSON: Range = (0xca88478, 0xca8862c, 0x7aa691a2f73d017c);
const SERVER_DROP: Range = (0xcb10420, 0xcb1098c, 0xf59b8431d69bc885);

const ALL: [Range; 12] = [LOCK, UNLOCK, CHANNEL, USER, FREE, FREE_ERROR, CHANNEL_JSON, USER_JSON, PROFILE_JSON, SERVER_COPY, SERVER_JSON, SERVER_DROP];

/// Relied on, not called: Discord writing a cached channel; how it walks its profiles (keys beside
/// values) and copies one to disk; its loop over a server's roles; and its own use of the server's three.
const WITNESSES: [Range; 10] = [
    (0xb8b95ac, 0xb8b9af0, 0xa5269f5425c4ec98),
    (0xcb6e3d8, 0xcb6e5ec, 0xcef33c9762e7e500),
    (0xe1bc504, 0xe1bc51c, 0x693e7993b8a540fa),
    (0xb7e8b60, 0xb7e8d04, 0x45bc7fd5f0a718a9),
    (0xcab7808, 0xcab7940, 0x9aa9bd0716d1dc25),
    (0xcb02024, 0xcb02c20, 0xe9ae443b878b8942),
    (0x6b8b1bc, 0x6b8b1ec, 0x55596a873b13411d),
    (0x5c92ea8, 0x5c92f18, 0x6190a058653128bb),
    (0xcae8884, 0xcae8b60, 0x5e2c456925fa2236),
    (0xcb64920, 0xcb64cdc, 0xdbd428f1a03a32ae),
];

const USERS: u64 = 0x3a90;
/// A user's id, in its record.
const USER_ID: u64 = 0x28;
/// The profiles: a list of keys (pointer, count) and one of records, the same place in both.
pub(crate) const PROFILES: u64 = 0xb040;
const PROFILE_KEYS: u64 = 0x78;
const PROFILE_RECORDS: u64 = 0xd0;
/// A key: the user, then whether it is a server's profile ([`EMPTY`]: no profile here), and the server.
const PROFILE_KEY: u64 = 0x18;
const PROFILE_RECORD: u64 = 0x4a8;
const EMPTY: u64 = 2;
const MOST_PROFILES: u64 = 1 << 16;
/// A server's roles: a pointer in its record to a hash table, 0x10 bytes in; an entry starts with the role's id.
const ROLES: u64 = 0x2e0;
const ROLE_SIZE: u64 = 0x98;
const MOST_ROLES: u64 = 1 << 12;
/// The disk copy's size.
const COPY_SIZE: usize = 0x270;

static HERE: Location = Location::of(b"vinny/raw_data.rs\0");
static READY: AtomicBool = AtomicBool::new(false);
pub fn ready() -> bool { READY.load(Ordering::Relaxed) }

/// What to show.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    /// `channel`: where it is, if that is known.
    Message { channel: Option<u64>, id: u64 },
    Channel(u64),
    Guild(u64),
    User(u64),
    /// The profile in that server, else the user's own.
    Profile { user: u64, server: Option<u64> },
    /// Of whichever server has it: no two have the same.
    Role(u64),
    /// The server that has this role.
    ServerOfRole(u64),
}

impl Of {
    /// Vencord's name for it.
    pub fn name(&self) -> &'static str {
        match self { Of::Message { .. } => "Message", Of::Channel(_) => "Channel", Of::Guild(_) => "Guild", Of::User(_) => "User", Of::Profile { .. } => "Profile", Of::Role(_) => "Role", Of::ServerOfRole(_) => "Guild" }
    }
}

// ------------------------------------------------------------------ reading

/// It as Discord writes it, from the cache of `account`'s client. The calling thread must not hold
/// the cache's lock. `None`: Discord doesn't have it, or it isn't as Vinny knows it.
pub fn read(of: &Of, account: Option<u64>) -> Option<Json> {
    if !ready() { return None; }
    let near = match of { Of::Message { channel: Some(c), .. } | Of::Channel(c) => *c, _ => 0 };
    let text = crate::forget::with_client(account.unwrap_or(0), near, |client| match of {
        Of::Message { channel, id } => crate::cached_messages::message(client as u64, near, channel.is_none(), *id).map(|m| m.1),
        // SAFETY: Discord's functions, checked by `install`; the lock is this thread's to take.
        _ => unsafe {
            let locked = Locked::new(f(LOCK), f(UNLOCK), cache_of(client as u64)?, &HERE);
            of_record(locked.cache(), of)
        },
    }).flatten().or_else(|| match of {
        // A search result isn't in the cache: the menu open on one keeps it.
        Of::Message { channel, id } => crate::full_search_context::json(*channel, *id),
        _ => None,
    })?;
    let mut json: Json = serde_json::from_str(&text).ok()?;
    match of {
        Of::Guild(_) => unlisted(&mut json),
        Of::Role(id) => json = role_in(json, *id)?,
        _ => {}
    }
    Some(json)
}

/// # Safety
/// `cache` is the locked cache.
unsafe fn of_record(cache: u64, of: &Of) -> Option<String> {
    match *of {
        Of::Channel(id) => {
            let record = f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(CHANNEL)(cache + CHANNELS, &id);
            if record == 0 { return None; }
            let mut out = [u64::MAX, 0, 0];
            f::<unsafe extern "C-unwind" fn(*mut [u64; 3], u64)>(CHANNEL_JSON)(&mut out, record);
            if out[0] == u64::MAX { free_error(out[1]); return None; }
            take(out)
        }
        Of::User(id) => {
            let record = f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(cache + USERS, &id);
            if record == 0 || word(record + USER_ID) != Some(id) { return None; }
            written(USER_JSON, record)
        }
        Of::Profile { user, server } => written(PROFILE_JSON, profile(cache + PROFILES, user, server)?),
        Of::Guild(id) => server(cache, |s, _| s == id),
        Of::Role(id) | Of::ServerOfRole(id) => server(cache, |_, record| has_role(record, id)),
        Of::Message { .. } => None,
    }
}

/// The first server `is` says yes to (its id, its record).
unsafe fn server(cache: u64, is: impl Fn(u64, u64) -> bool) -> Option<String> {
    let record = servers(cache).ok()?.into_iter().map(|s| (s.id, s.end - SERVER_SIZE + 8)).find(|&(id, record)| is(id, record))?.1;
    #[repr(C, align(16))]
    struct Copy([u8; COPY_SIZE]);
    let mut copy = f::<unsafe extern "C-unwind" fn(u64) -> Copy>(SERVER_COPY)(record);
    let text = written(SERVER_JSON, copy.0.as_ptr() as u64);
    f::<unsafe extern "C-unwind" fn(*mut u8)>(SERVER_DROP)(copy.0.as_mut_ptr());
    text
}

/// What one of Discord's serializers writes of `record`.
unsafe fn written(with: Range, record: u64) -> Option<String> {
    // An empty `Vec<u8>`: it grows in Discord's memory. A serializer is a pointer to it and a formatter without a size.
    let mut out = [0u64, 1, 0];
    let mut serializer = [&mut out as *mut _ as u64, 0];
    let error = f::<unsafe extern "C-unwind" fn(u64, *mut [u64; 2]) -> u64>(with)(record, &mut serializer);
    let text = take(out);
    if error != 0 { free_error(error); return None; }
    text
}

/// The text of a `String` of Discord's, which is freed.
unsafe fn take(mut out: [u64; 3]) -> Option<String> {
    let [cap, ptr, len] = out;
    let text = (len as usize <= LONGEST).then(|| safe_read(ptr, len as usize)).flatten().and_then(|b| String::from_utf8(b).ok());
    if cap != 0 { f::<unsafe extern "C-unwind" fn(*mut [u64; 3])>(FREE)(&mut out); }
    text.filter(|t| t.starts_with('{') && t.ends_with('}'))
}

unsafe fn free_error(error: u64) { if error != 0 { f::<unsafe extern "C-unwind" fn(u64)>(FREE_ERROR)(error) } }

/// Where the loaded profiles' records are, by user and server (none: the user's own profile).
pub(crate) fn profiles(store: u64) -> Option<HashMap<(u64, Option<u64>), u64>> {
    let [keys, count, records, places] = [PROFILE_KEYS, PROFILE_KEYS + 8, PROFILE_RECORDS, PROFILE_RECORDS + 8].map(|at| word(store + at));
    let count = count.filter(|n| *n <= MOST_PROFILES)?.min(places?);
    if count == 0 { return Some(HashMap::new()); }
    let (keys, records) = (safe_read(keys?, (count * PROFILE_KEY) as usize)?, records?);
    let words = |key: &[u8]| [0, 8, 16].map(|at| u64::from_le_bytes(key[at..at + 8].try_into().unwrap()));
    Some(keys.chunks_exact(PROFILE_KEY as usize).zip(0..).filter_map(|(key, i)| {
        let [user, kind, server] = words(key);
        (kind < EMPTY).then_some(((user, (kind == 1).then_some(server)), records + i * PROFILE_RECORD))
    }).collect())
}

/// Whether there is a profile in a record of [`profiles`].
pub(crate) fn is_profile(record: &u64) -> bool { word(*record).is_some_and(|w| w != EMPTY) }

/// The record of the user's profile in `server`, else of the user's own.
fn profile(store: u64, user: u64, server: Option<u64>) -> Option<u64> {
    let all = profiles(store)?;
    let find = |server| all.get(&(user, server)).copied().filter(is_profile);
    server.and_then(|s| find(Some(s))).or_else(|| find(None))
}

/// Whether a server's record has the role.
fn has_role(record: u64, role: u64) -> bool {
    let roles = || {
        let table = word(record + ROLES)?.checked_add(0x10)?;
        let (control, mask) = (word(table)?, word(table + 8)?);
        let slots = mask.checked_add(1).filter(|n| n.is_power_of_two() && *n <= MOST_ROLES)?;
        // The top bit of a control byte is set where there is no entry. The entries lie before them, the first one last.
        let bytes = safe_read(control, slots as usize)?;
        let entries = control.checked_sub(slots * ROLE_SIZE)?;
        Some((0..slots).zip(bytes).any(|(slot, b)| b & 0x80 == 0 && word(entries + (slots - slot - 1) * ROLE_SIZE) == Some(role)))
    };
    roles().unwrap_or(false)
}

/// The disk copy has no emoji or stickers of the server: an empty list would say it has none.
fn unlisted(server: &mut Json) {
    if let Json::Map(m) = server { m.retain(|(k, v)| !(matches!(k.as_str(), "emojis" | "stickers") && matches!(v, Json::List(l) if l.is_empty()))); }
}

fn role_in(server: Json, role: u64) -> Option<Json> {
    let role = role.to_string();
    let Json::Map(m) = server else { return None };
    let (_, Json::List(roles)) = m.into_iter().find(|(k, _)| k == "roles")? else { return None };
    roles.into_iter().find(|r| match r.get("id") { Some(Json::Text(id)) => *id == role, Some(Json::Plain(id)) => *id == role, _ => false })
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::cached_messages::found() { return Err("Discord's loaded messages can't be read".into()); }
    let all: Vec<Range> = ALL.into_iter().chain(WITNESSES).collect();
    crate::message_row::prepare(m, slide, &all)?;
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

// ------------------------------------------------------------------ JSON

/// JSON in the order it came in (`serde_json`'s own map sorts).
#[derive(Clone, Debug, PartialEq)]
pub enum Json { Plain(String), Text(String), List(Vec<Json>), Map(Vec<(String, Json)>) }

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Json, D::Error> {
        struct Reads;
        impl<'de> Visitor<'de> for Reads {
            type Value = Json;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("JSON") }
            fn visit_unit<E>(self) -> Result<Json, E> { Ok(Json::Plain("null".into())) }
            fn visit_bool<E>(self, v: bool) -> Result<Json, E> { Ok(Json::Plain(v.to_string())) }
            fn visit_i64<E>(self, v: i64) -> Result<Json, E> { Ok(Json::Plain(v.to_string())) }
            fn visit_u64<E>(self, v: u64) -> Result<Json, E> { Ok(Json::Plain(v.to_string())) }
            // As JavaScript writes one: 1, not 1.0.
            fn visit_f64<E>(self, v: f64) -> Result<Json, E> { Ok(Json::Plain(v.to_string())) }
            fn visit_str<E>(self, v: &str) -> Result<Json, E> { Ok(Json::Text(v.into())) }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Json, A::Error> {
                let mut l = vec![];
                while let Some(v) = a.next_element()? { l.push(v); }
                Ok(Json::List(l))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Json, A::Error> {
                let mut m = vec![];
                while let Some(e) = a.next_entry()? { m.push(e); }
                Ok(Json::Map(m))
            }
        }
        d.deserialize_any(Reads)
    }
}

/// Vencord's list, and the same as Discord's JSON would spell them.
const SENSITIVE: [&str; 6] = ["email", "phone", "storeCountry", "personalConnectionId", "store_country", "personal_connection_id"];

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> { match self { Json::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v), _ => None } }

    pub(crate) fn text(&self, key: &str) -> &str { match self.get(key) { Some(Json::Text(t)) => t, _ => "" } }

    /// A message's own text, as "Message Content" shows it.
    pub fn content(&self) -> &str { self.text("content") }

    /// What "Copy Raw" copies: of a forward, the forwarded message's text.
    pub fn copied(&self) -> &str {
        match self.get("message_snapshots") { Some(Json::List(l)) => l.first().and_then(|s| s.get("message")).unwrap_or(self), _ => self }.content()
    }

    /// Takes out what is private to a user: from a user, and from the one a message or profile holds.
    pub fn strip(&mut self) {
        let Json::Map(m) = self else { return };
        m.retain(|(k, _)| !SENSITIVE.contains(&k.as_str()));
        for (k, v) in m { if matches!(k.as_str(), "author" | "user") { v.strip(); } }
    }

    pub fn sort(&mut self) {
        match self {
            Json::List(l) => l.iter_mut().for_each(Json::sort),
            Json::Map(m) => {
                m.iter_mut().for_each(|(_, v)| v.sort());
                m.sort_by(|a, b| locale_compare(&a.0, &b.0));
            }
            _ => {}
        }
    }

    /// `JSON.stringify(…, null, 4)`.
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        let line = |out: &mut String, depth: usize| { out.push('\n'); out.extend(std::iter::repeat_n("    ", depth)); };
        let quoted = |out: &mut String, t: &str| out.push_str(&serde_json::Value::from(t).to_string());
        match self {
            Json::Plain(t) => out.push_str(t),
            Json::Text(t) => quoted(out, t),
            Json::List(l) if l.is_empty() => out.push_str("[]"),
            Json::Map(m) if m.is_empty() => out.push_str("{}"),
            Json::List(l) => {
                out.push('[');
                for (i, v) in l.iter().enumerate() { if i > 0 { out.push(','); } line(out, depth + 1); v.write(out, depth + 1); }
                line(out, depth);
                out.push(']');
            }
            Json::Map(m) => {
                out.push('{');
                for (i, (k, v)) in m.iter().enumerate() {
                    if i > 0 { out.push(','); }
                    line(out, depth + 1);
                    quoted(out, k);
                    out.push_str(": ");
                    v.write(out, depth + 1);
                }
                line(out, depth);
                out.push('}');
            }
        }
    }
}

/// JavaScript's `localeCompare` for keys: signs before digits before letters whatever their case,
/// and only between two that are the same otherwise the small letter first.
/// shortcut: letters outside ASCII go by their code, none of Discord's keys has any.
fn locale_compare(a: &str, b: &str) -> Order {
    let rank = |c: char| (if c.is_alphabetic() { 2 } else if c.is_numeric() { 1 } else { 0 }, c.to_ascii_lowercase());
    a.chars().map(rank).cmp(b.chars().map(rank)).then_with(|| b.cmp(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(t: &str) -> Json { serde_json::from_str(t).unwrap() }

    #[test]
    fn written_as_javascript_writes_it() {
        let j = json(r#"{"b":[1,{"z":null,"a":"q\"\n"}],"a":{},"c":[],"n":1.0,"m":-2.5,"big":1234567890123456789}"#);
        assert_eq!(j.pretty(), "{\n    \"b\": [\n        1,\n        {\n            \"z\": null,\n            \"a\": \"q\\\"\\n\"\n        }\n    ],\n    \"a\": {},\n    \"c\": [],\n    \"n\": 1,\n    \"m\": -2.5,\n    \"big\": 1234567890123456789\n}");
        let mut s = json(r#"{"b":{"d":1,"c":2},"a":[{"y":1,"x":2}]}"#);
        s.sort();
        assert_eq!(s, json(r#"{"a":[{"x":2,"y":1}],"b":{"c":2,"d":1}}"#), "in lists and maps too");
    }

    #[test]
    fn keys_in_locale_order() {
        let mut keys = ["nick", "name_x", "names", "name", "Name", "name2", "id", "_id", "Zeta", "alpha"];
        keys.sort_by(|a, b| locale_compare(a, b));
        assert_eq!(keys, ["_id", "alpha", "id", "name", "Name", "name_x", "name2", "names", "nick", "Zeta"]);
    }

    #[test]
    fn nothing_private_is_left() {
        let mut m = json(r#"{"id":"1","author":{"id":"2","email":"a@b.example","phone":"1","store_country":"X"},"mentions":[]}"#);
        m.strip();
        assert_eq!(m, json(r#"{"id":"1","author":{"id":"2"},"mentions":[]}"#));
        let mut u = json(r#"{"username":"u","personalConnectionId":"3","storeCountry":"X","email":null}"#);
        u.strip();
        assert_eq!(u, json(r#"{"username":"u"}"#));
        let mut p = json(r#"{"user":{"email":"a@b.example","id":"1"},"badges":[]}"#);
        p.strip();
        assert_eq!(p, json(r#"{"user":{"id":"1"},"badges":[]}"#));
    }

    #[test]
    fn a_forwards_text_is_what_is_copied() {
        assert_eq!(json(r#"{"content":"a"}"#).copied(), "a");
        assert_eq!(json(r#"{"content":"a","message_snapshots":[]}"#).copied(), "a");
        assert_eq!(json(r#"{"content":"","message_snapshots":[{"message":{"content":"b"}}]}"#).copied(), "b");
        assert_eq!(json(r#"{"content":"a","message_snapshots":[{"message":{"content":""}}]}"#).copied(), "", "Vencord looks no further");
        assert_eq!(json("[]").copied(), "");
    }

    #[test]
    fn a_role_and_a_server_without_its_emoji() {
        let mut s = json(r#"{"properties":{"id":"9"},"roles":[{"id":"9","name":"x"},{"id":"7","name":"y"}],"emojis":[],"stickers":[{"id":"1"}]}"#);
        assert_eq!(role_in(s.clone(), 7), Some(json(r#"{"id":"7","name":"y"}"#)));
        assert_eq!(role_in(s.clone(), 8), None);
        unlisted(&mut s);
        assert!(s.get("emojis").is_none() && s.get("stickers").is_some() && s.get("roles").is_some());
    }

    #[test]
    fn the_right_profile() {
        let keys: Vec<u64> = [[5, 0, 0], [5, 1, 77], [6, EMPTY, 0], [7, 1, 77], [8, 0, 0]].concat();
        let mut records = vec![0u64; 5 * PROFILE_RECORD as usize / 8];
        records[4 * PROFILE_RECORD as usize / 8] = EMPTY;
        let mut store = vec![0u64; 0x100 / 8];
        (store[PROFILE_KEYS as usize / 8], store[PROFILE_KEYS as usize / 8 + 1]) = (keys.as_ptr() as u64, 5);
        (store[PROFILE_RECORDS as usize / 8], store[PROFILE_RECORDS as usize / 8 + 1]) = (records.as_ptr() as u64, 5);
        let at = |i: u64| Some(records.as_ptr() as u64 + i * PROFILE_RECORD);
        let find = |user, server| profile(store.as_ptr() as u64, user, server);
        assert_eq!((find(5, Some(77)), find(5, None), find(5, Some(78))), (at(1), at(0), at(0)));
        assert_eq!((find(6, None), find(7, None), find(7, Some(77)), find(8, None), find(9, None)), (None, None, at(3), None, None));
        assert_eq!(profile(0x10, 5, None), None);
    }

    #[test]
    fn a_role_by_its_id() {
        let size = ROLE_SIZE as usize / 8;
        let mut table = vec![0u64; 4 * size + 1];
        table[4 * size] = u64::from_le_bytes([0x11, 0xff, 0x12, 0xff, 0xff, 0xff, 0xff, 0xff]);
        (table[3 * size], table[2 * size], table[size]) = (70, 71, 72);
        let roles = [0, 0, &table[4 * size] as *const u64 as u64, 3, 1, 2];
        let mut record = vec![0u64; ROLES as usize / 8 + 1];
        record[ROLES as usize / 8] = roles.as_ptr() as u64;
        let has = |id| has_role(record.as_ptr() as u64, id);
        assert_eq!([70, 71, 72, 73].map(has), [true, false, true, false], "71's slot is empty");
        assert!(!has_role(0x10, 70));
    }

    #[test]
    fn nothing_without_discords_functions() { assert_eq!(read(&Of::User(1 << 40), None), None); }

    /// `cargo test -p vinny-loader -- --ignored`: against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn this_is_the_code_it_relies_on() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in ALL.into_iter().chain(WITNESSES) { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        let t = m.section("__TEXT", "__text").unwrap();
        let word = |off: u64| u32::from_le_bytes(file[(t.offset + m.text_base + off - t.addr) as usize..][..4].try_into().unwrap());
        let calls = |from: u64, to: u64| word(from) >> 26 == 0b100101 && (from as i64 + (((word(from) << 6) as i32) >> 6) as i64 * 4) as u64 == to;
        assert!(calls(0xb8b9890, CHANNEL_JSON.0), "Discord writes a channel with it");
        // The walk over the profiles: a key is 0x18, empty at 2, a record 0x4a8, both lists' places.
        assert_eq!([0xcb6e418, 0xcb6e430, 0xcb6e40c, 0xcb6e450, 0xcb6e45c].map(word),
            [0x9100_6318, 0xf100_091f, 0x5280_0008 | (PROFILE_RECORD as u32) << 5, 0xf940_0288 | (PROFILE_RECORDS as u32 + 8) / 8 << 10, 0xf940_029a | PROFILE_RECORDS as u32 / 8 << 10]);
        assert_eq!(word(0xb7e8b8c), 0x5280_0009 | (LOCKED + PROFILES + PROFILE_KEYS - 8) as u32 * 32, "mov w9, #0xb0c0: the profiles' keys, from the lock");
        assert_eq!(word(0xcace3e0), 0xf940_0009 | ROLES as u32 / 8 << 10, "ldr x9, [x0, #0x2e0]: the roles");
        assert_eq!(word(0x5c92ef4), 0x5280_000b | (ROLE_SIZE as u32) << 5, "mov w11, #0x98: a role's entry");
        assert_eq!(word(0xcacec20), 0xf901_229f, "str xzr, [x20, #0x240]: the disk copy has no emoji");
    }
}
