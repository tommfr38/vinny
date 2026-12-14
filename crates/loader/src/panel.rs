//! Vinny's button in the account panel: GameActivityToggle's controller, just
//! left of mute. It shows and flips Discord's "Share my activity" setting
//! (`status.show_current_game`).
//!
//! All measured on stable 687742, by reading the binary:
//! - The panel is built from Discord's "hosted" boxes: a handle to a box that
//!   carries a gpui style. One function builds the mute pair (kind 0) and the
//!   deafen pair (kind 1). Vinny hooks it and, for mute, returns a row holding
//!   its own button and then Discord's pair.
//! - The setting: the "Share my activity" switch in the activity popout calls
//!   one setter for any setting, by number. The number's name is checked at
//!   start against Discord's own table. The reader locks, reads and unlocks.
//! - Both take the client's store, which Vinny picks up from a function that
//!   reads it all the time.
//!
//! Nothing is hooked unless every function still has the code measured here.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::composer::themed;
use crate::ui;

/// The click action for the button (handled in settings_page::clicked).
pub const GAME_ACTIVITY_TOGGLE: u64 = 0x7a11_0002;

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);

struct PanelBuild {
    /// (kind: 0 mute, 1 deafen; 3 more words) -> a box: that button pair.
    pair: Range,
    /// () -> an empty box.
    new: Range,
    /// (&mut box) -> &mut its style.
    style: Range,
    /// (box, child box) -> box.
    child: Range,
    /// (box, &Icon) -> box.
    icon: Range,
    /// (box, id, id_len) -> box.
    id: Range,
    /// (&mut box, rc, vtable): the `Rc<dyn Any>` message the box sends when
    /// clicked (how the panel's own buttons do it, at box data `+0x90`).
    click: Range,
    /// (&mut box) -> the box's own data, copied first if it is shared.
    unique: Range,
    /// (box data, &StyleRefinement): the style laid over while the mouse is
    /// on the box, moved in. (Discord's `+0x41a89f4` wraps the two, but it
    /// takes a colour for the icon, not a style.)
    hover: Range,
    /// (box, &SharedString) -> box: text in the box, in the box's text style.
    text: Range,
    /// (pixels) -> the length that scales with Discord's zoom.
    scaled: Range,
    /// (handler, &Rc<dyn Any> message, window, app): hands a clicked box's
    /// message to the panel, which takes it for its own type and aborts if it
    /// isn't. Hooked: Vinny's message stops here.
    deliver: Range,
    /// (&store) -> (show_current_game, the status) in x8.
    read: Range,
    /// (&store, setting number, on) -> Result in x8, first word -1 when done.
    write: Range,
    /// Reads the client's settings: x0 is `&store`.
    store: Range,
    /// The number of "show my current game", and Discord's table of setting
    /// names (a pointer each) with the table of their lengths (a byte each).
    setting: (u8, u64, u64),
    /// The controller and the slash: where each one's file name is kept, and
    /// its number. Nothing in the binary that Vinny reads ties a number to a
    /// name: these two were told apart by drawing them. The function hashes
    /// are what keeps them from being used on another build.
    controller: (u64, u16),
    slash: (u64, u16),
}

/// Stable 687742.
static BUILD: PanelBuild = PanelBuild {
    pair: (0x41b2774, 0x41b3518, 0x8da52da857d324db),
    new: (0x5b84694, 0x5b84774, 0xa3abf9808ef390ec),
    style: (0x41b4358, 0x41b43f0, 0x1e421d6e5653348b),
    child: (0x41a88ac, 0x41a88cc, 0xd6076718dee04ff9),
    icon: (0x41a8908, 0x41a8938, 0xaf8c59cdf6e66744),
    id: (0x41a8828, 0x41a88ac, 0xdcf79da8a04fc9f0),
    click: (0x41b5414, 0x41b5474, 0x16524ebae648ca9b),
    unique: (0x60a7d04, 0x60a7db0, 0x69f3ad873b2fbba0),
    hover: (0x5f2cfcc, 0x5f2cfd4, 0xd5ec0b7746d6887e),
    text: (0x41a8974, 0x41a89b8, 0x91d7d72faa141b19),
    scaled: (0x41b174c, 0x41b1770, 0x72ed1ab26abd1ed3),
    deliver: (0x37932f4, 0x379333c, 0x2b052ef340d01f27),
    read: (0x74f4afc, 0x74f4cb8, 0xe95ff9aee09d95ab),
    write: (0x791b410, 0x791b440, 0x6d9fbf519ec60e9b),
    store: (0x7933b90, 0x7933ba0, 0xaac5afab41110005),
    setting: (0x16, 0x14052d70, 0x0f51b058),
    controller: (0x0e91a36c, 311),
    slash: (0x0e91c3f2, 566),
};

/// Where `+0` of Discord's executable is loaded.
static BASE: AtomicU64 = AtomicU64::new(0);
static PAIR: AtomicU64 = AtomicU64::new(0);
/// The client's store (an `Arc`), as last seen. Each one seen is kept alive.
static STORE: AtomicU64 = AtomicU64::new(0);

unsafe fn f<F: Copy>(at: Range) -> F {
    let at = (BASE.load(Ordering::Relaxed) + at.0) as usize;
    unsafe { std::mem::transmute_copy(&at) }
}

extern "C" fn store_seen(_: u64, regs: *const [u64; 9]) {
    let holder = unsafe { (*regs)[0] } as *const u64;
    // The caller's `&Arc`, which the function hooked reads straight away.
    let store = unsafe { holder.read() };
    if STORE.load(Ordering::Relaxed) == store || store == 0 { return; }
    // One more owner, never given back: the pointer stays good.
    let strong = unsafe { &*(store as *const AtomicU64) };
    strong.fetch_add(1, Ordering::Relaxed);
    STORE.store(store, Ordering::Release);
    static SEEN: AtomicU64 = AtomicU64::new(0);
    crate::log(&format!("account panel: settings store seen ({})", SEEN.fetch_add(1, Ordering::Relaxed) + 1));
}

/// Whether your activity is shared now; `None` before the store is known.
fn sharing() -> Option<bool> {
    let store = STORE.load(Ordering::Acquire);
    if store == 0 { return None; }
    let read: unsafe extern "C-unwind" fn(*const u64) -> [u64; 4] = unsafe { f(BUILD.read) };
    Some(unsafe { read(&store) }[0] as u8 != 0)
}

#[link(name = "System")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
}

/// The click: sharing switched, then "Is enabled" set to match. The setting
/// is written from the main queue, not from inside Discord's handling of it.
pub fn toggle() {
    extern "C" fn run(_: *mut u8) {
        let Some(on) = sharing() else { return };
        if write(!on) { crate::native::set_named_setting(PLUGIN, "isEnabled", !on); }
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), run) };
}

/// "Is enabled" was switched on the plugin's page: sharing follows.
pub fn apply(on: bool) {
    if !plugin_on() { return; }
    extern "C" fn run(on: *mut u8) { write(!on.is_null()); }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, on as usize as *mut u8, run) };
}

/// Sets "Share my activity", as Discord's own switch does. False if Discord
/// refused or isn't known yet.
fn write(on: bool) -> bool {
    let Some(now) = sharing() else { return false };
    if now == on { return true; }
    let store = STORE.load(Ordering::Acquire);
    let write: unsafe extern "C-unwind" fn(*const u64, u8, u8) -> [u64; 32] = unsafe { f(BUILD.write) };
    let result = unsafe { write(&store, BUILD.setting.0, on as u8) };
    if result[0] as u32 != u32::MAX {
        crate::log("account panel: Discord refused to change the activity setting");
        crate::notifications::plugin("Vinny".into(), Some("Couldn't change your activity sharing".into()), Some(std::time::Duration::from_secs(5)));
        return false;
    }
    crate::log(&format!("account panel: share my activity {}", if on { "on" } else { "off" }));
    true
}

const PLUGIN: &str = "GameActivityToggle";

fn row() -> Option<crate::native::PluginRow> {
    crate::native::plugins().into_iter().find(|r| r.name == PLUGIN)
}
fn setting(row: &crate::native::PluginRow, key: &str) -> Option<bool> {
    row.settings.iter().find(|s| s.key == key).and_then(|s| s.value)
}
fn plugin_on() -> bool { row().is_some_and(|r| r.works && r.enabled) }

/// "Is enabled" follows Discord when sharing changes anywhere else (Discord's
/// own switch, another device): checked as the panel draws.
fn follow(on: bool) {
    static SEEN: AtomicU64 = AtomicU64::new(2);
    if SEEN.swap(on as u64, Ordering::Relaxed) == on as u64 { return; }
    if row().is_some_and(|r| setting(&r, "isEnabled") != Some(on)) {
        extern "C" fn run(on: *mut u8) { crate::native::set_named_setting(PLUGIN, "isEnabled", !on.is_null()); }
        unsafe { dispatch_async_f(&raw const _dispatch_main_q, on as usize as *mut u8, run) };
    }
}

/// The button is there while the plugin is on and "Show the controller
/// button" is too.
fn shown() -> bool {
    row().is_some_and(|r| r.works && r.enabled && setting(&r, "showIcon") != Some(false))
}

/// A new box's style.
unsafe fn style(node: &mut u64) -> ui::Style {
    let get: unsafe extern "C-unwind" fn(*mut u64) -> *mut u8 = unsafe { f(BUILD.style) };
    unsafe { ui::Style::at(get(node)) }
}

unsafe fn new() -> u64 {
    let new: unsafe extern "C-unwind" fn() -> u64 = unsafe { f(BUILD.new) };
    unsafe { new() }
}

unsafe fn child(parent: u64, node: u64) -> u64 {
    let add: unsafe extern "C-unwind" fn(u64, u64) -> u64 = unsafe { f(BUILD.child) };
    unsafe { add(parent, node) }
}

/// An icon as the panel's boxes take it: a built-in one, `size` across.
#[repr(C)]
struct Icon { kind: u32, size: f32, offset: [u64; 2], icon: u16, one: u16 }

unsafe fn icon(node: u64, number: u16, size: f32) -> u64 {
    let scaled: unsafe extern "C-unwind" fn(f32) -> f32 = unsafe { f(BUILD.scaled) };
    let add: unsafe extern "C-unwind" fn(u64, *const Icon) -> u64 = unsafe { f(BUILD.icon) };
    unsafe { add(node, &Icon { kind: 6, size: scaled(size), offset: [0; 2], icon: number, one: 1 }) }
}

const GREY: ui::Color = ui::Color(0.0, 0.0, 0.9, 1.0);
const RED: ui::Color = ui::Color(0.0, 0.75, 0.6, 1.0);
const HOVER: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.1);
const GAP: ui::Color = ui::Color(0.0, 0.0, 0.07, 1.0);
const TILE: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.05);
fn tint(c: ui::Color, alpha: f32) -> ui::Color { ui::Color(c.0, c.1, c.2, alpha) }

const ID: &str = "vinny-game-activity";

/// The button: a controller, red and crossed out while sharing is off.
unsafe fn button(on: bool) -> u64 {
    let mut node = unsafe { new() };
    let set_id: unsafe extern "C-unwind" fn(u64, *const u8, usize) -> u64 = unsafe { f(BUILD.id) };
    node = unsafe { set_id(node, ID.as_ptr(), ID.len()) };
    let (colour, hover) = if on {
        (themed("control-secondary-icon-default", GREY), themed("control-icon-only-background-hover", HOVER))
    } else {
        (themed("control-critical-secondary-icon-default", RED), tint(themed("status-danger", RED), 0.25))
    };
    unsafe {
        let s = style(&mut node);
        s.flex_row().center().justify_center().size(32.0, 32.0).radius(8.0).text_color(colour);
        s.background(if on { themed("control-secondary-background-default", TILE) }
            else { tint(themed("status-danger", RED), 0.15) });
        node = icon(node, BUILD.controller.1, 20.0);
        if !on {
            // Discord's slash is red on red here, so a gap is cut around it
            // first: the same line a little to each side, in the background.
            let gap = themed("background-base-lowest", GAP);
            for (shift, ink) in [(3.0, gap), (-3.0, gap), (0.0, colour)] {
                let mut over = new();
                let s = style(&mut over);
                s.cover().flex_row().center().justify_center().text_color(ink);
                if shift > 0.0 { s.left(shift); } else if shift < 0.0 { s.right(-shift); }
                over = icon(over, BUILD.slash.1, 22.0);
                node = child(node, over);
            }
        }
        let unique: unsafe extern "C-unwind" fn(*mut u64) -> u64 = f(BUILD.unique);
        let lay: unsafe extern "C-unwind" fn(u64, *mut u8) = f(BUILD.hover);
        let data = unique(&mut node);
        ui::with_refinement(|s| { s.background(hover); }, |r| lay(data, r));
        // The tooltip, over the button while the mouse is on it.
        node = child(node, tooltip(if on { "Disable Game Activity" } else { "Enable Game Activity" }));
        if let Some(rc) = message() {
            // The box owns one count of the message, so dropping it can't free it.
            (*(rc as *const AtomicU64)).fetch_add(1, Ordering::Relaxed);
            let click: unsafe extern "C-unwind" fn(*mut u64, u64, u64) = f(BUILD.click);
            click(&mut node, rc, &MESSAGE as *const Message as u64);
        }
    }
    node
}

/// A bubble saying `text` above the button, shown while the mouse is on it:
/// an invisible layer over the button whose hover style makes it (and the
/// bubble in it) visible. The layer only notices the mouse; clicks still
/// reach the button. (Discord's group hover didn't fire here.)
unsafe fn tooltip(text: &'static str) -> u64 {
    unsafe {
        let mut layer = new();
        style(&mut layer).cover().opacity(0.0);
        // A wide strip above the layer, so the bubble can be centred in it.
        let mut strip = new();
        style(&mut strip).absolute().left(-120.0).right(-120.0).bottom_fraction(1.0).padding_bottom(8.0)
            .flex_row().justify_center();
        let mut bubble = new();
        style(&mut bubble).padding_sides(6.0, 10.0).radius(8.0)
            .background(themed("background-surface-highest", ui::Color(0.0, 0.0, 0.12, 1.0)))
            .border(1.0, themed("border-subtle", ui::Color(0.0, 0.0, 1.0, 0.08)))
            .text_color(themed("text-strong", ui::Color(0.0, 0.0, 0.98, 1.0))).text_size(14.0).medium();
        let words = crate::settings_page::static_string(text);
        let add_text: unsafe extern "C-unwind" fn(u64, *const crate::settings_page::Name) -> u64 = f(BUILD.text);
        bubble = add_text(bubble, &words);
        strip = child(strip, bubble);
        layer = child(layer, strip);
        let unique: unsafe extern "C-unwind" fn(*mut u64) -> u64 = f(BUILD.unique);
        let lay: unsafe extern "C-unwind" fn(u64, *mut u8) = f(BUILD.hover);
        let data = unique(&mut layer);
        ui::with_refinement(|s| { s.opacity(1.0); }, |r| lay(data, r));
        layer
    }
}

/// The `dyn Any` vtable of Vinny's click message: drop, size, align, type_id.
#[repr(C)]
struct Message([*const (); 4]);
unsafe impl Sync for Message {}
extern "C" fn keep(_: *mut u8) {}
static MESSAGE: Message = Message([keep as *const (), 8 as *const (), 8 as *const (), vinny_panel_type_id as *const ()]);

unsafe extern "C" { fn vinny_panel_type_id(); }
// `type_id` returns its 16 bytes through x8, as Rust does.
std::arch::global_asm!(
    ".globl _vinny_panel_type_id",
    "_vinny_panel_type_id:",
    "mov x1, x0",
    "mov x0, x8",
    "b _vinny_panel_type_id_rs",
);

/// Vinny's own type: nothing of Discord's has it.
const TYPE: [u64; 2] = [0x7669_6e6e_7970_616e, 0x656c_6761_6d65_0001];

/// Never Discord's panel message type, so Discord can't mistake it for one.
#[unsafe(no_mangle)]
extern "C" fn vinny_panel_type_id_rs(out: *mut [u64; 2], _this: *const u64) {
    unsafe { out.write(TYPE) };
}

/// The message's `Rc` allocation (strong, weak, one word), made once.
static RC: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
/// The message, if one was made yet.
fn message_rc() -> Option<u64> { RC.get().copied().filter(|&rc| rc != 0) }
fn message() -> Option<u64> {
    let rc = *RC.get_or_init(|| unsafe {
        let p = std::alloc::alloc(std::alloc::Layout::from_size_align_unchecked(24, 8)) as *mut u64;
        if !p.is_null() { p.write(1 << 32); p.add(1).write(1); p.add(2).write(GAME_ACTIVITY_TOGGLE); }
        p as u64
    });
    (rc != 0).then_some(rc)
}

static DELIVER: AtomicU64 = AtomicU64::new(0);

/// A click's message on its way to the panel: Vinny's button's is taken out.
unsafe extern "C-unwind" fn deliver(handler: u64, message: *const u64, window: u64, app: u64) {
    if !message.is_null() && Some(unsafe { message.read() }) == message_rc() {
        crate::log("account panel: button clicked");
        return toggle();
    }
    let original: unsafe extern "C-unwind" fn(u64, *const u64, u64, u64) = unsafe { std::mem::transmute(DELIVER.load(Ordering::Relaxed) as usize) };
    unsafe { original(handler, message, window, app) }
}

unsafe extern "C-unwind" fn pair(kind: u64, a1: u64, a2: u64, a3: u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(PAIR.load(Ordering::Relaxed) as usize) };
    let theirs = unsafe { original(kind, a1, a2, a3) };
    // Kind 0 is the mute pair.
    if kind & 1 != 0 || !ui::enabled() || !plugin_on() { return theirs; }
    let Some(on) = sharing() else { return theirs };
    follow(on);
    if !shown() { return theirs; }
    static DRAWN: AtomicU64 = AtomicU64::new(2);
    if DRAWN.swap(on as u64, Ordering::Relaxed) != on as u64 {
        crate::log(&format!("account panel: drawing the button, sharing {}", if on { "on" } else { "off" }));
    }
    unsafe {
        let mut row = new();
        style(&mut row).flex_row().center().gap(8.0);
        row = child(row, button(on));
        child(row, theirs)
    }
}

/// The bytes at `offset` in Discord as loaded.
fn read_at<const N: usize>(offset: u64) -> Option<[u8; N]> {
    vinny_hook::inline::safe_read(BASE.load(Ordering::Relaxed) + offset, N)?.try_into().ok()
}

/// Whether the (pointer, length) Discord keeps says `text`.
fn says(pointer: u64, length: usize, text: &str) -> bool {
    length == text.len() && vinny_hook::inline::safe_read(pointer, length).is_some_and(|b| b == text.as_bytes())
}

/// The setting's and the icons' numbers still mean what they did.
fn check_numbers() -> Result<(), String> {
    let (setting, names, lengths) = BUILD.setting;
    let named = read_at::<8>(names + setting as u64 * 8).zip(read_at::<1>(lengths + setting as u64))
        .is_some_and(|(p, [n])| says(u64::from_le_bytes(p), n as usize, "status.show_current_game"));
    if !named { return Err("Discord numbers its settings differently".into()); }
    for ((at, _), path) in [(BUILD.controller, "icons/GameController.svg"), (BUILD.slash, "icons/Slash.svg")] {
        if !says(BASE.load(Ordering::Relaxed) + at, path.len(), path) { return Err(format!("Discord's icons changed ({path})")); }
    }
    Ok(())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let b = &BUILD;
    for range in [b.pair, b.new, b.style, b.child, b.icon, b.id, b.click, b.unique, b.hover, b.text, b.scaled, b.deliver, b.read, b.write, b.store] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    check_numbers()?;
    for range in [b.pair, b.store, b.deliver] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    match unsafe { vinny_hook::inline::probe((m.text_base + slide + b.store.0) as usize, 201, store_seen) } {
        Ok(h) => std::mem::forget(h),
        Err(e) => return Err(format!("can't watch the settings store: {e}")),
    }
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + b.deliver.0) as usize, deliver as *const () as usize)? };
    DELIVER.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + b.pair.0) as usize, pair as *const () as usize)? };
    PAIR.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    crate::log("hooked the account panel's mute button");
    Ok(())
}
