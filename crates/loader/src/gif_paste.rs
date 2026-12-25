//! GifPaste: a GIF picked in the GIF picker puts its link in the message box instead of being
//! sent (Vencord's GifPaste).
//!
//! Research: `vault/Research/Message Plugins - Files and GIFs.md`.
//!
//! Stable 2.0.102170 [V]: `+0x3c83204` takes every GIF picked for a chat pane, with whether
//! Shift was held. It closes the picker, then
//! - hands the link to whoever opened the picker, if that isn't the pane itself (the starter box
//!   of a new thread: `+0x20f14ac`), with the Shift answer;
//! - or, with Shift, writes the link in the pane's box (`+0x3b717fc`: a space first if the text
//!   doesn't end in one, nothing after it) and focuses the box;
//! - or sends it.
//!
//! While the plugin is on, Shift counts as held, which is what Vencord's patch does on the web.
//! `/gif` results come here too, but with no picker open: those are sent as always, as Vencord
//! leaves them.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// (pane, the link, what was searched, the GIF's facts, Shift, window, cx). Wrapped.
const PICKED: Range = (0x3c83204, 0x3c83554, 0xe8e0f8900ca34580);
/// Relied on: what puts the link in the pane's box and in a new thread's, and what passes
/// the pick on to the first.
const INSERT: Range = (0x3b717fc, 0x3b7193c, 0x3895a379dbe11f7d);
const NEW_THREAD: Range = (0x20f14ac, 0x20f1890, 0x7e8abadb129659b7);
const PASS_ON: Range = (0x3c216a4, 0x3c217e4, 0x45871ff7aa62199e);
const GUARDS: [Range; 4] = [PICKED, INSERT, NEW_THREAD, PASS_ON];

/// The pane's open picker, and its value when none is.
const PICKER: u64 = 0xa38;
const NO_PICKER: u64 = 2;

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

type Picked = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64);

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

unsafe extern "C-unwind" fn picked(pane: u64, link: u64, query: u64, facts: u64, shift: u64, window: u64, cx: u64) {
    let original: Picked = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    // Discord reads the same field first thing, so it is there to read.
    let paste = ON.load(Ordering::Relaxed) && unsafe { ((pane + PICKER) as *const u64).read() } != NO_PICKER;
    unsafe { original(pane, link, query, facts, shift | paste as u64, window, cx) }
}

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + PICKED.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + PICKED.0) as usize, picked as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_a_pick_from_the_picker_is_pasted_and_the_rest_is_discords() {
        static SHIFT: AtomicU64 = AtomicU64::new(9);
        unsafe extern "C-unwind" fn discords(_: u64, _: u64, _: u64, _: u64, shift: u64, _: u64, _: u64) { SHIFT.store(shift, Ordering::Relaxed); }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        let mut pane = vec![0u64; PICKER as usize / 8 + 1];
        let mut pick = |picker: u64, shift: u64| {
            pane[PICKER as usize / 8] = picker;
            unsafe { picked(pane.as_ptr() as u64, 0, 0, 0, shift, 0, 0) };
            SHIFT.load(Ordering::Relaxed)
        };
        assert_eq!((pick(0, 0), pick(0, 1)), (0, 1), "off: Shift decides");
        set(true);
        assert_eq!((pick(0, 0), pick(1, 0), pick(0, 1)), (1, 1, 1));
        assert_eq!(pick(NO_PICKER, 0), 0, "/gif still sends");
        set(false);
        assert_eq!(pick(0, 0), 0);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + PICKED.0).unwrap();
    }
}
