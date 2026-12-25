//! A theme's colours, put into Discord's own colour table.
//!
//! Discord's theme is two tagged references: its record, and the table of
//! colours `colour_table.0` bytes into that record (per build, see `builds`). The built-in themes' records are in
//! Discord's writable data, so Vinny writes the colours straight into them
//! (finding each one by name with Discord's own lookup), keeping Discord's own.
//! The colours come from `theme.json`, written by the colour picker (or
//! `vinny theme use`), and the picker changes them while Discord runs.
//!
//! A custom (Nitro) theme, and any theme with its contrast or saturation
//! changed, has its colours in a counted block on the heap, shared by whoever
//! uses them and freed with the last. The picker leaves those alone. To read
//! or [`swap`] the colours in use, Vinny asks Discord for its theme each time
//! and keeps no pointer to it ("The colours in use" below).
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
/// The record of the built-in theme last used (the picker's).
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

// The colours in use, stable 2.0.102170 (`vault/Handoff Themes.md`).
//
// A theme starts with two tagged references, (tag, pointer) each: its record
// and its colours. Discord reads the second as: tag 0, the table itself; 1, a
// counted record; 2, a counted table. Counted: two counters come first.

type Range = (u64, u64, u64);
/// (&App) -> &theme: the one Discord draws with now (a part's own, else the
/// window's, else the app's). The message list takes its rows' colours from it.
const ACTIVE: Range = (0xa182034, 0xa1822f4, 0x4ebf64fd7eacc1a6);
/// (&[tag, pointer, tag, pointer]): lets go of two references to colours (second tag -1: none).
const LET_GO: Range = (0xa013ca4, 0xa013d74, 0x553d44b60cf03351);
/// Not called, but relied on.
const RELIED: [Range; 5] = [
    (0xa18ee30, 0xa18ee64, 0xc861ff3aa13a8bb7), // frees a counted table: 0x10 + the colours
    (0x9fd05f0, 0x9fd091c, 0x027858f3c0e9fbdb), // makes a custom theme's: tag 2, counters, colours at +0x10
    (0xa1a40b4, 0xa1a43c8, 0xef749925534e22d3), // reads a colour through each of the three tags
    (0x3bf45f8, 0x3bf5914, 0x2fb10ce74428fad1), // the message list: takes ACTIVE's reference for its rows
    (0x3d30214, 0x3d3e608, 0xd508252e697190a8), // a message's body: copies the table through it as it draws
];
/// The two counters in front of what is counted.
const COUNTERS: u64 = 0x10;

/// Discord's App, once it has set a theme.
static APP: AtomicU64 = AtomicU64::new(0);
/// Where `ACTIVE` and `LET_GO` are loaded. 0: this build isn't the one they were read in.
static ACTIVE_AT: AtomicU64 = AtomicU64::new(0);
static LET_GO_AT: AtomicU64 = AtomicU64::new(0);
/// Used on such a build instead: the record of the theme last set, 0 if it isn't a built-in one.
static LAST_SET: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" {
    fn pthread_main_np() -> i32;
}

/// A theme's reference to its colours.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Colours { tag: u64, at: u64 }

impl Colours {
    /// The reference in a theme, if it is shaped as expected.
    fn of(theme: &[u8]) -> Option<Colours> {
        let word = |i: usize| theme.get(i * 8..i * 8 + 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes);
        let (tag, at) = (word(2)?, word(3)?);
        let known = match tag {
            0 => record(theme).is_some(),
            1 | 2 => at != 0 && at % 8 == 0,
            _ => false,
        };
        known.then_some(Colours { tag, at })
    }

    fn table(self) -> u64 {
        self.at.wrapping_add(match self.tag { 0 => 0, 1 => COUNTERS + header() as u64, _ => COUNTERS })
    }

    /// Whether the table is there, and in use if it is counted.
    fn alive(self) -> bool {
        let count = |b: &[u8]| (1..=i64::MAX as u64).contains(&u64::from_le_bytes(b.try_into().unwrap()));
        (self.tag == 0 || safe_read(self.at, 16).is_some_and(|b| b.chunks_exact(8).all(count)))
            && safe_read(self.table(), colours_size()).is_some()
    }

    /// Counts one more user, as Discord does, so the table outlives any change of theme.
    unsafe fn hold(self) {
        if self.tag != 0 { AtomicU64::from_ptr(self.at as *mut u64).fetch_add(1, Ordering::Relaxed); }
    }

    /// Undoes [`Colours::hold`]; Discord frees the table if nobody else has it.
    unsafe fn let_go(self) {
        if self.tag == 0 { return; }
        let let_go: unsafe extern "C-unwind" fn(*mut [u64; 4]) = std::mem::transmute(LET_GO_AT.load(Ordering::Relaxed) as usize);
        let_go(&mut [self.tag, self.at, u64::MAX, 0]);
    }
}

/// The colours Discord draws with now. Good until Discord's code runs again:
/// ask each time. Only on Discord's UI thread, the one that changes them.
fn in_use() -> Option<Colours> {
    let active = ACTIVE_AT.load(Ordering::Relaxed);
    if active == 0 {
        let record = LAST_SET.load(Ordering::Relaxed);
        return (record != 0).then(|| Colours { tag: 0, at: record + header() as u64 });
    }
    let app = APP.load(Ordering::Relaxed);
    if app == 0 || unsafe { pthread_main_np() } != 1 { return None; }
    let theme = unsafe {
        let active: unsafe extern "C-unwind" fn(u64) -> u64 = std::mem::transmute(active as usize);
        active(app)
    };
    Colours::of(&safe_read(theme, 32)?).filter(|c| c.alive())
}

fn prepare_in_use(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [ACTIVE, LET_GO].into_iter().chain(RELIED) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    LET_GO_AT.store(m.text_base + LET_GO.0 + slide, Ordering::Relaxed);
    ACTIVE_AT.store(m.text_base + ACTIVE.0 + slide, Ordering::Relaxed);
    Ok(())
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
        if let Some(at) = slot(record + header() as u64, name) { at.write_unaligned(*colour); set += 1; }
    }
    crate::log(&format!("theme: {set} colours set"));
    Some(())
}

unsafe extern "C-unwind" fn set_global(cx: u64, theme: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64) {
    let built_in = safe_read(theme, 32).as_deref().and_then(record);
    LAST_SET.store(built_in.unwrap_or(0), Ordering::Relaxed);
    if built_in.and_then(|r| recolour(r)).is_none() {
        let words: Vec<String> = safe_read(theme, 64).map(|b| b.chunks_exact(8).map(|w| {
            let v = u64::from_le_bytes(w.try_into().unwrap());
            match crate::image_offset(v) { Some(o) => format!("exe+{o:#x}"), None => format!("{v:#x}") }
        }).collect()).unwrap_or_default();
        let gap = safe_read(theme, 32).map(|b| { let w = |i: usize| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()); w(3).wrapping_sub(w(1)) as i64 });
        crate::log(&format!("theme: left alone (not one of Discord's built-in themes): colours at record{gap:+?}; {}", words.join(" ")));
    }
    let next: SetGlobal = std::mem::transmute(NEXT.load(Ordering::Relaxed) as usize);
    next(cx, theme, a2, a3, a4, a5, a6, a7);
    // Only now is there a theme for `ACTIVE` to find.
    APP.store(cx, Ordering::Relaxed);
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
    if let Err(e) = prepare_in_use(m, slide) { crate::log(&format!("theme: only built-in themes' colours can be read: {e}")); }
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
    unsafe { Some(slot(in_use()?.table(), name)?.read_unaligned()) }
}

/// The colours of the theme in use, as Discord's elements take them. For one
/// call made right away: see [`in_use`].
pub fn colours() -> Option<u64> { in_use().map(Colours::table) }

unsafe fn own_colour(record: u64, own: &[u8], name: &str) -> Option<u32> {
    let table = record + header() as u64;
    let at = slot(table, name)? as u64 - table;
    Some(u32::from_ne_bytes(own.get(at as usize..at as usize + 4)?.try_into().ok()?))
}

/// Where `name`'s colour is in the colours at `table`.
unsafe fn slot(table: u64, name: &str) -> Option<*mut u32> {
    let get = GET.load(Ordering::Relaxed);
    if get == 0 { return None; }
    let lookup: Lookup = std::mem::transmute(get as usize);
    let at = lookup(table as *mut u8, name.as_ptr(), name.len());
    let offset = (at as usize).wrapping_sub(table as usize);
    (!at.is_null() && offset + 4 <= colours_size()).then_some(at)
}

/// Colours [`swap`] set for a moment. Dropping it puts the old ones back where
/// they were, whatever theme is in use by then.
#[derive(Default)]
pub struct Swapped {
    /// Kept from being freed until then.
    held: Option<Colours>,
    was: Vec<(*mut u32, u32)>,
}

impl Drop for Swapped {
    fn drop(&mut self) {
        // Last change first.
        for (at, was) in self.was.iter().rev() { unsafe { at.write_unaligned(*was) } }
        if let Some(held) = self.held { unsafe { held.let_go() } }
    }
}

/// Sets colours in the theme in use until what it returns is dropped.
pub fn swap(wanted: &[(&str, u32)]) -> Swapped {
    let mut swapped = Swapped::default();
    let Some(colours) = in_use() else { return swapped };
    unsafe {
        colours.hold();
        swapped.held = Some(colours);
        for (name, colour) in wanted {
            let Some(at) = slot(colours.table(), name) else { continue };
            swapped.was.push((at, at.read_unaligned()));
            at.write_unaligned(*colour);
        }
    }
    swapped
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
                let Some(at) = slot(record + header() as u64, name) else { continue };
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

    fn bytes(words: &[u64]) -> Vec<u8> { words.iter().flat_map(|w| w.to_le_bytes()).collect() }

    #[test]
    fn colours_are_found_through_each_kind_of_reference() {
        let of = |words: [u64; 4]| Colours::of(&bytes(&words)).map(Colours::table);
        let h = header() as u64;
        assert_eq!(of([0, 0x1000, 0, 0x1000 + h]), Some(0x1000 + h), "built in: the table itself");
        assert_eq!(of([0, 0x1000, 2, 0x75c0e2b000]), Some(0x75c0e2b010), "custom: after the counters");
        assert_eq!(of([1, 0x2000, 1, 0x2000]), Some(0x2010 + h), "a counted record: after them and its start");
        for unknown in [[0, 0x1000, 0, 0x5000], [0, 0x1000, 3, 0x2000], [0, 0x1000, u64::MAX, 0x2000], [0, 0x1000, 2, 0], [0, 0x1000, 2, 0x2004]] {
            assert_eq!(of(unknown), None, "{unknown:x?}");
        }
        assert_eq!(Colours::of(&[0; 24]), None, "too short");
    }

    #[test]
    fn only_a_table_somebody_holds_is_used() {
        let mut block = vec![0u64; 2 + colours_size() / 8 + 1];
        let colours = Colours { tag: 2, at: block.as_mut_ptr() as u64 };
        for (strong, weak, alive) in [(1, 1, true), (3, 2, true), (0, 1, false), (1, 0, false), (u64::MAX, 1, false), (1, 1 << 63, false)] {
            unsafe { (colours.at as *mut [u64; 2]).write_volatile([strong, weak]) };
            assert_eq!(colours.alive(), alive, "{strong:#x} {weak:#x}");
        }
        assert!(!Colours { tag: 2, at: 8 }.alive() && !Colours { tag: 0, at: 8 }.alive(), "nothing there");
    }

    /// Discord's "let go" as far as a test needs it.
    unsafe extern "C-unwind" fn let_go(two: *mut [u64; 4]) {
        let [tag, at, second, _] = *two;
        assert!(tag == 2 && second == u64::MAX);
        AtomicU64::from_ptr(at as *mut u64).fetch_sub(1, Ordering::Relaxed);
    }

    #[test]
    fn swapped_colours_go_back_to_their_own_table() {
        LET_GO_AT.store(let_go as *const () as u64, Ordering::Relaxed);
        let mut block = [1u64, 1, 0x2222_2222_1111_1111];
        let at = block.as_mut_ptr();
        let colours = Colours { tag: 2, at: at as u64 };
        let first = colours.table() as *mut u32;
        let swap = |to: u32| unsafe {
            colours.hold();
            let was = vec![(first, first.read_volatile())];
            first.write_volatile(to);
            Swapped { held: Some(colours), was }
        };
        unsafe {
            let outer = swap(0xff);
            let inner = swap(0xee);
            // Discord moves on to another theme meanwhile and lets go of this one.
            AtomicU64::from_ptr(at).fetch_sub(1, Ordering::Relaxed);
            assert_eq!((at.read_volatile(), first.read_volatile()), (2, 0xee), "still held by both rows");
            drop(inner);
            assert_eq!(first.read_volatile(), 0xff, "a row inside a row puts back that row's colours");
            drop(outer);
            assert_eq!((at.read_volatile(), first.read_volatile(), first.add(1).read_volatile()), (0, 0x1111_1111, 0x2222_2222));
        }
        assert_eq!(block[1], 1);
    }

    #[test]
    fn no_theme_no_colours() {
        assert_eq!((colour("text-default"), colours()), (None, None));
        let swapped = swap(&[("text-default", 1)]);
        assert!(swapped.held.is_none() && swapped.was.is_empty());
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [ACTIVE, LET_GO].into_iter().chain(RELIED) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
    }
}
