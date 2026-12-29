//! How many members of a server are online, how many it has, and how many are in voice (Vencord's
//! MemberCount): in the tooltip of the server list, and on top of the member list.
//!
//! Research: `vault/Research/Server Plugins - Member Count.md`.
//!
//! **The numbers** are Discord's own, read from its cache under its lock: the total, the groups of
//! a channel's member list, the sections of a thread's, and who is in voice. For a tooltip the last
//! list Discord got for the server counts, as in Vencord. A server without one: Vinny has Discord ask for
//! the list of its default channel (what opening the server does), once, 200 ms apart. Until it is
//! there the number is "?". Vinny makes no request of its own.
//!
//! **Drawing**, stable 2.0.102170 [V]: `+0x1bd124c` makes what a server's tooltip has below the
//! name; both copies of the server list use it. Vinny replaces it: Discord's runs, then the counts
//! go above what it made. `+0x2bb1424` puts the heading for screen readers, if there is one, into the
//! member list's box; it is called from nowhere else, and only when there is a list to show. Vinny
//! replaces that one too and adds the counts after it. Discord then adds a banner and the list
//! itself, below. Neither place holds the cache's lock: Discord's own code takes it there.
//! The tooltips of the counts are gpui's `deferred`: painted after the rows, over them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use vinny::plugins::member_count::thousands;

use crate::cached_messages::cache_of;
use crate::composer::themed;
use crate::emoji_facts::{ChannelOf, Location, Lock, Locked, Unlock, CHANNEL, CHANNELS, LOCK, SERVERS, SERVER_SIZE, UNLOCK};
use crate::hidden_channels::CAN_VIEW;
use crate::message_row::{self as row, f, Range};
use crate::settings_page::Element;
use crate::translation_row::{string, STRING};
use crate::ui;

/// `(&self, window, app) -> Option<element>`: what a server's tooltip has below the name. Replaced.
const TIP: Range = (0x1bd124c, 0x1bd2044, 0x9b64a8657a5fb8de);
/// `(box, Option<heading>) -> box`: a step on the member list's box, before the list is in it. Replaced.
const HEADING_IN: Range = (0x2bb1424, 0x2bb148c, 0xc71b9cc4e2842fa0);
/// Draws the member list. Relied on: what is where in its frame when it calls [`HEADING_IN`].
const LIST: Range = (0x2bbc328, 0x2bbfcf4, 0x8d3a111d9a904bb7);
/// Relied on: `(has server, server, has channel, channel, &client) -> the same four`, of the list to show.
const PLACE: Range = (0x2bba78c, 0x2bba924, 0xa4fb5486a2fdd23f);
/// `(cache, server) -> (has, count)`: all its members.
const TOTAL: Range = (0xe0796d8, 0xe0797f0, 0xde99960caf7cb909);
/// `(cache, channel) -> channel` whose member list it shows: a thread of news has its parent's.
const LIST_CHANNEL: Range = (0xc619398, 0xc6193f4, 0x2cd316986911c375);
/// `(cache, channel) -> &member list`, or 0.
const GROUPS: Range = (0xe160e78, 0xe16127c, 0x75685d1401efcfc8);
/// `(cache, &channel record) -> the rows of a thread's member list`, and what lets go of them.
const SECTIONS: Range = (0xc61a6a0, 0xc61b37c, 0x55513eefc341fb60);
const DROP_SECTIONS: Range = (0xc61598c, 0xc6159c8, 0x25720458f93306b3);
/// Relied on: writes [`ONLINE`]'s entries.
const ONLINE_SET: Range = (0xde2778c, 0xde279a4, 0x0178afb752dbc13b);
/// `(cache, server) -> (has, channel)` Discord opens a server with.
const DEFAULT_CHANNEL: Range = (0xe050f00, 0xe051284, 0xc84bfb083fd21801);
/// Opening a server asks for its list with these: `(cache, server) -> bool`, true for one it doesn't
/// ask for; `() -> the ranges` (the first hundred rows); `(&client, server, channel, &ranges moved in, 1)`.
const NOT_ASKED: Range = (0xe16af8c, 0xe16b094, 0x60a214fc137fd3dc);
const RANGES: Range = (0xc62c2e0, 0xc62c330, 0xabfc927caf08f974);
const ASK: Range = (0xbce3fe0, 0xbce410c, 0x5940d79545caa8cb);
/// Relied on: calls the last three so.
const OPENED: Range = (0xbce96e4, 0xbce9864, 0x9f7e7eaa3664e13b);
/// Relied on: `(voice states, &state)` puts one in, and `(cache, channel)` reads a channel's.
const VOICE_CAME: Range = (0xde4baf0, 0xde4bfb4, 0xa2eac30c78eb36e2);
const VOICE_READ: Range = (0xe164e58, 0xe1651b0, 0x5168f280ebc7bc75);
/// Relied on: applies GUILD_MEMBER_LIST_UPDATE, and so says which table [`ONLINE`] is.
const LIST_CAME: Range = (0xdebef60, 0xdec1644, 0x4379e4e0a52c58c4);
/// Relied on: the two steps after [`HEADING_IN`], each adding a child: the banner, and the list.
const BANNER_IN: Range = (0xa0789a8, 0xa078a24, 0xf2e5313fcc2f4839);
const ROWS_IN: Range = (0xa077f4c, 0xa077fd4, 0x3bc58eee346c19c2);
/// `(&[`Deferred`] moved in) -> element`, painted after the window's other boxes; and, relied on, what
/// lays its child out and what puts it off.
const DEFERRED: Range = (0x9fcae20, 0x9fcb014, 0xda7fc964ca43a9bf);
const DEFERRED_LAYOUT: Range = (0xab7cba4, 0xab7cbfc, 0x96e5bdd5f3f5a5f0);
const DEFERRED_LATER: Range = (0xab7cbfc, 0xab7cc74, 0x7513c429f7ba7090);
/// `(&Div) -> *Interactivity`; and relied on: the reader of a box's id, and what makes a box's hover
/// state (only for one with an id) and asks for a new draw when it changes.
const INNER: Range = (0xab74b48, 0xab74ba4, 0x6302e14a7c23e645);
const BOX_ID: Range = (0xab763a4, 0xab763fc, 0xd8fe727088d1429d);
const HOVER_STATE: Range = (0xa9878b8, 0xa987cec, 0x78ec01162f9751eb);
const HOVER_CHANGED: Range = (0xaae991c, 0xaae9adc, 0x673a178430758b1f);
const GUARDS: [Range; 32] = [TIP, HEADING_IN, LIST, PLACE, TOTAL, LIST_CHANNEL, GROUPS, SECTIONS, DROP_SECTIONS, ONLINE_SET, DEFAULT_CHANNEL, NOT_ASKED, RANGES, ASK, OPENED,
    BANNER_IN, ROWS_IN, DEFERRED, DEFERRED_LAYOUT, DEFERRED_LATER, VOICE_CAME, VOICE_READ, LIST_CAME, CAN_VIEW, STRING, LOCK, UNLOCK, CHANNEL,
    INNER, BOX_ID, HOVER_STATE, HOVER_CHANGED];

/// In the tooltip's closure: the client (its `Arc`) and the server.
const TIP_CLIENT: u64 = 0x38;
const TIP_SERVER: u64 = 0x40;
/// In [`LIST`]'s frame: the four words of [`PLACE`], and the client.
const FRAME_PLACE: u64 = 0x120;
const FRAME_CLIENT: u64 = 0x160;
/// In a channel's member list: its groups, each with an id and a count.
const LIST_GROUPS: u64 = 0x20;
const GROUP: Counted = Counted { size: 0x20, id: 0x8, count: 0x18 };
/// In a thread's rows: a heading's id and count. The first word of another row is one of [`NO_HEADING`].
const SECTION: Counted = Counted { size: 0x30, id: 0x8, count: 0x28 };
const NO_HEADING: [u64; 2] = [1 << 63, (1 << 63) + 1];
/// In a channel's record: its type.
const KIND: u64 = 0xbc;
const THREADS: [u16; 2] = [11, 12];
/// In the cache: the online members of servers Discord knows them of, `{server, count}`.
const ONLINE: u64 = 0xc2c0;
const ONLINE_SIZE: u64 = 0x10;
/// In a box's `Interactivity`: its id.
const ID: usize = 0x3c8;
/// Before the end of a server's entry: its table of voice states; and in one of its entries (a
/// person, then the state): whether they are in a channel, and which.
const VOICE: u64 = 0xb0;
const VOICE_SIZE: u64 = 0x70;
const VOICE_IN: u64 = 0x18;
const VOICE_CHANNEL: u64 = 0x20;

/// Vencord's sizes: the text's in the tooltip and the list, then shares of it.
const TIP_TEXT: f32 = 14.0;
const LIST_TEXT: f32 = 16.0;
const BETWEEN: f32 = 0.85;
const BESIDE: f32 = 0.5;
/// The icons' boxes, and what is drawn in them: a dot; a ring and its line.
const DOT_BOX: f32 = 18.0;
const DOT: f32 = 12.0;
const ICON_BOX: f32 = 15.0;
const RING: f32 = 12.5;
const RING_LINE: f32 = 2.5;
/// Discord's green-360 and primary-400, which this Discord has no names for.
const GREEN: ui::Color = ui::Color(145.0 / 360.0, 0.65, 0.392, 1.0);
const GREY: ui::Color = ui::Color(223.0 / 360.0, 0.058, 0.529, 1.0);
const ONLINE_GROUP: &str = "vinny-count-online";
const TOTAL_GROUP: &str = "vinny-count-total";
const VOICE_GROUP: &str = "vinny-count-voice";

/// Vencord's time between two lists asked for; and how long changes are gathered before they are looked at.
const ASK_APART: Duration = Duration::from_millis(200);
const SETTLE: Duration = Duration::from_millis(400);
/// At least this long between two redraws for changed numbers: each draws every window.
const REDRAW_APART: Duration = Duration::from_millis(1500);
/// Before a list that couldn't be asked for is tried again, and how often that is done in a row.
const RETRY: Duration = Duration::from_secs(5);
const TRIES: u8 = 5;
/// How long after its last draw a server's tooltip is taken to be still there. Longer than [`RETRY`]:
/// the first new try still finds it.
const TIP_KEPT: Duration = Duration::from_secs(8);
/// How often it is looked whether a window of Vinny's is gone.
const LOOK_APART: Duration = Duration::from_millis(250);
/// How many member lists are followed: one for each window.
const MOST_LISTS: usize = 4;

/// What the plugin asks for: [`set`].
pub const IN_TIP: u8 = 1;
pub const IN_LIST: u8 = 1 << 1;
pub const IN_VOICE: u8 = 1 << 2;

static WANTED: AtomicU8 = AtomicU8::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static TIP_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static HEADING_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Discord's App, from the last counts drawn.
static APP: AtomicU64 = AtomicU64::new(0);
static CHECKING: AtomicBool = AtomicBool::new(false);
static HERE: Location = Location::of(b"vinny/member_count.rs\0");

/// Where counts are shown. `list`: on top of the member list, of this channel.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place { account: u64, server: u64, list: bool, channel: Option<u64> }

#[derive(Clone, Copy, Debug, PartialEq)]
struct Counts { online: Option<u64>, total: u64, voice: usize, /** A thread's members are still being counted. */ counting: bool }

#[derive(Clone, Copy, Debug, PartialEq)]
struct Ask { account: u64, server: u64, due: Instant, tries: u8 }

#[derive(Default)]
struct State {
    /// By account and server: the online members in the last list that came.
    online: HashMap<(u64, u64), u64>,
    /// By account and thread: who is online of its members, counted on a thread of Vinny's (`None`: it has no list).
    threads: HashMap<(u64, u64), Option<u64>>,
    /// What was drawn since the last redraw, and when, the latest last.
    drawn: Vec<(Place, Option<Counts>, Instant)>,
    redrawn: Option<Instant>,
    /// The servers whose list was asked for, and those whose turn is still to come.
    asked: HashSet<(u64, u64)>,
    queue: VecDeque<Ask>,
    asking: bool,
    /// Discord's windows whose member list was drawn without tooltips, under a window of Vinny's.
    covered: Vec<u64>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R { f(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default()) }

impl State {
    /// True if this place is new since the last redraw.
    fn note(&mut self, place: Place, counts: Option<Counts>, now: Instant) -> bool {
        if self.drawn.len() > 200 { self.drawn.clear(); }
        let before = self.drawn.len();
        self.drawn.retain(|(p, ..)| *p != place);
        let new = self.drawn.len() == before;
        self.drawn.push((place, counts, now));
        let lists = self.drawn.iter().filter(|(p, ..)| p.list).count();
        if lists > MOST_LISTS && let Some(oldest) = self.drawn.iter().position(|(p, ..)| p.list) { self.drawn.remove(oldest); }
        new
    }

    /// Drops the servers' tooltips that are gone by now: nothing tells when one goes.
    fn forget_tips(&mut self, now: Instant) { self.drawn.retain(|(p, _, at)| p.list || now.saturating_duration_since(*at) < TIP_KEPT); }

    /// Puts a server in the queue, once. True if nobody works on the queue yet.
    fn ask(&mut self, account: u64, server: u64, now: Instant) -> bool {
        if !self.asked.insert((account, server)) { return false; }
        self.queue.push_back(Ask { account, server, due: now, tries: 1 });
        !std::mem::replace(&mut self.asking, true)
    }

    /// The next one whose time has come. `Err`: when nothing is left, or only for later.
    fn next(&mut self, now: Instant) -> Result<Ask, bool> {
        if let Some(i) = self.queue.iter().position(|a| a.due <= now) { return Ok(self.queue.remove(i).unwrap()); }
        self.asking = !self.queue.is_empty();
        Err(self.asking)
    }

    /// Nothing was sent: another try later if "?" is still shown, else when it is drawn again.
    fn failed(&mut self, ask: Ask, now: Instant) {
        let shown = self.drawn.iter().any(|(p, c, _)| (p.account, p.server) == (ask.account, ask.server) && c.is_some_and(|c| c.online.is_none()));
        if shown && ask.tries < TRIES { self.queue.push_back(Ask { due: now + RETRY, tries: ask.tries + 1, ..ask }); }
        else { self.asked.remove(&(ask.account, ask.server)); }
    }

    /// The account signed in anew: Discord starts its lists over.
    fn forget(&mut self, account: u64) {
        self.online.retain(|at, _| at.0 != account);
        self.asked.retain(|at| at.0 != account);
        self.threads.retain(|at, _| at.0 != account);
        self.queue.retain(|a| a.account != account);
    }
}

/// The plugin was switched on or off, or one of its settings changed. Any thread.
pub fn set(what: u8, on: bool) {
    let before = if on { WANTED.fetch_or(what, Ordering::Relaxed) } else { WANTED.fetch_and(!what, Ordering::Relaxed) };
    if (before & what != 0) == on { return; }
    // Nobody follows the lists while it is off.
    if wanted() == 0 { with_state(|s| { s.online.clear(); s.threads.clear(); s.asked.clear(); s.queue.clear(); s.drawn.clear(); }); }
    redraw();
}

/// 0: nothing to show.
fn wanted() -> u8 {
    let bits = WANTED.load(Ordering::Relaxed);
    if HOOKED.load(Ordering::Relaxed) && bits & (IN_TIP | IN_LIST) != 0 { bits } else { 0 }
}

fn redraw() {
    if !HOOKED.load(Ordering::Relaxed) { return; }
    crate::window_refresh::soon(match APP.load(Ordering::Relaxed) { 0 => row::any_app().unwrap_or(0), app => app });
}

// ------------------------------------------------------------------ the numbers

/// How the entries of a list with ids and counts are laid out: an id is a pointer and a length, a count 32 bits.
struct Counted { size: u64, id: u64, count: u64 }

unsafe fn at<T: Copy>(at: u64) -> T { unsafe { (at as *const T).read_unaligned() } }
unsafe fn some(has: u64) -> Option<u64> { unsafe { (at::<u32>(has) & 1 == 1).then(|| at(has + 8)) } }

/// Everybody but those in "offline", from ids and counts. None: this isn't a list yet.
fn online_in<'a>(groups: impl Iterator<Item = (&'a [u8], u64)>) -> Option<u64> {
    let mut groups = groups.peekable();
    if groups.peek()?.0 == b"unknown" { return None; }
    Some(groups.filter(|g| g.0 != b"offline").map(|g| g.1).sum())
}

/// # Safety
/// `start` is Discord's list of `len` such entries, and stays so meanwhile.
unsafe fn counted<'a>(start: u64, len: u64, how: Counted, skip: &'a [u64]) -> impl Iterator<Item = (&'a [u8], u64)> {
    (0..len).map(move |i| start + i * how.size).filter(move |e| !skip.contains(&unsafe { at::<u64>(*e) })).map(move |e| unsafe {
        let (id, id_len) = (at::<u64>(e + how.id), at::<u64>(e + how.id + 8));
        // Longer than any id: not worth a look.
        (if id_len == 0 || id_len > 64 { &[] } else { std::slice::from_raw_parts(id as *const u8, id_len as usize) }, at::<u32>(e + how.count) as u64)
    })
}

/// The entries of the hash table at `table`, each by the address just past it.
///
/// # Safety
/// `table` is one of Discord's tables with entries of `size`, and nobody writes to it meanwhile.
pub(crate) unsafe fn entries(table: u64, size: u64) -> impl Iterator<Item = u64> { unsafe {
    let (control, mask, count) = (at::<u64>(table), at::<u64>(table + 8), at::<u64>(table + 0x18));
    // An empty one has no memory of its own.
    let slots = if count == 0 || control == 0 || !mask.wrapping_add(1).is_power_of_two() || mask >= 1 << 24 { 0 } else { mask + 1 };
    // The top bit of a control byte is set where there is no entry.
    (0..slots).filter(move |i| at::<u8>(control + i) & 0x80 == 0).map(move |i| control - i * size)
} }

/// The record of `channel` if it is a thread, which has a member list of its own.
unsafe fn thread(cache: u64, channel: u64) -> Option<u64> { unsafe {
    let record = f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &channel);
    (record != 0 && THREADS.contains(&at::<u16>(record + KIND))).then_some(record)
} }

/// The online members of a thread. Discord puts the whole list together for this: not while drawing.
unsafe fn online_in_thread(cache: u64, record: u64) -> Option<u64> { unsafe {
    let rows = f::<unsafe extern "C-unwind" fn(u64, u64) -> [u64; 7]>(SECTIONS)(cache, record);
    let online = online_in(counted(rows[1], rows[2], SECTION, &NO_HEADING));
    f::<unsafe extern "C-unwind" fn(*const [u64; 7])>(DROP_SECTIONS)(&rows);
    online
} }

/// The online members in the member list of `channel`.
unsafe fn online_of(cache: u64, channel: u64) -> Option<u64> { unsafe {
    let list = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(GROUPS)(cache, channel);
    if list == 0 { return None; }
    online_in(counted(at(list + LIST_GROUPS), at(list + LIST_GROUPS + 8), GROUP, &[]))
} }

unsafe fn default_channel(cache: u64, server: u64) -> Option<u64> { unsafe {
    let [has, channel] = f::<unsafe extern "C-unwind" fn(u64, u64) -> [u64; 2]>(DEFAULT_CHANNEL)(cache, server);
    (has & 1 == 1).then_some(channel)
} }

/// The channel Discord opens a server with, for an account. Called on a thread of Vinny's.
pub(crate) fn first_channel(account: u64, server: u64) -> Option<u64> {
    // SAFETY: the functions are those `install` checked; `of_account` holds the client.
    HOOKED.load(Ordering::Relaxed).then(|| of_account(account, |client| unsafe { locked(client, |cache| default_channel(cache, server)) }.flatten())).flatten()
}

/// How many are in the server's voice channels you can view.
unsafe fn in_voice(cache: u64, server: u64) -> usize { unsafe {
    let Some(end) = entries(cache + SERVERS, SERVER_SIZE).find(|e| at::<u64>(e - SERVER_SIZE) == server) else { return 0 };
    let mut channels: HashMap<u64, usize> = HashMap::new();
    for state in entries(end - VOICE, VOICE_SIZE).map(|e| e - VOICE_SIZE) {
        if at::<u64>(state + VOICE_IN) & 1 == 1 { *channels.entry(at(state + VOICE_CHANNEL)).or_default() += 1; }
    }
    channels.into_iter().filter(|(c, _)| f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(CAN_VIEW)(cache, *c) & 1 == 1).map(|(_, n)| n).sum()
} }

/// None if the total isn't known: then nothing is shown. `count`: a thread's members are counted
/// now; else what was counted last is used.
///
/// # Safety
/// `cache` is the locked cache of the place's account.
unsafe fn read(cache: u64, place: Place, bits: u8, count: bool) -> Option<Counts> { unsafe {
    let Place { account, server, list, channel } = place;
    let [has, total] = f::<unsafe extern "C-unwind" fn(u64, u64) -> [u64; 2]>(TOTAL)(cache, server);
    if has & 1 == 0 { return None; }
    let voice = if list && bits & IN_VOICE != 0 { in_voice(cache, server) } else { 0 };
    let channel = channel.filter(|_| list).map(|c| f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(LIST_CHANNEL)(cache, c));
    let own = match channel.and_then(|c| Some((c, thread(cache, c)?))) {
        Some((c, record)) if count => {
            let online = online_in_thread(cache, record);
            with_state(|s| s.threads.insert((account, c), online));
            online
        }
        Some((c, _)) => match with_state(|s| s.threads.get(&(account, c)).copied()) {
            Some(online) => online,
            None => return Some(Counts { online: None, total, voice, counting: true }),
        },
        None => None,
    };
    let online = own.or_else(|| channel.and_then(|c| online_of(cache, c)))
        .or_else(|| with_state(|s| s.online.get(&(account, server)).copied()))
        // Lists that came before the plugin was switched on.
        .or_else(|| default_channel(cache, server).and_then(|c| online_of(cache, c)))
        .or_else(|| entries(cache + ONLINE, ONLINE_SIZE).find(|e| at::<u64>(e - ONLINE_SIZE) == server).map(|e| at(e - 8)));
    Some(Counts { online, total, voice, counting: false })
} }

/// Runs `look` on the locked cache of `client` (a `&Client`), which is alive meanwhile. This thread
/// holds none of Discord's locks.
unsafe fn locked<R>(client: u64, look: impl FnOnce(u64) -> R) -> Option<R> { unsafe {
    let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache_of(client)?, &HERE);
    Some(look(locked.cache()))
} }

/// [`locked`], for an account's client, on a thread of Vinny's.
fn of_account<R>(account: u64, look: impl FnOnce(u64) -> Option<R>) -> Option<R> {
    crate::forget::with_client(account, 0, |client| {
        // Without that account's client it gives another one.
        (crate::gateway::account_of(crate::gateway::client_key(client as u64)) == Some(account)).then(|| look(client as u64)).flatten()
    }).flatten()
}

// ------------------------------------------------------------------ what changes them

/// An event for account `me` arrived.
pub fn seen(event: &str, json: &str, me: Option<u64>) {
    if wanted() == 0 { return; }
    let Some(me) = me else { return };
    match event {
        "READY" => with_state(|s| s.forget(me)),
        "GUILD_MEMBER_LIST_UPDATE" => {
            let Some((server, online)) = serde_json::from_str(json).ok().and_then(|v| list_came(&v)) else { return };
            with_state(|s| s.online.insert((me, server), online));
        }
        "THREAD_MEMBER_LIST_UPDATE" | "THREAD_MEMBERS_UPDATE" | "VOICE_STATE_UPDATE" | "GUILD_MEMBER_ADD" | "GUILD_MEMBER_REMOVE" | "GUILD_CREATE" => {}
        _ => return,
    }
    check_soon();
}

/// The server and its online members, from GUILD_MEMBER_LIST_UPDATE.
fn list_came(data: &Value) -> Option<(u64, u64)> {
    // Whole ({"t","s","op","d"}) or just "d".
    let d = if data.get("t").is_some() && data.get("d").is_some() { &data["d"] } else { data };
    let groups = d["groups"].as_array()?;
    let online = groups.iter().filter(|g| g["id"] != "offline").filter_map(|g| g["count"].as_u64()).sum();
    Some((d["guild_id"].as_str()?.parse().ok()?, online))
}

/// Draws again soon if a number on screen isn't right any more.
fn check_soon() {
    let Some(wait) = with_state(|s| (!s.drawn.is_empty()).then(|| wait(s.redrawn, Instant::now()))) else { return };
    if CHECKING.swap(true, Ordering::AcqRel) { return; }
    let started = std::thread::Builder::new().name("vinny-count".into()).spawn(move || {
        // Discord applies the events meanwhile, and they come in bunches.
        std::thread::sleep(wait);
        CHECKING.store(false, Ordering::Release);
        let _ = std::panic::catch_unwind(check);
    });
    if started.is_err() { CHECKING.store(false, Ordering::Release); }
}

fn wait(redrawn: Option<Instant>, now: Instant) -> Duration {
    redrawn.map_or(SETTLE, |at| (at + REDRAW_APART).saturating_duration_since(now).max(SETTLE))
}

fn check() {
    let bits = wanted();
    if bits == 0 { return; }
    let drawn = with_state(|s| { s.forget_tips(Instant::now()); s.drawn.clone() });
    // SAFETY: Discord's functions, checked by `install`; the client is alive while this runs.
    // All of them, also after a change: each thread is counted.
    let changed = drawn.iter().filter(|(place, was, _)| of_account(place.account, |client| unsafe { locked(client, |cache| read(cache, *place, bits, true)) }).is_some_and(|now| now != *was)).count() > 0;
    if !changed { return; }
    // What is on screen is noted again as it is drawn.
    with_state(|s| { s.drawn.clear(); s.redrawn = Some(Instant::now()); });
    redraw();
}

/// Has Discord ask for the lists in the queue, one after the other.
fn ask_all() {
    loop {
        let ask = match with_state(|s| s.next(Instant::now())) {
            Ok(ask) => ask,
            Err(true) => { std::thread::sleep(ASK_APART); continue }
            Err(false) => return,
        };
        let Ask { account, server, .. } = ask;
        let asked = std::panic::catch_unwind(|| of_account(account, |client| unsafe {
            let channel = locked(client, |cache| {
                let not = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(NOT_ASKED)(cache, server) & 1 == 1;
                default_channel(cache, server).filter(|_| !not)
            })??;
            let ranges = f::<unsafe extern "C-unwind" fn() -> [u64; 3]>(RANGES)();
            f::<unsafe extern "C-unwind" fn(u64, u64, u64, *const [u64; 3], u64)>(ASK)(client, server, channel, &ranges, 1);
            Some(())
        }));
        if asked.is_err() { crate::log("MemberCount: asking for a member list panicked"); }
        if !matches!(asked, Ok(Some(()))) { with_state(|s| s.failed(ask, Instant::now())); }
        std::thread::sleep(ASK_APART);
    }
}

// ------------------------------------------------------------------ drawing

/// The counts for `place`, noted as drawn. None: there is nothing to show.
unsafe fn counts(client: u64, server: u64, list: bool, channel: Option<u64>, bits: u8) -> Option<Counts> { unsafe {
    let account = crate::gateway::account_of(crate::gateway::client_key(client))?;
    let place = Place { account, server, list, channel };
    let counts = locked(client, |cache| read(cache, place, bits, false))?;
    // A thread's count may be from the last visit.
    if with_state(|s| s.note(place, counts, Instant::now())) && list { check_soon(); }
    let known = counts?;
    if known.online.is_none() && !known.counting && with_state(|s| s.ask(account, server, Instant::now()))
        && std::thread::Builder::new().name("vinny-count-ask".into()).spawn(ask_all).is_err() {
        with_state(|s| s.asking = false);
    }
    Some(known)
} }

/// In place of [`TIP`].
unsafe extern "C-unwind" fn tip(me: u64, window: u64, app: u64) -> Element { unsafe {
    let below = std::mem::transmute::<u64, unsafe extern "C-unwind" fn(u64, u64, u64) -> Element>(TIP_ORIGINAL.load(Ordering::Relaxed))(me, window, app);
    let bits = wanted();
    if bits & IN_TIP == 0 || !ui::enabled() { return below; }
    let row = std::panic::catch_unwind(|| {
        APP.store(app, Ordering::Relaxed);
        let counts = counts(me + TIP_CLIENT, at(me + TIP_SERVER), false, None, bits)?;
        let zoom = row::scales().map_or(1.0, |s| s.0);
        let mut row = shown(counts, TIP_TEXT * zoom, zoom, false);
        ui::style(&mut row).padding_top(0.25 * TIP_TEXT * zoom).padding_left(2.0 * zoom);
        Some(row)
    });
    let Ok(Some(row)) = row else { return below };
    let mut all = ui::column(0.0);
    ui::add_div(&mut all, row);
    // An `Option`: its first word is 0 for none.
    if below.0[0] != 0 { ui::add_element(&mut all, below); }
    ui::finish(all)
} }

/// Whether one of Vinny's own windows is open in Discord's window `window`. They are painted with the
/// window's other boxes, so below a deferred tooltip.
fn covered(window: u64) -> bool {
    crate::question::is_open_in(window) || crate::raw_dialog::draws_in(window) || crate::review_dialog::draws_in(window)
        || crate::server_info_dialog::draws_in(window) || crate::translate_dialog::draws_in(window) || crate::permissions_dialog::draws_in(window)
        || crate::category_dialog::draws_in(window) || crate::tag_dialog::draws_in(window) || crate::edit_users_dialog::draws_in(window) || crate::expression_dialog::draws_in(window) || crate::timestamp_picker::draws_in(window) || crate::voice_messages::draws_in(window)
}

/// The member list of `window` was drawn without tooltips: draws it again once nothing covers it.
/// That a window of Vinny's goes doesn't draw the list again by itself: it is a view of its own.
fn uncover_later(window: u64) {
    if !with_state(|s| { let new = !s.covered.contains(&window); if new { s.covered.push(window); } new }) { return; }
    let done = move || with_state(|s| s.covered.retain(|w| *w != window));
    let started = std::thread::Builder::new().name("vinny-count-tips".into()).spawn(move || {
        while wanted() != 0 && covered(window) { std::thread::sleep(LOOK_APART); }
        done();
        redraw();
    });
    if started.is_err() { done(); }
}

/// In place of [`HEADING_IN`]. By hand: its caller, [`LIST`], has the app's context in x20, the
/// window in x21 and the rest in its frame.
#[unsafe(naked)]
unsafe extern "C-unwind" fn heading_in() { std::arch::naked_asm!("mov x2, x20", "mov x3, sp", "mov x4, x21", "b {ours}", ours = sym heading_put_in) }

unsafe extern "C-unwind" fn heading_put_in(node: *const ui::Div, heading: u64, cx: *const u64, frame: u64, window: u64) -> ui::Div { unsafe {
    let mut node = std::mem::transmute::<u64, unsafe extern "C-unwind" fn(*const ui::Div, u64) -> ui::Div>(HEADING_ORIGINAL.load(Ordering::Relaxed))(node, heading);
    let bits = wanted();
    if bits & IN_LIST == 0 || !ui::enabled() { return node; }
    let row = std::panic::catch_unwind(|| {
        APP.store(*cx, Ordering::Relaxed);
        // Without a server it is a group's list.
        let server = some(frame + FRAME_PLACE)?;
        let counts = counts(frame + FRAME_CLIENT, server, true, some(frame + FRAME_PLACE + 0x10), bits)?;
        let zoom = row::scales().map_or(1.0, |s| s.0);
        let size = LIST_TEXT * zoom;
        let tips = !covered(window);
        if !tips { uncover_later(window); }
        let mut row = shown(counts, size, zoom, tips);
        ui::style(&mut row).justify_center().flex_wrap().padding_sides(0.0, size).padding_top(size).line_height(1.2 * size).keep_size();
        Some(row)
    });
    if let Ok(Some(row)) = row {
        // The box is a column, and the list comes after this.
        ui::add_div(&mut node, row);
    }
    node
} }

fn number(n: Option<u64>) -> String { n.map_or("?".into(), thousands) }

/// The row of counts. `tips`: each has its tooltip.
unsafe fn shown(counts: Counts, size: f32, zoom: f32, tips: bool) -> ui::Div { unsafe {
    let mut all = ui::div();
    ui::style(&mut all).flex_row().center().gap(BETWEEN * size);
    let (online, total) = (number(counts.online), thousands(counts.total));
    let part = |icon: ui::Div, words: &str, color: ui::Color, group: &'static str, tip: String| {
        let mut part = ui::div();
        ui::style(&mut part).flex_row().center().gap(BESIDE * size).keep_size();
        ui::add_div(&mut part, icon);
        let mut text = ui::div();
        ui::style(&mut text).text_size(size).text_color(color);
        ui::add_string(&mut text, string(words));
        ui::add_div(&mut part, text);
        if tips { add_tip(&mut part, group, &tip); }
        part
    };
    let mut dot = ui::div();
    ui::style(&mut dot).size(DOT * zoom, DOT * zoom).radius(DOT * zoom / 2.0).background(themed("status-online", GREEN));
    ui::add_div(&mut all, part(boxed(DOT_BOX * zoom, dot), &online, GREEN, ONLINE_GROUP, format!("{online} online in this channel")));
    let mut ring = ui::div();
    ui::style(&mut ring).size(RING * zoom, RING * zoom).radius(RING * zoom / 2.0).border(RING_LINE * zoom, themed("icon-status-offline", GREY));
    ui::add_div(&mut all, part(boxed(ICON_BOX * zoom, ring), &total, GREY, TOTAL_GROUP, format!("{total} total server members")));
    if counts.voice > 0 {
        let voice = thousands(counts.voice as u64);
        let mut icon = ui::div();
        ui::add_icon(&mut icon, "icons/Microphone.svg", ICON_BOX * zoom, GREY);
        ui::add_div(&mut all, part(icon, &voice, GREY, VOICE_GROUP, format!("{voice} members in voice")));
    }
    all
} }

/// gpui's element for what is painted later: the child, then its priority among those.
#[repr(C)]
struct Deferred { child: Element, priority: u64 }

/// Gives a box an id. False if it has one.
unsafe fn name(part: &mut ui::Div, name: &'static str) -> bool { unsafe {
    let slot = f::<unsafe extern "C-unwind" fn(*mut ui::Div) -> *mut u8>(INNER)(part).add(ID);
    // 0xff: none. 2: a string, 8 bytes in.
    if *slot != 0xff { return false; }
    std::ptr::write(slot.add(8) as *mut _, crate::settings_page::static_string(name));
    slot.write(2);
    true
} }

/// [`add_tip`] for another plugin's box; nothing where this Discord isn't known.
pub(crate) unsafe fn tip_below(part: &mut ui::Div, group: &'static str, tip: &str) { if HOOKED.load(Ordering::Relaxed) { unsafe { add_tip(part, group, tip) } } }

/// The tooltip below a count. An ordinary child would lie under the rows, which are painted after it.
/// The area the mouse is looked for in is deferred too: a group is only known while it is painted.
unsafe fn add_tip(part: &mut ui::Div, group: &'static str, tip: &str) { unsafe {
    let mut area = ui::div();
    ui::style(&mut area).cover();
    // The id and a hover style of its own, though empty: without both gpui doesn't draw again when the
    // mouse comes or goes, and the tooltip shows only if something else happens to.
    if !ui::group(&mut area, group) || !name(&mut area, group) || ui::hover_style(&mut area).is_none() { return; }
    crate::composer::tip_at(&mut area, group, |bubble| { ui::style(bubble).line_height(18.0); ui::add_string(bubble, string(tip)); }, false,
        |over| { over.left(-150.0).right(-150.0).top_fraction(1.0).justify_center().padding_top(8.0); });
    let later = Deferred { child: ui::finish(area), priority: 0 };
    ui::add_element(part, f::<unsafe extern "C-unwind" fn(*const Deferred) -> Element>(DEFERRED)(&later));
} }

/// In the middle of a square.
unsafe fn boxed(size: f32, what: ui::Div) -> ui::Div { unsafe {
    let mut square = ui::div();
    ui::style(&mut square).size(size, size).flex_row().center().justify_center().keep_size();
    ui::add_div(&mut square, what);
    square
} }

/// Hooks the tooltip and the member list, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &GUARDS)?;
    for (range, new, original) in [(TIP, tip as *const () as usize, &TIP_ORIGINAL), (HEADING_IN, heading_in as *const () as usize, &HEADING_ORIGINAL)] {
        vinny_hook::points::hookable(m, m.text_base + range.0)?;
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, new)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn everybody_but_the_offline_is_online() {
        let count = |groups: &[(&str, u64)]| online_in(groups.iter().map(|g| (g.0.as_bytes(), g.1)));
        assert_eq!(count(&[("77", 3), ("online", 1200), ("offline", 9000)]), Some(1203));
        assert_eq!(count(&[("offline", 4)]), Some(0));
        assert_eq!((count(&[]), count(&[("unknown", 0)])), (None, None), "no list yet");
    }

    #[test]
    fn an_event_says_how_many_are_online() {
        let d = json!({"guild_id": "7", "id": "everyone", "groups": [{"id": "online", "count": 5}, {"id": "9", "count": 2}, {"id": "offline", "count": 50}]});
        assert_eq!(list_came(&d), Some((7, 7)));
        assert_eq!(list_came(&json!({"t": "GUILD_MEMBER_LIST_UPDATE", "op": 0, "s": 1, "d": d})), Some((7, 7)));
        assert_eq!(list_came(&json!({"guild_id": "7"})), None);
    }

    #[test]
    fn discords_lists_and_tables_are_read() {
        let ids = ["online", "offline"];
        // Rows of a thread: a heading, a member, a heading.
        let mut rows = [[0u64; 6]; 3];
        for (row, id, count) in [(0, ids[0], 4u32), (2, ids[1], 6)] {
            rows[row] = [6, id.as_ptr() as u64, id.len() as u64, 0, 0, (7 << 32) | count as u64];
        }
        rows[1][0] = NO_HEADING[0];
        assert_eq!(online_in(unsafe { counted(rows.as_ptr() as u64, 3, SECTION, &NO_HEADING) }), Some(4));
        // A table of four with entries in the slots 0 and 2, which lie before the control bytes.
        let table: [u64; 9] = [0, 0, 30, 300, 0, 0, 10, 100, u64::from_le_bytes([1, 0xff, 1, 0xff, 0xff, 0xff, 0xff, 0xff])];
        let control = &raw const table[8] as u64;
        let head = [control, 3, 1, 2];
        let read: Vec<(u64, u64)> = unsafe { entries(head.as_ptr() as u64, ONLINE_SIZE).map(|e| (at(e - ONLINE_SIZE), at(e - 8))).collect() };
        assert_eq!(read, [(10, 100), (30, 300)]);
        assert_eq!(unsafe { entries([control, 3, 3, 0].as_ptr() as u64, ONLINE_SIZE) }.count(), 0);
    }

    #[test]
    fn a_list_is_asked_for_once() {
        let (mut s, now) = (State::default(), Instant::now());
        assert!(s.ask(1, 7, now));
        assert!(!s.ask(1, 7, now) && !s.ask(1, 8, now), "one worker");
        let next = |s: &mut State| s.next(now).map(|a| (a.account, a.server));
        assert_eq!([next(&mut s), next(&mut s), next(&mut s)], [Ok((1, 7)), Ok((1, 8)), Err(false)]);
        assert!(!s.ask(1, 7, now), "not again");
        s.online.insert((1, 7), 3);
        s.online.insert((2, 7), 4);
        s.forget(1);
        assert_eq!(s.online.len(), 1);
        assert!(s.ask(1, 7, now), "after a new sign-in");
    }

    #[test]
    fn a_failed_one_is_tried_again_while_it_is_shown() {
        let (mut s, now) = (State::default(), Instant::now());
        let tip = Place { account: 1, server: 7, list: false, channel: None };
        s.ask(1, 7, now);
        let ask = s.next(now).unwrap();
        s.failed(ask, now);
        assert_eq!((s.next(now), s.asked.len()), (Err(false), 0), "not shown: the next draw asks");
        s.note(tip, Some(Counts { online: None, total: 9, voice: 0, counting: false }), now);
        s.ask(1, 7, now);
        let mut at = now;
        for tries in 1..=TRIES {
            let ask = s.next(at).unwrap();
            assert_eq!(ask.tries, tries);
            s.failed(ask, at);
            assert_eq!(s.next(at), Err(tries < TRIES));
            at += RETRY;
        }
        assert!(s.asked.is_empty());
    }

    #[test]
    fn redraws_keep_their_distance() {
        let now = Instant::now();
        assert_eq!(wait(None, now), SETTLE);
        assert_eq!(wait(Some(now), now), REDRAW_APART);
        assert_eq!(wait(Some(now), now + REDRAW_APART * 2), SETTLE);
    }

    #[test]
    fn a_member_list_in_each_window_is_followed() {
        let (mut s, now) = (State::default(), Instant::now());
        let list = |channel| Place { account: 1, server: 7, list: true, channel: Some(channel) };
        let tip = Place { account: 1, server: 7, list: false, channel: None };
        assert!(s.note(tip, None, now) && s.note(list(1), None, now) && s.note(list(2), None, now));
        assert!(!s.note(list(1), None, now), "drawn again");
        for channel in 3..=5 { s.note(list(channel), None, now); }
        assert_eq!(s.drawn.iter().map(|d| d.0).collect::<Vec<_>>(), [tip, list(1), list(3), list(4), list(5)]);
    }

    #[test]
    fn a_tooltip_long_gone_is_not_followed() {
        let (mut s, now) = (State::default(), Instant::now());
        let place = |server, list| Place { account: 1, server, list, channel: None };
        for (server, list) in [(7, false), (8, false), (9, true)] { s.note(place(server, list), None, now); }
        s.note(place(8, false), None, now + TIP_KEPT / 2);
        let left = |s: &State| s.drawn.iter().map(|d| d.0.server).collect::<Vec<_>>();
        s.forget_tips(now + TIP_KEPT / 2);
        assert_eq!(left(&s), [7, 9, 8]);
        s.forget_tips(now + TIP_KEPT);
        assert_eq!(left(&s), [9, 8], "8 was drawn again meanwhile");
        s.forget_tips(now + TIP_KEPT * 9);
        assert_eq!(left(&s), [9], "a member list stays");
    }

    #[test]
    fn unknown_is_a_question_mark() { assert_eq!((number(None), number(Some(12345))), ("?".into(), "12,345".into())); }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [TIP, HEADING_IN] {
            vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap();
            assert!(!crate::hidden_channels::tests::reads_stack_arguments(&crate::hidden_channels::tests::code(&m, range)));
        }
        let word = |range: Range, at: u64| crate::hidden_channels::tests::code(&m, range)[((at - range.0) / 4) as usize];
        // `add xD, xN, #n` and `bl`.
        let add = |to: u32, from: u32, n: u64| 0x9100_0000 | (n as u32) << 10 | from << 5 | to;
        let call = |from: u64, to: u64| 0x9400_0000 | (((to as i64 - from as i64) / 4) as u32 & 0x03ff_ffff);
        // The member list's frame: the place is written to it, the client is passed from it, and the call is where it was.
        assert_eq!([word(LIST, 0x2bbc5a0), word(LIST, 0x2bbc5b4)], [add(8, 31, FRAME_PLACE), call(0x2bbc5b4, PLACE.0)]);
        assert_eq!(word(LIST, 0x2bbc600), add(0, 31, FRAME_CLIENT));
        assert_eq!([word(LIST, 0x2bbc358), word(LIST, 0x2bbe894)], [0xaa02_03f4, call(0x2bbe894, HEADING_IN.0)]);
        // The window: kept in the frame, and in x21 again before the call (`mov x21, x1`, `str` and `ldr x21, [sp, #0x50]`).
        assert_eq!([0x2bbc35c, 0x2bbc8a0, 0x2bbe300].map(|at| word(LIST, at)), [0xaa01_03f5, 0xf900_2bf5, 0xf940_2bf5]);
        // Then the banner and the list go into the box, below what Vinny adds.
        assert_eq!([word(LIST, 0x2bbe8c0), word(LIST, 0x2bbe920)], [call(0x2bbe8c0, BANNER_IN.0), call(0x2bbe920, ROWS_IN.0)]);
        // A deferred element: its last word is the priority, `ldp x8, x2, [x0, #0x18]`.
        assert_eq!((word(DEFERRED_LATER, 0xab7cc40), std::mem::offset_of!(Deferred, priority)), (0xa941_8808, 0x20));
        // A box's id, `ldrb w10, [x9, #ID]`; its hover state is made for a hover style (`ldr x8, [x22, #0x498]`),
        // but not without an id (`cmp w8, #0xff`); a change of it draws the view again.
        assert_eq!(word(BOX_ID, 0xab763b8), 0x3940_0000 | (ID as u32) << 10 | 9 << 5 | 10);
        assert_eq!([word(HOVER_STATE, 0xa9879b0), word(HOVER_STATE, 0xa9879ec)], [0x7103_fd1f, 0xf942_4ec8]);
        assert_eq!(word(HOVER_CHANGED, 0xaae9a78), call(0xaae9a78, 0xa9e8e0c));
        // Asking for a list, as opening a server does.
        assert_eq!([0xbce97fc, 0xbce9814].map(|at| word(OPENED, at)), [call(0xbce97fc, RANGES.0), call(0xbce9814, ASK.0)]);
        // The voice states of a server, and a state's channel (its entry has the person's id before it).
        assert_eq!([word(VOICE_READ, 0xe165170), word(VOICE_CAME, 0xde4bb24)], [0xd100_0000 | (VOICE as u32) << 10 | 28 << 5, 0xa940_0000 | ((VOICE_IN - 8) as u32 / 8) << 15 | 8 << 10 | 1 << 5 | 24]);
        // The online count of an event goes into the table Vinny reads.
        assert_eq!([word(LIST_CAME, 0xdebf3b4), word(LIST_CAME, 0xdebf3c4)], [0x5280_0000 | (ONLINE as u32) << 5 | 8, call(0xdebf3c4, ONLINE_SET.0)]);
        // The total's two words.
        assert_eq!([word(TOTAL, 0xe0797dc), word(TOTAL, 0xe0797e4)], [0xd106_e328, 0xd106_c328]);
    }
}
