//! Gateway events: read out of Phoenix's event batches, and rewritten before
//! Discord parses them.
//!
//! Layout (found with `vinny --inspect`, Phoenix build of 2026-12): a batch is a
//! Vec of events `{cap, ptr, len}`; each event starts
//! `[?, seq, name.cap, name.ptr, name.len, ?, ?, json.ptr, json.len, ...]`.
//! The name is a `String`; the JSON is its own `malloc` block (allocated by the
//! gateway's reader, `+0x884fb00`). Everything is read with `safe_read` and
//! validated (an uppercase event name, JSON that starts with `{` or `[`), so a
//! layout change yields no events instead of a crash.
//!
//! Order inside Discord's batch function (`+0x76dc878`, stable 687742): a
//! batch holds the events that arrived together (often one, sometimes two to
//! five). `+0x7929d18` ("gateway.parse", the first event in x1) runs once per
//! batch and loops over ALL its events: for each, it copies the event to its
//! stack, calls connection.rs's per-event "dispatch" closure (`+0x76b86a4`,
//! the copy in x1), then decides the kind from the name (`+0x9810094`) and
//! parses the JSON into Discord's types (`+0x7f50e70`) and applies it. It
//! returns the batch, which `gateway.apply` (batch in x1) only finishes
//! (seen with lldb 2026-12-15: two JSON parses in one parse call for a batch
//! of two; renaming a later event at `gateway.apply` is too late, it's gone
//! from the screen). So the first event is changed when `+0x7929d18` starts
//! (tested 2026-12-14: renaming it at `+0x7f50e70` is too late), and every
//! later one when the dispatch closure starts, in the loop's copies; the batch
//! `gateway.apply` gets is then brought in line. Vinny points every copy of an
//! event it finds at the new text and never frees the old: a copy it missed
//! then still holds valid memory (at worst a few KB leak).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use vinny_hook::inline::safe_read;

fn word(b: &[u8], i: usize) -> u64 { u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()) }

/// (seq, name, json) of one event at `addr`, if it looks right.
fn event_at(addr: u64) -> Option<(u64, String, String)> {
    let w = safe_read(addr, 9 * 8)?;
    let (seq, name_ptr, name_len, json_ptr, json_len) = (word(&w, 1), word(&w, 3), word(&w, 4), word(&w, 7), word(&w, 8));
    if name_len == 0 || name_len > 64 || json_len == 0 || json_len > 64 << 20 { return None; }
    let name = safe_read(name_ptr, name_len as usize)?;
    if !name.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_') { return None; }
    let json = safe_read(json_ptr, json_len as usize)?;
    if !matches!(json.first(), Some(b'{') | Some(b'[')) { return None; }
    Some((seq, String::from_utf8(name).ok()?, String::from_utf8(json).ok()?))
}

/// Size of one event in the batch, learned from the first batch with two events.
static STRIDE: AtomicUsize = AtomicUsize::new(0);

/// Addresses of the events in one batch (`batch` = the address of its Vec).
fn event_addrs(batch: u64) -> Vec<u64> {
    let Some(v) = safe_read(batch, 24) else { return vec![] };
    let (ptr, len) = (word(&v, 1), word(&v, 2) as usize);
    if len == 0 || len > 4096 { return vec![]; }
    let Some(first) = event_at(ptr) else { return vec![] };
    let mut out = vec![ptr];
    if len > 1 {
        let mut stride = STRIDE.load(Ordering::Relaxed);
        if stride == 0 {
            // The next event is the one whose sequence number follows the first's.
            stride = (8..=128).map(|k| k * 8).find(|&s| event_at(ptr + s as u64).is_some_and(|e| e.0 == first.0 + 1)).unwrap_or(0);
            if stride == 0 { return out; }
            STRIDE.store(stride, Ordering::Relaxed);
        }
        for i in 1..len {
            let a = ptr + (i * stride) as u64;
            if event_at(a).is_none() { break; }
            out.push(a);
        }
    }
    out
}

/// The events in one `gateway.apply` call: (name, json).
pub fn read_batch(x1: u64) -> Vec<(String, String)> {
    event_addrs(x1).into_iter().filter_map(event_at).map(|(_, n, j)| (n, j)).collect()
}

/// Events a running plugin rewrites (published by the native host).
pub static REWRITTEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Whether the hook in front of Discord's parsing is in place.
pub static PARSE_HOOKED: AtomicBool = AtomicBool::new(false);
static REWRITES: AtomicU64 = AtomicU64::new(0);
/// Your account's id, once known (READY never reaches Vinny's hooks: it
/// comes from Rich Presence's handshake instead, so only while a status is
/// set); 0 until then. Only Ignore Self needs it.
static ME: AtomicU64 = AtomicU64::new(0);
pub fn me() -> Option<u64> { Some(ME.load(Ordering::Relaxed)).filter(|&id| id != 0) }
pub fn set_me(id: u64) { ME.store(id, Ordering::Relaxed); }

unsafe extern "C" {
    #[link_name = "malloc"] fn c_malloc(n: usize) -> *mut std::ffi::c_void;
    #[link_name = "free"] fn c_free(p: *mut std::ffi::c_void);
}

/// A copy of `bytes` in a `malloc` block (Discord frees its strings with the system `free`).
fn malloc_copy(bytes: &[u8]) -> Option<u64> {
    let p = unsafe { c_malloc(bytes.len().max(1)) } as *mut u8;
    if p.is_null() { return None; }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
    Some(p as u64)
}

/// Gives the event (every copy in `copies`, which share one name and JSON) a
/// new name and JSON. The old blocks are left alone (see the module notes).
unsafe fn replace(copies: &[u64], name: &str, json: &str) -> bool {
    let Some(first) = copies.first().and_then(|&a| safe_read(a, 9 * 8)) else { return false };
    let (name_ptr, name_len) = (word(&first, 3), word(&first, 4));
    let Some(new_json) = malloc_copy(json.as_bytes()) else { return false };
    let same_name = safe_read(name_ptr, name_len as usize).is_some_and(|b| b == name.as_bytes());
    let new_name = if same_name || name.len() as u64 == name_len {
        // Same length (MESSAGE_DELETE → MESSAGE_UPDATE): in place, so every copy sees it.
        if !same_name { unsafe { std::ptr::copy_nonoverlapping(name.as_ptr(), name_ptr as *mut u8, name.len()) }; }
        None
    } else {
        match malloc_copy(name.as_bytes()) {
            Some(p) => Some(p),
            None => { unsafe { c_free(new_json as *mut _) }; return false }
        }
    };
    for &a in copies {
        let slot = |i: usize| (a + i as u64 * 8) as *mut u64;
        unsafe {
            if let Some(p) = new_name { *slot(2) = name.len() as u64; *slot(3) = p; *slot(4) = name.len() as u64; }
            *slot(7) = new_json;
            *slot(8) = json.len() as u64;
        }
    }
    true
}

/// Copies of the one event a parse call is about (x1 points at it): inside the
/// first 64 words of x0 and x1, or pointed to from them. Old copies of earlier events can lie
/// around too, so the copies are grouped by JSON block: the biggest group is
/// the event (seen: 5 to 7 copies); if two groups tie, none is.
fn copies(regs: &[u64; 9]) -> Vec<u64> {
    let mut found: Vec<(u64, u64)> = vec![];
    for &r in &regs[..2] {
        let Some(b) = safe_read(r, 64 * 8) else { continue };
        for k in 0..62 {
            for a in [r + k as u64 * 8, word(&b, k)] {
                if found.iter().any(|(x, _)| *x == a) || event_at(a).is_none() { continue; }
                if let Some(j) = safe_read(a + 7 * 8, 8) { found.push((a, word(&j, 0))); }
            }
        }
    }
    let size = |j: u64| found.iter().filter(|(_, x)| *x == j).count();
    let Some(&(_, best)) = found.iter().max_by_key(|(_, j)| size(*j)) else { return vec![] };
    if found.iter().any(|(_, j)| *j != best && size(*j) == size(best)) { return vec![]; }
    found.iter().filter(|(_, j)| *j == best).map(|(a, _)| *a).collect()
}

/// Message ids whose MESSAGE_CREATE came by here (the latest few thousand).
static CREATED: Mutex<Option<(std::collections::HashSet<u64>, std::collections::VecDeque<u64>)>> = Mutex::new(None);
/// When Vinny started, as a Discord id would carry it (ms since 2015).
static STARTED_MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// Checks Vinny sees every message's MESSAGE_CREATE: an edit or delete of a
/// message written after Vinny started, whose create never came by here,
/// means one was missed (MessageLogger can't keep what it never saw). Logs
/// counts only.
fn watch(name: &str, json: &str) {
    if !matches!(name, "MESSAGE_CREATE" | "MESSAGE_UPDATE" | "MESSAGE_DELETE") { return; }
    let started = *STARTED_MS.get_or_init(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        now.saturating_sub(1_420_070_400_000)
    });
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return };
    let d = if v.get("op").is_some() { &v["d"] } else { &v };
    if let Some(ch) = d.get("channel_id").and_then(|i| i.as_str()).and_then(|i| i.parse::<u64>().ok()) { crate::forget::channel_seen(ch); }
    let Some(id) = d.get("id").and_then(|i| i.as_str()).and_then(|i| i.parse::<u64>().ok()) else { return };
    let mut c = CREATED.lock().unwrap_or_else(|e| e.into_inner());
    let (set, order) = c.get_or_insert_with(Default::default);
    if name == "MESSAGE_CREATE" {
        if set.insert(id) { order.push_back(id); }
        while order.len() > 5000 { if let Some(old) = order.pop_front() { set.remove(&old); } }
        return;
    }
    let edit = name == "MESSAGE_UPDATE" && d.get("edited_timestamp").is_some_and(|e| !e.is_null());
    if (edit || name == "MESSAGE_DELETE") && (id >> 22) > started && !set.contains(&id) {
        static MISSED: AtomicU64 = AtomicU64::new(0);
        let n = MISSED.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 10 { crate::log(&format!("gateway: a {name} for a message sent since Vinny started whose MESSAGE_CREATE never came by ({n} so far)")); }
    }
}

/// How plugins are asked about events: `native::rewrite`, or a stand-in in tests.
type Rewrite<'a> = &'a dyn Fn(Vec<(String, String)>) -> Vec<Option<(String, String)>>;

/// One event rewritten in the batch this thread is parsing: its sequence
/// number, its JSON block before, and what it became.
struct Done { seq: u64, old_json: u64, name: String, json: String }

thread_local! {
    /// The event the parse hook settled (sequence number), so the dispatch
    /// hook doesn't ask plugins about it a second time.
    static SETTLED: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// Events rewritten in the current batch (parse, then apply, run on one thread).
    static DONE: std::cell::RefCell<Vec<Done>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Runs the plugins on one event and writes their answer into every copy of
/// it (`copies`, all holding `name` and `json`). A delete you made in Vinny
/// may have been answered already, when Discord went to drop the message
/// itself (see `own_delete`).
fn rewrite_at(copies: &[u64], name: String, json: String, at: &str, rewrite: Rewrite) {
    let Some((seq, old_json)) = copies.first().and_then(|&a| safe_read(a, 9 * 8)).map(|w| (word(&w, 1), word(&w, 7))) else { return };
    let deleted = if name == "MESSAGE_DELETE" { crate::own_delete::delete_id(&json) } else { None };
    let verdict = match deleted.and_then(crate::own_delete::answered) {
        Some(answer) => Some(answer),
        None => {
            let v = rewrite(vec![(name.clone(), json)]).into_iter().next().flatten();
            if let (Some(id), Some(_)) = (deleted, &v) { crate::own_delete::kept(id); }
            v
        }
    };
    if std::env::var_os("VINNY_GATEWAY_LOG").is_some() {
        crate::log(&format!("gateway.{at}: {name}, {} copies, {}", copies.len(), if verdict.is_some() { "changed" } else { "kept" }));
    }
    let Some((new_name, json)) = verdict else { return };
    if unsafe { replace(copies, &new_name, &json) } {
        let n = REWRITES.fetch_add(1, Ordering::Relaxed);
        if n < 20 { crate::log(&format!("gateway: rewrote a {name} as {new_name} (json {} bytes, at {at})", json.len())); }
        DONE.with(|d| d.borrow_mut().push(Done { seq, old_json, name: new_name, json }));
    }
}

/// Discord is about to parse a batch (`+0x7929d18`, its first event in x1).
/// The first event is rewritten here, in every copy of it around: if a plugin
/// rewrites events of its kind, it goes to the vinny thread and comes back
/// changed or not. If its copies aren't clear, `dispatch` handles it.
pub fn parse(regs: &[u64; 9]) {
    DONE.with(|d| d.borrow_mut().clear());
    SETTLED.with(|s| s.set(None));
    crate::forget::seen(regs[0]);
    let wanted = REWRITTEN.lock().map(|w| w.clone()).unwrap_or_default();
    if wanted.is_empty() { return; }
    let Some((seq, here, _)) = event_at(regs[1]) else { return };
    let copies = copies(regs);
    let first_is_other = copies.first().and_then(|&a| event_at(a)).is_some_and(|(_, n, _)| n != here);
    if !copies.contains(&regs[1]) || first_is_other { return; }
    let Some((_, name, json)) = copies.first().and_then(|&a| event_at(a)) else { return };
    watch(&name, &json);
    SETTLED.with(|s| s.set(Some(seq)));
    if !wanted.contains(&name) { return; }
    rewrite_at(&copies, name, json, "parse", &crate::native::rewrite);
}

/// Discord's parse loop is about to handle one event (connection.rs's
/// dispatch closure, `+0x76b86a4`, the loop's copy of the event in x1).
/// Every event but the one `parse` settled is rewritten here.
pub fn dispatch(regs: &[u64; 9]) {
    let wanted = REWRITTEN.lock().map(|w| w.clone()).unwrap_or_default();
    if wanted.is_empty() { return; }
    in_loop(regs[1], &wanted, &crate::native::rewrite);
}

/// Where the parse loop keeps the event it's on, from its copy at `sp+0x260`
/// (x1 of the dispatch closure): another copy at `x26+0x128` = `sp+0x218`,
/// and the one it was taken from (`[sp+0xa0]` points at its second word).
/// Offsets of `+0x7929d18` in stable 687742, guarded by `PARSE`'s hash.
fn loop_copies(event: u64) -> Vec<u64> {
    let Some(w) = safe_read(event, 9 * 8) else { return vec![] };
    let (seq, name_ptr, json_ptr) = (word(&w, 1), word(&w, 3), word(&w, 7));
    let source = safe_read(event.wrapping_sub(0x260 - 0xa0), 8).map(|b| word(&b, 0).wrapping_sub(8));
    let same = |a: u64| safe_read(a, 9 * 8).is_some_and(|c| word(&c, 1) == seq && word(&c, 3) == name_ptr && word(&c, 7) == json_ptr);
    let mut out = vec![event];
    for a in [Some(event.wrapping_sub(0x48)), source].into_iter().flatten() {
        if !out.contains(&a) && same(a) { out.push(a); }
    }
    out
}

/// One event of the parse loop, through the plugins that want it.
fn in_loop(event: u64, wanted: &[String], rewrite: Rewrite) {
    let Some((seq, name, json)) = event_at(event) else { return };
    if SETTLED.with(|s| s.get()) == Some(seq) { return; }
    watch(&name, &json);
    if wanted.contains(&name) { rewrite_at(&loop_copies(event), name, json, "dispatch", rewrite); }
}

/// Discord is about to apply a batch (`gateway.apply`, the batch in x1): an
/// event rewritten in the loop may still be the old one in the batch (a copy
/// the loop didn't show); it gets the same new name and JSON, so what Discord
/// keeps matches what it applied. Plugins aren't asked again.
pub fn apply(batch: u64) {
    let done = DONE.with(|d| std::mem::take(&mut *d.borrow_mut()));
    if done.is_empty() { return; }
    for a in event_addrs(batch) {
        let Some(w) = safe_read(a, 9 * 8) else { continue };
        let Some(d) = done.iter().find(|d| d.seq == word(&w, 1) && d.old_json == word(&w, 7)) else { continue };
        if unsafe { replace(&[a], &d.name, &d.json) } {
            static N: AtomicU64 = AtomicU64::new(0);
            if N.fetch_add(1, Ordering::Relaxed) < 5 { crate::log(&format!("gateway.apply: the batch still held the old event; now a {} too", d.name)); }
        }
    }
}

/// Discord's per-event step for stable 687742: (start, end, FNV of its code),
/// the call to it in the batch function, and the per-event dispatch closure
/// its loop calls.
const PARSE: (u64, u64, u64) = (0x7929d18, 0x792bdb4, 0xb25f41e85bddbc11);
const PARSE_CALL: (u64, u64, u64) = (0x76e06fc, 0x76e0720, 0x744c6bf92079a0c8);
const DISPATCH: (u64, u64, u64) = (0x76b86a4, 0x76b8810, 0xba6202e8e5a81e3b);

/// Hooks the parse step and its per-event closure, if this is the build
/// Vinny knows. `ids` are two free probe ids (parse, dispatch).
pub fn install(m: &vinny_hook::macho::MachO, slide: u64, ids: (u64, u64), hit: extern "C" fn(u64, *const [u64; 9])) -> Result<(), String> {
    for range in [PARSE, PARSE_CALL, DISPATCH] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + PARSE.0)?;
    vinny_hook::points::hookable(m, m.text_base + DISPATCH.0)?;
    std::mem::forget(unsafe { vinny_hook::inline::probe((m.text_base + slide + DISPATCH.0) as usize, ids.1, hit)? });
    std::mem::forget(unsafe { vinny_hook::inline::probe((m.text_base + slide + PARSE.0) as usize, ids.0, hit)? });
    PARSE_HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

/// Research (VINNY_SCAN_ADDR=<offset>): where events sit among a function's
/// arguments: x0..x7, inside the first 64 words of each, and one pointer
/// further. Event names, sizes and addresses only.
pub fn scan(label: &str, regs: &[u64; 9]) {
    static N: AtomicU64 = AtomicU64::new(0);
    if N.fetch_add(1, Ordering::Relaxed) >= 40 { return; }
    let describe = |a: u64, e: (u64, String, String)| format!("{} #{} {}b at {a:#x} json {:#x}", e.1, e.0, e.2.len(), safe_read(a + 56, 8).map_or(0, |b| word(&b, 0)));
    let mut found = vec![];
    for (i, &r) in regs.iter().enumerate().take(8) {
        if !event_addrs(r).is_empty() { found.push(format!("x{i}=batch")); }
        let Some(b) = safe_read(r, 64 * 8) else { continue };
        for k in 0..62 {
            let a = r + k as u64 * 8;
            if !event_addrs(a).is_empty() { found.push(format!("x{i}+{:#x}=batch", k * 8)); }
            if let Some(e) = event_at(a) { found.push(format!("x{i}+{:#x}=event({})", k * 8, describe(a, e))); }
            let p = word(&b, k);
            if !event_addrs(p).is_empty() { found.push(format!("*(x{i}+{:#x})=batch", k * 8)); }
            if let Some(e) = event_at(p) { found.push(format!("*(x{i}+{:#x})=event({})", k * 8, describe(p, e))); }
        }
    }
    crate::log(&format!("scan {label}: {}", if found.is_empty() { "nothing".into() } else { found.join(" ") }));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake event in memory, laid out like Discord's.
    fn fake(name: &str, json: &str) -> Box<[u64; 16]> {
        let n = malloc_copy(name.as_bytes()).unwrap();
        let j = malloc_copy(json.as_bytes()).unwrap();
        Box::new([1, 7, name.len() as u64, n, name.len() as u64, 0, 0, j, json.len() as u64, 0, 0, 0, 0, 0, 0, 0])
    }
    fn free_all(ps: &[u64]) { for &p in ps { unsafe { c_free(p as *mut _) } } }

    #[test]
    fn replaces_name_and_json_in_every_copy() {
        let f = fake("MESSAGE_DELETE", r#"{"id":"1"}"#);
        // Each copy at the start of a zeroed 64-word block: `copies` reads 64
        // words from each, which must not run into other tests' memory.
        let (mut e, mut copy) = (Box::new([0u64; 64]), Box::new([0u64; 64]));
        e[..16].copy_from_slice(&f[..]);
        copy[..16].copy_from_slice(&f[..]);
        let (old_name, old_json) = (e[3], e[7]);
        let (a, b) = (e.as_mut_ptr() as u64, copy.as_mut_ptr() as u64);
        let found = copies(&[a, b, 0, 0, 0, 0, 0, 0, 0]);
        assert!(found.contains(&a) && found.contains(&b));
        assert!(unsafe { replace(&[a, b], "MESSAGE_UPDATE", r#"{"id":"1","content":"hi"}"#) });
        for x in [a, b] {
            let (seq, name, json) = event_at(x).unwrap();
            assert_eq!((seq, name.as_str(), json.as_str()), (7, "MESSAGE_UPDATE", r#"{"id":"1","content":"hi"}"#));
        }
        assert_eq!(e[3], old_name, "same length: written in place");
        let first_new = e[7];
        assert!(unsafe { replace(&[a, b], "MESSAGE_DELETE_BULK", "{}") });
        assert_eq!(event_at(b).unwrap().1, "MESSAGE_DELETE_BULK", "longer: a new block");
        assert_eq!(e[3], copy[3]);
        free_all(&[old_name, old_json, first_new, e[3], e[7]]);
    }

    #[test]
    fn copies_are_the_biggest_group() {
        // x0: two copies of the event and one old event; x1 points at a third copy.
        let e = fake("MESSAGE_CREATE", "{}");
        let old = fake("MESSAGE_DELETE", "{}");
        let mut x0 = [0u64; 64];
        x0[..16].copy_from_slice(&e[..]);
        x0[16..32].copy_from_slice(&e[..]);
        x0[32..48].copy_from_slice(&old[..]);
        let third = e.clone();
        let mut x1 = [0u64; 64];
        x1[5] = third.as_ptr() as u64;
        let found = copies(&[x0.as_ptr() as u64, x1.as_ptr() as u64, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(found, [x0.as_ptr() as u64, x0.as_ptr() as u64 + 128, third.as_ptr() as u64]);
        // A tie: don't guess.
        let mut tie = [0u64; 64];
        tie[..16].copy_from_slice(&e[..]);
        tie[16..32].copy_from_slice(&old[..]);
        assert!(copies(&[tie.as_ptr() as u64, 0, 0, 0, 0, 0, 0, 0, 0]).is_empty());
        free_all(&[e[3], e[7], old[3], old[7]]);
    }

    /// Plugins that keep creates and turn deletes into updates, recording what they were asked.
    fn deletes_kept(asked: &Mutex<Vec<String>>) -> impl Fn(Vec<(String, String)>) -> Vec<Option<(String, String)>> + '_ {
        move |evs| evs.into_iter().map(|(n, j)| {
            asked.lock().unwrap().push(n.clone());
            (n == "MESSAGE_DELETE").then(|| ("MESSAGE_UPDATE".to_string(), j.replace('}', r#","deleted":true}"#)))
        }).collect()
    }
    const WANTED: [&str; 2] = ["MESSAGE_CREATE", "MESSAGE_DELETE"];

    /// A fake parse-loop frame: the event at +0x260, its copy at +0x218, and
    /// at +0xa0 a pointer to the second word of the event it was taken from.
    fn loop_frame(e: &[u64; 16], source: &[u64; 16]) -> Box<[u64; 0x100]> {
        let mut f = Box::new([0u64; 0x100]);
        f[0x260 / 8..0x260 / 8 + 16].copy_from_slice(&e[..]);
        f[0x218 / 8..0x218 / 8 + 9].copy_from_slice(&e[..9]);
        f[0xa0 / 8] = source.as_ptr() as u64 + 8;
        f
    }

    #[test]
    fn the_loop_rewrites_every_copy_of_its_event() {
        let e = fake("MESSAGE_DELETE", r#"{"id":"900003"}"#);
        let source = e.clone();
        let mut frame = loop_frame(&e, &source);
        let at = frame.as_mut_ptr() as u64;
        let asked = Mutex::new(vec![]);
        let wanted = WANTED.map(String::from);
        in_loop(at + 0x260, &wanted, &deletes_kept(&asked));
        assert_eq!(*asked.lock().unwrap(), ["MESSAGE_DELETE"]);
        for copy in [at + 0x260, at + 0x218, source.as_ptr() as u64] {
            let (_, name, json) = event_at(copy).unwrap();
            assert_eq!((name.as_str(), json.as_str()), ("MESSAGE_UPDATE", r#"{"id":"900003","deleted":true}"#));
        }
        // A copy of another event at +0x218 (an earlier one) is left alone.
        let other = fake("MESSAGE_CREATE", r#"{"id":"900004"}"#);
        let mut frame2 = loop_frame(&fake("MESSAGE_DELETE", r#"{"id":"900005"}"#), &source);
        frame2[0x218 / 8..0x218 / 8 + 9].copy_from_slice(&other[..9]);
        let at2 = frame2.as_mut_ptr() as u64;
        assert_eq!(loop_copies(at2 + 0x260), [at2 + 0x260]);
        DONE.with(|d| d.borrow_mut().clear());
        free_all(&[e[3], e[7], frame[0x260 / 8 + 7], other[3], other[7], frame2[0x260 / 8 + 3], frame2[0x260 / 8 + 7]]);
    }

    #[test]
    fn the_event_parse_settled_isnt_asked_again() {
        let e = fake("MESSAGE_DELETE", r#"{"id":"900006"}"#);
        let mut frame = loop_frame(&e, &e);
        SETTLED.with(|s| s.set(Some(7)));
        let asked = Mutex::new(vec![]);
        in_loop(frame.as_mut_ptr() as u64 + 0x260, &WANTED.map(String::from), &deletes_kept(&asked));
        assert!(asked.lock().unwrap().is_empty());
        assert_eq!(event_at(frame.as_ptr() as u64 + 0x260).unwrap().1, "MESSAGE_DELETE");
        SETTLED.with(|s| s.set(None));
        free_all(&[e[3], e[7]]);
    }

    #[test]
    fn apply_brings_the_batch_in_line() {
        // The loop rewrote an event; the batch holds a copy it didn't show.
        let e = fake("MESSAGE_DELETE", r#"{"id":"900007"}"#);
        let mut in_batch = [0u64; 22];
        in_batch[..16].copy_from_slice(&e[..]);
        let elsewhere = fake("MESSAGE_CREATE", "{}");
        let mut frame = loop_frame(&e, &elsewhere);
        let asked = Mutex::new(vec![]);
        in_loop(frame.as_mut_ptr() as u64 + 0x260, &WANTED.map(String::from), &deletes_kept(&asked));
        assert_eq!(event_at(in_batch.as_ptr() as u64).unwrap().2, r#"{"id":"900007"}"#, "not reached by the loop");
        let vec = [1u64, in_batch.as_ptr() as u64, 1];
        apply(vec.as_ptr() as u64);
        let (_, name, json) = event_at(in_batch.as_ptr() as u64).unwrap();
        assert_eq!((name.as_str(), json.as_str()), ("MESSAGE_UPDATE", r#"{"id":"900007","deleted":true}"#));
        assert_eq!(asked.lock().unwrap().len(), 1, "plugins asked once");
        assert!(DONE.with(|d| d.borrow().is_empty()));
        free_all(&[e[3], e[7], frame[0x260 / 8 + 7], in_batch[7], elsewhere[3], elsewhere[7]]);
    }

    #[test]
    fn reads_a_batch() {
        let events = [fake("MESSAGE_CREATE", "{}"), fake("TYPING_START", "{}")];
        let mut buf = [0u64; 32];
        buf[..16].copy_from_slice(&events[0][..]);
        buf[16..].copy_from_slice(&events[1][..]);
        buf[17] = 8;
        let vec = [2u64, buf.as_ptr() as u64, 2];
        let got: Vec<String> = read_batch(vec.as_ptr() as u64).into_iter().map(|(n, _)| n).collect();
        assert_eq!(got, ["MESSAGE_CREATE", "TYPING_START"]);
        for e in &events { free_all(&[e[3], e[7]]); }
    }
}
