//! Vinny's button in the account panel: GameActivityToggle's controller, just
//! left of mute. It shows and flips Discord's "Share my activity" setting
//! (`status.show_current_game`).
//!
//! Measured by reading the binaries of the builds in [`BUILDS`]:
//! - The panel is built from Discord's "hosted" boxes: a handle to a box that
//!   carries a gpui style. One function builds the mute pair (kind 0) and the
//!   deafen pair (kind 1). Vinny hooks it and, for mute, returns a row holding
//!   its own button and then Discord's pair.
//! - The setting: the "Share my activity" switch in the activity popout calls
//!   one setter for any setting, by number. The number's name is checked at
//!   start against Discord's own table. The reader locks, reads and unlocks.
//! - Both take the client's store, which Vinny picks up from a function that
//!   reads it all the time. Each signed-in account has its own store, and
//!   Discord reads them all, on the main thread too. The one read while a
//!   window's root view is drawn is the account on screen; only that one is
//!   kept (see `store_seen`).
//! - Discord's cache lock checks the order locks are taken in, and panics when
//!   it's wrong. Reading where the pair is built is fine: Discord reads the
//!   same store in the same draw (its own "Share my activity" reader isn't
//!   called there: checked 2026-12-18).
//!
//! Nothing is hooked unless every function still has the code measured here.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::composer::themed;
use crate::ui;

/// The click action for the button (handled in settings_page::clicked).
pub const GAME_ACTIVITY_TOGGLE: u64 = 0x7a11_0002;

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);

/// How a box is given the message it sends when clicked.
enum Click {
    /// Discord's setter: (&mut box, rc, vtable).
    Setter(Range),
    /// No setter to call, Discord writes it in place every time: the `Rc<dyn
    /// Any>` is the two words {rc, vtable} at `at` in the box's data, rc 0 for
    /// none. Guarded with the rest: `set`, Discord's own code writing it, `drop`,
    /// the drop of a box's data, which gives one count of it back, and `free`:
    /// (&box), called when a box's last count is gone; it calls `drop`, then
    /// gives the memory back.
    Slot { at: u64, set: Range, drop: Range, free: Range },
}

struct PanelBuild {
    name: &'static str,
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
    /// The `Rc<dyn Any>` message a box sends when clicked, as the panel's own
    /// buttons do it.
    click: Click,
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
    /// Hands a clicked box's message to the panel, which takes it for its own
    /// type and aborts if it isn't. Hooked: Vinny's message stops here. Four
    /// words: the handler, `&Rc<dyn Any>` (the message), the window, the app.
    deliver: Range,
    /// Which of the four is the message (their order differs per build).
    message: usize,
    /// (&store, &the calling place) -> (show_current_game, the status) in x8.
    read: Range,
    /// The place Discord gives with `read` (a `&'static Location`, used by the
    /// lock and in its panics), and the call that shows it.
    place: Option<(u64, Range)>,
    /// (&store, setting number, on) -> Result in x8, first word -1 when done.
    write: Range,
    /// Reads the client's settings: x0 is `&store`.
    store: Range,
    /// The number of "show my current game", and Discord's table of setting
    /// names (a pointer each) with the table of their lengths (a byte each).
    setting: (u8, u64, u64),
    /// Where the controller's and the slash's file names are kept. (Their
    /// numbers are in `builds::Icons`.)
    icon_names: [u64; 2],
    /// More code that has to be as measured, like what `hover` jumps to.
    also: &'static [Range],
}

static BUILDS: [PanelBuild; 3] = [PanelBuild {
    name: "Stable 687742",
    pair: (0x41b2774, 0x41b3518, 0x8da52da857d324db),
    new: (0x5b84694, 0x5b84774, 0xa3abf9808ef390ec),
    style: (0x41b4358, 0x41b43f0, 0x1e421d6e5653348b),
    child: (0x41a88ac, 0x41a88cc, 0xd6076718dee04ff9),
    icon: (0x41a8908, 0x41a8938, 0xaf8c59cdf6e66744),
    id: (0x41a8828, 0x41a88ac, 0xdcf79da8a04fc9f0),
    click: Click::Setter((0x41b5414, 0x41b5474, 0x16524ebae648ca9b)),
    unique: (0x60a7d04, 0x60a7db0, 0x69f3ad873b2fbba0),
    hover: (0x5f2cfcc, 0x5f2cfd4, 0xd5ec0b7746d6887e),
    text: (0x41a8974, 0x41a89b8, 0x91d7d72faa141b19),
    scaled: (0x41b174c, 0x41b1770, 0x72ed1ab26abd1ed3),
    deliver: (0x37932f4, 0x379333c, 0x2b052ef340d01f27),
    message: 1,
    read: (0x74f4afc, 0x74f4cb8, 0xe95ff9aee09d95ab),
    place: None,
    write: (0x791b410, 0x791b440, 0x6d9fbf519ec60e9b),
    store: (0x7933b90, 0x7933ba0, 0xaac5afab41110005),
    setting: (0x16, 0x14052d70, 0x0f51b058),
    icon_names: [0x0e91a36c, 0x0e91c3f2],
    also: &[],
}, PanelBuild {
    name: "Stable 2.0.101652",
    pair: (0x6506a40, 0x6507fa8, 0x199fce1354d9acf3),
    new: (0x8ea9cec, 0x8ea9e0c, 0x744c015659291be0),
    style: (0x6509398, 0x6509434, 0xe547515c92cd38a6),
    child: (0x64f7528, 0x64f75bc, 0x9ee6b57f8dcece1b),
    icon: (0x64f76a4, 0x64f775c, 0x6f9f7fc3b831e079),
    id: (0x64f745c, 0x64f7528, 0xf7a7fb40435ac37a),
    click: Click::Slot {
        at: 0x90,
        set: (0x6503e0c, 0x6503f40, 0x44c39981e59cbbd0),
        drop: (0x8bcb9e0, 0x8bcbdf8, 0xb089ff60efeb7b17),
        free: (0x8dc9234, 0x8dc929c, 0xeb1e9b90942fe8df),
    },
    unique: (0x8eea2f8, 0x8eea3c4, 0x4985d6b8128aa00d),
    hover: (0x8da41c8, 0x8da41d0, 0x9cb0bd437d72a8ff),
    text: (0x8fed9d0, 0x8feda8c, 0xd53d225acdc4e87c),
    scaled: (0x4f27a34, 0x4f27a60, 0xcd4a097a8289a8ce),
    deliver: (0x5aa5c8c, 0x5aa5d28, 0xe2d16b23cfda60eb),
    message: 3,
    read: (0xacc7854, 0xacc7a10, 0x69b493cee58a089a),
    place: Some((0x18e82678, (0xb11c900, 0xb11c914, 0x2f68c86add444075))),
    write: (0xafea9a0, 0xafea9d0, 0x6d9fbf519ec60e9b),
    store: (0xb103fe0, 0xb103ff0, 0x280e764f54887ecf),
    setting: (0x16, 0x191021e0, 0x135d7c58),
    icon_names: [0x12974b46, 0x12976bcc],
    also: &[(0x8da827c, 0x8da8410, 0xc2fc1a16b707d643)],
}, PanelBuild {
    name: "Stable 2.0.102170",
    pair: (0x72b24d0, 0x72b3844, 0xfb8798981fd7fb4d),
    new: (0x9cec8a0, 0x9cec99c, 0x5f033a997332c4b7),
    style: (0x72ce4e0, 0x72ce57c, 0xa501a0e5255d18e4),
    child: (0x72b9834, 0x72b98b4, 0xff9d7861cef7b894),
    icon: (0x72b9974, 0x72b9a18, 0x41630e18e8e7d93d),
    id: (0x72b9778, 0x72b9834, 0xde6201f0dff1a788),
    click: Click::Slot {
        at: 0x90,
        set: (0x72cd538, 0x72cd644, 0x7a37a89b7d06dd82),
        drop: (0x96b2f60, 0x96b32e4, 0x987ee1cc7b850ca5),
        free: (0x98403a4, 0x984040c, 0x97c79fae53bb5d54),
    },
    unique: (0x9d01204, 0x9d012d0, 0x0a90b958e92e56d6),
    hover: (0x9c46360, 0x9c46368, 0x80b959e133b183bc),
    text: (0x9a5acc8, 0x9a5ad70, 0x62710b2b54332279),
    scaled: (0x4c4c464, 0x4c4c490, 0x1c3b0715f1f0e373),
    deliver: (0x6edb154, 0x6edb1f0, 0x8386896cb474b00b),
    message: 3,
    read: (0xb814c8c, 0xb814e4c, 0x8dbc523da584c758),
    place: Some((0x1a5674f8, (0xbc86df8, 0xbc86e0c, 0xc65916b7b5cb784f))),
    write: (0xbd7d580, 0xbd7d5f8, 0x6e7cf03107f2aebb),
    store: (0xbc73944, 0xbc73954, 0x3501121df55a4eb1),
    setting: (0x16, 0x1a818790, 0x16174948),
    icon_names: [0x152c1b7a, 0x152c3c00],
    // What `hover` jumps to; the way a box goes back to the pool, with its own
    // copy of `drop`; the pool; the closure that shows `deliver`'s word order.
    also: &[(0x9827354, 0x98274e8, 0xbbdc5651f9c37508), (0x9d0077c, 0x9d00c34, 0x2261ea2cd1fabed2),
        (0x9b150ec, 0x9b15654, 0x81dd3ff68bc5d364), (0x9b57798, 0x9b5794c, 0x4922bb25fc5f14f6),
        (0x6f27c64, 0x6f27c80, 0x98a4aeaa034d5633)],
}];

impl PanelBuild {
    /// All the code that has to be as measured.
    fn ranges(&self) -> Vec<Range> {
        let mut all = vec![self.pair, self.new, self.style, self.child, self.icon, self.id, self.unique, self.hover,
            self.text, self.scaled, self.deliver, self.read, self.write, self.store];
        match self.click {
            Click::Setter(set) => all.push(set),
            Click::Slot { set, drop, free, .. } => all.extend([set, drop, free]),
        }
        all.extend(self.place.map(|(_, r)| r));
        all.extend(self.also);
        all
    }
}

/// Which of [`BUILDS`] is running. Only read once something is hooked.
static CHOSEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn build() -> &'static PanelBuild { &BUILDS[CHOSEN.load(Ordering::Relaxed)] }

/// Where `+0` of Discord's executable is loaded.
static BASE: AtomicU64 = AtomicU64::new(0);
static PAIR: AtomicU64 = AtomicU64::new(0);
/// The store of the account on screen (an `Arc`), as last read in a window's
/// root draw. Each one seen is kept alive.
static STORE: AtomicU64 = AtomicU64::new(0);
/// Every one that was on screen.
static KEPT: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

unsafe fn f<F: Copy>(at: Range) -> F {
    let at = (BASE.load(Ordering::Relaxed) + at.0) as usize;
    unsafe { std::mem::transmute_copy(&at) }
}

extern "C" fn store_seen(_: u64, regs: *const [u64; 9]) {
    let holder = unsafe { (*regs)[0] } as *const u64;
    // The caller's `&Arc`, which the function hooked reads straight away.
    let store = unsafe { holder.read() };
    let drawing = crate::question::drawing();
    if research_stores() && store != 0 { count(drawing, store); }
    // Each signed-in account has a store. Only the one read while a window's
    // root view is drawn is the account on screen; the others are read
    // elsewhere, on the main thread too (measured 2026-12-18 with two accounts
    // signed in: Discord's own "Share my activity" switch changed the store
    // read in the draw, never the other).
    if !drawing { return; }
    // That store is the client itself (its `Arc<ClientInner>`): the account
    // on screen, for what is drawn for one account only (MessageLogger).
    crate::gateway::screen_seen(store);
    if STORE.load(Ordering::Relaxed) == store || store == 0 { return; }
    // One more owner, never given back: the pointer stays good.
    let strong = unsafe { &*(store as *const AtomicU64) };
    strong.fetch_add(1, Ordering::Relaxed);
    STORE.store(store, Ordering::Release);
    { let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner()); if !kept.contains(&store) { kept.push(store); } }
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let n = SEEN.fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 20 { crate::log(&format!("account panel: the account on screen has settings store #{} ({n})", store_number(store))); }
}

/// Research: `VINNY_RESEARCH_STORES=1` counts, by number, the stores read
/// inside and outside a window's root draw, and logs the counts and each
/// store's "Share my activity" at the panel's draws (the first 60, and when
/// a value changes). Unset in a plain launch.
fn research_stores() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("VINNY_RESEARCH_STORES").is_ok_and(|v| v == "1"))
}
static COUNTS: std::sync::Mutex<Vec<(bool, usize, u64)>> = std::sync::Mutex::new(Vec::new());
fn count(drawing: bool, store: u64) {
    let number = store_number(store);
    let mut c = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    match c.iter_mut().find(|e| e.0 == drawing && e.1 == number) { Some(e) => e.2 += 1, None => c.push((drawing, number, 1)) }
}
fn research_at_draw() {
    if !research_stores() { return; }
    let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let values: Vec<String> = known.iter().enumerate()
        .map(|(i, &s)| format!("#{} {}", i + 1, match sharing_in(s) { Some(true) => "on", Some(false) => "off", None => "?" })).collect();
    static LAST: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let changed = { let mut l = LAST.lock().unwrap_or_else(|e| e.into_inner()); let c = *l != values; *l = values.clone(); c };
    static N: AtomicU64 = AtomicU64::new(0);
    if N.fetch_add(1, Ordering::Relaxed) < 60 || changed {
        let mut c = COUNTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        c.sort();
        let list = |d: bool| c.iter().filter(|e| e.0 == d).map(|e| format!("#{} x{}", e.1, e.2)).collect::<Vec<_>>().join(" ");
        crate::log(&format!("research: stores read in the draw: {}; elsewhere: {}; drawing with #{}; sharing: {}",
            list(true), list(false), store_number(STORE.load(Ordering::Relaxed)), values.join(", ")));
    }
}

/// The stores seen, in order: logged by number, not address.
static KNOWN: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
fn store_number(store: u64) -> usize {
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    known.iter().position(|&s| s == store).unwrap_or_else(|| { known.push(store); known.len() - 1 }) + 1
}

/// The store of the account on screen (0: not known yet), and every one seen: `Arc`s kept alive.
pub(crate) fn store_on_screen() -> u64 { STORE.load(Ordering::Acquire) }
pub(crate) fn stores() -> Vec<u64> { KEPT.lock().unwrap_or_else(|e| e.into_inner()).clone() }

/// Whether your activity is shared now; `None` before the store is known.
fn sharing() -> Option<bool> { sharing_in(STORE.load(Ordering::Acquire)) }

/// "Share my activity" as this store holds it.
fn sharing_in(store: u64) -> Option<bool> {
    if store == 0 { return None; }
    let read: unsafe extern "C-unwind" fn(*const u64, u64) -> [u64; 4] = unsafe { f(build().read) };
    let place = match build().place {
        Some((at, _)) => BASE.load(Ordering::Relaxed) + at,
        None => std::panic::Location::caller() as *const _ as u64,
    };
    Some(unsafe { read(&store, place) }[0] as u8 != 0)
}

#[link(name = "System")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
}

/// The click: sharing switched, then "Is enabled" set to match (which writes
/// nothing more). The setting is written from the main queue, not from inside
/// Discord's handling of it.
pub fn toggle() {
    extern "C" fn run(_: *mut u8) {
        let Some(on) = sharing() else { return };
        if write(!on) { crate::native::set_named_setting(PLUGIN, "isEnabled", !on); }
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), run) };
}

/// How many times [`apply`] was asked (tests).
#[cfg(test)]
pub static APPLY_ASKED: AtomicU64 = AtomicU64::new(0);

/// "Is enabled" was switched on the plugin's page: sharing follows.
pub fn apply(on: bool) {
    #[cfg(test)]
    APPLY_ASKED.fetch_add(1, Ordering::Relaxed);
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
    let write: unsafe extern "C-unwind" fn(*const u64, u8, u8) -> [u64; 32] = unsafe { f(build().write) };
    let result = unsafe { write(&store, build().setting.0, on as u8) };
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

/// Discord has applied a READY: the settings it read are your account's.
static READY: AtomicBool = AtomicBool::new(false);

/// Called once Discord has applied a batch holding READY.
pub fn ready_applied() {
    if !READY.swap(true, Ordering::Relaxed) { crate::log("account panel: READY applied, \"Is enabled\" follows Discord from now"); }
}

/// Research: `VINNY_RESEARCH_STALE_SHARING=1` hands `follow` one "off" at
/// the first draw after READY, as if Discord's settings weren't your
/// account's yet, to see that nothing is written to the account and "Is
/// enabled" comes back to Discord's value. Unset in a plain launch.
fn research_stale() -> Option<bool> {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static DONE: AtomicBool = AtomicBool::new(false);
    let on = *ON.get_or_init(|| {
        let on = std::env::var("VINNY_RESEARCH_STALE_SHARING").is_ok_and(|v| v == "1");
        if on { crate::log("research: VINNY_RESEARCH_STALE_SHARING=1: one stale \"off\" after READY"); }
        on
    });
    if !on || !READY.load(Ordering::Relaxed) || DONE.swap(true, Ordering::Relaxed) { return None; }
    crate::log("research: the panel is handed a stale \"off\" once");
    Some(false)
}

/// "Is enabled" follows Discord when sharing changes anywhere else (Discord's
/// own switch, another device): checked as the panel draws. Not before
/// Discord has applied READY: until then the panel can read a value that
/// isn't your account's yet (2026-12-18, pid 45981: off, while the account
/// had it on). It only sets "Is enabled"; nothing is written to Discord.
fn follow(on: bool) {
    if !READY.load(Ordering::Relaxed) { return; }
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
pub(crate) unsafe fn style(node: &mut u64) -> ui::Style {
    let get: unsafe extern "C-unwind" fn(*mut u64) -> *mut u8 = unsafe { f(build().style) };
    unsafe { ui::Style::at(get(node)) }
}

/// Set when a box Vinny just made already has a click message. See [`pair`].
static TAKEN: AtomicBool = AtomicBool::new(false);

/// A new box's slot is empty in all the code read. Should one ever not be, a click on
/// the box would send the message already there, which is someone else's.
fn taken() {
    TAKEN.store(true, Ordering::Relaxed);
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log("account panel: a new box already had a click message, left alone"));
}

/// An empty box. Each one is checked, not just the button: the tooltip's layer lies
/// over the button, and the row is around Discord's own buttons too.
pub(crate) unsafe fn new() -> u64 {
    unsafe {
        let new: unsafe extern "C-unwind" fn() -> u64 = f(build().new);
        let mut node = new();
        if let Click::Slot { at, .. } = build().click {
            if !is_empty(slot(&mut node, at)) { taken(); }
        }
        node
    }
}

/// Where a box keeps its click message.
unsafe fn slot(node: &mut u64, at: u64) -> *mut [u64; 2] {
    let unique: unsafe extern "C-unwind" fn(*mut u64) -> u64 = unsafe { f(build().unique) };
    (unsafe { unique(node) } + at) as *mut [u64; 2]
}

/// No message: the first word, the `Rc`, is 0. The second means nothing then.
unsafe fn is_empty(slot: *const [u64; 2]) -> bool { unsafe { (*slot)[0] == 0 } }

pub(crate) unsafe fn child(parent: u64, node: u64) -> u64 {
    let add: unsafe extern "C-unwind" fn(u64, u64) -> u64 = unsafe { f(build().child) };
    unsafe { add(parent, node) }
}

/// An icon as the panel's boxes take it: a built-in one, `size` across.
#[repr(C)]
struct Icon { kind: u32, size: f32, offset: [u64; 2], icon: u16, one: u16 }

pub(crate) unsafe fn icon(node: u64, number: u16, size: f32) -> u64 {
    let scaled: unsafe extern "C-unwind" fn(f32) -> f32 = unsafe { f(build().scaled) };
    let add: unsafe extern "C-unwind" fn(u64, *const Icon) -> u64 = unsafe { f(build().icon) };
    unsafe { add(node, &Icon { kind: 6, size: scaled(size), offset: [0; 2], icon: number, one: 1 }) }
}

const GREY: ui::Color = ui::Color(0.0, 0.0, 0.9, 1.0);
const RED: ui::Color = ui::Color(0.0, 0.75, 0.6, 1.0);
const HOVER: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.1);
const GAP: ui::Color = ui::Color(0.0, 0.0, 0.07, 1.0);
const TILE: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.05);
fn tint(c: ui::Color, alpha: f32) -> ui::Color { ui::Color(c.0, c.1, c.2, alpha) }

const ID: &str = "vinny-game-activity";

/// The button: a controller, red and crossed out while sharing is off. A click
/// sends `message`.
unsafe fn button(on: bool, message: u64) -> u64 {
    let mut node = unsafe { new() };
    let set_id: unsafe extern "C-unwind" fn(u64, *const u8, usize) -> u64 = unsafe { f(build().id) };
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
        node = icon(node, crate::builds::get().icons.controller, 20.0);
        if !on {
            // Discord's slash is red on red here, so a gap is cut around it
            // first: the same line a little to each side, in the background.
            let gap = themed("background-base-lowest", GAP);
            for (shift, ink) in [(3.0, gap), (-3.0, gap), (0.0, colour)] {
                let mut over = new();
                let s = style(&mut over);
                s.cover().flex_row().center().justify_center().text_color(ink);
                if shift > 0.0 { s.left(shift); } else if shift < 0.0 { s.right(-shift); }
                over = icon(over, crate::builds::get().icons.slash, 22.0);
                node = child(node, over);
            }
        }
        hovered(&mut node, |s| { s.background(hover); });
        // The tooltip, over the button while the mouse is on it.
        node = child(node, tooltip(if on { "Disable Game Activity" } else { "Enable Game Activity" }));
        on_click(&mut node, message, &MESSAGE as *const Message as u64);
    }
    node
}

pub(crate) unsafe fn add_text(node: u64, text: &'static str) -> u64 {
    let add: unsafe extern "C-unwind" fn(u64, *const crate::settings_page::Name) -> u64 = unsafe { f(build().text) };
    unsafe { add(node, &crate::settings_page::static_string(text)) }
}

/// The style laid over a box while the mouse is on it.
pub(crate) unsafe fn hovered(node: &mut u64, set: impl FnOnce(ui::Style)) {
    let unique: unsafe extern "C-unwind" fn(*mut u64) -> u64 = unsafe { f(build().unique) };
    let lay: unsafe extern "C-unwind" fn(u64, *mut u8) = unsafe { f(build().hover) };
    unsafe {
        let data = unique(node);
        ui::with_refinement(set, |r| lay(data, r));
    }
}

/// Whether the panel's hooks are in, so its boxes can be made (`gif_picker`).
pub(crate) fn ready() -> bool { PAIR.load(Ordering::Relaxed) != 0 }

/// Discord's zoom applied to a size in pixels.
pub(crate) unsafe fn scaled(px: f32) -> f32 { unsafe { f::<unsafe extern "C-unwind" fn(f32) -> f32>(build().scaled)(px) } }

/// Gives a box Vinny just made its click message. The box owns one count of
/// it, which its drop gives back; Vinny keeps its own, so it's never freed.
pub(crate) unsafe fn on_click(node: &mut u64, rc: u64, vtable: u64) {
    unsafe {
        match build().click {
            Click::Setter(at) => {
                (*(rc as *const AtomicU64)).fetch_add(1, Ordering::Relaxed);
                let set: unsafe extern "C-unwind" fn(*mut u64, u64, u64) = f(at);
                set(node, rc, vtable);
            }
            Click::Slot { at, .. } => if !fill(slot(node, at), rc, vtable) { taken(); }
        }
    }
}

/// Lets go of a box nothing will draw, and of all the boxes in it.
unsafe fn let_go(node: u64) {
    // With a setter there is no slot to look at, so no box is ever let go.
    let Click::Slot { free, .. } = build().click else { return };
    unsafe { give_back(node, f(free)) }
}

/// Gives back one count of a box, as Discord's own code does: the count is its first
/// word, and `free` gets a pointer to the handle of one at 0.
unsafe fn give_back(node: u64, free: unsafe extern "C-unwind" fn(*const u64)) {
    unsafe {
        let count = node as *mut u64;
        *count -= 1;
        if *count == 0 { free(&node); }
    }
}

/// Puts the message in an empty slot. One that isn't empty stays as it is
/// (false): whatever it holds is someone else's to drop.
unsafe fn fill(slot: *mut [u64; 2], rc: u64, vtable: u64) -> bool {
    unsafe {
        if !is_empty(slot) { return false; }
        (*(rc as *const AtomicU64)).fetch_add(1, Ordering::Relaxed);
        slot.write([rc, vtable]);
    }
    true
}

/// A bubble saying `text` above the button, shown while the mouse is on it:
/// an invisible layer over the button whose hover style makes it (and the
/// bubble in it) visible. The layer only notices the mouse; clicks still
/// reach the button. (Discord's group hover didn't fire here.)
unsafe fn tooltip(text: &'static str) -> u64 {
    unsafe { bubble_over(text, |strip| { strip.bottom_fraction(1.0).padding_bottom(8.0); }) }
}

/// The same with the bubble where `place` puts it (`image_filename.rs`: inside the top of a picture).
pub(crate) unsafe fn bubble_over(text: &'static str, place: impl FnOnce(&ui::Style)) -> u64 {
    watch_scrolling();
    unsafe {
        let mut layer = new();
        style(&mut layer).cover().opacity(0.0);
        // A wide strip above the layer, so the bubble can be centred in it.
        let mut strip = new();
        let at = style(&mut strip);
        at.absolute().left(-120.0).right(-120.0).flex_row().justify_center();
        place(&at);
        let mut bubble = new();
        style(&mut bubble).can_shrink().padding_sides(6.0, 10.0).radius(8.0)
            .background(themed("background-surface-highest", ui::Color(0.0, 0.0, 0.12, 1.0)))
            .border(1.0, themed("border-subtle", ui::Color(0.0, 0.0, 1.0, 0.08)))
            .text_color(themed("text-strong", ui::Color(0.0, 0.0, 0.98, 1.0))).text_size(14.0).medium();
        bubble = add_text(bubble, text);
        strip = child(strip, bubble);
        layer = child(layer, strip);
        hovered(&mut layer, |s| { s.opacity(1.0); });
        layer
    }
}

/// How long after the last turn of the wheel the list has come to rest.
const RESTED: std::time::Duration = std::time::Duration::from_millis(200);

/// gpui notices that the mouse left a box when the mouse moves, not when the box
/// does: a bubble in the chat stayed on a picture scrolled away from under the
/// mouse. So Discord's windows are drawn again once the scrolling rests, while a
/// plugin with bubbles in the chat is on. Called in a draw; watches once.
fn watch_scrolling() {
    static WATCHING: std::sync::Once = std::sync::Once::new();
    if cfg!(test) { return; }
    WATCHING.call_once(|| dispatch2::DispatchQueue::main().exec_async(|| {
        crate::overlay::take_wheel("chat-bubbles", |_, _| { scrolled(); false });
    }));
}

fn scrolled() {
    static TURNS: AtomicU64 = AtomicU64::new(0);
    static WAITING: AtomicBool = AtomicBool::new(false);
    if !crate::image_filename::on() && !crate::copy_file_contents::on() { return; }
    TURNS.fetch_add(1, Ordering::Relaxed);
    if WAITING.swap(true, Ordering::AcqRel) { return; }
    std::thread::spawn(|| {
        loop {
            let turns = TURNS.load(Ordering::Relaxed);
            std::thread::sleep(RESTED);
            if turns == TURNS.load(Ordering::Relaxed) { break; }
        }
        WAITING.store(false, Ordering::Release);
        if let Some((_, app)) = crate::question::windows().first() { crate::window_refresh::soon(*app); }
    });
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
unsafe extern "C-unwind" fn deliver(a0: u64, a1: u64, a2: u64, a3: u64) {
    let message = [a0, a1, a2, a3][build().message] as *const u64;
    if !message.is_null() && Some(unsafe { message.read() }) == message_rc() {
        crate::log("account panel: button clicked");
        return toggle();
    }
    let original: unsafe extern "C-unwind" fn(u64, u64, u64, u64) = unsafe { std::mem::transmute(DELIVER.load(Ordering::Relaxed) as usize) };
    unsafe { original(a0, a1, a2, a3) }
}

unsafe extern "C-unwind" fn pair(kind: u64, a1: u64, a2: u64, a3: u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(PAIR.load(Ordering::Relaxed) as usize) };
    let theirs = unsafe { original(kind, a1, a2, a3) };
    // Kind 0 is the mute pair.
    if kind & 1 != 0 || !ui::enabled() || !plugin_on() { return theirs; }
    let Some(on) = sharing() else { return theirs };
    research_at_draw();
    follow(research_stale().unwrap_or(on));
    if !shown() { return theirs; }
    // A button that can't be given its message isn't drawn.
    let Some(message) = message() else { return theirs };
    unsafe {
        TAKEN.store(false, Ordering::Relaxed);
        let button = button(on, message);
        let mut row = new();
        // One of these boxes would send someone else's message when clicked: none of
        // them is drawn this time, only Discord's own pair, as with the plugin off.
        // (Hiding the box wouldn't do: gpui still sets up a hidden box's keys.)
        if TAKEN.load(Ordering::Relaxed) {
            let_go(button);
            let_go(row);
            return theirs;
        }
        static DRAWN: AtomicU64 = AtomicU64::new(0);
        let number = store_number(STORE.load(Ordering::Relaxed)) as u64;
        let drawn = number << 1 | on as u64;
        if DRAWN.swap(drawn, Ordering::Relaxed) != drawn {
            crate::log(&format!("account panel: drawing the button, sharing {} (store #{number})", if on { "on" } else { "off" }));
        }
        style(&mut row).flex_row().center().gap(8.0);
        row = child(row, button);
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
    let (setting, names, lengths) = build().setting;
    let named = read_at::<8>(names + setting as u64 * 8).zip(read_at::<1>(lengths + setting as u64))
        .is_some_and(|(p, [n])| says(u64::from_le_bytes(p), n as usize, "status.show_current_game"));
    if !named { return Err("Discord numbers its settings differently".into()); }
    for (at, path) in build().icon_names.into_iter().zip(["icons/GameController.svg", "icons/Slash.svg"]) {
        if !says(BASE.load(Ordering::Relaxed) + at, path.len(), path) { return Err(format!("Discord's icons changed ({path})")); }
    }
    Ok(())
}

/// The build `m` is, if every function is as measured and can be hooked.
fn choose(m: &vinny_hook::macho::MachO) -> Result<usize, String> {
    let mut why = Vec::new();
    for (i, b) in BUILDS.iter().enumerate() {
        match b.ranges().into_iter().find(|&r| crate::settings_menu::section_hash(m, r) != Some(r.2)) {
            Some(r) => why.push(format!("{}: +{:#x}", b.name, r.0)),
            None => {
                for range in [b.pair, b.store, b.deliver] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
                return Ok(i);
            }
        }
    }
    Err(format!("this Discord's code isn't what Vinny knows ({})", why.join(", ")))
}

/// Watches the settings store Discord reads, on its own: which account is on
/// screen is needed by more than the panel's button (MessageLogger draws for
/// that account), so it doesn't wait for the panel's other hooks.
pub fn install_store(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let Some(b) = BUILDS.iter().find(|b| crate::settings_menu::section_hash(m, b.store) == Some(b.store.2)) else {
        return Err("this Discord reads its settings store elsewhere".into());
    };
    vinny_hook::points::hookable(m, m.text_base + b.store.0)?;
    match unsafe { vinny_hook::inline::probe((m.text_base + slide + b.store.0) as usize, 201, store_seen) } {
        Ok(h) => { std::mem::forget(h); Ok(()) }
        Err(e) => Err(format!("can't watch the settings store: {e}")),
    }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    CHOSEN.store(choose(m)?, Ordering::Relaxed);
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    check_numbers()?;
    let b = build();
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + b.deliver.0) as usize, deliver as *const () as usize)? };
    DELIVER.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + b.pair.0) as usize, pair as *const () as usize)? };
    PAIR.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    crate::log("hooked the account panel's mute button");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_goes_only_into_an_empty_slot() {
        let rc = [AtomicU64::new(1 << 32), AtomicU64::new(1)];
        let at = &rc as *const _ as u64;
        let mut slot = [0, 7];
        assert!(unsafe { fill(&mut slot, at, 9) });
        assert_eq!(slot, [at, 9]);
        assert_eq!(rc[0].load(Ordering::Relaxed), (1 << 32) + 1);
        // Taken already: the slot and the count stay as they are.
        let mut slot = [5, 6];
        assert!(!unsafe { fill(&mut slot, at, 9) });
        assert_eq!(slot, [5, 6]);
        assert_eq!(rc[0].load(Ordering::Relaxed), (1 << 32) + 1);
    }

    #[test]
    fn a_box_is_freed_with_its_last_count() {
        static FREED: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C-unwind" fn free(handle: *const u64) { FREED.store(unsafe { *handle }, Ordering::Relaxed); }
        // The only owner: Discord's free gets the handle of a box whose count is 0.
        let mut one = [1u64, 1, 0];
        let node = one.as_mut_ptr() as u64;
        unsafe { give_back(node, free) };
        assert_eq!(FREED.swap(0, Ordering::Relaxed), node);
        assert_eq!(unsafe { std::ptr::read_volatile(node as *const u64) }, 0);
        // Someone else still has it: one count less, nothing freed.
        let mut two = [2u64, 1, 0];
        let node = two.as_mut_ptr() as u64;
        unsafe { give_back(node, free) };
        assert_eq!(FREED.load(Ordering::Relaxed), 0);
        assert_eq!(unsafe { std::ptr::read_volatile(node as *const u64) }, 1);
    }

    #[test]
    fn every_build_is_complete() {
        for b in &BUILDS {
            assert!(b.ranges().iter().all(|r| r.0 < r.1 && r.2 != 0), "{}", b.name);
            assert!(b.message < 4, "{}", b.name);
            if let Click::Slot { at, .. } = b.click { assert_eq!(at % 8, 0, "{}", b.name); }
        }
        // What only one build has is guarded too.
        assert_eq!(BUILDS[0].ranges().len(), 15);
        assert_eq!(BUILDS[1].ranges().len(), 19);
        assert_eq!(BUILDS[2].ranges().len(), 23);
    }

    /// `cargo test -- --ignored the_frozen_build`, on a Mac with Vinny's kept
    /// copies of the stable builds.
    #[test]
    #[ignore]
    fn the_frozen_build_is_known() {
        let home = std::env::var("HOME").unwrap();
        for (version, at) in [("2.0.101652", 1), ("2.0.102170", 2)] {
            let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-{version}/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
            let m = vinny_hook::macho::MachO::parse(&file).unwrap();
            assert_eq!(choose(&m), Ok(at), "{version}");
        }
    }
}
