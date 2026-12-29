//! The name line of a chat message, where plugins add things: before the name, behind the name's
//! badges, and behind the time ([`crate::name_extras::CHAT`]). And the two plugins that are only
//! that: UserMessagesPronouns and MessageLatency. `vault/Research/Name Plugins - Chat.md`.
//!
//! Stable 2.0.102170. A chat row takes its name line from one of two functions of the app (slots of
//! a table at `+0x19f53cd0`): the normal layout's `+0x3ae6498` and the compact one's `+0x3ae5898`.
//! Each makes the parts (`leyline` boxes) and hands them to a function of its own, [`COZY`] or
//! [`COMPACT`]: a row of what stands before the name, the name, and a list of what follows it.
//! Vinny replaces these two: it adds its boxes to the row and the list, then lets Discord's own go
//! on. What makes the name's text and the timeout icon is left alone. Reply previews are made
//! elsewhere, and so are the name lines at `+0x661e1a8`, which no chat row uses.
//!
//! The line knows its message, not who wrote it where. That comes from Discord's cache, which a
//! draw may not ask (its lock may be held already, and Discord ends itself then): a thread of
//! Vinny's own does, once per message, and the windows are drawn again. The same thread reads
//! pronouns from the profiles Discord has loaded. Nothing is asked of Discord's servers, and no
//! name, id or text is logged (D15).
#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use vinny::plugins::{message_latency, user_messages_pronouns};

use crate::emoji_facts::{ChannelOf, Location, Locked, CHANNEL, CHANNELS, LOCK, UNLOCK};
use crate::message_row::{self as row, f, Node, Range};
use crate::name_extras::{make, ChatName, ChatSpot, Colour, Extra, Look, CHAT};
use crate::overlay::word;

/// `(&sizes, row, name, &what follows) -> line`: the parts into the line, all moved in. Behind the
/// name: the badges, the bot tag, the time, one more.
const COZY: Range = (0x3ae5724, 0x3ae5898, 0x59e689fbb222b99e);
/// The same in the compact layout, where the row begins with the time. Behind the name: the badges,
/// one more, a space.
const COMPACT: Range = (0x3ae55ac, 0x3ae5724, 0x351f0d9f5a37da38);
/// `() -> box`: a row as those parts are in: 22 px high, on the name's line, keeping its width.
const ROW: Range = (0x661c070, 0x661c104, 0x1a1fabe889c7e327);
/// (box): align-self: center.
const SELF_CENTER: Range = (0x695fd44, 0x695fd94, 0x2b691ee554a15f25);
const CALLED: [Range; 7] = [COZY, COMPACT, ROW, SELF_CENTER, LOCK, UNLOCK, CHANNEL];
/// Not called; the layouts here come from them.
const RELIED: [Range; 12] = [
    (0x3ae6498, 0x3ae6e3c, 0x99fce65b12b6cb7b), // the only callers of the two: they make the parts,
    (0x3ae5898, 0x3ae630c, 0x643f25cb75df4a2e), // and have the message's id in their frames
    (0x674fd74, 0x6753124, 0xc6e2322df17b85e4), // the row renderer, which calls the compact one,
    (0x6699ff0, 0x669a98c, 0x1ca5e8893661d459), // and what it calls the normal one from
    (0x3a253f0, 0x3a25528, 0xcd2cab2112dc3f79), // adds what follows the name, leaving out 0s
    (0x3a252d0, 0x3a253f0, 0x048996b0fbc3245e),
    (0x3a25688, 0x3a256e0, 0xfae94419f2688855), // the name: 4 px behind it
    (0x3ae7004, 0x3ae704c, 0xba5930e5c80de827), // the badges into a row of `ROW`
    // A profile written out: the user's own part, the server's part, and their pronouns.
    (0xe671214, 0xe6714f0, 0x49fb2e5f96933d59),
    (0xe684378, 0xe684464, 0x05c935a10f5ad75f),
    (0xe684820, 0xe684910, 0xbd48768da472dee4),
    (0xe671ef8, 0xe67226c, 0x6b4e23e564e765fd),
];

/// Behind the name; 0 is nothing.
const BADGES: usize = 0;
const BOT_TAG: usize = 1;
const TIME: usize = 2;
/// Where the message's id is, before the sizes in the caller's frame.
const COZY_ID: usize = 0x370 - 0x20;
const COMPACT_ID: usize = 0x64 - 0x48;

const LINE_HEIGHT: f32 = 22.0;
/// Vencord's 0.25em before each decoration; Discord's name has as much behind it.
const GAP: f32 = 4.0;

static COZY_WAS: AtomicU64 = AtomicU64::new(0);
static COMPACT_WAS: AtomicU64 = AtomicU64::new(0);
/// Whether a plugin with a line in [`CHAT`] runs. Without one the hooks only call Discord's own.
static ANY: AtomicBool = AtomicBool::new(false);

type LineFn<const N: usize> = unsafe extern "C-unwind" fn(*const u8, u64, u64, *mut [u64; N]) -> u64;

fn spot(message: u64, compact: bool, at: ChatSpot) -> Vec<Extra> {
    let Some(name) = who_wrote(message, compact) else { return vec![] };
    let mut out = vec![];
    for (_, provider) in CHAT.iter().filter(|(s, _)| *s == at) {
        let mut extras = provider(&name);
        if at == ChatSpot::Decorations && let Some(first) = extras.first_mut() { first.gap_before += GAP; }
        out.append(&mut extras);
    }
    out
}

/// [`spot`], where a panic mustn't unwind into Discord's frames: nothing is drawn then.
fn extras(message: u64, compact: bool, at: ChatSpot) -> Vec<Extra> {
    catch_unwind(|| spot(message, compact, at)).unwrap_or_else(|_| {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| crate::log("name line: a plugin's part failed; it isn't drawn"));
        vec![]
    })
}

/// Adds the extras to a box: a text stands on the name's line, a picture in the row's middle.
unsafe fn add(mut to: Node, extras: &[Extra], message: u64, at: ChatSpot, (zoom, scale): (f32, f32)) -> Node {
    for (k, extra) in extras.iter().enumerate() {
        let made = make(extra, message << 6 | (at as u64) << 4 | (k as u64 & 15), zoom, scale, Some(LINE_HEIGHT * scale));
        if made == 0 { continue; }
        let made = if !matches!(extra.look, Look::Text { .. }) { Node(made).with(SELF_CENTER) } else { Node(made) };
        to = to.child(made);
    }
    to
}

/// Whether the lines are Vinny's to add to.
pub fn hooked() -> bool { COZY_WAS.load(Ordering::Relaxed) != 0 && COMPACT_WAS.load(Ordering::Relaxed) != 0 }

/// ShowMeYourName's second name, first of all behind the name.
unsafe fn second_name(badges: &mut u64) {
    let Some(second) = catch_unwind(|| crate::show_name::second()).ok().flatten() else { return };
    let mut to = new_row().child(second);
    if *badges != 0 { to = to.child(Node(*badges).with(SELF_CENTER)); }
    *badges = to.0;
}

unsafe fn new_row() -> Node { Node(f::<unsafe extern "C-unwind" fn() -> u64>(ROW)()) }

/// Discord's normal line, replaced.
unsafe extern "C-unwind" fn cozy(sizes: *const u8, mut row: u64, name: u64, behind: *mut [u64; 4]) -> u64 {
    let original: LineFn<4> = std::mem::transmute(COZY_WAS.load(Ordering::Relaxed) as usize);
    // Discord gives them up here, so they can be changed in place.
    second_name(&mut (*behind)[BADGES]);
    if crate::edit_users::tagged() { crate::edit_users::tag((sizes.sub(COZY_ID) as *const u64).read(), false, &mut (*behind)[BOT_TAG]); }
    if !ANY.load(Ordering::Relaxed) { return original(sizes, row, name, behind); }
    let message = (sizes.sub(COZY_ID) as *const u64).read();
    let [before, mut decorations, after] = [ChatSpot::BeforeName, ChatSpot::Decorations, ChatSpot::AfterTimestamp].map(|at| extras(message, false, at));
    if before.is_empty() && decorations.is_empty() && after.is_empty() { return original(sizes, row, name, behind); }
    let Some(scales) = row::scales() else { return original(sizes, row, name, behind) };
    let mut behind = *behind;
    // Discord's row has the timeout icon in it already: before that.
    if !before.is_empty() { row = add(new_row(), &before, message, ChatSpot::BeforeName, scales).child(Node(row)).0; }
    if !decorations.is_empty() {
        spaced(&mut decorations, behind[BADGES] != 0, behind[BOT_TAG] != 0);
        let to = if behind[BADGES] != 0 { Node(behind[BADGES]) } else { new_row() };
        behind[BADGES] = add(to, &decorations, message, ChatSpot::Decorations, scales).0;
    }
    if !after.is_empty() {
        // Discord can leave the time out.
        let to = if behind[TIME] != 0 { new_row().child(Node(behind[TIME])) } else { new_row() };
        behind[TIME] = add(to, &after, message, ChatSpot::AfterTimestamp, scales).0;
    }
    original(sizes, row, name, &mut behind)
}

/// Discord's compact line, replaced. What belongs behind the time comes right behind the name.
unsafe extern "C-unwind" fn compact(sizes: *const u8, mut row: u64, name: u64, behind: *mut [u64; 3]) -> u64 {
    let original: LineFn<3> = std::mem::transmute(COMPACT_WAS.load(Ordering::Relaxed) as usize);
    // Discord gives them up here, so they can be changed in place.
    if crate::edit_users::tagged() { crate::edit_users::tag((sizes.sub(COMPACT_ID) as *const u64).read(), true, &mut (*behind)[BOT_TAG]); }
    let badges = &mut (*behind)[BADGES];
    if ANY.load(Ordering::Relaxed) { extras_compact(sizes, &mut row, badges); }
    second_name(badges);
    original(sizes, row, name, behind)
}

unsafe fn extras_compact(sizes: *const u8, row: &mut u64, badges: &mut u64) {
    let message = (sizes.sub(COMPACT_ID) as *const u64).read();
    let [before, mut decorations, mut after] = [ChatSpot::BeforeName, ChatSpot::Decorations, ChatSpot::AfterTimestamp].map(|at| extras(message, true, at));
    if before.is_empty() && decorations.is_empty() && after.is_empty() { return; }
    let Some(scales) = row::scales() else { return };
    // The row begins with the time and ends with the timeout icon: behind that.
    *row = add(Node(*row), &before, message, ChatSpot::BeforeName, scales).0;
    if after.is_empty() && decorations.is_empty() { return; }
    spaced(&mut decorations, *badges != 0 || !after.is_empty(), false);
    spaced(&mut after, false, *badges != 0);
    let mut to = add(new_row(), &after, message, ChatSpot::AfterTimestamp, scales);
    if *badges != 0 { to = to.child(Node(*badges).with(SELF_CENTER)); }
    *badges = add(to, &decorations, message, ChatSpot::Decorations, scales).0;
}

/// Right behind the name its own space is enough; and one before what follows.
fn spaced(extras: &mut [Extra], something_before: bool, something_after: bool) {
    if !something_before && let Some(first) = extras.first_mut() { first.gap_before = (first.gap_before - GAP).max(0.0); }
    if something_after && let Some(last) = extras.last_mut() { last.gap_after += GAP; }
}

// ------------------------------------------------------------------ who wrote it, and their pronouns

/// What is known of a message.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Facts {
    author: u64, channel: u64, guild: Option<u64>, bot: bool,
    /// Discord's own words, or AutoMod's: Vencord shows no pronouns there.
    system: bool,
}

/// A message's type: what AutoMod did.
const AUTOMOD: u64 = 24;

fn facts(channel: u64, json: &str) -> Option<Facts> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let id = |v: &serde_json::Value| v.as_u64().or_else(|| v.as_str()?.parse().ok()).filter(|id| *id != 0);
    let is = |key: &str| v["author"][key].as_bool() == Some(true);
    Some(Facts { author: id(&v["author"]["id"])?, channel, guild: None, bot: is("bot") || !v["webhook_id"].is_null(), system: is("system") || v["type"].as_u64() == Some(AUTOMOD) })
}

/// Whose pronouns: a user, in a server.
type Person = (u64, Option<u64>);
struct Known { facts: Option<Facts>, asked: Instant, tries: u32 }
struct Said { pronouns: Option<String>, drawn: Instant }

#[derive(Default)]
struct State {
    messages: HashMap<u64, Known>,
    /// Messages to look up.
    wanted: Vec<u64>,
    people: HashMap<Person, Said>,
    /// Someone new is among them.
    new_people: bool,
}

/// A message Discord didn't have is asked for again at a draw this much later, later each time:
/// all channels are searched for it.
const AGAIN: Duration = Duration::from_secs(1);
const MOST_AGAIN: Duration = Duration::from_secs(30);
/// shortcut: nothing says when Discord has loaded a profile, so the ones drawn are read again this
/// often while UserMessagesPronouns is on. Hook where the cache takes a profile in if the reads ever cost too much.
const LOOK_AGAIN: Duration = Duration::from_secs(3);
/// shortcut: with this many all are forgotten and asked for anew (one empty frame). Drop the oldest if that is ever seen.
const MOST_MESSAGES: usize = 4096;
const MOST_PEOPLE: usize = 512;

static STATE: Mutex<Option<State>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();

/// Held for moments only, never while Discord's cache is read.
fn locked() -> MutexGuard<'static, Option<State>> {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.get_or_insert_with(State::default);
    state
}
fn state<R>(with: impl FnOnce(&mut State) -> R) -> R { with(locked().get_or_insert_with(State::default)) }

impl State {
    /// A draw wants to know: the facts if they are there; asks for them if not. True: wake the thread.
    fn message(&mut self, id: u64, now: Instant) -> (Option<Facts>, bool) {
        let mut tries = 0;
        if let Some(k) = self.messages.get(&id) {
            if k.facts.is_some() || now.duration_since(k.asked) < (AGAIN * 2u32.pow(k.tries.min(5))).min(MOST_AGAIN) { return (k.facts, false); }
            tries = k.tries + 1;
        }
        if self.messages.len() >= MOST_MESSAGES { self.messages.clear(); }
        self.messages.insert(id, Known { facts: None, asked: now, tries });
        self.wanted.push(id);
        (None, true)
    }

    fn person(&mut self, who: Person, now: Instant) -> (Option<String>, bool) {
        if let Some(p) = self.people.get_mut(&who) { p.drawn = now; return (p.pronouns.clone(), false); }
        self.room();
        self.people.insert(who, Said { pronouns: None, drawn: now });
        self.new_people = true;
        (None, true)
    }

    fn room(&mut self) {
        if self.people.len() >= MOST_PEOPLE && let Some(old) = self.people.iter().min_by_key(|(_, p)| p.drawn).map(|(who, _)| *who) { self.people.remove(&old); }
    }

    /// What the thread found. True if something is drawn differently now.
    fn found(&mut self, facts: &[(u64, Facts)], people: Vec<(Person, Option<String>)>, now: Instant) -> bool {
        for (id, f) in facts { if let Some(k) = self.messages.get_mut(id) { k.facts = Some(*f); } }
        let mut changed = !facts.is_empty();
        for (who, pronouns) in people {
            if !self.people.contains_key(&who) { self.room(); }
            let p = self.people.entry(who).or_insert(Said { pronouns: None, drawn: now });
            if p.pronouns != pronouns { (p.pronouns, changed) = (pronouns, true); }
        }
        changed
    }
}

/// The message's writer for a provider; none until the thread has found out.
fn who_wrote(message: u64, compact: bool) -> Option<ChatName> {
    let (facts, wake) = state(|s| s.message(message, Instant::now()));
    if wake { ask(); }
    let f = facts?;
    Some(ChatName { message, author: f.author, guild: f.guild, bot: f.bot, compact })
}

/// Wakes the thread that reads Discord's cache; starts it the first time.
fn ask() {
    if cfg!(test) { return; }
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if std::thread::Builder::new().name("vinny-names".into()).spawn(|| loop { look() }).is_err() { crate::log("name line: no thread to ask Discord's cache on; nothing is added to names"); }
    });
    WAKE.notify_one();
}

/// One turn of the thread: waits until there is something to look up, does, and has it drawn.
fn look() {
    let mut s = locked();
    let again = Instant::now() + LOOK_AGAIN;
    let mut people: Vec<Person> = loop {
        let now = Instant::now();
        let pronouns = settings().pronouns.is_some();
        let Some(st) = s.as_mut() else { return };
        if !st.wanted.is_empty() || (pronouns && (st.new_people || (now >= again && !st.people.is_empty()))) {
            st.new_people = false;
            break if pronouns { st.people.keys().copied().collect() } else { vec![] };
        }
        s = if pronouns && !st.people.is_empty() { WAKE.wait_timeout(s, again.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0 }
            else { WAKE.wait(s).unwrap_or_else(|e| e.into_inner()) };
    };
    drop(s);
    // The other rows of the same frame: one more frame for all of them.
    std::thread::sleep(Duration::from_millis(4));
    let wanted = state(|s| std::mem::take(&mut s.wanted));
    let with_pronouns = settings().pronouns.is_some();
    let read = catch_unwind(AssertUnwindSafe(|| read(&wanted, &mut people, with_pronouns))).ok().flatten();
    let Some((facts, pronouns)) = read else { return };
    if state(|s| s.found(&facts, pronouns, Instant::now())) { redraw(); }
}

fn redraw() { if !cfg!(test) { crate::window_refresh::soon(row::any_app().unwrap_or(0)); } }

type Read = (Vec<(u64, Facts)>, Vec<(Person, Option<String>)>);

/// Asks Discord's cache. On Vinny's own thread, which holds no lock of Discord's (nor [`STATE`]).
fn read(messages: &[u64], people: &mut Vec<Person>, with_pronouns: bool) -> Option<Read> {
    static HERE: Location = Location::of(b"vinny/name_line.rs\0");
    /// The channel the last message was found in: most likely the next one's too.
    static NEAR: AtomicU64 = AtomicU64::new(0);
    let near = NEAR.load(Ordering::Relaxed);
    crate::forget::with_client(crate::gateway::screen_account().unwrap_or(0), near, |client| {
        let client = client as u64;
        let mut near = near;
        let mut found: Vec<(u64, Facts)> = vec![];
        for &id in messages {
            // Takes the lock for each: Discord can go on in between.
            let Some((channel, json)) = crate::cached_messages::message(client, near, true, id) else { continue };
            near = channel;
            if let Some(f) = facts(channel, &json) { found.push((id, f)); }
        }
        NEAR.store(near, Ordering::Relaxed);
        let cache = crate::cached_messages::cache_of(client)?;
        // SAFETY: Discord's functions, checked by `install`; `client` is alive while this runs.
        unsafe {
            let locked = Locked::new(f(LOCK), f(UNLOCK), cache, &HERE);
            let cache = locked.cache();
            for (_, facts) in &mut found {
                let record = f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &facts.channel);
                // A channel's record starts with whether it has a server, and the server.
                if record != 0 && word(record) == Some(1) { facts.guild = word(record + 8).filter(|g| *g != 0); }
                let who = (facts.author, facts.guild);
                if with_pronouns && !people.contains(&who) { people.push(who); }
            }
            let profiles = if people.is_empty() { None } else { crate::raw_data::profiles(cache + crate::raw_data::PROFILES) }.unwrap_or_default();
            Some((found, people.iter().map(|who| (*who, pronouns_of(&profiles, *who))).collect()))
        }
    })?
}

/// In a profile's record: the server's part (first word 2: none), and a pointer to the counted own part.
const SERVER_PART: u64 = 0x290;
const OWN_PART: u64 = 0x480;
const COUNTERS: u64 = 0x10;
/// In either: the pronouns, a string that may not be there (size -1).
const PRONOUNS: u64 = 0x70;
/// Discord takes 40 characters.
const LONGEST: u64 = 1024;

fn pronouns_in(part: u64) -> Option<String> {
    let [size, at, len] = [0, 8, 16].map(|w| word(part + PRONOUNS + w));
    let len = len.filter(|n| (1..=LONGEST).contains(n) && size.is_some_and(|s| s != u64::MAX && s >= *n))?;
    String::from_utf8(vinny_hook::inline::safe_read(at?, len as usize)?).ok().filter(|t| !t.trim().is_empty())
}

/// The pronouns in the server's profile, else the user's own.
fn pronouns_of(profiles: &HashMap<Person, u64>, (user, guild): Person) -> Option<String> {
    if let Some(p) = crate::edit_users::pronouns(user) { return Some(p.into()); }
    let profile = |server| profiles.get(&(user, server)).copied().filter(crate::raw_data::is_profile);
    let here = guild.and_then(|g| profile(Some(g)));
    let server = here.filter(|r| word(r + SERVER_PART).is_some_and(|w| w != 2)).and_then(|r| pronouns_in(r + SERVER_PART));
    let own = |record: Option<u64>| word(record? + OWN_PART).filter(|p| *p != 0).and_then(|p| pronouns_in(p + COUNTERS));
    server.or_else(|| own(here)).or_else(|| own(profile(None)))
}

// ------------------------------------------------------------------ the plugins

#[derive(Clone, Copy)]
struct Settings { pronouns: Option<user_messages_pronouns::Settings>, latency: Option<message_latency::Settings> }
static SETTINGS: Mutex<Settings> = Mutex::new(Settings { pronouns: None, latency: None });
fn settings() -> Settings { *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) }

/// Whether a tweak is one of the two plugins', with their options in it.
pub fn is_tweak(id: &str) -> bool { user_messages_pronouns::Settings::from_tweak(id).is_some() || message_latency::Settings::from_tweak(id).is_some() }

/// Switches one of the two. False: the tweak isn't theirs.
pub fn set(id: &str, on: bool) -> bool {
    let mut now = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = user_messages_pronouns::Settings::from_tweak(id) { now.pronouns = on.then_some(s); }
    else if let Some(s) = message_latency::Settings::from_tweak(id) { now.latency = on.then_some(s); }
    else { return false; }
    drop(now);
    // Under the lock: the thread is waiting then, or hasn't read the settings yet.
    state(|_| WAKE.notify_one());
    redraw();
    true
}

/// Whether any plugin with a line in [`CHAT`] runs.
pub fn follow(any: bool) { if ANY.swap(any, Ordering::Relaxed) != any { redraw(); } }

/// UserMessagesPronouns: Vencord's "• pronouns", as the time is written.
pub fn pronouns(name: &ChatName) -> Vec<Extra> {
    let Some(settings) = settings().pronouns else { return vec![] };
    if name.bot || (!settings.show_self && crate::gateway::screen_account() == Some(name.author)) { return vec![]; }
    let (said, wake) = state(|s| {
        if s.messages.get(&name.message).and_then(|k| k.facts).is_some_and(|f| f.system) { return (None, false); }
        s.person((name.author, name.guild), Instant::now())
    });
    if wake { ask(); }
    let Some(text) = said.and_then(|p| settings.text(&p)) else { return vec![] };
    vec![Extra { look: Look::Text { text, colour: Colour::Theme("chat-text-muted"), size: if name.compact { 11.0 } else { 12.0 } }, tooltip: Some("Pronouns".into()), gap_before: GAP, gap_after: 0.0 }]
}

/// Vencord's three bars.
const BARS: [&str; 3] = [
    "M4.8001 12C4.8001 11.5576 4.51344 11.2 4.16023 11.2H2.23997C1.88676 11.2 1.6001 11.5576 1.6001 12V13.6C1.6001 14.0424 1.88676 14.4 2.23997 14.4H4.15959C4.5128 14.4 4.79946 14.0424 4.79946 13.6L4.8001 12Z",
    "M9.6001 7.12724C9.6001 6.72504 9.31337 6.39998 8.9601 6.39998H7.0401C6.68684 6.39998 6.40011 6.72504 6.40011 7.12724V13.6727C6.40011 14.0749 6.68684 14.4 7.0401 14.4H8.9601C9.31337 14.4 9.6001 14.0749 9.6001 13.6727V7.12724Z",
    "M14.4001 2.31109C14.4001 1.91784 14.1134 1.59998 13.7601 1.59998H11.8401C11.4868 1.59998 11.2001 1.91784 11.2001 2.31109V13.6888C11.2001 14.0821 11.4868 14.4 11.8401 14.4H13.7601C14.1134 14.4 14.4001 14.0821 14.4001 13.6888V2.31109Z",
];

/// MessageLatency.
pub fn latency(name: &ChatName) -> Vec<Extra> {
    let Some(shown) = settings().latency.and_then(|s| message_latency::shown(name.message, &s)) else { return vec![] };
    let paths = BARS.into_iter().zip(shown.fill.map(Colour::Theme)).collect();
    vec![Extra { look: Look::Icon { view_box: [0.0, 0.0, 16.0, 16.0], width: 12.0, height: 12.0, paths }, tooltip: Some(shown.tooltip), gap_before: 0.0, gap_after: 8.0 }]
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    crate::name_extras::prepare(m, slide)?;
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &RELIED)?;
    if !crate::cached_messages::found() || !crate::raw_data::ready() { return Err("Discord's loaded messages and profiles can't be read".into()); }
    for at in [COZY, COMPACT] { vinny_hook::points::hookable(m, m.text_base + at.0)?; }
    for (at, with, was) in [(COZY, cozy as *const () as usize, &COZY_WAS), (COMPACT, compact as *const () as usize, &COMPACT_WAS)] {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + at.0) as usize, with)? };
        was.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_writer_is_read_from_the_message() {
        let of = |json: &str| facts(9, json);
        let plain = Facts { author: 5, channel: 9, guild: None, bot: false, system: false };
        assert_eq!(of(r#"{"id":"1","type":0,"author":{"id":"5"}}"#), Some(plain));
        assert_eq!(of(r#"{"type":0,"author":{"id":"5","bot":true}}"#), Some(Facts { bot: true, ..plain }));
        assert_eq!(of(r#"{"type":0,"author":{"id":"5"},"webhook_id":"5"}"#), Some(Facts { bot: true, ..plain }));
        assert_eq!(of(r#"{"type":24,"author":{"id":"5"}}"#), Some(Facts { system: true, ..plain }));
        for none in [r#"{"author":{}}"#, "x"] { assert_eq!(of(none), None); }
    }

    #[test]
    fn a_message_is_asked_for_once_and_people_only_change_what_changed() {
        let (mut s, t) = (State::default(), Instant::now());
        let f = Facts { author: 5, channel: 9, guild: Some(3), bot: false, system: false };
        assert_eq!(s.message(1, t), (None, true));
        assert_eq!(s.message(1, t + Duration::from_millis(16)), (None, false), "asked already");
        assert_eq!(s.message(1, t + AGAIN), (None, true), "Discord didn't have it: again");
        assert!(s.found(&[(1, f)], vec![((5, Some(3)), Some("they/them".into()))], t));
        assert_eq!(s.message(1, t + AGAIN * 9), (Some(f), false));
        assert_eq!(s.person((5, Some(3)), t), (Some("they/them".into()), false));
        assert_eq!(s.person((6, None), t), (None, true));
        assert!(!s.found(&[], vec![((5, Some(3)), Some("they/them".into())), ((6, None), None)], t), "nothing new: nothing is drawn again");
        assert!(s.found(&[], vec![((6, None), Some("any".into()))], t));
        for i in 0..2 * MOST_MESSAGES as u64 { s.message(100 + i, t); }
        for i in 0..2 * MOST_PEOPLE as u64 { s.person((100 + i, None), t); }
        assert!(s.messages.len() <= MOST_MESSAGES && s.people.len() <= MOST_PEOPLE);
    }

    #[test]
    fn pronouns_are_the_servers_then_ones_own() {
        // A profile store as Discord has it: keys and records side by side.
        let text = |t: &'static str| [t.len() as u64, t.as_ptr() as u64, t.len() as u64];
        let none = [u64::MAX, 0, 0];
        let part = |t: [u64; 3]| { let mut p = [0u64; 0x100 / 8]; p[(PRONOUNS / 8) as usize..][..3].copy_from_slice(&t); p };
        let own = { let mut p = vec![1u64, 1]; p.extend(part(text("own"))); p };
        let record = |server: Option<[u64; 3]>, own: u64| {
            let mut r = [0u64; 0x4a8 / 8];
            let at = (SERVER_PART / 8) as usize;
            match server { Some(t) => r[at..at + 32].copy_from_slice(&part(t)), None => r[at] = 2 }
            r[(OWN_PART / 8) as usize] = own;
            r
        };
        let keys: [[u64; 3]; 4] = [[5, 1, 3], [5, 1, 4], [5, 0, 0], [6, 1, 3]];
        let records = [record(Some(text("here")), 0), record(Some(none), 0), record(None, own.as_ptr() as u64), record(Some(text(" ")), own.as_ptr() as u64)];
        let mut cache = vec![0u64; (crate::raw_data::PROFILES as usize + 0x100) / 8];
        let store = crate::raw_data::PROFILES as usize / 8;
        (cache[store + 0x78 / 8], cache[store + 0x80 / 8]) = (keys.as_ptr() as u64, 4);
        (cache[store + 0xd0 / 8], cache[store + 0xd8 / 8]) = (records.as_ptr() as u64, 4);
        let profiles = crate::raw_data::profiles(cache.as_ptr() as u64 + crate::raw_data::PROFILES).unwrap();
        let of = |user, guild| pronouns_of(&profiles, (user, guild));
        assert_eq!(of(5, Some(3)).as_deref(), Some("here"));
        assert_eq!(of(5, Some(4)).as_deref(), Some("own"), "none in that server's profile");
        assert_eq!(of(5, Some(8)).as_deref(), Some("own"), "that server's profile isn't loaded");
        assert_eq!((of(5, None).as_deref(), of(6, Some(3)).as_deref()), (Some("own"), Some("own")));
        assert_eq!(of(7, None), None);
    }

    #[test]
    fn right_behind_the_name_there_is_one_space() {
        let extra = || Extra { look: Look::Text { text: "x".into(), colour: Colour::Rgb(0), size: 12.0 }, tooltip: None, gap_before: GAP, gap_after: 0.0 };
        let gaps = |before, after| { let mut e = [extra(), extra()]; spaced(&mut e, before, after); e.map(|e| (e.gap_before, e.gap_after)) };
        assert_eq!(gaps(false, true), [(0.0, 0.0), (4.0, 4.0)]);
        assert_eq!(gaps(true, false), [(4.0, 0.0), (4.0, 0.0)]);
        spaced(&mut [], false, true);
    }

    #[test]
    fn the_two_plugins_draw_what_vencord_does() {
        let name = ChatName { message: 1, author: 5, guild: None, bot: false, compact: false };
        assert!(pronouns(&name).is_empty() && latency(&name).is_empty(), "off");
        assert!(is_tweak("message-pronouns:true:true") && !is_tweak("no-f1") && !set("no-f1", true));
        assert!(set("message-pronouns:true:true", true));
        assert!(pronouns(&name).is_empty(), "nobody knows yet");
        state(|s| s.found(&[], vec![((5, None), Some("They/Them".into()))], Instant::now()));
        let drawn = pronouns(&name);
        assert!(matches!(&drawn[..], [Extra { look: Look::Text { text, .. }, tooltip: Some(tip), .. }] if text == "• they/them" && tip == "Pronouns"), "{drawn:?}");
        assert!(pronouns(&ChatName { bot: true, ..name }).is_empty());
        state(|s| s.messages.insert(1, Known { facts: Some(Facts { author: 5, channel: 9, guild: None, bot: false, system: true }), asked: Instant::now() , tries: 0}));
        assert!(pronouns(&name).is_empty(), "AutoMod's");
        assert!(set("message-pronouns:true:true", false) && pronouns(&name).is_empty());
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for at in [COZY, COMPACT] { vinny_hook::points::hookable(&m, m.text_base + at.0).unwrap(); }
    }
}
