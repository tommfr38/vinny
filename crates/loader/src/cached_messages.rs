//! The messages Discord has loaded, for MessageLogger: an edit or a delete can
//! be about one that came before Vinny started, or with a channel's history.
//! Vencord marks whatever is in Discord's message store; here Discord's cache
//! is asked for the message when its edit or delete arrives, before Discord
//! applies it.
//!
//! Stable 2.0.101989 (`vault/Research/MessageLogger History.md`). Discord finds the
//! message itself (`FIND`) and writes it as JSON itself (`JSON`, what it does
//! with a cached message to take a refused edit back), so nothing here knows
//! how a message is laid out but where its id is. [`with_facts`] puts the
//! result in front of the event as one more event, [`CACHED`]; a plugin that
//! registered for it (`Ctx::rewrite`) gets it first. Nothing is kept here.
//!
//! The cache's lock, per place:
//! * `gateway.dispatch`: Discord's loop holds it on this thread, in the form
//!   that lets others read and nobody write (`server_names.rs`). It is read
//!   as it is ([`Held::Yes`]); taking it again would end Discord (it checks).
//! * `gateway.parse`, `own_delete`, Discord's local apply: nobody holds it on
//!   this thread, since the function about to run takes it itself. Vinny
//!   takes it for reading and gives it back before any plugin is asked.
//!
//! Only while a running plugin asks for [`CACHED`]. Anything that isn't as
//! expected means no facts. Only counts are logged (D15).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use serde_json::Value;
use vinny::plugins::message_logger::CACHED;
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{careful, word, ChannelOf, Location, Lock, Locked, Unlock, CACHE_LOCK, CHANNEL, LOCK, LOCKED, UNLOCK};

type Range = (u64, u64, u64);

/// `(cache, channel id, message id) -> &Message`, or 0. Reads only: the
/// channel's messages in a table, then the one with that id.
const FIND: Range = (0xe1945a4, 0xe194788, 0xbad81740383b884d);
/// `(&mut out, &Message)`: a `String` with its JSON, or -1 and a boxed error.
const JSON: Range = (0xb9e119c, 0xb9e126c, 0x0f016cbee39bd54e);
/// `(&mut String)`: frees one.
const FREE: Range = (0x498b0d0, 0x498b0dc, 0x23059ea3f68689f6);
/// `(box)`: frees `JSON`'s error.
const FREE_ERROR: Range = (0xb98017c, 0xb980230, 0x32135906ea777adf);

const CALLED: [Range; 7] = [LOCK, UNLOCK, CHANNEL, FIND, JSON, FREE, FREE_ERROR];

/// Not called by Vinny; each shows that a fact used here still holds. What
/// `JSON` calls to write the message (two steps), and what `FREE` ends in;
/// Discord's own use of `JSON` on a cached message, handed to the local apply;
/// a thread's parent in its channel's record;
const READ_ALIKE: [Range; 5] = [
    (0xe6ddc1c, 0xe6ddc2c, 0xa60f210f2097d581),
    (0xe6b29ac, 0xe6b312c, 0xd4d852cc6114253e),
    (0x4e9bbd0, 0x4e9bc20, 0x0601889cd719e332),
    (0xbc10dc8, 0xbc10f70, 0xccb77c8a449cfdc2),
    (0xde56478, 0xde566bc, 0x60253fe44e99fd9d),
];
/// "apply_batch" takes the cache's lock before its loop; how it takes it; and
/// each step of the loop that writes, which ends in the reading form again
/// (the same as in `server_names.rs`).
const BATCH: [Range; 7] = [
    (0xbc68794, 0xbc6b300, 0xa0e42caf0bd28b55),
    (0xc108f2c, 0xc109230, 0xc15e315354d2a5c6),
    (0xc0a5108, 0xc0a5370, 0x80f490a59eb059e2),
    (0xc01ab74, 0xc01af38, 0x47c7cee841ecccc6),
    (0xc0a5370, 0xc0a55c4, 0xd695e2274129c4fd),
    (0xc0a5a48, 0xc0a5ca4, 0xcd12073d9a491aad),
    (0xc0a5ca4, 0xc0a5f2c, 0x78adaa14334a8b8d),
];

/// The cache's allocation in the client.
const CLIENT_CACHE: u64 = 0x7d8;
/// The channels in the cache. In a channel's record: whether it has a server,
/// the server; whether it has a parent, the parent (a thread's channel, a
/// channel's category).
const CHANNELS: u64 = 0x3af0;
const CHANNEL_SERVER: usize = 0x0;
const CHANNEL_PARENT: usize = 0x10;
/// A message's id.
const MESSAGE_ID: u64 = 0x1e8;
/// `JSON`'s first word when it failed.
const FAILED: u64 = u64::MAX;

/// A bulk delete has up to 100 messages.
const MOST: usize = 200;
/// All the JSON of one event's messages.
const LONGEST: usize = 8 << 20;

static HERE: Location = Location::of(b"vinny/cached_messages.rs\0");

/// Discord's functions, where they are in this process.
#[derive(Clone, Copy)]
struct Discord {
    lock: Lock,
    unlock: Unlock,
    channel: ChannelOf,
    find: unsafe extern "C-unwind" fn(u64, u64, u64) -> u64,
    json: unsafe extern "C-unwind" fn(*mut [u64; 3], u64),
    free: unsafe extern "C-unwind" fn(*mut [u64; 3]),
    free_error: unsafe extern "C-unwind" fn(u64),
}

/// Set only on the build Vinny knows.
static DISCORD: OnceLock<Discord> = OnceLock::new();

/// Whether this thread holds the cache's lock already (see the module notes).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Held { Yes, No }

/// An event about messages Discord may have.
#[derive(Debug, PartialEq)]
struct About { channel: u64, messages: Vec<u64> }

/// The channel and messages an edit or delete is about.
fn about(name: &str, json: &str) -> Option<About> {
    if !matches!(name, "MESSAGE_UPDATE" | "MESSAGE_DELETE" | "MESSAGE_DELETE_BULK") { return None; }
    let v: Value = serde_json::from_str(json).ok()?;
    let d = if v.get("op").is_some() && v.get("d").is_some() { &v["d"] } else { &v };
    let id = |v: &Value| v.as_str().and_then(|i| i.parse::<u64>().ok()).filter(|i| *i != 0);
    let channel = id(d.get("channel_id")?)?;
    let messages: Vec<u64> = if name == "MESSAGE_DELETE_BULK" { d.get("ids")?.as_array()?.iter().filter_map(id).take(MOST).collect() } else { vec![id(d.get("id")?)?] };
    (!messages.is_empty()).then_some(About { channel, messages })
}

/// What the cache has of [`About`].
#[derive(Debug, Default, PartialEq)]
struct Known { guild: Option<u64>, parent: Option<u64>, messages: Vec<String> }

/// The cache's allocation, from the client in the slot at `client`.
fn cache_of(client: u64) -> Option<u64> {
    let at = |p: u64| safe_read(p, 8).and_then(|b| word(&b, 0)).filter(|p| *p != 0);
    at(at(client)?.checked_add(CLIENT_CACHE)?)
}

/// # Safety
/// `cache` is the cache's data; this thread keeps others from writing to it.
unsafe fn read(discord: &Discord, cache: u64, about: &About) -> Known {
    let record = unsafe { (discord.channel)(cache + CHANNELS, &about.channel) };
    let (guild, parent) = careful(|| {
        let b = if record == 0 { None } else { safe_read(record, 0x20) }.ok_or("no channel")?;
        let some = |at: usize| (word(&b, at) == Some(1)).then(|| word(&b, at + 8)).flatten().filter(|id| *id != 0);
        Ok((some(CHANNEL_SERVER), some(CHANNEL_PARENT)))
    }).unwrap_or_default();
    let (mut messages, mut size) = (Vec::new(), 0);
    for &id in &about.messages {
        let message = unsafe { (discord.find)(cache, about.channel, id) };
        // Not loaded, or not a message as Vinny knows them.
        if message == 0 || safe_read(message + MESSAGE_ID, 8).and_then(|b| word(&b, 0)) != Some(id) { continue; }
        let mut out = [FAILED, 0, 0];
        unsafe { (discord.json)(&mut out, message) };
        if out[0] == FAILED {
            if out[1] != 0 { unsafe { (discord.free_error)(out[1]) }; }
            continue;
        }
        let text = careful(|| {
            let fits = out[2] >= 2 && out[2] as usize <= LONGEST - size;
            let bytes = if fits { safe_read(out[1], out[2] as usize) } else { None };
            bytes.and_then(|b| String::from_utf8(b).ok()).filter(|t| t.starts_with('{') && t.ends_with('}')).ok_or("not JSON")
        });
        unsafe { (discord.free)(&mut out) };
        if let Ok(text) = text { size += text.len(); messages.push(text); }
    }
    Known { guild, parent, messages }
}

/// [`CACHED`]'s JSON: `{"guild_id"?, "parent_id"?, "messages": [...]}`.
fn written(known: &Known) -> String {
    let id = |key: &str, id: Option<u64>| id.map_or(String::new(), |id| format!(r#""{key}":"{id}","#));
    format!(r#"{{{}{}"messages":[{}]}}"#, id("guild_id", known.guild), id("parent_id", known.parent), known.messages.join(","))
}

/// What Discord has of the messages `name` is about, as one more event; none
/// if no running plugin asks, or Discord has none of them. Never panics.
fn facts(client: u64, held: Held, name: &str, json: &str) -> Option<(String, String)> {
    let discord = DISCORD.get()?;
    if !crate::gateway::REWRITTEN.lock().is_ok_and(|w| w.iter().any(|e| e == CACHED)) { return None; }
    let about = catch_unwind(|| about(name, json)).ok().flatten()?;
    let cache = catch_unwind(|| cache_of(client)).ok().flatten()?;
    // SAFETY: Discord's functions, checked by `install`; `held` is what is so at the caller.
    let known = unsafe { ask(discord, cache, held, &about) };
    let _ = catch_unwind(|| {
        static ASKED: AtomicU64 = AtomicU64::new(0);
        let n = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 10 || n.is_multiple_of(500) { crate::log(&format!("cached messages: {name}: Discord has {} of {} loaded ({n} asked so far)", known.messages.len(), about.messages.len())); }
    });
    if known.messages.is_empty() { return None; }
    catch_unwind(|| written(&known)).ok().map(|json| (CACHED.to_string(), json))
}

/// # Safety
/// `cache` is the client's (its `+0x7d8`), and `held` says whether this thread holds its lock.
unsafe fn ask(discord: &Discord, cache: u64, held: Held, about: &About) -> Known {
    match held {
        Held::Yes => unsafe { read(discord, cache + CACHE_LOCK + LOCKED, about) },
        Held::No => {
            let locked = unsafe { Locked::new(discord.lock, discord.unlock, cache, &HERE) };
            unsafe { read(discord, locked.cache(), about) }
        }
    }
}

/// The events to ask plugins about for `(name, json)`: that event last, and
/// before it what Discord has of the messages it is about. `client` is the
/// `&Client` it is for. Never panics.
pub fn with_facts(client: u64, held: Held, name: String, json: String) -> Vec<(String, String)> {
    let known = facts(client, held, &name, &json);
    known.into_iter().chain([(name, json)]).collect()
}

/// Discord is about to show your own edit before its server answers. Its cache
/// has the new text from then on, so the plugins get the message as it still
/// is. Doesn't wait for them; what they answer counts for nothing. Never panics.
pub fn before_your_edit(client: u64, json: &str, me: Option<u64>) {
    if let Some(known) = facts(client, Held::No, "MESSAGE_UPDATE", json) {
        let _ = catch_unwind(AssertUnwindSafe(|| crate::native::tell(vec![known], me)));
    }
}

fn relied_on() -> impl Iterator<Item = Range> { CALLED.into_iter().chain(READ_ALIKE).chain(BATCH) }

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match relied_on().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Finds Discord's functions if this is the build Vinny knows. Patches
/// nothing. Comes after `gateway::install`, whose hooks it is called from.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::gateway::PARSE_HOOKED.load(Ordering::Relaxed) { return Err("the gateway hook isn't in place".into()); }
    check(m)?;
    let at = |range: Range| (m.text_base + slide + range.0) as usize;
    // SAFETY: each address was checked above to hold the function Vinny read.
    let discord = unsafe {
        Discord {
            lock: std::mem::transmute::<usize, Lock>(at(LOCK)),
            unlock: std::mem::transmute::<usize, Unlock>(at(UNLOCK)),
            channel: std::mem::transmute::<usize, ChannelOf>(at(CHANNEL)),
            find: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(at(FIND)),
            json: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut [u64; 3], u64)>(at(JSON)),
            free: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut [u64; 3])>(at(FREE)),
            free_error: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64)>(at(FREE_ERROR)),
        }
    };
    let _ = DISCORD.set(discord);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emoji_facts::Guard;
    use std::cell::{Cell, RefCell};

    const CHANNEL_ID: u64 = 0xc1;
    const THREAD: u64 = 0xc2;
    const GONE_WRONG: u64 = 0x66;

    thread_local! {
        /// Locks taken and given back, strings and errors freed.
        static LOCKS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
        static FREED: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
        /// Channel records by id, and messages by (channel, id): the id is at its place, its JSON beside.
        static RECORDS: RefCell<Vec<(u64, Box<[u64; 4]>)>> = const { RefCell::new(Vec::new()) };
        static MESSAGES: RefCell<Vec<(u64, u64, Box<[u64; 80]>, String)>> = const { RefCell::new(Vec::new()) };
    }
    unsafe extern "C-unwind" fn lock(lock: u64, _: *const Location) -> Guard { LOCKS.with(|l| l.set((l.get().0 + 1, l.get().1))); Guard { lock, note: [0; 3] } }
    unsafe extern "C-unwind" fn unlock(_: *mut Guard) { LOCKS.with(|l| l.set((l.get().0, l.get().1 + 1))); }
    unsafe extern "C-unwind" fn channel(_: u64, id: *const u64) -> u64 {
        let id = unsafe { *id };
        RECORDS.with(|r| r.borrow().iter().find(|r| r.0 == id).map_or(0, |r| r.1.as_ptr() as u64))
    }
    unsafe extern "C-unwind" fn find(_: u64, channel: u64, id: u64) -> u64 { MESSAGES.with(|m| m.borrow().iter().find(|m| (m.0, m.1) == (channel, id)).map_or(0, |m| m.2.as_ptr() as u64)) }
    unsafe extern "C-unwind" fn json(out: *mut [u64; 3], message: u64) {
        MESSAGES.with(|m| {
            let m = m.borrow();
            let m = m.iter().find(|m| m.2.as_ptr() as u64 == message).unwrap();
            unsafe { *out = if m.1 == GONE_WRONG { [FAILED, 0x99, 0] } else { [m.3.len() as u64, m.3.as_ptr() as u64, m.3.len() as u64] } };
        })
    }
    unsafe extern "C-unwind" fn free(_: *mut [u64; 3]) { FREED.with(|f| f.set((f.get().0 + 1, f.get().1))); }
    unsafe extern "C-unwind" fn free_error(e: u64) { assert_eq!(e, 0x99); FREED.with(|f| f.set((f.get().0, f.get().1 + 1))); }
    const FAKE: Discord = Discord { lock, unlock, channel, find, json, free, free_error };

    fn message(channel: u64, id: u64, json: &str) {
        let mut m = Box::new([0u64; 80]);
        m[MESSAGE_ID as usize / 8] = id;
        MESSAGES.with(|l| l.borrow_mut().push((channel, id, m, json.into())));
    }
    fn seeded() {
        RECORDS.with(|r| *r.borrow_mut() = vec![(CHANNEL_ID, Box::new([1, 0x5e, 0, 0x77])), (THREAD, Box::new([1, 0x5e, 1, CHANNEL_ID]))]);
        MESSAGES.with(|m| m.borrow_mut().clear());
        message(CHANNEL_ID, 1, r#"{"id":"1"}"#);
        message(CHANNEL_ID, 2, r#"{"id":"2"}"#);
        message(CHANNEL_ID, GONE_WRONG, "{}");
        message(THREAD, 4, r#"{"id":"4"}"#);
        message(0xd1, 5, r#"{"id":"5"}"#);
    }
    fn asked(held: Held, channel: u64, messages: &[u64]) -> Known { unsafe { ask(&FAKE, 0x1000, held, &About { channel, messages: messages.to_vec() }) } }

    #[test]
    fn what_an_event_is_about() {
        let one = Some(About { channel: 2, messages: vec![1] });
        assert_eq!(about("MESSAGE_DELETE", r#"{"id":"1","channel_id":"2"}"#), one);
        assert_eq!(about("MESSAGE_UPDATE", r#"{"t":"MESSAGE_UPDATE","s":1,"op":0,"d":{"id":"1","channel_id":"2"}}"#), one);
        assert_eq!(about("MESSAGE_DELETE_BULK", r#"{"ids":["1","x","3"],"channel_id":"2"}"#), Some(About { channel: 2, messages: vec![1, 3] }));
        let many: Vec<String> = (1..=300).map(|i| format!("\"{i}\"")).collect();
        assert_eq!(about("MESSAGE_DELETE_BULK", &format!(r#"{{"ids":[{}],"channel_id":"2"}}"#, many.join(","))).unwrap().messages.len(), MOST);
        for (name, json) in [("MESSAGE_CREATE", r#"{"id":"1","channel_id":"2"}"#), ("MESSAGE_DELETE", r#"{"id":"1"}"#), ("MESSAGE_DELETE", r#"{"channel_id":"2"}"#), ("MESSAGE_DELETE", "not json"),
            ("MESSAGE_DELETE", r#"{"id":"0","channel_id":"2"}"#), ("MESSAGE_DELETE_BULK", r#"{"ids":[],"channel_id":"2"}"#), ("MESSAGE_DELETE_BULK", r#"{"ids":"1","channel_id":"2"}"#)] {
            assert_eq!(about(name, json), None, "{name} {json}");
        }
    }

    #[test]
    fn the_lock_is_taken_only_where_nobody_holds_it() {
        seeded();
        asked(Held::Yes, CHANNEL_ID, &[1]);
        assert_eq!(LOCKS.with(Cell::get), (0, 0), "Discord's loop has it");
        asked(Held::No, CHANNEL_ID, &[1]);
        assert_eq!(LOCKS.with(Cell::get), (1, 1), "taken once and given back");
    }

    #[test]
    fn loaded_messages_come_with_their_server_and_parent() {
        seeded();
        let known = asked(Held::Yes, CHANNEL_ID, &[1, 9, GONE_WRONG, 2]);
        assert_eq!(known, Known { guild: Some(0x5e), parent: None, messages: vec![r#"{"id":"1"}"#.into(), r#"{"id":"2"}"#.into()] }, "one not loaded, one Discord couldn't write");
        assert_eq!(FREED.with(Cell::get), (2, 1), "each text and each error freed once");
        assert_eq!(asked(Held::Yes, THREAD, &[4]).parent, Some(CHANNEL_ID));
        assert_eq!(asked(Held::Yes, 0xd1, &[5]), Known { guild: None, parent: None, messages: vec![r#"{"id":"5"}"#.into()] }, "a channel without a record");
        assert_eq!(asked(Held::Yes, CHANNEL_ID, &[4]).messages, Vec::<String>::new(), "another channel's");
        // Something else where the message should be.
        MESSAGES.with(|m| m.borrow_mut()[0].2[MESSAGE_ID as usize / 8] = 7);
        assert!(asked(Held::Yes, CHANNEL_ID, &[1]).messages.is_empty());
    }

    #[test]
    fn the_event_plugins_get() {
        let v = |k: &Known| serde_json::from_str::<Value>(&written(k)).unwrap();
        assert_eq!(v(&Known { guild: Some(3), parent: Some(4), messages: vec![r#"{"id":"1"}"#.into(), r#"{"id":"2"}"#.into()] }), serde_json::json!({"guild_id": "3", "parent_id": "4", "messages": [{"id": "1"}, {"id": "2"}]}));
        assert_eq!(v(&Known { guild: None, parent: None, messages: vec!["{}".into()] }), serde_json::json!({"messages": [{}]}));
    }

    #[test]
    fn without_discords_functions_the_event_goes_alone() {
        let event = ("MESSAGE_DELETE".to_string(), r#"{"id":"1","channel_id":"2"}"#.to_string());
        assert_eq!(with_facts(0, Held::No, event.0.clone(), event.1.clone()), [event]);
        before_your_edit(0, "{}", None);
    }

    #[test]
    #[ignore = "needs the frozen Discord 2.0.101989"]
    fn this_is_the_code_it_relies_on() {
        let home = std::env::var("HOME").unwrap();
        let mut file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        let t = m.section("__TEXT", "__text").unwrap();
        let place = |off: u64| (t.offset + m.text_base + off - t.addr) as usize;
        let ranges: Vec<(u64, usize)> = relied_on().map(|r| (r.0, place(r.0 + 4))).collect();
        let word = |off: u64| u32::from_le_bytes(file[place(off)..][..4].try_into().unwrap());
        let calls = |from: u64, to: u64| word(from) >> 26 == 0b100101 && (from as i64 + (((word(from) << 6) as i32) >> 6) as i64 * 4) as u64 == to;
        assert!(calls(0xb9e11f0, READ_ALIKE[0].0), "JSON writes a message");
        assert!(calls(0xbc10dec, JSON.0), "Discord writes a cached message with it");
        assert!(calls(0xbc10e18, FREE_ERROR.0), "and frees its error");
        assert!(calls(0xbc10ef8, FREE.0), "and its text");
        assert!(calls(0xde565c4, CHANNEL.0), "a thread's parent is looked up as a channel");
        for (off, at) in ranges {
            file[at] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&file).unwrap()).is_err(), "+{off:#x}: one changed bit is refused");
            file[at] ^= 1;
        }
    }
}
