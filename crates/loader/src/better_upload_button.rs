//! BetterUploadButton (port of Vencord's): a click on the message box's "+" opens the file
//! chooser, a right click opens its menu.
//!
//! Stable 2.0.102170; `vault/Research/BetterUploadButton.md`. Discord's "+" has no click or double
//! click of its own: a popover trigger takes presses and releases. A left press there is noted
//! (`DOWN`), its release opens the menu (`TOGGLE`); the right button's does nothing. Vinny makes
//! the right button look like the left one there, and lets a left release do what the menu's
//! "Upload a File" does.

use std::cell::Cell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

/// `(view, button, &pressed, cx)`: a mouse button went down on the "+".
const DOWN: Range = (0x3ad3b48, 0x3ad3c94, 0x24efb42adea07fe2);
/// `(closure, view, vtable, cx)`: a button came up over the "+"; it calls `TOGGLE` with it.
const UP: Range = (0x3b4cb8c, 0x3b4cc90, 0xab06d13ceda46bee);
/// `(view, button, window, cx)`: the left button opens the menu, any other only forgets the press.
const TOGGLE: Range = (0x3ad5568, 0x3ad5940, 0xce98da5504a9f7f6);
/// `(app) -> table` (x8): the composer's ways out to the app; +0x70 is `(view, window, cx)`,
/// the file chooser. A first word of 0: none.
const HOST: Range = (0x3acf264, 0x3acf298, 0xcf395fdb37e31a8b);
/// `(view, cx)`, what "Upload a File" does after the chooser.
const AFTER: Range = (0x3bee4ac, 0x3bee6d4, 0x798234fde0da6e51);
/// What the menu asks before it lists "Upload a File": `(cx)`, then `(it)`, the store, then
/// `(store, channel) -> permissions` (x8), whose byte +0x10 says whether you can attach.
const CONTEXT: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const STORE: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
const CAN: Range = (0x7c1b234, 0x7c1b238, 0xe6635b61afb972e3);
/// Not called: the menu (the check), the "Upload a File" action, the table's lookup, and the
/// trigger's listeners.
const RELIED_ON: [Range; 5] = [
    (0x3c8efa0, 0x3c8fc14, 0x4535589430a257eb),
    (0x3b5452c, 0x3b5464c, 0x9e34468c5857f074),
    (0x37bc42c, 0x37bc4d8, 0xd4c8483ae01523ef),
    (0x3b4c6cc, 0x3b4c868, 0xf04976f26d1e5f26),
    (0x3ad3efc, 0x3ad41e0, 0xe4863bacb55a8cf4),
];

/// gpui's `MouseButton` as it is stored.
const LEFT: u8 = 2;
const RIGHT: u8 = 3;
const HOST_PICK: usize = 0x70 / 8;

static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
static DOWN_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static UP_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TOGGLE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
thread_local! {
    /// Set while a release over the "+" is handled (not one outside it, which also toggles).
    static OVER: Cell<bool> = const { Cell::new(false) };
}

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

/// The button Discord's press handler is told about.
fn pressed_as(button: u8, on: bool) -> u8 { if on && button == RIGHT { LEFT } else { button } }

/// The button Discord's release handler is told about, and whether the file chooser opens.
fn released_as(button: u8, on: bool, can_pick: impl FnOnce() -> bool) -> (u8, bool) {
    match button {
        RIGHT if on => (LEFT, false),
        // Told it was another button: the press is forgotten and no menu opens.
        LEFT if on && can_pick() => (RIGHT, true),
        _ => (button, false),
    }
}

type Down = unsafe extern "C-unwind" fn(u64, u64, u64, u64);
type Toggle = unsafe extern "C-unwind" fn(u64, u64, u64, u64);
type Pick = unsafe extern "C-unwind" fn(u64, u64, u64);

#[repr(C)]
struct Table(MaybeUninit<[u64; 16]>);
#[repr(C)]
struct Permissions(MaybeUninit<[u8; 0x200]>);

unsafe fn at<F: Copy>(range: Range) -> F {
    let address = (BASE.load(Ordering::Relaxed) + range.0) as *const ();
    unsafe { std::mem::transmute_copy(&address) }
}

/// The file chooser, if "Upload a File" would be in this box's menu. `cx` is the view's
/// `Context`, which starts with the `App`.
unsafe fn chooser(view: u64, cx: u64) -> Option<Pick> { unsafe {
    // The view starts with whether it has a channel, then the channel.
    if *(view as *const u32) & 1 == 0 { return None; }
    let channel = *((view + 8) as *const u64);
    let context: unsafe extern "C-unwind" fn(u64) -> u64 = at(CONTEXT);
    let store: unsafe extern "C-unwind" fn(u64) -> u64 = at(STORE);
    let can: unsafe extern "C-unwind" fn(u64, u64) -> Permissions = at(CAN);
    let permissions = can(store(context(cx)), channel);
    if permissions.0.as_ptr().cast::<u8>().add(0x10).read() & 1 == 0 { return None; }
    let host: unsafe extern "C-unwind" fn(u64) -> Table = at(HOST);
    let table = host(*(cx as *const u64)).0;
    let words = table.as_ptr().cast::<u64>();
    if words.read() == 0 { return None; }
    let pick = words.add(HOST_PICK).read();
    (pick != 0).then(|| std::mem::transmute::<u64, Pick>(pick))
}}

unsafe extern "C-unwind" fn down(view: u64, button: u64, pressed: u64, cx: u64) {
    let original: Down = unsafe { std::mem::transmute(DOWN_ORIGINAL.load(Ordering::Relaxed)) };
    let button = pressed_as(button as u8, ON.load(Ordering::Relaxed)) as u64;
    unsafe { original(view, button, pressed, cx) }
}

unsafe extern "C-unwind" fn up(closure: u64, view: u64, vtable: u64, cx: u64) {
    let original: Down = unsafe { std::mem::transmute(UP_ORIGINAL.load(Ordering::Relaxed)) };
    let before = OVER.replace(true);
    unsafe { original(closure, view, vtable, cx) };
    OVER.set(before);
}

unsafe extern "C-unwind" fn toggle(view: u64, button: u64, window: u64, cx: u64) {
    let original: Toggle = unsafe { std::mem::transmute(TOGGLE_ORIGINAL.load(Ordering::Relaxed)) };
    if !OVER.replace(false) { return unsafe { original(view, button, window, cx) }; }
    let mut pick = None;
    let (told, open) = released_as(button as u8, ON.load(Ordering::Relaxed), || {
        pick = unsafe { chooser(view, cx) };
        pick.is_some()
    });
    unsafe {
        original(view, told as u64, window, cx);
        if let Some(pick) = pick.filter(|_| open) {
            pick(view, window, cx);
            let after: unsafe extern "C-unwind" fn(u64, u64) = at(AFTER);
            after(view, cx);
        }
    }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    let all = [DOWN, UP, TOGGLE, HOST, AFTER, CONTEXT, STORE, CAN].into_iter().chain(RELIED_ON);
    if let Some(range) = all.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    [DOWN, UP, TOGGLE].iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0).map(|_| ()))
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    // The one that only hands on first, the one that changes what a release does last.
    for (range, replacement, original) in [
        (UP, up as *const () as usize, &UP_ORIGINAL),
        (DOWN, down as *const () as usize, &DOWN_ORIGINAL),
        (TOGGLE, toggle as *const () as usize, &TOGGLE_ORIGINAL),
    ] {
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
    fn the_buttons_swap_places() {
        assert_eq!((pressed_as(LEFT, true), pressed_as(RIGHT, true), pressed_as(RIGHT, false)), (LEFT, LEFT, RIGHT));
        let up = |button, on, can| released_as(button, on, || can);
        assert_eq!(up(LEFT, true, true), (RIGHT, true), "a left click: the chooser and no menu");
        assert_eq!(up(RIGHT, true, true), (LEFT, false), "a right click: the menu");
        assert_eq!(up(LEFT, true, false), (LEFT, false), "no chooser to be had: Discord's menu");
        assert_eq!((up(LEFT, false, true), up(RIGHT, false, true)), ((LEFT, false), (RIGHT, false)), "off: Discord's own");
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
