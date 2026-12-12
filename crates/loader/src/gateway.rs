//! Reads gateway events out of Phoenix's `gateway.apply` arguments.
//!
//! Layout (found with `vinny --inspect`, Phoenix build of 2026-12): x1 points at
//! a Vec of events `{cap, ptr, len}`; each event starts
//! `[?, seq, name.cap, name.ptr, name.len, ?, ?, json.ptr, json.len, ...]`.
//! Everything is read with `safe_read` and validated (an uppercase event name,
//! JSON that starts with `{` or `[`), so a layout change yields no events
//! instead of a crash.

use std::sync::atomic::{AtomicUsize, Ordering};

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

/// The events in one `gateway.apply` call: (name, json).
pub fn read_batch(x1: u64) -> Vec<(String, String)> {
    let Some(v) = safe_read(x1, 24) else { return vec![] };
    let (ptr, len) = (word(&v, 1), word(&v, 2) as usize);
    if len == 0 || len > 4096 { return vec![]; }
    let Some(first) = event_at(ptr) else { return vec![] };
    let mut out = vec![(first.1.clone(), first.2)];
    if len > 1 {
        let mut stride = STRIDE.load(Ordering::Relaxed);
        if stride == 0 {
            // The next event is the one whose sequence number follows the first's.
            stride = (8..=128).map(|k| k * 8).find(|&s| event_at(ptr + s as u64).is_some_and(|e| e.0 == first.0 + 1)).unwrap_or(0);
            if stride == 0 { return out; }
            STRIDE.store(stride, Ordering::Relaxed);
        }
        for i in 1..len {
            match event_at(ptr + (i * stride) as u64) { Some((_, n, j)) => out.push((n, j)), None => break }
        }
    }
    out
}
