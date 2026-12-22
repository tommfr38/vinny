//! The name of a server you lose. GUILD_DELETE only carries its id, and READY
//! on this build hardly names any server, so RelationshipNotifier couldn't say
//! which one it was. Discord knows: the name is in its cache until it applies
//! the event.
//!
//! Stable 2.0.101989 (`vault/Research/Server Names.md`). [`before`] runs at the
//! gateway's "dispatch" closure, right before Discord looks at an event
//! (`gateway::dispatch`). Discord's loop holds its cache lock there the whole
//! time, in the form that lets others read but nobody write, and goes back to
//! that form after everything it writes itself. So the cache can be read as it
//! is, and Vinny takes no lock: nothing to wait for, nothing to give back.
//! [`add`] puts the name into the copy of the event that plugins get, after
//! Discord applied it. Discord's own event is never touched.
//!
//! Only while a running plugin asks for GUILD_DELETE. Anything that isn't as
//! expected means no name, and the event goes on as it came. No name is ever
//! logged, only how many Vinny can read, once per run (D15).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::Value;
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{servers, shared_text, word, Server, CACHE_LOCK, LOCKED};

/// The event that says you are no longer in a server (or that it is down).
pub const LOST: &str = "GUILD_DELETE";

type Range = (u64, u64, u64);

/// Not called; each shows that a fact used here still holds. "apply_batch":
/// where the cache is in the client, and that its lock is taken before the loop
/// over the events and given back after it;
const APPLY_BATCH: Range = (0xbc68794, 0xbc6b300, 0xa0e42caf0bd28b55);
/// how it takes that lock: others may read, nobody may write;
const BATCH_LOCK: Range = (0xc108f2c, 0xc109230, 0xc15e315354d2a5c6);
/// Discord's own "name of this server": the table, and the name in an entry;
const NAME_OF: Range = (0xe15f9b4, 0xe15faec, 0x8a2ee09f4f12b9ec);
/// and every step of the loop that writes to the cache: each turns the lock to
/// "write" and back before it returns, so nothing is half written at [`before`].
/// The first two apply the event, the only way one is applied.
const WRITE_STEPS: [Range; 5] = [
    (0xc0a5108, 0xc0a5370, 0x80f490a59eb059e2),
    (0xc01ab74, 0xc01af38, 0x47c7cee841ecccc6),
    (0xc0a5370, 0xc0a55c4, 0xd695e2274129c4fd),
    (0xc0a5a48, 0xc0a5ca4, 0xcd12073d9a491aad),
    (0xc0a5ca4, 0xc0a5f2c, 0x78adaa14334a8b8d),
];

/// The cache's allocation in the client.
const CLIENT_CACHE: u64 = 0x7d8;
/// A server's name (a shared string's pointer and length), counted back from
/// its entry's end.
const SERVER_NAME: u64 = 0x228;
/// A name has up to 100 characters.
const LONGEST_NAME: u64 = 100 * 4;

/// Whether this is the build Vinny knows.
static ARMED: AtomicBool = AtomicBool::new(false);
/// Whether the log has the count.
static COUNTED: AtomicBool = AtomicBool::new(false);
/// Servers lost in a batch that plugins haven't got yet: id and name. Not per
/// thread: Discord may finish a batch on another one than it applied it on.
static LOST_NAMES: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());
/// More than one batch loses.
const MOST: usize = 256;

/// The Vinny event that names an account's servers: `{"guilds": [{"id", "name"}]}`.
/// READY on this build names none, so a plugin that must say a server's name
/// later (one you were removed from while Discord was closed) learns them here,
/// once after each READY, from Discord's cache.
pub const NAMES: &str = "VINNY_SERVER_NAMES";
/// Clients (by `gateway::client_key`) whose READY came and whose servers
/// haven't been read yet.
static AWAITING: Mutex<Vec<u64>> = Mutex::new(Vec::new());
/// Clients' servers read after their READY, until their next batch goes to plugins.
static READ: Mutex<Vec<(u64, Vec<(u64, String)>)>> = Mutex::new(Vec::new());

/// The locked cache of the client in the slot at `client`.
fn cache_of(client: u64) -> Option<u64> {
    let at = |p: u64| safe_read(p, 8).and_then(|b| word(&b, 0)).filter(|p| *p != 0);
    Some(at(at(client)?.checked_add(CLIENT_CACHE)?)? + CACHE_LOCK + LOCKED)
}

fn name_in(server: &Server) -> Option<String> {
    let b = safe_read(server.end - SERVER_NAME, 0x10)?;
    shared_text(word(&b, 0)?, word(&b, 8)?, LONGEST_NAME)
}

/// An event's "d": payloads arrive whole ({"t","s","op","d"}) or as just that.
fn body(event: &mut Value) -> &mut Value {
    if event.get("op").is_some() && event.get("d").is_some() { &mut event["d"] } else { event }
}

/// The server a GUILD_DELETE says you are no longer in. `None` for one that is
/// only down for a while.
fn lost(json: &str) -> Option<u64> {
    let mut event: Value = serde_json::from_str(json).ok()?;
    let d = body(&mut event);
    if d.get("unavailable").and_then(Value::as_bool) == Some(true) { return None; }
    d.get("id")?.as_str()?.parse().ok()
}

/// Discord is about to look at the event `name`, on its connection task, inside
/// the batch it applies to the client in the slot at `client`. Never panics:
/// plugins that change events come after this.
pub fn before(client: u64, name: &str, json: impl FnOnce() -> Option<String>) {
    if !ARMED.load(Ordering::Relaxed) { return; }
    let _ = catch_unwind(AssertUnwindSafe(|| look(client, name, json, &COUNTED, &LOST_NAMES, |line| crate::log(line))));
    let _ = catch_unwind(AssertUnwindSafe(|| after_ready(client, crate::gateway::client_key(client), name, &AWAITING, &READ, read_all)));
}

/// Every server in the cache of the client in the slot at `client` that has a name.
fn read_all(client: u64) -> Option<Vec<(u64, String)>> {
    let all = servers(cache_of(client)?).ok()?;
    Some(all.iter().filter_map(|s| Some((s.id, name_in(s)?))).collect())
}

/// After a client's READY, the first event it looks at finds the cache full:
/// its servers' names are read then. `key` tells clients apart.
fn after_ready(client: u64, key: u64, name: &str, awaiting: &Mutex<Vec<u64>>, read: &Mutex<Vec<(u64, Vec<(u64, String)>)>>, read_all: impl Fn(u64) -> Option<Vec<(u64, String)>>) {
    let mut awaiting = awaiting.lock().unwrap_or_else(|e| e.into_inner());
    if crate::ready::is_ready(name) {
        if !awaiting.contains(&key) { awaiting.push(key); }
        return;
    }
    let Some(at) = awaiting.iter().position(|k| *k == key) else { return };
    awaiting.remove(at);
    let Some(names) = read_all(client).filter(|n| !n.is_empty()) else { return };
    let mut read = read.lock().unwrap_or_else(|e| e.into_inner());
    read.retain(|(k, _)| *k != key);
    read.push((key, names));
}

/// The batch for the client in the slot at `client`, with [`NAMES`] after it
/// if its servers were read since its READY. Never panics.
pub fn with_names(events: Vec<(String, String)>, client: u64) -> Vec<(String, String)> {
    if !ARMED.load(Ordering::Relaxed) { return events; }
    append_names(&READ, events, crate::gateway::client_key(client))
}

fn append_names(read: &Mutex<Vec<(u64, Vec<(u64, String)>)>>, mut events: Vec<(String, String)>, key: u64) -> Vec<(String, String)> {
    let names = {
        let mut read = read.lock().unwrap_or_else(|e| e.into_inner());
        let Some(at) = read.iter().position(|(k, _)| *k == key) else { return events };
        read.remove(at).1
    };
    let guilds: Vec<Value> = names.into_iter().map(|(id, name)| serde_json::json!({"id": id.to_string(), "name": name})).collect();
    events.push((NAMES.into(), serde_json::json!({ "guilds": guilds }).to_string()));
    events
}

fn look(client: u64, name: &str, json: impl FnOnce() -> Option<String>, counted: &AtomicBool, names: &Mutex<Vec<(u64, String)>>, log: impl Fn(&str)) {
    // READY fills the cache; the first event after it finds it full.
    if !counted.load(Ordering::Relaxed) && !crate::ready::is_ready(name) && let Some(cache) = cache_of(client) {
        let line = match servers(cache) {
            Ok(all) if all.is_empty() => None,
            Ok(all) => Some(format!("server names: {} of {} known", all.iter().filter(|s| name_in(s).is_some()).count(), all.len())),
            Err(why) => Some(format!("server names: {why}; a server you lose may be named by its number")),
        };
        if let Some(line) = line {
            counted.store(true, Ordering::Relaxed);
            log(&line);
        }
    }
    if name != LOST { return; }
    let Some(id) = json().and_then(|json| lost(&json)) else { return };
    let Some(all) = cache_of(client).and_then(|cache| servers(cache).ok()) else { return };
    let Some(name) = all.iter().find(|s| s.id == id).and_then(name_in) else { return };
    let mut names = names.lock().unwrap_or_else(|e| e.into_inner());
    names.retain(|(known, _)| *known != id);
    if names.len() >= MOST { names.remove(0); }
    names.push((id, name));
}

/// The events of a batch Discord has applied, with the name of a server you
/// lost as "name" in its GUILD_DELETE, unless Discord sent one. Never panics.
pub fn add(events: Vec<(String, String)>) -> Vec<(String, String)> { add_from(&LOST_NAMES, events) }

fn add_from(names: &Mutex<Vec<(u64, String)>>, mut events: Vec<(String, String)>) -> Vec<(String, String)> {
    for (_, json) in events.iter_mut().filter(|(name, _)| name == LOST) {
        if let Ok(Some(named)) = catch_unwind(AssertUnwindSafe(|| named(names, json))) { *json = named; }
    }
    events
}

/// A GUILD_DELETE with its server's name, if [`before`] read one and it has none.
fn named(names: &Mutex<Vec<(u64, String)>>, json: &str) -> Option<String> {
    let id = lost(json)?;
    let name = {
        let mut names = names.lock().unwrap_or_else(|e| e.into_inner());
        let at = names.iter().position(|(known, _)| *known == id)?;
        names.remove(at).1
    };
    let mut event: Value = serde_json::from_str(json).ok()?;
    let d = body(&mut event).as_object_mut()?;
    if d.get("name").is_some_and(|n| !n.is_null()) { return None; }
    d.insert("name".into(), name.into());
    Some(event.to_string())
}

fn relied_on() -> impl Iterator<Item = Range> { [APPLY_BATCH, BATCH_LOCK, NAME_OF].into_iter().chain(WRITE_STEPS) }

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match relied_on().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Lets Vinny read servers' names if this is the build it knows. Changes nothing
/// in Discord. Comes after `gateway::install`, whose hook it is called from.
pub fn install(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if !crate::gateway::PARSE_HOOKED.load(Ordering::Relaxed) { return Err("the gateway hook isn't in place".into()); }
    check(m)?;
    ARMED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emoji_facts::{SERVERS, SERVER_SIZE};
    use std::cell::RefCell;

    const RUST: u64 = 0x5e7;
    const ZED: u64 = 0x5e8;
    const NAMELESS: u64 = 0x5e9;

    /// A client with a cache as Discord lays them out, in this test's memory:
    /// eight slots for servers, three of them full, one without a name.
    struct Client { slot: Box<u64>, _client: Vec<u64>, cache: Vec<u64>, table: Vec<u64>, _names: Vec<Vec<u64>> }

    impl Client {
        fn new() -> Client {
            let (slots, words) = (8, SERVER_SIZE as usize / 8);
            let mut table = vec![0u64; slots * words + 2];
            let mut control = [0xffu8; 16];
            let mut names = vec![];
            for (slot, id, name) in [(1, RUST, "Rust \u{1f980}"), (4, NAMELESS, ""), (6, ZED, "Zed")] {
                control[slot] = 0x15;
                let end = (slots - slot) * words;
                table[end - words] = id;
                // Two counters, then the text.
                let mut text = vec![0u8; 16];
                text.extend(name.as_bytes());
                text.resize(text.len().next_multiple_of(8), 0);
                names.push(text.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>());
                table[end - SERVER_NAME as usize / 8] = names.last().unwrap().as_ptr() as u64;
                table[end - SERVER_NAME as usize / 8 + 1] = name.len() as u64;
            }
            for (i, c) in control.chunks_exact(8).enumerate() { table[slots * words + i] = u64::from_le_bytes(c.try_into().unwrap()); }
            let mut cache = vec![0u64; (CACHE_LOCK + LOCKED + SERVERS) as usize / 8 + 4];
            let at = (CACHE_LOCK + LOCKED + SERVERS) as usize / 8;
            cache[at..at + 4].copy_from_slice(&[table.as_ptr() as u64 + (slots * words * 8) as u64, 7, 4, 3]);
            let mut client = vec![0u64; 0x800 / 8];
            client[CLIENT_CACHE as usize / 8] = cache.as_ptr() as u64;
            Client { slot: Box::new(client.as_ptr() as u64), _client: client, cache, table, _names: names }
        }
        fn at(&self) -> u64 { &*self.slot as *const u64 as u64 }
        fn count(&mut self, n: u64) { self.cache[(CACHE_LOCK + LOCKED + SERVERS) as usize / 8 + 3] = n; }
    }

    /// What one run has learned and logged.
    #[derive(Default)]
    struct Run { counted: AtomicBool, names: Mutex<Vec<(u64, String)>>, log: RefCell<Vec<String>> }
    impl Run {
        fn before(&self, client: u64, name: &str, json: &str) {
            look(client, name, || Some(json.to_string()), &self.counted, &self.names, |l| self.log.borrow_mut().push(l.into()));
        }
        fn after(&self, name: &str, json: &str) -> Value {
            let out = add_from(&self.names, vec![(name.into(), json.into())]);
            assert_eq!((out.len(), out[0].0.as_str()), (1, name));
            serde_json::from_str(&out[0].1).unwrap()
        }
    }
    fn gone(id: u64) -> String { format!(r#"{{"id":"{id}"}}"#) }

    #[test]
    fn a_lost_server_gets_its_name() {
        let (client, run) = (Client::new(), Run::default());
        run.before(client.at(), LOST, &gone(RUST));
        run.before(client.at(), LOST, &gone(ZED));
        assert_eq!(run.after(LOST, &gone(ZED))["name"], "Zed", "each its own, in any order");
        assert_eq!(run.after(LOST, &gone(RUST)), serde_json::json!({"id": RUST.to_string(), "name": "Rust \u{1f980}"}));
        assert!(run.names.lock().unwrap().is_empty(), "nothing is kept");
        assert!(run.after(LOST, &gone(RUST)).get("name").is_none());
    }

    #[test]
    fn a_whole_payload_gets_it_where_plugins_look() {
        let (client, run) = (Client::new(), Run::default());
        let whole = format!(r#"{{"t":"GUILD_DELETE","s":4,"op":0,"d":{}}}"#, gone(ZED));
        run.before(client.at(), LOST, &whole);
        assert_eq!(run.after(LOST, &whole)["d"]["name"], "Zed");
    }

    #[test]
    fn a_name_discord_sent_stays() {
        let (client, run) = (Client::new(), Run::default());
        run.before(client.at(), LOST, &gone(ZED));
        let sent = format!(r#"{{"id":"{ZED}","name":"Sent"}}"#);
        assert_eq!(run.after(LOST, &sent)["name"], "Sent");
        assert!(run.names.lock().unwrap().is_empty());
    }

    #[test]
    fn without_a_name_the_event_goes_on_as_it_came() {
        let (mut client, run) = (Client::new(), Run::default());
        let down = format!(r#"{{"id":"{ZED}","unavailable":true}}"#);
        for json in [&gone(NAMELESS), &gone(7), &down, "{}", r#"{"id":5}"#, "null", "not json"] {
            run.before(client.at(), LOST, json);
            let out = add_from(&run.names, vec![(LOST.into(), json.to_string())]);
            assert_eq!(out[0].1, *json, "not a byte changed");
        }
        // A table that doesn't add up, and a client that isn't there.
        client.count(2);
        run.before(client.at(), LOST, &gone(ZED));
        run.before(0x10, LOST, &gone(ZED));
        assert!(run.names.lock().unwrap().is_empty());
    }

    #[test]
    fn other_events_are_left_alone() {
        let (client, run) = (Client::new(), Run::default());
        run.before(client.at(), LOST, &gone(ZED));
        look(client.at(), "MESSAGE_CREATE", || panic!("its text isn't read"), &run.counted, &run.names, |_| ());
        let json = gone(ZED);
        assert_eq!(add_from(&run.names, vec![("GUILD_UPDATE".into(), json.clone())]), [("GUILD_UPDATE".to_string(), json)]);
        assert_eq!(run.names.lock().unwrap().len(), 1, "still there for its own event");
    }

    #[test]
    fn the_log_has_one_count_and_no_name() {
        let (mut client, run) = (Client::new(), Run::default());
        run.before(client.at(), "READY", "{}");
        run.before(client.at(), "READY_SUPPLEMENTAL", "{}");
        assert!(run.log.borrow().is_empty(), "Discord hasn't applied READY yet");
        for _ in 0..3 { run.before(client.at(), "TYPING_START", "{}"); }
        run.before(client.at(), LOST, &gone(ZED));
        assert_eq!(*run.log.borrow(), ["server names: 2 of 3 known"]);

        // No servers yet: the count waits. A table that isn't one: said once.
        let (none, odd) = (Run::default(), Run::default());
        client.count(2);
        for _ in 0..2 { odd.before(client.at(), "TYPING_START", "{}"); }
        assert_eq!(odd.log.borrow().len(), 1);
        client.count(0);
        none.before(client.at(), "TYPING_START", "{}");
        assert!(none.log.borrow().is_empty() && !none.counted.load(Ordering::Relaxed));
        let words = client.table.len();
        assert_eq!(words, 8 * SERVER_SIZE as usize / 8 + 2);
    }

    #[test]
    fn what_is_kept_has_a_limit() {
        let (client, run) = (Client::new(), Run::default());
        *run.names.lock().unwrap() = (0..MOST as u64).map(|i| (i, String::new())).collect();
        run.before(client.at(), LOST, &gone(ZED));
        run.before(client.at(), LOST, &gone(ZED));
        let names = run.names.lock().unwrap();
        assert_eq!((names.len(), names[0].0, names.last().unwrap().0), (MOST, 1, ZED));
    }

    #[test]
    #[ignore = "needs the frozen Discord 2.0.101989"]
    fn this_is_the_code_it_relies_on() {
        let home = std::env::var("HOME").unwrap();
        let mut file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        let text = m.section("__TEXT", "__text").unwrap();
        let places: Vec<usize> = relied_on().map(|r| (text.offset + m.text_base + r.0 + 8 - text.addr) as usize).collect();
        assert_eq!(places.len(), 8);
        for at in places {
            file[at] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&file).unwrap()).is_err(), "one changed bit is refused");
            file[at] ^= 1;
        }
    }

    #[test]
    fn each_accounts_servers_are_named_once_after_its_ready() {
        let client = Client::new();
        let (awaiting, read) = (Mutex::new(vec![]), Mutex::new(vec![]));
        let step = |key: u64, name: &str| after_ready(client.at(), key, name, &awaiting, &read, read_all);
        step(1, "MESSAGE_CREATE");
        assert!(read.lock().unwrap().is_empty(), "no READY yet");
        step(1, "READY");
        step(2, "READY");
        step(1, "READY_SUPPLEMENTAL");
        assert!(read.lock().unwrap().is_empty(), "Discord hasn't applied READY yet");
        step(1, "MESSAGE_CREATE");
        let mut named = read.lock().unwrap()[0].1.clone();
        named.sort();
        assert_eq!(named, [(RUST, "Rust \u{1f980}".to_string()), (ZED, "Zed".to_string())], "a server without a name is left out");
        step(1, "MESSAGE_CREATE");
        assert_eq!(read.lock().unwrap().len(), 1, "once per READY");
        let out = append_names(&read, vec![("MESSAGE_CREATE".into(), "{}".into())], 2);
        assert_eq!(out.len(), 1, "the other account's weren't read yet");
        let out = append_names(&read, vec![("MESSAGE_CREATE".into(), "{}".into())], 1);
        assert_eq!(out[1].0, NAMES);
        let v: Value = serde_json::from_str(&out[1].1).unwrap();
        assert_eq!(v["guilds"].as_array().unwrap().len(), 2);
        assert!(v["guilds"].as_array().unwrap().contains(&serde_json::json!({"id": ZED.to_string(), "name": "Zed"})));
        assert!(append_names(&read, vec![], 1).is_empty(), "given once");
        step(2, "TYPING_START");
        assert_eq!(read.lock().unwrap()[0].0, 2, "the second account's, at its own first event");
    }
}
