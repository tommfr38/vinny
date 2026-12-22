//! SendTimestamps' "Timestamp Picker" (Vencord's `PickerModal`), opened by its button in the
//! message bar (`composer.rs`): a date and time, the nine formats as Discord writes them, Copy
//! and Insert.
//!
//! Stable 2.0.101989; research, evidence and how to find each address again:
//! `vault/Research/SendTimestamps Calendar.md`.
//!
//! - **Drawn** over the window like Vinny's other dialogs, by the root's draw (`question.rs`).
//! - **The previews** are Discord's own text for `<t:…:x>` (`FORMAT`), in Discord's language,
//!   time zone and 12/24-hour setting (`CONTEXT`, read once when the picker opens).
//! - **Insert** is what Discord's own pickers call on the chat box: `INSERT` puts text at the
//!   caret (over a selection) and `FOCUS` gives the box the keyboard, inside an update of the
//!   chat pane whose bar was clicked. The rest of the text, its undo and the reply stay.
//! - **Keys** come from an AppKit monitor that is there only while the picker is open, for its
//!   window only. The chat box keeps its caret and never sees them.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use block2::RcBlock;
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::NSString;
use vinny::core::Outgoing;
use vinny::plugins::send_timestamps::local_to_utc;

use crate::composer::themed;
use crate::question::Waiting;
use crate::timestamp_input::{date, days, grid_start, markdown, month_after, Fields, Locale, Part, Piece, Wall, FORMATS};
use crate::ui;

type Range = (u64, u64, u64);

/// Discord's text for a timestamp: `(locale, length, zone, 24 hours, time s, format char, now s)
/// -> String` through x8. What a message's `<t:…>` and Discord's own timestamp editor show.
const FORMAT: Range = (0xe9298d8, 0xe929a14, 0x1cfa22e8b5696cf3);
/// What `FORMAT` needs, `(&client) -> {zone, locale, length, 24 hours}` through x8: a zone that
/// lives as long as Discord, a built-in locale name and a byte. Nothing in it is to be freed.
const CONTEXT: Range = (0x90f3ce8, 0x90f3de8, 0xd3189075a63dedb6);
/// `RichTextState`: text at the caret, `(state, text, length, &cx)`; and the keyboard to the box,
/// `(state, window, app)`.
const INSERT: Range = (0xa12e1a4, 0xa12e404, 0x1ebbf7b3f3e14eaa);
const FOCUS: Range = (0xa12e194, 0xa12e1a4, 0x73956cfbb1df3c03);
/// As in `drive_upload.rs`: the box's weak handle, Discord's free, and the client of a Context.
const DOWNGRADE: Range = (0xab29d18, 0xab29d50, 0xd4eeebe9097f943f);
const FREE: Range = (0x50630c8, 0x5063114, 0xecded33f6dbd295c);
const CLIENT: Range = (0x3d06ea0, 0x3d06f2c, 0xf218e637aa17a800);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
const CALLED: [Range; 8] = [FORMAT, CONTEXT, INSERT, FOCUS, DOWNGRADE, FREE, CLIENT, CLIENT_REF];
/// Relied on, not called: Discord's own picker insert, which calls `DOWNGRADE`, `INSERT` and
/// `FOCUS` on the pane's box this way; where `CONTEXT` gets its values; Discord's timestamp
/// label, which hands them to `FORMAT`; and the bar's button loop, which gives a button the pane,
/// the window and the pane's Context.
const MEANING: [Range; 5] = [
    (0x3b717fc, 0x3b7193c, 0xa9a099cffda9399d),
    (0xbbce22c, 0xbbce40c, 0xeca991aeb70c3ab1),
    (0x61dedb4, 0x61deef4, 0x0e6296d2c05cd715),
    (0xd6daa40, 0xd6daa5c, 0xd1f0fe7471e3e934),
    (0x3c9bb14, 0x3c9bd4c, 0x97d11b93f02831b2),
];

/// The pane's box, its text and its type (as `drive_upload.rs`).
const PANE_BOX: u64 = 0x1a80;
const BOX_TEXT: u64 = 0x38;
const RICH_TEXT: [u64; 2] = [0x3506f3ce1040e63f, 0x960ca65a8c998c7a];

type Format = unsafe extern "C-unwind" fn(u64, u64, u64, u64, i64, u32, i64) -> Owned;
type ContextOf = unsafe extern "C-unwind" fn(u64) -> Context;
type Insert = unsafe extern "C-unwind" fn(u64, *const u8, usize, *const [u64; 5]);
type Focus = unsafe extern "C-unwind" fn(u64, u64, u64);
type Downgrade = unsafe extern "C-unwind" fn(u64) -> [u64; 4];
type Free = unsafe extern "C-unwind" fn(*mut u8, usize, usize);
type Client = unsafe extern "C-unwind" fn(*const [u64; 5]) -> u64;
type ClientRef = unsafe extern "C-unwind" fn(u64) -> u64;
type TypeIdOf = unsafe extern "C-unwind" fn(u64) -> [u64; 3];

/// A Rust `String` as Discord lays it out.
#[repr(C)]
struct Owned { cap: usize, ptr: *mut u8, len: usize }

#[repr(C)]
#[derive(Clone, Copy)]
struct Context { zone: u64, locale: u64, len: u64, h24: u64 }

static AT: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
fn at(i: usize) -> usize { AT[i].load(Ordering::Relaxed) as usize }

/// SendTimestamps runs (fed by the vinny thread).
static ON: AtomicBool = AtomicBool::new(false);
/// The picker or its toast is on screen somewhere.
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
fn say(line: &str) { crate::log(&format!("timestamp picker: {line}")); }
fn word(at: u64) -> Option<u64> { vinny_hook::inline::safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }

/// Whether the picker works on this build.
pub fn ready() -> bool { at(0) != 0 }

// ------------------------------------------------------------------ the bars

/// The chat panes whose bar has the button: (pane, window, app). Its place here is in the
/// button's action, so a press knows whose bar it was in (a thread beside its channel has one).
static BARS: Mutex<Vec<(Waiting, u64, u64)>> = Mutex::new(Vec::new());
const BARS_KEPT: usize = 64;

/// The action of the button in the bar being drawn, from what Discord gives the bar's own
/// buttons. `None` where the picker can't work.
///
/// # Safety
/// From the bar's draw, with its arguments.
pub unsafe fn button_action(pane: u64, window: u64, cx: u64) -> Option<u64> {
    if at(0) == 0 { return None; }
    let (channel, app) = (crate::question::pane_channel(pane)?, word(cx)?);
    let w = Waiting::of(Outgoing::Send, pane, channel, cx)?;
    let mut bars = lock(&BARS);
    let i = match bars.iter().position(|b| b.0.entity[0] == w.entity[0]) {
        Some(i) => { bars[i] = (w, window, app); i }
        None if bars.len() < BARS_KEPT => { bars.push((w, window, app)); bars.len() - 1 }
        // Closed panes stay in the list: the oldest places are used again.
        None => {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let i = NEXT.fetch_add(1, Ordering::Relaxed) as usize % BARS_KEPT;
            bars[i] = (w, window, app);
            i
        }
    };
    Some(OPEN | i as u64)
}

// ------------------------------------------------------------------ the picker's state

/// What the keyboard is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop { Segment(usize), Calendar, Format(usize), Copy, Insert, Close }

/// The calendar that drops down: the month it shows, and where its time columns start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Popup { year: i32, month: u32, hour: u32, minute: u32, opened: usize }

/// Everything but where it is: what keys and presses change.
#[derive(Clone, Debug)]
struct Form { locale: Locale, fields: Fields, format: usize, stop: Stop, ring: bool, popup: Option<Popup> }

struct Picker {
    w: Waiting,
    window: u64,
    app: u64,
    /// Its `NSWindow`, whose keys it takes.
    ns_window: usize,
    context: Context,
    form: Form,
    /// The time as last drawn: what Copy and Insert use, as Vencord's do.
    time: i64,
    /// Copy was pressed with the mouse, which may have taken the keyboard from the box.
    refocus: bool,
    since: Instant,
    going: Option<Instant>,
}
static PICKER: Mutex<Option<Picker>> = Mutex::new(None);

/// "Copied to clipboard!": its window, app and when it appeared.
static TOAST: Mutex<Option<(u64, u64, Instant)>> = Mutex::new(None);
const TOAST_MS: f32 = 3000.0;

fn update_active() { ACTIVE.store(lock(&PICKER).is_some() || lock(&TOAST).is_some(), Ordering::Relaxed); }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key { Escape, Tab { back: bool }, Enter, Space, Left, Right, Up, Down, OpenCalendar, PageUp, PageDown, Erase, Char(char), Other }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome { Nothing, Redraw, Close, Copy, Insert }

impl Form {
    fn new(locale: Locale) -> Form {
        // Vencord's start: nothing in the input, format "f".
        Form { locale, fields: Fields::default(), format: 7, stop: Stop::Segment(0), ring: false, popup: None }
    }

    /// `Math.round((new Date(value).getTime() || Date.now()) / 1000)`.
    fn time(&self, now_ms: i64, offset: &dyn Fn(i64) -> i64) -> i64 {
        let now = (now_ms + 500).div_euclid(1000);
        // `|| Date.now()`: the very second 0 counts as nothing too.
        self.fields.value(self.locale.h24).map(|w| local_to_utc(w.local(), offset)).filter(|&t| t != 0).unwrap_or(now)
    }

    fn stops(&self) -> Vec<Stop> {
        (0..self.locale.parts().len()).map(Stop::Segment).chain([Stop::Calendar])
            .chain((0..FORMATS.len()).map(Stop::Format)).chain([Stop::Copy, Stop::Insert, Stop::Close]).collect()
    }

    fn part(&self) -> Option<Part> {
        match self.stop { Stop::Segment(i) => self.locale.parts().get(i).copied(), _ => None }
    }

    fn go(&mut self, to: Stop) {
        if let Some(part) = self.part() { self.fields.finish(part, self.locale.h24); }
        self.stop = to;
    }

    /// One segment left or right, staying in the field.
    fn beside(&mut self, by: isize) {
        if let Stop::Segment(i) = self.stop {
            let to = i.saturating_add_signed(by).min(self.locale.parts().len().saturating_sub(1));
            self.go(Stop::Segment(to));
        }
    }

    /// Opens the calendar on the field's month and time (now where it has none), or closes it.
    fn toggle_calendar(&mut self, now: Wall) {
        static OPENED: AtomicU64 = AtomicU64::new(0);
        self.popup = match self.popup {
            Some(_) => None,
            None => {
                let (year, month, _) = self.fields.date().unwrap_or((now.year, now.month, now.day));
                let (hour, minute) = (self.fields.hour(self.locale.h24).unwrap_or(now.hour), self.fields.minute().unwrap_or(now.minute));
                Some(Popup { year, month, hour, minute, opened: OPENED.fetch_add(1, Ordering::Relaxed) as usize })
            }
        };
    }

    /// A day picked: the time becomes now's where there is none, as in the browser.
    fn pick_day(&mut self, day: i64, now: Wall) {
        let (y, m, d) = date(day);
        if !(1..=9999).contains(&y) { return; }
        self.fields.set_date(y, m, d);
        self.fill_time(now);
        if let Some(p) = &mut self.popup { (p.year, p.month) = (y, m); }
    }

    fn fill_time(&mut self, now: Wall) {
        if self.fields.hour(self.locale.h24).is_none() { self.fields.set_hour(now.hour, self.locale.h24); }
        if self.fields.minute().is_none() { self.fields.set_minute(now.minute); }
    }

    fn fill_date(&mut self, now: Wall) {
        if self.fields.date().is_none() { self.fields.set_date(now.year, now.month, now.day); }
    }

    fn pick_time(&mut self, hour: Option<u32>, minute: Option<u32>, now: Wall) {
        self.fill_date(now);
        self.fill_time(now);
        if let Some(h) = hour { self.fields.set_hour(h, self.locale.h24); }
        if let Some(m) = minute { self.fields.set_minute(m); }
    }

    fn key(&mut self, key: Key, now: Wall) -> Outcome {
        if let Some(popup) = self.popup {
            let day = |by: i64| { let (y, m, d) = self.fields.date().unwrap_or((now.year, now.month, now.day)); days(y, m, d) + by };
            match key {
                // Escape closes what is on top first.
                Key::Escape | Key::Enter | Key::Space | Key::OpenCalendar => self.popup = None,
                Key::Left => self.pick_day(day(-1), now),
                Key::Right => self.pick_day(day(1), now),
                Key::Up => self.pick_day(day(-7), now),
                Key::Down => self.pick_day(day(7), now),
                Key::PageUp | Key::PageDown => {
                    let (year, month) = month_after(popup.year, popup.month, if key == Key::PageUp { -1 } else { 1 });
                    self.popup = Some(Popup { year, month, ..popup });
                }
                Key::Tab { .. } => { self.popup = None; return self.key(key, now); }
                _ => return Outcome::Nothing,
            }
            return Outcome::Redraw;
        }
        self.ring = true;
        let part = self.part();
        match key {
            Key::Escape => return Outcome::Close,
            Key::Tab { back } => {
                let stops = self.stops();
                let i = stops.iter().position(|&s| s == self.stop).unwrap_or(0);
                self.go(stops[(i + if back { stops.len() - 1 } else { 1 }) % stops.len()]);
            }
            Key::OpenCalendar if part.is_some() || self.stop == Stop::Calendar => self.toggle_calendar(now),
            Key::Enter | Key::Space => match self.stop {
                Stop::Segment(_) if key == Key::Space => self.toggle_calendar(now),
                Stop::Segment(_) => return Outcome::Nothing,
                Stop::Calendar => self.toggle_calendar(now),
                Stop::Format(i) => self.format = i,
                Stop::Copy => return Outcome::Copy,
                Stop::Insert => return Outcome::Insert,
                Stop::Close => return Outcome::Close,
            },
            Key::Left => self.beside(-1),
            Key::Right => self.beside(1),
            Key::Up | Key::Down => match part {
                Some(p) => self.fields.step(p, key == Key::Up, self.locale.h24, now.year),
                None => return Outcome::Nothing,
            },
            Key::Erase => match part { Some(p) => self.fields.clear(p), None => return Outcome::Nothing },
            Key::Char(c) => {
                let Some(p) = part else { return Outcome::Nothing };
                if let Some(d) = c.to_digit(10) {
                    if self.fields.digit(p, d, self.locale.h24) { self.beside(1); }
                } else if self.fields.letter(p, c, &self.locale.half) {
                } else if self.locale.pieces.iter().any(|x| matches!(x, Piece::Text(t) if t.contains(c))) {
                    // A separator moves on.
                    self.beside(1);
                } else { return Outcome::Nothing; }
            }
            _ => return Outcome::Nothing,
        }
        Outcome::Redraw
    }

    /// A press inside the card.
    fn press(&mut self, action: u64, now: Wall) -> Outcome {
        self.ring = false;
        let n = action & 0xffff;
        match action & !0xffff {
            CLOSE | AROUND => return Outcome::Close,
            COPY => { self.go(Stop::Copy); return Outcome::Copy; }
            INSERT_PRESS => return Outcome::Insert,
            // Outside the calendar: it closes.
            CARD => { if self.popup.take().is_none() { return Outcome::Nothing; } }
            CALENDAR => { self.go(Stop::Calendar); self.toggle_calendar(now); }
            SEGMENT => { self.popup = None; if (n as usize) < self.locale.parts().len() { self.go(Stop::Segment(n as usize)); } }
            FORMAT_PRESS => { self.popup = None; if (n as usize) < FORMATS.len() { self.format = n as usize; self.go(Stop::Format(n as usize)); } }
            MONTH => if let Some(p) = &mut self.popup { (p.year, p.month) = month_after(p.year, p.month, if n == 0 { -1 } else { 1 }); },
            DAY => if let Some(p) = self.popup && n < 42 { self.pick_day(grid_start(p.year, p.month, self.locale.first_weekday) + n as i64, now); },
            HOUR if n < 24 => self.pick_time(Some(n as u32), None, now),
            MINUTE if n < 60 => self.pick_time(None, Some(n as u32), now),
            HALF => {
                let hour = self.fields.hour(self.locale.h24).unwrap_or(now.hour);
                self.pick_time(Some(hour % 12 + if n == 1 { 12 } else { 0 }), None, now);
            }
            TODAY => {
                self.fields.set(now, self.locale.h24);
                if let Some(p) = &mut self.popup { (p.year, p.month) = (now.year, now.month); }
            }
            CLEAR => { self.fields = Fields::default(); self.popup = None; }
            _ => return Outcome::Nothing,
        }
        Outcome::Redraw
    }
}

fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }
fn offset(t: i64) -> i64 { crate::rpc::local_offset_s(t).unwrap_or(0) }
fn now_wall() -> Wall { let now = now_ms().div_euclid(1000); Wall::at(now + offset(now)) }

// ------------------------------------------------------------------ presses

/// Presses: a tag none of Vinny's other actions has, then which (and which one of them).
const TAG: u64 = 0x5449_4d45_0000_0000;
const CLOSE: u64 = TAG | 0x1_0000;
const AROUND: u64 = TAG | 0x2_0000;
const CARD: u64 = TAG | 0x3_0000;
const COPY: u64 = TAG | 0x4_0000;
const INSERT_PRESS: u64 = TAG | 0x5_0000;
const CALENDAR: u64 = TAG | 0x6_0000;
const SEGMENT: u64 = TAG | 0x7_0000;
const FORMAT_PRESS: u64 = TAG | 0x8_0000;
const MONTH: u64 = TAG | 0x9_0000;
const DAY: u64 = TAG | 0xa_0000;
const HOUR: u64 = TAG | 0xb_0000;
const MINUTE: u64 = TAG | 0xc_0000;
const HALF: u64 = TAG | 0xd_0000;
const TODAY: u64 = TAG | 0xe_0000;
const CLEAR: u64 = TAG | 0xf_0000;
/// The calendar itself, which does nothing.
const POPUP: u64 = TAG | 0x10_0000;
/// The bar's button: `OPEN | n`, the n-th of `BARS`.
const OPEN: u64 = TAG | 0x11_0000;

/// Whether a press is the picker's.
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// The picker's presses, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    let done = catch_unwind(AssertUnwindSafe(|| {
        if action & !0xffff == OPEN { return unsafe { open((action & 0xffff) as usize, window, app) }; }
        let outcome = {
            let mut picker = lock(&PICKER);
            let Some(p) = picker.as_mut().filter(|p| p.window == window && p.app == app && p.going.is_none()) else { return };
            p.refocus |= action == COPY;
            p.form.press(action, now_wall())
        };
        unsafe { act(outcome, window, app) };
    }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

/// Does what a key or a press asked for.
///
/// # Safety
/// On Discord's UI thread, outside any update of the chat pane or a draw, with a live window.
unsafe fn act(outcome: Outcome, window: u64, app: u64) {
    match outcome {
        Outcome::Nothing => return,
        Outcome::Redraw => {}
        Outcome::Close => close(window, app),
        Outcome::Copy => {
            let text = lock(&PICKER).as_ref().map(|p| markdown(p.time, FORMATS[p.form.format]));
            if let Some(text) = text { copy(text, window, app); }
        }
        Outcome::Insert => {
            let Some((w, text)) = lock(&PICKER).as_ref().map(|p| (p.w, markdown(p.time, FORMATS[p.form.format]) + " ")) else { return };
            let mut put = false;
            let ran = crate::question::with_pane(app, &w, &mut |pane, _| put = unsafe { in_box(pane, app, window, Some(&text)) });
            match (ran, put) {
                (Ok(()), true) => say("inserted at the caret"),
                (Ok(()), false) => say("nothing was inserted: Discord's box didn't take it"),
                (Err(why), _) => say(&format!("nothing was inserted: {why}")),
            }
            if let Some(p) = lock(&PICKER).as_mut() { p.refocus = false; }
            close(window, app);
        }
    }
    crate::question::redraw(window, app);
}

/// Starts closing it. The box gets the keyboard back if a button had taken it.
unsafe fn close(window: u64, app: u64) {
    let closed = lock(&PICKER).as_mut().filter(|p| p.going.is_none()).map(|p| { p.going = Some(Instant::now()); p.form.popup = None; (p.w, p.refocus) });
    stop_keys();
    if let Some((w, true)) = closed { let _ = crate::question::with_pane(app, &w, &mut |pane, _| { unsafe { in_box(pane, app, window, None) }; }); }
}

/// Puts `text` at the caret of the pane's box (over what is selected), and gives the box the
/// keyboard: what Discord's own pickers do (`+0x3b717fc`). Whether the text is there after.
///
/// # Safety
/// Inside an update of `pane`, on Discord's UI thread, with its window.
unsafe fn in_box(pane: u64, app: u64, window: u64, text: Option<&str>) -> bool {
    let Some((state, vtable)) = word(pane + PANE_BOX).and_then(|id| crate::question::entity(app, id)) else { return false };
    let Some(type_of) = word(vtable + 0x18).filter(|&f| f != 0) else { return false };
    let type_of: TypeIdOf = std::mem::transmute(type_of as usize);
    if type_of(state)[..2] != RICH_TEXT || at(0) == 0 { return false; }
    let mut there = true;
    if let Some(text) = text {
        // The box's Context: the App, then a weak handle to its state (its count left up: a few
        // bytes per insert, as the settings' text fields do).
        let downgrade: Downgrade = std::mem::transmute(at(4));
        let weak = downgrade(pane + PANE_BOX);
        let insert: Insert = std::mem::transmute(at(2));
        insert(state, text.as_ptr(), text.len(), &[app, weak[0], weak[1], weak[2], weak[3]]);
        let now = word(state + BOX_TEXT).zip(word(state + BOX_TEXT + 8)).filter(|n| n.1 < 1 << 20).and_then(|(ptr, len)| vinny_hook::inline::safe_read(ptr, len as usize));
        there = now.is_some_and(|b| b.windows(text.len()).any(|w| w == text.as_bytes()));
    }
    let focus: Focus = std::mem::transmute(at(3));
    focus(state, window, app);
    there
}

/// Vencord's `copyWithToast`: off Discord's UI thread, then "Copied to clipboard!".
fn copy(text: String, window: u64, app: u64) {
    std::thread::spawn(move || {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let copied = Command::new("/usr/bin/pbcopy").stdin(Stdio::piped()).spawn().is_ok_and(|mut c| {
            let wrote = c.stdin.take().is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok());
            c.wait().is_ok_and(|s| s.success()) && wrote
        });
        say(if copied { "copied" } else { "couldn't copy to the clipboard" });
        if !copied { return; }
        *lock(&TOAST) = Some((window, app, Instant::now()));
        update_active();
        redraw_soon(window, app);
        // Drawn once more when it is time to go: its fade asks for its own frames from there.
        std::thread::sleep(Duration::from_millis(TOAST_MS as u64 + 20));
        redraw_soon(window, app);
    });
}

fn redraw_soon(window: u64, app: u64) { from_queue(window, app, 0, Box::new(move || unsafe { crate::question::redraw(window, app) })); }

/// Runs `work` on Discord's UI thread once `window` is idle (outside any update or draw), trying
/// again for ten frames. Dropped if the window is gone.
fn from_queue(window: u64, app: u64, tries: u32, work: Box<dyn FnOnce() + Send>) {
    if cfg!(test) { return; }
    dispatch2::DispatchQueue::main().exec_async(move || {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if crate::window_refresh::is_idle(app, window) { return work(); }
            if tries < 10 { std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(16)); from_queue(window, app, tries + 1, work) }); }
            else { say("the window was busy or gone; a key or redraw was dropped"); }
        }));
    });
}

/// The bar's button: opens the picker for the pane whose bar it is in.
unsafe fn open(bar: usize, window: u64, app: u64) {
    if !ON.load(Ordering::Relaxed) || at(0) == 0 || !crate::question::can_ask() { return; }
    let Some(w) = lock(&BARS).get(bar).filter(|b| b.1 == window && b.2 == app).map(|b| b.0) else { return say("the bar that was pressed isn't known; nothing opened") };
    if lock(&PICKER).as_ref().is_some_and(|p| p.window == window && p.going.is_none()) { return; }
    let mut context = None;
    let ran = crate::question::with_pane(app, &w, &mut |_, cx| unsafe {
        let (client, client_ref, of): (Client, ClientRef, ContextOf) = (std::mem::transmute(at(6)), std::mem::transmute(at(7)), std::mem::transmute(at(1)));
        context = Some(of(client_ref(client(cx))));
    });
    let (Ok(()), Some(context)) = (ran, context) else { return say(&format!("not opened: {}", ran.err().unwrap_or("no date format"))) };
    let form = Form::new(system_locale());
    *lock(&PICKER) = Some(Picker { w, window, app, ns_window: key_window(), context, form, time: 0, refocus: false, since: Instant::now(), going: None });
    update_active();
    take_keys();
    say("opened");
    crate::question::redraw(window, app);
}

/// Follows SendTimestamps running (the vinny thread's loop). Off: the picker goes at once.
pub fn follow(running: bool) {
    if !ON.swap(running, Ordering::Relaxed) || running { return; }
    let gone = lock(&PICKER).take().map(|p| (p.window, p.app));
    update_active();
    if let Some((window, app)) = gone {
        say("SendTimestamps was switched off; closed");
        if !cfg!(test) { dispatch2::DispatchQueue::main().exec_async(|| { let _ = catch_unwind(stop_keys); }); }
        redraw_soon(window, app);
    }
}

// ------------------------------------------------------------------ the Mac's side

thread_local! {
    /// The key monitor, while the picker is open (main thread only).
    static KEYS: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

fn key_window() -> usize {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() { return 0; }
        let window: *mut AnyObject = msg_send![app, keyWindow];
        window as usize
    }
}

/// Hands the picker's window's key presses to the picker until [`stop_keys`].
fn take_keys() {
    stop_keys();
    const KEY_DOWN: u64 = 1 << 10;
    let handler = RcBlock::new(|event: *mut AnyObject| -> *mut AnyObject {
        // Null: the key goes no further.
        if catch_unwind(AssertUnwindSafe(|| unsafe { key_down(event) })).unwrap_or(false) { std::ptr::null_mut() } else { event }
    });
    let monitor: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: KEY_DOWN, handler: &*handler] };
    if monitor.is_none() { say("macOS gave no key monitor; it works with the mouse only"); }
    let _ = KEYS.try_with(|k| if let Ok(mut k) = k.try_borrow_mut() { *k = monitor; });
}

fn stop_keys() {
    let monitor = KEYS.try_with(|k| k.try_borrow_mut().ok().and_then(|mut k| k.take())).ok().flatten();
    if let Some(m) = monitor { let _: () = unsafe { msg_send![class!(NSEvent), removeMonitor: &*m] }; }
}

/// A key press anywhere in Discord. True: it was the picker's.
unsafe fn key_down(event: *mut AnyObject) -> bool {
    if event.is_null() { return false; }
    let window: *mut AnyObject = msg_send![event, window];
    let (code, flags, repeat): (u16, usize, bool) = (msg_send![event, keyCode], msg_send![event, modifierFlags], msg_send![event, isARepeat]);
    let text: Option<Retained<NSString>> = msg_send![event, charactersIgnoringModifiers];
    let Some(key) = key_of(code, flags, text.and_then(|t| t.to_string().chars().next())) else { return false };
    let mut picker = lock(&PICKER);
    let Some(p) = picker.as_mut().filter(|p| p.going.is_none() && p.ns_window == window as usize && p.ns_window != 0) else { return false };
    // A question over it, or a held Enter or Space: not again.
    if crate::question::is_open_in(p.window) { return false; }
    if repeat && matches!(key, Key::Enter | Key::Space | Key::Escape) { return true; }
    let outcome = p.form.key(key, now_wall());
    let (window, app) = (p.window, p.app);
    drop(picker);
    if outcome != Outcome::Nothing { from_queue(window, app, 0, Box::new(move || unsafe { act(outcome, window, app) })); }
    true
}

/// What a key means to the picker. `None`: the app's own shortcuts, which go on (quit, close,
/// hide, minimise, switch windows). Any other key stops here, so nothing is typed behind it.
fn key_of(code: u16, flags: usize, c: Option<char>) -> Option<Key> {
    const SHIFT: usize = 1 << 17;
    const CONTROL: usize = 1 << 18;
    const OPTION: usize = 1 << 19;
    const COMMAND: usize = 1 << 20;
    if flags & COMMAND != 0 {
        return if matches!(c.map(|c| c.to_ascii_lowercase()), Some('q' | 'w' | 'h' | 'm' | '`')) { None } else { Some(Key::Other) };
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

/// How this Mac writes dates (System Settings, Language & Region), its first weekday and names.
fn system_locale() -> Locale {
    unsafe {
        let strings = |list: Option<Retained<AnyObject>>| -> Vec<String> {
            let Some(list) = list else { return vec![] };
            let n: usize = msg_send![&*list, count];
            (0..n.min(16)).filter_map(|i| { let s: Option<Retained<NSString>> = msg_send![&*list, objectAtIndex: i]; s.map(|s| s.to_string()) }).collect()
        };
        let locale: Option<Retained<AnyObject>> = msg_send![class!(NSLocale), currentLocale];
        let template = NSString::from_str("yyyyMMddjjmm");
        let pattern: Option<Retained<NSString>> = msg_send![class!(NSDateFormatter), dateFormatFromTemplate: &*template, options: 0usize, locale: locale.as_deref()];
        let formatter: Option<Retained<AnyObject>> = msg_send![class!(NSDateFormatter), new];
        let calendar: Option<Retained<AnyObject>> = msg_send![class!(NSCalendar), currentCalendar];
        let first: usize = calendar.as_deref().map_or(1, |c| msg_send![c, firstWeekday]);
        let (mut months, mut weekdays, mut half) = (vec![], vec![], [String::new(), String::new()]);
        if let Some(f) = formatter.as_deref() {
            // The grid is the Gregorian calendar's, whatever the Mac's own calendar is.
            let id = NSString::from_str("gregorian");
            let gregorian: Option<Retained<AnyObject>> = msg_send![class!(NSCalendar), calendarWithIdentifier: &*id];
            if let Some(g) = gregorian.as_deref() { let _: () = msg_send![f, setCalendar: g]; }
            if let Some(l) = locale.as_deref() { let _: () = msg_send![f, setLocale: l]; }
            months = strings(msg_send![f, standaloneMonthSymbols]);
            weekdays = strings(msg_send![f, veryShortStandaloneWeekdaySymbols]);
            let (am, pm): (Option<Retained<NSString>>, Option<Retained<NSString>>) = (msg_send![f, AMSymbol], msg_send![f, PMSymbol]);
            half = [am.map_or(String::new(), |s| s.to_string()), pm.map_or(String::new(), |s| s.to_string())];
        }
        Locale::new(&pattern.map_or(String::new(), |p| p.to_string()), half, (first as u32).wrapping_sub(1), months, weekdays)
    }
}

// ------------------------------------------------------------------ drawing

/// Drawn text must be `'static`. This keeps the last 1024 pieces used and frees older ones: a
/// frame draws under 200, and a piece is only read while its frame and the next are built.
fn shown(text: &str) -> &'static str {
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

/// Discord's own text for `<t:time:format>`, `now` being now.
/// Only for times Discord's date library surely takes: it ends on 9999-12-30, and what its
/// formatter does past that wasn't read.
unsafe fn preview(c: &Context, time: i64, format: char, now: i64) -> Option<String> {
    if !writable(time) { return None; }
    let f: Format = std::mem::transmute(at(0));
    let s = f(c.locale, c.len, c.zone, c.h24 & 0xff, time, format as u32, now);
    let text = (s.len > 0 && s.len <= s.cap && s.len < 4096).then(|| vinny_hook::inline::safe_read(s.ptr as u64, s.len)).flatten().and_then(|b| String::from_utf8(b).ok());
    if s.cap != 0 && s.cap < 1 << 20 {
        let free: Free = std::mem::transmute(at(5));
        free(s.ptr, s.cap, 1);
    }
    text
}

fn writable(time: i64) -> bool { (days(1, 1, 1) * 86_400..days(9999, 12, 30) * 86_400).contains(&time) }

/// Whether the root draw of `window` has the picker or its toast to draw.
pub fn draws_in(window: u64) -> bool {
    ACTIVE.load(Ordering::Relaxed) && (lock(&PICKER).as_ref().is_some_and(|p| p.window == window) || lock(&TOAST).as_ref().is_some_and(|t| t.0 == window))
}

/// Draws them over `screen`. True: draw the next frame too (a fade).
///
/// # Safety
/// From the root's draw of `window`, on Discord's UI thread.
pub unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) -> bool {
    use crate::question::fade_at;
    let ms = |since: Instant| since.elapsed().as_secs_f32() * 1000.0;
    let mut frames = false;
    let picker = {
        let mut picker = lock(&PICKER);
        match picker.as_mut().filter(|p| p.window == window && p.app == app) {
            None => None,
            Some(p) => {
                let (seen, still) = p.going.map_or_else(|| fade_at(ms(p.since), false), |g| fade_at(ms(g), true));
                if p.going.is_some() && still { *picker = None; None } else {
                    frames |= !still;
                    let now = now_ms();
                    // While it goes it keeps the time it had.
                    if p.going.is_none() { p.time = p.form.time(now, &offset); }
                    Some((p.form.clone(), p.context, p.time, (now + 500).div_euclid(1000), seen))
                }
            }
        }
    };
    if let Some((form, context, time, now, seen)) = picker {
        let texts = FORMATS.map(|f| shown(&preview(&context, time, f, now).unwrap_or_else(|| markdown(time, f))));
        ui::add_div(screen, dialog(&form, texts, time, seen));
    }
    let toast = {
        let mut toast = lock(&TOAST);
        match toast.filter(|t| t.0 == window && t.1 == app) {
            None => None,
            Some((.., since)) => {
                let going = ms(since) >= TOAST_MS;
                let (seen, still) = if going { fade_at(ms(since) - TOAST_MS, true) } else { fade_at(ms(since), false) };
                if going && still { *toast = None; None } else { frames |= !still; Some(seen) }
            }
        }
    };
    if let Some(seen) = toast { ui::add_div(screen, copied(seen)); }
    update_active();
    frames
}

const WHITE: ui::Color = ui::Color(0.0, 0.0, 1.0, 1.0);
const NONE: ui::Color = ui::Color(0.0, 0.0, 0.0, 0.0);
const FIELD: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.06);
const GREY: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.1);
const GREEN: ui::Color = ui::Color(0.38, 0.6, 0.45, 1.0);

/// A box that takes its own presses (the card behind doesn't see them).
unsafe fn pressable(action: u64) -> ui::Div {
    let mut b = ui::div();
    ui::block_mouse(&mut b);
    ui::on_press(&mut b, action);
    b
}

/// The card's rows, in pixels: the calendar drops from under the field.
const TITLE: f32 = 28.0;
const FIELD_HEIGHT: f32 = 38.0;
const UNDER: f32 = 16.0;

unsafe fn dialog(form: &Form, texts: [&'static str; 9], time: i64, seen: f32) -> ui::Div {
    use crate::question::{line, HALF as HALF_WIDTH, OUTLINE, PADDING, PANEL, RISE, SHADE, TEXT, WIDTH};
    let inside = WIDTH - 2.0 - 2.0 * PADDING;
    let brand = themed("control-primary-background-default", crate::question::BRAND);
    let ring = |stop: Stop| if form.ring && form.popup.is_none() && form.stop == stop { themed("border-focus", brand) } else { NONE };
    let mut shade = ui::div();
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(SHADE).opacity(seen).padding_top((1.0 - seen) * 2.0 * RISE);
    ui::block_mouse(&mut shade);
    ui::on_press(&mut shade, AROUND);
    let mut card = ui::column(0.0);
    ui::style(&mut card).width(WIDTH).padding(PADDING).radius(8.0).border(1.0, OUTLINE).background(PANEL).text_color(TEXT);
    ui::block_mouse(&mut card);
    ui::on_press(&mut card, CARD);

    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().height(TITLE);
    line(&mut top, "Timestamp Picker", |s| { s.bold().text_size(20.0); });
    let mut cross = pressable(CLOSE);
    ui::style(&mut cross).size(24.0, 24.0).flex_row().center().justify_center().radius(4.0).border(1.0, ring(Stop::Close));
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, TEXT);
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);
    let mut space = ui::div();
    ui::style(&mut space).height(UNDER);
    ui::add_div(&mut card, space);

    // The input: Vencord's `vc-st-date-picker`, 95% wide.
    let text = themed("text-default", TEXT);
    let mut input = ui::div();
    ui::style(&mut input).flex_row().center().width(inside * 0.95).height(FIELD_HEIGHT).padding_sides(0.0, 8.0).radius(4.0)
        .background(themed("input-background-default", FIELD)).border(1.0, themed("input-background-default", FIELD)).text_color(text).text_size(16.0).medium();
    let mut segment = 0;
    for piece in &form.locale.pieces {
        match piece {
            Piece::Text(t) => {
                // A row's text loses its spaces at the ends: they are drawn as room.
                let blank = |n: usize| n as f32 * 4.0;
                let (a, b) = (t.len() - t.trim_start().len(), t.len() - t.trim_end().len());
                let mut gap = ui::div();
                ui::style(&mut gap).flex_row();
                let mut left = ui::div();
                ui::style(&mut left).size(blank(a), 1.0);
                ui::add_div(&mut gap, left);
                if !t.trim().is_empty() {
                    line(&mut gap, shown(t.trim()), |_| {});
                    let mut right = ui::div();
                    ui::style(&mut right).size(blank(b), 1.0);
                    ui::add_div(&mut gap, right);
                }
                ui::add_div(&mut input, gap);
            }
            Piece::Part(part) => {
                let mut b = pressable(SEGMENT | segment as u64);
                ui::style(&mut b).padding_sides(1.0, 2.0).radius(2.0);
                if form.stop == Stop::Segment(segment) && form.popup.is_none() { ui::style(&mut b).background(brand).text_color(WHITE); }
                else if form.fields.is_empty(*part) { ui::style(&mut b).opacity(0.7); }
                ui::add_text(&mut b, shown(&form.fields.shown(*part, &form.locale.half)));
                ui::add_div(&mut input, b);
                segment += 1;
            }
        }
    }
    let mut calendar = pressable(CALENDAR);
    ui::style(&mut calendar).absolute().right(6.0).bottom((FIELD_HEIGHT - 2.0 - 26.0) / 2.0).size(26.0, 26.0).flex_row().center().justify_center().radius(4.0).border(1.0, ring(Stop::Calendar));
    ui::add_icon(&mut calendar, "icons/Calendar.svg", 18.0, text);
    ui::add_div(&mut input, calendar);
    ui::add_div(&mut card, input);

    line(&mut card, "Format", |s| { s.bold().text_size(16.0).padding_top(UNDER).padding_bottom(8.0); });
    let mut grid = ui::column(8.0);
    let cell = (inside - 16.0) / 3.0;
    for row in 0..3 {
        let mut across = ui::div();
        ui::style(&mut across).flex_row().gap(8.0);
        for i in row * 3..row * 3 + 3 {
            let picked = form.format == i;
            let mut b = pressable(FORMAT_PRESS | i as u64);
            ui::style(&mut b).width(cell).min_height(38.0).flex_column().center().justify_center().padding_sides(6.0, 8.0).radius(8.0)
                .border(1.0, ring(Stop::Format(i))).text_size(14.0).medium()
                .background(if picked { brand } else { themed("control-secondary-background-default", GREY) })
                .text_color(if picked { themed("control-primary-text-default", WHITE) } else { themed("control-secondary-text-default", TEXT) });
            // Word by word, so that a long one wraps and stays centred.
            let mut words = ui::div();
            ui::style(&mut words).flex_row().flex_wrap().justify_center();
            for w in texts[i].split(' ').filter(|w| !w.is_empty()) { line(&mut words, w, |s| { s.padding_sides(0.0, 2.0); }); }
            ui::add_div(&mut b, words);
            ui::add_div(&mut across, b);
        }
        ui::add_div(&mut grid, across);
    }
    ui::add_div(&mut card, grid);

    let mut raw = ui::div();
    ui::style(&mut raw).flex_row().center().gap(6.0).padding_top(UNDER);
    line(&mut raw, "Raw Markdown:", |s| { s.bold().text_size(16.0); });
    line(&mut raw, shown(&markdown(time, FORMATS[form.format])), |s| { s.text_size(14.0).padding_sides(2.0, 5.0).radius(4.0).background(themed("background-code", GREY)); });
    ui::add_div(&mut card, raw);

    let mut actions = ui::div();
    ui::style(&mut actions).flex_row().gap(8.0).padding_top(24.0);
    for (id, label, action, stop) in [("vinny-timestamp-copy", "Copy", COPY, Stop::Copy), ("vinny-timestamp-insert", "Insert", INSERT_PRESS, Stop::Insert)] {
        let mut half = ui::div();
        ui::style(&mut half).width(HALF_WIDTH).flex_column().radius(9.0).border(1.0, ring(stop));
        let button = ui::button(id, label, action);
        ui::add_button(&mut half, if stop == Stop::Copy { ui::secondary(button) } else { button });
        ui::add_div(&mut actions, half);
    }
    ui::add_div(&mut card, actions);
    if let Some(p) = form.popup { ui::add_div(&mut card, drop_down(form, p, brand)); }
    ui::add_div(&mut shade, card);
    shade
}

/// The calendar under the field: a month, and the hours and minutes beside it, as Chromium's.
unsafe fn drop_down(form: &Form, p: Popup, brand: ui::Color) -> ui::Div {
    use crate::question::{line, OUTLINE, PADDING, TEXT};
    const CELL: f32 = 32.0;
    const TALL: f32 = 28.0 + 24.0 + 6.0 * CELL + 36.0;
    let now = now_wall();
    let picked = |on: bool, b: &mut ui::Div| if on { ui::style(b).background(brand).text_color(WHITE); } else if let Some(h) = ui::hover_style(b) { h.background(GREY); };
    let mut popup = pressable(POPUP);
    ui::style(&mut popup).absolute().left(PADDING).top(PADDING + TITLE + UNDER + FIELD_HEIGHT + 4.0).flex_row().gap(8.0).padding(12.0).radius(8.0)
        .border(1.0, OUTLINE).background(themed("background-surface-higher", ui::Color(0.0, 0.0, 0.1, 1.0))).text_size(14.0);
    let mut month = ui::column(0.0);
    ui::style(&mut month).size(7.0 * CELL, TALL);
    let mut head = ui::div();
    ui::style(&mut head).flex_row().center().space_between().height(28.0);
    let arrow = |n: u64, icon: &'static str| unsafe {
        let mut b = pressable(MONTH | n);
        ui::style(&mut b).size(28.0, 28.0).flex_row().center().justify_center().radius(4.0);
        if let Some(h) = ui::hover_style(&mut b) { h.background(GREY); }
        ui::add_icon(&mut b, icon, 20.0, TEXT);
        b
    };
    ui::add_div(&mut head, arrow(0, "icons/ChevronSmallLeft.svg"));
    let name = form.locale.months.get(p.month as usize - 1).map_or("", |s| s);
    line(&mut head, shown(&format!("{name} {}", p.year)), |s| { s.bold(); });
    ui::add_div(&mut head, arrow(1, "icons/ChevronSmallRight.svg"));
    ui::add_div(&mut month, head);
    let square = |height: f32, b: &mut ui::Div| { ui::style(b).size(CELL, height).flex_row().center().justify_center(); };
    let mut names = ui::div();
    ui::style(&mut names).flex_row();
    for i in 0..7 {
        let mut b = ui::div();
        square(24.0, &mut b);
        ui::style(&mut b).opacity(0.6).text_size(12.0);
        ui::add_text(&mut b, shown(&form.locale.weekdays[(i + form.locale.first_weekday as usize) % 7]));
        ui::add_div(&mut names, b);
    }
    ui::add_div(&mut month, names);
    let (start, today, chosen) = (grid_start(p.year, p.month, form.locale.first_weekday), days(now.year, now.month, now.day), form.fields.date().map(|(y, m, d)| days(y, m, d)));
    for week in 0..6 {
        let mut row = ui::div();
        ui::style(&mut row).flex_row();
        for i in week * 7..week * 7 + 7 {
            let day = start + i;
            let (_, m, d) = date(day);
            let mut b = pressable(DAY | i as u64);
            square(CELL, &mut b);
            ui::style(&mut b).radius(4.0).border(1.0, if day == today { brand } else { NONE });
            if m != p.month { ui::style(&mut b).opacity(0.4); }
            picked(chosen == Some(day), &mut b);
            ui::add_text(&mut b, shown(&d.to_string()));
            ui::add_div(&mut row, b);
        }
        ui::add_div(&mut month, row);
    }
    let mut foot = ui::div();
    ui::style(&mut foot).flex_row().center().space_between().height(36.0);
    for (label, action) in [("Clear", CLEAR), ("Today", TODAY)] {
        let mut b = pressable(action);
        ui::style(&mut b).padding_sides(4.0, 8.0).radius(4.0).medium().text_color(themed("text-link", brand));
        if let Some(h) = ui::hover_style(&mut b) { h.background(GREY); }
        ui::add_text(&mut b, label);
        ui::add_div(&mut foot, b);
    }
    ui::add_div(&mut month, foot);
    ui::add_div(&mut popup, month);

    // The time: each column starts at the time it had when the calendar opened.
    let hour = form.fields.hour(form.locale.h24);
    let item = |label: &str, action: u64, on: bool| unsafe {
        let mut b = ui::div();
        ui::block_presses(&mut b);
        ui::on_press(&mut b, action);
        ui::style(&mut b).size(44.0, 28.0).flex_row().center().justify_center().radius(4.0);
        picked(on, &mut b);
        ui::add_text(&mut b, shown(label));
        b
    };
    let column = |name: &'static str, items: Vec<ui::Div>| unsafe {
        let mut list = ui::column(2.0);
        for i in items { ui::add_div(&mut list, i); }
        let mut c = ui::column(0.0);
        ui::style(&mut c).size(46.0, TALL);
        ui::add_div(&mut c, ui::scrolling(name, list, 0.0));
        c
    };
    // gpui remembers a scroll place by name: another name for each opening starts at the top.
    const HOURS: [&str; 4] = ["vinny-hours-0", "vinny-hours-1", "vinny-hours-2", "vinny-hours-3"];
    const MINUTES: [&str; 4] = ["vinny-minutes-0", "vinny-minutes-1", "vinny-minutes-2", "vinny-minutes-3"];
    let fits = |n: u32| if ui::can_scroll() { n } else { n.min((TALL / 30.0) as u32) };
    let hours = if form.locale.h24 {
        (0..fits(24)).map(|i| { let h = (p.hour + i) % 24; item(&format!("{h:02}"), HOUR | u64::from(h), hour == Some(h)) }).collect()
    } else {
        // The hour in the half of the day it is in now.
        let pm = hour.unwrap_or(p.hour) >= 12;
        (0..fits(12)).map(|i| { let h = (p.hour + i) % 12; item(&format!("{:02}", (h + 11) % 12 + 1), HOUR | u64::from(h + if pm { 12 } else { 0 }), hour.is_some_and(|x| x % 12 == h)) }).collect()
    };
    ui::add_div(&mut popup, column(HOURS[p.opened % 4], hours));
    let minutes = (0..fits(60)).map(|i| { let m = (p.minute + i) % 60; item(&format!("{m:02}"), MINUTE | u64::from(m), form.fields.minute() == Some(m)) }).collect();
    ui::add_div(&mut popup, column(MINUTES[p.opened % 4], minutes));
    if !form.locale.h24 {
        let mut halves = ui::column(2.0);
        for (i, name) in form.locale.half.iter().enumerate() { ui::add_div(&mut halves, item(name, HALF | i as u64, hour.is_some_and(|h| (h >= 12) == (i == 1)))); }
        ui::add_div(&mut popup, halves);
    }
    popup
}

/// Vencord's toast after Copy.
unsafe fn copied(seen: f32) -> ui::Div {
    use crate::question::{line, OUTLINE, TEXT};
    let mut over = ui::div();
    ui::style(&mut over).absolute().left(0.0).right(0.0).top(24.0).flex_row().justify_center().opacity(seen);
    let mut pill = ui::div();
    ui::style(&mut pill).flex_row().center().gap(8.0).padding_sides(10.0, 14.0).radius(8.0).border(1.0, OUTLINE)
        .background(themed("background-surface-highest", ui::Color(0.0, 0.0, 0.12, 1.0))).text_color(themed("text-default", TEXT)).text_size(14.0).medium();
    ui::add_icon(&mut pill, "icons/CircleCheck.svg", 20.0, themed("status-positive", GREEN));
    line(&mut pill, "Copied to clipboard!", |_| {});
    ui::add_div(&mut over, pill);
    over
}

// ------------------------------------------------------------------ install

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match CALLED.into_iter().chain(MEANING).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(r) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)),
        None => Ok(()),
    }
}

/// Finds Discord's functions, if this is the build Vinny knows and it can draw over the window
/// (after `question::install`). Hooks nothing itself.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::question::can_ask() { return Err("Vinny can't draw over the window on this build".into()); }
    check(m)?;
    // `FORMAT` last: it is what says the rest is there.
    for (i, r) in CALLED.into_iter().enumerate().rev() { AT[i].store(m.text_base + slide + r.0, Ordering::Relaxed); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Wall = Wall { year: 2026, month: 12, day: 22, hour: 15, minute: 51 };
    fn form(pattern: &str) -> Form { Form::new(Locale::new(pattern, ["AM".into(), "PM".into()], 0, vec![], vec![])) }
    fn us() -> Form { form("MM/dd/y, hh:mm a") }
    fn keys(f: &mut Form, text: &str) { for c in text.chars() { f.key(Key::Char(c), NOW); } }

    #[test]
    fn its_presses_are_its_own() {
        for a in [CLOSE, AROUND, CARD, COPY, INSERT_PRESS, SEGMENT | 5, DAY | 41, MINUTE | 59, POPUP, OPEN | 63] {
            assert!(owns(a));
            assert!(!crate::question::owns(a) && !crate::drive_upload::owns(a));
        }
        for a in [0, 4, crate::composer::SILENT_TOGGLE, 0x5155_4553_0000_0001, 0x4452_4956_0000_0001, 1 << 56] { assert!(!owns(a)); }
    }

    #[test]
    fn it_starts_as_vencords_does() {
        let f = us();
        assert_eq!((FORMATS[f.format], f.fields.value(false)), ('f', None));
        assert_eq!(f.time(1_798_000_000_499, &|_| 3600), 1_798_000_000, "nothing typed: now, rounded");
        assert_eq!(f.time(1_798_000_000_500, &|_| 3600), 1_798_000_001);
    }

    #[test]
    fn typing_a_time_gives_that_time() {
        let mut f = us();
        keys(&mut f, "122520260351p");
        let local = days(2026, 12, 25) * 86_400 + 15 * 3600 + 51 * 60;
        assert_eq!(f.time(0, &|_| 3600), local - 3600);
        // Erasing one segment: now again.
        assert_eq!(f.key(Key::Erase, NOW), Outcome::Redraw);
        assert_eq!(f.time(5_000, &|_| 3600), 5);
    }

    #[test]
    fn daylight_saving_is_the_browsers() {
        // Clocks go from 02:00 to 03:00 (+1 h to +2 h) at `gap`, and back at `back`.
        let gap = (days(2027, 3, 28) * 86_400) + 3600;
        let back = (days(2027, 10, 31) * 86_400) + 3600;
        let zone = |t: i64| if (gap..back).contains(&t) { 7200 } else { 3600 };
        let mut f = form("dd.MM.y, HH:mm");
        f.fields.set(Wall { year: 2027, month: 3, day: 28, hour: 2, minute: 30 }, true);
        assert_eq!(f.time(0, &zone), gap + 1800, "a time that never is lands after the gap");
        f.fields.set(Wall { year: 2027, month: 10, day: 31, hour: 2, minute: 30 }, true);
        assert_eq!(f.time(0, &zone), back - 1800, "a time that is twice is the first one");
    }

    #[test]
    fn tab_goes_round_everything() {
        let mut f = us();
        let stops = f.stops();
        assert_eq!(stops.len(), 6 + 1 + 9 + 3);
        for s in stops.iter().skip(1).chain([&stops[0]]) { f.key(Key::Tab { back: false }, NOW); assert_eq!(f.stop, *s); }
        f.key(Key::Tab { back: true }, NOW);
        assert_eq!(f.stop, Stop::Close);
        assert_eq!(f.key(Key::Enter, NOW), Outcome::Close);
        f.stop = Stop::Copy; assert_eq!(f.key(Key::Space, NOW), Outcome::Copy);
        f.stop = Stop::Insert; assert_eq!(f.key(Key::Enter, NOW), Outcome::Insert);
        f.stop = Stop::Format(0); f.key(Key::Enter, NOW); assert_eq!(FORMATS[f.format], 'R');
        assert_eq!(f.key(Key::Char('1'), NOW), Outcome::Nothing, "digits do nothing on a button");
    }

    #[test]
    fn escape_closes_the_calendar_first() {
        let mut f = us();
        f.press(CALENDAR, NOW);
        assert_eq!(f.popup.map(|p| (p.year, p.month, p.hour, p.minute)), Some((2026, 12, 15, 51)));
        assert_eq!(f.key(Key::Escape, NOW), Outcome::Redraw);
        assert_eq!(f.popup, None);
        assert_eq!(f.key(Key::Escape, NOW), Outcome::Close);
        // A press on the card beside it closes the calendar only.
        f.press(CALENDAR, NOW);
        assert_eq!(f.press(CARD, NOW), Outcome::Redraw);
        assert_eq!(f.press(CARD, NOW), Outcome::Nothing);
        assert_eq!(f.press(AROUND, NOW), Outcome::Close);
    }

    #[test]
    fn picking_a_day_and_a_time() {
        let mut f = us();
        f.press(CALENDAR, NOW);
        // The grid starts on Sunday 29 November; the 26th is 27 days on.
        f.press(DAY | 27, NOW);
        assert_eq!(f.fields.value(false), Some(Wall { day: 26, ..NOW }), "the time now with it");
        f.press(HOUR | 9, NOW);
        f.press(MINUTE | 5, NOW);
        assert_eq!(f.fields.value(false), Some(Wall { day: 26, hour: 9, minute: 5, ..NOW }));
        f.press(HALF | 1, NOW);
        assert_eq!(f.fields.value(false), Some(Wall { day: 26, hour: 21, minute: 5, ..NOW }));
        f.press(MONTH | 1, NOW);
        assert_eq!(f.popup.map(|p| (p.year, p.month)), Some((2027, 1)));
        assert_eq!(f.fields.date(), Some((2026, 12, 26)), "looking at another month picks nothing");
        f.press(TODAY, NOW);
        assert_eq!((f.fields.value(false), f.popup.map(|p| p.month)), (Some(NOW), Some(12)));
        f.key(Key::Down, NOW);
        assert_eq!(f.fields.date(), Some((2026, 12, 29)));
        f.press(CLEAR, NOW);
        assert_eq!((f.fields.value(false), f.popup), (None, None));
    }

    #[test]
    fn the_last_days_of_time_are_not_given_to_discord() {
        assert!(writable(0) && writable(1_798_000_000) && writable(253_402_100_000));
        assert!(!writable(253_402_207_200) && !writable(i64::MAX) && !writable(i64::MIN));
    }

    #[test]
    fn odd_actions_do_nothing() {
        let mut f = us();
        for a in [SEGMENT | 77, FORMAT_PRESS | 9, HOUR | 24, MINUTE | 60, DAY | 42, TAG, TAG | 0xff_0000] { f.press(a, NOW); }
        assert_eq!((f.format, f.stop, f.fields.value(false)), (7, Stop::Segment(0), None));
    }

    #[test]
    fn keys_as_macos_names_them() {
        assert_eq!(key_of(53, 0, Some('\u{1b}')), Some(Key::Escape));
        assert_eq!(key_of(48, 1 << 17, Some('\u{19}')), Some(Key::Tab { back: true }));
        assert_eq!(key_of(125, 1 << 19, None), Some(Key::OpenCalendar));
        assert_eq!(key_of(18, 0, Some('1')), Some(Key::Char('1')));
        assert_eq!(key_of(12, 1 << 20, Some('q')), None, "Command-Q still quits");
        assert_eq!(key_of(9, 1 << 20, Some('v')), Some(Key::Other), "nothing is pasted in the box behind");
        assert_eq!(key_of(0, 1 << 18, Some('a')), Some(Key::Other));
    }

    #[test]
    fn this_macs_own_locale_can_be_read() {
        let l = system_locale();
        assert_eq!(l.parts().len(), if l.h24 { 5 } else { 6 });
        assert_eq!((l.months.len(), l.weekdays.len()), (12, 7));
        assert!(l.first_weekday < 7);
    }

    #[test]
    fn drawn_text_is_kept_and_reused() {
        let a = shown("a made-up time");
        assert_eq!(shown("a made-up time").as_ptr(), a.as_ptr());
        for i in 0..1000 { shown(&format!("other {i}")); }
        assert_eq!(a, "a made-up time");
    }

    /// The addresses are this build's, on the frozen Discord, and what the calls rest on.
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        check(&m).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        // A `bl` or `b` at `from` goes to `to`.
        let calls = |from: u64, to: u64| { let w = at(from); assert_eq!((w >> 26 & 0x1f, from as i64 + ((((w & 0x3ff_ffff) << 6) as i32 >> 6) as i64) * 4), (5, to as i64), "+{from:#x}"); };
        calls(0x3b71880, DOWNGRADE.0);
        calls(0x3b718c4, INSERT.0);
        calls(0x3b718d4, FOCUS.0);
        calls(0x61deeb8, CLIENT_REF.0);
        calls(0x61deec0, CONTEXT.0);
        calls(0x61deed8, 0xd6daa40);
        calls(0xd6daa58, FORMAT.0);
        assert_eq!(at(0xd6daa4c), 0xa9408460, "ldp x0, x1, [x3, #8] (the locale's name and length)");
        assert_eq!(at(0xd6daa50), 0xf9400062, "ldr x2, [x3] (the zone)");
        assert_eq!(at(0xd6daa54), 0x39406063, "ldrb w3, [x3, #0x18] (24 hours)");
        assert_eq!(at(0x3c9bbe8), 0xaa1503e3, "mov x3, x21 (a bar button's fourth argument: the pane's Context)");
    }
}
