//! CharacterCounter (Vencord's characterCounter): "count/max" at the message box's bottom right,
//! in place of Discord's own counter for long messages.
//!
//! Research: `vault/Research/Idle Counter Preview Jump.md`.
//!
//! Stable 2.0.102170 [V]:
//! - `+0x3c96298` (pane, _, cx; x8 out) is what the composer view calls for Discord's counter. Its
//!   result is an optional element (first word 0: none) with an `f32` after it that the caller
//!   uses only with an element (56.0 without one).
//! - It hands `+0x6228ed4` the box's text as it would be sent and your longest message; a tag of 2
//!   in the answer means there is no counter.

use std::cell::Cell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use crate::ui;

type Range = (u64, u64, u64);
const COUNTER: Range = (0x3c96298, 0x3c96738, 0x94fe5887446acddc);
const FACTS: Range = (0x6228ed4, 0x6228fbc, 0xdbf6253d2990351b);
/// The box state's selection, start and end in bytes (`+0xa232b4c` reads it there).
const SELECTION: u64 = 0x1c0;
/// The `f32` the caller takes when there is no counter.
const HEIGHT: u32 = 56.0f32.to_bits();

/// 0: off; 1: on, plain; 2: on, with colours.
static ON: AtomicU8 = AtomicU8::new(0);
static COUNTER_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static FACTS_ORIGINAL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// While Discord's counter builds for Vinny: what it was told (pointer, length, longest).
    static ASKED: Cell<Option<Option<(u64, u64, u64)>>> = const { Cell::new(None) };
}

/// The plugin's tweak: `char-counter:<0|1 colours>`.
pub fn settings(id: &str) -> Option<bool> { id.strip_prefix("char-counter:").map(|v| v == "1") }

pub fn set(colours: Option<bool>) { ON.store(colours.map_or(0, |c| 1 + c as u8), Ordering::Relaxed); }

/// Vencord's colour by how full the message is (Discord's palette, which its themes don't name).
fn colour(percent: u64, effects: bool) -> ui::Color {
    let rgb = |c: u32| {
        let h = crate::colours::Hsla::from_rgba(c << 8 | 0xff);
        ui::Color(h.h, h.s, h.l, h.a)
    };
    if !effects { return rgb(0xb5bac1); } // --primary-330
    match percent {
        0..50 => crate::composer::themed("text-muted", rgb(0x949ba4)),
        50..75 => rgb(0xf0b232), // --yellow-330
        75..90 => rgb(0xf0883e), // --orange-330
        _ => rgb(0xf23f43),      // --red-360
    }
}

/// `text.length` in Discord's web client: UTF-16 units.
fn length(text: &str) -> u64 { text.encode_utf16().count() as u64 }

/// The counter's words: the selected count (if any), then "count/max".
fn words(text: &str, max: u64, selected: u64) -> (Option<String>, String) {
    ((selected > 0).then(|| selected.to_string()), format!("{}/{max}", length(text)))
}

/// How much of the box's `text` is selected, from the state's byte offsets.
fn selected(text: &str, start: u64, end: u64) -> u64 {
    let (start, end) = (start.min(end) as usize, start.max(end) as usize);
    text.get(start..end).map_or(0, length)
}

fn word(at: u64) -> Option<u64> { vinny_hook::inline::safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }

unsafe fn element(pane: u64, app: u64, text: &str, max: u64, effects: bool) -> crate::settings_page::Element { unsafe {
    let chosen = crate::drive_upload::rich_text(pane, app).and_then(|(state, _)| {
        let boxed = crate::drive_upload::box_text(pane, app)?;
        Some(selected(&boxed, word(state + SELECTION)?, word(state + SELECTION + 8)?))
    }).unwrap_or(0);
    let (selection, count) = words(text, max, chosen);
    let shade = colour(length(text) * 100 / max.max(1), effects);
    let mut counter = ui::div();
    ui::style(&mut counter).absolute().bottom(4.0).right(11.0).flex_row().text_size(12.0).line_height(16.0).text_color(shade);
    if let Some(selection) = selection {
        let mut first = ui::div();
        ui::style(&mut first).text_color(crate::composer::themed("brand-500", crate::question::brand()));
        ui::add_text(&mut first, crate::message_row::kept(&selection));
        ui::add_div(&mut counter, first);
        ui::add_text(&mut counter, "/");
    }
    ui::add_text(&mut counter, crate::message_row::kept(&count));
    ui::finish(counter)
} }

/// Discord's result: the element's four words, then the height.
type Counter = unsafe extern "C-unwind" fn(u64, u64, u64) -> MaybeUninit<[u64; 5]>;

unsafe extern "C-unwind" fn counter(pane: u64, second: u64, cx: u64) -> MaybeUninit<[u64; 5]> { unsafe {
    let original: Counter = std::mem::transmute(COUNTER_ORIGINAL.load(Ordering::Relaxed) as usize);
    let on = ON.load(Ordering::Relaxed);
    if on == 0 || !ui::enabled() { return original(pane, second, cx); }
    // Discord builds nothing (FACTS says there is none), and says what it would have shown.
    ASKED.with(|a| a.set(Some(None)));
    let theirs = original(pane, second, cx);
    let asked = ASKED.with(|a| a.take()).flatten();
    let Some((ptr, len, max)) = asked else { return theirs };
    let text = (len > 0 && len < 1 << 20).then(|| vinny_hook::inline::safe_read(ptr, len as usize)).flatten().and_then(|b| String::from_utf8(b).ok());
    let (Some(text), Some(app)) = (text, word(cx)) else { return MaybeUninit::new([0, 0, 0, 0, HEIGHT as u64]) };
    let e = element(pane, app, &text, max, on == 2);
    MaybeUninit::new([e.0[0], e.0[1], e.0[2], e.0[3], HEIGHT as u64])
} }

/// Discord's facts for its counter, 0x48 bytes through x8.
type Facts = unsafe extern "C-unwind" fn(u64, u64, u64) -> MaybeUninit<[u64; 9]>;

unsafe extern "C-unwind" fn facts(ptr: u64, len: u64, max: u64) -> MaybeUninit<[u64; 9]> { unsafe {
    if ASKED.with(|a| a.get()).is_some() {
        ASKED.with(|a| a.set(Some(Some((ptr, len, max)))));
        let mut none = [0; 9];
        none[0] = 2;
        return MaybeUninit::new(none);
    }
    let original: Facts = std::mem::transmute(FACTS_ORIGINAL.load(Ordering::Relaxed) as usize);
    original(ptr, len, max)
} }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [COUNTER, FACTS] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
        vinny_hook::points::hookable(m, m.text_base + range.0)?;
    }
    // The facts first: the counter's hook relies on it.
    for (range, replacement, original) in [(FACTS, facts as *const () as usize, &FACTS_ORIGINAL), (COUNTER, counter as *const () as usize, &COUNTER_ORIGINAL)] {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_is_the_web_clients() {
        assert_eq!(words("hi 😀", 2000, 0), (None, "5/2000".into()), "UTF-16, as text.length");
        assert_eq!(words("abc", 4000, 2), (Some("2".into()), "3/4000".into()));
        assert_eq!(selected("aé😀b", 1, 7), 3);
        assert_eq!(selected("aé😀b", 7, 1), 3);
        assert_eq!(selected("abc", 2, 2), 0);
        assert_eq!(selected("aé", 0, 2), 0, "inside a character: nothing, not a panic");
        assert_eq!(selected("a", 0, 9), 0);
        assert_eq!(settings("char-counter:1"), Some(true));
        assert_eq!(settings("char-counter:0"), Some(false));
        let shade = |p| { let c = colour(p, true); (c.0, c.2) };
        assert!(shade(49) != shade(50) && shade(50) != shade(75) && shade(75) != shade(90));
    }

    static SEEN: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C-unwind" fn discords(ptr: u64, len: u64, max: u64) -> MaybeUninit<[u64; 9]> {
        SEEN.store(ptr + len + max, Ordering::Relaxed);
        MaybeUninit::new([1; 9])
    }

    #[test]
    fn discords_counter_is_asked_only_while_vinnys_is_not_being_drawn() {
        FACTS_ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        assert_eq!(unsafe { facts(1, 2, 3).assume_init() }, [1; 9]);
        assert_eq!(SEEN.load(Ordering::Relaxed), 6);
        ASKED.with(|a| a.set(Some(None)));
        assert_eq!(unsafe { facts(4, 5, 2000).assume_init() }[0], 2, "none");
        assert_eq!(ASKED.with(|a| a.take()), Some(Some((4, 5, 2000))));
    }

    /// Needs the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [COUNTER, FACTS] {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
            vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0));
        }
    }
}
