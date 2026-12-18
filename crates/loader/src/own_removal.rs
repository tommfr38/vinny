//! Removals you make yourself, for RelationshipNotifier: Vencord patches
//! Discord's `removeRelationship`, `leaveGuild` and `closePrivateChannel` so a
//! friend you remove, a server you leave or a group you leave isn't told back
//! to you as if someone else did it.
//!
//! Stable 2.0.101652. Each is the one place Discord's HTTP client builds that
//! request (every caller reaches it, some through the client's trait table at
//! `+0x7c1ae5c`), with the id in x1:
//! - `DELETE /users/@me/relationships/{id}`: removing a friend, cancelling or
//!   ignoring a request, unblocking. It builds the path from the template at
//!   `+0x138f8611` and sends it with no body. The same path with a body is
//!   another function: a nickname (`relationships.rs:160`) or adding one (`:87`).
//! - `DELETE /users/@me/guilds/{id}` with `{"lurking": …}`: leaving a server
//!   (`guild_admin.rs:744`, template `+0x13917aa3`).
//! - `DELETE /channels/{id}` with `silent`: leaving a group (`group_dms.rs:161`).
//! - `POST /users/@me/channels/bulk-leave` with `channel_ids`: leaving several
//!   groups at once ("Clean Up Inactive Group DMs", `group_dms.rs:73`). Its
//!   ids are a slice, x1 its start and x2 its length (read from its one caller,
//!   `+0x67b1084`, which collects them into a Vec and passes its pointer and
//!   length; not measured, since that would leave groups).
//!
//! A probe notes the id and the account on screen (where you act from), and
//! lets Discord's call go on untouched. When that account's gateway event for
//! the same id arrives (RELATIONSHIP_REMOVE, GUILD_DELETE, CHANNEL_DELETE), the
//! copy plugins get says `"vinny_yours": true`. A note no event answers (the
//! request failed) is forgotten after two minutes, so it can't hide a later
//! real removal. Only while a running plugin asks for one of those events.
//! No id is logged (D15).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

type Range = (u64, u64, u64);

/// What you removed, by the event that tells of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind { Relationship, Server, Group }

impl Kind {
    fn event(self) -> &'static str {
        match self { Kind::Relationship => "RELATIONSHIP_REMOVE", Kind::Server => "GUILD_DELETE", Kind::Group => "CHANNEL_DELETE" }
    }
}

/// The events this marks.
pub const EVENTS: [&str; 3] = ["RELATIONSHIP_REMOVE", "GUILD_DELETE", "CHANNEL_DELETE"];

/// The request builders (whole functions), and the probe ids they get.
const BUILDERS: [(Range, Kind, u64); 4] = [
    ((0xc39a4dc, 0xc39a6c4, 0xd4ae51b9eceb6caa), Kind::Relationship, 210),
    ((0xc3bfe80, 0xc3c00ec, 0x7acdc202e3ba9ab1), Kind::Server, 211),
    ((0xc3b8c7c, 0xc3b8cb8, 0xc869344bb5ca8346), Kind::Group, 212),
    ((0xc3b8cb8, 0xc3b8cec, 0x5326bb96cdae2aec), Kind::Group, BULK),
];
/// The bulk-leave builder's probe: its ids are a slice (x1, x2), not one id.
const BULK: u64 = 214;

/// How long a removal waits for its event.
const WAIT: Duration = Duration::from_secs(120);
/// More than anyone removes in two minutes.
const MOST: usize = 256;

static ARMED: AtomicBool = AtomicBool::new(false);
static WANTED: AtomicBool = AtomicBool::new(false);
/// (account on screen, what, id, when).
static MADE: Mutex<Vec<(Option<u64>, Kind, u64, Instant)>> = Mutex::new(Vec::new());

/// The native host says whether a running plugin asks for one of [`EVENTS`].
pub fn set_wanted(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
    if !on { MADE.lock().unwrap_or_else(|e| e.into_inner()).clear(); }
}

fn note(made: &Mutex<Vec<(Option<u64>, Kind, u64, Instant)>>, account: Option<u64>, kind: Kind, id: u64, now: Instant) {
    let mut made = made.lock().unwrap_or_else(|e| e.into_inner());
    made.retain(|m| now.duration_since(m.3) < WAIT && !(m.0 == account && m.1 == kind && m.2 == id));
    if made.len() >= MOST { made.remove(0); }
    made.push((account, kind, id, now));
}

extern "C" fn built(probe: u64, regs: *const [u64; 9]) {
    if !WANTED.load(Ordering::Relaxed) || regs.is_null() { return; }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(&(_, kind, _)) = BUILDERS.iter().find(|b| b.2 == probe) else { return };
        let (x1, x2) = unsafe { ((*regs)[1], (*regs)[2]) };
        let ids = if probe == BULK { many(x1, x2) } else { vec![x1] };
        let account = crate::gateway::screen_account();
        let now = Instant::now();
        for id in ids.into_iter().filter(|&id| id != 0) { note(&MADE, account, kind, id, now); }
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 10 { crate::log(&format!("own removal: you removed a {kind:?} (watching for its event)")); }
    }));
}

/// The ids of a slice of channel ids (`start`, `len`), at most [`MOST`].
fn many(start: u64, len: u64) -> Vec<u64> {
    if start == 0 || len == 0 || len > MOST as u64 { return vec![]; }
    let Some(bytes) = vinny_hook::inline::safe_read(start, len as usize * 8) else { return vec![] };
    bytes.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect()
}

/// An event's "d": payloads arrive whole ({"t","s","op","d"}) or as just that.
fn body(event: &mut Value) -> &mut Value {
    if event.get("op").is_some() && event.get("d").is_some() { &mut event["d"] } else { event }
}

/// The id of what an event of `kind` removes, if it is a removal (a server
/// only down for a while isn't).
fn removed(kind: Kind, d: &Value) -> Option<u64> {
    if kind == Kind::Server && d.get("unavailable").and_then(Value::as_bool) == Some(true) { return None; }
    d.get("id")?.as_str()?.parse().ok()
}

/// The events of a batch for `me`'s client, with `"vinny_yours": true` in each
/// that tells of a removal you made. Never panics.
pub fn mark(events: Vec<(String, String)>, me: Option<u64>) -> Vec<(String, String)> {
    if !ARMED.load(Ordering::Relaxed) || !WANTED.load(Ordering::Relaxed) { return events; }
    mark_from(&MADE, events, me, Instant::now())
}

fn mark_from(made: &Mutex<Vec<(Option<u64>, Kind, u64, Instant)>>, mut events: Vec<(String, String)>, me: Option<u64>, now: Instant) -> Vec<(String, String)> {
    for (name, json) in events.iter_mut() {
        let Some(kind) = [Kind::Relationship, Kind::Server, Kind::Group].into_iter().find(|k| k.event() == name) else { continue };
        let marked = catch_unwind(AssertUnwindSafe(|| {
            let mut event: Value = serde_json::from_str(json).ok()?;
            let d = body(&mut event);
            let id = removed(kind, d)?;
            {
                let mut made = made.lock().unwrap_or_else(|e| e.into_inner());
                made.retain(|m| now.duration_since(m.3) < WAIT);
                let at = made.iter().position(|m| m.0 == me && m.1 == kind && m.2 == id)?;
                made.remove(at);
            }
            d.as_object_mut()?.insert("vinny_yours".into(), true.into());
            Some(event.to_string())
        }));
        if let Ok(Some(marked)) = marked { *json = marked; }
    }
    events
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = BUILDERS.iter().map(|b| b.0).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    for (r, _, _) in BUILDERS {
        vinny_hook::points::hookable(m, m.text_base + r.0)?;
    }
    for (r, _, probe) in BUILDERS {
        std::mem::forget(unsafe { vinny_hook::inline::probe((m.text_base + slide + r.0) as usize, probe, built)? });
    }
    ARMED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(name: &str, json: &str) -> Vec<(String, String)> { vec![(name.into(), json.into())] }
    fn yours(events: &[(String, String)]) -> bool {
        let v: Value = serde_json::from_str(&events[0].1).unwrap();
        let d = if v.get("op").is_some() { &v["d"] } else { &v };
        d.get("vinny_yours") == Some(&Value::Bool(true))
    }

    #[test]
    fn your_removal_is_marked_once_for_that_account() {
        let made = Mutex::new(Vec::new());
        let now = Instant::now();
        note(&made, Some(1), Kind::Relationship, 42, now);
        assert!(!yours(&mark_from(&made, ev("RELATIONSHIP_REMOVE", r#"{"id":"42","type":1}"#), Some(2), now)), "another account's");
        assert!(!yours(&mark_from(&made, ev("GUILD_DELETE", r#"{"id":"42"}"#), Some(1), now)), "another kind");
        assert!(yours(&mark_from(&made, ev("RELATIONSHIP_REMOVE", r#"{"id":"42","type":1}"#), Some(1), now)));
        assert!(!yours(&mark_from(&made, ev("RELATIONSHIP_REMOVE", r#"{"id":"42","type":1}"#), Some(1), now)), "once");
    }

    #[test]
    fn servers_groups_and_whole_payloads() {
        let made = Mutex::new(Vec::new());
        let now = Instant::now();
        note(&made, Some(1), Kind::Server, 7, now);
        assert!(!yours(&mark_from(&made, ev("GUILD_DELETE", r#"{"id":"7","unavailable":true}"#), Some(1), now)), "an outage isn't your leave");
        assert!(yours(&mark_from(&made, ev("GUILD_DELETE", r#"{"op":0,"t":"GUILD_DELETE","d":{"id":"7"}}"#), Some(1), now)));
        note(&made, Some(1), Kind::Group, 9, now);
        assert!(yours(&mark_from(&made, ev("CHANNEL_DELETE", r#"{"id":"9","type":3}"#), Some(1), now)));
    }

    #[test]
    fn a_bulk_leaves_ids_are_each_noted() {
        let ids: [u64; 3] = [11, 0, 13];
        assert_eq!(many(ids.as_ptr() as u64, 3), [11, 0, 13]);
        assert!(many(0, 3).is_empty() && many(ids.as_ptr() as u64, 0).is_empty() && many(ids.as_ptr() as u64, MOST as u64 + 1).is_empty());
    }

    #[test]
    fn a_removal_no_event_answers_is_forgotten() {
        let made = Mutex::new(Vec::new());
        let then = Instant::now();
        note(&made, Some(1), Kind::Relationship, 42, then);
        let later = then + WAIT + Duration::from_secs(1);
        assert!(!yours(&mark_from(&made, ev("RELATIONSHIP_REMOVE", r#"{"id":"42","type":1}"#), Some(1), later)));
        assert!(made.lock().unwrap().is_empty());
    }

    #[test]
    fn other_events_and_bad_json_pass_untouched() {
        let made = Mutex::new(Vec::new());
        let now = Instant::now();
        note(&made, Some(1), Kind::Group, 9, now);
        for (name, json) in [("MESSAGE_CREATE", r#"{"id":"9"}"#), ("CHANNEL_DELETE", "not json"), ("CHANNEL_DELETE", r#"{"id":9}"#)] {
            assert_eq!(mark_from(&made, ev(name, json), Some(1), now), ev(name, json));
        }
    }

    /// Needs the frozen copy of stable 2.0.101652.
    #[test]
    #[ignore]
    fn the_builders_are_the_frozen_builds() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101652/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).expect("the frozen build");
        for (r, _, _) in BUILDERS {
            assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0);
            vinny_hook::points::hookable(&m, m.text_base + r.0).expect("hookable");
        }
        // The bulk-leave builder boxes the future whose poll builds `/users/@me/channels/bulk-leave`.
        let text = m.section("__TEXT", "__text").unwrap();
        let word = |off: u64| { let at = (text.offset + m.text_base + off - text.addr) as usize; u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) };
        let call = (0xc3b8cb8..0xc3b8cec).step_by(4).find_map(|off: u64| { let w = word(off); (w >> 26 == 0b100101).then(|| (off as i64 + (((w & 0x03ff_ffff) << 6) as i32 >> 6) as i64 * 4) as u64) });
        assert_eq!(call, Some(0xc22c324), "the bulk-leave boxing");
        let data = |vm: u64| { let s = m.sections.iter().find(|s| s.addr <= vm && vm < s.addr + s.size).unwrap(); let at = (s.offset + vm - s.addr) as usize; u64::from_le_bytes(file[at..at + 8].try_into().unwrap()) & 0xf_ffff_ffff };
        assert_eq!(data(m.text_base + 0x18f1c800).wrapping_sub(m.text_base) & 0xfff_ffff, 0xc34bf90, "its vtable's poll");
        let path = b"/users/@me/channels/bulk-leave";
        assert!(file.windows(path.len()).any(|w| w == path));
    }
}
