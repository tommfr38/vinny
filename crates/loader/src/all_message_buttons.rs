//! The message hover bar always with the buttons Discord shows only while Shift is
//! held (Vencord's ShowAllMessageButtons).
//!
//! Research: `vault/Research/Easy Ports - Chat.md`.
//!
//! Stable 2.0.102170 [V]: when the pane draws a row whose bar is showing, it calls
//! `+0x9112f50`, which packs what the bar may show into one word. Its lowest byte is
//! "expanded": Shift is down over this row and no popover (emoji picker, menu) of
//! this message is open. From it the row's bar gets its extra buttons, loses the
//! quick reactions, and has Delete in the place of the "..." button.
//!
//! Vinny sets that byte whenever no popover is open. Nothing else reads it: the
//! buttons ask for Shift themselves when they are clicked (`+0x39ccc2c`), so Delete
//! still asks first unless Shift is really down.
//!
//! `hover_bar.rs` works on the bar this produces, so the two don't meet.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

/// What the bar of a row may show. Replaced.
const ALLOWED: Range = (0x9112f50, 0x9113004, 0xe854a500d989becf);
/// Relied on: the extra buttons made from it, the bar's properties and their update,
/// "a popover of this message is open", and the click's own look at Shift.
const EXTRAS: Range = (0xa8fb17c, 0xa8fb2dc, 0x190af3f39e44f06d);
const PROPS: Range = (0x66f7a34, 0x66f7c80, 0x09ec3327105faa09);
const UPDATE: Range = (0x66f7c80, 0x66f7d40, 0xe4c7633a86b36680);
const POPOVER: Range = (0x393a18c, 0x393a334, 0x9a037a2c2fc61e55);
const CLICK_SHIFT: Range = (0x39ccc2c, 0x39ccca8, 0x97036b2678b32e4e);
const ROW: Range = (0x674fd74, 0x6753124, 0xc6e2322df17b85e4);
const GUARDS: [Range; 7] = [ALLOWED, EXTRAS, PROPS, UPDATE, POPOVER, CLICK_SHIFT, ROW];

/// In the row's state: a popover of this message is open.
const POPOVER_OPEN: u64 = 0x3c;

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

type Allowed = unsafe extern "C-unwind" fn(u64, u64, u64) -> u64;

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on || ORIGINAL.load(Ordering::Relaxed) == 0 { return; }
    if let Some(app) = crate::message_row::any_app() { crate::window_refresh::soon(app); }
}

/// Discord's answer with "expanded" set unless a popover is open.
fn expanded(allowed: u64, popover: bool) -> u64 { allowed & !1 | u64::from(!popover) }

unsafe extern "C-unwind" fn allowed(row: u64, message: u64, state: u64) -> u64 {
    let original: Allowed = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    let answer = unsafe { original(row, message, state) };
    if !ON.load(Ordering::Relaxed) { return answer; }
    // Discord read the same byte a moment ago.
    expanded(answer, unsafe { *((row + POPOVER_OPEN) as *const u8) } & 1 != 0)
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + ALLOWED.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + ALLOWED.0) as usize, allowed as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_expanded_byte_changes() {
        assert_eq!(expanded(0x1_0101_0100, false), 0x1_0101_0101);
        assert_eq!(expanded(0x1_0101_0101, false), 0x1_0101_0101);
        assert_eq!(expanded(0x1_0101_0100, true), 0x1_0101_0100);
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + ALLOWED.0).unwrap();
    }
}
