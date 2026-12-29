//! Who is typing, at the end of a channel's row in a server's channel list (Vencord's
//! TypingIndicator): up to three pictures, "+2", and Discord's own three dots.
//!
//! Research: `vault/Research/Name Plugins - Typing.md`.
//!
//! **Who types** comes from Discord's own events: TYPING_START brings the person with their names
//! and pictures. An entry ends 10 seconds later or with the person's message, as in Discord.
//!
//! **Drawing**, stable 2.0.102170 [V]: `+0x2c80cc4` draws the row of a text channel or a thread out
//! of Discord's nodes. Its last step on the row's box, after the name, the badge and the buttons,
//! is `+0x2c917d0 (box, &bool, &channel) -> box`, called from nowhere else. Vinny replaces that
//! one: Discord's runs, then the box gets one more child, which draws itself (as the eye of
//! `hidden_channels.rs`) with gpui's boxes. Every row gets it, also while the plugin is off:
//! Discord keeps a finished row until something of its channel changes, and drawing the window
//! again draws the child again but doesn't make the row again. The dots are Discord's (`+0x962b938` makes them), so
//! they move only while they are drawn, and NoTypingAnimation holds them still too.
//!
//! The list is drawn again only when somebody starts or stops in a channel whose row was drawn.
//! Nothing here asks Discord's servers for anything but the pictures Discord shows.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use vinny_hook::inline::safe_read;

use crate::composer::themed;
use crate::emoji_facts::Location;
use crate::hidden_channels::{own_child, ADD_CHILD, ASK_CHILD, DROP_STYLE, IN_NODE, NO_STYLE, NO_TELL, NO_WATCH, TEXT_ROW};
use crate::message_row::{self as row, f, Range};
use crate::settings_page::Element;
use crate::translation_row::{string, STRING};
use crate::ui;
use crate::who_reacted::{open_profile, NAME_END, PROFILE, SESSION_ACCOUNT, SESSION_CLIENT};

/// `(box, &bool, &channel) -> box`: the last step on a row's box. Replaced.
const ROW_END: Range = (0x2c917d0, 0x2c9183c, 0x62b92b2cad2703c3);
/// `(&id moved in, &colour) -> the dots`, before they are an element.
const DOTS_NEW: Range = (0x962b938, 0x962b9e8, 0x81edba719d65f86f);
/// `(&the dots moved in, &place in the source) -> element`.
const DOTS_ELEMENT: Range = (0x99c0400, 0x99c0490, 0x9fe566f595929727);
/// Draw them. Relied on: what the numbers in them mean.
const DOTS_DRAWN: Range = (0x99ff418, 0x99ff68c, 0xd88b55b05e1f66a5);
const DOT_DRAWN: Range = (0x9d28d68, 0x9d28edc, 0xd8d2869036bac4c5);
/// `() -> the texts in Discord's language`, counted once more.
const TEXTS: Range = (0xa19e2f0, 0xa19e43c, 0x0008a71431a631de);
/// `(&texts, key, its length) -> text or none`, with its placeholders.
const TEXT_OF: Range = (0xa1f8504, 0xa1f8aa0, 0xd8e2d9a830bfc3fe);
/// Relied on: calls the first, passes `+0x10` of it on, and lets go of it.
const TEXT_USED: Range = (0xa19c0d4, 0xa19c6c0, 0x40a9764f44c3ecde);
/// `(window, app) -> the window's session`.
const IN_WINDOW: Range = (0x95a0d48, 0x95a0e18, 0xccb03148d529fef4);
const GUARDS: [Range; 21] = [ROW_END, TEXT_ROW, DOTS_NEW, DOTS_ELEMENT, DOTS_DRAWN, DOT_DRAWN, TEXTS, TEXT_OF, TEXT_USED, IN_WINDOW, NAME_END, PROFILE, STRING,
    IN_NODE, ADD_CHILD, ASK_CHILD, DROP_STYLE, NO_STYLE, NO_WATCH, NO_TELL, LOOKS_MUTED];
/// `(type, muted, selected) -> bool`. Relied on: the row passes it these two.
const LOOKS_MUTED: Range = (0x5674484, 0x56744b0, 0x94777a2fcd19e352);

/// In a text row: whether the channel (or thread) itself is muted, and whether it is the selected one.
const ROW_MUTED: u64 = 0x104;
const ROW_SELECTED: u64 = 0x106;
/// In the texts: what [`TEXT_OF`] takes.
const TEXTS_IN: u64 = 0x10;
/// What [`TEXT_OF`] answers for a text that isn't there; and for one that isn't the caller's to free.
const NO_TEXT: u64 = u64::MAX - 1;
const LENT: u64 = u64::MAX;
/// The dots as [`DOTS_NEW`] makes them: words; which one is the space between them and how wide a
/// dot is (in points, two halves).
const DOTS_WORDS: usize = 10;
const DOTS_GAP: usize = 0x40;
const DOTS_WIDE: usize = 0x44;

/// Discord's own time without another TYPING_START.
const LASTS: Duration = Duration::from_secs(10);
/// Vencord: at most three pictures of 16, 6 between the parts, dots with a radius of 3, 20 high.
const MOST: usize = 3;
const PICTURE_SIZE: f32 = 16.0;
/// How far each of Discord's pictures of that size lies on the next.
const OVERLAP: f32 = 3.0;
const APART: f32 = 6.0;
const DOT: f32 = 6.0;
const HIGH: f32 = 20.0;
/// The tooltip: it ends where the indicator does, or the list's edge would cut it. A long one gets
/// this width and wraps.
const TIP_WIDE: f32 = 200.0;
const TIP_LONG: usize = 26;
const WHITE: ui::Color = ui::Color(0.0, 0.0, 0.9, 1.0);
const GROUP: &str = "vinny-typing";

/// What the plugin asks for: [`set`].
pub const ON: u8 = 1;
/// Not for the channel you are in.
pub const ELSEWHERE: u8 = 1 << 1;
/// For muted channels, ignored and blocked people too.
pub const MUTED: u8 = 1 << 2;
pub const IGNORED: u8 = 1 << 3;
pub const BLOCKED: u8 = 1 << 4;
pub const AVATARS: u8 = 1 << 5;
pub const DOTS: u8 = 1 << 6;

static WANTED: AtomicU8 = AtomicU8::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Discord's App, from the last indicator drawn.
static APP: AtomicU64 = AtomicU64::new(0);
static HERE: Location = Location::of(b"vinny/typing_list.rs\0");

/// `server` 0: in a direct message or a group, where the event has neither name nor picture.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Typer { pub user: u64, pub server: u64, pub name: String, pub picture: String, pub until: Instant }

struct State {
    /// By account and channel, the first to start first.
    typers: Option<HashMap<(u64, u64), Vec<Typer>>>,
    /// The channels whose rows could show somebody and were drawn since the last [`redraw`].
    drawn: Option<HashSet<u64>>,
    /// [`tick`] is on its way.
    ticking: bool,
}
static STATE: Mutex<State> = Mutex::new(State { typers: None, drawn: None, ticking: false });
/// Whether anybody types anywhere: what most rows ask.
static ANYBODY: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, State> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }

impl State {
    fn came(&mut self, account: u64, channel: u64, who: Typer) -> bool {
        let all = self.typers.get_or_insert_default().entry((account, channel)).or_default();
        let new = match all.iter_mut().find(|t| t.user == who.user) {
            Some(t) => {
                let same = (&t.name, &t.picture) == (&who.name, &who.picture);
                *t = who;
                !same
            }
            None => { all.push(who); true }
        };
        new && self.is_drawn(channel)
    }

    fn left(&mut self, account: u64, channel: u64, user: u64) -> bool {
        self.keep(|at, t| *at != (account, channel) || t.user != user)
    }

    /// Lets go of whoever `keep` says no to. True if a drawn row changes.
    fn keep(&mut self, keep: impl Fn(&(u64, u64), &Typer) -> bool) -> bool {
        let mut changed = vec![];
        self.typers.get_or_insert_default().retain(|at, all| {
            let before = all.len();
            all.retain(|t| keep(at, t));
            if all.len() != before { changed.push(at.1); }
            !all.is_empty()
        });
        changed.into_iter().any(|c| self.is_drawn(c))
    }

    fn is_drawn(&self, channel: u64) -> bool { self.drawn.as_ref().is_some_and(|d| d.contains(&channel)) }
    fn next(&self) -> Option<Instant> { self.typers.iter().flat_map(|t| t.values().flatten()).map(|t| t.until).min() }
    fn anybody(&self) -> bool { self.typers.as_ref().is_some_and(|t| !t.is_empty()) }
}

/// The plugin was switched on or off, or one of its settings changed. Any thread.
pub fn set(what: u8, on: bool) {
    let before = if on { WANTED.fetch_or(what, Ordering::Relaxed) } else { WANTED.fetch_and(!what, Ordering::Relaxed) };
    if (before & what != 0) == on { return; }
    redraw();
}

fn wanted() -> Option<u8> {
    let bits = WANTED.load(Ordering::Relaxed);
    (bits & ON != 0 && HOOKED.load(Ordering::Relaxed)).then_some(bits)
}

/// Draws the list again, once.
fn redraw() {
    if !HOOKED.load(Ordering::Relaxed) { return; }
    // The rows on screen are noted again as they are drawn.
    state().drawn = None;
    let app = match APP.load(Ordering::Relaxed) { 0 => row::any_app().unwrap_or(0), app => app };
    crate::window_refresh::soon(app);
}

// ------------------------------------------------------------------ who types

/// An event for account `me` arrived.
pub fn seen(event: &str, json: &str, me: Option<u64>) {
    if wanted().is_none() && !crate::typing_tweaks::on() || !matches!(event, "TYPING_START" | "MESSAGE_CREATE" | "READY") { return; }
    if event != "TYPING_START" && !ANYBODY.load(Ordering::Relaxed) { return; }
    let Some(me) = me else { return };
    let changed = if event == "READY" { state().keep(|at, _| at.0 != me) } else {
        let Ok(data) = serde_json::from_str::<Value>(json) else { return };
        // Whole ({"t","s","op","d"}) or just "d".
        let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { &data };
        let Some(channel) = id(&d["channel_id"]) else { return };
        if event == "MESSAGE_CREATE" {
            let Some(user) = id(&d["author"]["id"]) else { return };
            state().left(me, channel, user)
        } else {
            let Some(who) = typer(d, Instant::now()).filter(|t| t.user != me) else { return };
            state().came(me, channel, who)
        }
    };
    ANYBODY.store(state().anybody(), Ordering::Relaxed);
    if changed { redraw(); }
    tick_later();
}

fn id(v: &Value) -> Option<u64> { v.as_str()?.parse().ok() }

/// Who a TYPING_START is about.
fn typer(d: &Value, now: Instant) -> Option<Typer> {
    let user = id(&d["user_id"])?;
    let Some(server) = id(&d["guild_id"]) else { return Some(Typer { user, server: 0, name: String::new(), picture: String::new(), until: now + LASTS }) };
    let (member, person) = (&d["member"], &d["member"]["user"]);
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(String::from);
    let hash = |v: &Value| text(v).filter(|h| h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
    let name = text(&member["nick"]).or_else(|| text(&person["global_name"])).or_else(|| text(&person["username"])).unwrap_or_else(|| "Someone".into());
    const CDN: &str = "https://cdn.discordapp.com";
    let picture = if let Some(h) = hash(&member["avatar"]) { format!("{CDN}/guilds/{server}/users/{user}/avatars/{h}.webp?size=80") }
        else if let Some(h) = hash(&person["avatar"]) { format!("{CDN}/avatars/{user}/{h}.webp?size=80") }
        else {
            // Bots still have the number behind their name that people had.
            let old: u64 = person["discriminator"].as_str().and_then(|n| n.parse().ok()).unwrap_or(0);
            format!("{CDN}/embed/avatars/{}.png", if old != 0 { old % 5 } else { (user >> 22) % 6 })
        };
    Some(Typer { user, server, name, picture, until: now + LASTS })
}

/// Has [`tick`] come when the first entry ends.
fn tick_later() {
    let mut s = state();
    let Some(next) = s.next().filter(|_| !s.ticking) else { return };
    s.ticking = true;
    drop(s);
    crate::send_wait::on_main_after(next.saturating_duration_since(Instant::now()) + Duration::from_millis(20), Box::new(tick));
}

/// Lets go of the entries whose time is over.
fn tick() {
    let now = Instant::now();
    let changed = {
        let mut s = state();
        s.ticking = false;
        let changed = s.keep(|_, t| t.until > now);
        ANYBODY.store(s.anybody(), Ordering::Relaxed);
        changed
    };
    if changed { redraw(); }
    tick_later();
}

/// Who is to be shown as typing in `channel`, in the account on screen.
fn who(channel: u64, bits: u8) -> Vec<Typer> {
    let Some(account) = crate::gateway::screen_account() else { return vec![] };
    let mut all = state().typers.as_ref().and_then(|t| t.get(&(account, channel)).cloned()).unwrap_or_default();
    all.retain(|t| shows_person(bits, crate::friends::shut_out(account, t.user)));
    all
}

/// Who types in `channel`, without those blocked or ignored, for TypingTweaks.
pub(crate) fn people(channel: u64) -> Vec<Typer> { who(channel, 0) }

fn shows_person(bits: u8, (blocked, ignored): (bool, bool)) -> bool { (!blocked || bits & BLOCKED != 0) && (!ignored || bits & IGNORED != 0) }
fn shows_row(bits: u8, muted: bool, selected: bool) -> bool { (!muted || bits & MUTED != 0) && (!selected || bits & ELSEWHERE == 0) }

// ------------------------------------------------------------------ the tooltip

/// Discord's sentence for this many people: its key, and what it is in English.
fn sentence_for(people: usize) -> (&'static str, &'static str) {
    match people {
        1 => ("ONE_USER_TYPING", "**{a}** is typing..."),
        2 => ("TWO_USERS_TYPING", "**{a}** and **{b}** are typing..."),
        3 => ("THREE_USERS_TYPING", "**{a}**, **{b}**, and **{c}** are typing..."),
        _ => ("SEVERAL_USERS_TYPING", "Several people are typing..."),
    }
}

/// The sentence with the names in it, without its marks for bold. None if it has something else to fill in.
fn filled(sentence: &str, names: &[&str]) -> Option<String> {
    let mut out = String::new();
    let plain = sentence.replace("**", "");
    let mut rest = plain.as_str();
    while let Some(open) = rest.find(['{', '}']) {
        out.push_str(&rest[..open]);
        let which = ["{a}", "{b}", "{c}"].iter().position(|p| rest[open..].starts_with(p))?;
        out.push_str(names.get(which)?);
        rest = &rest[open + 3..];
    }
    out.push_str(rest);
    Some(out)
}

fn sentence(people: &[Typer]) -> String {
    let names: Vec<&str> = people.iter().map(|t| t.name.as_str()).collect();
    let (key, english) = sentence_for(names.len());
    unsafe { discords_text(key) }.and_then(|s| filled(&s, &names)).or_else(|| filled(english, &names)).unwrap_or_default()
}

/// Discord's text for `key`, in its language.
pub(crate) unsafe fn discords_text(key: &str) -> Option<String> { unsafe {
    if !HOOKED.load(Ordering::Relaxed) { return None; }
    let texts = f::<unsafe extern "C-unwind" fn() -> u64>(TEXTS)();
    if texts == 0 { return None; }
    let [room, at, len] = f::<unsafe extern "C-unwind" fn(u64, *const u8, usize) -> [u64; 3]>(TEXT_OF)(texts + TEXTS_IN, key.as_ptr(), key.len());
    let text = (room != NO_TEXT && len < 1 << 12).then(|| String::from_utf8_lossy(std::slice::from_raw_parts(at as *const u8, len as usize)).into_owned());
    if room != NO_TEXT && room != LENT && room != 0 { crate::gateway::free_block(at); }
    // Discord holds these texts as long as it runs: this is never the last count.
    (*(texts as *const AtomicI64)).fetch_sub(1, Ordering::Release);
    text
} }

// ------------------------------------------------------------------ drawing

/// In place of [`ROW_END`]. By hand: its caller, [`TEXT_ROW`], has the row in x20.
#[unsafe(naked)]
unsafe extern "C-unwind" fn row_end() { std::arch::naked_asm!("mov x3, x20", "b {ours}", ours = sym row_ended) }

unsafe extern "C-unwind" fn row_ended(node: u64, flag: *const u8, channel: *const u64, row: u64) -> u64 { unsafe {
    let id = *channel;
    let node = std::mem::transmute::<u64, unsafe extern "C-unwind" fn(u64, *const u8, *const u64) -> u64>(ORIGINAL.load(Ordering::Relaxed))(node, flag, channel);
    if !HOOKED.load(Ordering::Relaxed) || !ui::enabled() { return node; }
    let is = |at: u64| ((row + at) as *const u8).read() & 1 != 0;
    ROWS.with_borrow_mut(|r| r.insert(id, (is(ROW_MUTED), is(ROW_SELECTED))));
    let inside = f::<unsafe extern "C-unwind" fn(*const u64) -> u64>(IN_NODE)(&node);
    f::<unsafe extern "C-unwind" fn(u64, *const [u64; 4])>(ADD_CHILD)(inside, &child(id));
    node
} }

thread_local! {
    /// A child for each channel whose row was made, made once.
    static CHILDREN: RefCell<HashMap<u64, [u64; 4]>> = RefCell::new(HashMap::new());
    /// Whether a channel is muted, and whether it is the selected one, as its row was made.
    static ROWS: RefCell<HashMap<u64, (bool, bool)>> = RefCell::new(HashMap::new());
    /// Whom a press on a picture is about: the server and the person.
    static PEOPLE: RefCell<HashMap<u64, (u64, u64)>> = RefCell::new(HashMap::new());
}

fn child(channel: u64) -> [u64; 4] { CHILDREN.with_borrow_mut(|c| *c.entry(channel).or_insert_with(|| own_child(channel, drawn))) }

unsafe extern "C-unwind" fn drawn(channel: *const u64, style: u64, app: u64) -> Element { unsafe {
    let channel = *channel;
    f::<unsafe extern "C-unwind" fn(u64)>(DROP_STYLE)(style);
    if !ui::enabled() { return Element([0; 4]); }
    APP.store(app, Ordering::Relaxed);
    std::panic::catch_unwind(|| {
        let (muted, selected) = ROWS.with_borrow(|r| r.get(&channel).copied()).unwrap_or_default();
        let bits = wanted().filter(|&bits| shows_row(bits, muted, selected)).unwrap_or(0);
        if bits != 0 { state().drawn.get_or_insert_default().insert(channel); }
        let people = if bits == 0 || !ANYBODY.load(Ordering::Relaxed) { vec![] } else { who(channel, bits) };
        ui::finish(if people.is_empty() { ui::div() } else { indicator(channel, &people, bits, app) })
    }).unwrap_or(Element([0; 4]))
} }

unsafe fn indicator(channel: u64, people: &[Typer], bits: u8, app: u64) -> ui::Div { unsafe {
    let zoom = row::scales().map_or(1.0, |s| s.0);
    let words = sentence(people);
    let mut all = ui::div();
    ui::style(&mut all).flex_row().center().gap(APART * zoom).height(HIGH * zoom).keep_size();
    // Nothing, so that the space between the parts is before the first one too.
    ui::add_div(&mut all, ui::div());
    if bits & AVATARS != 0 { ui::add_div(&mut all, avatars(people, zoom, &words, app)); }
    if bits & DOTS != 0 {
        let mut part = ui::div();
        ui::style(&mut part).flex_row().center().height(HIGH * zoom);
        ui::add_element(&mut part, dots(channel, zoom));
        tip(&mut part, &words);
        ui::add_div(&mut all, part);
    }
    all
} }

unsafe fn avatars(people: &[Typer], zoom: f32, words: &str, app: u64) -> ui::Div { unsafe {
    let shown = &people[..people.len().min(MOST)];
    let size = PICTURE_SIZE * zoom;
    let step = (PICTURE_SIZE - OVERLAP) * zoom;
    let mut pile = ui::div();
    ui::style(&mut pile).width_kept(step * (shown.len() - 1) as f32 + size).height(size);
    for (i, t) in shown.iter().enumerate() { ui::add_round_picture(&mut pile, string(crate::edit_users::avatar_of(t.user, t.picture.contains("/guilds/")).as_deref().unwrap_or(&t.picture)), size, step * i as f32, app); }
    for (i, t) in shown.iter().enumerate() {
        let mut over = ui::div();
        // The last one is seen whole; of the others, what the next leaves of it.
        ui::style(&mut over).absolute().top(0.0).left(step * i as f32).size(if i + 1 == shown.len() { size } else { step }, size);
        ui::on_press(&mut over, token(t.server, t.user));
        ui::add_div(&mut pile, over);
    }
    let mut part = ui::div();
    ui::style(&mut part).flex_row().center().gap(2.0 * zoom).height(HIGH * zoom);
    // Else the press also opens the channel. All of it, as in Vencord.
    ui::block_presses(&mut part);
    ui::add_div(&mut part, pile);
    if let Some(more) = more(people.len()) {
        let mut text = ui::div();
        ui::style(&mut text).text_size(12.0 * zoom).bold();
        ui::add_string(&mut text, string(&more));
        ui::add_div(&mut part, text);
    }
    tip(&mut part, words);
    part
} }

fn more(people: usize) -> Option<String> { (people > MOST).then(|| format!("+{}", (people - MOST).min(99))) }

/// Discord's three dots. Each channel's keep their own time.
unsafe fn dots(channel: u64, zoom: f32) -> Element { unsafe {
    const NAME: &str = "vinny-typing-dots";
    #[repr(C)]
    struct Dots([u64; DOTS_WORDS]);
    // A name and a number: the string, static, is 24 and then where and how long.
    let id: [u64; 5] = [5, channel, 24, NAME.as_ptr() as u64, NAME.len() as u64];
    let colour = themed("text-default", WHITE);
    let mut dots = f::<unsafe extern "C-unwind" fn(*const [u64; 5], *const [f32; 4]) -> Dots>(DOTS_NEW)(&id, &[colour.0, colour.1, colour.2, colour.3]);
    let at = dots.0.as_mut_ptr() as *mut u8;
    (at.add(DOTS_GAP) as *mut f32).write(DOT / 4.0 * zoom);
    // Discord scales this one itself.
    (at.add(DOTS_WIDE) as *mut f32).write(DOT);
    f::<unsafe extern "C-unwind" fn(*const Dots, *const Location) -> Element>(DOTS_ELEMENT)(&dots, &HERE)
} }

unsafe fn tip(part: &mut ui::Div, words: &str) { unsafe {
    if !ui::group(part, GROUP) { return; }
    crate::composer::tip_at(part, GROUP, |bubble| {
        let style = ui::style(bubble);
        style.line_height(18.0);
        if words.chars().count() > TIP_LONG { style.width(TIP_WIDE); }
        ui::add_string(bubble, string(words));
    }, false, |over| { over.left(-TIP_WIDE).right(0.0).bottom_fraction(1.0).padding_bottom(8.0); over.justify_end(); });
} }

// ------------------------------------------------------------------ presses

/// "TYPI", then the person.
const TAG: u64 = 0x5459_5049_0000_0000;
pub fn owns(action: u64) -> bool { action >> 32 == TAG >> 32 }

/// Names a person in a press; `server` 0: none.
pub(crate) fn token(server: u64, user: u64) -> u64 {
    let mut h = DefaultHasher::new();
    (server, user).hash(&mut h);
    let token = TAG | h.finish() >> 32;
    PEOPLE.with_borrow_mut(|p| {
        if p.len() > 4000 { p.clear(); }
        p.insert(token, (server, user));
    });
    token
}

/// Somebody's picture was pressed: their profile opens.
pub fn clicked(token: u64, window: u64, app: u64) {
    let Some((server, user)) = PEOPLE.with_borrow(|p| p.get(&token).copied()) else { return };
    let open = unsafe {
        let session = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(IN_WINDOW)(window, app);
        if session == 0 { return; }
        let Some(first) = safe_read(session + SESSION_ACCOUNT, 8).map(|b| u64::from_le_bytes(b[..8].try_into().unwrap())) else { return };
        let name = [first, f::<unsafe extern "C-unwind" fn(u64) -> u64>(NAME_END)(session + SESSION_CLIENT)];
        open_profile(name, app, (server != 0).then_some(server), user)
    };
    crate::log(if open { "typing: opened a profile" } else { "typing: Discord has no window for that profile" });
}

/// Finds what a press on a person needs.
pub(crate) fn prepare(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> { row::prepare(m, slide, &[IN_WINDOW, NAME_END, PROFILE]) }

/// Hooks the end of a row, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &GUARDS)?;
    vinny_hook::points::hookable(m, m.text_base + ROW_END.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + ROW_END.0) as usize, row_end as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn empty() -> State { State { typers: None, drawn: None, ticking: false } }
    fn event(user: &str) -> Value { json!({"channel_id": "1", "guild_id": "7", "user_id": user, "member": {"nick": null, "user": {"id": user, "username": "amy", "global_name": "Amy"}}}) }

    #[test]
    fn an_entry_ends_with_its_time_or_the_message() {
        let (mut s, now) = (empty(), Instant::now());
        s.drawn = Some([1].into());
        assert!(s.came(9, 1, typer(&event("5"), now).unwrap()));
        assert!(!s.came(9, 1, typer(&event("5"), now + Duration::from_secs(8)).unwrap()), "still typing: nothing to draw");
        assert!(s.came(9, 1, typer(&event("6"), now).unwrap()));
        assert_eq!(s.next(), Some(now + LASTS));
        let at = |s: &mut State, secs| s.keep(|_, t| t.until > now + Duration::from_secs(secs));
        assert!(!at(&mut s, 9));
        assert!(at(&mut s, 11), "6 stopped, 5 went on");
        assert_eq!(s.typers.as_ref().unwrap()[&(9, 1)].iter().map(|t| t.user).collect::<Vec<_>>(), [5]);
        assert!(!s.left(8, 1, 5), "another account's");
        assert!(s.left(9, 1, 5));
        assert!(!s.anybody() && s.next().is_none());
    }

    #[test]
    fn only_drawn_rows_are_drawn_again() {
        let mut s = empty();
        assert!(!s.came(9, 1, typer(&event("5"), Instant::now()).unwrap()));
        assert!(!s.left(9, 1, 5));
    }

    #[test]
    fn names_and_pictures_come_from_the_event() {
        let now = Instant::now();
        let mut e = event("4194304");
        let t = typer(&e, now).unwrap();
        assert_eq!((t.name.as_str(), t.picture.as_str()), ("Amy", "https://cdn.discordapp.com/embed/avatars/1.png"));
        e["member"]["user"]["avatar"] = json!("a_1f");
        assert_eq!(typer(&e, now).unwrap().picture, "https://cdn.discordapp.com/avatars/4194304/a_1f.webp?size=80");
        e["member"]["nick"] = json!("Ames");
        e["member"]["avatar"] = json!("2e");
        let t = typer(&e, now).unwrap();
        assert_eq!((t.name.as_str(), t.picture.as_str()), ("Ames", "https://cdn.discordapp.com/guilds/7/users/4194304/avatars/2e.webp?size=80"));
        e["member"]["avatar"] = json!("../x");
        assert!(typer(&e, now).unwrap().picture.contains("/avatars/4194304/"), "not a hash");
        e["guild_id"] = Value::Null;
        let t = typer(&e, now).unwrap();
        assert_eq!((t.server, t.name.as_str()), (0, ""), "a DM");
    }

    #[test]
    fn the_options_decide() {
        assert!(shows_row(ON, false, true) && !shows_row(ON | ELSEWHERE, false, true) && shows_row(ON | ELSEWHERE, false, false));
        assert!(!shows_row(ON, true, false) && shows_row(ON | MUTED, true, false));
        assert!(shows_person(ON, (false, false)) && !shows_person(ON, (true, false)) && !shows_person(ON, (false, true)));
        assert!(shows_person(ON | BLOCKED, (true, false)) && !shows_person(ON | BLOCKED, (true, true)) && shows_person(ON | IGNORED, (false, true)));
    }

    #[test]
    fn the_tooltip_is_discords_sentence() {
        let say = |n: usize| filled(sentence_for(n).1, &["{b}", "Bo", "Cy", "Di"][..n]).unwrap();
        assert_eq!([say(1), say(2), say(3), say(4)], ["{b} is typing...", "{b} and Bo are typing...", "{b}, Bo, and Cy are typing...", "Several people are typing..."]);
        assert_eq!(filled("{b} und {a}", &["x", "y"]).unwrap(), "y und x");
        assert_eq!(filled("{n, plural, one {x}}", &["x"]), None);
        assert_eq!(filled("{b}", &["x"]), None);
    }

    #[test]
    fn three_pictures_and_the_rest_as_a_number() {
        assert_eq!([3, 4, 200].map(more), [None, Some("+1".into()), Some("+99".into())]);
    }

    #[test]
    fn presses_are_told_apart() {
        let t = token(7, 5);
        assert!(owns(t) && t != token(8, 5));
        assert!(!crate::who_reacted::owns(t) && !crate::hidden_page::owns(t) && !crate::pin_dms::owns(t) && !crate::server_list::owns(t) && !crate::timestamp_picker::owns(t)
            && !crate::translate_dialog::owns(t) && !crate::question::owns(t) && !crate::drive_upload::owns(t));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + ROW_END.0).unwrap();
        let code = crate::hidden_channels::tests::code(&m, TEXT_ROW);
        let word = |at: u64| code[((at - TEXT_ROW.0) / 4) as usize];
        // What the hook relies on in its caller: the row in x20 at the call, and its two marks.
        let load = |to: u32, at: u64| 0x3940_0000 | (at as u32) << 10 | 20 << 5 | to;
        assert_eq!(word(0x2c81d44), load(8, 0x114));
        assert_eq!(word(0x2c81d54), 0x9400_0000 | ((ROW_END.0 - 0x2c81d54) / 4) as u32);
        assert_eq!([word(0x2c80d14), word(0x2c80d20)], [load(2, ROW_SELECTED), load(26, ROW_MUTED)]);
    }
}
