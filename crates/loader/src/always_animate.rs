//! AlwaysAnimate on stable 2.0.102170: what Discord animates under the pointer animates without it.
//! `vault/Research/AlwaysAnimate.md`.
//!
//! Discord's own answer for "the pointer is on it" is given in each place, so everything after it
//! (the window in front, "Reduce motion", a picture that can't move) stays Discord's to decide:
//! - [`AVATAR`], [`NAME`]: the element says whether it plays; Vinny says so before it is drawn;
//! - [`COLLECTIBLE`]: whether an avatar decoration plays, asked for each row;
//! - [`PATCHES`]: a branch on the pointer, or the mode of a picture, one instruction each.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

type Range = (u64, u64, u64);

/// `(avatar, window, app)`: draws an avatar.
const AVATAR: Range = (0xa23d580, 0xa240ce4, 0x31bc21b9f3af7bcf);
/// In an avatar: its animated picture (-1: none), and whether that one is wanted.
const ANIMATED: usize = 0x40;
const PLAYS: usize = 0x60;
/// `(name, window, app)`: draws a name with colours or a style.
const NAME: Range = (0x95efd24, 0x95f35d4, 0x8550c0a89e9000a0);
/// In a name: 0 no effect, 1 a still one, 2 a moving one.
const EFFECT: usize = 0x107;
/// `(when, reduced motion) -> bool`: whether a decoration plays.
const COLLECTIBLE: Range = (0xd23c9ec, 0xd23caa4, 0x51982bbc4e345abd);
/// Draw a server's icon in the server list, a name plate, a server's banner.
const RAIL_ICON: Range = (0x1b8a728, 0x1b8cf88, 0x34bb0dde19f03b55);
const NAMEPLATE: Range = (0x82bdac0, 0x82bf178, 0xb40617384061ce13);
const BANNER: Range = (0x2cb7614, 0x2cb8a24, 0x1bf939b9dcc782d8);
/// Not touched: whether motion is allowed (the window, "Reduce motion"), as [`NAME`] asks it.
const MOTION: Range = (0xa1c2644, 0xa1c26c0, 0x3e7410139b289e38);

const HOOKED: [Range; 3] = [AVATAR, NAME, COLLECTIBLE];
const RELIED_ON: [Range; 4] = [RAIL_ICON, NAMEPLATE, BANNER, MOTION];

/// Where, Discord's instruction, Vinny's.
const PATCHES: [(u64, u32, u32); 3] = [
    // `tbz w8, #0`: past the animated icon, off the pointer. A `nop`.
    (0x1b8a914, 0x3600_0428, 0xd503_201f),
    // `tbnz w8, #0`: to the moving plate, under the pointer. `b`, to the same place.
    (0x82be6c8, 0x3700_2ec8, 0x1400_0176),
    // `mov x1, x24`: the mode of a banner that can move. `mov w1, #1`: moves in a window in front.
    (0x2cb7d1c, 0xaa18_03e1, 0x5280_0021),
];

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where Discord's code starts; 0 until everything was found and hooked.
static BASE: AtomicU64 = AtomicU64::new(0);
static PATCHED: Mutex<[bool; PATCHES.len()]> = Mutex::new([false; PATCHES.len()]);

/// The plugin was switched. Any thread.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on { return; }
    patch();
    crate::platform_status::redraw();
}

fn patch() {
    let mut patched = PATCHED.lock().unwrap_or_else(|e| e.into_inner());
    let (base, on) = (BASE.load(Ordering::Relaxed), ON.load(Ordering::Relaxed));
    if base == 0 { return; }
    for ((at, theirs, ours), done) in PATCHES.into_iter().zip(patched.iter_mut()) {
        if *done == on { continue; }
        let (from, to) = if on { (theirs, ours) } else { (ours, theirs) };
        match unsafe { vinny_hook::inline::patch_word((base + at) as usize, from, to) } {
            Ok(()) => *done = on,
            Err(e) => crate::log(&format!("AlwaysAnimate: +{at:#x} stays as it is: {e}")),
        }
    }
}

/// # Safety
/// `avatar` must be an avatar about to be drawn.
unsafe fn play_avatar(avatar: *mut u8) { unsafe {
    // Without an animated picture the byte is never set or read.
    if *(avatar.add(ANIMATED) as *const u64) != u64::MAX { *avatar.add(PLAYS) = 1; }
} }

/// # Safety
/// `name` must be a name about to be drawn.
unsafe fn play_name(name: *mut u8) { unsafe {
    if *name.add(EFFECT) == 1 { *name.add(EFFECT) = 2; }
} }

/// Before [`AVATAR`] (0) and [`NAME`] (1), which own what they are given.
extern "C" fn drawn(which: u64, regs: *const [u64; 9]) {
    if !ON.load(Ordering::Relaxed) { return; }
    let element = unsafe { (*regs)[0] } as *mut u8;
    if element.is_null() { return; }
    unsafe { if which == 0 { play_avatar(element) } else { play_name(element) } }
}

/// When a decoration plays. By `kind`: 0 and 1 under the pointer, for a while (`since`: when it came);
/// 4 under the pointer or picked; 6 and more while somebody speaks. The rest don't ask about either.
#[repr(C)]
struct When { kind: u64, first: u8, second: u8, _since: [u8; 6], window: u8, _off_pointer: u8 }

/// Discord's answer, if the pointer and speaking didn't matter. `None`: as Discord says.
fn always(when: &When, reduced: bool) -> Option<bool> {
    if reduced { return None; }
    match when.kind {
        0 | 1 => Some(when.window & 1 == 1),
        4 => Some(true),
        2 | 3 | 5 => None,
        _ => Some(when.second & 1 == 1),
    }
}

unsafe extern "C-unwind" fn collectible(when: *const When, reduced: bool) -> bool {
    let original: unsafe extern "C-unwind" fn(*const When, bool) -> bool = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    let ours = if ON.load(Ordering::Relaxed) { always(unsafe { &*when }, reduced) } else { None };
    ours.unwrap_or_else(|| unsafe { original(when, reduced) })
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(range) = HOOKED.into_iter().chain(RELIED_ON).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    HOOKED.iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0).map(|_| ()))
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let base = m.text_base + slide;
    let at = |r: Range| (base + r.0) as usize;
    let decoration = unsafe { vinny_hook::inline::install(at(COLLECTIBLE), collectible as *const () as usize)? };
    ORIGINAL.store(decoration.original as u64, Ordering::Relaxed);
    std::mem::forget(decoration);
    std::mem::forget(unsafe { vinny_hook::inline::probe(at(AVATAR), 0, drawn)? });
    std::mem::forget(unsafe { vinny_hook::inline::probe(at(NAME), 1, drawn)? });
    BASE.store(base, Ordering::Relaxed);
    patch();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn when(kind: u64, first: u8, second: u8, window: u8) -> When {
        When { kind, first, second, _since: [0; 6], window, _off_pointer: 1 }
    }

    #[test]
    fn a_decoration_plays_off_the_pointer_but_not_against_reduced_motion_or_behind_other_windows() {
        assert_eq!(always(&when(0, 0, 0, 1), false), Some(true), "off the pointer");
        assert_eq!(always(&when(1, 0, 0, 0), false), Some(false), "another window is in front");
        assert_eq!(always(&when(4, 0, 0, 0), false), Some(true));
        assert_eq!((always(&when(6, 0, 1, 0), false), always(&when(6, 1, 0, 0), false)), (Some(true), Some(false)), "nobody speaks; behind");
        for kind in 0..8 { assert_eq!(always(&when(kind, 1, 1, 1), true), None, "reduced motion"); }
        for kind in [2, 3, 5] { assert_eq!(always(&when(kind, 1, 1, 1), false), None); }
        assert_eq!((std::mem::offset_of!(When, first), std::mem::offset_of!(When, window)), (8, 0x10));
    }

    #[test]
    fn only_what_can_move_is_told_to() {
        let mut avatar = [0u8; 0x180];
        unsafe { play_avatar(avatar.as_mut_ptr()) };
        assert_eq!(avatar[PLAYS], 1);
        avatar[PLAYS] = 7;
        avatar[ANIMATED..ANIMATED + 8].fill(0xff);
        unsafe { play_avatar(avatar.as_mut_ptr()) };
        assert_eq!(avatar[PLAYS], 7, "no animated picture: left alone");
        for (from, to) in [(0, 0), (1, 2), (2, 2)] {
            let mut name = [0u8; 0x110];
            name[EFFECT] = from;
            unsafe { play_name(name.as_mut_ptr()) };
            assert_eq!(name[EFFECT], to);
        }
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        check(&m).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        for (i, (at, theirs, _)) in PATCHES.into_iter().enumerate() {
            let range = RELIED_ON[i];
            assert!((range.0..range.1).contains(&at));
            let from = (text.offset as u64 + at + m.text_base - text.addr) as usize;
            assert_eq!(u32::from_le_bytes(file[from..from + 4].try_into().unwrap()), theirs, "+{at:#x}");
        }
        // The plate's branch still goes where Discord's did.
        let (_, theirs, ours) = PATCHES[1];
        assert_eq!(theirs >> 5 & 0x3fff, ours & 0x3ff_ffff);
    }
}
