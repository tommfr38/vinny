//! Messages you delete inside Vinny, for MessageLogger.
//!
//! When your delete request succeeds, Discord drops the message itself,
//! before (or after) the gateway's MESSAGE_DELETE comes back: in
//! `ops/messages.rs:1301`, `+0xb0f7014(client, channel id, message id)`
//! (stable 2.0.101652). The delete task (`+0x5487b24`, `ops/messages.rs:962`)
//! calls it through `+0xb0f6fd4` when the request succeeded; a message still
//! in the outbox takes another way, before any request. Rewriting the
//! gateway's event can't keep a message Discord has already dropped.
//!
//! So Vinny stands in for that function. If a plugin keeps the message (the
//! same question the gateway's MESSAGE_DELETE asks), Discord's own drop is
//! skipped and what the plugin made of the delete waits for the gateway's
//! event, which then gets it in its place. If the gateway's event came
//! first and was kept, the drop is skipped too. Anything else runs Discord's
//! function as normal.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// `ops/messages.rs:1301`: Discord drops a message you deleted.
const LOCAL_DELETE: (u64, u64, u64) = (0xb0f7014, 0xb0f70f8, 0x0fb8dfb7fae23d3c);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// What happened to a message's delete so far.
enum Seen {
    /// A plugin answered Discord's own drop: the gateway's MESSAGE_DELETE
    /// becomes this (event name, JSON) when it arrives.
    Answered(String, String),
    /// The gateway's MESSAGE_DELETE came first and was kept.
    Kept,
}

/// Message id → what was seen, and when (forgotten after a few minutes).
static SEEN: Mutex<Option<HashMap<u64, (Instant, Seen)>>> = Mutex::new(None);
const FORGET: Duration = Duration::from_secs(300);

fn with<T>(f: impl FnOnce(&mut HashMap<u64, (Instant, Seen)>) -> T) -> T {
    let mut s = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = s.get_or_insert_with(HashMap::new);
    map.retain(|_, (at, _)| at.elapsed() < FORGET);
    f(map)
}

extern "C" fn local_delete(client: u64, channel: u64, message: u64) {
    static CHECKED: std::sync::Once = std::sync::Once::new();
    CHECKED.call_once(|| {
        let same = crate::forget::knows(client);
        crate::log(&format!("own_delete: Discord's drop uses the client the gateway showed: {}", if same { "yes" } else { "NO (clearing would use the wrong one)" }));
    });
    let skip = std::panic::catch_unwind(|| should_skip(channel, message)).unwrap_or(false);
    if skip { return; }
    let original: extern "C" fn(u64, u64, u64) = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    original(client, channel, message)
}

fn should_skip(channel: u64, message: u64) -> bool {
    if with(|m| matches!(m.get(&message), Some((_, Seen::Kept)))) {
        with(|m| m.remove(&message));
        crate::log("MessageLogger: kept your deleted message (the gateway's delete came first)");
        return true;
    }
    let wanted = crate::gateway::REWRITTEN.lock().map(|w| w.iter().any(|e| e == "MESSAGE_DELETE")).unwrap_or(false);
    if !wanted { return false; }
    let event = serde_json::json!({ "id": message.to_string(), "channel_id": channel.to_string() }).to_string();
    let Some((name, json)) = crate::native::rewrite(vec![("MESSAGE_DELETE".into(), event)]).into_iter().next().flatten() else { return false };
    with(|m| m.insert(message, (Instant::now(), Seen::Answered(name, json))));
    crate::log("MessageLogger: kept your deleted message (Discord's own drop skipped)");
    true
}

/// The gateway's MESSAGE_DELETE for `message`: what a plugin already made of
/// it when Discord dropped it locally, if it did.
pub fn answered(message: u64) -> Option<(String, String)> {
    with(|m| match m.remove(&message) {
        Some((_, Seen::Answered(name, json))) => Some((name, json)),
        Some(other) => { m.insert(message, other); None }
        None => None,
    })
}

/// The gateway's MESSAGE_DELETE for `message` was kept by a plugin: if
/// Discord drops it locally afterwards, that is skipped.
pub fn kept(message: u64) {
    with(|m| m.insert(message, (Instant::now(), Seen::Kept)));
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

    #[test]
    fn a_delete_is_answered_once() {
        with(|m| m.insert(7, (Instant::now(), Seen::Answered("MESSAGE_UPDATE".into(), "{}".into()))));
        assert_eq!(answered(7), Some(("MESSAGE_UPDATE".into(), "{}".into())));
        assert_eq!(answered(7), None);
        kept(8);
        assert_eq!(answered(8), None, "kept is not an answer");
        assert!(with(|m| m.contains_key(&8)));
    }

    #[test]
    fn delete_ids() {
        assert_eq!(delete_id(r#"{"id":"12","channel_id":"3"}"#), Some(12));
        assert_eq!(delete_id(r#"{"op":0,"t":"MESSAGE_DELETE","d":{"id":"12"}}"#), Some(12));
        assert_eq!(delete_id("{}"), None);
    }
}
