//! The welcome screen of a server with onboarding doesn't wait 3 seconds (Vencord's
//! NoOnboardingDelay).
//!
//! Research: `vault/Research/Easy Ports - App.md`.
//!
//! Stable 2.0.101989 [V] (`onboarding_flow.rs`): when the page gets to its cover (`+0x6417d78`
//! draws it), `+0x640b9b8` starts a task, `+0x642b6d8`. That waits on gpui's timer for 3 s, made
//! at `+0x642b7a8` (`mov w1, #3`, the nanoseconds are 0), and then `+0x640b39c` goes on to the
//! questions, if the cover is still there. The timer (`+0xab0aa28`) answers a time of 0 with a
//! task that is already done, which `+0xab7d4d8` takes at once.
//!
//! While the plugin is on, that one number is 0; off, it is Discord's 3 again. A hook can't do
//! it: the number is in the middle of the task, and the timer is used all over Discord.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// The task that waits; one word of it is changed.
const WAIT: Range = (0x642b6d8, 0x642bae8, 0xeb0dc4c17fe262be);
/// Relied on: what starts it, what follows it, the cover, the timer and the wait for it.
const START: Range = (0x640b9b8, 0x640bd9c, 0x840286f3eb69b614);
const NEXT: Range = (0x640b39c, 0x640b55c, 0x47543d9d68ead8e1);
const COVER: Range = (0x6417d78, 0x6418650, 0xde2ec1a923dc26b9);
const TIMER: Range = (0xab0aa28, 0xab0aa9c, 0xe0396a34ca0de01b);
const POLL: Range = (0xab7d4d8, 0xab7d658, 0x44fbbedba389a0b7);
const GUARDS: [Range; 6] = [WAIT, START, NEXT, COVER, TIMER, POLL];

/// Where the seconds are.
const SECONDS: u64 = 0x642b7a8;
const THREE: u32 = 0x5280_0061; // mov w1, #3
const NONE: u32 = 0x5280_0001; // mov w1, #0

/// Where the seconds are in memory (0 until found, or once switching failed), and whether they are 0 now.
static AT: AtomicUsize = AtomicUsize::new(0);
static NOW: AtomicBool = AtomicBool::new(false);
static WANTED: AtomicBool = AtomicBool::new(false);
static SWITCHING: Mutex<()> = Mutex::new(());

/// The plugin was switched on or off. Any thread. Counts from the next cover.
pub fn set(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
    let _one = SWITCHING.lock().unwrap_or_else(|e| e.into_inner());
    // Read under the lock, so the last of two calls at once wins.
    let on = WANTED.load(Ordering::Relaxed);
    let at = AT.load(Ordering::Relaxed);
    if at == 0 || NOW.load(Ordering::Relaxed) == on { return; }
    let (from, to) = if on { (THREE, NONE) } else { (NONE, THREE) };
    match unsafe { vinny_hook::inline::patch_word(at, from, to) } {
        Ok(()) => NOW.store(on, Ordering::Relaxed),
        Err(e) => {
            // Never guess around a changed instruction: stop switching.
            AT.store(0, Ordering::Relaxed);
            crate::log(&format!("NoOnboardingDelay: the switch stopped: {e}"));
        }
    }
}

/// Finds the number without changing it; [`set`] does.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    AT.store((m.text_base + slide + SECONDS) as usize, Ordering::Relaxed);
    // The plugin may have started before this.
    set(WANTED.load(Ordering::Relaxed));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_changed_before_the_number_is_found() {
        set(true);
        assert!(!NOW.load(Ordering::Relaxed));
        set(false);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        let text = m.section("__TEXT", "__text").unwrap();
        let at = (text.offset as u64 + m.text_base + SECONDS - text.addr) as usize;
        assert_eq!(file[at..at + 4], THREE.to_le_bytes());
    }
}
