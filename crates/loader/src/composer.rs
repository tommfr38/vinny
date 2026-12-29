//! Vinny's buttons in the message bar, leftmost of the bar's: PreviewMessage's
//! eye, SendTimestamps' picker, SilentMessageToggle's bell, SilentTyping's on/off, then Translate's
//! ([`BUTTONS`], in Vencord's order).
//! Each is there only while its own plugin runs.
//!
//! How the bar is built (measured on stable 687742): the composer view (the one
//! function using "composer-send-fg") loops over the button kinds 0..6 and, for
//! each, asks a small lookup `(state, kind) -> Option<draw fn>` (its result's
//! second register is 0xff for none). It then calls the draw function as
//! `fn(x0..x7) -> Option<AnyElement>` (32 bytes, through x8).
//!
//! Vinny hooks the lookup: for kind 0 it hands back its own draw function,
//! which draws Vinny's buttons and then the original kind-0 button beside them.
//!
//! Stable 2.0.101652 and 2.0.101989 differ in two ways:
//! - The lookup gets a pointer to the kind, not the kind ([`passes_pointer`]).
//! - In an announcement channel the loop draws every kind but keeps only 1 and
//!   3. The button then goes with kind 1 instead ([`LOOPS`]).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::settings_page::Element;
use crate::ui;

/// The click action for the button (handled in settings_page::clicked).
pub const SILENT_TOGGLE: u64 = 0x7a11_0001;
/// SilentMessageToggle's, the same way.
pub const SILENT_MESSAGE_TOGGLE: u64 = 0x7a11_0002;

/// Which kind a chat pane is, in the pane: gpui's `ChatPaneView` of a Main (0), Thread (1, beside
/// its channel), Inline (2, a voice channel's chat), Call Popout (3) or Overlay (4), as Discord
/// itself names them (`KINDS[2]`). The pane's constructor stores its first argument there
/// (`+0x3be5a9c`), and the main pane's maker passes 0 (`+0x3884618`). Stable 2.0.102170;
/// `vault/Research/Translate Dialog.md`.
const PANE_KIND: u64 = 0x274a;
const MAIN: u8 = 0;
const KINDS: [(u64, u64, u64); 3] = [
    (0x3be50e8, 0x3be62b8, 0xbb4d2675e0420fa7),
    (0x3884520, 0x3884800, 0x59bc7be24d97e68b),
    (0x3cc328c, 0x3cc32b4, 0xb78992f91bb31385),
];
/// Whether this build has [`PANE_KIND`].
static KIND_KNOWN: AtomicBool = AtomicBool::new(false);

/// Vencord's `isMainChat`: the bar isn't a side panel's or a popout's.
fn is_main(pane: u64) -> bool {
    KIND_KNOWN.load(Ordering::Relaxed) && vinny_hook::inline::safe_read(pane + PANE_KIND, 1).is_some_and(|b| b[0] == MAIN)
}

static LOOKUP: AtomicU64 = AtomicU64::new(0);
/// Kind 0's and kind 1's own draw functions, from the latest lookup of each
/// (main thread only; 0: none).
static THEIRS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Whether this build's lookup gets a pointer to the kind.
static BY_POINTER: AtomicBool = AtomicBool::new(false);
/// Where the draw functions' second argument says "announcement channel", in
/// bytes (0: not known on this build).
static ANNOUNCEMENT_AT: AtomicUsize = AtomicUsize::new(0);

/// The button loop of each build whose announcement channels were read:
/// (start, end, FNV-1a), and where the draw functions' second argument has the
/// flag. 2.0.101652: the flag (`+0x518fce4`: the channel's type is 5) is stored
/// at `+0x522f074` in the struct passed at `+0x522f118`, 0x27 bytes in, and the
/// loop tests the same flag at `+0x522f144` before it keeps kinds 1 and 3 only.
/// 2.0.102170 is the same: flag from `+0x3c1b70c`, stored at `+0x3c9bb38`, struct
/// passed at `+0x3c9bbdc`, tested at `+0x3c9bc0c`.
const LOOPS: [((u64, u64, u64), usize); 2] = [
    ((0x522f050, 0x522f288, 0xcacb1849d9df8dab), 0x27),
    ((0x3c9bb14, 0x3c9bd4c, 0xb862785801033642), 0x27),
];

#[repr(C)]
struct Found { draw: u64, flag: u64 }

type Draw = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> Element;

/// Which button a lookup is for. `None`: the argument isn't what this build's
/// code passes, so nothing is changed.
unsafe fn kind_of(arg: u64, by_pointer: bool) -> Option<u8> {
    // A kind is a small number, and a pointer never is.
    match (by_pointer, arg >> 32 != 0) {
        (true, true) => Some(unsafe { *(arg as *const u8) }),
        (false, false) => Some(arg as u8),
        _ => None,
    }
}

unsafe extern "C-unwind" fn lookup(state: u64, kind: u64) -> Found { unsafe {
    let original: unsafe extern "C-unwind" fn(u64, u64) -> Found = std::mem::transmute(LOOKUP.load(Ordering::Relaxed));
    let which = kind_of(kind, BY_POINTER.load(Ordering::Relaxed));
    let found = original(state, kind);
    static SEEN: AtomicU64 = AtomicU64::new(0);
    if SEEN.fetch_add(1, Ordering::Relaxed) < 12 { crate::log(&format!("composer: lookup kind {which:?} -> {}, builders {}, shown {}", found.flag as u8, ui::enabled(), any_shown())); }
    let ours: Draw = match which {
        Some(0) => draw_first,
        Some(1) if ANNOUNCEMENT_AT.load(Ordering::Relaxed) != 0 => draw_second,
        _ => return found,
    };
    if !ui::enabled() || !any_shown() { return found; }
    let none = found.flag as u8 == 0xff;
    let i = which.unwrap_or(0);
    THEIRS[i as usize].store(if none { 0 } else { found.draw }, Ordering::Relaxed);
    Found { draw: ours as *const () as u64, flag: if none { i as u64 } else { found.flag } }
} }

/// One of Vinny's buttons: the plugin it belongs to, whether it is there now, and
/// its drawing (`None`: it can't work in this bar).
struct BarButton { plugin: &'static str, shown: fn() -> bool, draw: unsafe fn(&Bar) -> Option<ui::Div> }

/// What Discord gives the bar's own buttons: the chat pane, its window and its Context.
struct Bar { pane: u64, window: u64, cx: u64 }

/// Left to right. Vencord's order is the order its plugins start in: by name.
const BUTTONS: [BarButton; 5] = [
    // Vencord starts it first, so that it is leftmost.
    BarButton { plugin: "PreviewMessage", shown: preview_shown, draw: preview_button },
    BarButton { plugin: "SendTimestamps", shown: timestamps_shown, draw: timestamps_button },
    BarButton { plugin: "SilentMessageToggle", shown: bell_shown, draw: bell_button },
    BarButton { plugin: "SilentTyping", shown: button_shown, draw: silent_button },
    BarButton { plugin: "Translate", shown: translate_shown, draw: translate_button },
];

fn any_shown() -> bool { BUTTONS.iter().any(|b| (b.shown)()) }

/// Whether `plugin` has a button here (the bar is drawn again when it is switched).
pub fn has_button(plugin: &str) -> bool { BUTTONS.iter().any(|b| b.plugin == plugin) }

fn preview_shown() -> bool {
    KIND_KNOWN.load(Ordering::Relaxed) && crate::native::plugins().into_iter().any(|r| r.name == "PreviewMessage" && r.works && r.enabled)
}

fn timestamps_shown() -> bool {
    crate::timestamp_picker::ready() && crate::native::plugins().into_iter().any(|r| r.name == "SendTimestamps" && r.works && r.enabled)
}

fn translate_shown() -> bool { KIND_KNOWN.load(Ordering::Relaxed) && crate::translate_dialog::ready() && crate::translate_dialog::enabled() }

fn bell_shown() -> bool { KIND_KNOWN.load(Ordering::Relaxed) && crate::silent_message::enabled() }

fn silent_typing() -> Option<crate::native::PluginRow> {
    crate::native::plugins().into_iter().find(|r| r.name == "SilentTyping")
}
/// One of SilentTyping's on/off settings as saved (its default until changed).
fn setting(row: &crate::native::PluginRow, key: &str) -> Option<bool> {
    row.settings.iter().find(|s| s.key == key).and_then(|s| s.value)
}

/// The button is there while SilentTyping is on and its "Show the keyboard
/// button" setting is too.
fn button_shown() -> bool {
    silent_typing().is_some_and(|r| r.works && r.enabled && setting(&r, "showIcon") != Some(false))
}

/// Whether typing is hidden now: the plugin's "Is enabled", the button's state.
fn hiding() -> bool {
    silent_typing().is_some_and(|r| r.enabled && setting(&r, "isEnabled") != Some(false))
}

/// The composer view as it last drew: its window, App and entity id. Measured on
/// stable 687742: the view function gets the Window in x3 and its Context in x4,
/// which starts (&mut App, entity id, ..).
static VIEW_WINDOW: AtomicU64 = AtomicU64::new(0);
static VIEW_APP: AtomicU64 = AtomicU64::new(0);
static VIEW_ID: AtomicU64 = AtomicU64::new(0);

extern "C" fn view_drawn(_: u64, regs: *const [u64; 9]) {
    let regs = unsafe { &*regs };
    let Some(b) = vinny_hook::inline::safe_read(regs[4], 16) else { return };
    let app = u64::from_le_bytes(b[0..8].try_into().unwrap());
    let id = u64::from_le_bytes(b[8..16].try_into().unwrap());
    // An entity id: an odd version in the low half, a small slot above it.
    if id & 1 == 0 || id >> 48 != 0 || app == 0 { return; }
    VIEW_WINDOW.store(regs[3], Ordering::Relaxed);
    VIEW_APP.store(app, Ordering::Relaxed);
    VIEW_ID.store(id, Ordering::Relaxed);
    let pane = (regs[3], app, id);
    let mut panes = PANES.lock().unwrap_or_else(|e| e.into_inner());
    if panes.last() == Some(&pane) { return; }
    panes.retain(|p| p.2 != id);
    if panes.len() >= PANES_KEPT { panes.remove(0); }
    panes.push(pane);
}

/// The chats that drew a message box, by window, App and entity id, the latest last.
static PANES: std::sync::Mutex<Vec<(u64, u64, u64)>> = std::sync::Mutex::new(Vec::new());
const PANES_KEPT: usize = 64;

/// Something every chat shows changed: each is notified, soon. Discord writes a message box's
/// "Message @name" when its chat is made and when that is notified (`+0x3899f38`). Any thread.
pub fn panes_changed() {
    let panes = PANES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (window, app, id) in panes {
        // Only those still there.
        crate::overlay::from_queue(window, app, 0, Box::new(move || if unsafe { crate::question::entity(app, id) }.is_some() { crate::settings_page::notify_entity(app, id); }));
    }
}

/// Asks Discord to redraw the message bar, from a click with `args`.
pub fn redraw(args: [u64; 3]) {
    let (window, app, id) = (VIEW_WINDOW.load(Ordering::Relaxed), VIEW_APP.load(Ordering::Relaxed), VIEW_ID.load(Ordering::Relaxed));
    // Only with the window and App the click itself was given, so both are live.
    let ok = window != 0 && app != 0 && id != 0 && window != app && args.contains(&window) && args.contains(&app);
    if !ok {
        crate::log(&format!("composer: no redraw (window in click {:?}, app in click {:?})",
            args.iter().position(|&a| a != 0 && a == window), args.iter().position(|&a| a != 0 && a == app)));
        return;
    }
    // Marks the view changed; Discord draws it at the next screen refresh. (Its
    // "next frame" request may only be made while drawing: from a click it aborts.)
    if !crate::settings_page::notify_entity(app, id) { crate::log("composer: no redraw (not Discord's App)"); }
    // A thread beside its channel has a bar too: that one may have drawn last.
    unsafe { crate::overlay::redraw_bars(app) };
}

pub(crate) const GREY: ui::Color = ui::Color(0.0, 0.0, 0.72, 1.0);
const RED: ui::Color = ui::Color(0.0, 0.75, 0.6, 1.0);
/// Behind the button while the mouse is on it, when the theme has no colour for it.
pub(crate) const HOVER: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.1);
const TIP_BACK: ui::Color = ui::Color(0.0, 0.0, 0.1, 1.0);
const TIP_BORDER: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.08);
const TIP_TEXT: ui::Color = ui::Color(0.0, 0.0, 0.95, 1.0);

/// The button's group name: its tooltip shows while the mouse is on it.
const GROUP: &str = "vinny-silent-typing";

/// Discord's colour `name` in the theme it draws with now, else `fallback`.
pub(crate) fn themed(name: &str, fallback: ui::Color) -> ui::Color {
    crate::theme::colour(name).map_or(fallback, |c| {
        let h = crate::colours::Hsla::from_rgba(c);
        ui::Color(h.h, h.s, h.l, h.a)
    })
}

/// Whether the bar being drawn is an announcement channel's, from the draw
/// functions' second argument.
unsafe fn announcement(props: u64) -> bool {
    let at = ANNOUNCEMENT_AT.load(Ordering::Relaxed);
    at != 0 && unsafe { *((props as usize + at) as *const u8) } != 0
}

/// Kind 0: Vinny's buttons, then Discord's. In an announcement channel this one
/// is thrown away, so it stays Discord's own.
unsafe extern "C-unwind" fn draw_first(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64) -> Element { unsafe {
    let theirs = original_button(0, [a0, a1, a2, a3, a4, a5, a6, a7]);
    if announcement(a1) { theirs } else { with_buttons(theirs, &Bar { pane: a0, window: a2, cx: a3 }) }
} }

/// Kind 1: the first one an announcement channel keeps. Elsewhere it stays
/// Discord's own.
unsafe extern "C-unwind" fn draw_second(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64) -> Element { unsafe {
    let theirs = original_button(1, [a0, a1, a2, a3, a4, a5, a6, a7]);
    if announcement(a1) { with_buttons(theirs, &Bar { pane: a0, window: a2, cx: a3 }) } else { theirs }
} }

/// Discord's own button of that kind (first word 0: none).
unsafe fn original_button(kind: usize, a: [u64; 8]) -> Element {
    let at = THEIRS[kind].load(Ordering::Relaxed);
    if at == 0 { return Element([0; 4]); }
    unsafe { std::mem::transmute::<u64, Draw>(at)(a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]) }
}

/// Vinny's buttons, then `theirs`, in one row. Just `theirs` where none of Vinny's goes in this bar.
unsafe fn with_buttons(theirs: Element, bar: &Bar) -> Element { unsafe {
    let ours: Vec<ui::Div> = BUTTONS.iter().filter(|b| (b.shown)()).filter_map(|b| (b.draw)(bar)).collect();
    if ours.is_empty() { return theirs; }
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().gap(8.0);
    for button in ours { ui::add_div(&mut row, button); }
    if theirs.0[0] != 0 { ui::add_element(&mut row, theirs); }
    ui::finish(row)
} }

/// A button as Discord's are: 32 by 32, `inside` drawn in it, a tooltip to its left (`open`: also
/// without the mouse). Not above it: the bar cuts off what is drawn outside it.
pub(crate) unsafe fn bar_button(group: &'static str, tip: &'static str, open: bool, action: u64, inside: impl FnOnce(&mut ui::Div)) -> ui::Div { unsafe {
    let mut button = ui::div();
    ui::style(&mut button).flex_row().center().justify_center().size(32.0, 32.0).radius(8.0);
    inside(&mut button);
    if let Some(hover) = ui::hover_style(&mut button) { hover.background(themed("control-icon-only-background-hover", HOVER)); }
    if ui::group(&mut button, group) {
        tip_at(&mut button, group, |bubble| ui::add_text(bubble, tip), open, |over| { over.right(40.0).top(0.0).bottom(0.0).center(); });
    }
    ui::block_mouse(&mut button);
    ui::on_press(&mut button, action);
    button
} }

/// SilentTyping's: the keyboard, with a red line across while typing is hidden.
unsafe fn silent_button(_: &Bar) -> Option<ui::Div> { unsafe {
    let on = hiding();
    static SHOWN: AtomicU64 = AtomicU64::new(2);
    if SHOWN.swap(on as u64, Ordering::Relaxed) != on as u64 {
        crate::log(&format!("composer: drawing the button, SilentTyping {}", if on { "on" } else { "off" }));
    }
    Some(bar_button(GROUP, if on { "Disable Silent Typing" } else { "Enable Silent Typing" }, false, SILENT_TOGGLE, |button| {
        // Discord's bar icons: this colour, lighter while the mouse is on them.
        ui::add_icon_hovered(button, "icons/Keyboard.svg", 20.0, themed("interactive-icon-default", GREY),
            GROUP, themed("interactive-icon-hover", GREY));
        if on { red_line(button); }
    }))
} }

/// The red line across: Discord's slash, over the whole button.
unsafe fn red_line(button: &mut ui::Div) { unsafe {
    let mut line = ui::div();
    ui::style(&mut line).cover().flex_row().center().justify_center();
    ui::add_icon(&mut line, "icons/Slash.svg", 22.66, RED);
    ui::add_div(button, line);
} }

/// SilentMessageToggle's, in the main chat only: Discord's bell with a z, which is Vencord's icon
/// too, with a red line across while it is off.
unsafe fn bell_button(bar: &Bar) -> Option<ui::Div> { unsafe {
    if !is_main(bar.pane) { return None; }
    // Known to `redraw_bars_soon`, for when a message sent switches it off.
    crate::overlay::bar(bar.pane, bar.window, bar.cx)?;
    let on = crate::silent_message::drawn(crate::question::pane_channel(bar.pane)?);
    const NAME: &str = "vinny-silent-message";
    Some(bar_button(NAME, if on { "Disable Silent Message" } else { "Enable Silent Message" }, false, SILENT_MESSAGE_TOGGLE, |button| {
        // Vencord draws it at 20 px scaled by 1.2.
        ui::add_icon_hovered(button, "icons/BellZ.svg", 24.0, themed("interactive-icon-default", GREY), NAME, themed("interactive-icon-hover", GREY));
        if !on { red_line(button); }
    }))
} }

/// SendTimestamps': opens its picker for the chat this bar is in.
unsafe fn timestamps_button(bar: &Bar) -> Option<ui::Div> { unsafe {
    let action = crate::timestamp_picker::button_action(bar.pane, bar.window, bar.cx)?;
    const NAME: &str = "vinny-send-timestamps";
    Some(bar_button(NAME, "Insert Timestamp", false, action, |button| {
        let (colour, hover) = (themed("interactive-icon-default", GREY), themed("interactive-icon-hover", GREY));
        // The icon is 24 across, in the middle of the button's 32.
        let place = |(x, y, w, h): (f32, f32, f32, f32), part: &mut ui::Div| { ui::style(part).absolute().left(4.0 + x).bottom(4.0 + 24.0 - y - h).size(w, h); };
        let mut sheet = ui::div();
        place(SHEET, &mut sheet);
        ui::style(&mut sheet).radius(2.0).border(2.0, colour);
        if let Some(over) = ui::group_hover_style(&mut sheet, NAME) { over.border(2.0, hover); }
        ui::add_div(button, sheet);
        for (area, radius) in CALENDAR {
            let mut part = ui::div();
            place(area, &mut part);
            ui::style(&mut part).radius(radius).background(colour);
            if let Some(over) = ui::group_hover_style(&mut part, NAME) { over.background(hover); }
            ui::add_div(button, part);
        }
    }))
} }

/// PreviewMessage's eye, only while the box has text or files wait above it.
unsafe fn preview_button(bar: &Bar) -> Option<ui::Div> { unsafe {
    let app = crate::overlay::word(bar.cx)?;
    let words = vinny_hook::inline::safe_read(bar.cx, 40)?;
    let cx: [u64; 5] = std::array::from_fn(|i| u64::from_le_bytes(words[i * 8..i * 8 + 8].try_into().unwrap()));
    let typed = crate::drive_upload::box_text(bar.pane, app).is_some_and(|t| !t.is_empty());
    let waiting = || crate::question::pane_channel(bar.pane).and_then(|c| crate::drive_upload::tray(&cx, c)).is_some_and(|t| !t.1.is_empty());
    if !typed && !waiting() { return None; }
    let action = crate::preview_message::action(crate::overlay::bar(bar.pane, bar.window, bar.cx)?);
    const NAME: &str = "vinny-preview-message";
    Some(bar_button(NAME, "Preview Message", false, action, |button| {
        ui::add_icon_hovered(button, "icons/Eye.svg", 20.0 * 1.096, themed("interactive-icon-default", GREY), NAME, themed("interactive-icon-hover", GREY));
    }))
} }

/// Vencord's `--green-360`, Translate's colour while it translates what is sent.
const GREEN: ui::Color = ui::Color(145.0 / 360.0, 0.65, 0.394, 1.0);

/// Translate's, in the main chat only: opens its dialog; Shift+click or a right-click switches
/// Auto Translate.
unsafe fn translate_button(bar: &Bar) -> Option<ui::Div> { unsafe {
    if !is_main(bar.pane) { return None; }
    let action = crate::translate_dialog::button_action(bar.pane, bar.window, bar.cx)?;
    const NAME: &str = "vinny-translate";
    let told = crate::translate_dialog::tip_open();
    let (colour, hover) = if crate::translate_dialog::auto() { (GREEN, GREEN) }
        else { (themed("interactive-icon-default", GREY), themed("interactive-icon-hover", GREY)) };
    Some(bar_button(NAME, if told { "Auto Translate Enabled" } else { "Open Translate Modal" }, told, action, |button| {
        ui::add_icon_hovered(button, "icons/Language.svg", 20.0 * 1.085, colour, NAME, hover);
    }))
} }

/// Vencord's `SendTimestampIcon` as boxes (x, y, width, height), in its 24 by 24 view, which it
/// draws at 20 px scaled by 1.2: one unit is one pixel. Its path has only straight edges and
/// corners of 2: a sheet with an edge of 2, then (with their corners) its head, 5 tall, the two
/// rings and the day.
const SHEET: (f32, f32, f32, f32) = (3.0, 3.0, 18.0, 18.0);
const CALENDAR: [((f32, f32, f32, f32), f32); 4] = [
    ((3.0, 3.0, 18.0, 5.0), 2.0),
    ((6.0, 1.0, 2.0, 2.0), 0.0),
    ((16.0, 1.0, 2.0, 2.0), 0.0),
    ((7.0, 10.0, 5.0, 5.0), 0.0),
];

/// The tooltip over the button: hidden, and shown by gpui itself while the
/// mouse is on the button (a group hover style), so it needs no redraw. `open`: shown anyway.
pub(crate) unsafe fn add_tip(button: &mut ui::Div, group: &'static str, text: &'static str, open: bool) { unsafe {
    // Wider than the button on both sides, so the bubble centres over it.
    tip_at(button, group, |bubble| ui::add_text(bubble, text), open, |over| { over.left(-150.0).right(-150.0).bottom_fraction(1.0).justify_center().padding_bottom(8.0); });
} }

/// [`add_tip`] with what `fill` puts in it, where `place` puts it.
pub(crate) unsafe fn tip_at(button: &mut ui::Div, group: &'static str, fill: impl FnOnce(&mut ui::Div), open: bool, place: impl FnOnce(&ui::Style)) { unsafe {
    let mut over = ui::div();
    let Some(shown) = ui::group_hover_style(&mut over, group) else { return };
    shown.opacity(1.0);
    let style = ui::style(&mut over);
    style.absolute().flex_row().opacity(if open { 1.0 } else { 0.0 });
    place(&style);
    let mut bubble = ui::div();
    ui::style(&mut bubble).padding_sides(8.0, 12.0).radius(8.0)
        .background(themed("background-surface-higher", TIP_BACK))
        .border(1.0, themed("border-subtle", TIP_BORDER))
        .text_color(themed("text-default", TIP_TEXT)).text_size(14.0).medium().keep_size();
    fill(&mut bubble);
    ui::add_div(&mut over, bubble);
    ui::add_div(button, over);
} }

/// The click: SilentTyping's "Is enabled" switched, at once.
pub fn toggle(args: [u64; 3]) {
    // Only SilentTyping's "Is enabled": the plugin's own switch is left alone.
    let Some(on) = crate::native::toggle_named_setting("SilentTyping", "isEnabled") else { return };
    crate::log(&format!("composer: SilentTyping isEnabled {}", if on { "on" } else { "off" }));
    redraw(args);
}

/// The click on SilentMessageToggle's bell.
pub fn toggle_silent_message(args: [u64; 3]) {
    crate::log(&format!("composer: silent messages {}", if crate::silent_message::toggle() { "on" } else { "off" }));
    redraw(args);
}

/// Whether the code before a call (latest last) makes the second argument a
/// pointer: `add x1, <x1 or sp>, #n` is the last thing that sets it. 2.0.101652
/// has `add x1, sp, #0x1000; add x1, x1, #0x800`.
fn passes_pointer(before: &[u32]) -> bool {
    let sets_x1 = |w: u32| w & 0x1f == 1 && (
        w & 0x7f80_0000 == 0x1100_0000        // add w1/x1, _, #n
        || w & 0x7fe0_0000 == 0x2a00_0000     // mov w1/x1, _ (orr)
        || w & 0x7f80_0000 == 0x5280_0000     // mov w1/x1, #n
        || w & 0x7f80_0000 == 0x1200_0000     // and w1/x1, _, #n
        || w & 0x3fc0_0000 == 0x3940_0000     // ldr(b/h) w1/x1, [_, #n]
        || w & 0x3fe0_0c00 == 0x3860_0800);   // ldr(b/h) w1/x1, [_, _]
    before.iter().rev().find(|&&w| sets_x1(w)).is_some_and(|w| w & 0xff80_0000 == 0x9100_0000)
}

/// What [`find`] read in this build (addresses as linked).
struct Read { view: u64, lookup: u64, by_pointer: bool, announcement_at: usize }

/// Finds the composer view, its button lookup and how the lookup is called.
fn find(m: &vinny_hook::macho::MachO) -> Result<Read, String> {
    let refs = vinny_hook::locate::Refs::build(m);
    let views = refs.functions_using(m, b"composer-send-fg");
    let [view] = views[..] else { return Err(format!("{} functions use composer-send-fg", views.len())) };
    let text = m.section("__TEXT", "__text").ok_or("no code")?;
    let end = m.functions.get(m.functions.partition_point(|&x| x <= view)).copied().ok_or("no end")?;
    let word = |a: u64| {
        let o = (text.offset + a - text.addr) as usize;
        u32::from_le_bytes(m.data[o..o + 4].try_into().unwrap())
    };
    // `bl lookup` right before `bics wzr, wN, w1` (the "is it none" test).
    let mut found = vec![];
    let mut a = view;
    while a + 4 < end {
        let (w, next) = (word(a), word(a + 4));
        if w >> 26 == 0b100101 && next & 0xffff_fc1f == 0x6a21_001f {
            let off = (((w & 0x03ff_ffff) << 6) as i32 >> 6) as i64 * 4;
            let before: Vec<u32> = (1..=8).rev().map(|i| a - i * 4).filter(|&p| p >= view).map(word).collect();
            found.push(((a as i64 + off) as u64, passes_pointer(&before)));
        }
        a += 4;
    }
    let [(target, by_pointer)] = found[..] else { return Err(format!("{} button lookups in the composer", found.len())) };
    let announcement_at = LOOPS.iter().find(|(l, _)| by_pointer && crate::settings_menu::section_hash(m, *l) == Some(l.2)).map_or(0, |&(_, at)| at);
    Ok(Read { view, lookup: target, by_pointer, announcement_at })
}

/// Whether this build's chat panes have their kind at [`PANE_KIND`], and its bar's buttons get
/// the pane first (the button loop's hash).
fn kinds_match(m: &vinny_hook::macho::MachO) -> bool {
    KINDS.into_iter().chain([LOOPS[1].0]).all(|r| crate::settings_menu::section_hash(m, r) == Some(r.2))
}

/// Hooks the lookup.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let Read { view, lookup: target, by_pointer, announcement_at } = find(m)?;
    vinny_hook::points::hookable(m, target)?;
    BY_POINTER.store(by_pointer, Ordering::Relaxed);
    ANNOUNCEMENT_AT.store(announcement_at, Ordering::Relaxed);
    KIND_KNOWN.store(kinds_match(m), Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install((target + slide) as usize, lookup as *const () as usize)? };
    LOOKUP.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    match unsafe { vinny_hook::inline::probe((view + slide) as usize, 200, view_drawn) } {
        Ok(h) => std::mem::forget(h),
        Err(e) => crate::log(&format!("message bar: no instant redraw: {e}")),
    }
    crate::log(&format!("hooked the message bar's buttons at +{:#x} (kind {}, announcement channels {})", target - m.text_base,
        if by_pointer { "by pointer" } else { "by value" }, if announcement_at != 0 { "too" } else { "not read on this build" }));
    if !KIND_KNOWN.load(Ordering::Relaxed) { crate::log("message bar: which chat is the main one isn't known on this build; Translate and SilentMessageToggle have no button there"); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_is_read_the_way_the_build_passes_it() {
        for kind in 0..6u8 {
            let at = &kind as *const u8 as u64;
            assert_eq!(unsafe { kind_of(at, true) }, Some(kind));
            assert_eq!(unsafe { kind_of(kind as u64, false) }, Some(kind));
            // The wrong way round is left alone, not read as kind 0.
            assert_eq!(unsafe { kind_of(at, false) }, None);
            assert_eq!(unsafe { kind_of(kind as u64, true) }, None);
        }
    }

    #[test]
    fn a_pointer_argument_is_told_from_a_value() {
        // 2.0.101652, +0x522f0ec: ldrb w22; ldr x0; strb w22; add x1, sp, #1, lsl #12; add x1, x1, #0x800
        assert!(passes_pointer(&[0x3873_6b36, 0xf940_02a0, 0x3900_02f6, 0x9140_07e1, 0x9120_0021]));
        assert!(!passes_pointer(&[0x9120_0021, 0x2a16_03e1]), "mov w1, w22 after it");
        assert!(!passes_pointer(&[0x9120_0021, 0xaa13_03e1]), "mov x1, x19 after it");
        assert!(!passes_pointer(&[0x9120_0021, 0x3940_0101]), "ldrb w1, [x8] after it");
        assert!(!passes_pointer(&[0xf940_02a0]), "nothing sets it");
    }

    /// Needs the frozen copies of both stable builds.
    #[test]
    #[ignore]
    fn the_frozen_builds_have_the_bar_as_read() {
        let home = std::env::var("HOME").unwrap();
        for (version, view, lookup) in [("2.0.101652", 0x522bdec, 0x502e554), ("2.0.102170", 0x3c98880, 0x3acf434)] {
            let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-{version}/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
            let m = vinny_hook::macho::MachO::parse(&file).unwrap();
            let bar = find(&m).unwrap();
            assert_eq!((bar.view - m.text_base, bar.lookup - m.text_base, bar.by_pointer, bar.announcement_at), (view, lookup, true, 0x27), "{version}");
            vinny_hook::points::hookable(&m, bar.lookup).unwrap();
        }
    }

    #[test]
    fn the_buttons_are_in_vencords_order_and_each_its_own_plugins() {
        assert_eq!(BUTTONS.map(|b| b.plugin), ["PreviewMessage", "SendTimestamps", "SilentMessageToggle", "SilentTyping", "Translate"]);
        assert!(has_button("SilentTyping") && has_button("SendTimestamps") && has_button("Translate") && !has_button("FakeNitro"));
        // Without the picker's functions there is no button for it, whatever the other does.
        assert!(!preview_shown() && !timestamps_shown() && !translate_shown() && !bell_shown());
        assert_eq!(unsafe { crate::timestamp_picker::button_action(0, 0, 0) }, None);
    }

    #[test]
    fn only_the_main_chat_is_the_main_chat() {
        let mut pane = vec![0u8; PANE_KIND as usize + 1];
        let at = pane.as_ptr() as u64;
        assert!(!is_main(at), "a build it isn't known on: none is");
        KIND_KNOWN.store(true, Ordering::Relaxed);
        assert!(is_main(at));
        for kind in 1..=4 { pane[PANE_KIND as usize] = kind; assert!(!is_main(std::hint::black_box(&pane).as_ptr() as u64), "{kind}"); }
        assert!(!is_main(0));
        KIND_KNOWN.store(false, Ordering::Relaxed);
    }

    /// Needs the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn the_panes_kind_is_where_it_was_read() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert!(kinds_match(&m));
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        assert_eq!(at(0x3884618), 0x52800000, "mov w0, #0 (the main pane's kind)");
        assert_eq!(at(0x388461c), 0x940d82b3, "bl +0x3be50e8 (the pane's constructor)");
        assert_eq!(at(0x3be5138), 0xaa0003fc, "mov x28, x0 (its first argument...)");
        assert_eq!(at(0x3be5a88), 0x91400a96, "add x22, x20, #2, lsl #12");
        assert_eq!(at(0x3be5a9c), 0x391d2ac9, "strb w9, [x22, #0x74a] (...is the kind)");
        // What Discord's Debug for it prints: where each name starts, and the names end to end.
        let names = b"Main Thread Inline CallPopout Overlay";
        assert!(m.data.windows(names.len()).any(|w| w == names));
    }

    static FLAG: AtomicU64 = AtomicU64::new(0);
    unsafe extern "C-unwind" fn discords(_: u64, a1: u64, _: u64, _: u64, _: u64, _: u64, _: u64, _: u64) -> Element {
        FLAG.store(a1, Ordering::Relaxed);
        Element([7, 8, 9, 10])
    }

    #[test]
    fn discords_own_button_passes_through_where_vinnys_is_not_shown() {
        ANNOUNCEMENT_AT.store(0x27, Ordering::Relaxed);
        for t in &THEIRS { t.store(discords as *const () as u64, Ordering::Relaxed); }
        let props = [const { std::sync::atomic::AtomicU8::new(0) }; 0x38];
        let at = props.as_ptr() as u64;
        // Any other channel: kind 1 is Discord's own, unchanged.
        assert_eq!(unsafe { draw_second(1, at, 3, 4, 5, 6, 7, 8) }.0, [7, 8, 9, 10]);
        assert_eq!(FLAG.load(Ordering::Relaxed), at, "with its arguments");
        // An announcement channel: kind 0 is.
        props[0x27].store(1, Ordering::Relaxed);
        assert_eq!(unsafe { draw_first(1, at, 3, 4, 5, 6, 7, 8) }.0, [7, 8, 9, 10]);
        // Discord has no such button: none, not a leftover.
        THEIRS[0].store(0, Ordering::Relaxed);
        assert_eq!(unsafe { draw_first(1, at, 3, 4, 5, 6, 7, 8) }.0[0], 0);
    }
}
