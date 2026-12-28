//! Redrawing every cached view of Discord's windows once: gpui's
//! `Window::refresh` (stable 2.0.102170, `+0xaa135e0`).
//!
//! A message row's notify marks the row and the views above it changed, not
//! the views inside it, so a cached child (the reaction bar: its own views,
//! seen live) replays its last frame. When MessageLogger changes a row's look
//! its reactions must change too: gray at once when the message is deleted,
//! as Vencord's CSS does. `refresh` sets the window's `refreshing` flag, which
//! the fork's cached prepaint (`+0xaa1c4c4`, the read at `+0xaa1df1c`) checks
//! with `dirty_views`, so every cached view renders again once, and asks for a
//! frame (`set_dirty` calls the platform waker). Discord calls it itself at the
//! start of a draw, in `dispatch_event` and on hover changes.
//!
//! `vault/Research/MessageLogger Media.md` § "Window refresh (agent 11)"
//! has 2.0.101652's addresses, `Port 989 UI.md` these:
//! - every live window comes from the App's window slots (`App+0x108` array,
//!   `+0x110` length; 16-byte slots: `Box<Window>` (0 while taken out for an
//!   update), then a u32 version, odd = occupied; slot 0 unused), as gpui's
//!   own RefreshWindows effect in `flush_effects` walks them;
//! - refresh panics in Discord's code (beyond `catch_unwind`) if the window's
//!   invalidator (`[w+0x3980]`, an `Rc<RefCell>`, borrow flag `+0x10`) is
//!   borrowed, and does nothing while drawing (phase `+0x70` 1 or 2). So it is
//!   called on the main thread outside any draw, only with the flag 0 and the
//!   phase 0; otherwise the pass is tried again a little later.
//!
//! **Rows of lists** [V]. A refresh draws a kept row again but doesn't make it again: `leyline`
//! draws a list through a view (`ListHolder`) that keeps each finished row (`ListRow`). Its row
//! closure ([`LIST_ROW`]) uses a row again while its place, width and revision are the same, and
//! with them a count that goes for all of Discord's looks. Discord raises that count when its
//! language or theme changes, before it draws its windows again ([`NEW_LOOKS`]: `count += 1`, a
//! thread-local of the main thread, nothing else). [`rows_soon`] does the same, so every list
//! makes the rows on screen anew, once. The count's other readers keep one thing each by it, so
//! nothing grows.
//!
//! Counts only in the log (D15).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use vinny_hook::inline::safe_read;

/// Stable 2.0.102170, (start, end, FNV of its code): `Window::refresh`,
const REFRESH: (u64, u64, u64) = (0xaa135e0, 0xaa13634, 0xe5da98b4f1a120f2);
/// `set_dirty` (it tail-calls; it wakes the platform for a frame),
const SET_DIRTY: (u64, u64, u64) = (0xa9d5d28, 0xa9d5f00, 0xbececf7ab3c387a2);
/// the cached prepaint that reads `refreshing`, the view prepaint that calls it,
/// `dirty_views.contains`,
const CACHED_PREPAINT: (u64, u64, u64) = (0xaa1c4c4, 0xaa1fe9c, 0x27aecdf5d8cc9d51);
const VIEW_PREPAINT: (u64, u64, u64) = (0xaa15104, 0xaa167cc, 0x36bf44a277000892);
const DIRTY_CONTAINS: (u64, u64, u64) = (0xa92c5dc, 0xa92c6e4, 0x2407d822007d6c58);
/// `flush_effects` (the window slots' layout), `is_paint` (the phase),
const FLUSH_EFFECTS: (u64, u64, u64) = (0xa9e3e30, 0xa9e62f0, 0x5234c0168526d2b4);
const IS_PAINT: (u64, u64, u64) = (0xa9dd81c, 0xa9dd85c, 0x5474f364629848e4);
/// notify (the same App), the draw and `draw_roots` (where the phase is set).
const NOTIFY: (u64, u64, u64) = (0xa9e8e0c, 0xa9e9438, 0xae773ede3239888a);
const DRAW: (u64, u64, u64) = (0xaa0db40, 0xaa1305c, 0x672140a9ad7eb370);
const DRAW_ROOTS: (u64, u64, u64) = (0xa9f67f4, 0xa9fbf1c, 0xbc17a96a425f7f98);
/// `()`: raises the count of Discord's looks; and the `ListHolder`'s row closure, relied on.
const NEW_LOOKS: (u64, u64, u64) = (0xa7170d0, 0xa71713c, 0xd9020f0e941431d2);
const LIST_ROW: (u64, u64, u64) = (0x97b7e48, 0x97b92a4, 0x1a4bd8d95d6fdc0c);
const GUARDS: [(u64, u64, u64); 12] = [NEW_LOOKS, LIST_ROW, REFRESH, SET_DIRTY, CACHED_PREPAINT, VIEW_PREPAINT, DIRTY_CONTAINS, FLUSH_EFFECTS, IS_PAINT, NOTIFY, DRAW, DRAW_ROOTS];

const APP_WINDOWS: u64 = 0x108;
const MAX_WINDOWS: u64 = 64;
const SLOT: u64 = 16;
const INVALIDATOR: u64 = 0x3980;
const BORROW: u64 = 0x10;
const PHASE: u64 = 0x70;

/// How often a pass that found a window busy is tried again, and how long after.
const TRIES: u32 = 10;
const AGAIN: Duration = Duration::from_millis(16);

type RefreshFn = unsafe extern "C-unwind" fn(u64);
static FUNC: AtomicU64 = AtomicU64::new(0);
/// A pass is on its way (many looks changing at once ask once).
static PENDING: AtomicBool = AtomicBool::new(false);
/// The next pass makes the rows of lists anew too.
static ROWS: AtomicBool = AtomicBool::new(false);
static NEW_LOOKS_FUNC: AtomicU64 = AtomicU64::new(0);
static APP: AtomicU64 = AtomicU64::new(0);
static TRIED: AtomicU32 = AtomicU32::new(0);

/// Finds `Window::refresh`, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    NEW_LOOKS_FUNC.store(m.text_base + slide + NEW_LOOKS.0, Ordering::Relaxed);
    FUNC.store(m.text_base + slide + REFRESH.0, Ordering::Relaxed);
    Ok(())
}

#[link(name = "System")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
    fn dispatch_time(when: u64, delta: i64) -> u64;
    fn dispatch_after_f(when: u64, queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
}

/// Every window of `app` (Discord's App) is drawn afresh soon, cached views
/// included. Any thread.
pub fn soon(app: u64) {
    if cfg!(test) || app == 0 || FUNC.load(Ordering::Relaxed) == 0 { return; }
    APP.store(app, Ordering::Relaxed);
    if PENDING.swap(true, Ordering::AcqRel) { return; }
    TRIED.store(0, Ordering::Relaxed);
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), pass) };
}

/// [`soon`], and the rows of Discord's lists (members, channels) are made anew, not only drawn
/// again: for what Vinny puts into a row while Discord makes it. Any thread. Dearer than
/// [`soon`]: only when something changed.
pub fn rows_soon(app: u64) {
    ROWS.store(true, Ordering::Release);
    soon(app);
}

/// The pass is over. True: rows were asked for while it ran, which it may have missed.
fn over() -> bool {
    // A swap, so that what was stored before a `soon` that found a pass on its way is seen.
    PENDING.swap(false, Ordering::AcqRel);
    ROWS.load(Ordering::Acquire)
}

fn word(at: u64) -> Option<u64> { safe_read(at, 8).map(|b| u64::from_le_bytes(b[..8].try_into().unwrap())) }

/// What one window needs before refresh may be called on it.
#[derive(Debug, PartialEq)]
enum Window { Ready, Busy, Unreadable }

/// The window's invalidator: unborrowed and not drawing.
fn window_state(borrow: Option<u64>, phase: Option<u8>) -> Window {
    match (borrow, phase) {
        (Some(0), Some(0)) => Window::Ready,
        (Some(_), Some(_)) => Window::Busy,
        _ => Window::Unreadable,
    }
}

/// The live windows in a slot array: (index, pointer) for occupied slots past 0.
fn live(slots: &[(u64, u32)]) -> Vec<u64> {
    slots.iter().skip(1).filter(|(w, version)| version % 2 == 1 && *w != 0).map(|s| s.0).collect()
}

/// Whether `window` is one of `app`'s live windows, in its slot (no window is taken out for an
/// update), and idle: its invalidator unborrowed and not drawing. From the main thread outside
/// any update (a block on the main queue).
pub fn is_idle(app: u64, window: u64) -> bool { window != 0 && windows(app).is_some_and(|w| w.contains(&window)) && ready(window) }

/// Whether `window` is still one of `app`'s windows; yes where that can't be told now.
pub fn is_open(app: u64, window: u64) -> bool { windows(app).is_none_or(|w| w.contains(&window)) }

/// [`is_idle`] for every window of `app`.
pub fn all_idle(app: u64) -> bool { windows(app).is_some_and(|w| w.into_iter().all(ready)) }

/// `app`'s live windows. `None`: unknown, or one is taken out for an update.
fn windows(app: u64) -> Option<Vec<u64>> {
    // The window layout is only known where this build's guards matched.
    if app == 0 || FUNC.load(Ordering::Relaxed) == 0 { return None; }
    let (array, len) = (word(app + APP_WINDOWS)?, word(app + APP_WINDOWS + 8)?);
    if len == 0 || len > MAX_WINDOWS { return None; }
    let bytes = safe_read(array, (len * SLOT) as usize)?;
    let slots: Vec<(u64, u32)> = bytes.chunks_exact(SLOT as usize)
        .map(|s| (u64::from_le_bytes(s[..8].try_into().unwrap()), u32::from_le_bytes(s[8..12].try_into().unwrap())))
        .collect();
    if slots.iter().skip(1).any(|(w, v)| v % 2 == 1 && *w == 0) { return None; }
    Some(live(&slots))
}

fn ready(window: u64) -> bool {
    let inv = word(window + INVALIDATOR).filter(|&i| i != 0);
    window_state(inv.and_then(|i| word(i + BORROW)), inv.and_then(|i| safe_read(i + PHASE, 1)).map(|b| b[0])) == Window::Ready
}

/// On the main queue: refreshes every window, or tries again if one is busy.
extern "C" fn pass(_: *mut u8) {
    let again = std::panic::catch_unwind(|| unsafe { refresh_all() }).unwrap_or(false);
    if !again {
        if over() { soon(APP.load(Ordering::Relaxed)); }
        return;
    }
    let n = TRIED.fetch_add(1, Ordering::Relaxed) + 1;
    if n >= TRIES {
        static GAVE_UP: AtomicU64 = AtomicU64::new(0);
        if GAVE_UP.fetch_add(1, Ordering::Relaxed) < 5 { crate::log(&format!("window refresh: a window stayed busy for {n} tries; reactions of a changed row may show their old look until it is drawn again")); }
        // Rows still asked for are made with the next pass.
        over();
        return;
    }
    unsafe { dispatch_after_f(dispatch_time(0, AGAIN.as_nanos() as i64), &raw const _dispatch_main_q, std::ptr::null_mut(), pass) };
}

/// True: try again (a window was busy or the slots unreadable).
///
/// # Safety
/// Main thread, outside any draw (a dispatch block).
unsafe fn refresh_all() -> bool {
    static DONE: AtomicU64 = AtomicU64::new(0);
    let f = FUNC.load(Ordering::Relaxed);
    let app = APP.load(Ordering::Relaxed);
    let (Some(array), Some(len)) = (word(app + APP_WINDOWS), word(app + APP_WINDOWS + 8)) else { return true };
    if len == 0 || len > MAX_WINDOWS { return true; }
    let Some(bytes) = safe_read(array, (len * SLOT) as usize) else { return true };
    let slots: Vec<(u64, u32)> = bytes.chunks_exact(SLOT as usize)
        .map(|s| (u64::from_le_bytes(s[..8].try_into().unwrap()), u32::from_le_bytes(s[8..12].try_into().unwrap())))
        .collect();
    let windows = live(&slots);
    // An occupied slot holding no window: taken out for an update right now.
    if slots.iter().skip(1).any(|(w, v)| v % 2 == 1 && *w == 0) { return true; }
    if ROWS.swap(false, Ordering::AcqRel) {
        let new_looks: unsafe extern "C-unwind" fn() = unsafe { std::mem::transmute(NEW_LOOKS_FUNC.load(Ordering::Relaxed) as usize) };
        unsafe { new_looks() };
    }
    // All or none: a window refreshed now and another later is fine, but each
    // must be checked right before its call (refresh only touches its own window).
    let mut busy = false;
    let mut done = 0;
    for w in windows {
        let inv = word(w + INVALIDATOR).filter(|&i| i != 0);
        let state = window_state(inv.and_then(|i| word(i + BORROW)), inv.and_then(|i| safe_read(i + PHASE, 1)).map(|b| b[0]));
        match state {
            Window::Ready => {
                let refresh: RefreshFn = unsafe { std::mem::transmute(f as usize) };
                unsafe { refresh(w) };
                done += 1;
            }
            Window::Busy | Window::Unreadable => busy = true,
        }
    }
    let n = DONE.fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 3 { crate::log(&format!("window refresh: {done} window(s) drawn afresh for a changed row ({n} so far)")); }
    busy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_idle_unborrowed_window_is_refreshed() {
        assert_eq!(window_state(Some(0), Some(0)), Window::Ready);
        assert_eq!(window_state(Some(1), Some(0)), Window::Busy, "borrowed: refresh would panic in Discord's code");
        assert_eq!(window_state(Some(u64::MAX), Some(0)), Window::Busy, "borrowed mutably");
        assert_eq!(window_state(Some(0), Some(1)), Window::Busy, "prepaint");
        assert_eq!(window_state(Some(0), Some(2)), Window::Busy, "paint");
        assert_eq!(window_state(Some(0), Some(3)), Window::Busy, "focus, at the draw's end");
        assert_eq!(window_state(None, Some(0)), Window::Unreadable);
        assert_eq!(window_state(Some(0), None), Window::Unreadable);
    }

    #[test]
    fn rows_asked_for_during_a_pass_get_another() {
        PENDING.store(true, Ordering::Relaxed);
        rows_soon(0);
        assert!(over() && !PENDING.load(Ordering::Relaxed));
        ROWS.store(false, Ordering::Relaxed);
    }

    #[test]
    fn the_live_windows_are_the_occupied_slots_past_the_first() {
        let slots = [(0x10, 1), (0x20, 1), (0x30, 2), (0, 3), (0x40, 5)];
        assert_eq!(live(&slots), [0x20, 0x40], "slot 0 unused; even version: free; 0: taken out");
        assert!(live(&[]).is_empty());
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        // What the reads rest on, decoded: refresh's loads and store, the slot walk.
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        assert_eq!(at(REFRESH.0), 0xf95cc008, "ldr x8, [x0, #0x3980]");
        assert_eq!(at(REFRESH.0 + 4), 0xf9400909, "ldr x9, [x8, #0x10]");
        let words: Vec<u32> = (REFRESH.0..REFRESH.1).step_by(4).map(at).collect();
        assert!(words.contains(&(0x3940_0000 | (PHASE as u32) << 10 | 8 << 5 | 9)), "ldrb w9, [x8, #0x70]: {words:x?}");
        assert!(words.contains(&0x52887a09), "mov w9, #0x43d0");
        // The count goes up by one, and the list's row closure asks for it and compares.
        let calls = |from: u64, to: u64| at(from) == 0x9400_0000 | ((to.wrapping_sub(from) / 4) as u32 & 0x3ff_ffff);
        assert_eq!(at(0xa7170e4), 0x11000408, "add w8, w0, #0x1");
        assert_eq!(at(0xa7170f8), 0xb9000008, "str w8, [x0]");
        assert!(calls(0x97b8e00, 0xa7170c4), "the list asks for the count");
        assert_eq!(at(0x97b8e08), 0x6b00011f, "cmp w8, w0");
        assert_eq!(at(0xa9e556c), 0xa950a728, "ldp x8, x9, [x25, #0x108]");
    }
}
