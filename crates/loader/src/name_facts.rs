//! What Discord has loaded about the author of a message, for ShowMeYourName (`show_name.rs`)
//! and ShowTimeoutDuration (`timeout_left.rs`): the username, the display name, the friend and
//! server nicknames, and until when they are timed out.
//!
//! Research: `vault/Research/Name Plugins - Names.md`.
//!
//! A row that is being drawn may not take the lock on Discord's cache (Discord ends itself if
//! the thread has it already), so one thread of Vinny's own asks, once per author and message,
//! and again when an answer that is drawn has become old. The first draw waits 5 ms for it at
//! most, later the row is drawn again. Nothing is asked of Discord's servers: what isn't loaded
//! isn't known, and the name stays Discord's. No name, id or text is logged (D15).
#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use vinny_hook::inline::safe_read;

use crate::emoji_facts::{shared_text, word, ChannelOf, Location, Lock, Locked, Unlock, CHANNEL, CHANNELS, LOCK, UNLOCK};
use crate::message_row::{f, Range};
use crate::who_reacted::USER;

/// (cache, server, user) -> the member, or 0.
pub(crate) const MEMBER: Range = (0xca4d360, 0xca4d454, 0x93d8ffd42b3660a7);
/// (cache, user) -> the nickname you gave a friend, or 0.
pub(crate) const FRIEND: Range = (0xe1ea010, 0xe1ea10c, 0xb20195e5aaa014c8);
/// (cache, server, user, now in ms) -> (1, until in ms) while the member is timed out.
const TIMED_OUT: Range = (0xe1a4600, 0xe1a4654, 0xdf7f5ee5d7c02f17);
/// (cache) -> Discord's language, an `Arc` that is the caller's. Asked with the lock held.
const LANGUAGE: Range = (0xde975b8, 0xde9765c, 0x50b678c15add09b8);
/// (&Arc): frees the language after its last count went.
const LANGUAGE_GONE: Range = (0xe2222a0, 0xe222470, 0x94ceeb6c1ab0417a);
/// (until, now, &language) -> `String`: "0h 5m 12s", as Discord's own countdowns; 1 s at least.
const COUNTDOWN: Range = (0xde9ee6c, 0xde9eec4, 0x291bc5eaccd4cc1d);
/// (App) -> bits; the first is whether streamer mode is on. On the UI thread, outside a draw.
const STREAMER: Range = (0x84c43dc, 0x84c4454, 0xb5235f7f0135d35f);

const CALLED: [Range; 11] = [LOCK, UNLOCK, CHANNEL, USER, MEMBER, FRIEND, TIMED_OUT, LANGUAGE, LANGUAGE_GONE, COUNTDOWN, crate::cached_messages::FREE];
/// Not called from here, but relied on.
const RELIED: [Range; 6] = [
    (0xe1a197c, 0xe1a1bc8, 0x956c550fcb803a73), // TIMED_OUT's inside: the member's time
    (0xde9d314, 0xde9d540, 0x1b62b506d04e7004), // COUNTDOWN's inside: the units
    (0x78bfb60, 0x78bfc34, 0x9a001eeb065eed58), // how Discord asks for the language and lets it go
    (0x84c44d8, 0x84c45d8, 0xd5de40d2d7462a36), // STREAMER's inside
    (0x84c31c4, 0x84c38c0, 0x38fd8d8022326c50),
    (0x83052f0, 0x830542c, 0x57d72255d9598510),
];

pub(crate) const USERS: u64 = 0x3a90;
pub(crate) const USERNAME: u64 = 0x18;
pub(crate) const DISPLAY_NAME: u64 = 0x30;
pub(crate) const SERVER_NICK: u64 = 0x50;
/// The start of a channel's record that is read: whether it has a server, and its id.
const RECORD: usize = 0x10;
const LONGEST: u64 = 512;

/// How long draws wait for answers altogether (a whole chat is drawn at once), in each `EVERY`.
const WAIT: Duration = Duration::from_millis(5);
const EVERY: Duration = Duration::from_millis(500);
/// Someone who wasn't found is asked about again after this, twice as long after each miss up to
/// 32 s: a search's result, say, is in Discord's cache only once its chat was opened.
const AGAIN: Duration = Duration::from_secs(1);
fn again(missed: u8) -> Duration { AGAIN * (1 << missed.saturating_sub(1).min(5)) }
const STREAMER_EVERY: Duration = Duration::from_secs(1);
const MOST: usize = 2048;

static HERE: Location = Location::of(b"vinny/name_facts.rs\0");
static READY: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// In a direct message or a group: the channel has no server.
    pub private: bool,
    /// Who it is.
    pub id: u64,
    pub username: String,
    pub display: Option<String>,
    /// The nickname you gave them as a friend.
    pub friend: Option<String>,
    /// Their nickname on the server.
    pub nick: Option<String>,
    /// Timed out until then, in ms; 0: not.
    pub until: u64,
}

/// The message, and the user it is about: 0 is its author.
type Key = (u64, u64);
/// `missed`: how often in a row there was no answer.
struct Known { facts: Option<Arc<Facts>>, asked: Instant, drawn: Instant, waiting: bool, missed: u8 }

/// What to do about a key a draw wants.
#[derive(Debug, PartialEq)]
enum Ask { No, First, Again }

#[derive(Default)]
struct Store(HashMap<Key, Known>);

impl Store {
    fn drawn(&mut self, key: Key, fresh: Duration, now: Instant) -> Ask {
        if let Some(k) = self.0.get_mut(&key) {
            k.drawn = now;
            // Not found yet: soon again, but each time all channels are searched for it.
            let fresh = if k.facts.is_none() { again(k.missed).min(fresh) } else { fresh };
            if k.waiting || now.duration_since(k.asked) < fresh { return Ask::No; }
            (k.asked, k.waiting) = (now, true);
            return Ask::Again;
        }
        if self.0.len() >= MOST {
            // Half of them at once, so that this isn't done for every new message.
            let mut times: Vec<Instant> = self.0.values().map(|k| k.drawn).collect();
            times.sort_unstable();
            let middle = times[times.len() / 2];
            self.0.retain(|_, k| k.drawn > middle);
        }
        self.0.insert(key, Known { facts: None, asked: now, drawn: now, waiting: true, missed: 0 });
        Ask::First
    }

    /// True if what is known changed. No answer leaves what was known.
    fn answered(&mut self, key: Key, facts: Option<Facts>) -> bool {
        let Some(k) = self.0.get_mut(&key) else { return false };
        k.waiting = false;
        let Some(facts) = facts else { k.missed = k.missed.saturating_add(1); return false };
        k.missed = 0;
        if k.facts.as_deref() == Some(&facts) { return false; }
        k.facts = Some(Arc::new(facts));
        true
    }

    fn get(&self, key: Key) -> Option<Arc<Facts>> { self.0.get(&key)?.facts.clone() }
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
fn store<R>(with: impl FnOnce(&mut Store) -> R) -> R { with(STORE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Store::default)) }

type Question = (Key, Option<mpsc::SyncSender<()>>);
/// To the thread that asks. None: it couldn't be started.
static THREAD: OnceLock<Option<Mutex<mpsc::Sender<Question>>>> = OnceLock::new();
/// Since when, and how long draws waited since.
static WAITED: Mutex<Option<(Instant, Duration)>> = Mutex::new(None);

fn send(question: Question) -> bool {
    let to = THREAD.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Question>();
        std::thread::Builder::new().name("vinny-names".into()).spawn(move || answer(rx)).ok().map(|_| Mutex::new(tx))
    });
    to.as_ref().is_some_and(|tx| tx.lock().unwrap_or_else(|e| e.into_inner()).send(question).is_ok())
}

fn answer(questions: mpsc::Receiver<Question>) {
    // Messages to draw again, which asks again. One no longer on screen isn't drawn, and that ends it.
    let mut later: Vec<(Instant, u64)> = Vec::new();
    loop {
        let now = Instant::now();
        later.retain(|(at, message)| { let due = *at <= now; if due { crate::message_row::redraw_soon(*message); } !due });
        let next = later.iter().map(|l| l.0.duration_since(now)).min().unwrap_or(Duration::from_secs(3600));
        let ((message, user), waiting) = match questions.recv_timeout(next) {
            Ok(q) => q,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let facts = catch_unwind(AssertUnwindSafe(|| look(message, user))).ok().flatten();
        let changed = store(|s| s.answered((message, user), facts));
        let missed = store(|s| s.0.get(&(message, user)).filter(|k| k.facts.is_none()).map(|k| k.missed));
        if let Some(missed) = missed && !later.iter().any(|l| l.1 == message) { later.push((Instant::now() + again(missed) + Duration::from_millis(50), message)); }
        // Drawn without waiting for this: draw it again.
        if waiting.is_none_or(|tx| tx.try_send(()).is_err()) && changed { crate::message_row::redraw_soon(message); }
    }
}

/// What is known about `user` (0: the author) for `message`, which is being drawn now. Asked
/// again once it is older than `fresh`.
pub fn about(message: u64, user: u64, fresh: Duration) -> Option<Arc<Facts>> {
    if message == 0 || !READY.load(Ordering::Relaxed) { return None; }
    // Friend nicknames are an account's own.
    static ACCOUNT: AtomicU64 = AtomicU64::new(0);
    let account = crate::gateway::screen_account().unwrap_or(0);
    if ACCOUNT.swap(account, Ordering::Relaxed) != account { store(|s| s.0.clear()); }
    let (key, now) = ((message, user), Instant::now());
    match store(|s| s.drawn(key, fresh, now)) {
        Ask::No => {}
        Ask::Again => if !send((key, None)) { store(|s| s.answered(key, None)); }
        Ask::First => {
            let mut waited = WAITED.lock().unwrap_or_else(|e| e.into_inner());
            let (since, spent) = waited.filter(|(since, _)| now.duration_since(*since) < EVERY).unwrap_or((now, Duration::ZERO));
            let left = WAIT.saturating_sub(spent);
            let (tx, rx) = mpsc::sync_channel(1);
            if !send((key, (!left.is_zero()).then_some(tx))) { store(|s| s.answered(key, None)); }
            else if !left.is_zero() {
                let _ = rx.recv_timeout(left);
                *waited = Some((since, spent + now.elapsed()));
            }
            // Hung up here, before the store is read: an answer after this draws the row again.
            drop(rx);
        }
    }
    store(|s| s.get(key))
}

/// The plugins are off: nothing is kept.
pub fn forget() {
    if crate::show_name::on() || crate::timeout_left::on() || crate::irc_colors::on() { return; }
    store(|s| s.0.clear());
}

/// The author in a message's JSON: id, username, display name.
fn author(json: &str) -> Option<(u64, String, Option<String>)> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let a = &v["author"];
    let id = a["id"].as_u64().or_else(|| a["id"].as_str()?.parse().ok()).filter(|id| *id != 0)?;
    let text = |key: &str| a[key].as_str().filter(|t| !t.is_empty()).map(str::to_owned);
    Some((id, text("username")?, text("global_name")))
}

/// A shared text: its pointer and length are at `at`.
pub(crate) fn name(at: u64) -> Option<String> {
    let b = safe_read(at, 0x10)?;
    shared_text(word(&b, 0)?, word(&b, 8)?, LONGEST).filter(|t| !t.is_empty())
}

pub fn now_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

/// Asks Discord's cache. On Vinny's own thread, which holds no lock of Discord's.
fn look(message: u64, user: u64) -> Option<Facts> {
    /// The channel the last message was found in: most likely the next one's too.
    static NEAR: AtomicU64 = AtomicU64::new(0);
    let near = NEAR.load(Ordering::Relaxed);
    crate::forget::with_client(crate::gateway::screen_account().unwrap_or(0), near, |client| {
        let client = client as u64;
        let (channel, json) = crate::cached_messages::message(client, near, true, message)?;
        NEAR.store(channel, Ordering::Relaxed);
        let wrote = author(&json).filter(|a| user == 0 || a.0 == user);
        let id = wrote.as_ref().map_or(user, |a| a.0);
        if id == 0 { return None; }
        let cache = crate::cached_messages::cache_of(client)?;
        // SAFETY: Discord's functions, checked by `install`; `client` is alive while this runs.
        let (facts, language) = unsafe {
            let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
            let cache = locked.cache();
            let record = f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &channel);
            if record == 0 { return None; }
            let record = safe_read(record, RECORD)?;
            let server = (word(&record, 0)? == 1).then(|| word(&record, 8)).flatten();
            let known = f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(cache + USERS, &id);
            let (username, display) = match (known != 0).then(|| name(known + USERNAME)).flatten() {
                Some(username) => (username, name(known + DISPLAY_NAME)),
                // A webhook, or someone Discord has only in the message.
                None => wrote.map(|a| (a.1, a.2))?,
            };
            let friend = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(FRIEND)(cache, id);
            let member = server.map_or(0, |s| f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(MEMBER)(cache, s, id));
            let out = server.map_or(Until { some: 0, at: 0 }, |s| f::<unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Until>(TIMED_OUT)(cache, s, id, now_ms()));
            let facts = Facts {
                private: server.is_none(), id, username, display,
                friend: (friend != 0).then(|| name(friend)).flatten(),
                nick: (member != 0).then(|| name(member + SERVER_NICK)).flatten(),
                until: if out.some & 1 == 1 { out.at } else { 0 },
            };
            let language = (facts.until != 0).then(|| f::<unsafe extern "C-unwind" fn(u64) -> u64>(LANGUAGE)(cache));
            (facts, language)
        };
        if let Some(new) = language.filter(|l| *l != 0) {
            let old = std::mem::replace(&mut *LANG.lock().unwrap_or_else(|e| e.into_inner()), new);
            // SAFETY: the count this module had.
            unsafe { let_go(old, LANGUAGE_GONE); }
        }
        Some(facts)
    })?
}

/// Rust's `Option<u64>` in two registers.
#[repr(C)]
struct Until { some: u64, at: u64 }

/// Discord's language, with a count of Vinny's own. 0: not asked yet.
static LANG: Mutex<u64> = Mutex::new(0);

/// Gives one count of an `Arc` back; `gone(&arc)` frees it after the last.
pub(crate) unsafe fn let_go(arc: u64, gone: Range) {
    if arc == 0 { return; }
    if (*(arc as *const AtomicU64)).fetch_sub(1, Ordering::Release) == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        f::<unsafe extern "C-unwind" fn(*const u64)>(gone)(&arc);
    }
}

/// A `String` of Discord's: copied and freed. Never panics.
pub(crate) unsafe fn taken(mut text: [u64; 3]) -> String {
    let own = catch_unwind(|| safe_read(text[1], text[2] as usize).map(|b| String::from_utf8_lossy(&b).into_owned())).ok().flatten();
    f::<unsafe extern "C-unwind" fn(*mut [u64; 3])>(crate::cached_messages::FREE)(&mut text);
    own.unwrap_or_default()
}

/// The time from `now` to `until` as Discord's own countdowns write it. On the UI thread.
pub fn countdown(until: u64, now: u64) -> Option<String> {
    if until <= now || !READY.load(Ordering::Relaxed) { return None; }
    let language = LANG.lock().unwrap_or_else(|e| e.into_inner());
    if *language == 0 { return None; }
    // SAFETY: checked by `install`; the language can't go while its lock is held.
    let text = unsafe { taken(f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> [u64; 3]>(COUNTDOWN)(until, now, *language + 0x10)) };
    Some(text).filter(|t| !t.is_empty())
}

#[link(name = "System")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
}

/// 0: not asked yet, 1: off, 2: on.
static STREAMING: AtomicU8 = AtomicU8::new(0);

/// Whether streamer mode is on; None: not known yet, the windows are drawn again when it is.
/// Asked again each second something is drawn, on the main queue: not within a draw, as
/// Discord may take the cache's lock for it.
pub fn streamer() -> Option<bool> {
    static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
    let now = Instant::now();
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if !cfg!(test) && asked.is_none_or(|a| now.duration_since(a) >= STREAMER_EVERY) && READY.load(Ordering::Relaxed) {
        *asked = Some(now);
        unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), ask_streamer) };
    }
    match STREAMING.load(Ordering::Relaxed) { 0 => None, on => Some(on == 2) }
}

extern "C" fn ask_streamer(_: *mut u8) {
    let _ = catch_unwind(|| {
        let Some(app) = crate::message_row::any_app() else { return };
        // Within an update Discord may have what this asks for borrowed, and would end itself.
        if !crate::window_refresh::all_idle(app) { return; }
        // SAFETY: the main thread, outside any draw; checked by `install`.
        let on = unsafe { f::<unsafe extern "C-unwind" fn(u64) -> u64>(STREAMER)(app) } & 1 == 1;
        let new = 1 + on as u8;
        if STREAMING.swap(new, Ordering::Relaxed) != new { crate::window_refresh::soon(app); }
    });
}

/// Finds Discord's functions if this is the build Vinny knows. Patches nothing. Asked by both
/// plugins' installs.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if READY.load(Ordering::Relaxed) { return Ok(()); }
    crate::message_row::prepare(m, slide, &CALLED)?;
    crate::message_row::prepare(m, slide, &RELIED)?;
    crate::message_row::prepare(m, slide, &[STREAMER])?;
    if !crate::cached_messages::found() { return Err("Discord's messages can't be read on this build".into()); }
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_author_is_read_from_the_message() {
        assert_eq!(author(r#"{"author":{"id":"12","username":"amy","global_name":"Amy"}}"#), Some((12, "amy".into(), Some("Amy".into()))));
        assert_eq!(author(r#"{"author":{"id":"12","username":"amy","global_name":null}}"#), Some((12, "amy".into(), None)));
        for none in [r#"{"author":{"id":"0","username":"a"}}"#, r#"{"author":{"id":"3"}}"#, "[]", "x"] { assert_eq!(author(none), None); }
    }

    #[test]
    fn asked_once_then_again_when_old() {
        let (mut s, t, fresh) = (Store::default(), Instant::now(), Duration::from_secs(10));
        let facts = |n: &str| Facts { username: n.into(), ..Facts::default() };
        assert_eq!(s.drawn((1, 0), fresh, t), Ask::First);
        assert_eq!(s.drawn((1, 0), fresh, t + fresh * 2), Ask::No, "still waiting");
        assert!(s.answered((1, 0), Some(facts("amy"))));
        assert_eq!(s.drawn((1, 0), fresh, t + fresh / 2), Ask::No);
        assert_eq!(s.drawn((1, 0), fresh, t + fresh * 3), Ask::Again);
        assert!(!s.answered((1, 0), Some(facts("amy"))), "the same: nothing to draw again");
        assert_eq!(s.drawn((1, 0), fresh, t + fresh * 5), Ask::Again);
        assert!(!s.answered((1, 0), None) && s.get((1, 0)).unwrap().username == "amy", "a failed read changes nothing");
        assert_eq!(s.drawn((1, 7), fresh, t), Ask::First, "someone else for the same message");
        for i in 0..MOST as u64 * 2 { s.drawn((100 + i, 0), fresh, t + fresh * 6 + Duration::from_millis(i)); assert!(s.0.len() <= MOST); }
    }

    #[test]
    fn nothing_is_known_before_the_functions_are_checked() {
        assert_eq!(about(1, 0, Duration::ZERO), None);
        assert_eq!(countdown(2, 1), None);
        assert_eq!(streamer(), None);
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain(RELIED).chain([STREAMER]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
    }
}
