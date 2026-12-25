//! Typing dots that stand still (Vencord's NoTypingAnimation).
//!
//! Research and hook recipe: `vault/Research/Easy Ports - Look.md`.
//!
//! All of Discord's typing dots (stable 2.0.102170) are timed by the same
//! settings (one round in 1.2 s, 2.4 s with reduced motion, a frame every 25 ms),
//! handed to one of two functions that also ask for the next frame [V]:
//! - `+0xa04f7c0(id, settings, window, app)` for the avatars' dots
//!   (`+0xa2041e4`) and every other kind (`+0x99ff418`);
//! - `+0x7fecbac` for the dots on a call's chat button (`+0x40109f4`).
//!
//! Both answer "not running" at once, without asking for a frame, when a round
//! takes no time. So while the plugin is on the first gets such settings, and
//! the call to the second is a "no". What not running looks like is Discord's
//! choice: where its window state says so (without focus), it draws the dots at
//! rest, 32 % opaque and the avatars' at 80 % of their size, except a forum
//! card's and the call button's, which are plain. Vencord's `focused: false` asks
//! for the look without focus. Two branches are changed so that it is taken in a
//! window with focus too.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);

const ANIMATE: Range = (0xa04f7c0, 0xa04fa94, 0x5f7422a80ba5fcec);
/// The dots themselves: other kinds, avatars, call button.
const DOTS: Range = (0x99ff418, 0x99ff68c, 0xd88b55b05e1f66a5);
const AVATAR_DOTS: Range = (0xa2041e4, 0xa2046e8, 0xf549024bb6207280);
const CALL_DOTS: Range = (0x40109f4, 0x4011648, 0x25c192434bf698f2);
const GUARDS: [Range; 4] = [ANIMATE, DOTS, AVATAR_DOTS, CALL_DOTS];

/// The dots' curve, which their settings point to and nothing else's do.
const CURVE: u64 = 0xa1d7888;

/// Where, Discord's instruction, Vinny's.
const PATCHES: [(u64, u32, u32); 3] = [
    // "Is the window without focus, or is motion off?" (bl): yes (mov w0, #1).
    (0x99ff568, 0x941f_6e0d, 0x5280_0020),
    // The same for the avatars' dots: "no" (tbz) goes nowhere (nop).
    (0xa20431c, 0x3600_0100, 0xd503_201f),
    // The call button's animation (bl): not running (mov w0, #0). Its arguments
    // are a text that is never freed and borrows.
    (0x4010c24, 0x94ff_6fe2, 0x5280_0000),
];

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where Discord's code starts; 0 until everything was found.
static BASE: AtomicU64 = AtomicU64::new(0);
/// Discord's App, from the last animation drawn.
static APP: AtomicU64 = AtomicU64::new(0);
/// Which of [`PATCHES`] are in.
static PATCHED: Mutex<[bool; 3]> = Mutex::new([false; 3]);

/// An animation's settings: a round's seconds and nanoseconds, the same for
/// reduced motion, the curve, and how often a frame is wanted.
type Settings = [u64; 10];

/// A round that takes no time.
static STILL: Settings = [0; 10];

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) {
    let changed = ON.swap(on, Ordering::Relaxed) != on;
    patch();
    if changed { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}

/// Puts the changed instructions in or back, whichever [`ON`] says.
fn patch() {
    let mut patched = PATCHED.lock().unwrap_or_else(|e| e.into_inner());
    let (base, on) = (BASE.load(Ordering::Relaxed), ON.load(Ordering::Relaxed));
    if base == 0 { return; }
    for ((at, discords, vinnys), is) in PATCHES.iter().zip(patched.iter_mut()) {
        if *is == on { continue; }
        let (from, to) = if on { (*discords, *vinnys) } else { (*vinnys, *discords) };
        match unsafe { vinny_hook::inline::patch_word((base + at) as usize, from, to) } {
            Ok(()) => *is = on,
            Err(e) => crate::log(&format!("typing dots: +{at:#x} stays as it is: {e}")),
        }
    }
}

fn is_dots(s: &Settings, base: u64) -> bool {
    // The nanoseconds are 32 bits; what is next to them says nothing.
    (s[0], s[1] as u32, s[2], s[3] as u32, s[4]) == (1, 200_000_000, 2, 400_000_000, base + CURVE)
}

/// The settings an animation runs with.
extern "C" fn settings(asked: *const Settings, app: u64) -> *const Settings {
    APP.store(app, Ordering::Relaxed);
    if ON.load(Ordering::Relaxed) && is_dots(unsafe { &*asked }, BASE.load(Ordering::Relaxed)) { &STILL } else { asked }
}

/// In place of [`ANIMATE`]. By hand: it answers in w0 and s0, so Discord's own
/// is jumped to and answers its caller itself.
#[unsafe(naked)]
unsafe extern "C-unwind" fn animate() {
    std::arch::naked_asm!(
        "stp x29, x30, [sp, #-0x30]!",
        "mov x29, sp",
        "stp x0, x2, [sp, #0x10]",
        "str x3, [sp, #0x20]",
        "mov x0, x1",
        "mov x1, x3",
        "bl {settings}",
        "mov x1, x0",
        "ldp x0, x2, [sp, #0x10]",
        "ldr x3, [sp, #0x20]",
        "ldp x29, x30, [sp], #0x30",
        "adrp x16, {original}@PAGE",
        "ldr x16, [x16, {original}@PAGEOFF]",
        "br x16",
        settings = sym settings,
        original = sym ORIGINAL,
    )
}

/// Hooks the animation, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    vinny_hook::points::hookable(m, m.text_base + ANIMATE.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + ANIMATE.0) as usize, animate as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    patch();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISCORDS: Settings = [1, 200_000_000, 2, 400_000_000, 0x1000 + CURVE, 0, 25_000_000, 0, 0, 1];

    #[test]
    fn only_the_dots_settings_are_replaced() {
        assert!(is_dots(&DISCORDS, 0x1000));
        assert!(!is_dots(&DISCORDS, 0x2000), "another curve");
        assert!(!is_dots(&{ let mut s = DISCORDS; s[0] = 2; s }, 0x1000), "another length");
        assert!(is_dots(&{ let mut s = DISCORDS; s[1] |= 5 << 32; s }, 0x1000), "padding");
    }

    #[test]
    fn the_hook_changes_the_settings_and_nothing_else() {
        extern "C" fn original(id: u64, settings: *const Settings, window: u64, app: u64) -> f32 {
            assert_eq!((id, window, app), (1, 3, 4));
            unsafe { (*settings)[0] as f32 + 0.5 }
        }
        ORIGINAL.store(original as *const () as u64, Ordering::Relaxed);
        let hooked: extern "C" fn(u64, *const Settings, u64, u64) -> f32 = unsafe { std::mem::transmute(animate as *const ()) };
        // Not installed: Discord's code starts at 0, and nothing is patched.
        let mut dots = DISCORDS;
        dots[4] = CURVE;
        assert_eq!(hooked(1, &dots, 3, 4), 1.5);
        set(true);
        assert_eq!(hooked(1, &dots, 3, 4), 0.5);
        assert_eq!(hooked(1, &DISCORDS, 3, 4), 1.5);
        set(false);
        assert_eq!(hooked(1, &dots, 3, 4), 1.5);
        assert_eq!(*PATCHED.lock().unwrap(), [false; 3]);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + ANIMATE.0).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        for (at, discords, _) in PATCHES {
            assert!(GUARDS.iter().any(|g| (g.0..g.1).contains(&at)), "+{at:#x} is in a guarded function");
            let i = (text.offset + at + m.text_base - text.addr) as usize;
            assert_eq!(u32::from_le_bytes(file[i..i + 4].try_into().unwrap()), discords, "+{at:#x}");
        }
    }
}
