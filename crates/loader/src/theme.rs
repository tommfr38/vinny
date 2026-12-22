//! A theme's colours, put into Discord's own colour table.
//!
//! Discord's theme is two tagged references: its record, and the table of
//! colours `colour_table.0` bytes into that record (per build, see `builds`). The built-in themes' records are in
//! Discord's writable data, so Vinny writes the colours straight into them
//! (finding each one by name with Discord's own lookup), keeping Discord's own.
//! The colours come from `theme.json`, written by the colour picker (or
//! `vinny theme use`), and the picker changes them while Discord runs.
#![allow(unsafe_op_in_unsafe_fn)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use vinny_hook::inline::safe_read;

use crate::settings_menu::fnv;


/// Where the colours start in a theme's record, and how many bytes they take.
fn header() -> usize { crate::builds::get().colour_table.0 }
fn colours_size() -> usize { crate::builds::get().colour_table.1 }

static NEXT: AtomicU64 = AtomicU64::new(0);
static GET: AtomicU64 = AtomicU64::new(0);
/// Name, and red, green, blue, alpha from the high byte down.
static WANTED: Mutex<Vec<(String, u32)>> = Mutex::new(Vec::new());
/// Each theme record Discord has used, with its colours as Discord made them.
static RECORDS: Mutex<Vec<(u64, &'static [u8])>> = Mutex::new(Vec::new());
/// The record of the theme in use.
static CURRENT: AtomicU64 = AtomicU64::new(0);

type Lookup = unsafe extern "C-unwind" fn(*mut u8, *const u8, usize) -> *mut u32;
type SetGlobal = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64);

/// The colours in a `theme.json`.
fn wanted(text: &str) -> Vec<(String, u32)> {
    let Ok(saved) = serde_json::from_str::<serde_json::Value>(text) else { return Vec::new() };
    let Some(colours) = saved["colours"].as_object() else { return Vec::new() };
    colours.iter()
        .filter_map(|(name, hex)| {
            let hex = hex.as_str().filter(|h| h.len() == 8)?;
            Some((name.clone(), u32::from_str_radix(hex, 16).ok()?))
        })
        .collect()
}

/// The record a theme points at, if it is shaped as expected.
fn record(theme: &[u8]) -> Option<u64> {
    let word = |i: usize| theme.get(i * 8..i * 8 + 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes);
    let (tag, record, colour_tag, colours) = (word(0)?, word(1)?, word(2)?, word(3)?);
    // Tag 0: a reference to a constant. Anything else is owned by Discord.
    (tag == 0 && colour_tag == 0 && record != 0 && colours == record.wrapping_add(header() as u64)).then_some(record)
}

/// Puts the wanted colours into the record at `record` (in Discord's writable
/// data, so every part of Discord sees them), keeping its own first.
unsafe fn recolour(record: u64) -> Option<()> {
    let mut records = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    if !records.iter().any(|r| r.0 == record) {
        let own: &'static [u8] = Box::leak(safe_read(record + header() as u64, colours_size())?.into_boxed_slice());
        records.push((record, own));
    }
    drop(records);
    CURRENT.store(record, Ordering::Relaxed);
    let mut set = 0;
    for (name, colour) in WANTED.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        if let Some(at) = slot(record, name) { at.write_unaligned(*colour); set += 1; }
    }
    crate::log(&format!("theme: {set} colours set"));
    Some(())
}

unsafe extern "C-unwind" fn set_global(cx: u64, theme: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64) {
    if safe_read(theme, 32).as_deref().and_then(record).and_then(|r| recolour(r)).is_none() {
        let words: Vec<String> = safe_read(theme, 64).map(|b| b.chunks_exact(8).map(|w| {
            let v = u64::from_le_bytes(w.try_into().unwrap());
            match crate::image_offset(v) { Some(o) => format!("exe+{o:#x}"), None => format!("{v:#x}") }
        }).collect()).unwrap_or_default();
        let gap = safe_read(theme, 32).map(|b| { let w = |i: usize| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()); w(3).wrapping_sub(w(1)) as i64 });
        crate::log(&format!("theme: left alone (not one of Discord's built-in themes): colours at record{gap:+?}; {}", words.join(" ")));
    }
    let next: SetGlobal = std::mem::transmute(NEXT.load(Ordering::Relaxed) as usize);
    next(cx, theme, a2, a3, a4, a5, a6, a7)
}

/// Hooks Discord's theme if a theme is in use. Before Discord's main().
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let text = std::fs::read_to_string(saved_path().ok_or("no data folder")?).unwrap_or_default();
    // Hooked even with no colours, so the picker can change them live.
    let colours = wanted(&text);
    let text = m.section("__TEXT", "__text").ok_or("no code section")?;
    let code = |a: u64, b: u64| {
        let off = (text.offset + (a + m.text_base).checked_sub(text.addr)?) as usize;
        m.data.get(off..off + (b - a) as usize)
    };
    let [set_global_at, lookup] = crate::builds::get().theme;
    for (a, b, want) in [set_global_at, lookup] {
        if code(a, b).map(fnv) != Some(want) { return Err("this Phoenix build isn't the one themes were made for".into()); }
    }
    vinny_hook::points::hookable(m, m.text_base + set_global_at.0)?;
    let at = m.text_base + set_global_at.0 + slide;
    let count = colours.len();
    *WANTED.lock().unwrap_or_else(|e| e.into_inner()) = colours;
    GET.store(m.text_base + lookup.0 + slide, Ordering::Relaxed);
    let now = safe_read(at, 20).ok_or("can't read the function")?;
    let replacement = set_global as *const () as usize;
    let how = if let Some(theirs) = vinny_hook::inline::foreign_detour(&now) {
        NEXT.store(theirs, Ordering::Relaxed);
        unsafe { vinny_hook::inline::chain(at as usize, replacement)? };
        "in front of Sunbird's hook"
    } else {
        if Some(&now[..16]) != code(set_global_at.0, set_global_at.0 + 16) { return Err("already patched by something unknown".into()); }
        let hook = unsafe { vinny_hook::inline::install(at as usize, replacement)? };
        NEXT.store(hook.original as u64, Ordering::Relaxed);
        "on Discord's own function"
    };
    crate::log(&format!("hooked theme ({how}), {count} colours to set"));
    Ok(())
}

/// Discord's own colour for `name`, before Vinny changed it, as
/// red, green, blue, alpha from the high byte down.
pub fn discord_colour(name: &str) -> Option<u32> {
    let current = CURRENT.load(Ordering::Relaxed);
    let (record, own) = *RECORDS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.0 == current)?;
    unsafe { own_colour(record, own, name) }
}

/// The colour Discord draws `name` with now, Vinny's changes included, as
/// red, green, blue, alpha from the high byte down.
pub fn colour(name: &str) -> Option<u32> {
    let current = CURRENT.load(Ordering::Relaxed);
    if current == 0 { return None; }
    unsafe { Some(slot(current, name)?.read_unaligned()) }
}

/// The colours of the theme in use, as Discord's elements take them.
pub fn colours() -> Option<u64> {
    let current = CURRENT.load(Ordering::Relaxed);
    (current != 0).then(|| current + header() as u64)
}

unsafe fn own_colour(record: u64, own: &[u8], name: &str) -> Option<u32> {
    let at = slot(record, name)? as u64 - (record + header() as u64);
    Some(u32::from_ne_bytes(own.get(at as usize..at as usize + 4)?.try_into().ok()?))
}

unsafe fn slot(record: u64, name: &str) -> Option<*mut u32> {
    let get = GET.load(Ordering::Relaxed);
    if get == 0 { return None; }
    let lookup: Lookup = std::mem::transmute(get as usize);
    let table = (record + header() as u64) as *mut u8;
    let at = lookup(table, name.as_ptr(), name.len());
    let offset = (at as usize).wrapping_sub(table as usize);
    (!at.is_null() && offset + 4 <= colours_size()).then_some(at)
}

/// Sets colours in the theme in use for a moment: returns what to give
/// [`restore`] to put them back.
pub fn swap(wanted: &[(&str, u32)]) -> Vec<(*mut u32, u32)> {
    let current = CURRENT.load(Ordering::Relaxed);
    if current == 0 { return Vec::new(); }
    wanted.iter().filter_map(|(name, colour)| unsafe {
        let at = slot(current, name)?;
        let was = at.read_unaligned();
        at.write_unaligned(*colour);
        Some((at, was))
    }).collect()
}

/// Puts back what [`swap`] changed, last change first.
pub fn restore(saved: &[(*mut u32, u32)]) {
    for (at, was) in saved.iter().rev() { unsafe { at.write_unaligned(*was) } }
}

/// Sets Discord's colours now, `None` putting Discord's own back, and keeps
/// them for any theme Discord switches to later. Returns how many were found.
pub fn set_live(changes: &[(String, Option<u32>)]) -> usize {
    let records = RECORDS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut wanted = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    let mut found = 0;
    for (name, colour) in changes {
        wanted.retain(|(n, _)| n != name);
        if let Some(c) = colour { wanted.push((name.clone(), *c)); }
        for &(record, own) in &records {
            unsafe {
                let Some(at) = slot(record, name) else { continue };
                let Some(value) = colour.or_else(|| own_colour(record, own, name)) else { continue };
                at.write_unaligned(value);
                found += 1;
            }
        }
    }
    found
}

/// Whether Discord's colours can be changed: the hook is in and Discord has
/// set its theme.
pub fn live() -> bool {
    GET.load(Ordering::Relaxed) != 0 && !RECORDS.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

pub fn saved_path() -> Option<PathBuf> { crate::data_dir().map(|d| d.join("theme.json")) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_colours_are_read() {
        let saved = r#"{"name":"x","colours":{"text-default":"ddddddff","chat-background":"0000004d","bad":"fff","worse":7}}"#;
        let mut got = wanted(saved);
        got.sort();
        assert_eq!(got, [("chat-background".to_string(), 0x0000004d), ("text-default".to_string(), 0xddddddff)]);
        assert!(wanted("not json").is_empty() && wanted("{}").is_empty());
    }

    #[test]
    fn only_constant_themes_are_redirected() {
        let theme = |words: [u64; 4]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>();
        assert_eq!(record(&theme([0, 0x1000, 0, 0x1030])), Some(0x1000));
        for other in [[1, 0x1000, 0, 0x1030], [0, 0x1000, 1, 0x1030], [0, 0x1000, 0, 0x2000], [0, 0, 0, 48]] {
            assert_eq!(record(&theme(other)), None, "{other:?}");
        }
        assert_eq!(record(&[0; 8]), None, "too short");
    }
}
