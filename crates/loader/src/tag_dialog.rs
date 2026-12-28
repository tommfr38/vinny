//! CustomCommands' "Create New Tag" / "Edit Tag" popup (Vencord's `CreateTagModal.tsx`) and the
//! list of tags in the plugin's settings (`SettingsTagList.tsx`).
//!
//! Drawn over the window by the root's draw, with Discord's own text boxes and the keys of
//! `category_dialog.rs`.
//!
//! shortcut: the response box is one line (Discord's box for a text); `\n` is a line break, as
//! Vencord's tags read it. The box in Vencord grows over several lines.

#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use crate::category_dialog::{focus, FOCUSED, HANDLE};
use crate::custom_commands as tags;
use crate::overlay::{self, from_queue, lock, pressable, redraw_soon, stop_input, word, Input, Key};
use crate::ui;

const EXAMPLE: &str = "Hello {{user}}! I am feeling {{mood = great}}.";

#[derive(Clone, Copy)]
struct Boxes { inputs: [ui::Entity; 2], ids: [u64; 2], nowhere: (ui::Entity, u64) }

struct Dialog { window: u64, app: u64, ns_window: isize, boxes: Boxes, old: String, name: String, message: String, guide: bool, before: u64, over_settings: bool }

static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
const NAME: &str = "tag dialog";

/// The boxes of an `NSWindow`, made once: a box is never freed.
unsafe fn boxes_of(ns_window: isize, window: u64, app: u64) -> Option<Boxes> {
    static KEPT: Mutex<Vec<(isize, Boxes)>> = Mutex::new(Vec::new());
    if let Some(b) = lock(&KEPT).iter().find(|k| k.0 == ns_window) { return Some(b.1); }
    let inputs: [ui::Entity; 3] = std::array::from_fn(|_| ui::new_input(app, window));
    let mut ids = [0; 3];
    for (id, input) in ids.iter_mut().zip(&inputs) { *id = word(ui::field_state(input, app)? + HANDLE).filter(|&i| i as u32 != 0)?; }
    let boxes = Boxes { inputs: [inputs[0], inputs[1]], ids: [ids[0], ids[1]], nowhere: (inputs[2], ids[2]) };
    lock(&KEPT).push((ns_window, boxes));
    Some(boxes)
}

/// Opens the popup, to edit the tag `old` or (empty) to make one. From any thread.
pub(crate) fn open(window: u64, app: u64, old: String) {
    from_queue(window, app, 0, Box::new(move || unsafe { begin(window, app, old) }));
}

unsafe fn begin(window: u64, app: u64, old: String) {
    let say = |why: &str| crate::log(&format!("tag dialog: {why}"));
    if !crate::category_dialog::ready() || !crate::question::knows(window, app) { return say("not opened: Vinny can't draw over this window"); }
    let ns_window = overlay::key_window_number();
    if ns_window == 0 { return say("not opened: no Discord window has the keyboard"); }
    let Some(boxes) = boxes_of(ns_window, window, app) else { return say("not opened: Discord's text boxes aren't as Vinny knows them") };
    let message = tags::tags().into_iter().find(|t| t.0 == old).map(|t| t.1).unwrap_or_default();
    if !(ui::set_field_text(&boxes.inputs[0], app, window, &old) && ui::set_field_text(&boxes.inputs[1], app, window, &message)) {
        return say("not opened: Discord's text boxes couldn't be filled");
    }
    let before = word(window + FOCUSED).unwrap_or(0);
    *lock(&DIALOG) = Some(Dialog { window, app, ns_window, boxes, name: old.clone(), old, message, guide: false, before, over_settings: crate::settings_page::popup_is_open() });
    ACTIVE.store(true, Ordering::Relaxed);
    focus(boxes.ids[0], window, app);
    overlay::take_input(NAME, false, taken);
    crate::question::redraw(window, app);
}

unsafe fn close(window: u64, app: u64) {
    let Some(d) = lock(&DIALOG).take_if(|d| d.window == window) else { return };
    ACTIVE.store(false, Ordering::Relaxed);
    stop_input(NAME);
    let now = word(window + FOCUSED);
    if d.boxes.ids.iter().any(|&i| Some(i) == now) {
        focus(if d.before as u32 != 0 { d.before } else { d.boxes.nowhere.1 }, window, app);
    }
}

fn read_boxes(window: u64, app: u64) {
    let Some(boxes) = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app).map(|d| d.boxes) else { return };
    // Read without the lock: these are Discord's functions.
    let [name, message] = unsafe { boxes.inputs.map(|i| ui::field_text(&i, app)) };
    if let Some(d) = lock(&DIALOG).as_mut().filter(|d| d.window == window) { (d.name, d.message) = (name, message); }
}

/// Vencord's notice under the boxes, and whether the button can be pressed.
fn notice(old: &str, name: &str, message: &str, taken: impl Fn(&str) -> bool) -> (Option<String>, bool) {
    let reserved = tags::arguments(message).iter().any(|a| a.0 == "ephemeral");
    let text = if reserved {
        Some("The argument name \"ephemeral\" is reserved and cannot be used.".into())
    } else {
        (name != old && taken(name)).then(|| format!("A tag with the name \"{name}\" already exists and will be overwritten."))
    };
    (text, !name.is_empty() && !message.is_empty() && !reserved)
}

fn exists(name: &str) -> bool { tags::tags().iter().any(|t| t.0 == name) }

unsafe fn confirm(window: u64, app: u64) {
    read_boxes(window, app);
    let Some((old, name, message)) = lock(&DIALOG).as_ref().filter(|d| d.window == window).map(|d| (d.old.clone(), d.name.clone(), d.message.clone())) else { return };
    if !notice(&old, &name, &message, exists).1 { return; }
    if !tags::put(&old, &name, &message) { return; }
    close(window, app);
}

/// Enter, Escape and Tab; the boxes have the rest.
fn taken(window: isize, input: Input) -> bool {
    let composing = overlay::composing();
    let Some((win, app, boxes)) = lock(&DIALOG).as_ref().filter(|d| d.ns_window == window && window != 0).map(|d| (d.window, d.app, d.boxes)) else { return false };
    let Input::Key { key, repeat } = input else { return false };
    if crate::question::is_open_in(win) || composing { return false; }
    let work: Box<dyn FnOnce() + Send> = match key {
        Key::Enter | Key::Escape if repeat => return true,
        Key::Enter => Box::new(move || unsafe { confirm(win, app); crate::question::redraw(win, app) }),
        Key::Escape => Box::new(move || unsafe { close(win, app); crate::question::redraw(win, app) }),
        Key::Tab { .. } => Box::new(move || unsafe {
            let next = if word(win + FOCUSED) == Some(boxes.ids[0]) { 1 } else { 0 };
            focus(boxes.ids[next], win, app);
            crate::question::redraw(win, app);
        }),
        // Drawn again once the box has had the key: the button and the arguments follow the text.
        _ => { redraw_soon(win, app); return false; }
    };
    from_queue(win, app, 0, work);
    true
}

// ------------------------------------------------------------------ presses

const TAG: u64 = 0x5441_4753_0000_0000;
const CLOSE: u64 = TAG | 0x1_0000;
const AROUND: u64 = TAG | 0x2_0000;
const CARD: u64 = TAG | 0x3_0000;
const GUIDE: u64 = TAG | 0x4_0000;
const CONFIRM: u64 = TAG | 0x5_0000;
const NEW: u64 = TAG | 0x6_0000;
/// Plus the tag's place in the list.
const EDIT: u64 = TAG | 0x7_0000;
const DELETE: u64 = TAG | 0x8_0000;

pub(crate) fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// A press or a button, with gpui's window and app.
pub(crate) fn clicked(action: u64, window: u64, app: u64) {
    let done = catch_unwind(AssertUnwindSafe(|| unsafe {
        let i = (action & 0xffff) as usize;
        match action & !0xffff {
            CLOSE | AROUND => close(window, app),
            CONFIRM => confirm(window, app),
            GUIDE => if let Some(d) = lock(&DIALOG).as_mut() { d.guide = !d.guide; },
            NEW => open(window, app, String::new()),
            EDIT => if let Some(t) = tags::tags().into_iter().nth(i) { open(window, app, t.0); },
            DELETE => if let Some(t) = tags::tags().into_iter().nth(i) { tags::remove(&t.0); },
            _ => return,
        }
        crate::question::redraw(window, app);
    }));
    if done.is_err() { crate::log("tag dialog: a press failed; nothing was done"); }
}

// ------------------------------------------------------------------ drawing

/// Whether the root draw of `window` has the popup to draw.
pub(crate) fn draws_in(window: u64) -> bool { open_in(window, false) }
/// Whether the settings screen of `window` has it to draw, over the plugin's popup.
pub(crate) fn draws_over_settings(window: u64) -> bool { open_in(window, true) }
fn open_in(window: u64, over_settings: bool) -> bool {
    ACTIVE.load(Ordering::Relaxed) && lock(&DIALOG).as_ref().is_some_and(|d| d.window == window && d.over_settings == over_settings)
}

/// The settings it was opened from aren't on screen any more: it goes too, or it would keep the
/// keyboard without being seen. From the settings screen's draw.
pub(crate) fn settings_gone(window: u64) {
    if !draws_over_settings(window) { return; }
    *lock(&DIALOG) = None;
    ACTIVE.store(false, Ordering::Relaxed);
    stop_input(NAME);
}

/// A line of text that wraps.
unsafe fn words(parent: &mut ui::Div, text: &str, width: f32, size: f32, colour: ui::Color) {
    let mut d = ui::div();
    ui::style(&mut d).width(width).text_size(size).text_color(colour);
    ui::add_text(&mut d, crate::settings_page::transient(text));
    ui::add_div(parent, d);
}

/// Draws it over `screen`.
///
/// # Safety
/// From the root's draw of `window`, on Discord's UI thread.
pub(crate) unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) {
    use crate::question::{line, brand, outline, PADDING, surface, scrim, ink, WIDTH};
    // Reading them here also has gpui draw this again when what is typed changes.
    read_boxes(window, app);
    let Some((boxes, old, name, message, guide)) = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app).map(|d| (d.boxes, d.old.clone(), d.name.clone(), d.message.clone(), d.guide)) else { return };
    let edit = !old.is_empty();
    let (warning, can) = notice(&old, &name, &message, exists);
    let inside = WIDTH - 2.0 - 2.0 * PADDING;
    let red = ui::Color(0.0, 0.8, 0.65, 1.0);

    let mut shade = pressable(AROUND);
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim());
    let mut card = pressable(CARD);
    ui::style(&mut card).flex_column().width(WIDTH).padding(PADDING).gap(12.0).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());

    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().width(inside);
    line(&mut top, if edit { "Edit Tag" } else { "Create New Tag" }, |s| { s.bold().text_size(20.0); });
    let mut cross = pressable(CLOSE);
    ui::style(&mut cross).size(24.0, 24.0).flex_row().center().justify_center();
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);
    words(&mut card, if edit { "Edit your custom command." } else { "Create a new tag which will be registered as a slash command." }, inside, 14.0, ink());

    for (title, i, placeholder) in [("Name", 0, "greet"), ("Response", 1, EXAMPLE)] {
        let mut section = ui::column(8.0);
        ui::style(&mut section).width(inside);
        line(&mut section, title, |s| { s.medium().text_size(16.0); });
        ui::add_field(&mut section, &boxes.inputs[i], placeholder);
        ui::add_div(&mut card, section);
    }

    let detected = tags::arguments(&message);
    if !detected.is_empty() {
        let mut section = ui::column(4.0);
        ui::style(&mut section).width(inside);
        line(&mut section, "Detected Arguments", |s| { s.medium().text_size(16.0); });
        for (arg, default) in detected.iter().take(12) {
            let default = default.as_ref().filter(|d| !d.is_empty()).map(|d| format!(" (default: {d})")).unwrap_or_default();
            words(&mut section, &format!("\u{2014} {arg}{default}"), inside, 14.0, ink());
        }
        ui::add_div(&mut card, section);
    }

    let mut head = pressable(GUIDE);
    ui::style(&mut head).flex_row().center().gap(8.0).width(inside);
    ui::add_icon(&mut head, "icons/CircleInformation.svg", 16.0, ink());
    line(&mut head, "View Arguments guide", |s| { s.text_size(14.0); });
    ui::add_div(&mut card, head);
    if guide {
        for text in [
            "Your response can include variables wrapped in double curly braces which will become command arguments, for example Hello {{user}}",
            "You can specify arguments with default values by using an equals sign, for example Hello {{user = pal}}",
            "Example Command response: Hello {{user}}! I am feeling {{mood = great}}.",
            "Example usage: /greet user:@Clyde",
            "Example output: Hello @Clyde! I am feeling great.",
        ] { words(&mut card, text, inside, 14.0, ink()); }
    }
    if let Some(warning) = warning { words(&mut card, &warning, inside, 14.0, red); }

    let mut actions = ui::div();
    ui::style(&mut actions).flex_row().center().gap(12.0).width(inside);
    let mut cancel = pressable(CLOSE);
    ui::style(&mut cancel).padding_sides(8.0, 16.0).radius(8.0).border(1.0, outline());
    line(&mut cancel, "Cancel", |s| { s.text_size(14.0); });
    ui::add_div(&mut actions, cancel);
    let mut around = ui::column(0.0);
    ui::style(&mut around).radius(9.0).background(brand());
    if !can { ui::style(&mut around).opacity(0.5); }
    ui::add_button(&mut around, ui::button("vinny-tag-confirm", if edit { "Save" } else { "Create" }, CONFIRM));
    ui::add_div(&mut actions, around);
    ui::add_div(&mut card, actions);

    ui::add_div(&mut shade, card);
    ui::add_div(screen, shade);
}

/// "Registered Tags" in the plugin's settings: each with edit and delete, then "Create Tag".
///
/// # Safety
/// From a draw, on Discord's UI thread.
pub(crate) unsafe fn settings_list() -> ui::Div {
    use crate::question::{line, outline};
    let mut block = ui::column(8.0);
    ui::style(&mut block).width_fraction(1.0);
    line(&mut block, "Registered Tags", |s| { s.medium().text_size(16.0); });
    // shortcut: 100 tags at most are listed; the rest are reached by `/tags`.
    for (i, (name, _)) in (0u64..).zip(tags::tags().into_iter().take(100)) {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().center().gap(8.0).width_fraction(1.0).padding_sides(8.0, 12.0).radius(8.0).border(1.0, outline());
        let mut words = ui::column(0.0);
        ui::style(&mut words).width_fraction(1.0);
        ui::add_text(&mut words, crate::settings_page::transient(&name));
        ui::add_div(&mut row, words);
        for (action, icon) in [(EDIT, "icons/Pencil.svg"), (DELETE, "icons/Trash.svg")] {
            let mut b = pressable(action | i);
            ui::style(&mut b).size(28.0, 28.0).flex_row().center().justify_center().radius(4.0).border(1.0, outline());
            ui::add_icon(&mut b, icon, 20.0, crate::question::ink());
            ui::add_div(&mut row, b);
        }
        ui::add_div(&mut block, row);
    }
    ui::add_button(&mut block, ui::button("vinny-tag-new", "Create Tag", NEW));
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_and_the_notice_are_vencords() {
        let taken = |n: &str| n == "hi";
        assert_eq!(notice("", "greet", "yo", taken), (None, true));
        assert_eq!(notice("", "", "yo", taken), (None, false));
        assert_eq!(notice("hi", "hi", "yo", taken), (None, true));
        assert!(notice("", "hi", "yo", taken).0.unwrap().contains("overwritten"));
        assert!(!notice("", "a", "{{ephemeral}}", taken).1);
        assert!(owns(CONFIRM) && owns(DELETE | 99) && !owns(0) && !crate::category_dialog::owns(NEW) && !crate::question::owns(NEW));
    }
}
