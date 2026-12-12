//! Discord's own UI pieces, for Vinny's pages: a column, lines of text, and a
//! settings row with a button, exactly as Discord builds them.
//!
//! These are Discord's compiled functions, called the way Discord calls them.
//! Each is used only if its code is what it was when it was read; on any other
//! build Vinny's pages stay plain text.
//!
//! Everything built here lives in Discord's per-frame element arena, so it may
//! only be built while Discord is drawing.

#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::settings_page::{static_string, Element, Name};

/// Offsets from the start of Discord's executable (build 2026-12-12).
/// `div_new`: () -> Div in x8.
const DIV_NEW: u64 = 0x688e108;
/// Style setters: (&Div, value) -> the new Div in x8.
const FLEX_COL: u64 = 0x68b1bb4;
const GAP: u64 = 0x5eb5b00;
/// (&mut children, &AnyElement).
const PUSH: u64 = 0x682e544;
/// (&Div, &child Div) -> Div in x8.
const CHILD_DIV: u64 = 0x6831e84;
/// (&Div) -> AnyElement in x8.
const INTO_ANY: u64 = 0x67ce0a0;
/// (id, id_len, &label) -> Button in x8.
const BUTTON_NEW: u64 = 0x53bc7fc;
/// Discord's settings row: (&title, &description, &Button) -> Div in x8.
const ROW: u64 = 0x42d314;
/// (&SharedString) -> AnyElement in x8 (hash-checked by the settings page).
const TEXT: u64 = 0x67cded0;

/// (start, end, FNV-1a) of the code above.
pub const CHECK: [(u64, u64, u64); 8] = [
    (DIV_NEW, 0x688e258, 0x94ff1ed99dca12bf),
    (FLEX_COL, 0x68b1c50, 0xbeb6c98c8a167ca4),
    (GAP, 0x5eb5b7c, 0x72ad5a959ef22ec5),
    (PUSH, 0x682e75c, 0x5d3dc14410c62235),
    (CHILD_DIV, 0x6831f0c, 0x61d1b77ee9e0a6a5),
    (INTO_ANY, 0x67ce2b8, 0xa362a6bb83ac8653),
    (BUTTON_NEW, 0x53bc908, 0xcf58e1b3ec660761),
    (ROW, 0x42d4b8, 0xfbf39a6405b07b16),
];

/// Where a Div keeps its children (in words).
const CHILDREN: usize = 0x40 / 8;
/// Where a Button keeps its click handler, an `Option<Rc<dyn Fn>>` (in words).
const ON_CLICK: usize = 0x2c0 / 8;

#[repr(C)]
pub struct Div([u64; 17]);
#[repr(C)]
pub struct Button([u64; 102]);

/// Where `+0` of Discord's executable is loaded.
static BASE: AtomicU64 = AtomicU64::new(0);
/// Whether everything in [`CHECK`] matched.
static BUILDERS: AtomicBool = AtomicBool::new(false);

/// Call once the text builder's code has been checked, before using [`text`].
pub fn set_base(base: u64) {
    BASE.store(base, Ordering::Relaxed);
}

/// Call only once the code has matched [`CHECK`].
pub fn enable_builders() {
    BUILDERS.store(true, Ordering::Relaxed);
}

/// Whether more than [`text`] may be used.
pub fn enabled() -> bool {
    BUILDERS.load(Ordering::Relaxed)
}

/// Discord's function at `offset`, as `F`.
unsafe fn f<F: Copy>(offset: u64) -> F {
    let at = (BASE.load(Ordering::Relaxed) + offset) as usize;
    std::mem::transmute_copy(&at)
}

pub unsafe fn text(text: &'static str) -> Element {
    let make: unsafe extern "C-unwind" fn(*const Name) -> Element = f(TEXT);
    make(&static_string(text))
}

/// A column with `gap` pixels between its children.
pub unsafe fn column(gap: f32) -> Div {
    let new: unsafe extern "C-unwind" fn() -> Div = f(DIV_NEW);
    let flex_col: unsafe extern "C-unwind" fn(*const Div) -> Div = f(FLEX_COL);
    let set_gap: unsafe extern "C-unwind" fn(*const Div, f32) -> Div = f(GAP);
    let div = new();
    let div = flex_col(&div);
    set_gap(&div, gap)
}

pub unsafe fn add_text(div: &mut Div, line: &'static str) {
    let push: unsafe extern "C-unwind" fn(*mut u64, *const Element) = f(PUSH);
    let element = text(line);
    // Moved into the Div's list.
    push(div.0.as_mut_ptr().add(CHILDREN), &element);
}

/// Adds Discord's settings row: title and description, the button on the right.
pub unsafe fn add_row(div: Div, title: &'static str, description: &'static str, button: Button) -> Div {
    let row: unsafe extern "C-unwind" fn(*const Name, *const Name, *const Button) -> Div = f(ROW);
    let child: unsafe extern "C-unwind" fn(*const Div, *const Div) -> Div = f(CHILD_DIV);
    let row = row(&static_string(title), &static_string(description), &button);
    child(&div, &row)
}

pub unsafe fn finish(div: Div) -> Element {
    let into_any: unsafe extern "C-unwind" fn(*const Div) -> Element = f(INTO_ANY);
    into_any(&div)
}

/// A primary button. A click calls [`crate::settings_page::button_clicked`] with `action`.
pub unsafe fn button(id: &'static str, label: &'static str, action: u64) -> Button {
    let new: unsafe extern "C-unwind" fn(*const u8, usize, *const Name) -> Button = f(BUTTON_NEW);
    let mut button = new(id.as_ptr(), id.len(), &static_string(label));
    on_click(&mut button, action);
    button
}

/// An `Rc<dyn Fn>`'s allocation: the two counts, then the closure.
#[repr(C)]
struct Handler { strong: u64, weak: u64, action: u64 }

#[repr(C)]
struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}

unsafe extern "C" fn nothing_to_drop(_: *mut u8) {}
/// Arguments after `this` are gpui's (event, window, app).
unsafe extern "C-unwind" fn call(this: *const u64, a1: u64, a2: u64, a3: u64) {
    crate::settings_page::button_clicked(*this, [a1, a2, a3]);
}

/// drop, size, align, call_once, call_mut, call.
static VTABLE: VTable = VTable([
    nothing_to_drop as *const (), 8 as *const (), 8 as *const (),
    call as *const (), call as *const (), call as *const (),
]);

unsafe fn on_click(button: &mut Button, action: u64) {
    unsafe extern "C" { fn malloc(n: usize) -> *mut std::ffi::c_void; }
    // Discord allocates with the system's malloc and frees this the same way.
    let handler = malloc(std::mem::size_of::<Handler>()) as *mut Handler;
    if handler.is_null() { return; }
    handler.write(Handler { strong: 1, weak: 1, action });
    button.0[ON_CLICK] = handler as u64;
    button.0[ON_CLICK + 1] = &VTABLE as *const VTable as u64;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn struct_sizes_match_discords() {
        assert_eq!(std::mem::size_of::<Div>(), 136);
        assert_eq!(std::mem::size_of::<Button>(), 816);
    }

    #[test]
    fn a_click_handler_is_a_working_rc() {
        let mut button = Button([0; 102]);
        unsafe { on_click(&mut button, crate::settings_page::TEST_BUTTON) };
        // Use it the way Discord does.
        let handler: Rc<dyn Fn(u64, u64, u64)> = unsafe { std::mem::transmute([button.0[ON_CLICK], button.0[ON_CLICK + 1]]) };
        let before = crate::settings_page::test_is_on();
        let second = handler.clone();
        second(0, 0, 0);
        assert_eq!(crate::settings_page::test_is_on(), !before, "the click reached the page");
        assert_eq!(Rc::strong_count(&handler), 2);
        drop(second);
        drop(handler);
    }
}
