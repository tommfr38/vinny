//! Clicks on chat messages, for MessageClickActions (stable 2.0.102170).
//!
//! While Discord draws a chat row it builds one box for the message itself
//! (`+0x67317a0`) and gives it the hover handler that shows the message's
//! toolbar, with the message's id in it: `+0x66a69f8 (box, &closure) -> box`,
//! called from that one place. Vinny runs first there and gives the same box a
//! mouse-down and a mouse-up listener, as Discord's own `on_mouse_down` does.
//! So a click counts exactly where the toolbar shows, and the id comes from the
//! same call as the box. The day and "New" dividers drawn in the same row are
//! outside that box.
//!
//! Vinny's listeners act on the way up ("bubble"), where the boxes inside the
//! message come first: links, pictures, avatars, reactions and buttons stop a
//! click they handled, so it never gets here. A click under a pointing-hand
//! cursor is left alone too. `vault/Research/Message Click Actions - Clicks.md`
//! has the addresses and what each was read from.
//!
//! No key but Backspace is looked at, and nothing about a message is logged.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use vinny::core::{MessageClick, MessageClicks};
use vinny_hook::inline::safe_read;

use crate::message_actions::{self, Ctx};

type Range = (u64, u64, u64);

/// Gives the message's box its hover handler: (box, &closure), the box again through x8.
const HOVER: Range = (0x66a69f8, 0x66a6aa0, 0x622d7bba7b79e3a3);
/// The message renderer, `HOVER`'s only caller (what the closure holds),
const RENDERER: Range = (0x67317a0, 0x6733d34, 0x46ec59c87cbe3be3);
/// where the closure goes in the box, `Vec::push` for listeners, and whether the mouse is on a hitbox.
const SET_HOVER: Range = (0x65e22d4, 0x65e2384, 0x77cd0ef93bd9b0c6);
const LISTEN: Range = (0xdc10738, 0xdc107b4, 0xd02d2da183d6b4ea);
const HOVERED: Range = (0xa9ede7c, 0xa9edf3c, 0x863983e2a81cd66e);
/// Relied on: gpui turning a box's listeners into the window's (the two lists' places, the events).
const PAINT_LISTENERS: Range = (0xab33400, 0xab355cc, 0xac5a929573e25fc2);
const GUARDS: [Range; 6] = [HOVER, RENDERER, SET_HOVER, LISTEN, HOVERED, PAINT_LISTENERS];

/// The message id in the hover closure.
const CLOSURE_MESSAGE: u64 = 0x58;
/// gpui's `Interactivity`: `mouse_down_listeners`, `mouse_up_listeners`.
const MOUSE_DOWN: usize = 0x198;
const MOUSE_UP: usize = 0x1b0;
/// `MouseButton::Left` as this build stores it.
const LEFT: u8 = 2;
/// How far the mouse may move between press and release, in pixels: more is
/// selecting text, not a click.
const STILL: f32 = 5.0;
const BACKSPACE: u16 = 51;

static LISTEN_AT: AtomicU64 = AtomicU64::new(0);
static HOVERED_AT: AtomicU64 = AtomicU64::new(0);

// ------------------------------------------------------------------ what the plugin wants

/// Whether a plugin wants clicks: read first, everywhere.
static WANTED: AtomicBool = AtomicBool::new(false);
static CLICKS: Mutex<Option<MessageClicks>> = Mutex::new(None);

/// What clicks do now (none: nothing). From any thread; takes effect at once.
pub fn set(clicks: Option<MessageClicks>) {
    let was = std::mem::replace(&mut *CLICKS.lock().unwrap_or_else(|e| e.into_inner()), clicks);
    WANTED.store(clicks.is_some(), Ordering::Release);
    if cfg!(test) || LISTEN_AT.load(Ordering::Relaxed) == 0 { return; }
    // Rows on screen were drawn without listeners. (Switched off, theirs do nothing.)
    if was.is_none() && clicks.is_some() && let Some(app) = crate::message_row::any_app() { crate::window_refresh::soon(app); }
    follow_backspace();
}

fn clicks() -> Option<MessageClicks> { *CLICKS.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + HOVER.0)?;
    let base = m.text_base + slide;
    HOVERED_AT.store(base + HOVERED.0, Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::probe((base + HOVER.0) as usize, 0, on_box)? };
    std::mem::forget(hook);
    LISTEN_AT.store(base + LISTEN.0, Ordering::Release);
    // The plugins started before this.
    follow_backspace();
    Ok(())
}

// ------------------------------------------------------------------ the listeners

fn word(at: u64) -> Option<u64> { Some(u64::from_le_bytes(safe_read(at, 8)?.try_into().ok()?)) }

/// What a message's two listeners hold. Plain data in the system's memory, which
/// Discord frees with the listener (its allocator is the system's).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target { message: u64, row: u64, row_view: u64 }

/// `Box<dyn Fn>`'s table: drop, size, align, call_once, call_mut, call.
#[repr(C)]
struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}

unsafe extern "C" fn nothing_to_drop(_: *mut u8) {}
const SIZE: *const () = std::mem::size_of::<Target>() as *const ();
const ALIGN: *const () = std::mem::align_of::<Target>() as *const ();
static DOWN: VTable = VTable([nothing_to_drop as *const (), SIZE, ALIGN, down as *const (), down as *const (), down as *const ()]);
static UP: VTable = VTable([nothing_to_drop as *const (), SIZE, ALIGN, up as *const (), up as *const (), up as *const ()]);

unsafe extern "C" { fn malloc(n: usize) -> *mut std::ffi::c_void; }

type ListenFn = unsafe extern "C-unwind" fn(*mut u8, *mut Target, *const VTable);

/// Discord gives a message's box its hover handler (while drawing the row).
extern "C" fn on_box(_: u64, regs: *const [u64; 9]) {
    if !WANTED.load(Ordering::Acquire) { return; }
    let _ = catch_unwind(|| unsafe {
        let listen = LISTEN_AT.load(Ordering::Acquire);
        if listen == 0 { return; }
        let Some(message) = word((*regs)[1] + CLOSURE_MESSAGE) else { return };
        // The chat row being drawn must be this message's. Other lists (pins, search,
        // the inbox) aren't drawn by the chat's row and get no listeners.
        let Some(row) = crate::message_row::drawing_row() else { return };
        if row.message != message || message == 0 {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| crate::log("message clicks: a row drew another message than its own; clicks on it do nothing"));
            return;
        }
        let Some(inner) = interactivity((*regs)[0]) else { return };
        let listen: ListenFn = std::mem::transmute(listen as usize);
        add_listeners(inner as *mut u8, Target { message, row: row.entity, row_view: row.view }, listen);
    });
}

/// A box's `Interactivity`, as Discord's own getter (`+0xab74b48`) checks and reads it.
fn interactivity(div: u64) -> Option<u64> {
    let arena = word(div)?;
    if arena != 0 && safe_read(arena + 0x10, 1)?[0] & 1 == 0 { return None; }
    word(div + 8).filter(|&i| i != 0)
}

unsafe fn add_listeners(interactivity: *mut u8, target: Target, listen: ListenFn) {
    for (at, table) in [(MOUSE_DOWN, &DOWN), (MOUSE_UP, &UP)] {
        let data = malloc(std::mem::size_of::<Target>()) as *mut Target;
        // With no memory the message just doesn't react: a release needs its press.
        if data.is_null() { return; }
        data.write(target);
        listen(interactivity.add(at), data, table);
    }
}

/// gpui's `MouseDownEvent` and `MouseUpEvent`, as far as both are the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Event { pub(crate) x: f32, pub(crate) y: f32, count: u64, pub(crate) button: u8, ctrl: bool, shift: bool }

pub(crate) fn event(at: u64) -> Option<Event> {
    let b = safe_read(at, 0x18)?;
    let px = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    Some(Event { x: px(0), y: px(4), count: u64::from_le_bytes(b[8..16].try_into().unwrap()), button: b[0x10], ctrl: b[0x11] == 1, shift: b[0x13] == 1 })
}

/// A press on a message, until its release.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Press { message: u64, row: u64, window: u64, x: f32, y: f32 }

thread_local! {
    /// The left button's last press, if it was on a message (Discord's UI thread).
    static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
}

unsafe fn hovered(hitbox: u64, window: u64) -> bool {
    let f = HOVERED_AT.load(Ordering::Relaxed);
    if f == 0 { return false; }
    let f: unsafe extern "C-unwind" fn(u64, u64) -> bool = std::mem::transmute(f as usize);
    f(hitbox, window)
}

unsafe extern "C-unwind" fn down(data: *const Target, at: u64, phase: u64, hitbox: u64, window: u64, _app: u64) {
    if !WANTED.load(Ordering::Acquire) { return; }
    // On the way down (1, "capture") every message hears of a press: the last one is over,
    // also if whatever handles this one keeps it to itself.
    if phase as u8 != 0 { PRESS.set(None); return; }
    let target = *data;
    let on = hovered(hitbox, window);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(e) = event(at) else { return };
        if !on || e.button != LEFT || pointing_hand() { return; }
        PRESS.set(Some(Press { message: target.message, row: target.row, window, x: e.x, y: e.y }));
    }));
}

unsafe extern "C-unwind" fn up(data: *const Target, at: u64, phase: u64, hitbox: u64, window: u64, app: u64) {
    if phase as u8 != 0 || !WANTED.load(Ordering::Acquire) { return; }
    let target = *data;
    if !hovered(hitbox, window) { return; }
    let click = catch_unwind(AssertUnwindSafe(|| {
        let e = event(at)?;
        if e.button != LEFT { return None; }
        let press = PRESS.take()?;
        if !same_click(&press, &target, window, &e) { return None; }
        let clicks = clicks()?;
        let backspace = backspace_held();
        if !((backspace && clicks.delete) || e.count >= 2) || pointing_hand() { return None; }
        Some((clicks, e, backspace))
    }));
    let Ok(Some((clicks, e, backspace))) = click else { return };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let ctx = Ctx { message: target.message, row: target.row, row_view: target.row_view, window, app };
        let Some(message) = message_actions::facts(&ctx) else { return };
        // In the open edit box Backspace erases and a click moves the caret: not a delete.
        if message.id != target.message || (backspace && message.editing) { return; }
        let click = MessageClick { count: e.count.min(u32::MAX as u64) as u32, backspace, ctrl: e.ctrl, shift: e.shift, message };
        let Some(action) = clicks.decide(&click) else { return };
        message_actions::act(&ctx, &click.message, action);
    }));
}

/// Whether a release belongs to the press before it: the same message in the same
/// row, and the mouse stayed where it was.
fn same_click(press: &Press, target: &Target, window: u64, up: &Event) -> bool {
    let (dx, dy) = (up.x - press.x, up.y - press.y);
    press.message == target.message && press.row == target.row && press.window == window && dx * dx + dy * dy <= STILL * STILL
}

/// Whether the cursor is the hand Discord shows over what a click opens. Its own code
/// asks AppKit for the cursor the same way.
fn pointing_hand() -> bool {
    if cfg!(test) { return false; }
    unsafe {
        let now: *mut AnyObject = msg_send![class!(NSCursor), currentCursor];
        let hand: *mut AnyObject = msg_send![class!(NSCursor), pointingHandCursor];
        !now.is_null() && now == hand
    }
}

// ------------------------------------------------------------------ Backspace

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" { fn CGEventSourceKeyState(source: i32, key: u16) -> bool; }

/// The key as the Mac has it now, whoever has the keyboard.
fn key_down_now() -> bool {
    /// kCGEventSourceStateCombinedSessionState
    const SESSION: i32 = 0;
    !cfg!(test) && unsafe { CGEventSourceKeyState(SESSION, BACKSPACE) }
}

/// Backspace, from the key presses Discord got.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Held {
    down: bool,
    /// The Mac's own answer said "down" during a press once, so its "up" can be believed.
    /// Else only the key presses count (should macOS ever refuse the question).
    mac_answers: bool,
}

impl Held {
    fn pressed(&mut self, now: bool) { self.down = true; self.mac_answers |= now; }
    fn released(&mut self) { self.down = false; }
    /// Never stuck: a release Discord didn't get shows in `now`.
    fn held(&mut self, now: bool) -> bool {
        if self.mac_answers && !now { self.down = false; }
        self.down
    }
}

/// What listens for the key: AppKit's monitor, and the two "Discord lost the keyboard" notices.
struct Watch { monitor: Retained<AnyObject>, notices: Vec<Retained<AnyObject>> }

thread_local! {
    static HELD: Cell<Held> = const { Cell::new(Held { down: false, mac_answers: false }) };
    static PRESSED_AT: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

fn with_held<T>(f: impl FnOnce(&mut Held) -> T) -> T {
    let mut held = HELD.get();
    let out = f(&mut held);
    HELD.set(held);
    out
}

fn backspace_held() -> bool { with_held(|h| h.down && h.held(key_down_now())) || research_held() }

/// For tests on screen by a tool that can't hold a key while it clicks: with
/// `VINNY_RESEARCH_BACKSPACE` set, a press counts as held for 3 seconds, and each press and
/// release is logged. Never set in a normal launch.
fn research() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VINNY_RESEARCH_BACKSPACE").is_some())
}

fn research_held() -> bool {
    research() && PRESSED_AT.get().is_some_and(|at| at.elapsed().as_secs() < 3)
}

fn note_key(down: bool) {
    if !research() { return; }
    if down { PRESSED_AT.set(Some(std::time::Instant::now())); }
    let held = HELD.get();
    crate::log(&format!("message clicks (research): Backspace {}, the Mac answers: {}, counts as held: {}",
        if down { "down" } else { "up" }, held.mac_answers, with_held(|h| h.down && h.held(key_down_now()))));
}

/// Watches the key while a plugin wants clicks (held, it also stops an edit or a reply),
/// and only then. Any thread.
fn follow_backspace() {
    if cfg!(test) { return; }
    dispatch2::DispatchQueue::main().exec_async(|| {
        let _ = catch_unwind(|| {
            let wanted = LISTEN_AT.load(Ordering::Acquire) != 0 && clicks().is_some();
            WATCH.with(|w| {
                let mut w = w.borrow_mut();
                match (wanted, w.is_some()) {
                    (true, false) => *w = watch(),
                    (false, true) => if let Some(old) = w.take() { unwatch(old); },
                    _ => {}
                }
            });
        });
    });
}

/// Main thread. The events go on to Discord untouched.
fn watch() -> Option<Watch> {
    const KEY_DOWN: u64 = 1 << 10;
    const KEY_UP: u64 = 1 << 11;
    let keys = RcBlock::new(|event: *mut AnyObject| -> *mut AnyObject {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if event.is_null() { return; }
            let (kind, code): (usize, u16) = unsafe { (msg_send![event, type], msg_send![event, keyCode]) };
            if code != BACKSPACE { return; }
            match kind {
                10 => { with_held(|h| h.pressed(key_down_now())); note_key(true); }
                11 => { with_held(Held::released); note_key(false); }
                _ => {}
            }
        }));
        event
    });
    let monitor: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: KEY_DOWN | KEY_UP, handler: &*keys] };
    let Some(monitor) = monitor else {
        crate::log("message clicks: macOS gave no key monitor; Backspace and a click won't delete");
        return None;
    };
    let mut notices = vec![];
    for name in ["NSApplicationDidResignActiveNotification", "NSWindowDidResignKeyNotification"] {
        let lost = RcBlock::new(|_: *mut AnyObject| { let _ = catch_unwind(|| with_held(Held::released)); });
        let notice: Option<Retained<AnyObject>> = unsafe {
            let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
            msg_send![center, addObserverForName: &*NSString::from_str(name), object: std::ptr::null_mut::<AnyObject>(), queue: std::ptr::null_mut::<AnyObject>(), usingBlock: &*lost]
        };
        notices.extend(notice);
    }
    Some(Watch { monitor, notices })
}

fn unwatch(old: Watch) {
    unsafe {
        let _: () = msg_send![class!(NSEvent), removeMonitor: &*old.monitor];
        let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
        for notice in &old.notices { let _: () = msg_send![center, removeObserver: &**notice]; }
    }
    with_held(Held::released);
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: Target = Target { message: 7, row: 0x1_0000_0003, row_view: 0x5000 };

    /// gpui's `Vec<Box<dyn Fn>>::push`, for lists that never grow here.
    unsafe extern "C-unwind" fn push(list: *mut u8, data: *mut Target, table: *const VTable) {
        let list = list as *mut u64;
        let slot = (*list.add(1) as *mut u64).add(2 * *list.add(2) as usize);
        slot.write(data as u64);
        slot.add(1).write(table as u64);
        *list.add(2) += 1;
    }

    #[test]
    fn a_box_gets_one_press_and_one_release_listener() {
        unsafe extern "C" { fn free(p: *mut std::ffi::c_void); }
        let (mut downs, mut ups) = ([0u64; 2], [0u64; 2]);
        let mut inner = [0u64; 0x4f8 / 8];
        for (at, room) in [(MOUSE_DOWN, &mut downs), (MOUSE_UP, &mut ups)] {
            inner[at / 8] = 1;
            inner[at / 8 + 1] = room.as_mut_ptr() as u64;
        }
        unsafe { add_listeners(inner.as_mut_ptr() as *mut u8, TARGET, push) };
        assert_eq!((inner[MOUSE_DOWN / 8 + 2], inner[MOUSE_UP / 8 + 2]), (1, 1));
        assert_eq!((downs[1], ups[1]), (&DOWN as *const VTable as u64, &UP as *const VTable as u64));
        assert_ne!(downs[0], ups[0], "each owns its data: Discord frees both");
        for data in [downs[0], ups[0]] {
            unsafe { assert_eq!(*(data as *const Target), TARGET); free(data as *mut _); }
        }
        assert_eq!((DOWN.0[1] as usize, DOWN.0[2] as usize), (24, 8), "what Discord frees it with");
    }

    #[test]
    fn a_box_of_a_cleared_arena_is_left_alone() {
        let live = [0u64, 0, 1];
        let cleared = [0u64, 0, 0];
        assert_eq!(interactivity([live.as_ptr() as u64, 0x40].as_ptr() as u64), Some(0x40));
        assert_eq!(interactivity([cleared.as_ptr() as u64, 0x40].as_ptr() as u64), None);
        assert_eq!(interactivity([0u64, 0x40].as_ptr() as u64), Some(0x40), "not from an arena");
        assert_eq!(interactivity([0u64, 0].as_ptr() as u64), None);
    }

    #[test]
    fn an_event_reads_as_discord_lays_it_out() {
        let mut b = [0u8; 0x18];
        b[0..4].copy_from_slice(&12.5f32.to_le_bytes());
        b[4..8].copy_from_slice(&40f32.to_le_bytes());
        b[8] = 2;
        b[0x10] = LEFT;
        b[0x13] = 1;
        let e = event(b.as_ptr() as u64).unwrap();
        assert_eq!(e, Event { x: 12.5, y: 40.0, count: 2, button: LEFT, ctrl: false, shift: true });
    }

    #[test]
    fn only_a_press_and_release_on_the_same_still_message_is_a_click() {
        let press = Press { message: 7, row: TARGET.row, window: 1, x: 10.0, y: 10.0 };
        let up = Event { x: 12.0, y: 13.0, count: 1, button: LEFT, ctrl: false, shift: false };
        assert!(same_click(&press, &TARGET, 1, &up));
        assert!(!same_click(&press, &Target { message: 8, ..TARGET }, 1, &up), "the row shows another message by now");
        assert!(!same_click(&press, &Target { row: 5, ..TARGET }, 1, &up), "another row");
        assert!(!same_click(&press, &TARGET, 2, &up), "another window");
        assert!(!same_click(&press, &TARGET, 1, &Event { x: 30.0, ..up }), "text was selected");
    }

    #[test]
    fn every_press_ends_the_one_before() {
        WANTED.store(true, Ordering::Release);
        PRESS.set(Some(Press { message: 7, row: TARGET.row, window: 1, x: 0.0, y: 0.0 }));
        unsafe { down(&TARGET, 0, 1, 0, 1, 0) };
        assert_eq!(PRESS.get(), None);
        WANTED.store(false, Ordering::Release);
    }

    #[test]
    fn backspace_is_never_stuck() {
        let mut h = Held::default();
        assert!(!h.held(true), "down before Discord had the keyboard: not a delete");
        h.pressed(true);
        assert!(h.held(true));
        assert!(!h.held(false), "the release went to another app");
        assert!(!h.held(true), "and it takes a new press");
        h.pressed(true);
        h.released();
        assert!(!h.held(true));
        // macOS not answering: the key presses alone.
        let mut h = Held::default();
        h.pressed(false);
        assert!(h.held(false));
        h.released();
        assert!(!h.held(false));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + HOVER.0).unwrap();
        // What the reads rest on, decoded.
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        let calls = |o: u64| { let w = at(o); assert_eq!(w >> 26, 0x25, "a bl at +{o:#x}"); (o as i64 + (((w & 0x3ff_ffff) << 6) as i32 >> 4) as i64) as u64 };
        assert_eq!(calls(0x67331e4), HOVER.0, "the renderer calls it");
        assert_eq!(at(0x6733168), 0xf94002d8, "ldr x24, [x22]: the message's id");
        assert_eq!(at(0x67331e0), 0x913c03e1, "add x1, sp, #0xf00: the closure");
        assert_eq!(at(0x67331a8), 0xf907aff8, "str x24, [sp, #0xf58]: the id at +0x58 in it");
        assert_eq!(calls(0x66a6a38), SET_HOVER.0);
    }
}
