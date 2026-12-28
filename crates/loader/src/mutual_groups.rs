//! MutualGroupDMs: one more tab in the full profile, "2 Mutual Groups", with the group DMs you and
//! that person are both in. A click on one closes the profile and opens the group.
//!
//! Research: `vault/Research/Profile Plugins - Mutual Groups.md`.
//!
//! Stable 2.0.102170 [V]. [`TABS`] builds the open tab's page, then the tab bar. While it runs:
//! - [`BAR`] gets the bar's items: Vinny adds one, narrows the gaps, and marks its own as selected;
//! - while Vinny's tab is open, Discord is told to draw "Mutual Servers" (as an argument only), and
//!   when it is done with that page ([`DONE`], called before the bar) Vinny puts its own there.
//!
//! Discord's own selected tab never holds anything it doesn't know. A press on Vinny's tab sets it to
//! "About"; that Vinny's is open is kept here, per view, until a tab of Discord's is chosen.
//!
//! The groups come from Discord's cache. A draw may not take its lock, so a thread of Vinny's asks,
//! again each second while the profile is drawn. No name or id is logged (D15).
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vinny_hook::inline::safe_read;

use crate::emoji_facts::{id_list, shared_text, word, ChannelOf, Location, Lock, Locked, Unlock, CHANNEL, CHANNELS, LOCK, UNLOCK};
use crate::message_row::{self as row, f, Node, Range};
use crate::name_facts::{self, DISPLAY_NAME, FRIEND, USERNAME, USERS};
use crate::translation_row::{string, STRING};
use crate::who_reacted::USER;

/// (&context, tab) -> box: the page and the bar. Replaced.
const TABS: Range = (0x7502dbc, 0x7505f24, 0x39ced1207d5d25a9);
/// (tab, ..) -> string through x8: a tab's label. [`TABS`] asks first for the page's spoken name. Replaced.
const LABEL: Range = (0x755cfa8, 0x755d150, 0x57f0c98fdf637ef6);
/// (&the bar's builder, theme) -> box. [`TABS`] is its only caller. Replaced.
const BAR: Range = (0x753344c, 0x753351c, 0xf6b8ae1a429a8a90);
/// (box) -> box: the last touch on a page, then on the bar; other parts of a profile use it too. Replaced.
const DONE: Range = (0x744c9a4, 0x744ca08, 0x60645f7ee4c20a17);
/// (view, &event moved in, &cx): what was pressed in a profile. An id it doesn't know does nothing. Replaced.
const PRESS: Range = (0x7584598, 0x75867d4, 0xe0aad46b617e096f);
const HOOKS: [Range; 5] = [TABS, LABEL, BAR, DONE, PRESS];

/// (view, tab, &cx): opens a tab, and draws the view again.
const SELECT: Range = (0x7554a14, 0x7554bb4, 0x4ef440cd246500ce);
/// (view) -> the name of its session, by which Discord finds the workspace.
const NAME: Range = (0x9567020, 0x956704c, 0x5f19d91b9c525786);
/// (name, name, app, boxed function, its table, 1, the table of what runs if there is no workspace): runs
/// it as (its data, workspace, window, &cx) once the app isn't busy, and frees its box.
const IN_WORKSPACE: Range = (0x7002870, 0x70028a0, 0xa1d6efbfcc0ea958);
/// (workspace, &cx): closes the dialogs and what lies over the chat, the profile among them.
const CLOSE_ALL: Range = (0x6ff6fa4, 0x6ff6fd0, 0xea1c23b747e04afb);
/// (workspace, channel, window, &cx): opens a DM or a group, as a click in the DM list does.
const OPEN: Range = (0x6fda768, 0x6fda7c8, 0x3f5b38622a392709);
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
/// (&string) -> its text and length.
const TEXT_OF: Range = (0xab87f04, 0xab87f40, 0x3358b26630209de8);
/// (&string or none): drops it.
const DROP_STRING: Range = (0x9be4c, 0x9be7c, 0x6afedb3e9d010487);
/// (&box): drops it.
const DROP_NODE: Range = (0x9d405e8, 0x9d40600, 0x6d9d7b6b5c87bbcc);
/// (&Vec, its length, how many more, align, size).
const GROW: Range = (0xec7028c, 0xec702ac, 0xa93913b15edc91c9);

// The boxes of the Mutual Servers page. Unless said otherwise: (box) -> box.
const NEW: Range = (0x55018e8, 0x55018ec, 0xedc3bbe49fd7ece2);
/// (box, name, its length).
const ID: Range = (0x9a5a4e8, 0x9a5a5dc, 0x5b493d2177afb2a5);
const CHILD: Range = (0x9a5a5dc, 0x9a5a65c, 0xeee8f6dcc7ef5e74);
const COLUMN: [Range; 2] = [(0x9da085c, 0x9da092c, 0xe84f5307df7b909a), (0x9da1914, 0x9da19e4, 0xff6d9ad67c00d816)];
/// The text's column takes the room that is left.
const REST: [Range; 2] = [(0x7719940, 0x77199b0, 0x1d1d105593fe8d98), (0x7719b54, 0x7719ba0, 0x1aa1aa34d8cf8fde)];
/// One line, cut off at the end.
const LINE: [Range; 3] = [(0x7a74e30, 0x7a74e8c, 0x5cb4f57e9862d7a5), (0x75b19b0, 0x75b1a00, 0x389c7011e98d0af2), (0x75b1920, 0x75b19b0, 0xaf85efe8a3bf9b46)];
/// (box, one of Discord's text styles), and the two on that page: a name, and the line below it.
const TEXT_STYLE: Range = (0x7719d14, 0x7719d68, 0x8cef8e494f4a5d16);
const STYLE_NAME: u32 = 0x13;
const STYLE_SMALL: u32 = 0xd;
/// (box, colour), and where the theme has the small line's.
const COLOUR: Range = (0x7719c64, 0x7719cbc, 0x1ac5f733ee81d167);
const THEME_SMALL: u64 = 0xad0;
/// (box, &string moved in): a name with its spoken text, and plain text.
const NAME_TEXT: Range = (0x7490244, 0x749032c, 0x4201280cddcb4ec0);
const TEXT: Range = (0x76a831c, 0x76a836c, 0xe10316a98963d89d);
/// (&key, &spoken name, &the id its press has, theme) -> box: a row. The strings are moved in.
const ROW: Range = (0x755caa0, 0x755ccfc, 0xa450de0a2836b130);
/// (&key, &name) -> [`Avatar`] through x8; (&avatar moved in, &address, web or the app's own) -> the same; (&avatar, theme) -> box.
const AVATAR_NEW: Range = (0x963fda0, 0x963fe04, 0x514495051d5453b1);
const AVATAR_URL: Range = (0x963ff24, 0x96400e8, 0xb732cf64664cc437);
const AVATAR: Range = (0x98e6824, 0x98e6b24, 0xaf1145fa4a31c942);
/// (box, 1): it isn't squeezed.
const FIXED: Range = (0x76e085c, 0x76e08d0, 0x34fa6b4deb948894);
/// (&heading, &body or none, 0, theme) -> box: what an empty page shows. The strings are moved in.
const EMPTY: Range = (0x755bdfc, 0x755c198, 0xfc96b56a1ce19b36);

const CALLED: [Range; 36] = [
    SELECT, NAME, IN_WORKSPACE, CLOSE_ALL, OPEN, ALLOC, TEXT_OF, DROP_STRING, DROP_NODE, GROW, NEW, ID, CHILD, COLUMN[0], COLUMN[1], REST[0], REST[1], LINE[0], LINE[1], LINE[2],
    TEXT_STYLE, COLOUR, NAME_TEXT, TEXT, ROW, AVATAR_NEW, AVATAR_URL, AVATAR, FIXED, EMPTY, STRING, LOCK, UNLOCK, CHANNEL, USER, FRIEND,
];
/// Not called; the layouts here come from them.
const RELIED: [Range; 16] = [
    (0x757f90c, 0x7584598, 0xed18b4c247229db4), // the full profile: the context
    (0x7554f5c, 0x75554cc, 0x60a9729f3dd5f6f6), // which tab is open; and whether it's a bot
    (0x73976c0, 0x7397744, 0x4c08d4c6510ecf78), // which pages TABS doesn't draw itself: not Mutual Servers
    (0x72ed728, 0x72edb68, 0x709c3be979e0f22e), // a bar's item
    (0x744af28, 0x744b104, 0xd6ec5728c619e278), // a bar's builder
    (0x744b104, 0x744b14c, 0xc6074dfb10a34774),
    (0x744b1c4, 0x744b23c, 0xb0a9f33a75d1e48a), // its selected item
    (0x755cedc, 0x755cefc, 0xd3362098aa78a1cd), // the tabs' keys
    (0x7431c6c, 0x7432a04, 0x493e2963ab820dba), // the rows of mutual servers
    (0x7432a04, 0x7433d34, 0xeb2dd01fa61e542f), // and of mutual friends
    (0xca62a14, 0xca63154, 0x9d14298f2b1d3604), // a channel written as JSON: its fields
    (0x94c79f4, 0x94c7be4, 0xf3c35e5195a12fc5), // a group's picture, or the name of one of the app's own
    (0xd32dd30, 0xd32de64, 0x20f850defe37d265), // and which one
    (0x6fda2b0, 0x6fda384, 0xf9b82f5546d22ac8), // closes every dialog in every window
    (0x2137564, 0x21375ec, 0x066c7f17074ede49), // opens a channel by a session's name: how, and [`SKIPPED`]
    (0x2169994, 0x21699b4, 0x8192646f123a35b2), // and what it runs
];
/// Data, not code: the table of what runs if there is no workspace (it logs that).
const SKIPPED: Range = (0x19e19b80, 0, 0);

/// In the context: the cx (the app, then the view's id) and the theme's holder. The view is first.
const CONTEXT_CX: u64 = 0x8;
const CONTEXT_THEME: u64 = 0x18;
const CX_ENTITY: u64 = 0x8;
/// In the view: its client, whose profile it is, the tab chosen, and whether that no longer counts.
const VIEW_CLIENT: u64 = 0x20;
const VIEW_USER: u64 = 0x788;
const VIEW_TAB: u64 = 0x922;
const VIEW_TAB_OLD: u64 = 0x925;
const ABOUT: u32 = 0;
const MUTUAL_SERVERS: u32 = 4;

/// In a bar's builder: first the items (a `Vec`), then the gap (1 and a number) and the selected item's id.
const BAR_GAP: u64 = 0x20;
const BAR_SELECTED: u64 = 0x58;
/// Discord's is 24. Vencord narrows its Discord's too, "so our tab can fit".
const GAP: f32 = 16.0;

/// In an event: 0, this word, then the pressed id.
const EVENT_PRESS: u64 = 1 << 63;
const EVENT_ID: u64 = 0x10;
const A_TAB: &str = "fp-tab:";
const TAB_ID: &str = "fp-tab:vinny-mutual-groups";
const ROW_ID: &str = "fp-vinny-group:";

/// The channels: the first one, then how many. One's size, and in it:
const TABLE: u64 = 0x28;
const ENTRY: usize = 0xc0;
const LAST_MESSAGE: usize = 0x20;
const CHANNEL_ID: usize = 0x58;
pub(crate) const CHANNEL_NAME: usize = 0x60;
pub(crate) const PRIVATE: usize = 0x90;
pub(crate) const TYPE: usize = 0xbc;
pub(crate) const GROUP_DM: u16 = 3;
/// In the private part: the recipients' ids, the icon, and the recipients as records if there are no ids.
pub(crate) const RECIPIENTS: usize = 0x18;
pub(crate) const ICON: usize = 0x40;
pub(crate) const RECORDS: usize = 0x58;
const RECORD: u64 = 0x90;
const USER_ID: u64 = 0x28;
const USER_BOT: u64 = 0x82;
/// Who is signed in: a user's record, 2 in front if nobody.
const ME: u64 = 0x3870;
const MOST_CHANNELS: u64 = 1 << 17;
const MOST_MEMBERS: u64 = 1 << 10;
const LONGEST: u64 = 512;

/// The first draw of a profile waits this long for the groups, so that the tab doesn't come later.
const WAIT: Duration = Duration::from_millis(5);
const AGAIN: Duration = Duration::from_secs(1);
const MOST: usize = 32;

static ON: AtomicBool = AtomicBool::new(false);
static HERE: Location = Location::of(b"vinny/mutual_groups.rs\0");
/// Discord's own functions, in the order of [`HOOKS`].
static BEFORE: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

#[repr(C)]
struct Text([u64; 3]);
#[repr(C)]
struct Avatar([u64; 0xa8 / 8]);
const AVATAR_SIZE: usize = 0x90;
/// 40 px.
const SIZE_40: u8 = 4;
/// "None" in a string's place.
const NONE: Text = Text([0xff, 0, 0]);

type TabsFn = unsafe extern "C-unwind" fn(u64, u32) -> u64;
type LabelFn = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64) -> Text;
type BarFn = unsafe extern "C-unwind" fn(u64, u64) -> u64;
type DoneFn = unsafe extern "C-unwind" fn(u64) -> u64;
type PressFn = unsafe extern "C-unwind" fn(u64, u64, u64);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// The plugin was switched; what is on screen follows at once.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on { return; }
    if !on {
        lock(&OPENED).0.clear();
        lock(&KNOWN).take();
    }
    crate::window_refresh::soon(row::any_app().unwrap_or(0));
}

// ------------------------------------------------------------------ the groups

#[derive(Clone, Debug, PartialEq)]
struct Group { id: u64, name: String, members: usize, /** Its picture's address. */ icon: String }

/// `tab`: not for bots and not for yourself.
#[derive(Clone, Debug, PartialEq)]
struct Found { tab: bool, groups: Vec<Group> }

struct Known { found: Option<Arc<Found>>, asked: Instant, waiting: bool }
/// By account and user.
static KNOWN: Mutex<Option<HashMap<(u64, u64), Known>>> = Mutex::new(None);

/// What Discord has about a group. `people`: each id, and the record that came with the group, or 0.
#[derive(Debug, PartialEq)]
struct Raw { id: u64, last: Option<u64>, name: Option<String>, icon: Option<String>, people: Vec<(u64, u64)> }

/// The groups among `channels` (entries as they lie in Discord's memory).
fn raw_groups(channels: &[u8]) -> Vec<Raw> {
    channels.chunks_exact(ENTRY).filter(|e| u16::from_le_bytes([e[TYPE], e[TYPE + 1]]) == GROUP_DM).filter_map(|e| {
        let private = safe_read(word(e, PRIVATE).filter(|p| *p != 0)?, RECORDS + 8)?;
        let inside = |n| word(&private, n);
        Some(Raw {
            id: word(e, CHANNEL_ID)?,
            last: (word(e, LAST_MESSAGE)? == 1).then(|| word(e, LAST_MESSAGE + 8)).flatten(),
            name: shared_text(word(e, CHANNEL_NAME)?, word(e, CHANNEL_NAME + 8)?, LONGEST),
            icon: shared_text(inside(ICON)?, inside(ICON + 8)?, LONGEST),
            people: people(inside(RECIPIENTS)?, inside(RECIPIENTS + 8)?, inside(RECORDS)?)?,
        })
    }).collect()
}

pub(crate) fn people(ids: u64, count: u64, records: u64) -> Option<Vec<(u64, u64)>> {
    if count > MOST_MEMBERS { return None; }
    if count != 0 { return Some(id_list(ids, count).ok()?.into_iter().map(|id| (id, 0)).collect()); }
    if records == 0 { return Some(vec![]); }
    let list = safe_read(records, 0x18)?;
    let (first, count) = (word(&list, 8)?, word(&list, 0x10)?);
    if count > MOST_MEMBERS { return None; }
    (0..count).map(|i| { let r = first + i * RECORD; Some((word(&safe_read(r + USER_ID, 8)?, 0)?, r)) }).collect()
}

/// Those `user` is in, in the DM list's order: the newest message first. Someone without a known name is left out of a group's.
fn mutual(mut all: Vec<Raw>, user: u64, name_of: impl Fn(u64, u64) -> Option<String>) -> Vec<Group> {
    all.retain(|g| g.people.iter().any(|p| p.0 == user));
    all.sort_by_key(|g| Reverse(g.last.unwrap_or(g.id)));
    all.into_iter().map(|g| Group {
        id: g.id,
        name: g.name.unwrap_or_else(|| g.people.iter().filter_map(|&(id, record)| name_of(id, record)).collect::<Vec<_>>().join(", ")),
        members: g.people.len() + 1,
        icon: match g.icon {
            Some(hash) => format!("https://cdn.discordapp.com/channel-icons/{}/{hash}.webp?size=80", g.id),
            // One of the app's own pictures, by the name Discord's DM list gives its avatars.
            None => format!("group_dms/icon{}.png", g.id >> 22 & 7),
        },
    }).collect()
}

/// Asks Discord's cache. On a thread of Vinny's, which holds no lock of Discord's.
fn look(account: u64, user: u64) -> Option<Found> {
    // SAFETY: Discord's functions, checked by `install`; the client is alive while this runs.
    crate::forget::with_client(account, 0, |client| unsafe {
        let cache = crate::cached_messages::cache_of(client as u64)?;
        let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
        let cache = locked.cache();
        let at = |p: u64| safe_read(p, 8).and_then(|b| word(&b, 0));
        let person = |id: u64| f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(cache + USERS, &id);
        let known = person(user);
        let bot = known != 0 && safe_read(known + USER_BOT, 1)?[0] == 1;
        if bot || (at(cache + ME)? != 2 && at(cache + ME + USER_ID)? == user) { return Some(Found { tab: false, groups: vec![] }); }
        let (first, count) = (at(cache + CHANNELS + TABLE)?, at(cache + CHANNELS + TABLE + 8)?);
        if count > MOST_CHANNELS { return None; }
        let mut all = if count == 0 { vec![] } else { raw_groups(&safe_read(first, count as usize * ENTRY)?) };
        // Only what Discord finds by its id too.
        all.retain(|g| f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &g.id) != 0);
        let groups = mutual(all, user, |id, record| {
            let nick = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(FRIEND)(cache, id);
            let record = match person(id) { 0 => record, known => known };
            let of = |field: u64| (record != 0).then(|| name_facts::name(record + field)).flatten();
            (nick != 0).then(|| name_facts::name(nick)).flatten().or_else(|| of(DISPLAY_NAME)).or_else(|| of(USERNAME))
        });
        Some(Found { tab: true, groups })
    })?
}

/// What is known about the groups with `user`; asked for in the background.
fn known(account: u64, user: u64, app: u64) -> Option<Arc<Found>> {
    let (key, now) = ((account, user), Instant::now());
    let first = {
        let mut all = lock(&KNOWN);
        let all = all.get_or_insert_with(HashMap::new);
        match all.get_mut(&key) {
            Some(k) if k.waiting || now.duration_since(k.asked) < AGAIN => return k.found.clone(),
            Some(k) => { (k.asked, k.waiting) = (now, true); false }
            None => {
                if all.len() >= MOST { all.clear(); }
                all.insert(key, Known { found: None, asked: now, waiting: true });
                true
            }
        }
    };
    let (tx, rx) = mpsc::sync_channel::<()>(1);
    let started = std::thread::Builder::new().name("vinny-groups".into()).spawn(move || {
        let found = catch_unwind(|| look(account, user)).ok().flatten().map(Arc::new);
        let changed = {
            let mut all = lock(&KNOWN);
            let Some(k) = all.as_mut().and_then(|a| a.get_mut(&key)) else { return };
            k.waiting = false;
            // No answer leaves what was known.
            let changed = found.is_some() && k.found != found;
            if changed { k.found = found; }
            changed
        };
        // Drawn without waiting for this: draw it again.
        if tx.try_send(()).is_err() && changed { crate::window_refresh::soon(app); }
    }).is_ok();
    if started && first { let _ = rx.recv_timeout(WAIT); }
    // Hung up before what is known is read: an answer after this draws the window again.
    drop(rx);
    let mut all = lock(&KNOWN);
    let k = all.as_mut()?.get_mut(&key)?;
    if !started { k.waiting = false; }
    k.found.clone()
}

/// Vencord's `getMutualGDMCountText`.
fn label(count: usize) -> String {
    match count { 0 => "No Mutual Groups".into(), 1 => "1 Mutual Group".into(), n => format!("{n} Mutual Groups") }
}

// ------------------------------------------------------------------ which profile has Vinny's tab open

/// The views (gpui's ids, never used twice) with Vinny's tab open, and whose profile each showed.
struct Opened(Vec<(u64, u64)>);
static OPENED: Mutex<Opened> = Mutex::new(Opened(Vec::new()));

impl Opened {
    fn open(&mut self, view: u64, user: u64) {
        self.close(view);
        if self.0.len() >= MOST { self.0.remove(0); }
        self.0.push((view, user));
    }
    fn close(&mut self, view: u64) -> bool {
        let before = self.0.len();
        self.0.retain(|o| o.0 != view);
        self.0.len() != before
    }
    /// `about`: Discord's own tab is still the one Vinny chose when its tab was opened.
    fn is_open(&mut self, view: u64, user: u64, about: bool) -> bool {
        if about && self.0.contains(&(view, user)) { return true; }
        self.close(view);
        false
    }
}

// ------------------------------------------------------------------ drawing

/// The profile being drawn. `said`: the page's spoken name was given; `page`: Vinny's page is still to come.
struct Drawing { found: Arc<Found>, theme: u64, open: bool, said: bool, page: bool }

thread_local! {
    static DRAWING: RefCell<Option<Drawing>> = const { RefCell::new(None) };
}

unsafe fn at(p: u64) -> u64 { *(p as *const u64) }
unsafe fn theirs<F: Copy>(which: usize) -> F { std::mem::transmute_copy(&BEFORE[which].load(Ordering::Relaxed)) }

fn failed(what: &str) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log(&format!("MutualGroupDMs: Vinny's part failed ({what}); the profile is as Discord has it")));
}

unsafe fn drawing(context: u64) -> Option<Drawing> {
    let (view, cx) = (at(context), at(context + CONTEXT_CX));
    let (user, holder) = (at(view + VIEW_USER), at(context + CONTEXT_THEME));
    let account = crate::gateway::account_of(crate::gateway::client_key(view + VIEW_CLIENT)).or_else(crate::gateway::screen_account);
    // An unknown account would be answered from another one's cache.
    let found = known(account?, user, at(cx)).filter(|k| k.tab)?;
    let about = *((view + VIEW_TAB) as *const u8) as u32 == ABOUT && *((view + VIEW_TAB_OLD) as *const u8) == 0;
    let open = lock(&OPENED).is_open(at(cx + CX_ENTITY), user, about);
    // As TABS itself finds it.
    let theme = at(holder + 0x18) + match at(holder + 0x10) { 0 => 0, 2 => 0x10, _ => 0x70 };
    Some(Drawing { found, theme, open, said: false, page: open })
}

/// In place of [`TABS`].
unsafe extern "C-unwind" fn tabs(context: u64, tab: u32) -> u64 {
    let theirs: TabsFn = theirs(0);
    if !ON.load(Ordering::Relaxed) { return theirs(context, tab); }
    let drawing = catch_unwind(|| drawing(context)).unwrap_or_else(|_| { failed("the groups"); None });
    let Some(drawing) = drawing else { return theirs(context, tab) };
    struct Over;
    impl Drop for Over { fn drop(&mut self) { DRAWING.take(); } }
    let _over = Over;
    let tab = if drawing.open { MUTUAL_SERVERS } else { tab };
    DRAWING.set(Some(drawing));
    theirs(context, tab)
}

/// In place of [`LABEL`].
unsafe extern "C-unwind" fn tab_label(tab: u64, a: u64, b: u64, c: u64, d: u64, e: u64) -> Text {
    let ours = catch_unwind(|| DRAWING.with_borrow_mut(|d| d.as_mut().filter(|d| d.open && !d.said).map(|d| { d.said = true; Text(string(&label(d.found.groups.len()))) })));
    match ours.unwrap_or_else(|_| { failed("the label"); None }) { Some(text) => text, None => theirs::<LabelFn>(1)(tab, a, b, c, d, e) }
}

/// A bar's item: its id and its label; no spoken label and no badge.
#[repr(C)]
struct Item { zero: [u64; 2], spoken: Text, id: Text, label: Text, badge: u64, more: u64 }
const _: () = assert!(size_of::<Item>() == 0x68 && std::mem::offset_of!(Item, spoken) == 0x10 && std::mem::offset_of!(Item, id) == 0x28 && std::mem::offset_of!(Item, badge) == 0x58);

/// In place of [`BAR`].
unsafe extern "C-unwind" fn bar(builder: u64, theme: u64) -> u64 {
    if catch_unwind(|| add_tab(builder)).is_err() { failed("the tab"); }
    theirs::<BarFn>(2)(builder, theme)
}

unsafe fn add_tab(builder: u64) {
    // Whatever happened to the page: from here on DONE gets the bar.
    let ours = DRAWING.with_borrow_mut(|d| d.as_mut().map(|d| { d.page = false; (d.open, label(d.found.groups.len())) }));
    let Some((open, label)) = ours else { return };
    let item = Item { zero: [0; 2], spoken: NONE, id: Text(string(TAB_ID)), label: Text(string(&label)), badge: 0xff, more: 0 };
    let items = builder as *mut [u64; 3];
    let [room, _, count] = *items;
    if room == count { f::<unsafe extern "C-unwind" fn(*mut [u64; 3], u64, u64, u64, u64)>(GROW)(items, count, 1, 8, size_of::<Item>() as u64); }
    ((*items)[1] as *mut Item).add(count as usize).write(item);
    (*items)[2] = count + 1;
    ((builder + BAR_GAP) as *mut [u32; 2]).write([1, GAP.to_bits()]);
    if open {
        let selected = (builder + BAR_SELECTED) as *mut Text;
        f::<unsafe extern "C-unwind" fn(*mut Text)>(DROP_STRING)(selected);
        selected.write(Text(string(TAB_ID)));
    }
}

/// In place of [`DONE`].
unsafe extern "C-unwind" fn done(node: u64) -> u64 {
    let ours = DRAWING.with_borrow_mut(|d| d.as_mut().and_then(|d| std::mem::take(&mut d.page).then(|| (d.found.clone(), d.theme))));
    let node = match ours.map(|(found, theme)| catch_unwind(AssertUnwindSafe(|| page(&found.groups, theme)))) {
        Some(Ok(mine)) => { f::<unsafe extern "C-unwind" fn(*const u64)>(DROP_NODE)(&node); mine.0 }
        Some(Err(_)) => { failed("the page"); node }
        None => node,
    };
    theirs::<DoneFn>(3)(node)
}

unsafe fn new() -> Node { Node(f::<unsafe extern "C-unwind" fn() -> u64>(NEW)()) }
unsafe fn all(node: Node, set: &[Range]) -> Node { set.iter().fold(node, |n, s| n.with(*s)) }
unsafe fn number(node: Node, set: Range, n: u32) -> Node { Node(f::<unsafe extern "C-unwind" fn(u64, u32) -> u64>(set)(node.0, n)) }
unsafe fn child(node: Node, child: Node) -> Node { Node(f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(CHILD)(node.0, child.0)) }
unsafe fn text(node: Node, set: Range, text: &str) -> Node { let text = string(text); Node(f::<unsafe extern "C-unwind" fn(u64, *const [u64; 3]) -> u64>(set)(node.0, &text)) }

/// The page, built as Discord builds its Mutual Servers: rows in a column, or the words for none.
unsafe fn page(groups: &[Group], theme: u64) -> Node {
    if groups.is_empty() {
        let heading = string("You don't have any group chats in common");
        return Node(f::<unsafe extern "C-unwind" fn(*const [u64; 3], *const Text, u64, u64) -> u64>(EMPTY)(&heading, &NONE, 0, theme));
    }
    const LIST: &str = "vinny-mg-list";
    let list = Node(f::<unsafe extern "C-unwind" fn(u64, *const u8, usize) -> u64>(ID)(new().0, LIST.as_ptr(), LIST.len()));
    groups.iter().fold(all(list, &COLUMN), |list, g| child(list, group_row(g, theme)))
}

unsafe fn group_row(g: &Group, theme: u64) -> Node {
    let (key, spoken, press) = (string(&format!("vinny-mg-row-{}", g.id)), string(&g.name), string(&format!("{ROW_ID}{}", g.id)));
    let row = Node(f::<unsafe extern "C-unwind" fn(*const [u64; 3], *const [u64; 3], *const [u64; 3], u64) -> u64>(ROW)(&key, &spoken, &press, theme));

    let (key, name) = (string(&format!("vinny-mg-icon-{}", g.id)), string(&g.name));
    let plain = f::<unsafe extern "C-unwind" fn(*const [u64; 3], *const [u64; 3]) -> Avatar>(AVATAR_NEW)(&key, &name);
    let mut url = Text(string(&g.icon));
    let mut icon = f::<unsafe extern "C-unwind" fn(*const Avatar, *mut Text) -> Avatar>(AVATAR_URL)(&plain, &mut url);
    (&raw mut icon as *mut u8).add(AVATAR_SIZE).write(SIZE_40);
    let icon = Node(f::<unsafe extern "C-unwind" fn(*const Avatar, u64) -> u64>(AVATAR)(&icon, theme));

    let name = text(number(all(new(), &LINE), TEXT_STYLE, STYLE_NAME), NAME_TEXT, &g.name);
    let small = number(number(all(new(), &LINE), TEXT_STYLE, STYLE_SMALL), COLOUR, *((theme + THEME_SMALL) as *const u32));
    let small = text(small, TEXT, &format!("{} Members", g.members));
    let words = child(child(all(all(new(), &REST), &COLUMN), name), small);
    child(child(row, number(icon, FIXED, 1)), words)
}

// ------------------------------------------------------------------ presses

/// What a press in a profile is about.
#[derive(Debug, PartialEq)]
enum Pressed { OurTab, TheirTab, Group(u64), Other }

fn pressed(id: &str) -> Pressed {
    if id == TAB_ID { return Pressed::OurTab; }
    if id.starts_with(A_TAB) { return Pressed::TheirTab; }
    id.strip_prefix(ROW_ID).and_then(|id| id.parse().ok()).map_or(Pressed::Other, Pressed::Group)
}

/// In place of [`PRESS`].
unsafe extern "C-unwind" fn press(view: u64, event: u64, cx: u64) {
    if ON.load(Ordering::Relaxed) && catch_unwind(|| react(view, event, cx)).is_err() { failed("a click"); }
    // Vinny's ids mean nothing to it; it frees the event.
    theirs::<PressFn>(4)(view, event, cx);
}

unsafe fn react(view: u64, event: u64, cx: u64) {
    #[repr(C)]
    struct Str { ptr: *const u8, len: usize }
    if at(event) != 0 || at(event + 8) != EVENT_PRESS { return; }
    let id = f::<unsafe extern "C-unwind" fn(u64) -> Str>(TEXT_OF)(event + EVENT_ID);
    if id.len == 0 { return; }
    let Ok(id) = std::str::from_utf8(std::slice::from_raw_parts(id.ptr, id.len)) else { return };
    let (app, entity, user) = (at(cx), at(cx + CX_ENTITY), at(view + VIEW_USER));
    match pressed(id) {
        Pressed::OurTab => {
            f::<unsafe extern "C-unwind" fn(u64, u32, u64)>(SELECT)(view, ABOUT, cx);
            lock(&OPENED).open(entity, user);
        }
        // Discord may do nothing for a tab it has open already.
        Pressed::TheirTab => if lock(&OPENED).close(entity) { crate::settings_page::notify_entity(app, entity); },
        Pressed::Group(channel) => open_group(view, app, channel),
        Pressed::Other => {}
    }
}

/// A boxed function's table: drop (none), size, align, and what is called.
#[repr(C)]
struct Table { drop: usize, size: usize, align: usize, call: unsafe extern "C-unwind" fn(*const u64, u64, u64, u64) }
static GO: Table = Table { drop: 0, size: 8, align: 8, call: go };

/// Closes the profile and opens the group, once Discord is done with the click.
unsafe fn open_group(view: u64, app: u64, channel: u64) {
    #[repr(C)]
    struct Name(u64, u64);
    let name = f::<unsafe extern "C-unwind" fn(u64) -> Name>(NAME)(view);
    let data = f::<unsafe extern "C-unwind" fn(usize, usize) -> *mut u64>(ALLOC)(GO.size, GO.align);
    if data.is_null() { return; }
    data.write(channel);
    f::<unsafe extern "C-unwind" fn(u64, u64, u64, *mut u64, *const Table, u64, u64)>(IN_WORKSPACE)(name.0, name.1, app, data, &GO, 1, f::<u64>(SKIPPED));
}

/// Only Discord's functions, as its own way from a profile to a DM.
unsafe extern "C-unwind" fn go(channel: *const u64, workspace: u64, window: u64, cx: u64) {
    f::<unsafe extern "C-unwind" fn(u64, u64)>(CLOSE_ALL)(workspace, cx);
    f::<unsafe extern "C-unwind" fn(u64, u64, u64, u64)>(OPEN)(workspace, *channel, window, cx);
}

/// Hooks the profile's tabs, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[HOOKS.as_slice(), &CALLED, &RELIED].concat())?;
    if !crate::cached_messages::found() { return Err("Discord's cache can't be read on this build".into()); }
    for range in HOOKS { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let ours = [tabs as *const () as usize, tab_label as *const () as usize, bar as *const () as usize, done as *const () as usize, press as *const () as usize];
    for ((range, ours), before) in HOOKS.into_iter().zip(ours).zip(&BEFORE) {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, ours)? };
        before.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vencords_words() {
        assert_eq!([0, 1, 2].map(label), ["No Mutual Groups", "1 Mutual Group", "2 Mutual Groups"]);
    }

    #[test]
    fn what_was_pressed() {
        assert_eq!(pressed(TAB_ID), Pressed::OurTab);
        assert_eq!(pressed("fp-tab:about"), Pressed::TheirTab);
        assert_eq!(pressed("fp-vinny-group:12"), Pressed::Group(12));
        for other in ["fp-vinny-group:", "fp-vinny-group:x", "fp-close", ""] { assert_eq!(pressed(other), Pressed::Other); }
    }

    #[test]
    fn the_tab_stays_open_for_one_view_one_person_and_no_other_tab() {
        let mut o = Opened(vec![]);
        o.open(1, 10);
        assert!(o.is_open(1, 10, true) && !o.is_open(2, 10, true) && o.is_open(1, 10, true));
        assert!(!o.is_open(1, 11, true) && !o.is_open(1, 10, true), "someone else's profile closed it");
        o.open(1, 10);
        assert!(!o.is_open(1, 10, false) && !o.is_open(1, 10, true), "Discord changed the tab itself");
        o.open(1, 10);
        assert!(o.close(1) && !o.close(1));
        for view in 0..MOST as u64 * 2 { o.open(view, 1); }
        assert_eq!(o.0.len(), MOST);
    }

    #[test]
    fn shared_groups_newest_first_with_their_names() {
        let raw = |id, last, name: Option<&str>, people: &[u64]| Raw { id, last, name: name.map(Into::into), icon: (id != 70).then(|| "h".into()), people: people.iter().map(|p| (*p, 0)).collect() };
        let all = vec![raw(1, Some(50), Some("crew"), &[5, 6]), raw(2, Some(90), None, &[5, 7, 6]), raw(3, Some(99), None, &[6]), raw(70, None, None, &[5]), raw(5 << 22, Some(1), Some("x"), &[5])];
        let got = mutual(all, 5, |id, _| (id != 7).then(|| format!("n{id}")));
        assert_eq!(got.iter().map(|g| (g.id, g.name.as_str(), g.members)).collect::<Vec<_>>(), [(2, "n5, n6", 4), (70, "n5", 2), (1, "crew", 3), (5 << 22, "x", 2)]);
        assert_eq!(got[2].icon, "https://cdn.discordapp.com/channel-icons/1/h.webp?size=80");
        assert_eq!(got[1].icon, "group_dms/icon0.png");
    }

    #[test]
    fn groups_as_they_lie_in_memory() {
        let name = b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0crew";
        let ids = [5u64, 6];
        let mut record = [0u64; RECORD as usize / 8];
        record[USER_ID as usize / 8] = 9;
        let records = [0, record.as_ptr() as u64, 1];
        let (mut with_ids, mut with_records) = ([0u64; 12], [0u64; 12]);
        (with_ids[RECIPIENTS / 8], with_ids[RECIPIENTS / 8 + 1]) = (ids.as_ptr() as u64, 2);
        with_records[RECORDS / 8] = records.as_ptr() as u64;
        // A text that is there but empty counts as none.
        with_records[ICON / 8] = name.as_ptr() as u64;
        let entry = |id: u64, kind: u64, private: u64, name: (u64, u64)| {
            let mut e = [0u64; ENTRY / 8];
            (e[LAST_MESSAGE / 8], e[LAST_MESSAGE / 8 + 1], e[CHANNEL_ID / 8], e[PRIVATE / 8], e[TYPE / 8]) = (id & 1, 77, id, private, kind << 32);
            (e[CHANNEL_NAME / 8], e[CHANNEL_NAME / 8 + 1]) = name;
            e
        };
        let table = [entry(1, 3, with_ids.as_ptr() as u64, (name.as_ptr() as u64, 4)), entry(2, 3, with_records.as_ptr() as u64, (name.as_ptr() as u64, 0)), entry(3, 1, with_ids.as_ptr() as u64, (0, 0)), entry(4, 3, 0, (0, 0))];
        let bytes: Vec<u8> = table.iter().flatten().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(raw_groups(&bytes), [
            Raw { id: 1, last: Some(77), name: Some("crew".into()), icon: None, people: vec![(5, 0), (6, 0)] },
            Raw { id: 2, last: None, name: None, icon: None, people: vec![(9, record.as_ptr() as u64)] },
        ]);
    }

    /// `cargo test -p vinny-loader -- --ignored mutual_groups::`: the guards against the frozen copy of
    /// stable 2.0.102170, and the instructions the fields come from.
    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKS.into_iter().chain(CALLED).chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKS { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        let t = m.section("__TEXT", "__text").unwrap();
        let word = |off: u64| u32::from_le_bytes(file[(t.offset + m.text_base + off - t.addr) as usize..][..4].try_into().unwrap());
        assert!(file[0x16350b64..].starts_with(b"\x0egroup_dms/icon\xc0\x04.png\0"), "the name of the app's own pictures");
        assert_eq!(word(0xd32de10), 0xd356_6028, "ubfx x8, x1, #22, #3: which of them");
        // add x3, x19 (a channel) or x23 (its private part), #field: what is written as JSON.
        let add = |from: u32, field: usize| 0x9100_0003 | from << 5 | (field as u32) << 10;
        for (off, from, field) in [(0xca62ac0, 19, CHANNEL_ID), (0xca62aec, 19, TYPE), (0xca62b50, 19, CHANNEL_NAME), (0xca62c24, 19, LAST_MESSAGE), (0xca62d4c, 23, RECIPIENTS - 8), (0xca62dec, 23, ICON)] {
            assert_eq!(word(off), add(from, field), "+{off:#x}");
        }
        assert_eq!(word(0xca62d30), 0xf940_0000 | 23 << 5 | 8 | (RECIPIENTS as u32 + 8) / 8 << 10, "how many recipients");
        assert_eq!(word(0x7554fcc), 0x3940_0000 | 23 << 5 | 27 | (USER_BOT as u32) << 10, "whether it's a bot");
        assert_eq!(word(0x7502e10), 0xf940_0000 | 20 << 5 | 1 | (VIEW_USER as u32) / 8 << 10, "whose profile it is");
    }
}
