//! Discord's own UI pieces, for Vinny's pages: boxes, text, buttons and
//! on/off switches, built the way Discord builds them.
//!
//! These are Discord's compiled functions, called the way Discord calls them.
//! Each is used only if its code is what it was when it was read; on any other
//! build Vinny's pages stay plain text.
//!
//! Styling is written straight into a box's style (gpui's `StyleRefinement`),
//! the same fields Discord's own style methods set.
//!
//! Everything built here lives in Discord's per-frame element arena, so it may
//! only be built while Discord is drawing.

#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::settings_page::{static_string, Element, Name};

/// Offsets from the start of Discord's executable (build 2026-12-12).
/// `div_new`: () -> Div in x8.
const DIV_NEW: u64 = 0x688e108;
/// (&Div) -> &mut its style.
const STYLE_MUT: u64 = 0x68a1ec0;
/// (&mut children, &AnyElement).
const PUSH: u64 = 0x682e544;
/// (&Div, &child Div) -> Div in x8.
const CHILD_DIV: u64 = 0x6831e84;
/// (&Div, &Button) -> Div in x8.
const CHILD_BUTTON: u64 = 0x4687af0;
/// (&Div) -> AnyElement in x8.
const INTO_ANY: u64 = 0x67ce0a0;
/// (id, id_len, &label) -> Button in x8.
const BUTTON_NEW: u64 = 0x53bc7fc;
/// Discord's settings row: (&title, &description, &Button) -> Div in x8.
const ROW: u64 = 0x42d314;
/// (id, id_len, checked) -> Switch in x8.
const SWITCH_NEW: u64 = 0x44b8d44;
/// (&Switch) -> Div in x8.
const SWITCH_INTO_DIV: u64 = 0x2f9d64;
/// (&Div) -> &mut its Interactivity (listeners and the like).
const INTERACTIVITY_MUT: u64 = 0x68a2d48;
/// (&mut Vec<Box<dyn Fn>>, data, vtable): adds a listener to such a list.
const LISTEN: u64 = 0x410096c;
/// (&Hitbox, &Window) -> whether the mouse is on it.
const HOVERED: u64 = 0x6757374;
/// (app, window) -> a new single-line `Entity<TextInput>` in x8.
const INPUT_NEW: u64 = 0x435600;
/// (&Entity<TextInput>) -> Discord's text field element in x8.
const FIELD_NEW: u64 = 0x5636ee0;
/// (&field) -> AnyElement in x8.
const FIELD_INTO_ANY: u64 = 0x57e97ec;
/// (&something with the input's id at 0xb0, app) -> its text, a SharedString in x8.
const FIELD_TEXT: u64 = 0x5efb078;
/// (&SharedString) -> AnyElement in x8 (hash-checked by the settings page).
const TEXT: u64 = 0x67cded0;

/// (start, end, FNV-1a) of the code above.
pub const CHECK: [(u64, u64, u64); 17] = [
    (DIV_NEW, 0x688e258, 0x94ff1ed99dca12bf),
    (STYLE_MUT, 0x68a1f00, 0xc9527cd0fd9307a3),
    (INPUT_NEW, 0x435718, 0x1e3224060303e556),
    (FIELD_NEW, 0x5636fb0, 0x9687bf178b3d355a),
    (FIELD_INTO_ANY, 0x57e9864, 0x42aae053c46319f4),
    (FIELD_TEXT, 0x5efb1e4, 0x4093cd97fe0614ac),
    (INTERACTIVITY_MUT, 0x68a2d94, 0x42c176fce4791fce),
    (LISTEN, 0x41009bc, 0x75f72ab5ec995aac),
    (HOVERED, 0x6757434, 0x62ec4f5edf5461cd),
    (PUSH, 0x682e75c, 0x5d3dc14410c62235),
    (CHILD_DIV, 0x6831f0c, 0x61d1b77ee9e0a6a5),
    (CHILD_BUTTON, 0x4687b24, 0x886fa36613017000),
    (INTO_ANY, 0x67ce2b8, 0xa362a6bb83ac8653),
    (BUTTON_NEW, 0x53bc908, 0xcf58e1b3ec660761),
    (ROW, 0x42d4b8, 0xfbf39a6405b07b16),
    (SWITCH_NEW, 0x44b8d98, 0xb25e1acee8d3e4e2),
    (SWITCH_INTO_DIV, 0x2f9ddc, 0x2f7333f75f1f3618),
];

/// Where a Div keeps its children (in words).
const CHILDREN: usize = 0x40 / 8;
/// Where a Button keeps its click handler, an `Option<Rc<dyn Fn>>` (in words).
const ON_CLICK: usize = 0x2c0 / 8;
/// Where a Button keeps which style it is (a byte): 0 blue, 1 grey, 2 red.
const VARIANT: usize = 0x32c;
const DANGER: u8 = 2;
/// Where an Interactivity keeps its mouse-down listeners, and how it blocks the
/// mouse from what is behind it (a byte: 1 blocks).
const MOUSE_DOWN: usize = 0x198;
const HITBOX_BEHAVIOR: usize = 0x4df;
/// Where a Switch keeps its change handler, also an `Option<Rc<dyn Fn>>`.
const ON_CHANGE: usize = 0x240 / 8;

#[repr(C)]
pub struct Div([u64; 17]);
#[repr(C)]
pub struct Button([u64; 102]);
#[repr(C)]
pub struct Switch([u64; 75]);
#[repr(C)]
struct Field([u64; 98]);
/// gpui's `Entity<T>`: the id, a weak handle to the entity map, the type.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Entity([u64; 4]);
/// Where a text field keeps its placeholder, an `Option<SharedString>` (in words).
const PLACEHOLDER: usize = 0x1d8 / 8;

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

/// A color as gpui keeps it: hue, saturation, lightness, alpha, each 0 to 1.
#[derive(Clone, Copy)]
pub struct Color(pub f32, pub f32, pub f32, pub f32);

/// A box's style. Offsets and encodings are those of this build's
/// `StyleRefinement`: lengths are a zero tag and the pixels, other set values a
/// one tag and the value, and enums one byte.
pub struct Style(*mut u8);

impl Style {
    unsafe fn byte(&self, at: usize, value: u8) {
        self.0.add(at).write(value);
    }
    unsafe fn word(&self, at: usize, value: u64) {
        (self.0.add(at) as *mut u64).write_unaligned(value);
    }
    unsafe fn half(&self, at: usize, value: u32) {
        (self.0.add(at) as *mut u32).write_unaligned(value);
    }
    unsafe fn color_at(&self, at: usize, c: Color) {
        for (i, v) in [c.0, c.1, c.2, c.3].into_iter().enumerate() {
            self.half(at + i * 4, v.to_bits());
        }
    }
    unsafe fn pixels(&self, at: &[usize], px: f32) {
        for &at in at { self.word(at, pixels(px)); }
    }

    pub unsafe fn flex_row(&self) -> &Self { self.byte(0x277, 1); self }
    pub unsafe fn flex_column(&self) -> &Self { self.byte(0x277, 1); self.byte(0x278, 1); self }
    /// Over the whole of the parent.
    pub unsafe fn cover(&self) -> &Self {
        self.byte(0x275, 1);
        self.pixels(&[0x1c8, 0x1d0, 0x1d8, 0x1e0], 0.0);
        self
    }
    /// Children in the middle along the row.
    pub unsafe fn justify_center(&self) -> &Self { self.byte(0x27c, 4); self }
    pub unsafe fn width(&self, px: f32) -> &Self { self.word(0x1e8, pixels(px)); self }
    pub unsafe fn text_color(&self, color: Color) -> &Self { self.half(0x88, 1); self.color_at(0x8c, color); self }
    /// Children centred across the row.
    pub unsafe fn center(&self) -> &Self { self.byte(0x279, 4); self }
    /// The first child at the start, the last at the end.
    pub unsafe fn space_between(&self) -> &Self { self.byte(0x27c, 6); self }
    pub unsafe fn gap(&self, px: f32) -> &Self { self.pixels(&[0x1b8, 0x1c0], px); self }
    pub unsafe fn padding(&self, px: f32) -> &Self { self.pixels(&[0x198, 0x1a0, 0x1a8, 0x1b0], px); self }
    /// Padding above and below, then left and right.
    pub unsafe fn padding_sides(&self, down: f32, across: f32) -> &Self {
        self.pixels(&[0x198, 0x1a8], down);
        self.pixels(&[0x1a0, 0x1b0], across);
        self
    }
    pub unsafe fn padding_top(&self, px: f32) -> &Self { self.pixels(&[0x198], px); self }
    pub unsafe fn radius(&self, px: f32) -> &Self { self.pixels(&[0x130, 0x138, 0x140, 0x148], px); self }
    pub unsafe fn border(&self, px: f32, color: Color) -> &Self {
        self.pixels(&[0x110, 0x118, 0x120, 0x128], px);
        self.half(0x250, 1);
        self.color_at(0x254, color);
        self
    }
    /// A solid fill.
    pub unsafe fn background(&self, color: Color) -> &Self {
        std::ptr::write_bytes(self.0.add(0x150), 0, 0x48);
        self.color_at(0x158, color);
        self
    }
    /// A share of the parent's width, letting it shrink below its content.
    pub unsafe fn width_fraction(&self, share: f32) -> &Self {
        self.word(0x1e8, (share.to_bits() as u64) << 32 | 2);
        self.word(0x1f8, pixels(0.0));
        self
    }
    pub unsafe fn opacity(&self, value: f32) -> &Self { self.half(0x100, 1); self.half(0x104, value.to_bits()); self }
    pub unsafe fn bold(&self) -> &Self { self.half(0x30, 1); self.half(0x34, 600f32.to_bits()); self }
    pub unsafe fn text_size(&self, px: f32) -> &Self { self.word(0x38, pixels(px)); self }
}

/// A gpui length in pixels.
fn pixels(px: f32) -> u64 {
    (px.to_bits() as u64) << 32
}

pub unsafe fn div() -> Div {
    let new: unsafe extern "C-unwind" fn() -> Div = f(DIV_NEW);
    new()
}

pub unsafe fn style(div: &mut Div) -> Style {
    let style_mut: unsafe extern "C-unwind" fn(*mut Div) -> *mut u8 = f(STYLE_MUT);
    Style(style_mut(div))
}

unsafe fn interactivity(div: &mut Div) -> *mut u8 {
    let get: unsafe extern "C-unwind" fn(*mut Div) -> *mut u8 = f(INTERACTIVITY_MUT);
    get(div)
}

/// Stops the mouse reaching anything behind this box.
pub unsafe fn block_mouse(div: &mut Div) {
    interactivity(div).add(HITBOX_BEHAVIOR).write(1);
}

/// Pressing the mouse anywhere on the box calls
/// [`crate::settings_page::clicked`] with `action`.
pub unsafe fn on_press(div: &mut Div, action: u64) {
    let listen: unsafe extern "C-unwind" fn(*mut u8, *mut u64, *const VTable) = f(LISTEN);
    let data = malloc(8) as *mut u64;
    // With no memory the box just doesn't react.
    if data.is_null() { return; }
    data.write(action);
    listen(interactivity(div).add(MOUSE_DOWN), data, &PRESS);
}

/// A text input's state: what has been typed, the cursor and so on. Make it in a
/// click handler and keep it; it is never dropped.
pub unsafe fn new_input(app: u64, window: u64) -> Entity {
    let new: unsafe extern "C-unwind" fn(u64, u64) -> Entity = f(INPUT_NEW);
    new(app, window)
}

/// Adds Discord's text field showing `input`.
pub unsafe fn add_field(parent: &mut Div, input: &Entity, placeholder: &'static str) {
    let new: unsafe extern "C-unwind" fn(*const Entity) -> Field = f(FIELD_NEW);
    let into_any: unsafe extern "C-unwind" fn(*const Field) -> Element = f(FIELD_INTO_ANY);
    let mut field = new(input);
    let text = static_string(placeholder);
    std::ptr::write(field.0.as_mut_ptr().add(PLACEHOLDER) as *mut Name, text);
    add_element(parent, into_any(&field));
}

/// What has been typed into `input`.
pub unsafe fn field_text(input: &Entity, app: u64) -> String {
    let get: unsafe extern "C-unwind" fn(*const u64, u64) -> [u64; 3] = f(FIELD_TEXT);
    let mut holder = [0u64; 0xb8 / 8];
    holder[0xb0 / 8] = input.0[0];
    take_string(get(holder.as_ptr(), app))
}

/// Reads a `SharedString` Vinny was given and lets go of it. Its first byte says
/// what it is: a length up to 23 with the text following, 24 for static text
/// (address, length), or 25 for shared text (`Arc<str>`, length).
unsafe fn take_string(words: [u64; 3]) -> String {
    let bytes = words.as_ptr() as *const u8;
    let (tag, at, len) = (*bytes, words[1] as *const u8, words[2] as usize);
    let slice = |p: *const u8, n: usize| String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned();
    match tag {
        0..=23 => slice(bytes.add(1), tag as usize),
        24 => slice(at, len),
        25 => {
            // ArcInner: strong, weak, then the text.
            let text = slice(at.add(16), len);
            let count = |i: usize| &*(at.add(i * 8) as *const std::sync::atomic::AtomicUsize);
            if count(0).fetch_sub(1, Ordering::Release) == 1 && count(1).fetch_sub(1, Ordering::Release) == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                free(at as *mut std::ffi::c_void);
            }
            text
        }
        _ => String::new(),
    }
}

pub unsafe fn add_element(div: &mut Div, element: Element) {
    let push: unsafe extern "C-unwind" fn(*mut u64, *const Element) = f(PUSH);
    // Moved into the Div's list.
    push(div.0.as_mut_ptr().add(CHILDREN), &element);
}

/// A column with `gap` pixels between its children.
pub unsafe fn column(gap: f32) -> Div {
    let mut column = div();
    style(&mut column).flex_column().gap(gap);
    column
}

pub unsafe fn add_text(div: &mut Div, line: &'static str) {
    add_element(div, text(line));
}

pub unsafe fn add_div(parent: &mut Div, child: Div) {
    let add: unsafe extern "C-unwind" fn(*const Div, *const Div) -> Div = f(CHILD_DIV);
    let both = add(parent, &child);
    // `add` moved `parent`; `both` is where it lives now.
    std::ptr::write(parent, both);
}

pub unsafe fn add_button(parent: &mut Div, button: Button) {
    let add: unsafe extern "C-unwind" fn(*const Div, *const Button) -> Div = f(CHILD_BUTTON);
    let both = add(parent, &button);
    std::ptr::write(parent, both);
}

/// Adds Discord's settings row: title and description, the button on the right.
pub unsafe fn add_row(parent: &mut Div, title: &'static str, description: &'static str, button: Button) {
    let row: unsafe extern "C-unwind" fn(*const Name, *const Name, *const Button) -> Div = f(ROW);
    let row = row(&static_string(title), &static_string(description), &button);
    add_div(parent, row);
}

/// Discord's on/off switch, without a label. Flipping it calls
/// [`crate::settings_page::clicked`] with `action`; what it shows is `on`.
pub unsafe fn switch(id: &'static str, on: bool, action: u64) -> Div {
    let new: unsafe extern "C-unwind" fn(*const u8, usize, bool) -> Switch = f(SWITCH_NEW);
    let into_div: unsafe extern "C-unwind" fn(*const Switch) -> Div = f(SWITCH_INTO_DIV);
    let mut switch = new(id.as_ptr(), id.len(), on);
    set_handler(&mut switch.0, ON_CHANGE, action);
    let mut boxed = into_div(&switch);
    // Discord pads it for a settings row, which would make a tile's top tall.
    style(&mut boxed).padding(0.0);
    boxed
}

pub unsafe fn finish(div: Div) -> Element {
    let into_any: unsafe extern "C-unwind" fn(*const Div) -> Element = f(INTO_ANY);
    into_any(&div)
}

/// A primary button. A click calls [`crate::settings_page::clicked`] with `action`.
pub unsafe fn button(id: &'static str, label: &'static str, action: u64) -> Button {
    let new: unsafe extern "C-unwind" fn(*const u8, usize, *const Name) -> Button = f(BUTTON_NEW);
    let mut button = new(id.as_ptr(), id.len(), &static_string(label));
    set_handler(&mut button.0, ON_CLICK, action);
    button
}

/// Makes a button Discord's red one.
pub unsafe fn danger(mut button: Button) -> Button {
    (button.0.as_mut_ptr() as *mut u8).add(VARIANT).write(DANGER);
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
    crate::settings_page::clicked(*this, [a1, a2, a3]);
}

unsafe extern "C" {
    fn malloc(n: usize) -> *mut std::ffi::c_void;
    fn free(p: *mut std::ffi::c_void);
}

/// drop, size, align, call_once, call_mut, call.
static VTABLE: VTable = VTable([
    nothing_to_drop as *const (), 8 as *const (), 8 as *const (),
    call as *const (), call as *const (), call as *const (),
]);

/// Puts a handler for `action` in the widget's `Option<Rc<dyn Fn>>` at `at`.
unsafe fn set_handler(widget: &mut [u64], at: usize, action: u64) {
    // Discord allocates with the system's malloc and frees this the same way.
    let handler = malloc(std::mem::size_of::<Handler>()) as *mut Handler;
    if handler.is_null() { return; }
    handler.write(Handler { strong: 1, weak: 1, action });
    widget[at] = handler as u64;
    widget[at + 1] = &VTABLE as *const VTable as u64;
}

/// The listener `on_press` adds: a `Box<dyn Fn(&MouseDownEvent, DispatchPhase,
/// &Hitbox, &mut Window, &mut App)>` holding the action.
static PRESS: VTable = VTable([
    nothing_to_drop as *const (), 8 as *const (), 8 as *const (),
    press as *const (), press as *const (), press as *const (),
]);

unsafe extern "C-unwind" fn press(data: *const u64, event: u64, phase: u64, hitbox: u64, window: u64, app: u64) {
    let hovered: unsafe extern "C-unwind" fn(u64, u64) -> bool = f(HOVERED);
    // Once per press: on the way back up (phase 0, "bubble"), and only if the
    // mouse is on this box.
    if phase as u8 == 0 && hovered(hitbox, window) {
        crate::settings_page::clicked(*data, [event, window, app]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn struct_sizes_match_discords() {
        assert_eq!(std::mem::size_of::<Div>(), 136);
        assert_eq!(std::mem::size_of::<Button>(), 816);
        assert_eq!(std::mem::size_of::<Switch>(), 600);
        assert_eq!(std::mem::size_of::<Field>(), 784);
    }

    #[test]
    fn styles_write_where_and_what_discord_does() {
        let mut bytes = vec![0u8; 640];
        let style = Style(bytes.as_mut_ptr());
        unsafe { style.flex_column().gap(8.0).width_fraction(0.5).opacity(0.5) };
        assert_eq!((bytes[0x277], bytes[0x278]), (1, 1));
        assert_eq!(bytes[0x1b8..0x1c0], 0x4100_0000_0000_0000u64.to_le_bytes(), "8px, as Discord's gap setter writes it");
        assert_eq!(bytes[0x1e8..0x1f0], 0x3f00_0000_0000_0002u64.to_le_bytes(), "half of the parent");
        assert_eq!(bytes[0x100..0x108], 0x3f00_0000_0000_0001u64.to_le_bytes());
    }

    #[test]
    fn every_kind_of_shared_string_reads() {
        let mut inline = [0u8; 24];
        inline[..4].copy_from_slice(b"\x03abc");
        assert_eq!(unsafe { take_string(std::mem::transmute::<[u8; 24], [u64; 3]>(inline)) }, "abc");
        let text = "kept";
        assert_eq!(unsafe { take_string([24, text.as_ptr() as u64, 4]) }, "kept");
        let shared: std::sync::Arc<str> = "shared".into();
        let [at, len]: [u64; 2] = unsafe { std::mem::transmute(shared.clone()) };
        assert_eq!(unsafe { take_string([25, at, len]) }, "shared");
        assert_eq!(std::sync::Arc::strong_count(&shared), 1, "let go of it");
    }

    #[test]
    fn a_click_handler_is_a_working_rc() {
        let mut button = Button([0; 102]);
        unsafe { set_handler(&mut button.0, ON_CLICK, crate::settings_page::TEST_BUTTON) };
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
