//! NoProfileThemes: other people's profiles without their Nitro theme, as Vencord's
//! `canEditThemes` = false for everyone but yourself.
//!
//! Research: `vault/Research/Profile Plugins - Popout.md`.
//!
//! Stable 2.0.102170 [V]. Discord asks its cache for a profile through [`VIEW`], which leaves the
//! theme colours out where the owner has no Nitro. Vinny makes it leave out everybody's but yours:
//! the same bytes Discord itself writes for "no theme" and for "no Nitro": a Nitro profile without
//! theme colours is tinted with its avatar's. Two places take the colours past it: some
//! ask [`THEME`] for them, and the popout's banner ([`BANNER`]) reads them with [`COLOURS`].
//!
//! No name or id is logged (D15).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::message_row::Range;

/// `(cache, user, server?, .., out)`: what is drawn of a profile; its first word is 2 without one.
const VIEW: Range = (0xe107880, 0xe108468, 0xbdad33b03c9d189f);
/// `(cache, user, server?, out)`: the theme colours alone, whoever has them.
const THEME: Range = (0xe10b51c, 0xe10b720, 0x1d992671bc8378f9);
/// `(profile's view, ..)`: the banner of a popout and of the profile beside a DM.
const BANNER: Range = (0xcb88fc, 0xcbc2ac, 0x7e4c6c845480cea2);
/// `(a part of a loaded profile, out)`: its theme colours.
const COLOURS: Range = (0xe687838, 0xe687884, 0x250a81f0eabd2c2a);
const HOOKS: [Range; 4] = [VIEW, THEME, BANNER, COLOURS];

/// In the cache: 2 while nobody is logged in, and your id.
const NOBODY: u64 = 0x3870;
const SELF: u64 = 0x3898;
/// In what [`VIEW`] fills: the theme colours' tag, and light (0), dark (1) or neither.
const VIEW_COLOURS: u64 = 0x3c8;
const VIEW_LIGHTNESS: u64 = 0x3e0;
/// Its owner's Nitro: none (0), Classic (1), Nitro (2), Basic (3). Only the tint asks for it.
const VIEW_NITRO: u64 = 0x3e1;
/// The user of a popout's view.
const POPOUT_USER: u64 = 0x2630;
/// None, in each of these.
const NONE: u8 = 2;

static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// You, by the cache asked last. The banner is drawn after its profile was asked for.
    static ME: Cell<u64> = const { Cell::new(0) };
    /// Where the running call of [`VIEW`], [`THEME`] or [`COLOURS`] writes, if that is to be emptied.
    static OUT: [Cell<u64>; 3] = const { [const { Cell::new(0) }; 3] };
    /// The banner being drawn is somebody else's.
    static OTHERS: Cell<bool> = const { Cell::new(false) };
}

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on { crate::window_refresh::soon(crate::message_row::any_app().unwrap_or(0)); }
}

/// Before a call of `HOOKS[which]`.
extern "C" fn before(which: u64, args: *const [u64; 9]) { unsafe {
    let args = &*args;
    let hidden = match which {
        0 | 1 => {
            let me = if *((args[0] + NOBODY) as *const u64) == NONE as u64 { 0 } else { *((args[0] + SELF) as *const u64) };
            ME.set(me);
            args[1] != me
        }
        2 => return OTHERS.set(ON.load(Ordering::Relaxed) && *((args[0] + POPOUT_USER) as *const u64) != ME.get()),
        _ => OTHERS.get(),
    };
    let out = if hidden && ON.load(Ordering::Relaxed) { args[8] } else { 0 };
    OUT.with(|o| o[slot(which)].set(out));
} }

fn slot(which: u64) -> usize { if which == 3 { 2 } else { which as usize } }

/// After it.
extern "C" fn after(which: u64, _: *const [u64; 9]) { unsafe {
    if which == 2 { return OTHERS.set(false); }
    let out = OUT.with(|o| o[slot(which)].replace(0));
    if out == 0 { return; }
    if which != 0 { return (out as *mut u32).write(NONE as u32); }
    if *(out as *const u64) == NONE as u64 { return; }
    ((out + VIEW_COLOURS) as *mut u32).write(NONE as u32);
    ((out + VIEW_LIGHTNESS) as *mut u8).write(NONE);
    ((out + VIEW_NITRO) as *mut u8).write(0);
} }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    crate::message_row::prepare(m, slide, &HOOKS)?;
    for range in HOOKS { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (i, range) in HOOKS.iter().enumerate() {
        std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + range.0) as usize, i as u64, before, after)? });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: they share the switch.
    #[test]
    fn only_other_peoples_themes_go() {
        const ME_ID: u64 = 7;
        let mut cache = vec![0u64; 0x3900 / 8];
        cache[SELF as usize / 8] = ME_ID;
        let at = cache.as_ptr() as u64;
        let view = |cache: u64, user: u64| {
            let mut out = vec![1u64; 0x3e8 / 8];
            out[VIEW_LIGHTNESS as usize / 8] = 0x0201; // dark, Nitro
            let args = [cache, user, 0, 0, 0, 0, 0, 0, out.as_mut_ptr() as u64];
            before(0, &args);
            // Discord's function asks for the parts' colours in between.
            assert!(!theirs_emptied());
            after(0, &args);
            (out[VIEW_COLOURS as usize / 8] as u32, out[VIEW_LIGHTNESS as usize / 8], out.iter().filter(|w| **w != 1).count())
        };
        fn theirs_emptied() -> bool {
            let mut out = [1u32; 4];
            let args = [0, 0, 0, 0, 0, 0, 0, 0, out.as_mut_ptr() as u64];
            before(3, &args);
            after(3, &args);
            out[0] == 2
        }
        let theme = |user: u64| {
            let mut out = [1u32; 4];
            let args = [at, user, 0, 0, 0, 0, 0, 0, out.as_mut_ptr() as u64];
            before(1, &args);
            after(1, &args);
            out
        };
        let mut popout = vec![0u64; 0x2640 / 8];
        let mut banner = |user: u64| {
            popout[POPOUT_USER as usize / 8] = user;
            let args = [popout.as_ptr() as u64, 0, 0, 0, 0, 0, 0, 0, 0];
            before(2, &args);
            let gone = theirs_emptied();
            after(2, &args);
            assert!(!theirs_emptied(), "only during the banner");
            gone
        };

        assert_eq!((view(at, 9), theme(9), banner(9)), ((1, 0x0201, 1), [1; 4], false), "off");
        ON.store(true, Ordering::Relaxed);
        assert_eq!((view(at, 9), theme(9), banner(9)), ((2, 0x0002, 2), [2, 1, 1, 1], true), "somebody else");
        assert_eq!((view(at, ME_ID), theme(ME_ID), banner(ME_ID)), ((1, 0x0201, 1), [1; 4], false), "you");
        let mut none = vec![2u64; 0x3e8 / 8];
        none[1..].fill(5);
        let args = [at, 9, 0, 0, 0, 0, 0, 0, none.as_mut_ptr() as u64];
        before(0, &args);
        after(0, &args);
        assert!(none[1..].iter().all(|w| *w == 5), "no profile: nothing is written");
        cache[NOBODY as usize / 8] = 2;
        assert_eq!(view(cache.as_ptr() as u64, ME_ID).0, 2, "nobody is logged in");
        ON.store(false, Ordering::Relaxed);
    }

    /// `cargo test -p vinny-loader -- --ignored profile_themes::`: the guards against the frozen copy.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKS {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
            vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0));
        }
        let text = m.section("__TEXT", "__text").unwrap();
        let code = |at: u64| u32::from_le_bytes(file[(text.offset as u64 + at + m.text_base - text.addr) as usize..][..4].try_into().unwrap());
        // The pending edits go onto a view here: its colours' place, its lightness.
        assert_eq!(code(0xe045dc0), 0x9100_0000 | (VIEW_COLOURS as u32) << 10 | 19 << 5 | 9, "add x9, x19, #0x3c8");
        assert_eq!(code(0xe045dec), 0x3900_0000 | (VIEW_LIGHTNESS as u32) << 10 | 19 << 5 | 8, "strb w8, [x19, #0x3e0]");
        // The view's Nitro byte, its copy for the full profile, and the tint's question there and in a popout.
        let ldrb = |to: u32, from: u32, at: u64| 0x3940_0000 | (at as u32) << 10 | from << 5 | to;
        assert_eq!(code(0xe108360), 0x3900_0000 | (VIEW_NITRO as u32) << 10 | 19 << 5 | 24, "strb w24, [x19, #0x3e1]");
        assert_eq!(code(0xa8a52f0), ldrb(21, 20, VIEW_NITRO));
        for (at, from, place) in [(0x72e2e40, 22, 0x281), (0x72e306c, 22, 0x281), (0xcfa83c, 25, 0x308 + VIEW_NITRO), (0xcba0a8, 21, 0x378 + VIEW_NITRO)] {
            assert_eq!(code(at), ldrb(0, from, place), "+{at:#x}");
            assert_eq!(code(at + 4) & 0xfc00_0000, 0x9400_0000, "+{at:#x} asks +0x563ddec");
        }
        assert_eq!((code(0x563ddec), code(0x563ddf0)), (0x1200_1c08, 0x7100_091f), "and w8, w0, #0xff; cmp w8, #2");
        // The popout asks who you are; its cache starts 0x10 into the client's part.
        assert_eq!(code(0xcfa624), 0xf940_0000 | ((NOBODY as u32 + 0x10) / 8) << 10 | 8 << 5 | 9, "ldr x9, [x8, #0x3880]");
        assert_eq!(code(0xcfa63c), 0xf940_0000 | ((SELF as u32 + 0x10) / 8) << 10 | 8 << 5 | 8, "ldr x8, [x8, #0x38a8]");
        assert_eq!(code(0xcfa7a8), 0x9100_4120, "add x0, x9, #0x10");
        // The banner's view, and its call of COLOURS through a jump.
        assert_eq!(code(0xcb893c), 0xaa00_03f6, "mov x22, x0");
        assert_eq!(code(0xcbb508), 0xf940_0000 | (POPOUT_USER as u32 / 8) << 10 | 22 << 5 | 19, "ldr x19, [x22, #0x2630]");
        assert_eq!(code(0xcbb448), 0x9400_0000 | ((0x7c277d0 - 0xcbb448) / 4) as u32);
        assert_eq!(code(0x7c277d0), 0x1400_0000 | ((COLOURS.0 - 0x7c277d0) / 4) as u32);
    }
}
