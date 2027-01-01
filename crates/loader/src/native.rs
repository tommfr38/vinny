//! Vinny's core and plugins, running natively inside Phoenix on Vinny's own
//! hooks: no Sunbird, no WebAssembly. One thread ("vinny") owns the runtime;
//! hooks hand it work through a channel.
//!
//! Host calls no hook of Vinny's can do fail with "not on Vinny's own hooks yet":
//! those plugins report that and stay off. Effects it can't do are logged and skipped.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use vinny::core::{Outcome, Body, Clock, Config, Effect, EmojiFacts, Handle, Host, HoverButton, Level, MenuPlan, MenuSubject, MenuTarget, Outgoing, Param, Place, RequestInfo, RequestVerdict, RewriteVerdict, Route, Runtime, Slot, StickerFacts, Verdict};

pub const STORE_PLUGINS: &str = "vinny.plugins";
const BULK: &str = "MESSAGE_DELETE_BULK";
const NOT_YET: &str = "not on Vinny's own hooks yet";

/// Work for the vinny thread.
pub enum Work {
    /// Events from one batch, and the account of the client they came to.
    Gateway(Vec<(String, String)>, Option<u64>),
    /// Save that a plugin is on or off, and apply it.
    SetEnabled(&'static str, bool),
    /// Turn a plugin on or off now, without waiting for a restart.
    Live(&'static str, bool),
    /// Put a plugin's settings back to these defaults, now if `live`.
    Reset(&'static str, Vec<(&'static str, Value)>, bool),
    /// Save these settings of a plugin in one go, and apply now those that are live.
    SetValues(&'static str, Vec<Change>),
    /// A request Discord is about to make: the plugins' verdict goes back on `reply`.
    Request(Route, std::sync::mpsc::SyncSender<RequestVerdict>),
    /// Gateway events Discord is about to parse, as (name, json): for each, the
    /// new (name, json) if a plugin changed it, goes back on `reply`.
    /// Events to rewrite, and the account they came to (`gateway::me_here`).
    Rewrite(Vec<(String, String)>, Option<u64>, Reply),
    /// A slash command of a plugin was typed: what it does goes back on the sender.
    Command(u32, String, std::sync::mpsc::SyncSender<Outcome>),
    /// A context menu is opening on `subject`: what running plugins add to it
    /// and take out of it goes back on `reply`.
    MenuPlan(MenuSubject, std::sync::mpsc::SyncSender<MenuPlan>),
    /// A plugin's context-menu item was clicked.
    MenuClick(u32, MenuSubject),
    /// A message is hovered: the hover-toolbar buttons running plugins show on it go back on `reply`.
    HoverButtons(MenuSubject, std::sync::mpsc::SyncSender<Vec<HoverButton>>),
    /// A plugin's hover-toolbar button was clicked.
    HoverClick(u32, MenuSubject),
    /// Text about to be sent, or saved as an edit, with what Discord knows about
    /// its emoji and the sticker sent with it: what plugins make of it goes back on `reply`.
    Outgoing(Outgoing, String, Place, Option<EmojiFacts>, Option<StickerFacts>, Again, std::sync::mpsc::SyncSender<Verdict>),
    /// What a click on a menu line of Vinny's own does.
    Clicked(Vec<Simple>),
    /// The list of your own plugins changed (`my_plugins.rs`).
    MyPlugins,
    /// The web's (status, body) for the [`Effect::Fetch`] of this number.
    Fetched(u64, u16, String),
}

/// The effects that can go from one thread to another ([`effects`]).
pub enum Simple { Copy(String), Toast(String), OpenUrl(String) }

/// A setting's new value. `live`: it applies at once, else it waits for a restart.
#[derive(Clone, PartialEq)]
pub struct Change { key: &'static str, value: Value, live: bool }

/// Why a message is being sent (or an edit saved) again, if it is: the plugin whose question was
/// confirmed ([`Clock::confirmed`]), or what a plugin waited for ([`Clock::answer`]).
#[derive(Clone, Default)]
pub struct Again { pub confirmed: Option<&'static str>, pub answer: Option<vinny::core::Answer>, pub cant_wait: bool }

/// New (name, json) for each event asked about; None: leave it.
type Answers = Vec<Option<(String, String)>>;

/// Where the plugins' answer about gateway events goes. The waiting thread may
/// give up at the moment the answer comes, so one flag says which was first:
/// the vinny thread knows for sure whether its answer is used, and nothing is
/// drawn as deleted for a message Discord then took out.
pub struct Reply { tx: std::sync::mpsc::SyncSender<Answers>, settled: std::sync::Arc<std::sync::atomic::AtomicBool> }

/// The waiting side of a [`Reply`].
struct Waiting { rx: Receiver<Answers>, settled: std::sync::Arc<std::sync::atomic::AtomicBool> }

fn reply() -> (Reply, Waiting) {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let settled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    (Reply { tx, settled: settled.clone() }, Waiting { rx, settled })
}

impl Reply {
    /// Gives the answer; true if it will be used.
    fn give(self, answers: Answers) -> bool {
        !self.settled.swap(true, std::sync::atomic::Ordering::AcqRel) && self.tx.try_send(answers).is_ok()
    }
}

impl Waiting {
    /// The answer, if it comes within `limit`.
    fn wait(self, limit: Duration) -> Option<Answers> {
        if let Ok(a) = self.rx.recv_timeout(limit) { return Some(a); }
        // Settled by the other side: its answer is being put in the channel right now.
        if self.settled.swap(true, std::sync::atomic::Ordering::AcqRel) { self.rx.recv().ok() } else { None }
    }
}

/// What the plugins made of one event (see [`Vinny::rewriting`]).
#[derive(Default)]
struct Rewritten {
    event: Option<(String, String)>,
    /// To do in any case, and only if Discord gets `event`.
    later: Vec<Effect>,
    if_used: Vec<Effect>,
}

/// Whether a running plugin changes what you send, or the edits you save (kept
/// by the host): with none, the hooks never ask the vinny thread (D25).
static SEND_WATCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static EDIT_WATCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a running plugin wants menus and hover buttons to come with the message's text.
static MESSAGE_TEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The same, for the hooks: with none, no message is read.
pub fn message_text_wanted() -> bool { MESSAGE_TEXT.load(std::sync::atomic::Ordering::Relaxed) }

/// Whether a running plugin wants to know about the emoji in outgoing text.
static EMOJI_FACTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The same, for the hooks: with none, Discord is never asked.
pub fn emoji_facts_wanted() -> bool { EMOJI_FACTS.load(std::sync::atomic::Ordering::Relaxed) }

/// Whether a running plugin's sticker bypass wants to know about the sticker
/// sent with a message (it is then also told [`STICKER_BYPASS`]).
static STICKER_FACTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The same, for the hooks: with none, Discord is never asked.
pub fn sticker_facts_wanted() -> bool { STICKER_FACTS.load(std::sync::atomic::Ordering::Relaxed) }

/// How far running plugins open Discord's emoji checks ([`UNLOCK_ROLE_SUBSCRIPTIONS`], [`UNLOCK_IN_CHAT`]).
static EMOJI_UNLOCK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Role-subscription emoji count as yours, whatever they are for (Vencord's getUserIsAdmin patch).
pub const UNLOCK_ROLE_SUBSCRIPTIONS: u8 = 1;
/// Emoji you can't use in chat are offered there (Vencord's emoji bypass).
pub const UNLOCK_IN_CHAT: u8 = 2;

/// The same, for the emoji hook: 0, and Discord's answer is passed on as it is.
pub fn emoji_unlock() -> u8 { EMOJI_UNLOCK.load(std::sync::atomic::Ordering::Relaxed) }

/// The flags for the plugins' asks (handle → in chat too).
fn unlock_flags(asks: &std::collections::HashMap<u32, bool>) -> u8 {
    let any = if asks.is_empty() { 0 } else { UNLOCK_ROLE_SUBSCRIPTIONS };
    any | if asks.values().any(|in_chat| *in_chat) { UNLOCK_IN_CHAT } else { 0 }
}

/// Whether a running plugin's sticker bypass opens Discord's sticker checks ([`STICKER_BYPASS`]).
static STICKER_UNLOCK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Stickers you can't send are offered as if you could (Vencord's sticker bypass patches).
pub const STICKER_BYPASS: u8 = 1;

/// The same, for the sticker hooks: 0, and Discord's answers are passed on as they are.
pub fn sticker_unlock() -> u8 { STICKER_UNLOCK.load(std::sync::atomic::Ordering::Relaxed) }

/// The size of the GIF an animated sticker is sent as (the bypass's `stickerSize`).
static STICKER_GIF_SIZE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(160);

/// The same, for the dispatch hook, which starts the GIF when such a sticker is picked.
pub fn sticker_gif_size() -> u32 { STICKER_GIF_SIZE.load(std::sync::atomic::Ordering::Relaxed) }

/// Whether a running plugin asked to hear of servers you lose, or for your servers' names.
static SERVER_NAMES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The same, for the gateway hook: with none, no server's name is read.
pub fn server_names_wanted() -> bool { SERVER_NAMES.load(std::sync::atomic::Ordering::Relaxed) }

/// Whether any running plugin changes what you send: one atomic load, for the
/// hook to leave Discord's message unread when none does.
pub fn sends_watched() -> bool { SEND_WATCHED.load(std::sync::atomic::Ordering::Relaxed) }

/// Whether what you send must be translated first (Translate's Auto Translate is on): then a
/// message Vinny couldn't ask about isn't sent as written.
pub fn must_translate() -> bool {
    named_setting("Translate", "autoTranslate") == Some(true) && plugins().iter().any(|p| p.name == "Translate" && p.works && p.enabled)
}

/// Says so.
pub fn not_translated() {
    crate::notifications::plugin("Vinny".into(), Some("Your message couldn't be translated, so it wasn't sent. Press Enter to try again.".into()), Some(Duration::from_secs(5)));
}

/// What plugins make of text about to be sent or saved, asked from Discord's
/// thread before it uses the text. Waits a quarter of a second at most; if the
/// vinny thread doesn't answer in time, the text goes out as it was written.
/// The text is never logged (D15). `again`: why this message is sent again, if it is.
pub fn outgoing(kind: Outgoing, text: &str, place: Place, emoji: Option<EmojiFacts>, sticker: Option<StickerFacts>, again: Again) -> Verdict {
    let watched = match kind { Outgoing::Send => &SEND_WATCHED, Outgoing::Edit => &EDIT_WATCHED };
    if !watched.load(std::sync::atomic::Ordering::Relaxed) { return Verdict::Keep; }
    let cant_wait = again.cant_wait;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::Outgoing(kind, text.to_string(), place, emoji, sticker, again, tx));
    let said = rx.recv_timeout(Duration::from_millis(250));
    // Only one you added stops a message, and says so; else Translate failed (`Runtime::outgoing`).
    let yours = said == Ok(Verdict::Drop) && crate::my_plugins::stopped_it();
    if said == Ok(Verdict::Drop) && !yours && kind == Outgoing::Send && !cant_wait && must_translate() && !crate::send_wait::sending() { not_translated(); }
    said.unwrap_or_else(|_| {
        // With Auto Translate on, a message sent as written is what the user asked not to send.
        if kind == Outgoing::Send && !cant_wait && must_translate() {
            crate::log("send: the plugins didn't answer in time, and Auto Translate is on: nothing was sent");
            // A message sent again says why itself.
            if !crate::send_wait::sending() { not_translated(); }
            return Verdict::Drop;
        }
        crate::log(match kind {
            Outgoing::Send => "send: the plugins didn't answer in time; the message went out as written",
            Outgoing::Edit => "edit: the plugins didn't answer in time; the edit was saved as written",
        });
        Verdict::Keep
    })
}

/// Whether any running plugin has a hover-toolbar button (kept by the vinny
/// thread's loop): with none, hovering a message never asks the vinny thread.
static HOVER_ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The plugins' hover-toolbar buttons per message, as last answered. The
/// toolbar is drawn on Discord's UI thread whenever a hovered message redraws,
/// so it reads this instead of asking every time. A message's entry goes when
/// its look changes ([`hover_changed`]); all go when the set of buttons
/// running plugins registered changes. A message has two: with its text and
/// without (it has none, or it isn't read yet), as plugins decide by it.
static HOVER: Mutex<Option<Hover>> = Mutex::new(None);
type Hover = HashMap<(u64, bool), Vec<HoverButton>>;

/// Messages whose hover-toolbar buttons the vinny thread was asked for and hasn't answered yet.
static HOVER_ASKED: Mutex<Option<BTreeSet<(u64, bool)>>> = Mutex::new(None);

/// The hover-toolbar buttons plugins show on the message `subject` (kind
/// Message, with its ids), from Discord's UI thread. The vinny thread is asked
/// once per message (once more when its text is there) and answers into [`HOVER`];
/// this waits for it 5 ms at most, so a busy vinny thread never holds Discord's
/// UI up. A later answer redraws the message's row; until then the message's
/// other answer counts, so a button doesn't go and come back.
pub fn hover_buttons(subject: MenuSubject) -> Vec<HoverButton> {
    let Some(id) = subject.message_id else { return Vec::new() };
    if !HOVER_ANY.load(std::sync::atomic::Ordering::Relaxed) { return Vec::new(); }
    let key = (id, subject.text.is_some());
    let other = match HOVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| hover_known(m, key)) {
        Some((b, true)) => return b,
        Some((b, false)) => b,
        None => Vec::new(),
    };
    if !HOVER_ASKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(BTreeSet::new).insert(key) { return other; }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::HoverButtons(subject, tx));
    rx.recv_timeout(Duration::from_millis(5)).unwrap_or_else(|_| {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log("hover toolbar: the plugins answered after 5 ms; the row is redrawn when they do"));
        other
    })
}

/// The buttons known for `key`, and true; else those of the same message's other answer, and false.
fn hover_known(known: &Hover, key: (u64, bool)) -> (Vec<HoverButton>, bool) {
    match known.get(&key) { Some(b) => (b.clone(), true), None => (known.get(&(key.0, !key.1)).cloned().unwrap_or_default(), false) }
}

/// The vinny thread's answer for one message's hover-toolbar buttons, asked with its text or without.
fn hover_answer(key: (u64, bool), buttons: Vec<HoverButton>) {
    let mut cache = HOVER.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    if cache.len() > 4096 { cache.clear(); }
    cache.insert(key, buttons);
    if let Some(asked) = HOVER_ASKED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { asked.remove(&key); }
}

/// A message's look changed (or every message's, with `None`): its hover-toolbar
/// buttons are asked again on the next draw.
pub fn hover_changed(id: Option<u64>) {
    let mut cache = HOVER.lock().unwrap_or_else(|e| e.into_inner());
    match (id, cache.as_mut()) {
        (Some(id), Some(m)) => { m.remove(&(id, false)); m.remove(&(id, true)); }
        (None, _) => *cache = None,
        _ => {}
    }
}

/// A plugin's hover-toolbar button was clicked (from Discord's UI thread; runs on the vinny thread).
pub fn hover_click(tag: u32, subject: MenuSubject) { send(Work::HoverClick(tag, subject)); }

/// Carries out what a click on a menu line does, on the vinny thread: copies, toasts and
/// addresses to open. From any thread.
pub(crate) fn effects(fx: Vec<Effect>) {
    send(Work::Clicked(fx.into_iter().filter_map(|e| match e {
        Effect::Copy(t) => Some(Simple::Copy(t)),
        Effect::Toast(t) => Some(Simple::Toast(t)),
        Effect::OpenUrl(u) => Some(Simple::OpenUrl(u)),
        other => { crate::log(&format!("menu: {} can't be done by a menu line", effect_name(&other))); None }
    }).collect()));
}

/// An opener in a menu was clicked. On Discord's UI thread, with gpui's window and app.
pub fn menu_opened(opener: vinny::core::MenuOpener, window: u64, app: u64, about: crate::menus::MenuAbout) {
    let name = about.name.unwrap_or_else(|| if about.server { "Server" } else { "User" }.into());
    match opener { vinny::core::MenuOpener::Reviews => crate::review_dialog::open(window, app, vinny::plugins::review_db::Subject { id: about.id, name, server: about.server }) }
}

/// What the plugins do to a context menu opening on `subject`, asked from
/// Discord's UI thread. Waits a short while at most; if the vinny thread doesn't
/// answer in time, the menu opens as Discord built it.
pub fn menu_plan(subject: MenuSubject) -> MenuPlan {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::MenuPlan(subject, tx));
    rx.recv_timeout(Duration::from_millis(60)).unwrap_or_else(|_| {
        crate::log("menu: plugins took over 60 ms; the menu opened as Discord built it");
        MenuPlan::default()
    })
}

/// The plugins' changes to gateway events, from the hook on Discord's event
/// thread. Waits a short while at most; if the vinny thread doesn't answer in
/// time, the events go ahead unchanged.
pub fn rewrite(events: Vec<(String, String)>) -> Vec<Option<(String, String)>> {
    rewrite_for(events, crate::gateway::me_here())
}

/// Shows plugins events without waiting: what they make of them isn't used.
pub fn tell(events: Vec<(String, String)>, me: Option<u64>) { send(Work::Rewrite(events, me, reply().0)); }

/// [`rewrite`] for events that came to the account `me`.
pub fn rewrite_for(events: Vec<(String, String)>, me: Option<u64>) -> Vec<Option<(String, String)>> {
    let n = events.len();
    let (reply, waiting) = reply();
    send(Work::Rewrite(events, me, reply));
    waiting.wait(Duration::from_millis(150)).unwrap_or_else(|| {
        crate::log(&format!("gateway: plugins took over 150 ms; {} event(s) went by unchanged", n));
        vec![None; n]
    })
}

/// Whether a running plugin intercepts Discord's "you're typing" request:
/// checked on Discord's thread before asking the vinny thread.
pub static TYPING_WATCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The plugins' verdict on a request, from a hook on Discord's thread. Waits a
/// short while at most; if the vinny thread doesn't answer in time, the request goes ahead.
pub fn verdict(route: Route) -> RequestVerdict {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::Request(route, tx));
    rx.recv_timeout(Duration::from_millis(100)).unwrap_or(RequestVerdict::Keep)
}

/// What the plugin of the command `tag` does with `args` (JSON), from a hook on Discord's
/// thread. None if the vinny thread doesn't answer in time.
pub fn command_run(tag: u32, args: String) -> Option<Outcome> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::Command(tag, args, tx));
    rx.recv_timeout(Duration::from_millis(100)).ok()
}

/// One of a plugin's settings, as its popup shows it.
#[derive(Clone, Copy)]
pub struct Setting {
    pub key: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// The id of its switch.
    pub id: &'static str,
    /// The saved choice, if it is an on/off setting; other kinds can't be
    /// changed here yet.
    pub value: Option<bool>,
    applied: Option<bool>,
    default: Option<bool>,
    /// The plugin reads it at each use: a change applies at once, without a restart.
    live: bool,
    /// Shown only while this other setting has one of these values.
    pub shown_when: Option<(&'static str, &'static [&'static str])>,
    /// How it is changed: a switch, a text box or a list of choices.
    pub kind: Kind,
}

/// The ways a setting is changed on the page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Switch,
    Text,
    /// A list of rules kept as JSON text, edited with the popup's rule editor.
    Rules,
    /// (value, label) of each choice.
    Choice(&'static [(&'static str, &'static str)]),
    /// Numbers and anything else: not changeable on the page yet.
    Other,
    /// Text that is saved but has no row on the page (Translate's languages).
    Hidden,
    /// A button that saves nothing (FakeNitro's "Connect my Drive"): the settings page draws
    /// and runs it.
    Action,
}

impl Kind {
    /// Settings whose value the page keeps as text: boxes, choices and lists of rules.
    pub fn holds_text(self) -> bool { matches!(self, Kind::Text | Kind::Rules | Kind::Choice(_) | Kind::Hidden) }
}

/// The text and choice settings' values, by (plugin, setting): what the page shows.
///
/// Locks are taken in this order: `send_wait.rs`'s tickets, [`SHOWN`], this, [`DEFAULTS`], [`UNSAVED`], [`TX`]. No plugin is
/// called with one.
static TEXTS: Mutex<Texts> = Mutex::new(BTreeMap::new());
type Texts = BTreeMap<(&'static str, &'static str), String>;

fn texts() -> std::sync::MutexGuard<'static, Texts> { TEXTS.lock().unwrap_or_else(|e| e.into_inner()) }

/// Settings changed here that aren't on disk yet, once for each change on its way: what is on
/// disk doesn't count for them. (plugin, "") is the plugin's own switch.
static UNSAVED: Mutex<Vec<(&'static str, &'static str)>> = Mutex::new(Vec::new());

fn unsaved() -> std::sync::MutexGuard<'static, Vec<(&'static str, &'static str)>> { UNSAVED.lock().unwrap_or_else(|e| e.into_inner()) }

/// These changes were written (or couldn't be: then the disk counts again).
fn written(name: &'static str, keys: impl Iterator<Item = &'static str>) {
    let mut all = unsaved();
    for key in keys { if let Some(i) = all.iter().position(|u| *u == (name, key)) { all.swap_remove(i); } }
}

/// Whether a text or choice setting of a plugin that only reads its settings at
/// start was changed: it waits for a restart.
static TEXT_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Every setting's default, by (plugin, setting).
static DEFAULTS: Mutex<BTreeMap<(&'static str, &'static str), Value>> = Mutex::new(BTreeMap::new());

/// Puts all of a plugin's settings back to their defaults: saved, and at once
/// where the plugin follows its settings live. False if there is no such plugin.
/// What follows a setting ([`vinny::core::Plugin::option_follows`]) isn't asked for here: every
/// setting gets its own default.
pub fn reset_settings(index: usize) -> Option<&'static str> {
    let defaults = DEFAULTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (mut rows, mut texts) = (shown(), texts());
    let row = rows.get_mut(index)?;
    let name = row.name;
    let live = LIVE.contains(&name);
    let mut values = vec![];
    for s in &mut row.settings {
        let Some(value) = defaults.get(&(name, s.key)).cloned() else { continue };
        match s.kind {
            Kind::Switch => {
                s.value = value.as_bool();
                if live { s.applied = s.value; }
            }
            Kind::Text | Kind::Rules | Kind::Choice(_) | Kind::Hidden => {
                texts.insert((name, s.key), value.as_str().unwrap_or_default().to_string());
            }
            Kind::Other => {}
            // Nothing saved, nothing to put back.
            Kind::Action => continue,
        }
        values.push((s.key, value));
    }
    unsaved().extend(values.iter().map(|(key, _)| (name, *key)));
    if !live { TEXT_HELD.store(true, std::sync::atomic::Ordering::Relaxed); }
    // Still locked, as in [`change`].
    send(Work::Reset(name, values, live));
    Some(name)
}

/// A text or choice setting's value as the page shows it.
pub fn text_setting(name: &str, key: &str) -> String {
    texts().iter().find(|((n, k), _)| *n == name && *k == key).map(|(_, v)| v.clone()).unwrap_or_default()
}

/// Sets a text or choice setting, and what follows it: saved, and at once where the plugin
/// follows its settings live. Nothing happens if it is already that.
pub fn set_text_setting(name: &'static str, key: &'static str, value: String) { change(name, vec![(key, Value::String(value))]); }

/// A setting's value as it is shown: a switch's, or a text's.
pub fn shown_value(name: &str, key: &str) -> Option<Value> {
    if let Some(on) = named_setting(name, key) { return Some(on.into()); }
    texts().iter().find(|((n, k), _)| *n == name && *k == key).map(|(_, v)| v.clone().into())
}

/// Changes settings of a plugin's own, each only if it still is what it was when the plugin
/// decided it (key, new value, value then): what the user chose since stays.
pub fn change_own(name: &'static str, values: Vec<(&'static str, Value, Option<Value>)>) {
    change(name, values.into_iter().filter(|(key, _, was)| shown_value(name, key) == *was).map(|(key, value, _)| (key, value)).collect());
}

/// What the plugin says changes with its setting `key` set to `value`.
fn follows(name: &str, key: &str, value: &Value) -> Vec<(&'static str, Value)> {
    let asked = || vinny::plugins::all().iter().find(|p| p.name() == name).map(|p| p.option_follows(key, value));
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(asked)).ok().flatten().unwrap_or_default()
}

/// The one way settings change while Discord runs (but for a reset): shown at once with what
/// follows them, then applied and saved together by the vinny thread. From any thread. Values
/// are never logged: one can be the user's key.
fn change(name: &'static str, values: Vec<(&'static str, Value)>) {
    // The plugin is asked before anything is locked.
    let asked = values.into_iter().map(|(key, value)| { let then = follows(name, key, &value); (key, value, then) }).collect();
    let (mut rows, mut texts) = (shown(), texts());
    let changes = take_in(&mut rows, &mut texts, name, asked);
    if changes.is_empty() { return; }
    if changes.iter().any(|c| c.value.is_string() && !c.live) { TEXT_HELD.store(true, std::sync::atomic::Ordering::Relaxed); }
    unsaved().extend(changes.iter().map(|c| (name, c.key)));
    // Still locked: two threads' changes are saved in the order they are shown.
    send(Work::SetValues(name, changes));
}

/// Takes new values, each with what follows it, into what is shown; gives back what changed. One
/// that is already that changes nothing, and nothing follows it. A follower's own followers
/// aren't asked for. Of two values for one setting the later counts.
///
/// A follower can be a switch as well. A number has no value on the page: it is only saved.
fn take_in(rows: &mut [PluginRow], texts: &mut Texts, name: &'static str, asked: Vec<(&'static str, Value, Vec<(&'static str, Value)>)>) -> Vec<Change> {
    let mut settings = rows.iter_mut().find(|r| r.name == name).map(|r| &mut r.settings);
    let mut changes: Vec<Change> = vec![];
    for (key, value, follow) in asked {
        let already = match &value {
            Value::String(v) => texts.get(&(name, key)) == Some(v),
            Value::Bool(on) => settings.as_ref().is_some_and(|s| s.iter().any(|s| s.key == key && s.value == Some(*on))),
            _ => false,
        };
        if already { continue; }
        for (key, value) in std::iter::once((key, value)).chain(follow) {
            let mut live = LIVE.contains(&name);
            if let Value::String(v) = &value {
                texts.insert((name, key), v.clone());
            } else if let Some(s) = settings.as_mut().and_then(|s| s.iter_mut().find(|s| s.key == key)) {
                live |= s.live;
                if let (Some(_), Some(on)) = (s.value, value.as_bool()) {
                    s.value = Some(on);
                    if live { s.applied = Some(on); }
                }
            }
            changes.retain(|c| c.key != key);
            changes.push(Change { key, value, live });
        }
    }
    changes
}

/// A plugin as the settings page shows it.
#[derive(Clone)]
pub struct PluginRow {
    pub name: &'static str,
    /// The id of its switch.
    pub id: &'static str,
    pub settings: Vec<Setting>,
    /// Its category, shown as a tag.
    pub tag: &'static str,
    pub description: &'static str,
    /// The saved choice.
    pub enabled: bool,
    /// Whether it can run at all on Vinny's hooks so far.
    pub works: bool,
    /// The choice that is in effect: what Discord started with, or what the
    /// launcher has applied since.
    applied: bool,
}

#[cfg(test)]
impl PluginRow {
    pub fn sample(name: &'static str, description: &'static str, tag: &'static str, works: bool, enabled: bool) -> Self {
        PluginRow { name, id: "", settings: vec![], tag, description, enabled, works, applied: enabled }
    }
}

/// What the settings page shows, published by the vinny thread: every plugin,
/// by name. The order never changes.
static SHOWN: Mutex<Vec<PluginRow>> = Mutex::new(Vec::new());

fn shown() -> std::sync::MutexGuard<'static, Vec<PluginRow>> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn plugins() -> Vec<PluginRow> {
    shown().clone()
}

/// Whether a choice made on the page is waiting for a restart.
pub fn restart_needed(rows: &[PluginRow]) -> bool {
    TEXT_HELD.load(std::sync::atomic::Ordering::Relaxed)
        || rows.iter().any(|r| r.enabled != r.applied || r.settings.iter().any(|s| s.value != s.applied))
}

/// Plugins whose hooks follow their switches and settings at once (the rest
/// wait for a restart). TextReplace, SendTimestamps and Translate are asked about
/// every message anyway, and in Vencord they need no restart either (Unindent and
/// FakeNitro do). PlainFolderIcon needs one there; here its hook reads the switch
/// each time a folder is drawn.
const LIVE: &[&str] = &["IrcColors", "BetterSearch", "DirectFileDownload", "ImageLink", "ImageFilename", "CopyFileContents", "VoiceDownload", "VoiceMessages", "SilentTyping", "CustomRPC", "GameActivityToggle", "ClearURLs", "TextReplace", "SendTimestamps", "Translate", "PlainFolderIcon", "ReadAllNotificationsButton", "ServerListIndicators", "WhoReacted", "MessageClickActions", "BetterFolders", "BetterUploadButton", "NoMaskedUrlPaste", "ShowHiddenChannels", "PinDMs", "ReviewDB", "PermissionsViewer", "NoBlockedMessages", "FixImagesQuality", "PictureInPicture",
    "ShowAllMessageButtons", "DontRoundMyTimestamps", "ColorSighted", "NoTypingAnimation", "AlwaysExpandRoles", "DisableCallIdle", "NoF1", "NoOnboardingDelay", "NoPendingCount",
    "CopyUserURLs", "ReplaceGoogleSearch", "ReverseImageSearch", "CopyEmojiMarkdown", "ViewRaw", "ServerInfo", "ViewIcons", "UnsuppressEmbeds", "QuickMention", "MoreQuickReactions", "SilentMessageToggle",
    "NoReplyMention", "QuickReply", "CustomCommands", "EditUsers", "ReplyTimestamp", "HideMedia", "GifPaste", "AnonymiseFileNames", "TypingIndicator", "ShowMeYourName", "ShowTimeoutDuration", "UserMessagesPronouns", "MessageLatency", "PlatformIndicators", "AccountAge", "ForceOwnerCrown",
    "ShowConnections", "FriendInvites", "SpotifyShareCommands", "NoProfileThemes", "MemberCount", "MutualGroupDMs", "BlurNSFW", "CallTimer", "NotificationVolume", "BiggerStreamPreview", "Dearrow", "GifProviderSwitcher", "ShikiCodeblocks", "NewGuildSettings", "ValidUser", "CustomIdle", "CharacterCounter", "PreviewMessage", "JumpToTop", "StickerPaste", "VoiceChatDoubleClick", "NoUnblockToJump", "iLoveSpam", "AlwaysTrust", "TypingTweaks", "RevealAllSpoilers", "BetterGifPicker", "NoServerEmojis", "FavoriteEmojiFirst", "VcNarrator", "UserVoiceShow", "petpet", "MentionAvatars", "RoleColorEverywhere", "ValidReply", "BetterRoleContext", "BetterRoleDot", "OpenInApp", "OnePingPerDM", "StreamerModeOnStream", "KeepCurrentChannel", "SuperReactionTweaks", "AccountPanelServerProfile", "SortFriendRequests", "AutoDNDWhilePlaying", "IgnoreActivities", "FakeProfileThemes", "AlwaysAnimate", "BetterGifAltText", "MessageLinkEmbeds", "ImageZoom", "SpotifyControls", "ExpressionManager", "BetterYouTubeEmbeds", "ShowHiddenThings", "FullSearchContext", "AddAttachments", "MusicRichPresence"];

/// The nth plugin's switch was flipped: shows it at once and has the vinny
/// thread save it. Returns its name and new state, or nothing if it can't run.
pub fn toggle_plugin(index: usize) -> Option<(&'static str, bool)> {
    let (name, on) = {
        let mut rows = shown();
        let row = rows.get_mut(index).filter(|r| r.works)?;
        row.enabled = !row.enabled;
        unsaved().push((row.name, ""));
        if LIVE.contains(&row.name) { row.applied = row.enabled; }
        (row.name, row.enabled)
    };
    send(if LIVE.contains(&name) { Work::Live(name, on) } else { Work::SetEnabled(name, on) });
    Some((name, on))
}

/// The nth plugin's kth setting was switched by you, on the settings page.
/// Returns the plugin, the setting and its new state.
pub fn toggle_setting(index: usize, k: usize) -> Option<(&'static str, &'static str, bool)> {
    let (name, key, on) = flip(index, k)?;
    // GameActivityToggle's "Is enabled" is Discord's own "Share my activity":
    // switched here, it is written to Discord. Only here: when Vinny sets it to
    // match Discord (see `panel::follow`), it must not be written back.
    if name == "GameActivityToggle" && key == "isEnabled" { crate::panel::apply(on); }
    Some((name, key, on))
}

/// Switches the nth plugin's kth setting, with what follows it, and has the vinny thread save it.
fn flip(index: usize, k: usize) -> Option<(&'static str, &'static str, bool)> {
    let (name, key, on) = {
        let rows = shown();
        let row = rows.get(index).filter(|r| r.works)?;
        let setting = row.settings.get(k)?;
        (row.name, setting.key, !setting.value?)
    };
    change(name, vec![(key, on.into())]);
    Some((name, key, on))
}

/// The named plugin's named on/off setting, as the settings page shows it.
pub fn named_setting(plugin: &str, key: &str) -> Option<bool> {
    shown().iter().find(|r| r.name == plugin).and_then(|r| r.settings.iter().find(|s| s.key == key)).and_then(|s| s.value)
}

/// Sets the named plugin's named on/off setting, if it isn't that already.
/// Nothing else follows: GameActivityToggle's "Is enabled" set this way isn't
/// written to Discord (it is set to match what Discord already has).
pub fn set_named_setting(plugin: &str, key: &str, on: bool) {
    let now = shown().iter().find(|r| r.name == plugin)
        .and_then(|r| r.settings.iter().find(|s| s.key == key)).and_then(|s| s.value);
    if now.is_some_and(|v| v != on) { toggle_named_setting(plugin, key); }
}

/// Switches the named plugin's named on/off setting and saves it. Returns
/// the new state. (Not [`toggle_setting`]: nothing is written to Discord.)
pub fn toggle_named_setting(plugin: &str, key: &str) -> Option<bool> {
    let (index, k) = {
        let rows = shown();
        let index = rows.iter().position(|r| r.name == plugin)?;
        (index, rows[index].settings.iter().position(|s| s.key == key)?)
    };
    flip(index, k).map(|(_, _, on)| on)
}

/// What a setting's row on the page depends on, as its plugin says.
fn shown_when(plugin: &str, key: &str) -> Option<(&'static str, &'static [&'static str])> {
    vinny::plugins::all().iter().find(|p| p.name() == plugin)?.option_shown_when(key)
}

/// The rows of the settings page, with everything but the choices made once.
fn describe(rt: &Runtime) -> Vec<PluginRow> {
    let leak = |s: String| &*Box::leak(s.into_boxed_str());
    let mut probe = Runtime::new(vinny::plugins::all());
    let mut host = NativeHost::probe();
    // Yours have a page of their own.
    let mut rows: Vec<PluginRow> = rt.plugins().filter(|p| p.name != crate::my_plugins::NAME).map(|p| {
        probe.set_enabled(&mut host, p.name, true);
        let settings = p.options.iter().map(|o| {
            let value = p.config.get(o.key).and_then(Value::as_bool);
            let default = o.default_value().as_bool();
            let kind = match o.kind {
                vinny::core::OptKind::Bool(_) => Kind::Switch,
                vinny::core::OptKind::Text(_) | vinny::core::OptKind::Multiline(_) => Kind::Text,
                vinny::core::OptKind::Select { options, .. } => Kind::Choice(options),
                vinny::core::OptKind::Rules => Kind::Rules,
                vinny::core::OptKind::Number(_) => Kind::Other,
                vinny::core::OptKind::Action => Kind::Action,
                vinny::core::OptKind::Hidden(_) => Kind::Hidden,
            };
            DEFAULTS.lock().unwrap_or_else(|e| e.into_inner()).insert((p.name, o.key), o.default_value());
            if kind.holds_text() {
                TEXTS.lock().unwrap_or_else(|e| e.into_inner()).insert((p.name, o.key), p.config.str(o.key).to_string());
            }
            Setting { key: o.key, title: o.title, description: o.description, id: leak(format!("vinny-setting-{}-{}", p.name, o.key)), value, applied: value, default, live: p.live.contains(&o.key), shown_when: shown_when(p.name, o.key), kind }
        }).collect();
        PluginRow { name: p.name, id: leak(format!("vinny-plugin-{}", p.name)), settings, tag: p.category.label(), description: p.description, enabled: p.enabled, works: probe.is_running(p.name), applied: p.enabled }
    }).collect();
    rows.sort_by_key(|r| r.name.to_lowercase());
    rows
}

/// What was switched on the page since Discord started: (plugin, "") for the
/// plugin itself, else (plugin, setting).
type Held = BTreeSet<(&'static str, &'static str)>;

/// Takes the choices on disk into the rows. Those made on the page (`held`)
/// wait for a restart, so `saved` is given back with them as they were applied.
///
/// `texts` is locked for all of it: settings changed together (a service and its languages) show
/// together. Those in `unsaved` keep what they show: their change is on its way to the disk.
fn refresh(rows: &mut [PluginRow], texts: &mut Texts, saved: &mut Value, held: &Held, unsaved: &[(&'static str, &'static str)]) {
    let defaults = DEFAULTS.lock().unwrap_or_else(|e| e.into_inner());
    for row in rows {
        let on_its_way = unsaved.contains(&(row.name, ""));
        if let Some(on) = saved["enabled"][row.name].as_bool() && !on_its_way { row.enabled = on; }
        if held.contains(&(row.name, "")) {
            saved["enabled"][row.name] = row.applied.into();
        } else if !on_its_way {
            row.applied = row.enabled;
        }
        for s in &mut row.settings {
            if unsaved.contains(&(row.name, s.key)) { continue; }
            if s.kind.holds_text() {
                // A list of rules saved as nothing leaves what the page shows: an older Vinny's
                // lines are read (and turned into JSON) when the settings are loaded, not here.
                // Anything else not on disk is its default (`vinny reset`), as the plugin has it.
                let on_disk = saved["options"][row.name][s.key].as_str();
                let text = match s.kind {
                    Kind::Rules => on_disk.filter(|v| !v.is_empty()),
                    _ => on_disk.or_else(|| defaults.get(&(row.name, s.key))?.as_str()),
                };
                if let Some(v) = text { texts.insert((row.name, s.key), v.to_string()); }
                continue;
            }
            s.value = saved["options"][row.name][s.key].as_bool().or(s.default);
            match s.applied {
                Some(applied) if held.contains(&(row.name, s.key)) => saved["options"][row.name][s.key] = applied.into(),
                _ => s.applied = s.value,
            }
        }
    }
}

/// Quits Discord and opens it again, so held-back choices take effect.
pub fn restart() {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    unsafe extern "C" { fn kill(pid: i32, signal: i32) -> i32; }
    const SIGTERM: i32 = 15;
    let Some(app) = std::env::current_exe().ok().and_then(|e| e.ancestors().nth(3).map(PathBuf::from)) else { return };
    let pid = std::process::id();
    // A shell of its own waits for this process to go, then opens the app.
    // Discord's launcher, if it started this one, knows which Phoenix is the newest.
    let launcher = std::env::var_os("DISCORD_LAUNCHER_BUNDLE_PATH").map(PathBuf::from).filter(|p| p.exists());
    let script = match launcher {
        Some(_) => "while /bin/kill -0 \"$1\" 2>/dev/null; do /bin/sleep 0.2; done; /bin/sleep 1; /usr/bin/open -a \"$2\" --args --distribution=phoenix",
        None => "while /bin/kill -0 \"$1\" 2>/dev/null; do /bin/sleep 0.2; done; /bin/sleep 1; /usr/bin/open -a \"$2\"",
    };
    let waiter = std::process::Command::new("/bin/sh")
        .args(["-c", script, "sh", &pid.to_string()])
        .arg(launcher.unwrap_or(app))
        .env_remove("DYLD_INSERT_LIBRARIES")
        .process_group(0)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn();
    match waiter {
        Ok(_) => unsafe { kill(pid as i32, SIGTERM); },
        Err(e) => crate::log(&format!("couldn't restart: {e}")),
    }
}

/// Saves one plugin's on/off choice. Takes the same lock as the launcher, so
/// neither loses the other's change.
pub fn write_enabled(path: &std::path::Path, name: &str, on: bool) -> Result<(), String> {
    write_choice(path, |saved| saved["enabled"][name] = on.into())
}

/// Saves settings of one plugin. What an older Vinny saved in another form goes to disk in
/// today's form with it: left there, it would be converted again at the next start, on top of
/// the new value.
fn write_options(path: &std::path::Path, name: &str, values: Vec<(&'static str, Value)>) -> Result<(), String> {
    write_choice(path, |saved| {
        let plugin = vinny::plugins::all().into_iter().find(|p| p.name() == name);
        let mut config = Config::new(&plugin.as_ref().map(|p| p.options()).unwrap_or_default(), saved["options"].get(name));
        if let Some(plugin) = &plugin { plugin.upgrade(&mut config); }
        for (key, value) in values { config.set(key, value); }
        saved["options"][name] = config.saved();
    })
}

fn write_choice(path: &std::path::Path, change: impl FnOnce(&mut Value)) -> Result<(), String> {
    let lock = std::fs::File::create(path.with_file_name("settings.lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let (mut store, mut saved) = load_store(path)?;
    change(&mut saved);
    store.insert(STORE_PLUGINS.into(), saved.to_string());
    save_store(path, &store).map_err(|e| e.to_string())
}

static TX: OnceLock<Mutex<Sender<Work>>> = OnceLock::new();

/// Called from hooks on Discord's threads: never blocks for long, never panics.
pub fn send(work: Work) {
    if let Some(tx) = TX.get() { if let Ok(tx) = tx.lock() { let _ = tx.send(work); } }
}

#[derive(Default)]
pub struct NativeHost {
    next: u32,
    /// handle → (tag, event)
    subs: HashMap<u32, (u32, String)>,
    /// handle → (tag, route): requests plugins intercept.
    intercepts: HashMap<u32, (u32, Route)>,
    /// handle → (tag, event): gateway events plugins rewrite.
    rewrites: HashMap<u32, (u32, String)>,
    /// handle → (tag, kind): plugins that change outgoing text.
    outgoing: HashMap<u32, (u32, Outgoing)>,
    /// Handles of plugins that want to know about the emoji in outgoing text.
    emoji_facts: std::collections::HashSet<u32>,
    emoji_unlock: std::collections::HashMap<u32, bool>,
    /// Handles of plugins whose sticker bypass is on.
    /// Handle → the GIF size it asked for.
    sticker_bypass: std::collections::HashMap<u32, u32>,
    /// Handle → the link transforms it asked for (FakeNitro).
    transforms: std::collections::HashMap<u32, vinny::plugins::link_transform::Transforms>,
    /// Handles of plugins that have folders drawn with a plain icon (PlainFolderIcon).
    plain_folders: BTreeSet<u32>,
    /// handle → what a plugin has above the server list.
    server_list: HashMap<u32, vinny::core::ServerListItem>,
    /// Whose pictures stand in reactions (WhoReacted).
    reaction_faces: HashMap<u32, vinny::core::ReactionFaces>,
    /// What clicks on messages do (`message_click`).
    message_clicks: HashMap<u32, vinny::core::MessageClicks>,
    /// How server folders behave (BetterFolders).
    folders: HashMap<u32, vinny::core::Folders>,
    /// How channels the user can't view are shown (ShowHiddenChannels).
    hidden_channels: HashMap<u32, vinny::core::HiddenChannels>,
    /// Handles of plugins that pin DMs (PinDMs).
    pin_dms: std::collections::HashSet<u32>,
    /// Handles of plugins with an item in users' and servers' menus (ReviewDB).
    menu_openers: std::collections::HashSet<u32>,
    /// Who has reviews shown (`review_api.rs` and the files beside it).
    reviews: std::collections::HashSet<u32>,
    /// Handles of plugins that bring their own loading quotes (LoadingQuotes).
    loading_quotes: std::collections::HashSet<u32>,
    /// Tweaks of Discord that are on, by handle ([`set_tweak`]).
    tweaks: HashMap<u32, String>,
    /// Handles of statuses shown (CustomRPC): one at a time.
    activities: std::collections::HashSet<u32>,
    quiet: bool,
    /// Handles of plugins that want menus and hover buttons to come with the message's text.
    message_text: BTreeSet<u32>,
    /// Handles of plugins that draw under messages.
    translations: BTreeSet<u32>,
    /// Where plugins' own data is kept ([`Effect::Remember`]); none: nothing is read or kept.
    data: Option<PathBuf>,
}

/// A notification's title: with an account other than the one on screen (or
/// none known on screen yet), it says which account it is about.
fn titled(title: String, about: Option<(u64, String)>, on_screen: Option<u64>) -> String {
    match about {
        Some((account, name)) if on_screen != Some(account) && !name.is_empty() => format!("{title} · {name}"),
        _ => title,
    }
}

/// A plugin's data file in `dir`: its name is one of Vinny's own plugin names.
fn data_file(dir: &std::path::Path, plugin: &str) -> Option<PathBuf> {
    (!plugin.is_empty() && plugin.chars().all(|c| c.is_ascii_alphanumeric())).then(|| dir.join(format!("{plugin}.json")))
}

/// Reads a plugin's data; a missing or unreadable file is nothing saved.
pub fn read_data(dir: &std::path::Path, plugin: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(data_file(dir, plugin)?).ok()?).ok()
}

/// Saves a plugin's data whole (written beside it, then moved into place).
pub fn write_data(dir: &std::path::Path, plugin: &str, value: &Value) -> std::io::Result<()> {
    let file = data_file(dir, plugin).ok_or_else(|| std::io::Error::other("not a plugin name"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(tmp, file)
}

impl NativeHost {
    pub fn probe() -> Self { Self { quiet: true, ..Self::default() } }
    fn grant(&mut self) -> Handle { self.next += 1; Handle(self.next) }
    /// Tags subscribed to `event`.
    /// Tags intercepting `route`.
    pub fn tags_for_route(&self, route: Route) -> Vec<u32> {
        let mut t: Vec<u32> = self.intercepts.values().filter(|(_, r)| *r == route).map(|(t, _)| *t).collect();
        t.sort_unstable();
        t
    }
    fn publish_intercepts(&self) {
        if self.quiet { return; }
        TYPING_WATCHED.store(!self.tags_for_route(Route::Typing).is_empty(), std::sync::atomic::Ordering::Relaxed);
    }
    /// Tags of plugins that change outgoing text of this `kind`, in plugin order.
    pub fn tags_for_outgoing(&self, kind: Outgoing) -> Vec<u32> {
        let mut t: Vec<u32> = self.outgoing.values().filter(|(_, k)| *k == kind).map(|(t, _)| *t).collect();
        t.sort_unstable();
        t
    }
    fn publish_outgoing(&self) {
        if self.quiet { return; }
        SEND_WATCHED.store(!self.tags_for_outgoing(Outgoing::Send).is_empty(), std::sync::atomic::Ordering::Relaxed);
        EDIT_WATCHED.store(!self.tags_for_outgoing(Outgoing::Edit).is_empty(), std::sync::atomic::Ordering::Relaxed);
    }
    fn publish_emoji_facts(&self) {
        if !self.quiet { EMOJI_FACTS.store(!self.emoji_facts.is_empty(), std::sync::atomic::Ordering::Relaxed); }
    }
    fn publish_emoji_unlock(&self) {
        if !self.quiet { EMOJI_UNLOCK.store(unlock_flags(&self.emoji_unlock), std::sync::atomic::Ordering::Relaxed); }
    }
    fn publish_sticker_bypass(&self) {
        if self.quiet { return; }
        let on = !self.sticker_bypass.is_empty();
        STICKER_FACTS.store(on, std::sync::atomic::Ordering::Relaxed);
        // One plugin asks (FakeNitro); with more, the largest.
        if let Some(size) = self.sticker_bypass.values().max() { STICKER_GIF_SIZE.store(*size, std::sync::atomic::Ordering::Relaxed); }
        STICKER_UNLOCK.store(if on { STICKER_BYPASS } else { 0 }, std::sync::atomic::Ordering::Relaxed);
    }
    fn publish_message_text(&self) {
        if !self.quiet { MESSAGE_TEXT.store(!self.message_text.is_empty(), std::sync::atomic::Ordering::Relaxed); }
    }
    fn publish_transforms(&self) {
        if self.quiet { return; }
        crate::link_transform::set(self.transforms.values().fold(0, |b, t| b | t.bits()));
    }
    fn publish_plain_folders(&self) {
        if !self.quiet { crate::folder_icon::set(!self.plain_folders.is_empty()); }
    }
    fn publish_server_list(&self) {
        if self.quiet { return; }
        use vinny::core::ServerListItem::*;
        let mut all = crate::server_list::Wanted::default();
        for item in self.server_list.values() {
            match *item {
                ReadAll => all.read_all = true,
                Counts { friends, servers } => { all.friends |= friends; all.servers |= servers; }
            }
        }
        crate::server_list::set(all);
    }
    fn publish_reaction_faces(&self) {
        if !self.quiet { crate::who_reacted::set(self.reaction_faces.values().next().copied()); }
    }
    fn publish_message_clicks(&self) {
        if !self.quiet { crate::message_click::set(self.message_clicks.values().next().copied()); }
    }
    fn publish_folders(&self) {
        if !self.quiet { crate::server_folders::set(self.folders.values().next().copied()); }
    }
    fn publish_hidden_channels(&self) {
        if !self.quiet { crate::hidden_channels::set(self.hidden_channels.values().next().copied()); }
    }
    fn publish_server_names(&self) {
        if self.quiet { return; }
        let names = [crate::server_names::LOST, crate::server_names::NAMES].iter().any(|e| !self.tags_for(e).is_empty());
        SERVER_NAMES.store(names, std::sync::atomic::Ordering::Relaxed);
        crate::own_removal::set_wanted(crate::own_removal::EVENTS.iter().any(|e| !self.tags_for(e).is_empty()));
        crate::auth_sessions::set_wanted(!self.tags_for(crate::auth_sessions::EVENT).is_empty());
    }
    fn hook_outgoing(&mut self, tag: u32, kind: Outgoing) -> Result<Handle, String> {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.outgoing.insert(h.0, (tag, kind));
        self.publish_outgoing();
        Ok(h)
    }
    /// Tags rewriting `event`.
    pub fn tags_for_rewrite(&self, event: &str) -> Vec<u32> {
        let mut t: Vec<u32> = self.rewrites.values().filter(|(_, e)| e == event).map(|(t, _)| *t).collect();
        t.sort_unstable();
        t
    }
    fn publish_rewrites(&self) {
        if self.quiet { return; }
        let mut names: Vec<String> = self.rewrites.values().map(|(_, e)| e.clone()).collect();
        names.sort();
        names.dedup();
        if let Ok(mut w) = crate::gateway::REWRITTEN.lock() { *w = names; }
    }
    pub fn tags_for(&self, event: &str) -> Vec<u32> { Self::since(&self.subs, event, 0) }
    /// Tags that asked for `event` with a handle newer than `from`.
    fn since(asked: &HashMap<u32, (u32, String)>, event: &str, from: u32) -> Vec<u32> {
        let mut t: Vec<u32> = asked.iter().filter(|(h, (_, e))| **h > from && e == event).map(|(_, (t, _))| *t).collect();
        t.sort_unstable();
        t
    }
}

impl Host for NativeHost {
    fn remembered(&self, plugin: &str) -> Option<Value> { read_data(self.data.as_deref()?, plugin) }
    fn require_events(&self) -> Result<(), String> {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        crate::inject::ready()
    }
    fn log(&self, level: Level, text: &str) {
        // Plugin messages can name people (friends, servers), which no pattern
        // can reliably spot: they go to stderr only, never the log file.
        // Not eprintln!: that panics when stderr can't be written, and would end this thread.
        if !self.quiet { let _ = writeln!(std::io::stderr(), "[vinny] [{level:?}] {}", crate::scrub::scrub(text)); }
    }
    fn now_ms(&self) -> u64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }
    fn subscribe(&mut self, tag: u32, event: &str) -> Result<Handle, String> {
        let h = self.grant();
        self.subs.insert(h.0, (tag, event.to_string()));
        self.publish_server_names();
        Ok(h)
    }
    fn release(&mut self, handle: Handle) {
        if !self.quiet { crate::commands::remove(handle.0); }
        if self.subs.remove(&handle.0).is_some() { self.publish_server_names(); }
        if self.intercepts.remove(&handle.0).is_some() { self.publish_intercepts(); }
        if self.rewrites.remove(&handle.0).is_some() { self.publish_rewrites(); }
        if self.outgoing.remove(&handle.0).is_some() { self.publish_outgoing(); }
        if self.emoji_facts.remove(&handle.0) { self.publish_emoji_facts(); }
        if self.emoji_unlock.remove(&handle.0).is_some() { self.publish_emoji_unlock(); }
        if self.sticker_bypass.remove(&handle.0).is_some() { self.publish_sticker_bypass(); }
        self.translations.remove(&handle.0);
        if self.message_text.remove(&handle.0) { self.publish_message_text(); }
        if self.transforms.remove(&handle.0).is_some() { self.publish_transforms(); }
        if self.plain_folders.remove(&handle.0) { self.publish_plain_folders(); }
        if self.server_list.remove(&handle.0).is_some() { self.publish_server_list(); }
        if self.reaction_faces.remove(&handle.0).is_some() { self.publish_reaction_faces(); }
        if self.message_clicks.remove(&handle.0).is_some() { self.publish_message_clicks(); }
        if self.folders.remove(&handle.0).is_some() { self.publish_folders(); }
        if self.hidden_channels.remove(&handle.0).is_some() { self.publish_hidden_channels(); }
        if self.pin_dms.remove(&handle.0) && !self.quiet { crate::pin_dms::set(None); }
        if self.reviews.remove(&handle.0) && !self.quiet { crate::review_api::follow(None); }
        if self.menu_openers.remove(&handle.0) && !self.quiet { crate::menus::set_opener(handle.0, None); }
        if self.loading_quotes.remove(&handle.0) && !self.quiet { crate::loading_quotes::set(None); }
        if let Some(id) = self.tweaks.remove(&handle.0) && !self.quiet && !self.tweaks.values().any(|t| *t == id) { set_tweak(&id, false); }
        if self.activities.remove(&handle.0) && !self.quiet { crate::rpc::set(crate::rpc::Whose::CustomRpc, None); }
    }
    fn activity(&mut self, _: u32, activity: &Value) -> Result<Handle, String> {
        let h = self.grant();
        self.activities.insert(h.0);
        if !self.quiet { crate::rpc::set(crate::rpc::Whose::CustomRpc, Some(activity.clone())); }
        Ok(h)
    }
    fn local_offset_ms(&self) -> i64 { crate::rpc::local_offset_ms() }
    fn decorate(&mut self, _: u32, _: Slot, _: i32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    // The hooks go in after the plugins start; where one is refused the log says so.
    fn message_text(&mut self, _: u32) -> Result<Handle, String> {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.message_text.insert(h.0);
        self.publish_message_text();
        Ok(h)
    }
    fn translations(&mut self, _: u32) -> Result<Handle, String> {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.translations.insert(h.0);
        Ok(h)
    }
    fn hook_send(&mut self, tag: u32) -> Result<Handle, String> { self.hook_outgoing(tag, Outgoing::Send) }
    fn hook_edit(&mut self, tag: u32) -> Result<Handle, String> { self.hook_outgoing(tag, Outgoing::Edit) }
    fn emoji_facts(&mut self, _: u32) -> Result<Handle, String> {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.emoji_facts.insert(h.0);
        self.publish_emoji_facts();
        Ok(h)
    }
    fn unlock_emoji(&mut self, _: u32, in_chat: bool) -> Result<Handle, String> {
        // As for sending: the hook goes in after the plugins start, and the log says if it was refused.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.emoji_unlock.insert(h.0, in_chat);
        self.publish_emoji_unlock();
        Ok(h)
    }
    fn sticker_bypass(&mut self, _: u32, gif_size: u32) -> Result<Handle, String> {
        // As for emoji: the hooks go in after the plugins start, the picker's only after the send
        // side's (so a sticker offered can be sent), and the log says if one was refused.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.sticker_bypass.insert(h.0, gif_size);
        self.publish_sticker_bypass();
        Ok(h)
    }
    fn transform_links(&mut self, _: u32, t: vinny::plugins::link_transform::Transforms) -> Result<Handle, String> {
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.transforms.insert(h.0, t);
        self.publish_transforms();
        Ok(h)
    }
    fn plain_folders(&mut self, _: u32) -> Result<Handle, String> {
        // The hook goes in after the plugins start; where it's refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.plain_folders.insert(h.0);
        self.publish_plain_folders();
        Ok(h)
    }
    fn server_list(&mut self, _: u32, item: vinny::core::ServerListItem) -> Result<Handle, String> {
        // The hook goes in after the plugins start; where it's refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.server_list.insert(h.0, item);
        self.publish_server_list();
        Ok(h)
    }
    fn reaction_faces(&mut self, _: u32, faces: vinny::core::ReactionFaces) -> Result<Handle, String> {
        // The hook goes in after the plugins start; where it's refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.reaction_faces.insert(h.0, faces);
        self.publish_reaction_faces();
        Ok(h)
    }
    fn message_clicks(&mut self, _: u32, clicks: vinny::core::MessageClicks) -> Result<Handle, String> {
        // The hook goes in after the plugins start; where it's refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.message_clicks.insert(h.0, clicks);
        self.publish_message_clicks();
        Ok(h)
    }
    fn folders(&mut self, _: u32, folders: vinny::core::Folders) -> Result<Handle, String> {
        // The hooks go in after the plugins start; where one is refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.folders.insert(h.0, folders);
        self.publish_folders();
        Ok(h)
    }
    fn hidden_channels(&mut self, _: u32, show: vinny::core::HiddenChannels) -> Result<Handle, String> {
        // The hooks go in after the plugins start; where one is refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.hidden_channels.insert(h.0, show);
        self.publish_hidden_channels();
        Ok(h)
    }
    fn pin_dms(&mut self, _: u32, pinned: vinny::plugins::pin_dms::Pinned) -> Result<Handle, String> {
        // The hooks go in after the plugins start; where one is refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.pin_dms.insert(h.0);
        if !self.quiet { crate::pin_dms::set(Some(pinned)); }
        Ok(h)
    }
    fn reviews(&mut self, _: u32, shown: vinny::plugins::review_db::Shown) -> Result<Handle, String> {
        // The hooks go in after the plugins start; where one is refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.reviews.insert(h.0);
        if !self.quiet { crate::review_api::follow(Some(shown)); }
        Ok(h)
    }
    fn menu_opener(&mut self, _: u32, opener: vinny::core::MenuOpener) -> Result<Handle, String> {
        // The hooks go in after the plugins start; where one is refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.menu_openers.insert(h.0);
        if !self.quiet { crate::menus::set_opener(h.0, Some(opener)); }
        Ok(h)
    }
    fn loading_quotes(&mut self, _: u32, quotes: vinny::plugins::loading_quotes::Quotes) -> Result<Handle, String> {
        // The hooks go in after the plugins start; where one is refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.loading_quotes.insert(h.0);
        if !self.quiet { crate::loading_quotes::set(Some(crate::loading_quotes::Settings { discord: quotes.discord, own: quotes.own })); }
        Ok(h)
    }
    fn intercept(&mut self, tag: u32, route: Route) -> Result<Handle, String> {
        // Only "you're typing" is on Vinny's own hooks so far (ops.typing).
        if route != Route::Typing { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.intercepts.insert(h.0, (tag, route));
        self.publish_intercepts();
        Ok(h)
    }
    fn mount(&mut self, _: u32, slot: &str) -> Result<Handle, String> {
        // Only the account panel's buttons are on Vinny's own hooks so far
        // (`panel`, which draws while the plugin is on).
        if slot != "account-actions" { return Err(NOT_YET.into()); }
        Ok(self.grant())
    }
    fn user_panel(&mut self, _: u32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn profile_section(&mut self, _: u32, _: &str, _: i32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn intercept_responses(&mut self, _: u32, _: Route) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn command(&mut self, tag: u32, name: &str, description: &str, params: &[Param]) -> Result<Handle, String> {
        // The hooks go in after the plugins start; where one is refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        if !self.quiet { crate::commands::add(h.0, tag, name, description, params); }
        Ok(h)
    }
    fn menu_action(&mut self, _: u32, _: MenuTarget, _: &str, _: &[&str]) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn message_action(&mut self, _: u32, _: &str, _: &[&str]) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn tweak(&mut self, id: &str) -> Result<Handle, String> {
        // The hooks go in after the plugins start; where one is refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) || !(TWEAKS.iter().any(|(t, _)| *t == id) || quick_reactions(id).is_some() || sound_volume(id).is_some() || crate::show_name::settings(id).is_some() || crate::irc_colors::settings(id).is_some() || crate::image_filename::settings(id).is_some() || crate::better_role_context::format(id).is_some() || crate::role_colors::settings(id).is_some() || crate::name_line::is_tweak(id) || crate::connections::settings(id).is_some() || crate::blur_nsfw::settings(id).is_some() || crate::dearrow::settings(id).is_some() || crate::gif_provider::settings(id).is_some() || vinny::plugins::shiki_codeblocks::settings(id).is_some() || new_accounts(id).is_some() || crate::super_reactions::limit(id).is_some() || crate::custom_idle::settings(id).is_some() || crate::char_counter::settings(id).is_some() || vinny::plugins::vc_narrator::settings(id).is_some() || crate::volume_booster::settings(id).is_some() || vinny::plugins::message_link_embeds::settings(id).is_some() || vinny::plugins::image_zoom::settings(id).is_some() || vinny::plugins::fix_images_quality::settings(id).is_some()) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.tweaks.insert(h.0, id.to_string());
        if !self.quiet { set_tweak(id, true); }
        Ok(h)
    }
    fn rewrite(&mut self, tag: u32, event: &str) -> Result<Handle, String> {
        // Changed when Discord starts parsing a batch (`gateway::parse`). The hook is
        // installed after the plugins start; where it's refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.rewrites.insert(h.0, (tag, event.to_string()));
        self.publish_rewrites();
        Ok(h)
    }
}

/// Vinny's own storage: a JSON object of string values (`~/Library/Application Support/Vinny/storage.json`).
pub type Store = BTreeMap<String, String>;

pub fn load_store(path: &std::path::Path) -> Result<(Store, Value), String> {
    let store: Store = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("invalid storage.json: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store::new(),
        Err(e) => return Err(e.to_string()),
    };
    let saved: Value = match store.get(STORE_PLUGINS) {
        Some(text) => serde_json::from_str(text).map_err(|e| format!("invalid plugin settings: {e}"))?,
        None => serde_json::json!({"version":1,"enabled":{},"options":{}}),
    };
    if !saved.is_object() || ["enabled", "options"].iter().any(|k| saved.get(k).is_some_and(|v| !v.is_object()))
        || saved["options"].as_object().is_some_and(|opts| opts.values().any(|v| !v.is_object())) {
        return Err("invalid plugin settings structure".into());
    }
    Ok((store, saved))
}

pub fn save_store(path: &std::path::Path, store: &Store) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(store)?)?;
    std::fs::rename(tmp, path)
}

pub struct Vinny {
    pub rt: Runtime,
    pub host: NativeHost,
    store_path: PathBuf,
    store_seen: Option<SystemTime>,
    held: Held,
    timers: Vec<(Instant, Vec<Effect>)>,
    /// How messages are to be drawn, not set yet, in the order asked (see [`Vinny::after_rewriting`]).
    looks: std::collections::VecDeque<Effect>,
    /// The runtime's generation at the last [`Vinny::follow_plugins`] (`u64::MAX`: never looked).
    generation: u64,
    /// The last READY and READY_SUPPLEMENTAL (reduced, see `ready.rs`), for
    /// plugins that start after they came.
    ready: Vec<(String, String, Option<u64>)>, // (event, json, the account it came to)
    /// The newest handle when those were last given out.
    served: u32,
    /// What to do with each answer still to come from the web, by number: who asked, and the
    /// number of the first request, for one that follows on another's answer.
    fetches: HashMap<u64, (&'static str, u64, vinny::core::ThenFx)>,
    /// The first request whose answer is being carried out now.
    following: Option<u64>,
    /// The newest request each message's translation came from: an older one that answers late
    /// doesn't take its place.
    translated: HashMap<u64, u64>,
    fetched: u64,
}

impl Vinny {
    pub fn boot(store_path: PathBuf) -> Vinny {
        let mut plugins = vinny::plugins::all();
        plugins.push(Box::<crate::my_plugins::Community>::default());
        let mut rt = Runtime::new(plugins);
        let store_seen = std::fs::metadata(&store_path).and_then(|m| m.modified()).ok();
        match load_store(&store_path) {
            Ok((_, saved)) => rt.load(&saved),
            Err(e) => crate::log(&e),
        }
        let mut host = NativeHost { data: store_path.parent().map(|d| d.join("plugin-data")), ..NativeHost::default() };
        rt.start_enabled(&mut host);
        Vinny { rt, host, store_path, store_seen, held: BTreeSet::new(), timers: vec![], looks: Default::default(), generation: u64::MAX, ready: vec![], served: 0, fetches: HashMap::new(), following: None, translated: HashMap::new(), fetched: 0 }
    }

    /// Writes only ever change one choice in what is on disk (`write_enabled`).
    /// Never echo a stale snapshot back.
    fn reload_if_changed(&mut self) {
        let now = std::fs::metadata(&self.store_path).and_then(|m| m.modified()).ok();
        if now == self.store_seen { return; }
        self.store_seen = now;
        self.reload();
    }

    /// If a choice couldn't be saved, shows what is on disk again.
    fn saved(&mut self, wrote: Result<(), String>) {
        if let Err(e) = wrote {
            crate::log(&format!("couldn't save settings: {e}"));
            self.reload();
        }
    }

    /// Puts what the plugins have now in place of the settings that wait for a restart. (Switches
    /// are that already: [`refresh`].)
    fn hold_back(&self, saved: &mut Value) {
        for (name, key) in self.held.iter().filter(|(_, key)| !key.is_empty()) {
            let now = self.rt.plugins().find(|p| p.name == *name).and_then(|p| p.config.get(key).cloned());
            if let Some(now) = now { saved["options"][*name][*key] = now; }
        }
    }

    /// Shows what is on disk and applies it, except what waits for a restart.
    fn reload(&mut self) {
        match load_store(&self.store_path) {
            Ok((_, mut saved)) => {
                {
                    let (mut rows, mut texts) = (shown(), texts());
                    // Read with those locked: no change can come between. Its own lock isn't kept.
                    let unsaved = unsaved().clone();
                    refresh(&mut rows, &mut texts, &mut saved, &self.held, &unsaved);
                }
                self.hold_back(&mut saved);
                self.rt.reload(&mut self.host, &saved);
            }
            Err(e) => crate::log(&e),
        }
    }

    /// Delivers one gateway event to the plugins subscribed to it; returns their effects.
    /// `me` is the account of the client the event came to.
    pub fn gateway(&mut self, event: &str, json: &str, me: Option<u64>) -> Vec<Effect> {
        if crate::friends::seen(event, json, me) { crate::server_list::friends_changed(); }
        crate::member_rows::seen(event, json, me);
        crate::platform_status::seen(event, json, me);
        crate::music_presence::seen(event, json, me);
        crate::user_voice_show::seen(event);
        crate::mention_avatars::seen(event);
        crate::role_colors::seen(event);
        crate::server_info::seen(event);
        crate::new_guild_settings::seen(event, json, me);
        crate::member_permissions::seen(event);
        if matches!(event, "READY" | "RELATIONSHIP_ADD" | "RELATIONSHIP_REMOVE") { crate::who_reacted::blocked_changed(); }
        crate::typing_list::seen(event, json, me);
        crate::member_count::seen(event, json, me);
        crate::super_reactions::seen(event, json, me);
        if crate::ready::is_ready(event) {
            // READY starts that account over; READY_SUPPLEMENTAL adds to it.
            // Each signed-in account keeps its own.
            self.ready.retain(|(e, _, m)| *m != me || (event != "READY" && e != event));
            self.ready.push((event.to_string(), json.to_string(), me));
        }
        self.deliver(event, json, 0, me)
    }

    /// Gives an event to the plugins that asked for it with a handle newer than `from`.
    fn deliver(&mut self, event: &str, json: &str, from: u32, me: Option<u64>) -> Vec<Effect> {
        let tags = NativeHost::since(&self.host.subs, event, from);
        // Plugins that rewrite events only see READY: it isn't theirs to change.
        let watching = if crate::ready::is_ready(event) { NativeHost::since(&self.host.rewrites, event, from) } else { vec![] };
        if tags.is_empty() && watching.is_empty() { return vec![]; }
        let data: Value = serde_json::from_str(json).unwrap_or(Value::Null);
        // Gateway payloads arrive whole ({"t","s","op","d"}) or as just "d".
        let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { &data };
        // READY is about the account it came to: "you" is its own user.
        let me = if event == "READY" { d["user"]["id"].as_str().and_then(|id| id.parse().ok()).or(me) } else { me };
        let mut fx: Vec<Effect> = tags.into_iter().flat_map(|t| self.rt.on_gateway(t, event, d, me)).collect();
        for t in watching { fx.extend(self.rt.on_rewrite(t, event, d, me).later); }
        fx.extend(self.rt.take_later());
        fx
    }

    /// What the plugins make of one gateway event before Discord parses it:
    /// the new (name, json), or None to leave it, with what they want done
    /// after. An event can be changed or turned into one other event; dropping
    /// events or adding more isn't possible (see [`vinny::core::Rewrite`]; they
    /// are kept, and the log says so).
    fn rewriting(&mut self, event: &str, json: &str, me: Option<u64>) -> Rewritten {
        let mut out = Rewritten::default();
        let mut tags = self.host.tags_for_rewrite(event);
        if tags.is_empty() || crate::ready::is_ready(event) { return out; }
        let Ok(data) = serde_json::from_str::<Value>(json) else { return out };
        // Gateway payloads arrive whole ({"t","s","op","d"}) or as just "d".
        let whole = data.get("op").is_some() && data.get("d").is_some();
        let mut d = if whole { data["d"].clone() } else { data.clone() };
        let mut name = event.to_string();
        let mut changed = false;
        // NoBlockedMessages keeps a new message out: no other plugin sees it either.
        if event == "MESSAGE_CREATE" && let Some(update) = crate::no_blocked::instead(me, &d) {
            (name, d, changed) = ("MESSAGE_UPDATE".into(), update, true);
            tags.clear();
        }
        for t in tags {
            let r = self.rt.on_rewrite(t, &name, &d, me);
            match r.verdict {
                RewriteVerdict::Keep => out.later.extend(r.later),
                // It can't be dropped (below): what was to follow the drop isn't done either.
                RewriteVerdict::Drop if r.enqueue.len() != 1 => {}
                _ => out.if_used.extend(r.later),
            }
            let extra = match r.verdict {
                RewriteVerdict::Keep => r.enqueue.len(),
                RewriteVerdict::Replace(v) => { d = v; changed = true; r.enqueue.len() }
                RewriteVerdict::Drop if r.enqueue.len() == 1 => {
                    let (n, v) = r.enqueue.into_iter().next().unwrap();
                    (name, d, changed) = (n, v, true);
                    0
                }
                RewriteVerdict::Drop => { crate::log(&format!("gateway: a plugin wanted a {event} dropped, which Vinny can't do yet; kept it")); r.enqueue.len() }
            };
            if extra > 0 { crate::log(&format!("gateway: {extra} event(s) a plugin added after a {event} were skipped (not possible yet)")); }
            if name != event { break; }
        }
        if !changed {
            if event == "MESSAGE_DELETE" { crate::log("gateway: a MESSAGE_DELETE went by unchanged: no plugin kept that message"); }
            if event == BULK { crate::log("gateway: a MESSAGE_DELETE_BULK went by unchanged: no plugin kept any of its messages"); }
            return out;
        }
        if event == BULK {
            // Counts only (D15).
            let count = |v: &Value| v["ids"].as_array().map_or(0, Vec::len);
            let (all, left) = (count(if whole { &data["d"] } else { &data }), if name == BULK { count(&d) } else { 0 });
            crate::log(&format!("gateway: a MESSAGE_DELETE_BULK of {all}: plugins kept {}, {left} left to delete", all.saturating_sub(left)));
        }
        let json = if whole {
            let mut data = data;
            data["d"] = d;
            if data.get("t").is_some() { data["t"] = Value::String(name.clone()); }
            data
        } else { d };
        out.event = Some((name, json.to_string()));
        out
    }

    /// [`Vinny::rewriting`] with Discord getting the answer in time.
    #[cfg(test)]
    fn rewrite_event(&mut self, event: &str, json: &str, me: Option<u64>) -> Option<(String, String)> {
        let mut r = self.rewriting(event, json, me);
        let event = r.event.take();
        self.after_rewriting(r, true);
        self.finish_looks();
        event
    }

    /// What plugins wanted done after an event, now that Discord's thread has
    /// their answer (`used`) or went on without it.
    fn after_rewriting(&mut self, r: Rewritten, used: bool) {
        let fx = r.later.into_iter().chain(if used { r.if_used } else { vec![] });
        // Each newly deleted message's look rewrites the file that remembers
        // them. A purge brings a hundred, and the next event waits for this
        // thread: the loop sets one look a turn.
        let (looks, rest): (Vec<_>, Vec<_>) = fx.partition(|e| matches!(e, Effect::MessageLook { .. }));
        self.looks.extend(looks);
        self.apply(rest);
    }

    fn next_look(&mut self) {
        if let Some(Effect::MessageLook { account, id, deleted, plain, edits, gone, gone_at }) = self.looks.pop_front() {
            crate::message_row::set(account, id, crate::message_row::Look { deleted, plain, edits, gone, gone_at });
        }
    }

    fn finish_looks(&mut self) { while !self.looks.is_empty() { self.next_look(); } }

    /// Carries out effects. Ones that need Discord's UI or API aren't on Vinny's own hooks yet.
    pub fn apply(&mut self, effects: Vec<Effect>) {
        // Messages Discord drops now: their look goes after them (`message_row::leaving`).
        let mut dropped = BTreeSet::new();
        for e in effects {
            match e {
                Effect::Notify { title, body, timeout, about } => {
                    // A count only: the text can name people (D15).
                    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    let title = titled(title, about, crate::gateway::screen_account());
                    if n <= 20 { crate::log(&format!("notifications: a plugin showed one ({n} this run)")); }
                    crate::notifications::plugin(title, body, timeout)
                }
                Effect::Toast(t) => crate::notifications::plugin("Vinny".into(), Some(t), Some(Duration::from_secs(3))),
                Effect::Copy(t) => copy(&t),
                Effect::OpenUrl(u) if u.starts_with("https://") || u.starts_with("http://") => crate::settings_page::open_outside(u.as_ref()),
                Effect::Fetch { .. } | Effect::Post { .. } => {
                    let (by, url, sends, then) = match e {
                        Effect::Fetch { url, then } => ("", url, None, then),
                        Effect::Post { by, url, body, then } => (by, url, Some(body), then),
                        _ => continue,
                    };
                    // On a thread of its own: this one answers every plugin's hooks meanwhile.
                    self.fetched += 1;
                    let n = self.fetched;
                    self.fetches.insert(n, (by, self.following.unwrap_or(n), then));
                    let asked = std::thread::Builder::new().name("vinny-fetch".into()).spawn(move || {
                        let (status, body) = if sends.is_some() && crate::send_wait::research_fails() { (0, NO_ANSWER.into()) } else { fetch(&url, sends.as_ref()) };
                        send(Work::Fetched(n, status, body));
                    });
                    if asked.is_err() { send(Work::Fetched(n, 0, NO_ANSWER.into())); }
                }
                // Not while a message of the plugin's waits: it would ask something else for it.
                // Then shown at once; applied and saved with the work after this, as a change on
                // the page is.
                Effect::SetOwnOption { by, key, value } if !by.is_empty() => crate::send_wait::own_setting(by, key, value),
                Effect::Delay { ms, then } => self.timers.push((Instant::now() + Duration::from_millis(ms as u64), then)),
                // After the ones still waiting: the last look asked for is the one that stays.
                // One that comes after its plugin stopped is nobody's.
                Effect::Translation { id, shown } if !self.host.translations.is_empty() => crate::translation_row::set(id, shown),
                Effect::MessageLook { account, id, deleted: false, .. } if dropped.contains(&(account, id)) => { self.finish_looks(); crate::message_row::leaving(account, id); }
                look @ Effect::MessageLook { .. } => { self.looks.push_back(look); self.finish_looks(); }
                Effect::DropMessage { account, channel_id, message_id } => if crate::forget::request(account, channel_id, message_id) { dropped.insert((account, message_id)); },
                Effect::Remember { plugin, value } => {
                    let Some(dir) = self.host.data.clone() else { continue };
                    // Whether it was saved, never what (it can name people, D15).
                    if let Err(e) = write_data(&dir, plugin, &value) { crate::log(&format!("plugin data: couldn't save {plugin}'s: {e}")); }
                }
                Effect::Enqueue { account, event, data } => {
                    // No account given: the one on screen (a menu click is in its window).
                    if let Err(e) = crate::inject::enqueue(account.or_else(crate::gateway::screen_account), &event, &data) {
                        crate::log(&format!("a plugin's {event} wasn't handed to Discord: {e}"));
                    }
                }
                Effect::Redraw(Some(id)) => crate::message_row::redraw_soon(id),
                other => crate::log(&format!("skipped effect ({NOT_YET}): {}", effect_name(&other))),
            }
        }
    }

    /// Keeps what Vinny changed in Discord for a plugin in step with that plugin
    /// running (D25): what switched-off plugins undo is done, CustomRPC's
    /// Streaming patch, MessageLogger's looks, and the hover toolbar's buttons.
    fn follow_plugins(&mut self) {
        // A plugin that stopped leaves no look behind.
        if self.rt.generation() != self.generation { self.finish_looks(); }
        let undone = self.rt.take_undone();
        if !undone.is_empty() { self.apply(undone); }
        crate::rpc::streaming(self.rt.is_running("CustomRPC"));
        crate::drive_upload::follow(self.rt.is_running("FakeNitro"));
        crate::timestamp_picker::follow(self.rt.is_running("SendTimestamps"));
        crate::translate_dialog::follow(self.rt.is_running("Translate"));
        crate::category_dialog::follow(self.rt.is_running("PinDMs"));
        crate::review_api::running(self.rt.is_running("ReviewDB"));
        crate::review_dialog::follow(self.rt.is_running("ReviewDB"));
        crate::review_card::follow(self.rt.is_running("ReviewDB"));
        crate::translation_row::follow(!self.host.translations.is_empty());
        crate::message_row::follow(self.rt.is_running("MessageLogger"));
        crate::name_line::follow(crate::name_extras::CHAT_PLUGINS.iter().any(|p| self.rt.is_running(p)));
        // A plugin started or stopped (or restarted, which resets what it
        // knows): the hover toolbar's buttons are asked again.
        if self.rt.generation() != self.generation {
            self.generation = self.rt.generation();
            HOVER_ANY.store(!self.rt.hover_button_tags().is_empty(), std::sync::atomic::Ordering::Relaxed);
            hover_changed(None);
            self.catch_up();
        }
    }

    /// A plugin that started after Discord connected, or restarted (a changed
    /// setting does that, and it clears what the plugin knew), gets the READY
    /// it missed. The others don't get it again.
    fn catch_up(&mut self) {
        let from = std::mem::replace(&mut self.served, self.host.next);
        let kept = std::mem::take(&mut self.ready);
        for (event, json, me) in &kept {
            let fx = self.deliver(event, json, from, *me);
            self.apply(fx);
        }
        self.ready = kept;
    }

    /// What is made of the web's answer to request `n`: nothing, if its plugin stopped meanwhile.
    fn answered(&mut self, n: u64, status: u16, body: &str) -> Vec<Effect> {
        let Some((by, first, then)) = self.fetches.remove(&n) else { return vec![] };
        if !by.is_empty() && !self.rt.is_running(by) { return vec![]; }
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (then.0)(status, body)));
        // One plugin's mistake mustn't end the thread all of them run on.
        let mut fx = answer.unwrap_or_else(|_| { crate::log(&format!("{by} failed on a web answer")); vec![] });
        // The runtime signs what a plugin returns, but not what its `then` does.
        for f in &mut fx {
            if let Effect::Post { by: whose, .. } | Effect::SetOwnOption { by: whose, .. } = f { if whose.is_empty() { *whose = by; } }
        }
        self.following = Some(first);
        if self.translated.len() > 1000 { self.translated.clear(); }
        fx.retain(|f| match f {
            Effect::Translation { id, .. } => { let last = self.translated.entry(*id).or_insert(first); *last = first.max(*last); *last == first }
            _ => true,
        });
        fx
    }

    /// Every setting of a plugin back to its default, or held back for a restart. All at once: the
    /// plugin restarts once, with none of what it had (one key at a time it would read the rest again).
    fn reset(&mut self, name: &'static str, values: &[(&'static str, Value)], live: bool) {
        for (key, _) in values {
            if live { self.held.remove(&(name, *key)); } else { self.held.insert((name, *key)); }
        }
        if !live { return; }
        let mut all = self.rt.save();
        for (key, value) in values { all["options"][name][*key] = value.clone(); }
        self.rt.reload(&mut self.host, &all);
    }

    /// Applies changed settings, or holds them back for a restart, and saves them in one write.
    fn set_values(&mut self, name: &'static str, changes: Vec<Change>) {
        for c in &changes {
            if c.live { self.held.remove(&(name, c.key)); } else { self.held.insert((name, c.key)); }
        }
        let live: Vec<&Change> = changes.iter().filter(|c| c.live).collect();
        let read_at_use = self.rt.plugins().find(|p| p.name == name).map(|p| p.live).unwrap_or_default();
        if live.iter().filter(|c| !read_at_use.contains(&c.key)).count() > 1 {
            // All at once: the plugin restarts once, and never runs with only some of them.
            let mut all = self.rt.save();
            for c in live { all["options"][name][c.key] = c.value.clone(); }
            self.rt.reload(&mut self.host, &all);
        } else {
            for c in live { self.rt.set_option(&mut self.host, name, c.key, c.value.clone()); }
        }
        let keys: Vec<_> = changes.iter().map(|c| c.key).collect();
        let wrote = write_options(&self.store_path, name, changes.into_iter().map(|c| (c.key, c.value)).collect());
        written(name, keys.into_iter());
        self.saved(wrote);
    }

    /// What running plugins make of outgoing text.
    pub fn outgoing(&self, kind: Outgoing, text: &str, place: Place, emoji: Option<&EmojiFacts>, sticker: Option<&StickerFacts>, again: &Again) -> Verdict {
        // Said about an earlier message whose answer came too late, it isn't about this one.
        crate::my_plugins::stopped_it();
        let offset_min = |at_ms: u64| crate::rpc::local_offset_s((at_ms / 1000) as i64).map(|s| (s / 60) as i32);
        let clock = Clock { now_ms: self.host.now_ms(), offset_min: &offset_min, place, emoji, sticker, confirmed: again.confirmed, answer: again.answer.as_ref(), cant_wait: again.cant_wait };
        self.rt.outgoing(kind, &self.host.tags_for_outgoing(kind), text, &clock)
    }

    /// The vinny thread's loop.
    pub fn run(mut self, rx: Receiver<Work>) {
        let (mut seen, mut delivered, mut last_report) = (0u64, 0u64, Instant::now());
        loop {
            if last_report.elapsed() >= Duration::from_secs(30) && seen > 0 {
                crate::log(&format!("gateway: {seen} events seen, {delivered} delivered to plugins (last 30 s)"));
                (seen, delivered, last_report) = (0, 0, Instant::now());
            }
            crate::auto_dnd::tick();
            crate::ignore_activities::tick();
            let wait = self.timers.iter().map(|(at, _)| at.saturating_duration_since(Instant::now())).min().unwrap_or(Duration::from_secs(2)).min(Duration::from_secs(2));
            let wait = if self.looks.is_empty() { wait } else { Duration::ZERO };
            match rx.recv_timeout(wait) {
                Ok(Work::Rewrite(events, me, reply)) => {
                    let mut done: Vec<Rewritten> = events.iter().map(|(name, json)| self.rewriting(name, json, me)).collect();
                    let used = reply.give(done.iter_mut().map(|r| r.event.take()).collect());
                    for r in done { self.after_rewriting(r, used); }
                }
                Ok(Work::MenuPlan(subject, reply)) => {
                    let _ = reply.try_send(self.rt.menu_plan(&subject));
                }
                Ok(Work::Clicked(fx)) => self.apply(fx.into_iter().map(|e| match e {
                    Simple::Copy(t) => Effect::Copy(t),
                    Simple::Toast(t) => Effect::Toast(t),
                    Simple::OpenUrl(u) => Effect::OpenUrl(u),
                }).collect()),
                Ok(Work::MenuClick(tag, subject)) => {
                    let fx = self.rt.on_menu_item(tag, &subject);
                    self.apply(fx);
                }
                Ok(Work::HoverButtons(subject, reply)) => {
                    let buttons = self.rt.hover_buttons(&subject);
                    if let Some(id) = subject.message_id {
                        hover_answer((id, subject.text.is_some()), buttons.clone());
                        // The toolbar was drawn without them: draw it again.
                        if reply.try_send(buttons).is_err() { crate::message_row::redraw_soon(id); }
                    }
                }
                Ok(Work::HoverClick(tag, subject)) => {
                    let fx = self.rt.on_hover_button(tag, &subject);
                    self.apply(fx);
                }
                Ok(Work::Gateway(events, me)) => {
                    for (name, json) in events {
                        seen += 1;
                        if !self.host.tags_for(&name).is_empty() { delivered += 1; }
                        let fx = self.gateway(&name, &json, me);
                        self.apply(fx);
                    }
                }
                Ok(Work::Command(tag, args, reply)) => { let _ = reply.try_send(self.rt.on_command(tag, &args, Place::default())); }
                Ok(Work::Request(route, reply)) => {
                    let req = RequestInfo { now_ms: self.host.now_ms(), ..RequestInfo::default() };
                    let v = self.host.tags_for_route(route).into_iter()
                        .map(|t| self.rt.on_request(t, route, &req))
                        .find(|v| *v != RequestVerdict::Keep)
                        .unwrap_or(RequestVerdict::Keep);
                    let _ = reply.try_send(v);
                }
                Ok(Work::Outgoing(kind, text, place, emoji, sticker, again, reply)) => { let _ = reply.try_send(self.outgoing(kind, &text, place, emoji.as_ref(), sticker.as_ref(), &again)); }
                Ok(Work::Fetched(n, status, body)) => {
                    let next = self.answered(n, status, &body);
                    self.apply(next);
                    self.following = None;
                }
                Ok(Work::Live(name, on)) => {
                    self.rt.set_enabled(&mut self.host, name, on);
                    self.held.remove(&(name, ""));
                    let wrote = write_enabled(&self.store_path, name, on);
                    written(name, [""].into_iter());
                    self.saved(wrote);
                }
                Ok(Work::Reset(name, values, live)) => {
                    self.reset(name, &values, live);
                    let keys: Vec<_> = values.iter().map(|(key, _)| *key).collect();
                    let wrote = write_options(&self.store_path, name, values);
                    written(name, keys.into_iter());
                    self.saved(wrote);
                }
                Ok(Work::SetValues(name, changes)) => self.set_values(name, changes),
                Ok(Work::MyPlugins) => for on in [false, true] { self.rt.set_enabled(&mut self.host, crate::my_plugins::NAME, on); },
                Ok(Work::SetEnabled(name, on)) => {
                    self.held.insert((name, ""));
                    let wrote = write_enabled(&self.store_path, name, on);
                    written(name, [""].into_iter());
                    self.saved(wrote);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            let due: Vec<Vec<Effect>> = { let (due, keep) = std::mem::take(&mut self.timers).into_iter().partition(|(at, _)| *at <= now); self.timers = keep; due.into_iter().map(|(_, f)| f).collect() };
            for fx in due { self.apply(fx); }
            self.next_look();
            self.reload_if_changed();
            self.follow_plugins();
        }
    }
}

/// The tweaks Vinny's own hooks can do, and their switches.
const TWEAKS: &[(&str, fn(bool))] = &[
    ("all-message-buttons", crate::all_message_buttons::set),
    ("relative-times-down", crate::relative_time::set),
    ("plain-status-shapes", crate::status_shapes::set),
    ("still-typing-dots", crate::typing_dots::set),
    ("hide-blocked-messages", crate::no_blocked::set),
    ("hide-ignored-messages", crate::no_blocked::set_ignored),
    ("keep-out-blocked-messages", crate::no_blocked::set_keep_out),
    ("expand-profile-roles", crate::expand_roles::set),
    ("stay-in-idle-calls", crate::call_idle::set),
    // The button reads the plugin's own switch (`composer.rs`).
    ("preview-message", |_| {}),
    ("jump-to-top", crate::jump_to_top::set),
    ("no-f1", crate::no_f1::set),
    ("no-onboarding-delay", crate::onboarding_delay::set),
    ("hide-friend-request-count", crate::pending_counts::set_friends),
    ("hide-message-request-count", crate::pending_counts::set_messages),
    ("hide-offer-count", crate::pending_counts::set_offers),
    ("copy-user-urls", crate::menu_plugins::set_user_urls),
    ("replace-google-search", crate::menu_plugins::set_search),
    ("reverse-image-search", crate::picture_menu::set),
    ("copy-emoji-markdown", crate::emoji_menu::set),
    ("view-raw", crate::raw_dialog::set),
    ("fetch-mentioned-users", crate::valid_user::set),
    ("fetch-replied-message", crate::valid_reply::set),
    ("better-role-dot", crate::better_role_dot::set),
    ("keep-current-channel", crate::keep_channel::set),
    ("streamer-mode-on-stream", crate::streamer_on_stream::set),
    ("one-ping-user-dms", crate::one_ping::set_user_dms),
    ("one-ping-group-dms", crate::one_ping::set_group_dms),
    ("one-ping-mentions", crate::one_ping::set_mentions),
    ("one-ping-everyone", crate::one_ping::set_everyone),
    ("better-upload-button", crate::better_upload_button::set),
    ("voice-messages", crate::voice_messages::set),
    ("no-masked-url-paste", crate::no_masked_url_paste::set),
    ("better-search", crate::better_search::set),
    ("secret-ringtone", crate::secret_ringtone::set),
    ("secret-ringtone-snow", crate::secret_ringtone::set_only_snow),
    ("better-gif-alt-text", crate::gif_alt_text::set),
    ("super-react-default", crate::super_reactions::set_default),
    ("sort-friend-requests", crate::sort_friend_requests::set),
    ("auto-dnd", crate::auto_dnd::set),
    ("ignore-activities", crate::ignore_activities::set),
    ("experiments", crate::experiments::set),
    (vinny::plugins::music_rich_presence::TWEAK, crate::music_presence::set),
    ("expression-manager", crate::expression_manager::set),
    ("fake-profile-themes", |on| crate::profile_themes::set_fake(on, true)),
    ("fake-profile-themes-first", |on| crate::profile_themes::set_fake(on, false)),
    ("always-animate", crate::always_animate::set),
    ("spotify-controls", crate::spotify_controls::set),
    ("spotify-controls-hover", crate::spotify_controls::set_hover),
    ("spotify-controls-uris", crate::spotify_controls::set_uris),
    ("spotify-controls-restart", crate::spotify_controls::set_restart),
    ("youtube-block-ads", crate::youtube_embeds::set_block_ads),
    ("youtube-fix-blocked", crate::youtube_embeds::set_fix_blocked),
    ("account-panel-server", |on| crate::account_panel::set(on, false)),
    ("account-panel-server-first", |on| crate::account_panel::set(on, true)),
    ("better-role-dot-both", crate::better_role_dot::set_both),
    ("better-role-dot-profile", crate::better_role_dot::set_profile),
    ("hide-media", crate::hide_media::set),
    ("add-attachments", crate::add_attachments::set),
    ("direct-download", crate::direct_download::set),
    ("image-link", crate::image_link::set),
    ("voice-download", crate::voice_download::set),
    ("picture-in-picture", |on| crate::picture_in_picture::set(on, false)),
    ("picture-in-picture-loop", |on| crate::picture_in_picture::set(on, true)),
    ("copy-file-contents", crate::copy_file_contents::set),
    ("permissions-viewer", crate::member_permissions::set),
    ("server-info", crate::server_info::set),
    ("new-guild-settings", crate::new_guild_settings::set),
    ("view-icons", crate::view_icons::set),
    ("unsuppress-embeds", crate::suppress_embeds::set),
    ("silent-messages", crate::silent_message::set),
    ("reply-ping", crate::reply_ping::set),
    ("quick-reply", crate::quick_reply::set),
    ("full-search-context", crate::full_search_context::set),
    ("custom-commands", crate::custom_commands::set),
    ("edit-users", crate::edit_users::set),
    ("reply-timestamp", crate::reply_timestamp::set),
    ("gif-paste", crate::gif_paste::set),
    ("anonymous-file-names", crate::file_names::set),
    ("typing-tweaks", |on| crate::typing_tweaks::set(crate::typing_tweaks::ON, on)),
    ("typing-tweaks-avatars", |on| crate::typing_tweaks::set(crate::typing_tweaks::AVATARS, on)),
    ("typing-tweaks-colours", |on| crate::typing_tweaks::set(crate::typing_tweaks::COLOURS, on)),
    ("typing-tweaks-several", |on| crate::typing_tweaks::set(crate::typing_tweaks::SEVERAL, on)),
    ("typing-indicator", |on| crate::typing_list::set(crate::typing_list::ON, on)),
    ("typing-indicator-elsewhere", |on| crate::typing_list::set(crate::typing_list::ELSEWHERE, on)),
    ("typing-indicator-muted", |on| crate::typing_list::set(crate::typing_list::MUTED, on)),
    ("typing-indicator-ignored", |on| crate::typing_list::set(crate::typing_list::IGNORED, on)),
    ("typing-indicator-blocked", |on| crate::typing_list::set(crate::typing_list::BLOCKED, on)),
    ("typing-indicator-avatars", |on| crate::typing_list::set(crate::typing_list::AVATARS, on)),
    ("typing-indicator-dots", |on| crate::typing_list::set(crate::typing_list::DOTS, on)),
    ("timeout-left-in-tooltip", crate::timeout_left::set_tooltip),
    ("timeout-left-beside", crate::timeout_left::set_beside),
    ("show-hidden-timeouts", crate::show_hidden_things::set_timeouts),
    ("show-hidden-invites-paused", crate::show_hidden_things::set_paused),
    ("show-hidden-mod-view", crate::show_hidden_things::set_mod_view),
    ("platform-indicators-list", crate::platform_status::set_list),
    ("platform-indicators-messages", crate::platform_status::set_messages),
    ("platform-indicators-badges", crate::platform_status::set_badges),
    ("platform-indicators-phone", crate::mobile_status::set),
    ("account-age-list", crate::account_age::set_list),
    ("account-age-messages", crate::account_age::set_messages),
    ("owner-crown", crate::member_rows::set_crown),
    ("no-profile-themes", crate::profile_themes::set),
    ("member-count-tooltip", |on| crate::member_count::set(crate::member_count::IN_TIP, on)),
    ("member-count-list", |on| crate::member_count::set(crate::member_count::IN_LIST, on)),
    ("member-count-voice", |on| crate::member_count::set(crate::member_count::IN_VOICE, on)),
    ("mutual-group-dms", crate::mutual_groups::set),
    ("call-timer", |on| crate::call_timer::set(&crate::call_timer::ON, on)),
    ("call-timer-human", |on| crate::call_timer::set(&crate::call_timer::HUMAN, on)),
    ("call-timer-card", |on| crate::call_timer::set(&crate::call_timer::CARD_ON, on)),
    ("bigger-stream-preview", crate::stream_preview::set),
    ("sticker-paste", crate::sticker_send::set_paste),
    ("voice-double-click", crate::vc_double_click::set),
    ("reveal-all-spoilers", crate::reveal_spoilers::set),
    ("jump-without-unblock", crate::no_unblock_to_jump::set),
    ("show-spammer-messages", |on| { crate::no_blocked::set_spam(on); crate::no_unblock_to_jump::set_spam(on); }),
    ("always-trust-domain", crate::always_trust::set_domain),
    ("always-trust-file", crate::always_trust::set_file),
    ("open-in-app-spotify", crate::open_in_app::set_spotify),
    ("open-in-app-steam", crate::open_in_app::set_steam),
    ("open-in-app-epic", crate::open_in_app::set_epic),
    ("open-in-app-tidal", crate::open_in_app::set_tidal),
    ("open-in-app-itunes", crate::open_in_app::set_itunes),
    ("gif-picker-favorites", crate::gif_favorites::set),
    ("emoji-search-only-default", crate::emoji_search::set_only_default),
    ("emoji-search-only-here", crate::emoji_search::set_only_here),
    ("mention-avatars", crate::mention_avatars::set),
    ("mention-avatars-no-at", crate::mention_avatars::set_no_at),
    ("user-voice-profile", crate::user_voice_show::set_profiles),
    ("user-voice-list", crate::user_voice_show::set_list),
    ("user-voice-messages", crate::user_voice_show::set_messages),
    ("favorite-emoji-first", crate::emoji_search::set_favorites_first),
];

/// The number in MoreQuickReactions' tweak.
fn quick_reactions(id: &str) -> Option<u8> { id.strip_prefix("quick-reactions-")?.parse().ok() }
/// The percentage in NotificationVolume's.
fn sound_volume(id: &str) -> Option<u8> { id.strip_prefix("sound-volume-")?.parse().ok() }
/// The days in AccountAge's.
fn new_accounts(id: &str) -> Option<u64> { id.strip_prefix("account-age-new-")?.parse().ok() }

fn set_tweak(id: &str, on: bool) {
    if let Some(n) = quick_reactions(id) { return crate::quick_reactions::set(on.then_some(n)); }
    if let Some(p) = sound_volume(id) { return crate::sound_volume::set(on.then_some(p)); }
    if let Some(s) = crate::show_name::settings(id) { return crate::show_name::set(on.then_some(s)); }
    if let Some(s) = crate::role_colors::settings(id) { return crate::role_colors::set(on.then_some(s)); }
    if let Some(original) = vinny::plugins::fix_images_quality::settings(id) { return crate::image_quality::set(on.then_some(original)); }
    if let Some(full) = crate::image_filename::settings(id) { return crate::image_filename::set(on.then_some(full)); }
    if let Some(format) = crate::better_role_context::format(id) { return crate::better_role_context::set(on.then_some(format)); }
    if let Some(s) = crate::irc_colors::settings(id) { return crate::irc_colors::set(on.then_some(s)); }
    if crate::name_line::set(id, on) { return; }
    if let Some(p) = crate::gif_provider::settings(id) { return crate::gif_provider::set(on.then_some(p)); }
    if let Some(s) = crate::connections::settings(id) { return crate::connections::set(on.then_some(s)); }
    if let Some(s) = crate::blur_nsfw::settings(id) { return crate::blur_nsfw::set(on.then_some(s)); }
    if let Some(s) = crate::dearrow::settings(id) { return crate::dearrow::set(on.then_some(s)); }
    if let Some(s) = vinny::plugins::shiki_codeblocks::settings(id) { return crate::code_blocks::set(on.then_some(s)); }
    if let Some(s) = crate::char_counter::settings(id) { return crate::char_counter::set(on.then_some(s)); }
    if let Some(s) = vinny::plugins::message_link_embeds::settings(id) { return crate::message_link_embeds::set(on.then_some(s)); }
    if let Some(s) = vinny::plugins::image_zoom::settings(id) { return crate::image_zoom::set(on.then_some(s)); }
    if let Some(s) = vinny::plugins::vc_narrator::settings(id) { return crate::narrator::set(on.then_some(s)); }
    if let Some(s) = crate::custom_idle::settings(id) { return crate::custom_idle::set(on.then_some(s)); }
    if let Some(n) = crate::super_reactions::limit(id) { return crate::super_reactions::set_limit(on.then_some(n)); }
    if let Some(t) = crate::volume_booster::settings(id) { return crate::volume_booster::set(on.then_some(t)); }
    if let Some(days) = new_accounts(id) { return crate::account_age::set_new_days(if on { days } else { 0 }); }
    if let Some((_, set)) = TWEAKS.iter().find(|(t, _)| *t == id) { set(on); }
}

/// Starts the vinny thread; hooks reach it with [`send`].
/// Answers (or hangs up) once the plugins have started.
pub fn start(store_path: PathBuf) -> std::sync::mpsc::Receiver<()> {
    let (started, answer) = std::sync::mpsc::channel();
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = TX.set(Mutex::new(tx));
    let spawned = std::thread::Builder::new().name("vinny".into()).spawn(move || {
        let mut v = Vinny::boot(store_path);
        let _ = started.send(());
        let rows = describe(&v.rt);
        *shown() = rows;
        let (running, total) = (v.rt.plugins().filter(|p| p.running).count(), v.rt.plugins().count());
        crate::log(&format!("Vinny {} running natively on its own hooks: {running} of {total} plugins started", vinny::VERSION));
        v.follow_plugins();
        v.run(rx);
    });
    if let Err(e) = spawned { crate::log(&format!("couldn't start the vinny thread: {e}")); }
    answer
}

/// An effect's name, for the log: never what is in it.
fn effect_name(e: &Effect) -> &'static str {
    match e {
        Effect::Copy(_) => "Copy", Effect::Toast(_) => "Toast", Effect::InsertComposer(_) => "InsertComposer", Effect::OpenUrl(_) => "OpenUrl",
        Effect::Notify { .. } => "Notify", Effect::Translation { .. } => "Translation", Effect::Fetch { .. } => "Fetch", Effect::Post { .. } => "Post", Effect::Sql { .. } => "Sql", Effect::Refresh => "Refresh",
        Effect::SetOwnOption { .. } => "SetOwnOption", Effect::ShowImage { .. } => "ShowImage", Effect::ShowCode { .. } => "ShowCode",
        Effect::Delay { .. } => "Delay", Effect::Enqueue { .. } => "Enqueue", Effect::Redraw(_) => "Redraw", Effect::Request { .. } => "Request", Effect::MessageLook { .. } => "MessageLook",
        Effect::DropMessage { .. } => "DropMessage", Effect::Remember { .. } => "Remember",
    }
}

fn copy(text: &str) {
    // Without a locale, as in an app opened from the Dock, pbcopy reads the text as Mac Roman.
    if let Ok(mut c) = std::process::Command::new("/usr/bin/pbcopy").env("LC_CTYPE", "UTF-8").stdin(std::process::Stdio::piped()).spawn() {
        if let Some(mut i) = c.stdin.take() { let _ = i.write_all(text.as_bytes()); }
        let _ = c.wait();
    }
}

/// Why there is no answer, where nothing more is known.
pub(crate) const NO_ANSWER: &str = "no answer";

/// Asks the web: its (status, body). Without an answer the status is 0 and the body says why, in
/// words of Vinny's own. The address is never logged or told: it can hold what someone wrote
/// (D15). Neither is the key a [`Body::Json`] goes with.
pub fn fetch(url: &str, body: Option<&Body>) -> (u16, String) {
    let asked = || match body {
        Some(Body::Json { json, secret }) => match research_origin() {
            Some(origin) => ask_json(&at_origin(url, origin), json, secret),
            None => ask_json(url, json, secret),
        },
        Some(Body::Form(form)) => answer(ureq::post(url).timeout(WEB_LIMIT).set("Content-Type", "application/x-www-form-urlencoded").send_string(form)),
        None => answer(ureq::get(url).timeout(WEB_LIMIT).call()),
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(asked)).unwrap_or_else(|_| (0, NO_ANSWER.into()))
}

const WEB_LIMIT: Duration = Duration::from_secs(15);

fn answer(asked: Result<ureq::Response, ureq::Error>) -> (u16, String) {
    match asked {
        Ok(r) => (r.status(), r.into_string().unwrap_or_default()),
        Err(ureq::Error::Status(code, r)) => (code, r.into_string().unwrap_or_default()),
        Err(ureq::Error::Transport(t)) => {
            // Only its kind: the rest of the error can hold the address or a header.
            crate::log(&format!("fetch: {:?}", t.kind()));
            (0, no_answer(t.kind()).into())
        }
    }
}

/// POSTs JSON with the user's key in a header. A redirect isn't followed, as the key would go
/// along to wherever it points: it comes back as the answer (3xx).
fn ask_json(url: &str, json: &str, (header, key): &(&'static str, String)) -> (u16, String) {
    // What ureq takes in a header; it would refuse the rest with the key in its error.
    if !key.bytes().all(|b| matches!(b, b' '..=b'~' | b'\t')) {
        crate::log("fetch: the key has characters no header can have; nothing was asked");
        return (0, "the key has characters that can't be sent".into());
    }
    answer(ureq::AgentBuilder::new().redirects(0).build().post(url).timeout(WEB_LIMIT).set("Content-Type", "application/json").set(header, key).send_string(json))
}

fn no_answer(kind: ureq::ErrorKind) -> &'static str {
    use ureq::ErrorKind::*;
    match kind {
        Dns => "the server wasn't found",
        ConnectionFailed => "the server couldn't be reached",
        Io => "the connection was lost or took too long",
        BadStatus | BadHeader => "the server's answer couldn't be read",
        InvalidProxyUrl | ProxyConnect | ProxyUnauthorized => "the proxy couldn't be used",
        _ => NO_ANSWER,
    }
}

/// `http://127.0.0.1:<port>` or `http://localhost:<port>`, and nothing else: no path, no user, no
/// other host.
fn local_origin(value: &str) -> Option<&str> {
    let value = value.trim();
    let port = value.strip_prefix("http://127.0.0.1:").or_else(|| value.strip_prefix("http://localhost:"))?;
    let fine = (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p != 0);
    fine.then_some(value)
}

/// `url` with `origin` in place of its own: the path stays.
fn at_origin(url: &str, origin: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    format!("{origin}{}", rest.find('/').map_or("/", |i| &rest[i..]))
}

/// Research only: `VINNY_RESEARCH_TRANSLATE=http://127.0.0.1:<port>` sends the requests that go
/// with a key (DeepL, Kagi) to a stand-in on this Mac. Unset in a plain launch: nothing changes.
fn research_origin() -> Option<&'static str> {
    static ORIGIN: OnceLock<Option<String>> = OnceLock::new();
    ORIGIN.get_or_init(|| {
        let set = std::env::var("VINNY_RESEARCH_TRANSLATE").ok()?;
        let origin = local_origin(&set).map(String::from);
        crate::log(if origin.is_some() { "research: VINNY_RESEARCH_TRANSLATE: DeepL and Kagi are asked on this Mac instead" }
            else { "research: VINNY_RESEARCH_TRANSLATE isn't http://127.0.0.1:<port>: ignored" });
        origin
    }).as_deref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_answer_does_not_take_another_plugins_button_away() {
        use vinny::core::HoverIcon;
        let b = |plugin| HoverButton { plugin, tag: 1, label: "Test", icon: HoverIcon::History };
        let mut known = Hover::new();
        assert_eq!(hover_known(&known, (1, false)), (vec![], false));
        known.insert((1, false), vec![b("MessageLogger")]);
        assert_eq!(hover_known(&known, (1, false)), (vec![b("MessageLogger")], true), "while the text is read");
        assert_eq!(hover_known(&known, (1, true)), (vec![b("MessageLogger")], false), "the text is there: asked again, meanwhile the same button");
        known.insert((1, true), vec![b("MessageLogger"), b("Translate")]);
        assert_eq!(hover_known(&known, (1, true)), (vec![b("MessageLogger"), b("Translate")], true));
        assert_eq!(hover_known(&known, (2, true)), (vec![], false), "another message's");
    }

    /// "Share my activity" is written to Discord only when you switch "Is
    /// enabled" on the settings page. Vinny setting it to match Discord (the
    /// panel's `follow`, the controller button) writes nothing back: a value
    /// read before Discord had your account's settings once turned sharing
    /// off on the account (2026-12-18). The only test that touches `SHOWN`.
    #[test]
    fn only_your_switch_writes_activity_sharing() {
        let mut row = PluginRow::sample("GameActivityToggle", "", "", true, false);
        row.settings.push(Setting { key: "isEnabled", title: "", description: "", id: "", value: Some(true), applied: Some(true),
            default: Some(true), live: true, shown_when: None, kind: Kind::Switch });
        *shown() = vec![row];
        let asked = || crate::panel::APPLY_ASKED.load(std::sync::atomic::Ordering::Relaxed);
        let before = asked();
        set_named_setting("GameActivityToggle", "isEnabled", false);
        assert_eq!(named_setting("GameActivityToggle", "isEnabled"), Some(false));
        assert_eq!(toggle_named_setting("GameActivityToggle", "isEnabled"), Some(true));
        assert_eq!(asked(), before, "matching Discord writes nothing to it");
        assert_eq!(toggle_setting(0, 0), Some(("GameActivityToggle", "isEnabled", false)));
        assert_eq!(asked(), before + 1, "your switch does");
        shown().clear();
    }

    const READY: &str = r#"{"user":{"id":"1","premium_type":0},"relationships":[{"id":"9","type":2}],"guilds":[{"id":"100","emojis":[{"id":"500"}],"channels":[{"id":"201","nsfw":true}]},{"id":"101","emojis":[{"id":"600"}]}]}"#;

    #[test]
    fn a_late_answer_from_the_web_changes_nothing() {
        let (mut v, path) = vinny_with("late-web", &["Translate"]);
        let then = |n: u64, text: &'static str| ("Translate", n, vinny::core::ThenFx::new(move |_, _| vec![Effect::Translation { id: 1, shown: Some(vinny::core::Translated { text: text.into(), from: "x".into() }) }]));
        for (n, t) in [(1, "old"), (2, "new"), (3, "off")] { v.fetches.insert(n, then(n, t)); }
        assert_eq!(v.answered(2, 200, "").len(), 1);
        assert!(v.answered(1, 200, "").is_empty(), "asked earlier, answered later");
        assert!(v.answered(1, 200, "").is_empty(), "answered once");
        v.rt.set_enabled(&mut v.host, "Translate", false);
        assert!(v.answered(3, 200, "").is_empty(), "its plugin was switched off");
        assert!(v.fetches.is_empty());
        let _ = std::fs::remove_file(path);
    }

    /// Vinny with these plugins on, saving to a file of its own.
    fn vinny_with(test: &str, on: &[&str]) -> (Vinny, PathBuf) {
        let dir = std::env::temp_dir().join(format!("vinny-{test}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("storage.json");
        let enabled: serde_json::Map<String, Value> = on.iter().map(|n| (n.to_string(), true.into())).collect();
        std::fs::write(&path, serde_json::json!({ STORE_PLUGINS: serde_json::json!({"enabled": enabled, "options": {}}).to_string() }).to_string()).unwrap();
        let mut v = Vinny::boot(path);
        v.host.quiet = true;
        (v, dir)
    }

    /// What Discord says about the emoji 600 of server 101, sent in server 100 without Nitro.
    fn emoji_of_another_server() -> EmojiFacts {
        let e = vinny::core::EmojiFact { id: 600, server: 101, name: "x".into(), animated: false, available: true, managed: false, my_role: false, no_subscription: false };
        EmojiFacts { nitro: false, server: Some(100), external: true, embed: true, emojis: vec![e] }
    }

    #[test]
    fn fake_nitro_opens_discords_emoji_checks_as_vencord() {
        let (mut v, dir) = vinny_with("emoji-unlock", &[]);
        assert_eq!(unlock_flags(&v.host.emoji_unlock), 0, "off: Discord's own answers");
        // Vencord's role-subscription patch has no setting; its bypass is a setting.
        v.rt.set_option(&mut v.host, "FakeNitro", "enableEmojiBypass", false.into());
        v.rt.set_enabled(&mut v.host, "FakeNitro", true);
        assert_eq!(unlock_flags(&v.host.emoji_unlock), UNLOCK_ROLE_SUBSCRIPTIONS, "on without the bypass: role subscriptions only");
        assert!(v.host.emoji_facts.is_empty(), "and nothing is asked when sending");
        v.rt.set_option(&mut v.host, "FakeNitro", "enableEmojiBypass", true.into());
        assert_eq!(unlock_flags(&v.host.emoji_unlock), UNLOCK_ROLE_SUBSCRIPTIONS | UNLOCK_IN_CHAT, "the bypass switched on counts at once");
        assert_eq!(v.host.emoji_unlock.len(), 1, "one ask, not one per restart");
        v.rt.set_enabled(&mut v.host, "FakeNitro", false);
        assert_eq!(unlock_flags(&v.host.emoji_unlock), 0, "off again: Discord's own answers");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fake_nitro_transforms_only_while_on() {
        let (mut v, dir) = vinny_with("link-transform", &[]);
        assert!(v.host.transforms.is_empty(), "off: links are drawn as Discord draws them");
        v.rt.set_enabled(&mut v.host, "FakeNitro", true);
        let bits = |v: &Vinny| v.host.transforms.values().fold(0, |b, t| b | t.bits());
        assert_eq!(bits(&v), 1 | 2, "Vencord's defaults: emojis and stickers, no compound sentences");
        v.rt.set_option(&mut v.host, "FakeNitro", "transformCompoundSentence", true.into());
        assert_eq!((bits(&v), v.host.transforms.len()), (1 | 2 | 4, 1), "one ask, with the change");
        v.rt.set_option(&mut v.host, "FakeNitro", "transformEmojis", false.into());
        v.rt.set_option(&mut v.host, "FakeNitro", "transformStickers", false.into());
        assert!(v.host.transforms.is_empty(), "both off: nothing to ask for");
        v.rt.set_option(&mut v.host, "FakeNitro", "transformEmojis", true.into());
        v.rt.set_enabled(&mut v.host, "FakeNitro", false);
        assert!(v.host.transforms.is_empty(), "switched off: Discord's drawing again");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fake_nitro_goes_by_what_discord_says() {
        let (mut v, dir) = vinny_with("emoji-facts", &[]);
        let facts = emoji_of_another_server();
        let send = |v: &Vinny, facts| v.outgoing(Outgoing::Send, "<:x:600>", Place { channel: Some(201), guild: Some(100) }, facts, None, &Again::default());
        assert_eq!(send(&v, Some(&facts)), Verdict::Keep, "off");
        v.rt.set_enabled(&mut v.host, "FakeNitro", true);
        assert_eq!(v.host.emoji_facts.len(), 1, "it asks for the facts");
        assert_eq!(unlock_flags(&v.host.emoji_unlock), UNLOCK_ROLE_SUBSCRIPTIONS | UNLOCK_IN_CHAT, "and has the picker offer every emoji in chat");
        assert!(matches!(send(&v, Some(&facts)), Verdict::Replace(_)), "another server's emoji becomes a link, with no READY and no other plugin");
        assert_eq!(send(&v, None), Verdict::Keep, "Discord couldn't say: as written");
        v.rt.set_option(&mut v.host, "FakeNitro", "emojiSize", 64.into());
        assert!(matches!(send(&v, Some(&facts)), Verdict::Replace(t) if t.contains("size=64")), "a changed setting counts at once");
        assert_eq!(v.host.emoji_facts.len(), 1);
        v.rt.set_enabled(&mut v.host, "FakeNitro", false);
        assert!(v.host.emoji_facts.is_empty(), "off again: Discord isn't asked");
        assert!(v.host.emoji_unlock.is_empty(), "and the picker is Discord's own again");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What Discord says about sticker 300 of server 101, sent in server 100 without Nitro.
    fn sticker_of_another_server() -> StickerFacts {
        let s = vinny::core::StickerFact { id: 300, name: "s".into(), format: 1, available: true, standard: false, server: Some(101) };
        StickerFacts { premium: 0, server: Some(100), external: true, embed: true, attach: true, sticker: s }
    }

    /// On its own, with every other plugin off, and each bypass without the other.
    #[test]
    fn fake_nitros_sticker_bypass_is_its_own_switch() {
        let (mut v, dir) = vinny_with("sticker-bypass", &[]);
        let (emoji, sticker) = (emoji_of_another_server(), sticker_of_another_server());
        let place = Place { channel: Some(201), guild: Some(100) };
        let send = |v: &Vinny, e: Option<&EmojiFacts>, s: Option<&StickerFacts>| v.outgoing(Outgoing::Send, "<:x:600>", place, e, s, &Again::default());
        let asked = |v: &Vinny| (v.host.emoji_facts.len(), v.host.sticker_bypass.len(), v.host.tags_for_outgoing(Outgoing::Send).len());
        assert_eq!(asked(&v), (0, 0, 0), "off: nothing asked");
        assert_eq!(send(&v, Some(&emoji), Some(&sticker)), Verdict::Keep);
        v.rt.set_enabled(&mut v.host, "FakeNitro", true);
        assert_eq!(asked(&v), (1, 1, 1), "both bypasses are on by default, as in Vencord");
        assert!(matches!(send(&v, Some(&emoji), Some(&sticker)), Verdict::WithoutSticker(t) if t.contains("/stickers/300.png") && t.contains("/emojis/600.webp")));
        assert_eq!(v.host.sticker_bypass.values().copied().collect::<Vec<_>>(), [160], "the GIF size asked for is the sticker size");
        let animated = StickerFacts { sticker: vinny::core::StickerFact { format: 2, ..sticker.sticker.clone() }, ..sticker.clone() };
        assert_eq!(send(&v, None, Some(&animated)), Verdict::WithStickerGif("<:x:600>".into(), vinny::core::StickerGif { id: 300, size: 160 }), "an animated one goes as a GIF, the text as it is");
        v.rt.set_option(&mut v.host, "FakeNitro", "enableEmojiBypass", false.into());
        assert_eq!(asked(&v), (0, 1, 1), "stickers without the emoji bypass");
        assert!(matches!(send(&v, Some(&emoji), Some(&sticker)), Verdict::WithoutSticker(t) if t.starts_with("<:x:600> [s](")));
        v.rt.set_option(&mut v.host, "FakeNitro", "enableStickerBypass", false.into());
        assert_eq!(asked(&v), (0, 0, 0), "both off: no listener at all");
        assert_eq!(unlock_flags(&v.host.emoji_unlock), UNLOCK_ROLE_SUBSCRIPTIONS, "the role-subscription patch has no switch");
        v.rt.set_option(&mut v.host, "FakeNitro", "enableEmojiBypass", true.into());
        assert_eq!(asked(&v), (1, 0, 1), "emoji without the sticker bypass");
        assert!(matches!(send(&v, Some(&emoji), Some(&sticker)), Verdict::Replace(t) if !t.contains("/stickers/")));
        v.rt.set_option(&mut v.host, "FakeNitro", "enableStickerBypass", true.into());
        v.rt.set_enabled(&mut v.host, "FakeNitro", false);
        assert_eq!(asked(&v), (0, 0, 0), "off again: Discord's own picker and send");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// On its own, with every other plugin off.
    #[test]
    fn a_lost_servers_name_is_only_read_for_a_plugin_that_asked() {
        let (mut v, dir) = vinny_with("server-names", &[]);
        assert!(v.host.tags_for(crate::server_names::LOST).is_empty(), "off: nobody asks");
        v.rt.set_enabled(&mut v.host, "RelationshipNotifier", true);
        assert_eq!(v.host.tags_for(crate::server_names::LOST).len(), 1);
        assert_eq!(v.host.tags_for(crate::server_names::NAMES).len(), 1, "and its servers' names after READY");
        assert!(crate::own_removal::EVENTS.iter().all(|e| v.host.tags_for(e).len() == 1), "and your own removals");
        v.gateway("READY", r#"{"user":{"id":"1"},"guilds":[{"id":"7"}]}"#, Some(1));
        assert!(v.gateway("GUILD_DELETE", r#"{"id":"7","unavailable":true}"#, Some(1)).iter().all(|f| !matches!(f, Effect::Notify { .. })), "only down");
        let fx = v.gateway("GUILD_DELETE", r#"{"id":"7","name":"Rust"}"#, Some(1));
        assert!(matches!(fx.as_slice(), [Effect::Notify { body: Some(b), .. }, ..] if b == "You were removed from the server Rust."), "{fx:?}");
        v.rt.set_enabled(&mut v.host, "RelationshipNotifier", false);
        assert!(v.host.tags_for(crate::server_names::LOST).is_empty());
        assert!(crate::own_removal::EVENTS.iter().all(|e| v.host.tags_for(e).is_empty()));
        assert!(v.gateway("GUILD_DELETE", r#"{"id":"7","name":"Rust"}"#, Some(1)).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_notification_about_another_account_says_which() {
        let me = Some((5, "me".to_string()));
        assert_eq!(titled("T".into(), me.clone(), Some(5)), "T", "the one on screen");
        assert_eq!(titled("T".into(), me.clone(), Some(6)), "T · me");
        assert_eq!(titled("T".into(), me, None), "T · me", "not sure which is on screen: say it");
        assert_eq!(titled("T".into(), None, Some(6)), "T", "about no account");
    }

    #[test]
    fn a_plugins_data_is_kept_in_its_own_file() {
        let dir = std::env::temp_dir().join(format!("vinny-plugin-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_data(&dir, "RelationshipNotifier"), None, "nothing saved yet");
        write_data(&dir, "RelationshipNotifier", &serde_json::json!({"a": 1})).unwrap();
        write_data(&dir, "RelationshipNotifier", &serde_json::json!({"a": 2})).unwrap();
        assert_eq!(read_data(&dir, "RelationshipNotifier"), Some(serde_json::json!({"a": 2})), "replaced whole");
        assert_eq!(read_data(&dir, "BetterSessions"), None, "each plugin its own");
        assert!(write_data(&dir, "../storage", &serde_json::json!({})).is_err(), "only a plugin's name");
        std::fs::write(dir.join("Broken.json"), "{").unwrap();
        assert_eq!(read_data(&dir, "Broken"), None, "an unreadable file is nothing saved");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no file left beside them");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_ready_replaces_the_old_one() {
        let (mut v, dir) = vinny_with("new-ready", &[]);
        v.gateway("READY", READY, None);
        v.gateway("READY_SUPPLEMENTAL", r#"{"merged_presences":{}}"#, None);
        v.gateway("READY", READY, None);
        assert_eq!(v.ready.iter().map(|(e, _, _)| e.as_str()).collect::<Vec<_>>(), ["READY"], "and the supplement goes with it");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn each_signed_in_account_keeps_its_ready() {
        let (mut v, dir) = vinny_with("ready-per-account", &[]);
        v.gateway("READY", READY, Some(5));
        v.gateway("READY_SUPPLEMENTAL", r#"{"merged_presences":{}}"#, Some(5));
        v.gateway("READY", READY, Some(6));
        v.gateway("READY_SUPPLEMENTAL", r#"{"merged_presences":{}}"#, Some(6));
        let kept = |v: &Vinny| v.ready.iter().map(|(e, _, m)| (e.clone(), *m)).collect::<Vec<_>>();
        assert_eq!(kept(&v).len(), 4, "another account's READY doesn't replace this one's");
        v.gateway("READY", READY, Some(5));
        assert_eq!(kept(&v), [("READY".into(), Some(6)), ("READY_SUPPLEMENTAL".into(), Some(6)), ("READY".into(), Some(5))], "a new READY replaces only its own account's");
        let _ = std::fs::remove_dir_all(dir);
    }

    type Seen = std::rc::Rc<std::cell::RefCell<Vec<(&'static str, String)>>>;
    /// Watches READY both ways, and answers a rewrite with something else.
    struct Watcher(&'static str, Seen);
    impl vinny::core::Plugin for Watcher {
        fn name(&self) -> &'static str { self.0 }
        fn description(&self) -> &'static str { "" }
        fn category(&self) -> vinny::core::Category { vinny::core::Category::Chat }
        fn start(&mut self, ctx: &mut vinny::core::Ctx) -> Result<(), String> { ctx.subscribe(0, "READY")?; ctx.rewrite(1, "READY") }
        fn on_gateway(&self, _: u16, e: &str, d: &Value, _me: Option<u64>, _: &vinny::core::Config) -> Vec<Effect> {
            self.1.borrow_mut().push((self.0, format!("{e} {}", d["guilds"].as_array().map_or(0, Vec::len))));
            vec![]
        }
        fn on_rewrite(&self, _: u16, e: &str, d: &Value, _: Option<u64>, _: &vinny::core::Config) -> vinny::core::Rewrite {
            self.1.borrow_mut().push((self.0, format!("rewrite {e} {}", d["guilds"].as_array().map_or(0, Vec::len))));
            vinny::core::Rewrite::replace(Value::Null)
        }
    }

    #[test]
    fn each_plugin_sees_ready_once_and_cant_change_it() {
        let (mut v, dir) = vinny_with("ready-once", &[]);
        let seen = Seen::default();
        v.rt = Runtime::new(vec![Box::new(Watcher("A", seen.clone())), Box::new(Watcher("B", seen.clone()))]);
        let took = || std::mem::take(&mut *seen.borrow_mut());
        v.rt.set_enabled(&mut v.host, "A", true);
        v.catch_up();
        assert_eq!(v.rewrite_event("READY", READY, None), None, "never asked to change it");
        assert!(took().is_empty());
        v.gateway("READY", READY, None);
        assert_eq!(took(), [("A", "READY 2".into()), ("A", "rewrite READY 2".into())], "it sees it after, and its answer counts for nothing");
        v.catch_up();
        assert!(took().is_empty(), "not again");
        v.rt.set_enabled(&mut v.host, "B", true);
        v.catch_up();
        assert_eq!(took(), [("B", "READY 2".into()), ("B", "rewrite READY 2".into())], "only the one that just started");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A changed setting restarts its plugin at once, which clears what it knew.
    #[test]
    fn a_plugin_restarted_by_a_changed_setting_is_given_the_kept_ready_again() {
        let (mut v, dir) = vinny_with("ready-restart", &[]);
        let seen = Seen::default();
        v.rt = Runtime::new(["A", "B", "Off"].map(|name| Box::new(Watcher(name, seen.clone())) as Box<dyn vinny::core::Plugin>).into());
        let took = || std::mem::take(&mut *seen.borrow_mut());
        for name in ["A", "B"] { v.rt.set_enabled(&mut v.host, name, true); }
        v.catch_up();
        v.gateway("READY", READY, None);
        assert_eq!(took().len(), 4, "both saw it, both ways");
        for name in ["B", "Off"] { v.rt.set_option(&mut v.host, name, "size", 64.into()); }
        assert!(took().is_empty());
        v.catch_up();
        assert_eq!(took(), [("B", "READY 2".into()), ("B", "rewrite READY 2".into())], "only the one that restarted");
        v.catch_up();
        assert!(took().is_empty(), "once");
        // Discord connected again since: it gets the newest, not the first.
        v.gateway("READY", r#"{"guilds":[{"id":"100"}]}"#, None);
        took();
        v.rt.set_option(&mut v.host, "B", "size", 48.into());
        v.catch_up();
        assert_eq!(took(), [("B", "READY 1".into()), ("B", "rewrite READY 1".into())]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn relationship_notifier_knows_the_names_again_after_a_changed_setting() {
        let (mut v, dir) = vinny_with("names-restart", &["RelationshipNotifier"]);
        let said = |fx: Vec<Effect>| match fx.as_slice() { [Effect::Notify { body: Some(b), .. }, ..] => b.clone(), other => format!("{other:?}") };
        v.catch_up();
        v.gateway("READY", r#"{"user":{"id":"1"},"relationships":[{"id":"42","type":1,"user":{"username":"amy"}}],"guilds":[{"id":"7","name":"Rust"}]}"#, Some(1));
        v.rt.set_option(&mut v.host, "RelationshipNotifier", "duration", "10".into());
        assert_eq!(said(v.gateway("RELATIONSHIP_REMOVE", r#"{"id":"42","type":1}"#, Some(1))), "42 removed you as a friend.", "the restart cleared them");
        v.catch_up();
        assert_eq!(said(v.gateway("RELATIONSHIP_REMOVE", r#"{"id":"42","type":1}"#, Some(1))), "amy removed you as a friend.");
        assert_eq!(said(v.gateway("GUILD_DELETE", r#"{"id":"7"}"#, Some(1))), "You were removed from the server Rust.");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn message_logger_turns_a_delete_into_an_update() {
        let dir = std::env::temp_dir().join(format!("vinny-rewrite-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("storage.json");
        let plugins = serde_json::json!({"enabled": {"MessageLogger": true}, "options": {}});
        std::fs::write(&path, serde_json::json!({ STORE_PLUGINS: plugins.to_string() }).to_string()).unwrap();
        let mut v = Vinny::boot(path);
        v.host.quiet = true;
        let create = r#"{"id":"1","channel_id":"2","author":{"id":"5"},"content":"hi"}"#;
        assert_eq!(v.rewrite_event("MESSAGE_CREATE", create, None), None, "creates are only remembered");
        let (name, json) = v.rewrite_event("MESSAGE_DELETE", r#"{"id":"1","channel_id":"2"}"#, None).expect("kept");
        assert_eq!(name, "MESSAGE_UPDATE");
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["content"], "hi");
        assert_eq!(crate::message_row::look(1).map(|l| l.deleted), Some(true), "the row hook learns it is deleted");
        // A whole payload keeps its shape, with the new event name.
        v.rewrite_event("MESSAGE_CREATE", create, None);
        let (_, json) = v.rewrite_event("MESSAGE_DELETE", r#"{"t":"MESSAGE_DELETE","s":4,"op":0,"d":{"id":"1"}}"#, None).expect("kept");
        let out: Value = serde_json::from_str(&json).unwrap();
        assert_eq!((out["t"].as_str(), out["op"].as_i64(), out["d"]["id"].as_str()), (Some("MESSAGE_UPDATE"), Some(0), Some("1")));
        assert_eq!(v.rewrite_event("TYPING_START", "{}", None), None, "nobody rewrites it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// With NoBlockedMessages' `ignoreMessages`, also before MessageLogger, which must not keep it.
    #[test]
    fn a_blocked_persons_new_message_becomes_an_update_that_changes_nothing() {
        let _one = crate::no_blocked::tests::keeping_out();
        let (mut v, dir) = vinny_with("keep-out", &["MessageLogger"]);
        v.gateway("READY", r#"{"user":{"id":"9100008"},"relationships":[{"id":"5","type":2}]}"#, None);
        let create = |id: u64, who: u64| format!(r#"{{"t":"MESSAGE_CREATE","s":4,"op":0,"d":{{"id":"{id}","channel_id":"2","author":{{"id":"{who}"}},"content":"hi"}}}}"#);
        let (name, json) = v.rewrite_event("MESSAGE_CREATE", &create(720_101, 5), Some(9_100_008)).expect("changed");
        assert_eq!((name.as_str(), serde_json::from_str::<Value>(&json).unwrap()),
            ("MESSAGE_UPDATE", serde_json::json!({"t": "MESSAGE_UPDATE", "s": 4, "op": 0, "d": {"id": "720101", "channel_id": "2"}})));
        assert_eq!(v.rewrite_event("MESSAGE_DELETE", r#"{"id":"720101","channel_id":"2"}"#, Some(9_100_008)), None, "MessageLogger never saw it");
        assert_eq!(v.rewrite_event("MESSAGE_CREATE", &create(720_102, 6), Some(9_100_008)), None, "somebody else");
        assert_eq!(v.rewrite_event("MESSAGE_CREATE", &create(720_103, 5), Some(9_100_009)), None, "another account");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn with_message_logger(test: &str) -> (Vinny, PathBuf) { vinny_with(test, &["MessageLogger"]) }
    /// (No account given: a look for any of them, as nobody is on screen here.)
    fn deleted_look(id: u64) -> bool { crate::message_row::look(id).is_some_and(|l| l.deleted) }

    /// A purge: what the logger knows stays and is drawn deleted, the rest goes.
    #[test]
    fn message_logger_keeps_what_a_bulk_delete_names() {
        let (mut v, dir) = with_message_logger("bulk");
        for id in [710_001, 710_002, 710_003] {
            v.rewrite_event("MESSAGE_CREATE", &format!(r#"{{"id":"{id}","channel_id":"2","author":{{"id":"5"}},"content":"hi"}}"#), None);
        }
        let (name, json) = v.rewrite_event("MESSAGE_DELETE_BULK", r#"{"ids":["710001","710009"],"channel_id":"2","guild_id":"3"}"#, None).expect("shortened");
        assert_eq!((name.as_str(), serde_json::from_str::<Value>(&json).unwrap()), ("MESSAGE_DELETE_BULK", serde_json::json!({"ids": ["710009"], "channel_id": "2", "guild_id": "3"})));
        assert!(!deleted_look(710_009), "one Discord takes out has no look");
        // All known, as a whole payload: one update in its place.
        let (name, json) = v.rewrite_event("MESSAGE_DELETE_BULK", r#"{"t":"MESSAGE_DELETE_BULK","s":4,"op":0,"d":{"ids":["710002","710003"],"channel_id":"2"}}"#, None).expect("kept");
        let out: Value = serde_json::from_str(&json).unwrap();
        assert_eq!((name.as_str(), out["t"].as_str(), out["d"]["id"].as_str()), ("MESSAGE_UPDATE", Some("MESSAGE_UPDATE"), Some("710002")));
        for id in [710_001, 710_002, 710_003] { assert!(deleted_look(id), "{id}"); }
        assert_eq!(v.rewrite_event("MESSAGE_DELETE_BULK", r#"{"ids":["710009"],"channel_id":"2"}"#, None), None, "none known");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Discord went on without the answer: the messages are gone, so nothing is drawn deleted.
    #[test]
    fn an_answer_that_came_too_late_draws_nothing() {
        let (mut v, dir) = with_message_logger("late");
        let create = |id: u64| format!(r#"{{"id":"{id}","channel_id":"2","author":{{"id":"5"}},"content":"hi"}}"#);
        v.rewrite_event("MESSAGE_CREATE", &create(720_001), None);
        let mut r = v.rewriting("MESSAGE_DELETE_BULK", r#"{"ids":["720001"],"channel_id":"2"}"#, None);
        assert!(r.event.take().is_some());
        assert!(!deleted_look(720_001), "not before Discord has the answer");
        v.after_rewriting(r, false);
        v.finish_looks();
        assert!(!deleted_look(720_001));
        // An edit went ahead as it was either way: its history still shows.
        v.rewrite_event("MESSAGE_CREATE", &create(720_002), None);
        let r = v.rewriting("MESSAGE_UPDATE", r#"{"id":"720002","channel_id":"2","content":"ho"}"#, None);
        assert!(r.event.is_none());
        v.after_rewriting(r, false);
        v.finish_looks();
        assert_eq!(crate::message_row::look(720_002).map(|l| l.edits), Some(vec!["hi".to_string()]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Asks for each event to be dropped, with as many events after it as its text says.
    struct Dropper;
    impl vinny::core::Plugin for Dropper {
        fn name(&self) -> &'static str { "Dropper" }
        fn description(&self) -> &'static str { "" }
        fn category(&self) -> vinny::core::Category { vinny::core::Category::Chat }
        fn start(&mut self, ctx: &mut vinny::core::Ctx) -> Result<(), String> { ctx.rewrite(0, "TEST") }
        fn on_rewrite(&self, _: u16, _: &str, d: &Value, _: Option<u64>, _: &vinny::core::Config) -> vinny::core::Rewrite {
            let n = d["n"].as_u64().unwrap_or(0);
            vinny::core::Rewrite { verdict: RewriteVerdict::Drop, enqueue: (0..n).map(|i| (format!("NEW_{i}"), Value::Null)).collect(), later: vec![Effect::Redraw(None)] }
        }
    }

    /// Only a drop with one event to take its place can be done; any other
    /// leaves the event, and nothing that was to follow the drop happens.
    #[test]
    fn a_drop_needs_one_event_in_its_place() {
        let (mut v, dir) = vinny_with("drop", &[]);
        v.rt = Runtime::new(vec![Box::new(Dropper)]);
        v.rt.set_enabled(&mut v.host, "Dropper", true);
        for (n, name) in [(0, None), (1, Some("NEW_0")), (2, None)] {
            let r = v.rewriting("TEST", &format!(r#"{{"n":{n}}}"#), None);
            assert_eq!(r.event.as_ref().map(|e| e.0.as_str()), name, "{n}");
            assert_eq!((r.later.len(), r.if_used.len()), (0, name.is_some() as usize), "{n}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Looks wait their turn, but a later one for the same message always wins.
    #[test]
    fn looks_are_set_in_the_order_asked() {
        let (mut v, dir) = with_message_logger("looks");
        for id in [730_001, 730_002] {
            v.rewrite_event("MESSAGE_CREATE", &format!(r#"{{"id":"{id}","channel_id":"2","author":{{"id":"5"}},"content":"hi"}}"#), None);
        }
        let r = v.rewriting("MESSAGE_DELETE_BULK", r#"{"ids":["730001","730002"],"channel_id":"2"}"#, None);
        v.after_rewriting(r, true);
        assert_eq!(v.looks.len(), 2);
        v.next_look();
        assert!(deleted_look(730_001) && !deleted_look(730_002), "one a turn");
        // Cleared from the menu before its turn came: not drawn deleted afterwards.
        v.apply(vec![Effect::MessageLook { account: None, id: 730_002, deleted: false, plain: false, edits: vec![], gone: vec![], gone_at: vec![] }]);
        assert!(v.looks.is_empty() && !deleted_look(730_002));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_answer_is_used_or_known_not_to_be() {
        let answer = || vec![Some(("A".to_string(), "{}".to_string()))];
        let (r, w) = reply();
        assert!(r.give(answer()));
        assert_eq!(w.wait(Duration::ZERO), Some(answer()));
        let (r, w) = reply();
        assert_eq!(w.wait(Duration::ZERO), None);
        assert!(!r.give(answer()), "too late, and it knows");
        let (r, w) = reply();
        drop(r);
        assert_eq!(w.wait(Duration::from_secs(5)), None, "the vinny thread is gone: no waiting");
        // Whichever is first, both sides agree.
        for i in 0..2000u64 {
            let (r, w) = reply();
            let give = std::thread::spawn(move || { for _ in 0..i % 50 { std::hint::spin_loop(); } r.give(vec![None]) });
            let got = w.wait(Duration::from_micros(i % 60)).is_some();
            assert_eq!(give.join().unwrap(), got);
        }
    }

    /// Ignore Self goes by the account the event came to. With two accounts
    /// signed in, one global id (the last READY's) was the other account's
    /// half the time, and your own deletes were logged (2026-12-18).
    #[test]
    fn ignore_self_is_the_account_the_event_came_to() {
        let dir = std::env::temp_dir().join(format!("vinny-ignore-self-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("storage.json");
        let plugins = serde_json::json!({"enabled": {"MessageLogger": true}, "options": {"MessageLogger": {"ignoreSelf": true}}});
        std::fs::write(&path, serde_json::json!({ STORE_PLUGINS: plugins.to_string() }).to_string()).unwrap();
        let mut v = Vinny::boot(path);
        v.host.quiet = true;
        let create = r#"{"id":"11","channel_id":"2","author":{"id":"5"},"content":"hi"}"#;
        v.rewrite_event("MESSAGE_CREATE", create, Some(5));
        assert_eq!(v.rewrite_event("MESSAGE_DELETE", r#"{"id":"11","channel_id":"2"}"#, Some(5)), None, "your own delete goes");
        v.rewrite_event("MESSAGE_CREATE", create, Some(6));
        let kept = v.rewrite_event("MESSAGE_DELETE", r#"{"id":"11","channel_id":"2"}"#, Some(6));
        assert_eq!(kept.map(|k| k.0).as_deref(), Some("MESSAGE_UPDATE"), "to the other account it is someone else's");
        // Both accounts in the chat: each client's delete, in either order,
        // is answered for its own account, and neither forgets it for the other.
        for (first, second) in [(5, 6), (6, 5)] {
            let create = r#"{"id":"12","channel_id":"2","author":{"id":"5"},"content":"both"}"#;
            v.rewrite_event("MESSAGE_CREATE", create, Some(5));
            v.rewrite_event("MESSAGE_CREATE", create, Some(6));
            let delete = r#"{"id":"12","channel_id":"2"}"#;
            let answer = |v: &mut Vinny, me: u64| v.rewrite_event("MESSAGE_DELETE", delete, Some(me)).map(|k| k.0);
            let (a, b) = (answer(&mut v, first), answer(&mut v, second));
            let for_me = |me: u64| if me == first { a.clone() } else { b.clone() };
            assert_eq!(for_me(5), None, "the author's own account lets it go");
            assert_eq!(for_me(6).as_deref(), Some("MESSAGE_UPDATE"), "the other account keeps it");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_page_lists_every_plugin_by_name() {
        let rows = describe(&Runtime::new(vinny::plugins::all()));
        assert_eq!(rows.len(), vinny::plugins::all().len());
        assert!(rows.windows(2).all(|w| w[0].name.to_lowercase() <= w[1].name.to_lowercase()));
        assert!(rows.iter().all(|r| r.works));
        assert!(rows.iter().all(|r| ["Appearance", "Chat", "Fun", "Privacy", "Utility"].contains(&r.tag)), "the tag filter knows every tag");
        assert!(!restart_needed(&rows));
    }

    #[test]
    fn text_replace_has_lists_of_rules_and_reads_an_older_vinnys_lines() {
        let rows = describe(&Runtime::new(vinny::plugins::all()));
        let row = rows.iter().find(|r| r.name == "TextReplace").unwrap();
        assert_eq!(row.settings.iter().map(|s| (s.key, s.title, s.kind)).collect::<Vec<_>>(), vec![
            ("stringRules", "Simple Replacements", Kind::Rules),
            ("regexRules", "Regex Replacements", Kind::Rules),
        ]);
        assert!(Kind::Rules.holds_text() && Kind::Text.holds_text() && !Kind::Switch.holds_text() && !Kind::Other.holds_text());
        // What the page shows comes from the loaded settings, so from the converted old lines.
        let mut rt = Runtime::new(vinny::plugins::all());
        rt.load(&serde_json::json!({ "options": { "TextReplace": { "rules": "brb => be right back", "regexRules": "/a+/ => b" } } }));
        let info = rt.plugins().find(|p| p.name == "TextReplace").unwrap();
        let rules = |key| vinny::plugins::text_replace::data_from_json(info.config.str(key)).unwrap();
        assert_eq!((rules("stringRules").len(), rules("regexRules").len()), (1, 1));
        assert_eq!(rules("stringRules")[0].find, "brb");
    }

    #[test]
    fn saving_one_setting_also_saves_what_was_converted_from_an_older_form() {
        let dir = std::env::temp_dir().join(format!("vinny-options-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("storage.json");
        let old = serde_json::json!({ "enabled": { "TextReplace": true }, "options": {
            "TextReplace": { "rules": "brb => be right back\n/a+/ => b", "kept": 1 }, "Unknown": { "x": 2 } } });
        std::fs::write(&path, serde_json::json!({ STORE_PLUGINS: old.to_string() }).to_string()).unwrap();
        // The regex list as the page has it (the old `/a+/` line in it), with one rule more.
        let list = r#"[{"name":"","find":"/a+/","replace":"b","onlyIfIncludes":""},{"name":"","find":"/c/","replace":"d","onlyIfIncludes":""}]"#;
        write_options(&path, "TextReplace", vec![("regexRules", list.into())]).unwrap();
        let (_, saved) = load_store(&path).unwrap();
        assert_eq!((&saved["enabled"], &saved["options"]["Unknown"]), (&old["enabled"], &old["options"]["Unknown"]));
        let now = &saved["options"]["TextReplace"];
        assert_eq!((now.get("rules"), &now["kept"], now["regexRules"].as_str()), (None, &Value::from(1), Some(list)));
        // The next start finds each rule once.
        let mut rt = Runtime::new(vinny::plugins::all());
        rt.load(&saved);
        let info = rt.plugins().find(|p| p.name == "TextReplace").unwrap();
        let count = |key| vinny::plugins::text_replace::data_from_json(info.config.str(key)).unwrap().len();
        assert_eq!((count("stringRules"), count("regexRules")), (1, 2));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_plugins_that_say_they_work_are_the_ones_that_do() {
        // Each was seen working in Discord (FriendInvites, SpotifyShareCommands, CustomIdle, CharacterCounter, PreviewMessage, JumpToTop, AlwaysTrust and FullSearchContext: not yet). A plugin that starts but whose effects this host
        // skips (`apply`) must fail to start instead, so the page never offers it.
        let rows = describe(&Runtime::new(vinny::plugins::all()));
        let mut works: Vec<_> = rows.iter().filter(|r| r.works).map(|r| r.name).collect();
        works.sort_unstable();
        assert_eq!(works, ["AccountAge", "AccountPanelServerProfile", "AddAttachments", "AlwaysAnimate", "AlwaysExpandRoles", "AlwaysTrust", "AnonymiseFileNames", "AutoDNDWhilePlaying", "BetterFolders", "BetterGifAltText", "BetterGifPicker", "BetterRoleContext", "BetterRoleDot", "BetterSearch", "BetterSessions", "BetterUploadButton", "BetterYouTubeEmbeds", "BiggerStreamPreview", "BlurNSFW", "CallTimer", "CharacterCounter", "ClearURLs", "ColorSighted", "CopyEmojiMarkdown", "CopyFileContents", "CopyUserURLs", "CustomCommands", "CustomIdle", "CustomRPC", "Dearrow", "DirectFileDownload", "DisableCallIdle", "DontRoundMyTimestamps", "EditUsers", "Experiments", "ExpressionManager", "FakeNitro", "FakeProfileThemes", "FavoriteEmojiFirst", "FixImagesQuality", "ForceOwnerCrown", "FriendInvites", "FullSearchContext", "GameActivityToggle", "GifPaste", "GifProviderSwitcher", "HideMedia", "IgnoreActivities", "ImageFilename", "ImageLink", "ImageZoom", "IrcColors", "JumpToTop", "KeepCurrentChannel", "LoadingQuotes", "MemberCount", "MentionAvatars", "MessageClickActions", "MessageLatency", "MessageLinkEmbeds", "MessageLogger", "MoreQuickReactions", "MusicRichPresence", "MutualGroupDMs", "NewGuildSettings", "NoBlockedMessages", "NoF1", "NoMaskedUrlPaste", "NoOnboardingDelay", "NoPendingCount", "NoProfileThemes", "NoReplyMention", "NoServerEmojis", "NoTypingAnimation", "NoUnblockToJump", "NotificationVolume", "OnePingPerDM", "OpenInApp", "PermissionsViewer", "PictureInPicture", "PinDMs", "PlainFolderIcon", "PlatformIndicators", "PreviewMessage", "QuickMention", "QuickReply", "ReadAllNotificationsButton", "RelationshipNotifier", "ReplaceGoogleSearch", "ReplyTimestamp", "RevealAllSpoilers", "ReverseImageSearch", "ReviewDB", "RoleColorEverywhere", "SecretRingToneEnabler", "SendTimestamps", "ServerInfo", "ServerListIndicators", "ShikiCodeblocks", "ShowAllMessageButtons", "ShowConnections", "ShowHiddenChannels", "ShowHiddenThings", "ShowMeYourName", "ShowTimeoutDuration", "SilentMessageToggle", "SilentTyping", "SortFriendRequests", "SpotifyControls", "SpotifyShareCommands", "StickerPaste", "StreamerModeOnStream", "SuperReactionTweaks", "TextReplace", "Translate", "TypingIndicator", "TypingTweaks", "Unindent", "UnsuppressEmbeds", "UserMessagesPronouns", "UserVoiceShow", "ValidReply", "ValidUser", "VcNarrator", "ViewIcons", "ViewRaw", "VoiceChatDoubleClick", "VoiceDownload", "VoiceMessages", "VolumeBooster", "WhoReacted", "iLoveSpam", "petpet"]);
    }

    #[test]
    fn a_page_choice_waits_for_a_restart_and_a_launcher_one_does_not() {
        let mut rows = describe(&Runtime::new(vinny::plugins::all()));
        let (a, b) = (rows[0].name, rows[1].name);
        let mut saved = serde_json::json!({"enabled": {a: true, b: true}});
        refresh(&mut rows, &mut Texts::new(), &mut saved, &BTreeSet::from([(a, "")]), &[]);
        assert_eq!(saved["enabled"][a], false, "held back from the runtime");
        assert_eq!(saved["enabled"][b], true);
        assert!(rows[0].enabled && restart_needed(&rows));
        let mut saved = serde_json::json!({"enabled": {a: false, b: true}});
        refresh(&mut rows, &mut Texts::new(), &mut saved, &BTreeSet::from([(a, "")]), &[]);
        assert!(!restart_needed(&rows), "switched back");
    }

    #[test]
    fn a_setting_switched_on_the_page_waits_for_a_restart_too() {
        let mut rows = describe(&Runtime::new(vinny::plugins::all()));
        let at = rows.iter().position(|r| r.name == "RelationshipNotifier").unwrap();
        let friends = rows[at].settings.iter().position(|s| s.key == "friends").unwrap();
        assert_eq!(rows[at].settings[friends].value, Some(true), "its default");
        let mut saved = serde_json::json!({"options": {"RelationshipNotifier": {"friends": false}}});
        refresh(&mut rows, &mut Texts::new(), &mut saved, &BTreeSet::from([("RelationshipNotifier", "friends")]), &[]);
        assert_eq!(saved["options"]["RelationshipNotifier"]["friends"], true, "held back from the runtime");
        assert_eq!(rows[at].settings[friends].value, Some(false));
        assert!(restart_needed(&rows));
    }

    /// Something else was written before these two clicks were.
    #[test]
    fn a_switch_on_its_way_to_the_disk_keeps_what_it_shows() {
        let mut rows = describe(&Runtime::new(vinny::plugins::all()));
        let at = rows.iter().position(|r| r.name == "RelationshipNotifier").unwrap();
        let friends = rows[at].settings.iter().position(|s| s.key == "friends").unwrap();
        (rows[at].enabled, rows[at].applied, rows[at].settings[friends].value) = (true, false, Some(false));
        let old = || serde_json::json!({"enabled": {"RelationshipNotifier": false}, "options": {"RelationshipNotifier": {"friends": true}}});
        refresh(&mut rows, &mut Texts::new(), &mut old(), &BTreeSet::new(), &[("RelationshipNotifier", ""), ("RelationshipNotifier", "friends")]);
        assert_eq!((rows[at].enabled, rows[at].applied, rows[at].settings[friends].value), (true, false, Some(false)));
        refresh(&mut rows, &mut Texts::new(), &mut old(), &BTreeSet::new(), &[]);
        assert_eq!((rows[at].enabled, rows[at].settings[friends].value), (false, Some(true)));
    }

    fn row(name: &'static str, settings: Vec<(&'static str, Kind, Option<bool>, bool)>) -> PluginRow {
        let mut row = PluginRow::sample(name, "", "", true, true);
        row.settings = settings.into_iter().map(|(key, kind, value, live)| Setting { key, title: "", description: "", id: "", value, applied: value, default: value, live, shown_when: None, kind }).collect();
        row
    }

    #[test]
    fn what_follows_a_setting_changes_with_it() {
        let own = |row: &PluginRow| row.settings.iter().map(|s| (s.value, s.applied)).collect::<Vec<_>>();
        let follow = || vec![("lang", Value::from("auto")), ("loud", true.into()), ("size", 3.into())];
        let mut rows = [row("Translate", vec![("service", Kind::Hidden, None, false), ("lang", Kind::Hidden, None, false), ("loud", Kind::Switch, Some(false), false), ("size", Kind::Other, None, false)])];
        let mut texts = Texts::from([(("Translate", "service"), "deepl".into()), (("Translate", "lang"), "de".into())]);
        let live = |key, value: Value| Change { key, value, live: true };
        // Already that: nothing, and nothing follows.
        assert!(take_in(&mut rows, &mut texts, "Translate", vec![("service", "deepl".into(), follow())]).is_empty());
        assert_eq!((texts[&("Translate", "lang")].as_str(), own(&rows[0])[2]), ("de", (Some(false), Some(false))));
        // Changed: every one is shown and handed on together.
        let now = take_in(&mut rows, &mut texts, "Translate", vec![("service", "google".into(), follow())]);
        assert!(now == [live("service", "google".into()), live("lang", "auto".into()), live("loud", true.into()), live("size", 3.into())]);
        assert_eq!((texts[&("Translate", "service")].as_str(), texts[&("Translate", "lang")].as_str()), ("google", "auto"));
        assert_eq!(own(&rows[0])[2], (Some(true), Some(true)));
        // Several at once: one named after what it follows wins.
        let now = take_in(&mut rows, &mut texts, "Translate", vec![("service", "kagi".into(), vec![("lang", "auto".into())]), ("lang", "fr".into(), vec![])]);
        assert!(now == [live("service", "kagi".into()), live("lang", "fr".into())]);
        assert_eq!(texts[&("Translate", "lang")], "fr");
        // A plugin that waits for a restart: only what it reads at each use is live.
        let mut rows = [row("Slow", vec![("kind", Kind::Text, None, false), ("a", Kind::Switch, Some(false), false), ("b", Kind::Switch, Some(false), true)])];
        let now = take_in(&mut rows, &mut texts, "Slow", vec![("kind", "x".into(), vec![("a", true.into()), ("b", true.into())])]);
        assert_eq!(now.iter().map(|c| (c.key, c.live)).collect::<Vec<_>>(), [("kind", false), ("a", false), ("b", true)]);
        assert_eq!(own(&rows[0])[1..], [(Some(true), Some(false)), (Some(true), Some(true))]);
    }

    /// Notes the settings it starts with.
    struct Starts(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
    impl vinny::core::Plugin for Starts {
        fn name(&self) -> &'static str { "Starts" }
        fn description(&self) -> &'static str { "" }
        fn category(&self) -> vinny::core::Category { vinny::core::Category::Chat }
        fn options(&self) -> Vec<vinny::core::Opt> {
            ["service", "from", "to", "used"].map(|key| vinny::core::Opt { key, title: "", description: "", kind: vinny::core::OptKind::Hidden("-") }).into()
        }
        fn live_option(&self, key: &str) -> bool { key == "used" }
        fn start(&mut self, ctx: &mut vinny::core::Ctx) -> Result<(), String> {
            self.0.borrow_mut().push(["service", "from", "to", "used"].map(|k| ctx.config.str(k).to_string()).join(" "));
            Ok(())
        }
    }

    #[test]
    fn settings_that_change_together_restart_their_plugin_once_and_are_all_saved() {
        let (mut v, dir) = vinny_with("together", &[]);
        let starts = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
        v.rt = Runtime::new(vec![Box::new(Starts(starts.clone()))]);
        v.rt.set_enabled(&mut v.host, "Starts", true);
        let took = || std::mem::take(&mut *starts.borrow_mut());
        took();
        let to = |list: &[(&'static str, &str, bool)]| list.iter().map(|&(key, value, live)| Change { key, value: value.into(), live }).collect::<Vec<_>>();
        v.set_values("Starts", to(&[("service", "google", true), ("from", "auto", true), ("to", "en", true)]));
        assert_eq!(took(), ["google auto en -"], "never with only some of them");
        assert_eq!(load_store(&v.store_path).unwrap().1["options"]["Starts"], serde_json::json!({"service": "google", "from": "auto", "to": "en"}));
        v.set_values("Starts", to(&[("used", "x", true)]));
        assert!(took().is_empty(), "read at each use");
        v.set_values("Starts", to(&[("to", "de", true), ("used", "y", true)]));
        assert_eq!(took().len(), 1);
        // One that waits for a restart is only saved.
        v.set_values("Starts", to(&[("to", "fr", false)]));
        assert!(took().is_empty() && v.held.contains(&("Starts", "to")));
        let config = v.rt.plugins().next().unwrap().config.clone();
        assert_eq!((config.str("to"), config.str("used")), ("de", "y"));
        let mut saved = load_store(&v.store_path).unwrap().1;
        assert_eq!(saved["options"]["Starts"]["to"], "fr");
        // Reading the file again, as after every write, doesn't apply it either; the rest it does.
        saved["options"]["Starts"]["from"] = "nl".into();
        saved["enabled"]["Starts"] = true.into();
        v.hold_back(&mut saved);
        v.rt.reload(&mut v.host, &saved);
        assert_eq!(took(), ["google nl de y"]);
        // Nor one held that was never saved before: its default stays.
        v.held.insert(("Starts", "service"));
        let mut saved = serde_json::json!({"enabled": {"Starts": true}});
        v.hold_back(&mut saved);
        assert_eq!(saved["options"]["Starts"], serde_json::json!({"to": "de", "service": "google"}));
        // The next start has it.
        let mut next = Runtime::new(vec![Box::new(Starts(starts.clone()))]);
        next.load(&load_store(&v.store_path).unwrap().1);
        assert_eq!(next.plugins().next().unwrap().config.str("to"), "fr");
        took();
        // A reset: one start, which sees nothing of what there was, also of what is read at each use.
        let values = ["service", "from", "to", "used"].map(|key| (key, Value::from("-")));
        v.reset("Starts", &values, true);
        assert_eq!(took(), ["- - - -"]);
        assert!(v.held.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `vinny set` and `vinny reset` write what they change to disk in one go.
    #[test]
    fn texts_changed_on_disk_show_as_the_plugin_has_them() {
        let mut rows = describe(&Runtime::new(vinny::plugins::all()));
        let mut texts = Texts::new();
        let show = |texts: &Texts| ["sentInput", "sentOutput"].map(|k| texts.get(&("Translate", k)).cloned().unwrap_or_default());
        let mut saved = serde_json::json!({"options": {"Translate": {"sentInput": "fr", "sentOutput": "de"}, "TextReplace": {"stringRules": "[1]"}}});
        refresh(&mut rows, &mut texts, &mut saved, &BTreeSet::new(), &[]);
        assert_eq!(show(&texts), ["fr", "de"]);
        let without = || serde_json::json!({"options": {"Translate": {"sentInput": "fr"}}});
        // Set on the page, and something else was written before it: it stays, on disk before or not.
        for key in ["sentInput", "sentOutput"] { texts.insert(("Translate", key), "ja".into()); }
        refresh(&mut rows, &mut texts, &mut without(), &BTreeSet::new(), &[("Translate", "sentInput"), ("Translate", "sentOutput")]);
        assert_eq!(show(&texts), ["ja", "ja"]);
        // One that waits for a restart is on disk already.
        let held = BTreeSet::from([("Translate", "sentOutput")]);
        refresh(&mut rows, &mut texts, &mut serde_json::json!({"options": {"Translate": {"sentOutput": "ja"}}}), &held, &[]);
        assert_eq!(show(&texts)[1], "ja");
        refresh(&mut rows, &mut texts, &mut without(), &BTreeSet::new(), &[]);
        assert_eq!(show(&texts), ["fr", "en"], "taken off the disk: its default, not what it was");
        assert_eq!(texts[&("TextReplace", "stringRules")], "[1]", "rules stay: an older form may be what is on disk");
    }

    /// The real Translate: choosing a service puts its languages back.
    #[test]
    fn a_service_brings_its_own_languages() {
        let with = |service: &str| follows("Translate", "service", &service.into());
        let lang = |from: &str, to: &str| [("receivedInput", from), ("receivedOutput", to), ("sentInput", from), ("sentOutput", to)].map(|(k, v)| (k, Value::from(v)));
        assert_eq!((with("google"), with("deepl")), (lang("auto", "en").into(), lang("", "en-us").into()));
        assert!(follows("Translate", "sentInput", &"de".into()).is_empty() && follows("Nobody", "service", &"google".into()).is_empty());
        let mut rows = describe(&Runtime::new(vinny::plugins::all()));
        let mut texts = Texts::from([(("Translate", "service"), "deepl".into()), (("Translate", "sentOutput"), "de".into())]);
        assert_eq!(take_in(&mut rows, &mut texts, "Translate", vec![("service", "google".into(), with("google"))]).len(), 5);
        assert_eq!((texts[&("Translate", "service")].as_str(), texts[&("Translate", "sentOutput")].as_str()), ("google", "en"));
    }

    #[test]
    fn a_change_is_unsaved_until_its_own_write() {
        let count = || unsaved().iter().filter(|u| u.1 == "test-a").count();
        change("Translate", vec![("test-a", "1".into())]);
        change("Translate", vec![("test-a", "2".into())]);
        change("Translate", vec![("test-a", "2".into())]);
        assert_eq!(count(), 2, "set twice, and once to what it was");
        written("Translate", ["test-a"].into_iter());
        assert_eq!(count(), 1, "the second is still on its way");
        written("Translate", ["test-a", "b"].into_iter());
        assert_eq!((count(), text_setting("Translate", "test-a").as_str()), (0, "2"));
        // (A plugin that isn't live would mark a restart as needed, for every test.)
        // A plugin's own change, decided while it was something else: the user's stays.
        change_own("Translate", vec![("test-a", "3".into(), Some("1".into()))]);
        assert_eq!(text_setting("Translate", "test-a"), "2");
        change_own("Translate", vec![("test-a", "3".into(), Some("2".into()))]);
        assert_eq!(text_setting("Translate", "test-a"), "3");
        written("Translate", ["test-a"].into_iter());
    }

    #[test]
    fn what_follows_a_plugins_answer_is_its_own_and_keeps_its_place() {
        let (mut v, dir) = vinny_with("follow-up", &["Translate"]);
        let shows = |t: &'static str| vinny::core::ThenFx::new(move |_, _| vec![Effect::Translation { id: 1, shown: Some(vinny::core::Translated { text: t.into(), from: "x".into() }) }]);
        let old = shows("old");
        let again = vinny::core::ThenFx::new(move |_, _| vec![
            Effect::SetOwnOption { by: "", key: "service", value: "google".into() },
            Effect::Post { by: "", url: "https://x/".into(), body: Body::Form("a".into()), then: old.clone() },
        ]);
        v.fetches.insert(1, ("Translate", 1, again));
        v.fetches.insert(2, ("Translate", 2, shows("new")));
        let fx = v.answered(1, 456, "");
        assert!(matches!(&fx[..], [Effect::SetOwnOption { by: "Translate", .. }, Effect::Post { by: "Translate", .. }]), "stopped meanwhile, nothing is made of it");
        assert_eq!(v.following, Some(1));
        // The second request of the first click answers after the second click's.
        v.fetches.insert(3, ("Translate", 1, shows("old")));
        assert_eq!(v.answered(2, 200, "").len(), 1);
        assert!(v.answered(3, 200, "").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A server on this Mac that answers one request with `answer`: its port, and what it was sent.
    fn stand_in(answer: String) -> (u16, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        (port, std::thread::spawn(move || {
            let (mut to, _) = server.accept().unwrap();
            to.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let (mut got, mut part) = (vec![], [0; 4096]);
            loop {
                let n = to.read(&mut part).unwrap();
                got.extend_from_slice(&part[..n]);
                let text = String::from_utf8_lossy(&got);
                let Some((head, body)) = text.split_once("\r\n\r\n") else { assert!(n > 0); continue };
                let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
                if body.len() >= length || n == 0 { break; }
            }
            to.write_all(answer.as_bytes()).unwrap();
            String::from_utf8(got).unwrap()
        }))
    }
    fn says(status: &str, more: &str, body: &str) -> String { format!("HTTP/1.1 {status}\r\n{more}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()) }
    fn json(key: &str) -> Body { Body::Json { json: r#"{"text":["hé"]}"#.into(), secret: ("Authorization", format!("DeepL-Auth-Key {key}")) } }

    #[test]
    fn json_goes_with_its_key_and_every_status_comes_back() {
        for (status, code) in [("200 OK", 200), ("403 Forbidden", 403), ("456 Quota exceeded", 456), ("500 Oh", 500)] {
            let (port, server) = stand_in(says(status, "", "said"));
            assert_eq!(fetch(&format!("http://127.0.0.1:{port}/v2/translate"), Some(&json("made-up"))), (code, "said".into()));
            let sent = server.join().unwrap();
            let (head, body) = sent.split_once("\r\n\r\n").unwrap();
            let has = |line: &str| head.lines().filter(|l| l.eq_ignore_ascii_case(line)).count() == 1;
            assert!(head.starts_with("POST /v2/translate HTTP/1.1\r\n") && has("Content-Type: application/json") && has("Authorization: DeepL-Auth-Key made-up"), "{head}");
            assert_eq!(body, r#"{"text":["hé"]}"#);
        }
        // A form, as before.
        let (port, server) = stand_in(says("200 OK", "", "said"));
        assert_eq!(fetch(&format!("http://127.0.0.1:{port}/"), Some(&Body::Form("q=a".into()))), (200, "said".into()));
        let sent = server.join().unwrap();
        assert!(sent.contains("application/x-www-form-urlencoded") && sent.ends_with("\r\n\r\nq=a"));
    }

    #[test]
    fn a_key_never_follows_a_redirect() {
        for status in ["301 Moved", "302 Found", "303 See", "307 Temporary", "308 Permanent"] {
            let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            other.set_nonblocking(true).unwrap();
            let to = format!("Location: http://{}/\r\n", other.local_addr().unwrap());
            let (port, server) = stand_in(says(status, &to, ""));
            assert_eq!(fetch(&format!("http://127.0.0.1:{port}/"), Some(&json("made-up"))).0.to_string(), status[..3]);
            server.join().unwrap();
            assert_eq!(other.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock, "nobody came");
        }
    }

    #[test]
    fn without_an_answer_only_vinnys_own_words_say_why() {
        let gone = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); l.local_addr().unwrap().port() };
        let url = format!("http://127.0.0.1:{gone}/secret-path");
        for body in [Some(json("made-up")), Some(Body::Form("q=a".into())), None] {
            assert_eq!(fetch(&url, body.as_ref()), (0, "the server couldn't be reached".into()));
        }
        // Hung up without a word.
        let (port, server) = stand_in(String::new());
        let (status, why) = fetch(&format!("http://127.0.0.1:{port}/secret-path"), Some(&json("made-up")));
        server.join().unwrap();
        assert!(status == 0 && !why.is_empty() && !why.contains("secret") && !why.contains("127") && !why.contains("made-up"), "{why}");
        // Not a key a header can hold: nobody is asked.
        for key in ["a\r\nX-Other: b", "a\nb", "ключ", "a\0"] {
            assert_eq!(fetch(&url, Some(&json(key))), (0, "the key has characters that can't be sent".into()));
        }
        assert_eq!(fetch("not an address", Some(&json("made-up"))), (0, NO_ANSWER.into()));
    }

    #[test]
    fn the_research_server_is_on_this_mac_only() {
        for fine in ["http://127.0.0.1:8080", "http://localhost:1", " http://127.0.0.1:65535\n"] { assert_eq!(local_origin(fine), Some(fine.trim())); }
        for other in ["", "1", "http://127.0.0.1", "http://127.0.0.1:", "http://127.0.0.1:0", "http://127.0.0.1:65536", "http://127.0.0.1:+80", "http://127.0.0.1:80/", "http://127.0.0.1:80/x",
            "http://127.0.0.1:1@evil.com", "http://localhost:1@evil.com", "http://127.0.0.1:80#@evil.com", "http://127.0.0.1.evil.com:80", "http://localhost.evil.com:80", "http://evil.com:80",
            "http://a@127.0.0.1:80", "https://127.0.0.1:80", "HTTP://127.0.0.1:80", "http://127.0.0.1:80 http://evil.com", "http://[::1]:80", "http://0.0.0.0:80"] {
            assert_eq!(local_origin(other), None, "{other}");
        }
        assert_eq!(at_origin("https://api-free.deepl.com/v2/translate", "http://127.0.0.1:80"), "http://127.0.0.1:80/v2/translate");
        assert_eq!(at_origin("https://translate.kagi.com/api/translate?a=/b", "http://localhost:9"), "http://localhost:9/api/translate?a=/b");
        assert_eq!(at_origin("https://x.com", "http://localhost:9"), "http://localhost:9/");
        assert_eq!(research_origin(), None, "unset: nothing changes");
    }

    #[test]
    fn saving_one_choice_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("vinny-write-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("storage.json");
        write_enabled(&path, "BetterSessions", true).unwrap();
        write_enabled(&path, "SilentTyping", true).unwrap();
        write_enabled(&path, "BetterSessions", false).unwrap();
        let (_, saved) = load_store(&path).unwrap();
        assert_eq!(saved["enabled"]["BetterSessions"], false);
        assert_eq!(saved["enabled"]["SilentTyping"], true);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
