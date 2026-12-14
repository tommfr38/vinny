//! Vinny's button in the message bar: SilentTyping's on/off, leftmost of the
//! bar's buttons.
//!
//! How the bar is built (measured on stable 687742): the composer view (the one
//! function using "composer-send-fg") loops over the button kinds 0..6 and, for
//! each, asks a small lookup `(state, kind) -> Option<draw fn>` (its result's
//! second register is 0xff for none). It then calls the draw function as
//! `fn(x0..x7) -> Option<AnyElement>` (32 bytes, through x8).
//!
//! Vinny hooks the lookup: for kind 0 it hands back its own draw function,
//! which draws the keyboard button and then the original kind-0 button beside it.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::settings_page::Element;
use crate::ui;

/// The click action for the button (handled in settings_page::clicked).
pub const SILENT_TOGGLE: u64 = 0x7a11_0001;

static LOOKUP: AtomicU64 = AtomicU64::new(0);
/// Kind 0's own draw function, from the latest lookup (main thread only).
static FIRST: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
struct Found { draw: u64, flag: u64 }

type Draw = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> Element;

unsafe extern "C-unwind" fn lookup(state: u64, kind: u64) -> Found { unsafe {
    let original: unsafe extern "C-unwind" fn(u64, u64) -> Found = std::mem::transmute(LOOKUP.load(Ordering::Relaxed));
    let found = original(state, kind);
    static SEEN: AtomicU64 = AtomicU64::new(0);
    if SEEN.fetch_add(1, Ordering::Relaxed) < 12 { crate::log(&format!("composer: lookup kind {} -> {}, builders {}, shown {}", kind as u8, found.flag as u8, ui::enabled(), button_shown())); }
    if kind as u8 != 0 || !ui::enabled() || !button_shown() { return found; }
    let none = found.flag as u8 == 0xff;
    FIRST.store(if none { 0 } else { found.draw }, Ordering::Relaxed);
    Found { draw: draw as *const () as u64, flag: if none { 0 } else { found.flag } }
} }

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
}

const GREY: ui::Color = ui::Color(0.0, 0.0, 0.72, 1.0);
const RED: ui::Color = ui::Color(0.0, 0.75, 0.6, 1.0);
/// Behind the button while the mouse is on it, when the theme has no colour for it.
const HOVER: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.1);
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

unsafe extern "C-unwind" fn draw(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64, a6: u64, a7: u64) -> Element { unsafe {
    let first = FIRST.load(Ordering::Relaxed);
    let theirs = if first != 0 { Some(std::mem::transmute::<u64, Draw>(first)(a0, a1, a2, a3, a4, a5, a6, a7)) } else { None };
    let on = hiding();
    static SHOWN: AtomicU64 = AtomicU64::new(2);
    if SHOWN.swap(on as u64, Ordering::Relaxed) != on as u64 {
        crate::log(&format!("composer: drawing the button, SilentTyping {}", if on { "on" } else { "off" }));
    }
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().gap(8.0);
    let mut button = ui::div();
    ui::style(&mut button).flex_row().center().justify_center().size(32.0, 32.0).radius(8.0);
    // Discord's bar icons: this colour, lighter while the mouse is on them.
    ui::add_icon_hovered(&mut button, "icons/Keyboard.svg", 20.0, themed("interactive-icon-default", GREY),
        GROUP, themed("interactive-icon-hover", GREY));
    if on {
        // The red line across: Discord's slash, over the whole button.
        let mut line = ui::div();
        ui::style(&mut line).cover().flex_row().center().justify_center();
        ui::add_icon(&mut line, "icons/Slash.svg", 22.66, RED);
        ui::add_div(&mut button, line);
    }
    if let Some(hover) = ui::hover_style(&mut button) { hover.background(themed("control-icon-only-background-hover", HOVER)); }
    if ui::group(&mut button, GROUP) { add_tip(&mut button, if on { "Disable Silent Typing" } else { "Enable Silent Typing" }); }
    ui::block_mouse(&mut button);
    ui::on_press(&mut button, SILENT_TOGGLE);
    ui::add_div(&mut row, button);
    if let Some(el) = theirs { if el.0[0] != 0 { ui::add_element(&mut row, el); } }
    ui::finish(row)
} }

/// The tooltip over the button: hidden, and shown by gpui itself while the
/// mouse is on the button (a group hover style), so it needs no redraw.
unsafe fn add_tip(button: &mut ui::Div, text: &'static str) { unsafe {
    // Wider than the button on both sides, so the bubble centres over it.
    let mut over = ui::div();
    let Some(shown) = ui::group_hover_style(&mut over, GROUP) else { return };
    shown.opacity(1.0);
    ui::style(&mut over).absolute().left(-150.0).right(-150.0).bottom_fraction(1.0)
        .flex_row().justify_center().padding_bottom(8.0).opacity(0.0);
    let mut bubble = ui::div();
    ui::style(&mut bubble).padding_sides(8.0, 12.0).radius(8.0)
        .background(themed("background-surface-higher", TIP_BACK))
        .border(1.0, themed("border-subtle", TIP_BORDER))
        .text_color(themed("text-default", TIP_TEXT)).text_size(14.0).medium();
    ui::add_text(&mut bubble, text);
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

/// Finds the lookup from the composer view and hooks it.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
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
            found.push((a as i64 + off) as u64);
        }
        a += 4;
    }
    let [target] = found[..] else { return Err(format!("{} button lookups in the composer", found.len())) };
    vinny_hook::points::hookable(m, target)?;
    let hook = unsafe { vinny_hook::inline::install((target + slide) as usize, lookup as *const () as usize)? };
    LOOKUP.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    match unsafe { vinny_hook::inline::probe((view + slide) as usize, 200, view_drawn) } {
        Ok(h) => std::mem::forget(h),
        Err(e) => crate::log(&format!("message bar: no instant redraw: {e}")),
    }
    crate::log(&format!("hooked the message bar's buttons at +{:#x}", target - m.text_base));
    Ok(())
}
