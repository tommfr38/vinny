//! ReviewDB's popups: someone's reviews with the box to write one, "Blocked Users", the
//! "Are you sure?" over either, and ReviewDB's notices to you (Vencord's `ReviewModal.tsx`, the
//! files beside it, and `start` in `index.tsx`).
//!
//! Stable 2.0.102170; research, evidence, guesses and every difference from Vencord:
//! `vault/Research/ReviewDB - Popup.md`.
//!
//! - **Drawn** over the window by the root's draw (`question.rs`); "Blocked Users" opened from
//!   Vinny's settings is drawn over those (`settings_page.rs`).
//! - **Asked** through `review_api.rs`. Every question carries the popup's [`Dialog::serial`] and,
//!   for the lists, a turn: an answer for a closed popup, another subject or another page is dropped.
//! - **Written** in Discord's own text area, so selecting, pasting, undo and input methods work.
//! - **Keys** come from an AppKit monitor that is there only while a popup is open (`overlay.rs`).
//!
//! D15: names, ids and what reviews say are never logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use vinny::plugins::review_db::{self as db, Answer, Author, Call, Kind, Notice, Page, Review, Subject, PER_PAGE};

use crate::composer::themed;
use crate::message_row::f;
use crate::overlay::{self, from_queue, lock, stop_input, word, Input, Key};
use crate::review_api as api;
use crate::translation_row::string;
use crate::ui::{self, Color};
use crate::who_reacted::{NAME_END, PROFILE, SESSION_ACCOUNT, SESSION_CLIENT};

type Range = (u64, u64, u64);

/// gpui's `Window::focus`, `(window, &id, app)`: of the handle it takes, it reads the id only.
const FOCUS: Range = (0xaa1305c, 0xaa13210, 0x1fd214849ae38bda);
/// Relied on, not called: how Discord gives a text box the keyboard, [`HANDLE`] bytes into its state.
const BOX_FOCUS: Range = (0xa12e194, 0xa12e1a4, 0x73956cfbb1df3c03);
/// (window, app) -> the window's session, or 0.
pub(crate) const IN_WINDOW: Range = (0x95a0d48, 0x95a0e18, 0xccb03148d529fef4);
/// (app, window) -> a text box's state that holds several lines. The same code as
/// [`ui::new_input`]'s but for the call that says so.
const NEW_LINES: Range = (0x47c27cc, 0x47c2a2c, 0x3695cefe5a400b6d);
/// (&state) -> Discord's text area showing it.
const AREA: Range = (0x9c300e4, 0x9c301b0, 0xe98f3d4aa38f8493);
/// (&area, moved) -> element.
const AREA_ELEMENT: Range = (0x9d3bdf4, 0x9d3beb4, 0x748e8966a582cf4b);
/// Relied on, not called: the text area's render, which reads [`AREA_WORDS`] and [`AREA_ROWS`].
const AREA_DRAWN: Range = (0x9d7ad40, 0x9d7c0fc, 0xd556119e8d07474a);
/// Relied on, not called: the two makers of a text state, one line and several, and what both run.
const STATES: [Range; 3] = [(0xa18027c, 0xa180290, 0xb1c4b6a24cbd3d38), (0xa17f664, 0xa17f678, 0x77a2ca9cd6fbebcb), (0xa180290, 0xa180720, 0xb6bb1c704dcf6ebd)];
/// Relied on, not called: what [`ui::Style::italic`], [`ui::Style::struck`] and
/// [`ui::Style::line_height`] write as.
const STYLES: [Range; 3] = [(0x67d8be8, 0x67d8c38, 0xc304b1ada2083217), (0xaa33270, 0xaa3364c, 0xca3d5aad618c4aa7), (0x7f36494, 0x7f364f4, 0xde425ae236985287)];
const ALL: [Range; 16] = [FOCUS, BOX_FOCUS, IN_WINDOW, NAME_END, PROFILE, crate::translation_row::STRING, NEW_LINES, AREA, AREA_ELEMENT, AREA_DRAWN,
    STATES[0], STATES[1], STATES[2], STYLES[0], STYLES[1], STYLES[2]];

/// In a text box's state: the focus handle's id.
const HANDLE: u64 = 0x120;
/// In gpui's Window: the id of what has the keyboard (its low half is 0 for nothing).
pub(crate) const FOCUSED: u64 = 0x4348;
/// In a text area: the placeholder (an `Option<SharedString>`), and how many lines tall it is (an
/// `Option<u8>`: the tag, then the number).
const AREA_WORDS: usize = 0x110;
const AREA_ROWS: usize = 0x198;

static READY: AtomicBool = AtomicBool::new(false);

fn say(line: &str) { crate::log(&format!("review dialog: {line}")); }

/// Whether the popups work on this build.
fn ready() -> bool { READY.load(Ordering::Relaxed) && crate::question::can_ask() }

// ------------------------------------------------------------------ what a comment says

/// How a piece of a comment looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Look { bold: bool, italic: bool, underline: bool, strike: bool, code: bool }

#[derive(Clone, Debug, PartialEq, Eq)]
enum What { Text(String), Link(String), Emoji(u64) }

#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece { look: Look, what: What }

/// How much of a comment is shown before "Read more".
const SHORT: usize = 200;

/// The comment as shown, and whether "Read more" goes under it.
fn cut(comment: &str, all: bool) -> (String, bool) {
    match comment.char_indices().nth(SHORT) {
        Some((at, _)) if !all => (format!("{}...", &comment[..at]), true),
        _ => (comment.into(), false),
    }
}

/// Discord's inline markdown, the part of it a review can use.
fn pieces(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    read(text, Look::default(), 0, &mut out);
    out
}

fn put(out: &mut Vec<Piece>, look: Look, text: &str) {
    if text.is_empty() { return; }
    if let Some(Piece { look: l, what: What::Text(t) }) = out.last_mut() && *l == look { return t.push_str(text); }
    out.push(Piece { look, what: What::Text(text.into()) });
}

fn read(text: &str, look: Look, depth: u32, out: &mut Vec<Piece>) {
    let mut i = 0;
    let mut before: Option<char> = None;
    while let Some(c) = text[i..].chars().next() {
        let rest = &text[i..];
        let used = special(rest, before, look, depth, out);
        let used = if used > 0 { used } else { put(out, look, &rest[..c.len_utf8()]); c.len_utf8() };
        before = rest[..used].chars().next_back();
        i += used;
    }
}

/// Reads what `rest` starts with into `out`: how many bytes it was, 0 for a plain character.
fn special(rest: &str, before: Option<char>, look: Look, depth: u32, out: &mut Vec<Piece>) -> usize {
    let first = rest.as_bytes()[0];
    match first {
        b'\\' => {
            let Some(c) = rest[1..].chars().next().filter(char::is_ascii_punctuation) else { return 0 };
            put(out, look, &rest[1..1 + c.len_utf8()]);
            1 + c.len_utf8()
        }
        b'`' => {
            let ticks = rest.bytes().take_while(|&b| b == b'`').count();
            let mark = &rest[..ticks];
            let Some(end) = rest[ticks..].find(mark).filter(|&e| e > 0) else { put(out, look, mark); return ticks };
            put(out, Look { code: true, ..look }, &rest[ticks..ticks + end]);
            2 * ticks + end
        }
        b'<' => {
            let Some(end) = rest.find('>') else { return 0 };
            let inside = &rest[1..end];
            if is_link(inside) { out.push(Piece { look, what: What::Link(inside.into()) }); return end + 1; }
            // <:name:id> or <a:name:id>.
            let mut parts = inside.split(':');
            let (Some("" | "a"), Some(name), Some(id), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return 0 };
            let Some(id) = id.parse().ok().filter(|_| !name.is_empty()) else { return 0 };
            out.push(Piece { look, what: What::Emoji(id) });
            end + 1
        }
        b'h' if !before.is_some_and(char::is_alphanumeric) => {
            let mut link = &rest[..rest.find(|c: char| c.is_whitespace() || c == '<' || c == '>').unwrap_or(rest.len())];
            // As Discord: a full stop or a closing bracket after an address isn't part of it.
            while let Some(c) = link.chars().next_back() && (matches!(c, '.' | ',' | ':' | ';' | '"' | '\'' | '!' | '?' | '*' | '~' | '|') || c == ')' && !link.contains('(')) { link = &link[..link.len() - c.len_utf8()]; }
            if !is_link(link) { return 0; }
            out.push(Piece { look, what: What::Link(link.into()) });
            link.len()
        }
        b'*' | b'_' | b'~' if depth < 8 => {
            let double = rest.as_bytes().get(1) == Some(&first);
            let marks = if double { 2 } else if first == b'~' { return 0 } else { 1 };
            let (mark, inside) = rest.split_at(marks);
            // snake_case isn't italic.
            if mark == "_" && before.is_some_and(char::is_alphanumeric) { return 0; }
            let Some(end) = closing(inside, mark) else { return 0 };
            let look = match (first, double) {
                (b'*', true) => Look { bold: true, ..look },
                (b'_', true) => Look { underline: true, ..look },
                (b'~', _) => Look { strike: true, ..look },
                _ => Look { italic: true, ..look },
            };
            read(&inside[..end], look, depth + 1, out);
            2 * marks + end
        }
        _ => 0,
    }
}

/// Where `mark` closes in `inside`, with something in between.
fn closing(inside: &str, mark: &str) -> Option<usize> {
    let bytes = inside.as_bytes();
    let (m, n) = (mark.as_bytes()[0], mark.len());
    if bytes.first().is_none_or(|b| b.is_ascii_whitespace() && n == 1) { return None; }
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' { i += 2; continue; }
        if bytes[i] != m { i += 1; continue; }
        let run = bytes[i..].iter().take_while(|&&b| b == m).count();
        let ends = i > 0 && match n {
            // A pair inside a single one belongs to something else.
            1 => run != 2 && !bytes[i - 1].is_ascii_whitespace() && (m != b'_' || !inside[i + run..].starts_with(char::is_alphanumeric)),
            _ => run >= 2,
        };
        // The outer marks close last: "**a *b***".
        if ends { return Some(i + run - n); }
        i += run;
    }
    None
}

pub(crate) fn is_link(text: &str) -> bool {
    text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).is_some_and(|host| host.starts_with(char::is_alphanumeric))
        && !text.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// A comment ready to draw, and the addresses in it.
struct Said { lines: Vec<Vec<Piece>>, links: Vec<String> }

fn said(comment: &str) -> Said {
    // Over the whole text, so that bold goes on across a line's end; then cut at the ends.
    let (mut lines, mut links) = (vec![vec![]], vec![]);
    for piece in pieces(comment) {
        match piece.what {
            What::Text(text) => for (i, part) in text.split('\n').enumerate() {
                if i > 0 { lines.push(vec![]); }
                if !part.is_empty() { lines.last_mut().unwrap().push(Piece { look: piece.look, what: What::Text(part.into()) }); }
            },
            what => {
                if let What::Link(l) = &what { links.push(l.clone()); }
                lines.last_mut().unwrap().push(Piece { look: piece.look, what });
            }
        }
    }
    Said { lines, links }
}

/// `text` in pieces that each go on one line: a word with the spaces after it, and a long one in parts.
fn words(text: &str) -> Vec<&str> {
    const LONGEST: usize = 40;
    let mut out = Vec::new();
    for word in text.split_inclusive(' ') {
        let mut rest = word;
        while let Some((at, _)) = rest.char_indices().nth(LONGEST) { out.push(&rest[..at]); rest = &rest[at..]; }
        out.push(rest);
    }
    out
}

// ------------------------------------------------------------------ the popup's state

/// Who is on screen, and what ReviewDB knows of them.
#[derive(Clone, Default)]
struct Me { id: u64, logged_in: bool, admin: bool, blocked: Vec<u64> }

impl Me {
    fn of(account: u64) -> Me {
        let logged_in = api::logged_in(account);
        let me = if logged_in { api::me(account) } else { None };
        Me { id: account, logged_in, admin: me.as_ref().is_some_and(|m| m.admin), blocked: me.map_or_else(Vec::new, |m| m.blocked) }
    }
}

/// A subject's reviews.
#[derive(Clone)]
struct Reviews {
    subject: Subject,
    /// The page asked for; the first is 1.
    page: u64,
    data: Option<Arc<Page>>,
    /// When each was written, as the Mac writes dates.
    dates: Arc<Vec<String>>,
    failed: Option<String>,
    /// Goes up with every fetch: only the last one's answer is taken.
    turn: u64,
    /// Goes up with every page that came: presses on what was drawn before are dropped, and the list starts at the top.
    version: u8,
    /// Shown whole ("Read more").
    whole: HashSet<i64>,
    voting: HashSet<i64>,
    sending: bool,
}

/// Those you blocked on ReviewDB.
#[derive(Clone, Default)]
struct Blocks { list: Option<Result<Vec<Author>, String>>, version: u8, busy: bool }

/// What "Are you sure?" is about: a review's id or a person's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask { Delete(i64), Report(i64), Block(u64) }

impl Ask {
    /// The question and the red button, in Vencord's words.
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Ask::Delete(_) => ("Do you really want to delete this review?", "Delete"),
            Ask::Report(_) => ("Do you really want to report this review?", "Report"),
            Ask::Block(_) => ("Do you really want to block this user? They will be unable to leave further reviews on your profile. You can unblock users in the plugin settings.", "Block"),
        }
    }
    fn call(self) -> Call {
        match self {
            Ask::Delete(review) => Call::Delete { review },
            Ask::Report(review) => Call::Report { review },
            Ask::Block(user) => Call::Block { user, on: true },
        }
    }
}

/// A toast's icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mood { Plain, Good, Bad }

/// What a press or a key leads to.
#[derive(Clone, PartialEq, Eq)]
enum Outcome {
    Nothing,
    Redraw,
    Close,
    Toast(Mood, &'static str),
    /// Says why, and opens Discord's authorize dialog.
    Authorize(Mood, &'static str),
    Profile(u64),
    Open(String),
    /// ReviewDB's page for appealing a ban; the notice goes.
    Appeal,
    Fetch,
    OpenBlocks,
    Vote { review: i64, up: Option<bool> },
    Call(Call),
    Send,
    NewLine,
}

impl Reviews {
    fn new(subject: Subject) -> Reviews {
        Reviews { subject, page: 1, data: None, dates: Arc::default(), failed: None, turn: 0, version: 0, whole: HashSet::new(), voting: HashSet::new(), sending: false }
    }

    /// The next fetch: its turn, and what to ask.
    fn ask(&mut self) -> (u64, Call) {
        self.turn += 1;
        self.failed = None;
        (self.turn, Call::Reviews { of: self.subject.id, page: self.page })
    }

    /// Takes the answer to `turn`. False: it was an older one's. What was there stays when it failed.
    fn arrived(&mut self, turn: u64, got: Result<Page, String>) -> bool {
        if turn != self.turn { return false; }
        match got {
            Ok(page) => {
                self.dates = Arc::new(page.reviews.iter().map(|r| if r.kind == Kind::System { String::new() } else { date(r.timestamp) }).collect());
                self.data = Some(Arc::new(page));
                self.version = self.version.wrapping_add(1);
            }
            Err(e) => self.failed = Some(e),
        }
        true
    }

    fn reviews(&self) -> &[Review] { self.data.as_ref().map_or(&[], |p| &p.reviews) }

    /// Yours, which stands over the text box and not in the list.
    fn own(&self, me: u64) -> Option<usize> { self.reviews().iter().position(|r| r.author.discord == me) }

    /// ReviewDB took a vote on `review`.
    fn voted(&mut self, review: i64, to: Option<bool>) {
        let Some(data) = self.data.as_mut() else { return };
        let Some(r) = Arc::make_mut(data).reviews.iter_mut().find(|r| r.id == review) else { return };
        // The list may have been fetched again meanwhile, with the vote in it.
        if r.vote == to { return; }
        // Taking a vote back is pressing the same arrow again.
        let Some(up) = to.or(r.vote) else { return };
        (r.vote, r.score) = db::voted(r.vote, r.score, up);
    }

    /// Presses one of the arrows of `review`.
    fn vote(&mut self, review: &Review, up: bool, me: &Me) -> Outcome {
        if self.voting.contains(&review.id) { return Outcome::Nothing; }
        if review.author.discord == me.id { return Outcome::Toast(Mood::Bad, db::OWN_VOTE); }
        if !me.logged_in { return Outcome::Authorize(Mood::Bad, db::AUTHORIZE_TO_VOTE); }
        self.voting.insert(review.id);
        Outcome::Vote { review: review.id, up: db::voted(review.vote, review.score, up).0 }
    }

    fn go(&mut self, page: u64) -> Outcome {
        let last = pages(self.data.as_ref().map_or(0, |d| d.count));
        if page == self.page || !(1..=last).contains(&page) { return Outcome::Nothing; }
        self.page = page;
        Outcome::Fetch
    }
}

fn pages(count: u64) -> u64 { count.div_ceil(PER_PAGE) }

/// The page numbers shown: five at most, with the one you are on in the middle where it can be.
fn shown_pages(page: u64, last: u64) -> std::ops::RangeInclusive<u64> {
    const SHOWN: u64 = 5;
    let first = page.saturating_sub(SHOWN / 2).min(last.saturating_sub(SHOWN - 1)).max(1);
    first..=(first + SHOWN - 1).min(last)
}

/// How many lines tall the text box is for what is in it.
fn rows(text: &str) -> u8 {
    // shortcut: a line's width is guessed from its characters; measure the text if it's ever off.
    const ACROSS: usize = 90;
    text.split('\n').map(|l| l.chars().count().max(1).div_ceil(ACROSS)).sum::<usize>().clamp(1, 6) as u8
}

struct Dialog {
    window: u64,
    app: u64,
    /// Its `NSWindow`'s number, whose keys it takes.
    ns_window: isize,
    /// Opened from Vinny's settings, and drawn over them.
    over: bool,
    serial: u64,
    account: u64,
    /// What Discord calls the window's session, for profiles.
    session: Option<[u64; 2]>,
    reviews: Option<Reviews>,
    /// On top of the reviews, or alone.
    blocks: Option<Blocks>,
    ask: Option<Ask>,
    /// On top of everything, or alone.
    notice: Option<Notice>,
    /// Discord's authorize dialog is open, which Vinny's popups would cover: this isn't drawn and
    /// takes no keys, and comes back as it was.
    away: bool,
    boxes: Option<Boxes>,
    /// What had the keyboard before.
    before: u64,
    /// A profile was opened from here: what had the keyboard then.
    visiting: Option<u64>,
    since: Instant,
    going: Option<Instant>,
}
static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);

struct Toast { window: u64, app: u64, over: bool, mood: Mood, text: String, since: Instant }
static TOAST: Mutex<Option<Toast>> = Mutex::new(None);
const TOAST_MS: f32 = 3000.0;

/// A popup or a toast is on screen somewhere.
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn update_active() { ACTIVE.store(lock(&DIALOG).is_some() || lock(&TOAST).is_some(), Ordering::Relaxed); }

impl Dialog {
    /// Closes what is on top. True: that was the popup itself.
    fn back(&mut self) -> bool {
        if (self.reviews.is_some() || self.blocks.is_some()) && self.notice.take().is_some() { return false; }
        if self.ask.take().is_some() { return false; }
        if self.reviews.is_some() && self.blocks.take().is_some() { return false; }
        true
    }

    /// A press inside the popup.
    fn press(&mut self, action: u64, me: &Me) -> Outcome {
        let (what, version, n, sub) = parts(action);
        let back = |d: &mut Dialog| if d.back() { Outcome::Close } else { Outcome::Redraw };
        match what {
            CARD => return Outcome::Nothing,
            CLOSE | AROUND | CANCEL => return back(self),
            APPEAL if self.notice.is_some() => return Outcome::Appeal,
            NOTICE_LINK => return self.notice.as_ref().and_then(|w| said(&w.content).links.into_iter().nth(sub)).map_or(Outcome::Nothing, Outcome::Open),
            _ if self.notice.is_some() => return Outcome::Nothing,
            CONFIRM => return self.ask.take().map_or(Outcome::Nothing, |a| Outcome::Call(a.call())),
            // What is under the question isn't pressed.
            _ if self.ask.is_some() => return Outcome::Nothing,
            _ => {}
        }
        if let Some(blocks) = &mut self.blocks {
            if what != UNBLOCK || version != blocks.version || blocks.busy { return Outcome::Nothing; }
            let Some(user) = blocks.list.as_ref().and_then(|l| l.as_ref().ok()).and_then(|l| l.get(n)).map(|a| a.discord) else { return Outcome::Nothing };
            blocks.busy = true;
            return Outcome::Call(Call::Block { user, on: false });
        }
        let Some(reviews) = &mut self.reviews else { return Outcome::Nothing };
        match what {
            AUTHORIZE => return if me.logged_in { Outcome::Nothing } else { Outcome::Authorize(Mood::Plain, db::OPENING_AUTHORIZATION) },
            PAGE => return reviews.go(action & 0xffff),
            BACK => return reviews.go(reviews.page.saturating_sub(1)),
            NEXT => return reviews.go(reviews.page + 1),
            _ => {}
        }
        if version != reviews.version { return Outcome::Nothing; }
        let Some(review) = reviews.reviews().get(n).cloned() else { return Outcome::Nothing };
        let who = review.author.discord;
        let sure = |d: &mut Dialog, allowed: bool, ask: Ask| match allowed {
            false => Outcome::Nothing,
            true if !me.logged_in => Outcome::Toast(Mood::Bad, db::NOT_LOGGED_IN),
            true => { d.ask = Some(ask); Outcome::Redraw }
        };
        let of = reviews.subject.id;
        match what {
            PERSON if who != 0 => Outcome::Profile(who),
            BADGE => review.author.badges.get(sub).and_then(|b| b.link.clone()).filter(|l| is_link(l)).map_or(Outcome::Nothing, Outcome::Open),
            BLOCKED_BADGE => Outcome::OpenBlocks,
            MORE => { reviews.whole.insert(review.id); Outcome::Redraw }
            LINK => said(&cut(&review.comment, reviews.whole.contains(&review.id)).0).links.into_iter().nth(sub).map_or(Outcome::Nothing, Outcome::Open),
            UP | DOWN if review.id != 0 => reviews.vote(&review, what == UP, me),
            REPORT => sure(self, db::can_report(&review, me.id), Ask::Report(review.id)),
            DELETE => sure(self, db::can_delete(of, &review, me.id, me.admin), Ask::Delete(review.id)),
            // Taking a block back isn't asked about.
            BLOCK if me.logged_in && me.blocked.contains(&who) => Outcome::Call(Call::Block { user: who, on: false }),
            BLOCK => sure(self, db::can_block(of, &review, me.id), Ask::Block(who)),
            _ => Outcome::Nothing,
        }
    }

    /// A key. `writing`: the text box has the keyboard. `None`: the key is the text box's.
    fn key(&mut self, key: Key, shift: bool, writing: bool) -> Option<Outcome> {
        if key == Key::Escape { return Some(if self.back() { Outcome::Close } else { Outcome::Redraw }); }
        if !writing || self.ask.is_some() || self.blocks.is_some() || self.notice.is_some() { return Some(Outcome::Nothing); }
        match key {
            Key::Enter if shift => Some(Outcome::NewLine),
            Key::Enter => Some(Outcome::Send),
            Key::Tab { .. } => Some(Outcome::Nothing),
            _ => None,
        }
    }

    /// Enter: what to send, once. The words are as in the box.
    fn send(&mut self, comment: String, me: &Me) -> Outcome {
        let Some(reviews) = self.reviews.as_mut().filter(|r| !r.sending) else { return Outcome::Nothing };
        if comment.trim().is_empty() { return Outcome::Nothing; }
        if !me.logged_in { return Outcome::Authorize(Mood::Bad, db::AUTHORIZE_TO_ADD); }
        reviews.sending = true;
        Outcome::Call(Call::Write { of: reviews.subject.id, comment })
    }

    /// Takes the answer to one of the popup's calls. True: fetch the reviews again.
    fn answered(&mut self, call: &Call, ok: bool) -> bool {
        match call {
            Call::Write { .. } => { if let Some(r) = &mut self.reviews { r.sending = false; } ok }
            Call::Delete { .. } => ok,
            Call::Vote { review, up } => {
                if let Some(r) = &mut self.reviews { r.voting.remove(review); if ok { r.voted(*review, *up); } }
                false
            }
            Call::Block { user, on: false } => {
                if let Some(b) = &mut self.blocks {
                    b.busy = false;
                    if ok && let Some(Ok(list)) = &mut b.list { list.retain(|a| a.discord != *user); b.version = b.version.wrapping_add(1); }
                }
                false
            }
            _ => false,
        }
    }
}

/// A window's text boxes and the ids gpui focuses them by: the one to write in, and one that is
/// never drawn. That one has the keyboard until the other is pressed, so nothing is typed in the
/// chat behind.
#[derive(Clone, Copy)]
struct Boxes { comment: ui::Entity, ids: [u64; 2] }
const COMMENT: usize = 0;
const NOWHERE: usize = 1;

/// The boxes of an `NSWindow` (by number), made the first time. A box is never freed, so they are
/// used again.
///
/// # Safety
/// On Discord's UI thread, outside any update or draw, with a live window.
unsafe fn boxes_of(ns_window: isize, window: u64, app: u64) -> Option<Boxes> {
    static KEPT: Mutex<Vec<(isize, Boxes)>> = Mutex::new(Vec::new());
    if let Some(b) = lock(&KEPT).iter().find(|k| k.0 == ns_window) { return Some(b.1); }
    let comment = f::<unsafe extern "C-unwind" fn(u64, u64) -> ui::Entity>(NEW_LINES)(app, window);
    let id = |input: &ui::Entity| word(ui::field_state(input, app)? + HANDLE).filter(|&i| i as u32 != 0);
    let boxes = Boxes { comment, ids: [id(&comment)?, id(&ui::new_input(app, window))?] };
    lock(&KEPT).push((ns_window, boxes));
    Some(boxes)
}

/// Gives the keyboard to what gpui knows by `id`.
///
/// # Safety
/// On Discord's UI thread, outside any draw, with a live window.
unsafe fn focus(id: u64, window: u64, app: u64) {
    if id as u32 != 0 { f::<unsafe extern "C-unwind" fn(u64, *const u64, u64)>(FOCUS)(window, &id, app); }
}

/// The account a window shows (`None`: its client isn't known), and its session's name.
///
/// # Safety
/// On Discord's UI thread, with a live window.
pub(crate) unsafe fn session_of(window: u64, app: u64) -> Option<(Option<u64>, [u64; 2])> {
    let session = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(IN_WINDOW)(window, app);
    // The name's first half is a number of Discord's own, not the account.
    let first = word((session != 0).then_some(session + SESSION_ACCOUNT)?)?;
    let account = crate::gateway::account_of(crate::gateway::client_key(session + SESSION_CLIENT));
    Some((account, [first, f::<unsafe extern "C-unwind" fn(u64) -> u64>(NAME_END)(session + SESSION_CLIENT)]))
}

/// A day as the Mac writes it (Language & Region), like JavaScript's `Intl.DateTimeFormat`.
fn date(seconds: i64) -> String {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    let text: Option<Retained<NSString>> = unsafe {
        thread_local! { static FORMATTER: Option<Retained<AnyObject>> = unsafe {
            let f: Option<Retained<AnyObject>> = msg_send![class!(NSDateFormatter), new];
            if let Some(f) = &f { let _: () = msg_send![&**f, setLocalizedDateFormatFromTemplate: &*NSString::from_str("yMd")]; }
            f
        } }
        let formatter = FORMATTER.with(Clone::clone);
        let day: Option<Retained<AnyObject>> = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: seconds as f64];
        formatter.zip(day).and_then(|(f, d)| msg_send![&*f, stringFromDate: &*d])
    };
    text.map_or(String::new(), |t| t.to_string())
}

/// Whether Shift is held now. Main thread.
fn shift_held() -> bool {
    let flags: usize = unsafe { objc2::msg_send![objc2::class!(NSEvent), modifierFlags] };
    flags & 1 << 17 != 0
}

/// Opens an address in the browser: http and https only.
fn browse(address: &str) {
    if is_link(address) && !cfg!(test) { let _ = std::process::Command::new("/usr/bin/open").arg(address).spawn(); }
}

// ------------------------------------------------------------------ opening and closing

/// Opens a subject's reviews in a window. From any thread: it opens once the window is idle.
pub fn open(window: u64, app: u64, subject: Subject) {
    from_queue(window, app, 0, Box::new(move || unsafe { begin(window, app, false, Some(subject), None) }));
}

/// Opens "Blocked Users" over Vinny's settings. Over the reviews it opens by itself.
pub fn open_blocked(window: u64, app: u64) {
    from_queue(window, app, 0, Box::new(move || unsafe { begin(window, app, true, None, None) }));
}

unsafe fn begin(window: u64, app: u64, over: bool, subject: Option<Subject>, notice: Option<Notice>) {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    if api::shown().is_none() { return; }
    if !ready() || !crate::question::knows(window, app) { return say("not opened: Vinny can't draw over this window"); }
    let session = session_of(window, app);
    let Some(account) = session.and_then(|s| s.0).or_else(crate::gateway::screen_account) else { return say("not opened: the account on screen isn't known") };
    let ns_window = overlay::key_window_number();
    if ns_window == 0 { return say("not opened: no Discord window has the keyboard"); }
    let boxes = match subject {
        None => None,
        Some(_) => match boxes_of(ns_window, window, app) {
            Some(b) if ui::set_field_text(&b.comment, app, window, "") => Some(b),
            _ => return say("not opened: Discord's text box isn't as Vinny knows it"),
        },
    };
    // What is written in one that is open isn't thrown away; one in another window goes.
    let open = lock(&DIALOG).as_ref().filter(|d| d.going.is_none()).map(|d| (d.window, d.app, d.over, d.serial, d.boxes));
    if let Some((other, its_app, its_over, serial, its_boxes)) = open {
        if its_boxes.is_some_and(|b| crate::window_refresh::is_idle(its_app, other) && !ui::field_text(&b.comment, its_app).trim().is_empty()) {
            return toast(serial, Mood::Bad, "Send or clear your review first.".into());
        }
        if other != window && crate::window_refresh::is_idle(its_app, other) { close(other, its_app); redraw(other, its_app, its_over); }
    }
    // One that is still there (another window's, or going) hands on what had the keyboard.
    let now = word(window + FOCUSED).unwrap_or(0);
    let before = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.boxes.is_some_and(|b| b.ids.contains(&now))).map_or(now, |d| d.before);
    let alone = notice.is_some();
    let blocks = (subject.is_none() && notice.is_none()).then(Blocks::default);
    *lock(&DIALOG) = Some(Dialog {
        window, app, ns_window, over, serial: SERIAL.fetch_add(1, Ordering::Relaxed), account, session: session.map(|s| s.1),
        reviews: subject.map(Reviews::new), blocks, ask: None, notice, away: false, boxes, before, visiting: None, since: Instant::now(), going: None,
    });
    update_active();
    if let Some(b) = boxes { focus(b.ids[NOWHERE], window, app); }
    // A notice alone leaves the keyboard: under Discord's settings it isn't seen, and Escape is theirs.
    if !alone { overlay::take_input(NAME, false, taken); }
    say(if over { "opened over the settings" } else { "opened" });
    if over { fetch_blocks() } else if !alone { fetch() }
    redraw(window, app, over);
}

/// Starts closing it, and gives the keyboard back if one of its boxes still has it.
///
/// # Safety
/// On Discord's UI thread, outside any draw, with a live window.
unsafe fn close(window: u64, app: u64) {
    let closed = lock(&DIALOG).as_mut().filter(|d| d.window == window && d.going.is_none()).map(|d| { d.going = Some(Instant::now()); (d.boxes, d.before) });
    stop_input(NAME);
    let Some((Some(boxes), before)) = closed else { return };
    if word(window + FOCUSED).is_some_and(|id| boxes.ids.contains(&id)) {
        // With nothing focused before, the box that isn't drawn keeps it: the same as nothing.
        focus(if before as u32 != 0 { before } else { boxes.ids[NOWHERE] }, window, app);
    }
    ui::set_field_text(&boxes.comment, app, window, "");
}

fn gone() {
    *lock(&DIALOG) = None;
    update_active();
    // One that waited for the popup to go.
    look_for_notice();
}

/// Follows ReviewDB running (the vinny thread's loop). Off: everything of it goes at once.
pub fn follow(running: bool) {
    static ON: AtomicBool = AtomicBool::new(false);
    if !ON.swap(running, Ordering::Relaxed) || running { return; }
    let toast = lock(&TOAST).take().map(|t| (t.window, t.app, t.over));
    let open = lock(&DIALOG).as_ref().map(|d| (d.window, d.app, d.over));
    update_active();
    let Some((window, app, over)) = open.or(toast) else { return };
    say("ReviewDB was switched off; closed");
    // On Discord's UI thread, where the keyboard can be given back.
    from_queue(window, app, 0, Box::new(move || unsafe {
        close(window, app);
        gone();
        redraw(window, app, over);
    }));
}

/// The settings, or the popup in them, aren't on screen any more: what was opened over them goes
/// too, or it would keep the keyboard without being seen. From the settings screen's draw.
pub fn settings_gone(window: u64) {
    if !draws_over_settings(window) { return; }
    lock(&TOAST).take_if(|t| t.window == window && t.over);
    let was = lock(&DIALOG).take_if(|d| d.window == window && d.over).is_some();
    update_active();
    if was { stop_input(NAME); say("the settings went away; closed"); look_for_notice(); }
}

/// Draws what the popup is over again: the window, or the settings (which are painted after all of
/// the window, so nothing the window's root draws can be over them).
///
/// # Safety
/// On Discord's UI thread, outside any draw, with a live window.
unsafe fn redraw(window: u64, app: u64, over: bool) {
    if over { crate::settings_page::redraw([0, window, app]) } else { crate::question::redraw(window, app) }
}

fn redraw_soon(window: u64, app: u64, over: bool) { from_queue(window, app, 0, Box::new(move || unsafe { redraw(window, app, over) })); }

/// ReviewDB's record of you or a card's summary changed, or you logged in.
fn changed() {
    let open = lock(&DIALOG).as_ref().filter(|d| !d.away).map(|d| (d.window, d.app, d.over));
    if let Some((window, app, over)) = open { redraw_soon(window, app, over); }
    look_for_notice();
}

/// Whether ReviewDB has something to tell whoever is on screen.
fn has_notice() -> bool { crate::gateway::screen_account().is_some_and(|a| api::logged_in(a) && api::me(a).is_some_and(|m| m.notice.is_some())) }

/// Shows ReviewDB's notice to you once a window of Discord's has the keyboard and no popup of this
/// file is open. It is marked read when it is taken, so not before it can be shown.
fn look_for_notice() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if cfg!(test) || !has_notice() || WAITING.swap(true, Ordering::Relaxed) { return; }
    crate::send_wait::on_main_after(Duration::from_secs(1), Box::new(|| {
        WAITING.store(false, Ordering::Relaxed);
        if !ready() || !has_notice() { return; }
        // On the main queue every live window is idle: a popup whose window was closed goes.
        lock(&DIALOG).take_if(|d| !crate::window_refresh::is_idle(d.app, d.window));
        update_active();
        // `gone` looks again.
        if lock(&DIALOG).is_some() { return; }
        if overlay::key_window_number() != 0 && !crate::settings_page::popup_is_open() {
            for (window, app) in crate::question::windows() { from_queue(window, app, 0, Box::new(move || unsafe { show_notice(window, app) })); }
        }
        look_for_notice();
    }));
}

/// # Safety
/// On Discord's UI thread, outside any update or draw, with a live window.
unsafe fn show_notice(window: u64, app: u64) {
    let Some(account) = session_of(window, app).and_then(|s| s.0).or_else(crate::gateway::screen_account) else { return };
    if lock(&DIALOG).is_some() || overlay::key_window_number() == 0 || crate::gateway::screen_account() != Some(account) { return; }
    if let Some(notice) = api::take_notice(account) { begin(window, app, false, None, Some(notice)); }
}

// ------------------------------------------------------------------ the settings' buttons

/// What ReviewDB's buttons in its settings show. `None`: `key` isn't one of them.
pub fn settings_button(key: &str) -> Option<crate::drive::Button> {
    let on = api::shown().is_some();
    let (label, enabled, missing) = match key {
        db::AUTHORIZE => ("Authorize with ReviewDB", on && crate::review_auth::ready(), !crate::review_auth::ready()),
        db::MANAGE_BLOCKED => ("Manage Blocked Users", on && ready(), !ready()),
        db::SUPPORT => ("Support ReviewDB development", true, false),
        db::WEBSITE => ("ReviewDB website", true, false),
        db::SERVER => ("ReviewDB Support Server", true, false),
        _ => return None,
    };
    Some(crate::drive::Button { label, enabled, danger: false, line: missing.then(|| "Not available on this version of Discord.".into()) })
}

/// One of them was pressed, with gpui's window and app.
pub fn settings_pressed(key: &str, window: u64, app: u64) {
    match key {
        db::AUTHORIZE => from_queue(window, app, 0, Box::new(move || unsafe {
            let Some(account) = session_of(window, app).and_then(|s| s.0).or_else(crate::gateway::screen_account) else { return say("the account on screen isn't known; not authorized") };
            authorize(window, app, account, None);
        })),
        db::MANAGE_BLOCKED => open_blocked(window, app),
        db::SUPPORT => browse(db::SUPPORT_URL),
        // Vencord puts your token in this address; a secret doesn't belong in one.
        db::WEBSITE => browse(db::WEBSITE_URL),
        db::SERVER => browse(&format!("https://discord.gg/{}", db::SERVER_INVITE)),
        _ => say("a button of the settings isn't known"),
    }
}

// ------------------------------------------------------------------ asking ReviewDB

/// Runs `then` on the popup `serial`, if it is still open.
fn with_open<R>(serial: u64, then: impl FnOnce(&mut Dialog) -> R) -> Option<R> {
    lock(&DIALOG).as_mut().filter(|d| d.serial == serial && d.going.is_none()).map(then)
}

fn redraw_open(serial: u64) {
    if let Some((window, app, over)) = with_open(serial, |d| (d.window, d.app, d.over)) { redraw_soon(window, app, over); }
}

/// Asks for the reviews of the open popup's subject and page.
fn fetch() {
    let Some((serial, account, (turn, call))) = lock(&DIALOG).as_mut().and_then(|d| Some((d.serial, d.account, d.reviews.as_mut()?.ask()))) else { return };
    api::call(account, call, move |got| {
        let hide = api::shown().is_some_and(|s| s.hide_blocked);
        let blocked = if hide { crate::friends::blocked(account) } else { Default::default() };
        let got = match got {
            Ok(Answer::Page(mut page)) => { db::arrange(&mut page.reviews, hide, |id| blocked.contains(&id)); Ok(page) }
            Ok(_) => Err(db::FETCH_ERROR.into()),
            Err(e) => Err(e),
        };
        // ReviewDB's own refusal comes as a page with a review that says it.
        let words = match &got { Ok(p) if !p.message.is_empty() && p.reviews.iter().any(|r| r.id == 0 && r.comment == p.message) => Some(p.message.clone()), Ok(_) => None, Err(e) => Some(e.clone()) };
        if with_open(serial, |d| d.reviews.as_mut().is_some_and(|r| r.arrived(turn, got))) != Some(true) { return; }
        if let Some(words) = words { toast(serial, Mood::Bad, words); }
        redraw_open(serial);
    });
}

fn fetch_blocks() {
    let Some((serial, account)) = lock(&DIALOG).as_ref().map(|d| (d.serial, d.account)) else { return };
    if !api::logged_in(account) { return; }
    api::call(account, Call::Blocked, move |got| {
        let list = match got { Ok(Answer::Blocked(list)) => Ok(list), Ok(_) => Err(db::NETWORK_ERROR.into()), Err(e) => Err(e) };
        // Closed and opened again meanwhile, the newer answer says the same.
        with_open(serial, |d| if let Some(b) = &mut d.blocks { b.list = Some(list); b.version = b.version.wrapping_add(1); });
        redraw_open(serial);
    });
}

/// Sends one of the popup's calls, and says what ReviewDB said.
fn ask(serial: u64, account: u64, call: Call) {
    let asked = call.clone();
    api::call(account, call, move |got| {
        let ok = got.is_ok();
        let good = if matches!(asked, Call::Block { .. }) { Mood::Good } else { Mood::Plain };
        match got {
            Ok(Answer::Done(Some(words))) => toast(serial, good, words),
            Err(words) => toast(serial, Mood::Bad, words),
            _ => {}
        }
        let Some((again, place)) = with_open(serial, |d| (d.answered(&asked, ok), (d.window, d.app, d.boxes))) else { return };
        if ok && matches!(asked, Call::Write { .. }) && let (window, app, Some(boxes)) = place {
            from_queue(window, app, 0, Box::new(move || {
                if with_open(serial, |_| ()).is_some() { unsafe { ui::set_field_text(&boxes.comment, app, window, "") }; }
            }));
        }
        if again { fetch(); }
        redraw_open(serial);
    });
}

/// Opens Discord's authorize dialog and logs in with its answer. `serial`: the popup that asked,
/// which steps aside meanwhile; without one the settings did.
///
/// # Safety
/// On Discord's UI thread, outside any update or draw, with a live window.
unsafe fn authorize(window: u64, app: u64, account: u64, serial: Option<u64>) {
    let tell = move |mood, words: String| match serial { Some(s) => toast(s, mood, words), None => corner(words) };
    // Pressed twice before it left the screen.
    if serial.is_some_and(|s| with_open(s, |d| d.away) != Some(false)) { return; }
    let aside = serial.and_then(|s| with_open(s, |d| { d.away = true; (d.boxes, d.before) }));
    if serial.is_some() { stop_input(NAME); }
    if let Some((Some(boxes), before)) = aside && before as u32 != 0 && word(window + FOCUSED).is_some_and(|id| boxes.ids.contains(&id)) { focus(before, window, app); }
    crate::review_auth::authorize(window, app, move |got| {
        if let Some(serial) = serial { from_queue(window, app, 0, Box::new(move || unsafe { return_to(serial) })); }
        let location = match got {
            Ok(location) => location,
            Err(words) => return tell(Mood::Bad, words),
        };
        api::finish_login(account, location, move |got| match got {
            Ok(()) => {
                tell(Mood::Good, db::LOGGED_IN.into());
                // Now with your votes.
                if let Some(serial) = serial && with_open(serial, |d| d.reviews.is_some()) == Some(true) { fetch(); }
            }
            Err(words) => tell(Mood::Bad, words),
        });
    });
}

/// The popup comes back from behind the authorize dialog.
///
/// # Safety
/// On Discord's UI thread, outside any update or draw.
unsafe fn return_to(serial: u64) {
    let Some((window, app, over, boxes)) = with_open(serial, |d| { d.away = false; (d.window, d.app, d.over, d.boxes) }) else { return };
    if let Some(b) = boxes { focus(b.ids[NOWHERE], window, app); }
    overlay::take_input(NAME, false, taken);
    redraw(window, app, over);
}

/// Shows a line at the bottom of the window for a while: where the popup `serial` is, if it is
/// still there. Without it the answer has nowhere to be read, and is Discord's corner's.
fn toast(serial: u64, mood: Mood, text: String) {
    let Some((window, app, over)) = lock(&DIALOG).as_ref().filter(|d| d.serial == serial).map(|d| (d.window, d.app, d.over)) else { return corner(text) };
    let since = Instant::now();
    *lock(&TOAST) = Some(Toast { window, app, over, mood, text, since });
    update_active();
    redraw_soon(window, app, over);
    crate::send_wait::on_main_after(Duration::from_millis(TOAST_MS as u64 + 20), Box::new(move || redraw_soon(window, app, over)));
}

fn corner(text: String) {
    if !cfg!(test) { crate::notifications::plugin("ReviewDB".into(), Some(text), Some(Duration::from_secs(3))); }
}

/// Does what a key or a press asked for.
///
/// # Safety
/// On Discord's UI thread, outside any draw, with a live window.
unsafe fn act(outcome: Outcome, window: u64, app: u64) {
    let Some((serial, account, over, session, boxes)) = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app && d.going.is_none())
        .map(|d| (d.serial, d.account, d.over, d.session, d.boxes)) else { return };
    match outcome {
        Outcome::Nothing => return,
        Outcome::Redraw => {}
        Outcome::Close => { close(window, app); say("closed"); }
        Outcome::Toast(mood, words) => toast(serial, mood, words.into()),
        Outcome::Authorize(mood, words) => {
            toast(serial, mood, words.into());
            // Later: Discord may open its dialog inside an update of its own.
            from_queue(window, app, 0, Box::new(move || unsafe { authorize(window, app, account, Some(serial)) }));
        }
        Outcome::Profile(user) => if session.is_some_and(|name| crate::who_reacted::open_profile(name, app, None, user)) {
            let now = word(window + FOCUSED).unwrap_or(0);
            with_open(serial, |d| d.visiting = Some(now));
        } else { say("Discord can't show that profile here"); },
        Outcome::Open(address) => browse(&address),
        Outcome::Appeal => {
            browse(db::APPEAL_URL);
            if with_open(serial, Dialog::back) == Some(true) { close(window, app); }
        }
        Outcome::Fetch => fetch(),
        Outcome::OpenBlocks => {
            with_open(serial, |d| d.blocks = Some(Blocks::default()));
            fetch_blocks();
        }
        Outcome::Vote { review, up } => ask(serial, account, Call::Vote { review, up }),
        Outcome::Call(call) => ask(serial, account, call),
        Outcome::Send => {
            let Some(boxes) = boxes else { return };
            let (comment, me) = (ui::field_text(&boxes.comment, app), Me::of(account));
            let next = with_open(serial, |d| d.send(comment, &me)).unwrap_or(Outcome::Nothing);
            // Never `Send` again.
            return act(next, window, app);
        }
        Outcome::NewLine => {
            let Some(boxes) = boxes else { return };
            ui::type_text(&boxes.comment, app, window, "\n");
        }
    }
    redraw(window, app, over);
}

// ------------------------------------------------------------------ presses and keys

/// Presses: a tag none of Vinny's other actions has, then which, the list's version, which row
/// and which of its things (8 bits each).
const TAG: u64 = 0x5256_4442_0000_0000;
const CLOSE: u64 = 1;
const AROUND: u64 = 2;
const CARD: u64 = 3;
const CANCEL: u64 = 4;
const CONFIRM: u64 = 5;
const AUTHORIZE: u64 = 6;
/// The page is in the low 16 bits.
const PAGE: u64 = 7;
const BACK: u64 = 8;
const NEXT: u64 = 9;
const PERSON: u64 = 10;
const BADGE: u64 = 11;
const BLOCKED_BADGE: u64 = 12;
const MORE: u64 = 13;
const LINK: u64 = 14;
const UP: u64 = 15;
const DOWN: u64 = 16;
const REPORT: u64 = 17;
const BLOCK: u64 = 18;
const DELETE: u64 = 19;
const UNBLOCK: u64 = 20;
const APPEAL: u64 = 21;
const NOTICE_LINK: u64 = 22;

const fn action(what: u64) -> u64 { TAG | what << 24 }
/// On the nth row of a list, and the nth thing of its kind there. Past what fits it does nothing.
fn on_row(what: u64, version: u8, n: usize, sub: usize) -> u64 {
    if n > 255 || sub > 255 { return action(CARD); }
    action(what) | (version as u64) << 16 | (n as u64) << 8 | sub as u64
}
/// `(which, version, row, thing)`.
fn parts(action: u64) -> (u64, u8, usize, usize) { (action >> 24 & 0xff, (action >> 16) as u8, (action >> 8 & 0xff) as usize, (action & 0xff) as usize) }

/// Whether a press is the popup's.
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// Whether this is the first press from the event of that time: gpui calls the top box first.
fn first_of_event(time: f64) -> bool {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.swap(time.to_bits(), Ordering::Relaxed) != time.to_bits()
}

/// Its box's or button's press, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    // The question's buttons are Discord's, which only the left button presses.
    let button = matches!(parts(action).0, CANCEL | CONFIRM | APPEAL);
    if !button && matches!(overlay::pressed_with(), overlay::Button::Right | overlay::Button::Other) { return; }
    if !button && !overlay::event_time().is_none_or(first_of_event) { return; }
    let done = catch_unwind(AssertUnwindSafe(|| unsafe {
        let Some(account) = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app && d.going.is_none() && !d.away).map(|d| d.account) else { return };
        let me = Me::of(account);
        // Pressed itself, so no profile is over it any more.
        let outcome = lock(&DIALOG).as_mut().map_or(Outcome::Nothing, |d| { d.visiting = None; d.press(action, &me) });
        act(outcome, window, app);
    }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

/// Whether the keyboard (`now`) went to a profile opened from the popup.
fn visited(visiting: Option<u64>, now: u64, before: u64, boxes: Option<&Boxes>) -> bool {
    visiting.is_some_and(|was| now as u32 != 0 && now != was && now != before && !boxes.is_some_and(|b| b.ids.contains(&now)))
}

/// Whose keys the monitor takes.
const NAME: &str = "review dialog";

/// A key press in the Discord window `window`. True: it was the popup's.
fn taken(window: isize, input: Input) -> bool {
    let Input::Key { key, repeat } = input else { return false };
    // Asked of Discord's view, so without the lock.
    let composing = overlay::composing();
    let shift = key == Key::Enter && shift_held();
    let mut dialog = lock(&DIALOG);
    let Some(d) = dialog.as_mut().filter(|d| d.going.is_none() && !d.away && d.ns_window == window && window != 0) else { return false };
    let (window, app, over) = (d.window, d.app, d.over);
    // A question over it, or an input method in the middle of a word: Enter and Escape are its.
    if crate::question::is_open_in(window) || composing { return false; }
    let now = word(window + FOCUSED).unwrap_or(0);
    let writing = d.boxes.is_some_and(|b| b.ids[COMMENT] == now);
    // A profile opened from a review has the keyboard. Without one, Discord may still have given the
    // keyboard to something behind the popup (seen when it opens): the keys stay the popup's.
    if visited(d.visiting, now, d.before, d.boxes.as_ref()) { return false; }
    // A held Enter or Escape: not again.
    if repeat && matches!(key, Key::Enter | Key::Escape) && !shift { return true; }
    let outcome = d.key(key, shift, writing);
    drop(dialog);
    match outcome {
        // Drawn again once the text box has had the key: it grows with its lines.
        None => { redraw_soon(window, app, over); false }
        Some(Outcome::Nothing) => true,
        Some(outcome) => { from_queue(window, app, 0, Box::new(move || unsafe { act(outcome, window, app) })); true }
    }
}

// ------------------------------------------------------------------ drawing

/// Whether the root draw of `window` has a popup or a toast to draw.
pub fn draws_in(window: u64) -> bool { shown_in(window, false) }
/// The same over Vinny's settings.
pub fn draws_over_settings(window: u64) -> bool { shown_in(window, true) }
fn shown_in(window: u64, over: bool) -> bool {
    ACTIVE.load(Ordering::Relaxed)
        && (lock(&DIALOG).as_ref().is_some_and(|d| d.window == window && d.over == over && !d.away) || lock(&TOAST).as_ref().is_some_and(|t| t.window == window && t.over == over))
}

/// Draws them over `screen`. True: draw the next frame too (a fade).
///
/// # Safety
/// From the root's or the settings screen's draw of `window`, on Discord's UI thread.
pub unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) -> bool {
    use crate::question::fade_at;
    let ms = |since: Instant| since.elapsed().as_secs_f32() * 1000.0;
    let mut frames = false;
    let open = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app && !d.away).map(|d| (d.account, d.going, d.since, d.reviews.clone(), d.blocks.clone(), d.ask, d.notice.clone(), d.boxes));
    if let Some((account, going, since, reviews, blocks, ask, notice, boxes)) = open {
        let (seen, still) = going.map_or_else(|| fade_at(ms(since), false), |g| fade_at(ms(g), true));
        if going.is_some() && still { gone(); } else {
            frames |= !still;
            let me = Me::of(account);
            if let (Some(reviews), Some(boxes)) = (&reviews, &boxes) {
                // Reading it here also has gpui draw this again when what is typed changes.
                let tall = rows(&ui::field_text(&boxes.comment, app));
                ui::add_div(screen, reviews_card(reviews, &me, boxes, tall, seen, app));
            }
            if let Some(blocks) = &blocks { ui::add_div(screen, blocks_card(blocks, &me, seen, app)); }
            if let Some(ask) = ask { ui::add_div(screen, question(ask, seen)); }
            if let Some(notice) = &notice { ui::add_div(screen, notice_card(notice, seen, app)); }
        }
    }
    let toast = {
        let mut toast = lock(&TOAST);
        let shown = toast.as_ref().filter(|t| t.window == window && t.app == app).map(|t| {
            let going = ms(t.since) >= TOAST_MS;
            let (seen, still) = fade_at(if going { ms(t.since) - TOAST_MS } else { ms(t.since) }, going);
            (t.mood, t.text.clone(), seen, still, going)
        });
        if matches!(shown, Some((.., true, true))) { *toast = None; }
        shown.filter(|s| !(s.3 && s.4))
    };
    if let Some((mood, text, seen, still, _)) = toast { frames |= !still; ui::add_div(screen, toast_pill(mood, &text, seen)); }
    update_active();
    frames
}

// Vencord's "lg" modal, which is Discord's.
const WIDTH: f32 = 800.0;
const INSIDE: f32 = WIDTH - 2.0 - 2.0 * crate::question::PADDING;
/// Room at the window's top and bottom.
const MARGIN: f32 = 40.0;
// A review: Vencord's `paddingLeft: 52px` and `padding-right: 64px`, Discord's cozy avatar.
const LEFT: f32 = 52.0;
const RIGHT: f32 = 64.0;
const FACE: f32 = 40.0;
const COLUMN: f32 = INSIDE - LEFT - RIGHT;
const COMMENT_SIZE: f32 = 15.0;
const COMMENT_LINE: f32 = 18.0;
const BADGE_SIZE: f32 = 22.0;
/// The hover buttons of a review, as a message's toolbar has them.
const TOOL: f32 = 28.0;

const MUTED: Color = Color(0.0, 0.0, 0.6, 1.0);
const LINKED: Color = Color(0.58, 1.0, 0.7, 1.0);
const POSITIVE: Color = Color(0.386, 0.56, 0.45, 1.0);
const DANGER: Color = Color(0.0, 0.7, 0.6, 1.0);
const HOVER: Color = Color(0.0, 0.0, 1.0, 0.06);
const RAISED: Color = Color(0.0, 0.0, 0.1, 1.0);

fn text_colour() -> Color { themed("text-default", crate::question::ink()) }
fn muted() -> Color { themed("text-muted", MUTED) }
fn positive() -> Color { themed("status-positive", POSITIVE) }
fn danger() -> Color { themed("status-danger", DANGER) }

/// The groups a review's parts change with, by row and thing: they must last, so all are made once.
fn group(row: usize, thing: usize) -> Option<&'static str> {
    static NAMES: LazyLock<Vec<String>> = LazyLock::new(|| (0..ROWS * THINGS).map(|i| format!("vinny-review-{i}")).collect());
    (row < ROWS && thing < THINGS).then(|| NAMES[row * THINGS + thing].as_str())
}
/// A page's reviews and a few system ones. A row past these has no hover look.
const ROWS: usize = 64;
/// The row, its two arrows, its three buttons, the blocked badge, then its badges.
const THINGS: usize = 16;

/// A box in the scrolling list that takes presses. It blocks nothing: the review around it stays
/// hovered, with its buttons. Of boxes over each other [`clicked`] takes only the top one's press.
unsafe fn touch(action: u64) -> ui::Div {
    let mut b = ui::div();
    ui::on_press(&mut b, action);
    b
}

/// Text that isn't Vinny's own: moved into Discord's, which frees it.
unsafe fn text(parent: &mut ui::Div, words: &str, set: impl FnOnce(&ui::Style)) {
    let mut line = ui::div();
    set(&ui::style(&mut line));
    ui::add_string(&mut line, string(words));
    ui::add_div(parent, line);
}

unsafe fn gap(parent: &mut ui::Div, width: f32, height: f32) {
    let mut s = ui::div();
    ui::style(&mut s).size(width, height).keep_size();
    ui::add_div(parent, s);
}

/// The words of `group`'s box, over it (or `under` it) while the mouse is on it.
unsafe fn tip(parent: &mut ui::Div, group: &'static str, words: &str, under: bool) {
    let mut over = ui::div();
    let Some(shown) = ui::group_hover_style(&mut over, group) else { return };
    shown.opacity(1.0);
    // Wider than the box on both sides, so the bubble centres over it.
    let style = ui::style(&mut over);
    style.absolute().left(-150.0).right(-150.0).flex_row().justify_center().opacity(0.0);
    if under { style.top(TOOL).padding_top(8.0); } else { style.bottom_fraction(1.0).padding_bottom(8.0); }
    text(&mut over, words, |s| {
        s.padding_sides(8.0, 12.0).radius(8.0).background(themed("background-surface-higher", RAISED)).border(1.0, themed("border-subtle", crate::question::outline()))
            .text_color(text_colour()).text_size(14.0).medium().line_height(18.0);
    });
    ui::add_div(parent, over);
}

/// The dark area around a card.
unsafe fn shade(seen: f32) -> ui::Div {
    let mut shade = overlay::pressable(action(AROUND));
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(crate::question::scrim()).opacity(seen)
        .padding_top(MARGIN + (1.0 - seen) * 2.0 * crate::question::RISE).padding_bottom(MARGIN);
    shade
}

/// A card with its title and cross.
unsafe fn card(width: f32, title: &str) -> ui::Div {
    use crate::question::{outline, PADDING, surface, ink};
    let mut card = overlay::pressable(action(CARD));
    ui::style(&mut card).flex_column().width(width).padding(PADDING).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());
    // Never taller than the room the dark area's padding leaves: the list scrolls.
    if ui::can_scroll() { ui::style(&mut card).max_height_fraction(1.0); }
    let inside = width - 2.0 - 2.0 * PADDING;
    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().size(inside, 28.0).keep_size();
    text(&mut top, title, |s| { s.width(inside - 40.0).bold().text_size(20.0).line_height(28.0).one_line(); });
    let mut cross = overlay::pressable(action(CLOSE));
    ui::style(&mut cross).size(24.0, 24.0).flex_row().center().justify_center().radius(4.0);
    if let Some(over) = ui::hover_style(&mut cross) { over.background(themed("background-modifier-hover", HOVER)); }
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);
    gap(&mut card, 1.0, 16.0);
    card
}

/// `content` in what room the card has left. Another `version` starts at the top.
unsafe fn scrolled(card: &mut ui::Div, names: &[&'static str; 4], version: u8, content: ui::Div) {
    ui::add_div(card, if ui::can_scroll() { ui::scrolling(names[version as usize % 4], content, 48.0) } else { content });
}

unsafe fn reviews_card(r: &Reviews, me: &Me, boxes: &Boxes, tall: u8, seen: f32, app: u64) -> ui::Div {
    const LISTS: [&str; 4] = ["vinny-reviews-0", "vinny-reviews-1", "vinny-reviews-2", "vinny-reviews-3"];
    let count = r.data.as_ref().map_or(0, |d| d.count);
    let title = db::title(&r.subject.name) + &db::title_count(count).unwrap_or_default();
    let mut card = card(WIDTH, &title);
    let own = r.own(me.id);
    let hide_dates = api::shown().is_some_and(|s| s.hide_timestamps);

    let mut list = ui::div();
    ui::style(&mut list).block().width(INSIDE);
    let quiet = |s: &ui::Style| { s.text_size(16.0).line_height(20.0).text_color(muted()).padding_bottom(4.0); };
    // What was there stays while it is asked again.
    match (&r.data, &r.failed) {
        (_, Some(why)) => text(&mut list, why, |s| { quiet(s); s.text_color(danger()); }),
        (None, None) => text(&mut list, "Loading...", quiet),
        (Some(d), None) if d.reviews.is_empty() => text(&mut list, &db::nobody(r.subject.server), |s| { quiet(s); s.bold().italic(); }),
        _ => {}
    }
    let mut first = true;
    for i in (0..r.reviews().len()).filter(|&i| r.reviews()[i].author.discord != me.id) {
        ui::add_div(&mut list, review_row(r, i, me, hide_dates, first && r.failed.is_none(), app));
        first = false;
    }
    scrolled(&mut card, &LISTS, r.version, list);

    let mut foot = ui::div();
    ui::style(&mut foot).flex_column().width(INSIDE).keep_size().padding_top(8.0);
    if let Some(i) = own { ui::add_div(&mut foot, review_row(r, i, me, hide_dates, false, app)); }
    gap(&mut foot, 1.0, 6.0);
    ui::add_div(&mut foot, comment_box(boxes, &db::placeholder(me.logged_in, own.is_some(), &r.subject.name), tall, me.logged_in, r.sending));
    if pages(count) > 1 { ui::add_div(&mut foot, paginator(r.page, pages(count))); }
    ui::add_div(&mut card, foot);
    let mut shade = shade(seen);
    ui::add_div(&mut shade, card);
    shade
}

/// Discord's text area. Logged out, a press anywhere on it asks to log in.
unsafe fn comment_box(boxes: &Boxes, placeholder: &str, tall: u8, logged_in: bool, sending: bool) -> ui::Div {
    let mut place = ui::div();
    ui::style(&mut place).flex_column().width(INSIDE);
    if sending { ui::style(&mut place).opacity(0.5); }
    #[repr(C)]
    struct Area([u64; 0x1b0 / 8]);
    let mut area = f::<unsafe extern "C-unwind" fn(*const ui::Entity) -> Area>(AREA)(&boxes.comment);
    let at = area.0.as_mut_ptr() as *mut u8;
    (at.add(AREA_WORDS) as *mut [u64; 3]).write(string(placeholder));
    at.add(AREA_ROWS).write(1);
    at.add(AREA_ROWS + 1).write(tall);
    ui::add_element(&mut place, f::<unsafe extern "C-unwind" fn(*const Area) -> crate::settings_page::Element>(AREA_ELEMENT)(&area));
    if !logged_in {
        let mut cover = overlay::pressable(action(AUTHORIZE));
        ui::style(&mut cover).cover();
        ui::add_div(&mut place, cover);
    }
    place
}

unsafe fn paginator(page: u64, last: u64) -> ui::Div {
    use crate::question::brand;
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().justify_center().gap(4.0).width(INSIDE).padding_top(12.0);
    let step = |words: &'static str, icon: &'static str, what: u64, on: bool| {
        let mut b = if on { overlay::pressable(action(what)) } else { ui::div() };
        ui::style(&mut b).flex_row().center().gap(4.0).padding_sides(4.0, 8.0).radius(4.0).text_size(14.0).medium().line_height(20.0).text_color(text_colour());
        if on { if let Some(over) = ui::hover_style(&mut b) { over.background(themed("background-modifier-hover", HOVER)); } } else { ui::style(&mut b).opacity(0.5); }
        if what == BACK { ui::add_icon(&mut b, icon, 16.0, text_colour()); }
        ui::add_text(&mut b, words);
        if what == NEXT { ui::add_icon(&mut b, icon, 16.0, text_colour()); }
        b
    };
    ui::add_div(&mut row, step("Back", "icons/ChevronSmallLeft.svg", BACK, page > 1));
    for n in shown_pages(page, last) {
        let mut b = overlay::pressable(action(PAGE) | n & 0xffff);
        ui::style(&mut b).flex_row().center().justify_center().min_height(28.0).padding_sides(0.0, 10.0).radius(14.0).text_size(14.0).medium().text_color(text_colour());
        if n == page { ui::style(&mut b).background(themed("brand-500", brand())).text_color(Color(0.0, 0.0, 1.0, 1.0)); }
        else if let Some(over) = ui::hover_style(&mut b) { over.background(themed("background-modifier-hover", HOVER)); }
        ui::add_string(&mut b, string(&n.to_string()));
        ui::add_div(&mut row, b);
    }
    ui::add_div(&mut row, step("Next", "icons/ChevronSmallRight.svg", NEXT, page < last));
    row
}

/// Someone's picture. Discord's plain one is under it, and shows where theirs doesn't load.
unsafe fn face(parent: &mut ui::Div, author: &Author, size: f32, app: u64) {
    let plain = format!("https://cdn.discordapp.com/embed/avatars/{}.png", (author.discord >> 22) % 6);
    ui::add_round_picture(parent, string(&plain), size, 0.0, app);
    if let Some(address) = author.picture.as_deref().filter(|a| is_link(a)) { ui::add_round_picture(parent, string(address), size, 0.0, app); }
}

/// The nth review of the page. `first`: nothing is over it that its tooltips could be seen on.
unsafe fn review_row(r: &Reviews, n: usize, me: &Me, hide_date: bool, first: bool, app: u64) -> ui::Div {
    let review = &r.reviews()[n];
    let author = &review.author;
    let press = |what: u64, sub: usize| on_row(what, r.version, n, sub);
    let whole_row = group(n, 0);
    let blocked = me.blocked.contains(&author.discord);
    let mut row = ui::div();
    ui::style(&mut row).flex_row().width(INSIDE).padding_sides(8.0, 0.0).radius(8.0);
    if let Some(over) = ui::hover_style(&mut row) { over.background(themed("message-background-hover", HOVER)); }
    if let Some(name) = whole_row { ui::group(&mut row, name); }

    let mut left = ui::div();
    ui::style(&mut left).size(LEFT, FACE).keep_size();
    let mut picture = touch(press(PERSON, 0));
    ui::style(&mut picture).size(FACE, FACE);
    face(&mut picture, author, FACE, app);
    ui::add_div(&mut left, picture);
    ui::add_div(&mut row, left);

    let mut column = ui::div();
    ui::style(&mut column).block().width_kept(COLUMN);
    let mut head = ui::div();
    ui::style(&mut head).flex_row().flex_wrap().center().width(COLUMN).min_height(BADGE_SIZE);
    let mut name = touch(press(PERSON, 0));
    ui::style(&mut name).text_size(14.0).line_height(20.0).medium().text_color(themed("channels-default", text_colour()));
    ui::add_string(&mut name, string(&author.username));
    ui::add_div(&mut head, name);
    if review.kind == Kind::System {
        gap(&mut head, 4.0, 1.0);
        let mut tag = ui::div();
        ui::style(&mut tag).padding_sides(0.0, 5.0).radius(4.0).background(themed("brand-500", crate::question::brand())).text_color(Color(0.0, 0.0, 1.0, 1.0)).text_size(10.0).line_height(15.0).medium();
        ui::add_text(&mut tag, "System");
        ui::add_div(&mut head, tag);
    }
    let badge = |head: &mut ui::Div, thing: usize, action: Option<u64>, words: &str, draw: &dyn Fn(&mut ui::Div)| {
        gap(head, 4.0, 1.0);
        let mut b = match action { Some(a) => touch(a), None => ui::div() };
        ui::style(&mut b).size(BADGE_SIZE, BADGE_SIZE).flex_row().center().justify_center();
        draw(&mut b);
        if let Some(name) = group(n, thing) { ui::group(&mut b, name); tip(&mut b, name, words, first); }
        ui::add_div(head, b);
    };
    if blocked {
        badge(&mut head, 6, Some(press(BLOCKED_BADGE, 0)), "You have blocked this user", &|b| unsafe { ui::add_icon(b, "icons/Deny.svg", 18.0, danger()) });
    }
    for (i, b) in author.badges.iter().enumerate() {
        let link = b.link.as_ref().map(|_| press(BADGE, i));
        badge(&mut head, 7 + i, link, &b.name, &|to| unsafe {
            if is_link(&b.icon) { ui::add_picture(to, string(&b.icon), BADGE_SIZE, 0.0, 0.0, app); }
        });
    }
    if let Some(date) = r.dates.get(n).filter(|d| !hide_date && !d.is_empty()) {
        gap(&mut head, 4.0, 1.0);
        text(&mut head, date, |s| { s.text_size(12.0).line_height(20.0).medium().text_color(muted()); });
    }
    ui::add_div(&mut column, head);
    ui::add_div(&mut column, comment(r, n, app));
    ui::add_div(&mut row, column);
    if review.id == 0 { return row; }

    // The score and the arrows, half-way down at the right.
    let busy = r.voting.contains(&review.id);
    let mut votes = ui::div();
    ui::style(&mut votes).absolute().right(16.0).top(0.0).bottom(0.0).flex_row().center().gap(4.0);
    let colour = match review.score { 1.. => positive(), 0 => muted(), _ => danger() };
    text(&mut votes, &review.score.to_string(), |s| { s.text_size(16.0).line_height(20.0).bold().text_color(colour); });
    let mut arrows = ui::column(0.0);
    for (what, up, thing, icon) in [(UP, true, 1, "icons/ChevronSmallUp.svg"), (DOWN, false, 2, "icons/ChevronSmallDown.svg")] {
        let chosen = review.vote == Some(up);
        let mine = if up { positive() } else { danger() };
        let mut b = if busy { ui::div() } else { touch(press(what, 0)) };
        ui::style(&mut b).size(20.0, 20.0).radius(4.0).flex_row().center().justify_center();
        let colour = if chosen { mine } else { themed("interactive-muted", MUTED) };
        match group(n, thing).filter(|_| !busy) {
            Some(name) => {
                ui::group(&mut b, name);
                if let Some(over) = ui::hover_style(&mut b) { over.background(if chosen { Color(mine.0, mine.1, mine.2, 0.14) } else { themed("background-modifier-hover", HOVER) }); }
                ui::add_icon_hovered(&mut b, icon, 20.0, colour, name, if chosen { mine } else { themed("interactive-hover", text_colour()) });
            }
            None => ui::add_icon(&mut b, icon, 20.0, colour),
        }
        if busy { ui::style(&mut b).opacity(0.65); }
        ui::add_div(&mut arrows, b);
    }
    ui::add_div(&mut votes, arrows);
    ui::add_div(&mut row, votes);

    let buttons = [
        (db::can_report(review, me.id), REPORT, 3, "icons/Flag.svg", "Report Review"),
        (db::can_block(r.subject.id, review, me.id), BLOCK, 4, "icons/Deny.svg", if blocked { "Unblock user" } else { "Block user" }),
        (db::can_delete(r.subject.id, review, me.id, me.admin), DELETE, 5, "icons/Trash.svg", "Delete Review"),
    ];
    let Some(name) = whole_row.filter(|_| buttons.iter().any(|b| b.0)) else { return row };
    let mut bar = ui::div();
    let Some(shown) = ui::group_hover_style(&mut bar, name) else { return row };
    shown.opacity(1.0);
    ui::style(&mut bar).absolute().top(2.0).right(RIGHT + 4.0).flex_row().opacity(0.0).radius(8.0).padding(1.0)
        .background(themed("background-surface-high", RAISED)).border(1.0, themed("border-subtle", crate::question::outline()));
    for (_, what, thing, icon, words) in buttons.into_iter().filter(|b| b.0) {
        let mut b = touch(press(what, 0));
        ui::style(&mut b).size(TOOL, TOOL).radius(6.0).flex_row().center().justify_center();
        if let Some(over) = ui::hover_style(&mut b) { over.background(themed("background-modifier-hover", HOVER)); }
        let colour = if what == DELETE { danger() } else { themed("interactive-normal", text_colour()) };
        ui::add_icon(&mut b, icon, 20.0, colour);
        if let Some(name) = group(n, thing) { ui::group(&mut b, name); tip(&mut b, name, words, first); }
        ui::add_div(&mut bar, b);
    }
    ui::add_div(&mut row, bar);
    row
}

/// What a review says.
unsafe fn comment(r: &Reviews, n: usize, app: u64) -> ui::Div {
    let review = &r.reviews()[n];
    let (shown, more) = cut(&review.comment, r.whole.contains(&review.id));
    let mut whole = ui::div();
    ui::style(&mut whole).block().width(COLUMN).padding_top(1.0).padding_bottom(8.0).text_size(COMMENT_SIZE).line_height(COMMENT_LINE).text_color(text_colour());
    prose(&mut whole, &shown, COLUMN, |sub| on_row(LINK, r.version, n, sub), app);
    if more {
        // In a row, so that only the words take the press.
        let mut row = ui::div();
        ui::style(&mut row).flex_row();
        let mut b = touch(on_row(MORE, r.version, n, 0));
        ui::style(&mut b).text_color(themed("text-link", LINKED));
        if let Some(over) = ui::hover_style(&mut b) { over.underline(1.0); }
        ui::add_text(&mut b, "Read more");
        ui::add_div(&mut row, b);
        ui::add_div(&mut whole, row);
    }
    whole
}

/// Text with its markdown, in lines `width` wide. `press`: the action of its nth address.
unsafe fn prose(whole: &mut ui::Div, words: &str, width: f32, press: impl Fn(usize) -> u64, app: u64) {
    let mut link = 0;
    for line in said(words).lines {
        match line.as_slice() {
            [] => gap(whole, 1.0, COMMENT_LINE),
            // The usual one: Discord wraps it.
            [Piece { look, what: What::Text(words) }] if *look == Look::default() => text(whole, words, |s| { s.width(width); }),
            line => {
                let mut row = ui::div();
                ui::style(&mut row).flex_row().flex_wrap().center().width(width);
                for piece in line { draw_piece(&mut row, piece, &mut link, &press, app); }
                ui::add_div(whole, row);
            }
        }
    }
}

/// A piece of a formatted line, word by word so that the row can wrap.
unsafe fn draw_piece(row: &mut ui::Div, piece: &Piece, link: &mut usize, press: impl Fn(usize) -> u64, app: u64) {
    let (words_of, linked) = match &piece.what {
        What::Text(t) => (t, None),
        What::Link(t) => { *link += 1; (t, Some(press(*link - 1))) }
        What::Emoji(id) => {
            let address = format!("https://cdn.discordapp.com/emojis/{id}.webp?size=48");
            let mut place = ui::div();
            ui::style(&mut place).size(BADGE_SIZE, BADGE_SIZE);
            ui::add_picture(&mut place, string(&address), BADGE_SIZE, 0.0, 0.0, app);
            return ui::add_div(row, place);
        }
    };
    for word in words(words_of) {
        let mut b = match linked { Some(a) => touch(a), None => ui::div() };
        let s = ui::style(&mut b);
        if linked.is_some() { s.text_color(themed("text-link", LINKED)); }
        if piece.look.bold { s.bold(); }
        if piece.look.italic { s.italic(); }
        if piece.look.underline { s.underline(1.0); }
        if piece.look.strike { s.struck(1.0); }
        if piece.look.code { s.background(themed("background-code", HOVER)).text_size(13.0); }
        if linked.is_some() && let Some(over) = ui::hover_style(&mut b) { over.underline(1.0); }
        ui::add_string(&mut b, string(word));
        ui::add_div(row, b);
    }
}

unsafe fn blocks_card(blocks: &Blocks, me: &Me, seen: f32, app: u64) -> ui::Div {
    const LISTS: [&str; 4] = ["vinny-review-blocks"; 4];
    // Vencord's 2em, 0.5em and 0.75em.
    const FACE: f32 = 32.0;
    let inside = crate::question::WIDTH - 2.0 - 2.0 * crate::question::PADDING;
    let mut card = card(crate::question::WIDTH, "Blocked Users");
    let mut list = ui::div();
    ui::style(&mut list).block().width(inside);
    let words = |list: &mut ui::Div, words: &str| text(list, words, |s| { s.text_size(16.0).line_height(20.0).text_color(text_colour()); });
    match &blocks.list {
        _ if !me.logged_in => words(&mut list, db::BLOCKED_LOGGED_OUT),
        None => words(&mut list, "Loading..."),
        Some(Err(e)) => words(&mut list, &format!("Failed to fetch blocks: {e}")),
        Some(Ok(l)) if l.is_empty() => words(&mut list, db::NO_BLOCKED),
        Some(Ok(l)) => for (n, who) in l.iter().enumerate() {
            if n > 0 { gap(&mut list, 1.0, 12.0); }
            let mut row = ui::div();
            ui::style(&mut row).flex_row().center().gap(8.0).size(inside, FACE);
            let mut picture = ui::div();
            ui::style(&mut picture).size(FACE, FACE).keep_size();
            face(&mut picture, who, FACE, app);
            ui::add_div(&mut row, picture);
            text(&mut row, &who.username, |s| { s.width(inside - FACE - 28.0 - 16.0).text_size(16.0).line_height(20.0).text_color(text_colour()).one_line(); });
            let mut b = if blocks.busy { ui::div() } else { touch(on_row(UNBLOCK, blocks.version, n, 0)) };
            ui::style(&mut b).size(28.0, 28.0).radius(4.0).flex_row().center().justify_center();
            if blocks.busy { ui::style(&mut b).opacity(0.65); }
            ui::add_icon(&mut b, "icons/Deny.svg", 20.0, danger());
            // At the card's edge, where a tooltip in the middle would be cut off: to its left.
            if let Some(name) = group(n, 0) { ui::group(&mut b, name); beside(&mut b, name, "Unblock user"); }
            ui::add_div(&mut row, b);
            ui::add_div(&mut list, row);
        },
    }
    scrolled(&mut card, &LISTS, 0, list);
    let mut shade = shade(seen);
    ui::add_div(&mut shade, card);
    shade
}

/// A tooltip to the left of `group`'s box.
unsafe fn beside(parent: &mut ui::Div, group: &'static str, words: &str) {
    let mut over = ui::div();
    let Some(shown) = ui::group_hover_style(&mut over, group) else { return };
    shown.opacity(1.0);
    ui::style(&mut over).absolute().right(32.0).top(0.0).bottom(0.0).flex_row().center().opacity(0.0);
    text(&mut over, words, |s| {
        s.padding_sides(4.0, 8.0).radius(8.0).background(themed("background-surface-higher", RAISED)).border(1.0, themed("border-subtle", crate::question::outline()))
            .text_color(text_colour()).text_size(14.0).medium().line_height(18.0).keep_size();
    });
    ui::add_div(parent, over);
}

/// "Are you sure?"
unsafe fn question(ask: Ask, seen: f32) -> ui::Div {
    let (words, confirm) = ask.words();
    let mut card = card(crate::question::WIDTH, "Are you sure?");
    crate::question::line(&mut card, words, |s| { s.width(crate::question::WIDTH - 2.0 - 2.0 * crate::question::PADDING).text_size(16.0).line_height(20.0); });
    let buttons = [ui::secondary(ui::button("vinny-review-cancel", "Nevermind", action(CANCEL))), ui::danger(ui::button("vinny-review-confirm", confirm, action(CONFIRM)))];
    ui::add_div(&mut card, side_by_side(buttons));
    let mut shade = shade(seen);
    ui::add_div(&mut shade, card);
    shade
}

/// What ReviewDB tells you.
unsafe fn notice_card(notice: &Notice, seen: f32, app: u64) -> ui::Div {
    const LISTS: [&str; 4] = ["vinny-review-notice"; 4];
    let inside = crate::question::WIDTH - 2.0 - 2.0 * crate::question::PADDING;
    let mut card = card(crate::question::WIDTH, &notice.title);
    let mut body = ui::div();
    ui::style(&mut body).block().width(inside).text_size(16.0).line_height(20.0).text_color(text_colour());
    prose(&mut body, &notice.content, inside, |sub| on_row(NOTICE_LINK, 0, 0, sub), app);
    scrolled(&mut card, &LISTS, 0, body);
    let close = |words: &'static str| ui::button("vinny-review-notice-ok", words, action(CANCEL));
    if notice.ban {
        ui::add_div(&mut card, side_by_side([ui::secondary(ui::button("vinny-review-appeal", "Appeal", action(APPEAL))), close("Ok")]));
    } else {
        let mut one = ui::div();
        ui::style(&mut one).flex_column().width(inside).padding_top(24.0).keep_size();
        ui::add_button(&mut one, close("OK"));
        ui::add_div(&mut card, one);
    }
    let mut shade = shade(seen);
    ui::add_div(&mut shade, card);
    shade
}

unsafe fn side_by_side(buttons: [ui::Button; 2]) -> ui::Div {
    let mut row = ui::div();
    ui::style(&mut row).flex_row().gap(8.0).padding_top(24.0).keep_size();
    for button in buttons {
        let mut half = ui::div();
        ui::style(&mut half).width(crate::question::HALF).flex_column();
        ui::add_button(&mut half, button);
        ui::add_div(&mut row, half);
    }
    row
}

/// Vencord's toast, at the bottom of the window.
unsafe fn toast_pill(mood: Mood, words: &str, seen: f32) -> ui::Div {
    let mut over = ui::div();
    ui::style(&mut over).absolute().left(0.0).right(0.0).bottom(24.0).flex_row().justify_center().opacity(seen);
    let mut pill = ui::div();
    ui::style(&mut pill).flex_row().center().gap(8.0).padding_sides(10.0, 14.0).radius(8.0).border(1.0, crate::question::outline())
        .background(themed("background-surface-highest", Color(0.0, 0.0, 0.12, 1.0))).text_color(text_colour()).text_size(14.0).medium();
    match mood {
        Mood::Good => ui::add_icon(&mut pill, "icons/CircleCheck.svg", 20.0, positive()),
        Mood::Bad => ui::add_icon(&mut pill, "icons/CircleX.svg", 20.0, danger()),
        Mood::Plain => {}
    }
    ui::add_string(&mut pill, string(words));
    ui::add_div(&mut over, pill);
    over
}

// ------------------------------------------------------------------ install

/// Finds what the popups call, if this is the build Vinny knows. It hooks nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::question::can_ask() { return Err("Vinny can't draw over the window on this build".into()); }
    crate::message_row::prepare(m, slide, &ALL)?;
    READY.store(true, Ordering::Relaxed);
    api::on_change(changed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u64 = 7;
    const THEM: u64 = 8;

    fn me(logged_in: bool) -> Me { Me { id: ME, logged_in, admin: false, blocked: vec![] } }
    fn review(id: i64, by: u64) -> Review {
        Review { id, comment: "hi".into(), score: 3, timestamp: 0, kind: Kind::User, author: Author { discord: by, username: "a".into(), picture: None, badges: vec![] }, vote: None }
    }
    fn page(reviews: Vec<Review>, count: u64) -> Page { Page { reviews, count, ..Default::default() } }
    /// The popup on the profile `of`, with these reviews.
    fn dialog(of: u64, reviews: Vec<Review>) -> Dialog {
        let mut r = Reviews::new(Subject { id: of, name: "a".into(), server: false });
        let (turn, _) = r.ask();
        assert!(r.arrived(turn, Ok(page(reviews, 120))));
        Dialog { window: 1, app: 2, ns_window: 3, over: false, serial: 1, account: ME, session: None, reviews: Some(r), blocks: None, ask: None, notice: None, away: false, boxes: None, before: 0, visiting: None, since: Instant::now(), going: None }
    }
    fn on(d: &Dialog, what: u64, n: usize, sub: usize) -> u64 { on_row(what, d.reviews.as_ref().unwrap().version, n, sub) }
    fn text(look: Look, t: &str) -> Piece { Piece { look, what: What::Text(t.into()) } }
    fn is(got: Outcome, want: Outcome) { assert!(got == want, "another outcome") }

    #[test]
    fn one_event_presses_one_box() {
        assert!(first_of_event(1.5));
        assert!(!first_of_event(1.5));
        assert!(first_of_event(2.0));
    }

    #[test]
    fn its_presses_are_its_own_and_fit() {
        for a in [action(CLOSE), action(NOTICE_LINK), on_row(UNBLOCK, 255, 255, 255), action(PAGE) | 0xffff] {
            assert!(owns(a));
            assert!(!crate::question::owns(a) && !crate::drive_upload::owns(a) && !crate::timestamp_picker::owns(a) && !crate::translate_dialog::owns(a) && !crate::server_list::owns(a));
            assert!(!crate::who_reacted::owns(a) && !crate::hidden_page::owns(a) && !crate::category_dialog::owns(a) && !crate::pin_dms::owns(a));
        }
        for a in [0, 4, crate::composer::SILENT_TOGGLE, 0x5155_4553_0000_0001, 0x4341_5445_0001_0000, 1 << 56] { assert!(!owns(a)); }
        assert_eq!(parts(on_row(DELETE, 200, 51, 9)), (DELETE, 200, 51, 9));
        assert_eq!(on_row(DELETE, 1, 256, 0), action(CARD), "never another row's");
    }

    #[test]
    fn long_comments_are_cut_at_characters() {
        let exact = "é".repeat(SHORT);
        assert_eq!(cut(&exact, false), (exact.clone(), false));
        let long = exact.clone() + "x";
        assert_eq!(cut(&long, false), (exact + "...", true));
        assert_eq!(cut(&long, true), (long.clone(), false));
    }

    #[test]
    fn markdown_is_read() {
        let (plain, bold, italic) = (Look::default(), Look { bold: true, ..Look::default() }, Look { italic: true, ..Look::default() });
        assert_eq!(pieces("a **b** *c* _d_"), [text(plain, "a "), text(bold, "b"), text(plain, " "), text(italic, "c"), text(plain, " "), text(italic, "d")]);
        assert_eq!(pieces("***x***"), [text(Look { bold: true, italic: true, ..plain }, "x")]);
        assert_eq!(pieces("__u__~~s~~`*c*`"), [text(Look { underline: true, ..plain }, "u"), text(Look { strike: true, ..plain }, "s"), text(Look { code: true, ..plain }, "*c*")]);
        for same in ["snake_case_name", "2 * 3 * 4", "**", "****", "a ~ b", "`", "<", "<@1>", "http://", "é*"] { assert_eq!(pieces(same), [text(plain, same)], "{same}"); }
        assert_eq!(pieces("\\*a\\*"), [text(plain, "*a*")]);
        assert_eq!(pieces("<:hi:12><a:x:3>"), [Piece { look: plain, what: What::Emoji(12) }, Piece { look: plain, what: What::Emoji(3) }]);
        let link = |t: &str| Piece { look: plain, what: What::Link(t.into()) };
        assert_eq!(pieces("see https://a.b/c_d_e."), [text(plain, "see "), link("https://a.b/c_d_e"), text(plain, ".")]);
        assert_eq!(pieces("(<https://a.b>)"), [text(plain, "("), link("https://a.b"), text(plain, ")")]);
        // Nothing a stranger writes may stop Vinny.
        for odd in ["*".repeat(3000), "**a".repeat(1000), "\\".into(), "*é*é*".into(), "_\\é_".into(), "`".repeat(999), "<a:é:1>".into(), "~~~~~".into(), "*a\\".into()] { pieces(&odd); said(&odd); }
    }

    #[test]
    fn a_comment_has_its_lines_and_addresses() {
        let s = said("**a\nb**\n\nhttps://x.y https://z.w");
        assert_eq!(s.lines.len(), 4);
        assert!(s.lines[1] == [text(Look { bold: true, ..Look::default() }, "b")] && s.lines[2].is_empty());
        assert_eq!(s.links, ["https://x.y", "https://z.w"]);
        assert_eq!(words("ab  c"), ["ab ", " ", "c"]);
        assert_eq!(words(&"é".repeat(90)).iter().map(|w| w.chars().count()).collect::<Vec<_>>(), [40, 40, 10]);
    }

    #[test]
    fn only_web_addresses_open() {
        assert!(is_link("https://a.b/c") && is_link("http://a.b"));
        for bad in ["file:///etc/passwd", "javascript:1", "https://", "https:// a", "https://a b", "-a Calculator", "/bin/ls"] { assert!(!is_link(bad), "{bad}"); }
    }

    #[test]
    fn five_pages_are_shown() {
        assert_eq!((pages(0), pages(1), pages(50), pages(51)), (0, 1, 1, 2));
        for (page, last, want) in [(1, 1, 1..=1), (1, 9, 1..=5), (3, 9, 1..=5), (5, 9, 3..=7), (9, 9, 5..=9), (2, 3, 1..=3), (4, 2, 1..=2)] { assert_eq!(shown_pages(page, last), want, "{page} of {last}"); }
        let mut d = dialog(THEM, vec![]);
        is(d.press(action(BACK), &me(true)), Outcome::Nothing);
        is(d.press(action(PAGE) | 4, &me(true)), Outcome::Nothing);
        is(d.press(action(PAGE) | 3, &me(true)), Outcome::Fetch);
        is(d.press(action(NEXT), &me(true)), Outcome::Nothing);
        is(d.press(action(BACK), &me(true)), Outcome::Fetch);
        assert!(d.reviews.unwrap().ask().1 == Call::Reviews { of: THEM, page: 2 });
    }

    #[test]
    fn only_the_last_answer_is_taken() {
        let mut r = Reviews::new(Subject { id: THEM, name: "a".into(), server: false });
        let (old, _) = r.ask();
        let (new, _) = r.ask();
        assert!(!r.arrived(old, Ok(page(vec![review(1, THEM)], 1))) && r.data.is_none(), "another page's");
        assert!(r.arrived(new, Ok(page(vec![review(2, THEM)], 1))));
        assert_eq!(r.dates.len(), 1);
        let version = r.version;
        let (again, _) = r.ask();
        assert!(r.arrived(again, Err("no".into())));
        assert!(r.reviews().len() == 1 && r.failed.is_some() && r.version == version, "what was there stays");
        r.ask();
        assert!(r.failed.is_none());
    }

    #[test]
    fn a_vote_is_sent_once_and_counted_when_taken() {
        let mut d = dialog(THEM, vec![review(1, 9), review(2, ME)]);
        let up = on(&d, UP, 0, 0);
        is(d.press(up, &me(false)), Outcome::Authorize(Mood::Bad, db::AUTHORIZE_TO_VOTE));
        is(d.press(on(&d, UP, 1, 0), &me(true)), Outcome::Toast(Mood::Bad, db::OWN_VOTE));
        is(d.press(up, &me(true)), Outcome::Vote { review: 1, up: Some(true) });
        is(d.press(up, &me(true)), Outcome::Nothing);
        let call = Call::Vote { review: 1, up: Some(true) };
        assert!(!d.answered(&call, false));
        let now = |d: &Dialog| { let r = &d.reviews.as_ref().unwrap().reviews()[0]; (r.vote, r.score) };
        assert_eq!(now(&d), (None, 3), "refused");
        d.press(up, &me(true));
        d.answered(&call, true);
        assert_eq!(now(&d), (Some(true), 4));
        d.answered(&call, true);
        assert_eq!(now(&d), (Some(true), 4), "a list fetched meanwhile has it already");
        is(d.press(on(&d, DOWN, 0, 0), &me(true)), Outcome::Vote { review: 1, up: Some(false) });
        d.answered(&Call::Vote { review: 1, up: Some(false) }, true);
        assert_eq!(now(&d), (Some(false), 2));
        is(d.press(on(&d, DOWN, 0, 0), &me(true)), Outcome::Vote { review: 1, up: None });
        d.answered(&Call::Vote { review: 1, up: None }, true);
        assert_eq!(now(&d), (None, 3));
    }

    #[test]
    fn delete_report_and_block_ask_first() {
        let mut d = dialog(ME, vec![review(1, THEM)]);
        is(d.press(on(&d, DELETE, 0, 0), &me(false)), Outcome::Toast(Mood::Bad, db::NOT_LOGGED_IN));
        for (what, ask, call) in [(DELETE, Ask::Delete(1), Call::Delete { review: 1 }), (REPORT, Ask::Report(1), Call::Report { review: 1 }), (BLOCK, Ask::Block(THEM), Call::Block { user: THEM, on: true })] {
            is(d.press(on(&d, what, 0, 0), &me(true)), Outcome::Redraw);
            assert_eq!(d.ask, Some(ask));
            is(d.press(on(&d, UP, 0, 0), &me(true)), Outcome::Nothing);
            is(d.press(action(CANCEL), &me(true)), Outcome::Redraw);
            is(d.press(action(CONFIRM), &me(true)), Outcome::Nothing);
            d.press(on(&d, what, 0, 0), &me(true));
            is(d.press(action(CONFIRM), &me(true)), Outcome::Call(call));
            is(d.press(action(CONFIRM), &me(true)), Outcome::Nothing);
        }
        let blocked = Me { blocked: vec![THEM], ..me(true) };
        is(d.press(on(&d, BLOCK, 0, 0), &blocked), Outcome::Call(Call::Block { user: THEM, on: false }));
        let mut theirs = dialog(THEM, vec![review(1, 9)]);
        is(theirs.press(on(&theirs, DELETE, 0, 0), &me(true)), Outcome::Nothing);
        is(theirs.press(on(&theirs, BLOCK, 0, 0), &me(true)), Outcome::Nothing);
    }

    #[test]
    fn a_press_on_an_older_list_does_nothing() {
        let mut d = dialog(ME, vec![review(1, THEM)]);
        let old = on(&d, DELETE, 0, 0);
        let r = d.reviews.as_mut().unwrap();
        let (turn, _) = r.ask();
        r.arrived(turn, Ok(page(vec![review(2, THEM)], 1)));
        is(d.press(old, &me(true)), Outcome::Nothing);
        assert!(d.ask.is_none());
    }

    #[test]
    fn a_review_is_sent_once() {
        let mut d = dialog(THEM, vec![]);
        is(d.send(" \n".into(), &me(true)), Outcome::Nothing);
        is(d.send("hi".into(), &me(false)), Outcome::Authorize(Mood::Bad, db::AUTHORIZE_TO_ADD));
        let call = Call::Write { of: THEM, comment: "hi ".into() };
        is(d.send("hi ".into(), &me(true)), Outcome::Call(call.clone()));
        is(d.send("hi ".into(), &me(true)), Outcome::Nothing);
        assert!(!d.answered(&call, false), "refused: nothing to fetch, and it can be sent again");
        is(d.send("hi ".into(), &me(true)), Outcome::Call(call.clone()));
        assert!(d.answered(&call, true));
    }

    #[test]
    fn what_is_on_top_closes_first() {
        let mut d = dialog(ME, vec![review(1, THEM)]);
        (d.blocks, d.ask, d.notice) = (Some(Blocks::default()), Some(Ask::Delete(1)), Some(Notice { id: 1, title: "t".into(), content: "https://a.b".into(), ban: true }));
        is(d.press(action(UNBLOCK), &me(true)), Outcome::Nothing);
        is(d.press(on_row(NOTICE_LINK, 0, 0, 0), &me(true)), Outcome::Open("https://a.b".into()));
        is(d.press(action(APPEAL), &me(true)), Outcome::Appeal);
        for _ in 0..3 { is(d.key(Key::Escape, false, true).unwrap(), Outcome::Redraw); }
        assert!(d.notice.is_none() && d.ask.is_none() && d.blocks.is_none());
        is(d.key(Key::Escape, false, true).unwrap(), Outcome::Close);
        is(d.press(action(AROUND), &me(true)), Outcome::Close);
        is(d.press(action(CARD), &me(true)), Outcome::Nothing);
        (d.reviews, d.notice) = (None, Some(Notice { id: 1, title: "t".into(), content: "c".into(), ban: false }));
        is(d.press(action(CANCEL), &me(true)), Outcome::Close);
        assert!(d.notice.is_some(), "still there while it fades");
    }

    #[test]
    fn keys_go_to_the_text_box_while_it_is_used() {
        let mut d = dialog(THEM, vec![]);
        assert!(d.key(Key::Char('a'), false, true).is_none() && d.key(Key::Edit(None), false, true).is_none());
        is(d.key(Key::Char('a'), false, false).unwrap(), Outcome::Nothing);
        is(d.key(Key::Enter, false, false).unwrap(), Outcome::Nothing);
        is(d.key(Key::Enter, false, true).unwrap(), Outcome::Send);
        is(d.key(Key::Enter, true, true).unwrap(), Outcome::NewLine);
        d.ask = Some(Ask::Delete(1));
        is(d.key(Key::Enter, false, true).unwrap(), Outcome::Nothing);
        assert_eq!((rows(""), rows("a\nb"), rows(&"a".repeat(91)), rows(&"\n".repeat(50))), (1, 2, 2, 6));
    }

    #[test]
    fn unblocking_takes_the_row_away() {
        let mut d = dialog(ME, vec![]);
        let list = vec![review(1, 8).author, review(1, 9).author];
        d.blocks = Some(Blocks { list: Some(Ok(list)), version: 4, busy: false });
        let call = Call::Block { user: 9, on: false };
        is(d.press(on_row(UNBLOCK, 4, 1, 0), &me(true)), Outcome::Call(call.clone()));
        is(d.press(on_row(UNBLOCK, 4, 0, 0), &me(true)), Outcome::Nothing);
        d.answered(&call, false);
        let left = |d: &Dialog| d.blocks.as_ref().unwrap().list.as_ref().unwrap().as_ref().map_or(0, |l| l.len());
        assert_eq!(left(&d), 2);
        d.answered(&call, true);
        assert_eq!(left(&d), 1);
        is(d.press(on_row(UNBLOCK, 4, 0, 0), &me(true)), Outcome::Nothing);
    }

    #[test]
    fn the_settings_have_their_five_buttons() {
        for key in [db::AUTHORIZE, db::MANAGE_BLOCKED, db::SUPPORT, db::WEBSITE, db::SERVER] { assert!(settings_button(key).is_some()); }
        assert!(settings_button("notifyReviews").is_none());
        for url in [db::SUPPORT_URL, db::WEBSITE_URL, db::APPEAL_URL] { assert!(is_link(url) && !url.contains("token")); }
        assert!(date(1_700_000_000).contains("2023") || !date(1_700_000_000).is_empty());
    }

    #[test]
    fn only_a_profile_opened_from_it_takes_its_keys() {
        assert!(!visited(None, 9, 5, None), "Discord moved the keyboard behind it: Escape still closes it");
        assert!(visited(Some(7), 9, 5, None));
        assert!(!visited(Some(7), 7, 5, None) && !visited(Some(7), 5, 5, None) && !visited(Some(7), 0, 5, None), "the profile is gone");
    }

    /// `cargo test -p vinny-loader -- --ignored review`: the guards against the frozen copy of
    /// stable 2.0.102170, and that the icons are in it.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in ALL { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for icon in include_str!("review_dialog.rs").split('"').filter(|s| s.starts_with("icons/") && s.ends_with(".svg")) {
            assert!(file.windows(icon.len()).any(|w| w == icon.as_bytes()), "{icon}");
        }
    }
}
