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
//! Order inside Discord's batch function (`+0x76dc878`, stable 687742):
//! `+0x7929d18` ("gateway.parse", the event in x1) decides what kind of event
//! it is, parses its JSON into Discord's own types (through `+0x7f50e70`) and
//! runs the observers; then `gateway.apply` (batch in x1) applies it. So
//! reading works at `gateway.apply`, but changing an event has to happen when
//! `+0x7929d18` starts (tested 2026-12-14): changing the JSON at
//! `gateway.apply` changes nothing on screen, and renaming the event at
//! `+0x7f50e70` is too late (a MESSAGE_DELETE renamed there was still applied
//! as a delete, while edits to its JSON showed). Vinny points every copy of
//! the event it finds at the new text and never frees the old: a copy it
//! missed then still holds valid memory (at worst a few KB leak).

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

/// Discord is about to handle one gateway event (`+0x7929d18`, the event in
/// x1). If a plugin rewrites events of its kind, it goes to the vinny thread
/// and comes back changed or not.
pub fn parse(regs: &[u64; 9]) {
    let wanted = REWRITTEN.lock().map(|w| w.clone()).unwrap_or_default();
    if wanted.is_empty() { return; }
    let Some((_, here, _)) = event_at(regs[1]) else { return };
    let copies = copies(regs);
    if !copies.contains(&regs[1]) {
        if wanted.contains(&here) {
            static N: AtomicU64 = AtomicU64::new(0);
            if N.fetch_add(1, Ordering::Relaxed) < 20 { crate::log(&format!("gateway: a {here} went by unchanged: its copies weren't clear ({} found)", copies.len())); }
        }
        return;
    }
    let Some((_, name, json)) = copies.first().and_then(|&a| event_at(a)) else { return };
    if name != here && wanted.contains(&here) {
        crate::log(&format!("gateway: a {here} went by unchanged: its first copy says {name}"));
    }
    if !wanted.contains(&name) { return; }
    let verdict = crate::native::rewrite(vec![(name.clone(), json)]).into_iter().next().flatten();
    if std::env::var_os("VINNY_GATEWAY_LOG").is_some() {
        crate::log(&format!("gateway.parse: {name}, {} copies, {}", copies.len(), if verdict.is_some() { "changed" } else { "kept" }));
    }
    let Some((new_name, json)) = verdict else { return };
    if unsafe { replace(&copies, &new_name, &json) } {
        let n = REWRITES.fetch_add(1, Ordering::Relaxed);
        if n < 20 { crate::log(&format!("gateway: rewrote a {name} as {new_name} (json {} bytes)", json.len())); }
    }
}

/// Discord's per-event step for stable 687742: (start, end, FNV of its code),
/// and the call to it in the batch function.
const PARSE: (u64, u64, u64) = (0x7929d18, 0x792bdb4, 0xb25f41e85bddbc11);
const PARSE_CALL: (u64, u64, u64) = (0x76e06fc, 0x76e0720, 0x744c6bf92079a0c8);

/// Hooks the parse step, if this is the build Vinny knows. `id` is a free probe id.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64, id: u64, hit: extern "C" fn(u64, *const [u64; 9])) -> Result<(), String> {
    for range in [PARSE, PARSE_CALL] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + PARSE.0)?;
    let hook = unsafe { vinny_hook::inline::probe((m.text_base + slide + PARSE.0) as usize, id, hit)? };
    std::mem::forget(hook);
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
        let mut e = fake("MESSAGE_DELETE", r#"{"id":"1"}"#);
        let mut copy = e.clone();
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
