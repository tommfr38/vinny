//! ViewRaw's window and where it is opened from: the hover toolbar's button (left and right
//! click), the right-click menus, and the menus of roles.
//!
//! Stable 2.0.102170; research, evidence, guesses and every difference from Vencord:
//! `vault/Research/Menu Plugins - Raw.md`.
//!
//! - **Read** on a thread of its own (`raw_data.rs`), so no lock of Discord's can be held twice.
//! - **Drawn** over the window by the root's draw (`question.rs`), or over the settings of a
//!   server or channel when those cover the window (`settings_page.rs`). The text is one list that
//!   Vinny scrolls itself: only the lines in view are drawn, however long it is.
//! - **Right click**: Discord's toolbar buttons only report left clicks. They do report where they
//!   are, and the bar whether the mouse is on it, so an AppKit monitor takes a right click there.
//! - **Roles** have menus of their own: on a profile, on a mention, and in a server's settings.
//!
//! D15: what is shown is never logged, nor whose it is.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::ops::Range as Span;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use vinny::core::{Effect, MenuKind, MenuSubject};

use crate::composer::themed;
use crate::menus::{icons, Line, Place, Rich};
use crate::message_row::f;
use crate::overlay::{self, from_queue, lock, shown, stop_input, word, Input, Key};
use crate::question::{fade_at, outline, PADDING, surface, RISE, scrim, ink};
use crate::raw_data::{self, Of};
use crate::translation_row::string;
use crate::ui::{self, Color};

type Range = (u64, u64, u64);

static ON: AtomicBool = AtomicBool::new(false);
fn on() -> bool { ON.load(Ordering::Relaxed) }
fn say(line: &str) { crate::log(&format!("raw data: {line}")); }

/// The plugin's switch. From any thread.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if !on { lock(&HOVERED).take(); lock(&BUTTONS).clear(); }
    if cfg!(test) { return; }
    dispatch2::DispatchQueue::main().exec_async(|| {
        let _ = catch_unwind(|| if self::on() { overlay::take_right_presses(BUTTON, right_press) } else { stop_input(BUTTON); });
    });
    if on { return; }
    let open = lock(&DIALOG).as_ref().map(|d| (d.window, d.app));
    if let Some((window, app)) = open { from_queue(window, app, 0, Box::new(move || unsafe { close(window, app) })); }
}

fn setting(key: &str, default: bool) -> bool { crate::native::named_setting("ViewRaw", key).unwrap_or(default) }

fn toast(words: &str) { crate::native::effects(vec![Effect::Toast(words.into())]); }

// ------------------------------------------------------------------ the menus

fn item(id: &'static str, of: Of) -> Line {
    Line::Rich(Rich { id, label: "View Raw".into(), icon: Some(icons::BRACKETS), act: Rc::new(move |window, app| open(of.clone(), window, app)) })
}

/// The line for a menu about `s`. On messages only with Vencord's setting for it.
pub(crate) fn lines(s: &MenuSubject) -> Option<(Place, Vec<Line>)> {
    if !on() || !raw_data::ready() { return None; }
    let (id, of) = match s.kind {
        MenuKind::Message if setting("messageContextMenu", false) => ("vc-view-message-raw", Of::Message { channel: s.channel_id, id: s.message_id? }),
        MenuKind::Message => return None,
        MenuKind::Channel | MenuKind::GroupDm => ("vc-view-channel-raw", Of::Channel(s.channel_id?)),
        MenuKind::Guild => ("vc-view-guild-raw", Of::Guild(s.guild_id?)),
        MenuKind::User => ("vc-view-user-raw", Of::User(s.user_id?)),
    };
    Some((Place::BeforeLastItem, vec![item(id, of)]))
}

/// The line for the menu of a profile's three dots, opened in `server`.
pub(crate) fn profile_lines(user: u64, server: Option<u64>) -> Option<(Place, Vec<Line>)> {
    (on() && raw_data::ready()).then(|| (Place::BeforeLastItem, vec![item("vc-view-profile-raw", Of::Profile { user, server })]))
}

// ------------------------------------------------------------------ the toolbar's button

const BUTTON: &str = "raw button";
/// The message whose toolbar has the mouse on it.
static HOVERED: Mutex<Option<u64>> = Mutex::new(None);
/// Where the button was last laid out, by message: two toolbars can be up at once.
static BUTTONS: Mutex<Vec<Button>> = Mutex::new(Vec::new());
#[derive(Clone, Copy)]
struct Button { message: u64, window: u64, app: u64, at: [f32; 4] }
const BUTTONS_KEPT: usize = 4;

/// The mouse came onto a message's toolbar, or left it.
pub fn hovered(message: u64, on_it: bool) {
    if !on() { return; }
    let mut now = lock(&HOVERED);
    if on_it { *now = Some(message); } else if *now == Some(message) { *now = None; }
}

/// The button's place in its window: x, y, width, height.
pub fn placed(message: u64, at: [f32; 4], window: u64, app: u64) {
    if !on() { return; }
    let mut all = lock(&BUTTONS);
    all.retain(|b| b.message != message);
    if all.len() >= BUTTONS_KEPT { all.remove(0); }
    all.push(Button { message, window, app, at });
}

/// Whose button is at that point of a window, if the mouse is on its toolbar.
fn button_at(x: f32, y: f32) -> Option<Button> {
    let message = (*lock(&HOVERED))?;
    let b = *lock(&BUTTONS).iter().find(|b| b.message == message)?;
    (x >= b.at[0] && x < b.at[0] + b.at[2] && y >= b.at[1] && y < b.at[1] + b.at[3]).then_some(b)
}

fn right_press(_: isize, input: Input) -> bool {
    let Input::RightPress(x, y) = input else {
        // The toolbar may go without Discord saying that the mouse left it.
        *lock(&HOVERED) = None;
        return false;
    };
    if !on() { return false; }
    let Some(b) = button_at(x, y) else { return false };
    if is_in(b.window) || lock(&LAYERS).iter().any(|l| l.window == b.window && l.up) { return false; }
    // gpui's window it was laid out in must be the one with the keyboard: a point is only a point in one.
    if !crate::question::knows(b.window, b.app) { return false; }
    pressed(b.message, true, b.window, b.app);
    true
}

/// The button was clicked: one side opens the window, the other copies the text, as the setting says.
pub fn pressed(message: u64, right: bool, window: u64, app: u64) {
    if !on() { return; }
    let of = Of::Message { channel: None, id: message };
    if right == (crate::native::text_setting("ViewRaw", "clickMethod") == "Right") { return open(of, window, app); }
    let me = crate::gateway::screen_account();
    std::thread::spawn(move || {
        let _ = catch_unwind(|| match raw_data::read(&of, me) {
            None => unread(&of),
            Some(m) if m.copied().is_empty() => toast("Can't copy empty message."),
            Some(m) => copy(m.copied().into(), "Copied to clipboard!"),
        });
    });
}

fn copy(text: String, words: &str) { crate::native::effects(vec![Effect::Copy(text), Effect::Toast(words.into())]); }

fn unread(of: &Of) {
    say(&format!("a {} wasn't in Discord's cache, or not as Vinny knows it", of.name()));
    toast(&format!("Discord hasn't loaded this {}'s data.", of.name().to_lowercase()));
}

// ------------------------------------------------------------------ the text

/// Discord's code font, `gg sans mono`, is 0.6 of its size wide in every letter.
const SIZE: f32 = 14.0;
const CELL: f32 = SIZE * 0.6;
const LINE: f32 = 18.0;
/// Around the text in a code block, its border counted in.
const PAD: f32 = 9.0;
const HEAD: f32 = 20.0;

/// How many cells a letter takes: those of other fonts only roughly.
pub(crate) fn cells(c: char) -> usize {
    match c as u32 {
        9 => 4,
        0x300..=0x36f | 0x200b..=0x200f | 0x2060 | 0xfe00..=0xfe0f | 0xfeff => 0,
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1faff | 0x20000..=0x3fffd => 2,
        _ => 1,
    }
}
fn width(text: &str) -> usize { text.chars().map(cells).sum() }

/// A drawn line: bytes `at` of the text, in the text's own line that starts at `line`.
#[derive(Clone, Debug, PartialEq)]
struct Row { line: usize, at: Span<usize> }

/// The lines of `text`, none wider than `columns`: broken after a space if there is one.
fn wrap(text: &str, columns: usize) -> Vec<Row> {
    let (mut rows, mut line) = (Vec::new(), 0);
    for l in text.split('\n') {
        let (mut from, mut used, mut space, mut words) = (0, 0, None, false);
        for (i, c) in l.char_indices() {
            if used + cells(c) > columns && i > from {
                let at = space.take().unwrap_or(i);
                rows.push(Row { line, at: line + from..line + at });
                (from, used) = (at, width(&l[at..i]));
            }
            used += cells(c);
            // The spaces a line begins with aren't a place to break it.
            if c != ' ' { words = true } else if words { space = Some(i + 1) }
        }
        rows.push(Row { line, at: line + from..line + l.len() });
        line += l.len() + 1;
    }
    rows
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token { Plain, Key, Text, Number, Word }

/// The parts of one line of the JSON Vinny writes: a key, or a value, or both.
fn tokens(line: &str) -> Vec<(Span<usize>, Token)> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let from = i;
        let kind = match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' { i += if b[i] == b'\\' { 2 } else { 1 }; }
                i = (i + 1).min(b.len());
                if b.get(i) == Some(&b':') { Token::Key } else { Token::Text }
            }
            b'-' | b'0'..=b'9' => { while i < b.len() && !matches!(b[i], b',' | b' ') { i += 1; } Token::Number }
            b'a'..=b'z' => { while i < b.len() && b[i].is_ascii_lowercase() { i += 1; } Token::Word }
            _ => { while i < b.len() && !matches!(b[i], b'"' | b'-' | b'0'..=b'9' | b'a'..=b'z') { i += 1; } Token::Plain }
        };
        out.push((from..i, kind));
    }
    out
}

fn colour(t: Token) -> Color {
    let plain = themed("text-code", themed("text-default", ink()));
    match t {
        Token::Plain => plain,
        Token::Key => themed("text-code-property", plain),
        Token::Text => themed("text-code-string", plain),
        Token::Number => themed("text-code-number", plain),
        Token::Word => themed("text-code-keyword", plain),
    }
}

struct Block { top: f32, rows: Vec<Row> }
impl Block {
    fn height(&self) -> f32 { self.rows.len() as f32 * LINE + 2.0 * PAD }
    /// Which lines are to be seen in a list `view` tall, scrolled by `scroll`.
    fn seen(&self, scroll: f32, view: f32) -> Span<usize> {
        let line = |y: f32| ((y - self.top - PAD) / LINE).max(0.0);
        let to = (line(scroll + view).ceil() as usize).min(self.rows.len());
        (line(scroll) as usize).min(to)..to
    }
}

/// Everything in the list: the headings and code blocks, from the top.
struct Laid { columns: usize, heads: Vec<(f32, &'static str)>, blocks: Vec<Block>, height: f32 }

fn lay(texts: &[String], columns: usize) -> Laid {
    let mut l = Laid { columns, heads: vec![], blocks: vec![], height: 0.0 };
    for (i, t) in texts.iter().enumerate() {
        // Vencord's headings: only for a message with text, 8 pixels above the block, 16 below the one before.
        if texts.len() > 1 {
            if i > 0 { l.height += 16.0; }
            l.heads.push((l.height, if i == 0 { "Message Content" } else { "Message Data" }));
            l.height += HEAD + 8.0;
        }
        let b = Block { top: l.height, rows: wrap(t, columns) };
        l.height += b.height();
        l.blocks.push(b);
    }
    l
}

// ------------------------------------------------------------------ the window

/// Vencord's "xl" modal; the card is never wider or taller than the window leaves room for.
const WIDTH: f32 = 960.0;
const MARGIN: f32 = 40.0;
const TITLE: f32 = 28.0;
const BUTTONS_HEIGHT: f32 = 40.0;
/// What a card has above and below its list, borders counted in.
const ABOVE: f32 = 1.0 + PADDING + TITLE + 16.0;
const BELOW: f32 = 16.0 + BUTTONS_HEIGHT + PADDING + 1.0;
/// Room at the list's right for its scroll bar.
const BAR: f32 = 12.0;

struct Dialog {
    window: u64, app: u64, ns_window: isize,
    kind: &'static str,
    /// What the blocks show: a message's text if it has one, then the data.
    texts: Vec<String>,
    laid: Laid,
    at: Card,
    scroll: f32,
    /// In a block: where the selection began and where it is now, in bytes.
    selected: Option<(usize, usize, usize)>,
    held: Option<Held>,
    since: Instant, going: Option<Instant>,
}

/// What the mouse holds: the end of the selection, or the scroll bar (how far below its top).
#[derive(Clone, Copy, PartialEq)]
enum Held { Text, Bar(f32) }

/// Where the card is in the window, and how tall its list is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Card { left: f32, top: f32, width: f32, view: f32, window: f32 }
impl Card {
    fn inside(&self) -> f32 { self.width - 2.0 - 2.0 * PADDING }
    fn columns(&self) -> usize { ((self.inside() - BAR - 2.0 * PAD) / CELL).max(8.0) as usize }
}

/// The card's width in a window that wide, before how tall its list is is known.
fn card_in(window: (f32, f32)) -> Card {
    let width = WIDTH.min(window.0 - 2.0 * MARGIN).max(300.0);
    Card { left: ((window.0 - width) / 2.0).floor(), width, window: window.1, ..Card::default() }
}

static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);
const NAME: &str = "raw data";

impl Dialog {
    /// Fits it to its window: new lines if that is another width.
    fn fit(&mut self, window: (f32, f32)) {
        self.at = card_in(window);
        if self.laid.columns != self.at.columns() { self.laid = lay(&self.texts, self.at.columns()); }
        let room = (window.1 - 2.0 * MARGIN - ABOVE - BELOW).max(3.0 * LINE);
        self.at.view = self.laid.height.min(room);
        self.at.top = ((window.1 - self.at.view - ABOVE - BELOW) / 2.0).max(0.0).floor();
        self.scroll_to(self.scroll);
    }

    /// Whether that moved it.
    fn scroll_to(&mut self, to: f32) -> bool {
        let to = to.min(self.laid.height - self.at.view).max(0.0);
        std::mem::replace(&mut self.scroll, to) != to
    }

    /// The scroll bar's thumb: its top in the list's box, and its height.
    fn thumb(&self) -> Option<(f32, f32)> {
        let (view, all) = (self.at.view, self.laid.height);
        if all <= view { return None; }
        let height = (view * view / all).max(24.0);
        Some((self.scroll / (all - view) * (view - height), height))
    }

    /// A point of the window (from its bottom left, as AppKit has it) in the list's box.
    fn inside(&self, at: (f32, f32)) -> (f32, f32) { (at.0 - self.at.left - 1.0 - PADDING, self.at.window - at.1 - self.at.top - ABOVE) }

    /// The byte of a block's text nearest to a point of the list's box.
    fn byte_at(&self, block: usize, (x, y): (f32, f32)) -> usize {
        let b = &self.laid.blocks[block];
        let row = ((y + self.scroll - b.top - PAD) / LINE).max(0.0) as usize;
        let Some(row) = b.rows.get(row) else { return self.texts[block].len() };
        let mut left = PAD;
        for (i, c) in self.texts[block][row.at.clone()].char_indices() {
            let wide = cells(c) as f32 * CELL;
            if x < left + wide / 2.0 { return row.at.start + i; }
            left += wide;
        }
        row.at.end
    }

    fn press(&mut self, what: u64, at: Option<(f32, f32)>) -> bool {
        let Some(point) = at.map(|p| self.inside(p)) else { return false };
        if what == TRACK {
            let Some((top, height)) = self.thumb() else { return false };
            let grab = if point.1 >= top && point.1 < top + height { point.1 - top } else { height / 2.0 };
            self.held = Some(Held::Bar(grab));
            return self.drag(point);
        }
        let Some(block) = what.checked_sub(BLOCK).map(|b| b as usize).filter(|b| *b < self.texts.len()) else {
            return self.selected.take().is_some();
        };
        let byte = self.byte_at(block, point);
        self.selected = Some((block, byte, byte));
        self.held = Some(Held::Text);
        true
    }

    /// The mouse moved with its button held; `point` in the list's box. Whether anything changed.
    fn drag(&mut self, point: (f32, f32)) -> bool {
        match (self.held, self.selected) {
            (Some(Held::Bar(grab)), _) => {
                let Some((_, height)) = self.thumb() else { return false };
                self.scroll_to((point.1 - grab) / (self.at.view - height).max(1.0) * (self.laid.height - self.at.view))
            }
            (Some(Held::Text), Some((block, from, to))) => {
                // Past an edge it scrolls, by as much as it is past it.
                let past = if point.1 < 0.0 { point.1 } else { (point.1 - self.at.view).max(0.0) };
                let moved = past != 0.0 && self.scroll_to(self.scroll + past);
                let now = self.byte_at(block, (point.0, point.1.clamp(0.0, self.at.view)));
                self.selected = Some((block, from, now));
                moved || now != to
            }
            _ => false,
        }
    }

    fn key(&mut self, key: Key) -> Pressed {
        let page = (self.at.view - LINE).max(LINE);
        let moved = match key {
            Key::Escape => return Pressed::Close,
            Key::Up => self.scroll_to(self.scroll - 2.0 * LINE),
            Key::Down => self.scroll_to(self.scroll + 2.0 * LINE),
            Key::PageUp => self.scroll_to(self.scroll - page),
            Key::PageDown | Key::Space => self.scroll_to(self.scroll + page),
            // All of the block the selection is in, else of the data.
            Key::Edit(Some('a')) => {
                let block = self.selected.map_or(self.texts.len() - 1, |s| s.0);
                self.selected = Some((block, 0, self.texts[block].len()));
                true
            }
            Key::Edit(Some('c')) => return self.chosen().map_or(Pressed::Nothing, Pressed::Copy),
            _ => false,
        };
        if moved { Pressed::Redraw } else { Pressed::Nothing }
    }

    fn chosen(&self) -> Option<String> {
        let (block, a, b) = self.selected?;
        self.texts[block].get(a.min(b)..a.max(b)).filter(|t| !t.is_empty()).map(Into::into)
    }
}

#[derive(Debug, PartialEq)]
enum Pressed { Nothing, Redraw, Close, Copy(String) }

/// Reads what is asked for and opens the window. From Discord's UI thread, even inside its own
/// work: nothing is read or drawn before that is over.
pub fn open(of: Of, window: u64, app: u64) {
    if !on() { return; }
    let me = crate::gateway::screen_account();
    std::thread::spawn(move || {
        let done = catch_unwind(AssertUnwindSafe(|| {
            let Some(mut data) = raw_data::read(&of, me) else { return unread(&of) };
            if setting("stripSensitiveData", true) { data.strip(); }
            if setting("sortKeys", true) { data.sort(); }
            let content = if matches!(of, Of::Message { .. }) { data.content().to_string() } else { String::new() };
            let texts: Vec<String> = [content, data.pretty()].into_iter().filter(|t| !t.is_empty()).collect();
            let kind = of.name();
            from_queue(window, app, 0, Box::new(move || unsafe { begin(kind, texts, window, app) }));
        }));
        if done.is_err() { say("reading failed; nothing was opened"); }
    });
}

unsafe fn begin(kind: &'static str, texts: Vec<String>, window: u64, app: u64) {
    if !on() || !crate::question::knows(window, app) { return say("not opened: switched off, or a window Vinny can't draw over"); }
    let ns_window = overlay::key_window_number();
    let Some(size) = overlay::window_size(ns_window) else { return say("not opened: no Discord window has the keyboard") };
    let old = lock(&DIALOG).take().map(|d| (d.window, d.app)).filter(|d| d.0 != window);
    let laid = lay(&texts, card_in(size).columns());
    let mut d = Dialog { window, app, ns_window, kind, texts, laid, at: Card::default(), scroll: 0.0, selected: None, held: None, since: Instant::now(), going: None };
    d.fit(size);
    say(&format!("opened a {kind} of {} lines", d.laid.blocks.iter().map(|b| b.rows.len()).sum::<usize>()));
    *lock(&DIALOG) = Some(d);
    overlay::take_all_input(NAME, taken);
    if let Some((window, app)) = old && crate::window_refresh::is_idle(app, window) { redraw(window, app); }
    redraw(window, app);
}

/// Starts closing it.
unsafe fn close(window: u64, app: u64) {
    let closed = lock(&DIALOG).as_mut().filter(|d| d.window == window && d.going.is_none()).map(|d| d.going = Some(Instant::now())).is_some();
    if closed { stop_input(NAME); redraw(window, app); }
}

/// Draws again whatever the window is drawn over.
pub(crate) unsafe fn redraw(window: u64, app: u64) {
    crate::question::redraw(window, app);
    let layer = lock(&LAYERS).iter().find(|l| l.window == window && l.app == app && l.up).map(|l| l.view);
    if let Some(view) = layer { crate::settings_page::notify_entity(app, view); }
}

/// A key, the wheel or the mouse in the Discord window `window`. True: it was the dialog's.
fn taken(window: isize, input: Input) -> bool {
    let mut dialog = lock(&DIALOG);
    let Some(d) = dialog.as_mut().filter(|d| d.going.is_none() && d.ns_window == window) else { return false };
    if crate::question::is_open_in(d.window) { return false; }
    let done = match input {
        // A held Escape: not again.
        Input::Key { key: Key::Escape, repeat: true } => Pressed::Nothing,
        Input::Key { key, .. } => d.key(key),
        Input::Wheel(by) => if d.scroll_to(d.scroll + by) { Pressed::Redraw } else { Pressed::Nothing },
        Input::Drag(x, y) if d.held.is_some() => { let point = d.inside((x, y)); if d.drag(point) { Pressed::Redraw } else { Pressed::Nothing } }
        // Let go: Discord hears of it too, for its buttons.
        Input::Drop => { d.held = None; return false }
        _ => return false,
    };
    // gpui still gets the mouse, as it does the press and the release.
    let ours = !matches!(input, Input::Drag(..));
    let (window, app) = (d.window, d.app);
    drop(dialog);
    match done {
        Pressed::Nothing => {}
        Pressed::Copy(text) => crate::native::effects(vec![Effect::Copy(text)]),
        Pressed::Redraw => from_queue(window, app, 0, Box::new(move || unsafe { redraw(window, app) })),
        Pressed::Close => from_queue(window, app, 0, Box::new(move || unsafe { close(window, app) })),
    }
    ours
}

/// Presses: a tag none of Vinny's other actions has, then which.
const TAG: u64 = 0x5241_5744_0000_0000;
const CLOSE: u64 = 1;
const CARD: u64 = 2;
const COPY_DATA: u64 = 3;
const COPY_CONTENT: u64 = 4;
const TRACK: u64 = 5;
/// And the block's number.
const BLOCK: u64 = 0x10;
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// Its box's or button's press, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    let what = action & 0xffff_ffff;
    // The buttons are Discord's, which only the left button presses.
    let button = matches!(what, COPY_DATA | COPY_CONTENT);
    if !button && matches!(overlay::pressed_with(), overlay::Button::Right | overlay::Button::Other) { return; }
    let done = catch_unwind(AssertUnwindSafe(|| unsafe {
        let mut dialog = lock(&DIALOG);
        let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app && d.going.is_none()) else { return };
        let (kind, first, last) = (d.kind, d.texts[0].clone(), d.texts[d.texts.len() - 1].clone());
        let changed = !button && what != CLOSE && d.press(what, overlay::pressed_at());
        drop(dialog);
        match what {
            CLOSE => close(window, app),
            COPY_DATA => copy(last, &format!("{kind} data copied to clipboard!")),
            COPY_CONTENT => copy(first, "Content copied to clipboard!"),
            _ if changed => redraw(window, app),
            _ => {}
        }
    }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

// ------------------------------------------------------------------ drawing

/// The settings screens (LayerHost) drawn so far: a window's, and whether it covers the window now.
static LAYERS: Mutex<Vec<Layer>> = Mutex::new(Vec::new());
struct Layer { window: u64, app: u64, view: u64, up: bool }

/// Whether the window's root draws it: not while a settings screen that covers the window does.
pub fn draws_in(window: u64) -> bool { is_in(window) && !layer_covers(window) }
/// Whether a settings screen covers the window: what is over the window is drawn over that then.
pub(crate) fn layer_covers(window: u64) -> bool { lock(&LAYERS).iter().any(|l| l.window == window && l.up) }
fn is_in(window: u64) -> bool { lock(&DIALOG).as_ref().is_some_and(|d| d.window == window) }

/// Whether the settings screens are to be followed.
pub fn follows_layers() -> bool { on() || lock(&DIALOG).is_some() || crate::permissions_dialog::follows_layers() }

/// The settings screen was drawn; `up`: it shows something. The window goes over it.
///
/// # Safety
/// From its draw, with its window and context.
pub unsafe fn over_layer(layer: crate::settings_page::Element, up: bool, window: u64, cx: u64) -> crate::settings_page::Element {
    let (Some(app), Some(view)) = (word(cx), word(cx + 8)) else { return layer };
    let was = {
        let mut all = lock(&LAYERS);
        match all.iter_mut().find(|l| l.window == window) {
            Some(l) => { let was = l.up; *l = Layer { window, app, view, up }; was }
            None => { all.push(Layer { window, app, view, up }); false }
        }
    };
    let permissions = crate::permissions_dialog::is_in(window);
    if !is_in(window) && !permissions { return layer; }
    // The root drew this window in the other way.
    if was != up { overlay::redraw_soon(window, app); }
    if !up { return layer; }
    let mut screen = ui::div();
    ui::style(&mut screen).cover().flex_column();
    ui::add_element(&mut screen, layer);
    let mut frames = draw(&mut screen, window, app);
    // PermissionsViewer's window (`permissions_dialog.rs`) goes over settings in the same way.
    if permissions { frames |= crate::permissions_dialog::draw(&mut screen, window, app); }
    if frames { crate::question::next_frame(window, app); }
    ui::finish(screen)
}

fn action(what: u64) -> u64 { TAG | what }

/// A box of that size at that place in its parent.
unsafe fn put(left: f32, top: f32, width: f32, height: f32) -> ui::Div {
    let mut b = ui::div();
    ui::style(&mut b).absolute().left(left).top(top).size(width, height);
    b
}

/// Draws it over `screen`; true while it is still moving.
///
/// # Safety
/// Inside Discord's draw of `window`.
pub unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) -> bool {
    let mut dialog = lock(&DIALOG);
    let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app) else { return false };
    let ms = |since: Instant| since.elapsed().as_secs_f32() * 1000.0;
    let (seen, still) = d.going.map_or_else(|| fade_at(ms(d.since), false), |g| fade_at(ms(g), true));
    if d.going.is_some() && still { *dialog = None; return false; }
    if let Some(size) = overlay::window_size(d.ns_window) { d.fit(size); }

    let mut shade = overlay::pressable(action(CLOSE));
    ui::style(&mut shade).cover().background(scrim()).opacity(seen);
    let at = d.at;
    let mut card = overlay::pressable(action(CARD));
    ui::style(&mut card).absolute().left(at.left).top(at.top + (1.0 - seen) * RISE).size(at.width, at.view + ABOVE + BELOW).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());

    let mut title = put(PADDING, PADDING, at.inside() - 40.0, TITLE);
    ui::style(&mut title).bold().text_size(20.0).line_height(TITLE).one_line();
    ui::add_text(&mut title, shown(&format!("Raw {} Data", d.kind)));
    ui::add_div(&mut card, title);
    let mut cross = overlay::pressable(action(CLOSE));
    ui::style(&mut cross).absolute().left(PADDING + at.inside() - 24.0).top(PADDING + 2.0).size(24.0, 24.0).flex_row().center().justify_center().radius(4.0);
    if let Some(over) = ui::hover_style(&mut cross) { over.background(themed("background-modifier-hover", outline())); }
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut card, cross);

    ui::add_div(&mut card, list(d));

    let mut foot = put(PADDING, ABOVE - 1.0 + at.view + 16.0, at.inside(), BUTTONS_HEIGHT);
    ui::style(&mut foot).flex_row().gap(8.0);
    let both = d.texts.len() > 1;
    let mut buttons = vec![("vinny-raw-data", shown(&format!("Copy {} Data", d.kind)), COPY_DATA)];
    if both { buttons.push(("vinny-raw-content", "Copy Raw Content", COPY_CONTENT)); }
    let share = if both { (at.inside() - 8.0) / 2.0 } else { at.inside() };
    for (id, label, what) in buttons {
        let mut half = ui::div();
        ui::style(&mut half).flex_column().width(share);
        ui::add_button(&mut half, ui::secondary(ui::button(id, label, action(what))));
        ui::add_div(&mut foot, half);
    }
    ui::add_div(&mut card, foot);
    ui::add_div(&mut shade, card);
    ui::add_div(screen, shade);
    !still
}

/// The headings and code blocks in view, and the scroll bar.
unsafe fn list(d: &Dialog) -> ui::Div {
    let wide = d.at.inside();
    let mut view = put(PADDING, ABOVE - 1.0, wide, d.at.view);
    ui::style(&mut view).cut_off().cut_off_sides();
    for &(top, words) in &d.laid.heads {
        if top - d.scroll > d.at.view || top + HEAD < d.scroll { continue; }
        let mut head = put(0.0, top - d.scroll, wide - BAR, HEAD);
        ui::style(&mut head).bold().text_size(16.0).line_height(HEAD);
        ui::add_text(&mut head, words);
        ui::add_div(&mut view, head);
    }
    for (i, b) in d.laid.blocks.iter().enumerate() {
        // Its box only a little past the view: one of a million pixels gains nothing.
        let (top, bottom) = ((b.top - d.scroll).max(-20.0), (b.top + b.height() - d.scroll).min(d.at.view + 20.0));
        if bottom <= top { continue; }
        let mut code = overlay::pressable(action(BLOCK + i as u64));
        ui::style(&mut code).absolute().left(0.0).top(top).size(wide - BAR, bottom - top).radius(4.0)
            .border(1.0, themed("border-subtle", outline())).background(themed("background-code", Color(0.0, 0.0, 0.08, 1.0)));
        ui::add_div(&mut view, code);
        let text = &d.texts[i];
        // The data is JSON; a message's text has no language.
        let json = i + 1 == d.texts.len();
        for n in b.seen(d.scroll, d.at.view) {
            let row = &b.rows[n];
            let y = b.top + PAD + n as f32 * LINE - d.scroll;
            let place = |byte: usize| PAD + width(&text[row.at.start..byte]) as f32 * CELL;
            if let Some((_, from, to)) = d.selected.filter(|s| s.0 == i) {
                let (from, to) = (from.min(to).max(row.at.start), from.max(to));
                let end = to.min(row.at.end);
                // A chosen line end shows as one more cell.
                let more = if to > row.at.end && text.as_bytes().get(row.at.end) == Some(&b'\n') { CELL } else { 0.0 };
                if from <= end && place(end) + more > place(from) && to > row.at.start {
                    let mut mark = put(place(from), y, place(end) + more - place(from), LINE);
                    ui::style(&mut mark).background(SELECTED);
                    ui::add_div(&mut view, mark);
                }
            }
            for (part, token) in parts(text, row, json) {
                let words: String = text[part.clone()].chars().flat_map(|c| std::iter::repeat_n(if c.is_control() { ' ' } else { c }, if c == '\t' { 4 } else { 1 })).collect();
                if words.trim().is_empty() { continue; }
                let mut piece = ui::div();
                ui::style(&mut piece).absolute().left(place(part.start)).top(y).text_size(SIZE).line_height(LINE).text_color(colour(token)).mono().unbroken();
                ui::add_string(&mut piece, string(&words));
                ui::add_div(&mut view, piece);
            }
        }
    }
    if let Some((top, height)) = d.thumb() {
        let mut track = overlay::pressable(action(TRACK));
        ui::style(&mut track).absolute().left(wide - BAR).top(0.0).size(BAR, d.at.view);
        let mut thumb = put(BAR - 6.0, top, 6.0, height);
        ui::style(&mut thumb).radius(3.0).background(themed("scrollbar-thin-thumb", Color(0.0, 0.0, 1.0, 0.25)));
        ui::add_div(&mut track, thumb);
        ui::add_div(&mut view, track);
    }
    view
}

const SELECTED: Color = Color(0.6, 0.9, 0.6, 0.4);

/// The pieces of a drawn line, each in one colour.
fn parts(text: &str, row: &Row, json: bool) -> Vec<(Span<usize>, Token)> {
    if !json { return vec![(row.at.clone(), Token::Plain)]; }
    let line = &text[row.line..];
    let line = &line[..line.find('\n').unwrap_or(line.len())];
    tokens(line).into_iter()
        .map(|(at, t)| ((at.start + row.line).max(row.at.start)..(at.end + row.line).min(row.at.end), t))
        .filter(|(at, _)| at.start < at.end).collect()
}

// ------------------------------------------------------------------ the menus of roles

/// A role on a profile. (role) -> its only item, "Copy Role ID", through x8; its only caller, which
/// puts that in a menu; and the opener it calls with it, `(.., &id, &Vec<MenuItem>, ..)`.
const PILL_ITEM: Range = (0xe07014, 0xe07138, 0xc0eb3c99ddc14d43);
const PILL_MENU: Range = (0xe572c0, 0xe57470, 0xba007ef6a5bb79b3);
const PILL_OPENS: Range = (0xe24670, 0xe247a4, 0x4bcacdfe38c4c187);
/// A role that is mentioned: `(has server, server, role, ..)` -> its menu's items through x8 (-1: none).
const MENTION: Range = (0x51d1ecc, 0x51d2374, 0x1f733f36d6756756);
/// Relied on, not called: its "Copy Role ID", which gets that role.
const MENTION_ITEM: Range = (0x4faf838, 0x4faf978, 0x39fe8d693aeff9d0);
/// A server's settings, Roles: `(page, &event, cx)`; what it opens a menu with, `(&Vec<item>)`;
/// an item's maker `(id, its length, &label) -> item`; the Vec's growth by one; and, relied on
/// only, the two through which a chosen item's id comes back as an event.
const ROLES_PAGE: Range = (0x59b5b80, 0x59b87a0, 0x130936b729956f31);
const ROLES_MENU: Range = (0x5bf7818, 0x5bf78a4, 0x8b63795779392685);
const NEW_CHOICE: Range = (0x945c2cc, 0x945c41c, 0xea785018eb2ad826);
const GROW: Range = (0x5940b68, 0x5940b98, 0x1b780c0a6a31365c);
const CHOSEN: [Range; 2] = [(0x58e31b4, 0x58e33a4, 0x04ad623ca4a50424), (0x58c5170, 0x58c52f0, 0xed00e43aaaa3fb7b)];

/// The event: its first word, then which it is; a role's id or the chosen item's at 0x10.
const EVENT: u64 = 8;
const RIGHT_CLICKED: u8 = 0x25;
const CHOSE: u8 = 0x26;
/// An item of that menu: its size, its first word (-1: not a separator), id and icon.
const CHOICE: usize = 0x4b0;
const CHOICE_ID: usize = 0x1a0;
const CHOICE_ICON: usize = 0x496;
const RAW: &str = "vc-view-role-raw";

thread_local! {
    /// The role whose menu's item was made last.
    static PILL: Cell<Option<u64>> = const { Cell::new(None) };
    /// The mention menus being made: where each goes, and its role.
    static MENTIONS: std::cell::RefCell<Vec<(u64, u64)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The role whose menu Roles is opening.
    static OPENING: Cell<Option<u64>> = const { Cell::new(None) };
}
/// The role Roles last opened a menu for.
static ROLE: AtomicU64 = AtomicU64::new(0);

fn role_line(role: u64) -> Vec<Line> { vec![item(RAW, Of::Role(role))] }

/// A hook's part: a failure in it must not reach Discord's code.
fn guarded(what: impl FnOnce()) { if catch_unwind(AssertUnwindSafe(what)).is_err() { say("Vinny's part of a role's menu failed"); } }
extern "C" fn nothing(_: u64, _: *const [u64; 9]) {}

extern "C" fn pill_item(_: u64, regs: *const [u64; 9]) { guarded(|| PILL.set(on().then(|| unsafe { (*regs)[0] }))); }
extern "C" fn pill_opens(_: u64, regs: *const [u64; 9]) {
    guarded(|| if let Some(role) = PILL.take() && on() { unsafe { crate::menus::add((*regs)[2], Place::End, &role_line(role)); } });
}

extern "C" fn mention(_: u64, regs: *const [u64; 9]) { guarded(|| MENTIONS.with_borrow_mut(|m| m.push(unsafe { ((*regs)[8], (*regs)[2]) }))); }
extern "C" fn mentioned(_: u64, _: *const [u64; 9]) {
    guarded(|| {
        let Some((out, role)) = MENTIONS.with_borrow_mut(Vec::pop) else { return };
        // Vencord adds it to the Developer Mode menu only.
        if on() && word(out).is_some_and(|cap| cap != u64::MAX) && crate::menus::has_copy_id(out) { unsafe { crate::menus::add(out, Place::End, &role_line(role)); } }
    });
}

extern "C" fn roles_event(_: u64, regs: *const [u64; 9]) {
    guarded(|| {
        OPENING.set(None);
        let (event, cx) = unsafe { ((*regs)[1], (*regs)[2]) };
        if !on() || word(event) != Some(EVENT) { return; }
        match word(event + 8).map(|w| w as u8) {
            Some(RIGHT_CLICKED) => if let Some(role) = word(event + 0x10) { ROLE.store(role, Ordering::Relaxed); OPENING.set(Some(role)); },
            Some(CHOSE) if crate::menus::shared_string(event + 0x10).as_deref() == Some(RAW) => {
                let (role, Some(app)) = (ROLE.load(Ordering::Relaxed), word(cx)) else { return };
                let window = lock(&LAYERS).iter().find(|l| l.app == app && l.up).map(|l| l.window)
                    .or_else(|| match crate::question::windows()[..] { [(window, its)] if its == app => Some(window), _ => None });
                match window { Some(w) if role != 0 => open(Of::Role(role), w, app), _ => say("a role's window isn't known; not opened") }
            }
            _ => {}
        }
    });
}
extern "C" fn roles_event_over(_: u64, _: *const [u64; 9]) { OPENING.set(None); }

/// The items of a role's menu in the server's settings, before it opens: "View Raw" goes before Copy Role ID.
extern "C" fn roles_menu(_: u64, regs: *const [u64; 9]) {
    guarded(|| if OPENING.take().is_some() && on() && raw_data::ready() { unsafe {
        let items = (*regs)[0] as *mut [u64; 3];
        let [_, at, len] = *items;
        let Some(i) = copy_id_in(at, len as usize) else { return say("a role's settings menu has no Copy Role ID; left as it is") };
        #[repr(C)]
        struct Choice([u64; CHOICE / 8]);
        let new: unsafe extern "C-unwind" fn(*const u8, usize, *const [u64; 3]) -> Choice = f(NEW_CHOICE);
        let mut made = new(RAW.as_ptr(), RAW.len(), &string("View Raw")); // takes the label over
        ((&mut made as *mut Choice as *mut u8).add(CHOICE_ICON) as *mut u16).write(icons::BRACKETS);
        if (*items)[2] == (*items)[0] { f::<unsafe extern "C-unwind" fn(*mut [u64; 3])>(GROW)(items); }
        insert((*items)[1] as *mut Choice, len as usize, i, made);
        (*items)[2] = len + 1;
    } });
}

/// Moves `new` into place `i` of `len` things, which have room for one more.
unsafe fn insert<T>(at: *mut T, len: usize, i: usize, new: T) {
    std::ptr::copy(at.add(i), at.add(i + 1), len - i);
    at.add(i).write(new);
}

fn copy_id_in(at: u64, len: usize) -> Option<usize> {
    if len > 64 { return None; }
    (0..len).find(|&i| {
        let item = at + (i * CHOICE) as u64;
        word(item) == Some(u64::MAX) && crate::menus::shared_string(item + CHOICE_ID as u64).as_deref() == Some("copy-role-id")
    })
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::question::can_ask() { return Err("Vinny can't draw over the window on this build".into()); }
    crate::message_row::prepare(m, slide, &[crate::translation_row::STRING])?;
    raw_data::install(m, slide)?;
    // Each of the roles' menus works or not by itself.
    let around = |at: Range, before, after| -> Result<(), String> {
        vinny_hook::points::hookable(m, m.text_base + at.0)?;
        std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + at.0) as usize, 0, before, after)? });
        Ok(())
    };
    let checked = |all: &[Range]| crate::message_row::prepare(m, slide, all);
    type Hook = extern "C" fn(u64, *const [u64; 9]);
    let menus: [(&str, &[Range], &[(Range, Hook, Hook)]); 3] = [
        ("on profiles", &[PILL_ITEM, PILL_MENU, PILL_OPENS], &[(PILL_OPENS, pill_opens, nothing), (PILL_ITEM, pill_item, nothing)]),
        ("on mentions", &[MENTION, MENTION_ITEM], &[(MENTION, mention, mentioned)]),
        ("in a server's settings", &[ROLES_PAGE, ROLES_MENU, NEW_CHOICE, GROW, CHOSEN[0], CHOSEN[1]], &[(ROLES_MENU, roles_menu, nothing), (ROLES_PAGE, roles_event, roles_event_over)]),
    ];
    for (name, code, hooks) in menus {
        let done = checked(code).and_then(|()| hooks.iter().try_for_each(|&(at, before, after)| around(at, before, after)));
        if let Err(e) = done { say(&format!("roles' menus {name} stay as they are: {e}")); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(t: &str, columns: usize) -> Vec<&str> { wrap(t, columns).into_iter().map(|r| &t[r.at]).collect() }

    #[test]
    fn long_lines_go_on_below() {
        assert_eq!(rows("abc\n\ndef", 10), ["abc", "", "def"]);
        assert_eq!(rows("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(rows("ab cd efgh", 6), ["ab cd ", "efgh"], "after a space");
        assert_eq!(rows("    abcdef", 6), ["    ab", "cdef"], "not after the spaces it begins with");
        assert_eq!(rows("字字字", 4), ["字字", "字"], "wide letters");
        assert_eq!(wrap("ab\ncdef", 2), [Row { line: 0, at: 0..2 }, Row { line: 3, at: 3..5 }, Row { line: 3, at: 5..7 }]);
        assert_eq!(rows("", 5), [""]);
    }

    #[test]
    fn json_in_its_colours() {
        use Token::*;
        let kinds = |l: &str| tokens(l).into_iter().map(|(at, t)| (l[at].to_string(), t)).collect::<Vec<_>>();
        let is = |l: &str, want: &[(&str, Token)]| assert_eq!(kinds(l), want.iter().map(|(s, t)| (s.to_string(), *t)).collect::<Vec<_>>());
        is(r#"  "a\"b": "c: \\","#, &[("  ", Plain), (r#""a\"b""#, Key), (": ", Plain), (r#""c: \\""#, Text), (",", Plain)]);
        is(r#""n": -1.5e3,"#, &[(r#""n""#, Key), (": ", Plain), ("-1.5e3", Number), (",", Plain)]);
        is(r#""t": null"#, &[(r#""t""#, Key), (": ", Plain), ("null", Word)]);
        is("}],", &[("}],", Plain)]);
        is(r#""unended \"#, &[(r#""unended \"#, Text)]);
        let text = "{\n  \"key\": \"value\"\n}";
        let row = Row { line: 2, at: 6..14 };
        assert_eq!(parts(text, &row, true), [(6..9, Key), (9..11, Plain), (11..14, Text)], "a token goes on over the edge");
        assert_eq!(parts(text, &row, false), [(6..14, Plain)]);
    }

    fn dialog(texts: &[&str]) -> Dialog {
        let texts: Vec<String> = texts.iter().map(|t| t.to_string()).collect();
        let mut d = Dialog { window: 1, app: 2, ns_window: 3, kind: "Message", laid: lay(&texts, 1), texts, at: Card::default(), scroll: 0.0, selected: None, held: None, since: Instant::now(), going: None };
        d.fit((1400.0, 800.0));
        d
    }

    #[test]
    fn only_what_is_in_view_is_drawn() {
        let long = "x\n".repeat(200_000);
        let mut d = dialog(&["hello", &long]);
        assert_eq!(d.laid.heads.iter().map(|h| h.1).collect::<Vec<_>>(), ["Message Content", "Message Data"]);
        assert!(d.at.view < 800.0 && d.at.top >= MARGIN - 1.0, "{:?}", d.at);
        assert!(d.laid.blocks[1].seen(0.0, d.at.view).len() < 50);
        assert!(d.scroll_to(f32::MAX) && !d.scroll_to(f32::MAX));
        let seen = d.laid.blocks[1].seen(d.scroll, d.at.view);
        assert!(seen.end == 200_001 && seen.len() < 50 && d.laid.blocks[0].seen(d.scroll, d.at.view).is_empty(), "{seen:?}");
        let (top, height) = d.thumb().unwrap();
        assert!((top + height - d.at.view).abs() < 0.01);
        let small = dialog(&["{}"]);
        assert!(small.laid.heads.is_empty() && small.thumb().is_none() && small.at.view == LINE + 2.0 * PAD);
    }

    #[test]
    fn a_narrower_window_breaks_lines_anew() {
        let mut d = dialog(&[&"a".repeat(150)]);
        let before = d.laid.blocks[0].rows.len();
        d.fit((500.0, 400.0));
        assert!(d.laid.blocks[0].rows.len() > before && d.at.left >= MARGIN);
    }

    #[test]
    fn text_is_selected_with_the_mouse_and_copied() {
        let mut d = dialog(&["hello", "{\n    \"a\": 1\n}"]);
        // A point of the window from its bottom left, over a letter's left edge.
        let point = |d: &Dialog, block: usize, row: usize, column: usize| {
            let y = d.laid.blocks[block].top + PAD + (row as f32 + 0.5) * LINE - d.scroll;
            (d.at.left + 1.0 + PADDING + PAD + column as f32 * CELL, d.at.window - (d.at.top + ABOVE + y))
        };
        assert!(d.press(BLOCK + 1, Some(point(&d, 1, 0, 0))));
        assert_eq!(d.key(Key::Edit(Some('c'))), Pressed::Nothing, "nothing chosen yet");
        let to = d.inside(point(&d, 1, 1, 7));
        assert!(d.drag(to));
        assert_eq!(d.key(Key::Edit(Some('c'))), Pressed::Copy("{\n    \"a\"".into()));
        assert_eq!(d.key(Key::Edit(Some('a'))), Pressed::Redraw);
        assert_eq!(d.chosen().as_deref(), Some("{\n    \"a\": 1\n}"));
        assert!(d.press(CARD, Some((0.0, 0.0))) && d.chosen().is_none(), "a press beside the text");
        d.key(Key::Edit(Some('a')));
        assert_eq!(d.key(Key::Escape), Pressed::Close);
        assert!(!d.press(BLOCK + 7, Some((0.0, 0.0))) || d.selected.is_none());
    }

    #[test]
    fn the_scroll_bar_follows_the_mouse() {
        let mut d = dialog(&[&"x\n".repeat(5000)]);
        let at = |d: &Dialog, y: f32| (0.0, d.at.window - (d.at.top + ABOVE + y));
        assert!(d.press(TRACK, Some(at(&d, d.at.view / 2.0))));
        let half = (d.laid.height - d.at.view) / 2.0;
        assert!((d.scroll - half).abs() < 1.0, "{} {half}", d.scroll);
        assert!(d.drag((0.0, 9999.0)) && d.scroll == d.laid.height - d.at.view);
        d.held = None;
        assert!(!d.drag((0.0, 0.0)));
    }

    /// What the tests below share: whether the plugin is on, and the toolbar's places.
    static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn a_right_click_only_on_a_button_with_the_mouse_on_its_bar() {
        let _one = lock(&ONE);
        set(true);
        placed(5, [100.0, 50.0, 32.0, 32.0], 1, 2);
        assert!(button_at(110.0, 60.0).is_none(), "the bar isn't hovered");
        hovered(5, true);
        assert_eq!(button_at(110.0, 60.0).map(|b| b.message), Some(5));
        assert!(button_at(99.0, 60.0).is_none() && button_at(132.0, 60.0).is_none() && button_at(110.0, 82.0).is_none());
        hovered(6, false);
        assert!(button_at(110.0, 60.0).is_some(), "another's bar went");
        hovered(5, false);
        assert!(button_at(110.0, 60.0).is_none());
        hovered(5, true);
        assert!(!right_press(0, Input::Wheel(4.0)) && button_at(110.0, 60.0).is_none(), "scrolled away under the mouse");
        hovered(5, true);
        set(false);
        assert!(button_at(110.0, 60.0).is_none() && lock(&BUTTONS).is_empty());
        hovered(5, true);
        assert!(lock(&HOVERED).is_none(), "off: nothing is kept");
    }

    #[test]
    fn no_lines_while_it_is_off() {
        let _one = lock(&ONE);
        let user = MenuSubject { kind: MenuKind::User, user_id: Some(5), ..Default::default() };
        assert!(lines(&user).is_none() && profile_lines(5, None).is_none());
    }

    #[test]
    fn the_item_goes_before_copy_role_id() {
        let mut v = Vec::with_capacity(4);
        v.extend([1, 2, 3]);
        unsafe { insert(v.as_mut_ptr(), 3, 2, 9); v.set_len(4); }
        assert_eq!(v, [1, 2, 9, 3]);
        let mut items = vec![0u64; 3 * CHOICE / 8];
        let id = "copy-role-id";
        items[0] = 4; // a separator
        for i in [1, 2] { items[i * CHOICE / 8] = u64::MAX; items[i * CHOICE / 8 + CHOICE_ID / 8] = 0x19; }
        assert_eq!(copy_id_in(items.as_ptr() as u64, 3), None);
        items[2 * CHOICE / 8 + CHOICE_ID / 8..][..3].copy_from_slice(&[24, id.as_ptr() as u64, id.len() as u64]);
        assert_eq!(copy_id_in(items.as_ptr() as u64, 3), Some(2));
    }

    /// `cargo test -p vinny-loader -- --ignored`: against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn this_is_the_code_it_relies_on() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in [PILL_ITEM, PILL_MENU, PILL_OPENS, MENTION, MENTION_ITEM, ROLES_PAGE, ROLES_MENU, NEW_CHOICE, GROW, CHOSEN[0], CHOSEN[1]] {
            assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0);
        }
        for r in [PILL_ITEM, PILL_OPENS, MENTION, ROLES_PAGE, ROLES_MENU] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
        let t = m.section("__TEXT", "__text").unwrap();
        let word = |off: u64| u32::from_le_bytes(file[(t.offset + m.text_base + off - t.addr) as usize..][..4].try_into().unwrap());
        let calls = |from: u64, to: u64| word(from) >> 26 == 0b100101 && (from as i64 + (((word(from) << 6) as i32) >> 6) as i64 * 4) as u64 == to;
        assert!(calls(0xe57394, PILL_ITEM.0) && calls(0xe573d0, PILL_OPENS.0), "a profile's role");
        assert_eq!(word(0xe5738c), 0xf940_02c0, "ldr x0, [x22]: the role itself");
        assert_eq!(word(0xe573bc), 0x9101_03e2, "add x2, sp, #0x40: the items");
        assert!(calls(0x59b7754, ROLES_MENU.0), "Roles opens its menu with it");
        assert_eq!([word(0x58c522c), word(0x58c5244)], [0x5280_0009 | (CHOSE as u32) << 5, 0x5280_0008 | (EVENT as u32) << 5], "a chosen item's event");
        assert!(calls(0x58c525c, ROLES_PAGE.0));
        // The bar's hover message (its code is guarded in `hover_bar.rs`): variant 72, the id, whether.
        assert_eq!([0x66b29bc, 0x66b29cc].map(word), [0xd280_090a, 0x3900_c3e1]);
    }
}
