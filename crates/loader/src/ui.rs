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
use std::sync::Mutex;

use crate::settings_page::{static_string, Element, Name};

/// The running build's functions (see `builds::UiBuild` for what each is).
fn a() -> &'static crate::builds::UiBuild { &crate::builds::get().ui }

/// (start, end, FNV-1a) of the code behind the builders.
pub fn check() -> &'static [(u64, u64, u64)] { &a().check }

/// Where a Div keeps its children (in words).
const CHILDREN: usize = 0x40 / 8;
/// Which style a Button is, at the build's `button_variant`: 0 blue, 1 grey, 2 red.
const DANGER: u8 = 2;
const SECONDARY: u8 = 1;
/// Where an Interactivity keeps its mouse-down listeners, and how it blocks the
/// mouse from what is behind it (a byte: 1 blocks).
const MOUSE_DOWN: usize = 0x198;

#[repr(C)]
pub struct Div([u64; 17]);
// Buttons, switches and pictures have a different size per build. Discord writes and
// reads only as much as its own has, so these hold the largest.
/// 0x330 bytes, 0x360 from 2.0.101989 on.
#[repr(C)]
pub struct Button([u64; 0x360 / 8]);
/// 0x258 bytes, 0x260 from 2.0.101989 on.
#[repr(C)]
pub struct Switch([u64; 0x260 / 8]);
#[repr(C)]
struct Field([u64; 98]);
/// gpui's `Entity<T>`: the id, a weak handle to the entity map, the type.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Entity([u64; 4]);
#[cfg(test)]
impl Entity {
    /// A made-up handle, for tests that only compare them.
    pub fn sample(id: u64) -> Entity { Entity([id, 0, 0, 0]) }
}
/// Where a text field keeps its placeholder, an `Option<SharedString>` (in words).
const PLACEHOLDER: usize = 0x1d8 / 8;

/// An `Img` or an `Svg`. Both start with an `Interactivity`, whose style is in
/// a box of its own.
#[repr(C)]
struct Picture([u64; 0x5a8 / 8]); // the largest of the builds' (2.0.102170's Svg)
/// Where an Img keeps what it shows (in words): gpui's `Resource`, as its kind
/// (0 address, 1 file, 2 built in) and then, for a file, an `Arc<Path>`.
fn source() -> usize { a().source / 8 }
const FROM_ADDRESS: u64 = 0;
const FROM_FILE: u64 = 1;
const BUILT_IN: u64 = 2;

/// The allocation behind an `Arc<Path>` (two counts, then the path's bytes) that
/// is never freed: the count starts at one for Vinny.
pub struct SharedPath { at: *mut u64, len: usize }
unsafe impl Send for SharedPath {}
unsafe impl Sync for SharedPath {}

impl SharedPath {
    pub fn new(path: &[u8]) -> Option<SharedPath> {
        let at = unsafe { malloc(16 + path.len()) } as *mut u64;
        if at.is_null() { return None; }
        unsafe {
            at.write(1);
            at.add(1).write(1);
            std::ptr::copy_nonoverlapping(path.as_ptr(), at.add(2) as *mut u8, path.len());
        }
        Some(SharedPath { at, len: path.len() })
    }

    /// One more owner, for something that will drop it.
    unsafe fn share(&self) -> [u64; 3] {
        (*(self.at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed);
        [FROM_FILE, self.at as u64, self.len as u64]
    }
}

/// Where `+0` of Discord's executable is loaded.
static BASE: AtomicU64 = AtomicU64::new(0);
/// Whether everything in [`CHECK`] matched.
static BUILDERS: AtomicBool = AtomicBool::new(false);

/// Call once the text builder's code has been checked, before using [`text`].
pub fn set_base(base: u64) {
    BASE.store(base, Ordering::Relaxed);
}

/// Points the builders at the running Discord and switches them on if its code is the one
/// the chosen build table was read from (after `builds::choose`). True if they are on. For
/// everything that draws: the settings pages and the plugins' questions alike.
pub fn prepare(m: &vinny_hook::macho::MachO, slide: u64) -> bool {
    set_base(m.text_base + slide);
    if !enabled() && crate::builds::chosen().is_some() && check().iter().all(|&r| crate::settings_menu::section_hash(m, r) == Some(r.2)) {
        enable_builders();
    }
    enabled()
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
    let make: unsafe extern "C-unwind" fn(*const Name) -> Element = f(a().text);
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
    /// The style at `at`: a `StyleRefinement` Discord itself handed out.
    ///
    /// # Safety
    /// `at` must point at a live `StyleRefinement` of this build.
    pub unsafe fn at(at: *mut u8) -> Style { Style(at) }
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

    pub unsafe fn flex_row(&self) -> &Self { self.byte(0x277, 1); self.byte(0x278, 0); self }
    pub unsafe fn flex_column(&self) -> &Self { self.byte(0x277, 1); self.byte(0x278, 1); self }
    /// A row that goes on in another one when it is full (2.0.102170).
    pub unsafe fn flex_wrap(&self) -> &Self { self.byte(0x276, 1); self }
    /// Over the whole of the parent.
    pub unsafe fn cover(&self) -> &Self {
        self.byte(0x275, 1);
        self.pixels(&[0x1c8, 0x1d0, 0x1d8, 0x1e0], 0.0);
        self
    }
    /// Out of the parent's row, placed by the edges set after it.
    pub unsafe fn absolute(&self) -> &Self { self.byte(0x275, 1); self }
    /// Edges against the parent's (top, right, bottom, left at 0x1c8.. like padding).
    pub unsafe fn top(&self, px: f32) -> &Self { self.word(0x1c8, pixels(px)); self }
    pub unsafe fn left(&self, px: f32) -> &Self { self.word(0x1e0, pixels(px)); self }
    pub unsafe fn right(&self, px: f32) -> &Self { self.word(0x1d0, pixels(px)); self }
    pub unsafe fn bottom(&self, px: f32) -> &Self { self.word(0x1d8, pixels(px)); self }
    /// The bottom edge this share of the parent's height up from the parent's bottom.
    pub unsafe fn bottom_fraction(&self, share: f32) -> &Self { self.word(0x1d8, (share.to_bits() as u64) << 32 | 2); self }
    pub unsafe fn top_fraction(&self, share: f32) -> &Self { self.word(0x1c8, (share.to_bits() as u64) << 32 | 2); self }
    pub unsafe fn padding_bottom(&self, px: f32) -> &Self { self.pixels(&[0x1a8], px); self }
    pub unsafe fn padding_left(&self, px: f32) -> &Self { self.pixels(&[0x1b0], px); self }
    pub unsafe fn height_fraction(&self, share: f32) -> &Self { self.word(0x1f0, (share.to_bits() as u64) << 32 | 2); self }
    /// Takes the room left in a row (`flex: 1`), as `+0x63e2784` writes it.
    pub unsafe fn grow(&self) -> &Self { self.word(0xf0, 0x3f80_0000_0000_0001); self.word(0xf8, 0x3f80_0000_0000_0001); self.word(0x238, 2); self }
    /// Neither grows nor shrinks in a row (`flex: none`), as `+0xa6e8db4` writes it.
    pub unsafe fn keep_size(&self) -> &Self { self.word(0xf0, 1); self.word(0xf8, 1); self.half(0x238, u32::MAX); self }
    /// Children in the middle along the row.
    pub unsafe fn justify_center(&self) -> &Self { self.byte(0x27c, 4); self }
    /// Children at the right end of a row.
    pub unsafe fn justify_end(&self) -> &Self { self.byte(0x27c, 1); self }
    pub unsafe fn width(&self, px: f32) -> &Self { self.word(0x1e8, pixels(px)); self }
    /// This wide, and never squeezed by what stands beside it (min_size.width too).
    pub unsafe fn width_kept(&self, px: f32) -> &Self { for at in [0x1e8, 0x1f8] { self.word(at, pixels(px)); } self }
    /// Its content may be cut off to make it fit: its least width is 0.
    pub unsafe fn can_shrink(&self) -> &Self { self.word(0x1f8, pixels(0.0)); self }
    pub unsafe fn text_color(&self, color: Color) -> &Self { self.half(0x88, 1); self.color_at(0x8c, color); self }
    /// Underlined in the text's own colour. An `Option<UnderlineStyle>` (2: none): the
    /// colour (0: the text's), +0x14 the thickness, +0x18 whether it is wavy, as the
    /// `Debug` of both prints them (+0xaa33270, +0xaa35a24).
    pub unsafe fn underline(&self, px: f32) -> &Self { self.half(0xb0, 0); self.half(0xc4, px.to_bits()); self.byte(0xc8, 0); self }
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
    /// `font_style` (1: Italic), as `+0x67d8be8` writes it.
    pub unsafe fn italic(&self) -> &Self { self.byte(0xcc, 1); self }
    /// Struck through in the text's own colour. An `Option<StrikethroughStyle>` (2: none), laid out
    /// as [`Style::underline`]'s: the colour (0: the text's), +0x14 the thickness.
    pub unsafe fn struck(&self, px: f32) -> &Self { self.half(0x40, 0); self.half(0x54, px.to_bits()); self }
    /// As `+0x7f36494` writes it.
    pub unsafe fn line_height(&self, px: f32) -> &Self { self.word(0x58, pixels(px)); self }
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
    /// A fill that goes from one colour to another, `angle` as in CSS (90: to the right, 180:
    /// down). gpui's `Background`: a tag (1: a gradient), +0x18 the angle, then each colour and
    /// where it is, at +0x1c and +0x30, as its `Debug` prints them (+0xab7ed28).
    pub unsafe fn gradient(&self, angle: f32, from: Color, to: Color) -> &Self {
        std::ptr::write_bytes(self.0.add(0x150), 0, 0x48);
        self.half(0x150, 1);
        self.half(0x168, angle.to_bits());
        self.color_at(0x16c, from);
        self.color_at(0x180, to);
        self.half(0x190, 1f32.to_bits());
        self
    }
    /// A share of the parent's width, letting it shrink below its content.
    pub unsafe fn width_fraction(&self, share: f32) -> &Self {
        self.word(0x1e8, (share.to_bits() as u64) << 32 | 2);
        self.word(0x1f8, pixels(0.0));
        self
    }
    /// At least this tall (min_size.height, after min_size.width at 0x1f8).
    pub unsafe fn min_height(&self, px: f32) -> &Self { self.word(0x200, pixels(px)); self }
    pub unsafe fn opacity(&self, value: f32) -> &Self { self.half(0x100, 1); self.half(0x104, value.to_bits()); self }
    pub unsafe fn medium(&self) -> &Self { self.half(0x30, 1); self.half(0x34, 500f32.to_bits()); self }
    pub unsafe fn bold(&self) -> &Self { self.half(0x30, 1); self.half(0x34, 600f32.to_bits()); self }
    pub unsafe fn text_size(&self, px: f32) -> &Self { self.word(0x38, pixels(px)); self }
    /// Exactly this wide and tall, however crowded its row.
    pub unsafe fn size(&self, width: f32, height: f32) -> &Self {
        for at in [0x1e8, 0x1f8] { self.word(at, pixels(width)); }
        for at in [0x1f0, 0x200] { self.word(at, pixels(height)); }
        self
    }
    pub unsafe fn height(&self, px: f32) -> &Self { self.word(0x1f0, pixels(px)); self }
    /// The hand while the mouse is on it (mouse_cursor, 2.0.102170; guards in `connections.rs`).
    pub unsafe fn pointing_hand(&self) -> &Self { self.byte(0x27d, 5); self }
    /// Children one under the other, each as tall as what is in it (a flex column
    /// would squeeze them instead).
    pub unsafe fn block(&self) -> &Self { self.byte(0x277, 0); self }
    /// At most this share of the parent's height (max_size.height, after
    /// max_size.width at 0x208).
    pub unsafe fn max_height_fraction(&self, share: f32) -> &Self { self.word(0x210, (share.to_bits() as u64) << 32 | 2); self }
    /// What doesn't fit is cut off and scrolls up and down (overflow.y, after
    /// overflow.x at 0x270; 3 is Scroll). Without an element id gpui keeps no
    /// scroll position and the rest could never be reached: see [`scrolling`].
    unsafe fn scroll_down(&self) -> &Self { self.byte(0x271, 3); self }
}

/// A gpui length in pixels.
fn pixels(px: f32) -> u64 {
    (px.to_bits() as u64) << 32
}

pub unsafe fn div() -> Div {
    let new: unsafe extern "C-unwind" fn() -> Div = f(a().div_new);
    new()
}

pub unsafe fn style(div: &mut Div) -> Style {
    let style_mut: unsafe extern "C-unwind" fn(*mut Div) -> *mut u8 = f(a().style_mut);
    Style(style_mut(div))
}

pub(crate) unsafe fn interactivity(div: &mut Div) -> *mut u8 {
    let get: unsafe extern "C-unwind" fn(*mut Div) -> *mut u8 = f(a().interactivity_mut);
    get(div)
}

/// A gpui `StyleRefinement`, as `style_default` returns it.
#[repr(C)]
struct Refinement([u64; 0x280 / 8]);

/// A new empty style in a box Discord can free. None where this Discord's
/// table doesn't know how to make one.
unsafe fn new_refinement() -> Option<*mut u8> {
    let make = a().style_default;
    if make == 0 { return None; }
    let new: unsafe extern "C-unwind" fn() -> Refinement = f(make);
    // Discord frees it with the system's free, as its own setter's box.
    let boxed = malloc(std::mem::size_of::<Refinement>()) as *mut Refinement;
    if boxed.is_null() { return None; }
    boxed.write(new());
    Some(boxed as *mut u8)
}

/// Calls `use_it` with a new empty style that `set` has filled, for a Discord
/// function that takes one by value. False where one can't be made.
pub unsafe fn with_refinement(set: impl FnOnce(Style), use_it: impl FnOnce(*mut u8)) -> bool {
    let Some(boxed) = new_refinement() else { return false };
    set(Style(boxed));
    use_it(boxed);
    // Moved out of by the call: only the box itself is Vinny's to free.
    free(boxed as *mut std::ffi::c_void);
    true
}

/// The style gpui lays over the box's own while the mouse is on it, made empty
/// the first time. None where this Discord's table doesn't know where it is.
pub unsafe fn hover_style(div: &mut Div) -> Option<Style> {
    let at = a().hover_style;
    if at == 0 { return None; }
    let slot = interactivity(div).add(at) as *mut *mut u8;
    if !(*slot).is_null() { return Some(Style(*slot)); }
    let boxed = new_refinement()?;
    *slot = boxed;
    Some(Style(boxed))
}

/// Names the box, so boxes inside it can change while the mouse is on it
/// ([`group_hover_style`]). False if it can't be named here.
pub unsafe fn group(div: &mut Div, name: &'static str) -> bool {
    let at = a().group;
    if at == 0 { return false; }
    let slot = interactivity(div).add(at);
    // 0xff: no name yet.
    if *slot != 0xff { return false; }
    (slot as *mut Name).write(static_string(name));
    true
}

/// The style gpui lays over this box's own while the mouse is on the box
/// named `name` with [`group`]. None where this Discord's table doesn't know
/// where it is.
pub unsafe fn group_hover_style(div: &mut Div, name: &'static str) -> Option<Style> {
    group_hover_at(interactivity(div), name)
}

/// [`group_hover_style`] for the `Interactivity` at `interactivity`.
unsafe fn group_hover_at(interactivity: *mut u8, name: &'static str) -> Option<Style> {
    let at = a().group_hover;
    if at == 0 { return None; }
    let slot = interactivity.add(at);
    if *slot != 0xff { return None; }
    let boxed = new_refinement()?;
    (slot as *mut Name).write(static_string(name));
    (slot.add(std::mem::size_of::<Name>()) as *mut *mut u8).write(boxed);
    Some(Style(boxed))
}

/// Stops the mouse reaching anything behind this box.
pub unsafe fn block_mouse(div: &mut Div) {
    interactivity(div).add(a().hitbox_behavior).write(1);
}

/// Like [`block_mouse`], but the wheel still reaches the box behind: for a box in
/// one that scrolls. (gpui's hit test stops at a 1; a 2 only ends what is hovered.)
pub unsafe fn block_presses(div: &mut Div) {
    interactivity(div).add(a().hitbox_behavior).write(if can_scroll() { 2 } else { 1 });
}

/// Whether [`scrolling`] can be used on this build of Discord.
pub fn can_scroll() -> bool { a().element_id != 0 }

/// Gives an `Interactivity`'s empty id slot a name. False if it has an id already.
unsafe fn name_slot(slot: *mut u8, name: &'static str) -> bool {
    // 0xff: no id. 2: a name, the string 8 bytes in.
    if *slot != 0xff { return false; }
    (slot.add(8) as *mut Name).write(static_string(name));
    slot.write(2);
    true
}

/// `content` in a box that takes the room its parent column has left and scrolls
/// with the wheel or trackpad when it is taller than that. It is at least
/// `at_least` pixels tall while there is room, which never adds to what scrolls.
///
/// gpui remembers how far it is scrolled under `name`, for as long as a box with
/// that name is drawn: another name starts at the top. Only if [`can_scroll`].
pub unsafe fn scrolling(name: &'static str, content: Div, at_least: f32) -> Div {
    let mut view = div();
    style(&mut view).block().width_fraction(1.0).min_height(0.0);
    let at = a().element_id;
    if at != 0 && name_slot(interactivity(&mut view).add(at), name) { style(&mut view).scroll_down(); }
    add_div(&mut view, content);
    let mut strut = div();
    style(&mut strut).size(0.0, at_least);
    // As tall as the taller of the two; the view is stretched to it.
    let mut row = div();
    style(&mut row).flex_row().min_height(0.0);
    add_div(&mut row, view);
    add_div(&mut row, strut);
    row
}

/// Pressing the mouse anywhere on the box calls
/// [`crate::settings_page::clicked`] with `action`.
pub unsafe fn on_press(div: &mut Div, action: u64) {
    let listen: unsafe extern "C-unwind" fn(*mut u8, *mut u64, *const VTable) = f(a().listen);
    let data = malloc(8) as *mut u64;
    // With no memory the box just doesn't react.
    if data.is_null() { return; }
    data.write(action);
    listen(interactivity(div).add(MOUSE_DOWN), data, &PRESS);
}

/// A text input's state: what has been typed, the cursor and so on. Make it in a
/// click handler and keep it; it is never dropped.
pub unsafe fn new_input(app: u64, window: u64) -> Entity {
    let new: unsafe extern "C-unwind" fn(u64, u64) -> Entity = f(a().input_new);
    new(app, window)
}

/// Adds Discord's text field showing `input`.
pub unsafe fn add_field(parent: &mut Div, input: &Entity, placeholder: &'static str) {
    let new: unsafe extern "C-unwind" fn(*const Entity) -> Field = f(a().field_new);
    let into_any: unsafe extern "C-unwind" fn(*const Field) -> Element = f(a().field_into_any);
    let mut field = new(input);
    let text = static_string(placeholder);
    std::ptr::write(field.0.as_mut_ptr().add(PLACEHOLDER) as *mut Name, text);
    add_element(parent, into_any(&field));
}

/// What has been typed into `input`.
pub unsafe fn field_text(input: &Entity, app: u64) -> String {
    match rich_text_of(input, app) {
        Some(holder) => {
            let get: unsafe extern "C-unwind" fn(u64, u64) -> [u64; 3] = f(a().field_text);
            take_string(get(holder, app))
        }
        None => {
            static TOLD: AtomicBool = AtomicBool::new(false);
            if !TOLD.swap(true, Ordering::Relaxed) { crate::log("settings: couldn't find a text box's text; reading it is off"); }
            String::new()
        }
    }
}

/// The two 64-bit numbers the reader builds with movz/movk into x10, in order:
/// the type id of Discord's `RichTextState` it checks (it changes per build).
fn wide_constants(code: &[u8], reg: u32) -> Vec<u64> {
    let mut out = Vec::new();
    let mut cur: Option<u64> = None;
    for w in code.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())) {
        let (op, rd, hw, imm) = (w & 0xff80_0000, w & 31, (w >> 21) & 3, ((w >> 5) & 0xffff) as u64);
        if rd != reg { continue; }
        if op == 0xd280_0000 { if let Some(v) = cur.take() { out.push(v); } cur = Some(imm << (16 * hw)); }
        else if op == 0xf280_0000 { if let Some(v) = cur.as_mut() { *v = (*v & !(0xffff << (16 * hw))) | imm << (16 * hw); } }
    }
    out.extend(cur);
    out
}

/// Puts `text` in `input` in place of what is there, as typing would. False
/// where this Discord's table doesn't say how. From a click handler (`window`
/// and `app` its own), never while the box is being drawn or updated.
pub unsafe fn set_field_text(input: &Entity, app: u64, window: u64, text: &str) -> bool {
    // All of what is there now, counted in utf-16 as the box counts.
    let now = field_text(input, app).encode_utf16().count() as u64;
    put_text(input, app, window, [1, 0, now], text)
}

/// Types `text` where the cursor is, over what is selected. Otherwise as [`set_field_text`].
pub unsafe fn type_text(input: &Entity, app: u64, window: u64, text: &str) -> bool { put_text(input, app, window, [0; 3], text) }

/// `range`: an `Option` of a start and an end; without one, where the cursor is.
unsafe fn put_text(input: &Entity, app: u64, window: u64, range: [u64; 3], text: &str) -> bool {
    let (replace, downgrade) = (a().text_replace, a().downgrade);
    if replace == 0 || downgrade == 0 { return false; }
    let Some((handle, state)) = text_state(input, app) else { return false };
    #[repr(C)]
    struct Weak([u64; 4]);
    #[repr(C)]
    struct Context { app: u64, weak: [u64; 4] }
    let down: unsafe extern "C-unwind" fn(u64) -> Weak = f(downgrade);
    // gpui's Context for the text state: the App, then a weak handle to it
    // (left with its count up: a few bytes, once per box).
    let cx = Context { app, weak: down(handle).0 };
    let put: unsafe extern "C-unwind" fn(u64, *const [u64; 3], *const u8, usize, u64, *const Context) = f(replace);
    put(state, &range, text.as_ptr(), text.len(), window, &cx);
    true
}

/// Where the text state's handle is in the box `input`, and the state itself (Discord's
/// `RichTextState`).
unsafe fn text_state(input: &Entity, app: u64) -> Option<(u64, u64)> {
    // Only the box itself holds the text state's whole handle.
    let (holder, true) = rich_text_at(input, app)? else { return None };
    let handle = holder + 0xb0;
    let id = vinny_hook::inline::safe_read(handle, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()))?;
    entity(app, id).filter(|f| is_rich_text(f)).map(|state| (handle, state.0))
}

/// The box's `RichTextState`, for a read right away.
pub unsafe fn field_state(input: &Entity, app: u64) -> Option<u64> { text_state(input, app).map(|(_, state)| state) }

/// The type id of Discord's `RichTextState`, as its reader checks it: read from
/// the reader itself (the old build's was `[0xbf624ac8675906a6, 0x5cd8e39d3bc3019f]`).
fn rich_text_id() -> Option<[u64; 2]> {
    static ID: Mutex<Option<Option<[u64; 2]>>> = Mutex::new(None);
    *ID.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| {
        let code = vinny_hook::inline::safe_read(BASE.load(Ordering::Relaxed) + a().field_text, 40 * 4)?;
        match wide_constants(&code, 10)[..] {
            [hi, lo, ..] => Some([lo, hi]),
            _ => { crate::log("settings: couldn't read the text box's type from Discord's reader"); None }
        }
    })
}

/// The reader wants the text box itself: it finds the box's `RichTextState`
/// entity 0xb0 bytes in. This finds where the box starts inside its entity's
/// allocation, checking that what is there really is a `RichTextState`, so
/// the reader never meets anything else (it aborts Discord if it does).
#[repr(C)]
struct Found(u64, u64);

/// An entity's data (and its `dyn Any` vtable) by id, through the lookup
/// Discord's text reader makes (its first call). None if it isn't there.
unsafe fn entity(app: u64, id: u64) -> Option<Found> {
    let call = vinny_hook::inline::safe_read(BASE.load(Ordering::Relaxed) + a().field_text + 0x28, 4)?;
    let word = u32::from_le_bytes(call.try_into().ok()?);
    if word >> 26 != 0x25 { return None; }
    let jump = ((word & 0x3ff_ffff) as i64) << 38 >> 36;
    let lookup: unsafe extern "C-unwind" fn(u64, u64, u64) -> Found =
        std::mem::transmute((BASE.load(Ordering::Relaxed) + a().field_text + 0x28).wrapping_add(jump as u64) as usize);
    // version (odd while alive) in the low half, slot in the high half.
    if id == 0 || id & 1 == 0 || id >> 56 != 0 { return None; }
    let found = lookup(app + 0x28, id & 0xffff_ffff, id >> 32);
    (found.0 != 0 && found.1 != 0).then_some(found)
}

/// Whether the entity is Discord's `RichTextState`, by its type id.
unsafe fn is_rich_text(found: &Found) -> bool {
    #[repr(C)]
    struct TypeId([u64; 3]);
    let Some(slot) = vinny_hook::inline::safe_read(found.1 + 0x18, 8) else { return false };
    let type_of: unsafe extern "C-unwind" fn(u64) -> TypeId = std::mem::transmute(u64::from_le_bytes(slot.try_into().unwrap()) as usize);
    let id = type_of(found.0);
    rich_text_id().is_some_and(|want| id.0[..2] == want)
}

/// The text box `rich_text_of` finds: where it starts, and whether that is the
/// box itself (else a copy holding only the text state's id).
unsafe fn rich_text_of(input: &Entity, app: u64) -> Option<u64> { rich_text_at(input, app).map(|(at, _)| at) }

unsafe fn rich_text_at(input: &Entity, app: u64) -> Option<(u64, bool)> {
    let find = |id: u64| entity(app, id);
    // Which word of the handle is the entity's id isn't fixed by Rust: try
    // each. The handle may be the text state itself, or hold it 0xb0 in.
    static HOLDERS: Mutex<Vec<Box<[u64; 0xb8 / 8]>>> = Mutex::new(Vec::new());
    static START: AtomicU64 = AtomicU64::new(u64::MAX);
    for (k, &word) in input.0.iter().enumerate() {
        let Some(found) = find(word) else { continue };
        if is_rich_text(&found) {
            static TOLD: AtomicBool = AtomicBool::new(false);
            if !TOLD.swap(true, Ordering::Relaxed) { crate::log(&format!("settings: a text box's id is word {k} of its handle")); }
            let mut holders = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(h) = holders.iter().find(|h| h[0xb0 / 8] == word) { return Some((h.as_ptr() as u64, false)); }
            let mut holder = Box::new([0u64; 0xb8 / 8]);
            holder[0xb0 / 8] = word;
            let at = holder.as_ptr() as u64;
            holders.push(holder);
            return Some((at, false));
        }
        let known = START.load(Ordering::Relaxed);
        let starts: Vec<u64> = if known != u64::MAX { vec![known] } else { (0..=0x400).step_by(8).collect() };
        for start in starts {
            let Some(b) = vinny_hook::inline::safe_read(found.0 + start + 0xb0, 8) else { continue };
            let id = u64::from_le_bytes(b.try_into().unwrap());
            if find(id).is_some_and(|inner| is_rich_text(&inner)) {
                if known == u64::MAX { crate::log(&format!("settings: a text box's text is {start:#x} into word {k}'s entity")); }
                START.store(start, Ordering::Relaxed);
                return Some((found.0 + start, true));
            }
        }
    }
    None
}

#[cfg(test)]
mod type_id_tests {
    #[test]
    fn reads_the_old_builds_type_id() {
        // movz/movk x10 as in the old build's reader, with other code between.
        let enc = |op: u32, hw: u32, imm: u32| op | hw << 21 | imm << 5 | 10;
        let code: Vec<u32> = vec![enc(0xd280_0000, 0, 0x19f), enc(0xf280_0000, 1, 0x3bc3), enc(0xf280_0000, 2, 0xe39d), enc(0xf280_0000, 3, 0x5cd8), 0xaa1403e0,
            enc(0xd280_0000, 0, 0x6a6), enc(0xf280_0000, 1, 0x6759), enc(0xf280_0000, 2, 0x4ac8), enc(0xf280_0000, 3, 0xbf62)];
        let bytes: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(super::wide_constants(&bytes, 10), [0x5cd8_e39d_3bc3_019f, 0xbf62_4ac8_6759_06a6]);
    }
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
    let push: unsafe extern "C-unwind" fn(*mut u64, *const Element) = f(a().push);
    // Moved into the Div's list.
    push(div.0.as_mut_ptr().add(CHILDREN), &element);
}

/// Adds `child` before what `parent` has already.
pub unsafe fn add_first(parent: &mut Div, child: Div) {
    add_div(parent, child);
    children(&mut parent.0).rotate_right(1);
}

/// A Div's children: up to two in the Div itself, more in a list of their own.
unsafe fn children(div: &mut [u64; 17]) -> &mut [Element] {
    let own = div[CHILDREN + 8] as usize;
    let (at, len) = if own > 2 { (div[CHILDREN] as *mut Element, div[CHILDREN + 1] as usize) } else { (div.as_mut_ptr().add(CHILDREN) as *mut Element, own) };
    std::slice::from_raw_parts_mut(at, len)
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
    let add: unsafe extern "C-unwind" fn(*const Div, *const Div) -> Div = f(a().child_div);
    let both = add(parent, &child);
    // `add` moved `parent`; `both` is where it lives now.
    std::ptr::write(parent, both);
}

pub unsafe fn add_button(parent: &mut Div, button: Button) {
    let add: unsafe extern "C-unwind" fn(*const Div, *const Button) -> Div = f(a().child_button);
    let both = add(parent, &button);
    std::ptr::write(parent, both);
}

/// Adds Discord's settings row: title and description, the button on the right.
pub unsafe fn add_row(parent: &mut Div, title: &'static str, description: &'static str, button: Button) {
    let row: unsafe extern "C-unwind" fn(*const Name, *const Name, *const Button) -> Div = f(a().row);
    let row = row(&static_string(title), &static_string(description), &button);
    add_div(parent, row);
}

/// Discord's on/off switch, without a label. Flipping it calls
/// [`crate::settings_page::clicked`] with `action`; what it shows is `on`.
pub unsafe fn switch(id: &'static str, on: bool, action: u64) -> Div {
    let new: unsafe extern "C-unwind" fn(*const u8, usize, bool) -> Switch = f(a().switch_new);
    let into_div: unsafe extern "C-unwind" fn(*const Switch) -> Div = f(a().switch_into_div);
    let mut switch = new(id.as_ptr(), id.len(), on);
    set_handler(&mut switch.0, a().layout.switch_change / 8, action);
    let mut boxed = into_div(&switch);
    // Discord pads it for a settings row, which would make a tile's top tall.
    // The switch is 40 wide, with 30 of nothing before it (an empty label). Left
    // to itself the box grows, and the switch stands in the middle of its row.
    style(&mut boxed).padding(0.0).width_kept(70.0);
    boxed
}

unsafe fn picture_style(picture: &Picture) -> Style {
    Style(picture.0[a().layout.picture_style / 8] as *mut u8)
}

/// Adds one of Discord's own icons, by file name, in a colour.
pub unsafe fn add_icon(parent: &mut Div, file: &'static str, size: f32, color: Color) {
    let new: unsafe extern "C-unwind" fn() -> Picture = f(a().svg_new);
    let path: unsafe extern "C-unwind" fn(*const Picture, *const u8, usize) -> Picture = f(a().svg_path);
    let into_any: unsafe extern "C-unwind" fn(*const Picture) -> Element = f(a().svg_into_any);
    let blank = new();
    let icon = path(&blank, file.as_ptr(), file.len());
    picture_style(&icon).size(size, size).text_color(color);
    add_element(parent, into_any(&icon));
}

/// Like [`add_icon`], in `hover` while the mouse is on the box named `group`.
pub unsafe fn add_icon_hovered(parent: &mut Div, file: &'static str, size: f32, color: Color, group: &'static str, hover: Color) {
    let new: unsafe extern "C-unwind" fn() -> Picture = f(a().svg_new);
    let path: unsafe extern "C-unwind" fn(*const Picture, *const u8, usize) -> Picture = f(a().svg_path);
    let into_any: unsafe extern "C-unwind" fn(*const Picture) -> Element = f(a().svg_into_any);
    let blank = new();
    let mut icon = path(&blank, file.as_ptr(), file.len());
    picture_style(&icon).size(size, size).text_color(color);
    // A picture starts with its Interactivity.
    if let Some(over) = group_hover_at(icon.0.as_mut_ptr() as *mut u8, group) { over.text_color(hover); }
    add_element(parent, into_any(&icon));
}

/// Like [`add_icon`], turned `radians` clockwise about its centre (unused for now:
/// the Updater arrow is text).
#[allow(dead_code)]
pub unsafe fn add_icon_turned(parent: &mut Div, file: &'static str, size: f32, color: Color, radians: f32) {
    let new: unsafe extern "C-unwind" fn() -> Picture = f(a().svg_new);
    let path: unsafe extern "C-unwind" fn(*const Picture, *const u8, usize) -> Picture = f(a().svg_path);
    let into_any: unsafe extern "C-unwind" fn(*const Picture) -> Element = f(a().svg_into_any);
    let blank = new();
    let mut icon = path(&blank, file.as_ptr(), file.len());
    picture_style(&icon).size(size, size).text_color(color);
    // 0: not known on this build, the icon stays upright.
    if a().svg_transform != 0 {
        let t = (icon.0.as_mut_ptr() as *mut u8).add(a().svg_transform);
        let words: [u32; 6] = [1, 1f32.to_bits(), 1f32.to_bits(), 0, 0, radians.to_bits()];
        std::ptr::copy_nonoverlapping(words.as_ptr() as *const u8, t, 24);
    }
    add_element(parent, into_any(&icon));
}

/// Adds a picture from a file, `width` by `height`. `app` is gpui's App.
pub unsafe fn add_image(parent: &mut Div, file: &SharedPath, width: f32, height: f32, app: u64) {
    let new: unsafe extern "C-unwind" fn(*const u8, usize, u64) -> Picture = f(a().img_new);
    let into_any: unsafe extern "C-unwind" fn(*const Picture) -> Element = f(a().img_into_any);
    // Made as if built into Discord under a name short enough to need no memory
    // of its own, then pointed at the file instead.
    const NAME: &str = "vinny";
    let mut image = new(NAME.as_ptr(), NAME.len(), app);
    if image.0[source()] == BUILT_IN {
        image.0[source()..source() + 3].copy_from_slice(&file.share());
    }
    picture_style(&image).size(width, height);
    add_element(parent, into_any(&image));
}

/// Adds one of Discord's own pictures in its own colours, by its path.
pub(crate) unsafe fn add_built_in(parent: &mut Div, path: *const u8, len: usize, size: f32, app: u64) {
    let new: unsafe extern "C-unwind" fn(*const u8, usize, u64) -> Picture = f(a().img_new);
    let into_any: unsafe extern "C-unwind" fn(*const Picture) -> Element = f(a().img_into_any);
    let image = new(path, len, app);
    picture_style(&image).size(size, size);
    add_element(parent, into_any(&image));
}

/// Adds a round picture from an address, `size` wide, `left` from its box's left edge.
/// The address is a `SharedString`, moved in.
pub(crate) unsafe fn add_round_picture(parent: &mut Div, address: [u64; 3], size: f32, left: f32, app: u64) { add_picture(parent, address, size, left, size / 2.0, app) }

/// [`add_round_picture`] with corners of `radius`.
pub(crate) unsafe fn add_picture(parent: &mut Div, address: [u64; 3], size: f32, left: f32, radius: f32, app: u64) { add_picture_at(parent, address, (size, size), (left, 0.0), radius, app) }

/// The same, `size` wide and high, `at` from its box's left and top.
pub(crate) unsafe fn add_picture_at(parent: &mut Div, address: [u64; 3], size: (f32, f32), at: (f32, f32), radius: f32, app: u64) {
    let new: unsafe extern "C-unwind" fn(*const u8, usize, u64) -> Picture = f(a().img_new);
    let into_any: unsafe extern "C-unwind" fn(*const Picture) -> Element = f(a().img_into_any);
    const NAME: &str = "vinny";
    let mut image = new(NAME.as_ptr(), NAME.len(), app);
    if image.0[source()] == BUILT_IN {
        image.0[source()] = FROM_ADDRESS;
        image.0[source() + 1..source() + 4].copy_from_slice(&address);
    }
    picture_style(&image).absolute().top(at.1).left(at.0).size(size.0, size.1).radius(radius);
    add_element(parent, into_any(&image));
}

/// Adds a text that is a `SharedString` already, moved in.
pub(crate) unsafe fn add_string(div: &mut Div, words: [u64; 3]) {
    let make: unsafe extern "C-unwind" fn(*const [u64; 3]) -> Element = f(a().text);
    add_element(div, make(&words));
}

pub unsafe fn finish(div: Div) -> Element {
    let into_any: unsafe extern "C-unwind" fn(*const Div) -> Element = f(a().into_any);
    into_any(&div)
}

/// A primary button. A click calls [`crate::settings_page::clicked`] with `action`.
pub unsafe fn button(id: &'static str, label: &'static str, action: u64) -> Button {
    let new: unsafe extern "C-unwind" fn(*const u8, usize, *const Name) -> Button = f(a().button_new);
    let mut button = new(id.as_ptr(), id.len(), &static_string(label));
    set_handler(&mut button.0, a().layout.button_click / 8, action);
    button
}

/// Makes a button Discord's grey (secondary) one.
pub unsafe fn secondary(mut button: Button) -> Button {
    (button.0.as_mut_ptr() as *mut u8).add(a().layout.button_variant).write(SECONDARY);
    button
}

/// Makes a button Discord's red one.
pub unsafe fn danger(mut button: Button) -> Button {
    (button.0.as_mut_ptr() as *mut u8).add(a().layout.button_variant).write(DANGER);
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
    if crate::custom_idle::owns(*this) { return crate::custom_idle::clicked(*this, a2, a3); }
    if crate::jump_to_top::owns(*this) { return crate::jump_to_top::clicked(*this, a3); }
    if crate::preview_message::owns(*this) { return crate::preview_message::clicked(*this, a2, a3); }
    if crate::question::owns(*this) { return crate::question::clicked(*this, a2, a3); }
    if crate::drive_upload::owns(*this) { return crate::drive_upload::clicked(*this, a2, a3); }
    if crate::timestamp_picker::owns(*this) { return crate::timestamp_picker::clicked(*this, a2, a3); }
    if crate::server_list::owns(*this) { return crate::server_list::clicked(*this, a2, a3); }
    if crate::translate_dialog::owns(*this) { return crate::translate_dialog::clicked(*this, a2, a3); }
    if crate::category_dialog::owns(*this) { return crate::category_dialog::clicked(*this, a2, a3); }
    if crate::edit_users_dialog::owns(*this) { return crate::edit_users_dialog::clicked(*this, a2, a3); }
    if crate::tag_dialog::owns(*this) { return crate::tag_dialog::clicked(*this, a2, a3); }
    if crate::expression_dialog::owns(*this) { return crate::expression_dialog::clicked(*this, a2, a3); }
    if crate::permissions_dialog::owns(*this) { return crate::permissions_dialog::clicked(*this, a2, a3); }
    if crate::raw_dialog::owns(*this) { return crate::raw_dialog::clicked(*this, a2, a3); }
    if crate::server_info_dialog::owns(*this) { return crate::server_info_dialog::clicked(*this, a1, a2, a3); }
    if crate::review_dialog::owns(*this) { return crate::review_dialog::clicked(*this, a2, a3); }
    if crate::review_card::owns(*this) { return crate::review_card::clicked(*this, a2, a3); }
    if crate::fake_profile_themes::owns(*this) { return crate::settings_page::colours_clicked(*this, [a1, a2, a3]); }
    if crate::auto_dnd::owns(*this) { return crate::auto_dnd::clicked(*this, [a1, a2, a3]); }
    if crate::ignore_activities::owns(*this) { return crate::ignore_activities::clicked(*this); }
    if crate::connections::owns(*this) { return crate::connections::clicked(*this); }
    if crate::voice_messages::owns(*this) { return crate::voice_messages::clicked(*this, a2, a3); }
    if crate::add_attachments::owns(*this) { return crate::add_attachments::clicked(*this); }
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
    let hovered: unsafe extern "C-unwind" fn(u64, u64) -> bool = f(a().hovered);
    // Once per press: on the way back up (phase 0, "bubble"), and only if the
    // mouse is on this box.
    if phase as u8 == 0 && hovered(hitbox, window) {
        if crate::custom_idle::owns(*data) { return crate::custom_idle::clicked(*data, window, app); }
        if crate::jump_to_top::owns(*data) { return crate::jump_to_top::clicked(*data, app); }
        if crate::preview_message::owns(*data) { return crate::preview_message::clicked(*data, window, app); }
        if crate::question::owns(*data) { return crate::question::clicked(*data, window, app); }
        if crate::drive_upload::owns(*data) { return crate::drive_upload::clicked(*data, window, app); }
        if crate::timestamp_picker::owns(*data) { return crate::timestamp_picker::clicked(*data, window, app); }
        if crate::server_list::owns(*data) { return crate::server_list::clicked(*data, window, app); }
        if crate::who_reacted::owns(*data) { return crate::who_reacted::clicked(*data, app); }
        if crate::typing_list::owns(*data) { return crate::typing_list::clicked(*data, window, app); }
        if crate::pin_dms::owns(*data) { return crate::pin_dms::pressed(*data, event, window, app); }
        if crate::hidden_page::owns(*data) { return crate::hidden_page::clicked(*data, app); }
        if crate::translate_dialog::owns(*data) { return crate::translate_dialog::clicked(*data, window, app); }
        if crate::category_dialog::owns(*data) { return crate::category_dialog::pressed(*data, event, hitbox, window, app); }
        if crate::edit_users_dialog::owns(*data) { return crate::edit_users_dialog::clicked(*data, window, app); }
        if crate::tag_dialog::owns(*data) { return crate::tag_dialog::clicked(*data, window, app); }
        if crate::expression_dialog::owns(*data) { return crate::expression_dialog::clicked(*data, window, app); }
        if crate::permissions_dialog::owns(*data) { return crate::permissions_dialog::clicked(*data, window, app); }
        if crate::member_permissions::owns(*data) { return crate::member_permissions::clicked(*data, window, app); }
        if crate::raw_dialog::owns(*data) { return crate::raw_dialog::clicked(*data, window, app); }
        if crate::server_info_dialog::owns(*data) { return crate::server_info_dialog::clicked(*data, event, window, app); }
        if crate::review_dialog::owns(*data) { return crate::review_dialog::clicked(*data, window, app); }
        if crate::review_card::owns(*data) { return crate::review_card::clicked(*data, window, app); }
        if crate::fake_profile_themes::owns(*data) { return crate::settings_page::colours_clicked(*data, [event, window, app]); }
        if crate::auto_dnd::owns(*data) { return crate::auto_dnd::clicked(*data, [event, window, app]); }
        if crate::ignore_activities::owns(*data) { return crate::ignore_activities::clicked(*data); }
        if crate::connections::owns(*data) { return crate::connections::clicked(*data); }
        if crate::voice_messages::owns(*data) { return crate::voice_messages::clicked(*data, window, app); }
        if crate::add_attachments::owns(*data) { return crate::add_attachments::clicked(*data); }
        if crate::voice_download::owns(*data) { return crate::voice_download::clicked(*data, app); }
        if crate::picture_in_picture::owns(*data) { return crate::picture_in_picture::clicked(*data, window, app); }
        if crate::user_voice_show::owns(*data) { return crate::user_voice_show::clicked(*data, window, app); }
        if crate::dearrow::owns(*data) { return crate::dearrow::clicked(*data, app); }
        if crate::better_role_dot::owns(*data) { return crate::better_role_dot::clicked(*data, event); }
        if crate::image_zoom::owns(*data) { return crate::image_zoom::pressed(event, hitbox, window, app); }
        crate::settings_page::clicked(*data, [event, window, app]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn structs_hold_every_builds() {
        assert_eq!(std::mem::size_of::<Div>(), 136);
        assert_eq!(std::mem::size_of::<Button>(), 0x360);
        assert_eq!(std::mem::size_of::<Switch>(), 0x260);
        assert_eq!(std::mem::size_of::<Field>(), 784);
        for b in &crate::builds::BUILDS {
            let l = &b.ui.layout;
            assert!(l.button_click + 16 <= std::mem::size_of::<Button>() && l.button_variant < std::mem::size_of::<Button>());
            assert!(l.switch_change + 16 <= std::mem::size_of::<Switch>());
            assert!(l.picture_style < b.ui.source && b.ui.source + 24 <= std::mem::size_of::<Picture>());
            assert_eq!((l.button_click % 8, l.switch_change % 8, l.picture_style % 8, b.ui.source % 8), (0, 0, 0, 0));
        }
    }

    #[test]
    fn children_are_found_in_the_div_and_in_a_list_of_their_own() {
        let mut div = [0u64; 17];
        (div[CHILDREN], div[CHILDREN + 4], div[CHILDREN + 8]) = (7, 8, 2);
        unsafe { children(&mut div).rotate_right(1) };
        assert_eq!((div[CHILDREN], div[CHILDREN + 4]), (8, 7));
        let mut list = [Element([1; 4]), Element([2; 4]), Element([3; 4]), Element([0; 4])];
        (div[CHILDREN], div[CHILDREN + 1], div[CHILDREN + 8]) = (list.as_mut_ptr() as u64, 3, 4);
        unsafe { children(&mut div).rotate_right(1) };
        assert_eq!(list.map(|e| e.0[0]), [3, 1, 2, 0]);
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
    fn a_gradient_is_laid_out_as_gpuis() {
        let mut bytes = vec![0x55u8; 640];
        unsafe { Style(bytes.as_mut_ptr()).gradient(90.0, Color(0.1, 0.2, 0.3, 0.4), Color(0.5, 0.6, 0.7, 0.8)) };
        let at = |i: usize| f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        assert_eq!((&bytes[0x150..0x168], at(0x168)), (&[&[1u8][..], &[0; 23]].concat()[..], 90.0), "a gradient, in sRGB, with no solid colour");
        assert_eq!([0x16c, 0x170, 0x174, 0x178, 0x17c].map(at), [0.1, 0.2, 0.3, 0.4, 0.0]);
        assert_eq!([0x180, 0x184, 0x188, 0x18c, 0x190].map(at), [0.5, 0.6, 0.7, 0.8, 1.0]);
        assert!(bytes[..0x150].iter().chain(&bytes[0x198..]).all(|&b| b == 0x55));
    }

    #[test]
    fn an_underline_fills_its_own_place_only() {
        let mut bytes = vec![0x55u8; 640];
        unsafe { Style(bytes.as_mut_ptr()).underline(1.0) };
        assert_eq!((&bytes[0xb0..0xb4], &bytes[0xc4..0xc8], bytes[0xc8]), (&[0u8; 4][..], &1f32.to_le_bytes()[..], 0));
        assert!(bytes[..0xb0].iter().chain(&bytes[0xcc..]).all(|&b| b == 0x55));
    }

    #[test]
    fn a_scrolling_boxs_style_is_gpuis() {
        // Offsets and values as gpui's own `Debug` for StyleRefinement names them in
        // both builds: overflow 0x270 (x, then y; 3 Scroll), max_size 0x208 (width,
        // then height), display 0x277 (0 Block). Everything else stays unset.
        let mut bytes = vec![0xffu8; 640];
        let style = Style(bytes.as_mut_ptr());
        unsafe { style.block().scroll_down().max_height_fraction(1.0) };
        assert_eq!(bytes[0x210..0x218], 0x3f80_0000_0000_0002u64.to_le_bytes(), "all of the parent, as Discord writes it");
        assert_eq!((bytes[0x270], bytes[0x271]), (0xff, 3), "only up and down");
        assert_eq!(bytes[0x277], 0);
        let set: Vec<usize> = (0..640).filter(|&i| bytes[i] != 0xff).collect();
        assert_eq!(set, (0x210..0x218).chain([0x271, 0x277]).collect::<Vec<_>>());
    }

    #[test]
    fn a_box_is_named_once() {
        // Option<ElementId>: 0x28 bytes, 0xff first while there is none.
        let mut slot = [u64::MAX; 5];
        let at = slot.as_mut_ptr() as *mut u8;
        assert!(unsafe { name_slot(at, "People") });
        assert_eq!(slot[0] as u8, 2);
        let name: Name = unsafe { std::ptr::read(slot[1..4].as_ptr() as *const Name) };
        assert_eq!(unsafe { take_string(std::mem::transmute::<Name, [u64; 3]>(name)) }, "People");
        assert_eq!(slot[4], u64::MAX, "nothing past the name");
        assert!(!unsafe { name_slot(at, "Places") }, "one that has an id keeps it");
        let name: Name = unsafe { std::ptr::read(slot[1..4].as_ptr() as *const Name) };
        assert_eq!(unsafe { take_string(std::mem::transmute::<Name, [u64; 3]>(name)) }, "People");
    }

    #[test]
    fn a_column_can_be_turned_into_a_row() {
        let mut bytes = vec![0u8; 640];
        let style = Style(bytes.as_mut_ptr());
        unsafe { style.flex_column().flex_row() };
        assert_eq!((bytes[0x277], bytes[0x278]), (1, 0));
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
        const ON_CLICK: usize = 0x2e8 / 8;
        let mut button = Button([0; 0x360 / 8]);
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

impl Style {
    /// What doesn't fit below or above is cut off (overflow.y; 2 is gpui's Hidden, 3 its Scroll),
    /// and so are presses on it. For a list that Vinny scrolls itself.
    pub unsafe fn cut_off(&self) -> &Self { self.byte(0x271, 2); self }
    /// In Discord's font for code (`font_family`, where `TextStyleRefinement`'s `Debug` reads it). For a new style.
    pub unsafe fn mono(&self) -> &Self { (self.0.add(0x60) as *mut Name).write_unaligned(static_string("gg sans mono")); self }
    /// Text on one line, however long.
    pub unsafe fn unbroken(&self) -> &Self { self.byte(0xcd, 1); self }
    /// The same for what sticks out at the sides.
    pub unsafe fn cut_off_sides(&self) -> &Self { self.byte(0x270, 2); self }
    /// Text on one line, with an ellipsis where it doesn't fit: `white_space` (1: Nowrap) and
    /// `text_overflow` (0: Truncate, then its `SharedString`), where `TextStyleRefinement`'s `Debug`
    /// (+0xaa33270) reads them. For a new style: what was there isn't dropped.
    pub unsafe fn one_line(&self) -> &Self {
        self.byte(0xcd, 1);
        self.word(0x10, 0);
        (self.0.add(0x18) as *mut Name).write_unaligned(static_string("…"));
        self.cut_off().cut_off_sides()
    }
}
