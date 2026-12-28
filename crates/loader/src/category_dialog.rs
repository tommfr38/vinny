//! PinDMs' "New Category" and "Edit Category" popup (Vencord's `CreateCategoryModal.tsx`): a name,
//! a colour from twenty swatches or a picker, and one button.
//!
//! Stable 2.0.102170; research, evidence and what is a guess: `vault/Research/Pin DMs - Popup.md`.
//!
//! - **Drawn** over the window like Vinny's other dialogs, by the root's draw (`question.rs`).
//! - **The name and the hex code** are typed in Discord's own text boxes, so selecting, pasting,
//!   undo and input methods work. The box in use is the one the window's focus names
//!   ([`FOCUSED`]), and the keyboard goes back to where it was when the popup closes.
//! - **Keys** come from an AppKit monitor that is there only while the popup is open
//!   (`overlay.rs`). It takes Enter, Escape and Tab, and lets the text boxes have the rest.
//! - **The square and the hue bar** follow the mouse: a press says where it is in the box, and the
//!   same monitor tells how far the mouse is dragged from there.

#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::colours::Hsla;
use crate::composer::themed;
use crate::overlay::{self, from_queue, lock, pressable, redraw_soon, stop_input, word, Input, Key};
use crate::ui;

type Range = (u64, u64, u64);

/// gpui's `Window::focus`, `(window, &id, app)`: of the handle it takes, it reads the id only.
const FOCUS: Range = (0xaa1305c, 0xaa13210, 0x1fd214849ae38bda);
/// Relied on, not called: how Discord gives a text box the keyboard. It hands `FOCUS` the handle
/// [`HANDLE`] bytes into the box's text state.
const BOX_FOCUS: Range = (0xa12e194, 0xa12e1a4, 0x73956cfbb1df3c03);
/// Relied on, not called: how a background prints itself, which is where its gradient's fields
/// are ([`ui::Style::gradient`]).
const BACKGROUND: Range = (0xab7ed28, 0xab7ee40, 0xbd046df2a0f9d8b9);
/// Relied on, not called: gpui's hit test, and how it cuts a box by its mask. They read a hitbox's
/// place and size at +8 and its mask at +0x18 ([`place_in`]).
const HIT_TEST: Range = (0xa9eea78, 0xa9ef070, 0x977b897f6ec2f9c3);
const CUT: Range = (0xa9d1998, 0xa9d1b18, 0x77f0474d74468d55);
const ALL: [Range; 5] = [FOCUS, BOX_FOCUS, BACKGROUND, HIT_TEST, CUT];
pub(crate) const HANDLE: u64 = 0x120;
/// In gpui's Window: the id of what has the keyboard (its low half is 0 for nothing).
pub(crate) const FOCUSED: u64 = 0x4348;

type Focus = unsafe extern "C-unwind" fn(u64, *const u64, u64);
static FOCUS_AT: AtomicU64 = AtomicU64::new(0);

/// Vencord's `SWATCHES`: two rows of ten.
pub(crate) const SWATCHES: [u32; 20] = [
    1752220, 3066993, 3447003, 10181046, 15277667, 15844367, 15105570, 15158332, 9807270, 6323595,
    1146986, 2067276, 2123412, 7419530, 11342935, 12745742, 11027200, 10038562, 9936031, 5533306,
];
/// Vencord's `DEFAULT_COLOR`, for a new category.
pub const DEFAULT_COLOUR: u32 = 10070709;

/// What the popup is about: a category's name, and its colour as 0xRRGGBB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft { pub name: String, pub colour: u32 }

fn say(line: &str) { crate::log(&format!("category dialog: {line}")); }

/// Whether the popup works on this build.
pub fn ready() -> bool { FOCUS_AT.load(Ordering::Relaxed) != 0 && crate::question::can_ask() }

// ------------------------------------------------------------------ colours

/// Hue, saturation and value, each 0 to 1. Kept beside the colour itself, because black and the
/// greys don't say which hue the picker was on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsv { h: f32, s: f32, v: f32 }

impl Hsv {
    fn from_rgb(rgb: u32) -> Hsv {
        let c = Hsla::from_rgba(rgb << 8 | 0xff);
        let v = c.l + c.s * c.l.min(1.0 - c.l);
        Hsv { h: c.h, s: if v > 0.0 { (2.0 * (1.0 - c.l / v)).clamp(0.0, 1.0) } else { 0.0 }, v }
    }
    fn to_rgb(self) -> u32 {
        let l = self.v * (1.0 - self.s / 2.0);
        let room = l.min(1.0 - l);
        Hsla { h: self.h, s: if room > 0.0 { (self.v - l) / room } else { 0.0 }, l, a: 1.0 }.to_rgba() >> 8
    }
}

pub(crate) fn hex(rgb: u32) -> String { format!("#{rgb:06X}") }

/// A hex code as typed: six digits, with or without the "#".
pub(crate) fn parse(text: &str) -> Option<u32> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    // `from_str_radix` alone would take "+12345" too.
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

/// Whether the check mark on this colour is white: Discord's own rule (`+0x980719c`).
fn white_on(rgb: u32) -> bool {
    let [_, r, g, b] = rgb.to_be_bytes().map(f32::from);
    1.0 - (0.299 * r + 0.587 * g + 0.114 * b) / 255.0 > 0.2
}

pub(crate) fn colour(rgb: u32) -> ui::Color {
    let c = Hsla::from_rgba(rgb << 8 | 0xff);
    ui::Color(c.h, c.s, c.l, c.a)
}

// ------------------------------------------------------------------ the popup's state

/// Discord's text boxes: the name, the hex code, and one that is never drawn. That one has the
/// keyboard while a button of the popup does, so nothing is typed in the chat behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextBox { Name, Hex, Nowhere }

/// What the keyboard is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop { Name, Custom, Hex, Swatch(usize), Save, Close }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Nothing,
    /// The colour changed other than by typing: the hex box is to show it.
    Colour,
    Focus(TextBox),
    Save,
    Close,
}

/// What of the picker is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part { Square, Hue }

#[derive(Clone, Debug, PartialEq)]
struct Form {
    /// As last read from its box.
    name: String,
    colour: u32,
    hsv: Hsv,
    /// What the hex box had when it was last read or filled: anything else was typed since.
    hex: String,
    picker: bool,
    stop: Stop,
    ring: bool,
}

impl Form {
    fn new(draft: Draft) -> Form {
        let colour = draft.colour & 0xff_ffff;
        Form { name: draft.name, colour, hsv: Hsv::from_rgb(colour), hex: hex(colour), picker: false, stop: Stop::Name, ring: false }
    }

    /// Vencord's `disabled: !name`. Spaces are a name there too.
    fn can_save(&self) -> bool { !self.name.is_empty() }
    fn draft(&self) -> Option<Draft> { self.can_save().then(|| Draft { name: self.name.clone(), colour: self.colour }) }

    /// The swatch with the check mark. `None`: the colour is the custom button's.
    fn selected(&self) -> Option<usize> { SWATCHES.iter().position(|&s| s == self.colour) }

    fn set_colour(&mut self, rgb: u32) { (self.colour, self.hsv) = (rgb, Hsv::from_rgb(rgb)); }

    /// Takes what the two boxes have now.
    fn read(&mut self, name: String, hex: String) {
        self.name = name;
        if hex == self.hex { return; }
        if let Some(rgb) = parse(&hex) && rgb != self.colour { self.set_colour(rgb); }
        self.hex = hex;
    }

    /// The mouse at `x`, `y` in the square or the hue bar, in pixels: past an edge is at it.
    fn pick(&mut self, part: Part, x: f32, y: f32) {
        let across = (x / ACROSS).clamp(0.0, 1.0);
        match part {
            Part::Square => (self.hsv.s, self.hsv.v) = (across, 1.0 - (y / SQUARE).clamp(0.0, 1.0)),
            Part::Hue => self.hsv.h = across,
        }
        self.colour = self.hsv.to_rgb();
    }

    fn stops(&self) -> Vec<Stop> {
        let mut stops = vec![Stop::Name, Stop::Custom];
        if self.picker { stops.push(Stop::Hex); }
        stops.extend((0..SWATCHES.len()).map(Stop::Swatch));
        if self.can_save() { stops.push(Stop::Save); }
        stops.push(Stop::Close);
        stops
    }

    /// The text box that has the keyboard says which stop this is on; a click on it isn't seen
    /// any other way. Clicking the name closes the picker, as any press outside it does.
    fn follow(&mut self, focused: Option<TextBox>) {
        match focused {
            Some(TextBox::Name) => (self.stop, self.picker) = (Stop::Name, false),
            Some(TextBox::Hex) if self.picker => self.stop = Stop::Hex,
            _ => {}
        }
    }

    fn toggle_picker(&mut self) -> Outcome {
        self.picker = !self.picker;
        self.stop = if self.picker { Stop::Hex } else { Stop::Custom };
        Outcome::Focus(if self.picker { TextBox::Hex } else { TextBox::Nowhere })
    }

    /// `None`: the key is for the text box that has the keyboard.
    fn key(&mut self, key: Key, focused: Option<TextBox>) -> Option<Outcome> {
        self.follow(focused);
        let typing = focused == Some(TextBox::Name) || focused == Some(TextBox::Hex) && self.picker;
        Some(match key {
            // Escape closes what is on top first.
            Key::Escape if self.picker => { self.ring = true; self.toggle_picker() }
            Key::Escape => Outcome::Close,
            Key::Tab { back } => {
                self.ring = true;
                let stops = self.stops();
                let i = stops.iter().position(|&s| s == self.stop).unwrap_or(0);
                self.stop = stops[(i + if back { stops.len() - 1 } else { 1 }) % stops.len()];
                Outcome::Focus(match self.stop { Stop::Name => TextBox::Name, Stop::Hex => TextBox::Hex, _ => TextBox::Nowhere })
            }
            Key::Enter if typing => if focused == Some(TextBox::Name) { Outcome::Save } else { Outcome::Nothing },
            Key::Space | Key::Left | Key::Right | Key::Erase | Key::Edit(_) | Key::Char(_) if typing => return None,
            Key::Enter | Key::Space => {
                self.ring = true;
                match self.stop {
                    Stop::Custom => self.toggle_picker(),
                    Stop::Swatch(i) => { self.set_colour(SWATCHES[i]); Outcome::Colour }
                    Stop::Save => Outcome::Save,
                    Stop::Close => Outcome::Close,
                    // The box lost the keyboard to something else: it takes it back.
                    Stop::Name => Outcome::Focus(TextBox::Name),
                    Stop::Hex => Outcome::Focus(TextBox::Hex),
                }
            }
            _ => Outcome::Nothing,
        })
    }

    /// A press inside the popup, but for the square and the hue bar.
    fn press(&mut self, action: u64) -> Outcome {
        self.ring = false;
        let n = (action & 0xffff) as usize;
        match action & !0xffff {
            CLOSE => Outcome::Close,
            // Beside the open picker: it closes.
            AROUND | CARD if self.picker => self.toggle_picker(),
            AROUND => Outcome::Close,
            CUSTOM => self.toggle_picker(),
            SWATCH if n < SWATCHES.len() => {
                (self.stop, self.picker) = (Stop::Swatch(n), false);
                self.set_colour(SWATCHES[n]);
                Outcome::Colour
            }
            SAVE => Outcome::Save,
            _ => Outcome::Nothing,
        }
    }
}

/// A drag in the square or the hue bar: where in it the press was, and where on the window as
/// AppKit counts (from the bottom up).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag { part: Part, from: (f32, f32), at: (f32, f32) }

impl Drag {
    fn to(self, x: f32, y: f32) -> (f32, f32) { (self.from.0 + x - self.at.0, self.from.1 + self.at.1 - y) }
}

type Saved = Box<dyn FnOnce(Draft) + Send>;

struct Dialog {
    window: u64,
    app: u64,
    /// Its `NSWindow`'s number, whose keys it takes.
    ns_window: isize,
    title: &'static str,
    button: &'static str,
    form: Form,
    boxes: Boxes,
    /// What had the keyboard before.
    before: u64,
    drag: Option<Drag>,
    saved: Option<Saved>,
    since: Instant,
    going: Option<Instant>,
}
static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);
/// The popup is on screen somewhere.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// A drag's redraw is on its way: the mouse moves more often than the window draws.
static DRAWING_SOON: AtomicBool = AtomicBool::new(false);

/// A window's text boxes, by [`TextBox`], and the ids gpui focuses them by.
#[derive(Clone, Copy)]
struct Boxes { inputs: [ui::Entity; 3], ids: [u64; 3] }

impl Boxes {
    /// The one that has the keyboard.
    fn focused(&self, window: u64) -> Option<TextBox> {
        let now = word(window + FOCUSED)?;
        [TextBox::Name, TextBox::Hex, TextBox::Nowhere].into_iter().find(|&b| self.ids[b as usize] == now)
    }
}

/// The boxes of an `NSWindow` (by number), made the first time. A box is never freed, so they are
/// used again.
///
/// # Safety
/// On Discord's UI thread, outside any update or draw, with a live window.
unsafe fn boxes_of(ns_window: isize, window: u64, app: u64) -> Option<Boxes> {
    static KEPT: Mutex<Vec<(isize, Boxes)>> = Mutex::new(Vec::new());
    if let Some(b) = lock(&KEPT).iter().find(|k| k.0 == ns_window) { return Some(b.1); }
    let inputs: [ui::Entity; 3] = std::array::from_fn(|_| ui::new_input(app, window));
    let mut ids = [0; 3];
    for (id, input) in ids.iter_mut().zip(&inputs) { *id = word(ui::field_state(input, app)? + HANDLE).filter(|&i| i as u32 != 0)?; }
    let boxes = Boxes { inputs, ids };
    lock(&KEPT).push((ns_window, boxes));
    Some(boxes)
}

/// What has the keyboard in a window, by gpui's id.
pub(crate) fn focused_in(window: u64) -> Option<u64> { word(window + FOCUSED).filter(|&i| i as u32 != 0) }

/// Gives the keyboard to what gpui knows by `id`.
///
/// # Safety
/// On Discord's UI thread, outside any draw, with a live window.
pub(crate) unsafe fn focus(id: u64, window: u64, app: u64) {
    let at = FOCUS_AT.load(Ordering::Relaxed);
    if at == 0 || id as u32 == 0 { return; }
    let f: Focus = std::mem::transmute(at as usize);
    f(window, &id, app);
}

// ------------------------------------------------------------------ opening and closing

/// Opens the popup in a window, filled with `draft`. `saved` gets what was chosen, on Discord's UI
/// thread and outside any update, if the button is pressed; it is dropped if the popup is
/// cancelled or can't open. From any thread: it opens once the window is idle.
pub fn open(window: u64, app: u64, title: &'static str, button: &'static str, draft: Draft, saved: impl FnOnce(Draft) + Send + 'static) {
    from_queue(window, app, 0, Box::new(move || unsafe { begin(window, app, title, button, draft, Box::new(saved)) }));
}

unsafe fn begin(window: u64, app: u64, title: &'static str, button: &'static str, draft: Draft, saved: Saved) {
    if !ready() || !crate::question::knows(window, app) { return say("not opened: Vinny can't draw over this window"); }
    if lock(&DIALOG).as_ref().is_some_and(|d| d.window == window && d.going.is_none()) { return; }
    let ns_window = overlay::key_window_number();
    if ns_window == 0 { return say("not opened: no Discord window has the keyboard"); }
    let Some(boxes) = boxes_of(ns_window, window, app) else { return say("not opened: Discord's text boxes aren't as Vinny knows them") };
    let form = Form::new(draft);
    let filled = ui::set_field_text(&boxes.inputs[TextBox::Name as usize], app, window, &form.name)
        && ui::set_field_text(&boxes.inputs[TextBox::Hex as usize], app, window, &form.hex);
    if !filled { return say("not opened: Discord's text boxes couldn't be filled"); }
    let before = word(window + FOCUSED).unwrap_or(0);
    *lock(&DIALOG) = Some(Dialog { window, app, ns_window, title, button, form, boxes, before, drag: None, saved: Some(saved), since: Instant::now(), going: None });
    ACTIVE.store(true, Ordering::Relaxed);
    focus(boxes.ids[TextBox::Name as usize], window, app);
    overlay::take_input_and_drags(NAME, taken);
    say("opened");
    crate::question::redraw(window, app);
}

/// Starts closing it, and gives the keyboard back if one of its boxes still has it.
///
/// # Safety
/// On Discord's UI thread, outside any draw, with a live window.
unsafe fn close(window: u64, app: u64) {
    let closed = lock(&DIALOG).as_mut().filter(|d| d.window == window && d.going.is_none()).map(|d| {
        (d.going, d.drag, d.form.picker) = (Some(Instant::now()), None, false);
        (d.boxes, d.before)
    });
    stop_input(NAME);
    if let Some((boxes, before)) = closed && boxes.focused(window).is_some() {
        // With nothing focused before, the box that isn't drawn keeps it: the same as nothing.
        focus(if before as u32 != 0 { before } else { boxes.ids[TextBox::Nowhere as usize] }, window, app);
    }
}

/// Reads both boxes into the form.
///
/// # Safety
/// On Discord's UI thread, with Discord's App.
unsafe fn read_boxes(window: u64, app: u64) {
    let Some(boxes) = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app && d.going.is_none()).map(|d| d.boxes) else { return };
    // Read without the lock: these are Discord's functions.
    let [name, hex] = [TextBox::Name, TextBox::Hex].map(|b| ui::field_text(&boxes.inputs[b as usize], app));
    if let Some(d) = lock(&DIALOG).as_mut().filter(|d| d.window == window) { d.form.read(name, hex); }
}

/// Does what a key or a press asked for.
///
/// # Safety
/// On Discord's UI thread, outside any update or draw, with a live window.
unsafe fn act(outcome: Outcome, window: u64, app: u64) {
    let Some(boxes) = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app && d.going.is_none()).map(|d| d.boxes) else { return };
    match outcome {
        Outcome::Nothing => return,
        Outcome::Colour => {
            let text = lock(&DIALOG).as_mut().map(|d| { d.form.hex = hex(d.form.colour); d.form.hex.clone() });
            if let Some(text) = text { ui::set_field_text(&boxes.inputs[TextBox::Hex as usize], app, window, &text); }
        }
        Outcome::Focus(b) => focus(boxes.ids[b as usize], window, app),
        Outcome::Close => { close(window, app); say("closed; nothing was saved"); }
        Outcome::Save => {
            // What is in the boxes now, which may be newer than what was drawn.
            read_boxes(window, app);
            let chosen = lock(&DIALOG).as_mut().and_then(|d| Some((d.form.draft()?, d.saved.take()?)));
            if let Some((draft, saved)) = chosen {
                close(window, app);
                say("saved");
                saved(draft);
            }
        }
    }
    // The picker went, and with it the box that had the keyboard.
    let gone = boxes.focused(window) == Some(TextBox::Hex) && lock(&DIALOG).as_ref().is_some_and(|d| d.window == window && d.going.is_none() && !d.form.picker);
    if gone { focus(boxes.ids[TextBox::Nowhere as usize], window, app); }
    crate::question::redraw(window, app);
}

/// Follows PinDMs running (the vinny thread's loop). Off: the popup goes at once.
pub fn follow(running: bool) {
    static ON: AtomicBool = AtomicBool::new(false);
    if !ON.swap(running, Ordering::Relaxed) || running { return; }
    let Some((window, app)) = lock(&DIALOG).as_ref().map(|d| (d.window, d.app)) else { return };
    say("PinDMs was switched off; closed");
    // On Discord's UI thread, where the keyboard can be given back.
    from_queue(window, app, 0, Box::new(move || unsafe {
        close(window, app);
        gone();
        crate::question::redraw(window, app);
    }));
}

fn gone() {
    *lock(&DIALOG) = None;
    ACTIVE.store(false, Ordering::Relaxed);
}

// ------------------------------------------------------------------ presses, keys and drags

/// Presses: a tag none of Vinny's other actions has, then which (and which one of them).
const TAG: u64 = 0x4341_5445_0000_0000;
const CLOSE: u64 = TAG | 0x1_0000;
const AROUND: u64 = TAG | 0x2_0000;
const CARD: u64 = TAG | 0x3_0000;
const CUSTOM: u64 = TAG | 0x4_0000;
const SWATCH: u64 = TAG | 0x5_0000;
const SAVE: u64 = TAG | 0x6_0000;
/// The picker itself, which does nothing.
const PICKER: u64 = TAG | 0x7_0000;
const PICK_SQUARE: u64 = TAG | 0x8_0000;
const PICK_HUE: u64 = TAG | 0x9_0000;

/// Whether a press is the popup's.
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// Its button's click, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    let done = catch_unwind(AssertUnwindSafe(|| unsafe {
        let outcome = {
            let mut dialog = lock(&DIALOG);
            let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app && d.going.is_none()) else { return };
            d.form.press(action)
        };
        act(outcome, window, app);
    }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

/// A box's press, with gpui's event and the box's hitbox too: the square and the hue bar need to
/// know where in them it was.
pub fn pressed(action: u64, event: u64, hitbox: u64, window: u64, app: u64) {
    let part = match action { PICK_SQUARE => Part::Square, PICK_HUE => Part::Hue, _ => return clicked(action, window, app) };
    let Some(from) = place_in(part, event, hitbox) else { return say("a press in the picker wasn't where Vinny looks; nothing was done") };
    let at = overlay::pressed_at();
    {
        let mut dialog = lock(&DIALOG);
        let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app && d.going.is_none()) else { return };
        d.form.ring = false;
        d.form.pick(part, from.0, from.1);
        d.drag = at.map(|at| Drag { part, from, at });
        // The last drag's redraw may have been dropped (the window was busy).
        DRAWING_SOON.store(false, Ordering::Relaxed);
    }
    if catch_unwind(|| unsafe { act(Outcome::Colour, window, app) }).is_err() { say("a press failed; nothing was done"); }
}

/// Where in its box a press was. The event starts with the mouse's place, and the hitbox has the
/// box's place and size after its id. The size is known here, so another layout is noticed.
fn place_in(part: Part, event: u64, hitbox: u64) -> Option<(f32, f32)> {
    let floats = |at: u64, n: usize| Some(vinny_hook::inline::safe_read(at, n * 4)?.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect::<Vec<_>>());
    let (mouse, bounds) = (floats(event, 2)?, floats(hitbox + 8, 4)?);
    let tall = match part { Part::Square => SQUARE, Part::Hue => HUE_HIT };
    if (bounds[2] - ACROSS).abs() > 1.0 || (bounds[3] - tall).abs() > 1.0 { return None; }
    let (x, y) = (mouse[0] - bounds[0], mouse[1] - bounds[1]);
    ((-1.0..=bounds[2] + 1.0).contains(&x) && (-1.0..=bounds[3] + 1.0).contains(&y)).then_some((x, y))
}

/// Whose keys the monitor takes.
const NAME: &str = "category dialog";

/// A key press, or the mouse dragged or let go, in the Discord window `window`. True: it was the
/// popup's.
fn taken(window: isize, input: Input) -> bool {
    // Asked of Discord's view, so without the lock.
    let composing = matches!(input, Input::Key { .. }) && overlay::composing();
    let mut dialog = lock(&DIALOG);
    let Some(d) = dialog.as_mut().filter(|d| d.going.is_none() && d.ns_window == window && window != 0) else { return false };
    let (window, app) = (d.window, d.app);
    match input {
        Input::Key { key, repeat } => {
            // A question over it, or an input method in the middle of a word: Enter and Escape are its.
            if crate::question::is_open_in(window) || composing { return false; }
            let focused = d.boxes.focused(window);
            // A held Enter or Escape: not again. Nor Space on a button.
            if repeat && (matches!(key, Key::Enter | Key::Escape) || key == Key::Space && !matches!(focused, Some(TextBox::Name | TextBox::Hex))) { return true; }
            let outcome = d.form.key(key, focused);
            drop(dialog);
            match outcome {
                // Drawn again once the text box has had the key: the button follows the name.
                None => redraw_soon(window, app),
                Some(Outcome::Nothing) => {}
                Some(outcome) => from_queue(window, app, 0, Box::new(move || unsafe { act(outcome, window, app) })),
            }
            outcome.is_some()
        }
        Input::Drag(x, y) => {
            let Some(drag) = d.drag else { return false };
            let (x, y) = drag.to(x, y);
            d.form.pick(drag.part, x, y);
            drop(dialog);
            if !DRAWING_SOON.swap(true, Ordering::Relaxed) {
                from_queue(window, app, 0, Box::new(move || unsafe { DRAWING_SOON.store(false, Ordering::Relaxed); act(Outcome::Colour, window, app) }));
            }
            // gpui still gets it, as it does the press and the release.
            false
        }
        Input::Drop => { d.drag = None; false }
        Input::Wheel(_) | Input::RightPress(..) => false,
    }
}

// ------------------------------------------------------------------ drawing

/// Whether the root draw of `window` has the popup to draw.
pub fn draws_in(window: u64) -> bool { ACTIVE.load(Ordering::Relaxed) && lock(&DIALOG).as_ref().is_some_and(|d| d.window == window) }

/// Draws it over `screen`. True: draw the next frame too (a fade).
///
/// # Safety
/// From the root's draw of `window`, on Discord's UI thread.
pub unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) -> bool {
    use crate::question::fade_at;
    let ms = |since: Instant| since.elapsed().as_secs_f32() * 1000.0;
    // Reading them here also has gpui draw this again when what is typed changes.
    read_boxes(window, app);
    let (form, boxes, title, button, seen, still) = {
        let mut dialog = lock(&DIALOG);
        let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app) else { return false };
        let (seen, still) = d.going.map_or_else(|| fade_at(ms(d.since), false), |g| fade_at(ms(g), true));
        if d.going.is_some() && still { drop(dialog); gone(); return false; }
        if d.going.is_none() { d.form.follow(d.boxes.focused(window)); }
        (d.form.clone(), d.boxes, d.title, d.button, seen, still)
    };
    let height = if form.picker { overlay::key_window_height() } else { None };
    ui::add_div(screen, dialog(&form, &boxes, title, button, height, seen));
    !still
}

const NONE: ui::Color = ui::Color(0.0, 0.0, 0.0, 0.0);
const WHITE: ui::Color = ui::Color(0.0, 0.0, 1.0, 1.0);
const BLACK: ui::Color = ui::Color(0.0, 0.0, 0.0, 1.0);
const POPUP_BACK: ui::Color = ui::Color(0.0, 0.0, 0.1, 1.0);

// The card's rows, in pixels: the picker opens beside the custom button.
const TITLE: f32 = 28.0;
const UNDER_TITLE: f32 = 16.0;
const HEADING: f32 = 20.0;
/// Vencord's `Margins.bottom8`.
const HEADING_GAP: f32 = 8.0;
const FIELD: f32 = 40.0;
/// Vencord's `gap: 1.5em`.
const SECTION_GAP: f32 = 24.0;
const ACTIONS: f32 = 24.0 + 40.0;
// Discord's own swatches (`+0x9807140`, `+0x98e1a40`).
const SWATCH_SIZE: f32 = 20.0;
const SWATCH_GAP: f32 = 10.0;
const SWATCH_RADIUS: f32 = 8.0;
const CUSTOM_WIDTH: f32 = 66.0;
/// Two rows of swatches.
const COLOURS: f32 = 2.0 * SWATCH_SIZE + SWATCH_GAP;
/// Where the colours start, from the card's top.
const COLOURS_TOP: f32 = crate::question::PADDING + TITLE + UNDER_TITLE + HEADING + HEADING_GAP + FIELD + SECTION_GAP + HEADING + HEADING_GAP;
const CARD_HEIGHT: f32 = COLOURS_TOP + COLOURS + ACTIONS + crate::question::PADDING + 2.0;

// Discord's own picker (`+0x9c5bb40`), in the popover its folder settings give it.
const PICKER_WIDTH: f32 = 220.0;
const PICKER_PADDING: f32 = 16.0;
/// The square and the hue bar: how wide both are, and how tall each is.
const ACROSS: f32 = PICKER_WIDTH - 2.0 - 2.0 * PICKER_PADDING;
const SQUARE: f32 = 150.0;
const HUE: f32 = 8.0;
/// As tall as its knob, so that the knob can be grabbed.
const HUE_HIT: f32 = 16.0;
const PICKER_RADIUS: f32 = 3.0;
const PICKER_HEIGHT: f32 = 2.0 + 2.0 * PICKER_PADDING + SQUARE + 8.0 + HUE_HIT + 16.0 + FIELD;
const PICKER_GAP: f32 = 8.0;

/// Where the picker goes, from the card's top, in a window this tall: under the custom button,
/// over it where there is only room there, else as low as the window allows.
fn picker_top(window: Option<f32>) -> f32 {
    let under = COLOURS_TOP + COLOURS + PICKER_GAP;
    let Some(window) = window else { return under };
    let card = (window - CARD_HEIGHT) / 2.0;
    let last = window - PICKER_GAP - PICKER_HEIGHT - card;
    let over = COLOURS_TOP - PICKER_GAP - PICKER_HEIGHT;
    if under <= last { under } else if card + over >= PICKER_GAP { over } else { last.max(PICKER_GAP - card) }
}

unsafe fn space(parent: &mut ui::Div, height: f32) {
    let mut s = ui::div();
    ui::style(&mut s).size(1.0, height);
    ui::add_div(parent, s);
}

unsafe fn heading(parent: &mut ui::Div, text: &'static str, inside: f32) {
    let mut head = ui::div();
    ui::style(&mut head).flex_row().center().size(inside, HEADING).medium().text_size(16.0);
    ui::add_text(&mut head, text);
    ui::add_div(parent, head);
    space(parent, HEADING_GAP);
}

/// One of Discord's text boxes, in a place as tall as Vinny counts on.
unsafe fn field(parent: &mut ui::Div, input: &ui::Entity, width: f32) {
    let mut place = ui::div();
    ui::style(&mut place).flex_column().justify_center().size(width, FIELD);
    ui::add_field(&mut place, input, "");
    ui::add_div(parent, place);
}

/// A swatch, with the check mark if it is the chosen one.
pub(crate) unsafe fn swatch(action: u64, rgb: u32, width: f32, height: f32, check: Option<f32>, ring: ui::Color) -> ui::Div {
    let mut b = pressable(action);
    ui::style(&mut b).flex_row().center().justify_center().size(width, height).radius(SWATCH_RADIUS).background(colour(rgb)).border(2.0, ring);
    if let Some(size) = check { ui::add_icon(&mut b, "icons/CheckmarkLarge.svg", size, if white_on(rgb) { WHITE } else { BLACK }); }
    b
}

unsafe fn dialog(form: &Form, boxes: &Boxes, title: &'static str, button: &'static str, window_height: Option<f32>, seen: f32) -> ui::Div {
    use crate::question::{line, brand, outline, PADDING, surface, RISE, scrim, ink, WIDTH};
    let inside = WIDTH - 2.0 - 2.0 * PADDING;
    let focus = themed("border-focus", brand());
    let ring = |stop: Stop| if form.ring && form.stop == stop { focus } else { NONE };
    let mut shade = pressable(AROUND);
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim()).opacity(seen).padding_top((1.0 - seen) * 2.0 * RISE);
    let mut card = pressable(CARD);
    ui::style(&mut card).flex_column().width(WIDTH).padding(PADDING).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());

    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().size(inside, TITLE);
    line(&mut top, title, |s| { s.bold().text_size(20.0); });
    let mut cross = pressable(CLOSE);
    ui::style(&mut cross).size(24.0, 24.0).flex_row().center().justify_center().radius(4.0).border(1.0, ring(Stop::Close));
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);
    space(&mut card, UNDER_TITLE);

    heading(&mut card, "Name", inside);
    field(&mut card, &boxes.inputs[TextBox::Name as usize], inside);
    space(&mut card, SECTION_GAP);

    heading(&mut card, "Color", inside);
    let selected = form.selected();
    let mut colours = ui::div();
    ui::style(&mut colours).flex_row().size(inside, COLOURS).gap(SWATCH_GAP);
    let mut custom = swatch(CUSTOM, form.colour, CUSTOM_WIDTH, COLOURS, selected.is_none().then_some(26.0), ring(Stop::Custom));
    let mut pencil = ui::div();
    // Within the ring's border.
    ui::style(&mut pencil).absolute().top(2.0).right(2.0).size(14.0, 14.0);
    ui::add_icon(&mut pencil, "icons/Pencil.svg", 14.0, if white_on(form.colour) { WHITE } else { BLACK });
    ui::add_div(&mut custom, pencil);
    ui::add_div(&mut colours, custom);
    let mut rows = ui::column(SWATCH_GAP);
    for (r, ten) in SWATCHES.chunks(10).enumerate() {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().gap(SWATCH_GAP);
        for (c, &rgb) in ten.iter().enumerate() {
            let i = r * 10 + c;
            ui::add_div(&mut row, swatch(SWATCH | i as u64, rgb, SWATCH_SIZE, SWATCH_SIZE, (selected == Some(i)).then_some(16.0), ring(Stop::Swatch(i))));
        }
        ui::add_div(&mut rows, row);
    }
    ui::add_div(&mut colours, rows);
    ui::add_div(&mut card, colours);

    let mut actions = ui::column(0.0);
    ui::style(&mut actions).width(inside).padding_top(24.0);
    let mut around = ui::column(0.0);
    ui::style(&mut around).width(inside).radius(9.0).border(1.0, ring(Stop::Save));
    // Discord's own disabled look isn't known: half seen, and a press does nothing.
    if !form.can_save() { ui::style(&mut around).opacity(0.5); }
    ui::add_button(&mut around, ui::button("vinny-category-save", button, SAVE));
    ui::add_div(&mut actions, around);
    ui::add_div(&mut card, actions);

    // Last, so that it is over the rest.
    if form.picker { ui::add_div(&mut card, picker(form, boxes, picker_top(window_height))); }
    ui::add_div(&mut shade, card);
    shade
}

/// The custom colour picker: the square, the hue bar and the hex code.
unsafe fn picker(form: &Form, boxes: &Boxes, top: f32) -> ui::Div {
    use crate::question::{outline, PADDING, ink};
    let mut popup = pressable(PICKER);
    ui::style(&mut popup).absolute().left(PADDING).top(top).flex_column().size(PICKER_WIDTH, PICKER_HEIGHT).padding(PICKER_PADDING).radius(8.0)
        .border(1.0, themed("border-subtle", outline())).background(themed("background-surface-higher", POPUP_BACK)).text_color(themed("text-default", ink()));

    let hue = |x: f32| ui::Color(x, 1.0, 0.5, 1.0);
    let mut square = pressable(PICK_SQUARE);
    // White to the hue across, and black over that from the top down.
    ui::style(&mut square).size(ACROSS, SQUARE).radius(PICKER_RADIUS).gradient(90.0, WHITE, hue(form.hsv.h));
    let mut dark = ui::div();
    ui::style(&mut dark).cover().radius(PICKER_RADIUS).gradient(180.0, NONE, BLACK);
    ui::add_div(&mut square, dark);
    let mut knob = ui::div();
    ui::style(&mut knob).absolute().left(form.hsv.s * ACROSS - 4.5).top((1.0 - form.hsv.v) * SQUARE - 4.5).size(9.0, 9.0).radius(4.5).border(1.0, ui::Color(0.0, 0.0, 0.0, 0.4));
    let mut inner = ui::div();
    ui::style(&mut inner).size(7.0, 7.0).radius(3.5).border(1.5, WHITE);
    ui::add_div(&mut knob, inner);
    ui::add_div(&mut square, knob);
    ui::add_div(&mut popup, square);
    space(&mut popup, 8.0);

    let mut bar = pressable(PICK_HUE);
    ui::style(&mut bar).size(ACROSS, HUE_HIT);
    let edge = (HUE_HIT - HUE) / 2.0;
    // Both ends are red. A gradient has two colours, so there are six, and a red bar under them
    // has the round corners.
    let mut under = ui::div();
    ui::style(&mut under).absolute().left(0.0).top(edge).size(ACROSS, HUE).radius(PICKER_RADIUS).background(hue(0.0));
    ui::add_div(&mut bar, under);
    for (from, to) in hue_parts() {
        let mut part = ui::div();
        ui::style(&mut part).absolute().left(from).top(edge).size(to - from, HUE).gradient(90.0, hue(from / ACROSS), hue(to / ACROSS));
        ui::add_div(&mut bar, part);
    }
    let mut knob = ui::div();
    ui::style(&mut knob).absolute().left(form.hsv.h * ACROSS - 4.0).top(0.0).size(8.0, HUE_HIT).radius(PICKER_RADIUS).background(WHITE).border(1.0, ui::Color(0.0, 0.0, 0.0, 0.4));
    ui::add_div(&mut bar, knob);
    ui::add_div(&mut popup, bar);
    space(&mut popup, 16.0);

    field(&mut popup, &boxes.inputs[TextBox::Hex as usize], ACROSS);
    popup
}

/// The six stretches of the hue bar between its pure colours, within the bar's round corners.
fn hue_parts() -> [(f32, f32); 6] {
    std::array::from_fn(|i| {
        let at = |i: usize| (i as f32 * ACROSS / 6.0).clamp(PICKER_RADIUS, ACROSS - PICKER_RADIUS);
        (at(i), at(i + 1))
    })
}

// ------------------------------------------------------------------ install

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match ALL.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(r) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)),
        None => Ok(()),
    }
}

/// Finds what the popup calls, if this is the build Vinny knows. It hooks nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::question::can_ask() { return Err("Vinny can't draw over the window on this build".into()); }
    check(m)?;
    FOCUS_AT.store(m.text_base + slide + FOCUS.0, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> Form { Form::new(Draft { name: "Pin Category 1".into(), colour: DEFAULT_COLOUR }) }
    const TAB: Key = Key::Tab { back: false };
    const ON_NAME: Option<TextBox> = Some(TextBox::Name);
    const ON_HEX: Option<TextBox> = Some(TextBox::Hex);

    #[test]
    fn its_presses_are_its_own() {
        for a in [CLOSE, AROUND, CARD, CUSTOM, SWATCH | 19, SAVE, PICKER, PICK_SQUARE, PICK_HUE] {
            assert!(owns(a));
            assert!(!crate::question::owns(a) && !crate::drive_upload::owns(a) && !crate::timestamp_picker::owns(a) && !crate::translate_dialog::owns(a) && !crate::server_list::owns(a));
            assert!(!crate::who_reacted::owns(a) && !crate::hidden_page::owns(a));
        }
        for a in [0, 4, crate::composer::SILENT_TOGGLE, 0x5155_4553_0000_0001, 0x4452_4956_0000_0001, 0x5449_4d45_0011_0000, 0x5452_414e_0001_0000, 1 << 56] { assert!(!owns(a)); }
    }

    #[test]
    fn hex_codes_are_read_and_written() {
        assert_eq!(hex(DEFAULT_COLOUR), "#99AAB5");
        assert_eq!((hex(0), hex(0xff)), ("#000000".into(), "#0000FF".into()));
        for t in ["#99AAB5", "99aab5", " #99aAb5 "] { assert_eq!(parse(t), Some(DEFAULT_COLOUR), "{t}"); }
        for t in ["", "#", "#99AAB", "#99AAB55", "##9AAB5", "+99AAB", "-99AAB", "#99AAG5", "#99 AB5", "ééé"] { assert_eq!(parse(t), None, "{t}"); }
        for c in SWATCHES { assert_eq!(parse(&hex(c)), Some(c)); }
    }

    #[test]
    fn colours_go_to_hsv_and_back() {
        let steps = [0u32, 1, 17, 64, 127, 128, 200, 254, 255];
        for r in steps { for g in steps { for b in steps {
            let rgb = r << 16 | g << 8 | b;
            assert_eq!(Hsv::from_rgb(rgb).to_rgb(), rgb, "{rgb:06x}");
        } } }
        for c in SWATCHES.into_iter().chain([DEFAULT_COLOUR]) { assert_eq!(Hsv::from_rgb(c).to_rgb(), c); }
        assert_eq!(Hsv::from_rgb(0xff0000), Hsv { h: 0.0, s: 1.0, v: 1.0 });
        assert_eq!(Hsv::from_rgb(0xffffff), Hsv { h: 0.0, s: 0.0, v: 1.0 });
        assert_eq!(Hsv { h: 1.0, s: 1.0, v: 1.0 }.to_rgb(), 0xff0000, "both ends of the bar are red");
    }

    #[test]
    fn the_square_and_the_bar_are_picked_from() {
        let mut f = form();
        f.set_colour(0x0000ff);
        f.pick(Part::Square, 0.0, 0.0);
        assert_eq!(f.colour, 0xffffff, "top left");
        f.pick(Part::Square, ACROSS, 0.0);
        assert_eq!(f.colour, 0x0000ff, "top right: white didn't lose the hue");
        f.pick(Part::Square, 50.0, SQUARE + 40.0);
        assert_eq!(f.colour, 0, "past the bottom");
        f.pick(Part::Hue, -9.0, 0.0);
        assert_eq!(f.colour, 0, "black in any hue");
        f.pick(Part::Square, ACROSS + 500.0, -3.0);
        assert_eq!(f.colour, 0xff0000, "past the corner, in the hue picked meanwhile");
        f.pick(Part::Hue, ACROSS / 3.0, 5.0);
        assert_eq!(f.colour, 0x00ff00);
        // AppKit counts up, the square counts down.
        let drag = Drag { part: Part::Square, from: (10.0, 20.0), at: (300.0, 400.0) };
        assert_eq!((drag.to(300.0, 400.0), drag.to(305.0, 390.0)), ((10.0, 20.0), (15.0, 30.0)));
    }

    #[test]
    fn the_hue_bar_has_no_gaps() {
        let parts = hue_parts();
        assert_eq!((parts[0].0, parts[5].1), (PICKER_RADIUS, ACROSS - PICKER_RADIUS));
        for w in parts.windows(2) { assert_eq!(w[0].1, w[1].0); }
        assert!(parts.iter().all(|p| p.1 > p.0));
    }

    #[test]
    fn a_press_is_found_in_its_box() {
        let hitbox = |w: f32, h: f32| { let mut b = vec![0u8; 8]; for v in [100f32, 200.0, w, h] { b.extend(v.to_le_bytes()); } b };
        let event: Vec<u8> = [110f32, 260.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let at = |part, b: &[u8]| place_in(part, event.as_ptr() as u64, b.as_ptr() as u64);
        assert_eq!(at(Part::Square, &hitbox(ACROSS, SQUARE)), Some((10.0, 60.0)));
        assert_eq!(at(Part::Hue, &hitbox(ACROSS, SQUARE)), None, "another box's size");
        assert_eq!(at(Part::Hue, &hitbox(ACROSS, HUE_HIT)), None, "not in the box at all");
    }

    #[test]
    fn the_chosen_swatch_is_checked() {
        let mut f = form();
        assert_eq!(f.selected(), None, "the default colour is the custom button's");
        for (i, c) in SWATCHES.into_iter().enumerate() {
            assert_eq!(f.press(SWATCH | i as u64), Outcome::Colour);
            assert_eq!((f.colour, f.selected()), (c, Some(i)));
        }
        assert_eq!(f.press(SWATCH | 20), Outcome::Nothing);
        f.read(f.name.clone(), "#1ABC9C".into());
        assert_eq!(f.selected(), Some(0), "typed");
        assert!(white_on(0) && white_on(SWATCHES[0]) && !white_on(0xffffff));
    }

    #[test]
    fn the_button_follows_the_name() {
        let mut f = form();
        assert!(f.can_save() && f.stops().contains(&Stop::Save));
        f.read(String::new(), f.hex.clone());
        assert!(!f.can_save() && !f.stops().contains(&Stop::Save));
        assert_eq!(f.draft(), None, "Enter on an empty name saves nothing");
        f.read(" ".into(), f.hex.clone());
        assert_eq!(f.draft(), Some(Draft { name: " ".into(), colour: DEFAULT_COLOUR }));
    }

    #[test]
    fn typing_a_hex_code_sets_the_colour_once() {
        let mut f = form();
        let name = || "a".to_string();
        f.read(name(), "#FF00".into());
        assert_eq!((f.colour, f.hex.as_str()), (DEFAULT_COLOUR, "#FF00"), "not a code yet");
        f.read(name(), "#FF0000".into());
        assert_eq!(f.colour, 0xff0000);
        // The box still has the old code until it is filled again: it doesn't win over the swatch.
        f.press(SWATCH | 1);
        f.read(name(), "#FF0000".into());
        assert_eq!(f.colour, SWATCHES[1]);
    }

    #[test]
    fn enter_saves_from_the_name() {
        let mut f = form();
        assert_eq!(f.key(Key::Enter, ON_NAME), Some(Outcome::Save));
        assert_eq!(f.press(SAVE), Outcome::Save);
        f.press(CUSTOM);
        assert_eq!(f.key(Key::Enter, ON_HEX), Some(Outcome::Nothing), "not from the hex box");
    }

    #[test]
    fn the_text_boxes_get_their_keys_and_nothing_gets_past() {
        let mut f = form();
        let theirs = [Key::Char('a'), Key::Space, Key::Left, Key::Right, Key::Erase, Key::Edit(None)];
        for k in theirs { assert_eq!(f.key(k, ON_NAME), None, "{k:?}"); }
        for k in [Key::Up, Key::Down, Key::PageUp, Key::PageDown, Key::OpenCalendar, Key::Other] { assert_eq!(f.key(k, ON_NAME), Some(Outcome::Nothing), "{k:?}"); }
        // Nothing of the popup's has the keyboard: nothing is typed in the chat behind.
        for k in [Key::Char('a'), Key::Left, Key::Erase, Key::Edit(None)] { for b in [None, Some(TextBox::Nowhere)] { assert_eq!(f.key(k, b), Some(Outcome::Nothing), "{k:?}"); } }
        assert_eq!(f.key(Key::Char('a'), ON_HEX), Some(Outcome::Nothing), "the picker is closed");
        assert_eq!(f.key(Key::Enter, None), Some(Outcome::Focus(TextBox::Name)), "and Enter takes it back");
    }

    #[test]
    fn everything_cancels() {
        let mut f = form();
        assert_eq!(f.key(Key::Escape, ON_NAME), Some(Outcome::Close));
        assert_eq!((f.press(CLOSE), f.press(AROUND), f.press(CARD), f.press(PICKER)), (Outcome::Close, Outcome::Close, Outcome::Nothing, Outcome::Nothing));
        // The picker goes first.
        for close in [CARD, AROUND, CUSTOM] {
            assert_eq!((f.press(CUSTOM), f.picker), (Outcome::Focus(TextBox::Hex), true));
            assert_eq!((f.press(close), f.picker, f.stop), (Outcome::Focus(TextBox::Nowhere), false, Stop::Custom));
        }
        f.press(CUSTOM);
        assert_eq!((f.key(Key::Escape, ON_HEX), f.picker), (Some(Outcome::Focus(TextBox::Nowhere)), false));
        assert_eq!(f.key(Key::Escape, Some(TextBox::Nowhere)), Some(Outcome::Close));
        f.press(CUSTOM);
        assert_eq!((f.press(SWATCH | 3), f.picker), (Outcome::Colour, false));
        f.press(CUSTOM);
        assert_eq!((f.press(CLOSE), f.picker), (Outcome::Close, true));
        f.follow(ON_NAME);
        assert_eq!((f.picker, f.stop), (false, Stop::Name), "the name was clicked");
    }

    #[test]
    fn the_keyboard_reaches_everything() {
        let mut f = form();
        assert_eq!((f.key(TAB, ON_NAME), f.stop), (Some(Outcome::Focus(TextBox::Nowhere)), Stop::Custom));
        assert_eq!((f.key(Key::Space, Some(TextBox::Nowhere)), f.stop), (Some(Outcome::Focus(TextBox::Hex)), Stop::Hex));
        for i in 0..SWATCHES.len() { assert_eq!((f.key(TAB, if i == 0 { ON_HEX } else { Some(TextBox::Nowhere) }), f.stop), (Some(Outcome::Focus(TextBox::Nowhere)), Stop::Swatch(i))); }
        assert_eq!((f.key(Key::Enter, Some(TextBox::Nowhere)), f.colour), (Some(Outcome::Colour), SWATCHES[19]));
        f.key(TAB, Some(TextBox::Nowhere));
        assert_eq!((f.stop, f.key(Key::Enter, Some(TextBox::Nowhere))), (Stop::Save, Some(Outcome::Save)));
        f.key(TAB, Some(TextBox::Nowhere));
        assert_eq!((f.stop, f.key(Key::Space, Some(TextBox::Nowhere))), (Stop::Close, Some(Outcome::Close)));
        assert_eq!((f.key(TAB, Some(TextBox::Nowhere)), f.stop), (Some(Outcome::Focus(TextBox::Name)), Stop::Name));
        assert_eq!((f.key(Key::Tab { back: true }, ON_NAME), f.stop), (Some(Outcome::Focus(TextBox::Nowhere)), Stop::Close));
    }

    #[test]
    fn the_picker_stays_in_the_window() {
        assert_eq!(picker_top(None), COLOURS_TOP + COLOURS + PICKER_GAP);
        assert_eq!(picker_top(Some(1000.0)), picker_top(None));
        for h in 300..1200 {
            let h = h as f32;
            let top = (h - CARD_HEIGHT) / 2.0 + picker_top(Some(h));
            assert!(top >= PICKER_GAP - 0.01 && top + PICKER_HEIGHT <= h - PICKER_GAP + 0.01, "{h}");
        }
        // The swatches fit beside the custom button.
        assert!(CUSTOM_WIDTH + 10.0 * (SWATCH_SIZE + SWATCH_GAP) <= crate::question::WIDTH - 2.0 - 2.0 * crate::question::PADDING);
    }

    /// The addresses are this build's: each range hashes as written, on the frozen Discord.
    #[test]
    #[ignore = "reads the frozen Discord"]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        check(&m).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        assert_eq!(at(0xa12e198), 0x9104_8001, "add x1, x0, #0x120 (the box's handle)");
        assert_eq!(at(0xaa13078), 0x9140_1017, "add x23, x0, #4, lsl #12 (the window)");
        assert_eq!(at(0xaa13090), 0x2940_6438, "ldp w24, w25, [x1] (all that is read of the handle)");
        assert_eq!(at(0xaa13184), 0xb903_4af8, "str w24, [x23, #0x348] (what has the keyboard)");
        assert_eq!(at(0xaa13188), 0xb903_4ef9, "str w25, [x23, #0x34c]");
        assert_eq!(at(0xab7eda4), 0x9100_6009, "add x9, x0, #0x18 (a gradient's angle)");
        assert_eq!(at(0xab7eda8), 0x9100_700a, "add x10, x0, #0x1c (its first colour)");
        assert_eq!(at(0xab7edac), 0x9100_c00b, "add x11, x0, #0x30 (its second)");
        assert_eq!(at(0xa9eecd8), 0x9100_2260, "add x0, x19, #0x8 (a hitbox's place and size)");
        assert_eq!(at(0xa9eecdc), 0x9100_6261, "add x1, x19, #0x18 (its mask)");
        assert_eq!(at(0xa9d19f4), 0x2d41_4004, "ldp s4, s16, [x0, #0x8] (the size after the place)");
    }
}
