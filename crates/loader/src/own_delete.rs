//! Messages you delete inside Vinny, for MessageLogger.
//!
//! When your delete request succeeds, Discord drops the message itself,
//! before (or after) the gateway's MESSAGE_DELETE comes back: in
//! `ops/messages.rs:1303`, `+0xbc65874(client, channel id, message id)`
//! (stable 2.0.101989). The delete task (`+0x3b8f724`, `ops/messages.rs:964`)
//! calls it when the request succeeded; a message still in the outbox takes
//! another way, before any request. Rewriting the gateway's event can't keep
//! a message Discord has already dropped.
//!
//! That function is also compiled into the outbox of pending edits and deletes
//! (`+0xba79f48`, five times), so Vinny stands in for the step
//! all six share and nothing else calls: `+0xb855fb8(client, &cache key, 1,
//! &channel id, &message id, &Location)`, which takes the message out of
//! Discord's cache. What follows it runs either way: it ends the message's
//! blocked notice, redraws the channel and shows "message deleted". The step
//! returns what it removed, which no caller reads. If a plugin keeps the message (the
//! same question the gateway's MESSAGE_DELETE asks), Discord's own drop is
//! skipped and what the plugin made of the delete waits for the gateway's
//! event, which then gets it in its place. If the gateway's event came
//! first and was kept, the drop is skipped too. Anything else runs Discord's
//! function as normal.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// `ops/messages.rs:1303`'s cache step: Discord drops a message you deleted.
const LOCAL_DELETE: (u64, u64, u64) = (0xb855fb8, 0xb856134, 0x651db5ee96ead795);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// What happened to a message's delete so far.
enum Seen {
    /// A plugin answered Discord's own drop: the gateway's MESSAGE_DELETE
    /// becomes this (event name, JSON) when it arrives.
    Answered(String, String),
    /// The gateway's MESSAGE_DELETE came first and was kept.
    Kept,
}

/// (client, by `gateway::client_key`; message id) → what was seen, and when (forgotten after a few
/// minutes). By client: with two accounts signed in, both clients get the
/// same message's delete, and each account answers for itself (MessageLogger's
/// Ignore Self keeps one and lets the other go).
static SEEN: Mutex<Option<HashMap<(u64, u64), (Instant, Seen)>>> = Mutex::new(None);
const FORGET: Duration = Duration::from_secs(300);

fn with<T>(f: impl FnOnce(&mut HashMap<(u64, u64), (Instant, Seen)>) -> T) -> T {
    let mut s = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = s.get_or_insert_with(HashMap::new);
    map.retain(|_, (at, _)| at.elapsed() < FORGET);
    f(map)
}

extern "C" fn local_delete(client: u64, keys: u64, n: u64, channel: *const u64, message: *const u64, location: u64) -> u64 {
    static CHECKED: std::sync::Once = std::sync::Once::new();
    CHECKED.call_once(|| {
        let same = crate::forget::knows(client);
        crate::log(&format!("own_delete: Discord's drop uses the client the gateway showed: {}", if same { "yes" } else { "NO (clearing would use the wrong one)" }));
    });
    // References to ids its caller holds for the call.
    let ids = unsafe { (*channel, *message) };
    let skip = std::panic::catch_unwind(|| should_skip(client, ids.0, ids.1)).unwrap_or(false);
    if skip { return 0; }
    let original: extern "C" fn(u64, u64, u64, *const u64, *const u64, u64) -> u64 = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    original(client, keys, n, channel, message, location)
}

fn should_skip(client: u64, channel: u64, message: u64) -> bool {
    let key = (crate::gateway::client_key(client), message);
    if with(|m| matches!(m.get(&key), Some((_, Seen::Kept)))) {
        with(|m| m.remove(&key));
        crate::log("MessageLogger: kept your deleted message (the gateway's delete came first)");
        return true;
    }
    let wanted = crate::gateway::REWRITTEN.lock().map(|w| w.iter().any(|e| e == "MESSAGE_DELETE")).unwrap_or(false);
    if !wanted { return false; }
    let event = serde_json::json!({ "id": message.to_string(), "channel_id": channel.to_string() }).to_string();
    // This runs in Discord's delete task, not in a gateway batch: "you" is
    // the account of the client that deleted it.
    let me = crate::gateway::me_of(client);
    {
        // A delete made in the window comes from the account on screen.
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
            let same = me.is_some() && me == crate::gateway::screen_account();
            crate::log(&format!("own_delete: the deleting account is the one on screen: {}", if same { "yes" } else { "NO" }));
        }
    }
    let Some((name, json)) = crate::native::rewrite_for(crate::cached_messages::with_facts(client, crate::cached_messages::Held::No, "MESSAGE_DELETE".into(), event), me).pop().flatten() else { return false };
    with(|m| m.insert(key, (Instant::now(), Seen::Answered(name, json))));
    crate::log("MessageLogger: kept your deleted message (Discord's own drop skipped)");
    true
}

/// `client`'s gateway MESSAGE_DELETE for `message`: what a plugin already
/// made of it when Discord dropped it locally, if it did.
pub fn answered(client: u64, message: u64) -> Option<(String, String)> {
    with(|m| match m.remove(&(client, message)) {
        Some((_, Seen::Answered(name, json))) => Some((name, json)),
        Some(other) => { m.insert((client, message), other); None }
        None => None,
    })
}

/// `client`'s gateway MESSAGE_DELETE for `message` was kept by a plugin: if
/// Discord drops it locally afterwards, that is skipped.
pub fn kept(client: u64, message: u64) {
    with(|m| m.insert((client, message), (Instant::now(), Seen::Kept)));
}

/// The message id in a MESSAGE_DELETE's JSON (whole payload or just "d").
pub fn delete_id(json: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let d = if v.get("op").is_some() { v.get("d")? } else { &v };
    d.get("id")?.as_str()?.parse().ok()
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if crate::settings_menu::section_hash(m, LOCAL_DELETE) != Some(LOCAL_DELETE.2) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", LOCAL_DELETE.0));
    }
    vinny_hook::points::hookable(m, m.text_base + LOCAL_DELETE.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + LOCAL_DELETE.0) as usize, local_delete as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Discord's step gets every argument as it came, and its answer goes back;
    /// a message a plugin kept never reaches it.
    #[test]
    fn stands_in_for_the_cache_step() {
        extern "C" fn discords(client: u64, keys: u64, n: u64, channel: *const u64, message: *const u64, location: u64) -> u64 {
            assert_eq!(unsafe { (keys, n, *channel, *message, location) }, (0x20, 1, 31, 32, 0x60));
            assert_ne!(client, 0);
            77
        }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        let inner = 0x5150u64;
        let client = &inner as *const u64 as u64;
        assert_eq!(local_delete(client, 0x20, 1, &31, &32, 0x60), 77);
        kept(crate::gateway::client_key(client), 33);
        assert_eq!(local_delete(client, 0x20, 1, &31, &33, 0x60), 0, "skipped: the stand-in's own answer");
    }

    #[test]
    fn a_delete_is_answered_once() {
        with(|m| m.insert((1, 7), (Instant::now(), Seen::Answered("MESSAGE_UPDATE".into(), "{}".into()))));
        assert_eq!(answered(2, 7), None, "another account's client: not its answer");
        assert_eq!(answered(1, 7), Some(("MESSAGE_UPDATE".into(), "{}".into())));
        assert_eq!(answered(1, 7), None);
        kept(1, 8);
        assert_eq!(answered(1, 8), None, "kept is not an answer");
        assert!(with(|m| m.contains_key(&(1, 8))));
    }

    /// One account keeping its copy doesn't stop the other's drop.
    #[test]
    fn kept_is_per_client() {
        kept(3, 9);
        assert!(with(|m| !m.contains_key(&(4, 9))));
    }

    #[test]
    fn delete_ids() {
        assert_eq!(delete_id(r#"{"id":"12","channel_id":"3"}"#), Some(12));
        assert_eq!(delete_id(r#"{"op":0,"t":"MESSAGE_DELETE","d":{"id":"12"}}"#), Some(12));
        assert_eq!(delete_id("{}"), None);
    }
    /// Needs the frozen copy of stable 2.0.101989 (`--ignored`).
    #[test]
    #[ignore]
    fn the_guard_fits_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let mut file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let fits = |file: &[u8], r: (u64, u64, u64)| crate::settings_menu::section_hash(&vinny_hook::macho::MachO::parse(file).unwrap(), r) == Some(r.2);
        let (base, text) = { let m = vinny_hook::macho::MachO::parse(&file).unwrap(); let t = m.section("__TEXT", "__text").unwrap(); (m.text_base, m.data.as_ptr() as usize - file.as_ptr() as usize + t.offset as usize - (t.addr - m.text_base) as usize) };
        for r in [LOCAL_DELETE] {
            assert!(fits(&file, r), "+{:#x}", r.0);
            file[text + r.0 as usize + 8] ^= 1;
            assert!(!fits(&file, r), "one changed bit is refused");
            file[text + r.0 as usize + 8] ^= 1;
        }
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        vinny_hook::points::hookable(&m, base + LOCAL_DELETE.0).unwrap();
        let word = |off: u64| u32::from_le_bytes(file[text + off as usize..][..4].try_into().unwrap());
        let calls = |from: u64, to: u64| word(from) >> 26 == 0b100101 && (from as i64 + (((word(from) << 6) as i32) >> 6) as i64 * 4) as u64 == to;
        // Your own delete, then the outbox's pending ones.
        for from in [0xbc658c4, 0xba7b9b8, 0xba7c458, 0xba7c63c, 0xba7c88c, 0xba7c960] { assert!(calls(from, LOCAL_DELETE.0), "+{from:#x}"); }
    }
}
