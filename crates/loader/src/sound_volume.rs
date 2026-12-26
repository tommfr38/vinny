//! NotificationVolume: a volume of its own for the sounds Discord itself makes.
//! `vault/Research/Call Plugins - Sound and Preview.md`.
//!
//! Every sound Discord plays by itself is a command to its player's thread, and all of them go
//! through one function [V]. A command says which sound and how loud, 0 to 1, after Discord's
//! own setting for the output volume was worked in and capped at 1: Vencord multiplies there too.
//! What people play (soundboard, soundmoji) are other kinds of command, and voices and streams
//! don't come this way at all: neither changes.

use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

type Range = (u64, u64, u64);

/// `(&command)`, moved in: hands it to the player's thread. Wrapped.
const SEND: Range = (0x84d290c, 0x84d2994, 0xedeb91dbc8b4ab50);
/// Relied on: what makes the commands of [`volume_at`], in its order; and the thread that takes them.
const RELIED: [Range; 7] = [
    (0x84d2994, 0x84d2d0c, 0xfe9d5c170714ec95),
    (0x84d20b8, 0x84d21b4, 0xa25b71579d4a52c8),
    (0x84d2f30, 0x84d3148, 0x7d55ef8da608277b),
    (0x84d0ee0, 0x84d0f24, 0x3c1ad36caece7c0a),
    (0x84d2344, 0x84d2388, 0x3ff1602fb3c14738),
    (0x84d1d44, 0x84d1d84, 0x6490df395a5c7e4e),
    (0x84208dc, 0x8423e70, 0xa4581908a5a2f34d),
];

/// A command's kind is in its first word. Another first word: the player's own notes.
const KIND: u64 = 1 << 63;
/// The bundled sound a preview in the settings plays has a key that starts so; what the soundboard
/// previews, with the same kind of command, doesn't.
const BUNDLED: &[u8] = b"sounds/";
const LEVELS: u8 = 100;

static PERCENT: AtomicU8 = AtomicU8::new(LEVELS);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// The plugin was switched on with this percentage, or off. Any thread; the next sound follows.
pub fn set(percent: Option<u8>) { PERCENT.store(percent.map_or(LEVELS, |p| p.min(LEVELS)), Ordering::Relaxed); }

/// Where the volume is in a command for a sound of Discord's own.
///
/// # Safety
/// `command` is a whole command of Discord's.
unsafe fn volume_at(command: *const u8) -> Option<usize> { unsafe {
    let word = |at: usize| (command.add(at) as *const u64).read_unaligned();
    match word(0) ^ KIND {
        // The ring, in or out. Without a name it stops.
        0 => (word(0x8) != 0).then_some(0x18),
        // Messages, mentions, mute, join, stream and all the others that play once.
        1 => Some(0x48),
        // A preview: an `Option<String>`, then the volume.
        3 => {
            let (cap, ptr, len) = (word(0x8), word(0x10), word(0x18) as usize);
            (cap != u64::MAX && ptr != 0 && len >= BUNDLED.len() && std::slice::from_raw_parts(ptr as *const u8, BUNDLED.len()) == BUNDLED).then_some(0x50)
        }
        // A stage's waiting music, the orbs' hum, the applause.
        0xc | 0xd => Some(0x8),
        0xf => Some(0xc),
        _ => None,
    }
} }

/// # Safety
/// As [`volume_at`], and the command may be changed.
unsafe fn scale(command: *mut u8, percent: u8) { unsafe {
    if percent >= LEVELS { return; }
    let Some(at) = volume_at(command) else { return };
    let volume = command.add(at) as *mut f32;
    let v = volume.read_unaligned();
    if (0.0..=1.0).contains(&v) { volume.write_unaligned(v * percent as f32 / LEVELS as f32); }
} }

unsafe extern "C-unwind" fn send(command: *mut u8) {
    unsafe {
        scale(command, PERCENT.load(Ordering::Relaxed));
        std::mem::transmute::<u64, unsafe extern "C-unwind" fn(*mut u8)>(ORIGINAL.load(Ordering::Relaxed))(command)
    }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match std::iter::once(SEND).chain(RELIED).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => vinny_hook::points::hookable(m, m.text_base + SEND.0).map(|_| ()),
    }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + SEND.0) as usize, send as *const () as usize)? };
    // Nothing is sent before Discord starts, so the original is known by then.
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command's size.
    const COMMAND: usize = 0x70;
    fn command(kind: u64) -> [u8; COMMAND] {
        let mut c = [0u8; COMMAND];
        c[..8].copy_from_slice(&(kind | KIND).to_le_bytes());
        c
    }
    /// The volume after `percent`, of a command that had 0.5 at `at`.
    fn scaled(mut c: [u8; COMMAND], at: usize, percent: u8) -> f32 {
        c[at..at + 4].copy_from_slice(&0.5f32.to_le_bytes());
        unsafe { scale(c.as_mut_ptr(), percent) };
        f32::from_le_bytes(c[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn only_discords_own_sounds_change() {
        for (kind, at) in [(1, 0x48), (0xc, 0x8), (0xd, 0x8), (0xf, 0xc)] {
            assert_eq!([0, 50, 100].map(|p| scaled(command(kind), at, p)), [0.0, 0.25, 0.5], "kind {kind}");
        }
        for kind in [2, 4, 6, 7, 8, 9, 0xa, 0xb, 0xe] {
            for at in (8..COMMAND).step_by(4) { assert_eq!(scaled(command(kind), at, 0), 0.5, "kind {kind} +{at:#x}"); }
        }
        let mut ring = command(0);
        assert_eq!(scaled(ring, 0x18, 0), 0.5, "stops the ring");
        ring[0x8] = 1;
        assert_eq!(scaled(ring, 0x18, 50), 0.25);
        let mut noted = command(1);
        noted[7] = 0;
        assert_eq!(scaled(noted, 0x48, 0), 0.5, "not a kind at all");
    }

    #[test]
    fn a_preview_is_told_from_the_soundboards() {
        let preview = |key: &str, cap: u64| {
            let mut c = command(3);
            for (at, v) in [(0x8, cap), (0x10, key.as_ptr() as u64), (0x18, key.len() as u64)] { c[at..at + 8].copy_from_slice(&v.to_le_bytes()); }
            scaled(c, 0x50, 50)
        };
        assert_eq!(preview("sounds/message1.mp3", 32), 0.25);
        assert_eq!(preview("soundboard:123", 32), 0.5);
        assert_eq!(preview("sou", 32), 0.5);
        assert_eq!(preview("sounds/message1.mp3", u64::MAX), 0.5, "stops it");
    }

    #[test]
    fn off_is_the_whole_volume() {
        set(Some(30));
        assert_eq!(PERCENT.load(Ordering::Relaxed), 30);
        set(Some(200));
        assert_eq!(PERCENT.load(Ordering::Relaxed), 100);
        set(Some(0));
        set(None);
        assert_eq!(PERCENT.load(Ordering::Relaxed), 100);
        let mut odd = command(1);
        odd[0x48..0x4c].copy_from_slice(&f32::NAN.to_le_bytes());
        unsafe { scale(odd.as_mut_ptr(), 50) };
        assert!(f32::from_le_bytes(odd[0x48..0x4c].try_into().unwrap()).is_nan());
    }

    /// `cargo test -p vinny-loader -- --ignored sound_volume`: the guards, and where the volumes are.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        check(&m).unwrap();
        let word = |at: u64| u32::from_le_bytes(data[at as usize..at as usize + 4].try_into().unwrap());
        let words = |r: Range| (r.0..r.1).step_by(4).map(word).collect::<Vec<_>>();
        // Each maker calls the function, with its command on the stack.
        for r in &RELIED[..6] {
            assert!((r.0..r.1).step_by(4).any(|at| word(at) >> 26 == 0b100101 && at as i64 + (((word(at) << 6) as i32) >> 6) as i64 * 4 == SEND.0 as i64), "+{:#x}", r.0);
        }
        // str s0, [sp, #x], the command at sp + y.
        let stores = |r: Range, x: u32| words(r).contains(&(0xbd00_03e0 | x / 4 << 10));
        assert!(stores(RELIED[4], 0x8) && stores(RELIED[5], 0xc));
        // The ring's volume, with the command at +0x40, and one sound's, with it at +0x18.
        assert!(stores(RELIED[0], 0x40 + 0x18) && words(RELIED[1]).contains(&(0xbd00_03e8 | (0x18 + 0x48) / 4 << 10)) && stores(RELIED[3], 0x8));
        // The preview's: `mov w8, #1.0f`, `str w8, [sp, #0xa0]`, and `add x0, sp, #0x50`.
        assert_eq!([0x84d30d0u64, 0x84d30d4, 0x84d30f0].map(word), [0x52a7_f008, 0xb900_a3e8, 0x9101_43e0]);
        // What its key starts with, after the length in the format's text.
        assert_eq!(&data[0x164190f4..0x164190fc], b"\x07sounds/");
    }
}
