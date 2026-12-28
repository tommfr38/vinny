//! BetterUploadButton (port of Vencord's): a click on the message box's "+" opens the file
//! chooser, a right click opens its menu.
//!
//! Stable 2.0.102170; `vault/Research/BetterUploadButton.md`. The "+" is one of Discord's buttons
//! with a click (`CLICK`), which ends in `ACT(view, kind, window, cx)`: kind 2 is the file
//! chooser, any other the menu. Vinny asks for 2 where the menu would offer "Upload a File".
//! Such a button has no right click, so it goes into a box of Vinny's, whose right press runs
//! the button's own click with Discord's kind.

use std::cell::Cell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::press::{self, VTable};
use crate::ui::{self, Div};

type Range = (u64, u64, u64);

/// `(closure, view, window, cx)`: the "+" was clicked.
const CLICK: Range = (0x3b73b90, 0x3b73bb8, 0xf092a10de470bebc);
/// `(view, kind, window, cx)`: the file chooser or the menu, if you can write here.
const ACT: Range = (0x3c90178, 0x3c90278, 0x39a96d602bf7c878);
/// `(button, &view's handle) -> button` (x8): gives the "+" its click.
const BUILD: Range = (0x37a23ec, 0x37a2514, 0xc115acaf899c6004);
/// `(&mut div, &mut button) -> div` (x8): puts a button into a box.
const CHILD: Range = (0x91d2c94, 0x91d2d28, 0x2a8ed4e498b9af9d);
/// `(&(rc, table))`: the last `Rc<dyn Fn>` to a click is gone.
const DROP_CLICK: Range = (0x9839344, 0x98393a0, 0x2ee6533d66c82671);
/// What the menu asks before it lists "Upload a File": `(cx)`, then `(it)`, the store, then
/// `(store, channel) -> permissions` (x8), whose byte +0x10 says whether you can attach.
const CONTEXT: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const STORE: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
const CAN: Range = (0x7c1b234, 0x7c1b238, 0xe6635b61afb972e3);
/// Not called: the menu (the check), and the click's way from its listener to `CLICK`, which
/// doesn't look at the event.
const RELIED_ON: [Range; 6] = [
    (0x3c8efa0, 0x3c8fc14, 0x4535589430a257eb),
    (0x38ba6b4, 0x38ba6d0, 0x7e4af395bc54160e),
    (0x3ac0a08, 0x3ac0aac, 0xd085141c9ecb237e),
    (0x3ac3754, 0x3ac37a8, 0x18f4b626d17920b9),
    (0x3ac43b0, 0x3ac4404, 0xb7743569c62d69f8),
    (0x3ac561c, 0x3ac56ac, 0x320a0a00965b9fc9),
];

/// The file chooser, as `ACT` counts.
const CHOOSER: u64 = 2;
/// A button is this large, and keeps its click, an `Rc<dyn Fn>`, here (in words).
const BUTTON: usize = 0x6f8 / 8;
const ON_CLICK: usize = 0x6b0 / 8;

static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
static CLICK_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BUILD_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static CHILD_ORIGINAL: AtomicU64 = AtomicU64::new(0);
thread_local! {
    /// The click of the "+" just built, until it is put into its box.
    static BUILT: Cell<u64> = const { Cell::new(0) };
    /// Set while a right press runs the click.
    static MENU: Cell<bool> = const { Cell::new(false) };
}

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

/// Whether a click opens the file chooser and not what Discord would.
fn chooses(on: bool, menu: bool, can_upload: impl FnOnce() -> bool) -> bool { on && !menu && can_upload() }

#[repr(C)]
struct Permissions(MaybeUninit<[u8; 0x200]>);
#[repr(C)]
struct Button(MaybeUninit<[u64; BUTTON]>);

unsafe fn at<F: Copy>(range: Range) -> F {
    let address = (BASE.load(Ordering::Relaxed) + range.0) as *const ();
    unsafe { std::mem::transmute_copy(&address) }
}

/// Whether "Upload a File" would be in this box's menu. `cx` is the view's `Context`.
unsafe fn can_upload(view: u64, cx: u64) -> bool { unsafe {
    // The view starts with whether it has a channel, then the channel.
    if *(view as *const u32) & 1 == 0 { return false; }
    let channel = *((view + 8) as *const u64);
    let context: unsafe extern "C-unwind" fn(u64) -> u64 = at(CONTEXT);
    let store: unsafe extern "C-unwind" fn(u64) -> u64 = at(STORE);
    let can: unsafe extern "C-unwind" fn(u64, u64) -> Permissions = at(CAN);
    can(store(context(cx)), channel).0.as_ptr().cast::<u8>().add(0x10).read() & 1 != 0
}}

type Four = unsafe extern "C-unwind" fn(u64, u64, u64, u64);

unsafe extern "C-unwind" fn click(closure: u64, view: u64, window: u64, cx: u64) {
    if chooses(ON.load(Ordering::Relaxed), MENU.get(), || unsafe { can_upload(view, cx) }) {
        return unsafe { at::<Four>(ACT)(view, CHOOSER, window, cx) };
    }
    unsafe { std::mem::transmute::<u64, Four>(CLICK_ORIGINAL.load(Ordering::Relaxed))(closure, view, window, cx) }
}

unsafe extern "C-unwind" fn build(button: u64, handle: u64) -> Button {
    let original: unsafe extern "C-unwind" fn(u64, u64) -> Button = unsafe { std::mem::transmute(BUILD_ORIGINAL.load(Ordering::Relaxed)) };
    let button = unsafe { original(button, handle) };
    BUILT.set(if ON.load(Ordering::Relaxed) { unsafe { button.0.as_ptr().cast::<u64>().add(ON_CLICK).read() } } else { 0 });
    button
}

unsafe extern "C-unwind" fn child(div: *mut Div, button: *mut u64) -> Div {
    let original: unsafe extern "C-unwind" fn(*mut Div, *mut u64) -> Div = unsafe { std::mem::transmute(CHILD_ORIGINAL.load(Ordering::Relaxed)) };
    let built = BUILT.replace(0);
    unsafe {
        if built == 0 || button.add(ON_CLICK).read() != built || !ui::enabled() { return original(div, button); }
        let click = [built, button.add(ON_CLICK + 1).read()];
        let mut around = ui::div();
        ui::style(&mut around).keep_size();
        let mut around = original(&mut around, button);
        let data = malloc(size_of_val(&click)) as *mut [u64; 2];
        if !data.is_null() {
            // The listener's own count of the click, given back in `forget`.
            *(built as *mut u64) += 1;
            data.write(click);
            press::listen(&mut around, data.cast(), &PRESSED);
        }
        ui::add_div(&mut *div, around);
        // As the original does: the box moves on to the caller.
        div.read()
    }
}
unsafe extern "C" { fn malloc(n: usize) -> *mut std::ffi::c_void; }

static PRESSED: VTable = VTable::with(pressed, forget, 16);

/// The listener's data is dropped with the box.
unsafe extern "C" fn forget(data: *mut u8) {
    unsafe {
        let count = *(data as *const *mut u64);
        *count -= 1;
        if *count == 0 { at::<unsafe extern "C-unwind" fn(*mut u8)>(DROP_CLICK)(data) }
    }
}

unsafe extern "C-unwind" fn pressed(data: *const u64, event: u64, phase: u64, hitbox: u64, window: u64, app: u64) {
    if !ON.load(Ordering::Relaxed) || unsafe { press::right(event, phase, hitbox, window) }.is_none() { return; }
    unsafe {
        let run: Four = std::mem::transmute(*((*data.add(1) + 0x28) as *const u64));
        MENU.set(true);
        // The value is after the two counts; the event isn't looked at.
        run(*data + 0x10, event, window, app);
        MENU.set(false);
    }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    let all = [CLICK, ACT, BUILD, CHILD, DROP_CLICK, CONTEXT, STORE, CAN].into_iter().chain(RELIED_ON);
    if let Some(range) = all.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    [CLICK, BUILD, CHILD].iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0).map(|_| ()))
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    press::prepare(m, slide)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    // The one that starts the others last.
    for (range, replacement, original) in [
        (CLICK, click as *const () as usize, &CLICK_ORIGINAL),
        (CHILD, child as *const () as usize, &CHILD_ORIGINAL),
        (BUILD, build as *const () as usize, &BUILD_ORIGINAL),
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
    fn a_click_opens_the_chooser_a_right_click_the_menu() {
        assert!(chooses(true, false, || true));
        assert!(!chooses(true, true, || true), "a right click: the menu");
        assert!(!chooses(true, false, || false), "no uploads here: Discord's menu");
        assert!(!chooses(false, false, || panic!("off: nothing is asked")));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
