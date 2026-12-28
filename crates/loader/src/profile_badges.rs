//! PlatformIndicators' pictures before the badges of a profile, where Vencord's ProfileBadgesAPI
//! puts badges with `position: START`.
//!
//! Research: `vault/Research/Name Plugins - Rows.md`.
//!
//! Stable 2.0.102170 [V]. Discord has two kinds of profile:
//! - the popouts and the profile beside a DM are gpui elements. [`BADGES`] gives the row of badges,
//!   or none; Vinny puts its pictures before it, or gives them alone;
//! - the full profile is built of `leyline` boxes. [`FULL`] builds it, and in it [`TAG_AND_BADGES`]
//!   makes a list of two: the server tag, then the badges. Vinny's pictures go in with the tag.
//!
//! No name or id is logged (D15).

use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::message_row::{self as row, Node, Range, KIT};
use crate::name_extras::{self, Extra};
use crate::platform_status as status;
use crate::settings_page::Element;
use crate::ui;

/// `(name, its length, .., .., &the view's part, &badges moved in, app) -> element or none`. Replaced.
const BADGES: Range = (0xe249d0, 0xe24b14, 0x1b76a774f07593a5);
/// Relied on: its only caller, which says where in the view that part is.
const IDENTITY: Range = (0xcbe618, 0xcc31d0, 0xb8600bb2412523c7);
/// `(&view, cx) -> box`: a full profile. Replaced.
const FULL: Range = (0x757f90c, 0x7584598, 0xed18b4c247229db4);
/// `(&[`Pair`] moved in) -> Vec<element>`. Replaced.
const TAG_AND_BADGES: Range = (0x7403840, 0x7403948, 0xb898f124a11fe3cc);
/// Relied on: what uses the pair up, its only caller, and the way there from [`FULL`].
const USES: [Range; 6] = [
    (0x72e64b0, 0x72e65f4, 0x7ec116f85b44cd7f),
    (0x7502324, 0x7502dbc, 0xd04b368830a7768c),
    (0x7495bac, 0x7495c20, 0x38b2919c348a12bc),
    (0x7498b9c, 0x7498ce0, 0x480b757bca8a7b9e),
    (0x7495c20, 0x7495c94, 0x1f2c834f8d76cf72),
    (0x7498ce0, 0x7498e40, 0xd8c09f6851a1570f),
];
const CENTER: Range = (0x929c580, 0x929c5d0, 0xaa5ed29720a92262);

/// From the view's part to whose profile it is (0x25f8 and 0x2630 in the view).
const PART_USER: u64 = 0x2630 - 0x25f8;
/// Whose profile a full one is.
const FULL_USER: u64 = 0x788;
/// Between badges, in px.
const GAP: f32 = 4.0;

static BADGES_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static FULL_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static PAIR_ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// The server tag's box (0: none), if `has_tag`, and what the badges are made from.
#[repr(C)]
struct Pair { has_tag: u64, tag: u64, badges: [u64; 4] }
#[repr(C)]
struct List([u64; 3]);
type BadgesFn = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64) -> Element;
type FullFn = unsafe extern "C-unwind" fn(u64, u64) -> u64;
type PairFn = unsafe extern "C-unwind" fn(*mut Pair) -> List;

thread_local! {
    /// Whose full profile is being built.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

fn wanted() -> bool { status::wants_badges() || crate::user_voice_show::wants_profiles() }

fn pictures(user: u64) -> Vec<Extra> {
    let mut all = crate::user_voice_show::in_profile(user);
    all.append(&mut status::in_profile(user));
    for (i, one) in all.iter_mut().enumerate() { if i > 0 { one.gap_before = GAP; } }
    all
}

fn failed() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log("PlatformIndicators: Vinny's part failed on a profile; it is as Discord has it"));
}

/// In place of [`BADGES`].
unsafe extern "C-unwind" fn badges(name: u64, len: u64, a: u64, b: u64, part: u64, theirs_moved: u64, app: u64) -> Element { unsafe {
    let theirs: BadgesFn = std::mem::transmute(BADGES_ORIGINAL.load(Ordering::Relaxed) as usize);
    let made = theirs(name, len, a, b, part, theirs_moved, app);
    if !wanted() || !ui::enabled() { return made; }
    status::drawn_in(app);
    let user = *((part + PART_USER) as *const u64);
    let ours = || {
        let mut ours = pictures(user);
        // First word 0: Discord has no badges for them.
        if made.0[0] != 0 && let Some(last) = ours.last_mut() { last.gap_after = GAP; }
        crate::member_rows::boxes(ours, app)
    };
    match catch_unwind(AssertUnwindSafe(ours)) {
        Ok(boxes) if boxes.is_empty() => made,
        Ok(boxes) => {
            let mut line = ui::div();
            ui::style(&mut line).flex_row().center();
            for one in boxes { ui::add_div(&mut line, one); }
            if made.0[0] != 0 { ui::add_element(&mut line, made); }
            ui::finish(line)
        }
        Err(_) => { failed(); made }
    }
} }

/// In place of [`FULL`].
unsafe extern "C-unwind" fn full(view: u64, cx: u64) -> u64 { unsafe {
    let theirs: FullFn = std::mem::transmute(FULL_ORIGINAL.load(Ordering::Relaxed) as usize);
    struct Done;
    impl Drop for Done { fn drop(&mut self) { NOW.set(0) } }
    let _done = Done;
    if wanted() { NOW.set(*((view + FULL_USER) as *const u64)); }
    theirs(view, cx)
} }

/// In place of [`TAG_AND_BADGES`].
unsafe extern "C-unwind" fn tag_and_badges(pair: *mut Pair) -> List { unsafe {
    let theirs: PairFn = std::mem::transmute(PAIR_ORIGINAL.load(Ordering::Relaxed) as usize);
    let user = NOW.take();
    if user != 0 && let Err(_) = catch_unwind(AssertUnwindSafe(|| join(user, &mut *pair))) { failed(); }
    theirs(pair)
} }

unsafe fn join(user: u64, pair: &mut Pair) { unsafe {
    let mut pictures = pictures(user);
    let Some(first) = pictures.first_mut() else { return };
    let tag = if pair.has_tag != 0 { std::mem::take(&mut pair.tag) } else { 0 };
    let mut group = Node::new().with(KIT.flex).with(KIT.flex_none).with(CENTER);
    if tag != 0 { first.gap_before = GAP; group = group.child(Node(tag)); }
    for (i, one) in pictures.iter().enumerate() {
        let made = name_extras::build(one, (user ^ 0x6675_6c6c).wrapping_mul(0x100_0000_01b3).wrapping_add(i as u64));
        if made != 0 { group = group.child(Node(made)); }
    }
    (pair.has_tag, pair.tag) = (1, group.0);
} }

const HOOKS: [Range; 3] = [BADGES, FULL, TAG_AND_BADGES];

/// Hooks both kinds, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    name_extras::prepare(m, slide)?;
    row::prepare(m, slide, &[HOOKS.as_slice(), &USES, &[IDENTITY, CENTER]].concat())?;
    for range in HOOKS { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let hooks = [(BADGES, badges as *const () as usize, &BADGES_ORIGINAL), (TAG_AND_BADGES, tag_and_badges as *const () as usize, &PAIR_ORIGINAL), (FULL, full as *const () as usize, &FULL_ORIGINAL)];
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_profile_is_noted_only_while_it_is_built() {
        extern "C-unwind" fn theirs(_: u64, cx: u64) -> u64 { NOW.get() * 10 + cx }
        FULL_ORIGINAL.store(theirs as *const () as u64, Ordering::Relaxed);
        let mut view = vec![0u64; 0x790 / 8];
        view[FULL_USER as usize / 8] = 7;
        // The option is off.
        assert_eq!((unsafe { full(view.as_ptr() as u64, 3) }, NOW.get()), (3, 0));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKS.into_iter().chain(USES).chain([IDENTITY, CENTER]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKS { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
