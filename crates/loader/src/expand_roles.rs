//! Role lists in profile popouts that start expanded (Vencord's
//! AlwaysExpandRoles).
//!
//! Research and hook recipe: `vault/Research/Easy Ports - Look.md`.
//!
//! A profile popout (stable 2.0.102170) keeps whether its roles are expanded in
//! one byte, false in a new popout and flipped by the button (`+0xc4e624`). It
//! is read in three places [V]:
//! - `+0x7565b6c(widths, count, fitting, expanded, …)`: which roles to show, and
//!   how many don't fit (always counted, so the button to collapse stays);
//! - `+0x73cb864(hidden, expanded, …)`: the button, "+N" or "Collapse Roles";
//! - `+0xc680e8`, the click on it: which of the two Discord notes in its
//!   statistics.
//!
//! While the plugin is on, all three read it the other way round. A new popout's
//! false then means expanded, and the button works as ever: Vencord too changes
//! only the first value.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);

const FIT: Range = (0x7565b6c, 0x7565be8, 0x8b83673cc293a6f0);
const BUTTON: Range = (0x73cb864, 0x73cbc18, 0x718503baf17aadce);
/// Relied on: the click, the flip, and the popout's body, which reads the byte
/// and hands it to the other two.
const CLICK: Range = (0xc680e8, 0xc6880c, 0x2a2b5c4b80a91cca);
const FLIP: Range = (0xc4e624, 0xc4e728, 0xcc0d28c06238f060);
const BODY: Range = (0xcc59e8, 0xccca0c, 0xcfa46d11f48bc09c);
const GUARDS: [Range; 5] = [FIT, BUTTON, CLICK, FLIP, BODY];

/// In [`CLICK`], after which "expanded" picks the name for the statistics:
/// `cmp w21, #0`, and `cmp w21, #1` for the other way round.
const NOTED: (u64, u32, u32) = (0xc68384, 0x7100_02bf, 0x7100_06bf);

static ON: AtomicBool = AtomicBool::new(false);
static FIT_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BUTTON_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where [`NOTED`] is; 0 until everything was found.
static NOTED_AT: AtomicU64 = AtomicU64::new(0);
/// Whether it is changed.
static PATCHED: Mutex<bool> = Mutex::new(false);

/// The plugin was switched on or off. Any thread. Nothing is drawn afresh: a
/// popout closes when the settings are opened, and the next one is new.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    patch();
}

fn patch() {
    let mut patched = PATCHED.lock().unwrap_or_else(|e| e.into_inner());
    let (at, on) = (NOTED_AT.load(Ordering::Relaxed), ON.load(Ordering::Relaxed));
    if at == 0 || *patched == on { return; }
    let (from, to) = if on { (NOTED.1, NOTED.2) } else { (NOTED.2, NOTED.1) };
    match unsafe { vinny_hook::inline::patch_word(at as usize, from, to) } {
        Ok(()) => *patched = on,
        Err(e) => crate::log(&format!("role lists: +{:#x} stays as it is: {e}", NOTED.0)),
    }
}

/// Whether the roles are expanded, from what the popout keeps.
fn expanded(kept: u32) -> u32 { (kept & 1) ^ ON.load(Ordering::Relaxed) as u32 }

/// The roles to show, how many of them there are, and how many don't fit.
#[repr(C)]
struct Fit([u64; 5]);

type FitFn = unsafe extern "C-unwind" fn(u64, u64, u64, u32, f32) -> Fit;
type ButtonFn = unsafe extern "C-unwind" fn(u64, u32, u64, u64) -> u64;

/// In place of [`FIT`].
unsafe extern "C-unwind" fn fit(widths: u64, count: u64, fitting: u64, kept: u32, height: f32) -> Fit {
    let original: FitFn = unsafe { std::mem::transmute(FIT_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(widths, count, fitting, expanded(kept), height) }
}

/// In place of [`BUTTON`].
unsafe extern "C-unwind" fn button(hidden: u64, kept: u32, total: u64, theme: u64) -> u64 {
    let original: ButtonFn = unsafe { std::mem::transmute(BUTTON_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(hidden, expanded(kept), total, theme) }
}

/// Hooks the two readers, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    let hooks = [(FIT, fit as *const () as usize, &FIT_ORIGINAL), (BUTTON, button as *const () as usize, &BUTTON_ORIGINAL)];
    for (range, ..) in &hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    NOTED_AT.store(m.text_base + slide + NOTED.0, Ordering::Relaxed);
    patch();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_popout_is_expanded_and_the_button_still_flips_it() {
        extern "C-unwind" fn discords_fit(widths: u64, count: u64, fitting: u64, open: u32, height: f32) -> Fit { Fit([widths, count, fitting, open as u64, height.to_bits() as u64]) }
        extern "C-unwind" fn discords_button(hidden: u64, open: u32, total: u64, theme: u64) -> u64 { hidden * 1000 + total * 100 + theme * 10 + open as u64 }
        FIT_ORIGINAL.store(discords_fit as *const () as u64, Ordering::Relaxed);
        BUTTON_ORIGINAL.store(discords_button as *const () as u64, Ordering::Relaxed);
        for (on, kept, open) in [(false, 0, 0), (false, 1, 1), (true, 0, 1), (true, 1, 0)] {
            set(on);
            assert_eq!(unsafe { fit(1, 2, 3, kept, 24.0) }.0, [1, 2, 3, open, 24f32.to_bits() as u64], "on {on}, kept {kept}");
            assert_eq!(unsafe { button(1, kept, 2, 3) }, 1230 + open, "on {on}, kept {kept}");
        }
        set(false);
        assert!(!*PATCHED.lock().unwrap(), "not installed: nothing is patched");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [FIT, BUTTON] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        assert!((CLICK.0..CLICK.1).contains(&NOTED.0));
        let text = m.section("__TEXT", "__text").unwrap();
        let i = (text.offset + NOTED.0 + m.text_base - text.addr) as usize;
        assert_eq!(u32::from_le_bytes(file[i..i + 4].try_into().unwrap()), NOTED.1, "cmp w21, #0");
    }
}
