//! What Vinny's dialogs opened from the message bar share (`timestamp_picker.rs`,
//! `translate_dialog.rs`): which bar a button is in, the keyboard and wheel while a dialog is
//! open, work done once a window is idle, and drawn text that isn't `'static`.
//!
//! Nothing here runs by itself: a plugin's button or dialog calls it.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use block2::RcBlock;
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSPoint, NSRect, NSString};
use vinny::core::Outgoing;

use crate::question::Waiting;
use crate::ui;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
pub fn word(at: u64) -> Option<u64> { vinny_hook::inline::safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }

// ------------------------------------------------------------------ the bars

/// The chat panes whose bar has one of the buttons: (pane, window, app). Its place here is in the
/// button's action, so a press knows whose bar it was in (a thread beside its channel has one).
static BARS: Mutex<Vec<(Waiting, u64, u64)>> = Mutex::new(Vec::new());
pub const BARS_KEPT: usize = 64;

/// The number of the bar being drawn, from what Discord gives the bar's own buttons.
///
/// # Safety
/// From the bar's draw, with its arguments.
pub unsafe fn bar(pane: u64, window: u64, cx: u64) -> Option<usize> {
    let (channel, app) = (crate::question::pane_channel(pane)?, word(cx)?);
    let w = Waiting::of(Outgoing::Send, pane, channel, cx)?;
    let mut bars = lock(&BARS);
    Some(match bars.iter().position(|b| b.0.entity[0] == w.entity[0]) {
        Some(i) => { bars[i] = (w, window, app); i }
        None if bars.len() < BARS_KEPT => { bars.push((w, window, app)); bars.len() - 1 }
        // Closed panes stay in the list: the oldest places are used again.
        None => {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let i = NEXT.fetch_add(1, Ordering::Relaxed) as usize % BARS_KEPT;
            bars[i] = (w, window, app);
            i
        }
    })
}

/// The pane of a bar's number, if that bar is in this window.
pub fn bar_pane(bar: usize, window: u64, app: u64) -> Option<Waiting> {
    lock(&BARS).get(bar).filter(|b| b.1 == window && b.2 == app).map(|b| b.0)
}

/// Draws the message bars of `app` again.
///
/// # Safety
/// On Discord's UI thread, outside any draw, with Discord's App.
pub unsafe fn redraw_bars(app: u64) {
    let panes: Vec<u64> = lock(&BARS).iter().filter(|b| b.2 == app).map(|b| b.0.entity[0]).collect();
    // Only those still there (and not taken out for an update).
    for id in panes { if crate::question::entity(app, id).is_some() { crate::settings_page::notify_entity(app, id); } }
}

/// [`redraw_bars`] from any thread, soon.
pub fn redraw_bars_soon() {
    let mut windows: Vec<(u64, u64)> = lock(&BARS).iter().map(|b| (b.1, b.2)).collect();
    windows.sort_unstable();
    windows.dedup();
    for (window, app) in windows { from_queue(window, app, 0, Box::new(move || unsafe { redraw_bars(app) })); }
}

// ------------------------------------------------------------------ Discord's UI thread

/// Draws `window` again soon, from any thread.
pub fn redraw_soon(window: u64, app: u64) { from_queue(window, app, 0, Box::new(move || unsafe { crate::question::redraw(window, app) })); }

/// Runs `work` on Discord's UI thread once `window` is idle (outside any update or draw), trying
/// again for ten frames. Dropped if the window is gone.
pub fn from_queue(window: u64, app: u64, tries: u32, work: Box<dyn FnOnce() + Send>) {
    if cfg!(test) { return; }
    dispatch2::DispatchQueue::main().exec_async(move || {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if crate::window_refresh::is_idle(app, window) { return work(); }
            if tries < 10 { std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(16)); from_queue(window, app, tries + 1, work) }); }
            else { crate::log("dialogs: a window was busy or gone; a key or redraw was dropped"); }
        }));
    });
}

// ------------------------------------------------------------------ the Mac's side

/// Discord's window that has the keyboard (null: none). Main thread.
fn key_window() -> *mut AnyObject {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() { return std::ptr::null_mut(); }
        msg_send![app, keyWindow]
    }
}

/// Its number (0: none). macOS gives a number to one window only, where the address of a closed
/// one can come back as another's. Main thread.
pub fn key_window_number() -> isize {
    let window = key_window();
    if window.is_null() { 0 } else { unsafe { msg_send![window, windowNumber] } }
}

/// How tall what is in [`key_window`] is, in points (gpui's pixels). Main thread.
pub fn key_window_height() -> Option<f32> { unsafe { content_size(key_window()) }.map(|s| s.1) }

/// How wide and tall what is in the window of that number ([`key_window_number`]) is. Main thread.
pub fn window_size(number: isize) -> Option<(f32, f32)> {
    if number == 0 { return None; }
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() { return None; }
        content_size(msg_send![app, windowWithWindowNumber: number])
    }
}

unsafe fn content_size(window: *mut AnyObject) -> Option<(f32, f32)> {
    if window.is_null() { return None; }
    let view: Option<Retained<AnyObject>> = msg_send![window, contentView];
    let frame: NSRect = msg_send![&*view?, frame];
    (frame.size.width > 0.0 && frame.size.height > 0.0).then_some((frame.size.width as f32, frame.size.height as f32))
}

/// When the event AppKit is handling happened, in seconds since the Mac started. Main thread.
pub fn event_time() -> Option<f64> {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let event: *mut AnyObject = if app.is_null() { std::ptr::null_mut() } else { msg_send![app, currentEvent] };
        if event.is_null() { None } else { Some(msg_send![event, timestamp]) }
    }
}

/// How a box was pressed, from the event AppKit is handling: gpui calls a press from inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button { Left { shift: bool }, Right, Other }

pub fn pressed_with() -> Button {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let event: *mut AnyObject = if app.is_null() { std::ptr::null_mut() } else { msg_send![app, currentEvent] };
        if event.is_null() { return Button::Left { shift: false }; }
        button_of(msg_send![event, type], msg_send![event, modifierFlags])
    }
}

/// `NSEventType` 1 is the left button down, 3 the right, 25 any other.
fn button_of(kind: usize, flags: usize) -> Button {
    match kind {
        3 => Button::Right,
        25 => Button::Other,
        // Control-click is a right click on a Mac.
        1 if flags & CONTROL != 0 => Button::Right,
        1 => Button::Left { shift: flags & SHIFT != 0 },
        _ => {
            crate::log(&format!("dialogs: a press came with an event of kind {kind}, taken as a plain click"));
            Button::Left { shift: false }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Key { key: Key, repeat: bool },
    /// The wheel or trackpad: how far down what is shown moves, in pixels.
    Wheel(f32),
    /// The mouse, with its left button held: where in the window, from the bottom left.
    Drag(f32, f32),
    /// The left button was let go.
    Drop,
    /// A right click (or Control-click) begins: where in the window's content, from the top left.
    RightPress(f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key { Escape, Tab { back: bool }, Enter, Space, Left, Right, Up, Down, OpenCalendar, PageUp, PageDown, Erase,
    /// Command with a key that edits text: select all, copy, cut, paste, undo, to the start or end. With its letter, if it is one.
    Edit(Option<char>), Char(char), Other }

/// Which dialog a monitor is for.
type Owner = &'static str;

thread_local! {
    /// The monitors of the open dialogs (main thread only).
    static MONITORS: RefCell<Vec<(Owner, Retained<AnyObject>)>> = const { RefCell::new(Vec::new()) };
}

/// Hands the key presses of Discord's windows to `take` until [`stop_input`]: `(window number, input)`,
/// true when it was the dialog's (then it goes no further). The wheel too if `wheel`. Main thread.
pub fn take_input(owner: Owner, wheel: bool, take: fn(isize, Input) -> bool) { watch(owner, KEY_DOWN | if wheel { SCROLL_WHEEL } else { 0 }, take) }

/// [`take_input`] without the wheel, and with the mouse dragged and let go.
pub fn take_input_and_drags(owner: Owner, take: fn(isize, Input) -> bool) { watch(owner, KEY_DOWN | LEFT_DRAGGED | LEFT_UP, take) }

/// [`take_input`] with the wheel, and with the mouse dragged and let go.
pub fn take_all_input(owner: Owner, take: fn(isize, Input) -> bool) { watch(owner, KEY_DOWN | SCROLL_WHEEL | LEFT_DRAGGED | LEFT_UP, take) }

/// Hands the wheel alone to `take`, until [`stop_input`]. Main thread.
pub fn take_wheel(owner: Owner, take: fn(isize, Input) -> bool) { watch(owner, SCROLL_WHEEL, take) }

/// Hands right clicks to `take` as they begin, and keys and the wheel, until [`stop_input`]. Main thread.
pub fn take_right_presses(owner: Owner, take: fn(isize, Input) -> bool) { watch(owner, LEFT_DOWN | RIGHT_DOWN | KEY_DOWN | SCROLL_WHEEL, take) }

const LEFT_DOWN: u64 = 1 << 1;
const LEFT_UP: u64 = 1 << 2;
const RIGHT_DOWN: u64 = 1 << 3;
const LEFT_DRAGGED: u64 = 1 << 6;
const KEY_DOWN: u64 = 1 << 10;
const SCROLL_WHEEL: u64 = 1 << 22;

/// Hands presses to `take` before Discord gets them: `(window number, where in its content from the
/// top left, whether it is a right click)`. True: Discord never hears of it. Main thread.
pub fn take_presses(owner: Owner, take: fn(isize, (f32, f32), bool) -> bool) {
    monitor(owner, LEFT_DOWN | RIGHT_DOWN, move |event| unsafe { press_of(event) }.is_some_and(|(window, at, right)| take(window, at, right)));
}

/// Posts a left click at `at` (from the content's top left) in window `number` to the app's
/// own queue: Discord takes it as the mouse's. Main thread.
pub fn post_click(number: isize, at: (f32, f32)) {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let window: *mut AnyObject = if app.is_null() { std::ptr::null_mut() } else { msg_send![app, windowWithWindowNumber: number] };
        let Some((_, height)) = content_size(window) else { return };
        let location = NSPoint::new(at.0.into(), (height - at.1).into());
        // NSEventTypeLeftMouseDown, then Up.
        for kind in [1usize, 2] {
            let event: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), mouseEventWithType: kind, location: location,
                modifierFlags: 0usize, timestamp: 0.0f64, windowNumber: number, context: std::ptr::null_mut::<AnyObject>(),
                eventNumber: 0isize, clickCount: 1isize, pressure: 1.0f32];
            if let Some(event) = event { let _: () = msg_send![app, postEvent: &*event, atStart: false]; }
        }
    }
}

unsafe fn press_of(event: *mut AnyObject) -> Option<(isize, (f32, f32), bool)> {
    if event.is_null() { return None; }
    let button = button_of(msg_send![event, type], msg_send![event, modifierFlags]);
    let height = content_size(msg_send![event, window])?.1;
    let (x, y) = place(event);
    Some((msg_send![event, windowNumber], (x, height - y), button == Button::Right))
}

fn watch(owner: Owner, mask: u64, take: fn(isize, Input) -> bool) {
    monitor(owner, mask, move |event| unsafe { read(event) }.is_some_and(|(window, input)| take(window, input)));
}

/// `take`: true when Discord may not have the event.
fn monitor(owner: Owner, mask: u64, take: impl Fn(*mut AnyObject) -> bool + 'static) {
    stop_input(owner);
    let handler = RcBlock::new(move |event: *mut AnyObject| -> *mut AnyObject {
        let taken = catch_unwind(AssertUnwindSafe(|| take(event)));
        if taken.unwrap_or(false) { std::ptr::null_mut() } else { event }
    });
    let monitor: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: mask, handler: &*handler] };
    match monitor {
        Some(m) => { let _ = MONITORS.try_with(|k| if let Ok(mut k) = k.try_borrow_mut() { k.push((owner, m)); }); }
        None => crate::log(&format!("{owner}: macOS gave no key monitor; it works with the mouse only")),
    }
}

pub fn stop_input(owner: Owner) {
    let gone = MONITORS.try_with(|k| k.try_borrow_mut().ok().and_then(|mut k| { let i = k.iter().position(|m| m.0 == owner)?; Some(k.remove(i).1) })).ok().flatten();
    if let Some(m) = gone { let _: () = unsafe { msg_send![class!(NSEvent), removeMonitor: &*m] }; }
}

unsafe fn read(event: *mut AnyObject) -> Option<(isize, Input)> {
    if event.is_null() { return None; }
    let (kind, window): (usize, isize) = (msg_send![event, type], msg_send![event, windowNumber]);
    let input = match kind {
        1 | 3 => {
            if button_of(kind, msg_send![event, modifierFlags]) != Button::Right { return None; }
            let (x, y) = place(event);
            Input::RightPress(x, content_size(msg_send![event, window])?.1 - y)
        }
        2 => Input::Drop,
        6 => { let (x, y) = place(event); Input::Drag(x, y) }
        10 => {
            let (code, flags, repeat): (u16, usize, bool) = (msg_send![event, keyCode], msg_send![event, modifierFlags], msg_send![event, isARepeat]);
            let text: Option<Retained<NSString>> = msg_send![event, charactersIgnoringModifiers];
            Input::Key { key: key_of(code, flags, text.and_then(|t| t.to_string().chars().next()))?, repeat }
        }
        22 => {
            let (by, exact): (f64, bool) = (msg_send![event, scrollingDeltaY], msg_send![event, hasPreciseScrollingDeltas]);
            // A wheel counts in lines: gpui's are 20 pixels.
            Input::Wheel(-(by as f32) * if exact { 1.0 } else { 20.0 })
        }
        _ => return None,
    };
    Some((window, input))
}

/// Where in its window a mouse event was, from the bottom left.
unsafe fn place(event: *mut AnyObject) -> (f32, f32) {
    let at: NSPoint = msg_send![event, locationInWindow];
    (at.x as f32, at.y as f32)
}

/// Where the press AppKit is handling was, as [`Input::Drag`] says it: gpui calls a press from
/// inside it. `None`: it isn't handling a press of the left button.
pub fn pressed_at() -> Option<(f32, f32)> {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let event: *mut AnyObject = if app.is_null() { std::ptr::null_mut() } else { msg_send![app, currentEvent] };
        if event.is_null() { return None; }
        let kind: usize = msg_send![event, type];
        (kind == 1).then(|| place(event))
    }
}

/// Where the mouse is in the window with the keyboard, from the top left, whatever it does. Main thread.
pub fn mouse_at() -> Option<(f32, f32)> {
    let window = key_window();
    let size = unsafe { content_size(window) }?;
    let at: NSPoint = unsafe { msg_send![window, mouseLocationOutsideOfEventStream] };
    Some((at.x as f32, size.1 - at.y as f32))
}

/// Whether an input method is in the middle of a word in the window that has the keyboard: Enter,
/// Escape and Tab are its then. Main thread.
pub fn composing() -> bool {
    let window = key_window();
    if window.is_null() { return false; }
    unsafe {
        let first: *mut AnyObject = msg_send![window, firstResponder];
        if first.is_null() { return false; }
        let can: bool = msg_send![first, respondsToSelector: objc2::sel!(hasMarkedText)];
        can && msg_send![first, hasMarkedText]
    }
}

const SHIFT: usize = 1 << 17;
const CONTROL: usize = 1 << 18;

/// What a key means to a dialog. `None`: the app's own shortcuts, which go on (quit, close,
/// hide, minimise, switch windows). Any other key stops here, so nothing is typed behind it.
fn key_of(code: u16, flags: usize, c: Option<char>) -> Option<Key> {
    const OPTION: usize = 1 << 19;
    const COMMAND: usize = 1 << 20;
    if flags & COMMAND != 0 {
        return match c.map(|c| c.to_ascii_lowercase()) {
            Some('q' | 'w' | 'h' | 'm' | '`') => None,
            Some(c @ ('a' | 'c' | 'v' | 'x' | 'z')) => Some(Key::Edit(Some(c))),
            _ if matches!(code, 51 | 117 | 123 | 124) => Some(Key::Edit(None)),
            _ => Some(Key::Other),
        };
    }
    Some(match code {
        53 => Key::Escape,
        48 => Key::Tab { back: flags & SHIFT != 0 },
        36 | 76 => Key::Enter,
        49 => Key::Space,
        123 => Key::Left,
        124 => Key::Right,
        125 if flags & OPTION != 0 => Key::OpenCalendar,
        125 => Key::Down,
        126 => Key::Up,
        116 => Key::PageUp,
        121 => Key::PageDown,
        51 | 117 => Key::Erase,
        _ => match c { Some(c) if flags & CONTROL == 0 && !c.is_control() => Key::Char(c), _ => Key::Other },
    })
}

// ------------------------------------------------------------------ drawing

/// Drawn text must be `'static`. This keeps the last 1024 pieces used and frees older ones: a
/// frame draws under 200, and a piece is only read while its frame and the next are built.
pub fn shown(text: &str) -> &'static str {
    static KEPT: Mutex<std::collections::VecDeque<Box<str>>> = Mutex::new(std::collections::VecDeque::new());
    let mut kept = lock(&KEPT);
    let found = kept.iter().rposition(|k| &**k == text);
    let string = found.and_then(|i| kept.remove(i)).unwrap_or_else(|| text.into());
    if kept.len() >= 1024 { kept.pop_front(); }
    // SAFETY: see above. The text is on the heap: moving its box doesn't move it.
    let text: &'static str = unsafe { &*(&*string as *const str) };
    kept.push_back(string);
    text
}

/// A box that takes its own presses (the card behind doesn't see them).
pub unsafe fn pressable(action: u64) -> ui::Div {
    let mut b = ui::div();
    ui::block_mouse(&mut b);
    ui::on_press(&mut b, action);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A method macOS doesn't have throws, and that ends Discord.
    #[test]
    fn macos_has_the_methods_called_on_it() {
        use objc2::sel;
        #[link(name = "AppKit", kind = "framework")]
        unsafe extern "C" {}
        for (class, methods) in [
            (class!(NSApplication), &[sel!(keyWindow), sel!(windowWithWindowNumber:), sel!(currentEvent)][..]),
            (class!(NSWindow), &[sel!(contentView), sel!(firstResponder), sel!(windowNumber), sel!(mouseLocationOutsideOfEventStream)]),
            (class!(NSEvent), &[sel!(type), sel!(window), sel!(windowNumber), sel!(modifierFlags), sel!(timestamp), sel!(locationInWindow), sel!(keyCode), sel!(isARepeat),
                sel!(charactersIgnoringModifiers), sel!(scrollingDeltaY), sel!(hasPreciseScrollingDeltas)]),
        ] {
            for m in methods { assert!(class.instance_method(*m).is_some(), "{class} has no {m}"); }
        }
    }

    #[test]
    fn keys_as_macos_names_them() {
        assert_eq!(key_of(53, 0, Some('\u{1b}')), Some(Key::Escape));
        assert_eq!(key_of(48, 1 << 17, Some('\u{19}')), Some(Key::Tab { back: true }));
        assert_eq!(key_of(125, 1 << 19, None), Some(Key::OpenCalendar));
        assert_eq!(key_of(18, 0, Some('1')), Some(Key::Char('1')));
        assert_eq!(key_of(12, 1 << 20, Some('q')), None, "Command-Q still quits");
        assert_eq!(key_of(9, 1 << 20, Some('v')), Some(Key::Edit(Some('v'))), "for a text box; the other dialogs do nothing with it");
        assert_eq!(key_of(123, 1 << 20, Some('\u{f702}')), Some(Key::Edit(None)));
        assert_eq!(key_of(40, 1 << 20, Some('k')), Some(Key::Other));
        assert_eq!(key_of(0, 1 << 18, Some('a')), Some(Key::Other));
    }

    #[test]
    fn buttons_as_macos_names_them() {
        assert_eq!(button_of(1, 0), Button::Left { shift: false });
        assert_eq!(button_of(1, SHIFT | 0x102), Button::Left { shift: true });
        assert_eq!(button_of(3, 0), Button::Right);
        assert_eq!(button_of(1, CONTROL), Button::Right, "a control-click");
        assert_eq!(button_of(25, 0), Button::Other);
        assert_eq!(button_of(13, 0), Button::Left { shift: false });
    }

    /// Real events, which are never posted anywhere.
    #[test]
    fn events_are_read_as_macos_makes_them() {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" { fn CGEventCreateScrollWheelEvent2(source: *const u8, units: u32, wheels: u32, w1: i32, w2: i32, w3: i32) -> *mut std::ffi::c_void; }
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" { fn CFRelease(it: *const std::ffi::c_void); }
        let none: *mut AnyObject = std::ptr::null_mut();
        let text = NSString::from_str("s");
        unsafe {
            let key: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), keyEventWithType: 10usize, location: NSPoint::new(0.0, 0.0), modifierFlags: 0usize, timestamp: 0f64,
                windowNumber: 0isize, context: none, characters: &*text, charactersIgnoringModifiers: &*text, isARepeat: true, keyCode: 1u16];
            assert_eq!(read(Retained::as_ptr(&key.unwrap()) as *mut _), Some((0, Input::Key { key: Key::Char('s'), repeat: true })));
            let mouse: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), mouseEventWithType: 1usize, location: NSPoint::new(0.0, 0.0), modifierFlags: SHIFT, timestamp: 0f64,
                windowNumber: 0isize, context: none, eventNumber: 0isize, clickCount: 1isize, pressure: 1f32];
            let mouse = mouse.unwrap();
            assert_eq!(read(Retained::as_ptr(&mouse) as *mut _), None, "a press isn't the monitor's");
            assert_eq!(button_of(msg_send![&*mouse, type], msg_send![&*mouse, modifierFlags]), Button::Left { shift: true });
            let drag = |kind: usize| -> Option<Retained<AnyObject>> { msg_send![class!(NSEvent), mouseEventWithType: kind, location: NSPoint::new(12.0, 34.0), modifierFlags: 0usize, timestamp: 0f64,
                windowNumber: 0isize, context: none, eventNumber: 0isize, clickCount: 1isize, pressure: 1f32] };
            assert_eq!(read(Retained::as_ptr(&drag(6).unwrap()) as *mut _), Some((0, Input::Drag(12.0, 34.0))));
            assert_eq!(read(Retained::as_ptr(&drag(2).unwrap()) as *mut _), Some((0, Input::Drop)));
            // Three pixels up: what is shown moves up by three.
            let raw = CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 1, 3, 0, 0);
            assert!(!raw.is_null());
            let make: unsafe extern "C" fn(*const objc2::runtime::AnyClass, objc2::runtime::Sel, *mut std::ffi::c_void) -> *mut AnyObject = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
            let wheel = make(class!(NSEvent), objc2::sel!(eventWithCGEvent:), raw);
            assert_eq!(read(wheel), Some((0, Input::Wheel(-3.0))));
            CFRelease(raw);
            assert_eq!(read(std::ptr::null_mut()), None);
        }
    }

    #[test]
    fn drawn_text_is_kept_and_reused() {
        let a = shown("a made-up time");
        assert_eq!(shown("a made-up time").as_ptr(), a.as_ptr());
        for i in 0..1000 { shown(&format!("other {i}")); }
        assert_eq!(a, "a made-up time");
    }
}
