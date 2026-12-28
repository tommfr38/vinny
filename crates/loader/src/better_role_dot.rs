//! BetterRoleDot (Vencord's): a click on a role's dot copies the role's colour; optionally the dot
//! and the coloured name together, and a dot to click in a profile's roles
//! (`vault/Research/BetterRoleDot.md`).
//!
//! Every dot Discord draws becomes an element in one function ([`DOT`]): Vinny puts that element
//! into a box with a press of its own. Whether a name is coloured or has a dot is decided by the
//! user's role style in a handful of functions, each given a copy of the display settings: they are
//! handed a copy with the style they need. No setting is changed.
//!
//! D15: nothing is logged of who or which role.

#![allow(unsafe_op_in_unsafe_fn, improper_ctypes_definitions)]

use std::cell::Cell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vinny::core::Effect;

use crate::colours::Hsla;
use crate::message_row::Range;
use crate::settings_page::Element;

/// `(&dot, vtable) -> element` (x8): the dot's colour (hsla) at [`COLOUR`].
const DOT: Range = (0x99bce1c, 0x99bcec4, 0xb10b48dff67cce43);
const COLOUR: u64 = 0x50;
/// `(&prefs, guild, colour) -> Option<colour>` (x8): the dot's colour, the name's colour.
const DOT_COLOUR: Range = (0x90d53a4, 0x90d53f8, 0xb0863501c4dbb5f6);
const NAME_COLOUR: Range = (0x90d5598, 0x90d55e8, 0x1635b25c5b827009);
/// `(&prefs, &Option<Vec<u32>>) -> Option<Vec<colour>>` (x8): the same for gradients.
const DOT_GRADIENT: Range = (0x90d5648, 0x90d56c8, 0x7f6161b530ac7a92);
const NAME_GRADIENT: Range = (0x90d56c8, 0x90d5748, 0xad3e28aef4566070);
/// `(&prefs, guild, colour, &Option<Vec<u32>>) -> (name, dot)` (x8, [`BOTH_OUT`] words).
const BOTH_KINDS: Range = (0x90d53f8, 0x90d5598, 0x0052dfb45f13df6c);
const BOTH_OUT: usize = 8;
/// The words of [`BOTH_KINDS`]' result that are the name's; the rest are the dot's.
const NAME_WORDS: usize = 3;
/// `(guild, colour, cx)`: copies of [`DOT_COLOUR`] and [`NAME_COLOUR`] that look at the style
/// themselves, and the originals' own forms with the same arguments.
const DOT_COPY: Range = (0x911df4c, 0x911dff8, 0x777af27021dda2cc);
const NAME_COPY: Range = (0x911dff8, 0x911e0a0, 0xb040948eb22846f1);
const DOT_OF: Range = (0x84c3a68, 0x84c3abc, 0xfa17445537f3de09);
const NAME_OF: Range = (0x84c4188, 0x84c41dc, 0x8fd2c40691c475a4);
/// The mark of a role in a profile: a dot in the "next to names" style, else a plain circle.
const PILL_MARK: Range = (0x522b2e0, 0x522b344, 0xec8255d20da602d7);
/// Relied on: the settings copy (its style byte), the dot's layout, the role marker behind
/// [`PILL_MARK`], who calls that through the module's table, and the table's getter.
const RELIED: [Range; 5] = [
    (0x84c74d0, 0x84c7538, 0xdae3b7a61e5ca9f6),
    (0x811a078, 0x811a09c, 0xb3ffb0692e463593),
    (0x50f63ac, 0x50f67b4, 0x7a87973daa26ec92),
    (0xe398d0, 0xe399e0, 0xbb1349d97f3ca14e),
    (0x90f59e0, 0x90f5a0c, 0xa2a89f9fa85026d8),
];
const HOOKED: [Range; 9] = [DOT, DOT_COLOUR, NAME_COLOUR, DOT_GRADIENT, NAME_GRADIENT, BOTH_KINDS, DOT_COPY, NAME_COPY, PILL_MARK];

/// The settings copy: 16 bytes, the role style at [`STYLE`].
type Prefs = [u8; 16];
const STYLE: usize = 8;
const IN_NAMES: u8 = 0;
const NEXT_TO_NAMES: u8 = 1;

static ON: AtomicBool = AtomicBool::new(false);
static BOTH: AtomicBool = AtomicBool::new(false);
static PROFILE: AtomicBool = AtomicBool::new(false);
/// The originals, in [`HOOKED`]'s order, then [`DOT_OF`] and [`NAME_OF`].
static WAS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];

thread_local! {
    /// A profile's role mark is being made and must be a dot.
    static MARKING: Cell<bool> = const { Cell::new(false) };
}

fn on() -> bool { ON.load(Ordering::Relaxed) }
fn both() -> bool { on() && BOTH.load(Ordering::Relaxed) }
/// As Vencord: only without "both", which gives the profile its dot anyway.
fn profile() -> bool { on() && !both() && PROFILE.load(Ordering::Relaxed) }

fn switch(flag: &AtomicBool, to: bool) {
    // Names and rows that are already made keep their look until made again.
    if flag.swap(to, Ordering::Relaxed) != to { crate::platform_status::redraw(); }
}
pub fn set(to: bool) { switch(&ON, to) }
pub fn set_both(to: bool) { switch(&BOTH, to) }
pub fn set_profile(to: bool) { switch(&PROFILE, to) }

fn styled(mut prefs: Prefs, style: u8) -> Prefs {
    prefs[STYLE] = style;
    prefs
}

unsafe fn was<F: Copy>(which: usize) -> F {
    std::mem::transmute_copy(&(WAS[which].load(Ordering::Acquire) as usize))
}

// ------------------------------------------------------------------ which of name and dot

type Colour = [MaybeUninit<u32>; 5];
type Gradient = [MaybeUninit<u64>; 3];
type ColourFn = unsafe extern "C-unwind" fn(*const Prefs, u64, u64) -> Colour;
type GradientFn = unsafe extern "C-unwind" fn(*const Prefs, u64) -> Gradient;

unsafe extern "C-unwind" fn dot_colour(prefs: *const Prefs, guild: u64, colour: u64) -> Colour {
    let forced = (both() || MARKING.get()).then(|| styled(*prefs, NEXT_TO_NAMES));
    was::<ColourFn>(1)(forced.as_ref().map_or(prefs, |p| p), guild, colour)
}

unsafe extern "C-unwind" fn name_colour(prefs: *const Prefs, guild: u64, colour: u64) -> Colour {
    let forced = both().then(|| styled(*prefs, IN_NAMES));
    was::<ColourFn>(2)(forced.as_ref().map_or(prefs, |p| p), guild, colour)
}

unsafe extern "C-unwind" fn dot_gradient(prefs: *const Prefs, colours: u64) -> Gradient {
    let forced = (both() || MARKING.get()).then(|| styled(*prefs, NEXT_TO_NAMES));
    was::<GradientFn>(3)(forced.as_ref().map_or(prefs, |p| p), colours)
}

unsafe extern "C-unwind" fn name_gradient(prefs: *const Prefs, colours: u64) -> Gradient {
    let forced = both().then(|| styled(*prefs, IN_NAMES));
    was::<GradientFn>(4)(forced.as_ref().map_or(prefs, |p| p), colours)
}

unsafe extern "C" { fn malloc(n: usize) -> *mut std::ffi::c_void; }

/// A second `Option<Vec<u32>>` (capacity, pointer, length; capacity `u64::MAX` for none), from the
/// system's memory, which Discord frees it with. `None` if there is none.
unsafe fn second(vec: &[u64; 3]) -> Option<[u64; 3]> {
    let [capacity, from, len] = *vec;
    if capacity == u64::MAX { return Some(*vec); }
    // An empty Vec has no memory of its own.
    if len == 0 { return Some([0, 4, 0]); }
    let to = malloc(len as usize * 4) as *mut u32;
    if to.is_null() { return None; }
    std::ptr::copy_nonoverlapping(from as *const u32, to, len as usize);
    Some([len, to as u64, len])
}

type Both = [MaybeUninit<u64>; BOTH_OUT];
type BothFn = unsafe extern "C-unwind" fn(*const Prefs, u64, u64, *const [u64; 3]) -> Both;

/// Discord's answer has the name or the dot: asked once for each, and the halves put together.
unsafe extern "C-unwind" fn both_kinds(prefs: *const Prefs, guild: u64, colour: u64, colours: *const [u64; 3]) -> Both {
    let ask: BothFn = was(5);
    let Some(copy) = both().then(|| second(&*colours)).flatten() else { return ask(prefs, guild, colour, colours) };
    // Each call takes its Vec over.
    let name = ask(&styled(*prefs, IN_NAMES), guild, colour, &copy);
    let mut out = ask(&styled(*prefs, NEXT_TO_NAMES), guild, colour, colours);
    out[..NAME_WORDS].copy_from_slice(&name[..NAME_WORDS]);
    out
}

type CopyFn = unsafe extern "C-unwind" fn(u64, u64, u64) -> Colour;

unsafe extern "C-unwind" fn dot_copy(guild: u64, colour: u64, cx: u64) -> Colour {
    was::<CopyFn>(if both() || MARKING.get() { 9 } else { 6 })(guild, colour, cx)
}

unsafe extern "C-unwind" fn name_copy(guild: u64, colour: u64, cx: u64) -> Colour {
    was::<CopyFn>(if both() { 10 } else { 7 })(guild, colour, cx)
}

type MarkFn = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64) -> Element;

unsafe extern "C-unwind" fn pill_mark(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> Element {
    struct Back(bool);
    impl Drop for Back { fn drop(&mut self) { MARKING.set(self.0) } }
    let _back = Back(MARKING.replace(profile()));
    was::<MarkFn>(8)(a, b, c, d, e, f)
}

// ------------------------------------------------------------------ the dot's click

/// "BRDT", then the colour.
const TAG: u64 = 0x4252_4454_0000_0000;
pub fn owns(action: u64) -> bool { action >> 32 == TAG >> 32 }

fn token(colour: Hsla) -> u64 { TAG | u64::from(colour.to_rgba() >> 8) }
fn text(token: u64) -> String { format!("#{:06x}", token & 0xff_ffff) }

/// `gpui::MouseButton::Left` in the event at `+0x10`, as this build stores it.
const LEFT: u8 = 2;

pub fn clicked(token: u64, event: u64) {
    if !on() || crate::message_click::event(event).is_none_or(|e| e.button != LEFT) { return; }
    crate::native::effects(vec![Effect::Copy(text(token)), Effect::Toast("Copied to clipboard!".into())]);
}

unsafe extern "C-unwind" fn dot(it: u64, vtable: u64) -> Element {
    let make: unsafe extern "C-unwind" fn(u64, u64) -> Element = was(0);
    // Read before the call, which moves the dot.
    let colour = on().then(|| *((it + COLOUR) as *const [f32; 4]));
    let dot = make(it, vtable);
    let Some([h, s, l, a]) = colour else { return dot };
    let mut over = crate::ui::div();
    crate::ui::style(&mut over).flex_row().pointing_hand();
    crate::ui::on_press(&mut over, token(Hsla { h, s, l, a }));
    crate::ui::add_element(&mut over, dot);
    crate::ui::finish(over)
}

// ------------------------------------------------------------------ installing

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = HOOKED.into_iter().chain(RELIED).chain([DOT_OF, NAME_OF]).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    // The box around a dot: an element of Vinny's in Discord's.
    crate::name_extras::prepare(m, slide)?;
    for r in HOOKED { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    WAS[9].store(at(DOT_OF) as u64, Ordering::Release);
    WAS[10].store(at(NAME_OF) as u64, Ordering::Release);
    let ours: [*const (); 9] = [dot as *const (), dot_colour as *const (), name_colour as *const (), dot_gradient as *const (),
        name_gradient as *const (), both_kinds as *const (), dot_copy as *const (), name_copy as *const (), pill_mark as *const ()];
    for (i, (range, ours)) in HOOKED.into_iter().zip(ours).enumerate() {
        // SAFETY: the hashes say these are the functions the arguments were read from; none takes
        // arguments on the stack, and each replacement has its signature. All run on Discord's UI
        // thread, and none does anything before its option is on.
        unsafe {
            let hook = vinny_hook::inline::install(at(range), ours as usize)?;
            WAS[i].store(hook.original as u64, Ordering::Release);
            std::mem::forget(hook);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dots_colour_is_copied_as_discords_hex() {
        for rgb in [0x000000u32, 0xffffff, 0xc4c9ce, 0xe91e63, 0x1abc9c, 0x010203] {
            let token = token(Hsla::from_rgba(rgb << 8 | 0xff));
            assert!(owns(token));
            assert_eq!(text(token), format!("#{rgb:06x}"));
        }
        assert!(!owns(0x5556_5348_0000_0001));
    }

    #[test]
    fn only_the_style_byte_changes() {
        let prefs: Prefs = [7; 16];
        let mut want = prefs;
        want[STYLE] = NEXT_TO_NAMES;
        assert_eq!(styled(prefs, NEXT_TO_NAMES), want);
    }

    #[test]
    fn the_gradient_is_copied_whole() {
        let colours = [1u32, 2, 3];
        // SAFETY: a Vec's three words over a live array; the copy is from `malloc`.
        unsafe {
            let [capacity, to, len] = second(&[3, colours.as_ptr() as u64, 3]).unwrap();
            assert_eq!((capacity, len, std::slice::from_raw_parts(to as *const u32, 3)), (3, 3, &colours[..]));
            assert_ne!(to, colours.as_ptr() as u64);
            unsafe extern "C" { fn free(p: *mut std::ffi::c_void); }
            free(to as *mut _);
            assert_eq!(second(&[u64::MAX, 0, 0]), Some([u64::MAX, 0, 0]));
            assert_eq!(second(&[0, 4, 0]), Some([0, 4, 0]));
        }
    }

    #[test]
    #[ignore = "needs the frozen build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in HOOKED.into_iter().chain(RELIED).chain([DOT_OF, NAME_OF]) {
            assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0);
        }
        for r in HOOKED { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", r.0)); }
    }
}
