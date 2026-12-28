//! MessageLinkEmbeds: a preview under a message that links another one (Vencord's
//! MessageLinkEmbeds; `vault/Research/MessageLinkEmbeds.md`).
//!
//! Stable 2.0.102170. A row's embeds are read twice: when the row is prepared (their texts,
//! [`PREPARER`]) and when it is drawn ([`CARDS`]). Both get a copy of the message's record that has
//! the previews after its own embeds. Discord's message stays as it is, so nothing that reads it
//! (editing, ViewRaw, MessageLogger, the server) ever sees a preview.
//!
//! A preview is an embed of Discord's own: Vinny writes a small message as JSON and Discord makes
//! its record of it. The linked message comes from Discord's cache, else from the request Vencord
//! makes, one at a time, on a thread of Vinny's own: a draw may not take the cache's lock.
//!
//! D15: no id, address or text is logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use vinny::core::HttpMethod;
use vinny::plugins::message_link_embeds::{carrier, links, Place, Settings, Top};
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{shared_text, where_to, word, ChannelOf, Location, Locked, PermissionsIn, CHANNEL, CHANNELS, LOCK, PERMISSIONS, UNLOCK};
use crate::message_row::f;
use crate::mutual_groups::{ICON, PRIVATE, RECIPIENTS, RECORDS};
use crate::name_facts::{name, DISPLAY_NAME, USERNAME, USERS};
use crate::raw_data::{self, Of};
use crate::who_reacted::USER;

type Range = (u64, u64, u64);

/// `(&message, its Arc or 0, .. stack arguments, x8 out)`: prepares a row. `link_stickers.rs` has
/// the probe there and calls [`preparing`]. It keeps the Arc it is given (the row is compared with
/// it later), and makes one of a clone of x0 if there is none.
const PREPARER: Range = (0x7b19a20, 0x7b1c014, 0x872f406854c08f65);
/// `(&message, &prepared, .. one stack argument, x8 out)`: the cards of a message's embeds. Probed.
const CARDS: Range = (0x6722a58, 0x67245e8, 0x840cb0fb27fc7dcd);
/// `(message id, &item, .., env) -> element`: an item is a kind (byte 0: one card) and a pointer. Probed.
const ITEM: Range = (0x675bc24, 0x675c65c, 0x6fe224559f021c95);
/// `(message id, place, element, env) -> element`: puts the X ("Remove all embeds") on the item
/// [`ITEM`] has just made. Replaced.
const REMOVE: Range = (0x6759998, 0x6759e34, 0xf60de7131d2d70b6);
/// `(x8 out record, json, length)`: a message as Discord keeps it (`valid_reply.rs`).
const PARSE: Range = (0xe88a328, 0xe88a3b8, 0xf62b98e8eeadb6d8);
/// `(x8 out record, &message)`: Discord's clone of a message.
const CLONE: Range = (0xe8c88f8, 0xe8c9f80, 0x96e52889bbd4fb67);
/// `(host, message id, &media key, address, its length, window, app)`: a click on an embed's
/// picture. Asks [`KNOWN`], and if that says no opens the address in the browser. Replaced.
const CLICK: Range = (0x3d3e678, 0x3d3e858, 0xf70323021d97ba83);
/// The same with 0 for the address, `-> bool`: opens Discord's viewer if the picture is in the
/// message as Discord keeps it, which has no previews.
const KNOWN: Range = (0x3d3e858, 0x3d3edd4, 0x353c2c73f4820d78);
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
/// Relied on: the only caller of `CARDS`; the loop that calls `ITEM`, then `REMOVE`.
const RELIED: [Range; 2] = [(0x39fd434, 0x39fd584, 0x9ba9ee47af44e6e6), (0x64a0de8, 0x64a0f94, 0xaf12cc3dbfede266)];
const GUARDED: [Range; 11] = [PREPARER, CARDS, ITEM, REMOVE, CLICK, KNOWN, PARSE, CLONE, ALLOC, RELIED[0], RELIED[1]];

/// A message's record, in words, and where things are in it.
const RECORD: usize = 0x2b0 / 8;
const EMBEDS: usize = 0xc0 / 8;
const EMBED_COUNT: usize = 0xc8 / 8;
const AUTHOR: usize = 0x1d0 / 8;
const AUTHOR_ID: u64 = 0x38;
/// Its text: an `Arc<str>` (`ArcInner`, length), the bytes after the two counters.
const CONTENT: usize = 0x1d8 / 8;
const ID: usize = 0x1e8 / 8;
const FLAGS: usize = 0x210 / 8;
/// "Remove all embeds" was used.
const SUPPRESSED: u64 = 4;
/// An embed, in words.
const EMBED: usize = 0x3a8 / 8;
/// In an embed: its picture. In that: the address, the one through Discord's proxy, and the width
/// and height, each after whether it is known.
const IMAGE: u64 = 0x60;
const PROXY: u64 = 0x18;
const SIZE: u64 = 0x78;
/// In a card's record: which of the message's embeds it is.
const CARD_PLACE: u64 = 0x958;
/// `PARSE` failed.
const FAILED: u64 = 2;
/// More embeds than this isn't a message Vinny expects.
const MOST_EMBEDS: u64 = 64;
const LONGEST: u64 = 1 << 16;

/// shortcut: previews are kept until Discord quits (a draw may still hold one). Count them out
/// if anyone ever sees this many in one go.
const MOST_KEPT: usize = 1000;
const MOST_NOTED: usize = 4096;
/// Vencord's `retries: 2`.
const RETRIES: u32 = 2;
/// A channel you can't see is looked at again after this.
const AGAIN: Duration = Duration::from_secs(60);

/// The account on screen, the channel and the message.
type Key = (u64, u64, u64);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Found {
    Asked,
    /// Not a channel you see, when that was looked up.
    Hidden(Instant),
    /// In this server, and not wanted by the list for the message that asked.
    Unwanted(Option<u64>),
    /// In this server; the preview's embed.
    Ready(Option<u64>, u64),
    /// Vencord doesn't ask again either.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Job { key: Key, row: u64, author: u64 }

#[derive(Default)]
struct State {
    settings: Option<Settings>,
    found: HashMap<Key, Found>,
    /// The newest is done first, as in Vencord.
    jobs: Vec<Job>,
    /// Rows (slot, message) and the previews they were last prepared with.
    shown: HashMap<(u64, u64), Vec<u64>>,
    made: usize,
}

impl State {
    /// The previews `row` gets now. Asks for the ones not known yet.
    fn previews(&mut self, account: u64, row: u64, author: u64, linked: &[(u64, u64)]) -> Vec<u64> {
        let Some(settings) = &self.settings else { return vec![] };
        let mut out = vec![];
        for &(channel, message) in linked {
            let key = (account, channel, message);
            let wanted = |server| settings.wants(server, channel, author);
            match self.found.get(&key) {
                Some(Found::Ready(server, embed)) => if wanted(*server) { out.push(*embed); },
                Some(Found::Asked | Found::Failed) => {}
                Some(Found::Hidden(at)) if at.elapsed() < AGAIN => {}
                Some(Found::Unwanted(server)) if !wanted(*server) => {}
                _ if self.made >= MOST_KEPT => {}
                _ => {
                    self.found.insert(key, Found::Asked);
                    self.jobs.push(Job { key, row, author });
                }
            }
        }
        out
    }

    /// Whether the row at `slot` was prepared with other previews than `now`. Says so once.
    fn outdated(&mut self, slot: u64, row: u64, now: Vec<u64>) -> bool {
        let was = self.shown.get(&(slot, row));
        if was.map_or(&[][..], |w| w) == now { return false; }
        if now.is_empty() { self.shown.remove(&(slot, row)); } else {
            if self.shown.len() >= MOST_NOTED { self.shown.clear(); }
            self.shown.insert((slot, row), now);
        }
        true
    }

    /// `clear` came in between if it isn't being asked for any more.
    fn settle(&mut self, key: Key, found: Found) -> bool {
        if self.found.get(&key) != Some(&Found::Asked) { return false; }
        self.found.insert(key, found);
        matches!(found, Found::Ready(..))
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();
static ON: AtomicBool = AtomicBool::new(false);
/// Rows may still be prepared with previews.
static SHOWN: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static REMOVE_WAS: AtomicU64 = AtomicU64::new(0);
static CLICK_WAS: AtomicU64 = AtomicU64::new(0);
static KNOWN_AT: AtomicU64 = AtomicU64::new(0);
static HERE: Location = Location::of(b"vinny/message_link_embeds.rs\0");

fn lock() -> MutexGuard<'static, Option<State>> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }
fn state<R>(with: impl FnOnce(&mut State) -> R) -> R { with(lock().get_or_insert_default()) }

pub fn set(settings: Option<Settings>) {
    static WORKER: Once = Once::new();
    ON.store(settings.is_some(), Ordering::Relaxed);
    if settings.is_some() { WORKER.call_once(|| { let _ = std::thread::Builder::new().name("vinny-message-links".into()).spawn(work); }); }
    state(|s| {
        if settings.is_none() {
            s.jobs.clear();
            s.found.retain(|_, f| *f != Found::Asked);
        }
        s.settings = settings;
    });
    redraw();
}

/// "Clear the linked message cache".
pub fn clear() {
    state(|s| { s.found.clear(); s.jobs.clear(); });
    redraw();
}

fn redraw() { if let Some(app) = crate::message_row::any_app() { crate::window_refresh::soon(app); } }

// ------------------------------------------------------------------ what a row gets

/// # Safety
/// `record` is a message record of Discord's.
unsafe fn previews(record: *const u64) -> Vec<u64> {
    let (text, length, author) = (record.add(CONTENT).read(), record.add(CONTENT + 1).read(), record.add(AUTHOR).read());
    if !(1..=LONGEST).contains(&length) || text < 0x1000 { return vec![]; }
    let text = std::slice::from_raw_parts((text + 0x10) as *const u8, length as usize);
    // Every row on screen comes by here at every draw.
    if !text.windows(10).any(|w| w == b"/channels/") { return vec![]; }
    let linked = std::str::from_utf8(text).map(links).unwrap_or_default();
    if linked.is_empty() { return vec![]; }
    let author = safe_read(author + AUTHOR_ID, 8).and_then(|b| word(&b, 0)).unwrap_or(0);
    let Some(account) = crate::gateway::screen_account() else { return vec![] };
    let (previews, asked) = state(|s| (s.previews(account, record.add(ID).read(), author, &linked), !s.jobs.is_empty()));
    if asked { WAKE.notify_one(); }
    previews
}

/// Whether the row Discord has kept at `slot` for the message at `record` must be prepared anew.
/// From `valid_reply.rs`, whose hook it is.
pub(crate) fn outdated(slot: u64, record: u64) -> bool {
    let on = ON.load(Ordering::Relaxed);
    if !READY.load(Ordering::Relaxed) || record < 0x1000 || !(on || SHOWN.load(Ordering::Relaxed)) { return false; }
    catch_unwind(|| {
        let record = record as *const u64;
        // SAFETY: the message Discord is about to draw.
        let (row, now) = unsafe { (record.add(ID).read(), if on { previews(record) } else { vec![] }) };
        let (old, any) = state(|s| (s.outdated(slot, row, now), !s.shown.is_empty()));
        SHOWN.store(any, Ordering::Relaxed);
        old
    }).unwrap_or(false)
}

/// A message's record with the previews in it.
struct Copy { record: Box<[u64; RECORD]>, embeds: Vec<[u64; EMBED]> }

/// Copies one thread has out at a time: Discord is done with one before it returns to the row.
const AT_ONCE: usize = 16;

thread_local! {
    static COPIES: RefCell<(usize, Vec<Copy>)> = const { RefCell::new((0, Vec::new())) };
    /// How many embeds of their own the messages drawn with previews have, and the previews.
    static OWN: RefCell<HashMap<u64, (u64, Vec<u64>)>> = RefCell::new(HashMap::new());
    /// The item [`ITEM`] was last asked for is a preview.
    static PREVIEW: Cell<bool> = const { Cell::new(false) };
}

/// The record at `real`, bit for bit, with `previews` after its embeds; and how many are its own.
/// Never dropped as a message: everything in it is still `real`'s, or a preview's.
///
/// # Safety
/// `real` is a message record, `previews` are embeds of Discord's.
unsafe fn with_previews(real: *const u64, previews: &[u64]) -> Option<(Copy, u64)> {
    let mut record = Box::new(real.cast::<[u64; RECORD]>().read());
    // Removed embeds stay away; the previews aren't among them, as in Vencord.
    let own = if record[FLAGS] & SUPPRESSED != 0 { 0 } else { record[EMBED_COUNT] };
    if own > MOST_EMBEDS || (own != 0 && record[EMBEDS] < 0x1000) { return None; }
    record[FLAGS] &= !SUPPRESSED;
    let first = record[EMBEDS] as *const [u64; EMBED];
    let mut embeds: Vec<[u64; EMBED]> = (0..own as usize).map(|i| first.add(i).read()).collect();
    embeds.extend(previews.iter().map(|p| (*p as *const [u64; EMBED]).read()));
    (record[EMBEDS], record[EMBED_COUNT]) = (embeds.as_ptr() as u64, embeds.len() as u64);
    Some((Copy { record, embeds }, own))
}

/// Keeps `copy` until this thread has made [`AT_ONCE`] more.
fn lend(copy: Copy) -> u64 {
    COPIES.with_borrow_mut(|(next, copies)| {
        let at = copy.record.as_ptr() as u64;
        debug_assert_eq!(copy.record[EMBEDS], copy.embeds.as_ptr() as u64);
        if copies.len() < AT_ONCE { copies.push(copy); } else { copies[*next] = copy; }
        *next = (*next + 1) % AT_ONCE;
        at
    })
}

/// [`PREPARER`] is about to run.
///
/// # Safety
/// `regs` are its registers as the probe will give them back.
pub(crate) unsafe fn preparing(regs: *mut [u64; 9]) {
    if !ON.load(Ordering::Relaxed) || !READY.load(Ordering::Relaxed) { return; }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let (message, given) = ((*regs)[0], (*regs)[1]);
        if message < 0x1000 { return; }
        let previews = previews(message as *const u64);
        if previews.is_empty() { return; }
        let Some((copy, _)) = with_previews(message as *const u64, &previews) else { return };
        // It would clone the copy, and the row would never again match its message.
        if given == 0 {
            let Some(arc) = arc_of(message) else { return };
            (*regs)[1] = arc;
        }
        (*regs)[0] = lend(copy);
    }));
}

/// An `Arc` of a clone of `message`, made as [`PREPARER`] makes it.
unsafe fn arc_of(message: u64) -> Option<u64> {
    let arc = f::<unsafe extern "C-unwind" fn(usize, usize) -> *mut u64>(ALLOC)((RECORD + 2) * 8, 8);
    if arc.is_null() { return None; }
    let clone = f::<unsafe extern "C-unwind" fn(u64) -> [u64; RECORD]>(CLONE)(message);
    arc.cast::<[u64; 2]>().write([1, 1]);
    arc.add(2).cast::<[u64; RECORD]>().write(clone);
    Some(arc as u64)
}

extern "C" fn cards(_: u64, regs: *const [u64; 9]) {
    if !ON.load(Ordering::Relaxed) { return; }
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        // SAFETY: the stub's copy of the registers, which it loads again; x0 is the message.
        let regs = regs as *mut [u64; 9];
        let message = (*regs)[0] as *const u64;
        if (message as u64) < 0x1000 { return; }
        let (id, previews) = (message.add(ID).read(), previews(message));
        let made = if previews.is_empty() { None } else { with_previews(message, &previews) };
        OWN.with_borrow_mut(|o| match made {
            Some((copy, own)) => {
                if o.len() >= MOST_NOTED { o.clear(); }
                o.insert(id, (own, previews));
                (*regs)[0] = lend(copy);
            }
            None => { o.remove(&id); }
        });
    }));
}

extern "C" fn item(_: u64, regs: *const [u64; 9]) {
    PREVIEW.set(false);
    if !ON.load(Ordering::Relaxed) { return; }
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        // SAFETY: as `cards`; the item is on Discord's stack.
        let (id, item) = ((*regs)[0], (*regs)[1] as *const u64);
        let Some(own) = OWN.with_borrow(|o| o.get(&id).map(|o| o.0)) else { return };
        if item.cast::<u8>().read() == 0 { PREVIEW.set(((item.add(1).read() + CARD_PLACE) as *const u64).read() >= own); }
    }));
}

/// In place of [`REMOVE`]: a preview has no X, as in Vencord. It isn't an embed the server could remove.
unsafe extern "C-unwind" fn remove(id: u64, place: u64, element: u64, env: u64) -> u64 {
    if PREVIEW.replace(false) { return element; }
    std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64>(REMOVE_WAS.load(Ordering::Acquire) as usize)(id, place, element, env)
}

/// A picture's place without host, size and signature: Discord adds a size to the address it draws.
fn path(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.find('/').map_or("", |at| &rest[at..]).split(['?', '#']).next().unwrap_or("")
}

#[derive(Debug, PartialEq)]
struct Picture { shown: String, original: String, width: u32, height: u32 }

/// The picture of the preview at `embed`, if that is what `clicked` shows.
///
/// # Safety
/// `embed` is one of [`embed`]'s.
unsafe fn picture(embed: u64, clicked: &str) -> Option<Picture> {
    let original = crate::view_icons::string(embed + IMAGE)?;
    let shown = crate::view_icons::string(embed + IMAGE + PROXY).filter(|p| !p.is_empty()).unwrap_or_else(|| original.clone());
    let clicked = path(clicked);
    if clicked.len() < 2 || ![path(&original), path(&shown)].contains(&clicked) { return None; }
    let [1, width, 1, height] = ((embed + IMAGE + SIZE) as *const [u32; 4]).read() else { return None };
    (width != 0 && height != 0).then_some(Picture { shown, original, width, height })
}

type Click = unsafe extern "C-unwind" fn(u64, u64, u64, *const u8, usize, u64, u64);
type Known = unsafe extern "C-unwind" fn(u64, u64, u64, *const u8, usize, u64, u64) -> bool;

/// In place of [`CLICK`]: Discord doesn't know a preview's picture, so Vinny opens the viewer on it.
unsafe extern "C-unwind" fn click(host: u64, message: u64, media: u64, url: *const u8, length: usize, window: u64, app: u64) {
    let preview = if !ON.load(Ordering::Relaxed) || url.is_null() || length as u64 > LONGEST { None } else {
        catch_unwind(|| {
            let url = std::str::from_utf8(std::slice::from_raw_parts(url, length)).ok()?;
            OWN.with_borrow(|o| o.get(&message)?.1.iter().find_map(|e| picture(*e, url)))
        }).ok().flatten()
    };
    if let Some(p) = preview {
        // The message may have the same picture itself.
        if std::mem::transmute::<usize, Known>(KNOWN_AT.load(Ordering::Acquire) as usize)(host, message, media, std::ptr::null(), length, window, app) { return; }
        if crate::image_viewer::open(window, app, &p.shown, &p.original, p.width, Some(p.height)) { return; }
        crate::log("MessageLinkEmbeds: Discord's media viewer didn't open");
    }
    std::mem::transmute::<usize, Click>(CLICK_WAS.load(Ordering::Acquire) as usize)(host, message, media, url, length, window, app)
}

// ------------------------------------------------------------------ the linked message

/// Vinny's own thread: one link at a time.
fn work() {
    loop {
        let (job, settings) = {
            let mut s = lock();
            loop {
                let st = s.get_or_insert_default();
                if let Some(settings) = st.settings.clone() && let Some(job) = st.jobs.pop() { break (job, settings); }
                s = WAKE.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        };
        let found = catch_unwind(|| look(&job, &settings)).unwrap_or(Found::Failed);
        if state(|s| {
            if matches!(found, Found::Ready(..)) { s.made += 1; }
            s.settle(job.key, found)
        }) {
            crate::message_row::redraw_soon(job.row);
            redraw();
        }
    }
}

fn look(job: &Job, settings: &Settings) -> Found {
    let (account, channel, message) = job.key;
    // SAFETY: Discord's functions, checked by `install`; this thread holds no lock of Discord's.
    let place = crate::forget::with_client(account, channel, |client| unsafe { place(client as u64, channel) }).flatten();
    let Some((server, mut top)) = place else { return Found::Hidden(Instant::now()) };
    if !settings.wants(server, channel, job.author) { return Found::Unwanted(server); }
    if let Some(server) = server {
        let raw = raw_data::read(&Of::Guild(server), Some(account));
        top.icon = raw.as_ref().and_then(|j| j.get("properties")).map(|p| p.text("icon")).filter(|i| !i.is_empty())
            .map(|hash| format!("https://cdn.discordapp.com/icons/{server}/{hash}.webp?size=64"));
    }
    let Some(json) = crate::message_text::json(Some(account), Some(channel), message).or_else(|| ask(account, channel, message)) else { return Found::Failed };
    let small = serde_json::from_str(&json).ok().and_then(|m| carrier(&m, channel, message, server, &top));
    small.and_then(|json| on_main(move || embed(&json, message)).flatten()).map_or(Found::Failed, |embed| Found::Ready(server, embed))
}

/// The channel's server, and what the preview's top line says. `None`: not a channel you see.
unsafe fn place(client: u64, channel: u64) -> Option<(Option<u64>, Top)> {
    let locked = Locked::new(f(LOCK), f(UNLOCK), crate::cached_messages::cache_of(client)?, &HERE);
    let cache = locked.cache();
    let server = where_to(f::<ChannelOf>(CHANNEL), f::<PermissionsIn>(PERMISSIONS), cache, channel).ok()?.server;
    let record = f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &channel);
    let called = || name(record + crate::mutual_groups::CHANNEL_NAME as u64);
    if server.is_some() { return Some((server, Top { place: Place::Server, name: called().unwrap_or_default(), icon: None })); }
    let inside = safe_read(safe_read(record + PRIVATE as u64, 8).and_then(|b| word(&b, 0)).filter(|p| *p != 0)?, RECORDS + 8)?;
    let inside = |at| word(&inside, at);
    let people = crate::mutual_groups::people(inside(RECIPIENTS)?, inside(RECIPIENTS + 8)?, inside(RECORDS)?)?;
    let names: Vec<String> = people.iter().filter_map(|(id, at)| {
        let at = if *at != 0 { *at } else { f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(cache + USERS, id) };
        (at != 0).then(|| name(at + DISPLAY_NAME).or_else(|| name(at + USERNAME))).flatten()
    }).collect();
    let kind = safe_read(record + crate::mutual_groups::TYPE as u64, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))?;
    let group = kind == crate::mutual_groups::GROUP_DM;
    drop(locked);
    let icon = if group {
        shared_text(inside(ICON)?, inside(ICON + 8)?, LONGEST).map(|hash| format!("https://cdn.discordapp.com/channel-icons/{channel}/{hash}.webp?size=64"))
    } else { people.first().and_then(|(id, _)| crate::who_reacted::picture(client, None, *id)) };
    let name = if group { called().unwrap_or_else(|| names.join(", ")) } else { names.into_iter().next().unwrap_or_default() };
    Some((None, Top { place: if group { Place::Group } else { Place::Dm }, name, icon }))
}

/// Runs `what` on the main queue and waits for it.
fn on_main<R: Send + 'static>(what: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    let (tell, told) = mpsc::channel();
    crate::send_wait::on_main(Box::new(move || { let _ = tell.send(what()); }));
    told.recv_timeout(Duration::from_secs(30)).ok()
}

/// Vencord's request for a message Discord hasn't loaded.
fn ask(account: u64, channel: u64, message: u64) -> Option<String> {
    for tries in 0..=RETRIES {
        if !ON.load(Ordering::Relaxed) { return None; }
        let (tell, told) = mpsc::channel::<Option<String>>();
        crate::send_wait::on_main(Box::new(move || {
            let path = crate::commands::keep(&format!("/channels/{channel}/messages?limit=1&around={message}"));
            // SAFETY: a `&Client` points to the word holding the client's Arc; on the main queue,
            // and `send` checks that the client is alive.
            let sent = crate::forget::with_client(account, channel, |c| unsafe { *c }).ok_or("no account")
                .and_then(|inner| unsafe { crate::friend_invites::send(inner, HttpMethod::Get, path, Box::new(move |body| { let _ = tell.send(body); })) });
            if let Err(why) = sent { crate::log(&format!("MessageLinkEmbeds: nothing is asked: {why}")); }
        }));
        if let Ok(Some(body)) = told.recv_timeout(Duration::from_secs(30)) { return crate::valid_reply::the_message(&body, message).ok(); }
        if tries < RETRIES { std::thread::sleep(Duration::from_secs(1 << tries)); }
    }
    None
}

/// The one embed in Discord's record of `json`, kept for good.
fn embed(json: &str, id: u64) -> Option<u64> {
    // SAFETY: `PARSE` by its hash: fills `RECORD` words through x8.
    let made = Box::new(unsafe { f::<unsafe extern "C-unwind" fn(*const u8, usize) -> [u64; RECORD]>(PARSE)(json.as_ptr(), json.len()) });
    // shortcut: a refused message leaves its small error allocated.
    if made[0] == FAILED || made[ID] != id || made[EMBED_COUNT] != 1 {
        crate::log("MessageLinkEmbeds: Discord can't read a preview");
        return None;
    }
    Some(Box::leak(made)[EMBEDS])
}

// ------------------------------------------------------------------ the hooks

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(r) = GUARDED.into_iter().chain([LOCK, UNLOCK, CHANNEL, PERMISSIONS, USER]).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    [CARDS, ITEM, REMOVE, CLICK].into_iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0))
}

/// After `link_stickers.rs`, `valid_reply.rs` and `friend_invites.rs`.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    if !crate::friend_invites::found() { return Err("no requests can be made".into()); }
    if !crate::link_stickers::drawn() || !crate::valid_reply::keeps_rows() { return Err("rows can't be prepared with previews".into()); }
    crate::message_row::prepare(m, slide, &[])?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    // SAFETY: the hashes say these are the functions the arguments were read from; the replaced
    // ones take four and seven, none on the stack.
    unsafe {
        KNOWN_AT.store(at(KNOWN) as u64, Ordering::Release);
        let hook = vinny_hook::inline::install(at(CLICK), click as *const () as usize)?;
        CLICK_WAS.store(hook.original as u64, Ordering::Release);
        std::mem::forget(hook);
        let hook = vinny_hook::inline::install(at(REMOVE), remove as *const () as usize)?;
        REMOVE_WAS.store(hook.original as u64, Ordering::Release);
        std::mem::forget(hook);
        std::mem::forget(vinny_hook::inline::probe(at(ITEM), 0, item)?);
        std::mem::forget(vinny_hook::inline::probe(at(CARDS), 0, cards)?);
    }
    READY.store(true, Ordering::Release);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: [(u64, u64); 1] = [(5, 7)];

    fn on(ids: &[u64]) -> State { State { settings: Some(Settings { only_listed: false, ids: ids.to_vec() }), ..State::default() } }

    #[test]
    fn a_linked_message_is_asked_for_once() {
        let mut s = on(&[]);
        assert!(s.previews(1, 9, 2, &LINK).is_empty());
        assert!(s.previews(1, 10, 2, &LINK).is_empty());
        assert_eq!(s.jobs, [Job { key: (1, 5, 7), row: 9, author: 2 }]);
        assert!(s.settle((1, 5, 7), Found::Ready(Some(3), 88)));
        assert_eq!((s.previews(1, 9, 2, &LINK), s.jobs.len()), (vec![88], 1));
        assert_eq!((s.previews(4, 9, 2, &LINK), s.jobs.len()), (vec![], 2), "another account sees other channels");
        s.found.insert((1, 5, 7), Found::Failed);
        assert_eq!((s.previews(1, 9, 2, &LINK), s.jobs.len()), (vec![], 2), "not again after a failure");
        s.found.insert((1, 5, 7), Found::Hidden(Instant::now()));
        assert_eq!((s.previews(1, 9, 2, &LINK), s.jobs.len()), (vec![], 2));
        s.settings = None;
        s.found.insert((1, 5, 7), Found::Ready(None, 88));
        assert!(s.previews(1, 9, 2, &LINK).is_empty(), "off");
    }

    #[test]
    fn each_account_has_its_own_preview_in_the_same_row() {
        let mut s = on(&[]);
        let draw = |s: &mut State, account| { let now = s.previews(account, 9, 2, &LINK); (now.clone(), s.outdated(1, 9, now)) };
        draw(&mut s, 1);
        s.settle((1, 5, 7), Found::Ready(None, 88));
        assert_eq!(draw(&mut s, 1), (vec![88], true));
        assert_eq!(draw(&mut s, 4), (vec![], true), "not the other account's, and the row is prepared without it");
        assert_eq!(s.jobs.iter().map(|j| j.key).collect::<Vec<_>>(), [(1, 5, 7), (4, 5, 7)], "its own is asked for");
        s.settle((4, 5, 7), Found::Ready(None, 99));
        assert_eq!([draw(&mut s, 4), draw(&mut s, 4), draw(&mut s, 1)], [(vec![99], true), (vec![99], false), (vec![88], true)]);
    }

    #[test]
    fn the_list_is_asked_at_every_draw() {
        let mut s = on(&[2]);
        s.found.insert((1, 5, 7), Found::Ready(Some(3), 88));
        assert_eq!((s.previews(1, 9, 2, &LINK), s.previews(1, 9, 4, &LINK)), (vec![], vec![88]));
        s.found.insert((1, 5, 7), Found::Unwanted(Some(3)));
        assert_eq!((s.previews(1, 9, 2, &LINK), s.jobs.len()), (vec![], 0));
        assert_eq!((s.previews(1, 9, 4, &LINK), s.jobs.len()), (vec![], 1), "another writer's link counts");
    }

    #[test]
    fn an_answer_after_clear_is_dropped() {
        let mut s = on(&[]);
        s.previews(1, 9, 2, &LINK);
        s.found.clear();
        assert!(!s.settle((1, 5, 7), Found::Ready(None, 88)) && s.found.is_empty());
    }

    #[test]
    fn a_row_is_prepared_anew_once_for_each_change() {
        let mut s = State::default();
        assert!(!s.outdated(1, 9, vec![]), "a row without previews is Discord's");
        assert_eq!([s.outdated(1, 9, vec![8]), s.outdated(1, 9, vec![8]), s.outdated(2, 9, vec![8]), s.outdated(1, 9, vec![8, 6])], [true, false, true, true]);
        assert_eq!([s.outdated(1, 9, vec![]), s.outdated(1, 9, vec![])], [true, false]);
        assert_eq!(s.shown.len(), 1);
    }

    #[test]
    fn a_copy_has_the_previews_last_and_the_message_stays() {
        let own = [[1u64; EMBED], [2; EMBED]];
        let preview = [3u64; EMBED];
        let mut real = [7u64; RECORD];
        (real[EMBEDS], real[EMBED_COUNT], real[FLAGS]) = (own.as_ptr() as u64, 2, 0x40);
        let before = real;
        let of = |real: &[u64; RECORD]| unsafe { with_previews(real.as_ptr(), &[preview.as_ptr() as u64]) };
        let (copy, count) = of(&real).unwrap();
        assert_eq!((count, copy.record[EMBED_COUNT], copy.embeds.iter().map(|e| e[0]).collect::<Vec<_>>()), (2, 3, vec![1, 2, 3]));
        assert!(real == before && (0..RECORD).all(|i| [EMBEDS, EMBED_COUNT].contains(&i) || copy.record[i] == real[i]));
        real[FLAGS] |= SUPPRESSED;
        let (copy, count) = of(&real).unwrap();
        assert_eq!((count, copy.record[FLAGS], copy.embeds.len(), copy.embeds[0][0]), (0, 0x40, 1, 3), "removed embeds stay away");
        (real[FLAGS], real[EMBED_COUNT]) = (0, MOST_EMBEDS + 1);
        assert!(of(&real).is_none());
        let first = lend(copy);
        for _ in 1..AT_ONCE { real[EMBED_COUNT] = 0; assert_ne!(lend(of(&real).unwrap().0), first); }
        assert_eq!(unsafe { ((first + 8 * EMBED_COUNT as u64) as *const u64).read() }, 1, "still there");
    }

    #[test]
    fn only_a_previews_picture_is_known_by_its_address() {
        let (url, proxy) = ("https://cdn.example.com/a/1/cat.png?ex=1", "https://media.example.net/a/1/cat.png?ex=1");
        let mut embed = [0u64; EMBED];
        let at = IMAGE as usize / 8;
        let text = |t: &str| [t.len() as u64, t.as_ptr() as u64, t.len() as u64];
        embed[at..at + 3].copy_from_slice(&text(url));
        embed[at + 3..at + 6].copy_from_slice(&text(proxy));
        let size = at + SIZE as usize / 8;
        (embed[size], embed[size + 1]) = (640 << 32 | 1, 480 << 32 | 1);
        let of = |embed: &[u64; EMBED], clicked| unsafe { picture(embed.as_ptr() as u64, clicked) };
        let whole = Some(Picture { shown: proxy.into(), original: url.into(), width: 640, height: 480 });
        assert_eq!(of(&embed, "https://media.example.net/a/1/cat.png?ex=1&format=webp&width=320&height=240"), whole);
        assert_eq!(of(&embed, url), whole);
        for other in ["https://cdn.example.com/a/2/cat.png", "https://cdn.example.com/", "https://cdn.example.com", ""] { assert_eq!(of(&embed, other), None, "{other}"); }
        embed[at + 3] = u64::MAX;
        assert_eq!(of(&embed, url).unwrap().shown, url, "no proxy");
        embed[size] = 0;
        assert_eq!(of(&embed, url), None, "no size");
        embed[at] = u64::MAX;
        assert_eq!(of(&embed, url), None, "no picture");
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        let wrong: Vec<String> = GUARDED.into_iter()
            .filter_map(|r| crate::settings_menu::section_hash(&m, r).filter(|h| *h != r.2).map(|h| format!("({:#x}, {:#x}, {h:#x})", r.0, r.1))).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        check(&m).unwrap();
        let code = |a: usize| u32::from_le_bytes(data[a..a + 4].try_into().unwrap());
        let call = |from: usize, to: u64| code(from) >> 26 == 0b100101 && (from as i64 + (((code(from) << 6) as i32) >> 6) as i64 * 4) as u64 == to;
        assert!([0x64a0ed4, 0x64a0f04, 0x64a0f20].into_iter().all(|a| call(a, ITEM.0)) && call(0x64a0f40, REMOVE.0), "the X comes right after its item");
        assert_eq!((code(0x7b1a5cc) >> 24, call(0x7b1a5e0, CLONE.0)), (0xb5, true), "a clone only without an Arc");
        assert!(call(0x3d2aedc, CLICK.0) && call(0x3d3e6ac, KNOWN.0));
        assert_eq!(code(0x6722ad8), 0xa940_0000 | 20 << 10 | 20 << 5 | 27 | (EMBEDS as u32) << 15, "ldp x27, x20, [x20, #0xc0]");
    }
}
