//! SecretRingToneEnabler (port of Vencord's): the incoming call always has one of the secret
//! ringtones. `vault/Research/SecretRingTone.md`.
//!
//! Discord picks the ring once per start and sound pack: with the Classic pack one time in a
//! thousand "beat" or "snow halation", half and half [V]. Vencord's two patches, here on Discord's
//! own instructions: that chance is taken out, and with `onlySnow` the half and half too. Other
//! sound packs and the holiday rings keep theirs.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

/// `(ring state, app)`: starts and stops the ring, and picks it.
const RING: Range = (0x84d2994, 0x84d2d0c, 0xfe9d5c170714ec95);

const NOP: u32 = 0xd503_201f;
/// Where, Discord's instruction, Vinny's, and whether only `onlySnow` wants it.
const PATCHES: [(u64, u32, u32, bool); 3] = [
    // "Not the one in a thousand" (b.hs) goes nowhere.
    (0x84d2c54, 0x5400_01c2, NOP, false),
    // The ring's length and name, by a random bit (csel x21, x9, x8, eq; csel x20, ...): the second's (mov).
    (0x84d2c64, 0x9a88_0135, 0xaa08_03f5, true),
    (0x84d2c78, 0x9a88_0134, 0xaa08_03f4, true),
];

static ON: AtomicBool = AtomicBool::new(false);
static ONLY_SNOW: AtomicBool = AtomicBool::new(false);
/// Where Discord's code starts; 0 until it was checked.
static BASE: AtomicU64 = AtomicU64::new(0);
/// Which of [`PATCHES`] are in.
static PATCHED: Mutex<[bool; PATCHES.len()]> = Mutex::new([false; PATCHES.len()]);

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); patch(); }
pub fn set_only_snow(on: bool) { ONLY_SNOW.store(on, Ordering::Relaxed); patch(); }

/// Puts the changed instructions in or back, whichever the switches say.
fn patch() {
    let mut patched = PATCHED.lock().unwrap_or_else(|e| e.into_inner());
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 { return; }
    for ((at, discords, vinnys, snow), is) in PATCHES.iter().zip(patched.iter_mut()) {
        let on = ON.load(Ordering::Relaxed) && (!snow || ONLY_SNOW.load(Ordering::Relaxed));
        if *is == on { continue; }
        let (from, to) = if on { (*discords, *vinnys) } else { (*vinnys, *discords) };
        match unsafe { vinny_hook::inline::patch_word((base + at) as usize, from, to) } {
            Ok(()) => *is = on,
            Err(e) => crate::log(&format!("secret ringtone: +{at:#x} stays as it is: {e}")),
        }
    }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if crate::settings_menu::section_hash(m, RING) == Some(RING.2) { return Ok(()); }
    Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", RING.0))
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    patch();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p vinny-loader -- --ignored secret_ringtone`.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&data).unwrap()).unwrap();
        let word = |at: u64| u32::from_le_bytes(data[at as usize..at as usize + 4].try_into().unwrap());
        for (at, discords, vinnys, _) in PATCHES {
            assert_eq!(word(at), discords, "+{at:#x}");
            // What a `csel xD, x9, xM, eq` becomes: `mov xD, xM`.
            if vinnys != NOP { assert_eq!(vinnys, 0xaa00_03e0 | discords & 0x1f_001f); }
        }
        // x8 and w8 are the snow one there: `add x8, x8, #0x904`, `mov w8, #26`.
        assert_eq!([0x84d2c6c, 0x84d2c5c].map(word), [0x9124_1108, 0x5280_0348]);
        assert_eq!(&data[0x13d74904..][..26], b"call_ringing_snow_halation");
        // Both files come with Discord.
        for file in [&b"sounds/call_ringing_beat.mp3"[..], b"sounds/call_ringing_snow_halation.mp3"] {
            assert!(data[0x13f80000..0x14100000].windows(file.len()).any(|w| w == file));
        }
    }
}
