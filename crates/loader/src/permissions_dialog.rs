//! PermissionsViewer's window (roles, members or the owner at the left, permissions at the right)
//! and its popout on profiles (each permission with the role that gives it).
//!
//! Both are drawn as ViewRaw's window is (`raw_dialog.rs`), which also puts them over a settings
//! screen that covers Discord's window. Lists are scrolled by Vinny, which knows where each row is.
//! Research: `vault/Research/Server Plugins - Permissions.md`. D15: nothing shown is logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vinny::core::Effect;
use vinny::plugins::permissions_viewer::{granted, Entry, Granted, Role, Who, HIGHEST, LOWEST, PERMISSIONS, SORT};

use crate::composer::{themed, tip_at};
use crate::member_permissions::{on, read, say, toast, view_as, About, View};
use crate::message_row::{self as row, colour_of, f, Range};
use crate::overlay::{self, from_queue, lock, shown, stop_input, Input, Key};
use crate::question::{fade_at, outline, PADDING, surface, RISE, scrim, ink};
use crate::settings_page::Element;
use crate::translation_row::string;
use crate::ui::{self, Color};

const NAME: &str = "permissions";
/// Its monitor for presses in the popout.
const PRESSES: &str = "permissions popout";
const PLUGIN: &str = "PermissionsViewer";

/// A role's or the owner's colour without one of its own: Discord's `primary-300`.
const NO_COLOUR: u32 = 0xc4c9_ceff;
fn role_colour(rgb: u32) -> Color { colour_of(if rgb == 0 { NO_COLOUR } else { rgb << 8 | 0xff }, 1.0) }

// ------------------------------------------------------------------ over Discord's popovers

/// `(&Deferred moved in) -> element`: gpui's `deferred`, painted and pressed after the window's other
/// boxes, by priority; then its layout and what hands it to the window, for the guard.
const DEFERRED: Range = (0x9fcae20, 0x9fcb014, 0xda7fc964ca43a9bf);
const DEFERRED_LAYOUT: Range = (0xab7cba4, 0xab7cbfc, 0x96e5bdd5f3f5a5f0);
const DEFERRED_LATER: Range = (0xab7cbfc, 0xab7cc74, 0x7513c429f7ba7090);
/// `(&&mut true) -> number`: the next one of the numbers Discord gives each popover, profile and
/// dialog as it opens.
const NEXT: Range = (0x9e7b148, 0x9e7b18c, 0x548c5d1ce054da2c);
/// `(kind, number) -> priority` of a dialog, which is [`UNDER`] below a popover's with that number.
const PRIORITY: Range = (0xa6e3c2c, 0xa6e3ce8, 0x7e758cf5c0455018);
const UNDER: u64 = 10;
/// Numbers taken and not used: a number is worth 2, so without them a dialog opened up to five numbers
/// after Vinny's window would be under it or beside it.
const SKIPPED: u64 = UNDER / 2;
/// The kind of Discord's dialogs over the chat and of popovers in dialogs: over all of kind 0, and
/// among themselves by number. Tooltips are kind 5.
const IN_DIALOGS: u32 = 1;

/// gpui's element for what is painted later.
#[repr(C)]
struct Deferred { child: Element, priority: u64 }

static CAN_DEFER: AtomicBool = AtomicBool::new(false);

/// Checks what [`next_priority`] and [`draw`] call.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[DEFERRED, DEFERRED_LAYOUT, DEFERRED_LATER, NEXT, PRIORITY])?;
    CAN_DEFER.store(true, Ordering::Relaxed);
    Ok(())
}

/// Over the popovers, profiles and dialogs Discord has opened so far, under its tooltips and the dialogs
/// of this kind it opens later.
unsafe fn next_priority() -> Option<u64> {
    if !CAN_DEFER.load(Ordering::Relaxed) { return None; }
    // Discord's function clears its flag, and panics on one that is clear.
    let next = || { let mut first = true; f::<unsafe extern "C-unwind" fn(*const *mut bool) -> u64>(NEXT)(&(&raw mut first)) };
    let number = next();
    for _ in 0..SKIPPED { next(); }
    Some(f::<unsafe extern "C-unwind" fn(u32, u64) -> u64>(PRIORITY)(IN_DIALOGS, number) + UNDER)
}

// ------------------------------------------------------------------ what is open

/// The names and descriptions of the permissions, in Discord's language, and "Server Owner".
struct Words { names: Vec<String>, abouts: Vec<String>, owner: String }

impl Words {
    /// On Discord's UI thread.
    unsafe fn now() -> Words {
        let text = |key: &str, english: &str| crate::typing_list::discords_text(key).map(|t| t.replace("**", "")).filter(|t| !t.is_empty() && !t.contains('{')).unwrap_or_else(|| english.into());
        Words {
            names: PERMISSIONS.iter().map(|p| text(p.key, p.name)).collect(),
            abouts: PERMISSIONS.iter().map(|p| text(p.about_key, p.about)).collect(),
            owner: text("GUILD_OWNER", "Server Owner"),
        }
    }
}

/// What was asked for, on which account, in the Mac's window that had the keyboard then.
#[derive(Clone, Copy)]
struct Asked { about: About, me: Option<u64>, ns_window: isize }

struct Open {
    window: u64, app: u64,
    serial: u64,
    asked: Asked,
    /// Not 0: Discord was asked for members that are missing in it.
    needs: u64,
    size: (f32, f32),
    /// gpui's priority of its drawing. None: drawn with the window's own boxes, under Discord's popovers.
    priority: Option<u64>,
    view: Arc<View>,
    words: Words,
    what: What,
    since: Instant, going: Option<Instant>,
}

enum What {
    Window(Full),
    /// The popout, under this point of the window.
    Popout((f32, f32)),
}

#[derive(Default)]
struct Full {
    selected: usize,
    left: f32, right: f32,
    menu: Option<Menu>,
    /// The scroll bar the mouse holds, and how far below its top.
    held: Option<(Side, f32)>,
}

/// The menu of a line at the left: which, and where its corner is in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Menu { line: usize, at: (f32, f32) }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Side { Left, Right }

static OPEN: Mutex<Option<Open>> = Mutex::new(None);

/// Reads whose permissions they are and opens the window. From Discord's UI thread, even inside
/// its own work: nothing is read or drawn before that is over.
pub fn open(about: About, window: u64, app: u64) { ask(about, window, app, None) }

/// A profile's shield was pressed.
pub fn open_popout(server: u64, user: u64, window: u64, app: u64) {
    let Some(at) = overlay::mouse_at() else { return };
    ask(About::Member { server, user }, window, app, Some(at))
}

fn ask(about: About, window: u64, app: u64, popout: Option<(f32, f32)>) {
    if !on() { return; }
    // Now: another window can have the keyboard once it is read.
    let asked = Asked { about, me: crate::gateway::screen_account(), ns_window: overlay::key_window_number() };
    std::thread::spawn(move || {
        let done = catch_unwind(AssertUnwindSafe(|| {
            let Some(view) = read(about, asked.me) else {
                say("not opened: not in Discord's cache, or not as Vinny knows it");
                return toast("Discord hasn't loaded these permissions.");
            };
            let what = popout.map_or_else(|| What::Window(Full::default()), What::Popout);
            from_queue(window, app, 0, Box::new(move || unsafe { begin(Arc::new(view), what, asked, window, app) }));
        }));
        if done.is_err() { say("reading failed; nothing was opened"); }
    });
}

unsafe fn begin(view: Arc<View>, what: What, asked: Asked, window: u64, app: u64) {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    if !on() || !crate::question::knows(window, app) { return say("not opened: switched off, or a window Vinny can't draw over"); }
    let Some(size) = overlay::window_size(asked.ns_window) else { return say("not opened: no Discord window had the keyboard") };
    say(if matches!(what, What::Window(_)) { "opened the window" } else { "opened the popout" });
    let words = Words::now();
    let popout = matches!(what, What::Popout(_));
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let old = lock(&OPEN).replace(Open { window, app, serial, asked, needs: 0, size, priority: next_priority(), view: view.clone(), words, what, since: Instant::now(), going: None });
    // Once for each opening, as Vencord does.
    let needs = crate::server_info::need(0, asked.me.unwrap_or(0), view.server, &view.missing);
    if let Some(o) = lock(&OPEN).as_mut().filter(|o| o.serial == serial) { o.needs = needs; }
    overlay::take_all_input(NAME, taken);
    if popout { overlay::take_presses(PRESSES, press_taken); } else { stop_input(PRESSES); }
    if let Some(o) = old.filter(|o| o.window != window) && crate::window_refresh::is_idle(o.app, o.window) { redraw(o.window, o.app); }
    redraw(window, app);
}

unsafe fn redraw(window: u64, app: u64) { crate::raw_dialog::redraw(window, app); }

/// Starts closing it.
unsafe fn close(window: u64, app: u64) {
    let closed = lock(&OPEN).as_mut().filter(|o| o.window == window && o.going.is_none()).map(|o| { o.going = Some(Instant::now()); o.needs = 0; });
    if closed.is_some() { stop_input(NAME); stop_input(PRESSES); redraw(window, app); }
}

/// Closes it at once, also when Discord's window is gone. Main thread, with [`OPEN`] unlocked.
fn forget() {
    *lock(&OPEN) = None;
    stop_input(NAME);
    stop_input(PRESSES);
}

/// The gateway sent members: Discord has them in its cache a little later.
pub fn members_came() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    let waits = || lock(&OPEN).as_ref().filter(|o| o.needs != 0).map(|o| (o.serial, o.asked, o.window, o.app));
    if waits().is_none() || WAITING.swap(true, Ordering::Relaxed) { return; }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        WAITING.store(false, Ordering::Relaxed);
        let Some((serial, asked, window, app)) = waits() else { return };
        let Some(view) = catch_unwind(|| read(asked.about, asked.me)).ok().flatten() else { return say("members came, but reading failed") };
        let new = lock(&OPEN).as_mut().filter(|o| o.serial == serial && o.going.is_none()).map(|o| renew(o, view)).is_some();
        if new { from_queue(window, app, 0, Box::new(move || unsafe { redraw(window, app) })); }
    });
}

/// Shows `view` in place of what was read before, with the same line chosen.
fn renew(o: &mut Open, view: View) {
    let old = std::mem::replace(&mut o.view, Arc::new(view));
    let What::Window(full) = &mut o.what else { return };
    if old.entries == o.view.entries { return; }
    let who = old.entries.get(full.selected).map(|e| e.who);
    full.selected = o.view.entries.iter().position(|e| Some(e.who) == who).unwrap_or(0);
    full.menu = None;
    let tall = Card::of(o.size).view;
    for s in [Side::Left, Side::Right] { full.scroll_to(s, full.scroll(s), &o.view.entries, tall); }
}

/// The plugin was switched off. From any thread.
pub fn close_all() {
    if cfg!(test) { return; }
    let open = lock(&OPEN).as_ref().map(|o| (o.window, o.app));
    let Some((window, app)) = open else { return };
    say("closing: the plugin was stopped");
    // Not `close`: `from_queue` drops the work for a window that is gone.
    dispatch2::DispatchQueue::main().exec_async(|| { let _ = catch_unwind(forget); });
    from_queue(window, app, 0, Box::new(move || unsafe { redraw(window, app) }));
}

pub fn is_in(window: u64) -> bool { lock(&OPEN).as_ref().is_some_and(|o| o.window == window) }
/// Whether the window's root draws it.
pub fn draws_in(window: u64) -> bool { is_in(window) && !crate::raw_dialog::layer_covers(window) }
pub fn follows_layers() -> bool { on() || lock(&OPEN).is_some() }

// ------------------------------------------------------------------ the window's sizes

/// Vencord's "xl" modal, and its two lists: `min(760px, 80vh)`, 200 px at the left.
const WIDTH: f32 = 960.0;
const MARGIN: f32 = 40.0;
const TITLE: f32 = 28.0;
const ABOVE: f32 = PADDING + TITLE + 16.0;
const LEFT: f32 = 200.0;
const GAP: f32 = 8.0;
const DIVIDER: f32 = 2.0;
/// Right of a list's rows; the scroll bar is in it.
const BAR: f32 = 8.0;
const LINE: f32 = 36.0;
const LINE_STEP: f32 = LINE + 2.0;
/// A permission: 10 above and below, 24 for the box with the mark, and the line under it.
const ROW: f32 = 46.0;

/// Where the card is, borders counted in, and how tall the lists are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Card { left: f32, top: f32, width: f32, view: f32 }

impl Card {
    fn of(window: (f32, f32)) -> Card {
        let width = WIDTH.min(window.0 - 2.0 * MARGIN).max(420.0);
        let view = 760f32.min(window.1 * 0.8).min(window.1 - MARGIN - ABOVE - PADDING - 2.0).max(3.0 * ROW).floor();
        Card { left: ((window.0 - width) / 2.0).max(0.0).floor(), top: ((window.1 - view - ABOVE - PADDING - 2.0) / 2.0).max(0.0).floor(), width, view }
    }
    fn height(&self) -> f32 { self.view + ABOVE + PADDING + 2.0 }
    fn inside(&self) -> f32 { self.width - 2.0 - 2.0 * PADDING }
    /// A list's left edge in the card, and its width.
    fn list(&self, side: Side) -> (f32, f32) {
        match side {
            Side::Left => (PADDING, LEFT),
            Side::Right => { let at = LEFT + GAP + DIVIDER + GAP; (PADDING + at, self.inside() - at) }
        }
    }
    /// A point of the window: in which list, and how far below its top.
    fn list_at(&self, at: (f32, f32)) -> Option<Side> {
        let (x, y) = (at.0 - self.left - 1.0, self.below(at.1));
        if y < 0.0 || y >= self.view { return None; }
        [Side::Left, Side::Right].into_iter().find(|s| { let (from, wide) = self.list(*s); x >= from && x < from + wide })
    }
    fn below(&self, y: f32) -> f32 { y - self.top - 1.0 - ABOVE }
}

/// How far a list of `all` px can be scrolled in `view`; and its bar's thumb, top and height.
fn thumb(all: f32, view: f32, scroll: f32) -> Option<(f32, f32)> {
    if all <= view { return None; }
    let height = (view * view / all).max(24.0);
    Some((scroll / (all - view) * (view - height), height))
}

impl Full {
    fn all(&self, side: Side, entries: &[Entry]) -> f32 {
        match side {
            Side::Left => (entries.len() as f32 * LINE_STEP - 2.0).max(0.0),
            Side::Right => entries.get(self.selected).map_or(0.0, |e| e.shown().len() as f32 * ROW - DIVIDER).max(0.0),
        }
    }
    fn scroll(&self, side: Side) -> f32 { if side == Side::Left { self.left } else { self.right } }
    /// Whether that moved it.
    fn scroll_to(&mut self, side: Side, to: f32, entries: &[Entry], view: f32) -> bool {
        let to = to.min(self.all(side, entries) - view).max(0.0);
        std::mem::replace(if side == Side::Left { &mut self.left } else { &mut self.right }, to) != to
    }
    /// The bar is held at `y` in its list's box.
    fn drag(&mut self, side: Side, y: f32, grab: f32, entries: &[Entry], view: f32) -> bool {
        let all = self.all(side, entries);
        let Some((_, height)) = thumb(all, view, 0.0) else { return false };
        self.scroll_to(side, (y - grab) / (view - height).max(1.0) * (all - view), entries, view)
    }
}

// ------------------------------------------------------------------ input

#[derive(Debug, PartialEq)]
enum Did { Nothing, Redraw, Close }

fn key(o: &mut Open, key: Key) -> Did {
    let view = Card::of(o.size).view;
    let What::Window(full) = &mut o.what else { return if key == Key::Escape { Did::Close } else { Did::Nothing } };
    if key == Key::Escape { return if full.menu.take().is_some() { Did::Redraw } else { Did::Close }; }
    let by = match key { Key::Up => -ROW, Key::Down => ROW, Key::PageUp => ROW - view, Key::PageDown | Key::Space => view - ROW, _ => return Did::Nothing };
    if full.scroll_to(Side::Right, full.right + by, &o.view.entries, view) { full.menu = None; Did::Redraw } else { Did::Nothing }
}

/// A key, the wheel or the mouse in the Discord window `window`. True: it was the dialog's.
fn taken(window: isize, input: Input) -> bool {
    let mut open = lock(&OPEN);
    let Some(o) = open.as_mut().filter(|o| o.going.is_none() && o.asked.ns_window == window) else { return false };
    if crate::question::is_open_in(o.window) { return false; }
    let card = Card::of(o.size);
    let did = match (input, &mut o.what) {
        (Input::Key { key: Key::Escape, repeat: true }, _) => Did::Nothing,
        (Input::Key { key: k, .. }, _) => key(o, k),
        (Input::Wheel(by), What::Window(full)) => match overlay::mouse_at().and_then(|at| card.list_at(at)) {
            Some(side) if full.scroll_to(side, full.scroll(side) + by, &o.view.entries, card.view) => { full.menu = None; Did::Redraw }
            _ => Did::Nothing,
        },
        (Input::Drag(..), What::Window(full)) if full.held.is_some() => {
            let moved = full.held.zip(overlay::mouse_at()).is_some_and(|((side, grab), at)| full.drag(side, card.below(at.1), grab, &o.view.entries, card.view));
            if moved { Did::Redraw } else { Did::Nothing }
        }
        (Input::Drop, What::Window(full)) => { full.held = None; return false }
        // A popout as tall as the window is scrolled by gpui.
        (Input::Wheel(_), What::Popout(_)) => return false,
        _ => return false,
    };
    // gpui still gets the mouse, as it does the press and the release.
    let ours = !matches!(input, Input::Drag(..));
    let (window, app) = (o.window, o.app);
    drop(open);
    match did {
        Did::Nothing => {}
        Did::Redraw => from_queue(window, app, 0, Box::new(move || unsafe { redraw(window, app) })),
        Did::Close => from_queue(window, app, 0, Box::new(move || unsafe { close(window, app) })),
    }
    ours
}

/// Presses: a tag none of Vinny's other actions has, then which.
const TAG: u64 = 0x5045_524d_0000_0000;
const CLOSE: u64 = 1;
const CARD: u64 = 2;
const SORTED: u64 = 3;
const DETAILS: u64 = 4;
const COPY_ID: u64 = 5;
const VIEW_AS: u64 = 6;
const LEFT_BAR: u64 = 7;
const RIGHT_BAR: u64 = 8;
/// And the line's number.
const ENTRY: u64 = 0x1_0000;
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// What is left to do once nothing is locked.
enum Then { Nothing, Redraw, Close, Copy(u64), Sort, Details(Arc<View>, Asked), ViewAs(u64, u64) }

/// One line in the log for a press: what it did, and whether macOS or gpui told of it.
fn say_press(then: &Then, from: &str) {
    let did = match then {
        Then::Nothing => "nothing", Then::Redraw => "a line, its menu or a scroll bar", Then::Close => "close", Then::Copy(_) => "copy",
        Then::Sort => "sort", Then::Details(..) => "details", Then::ViewAs(..) => "view as role",
    };
    say(&format!("a press ({from}): {did}"));
}

/// A press before Discord gets it. One in the popout never reaches Discord: the popout sticks out of
/// the profile it belongs to, which could take the press for one outside it and close.
fn press_taken(window: isize, at: (f32, f32), right: bool) -> bool {
    let mut open = lock(&OPEN);
    let Some(o) = open.as_mut().filter(|o| o.going.is_none() && o.asked.ns_window == window) else { return false };
    if crate::question::is_open_in(o.window) || overlay::key_window_number() != window { return false; }
    let What::Popout(from) = o.what else { return false };
    let (_, (left, top), height) = popout_box(o, from);
    let Some(what) = popout_part((at.0 - left, at.1 - top), height) else { return false };
    let then = pressed(o, what, right, Some(at));
    let (window, app) = (o.window, o.app);
    drop(open);
    say_press(&then, "macOS");
    from_queue(window, app, 0, Box::new(move || unsafe { act(then, window, app) }));
    true
}

/// Its box's press, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    let right = matches!(overlay::pressed_with(), overlay::Button::Right);
    if matches!(overlay::pressed_with(), overlay::Button::Other) { return; }
    let done = catch_unwind(AssertUnwindSafe(|| unsafe {
        let then = {
            let mut open = lock(&OPEN);
            let Some(o) = open.as_mut().filter(|o| o.window == window && o.app == app && o.going.is_none()) else { return };
            pressed(o, action & 0xffff_ffff, right, overlay::mouse_at())
        };
        say_press(&then, "gpui");
        act(then, window, app);
    }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

unsafe fn act(then: Then, window: u64, app: u64) {
    match then {
        Then::Nothing => {}
        Then::Redraw => redraw(window, app),
        Then::Close => close(window, app),
        Then::Copy(id) => { crate::native::effects(vec![Effect::Copy(id.to_string())]); redraw(window, app); }
        Then::Sort => {
            crate::native::set_text_setting(PLUGIN, SORT, if lowest() { HIGHEST } else { LOWEST }.into());
            redraw(window, app);
        }
        Then::Details(view, asked) => from_queue(window, app, 0, Box::new(move || begin(view, What::Window(Full::default()), asked, window, app))),
        Then::ViewAs(server, role) => {
            close(window, app);
            // Not inside this press: Discord tells its views about it.
            from_queue(window, app, 0, Box::new(move || view_as(server, role)));
        }
    }
}

fn lowest() -> bool { crate::native::text_setting(PLUGIN, SORT) == LOWEST }

fn pressed(o: &mut Open, what: u64, right: bool, at: Option<(f32, f32)>) -> Then {
    let card = Card::of(o.size);
    let full = match &mut o.what {
        What::Popout(_) => return match what {
            CLOSE => Then::Close,
            SORTED if !right => Then::Sort,
            DETAILS if !right => Then::Details(o.view.clone(), o.asked),
            _ => Then::Nothing,
        },
        What::Window(full) => full,
    };
    // Any press closes the menu, and one around the window does no more than that.
    let menu = full.menu.take();
    let of_menu = menu.and_then(|m| o.view.entries.get(m.line)).map(|e| e.who);
    let closed = if menu.is_some() { Then::Redraw } else { Then::Nothing };
    match (what, of_menu) {
        (COPY_ID, Some(Who::Role(id) | Who::Member(id))) => Then::Copy(id),
        (VIEW_AS, Some(Who::Role(id))) => Then::ViewAs(o.view.server, id),
        (CLOSE, _) if menu.is_none() && !right => Then::Close,
        (LEFT_BAR | RIGHT_BAR, _) if !right => {
            let side = if what == LEFT_BAR { Side::Left } else { Side::Right };
            let (Some(at), Some((top, height))) = (at, thumb(full.all(side, &o.view.entries), card.view, full.scroll(side))) else { return closed };
            let y = card.below(at.1);
            let grab = if y >= top && y < top + height { y - top } else { height / 2.0 };
            full.held = Some((side, grab));
            full.drag(side, y, grab, &o.view.entries, card.view);
            Then::Redraw
        }
        (line, _) if line >= ENTRY => {
            let line = (line - ENTRY) as usize;
            let Some(e) = o.view.entries.get(line) else { return closed };
            if right {
                // The owner's line has none.
                if e.who != Who::Owner && let Some(at) = at { full.menu = Some(Menu { line, at }); }
            } else if full.selected != line {
                full.selected = line;
                full.scroll_to(Side::Right, full.right, &o.view.entries, card.view);
            } else { return closed }
            Then::Redraw
        }
        _ => closed,
    }
}

// ------------------------------------------------------------------ drawing

fn action(what: u64) -> u64 { TAG | what }

unsafe fn put(left: f32, top: f32, width: f32, height: f32) -> ui::Div {
    let mut b = ui::div();
    ui::style(&mut b).absolute().left(left).top(top).size(width, height);
    b
}

fn subtle() -> Color { themed("background-mod-subtle", Color(0.0, 0.0, 1.0, 0.06)) }
fn normal() -> Color { themed("background-mod-normal", Color(0.0, 0.0, 1.0, 0.1)) }
fn strong() -> Color { themed("background-mod-strong", Color(0.0, 0.0, 1.0, 0.16)) }

/// Draws it over `screen`; true while it is still moving.
///
/// # Safety
/// Inside Discord's draw of `window`.
pub unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) -> bool {
    let mut open = lock(&OPEN);
    let Some(o) = open.as_mut().filter(|o| o.window == window && o.app == app) else { return false };
    let ms = |since: Instant| since.elapsed().as_secs_f32() * 1000.0;
    let (seen, still) = o.going.map_or_else(|| fade_at(ms(o.since), false), |g| fade_at(ms(g), true));
    if o.going.is_some() && still { *open = None; return false; }
    let Some(size) = overlay::window_size(o.asked.ns_window) else {
        // Closed with Cmd+W; this is another window at the same address.
        drop(open);
        say("closed: its window is gone");
        forget();
        return false;
    };
    if size != o.size {
        o.size = size;
        let view = Card::of(size).view;
        if let What::Window(full) = &mut o.what { full.menu = None; for s in [Side::Left, Side::Right] { full.scroll_to(s, full.scroll(s), &o.view.entries, view); } }
    }
    let mut around = overlay::pressable(action(CLOSE));
    ui::style(&mut around).cover().opacity(seen);
    match &o.what {
        What::Window(full) => {
            ui::style(&mut around).background(scrim());
            ui::add_div(&mut around, full_window(o, full, (1.0 - seen) * RISE, app));
            if let Some(menu) = &full.menu && let Some(m) = line_menu(o, menu) { ui::add_div(&mut around, m); }
        }
        What::Popout(at) => ui::add_div(&mut around, popout(o, *at)),
    }
    // Vinny's questions are drawn with the window's own boxes, and one that is open goes over this.
    match o.priority.filter(|_| !crate::question::is_open_in(window)) {
        Some(priority) => {
            let later = Deferred { child: ui::finish(around), priority };
            ui::add_element(screen, f::<unsafe extern "C-unwind" fn(*const Deferred) -> Element>(DEFERRED)(&later));
        }
        None => ui::add_div(screen, around),
    }
    !still
}

unsafe fn full_window(o: &Open, full: &Full, lower: f32, app: u64) -> ui::Div {
    let at = Card::of(o.size);
    let mut card = overlay::pressable(action(CARD));
    ui::style(&mut card).absolute().left(at.left).top(at.top + lower).size(at.width, at.height()).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());
    let mut title = put(PADDING, PADDING, at.inside() - 40.0, TITLE);
    ui::style(&mut title).bold().text_size(20.0).line_height(TITLE).one_line();
    ui::add_string(&mut title, string(&format!("{} Permissions", o.view.header)));
    ui::add_div(&mut card, title);
    let mut cross = overlay::pressable(action(CLOSE));
    ui::style(&mut cross).absolute().left(PADDING + at.inside() - 24.0).top(PADDING + 2.0).size(24.0, 24.0).flex_row().center().justify_center().radius(4.0);
    if let Some(over) = ui::hover_style(&mut cross) { over.background(normal()); }
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut card, cross);

    if o.view.entries.is_empty() {
        let mut none = put(PADDING, ABOVE, at.inside(), at.view);
        ui::style(&mut none).flex_row().center().justify_center().text_size(18.0);
        ui::add_text(&mut none, "No permissions to display!");
        ui::add_div(&mut card, none);
        return card;
    }
    let mut left = list_box(&at, Side::Left);
    for (i, e) in o.view.entries.iter().enumerate() {
        let y = i as f32 * LINE_STEP - full.left;
        if y + LINE > 0.0 && y < at.view { ui::add_div(&mut left, line(o, e, i, full.selected == i, y, app)); }
    }
    add_bar(&mut left, &at, Side::Left, full, &o.view.entries);
    ui::add_div(&mut card, left);
    let mut divider = put(PADDING + LEFT + GAP, ABOVE, DIVIDER, at.view);
    ui::style(&mut divider).background(normal());
    ui::add_div(&mut card, divider);
    let mut right = list_box(&at, Side::Right);
    permissions(&mut right, o, full, &at);
    add_bar(&mut right, &at, Side::Right, full, &o.view.entries);
    ui::add_div(&mut card, right);
    card
}

unsafe fn list_box(at: &Card, side: Side) -> ui::Div {
    let (left, wide) = at.list(side);
    let mut b = put(left, ABOVE, wide, at.view);
    ui::style(&mut b).cut_off().cut_off_sides();
    b
}

unsafe fn add_bar(list: &mut ui::Div, at: &Card, side: Side, full: &Full, entries: &[Entry]) {
    let Some((top, height)) = thumb(full.all(side, entries), at.view, full.scroll(side)) else { return };
    let mut track = overlay::pressable(action(if side == Side::Left { LEFT_BAR } else { RIGHT_BAR }));
    ui::style(&mut track).absolute().left(at.list(side).1 - BAR).top(0.0).size(BAR, at.view);
    let mut bar = put(BAR - 4.0, top, 4.0, height);
    ui::style(&mut bar).radius(2.0).background(themed("scrollbar-thin-thumb", Color(0.0, 0.0, 1.0, 0.25)));
    ui::add_div(&mut track, bar);
    ui::add_div(list, track);
}

unsafe fn circle(colour: Color) -> ui::Div {
    let mut dot = ui::div();
    ui::style(&mut dot).size(12.0, 12.0).keep_size().radius(6.0).background(colour);
    dot
}

/// A role, a member or the owner.
unsafe fn line(o: &Open, e: &Entry, i: usize, selected: bool, top: f32, app: u64) -> ui::Div {
    let mut whole = overlay::pressable(action(ENTRY + i as u64));
    let wide = LEFT - BAR;
    ui::style(&mut whole).absolute().left(0.0).top(top).size(wide, LINE).flex_row().center().gap(8.0).padding_sides(0.0, 8.0).radius(5.0);
    if selected { ui::style(&mut whole).background(strong()); }
    else if let Some(over) = ui::hover_style(&mut whole) { over.background(subtle()); }
    let mut room = wide - 16.0;
    let role = if let Who::Role(id) = e.who { o.view.roles.iter().find(|r| r.id == id) } else { None };
    if !matches!(e.who, Who::Member(_)) {
        ui::add_div(&mut whole, circle(role_colour(role.map_or(0, |r| r.colour))));
        room -= 20.0;
    }
    if let Some(icon) = role.and_then(|r| role_icon(r, app)) { ui::add_div(&mut whole, icon); room -= 28.0; }
    let person = if let Who::Member(id) = e.who { o.view.people.get(&id) } else { None };
    if let Some(p) = person {
        let mut face = ui::div();
        ui::style(&mut face).size(20.0, 20.0).keep_size();
        ui::add_round_picture(&mut face, string(&p.picture), 20.0, 0.0, app);
        ui::add_div(&mut whole, face);
        room -= 28.0;
    }
    let name = match e.who {
        Who::Role(_) => role.map_or("Unknown Role", |r| &r.name),
        Who::Member(_) => person.map_or("Unknown User", |p| &p.name),
        Who::Owner => "@owner",
    };
    let mut words = ui::div();
    ui::style(&mut words).text_size(16.0).line_height(20.0);
    if e.who == Who::Owner { ui::style(&mut words).keep_size(); } else { ui::style(&mut words).width_kept(room).one_line(); }
    ui::add_string(&mut words, string(name));
    ui::add_div(&mut whole, words);
    if e.who == Who::Owner { ui::add_icon(&mut whole, "icons/Crown.svg", 18.0, ink()); }
    whole
}

/// The picture or the emoji of a role.
unsafe fn role_icon(r: &Role, app: u64) -> Option<ui::Div> {
    let mut icon = ui::div();
    ui::style(&mut icon).size(20.0, 20.0).keep_size().flex_row().center().justify_center();
    if let Some(hash) = &r.icon { ui::add_picture(&mut icon, string(&format!("https://cdn.discordapp.com/role-icons/{}/{hash}.webp?size=40", r.id)), 20.0, 0.0, 0.0, app); }
    else { ui::style(&mut icon).text_size(16.0).line_height(20.0); ui::add_string(&mut icon, string(r.emoji.as_deref()?)); }
    Some(icon)
}

const TIP_WIDTH: f32 = 280.0;
/// How wide text of `size` px is at most, about, when its Latin letters take `letter` px: Chinese,
/// Japanese and Korean ones and emoji are as wide as they are tall, other alphabets a little wider.
fn wide(text: &str, letter: f32, size: f32) -> f32 {
    text.chars().map(|c| match crate::raw_dialog::cells(c) { 0 => 0.0, 1 if c < '\u{250}' => letter, 1 => letter + 1.0, _ => size }).sum()
}

/// How tall a tooltip with this text is, about.
fn tip_height(text: &str) -> f32 { (wide(text, 7.0, 14.0) / TIP_WIDTH).ceil().max(1.0) * 18.0 + 18.0 }

/// The rows at the right. Their tooltips are kept inside the list, which cuts off what sticks out.
unsafe fn permissions(list: &mut ui::Div, o: &Open, full: &Full, at: &Card) {
    let Some(e) = o.view.entries.get(full.selected) else { return };
    let rows = e.shown();
    let wide = at.list(Side::Right).1 - BAR;
    let in_view = |i: usize| { let y = i as f32 * ROW - full.right; (y + ROW > 0.0 && y < at.view).then_some(y) };
    for (i, (which, allowed)) in rows.iter().enumerate() {
        let Some(y) = in_view(i) else { continue };
        let mut row = put(0.0, y, wide, ROW);
        let mut mark = put(10.0, 10.0, 24.0, 24.0);
        ui::style(&mut mark).flex_row().center().justify_center().border(1.0, strong());
        let (file, colour) = if *allowed { ("icons/CheckmarkLarge.svg", themed("status-positive", Color(0.38, 0.5, 0.45, 1.0))) } else { ("icons/XLarge.svg", themed("status-danger", Color(0.99, 0.7, 0.6, 1.0))) };
        ui::add_icon(&mut mark, file, 20.0, colour);
        ui::add_div(&mut row, mark);
        let mut name = put(39.0, 12.0, wide - 39.0 - 36.0, 20.0);
        ui::style(&mut name).text_size(16.0).line_height(20.0).one_line();
        ui::add_text(&mut name, shown(&o.words.names[*which]));
        ui::add_div(&mut row, name);
        if i + 1 < rows.len() {
            let mut under = put(0.0, ROW - DIVIDER, wide, DIVIDER);
            ui::style(&mut under).background(normal());
            ui::add_div(&mut row, under);
        }
        ui::add_div(list, row);
    }
    // After all rows: a tooltip lies over the rows around it.
    for (i, (which, _)) in rows.iter().enumerate() {
        let Some(y) = in_view(i) else { continue };
        const GROUP: &str = "vinny-permission-info";
        let mut info = put(wide - 26.0, y + 10.0, 24.0, 24.0);
        ui::block_mouse(&mut info);
        let muted = themed("interactive-muted", Color(0.0, 0.0, 0.4, 1.0));
        if ui::group(&mut info, GROUP) {
            ui::add_icon_hovered(&mut info, "icons/CircleInformation.svg", 24.0, muted, GROUP, themed("interactive-icon-active", ink()));
            let text = shown(&o.words.abouts[*which]);
            let height = tip_height(text);
            let top = (y + 22.0 - height / 2.0).min(at.view - height).max(0.0) - (y + 10.0);
            tip_at(&mut info, GROUP, |bubble| {
                let mut words = ui::div();
                ui::style(&mut words).width_kept(TIP_WIDTH).line_height(18.0);
                ui::add_text(&mut words, text);
                ui::add_div(bubble, words);
            }, false, |over| { over.right(32.0).top(top); });
        } else { ui::add_icon(&mut info, "icons/CircleInformation.svg", 24.0, muted); }
        ui::add_div(list, info);
    }
}

const MENU_WIDTH: f32 = 188.0;
const MENU_ITEM: f32 = 32.0;

/// Where a box goes that wants its corner at `at`: inside the window.
fn kept_in(at: (f32, f32), size: (f32, f32), window: (f32, f32)) -> (f32, f32) {
    (at.0.min(window.0 - size.0 - 8.0).max(8.0), at.1.min(window.1 - size.1 - 8.0).max(8.0))
}

unsafe fn line_menu(o: &Open, menu: &Menu) -> Option<ui::Div> {
    let mut items = match o.view.entries.get(menu.line)?.who {
        Who::Role(_) => vec![(role_word("COPY_ID_ROLE", "Copy Role ID"), "icons/Id.svg", COPY_ID)],
        Who::Member(_) => vec![(role_word("COPY_ID_USER", "Copy User ID"), "icons/Id.svg", COPY_ID)],
        Who::Owner => return None,
    };
    if o.view.view_as && matches!(o.view.entries[menu.line].who, Who::Role(_)) { items.push((role_word("VIEW_AS_ROLE", "View Server As Role"), "icons/ArrowLargeRight.svg", VIEW_AS)); }
    let height = items.len() as f32 * MENU_ITEM + 18.0;
    let (left, top) = kept_in(menu.at, (MENU_WIDTH, height), o.size);
    let mut b = overlay::pressable(action(CARD));
    ui::style(&mut b).absolute().left(left).top(top).size(MENU_WIDTH, height).radius(8.0).padding(8.0)
        .border(1.0, themed("border-subtle", outline())).background(themed("background-surface-higher", Color(0.65, 0.05, 0.16, 1.0)));
    for (words, icon, what) in items {
        let mut item = overlay::pressable(action(what));
        ui::style(&mut item).height(MENU_ITEM).flex_row().center().space_between().padding_sides(0.0, 8.0).radius(4.0).text_size(14.0).medium();
        if let Some(over) = ui::hover_style(&mut item) { over.background(subtle()); }
        ui::add_text(&mut item, shown(&words));
        ui::add_icon(&mut item, icon, 18.0, ink());
        ui::add_div(&mut b, item);
    }
    Some(b)
}

unsafe fn role_word(key: &str, english: &str) -> String { crate::typing_list::discords_text(key).filter(|t| !t.is_empty()).unwrap_or_else(|| english.into()) }

// ------------------------------------------------------------------ the popout

const POPOUT_WIDTH: f32 = 500.0;
const POPOUT_PADDING: f32 = 16.0;
const CHIP: f32 = 24.0;
const CHIP_GAP: f32 = 4.0;

/// How tall the popout is, about, for chips with these words: gpui breaks the lines itself.
fn popout_height<'a>(chips: impl Iterator<Item = &'a str>) -> f32 {
    let (mut lines, mut used) = (0, f32::MAX);
    for c in chips {
        let wide = wide(c, 7.0, 12.0) + 30.0;
        if used + wide > POPOUT_WIDTH - 2.0 * POPOUT_PADDING - 2.0 { lines += 1; used = 0.0; }
        used += wide + CHIP_GAP;
    }
    let chips = if lines == 0 { 0.0 } else { 8.0 + lines as f32 * (CHIP + CHIP_GAP) - CHIP_GAP };
    2.0 * POPOUT_PADDING + 2.0 + 24.0 + chips
}

/// Under the shield and in its middle; over it if there is no room below and more above.
fn popout_place(at: (f32, f32), height: f32, window: (f32, f32)) -> (f32, f32) {
    const AWAY: f32 = 20.0;
    let below = window.1 - at.1 - AWAY - 8.0;
    let top = if height > below && at.1 > window.1 / 2.0 { at.1 - AWAY - height } else { at.1 + AWAY };
    kept_in((at.0 - POPOUT_WIDTH / 2.0, top), (POPOUT_WIDTH, height), window)
}

fn chip_words<'a>(o: &'a Open, g: &Granted) -> &'a str { g.what.map_or(o.words.owner.as_str(), |i| &o.words.names[i]) }

/// What the popout shows, where it is, and how tall about.
fn popout_box(o: &Open, at: (f32, f32)) -> (Vec<Granted>, (f32, f32), f32) {
    let all = granted(&o.view.roles, o.view.owner, lowest());
    let height = popout_height(all.iter().map(|g| chip_words(o, g))).min(o.size.1 - 16.0);
    (all, popout_place(at, height, o.size), height)
}

/// What is pressed at `x`, `y` in the popout. Its two buttons are at the right of its first line.
fn popout_part((x, y): (f32, f32), height: f32) -> Option<u64> {
    if !(0.0..POPOUT_WIDTH).contains(&x) || !(0.0..height).contains(&y) { return None; }
    let from_right = POPOUT_WIDTH - 1.0 - POPOUT_PADDING - x;
    let in_line = (0.0..24.0).contains(&(y - 1.0 - POPOUT_PADDING));
    Some(if in_line && (0.0..24.0).contains(&from_right) { DETAILS } else if in_line && (32.0..56.0).contains(&from_right) { SORTED } else { CARD })
}

unsafe fn chip(words: &str, colour: u32) -> ui::Div {
    let mut b = ui::div();
    ui::style(&mut b).height(CHIP).keep_size().flex_row().center().gap(6.0).padding_sides(0.0, 7.0).radius(8.0).border(1.0, themed("border-subtle", outline())).text_size(12.0).medium();
    ui::add_div(&mut b, circle(role_colour(colour)));
    ui::add_string(&mut b, string(words));
    b
}

unsafe fn popout(o: &Open, at: (f32, f32)) -> ui::Div {
    let lowest = lowest();
    let (all, (left, top), height) = popout_box(o, at);
    let mut card = overlay::pressable(action(CARD));
    ui::style(&mut card).absolute().left(left).top(top).width(POPOUT_WIDTH).flex_column().gap(8.0).padding(POPOUT_PADDING).radius(8.0)
        .border(1.0, themed("border-subtle", outline())).background(themed("background-surface-high", Color(0.65, 0.05, 0.14, 1.0))).text_color(themed("text-default", ink()));

    let mut head = ui::div();
    ui::style(&mut head).height(24.0).flex_row().center().space_between();
    let mut title = ui::div();
    ui::style(&mut title).bold().text_size(16.0);
    ui::add_text(&mut title, "Permissions");
    ui::add_div(&mut head, title);
    let mut buttons = ui::div();
    ui::style(&mut buttons).flex_row().gap(8.0);
    let sort = if lowest { ("icons/ArrowLargeDown.svg", "Sorting by Lowest Role", SORTED) } else { ("icons/ArrowLargeUp.svg", "Sorting by Highest Role", SORTED) };
    for (icon, tip, what) in [sort, ("icons/MoreHorizontal.svg", "Role Details", DETAILS)] {
        const GROUP: &str = "vinny-permissions-button";
        let mut b = overlay::pressable(action(what));
        ui::style(&mut b).size(24.0, 24.0).flex_row().center().justify_center();
        ui::add_icon(&mut b, icon, 24.0, themed("text-default", ink()));
        if ui::group(&mut b, GROUP) { crate::composer::add_tip(&mut b, GROUP, tip, false); }
        ui::add_div(&mut buttons, b);
    }
    ui::add_div(&mut head, buttons);
    ui::add_div(&mut card, head);
    if all.is_empty() { return card; }

    let mut chips = ui::div();
    ui::style(&mut chips).flex_row().flex_wrap().gap(CHIP_GAP);
    for g in &all {
        const GROUP: &str = "vinny-permission-chip";
        let mut one = chip(chip_words(o, g), g.colour);
        ui::block_mouse(&mut one);
        if ui::group(&mut one, GROUP) {
            tip_at(&mut one, GROUP, |bubble| {
                let mut inside = ui::div();
                ui::style(&mut inside).flex_row().center().gap(4.0);
                ui::add_text(&mut inside, "Granted By");
                ui::add_div(&mut inside, chip(&g.by, g.colour));
                ui::add_div(bubble, inside);
            }, false, |over| { over.left(-150.0).right(-150.0).bottom_fraction(1.0).justify_center().padding_bottom(8.0); });
        }
        ui::add_div(&mut chips, one);
    }
    // More than the window has room for.
    if height >= o.size.1 - 16.0 && ui::can_scroll() {
        ui::style(&mut card).height(height);
        chips = ui::scrolling("vinny-permissions-popout", chips, 0.0);
    }
    ui::add_div(&mut card, chips);
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(id: u64) -> Role { Role { id, name: "r".into(), permissions: 1 << 10, ..Role::default() } }
    fn entry(who: Who) -> Entry { Entry { who, allow: 1 << 10, deny: 0, all: true } }
    fn open(entries: Vec<Entry>, what: What) -> Open {
        let view = View { server: 9, header: "h".into(), owner: false, roles: vec![role(1)], entries, people: Default::default(), missing: vec![], view_as: true };
        let words = Words { names: vec![], abouts: vec![], owner: String::new() };
        Open { window: 1, app: 2, serial: 1, asked: Asked { about: About::Channel(4), me: None, ns_window: 3 }, needs: 0, size: (1200.0, 800.0), priority: None, view: Arc::new(view), words, what, since: Instant::now(), going: None }
    }
    fn full(o: &Open) -> &Full { match &o.what { What::Window(f) => f, _ => panic!() } }

    #[test]
    fn the_window_is_vencords_and_fits() {
        let c = Card::of((1600.0, 1200.0));
        assert_eq!((c.width, c.view), (960.0, 760.0));
        assert_eq!(Card::of((1600.0, 900.0)).view, 720.0, "80 % of the window");
        for size in [(1600.0, 1200.0), (940.0, 500.0), (700.0, 400.0)] {
            let c = Card::of(size);
            assert!(c.left >= 0.0 && c.left + c.width <= size.0 && c.top >= 0.0 && c.top + c.height() <= size.1, "{size:?}: {c:?}");
        }
        assert_eq!(c.list_at((c.left + 1.0 + PADDING, c.top + 1.0 + ABOVE)), Some(Side::Left));
        assert_eq!(c.list_at((c.left + 400.0, c.top + 200.0)), Some(Side::Right));
        assert_eq!((c.list_at((c.left + 400.0, c.top + 5.0)), c.list_at((0.0, 300.0))), (None, None));
    }

    #[test]
    fn a_line_is_chosen_and_the_list_scrolls_no_further_than_its_end() {
        let mut o = open(vec![entry(Who::Role(1)), Entry { all: false, ..entry(Who::Member(5)) }], What::Window(Full::default()));
        let view = Card::of(o.size).view;
        assert_eq!(key(&mut o, Key::PageDown), Did::Redraw);
        for _ in 0..20 { key(&mut o, Key::PageDown); }
        assert_eq!(full(&o).right, PERMISSIONS.len() as f32 * ROW - DIVIDER - view);
        assert!(matches!(pressed(&mut o, ENTRY + 1, false, None), Then::Redraw));
        assert_eq!((full(&o).selected, full(&o).right), (1, 0.0), "a shorter list isn't left scrolled");
        assert!(matches!(pressed(&mut o, ENTRY + 1, false, None), Then::Nothing));
        assert!(matches!(pressed(&mut o, ENTRY + 7, false, None), Then::Nothing));
        assert!(matches!(pressed(&mut o, CLOSE, false, None), Then::Close));
    }

    #[test]
    fn the_menu_is_of_the_line_and_goes_first() {
        let mut o = open(vec![entry(Who::Role(1)), entry(Who::Member(5)), entry(Who::Owner)], What::Window(Full::default()));
        let at = Some((30.0, 40.0));
        pressed(&mut o, ENTRY, true, at);
        assert_eq!(full(&o).menu, Some(Menu { line: 0, at: (30.0, 40.0) }));
        assert_eq!(full(&o).selected, 0);
        assert!(matches!(pressed(&mut o, VIEW_AS, false, at), Then::ViewAs(9, 1)));
        pressed(&mut o, ENTRY + 1, true, at);
        assert!(matches!(pressed(&mut o, COPY_ID, false, at), Then::Copy(5)));
        assert!(matches!(pressed(&mut o, COPY_ID, false, at), Then::Nothing), "the menu is gone");
        pressed(&mut o, ENTRY + 2, true, at);
        assert_eq!(full(&o).menu, None, "the owner has none");
        pressed(&mut o, ENTRY, true, at);
        assert_eq!(key(&mut o, Key::Escape), Did::Redraw);
        assert_eq!(key(&mut o, Key::Escape), Did::Close);
        pressed(&mut o, ENTRY, true, at);
        assert!(matches!(pressed(&mut o, CLOSE, false, at), Then::Redraw), "only the menu closes");
    }

    #[test]
    fn the_scroll_bar_is_held_where_it_was_taken() {
        let mut o = open(vec![entry(Who::Role(1))], What::Window(Full::default()));
        let c = Card::of(o.size);
        assert!(matches!(pressed(&mut o, RIGHT_BAR, false, Some((0.0, c.top + 1.0 + ABOVE + 10.0))), Then::Redraw));
        assert_eq!((full(&o).held, full(&o).right), (Some((Side::Right, 10.0)), 0.0));
        let What::Window(f) = &mut o.what else { panic!() };
        assert!(f.drag(Side::Right, c.view, 10.0, &o.view.entries, c.view));
        assert_eq!(f.right, f.all(Side::Right, &o.view.entries) - c.view);
        assert!(matches!(pressed(&mut o, LEFT_BAR, false, Some((0.0, 100.0))), Then::Nothing), "a short list has none");
    }

    #[test]
    fn the_popouts_buttons() {
        let mut o = open(vec![], What::Popout((5.0, 5.0)));
        assert!(matches!(pressed(&mut o, SORTED, false, None), Then::Sort));
        assert!(matches!(pressed(&mut o, DETAILS, false, None), Then::Details(..)));
        assert!(matches!(pressed(&mut o, CARD, false, None), Then::Nothing));
        assert!(matches!(pressed(&mut o, CLOSE, true, None), Then::Close));
        assert_eq!(key(&mut o, Key::Down), Did::Nothing);
    }

    #[test]
    fn the_popout_stays_in_the_window() {
        let window = (1200.0, 800.0);
        assert_eq!(popout_place((600.0, 100.0), 300.0, window), (350.0, 120.0));
        assert_eq!(popout_place((600.0, 700.0), 300.0, window), (350.0, 380.0), "above");
        assert_eq!(popout_place((1190.0, 300.0), 760.0, window), (692.0, 32.0));
        assert_eq!(popout_height(std::iter::empty()), 58.0);
        assert_eq!(popout_height(["Kick"].into_iter()), 58.0 + 32.0);
        assert!(popout_height(["A long permission name"; 53].into_iter()) > 400.0);
        // Four chips of eight wide letters fit in no line of 466 px.
        assert_eq!(popout_height(["管理者権限管理者"; 4].into_iter()), 58.0 + 32.0 + 28.0);
        assert!(tip_height(&"権".repeat(60)) > tip_height(&"a".repeat(60)));
    }

    #[test]
    fn a_press_in_the_popout_is_found_without_discord() {
        assert_eq!(popout_part((470.0, 25.0), 90.0), Some(DETAILS));
        assert_eq!(popout_part((440.0, 25.0), 90.0), Some(SORTED));
        for at in [(455.0, 25.0), (440.0, 60.0), (490.0, 25.0), (0.0, 0.0)] { assert_eq!(popout_part(at, 90.0), Some(CARD), "{at:?}"); }
        for at in [(-1.0, 25.0), (500.0, 25.0), (20.0, 90.0)] { assert_eq!(popout_part(at, 90.0), None, "{at:?}"); }
    }

    #[test]
    fn members_that_came_change_no_choice() {
        let mut o = open(vec![entry(Who::Role(1)), entry(Who::Member(5))], What::Window(Full { selected: 1, menu: Some(Menu { line: 1, at: (0.0, 0.0) }), ..Full::default() }));
        let view = |entries| View { server: 9, header: "h".into(), owner: false, roles: vec![], entries, people: Default::default(), missing: vec![], view_as: true };
        renew(&mut o, view(vec![entry(Who::Role(1)), entry(Who::Member(5))]));
        assert!(full(&o).selected == 1 && full(&o).menu.is_some());
        renew(&mut o, view(vec![entry(Who::Member(5))]));
        assert!(full(&o).selected == 0 && full(&o).menu.is_none(), "still the same person");
        renew(&mut o, view(vec![]));
        assert_eq!(full(&o).selected, 0);
    }

    #[test]
    fn its_presses_are_no_one_elses() {
        let all = [CLOSE, CARD, SORTED, DETAILS, COPY_ID, VIEW_AS, LEFT_BAR, RIGHT_BAR, ENTRY, ENTRY + 0xffff];
        let theirs = [crate::hidden_page::owns, crate::who_reacted::owns, crate::question::owns, crate::server_list::owns, crate::pin_dms::owns, crate::translate_dialog::owns,
            crate::category_dialog::owns, crate::drive_upload::owns, crate::timestamp_picker::owns, crate::raw_dialog::owns, crate::review_dialog::owns, crate::review_card::owns, crate::typing_list::owns, crate::member_permissions::owns];
        for a in all { assert!(owns(action(a)) && theirs.iter().all(|o| !o(action(a)))); }
    }

    /// `cargo test -p vinny-loader -- --ignored permissions_dialog::`: the names Discord's own build knows.
    #[test]
    #[ignore]
    fn icons_colours_and_texts_are_in_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let has = |t: &str| memchr_find(&file, t.as_bytes());
        for icon in ["XLarge", "CheckmarkLarge", "CircleInformation", "Crown", "Id", "ArrowLargeRight", "ArrowLargeUp", "ArrowLargeDown", "MoreHorizontal", "PrivacyAndSafety"] { assert!(has(&format!("icons/{icon}.svg")), "{icon}"); }
        for colour in ["background-mod-subtle", "background-mod-normal", "background-mod-strong", "status-positive", "status-danger", "interactive-muted", "interactive-icon-active",
            "interactive-icon-default", "user-profile-border", "user-profile-background-hover", "background-surface-higher", "background-surface-high", "border-subtle"] { assert!(has(colour), "{colour}"); }
        for p in &PERMISSIONS { assert!(has(p.key) && has(p.about_key), "{}", p.key); }
        for key in ["GUILD_OWNER", "COPY_ID_ROLE", "COPY_ID_USER", "VIEW_AS_ROLE"] { assert!(has(key), "{key}"); }
        // Discord's own list: 0x48 bytes a permission, its bit at +0x30.
        let word = |at: usize| u64::from_le_bytes(file[at..at + 8].try_into().unwrap());
        let theirs: std::collections::BTreeSet<u64> = (0x1a81_bb00..0x1a81_ca30).step_by(0x48).map(|at| word(at + 0x30)).collect();
        let ours: std::collections::BTreeSet<u64> = PERMISSIONS.iter().map(|p| 1 << p.bit).collect();
        let ours_as_numbers: std::collections::BTreeSet<u64> = PERMISSIONS.iter().map(|p| p.bit as u64).collect();
        assert!(theirs == ours || theirs == ours_as_numbers, "the same permissions as Discord's settings");
    }

    /// `cargo test -p vinny-loader -- --ignored permissions_dialog::`: what puts the window over Discord's popovers.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [DEFERRED, DEFERRED_LAYOUT, DEFERRED_LATER, NEXT, PRIORITY] { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        let at = |o: usize| u32::from_le_bytes(file[o..o + 4].try_into().unwrap());
        // Where the `bl` at `o` goes, and the address its `adrp; add` makes.
        let called = |o: usize| (o as i64 + (((at(o) << 6) as i32 >> 6) as i64) * 4) as u64;
        let made = |o: usize| {
            let pages = (((at(o) >> 5 & 0x7_ffff) << 2 | at(o) >> 29 & 3) << 11) as i32 >> 11;
            ((o & !0xfff) as i64 + pages as i64 * 0x1000) as u64 + (at(o + 4) >> 10 & 0xfff) as u64
        };
        assert_eq!((at(0xab7cc40), std::mem::offset_of!(Deferred, priority)), (0xa941_8808, 0x20), "ldp x8, x2, [x0, #0x18]");
        assert_eq!((at(0xaab6cf0), at(0xaab6cf8)), (0xf940_21ad, 0xf940_214a), "ldr x13, [x13, #0x40]; ldr x10, [x10, #0x40]: painted and pressed by priority");
        // Profiles opened by Discord's navigation, its popovers and its dialogs take their numbers from the same place.
        assert!([0x6f24ffc, 0x6fa8dd0, 0x9f094fc].iter().all(|&o| made(o) == made(0x9e7b158)));
        assert_eq!((at(0x9e7b148), at(0x9e7b14c), at(0x9e7b164)), (0xf940_0008, 0x3940_0109, 0xf829_0100), "ldr x8, [x0]; ldrb w9, [x8]; ldadd x9, x0, [x8]");
        // What a dialog's priority is made of, and the same for a popover without the 10.
        assert_eq!(called(0x9f04e3c), PRIORITY.0, "a dialog's");
        assert_eq!((at(0xa6e3cbc), at(0xa6e3cc0), at(0xa6e3cc4), at(0xa6e3cdc)), (0x5280_800d, 0x72a1_000d, 0x8b0d_014a, 0xd100_2900), "0x8000400 + 2 * number - 10");
        assert_eq!((at(0xa24bfa4), at(0xa24bfa8), at(0xa24bfac)), (0x5280_8009, 0x72a1_0009, 0x8b09_0117), "0x8000400 + 2 * number");
        let (ours, later) = (2 * 100, 100 + SKIPPED + 1);
        assert!(2 * later - UNDER > ours && 2 * (later - 1) - UNDER == ours, "the next dialog is over it, and one number less wouldn't do");
        assert!(2 * 99 + 1 < ours, "over the content of the popover before it");
        assert_eq!(at(0x9e53cb8), 0x9100_06f7, "add x23, x23, #1: a popover's content is one above its backdrop");
        assert_eq!(at(0x9c5f814), 0x5280_00a0, "mov w0, #5: a tooltip's kind");
    }

    fn memchr_find(file: &[u8], what: &[u8]) -> bool {
        let first = what[0];
        file.iter().enumerate().any(|(i, b)| *b == first && file[i..].starts_with(what))
    }
}
