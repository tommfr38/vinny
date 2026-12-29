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
//! FakeProfileThemes uses the same places the other way round: [`VIEW`] gets the colours hidden in
//! the profile's bio, and the banner is given the same ones. What [`THEME`] says stays Discord's: the
//! profile editor compares your changes with it. With both plugins on, others have no theme at all,
//! as in Vencord. Research: `vault/Research/FakeProfileThemes.md`.
//!
//! No name or id is logged (D15).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

use vinny::plugins::fake_profile_themes::{decode, Colours};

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
/// `(cache, user, server?) -> &profile` or null: what [`VIEW`] is made of. Called.
const PROFILE: Range = (0xe135968, 0xe135af8, 0x402784fcc2615630);
/// Relied on, not called: the editor's bio and pronouns, which says where a bio is.
const BIO_OF: Range = (0xe04401c, 0xe0442d8, 0x29266bd36f805659);
/// Relied on, not called: a profile's card, which looks at [`VIEW_NITRO`].
const CARD: Range = (0xcf953c, 0xcfe9b8, 0xc20f73b919a7bb70);
/// In a profile: the part for the server asked for (first word 2: none), and the `Arc` of the
/// account's own. In a part: the bio, an `Option<String>`.
const SERVER_PART: u64 = 0x290;
const OWN_PART: u64 = 0x480;
const BIO: u64 = 0x58;

/// In the cache: 2 while nobody is logged in, and your id.
const NOBODY: u64 = 0x3870;
const SELF: u64 = 0x3898;
/// In what [`VIEW`] fills: the theme colours' tag, and light (0), dark (1) or neither.
const VIEW_COLOURS: u64 = 0x3c8;
const VIEW_LIGHTNESS: u64 = 0x3e0;
/// Its owner's Nitro: none (0), Classic (1), Nitro (2), Basic (3). The tint asks for it, and the
/// card: +0xcfa840 paints the theme colours only where it is 2.
const VIEW_NITRO: u64 = 0x3e1;
const NITRO: u8 = 2;
/// The user of a popout's view.
const POPOUT_USER: u64 = 0x2630;
/// None, in each of these.
const NONE: u8 = 2;

static ON: AtomicBool = AtomicBool::new(false);
/// FakeProfileThemes: off, on, or on with the bio's colours before Nitro's.
static FAKE: AtomicU8 = AtomicU8::new(0);
const NITRO_FIRST: u8 = 1;
const FAKE_FIRST: u8 = 2;
/// [`PROFILE`], once this Discord is known.
static PROFILE_AT: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// You, by the cache asked last. The banner is drawn after its profile was asked for.
    static ME: Cell<u64> = const { Cell::new(0) };
    /// Where the running call of [`VIEW`], [`THEME`] or [`COLOURS`] writes, if that is to be emptied.
    static OUT: [Cell<u64>; 3] = const { [const { Cell::new(0) }; 3] };
    /// The banner being drawn is somebody else's.
    static OTHERS: Cell<bool> = const { Cell::new(false) };
    /// The colours in the bio of the profile [`VIEW`] is making; then the user and the ones it was given.
    static HIDDEN: Cell<Option<Colours>> = const { Cell::new(None) };
    static GIVEN: Cell<(u64, Option<Colours>)> = const { Cell::new((0, None)) };
    /// What the banner being drawn is to have.
    static FOR_BANNER: Cell<Option<Colours>> = const { Cell::new(None) };
}

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on { crate::window_refresh::soon(crate::message_row::any_app().unwrap_or(0)); }
}

pub fn set_fake(on: bool, nitro_first: bool) {
    let to = match (on, nitro_first) { (false, _) => 0, (_, true) => NITRO_FIRST, _ => FAKE_FIRST };
    if FAKE.swap(to, Ordering::Relaxed) != to { crate::window_refresh::soon(crate::message_row::any_app().unwrap_or(0)); }
}

/// The colours in the bio a profile shows: the server's own if it has one, else the account's.
/// `profile`: what [`PROFILE`] returned.
unsafe fn in_bio(profile: u64) -> Option<Colours> { unsafe {
    if profile == 0 || *(profile as *const u64) == NONE as u64 { return None; }
    let of = |part: u64| {
        let [room, ptr, len] = *((part + BIO) as *const [u64; 3]);
        (room != u64::MAX && ptr != 0 && (1..0x10000).contains(&len)).then(|| std::slice::from_raw_parts(ptr as *const u8, len as usize))
    };
    let server = profile + SERVER_PART;
    let own = *((profile + OWN_PART) as *const u64);
    let bio = (*(server as *const u64) != NONE as u64).then(|| of(server)).flatten().or_else(|| if own == 0 { None } else { of(own + 0x10) })?;
    decode(std::str::from_utf8(bio).ok()?)
} }

/// Discord's own rule for a theme's text: light (0) or dark (1), by its first colour.
fn lightness(colour: u32) -> u8 {
    let [_, r, g, b] = colour.to_be_bytes().map(f64::from);
    (1.0 - (0.299 * r + 0.587 * g + 0.114 * b) / 255.0 > 0.5).into()
}

/// Before a call of `HOOKS[which]`.
extern "C" fn before(which: u64, args: *const [u64; 9]) { unsafe {
    let args = &*args;
    let hidden = match which {
        0 | 1 => {
            let me = if *((args[0] + NOBODY) as *const u64) == NONE as u64 { 0 } else { *((args[0] + SELF) as *const u64) };
            ME.set(me);
            if which == 0 {
                let ask = PROFILE_AT.load(Ordering::Relaxed);
                crate::edit_users::view_before(args[8], args[1], || if ask == 0 { 0 } else {
                    // SAFETY: as below.
                    std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64>(ask as usize)(args[0], args[1], args[2], args[3])
                });
                let hidden = if FAKE.load(Ordering::Relaxed) == 0 || ask == 0 { None } else {
                    // SAFETY: checked by `install`; it only looks in the cache this call was given.
                    let profile: unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64 = std::mem::transmute(ask as usize);
                    in_bio(profile(args[0], args[1], args[2], args[3]))
                };
                if args[1] == me { crate::fake_profile_themes::seen_mine(hidden); }
                HIDDEN.set(hidden);
            }
            args[1] != me
        }
        2 => {
            let user = *((args[0] + POPOUT_USER) as *const u64);
            crate::edit_users::popout_before(args[0], user);
            let (whose, given) = GIVEN.get();
            FOR_BANNER.set(given.filter(|_| whose == user));
            return OTHERS.set(ON.load(Ordering::Relaxed) && user != ME.get());
        }
        _ => OTHERS.get() || FOR_BANNER.get().is_some(),
    };
    let out = if (hidden && (ON.load(Ordering::Relaxed) || which == 3)) || (which == 0 && FAKE.load(Ordering::Relaxed) != 0) { args[8] } else { 0 };
    if which == 0 { GIVEN.set((args[1], None)); }
    OUT.with(|o| o[slot(which)].set(out));
} }

fn slot(which: u64) -> usize { if which == 3 { 2 } else { which as usize } }

/// After it.
extern "C" fn after(which: u64, _: *const [u64; 9]) { unsafe {
    match which {
        0 => crate::edit_users::view_after(),
        2 => crate::edit_users::popout_after(),
        _ => {}
    }
    if which == 2 { FOR_BANNER.set(None); return OTHERS.set(false); }
    let out = OUT.with(|o| o[slot(which)].replace(0));
    if out == 0 { return; }
    let colours = |[primary, accent]: Colours| [1, primary, 1, accent];
    if which != 0 {
        return match FOR_BANNER.get().filter(|_| which == 3) {
            Some(fake) => (out as *mut [u32; 4]).write_unaligned(colours(fake)),
            None => (out as *mut u32).write(NONE as u32),
        };
    }
    if *(out as *const u64) == NONE as u64 { return; }
    let (user, _) = GIVEN.get();
    if ON.load(Ordering::Relaxed) && user != ME.get() {
        ((out + VIEW_COLOURS) as *mut u32).write(NONE as u32);
        ((out + VIEW_LIGHTNESS) as *mut u8).write(NONE);
        return ((out + VIEW_NITRO) as *mut u8).write(0);
    }
    let Some(fake) = HIDDEN.take() else { return };
    let themed = *((out + VIEW_COLOURS) as *const u32) != NONE as u32;
    if themed && FAKE.load(Ordering::Relaxed) != FAKE_FIRST { return; }
    ((out + VIEW_COLOURS) as *mut [u32; 4]).write_unaligned(colours(fake));
    ((out + VIEW_LIGHTNESS) as *mut u8).write(lightness(fake[0]));
    ((out + VIEW_NITRO) as *mut u8).write(NITRO);
    GIVEN.set((user, Some(fake)));
} }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    crate::message_row::prepare(m, slide, &HOOKS)?;
    for range in HOOKS { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (i, range) in HOOKS.iter().enumerate() {
        std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + range.0) as usize, i as u64, before, after)? });
    }
    // FakeProfileThemes needs three more; without them the rest works as before.
    match [PROFILE, BIO_OF, CARD].into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => crate::log(&format!("FakeProfileThemes does nothing: this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => PROFILE_AT.store(m.text_base + slide + PROFILE.0, Ordering::Relaxed),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two tests share the switches.
    static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn only_other_peoples_themes_go() {
        let _alone = ALONE.lock();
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

    /// A profile with this bio for the server and this one of its own.
    fn profile(server: Option<&'static str>, own: Option<&'static str>) -> u64 {
        let part = |bio: Option<&'static str>| {
            let mut p = vec![0u64; 0x100 / 8];
            p[BIO as usize / 8..][..3].copy_from_slice(&bio.map_or([u64::MAX, 7, 7], |b| [1, b.as_ptr() as u64, b.len() as u64]));
            p
        };
        let mut arc = vec![1, 1];
        arc.extend(part(own));
        let mut p = vec![0u64; 0x4a8 / 8];
        let at = SERVER_PART as usize / 8;
        p[at..at + 0x100 / 8].copy_from_slice(&part(server));
        if server.is_none() { p[at] = 2; }
        p[OWN_PART as usize / 8] = Box::leak(arc.into_boxed_slice()).as_ptr() as u64;
        Box::leak(p.into_boxed_slice()).as_ptr() as u64
    }

    #[test]
    fn a_bios_colours_become_the_theme() {
        let _alone = ALONE.lock();
        let hidden: &'static str = Box::leak(vinny::plugins::fake_profile_themes::encode([0xffffff, 0x10]).into_boxed_str());
        let own = |p| unsafe { in_bio(p) };
        assert_eq!(own(profile(None, Some(hidden))), Some([0xffffff, 0x10]));
        assert_eq!(own(profile(Some("hello"), Some(hidden))), None, "the server's bio is the one shown");
        assert_eq!(own(profile(Some(""), Some(hidden))), Some([0xffffff, 0x10]));
        assert_eq!((own(profile(None, None)), own(0)), (None, None));
        assert_eq!((lightness(0xffffff), lightness(0)), (0, 1));

        let run = |mode: u8, themed: bool| {
            FAKE.store(mode, Ordering::Relaxed);
            let mut out = vec![1u64; 0x3e8 / 8];
            let at = out.as_mut_ptr() as u64;
            if !themed { unsafe { ((at + VIEW_COLOURS) as *mut u32).write(2) }; }
            HIDDEN.set(Some([0xffffff, 0x10]));
            GIVEN.set((9, None));
            OUT.with(|o| o[0].set(at));
            after(0, std::ptr::null());
            FAKE.store(0, Ordering::Relaxed);
            // The card is painted in the colours only for Nitro.
            assert_eq!(unsafe { *((at + VIEW_NITRO) as *const u8) } == NITRO, GIVEN.get().1.is_some());
            (unsafe { *((at + VIEW_COLOURS) as *const [u32; 4]) }, GIVEN.get().1.is_some())
        };
        let fake = ([1, 0xffffff, 1, 0x10], true);
        assert_eq!((run(NITRO_FIRST, false), run(FAKE_FIRST, true)), (fake, fake));
        assert_eq!(run(NITRO_FIRST, true), ([1, 0, 1, 0], false), "Nitro's stay");
        // The banner of the same user gets the same ones.
        GIVEN.set((9, Some([3, 4])));
        let mut popout = vec![0u64; 0x2640 / 8];
        for (user, wanted) in [(9, [1, 3, 1, 4]), (8, [7; 4])] {
            popout[POPOUT_USER as usize / 8] = user;
            before(2, &[popout.as_ptr() as u64, 0, 0, 0, 0, 0, 0, 0, 0]);
            let mut out = [7u32; 4];
            before(3, &[0, 0, 0, 0, 0, 0, 0, 0, out.as_mut_ptr() as u64]);
            after(3, std::ptr::null());
            after(2, std::ptr::null());
            assert_eq!(out, wanted);
        }
    }

    /// `cargo test -p vinny-loader -- --ignored profile_themes::`: the guards against the frozen copy.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [PROFILE, BIO_OF, CARD] { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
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
