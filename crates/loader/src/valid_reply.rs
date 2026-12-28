//! ValidReply: hovering a reply whose original "could not be loaded" fetches that message and shows
//! it (Vencord's ValidReply; `vault/Research/ValidReply.md`).
//!
//! Discord looks for a reply's original in one place, [`FIND`]: the channel's loaded messages. When
//! it has none there, Vinny notes what the reply answers. A hover (the toolbar's draw, as
//! `valid_user.rs`) asks for that message as Vencord does, has Discord make its own record of the
//! answer ([`PARSE`]), and [`FIND`] hands that record out. Nothing of Discord's is written to.
//! A row keeps what Discord prepared of its message ([`KEPT`]): once an answer is there, it is
//! prepared anew, once.
//! If the answer is another message, the original is gone: [`STATE_OF`] says so for that reply.
//!
//! D15: no id, path or text is logged.

#![allow(improper_ctypes_definitions)]

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use vinny::core::HttpMethod;

type Range = (u64, u64, u64);
/// `(cache, &message) -> &the message it answers`, or 0. Replaced.
const FIND: Range = (0xe0a6bdc, 0xe0a6e04, 0x9d6161fcad70410b);
/// `(x8 out, &message, ..)`: the state of the original: its first word, [`NOT_LOADED`] or [`DELETED`].
const STATE_OF: Range = (0xd6e0f74, 0xd6e0fec, 0x2e6a20b507d6e42c);
/// `(x8 out record, json, length)`: a message as Discord keeps it, from the server's JSON.
const PARSE: Range = (0xe88a328, 0xe88a3b8, 0xf62b98e8eeadb6d8);
/// `(row's slot, x1, &message, ..) -> what was prepared`, or 0: then it is prepared anew and put
/// there. The second (another kind of row) has one more argument before the message. Replaced.
const KEPT: [Range; 2] = [(0x3802310, 0x3802b68, 0x4d104e7ebac46c43), (0x6621600, 0x6621e98, 0x14129e6db24011a3)];
/// Relied on: what `PARSE` calls, what makes a hydrated reply from `FIND`'s answer.
const RELIED: [Range; 3] = [
    (0xe834fe8, 0xe835198, 0xb4303f5e07fbb71f),
    (0xe8c8774, 0xe8c88c4, 0x16b572eacd718c68),
    (0xe0a6e04, 0xe0a6ec4, 0xfd5051a4821e2802),
];
const GUARDED: [Range; 5] = [FIND, STATE_OF, PARSE, KEPT[0], KEPT[1]];

/// A message's record: its size, and where things are in it.
const RECORD: usize = 0x2b0;
const ID: usize = 0x1e8;
const CHANNEL: usize = 0x1f0;
const KIND: usize = 0x2ab;
/// The embedded original: odd when the message itself says (1: here, 3: deleted).
const EMBEDDED: usize = 0x60;
const REFERENCE: usize = 0x218;
const NOT_LOADED: u64 = 1 << 63;
const DELETED: u64 = NOT_LOADED + 1;
/// Parsing failed.
const FAILED: u64 = 2;

/// Vencord's `retries: 2`.
const RETRIES: u32 = 2;
/// shortcut: fetched records are kept until Discord quits (a draw may still hold one). Count
/// them out under Discord's cache lock if anyone ever hovers this many.
const MOST_KEPT: usize = 1000;
const MOST_NOTED: usize = 4096;

/// The channel and id of a message.
type Key = (u64, u64);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer { Asked, Found(u64), Gone, Failed }

#[derive(Default)]
struct State {
    /// Replies whose original isn't loaded, to what they answer.
    noted: HashMap<u64, Key>,
    answers: HashMap<Key, Answer>,
    /// Rows (slot, reply) last prepared with the answer.
    shown: HashSet<(u64, u64)>,
}

impl State {
    fn note(&mut self, reply: u64, key: Key) -> Option<Answer> {
        if self.noted.len() >= MOST_NOTED { self.noted.clear(); }
        self.noted.insert(reply, key);
        self.answers.get(&key).copied()
    }

    /// What a hover of `reply` asks for: nothing while it is being asked or once it is answered.
    fn ask(&mut self, reply: u64) -> Option<Key> {
        let key = *self.noted.get(&reply)?;
        if !matches!(self.answers.get(&key), None | Some(Answer::Failed)) || self.answers.len() >= MOST_KEPT { return None; }
        self.answers.insert(key, Answer::Asked);
        Some(key)
    }

    /// Whether the row at `slot` was prepared without the answer to `reply` and there is one now, or
    /// the other way round (`on`: the plugin). Says so once.
    fn outdated(&mut self, on: bool, slot: u64, reply: u64) -> bool {
        let answer = || matches!(self.answers.get(self.noted.get(&reply)?), Some(Answer::Found(_) | Answer::Gone)).then_some(());
        if on && answer().is_some() {
            if self.shown.len() >= MOST_NOTED { self.shown.clear(); }
            self.shown.insert((slot, reply))
        } else { self.shown.remove(&(slot, reply)) }
    }
}

static ON: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// The message hovered last, and when.
static LAST: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
static FIND_WAS: AtomicU64 = AtomicU64::new(0);
static PARSE_AT: AtomicU64 = AtomicU64::new(0);
static KEPT_WAS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn state<R>(with: impl FnOnce(&mut State) -> R) -> R { with(STATE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(State::default)) }

/// Whether [`KEPT`] is hooked: `message_link_embeds.rs` has rows prepared anew there too.
pub(crate) fn keeps_rows() -> bool { KEPT_WAS.iter().all(|k| k.load(Ordering::Acquire) != 0) }

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on { redraw(); }
}

fn redraw() {
    if let Some(app) = crate::message_row::any_app() { crate::window_refresh::soon(app); }
}

/// What a message whose original Discord has to look up answers, decided as [`FIND`] decides.
///
/// # Safety
/// `record` is a message record of Discord's.
unsafe fn answers(record: *const u8) -> Option<Key> {
    // SAFETY: the offsets `FIND` reads, in the record and its reference.
    unsafe {
        let word = |p: *const u8, at: usize| p.add(at).cast::<u64>().read_unaligned();
        // A reply, or a context menu command.
        if record.add(KIND).read() | 4 != 0x17 || record.add(EMBEDDED).read() & 1 != 0 { return None; }
        let reference = word(record, REFERENCE) as *const u8;
        if reference.is_null() || (reference.add(0x60).read() != 0 && reference.add(0x61).read() != 0) || word(reference, 0) == 0 { return None; }
        let channel = if reference.add(0x10).cast::<u32>().read_unaligned() != 0 { word(reference, 0x18) } else { word(record, CHANNEL) };
        Some((channel, word(reference, 8)))
    }
}

unsafe extern "C-unwind" fn find(cache: u64, record: *const u8) -> u64 {
    // SAFETY: `FIND`'s own arguments, handed on.
    let found = unsafe { std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *const u8) -> u64>(FIND_WAS.load(Ordering::Acquire) as usize)(cache, record) };
    if !ON.load(Ordering::Relaxed) { return found; }
    // SAFETY: the record `FIND` was handed.
    let (reply, key) = unsafe { (record.add(ID).cast::<u64>().read_unaligned(), answers(record)) };
    let Some(key) = key else { return found };
    if found != 0 {
        state(|s| s.noted.remove(&reply));
        return found;
    }
    match state(|s| s.note(reply, key)) { Some(Answer::Found(ours)) => ours, _ => 0 }
}

/// Words 0 to 6 are [`KEPT`]'s arguments; the shorter one ignores the last.
type Kept = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64) -> u64;

unsafe extern "C-unwind" fn kept<const N: usize>(slot: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
    let record = [b, c][N] as *const u8;
    // SAFETY: the record `KEPT` reads the id of.
    let reply = unsafe { record.add(ID).cast::<u64>().read_unaligned() };
    // Both are asked: each notes what the row is prepared with.
    if state(|s| s.outdated(ON.load(Ordering::Relaxed), slot, reply)) | crate::message_link_embeds::outdated(slot, record as u64) { return 0; }
    // SAFETY: `KEPT`'s own arguments, handed on.
    unsafe { std::mem::transmute::<usize, Kept>(KEPT_WAS[N].load(Ordering::Acquire) as usize)(slot, a, b, c, d, e, f) }
}

thread_local! {
    /// Where [`STATE_OF`] is writing, for a reply whose original is gone.
    static GONE_AT: Cell<u64> = const { Cell::new(0) };
}

extern "C" fn state_asked(_: u64, regs: *const [u64; 9]) {
    GONE_AT.set(0);
    if !ON.load(Ordering::Relaxed) { return; }
    // SAFETY: the stub's copy of the registers; x0 is the record `STATE_OF` reads.
    let (record, out) = unsafe { ((*regs)[0] as *const u8, (*regs)[8]) };
    if unsafe { answers(record) }.is_some_and(|key| state(|s| s.answers.get(&key) == Some(&Answer::Gone))) { GONE_AT.set(out); }
}

extern "C" fn state_told(_: u64, _: *const [u64; 9]) {
    let out = GONE_AT.replace(0) as *mut u64;
    // SAFETY: the word `STATE_OF` has just written.
    if !out.is_null() && unsafe { out.read() } == NOT_LOADED { unsafe { out.write(DELETED) }; }
}

/// The hover toolbar of `message` is being drawn. On Discord's UI thread.
pub fn hovered(message: u64, account: Option<u64>) {
    if !ON.load(Ordering::Relaxed) || !crate::valid_user::new_hover(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), message, Instant::now()) { return; }
    if let Some(key) = state(|s| s.ask(message)) { request(account.unwrap_or(0), key, message, 0); }
}

fn settle(key: Key, answer: Answer, reply: u64) {
    state(|s| s.answers.insert(key, answer));
    if matches!(answer, Answer::Found(_) | Answer::Gone) {
        crate::message_row::redraw_soon(reply);
        redraw();
    }
}

/// Vencord's request, on the main queue, outside the draw.
fn request(account: u64, key: Key, reply: u64, tries: u32) {
    crate::send_wait::on_main(Box::new(move || {
        let (channel, id) = key;
        let path = crate::commands::keep(&format!("/channels/{channel}/messages?limit=1&around={id}"));
        // SAFETY: a `&Client` points to the word holding the client's Arc.
        let inner = crate::forget::with_client(account, channel, |c| unsafe { *c });
        let then = Box::new(move |body: Option<String>| match body {
            Some(body) => settle(key, understood(&body, id), reply),
            None if tries < RETRIES && ON.load(Ordering::Relaxed) => crate::send_wait::on_main_after(Duration::from_secs(1 << tries), Box::new(move || request(account, key, reply, tries + 1))),
            None => settle(key, Answer::Failed, reply),
        });
        // SAFETY: on the main queue; `send` checks that the client is alive.
        let sent = inner.ok_or("no account").and_then(|inner| unsafe { crate::friend_invites::send(inner, HttpMethod::Get, path, then) });
        if let Err(why) = sent {
            crate::log(&format!("ValidReply: nothing is asked: {why}"));
            settle(key, Answer::Failed, reply);
        }
    }));
}

/// The one message of the reply's body: `Ok` when it is `id`, `Err(true)` when it is another.
pub(crate) fn the_message(body: &str, id: u64) -> Result<String, bool> {
    let first = serde_json::from_str::<Vec<serde_json::Value>>(body).ok().and_then(|list| list.into_iter().next()).ok_or(false)?;
    let found: u64 = first["id"].as_str().and_then(|s| s.parse().ok()).ok_or(false)?;
    if found == id { Ok(first.to_string()) } else { Err(true) }
}

fn understood(body: &str, id: u64) -> Answer {
    match the_message(body, id) {
        Ok(json) => record(&json, id).map_or(Answer::Failed, Answer::Found),
        Err(true) => Answer::Gone,
        Err(false) => Answer::Failed,
    }
}

/// Discord's record of `json`, kept for good.
fn record(json: &str, id: u64) -> Option<u64> {
    let at = PARSE_AT.load(Ordering::Acquire) as usize;
    if at == 0 { return None; }
    // SAFETY: `PARSE` by its hash: fills `RECORD` bytes through x8.
    let parse: unsafe extern "C-unwind" fn(*const u8, usize) -> [u64; RECORD / 8] = unsafe { std::mem::transmute(at) };
    let made = Box::new(unsafe { parse(json.as_ptr(), json.len()) });
    // shortcut: a refused message leaves its small error allocated.
    if made[0] == FAILED || made[ID / 8] != id {
        crate::log("ValidReply: Discord can't read the fetched message");
        return None;
    }
    Some(Box::leak(made).as_ptr() as u64)
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = GUARDED.into_iter().chain(RELIED).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    if !crate::friend_invites::found() { return Err("no requests can be made".into()); }
    for r in [FIND, STATE_OF, KEPT[0], KEPT[1]] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    PARSE_AT.store(at(PARSE) as u64, Ordering::Release);
    // SAFETY: the hashes say these are the functions the arguments were read from; neither takes
    // arguments on the stack.
    unsafe {
        let hook = vinny_hook::inline::install(at(FIND), find as *const () as usize)?;
        FIND_WAS.store(hook.original as u64, Ordering::Release);
        std::mem::forget(hook);
        for (i, ours) in [kept::<0> as *const (), kept::<1> as *const ()].into_iter().enumerate() {
            let hook = vinny_hook::inline::install(at(KEPT[i]), ours as usize)?;
            KEPT_WAS[i].store(hook.original as u64, Ordering::Release);
            std::mem::forget(hook);
        }
        std::mem::forget(vinny_hook::inline::around(at(STATE_OF), 0, state_asked, state_told)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_replies_whose_original_has_to_be_looked_up() {
        let mut record = [0u64; RECORD / 8];
        let mut reference = [0u64; 13];
        (reference[0], reference[1]) = (1, 77);
        record[CHANNEL / 8] = 5;
        record[REFERENCE / 8] = reference.as_ptr() as u64;
        // SAFETY: a record laid out as Discord's.
        let of = |record: &[u64], kind: u8, state: u8| unsafe {
            let mut bytes: Vec<u64> = record.to_vec();
            let p = bytes.as_mut_ptr().cast::<u8>();
            p.add(KIND).write(kind);
            p.add(EMBEDDED).write(state);
            answers(p)
        };
        assert_eq!(of(&record, 19, 0), Some((5, 77)), "its own channel");
        assert_eq!((of(&record, 23, 2), of(&record, 19, 1), of(&record, 19, 3), of(&record, 0, 0)), (Some((5, 77)), None, None, None));
        (reference[2], reference[3]) = (1, 9);
        record[REFERENCE / 8] = reference.as_ptr() as u64;
        assert_eq!(of(&record, 19, 0), Some((9, 77)), "the channel it names");
    }

    #[test]
    fn a_message_is_asked_for_once_and_again_only_after_a_failure() {
        let mut s = State::default();
        assert_eq!(s.ask(1), None, "nothing known about it");
        assert_eq!(s.note(1, (5, 77)), None);
        assert_eq!((s.ask(1), s.ask(1)), (Some((5, 77)), None));
        s.answers.insert((5, 77), Answer::Failed);
        assert_eq!(s.ask(1), Some((5, 77)));
        for done in [Answer::Found(8), Answer::Gone] {
            s.answers.insert((5, 77), done);
            assert_eq!((s.ask(1), s.note(2, (5, 77))), (None, Some(done)));
        }
    }

    #[test]
    fn a_row_is_prepared_anew_once_for_an_answer_and_once_when_switched_off() {
        let mut s = State::default();
        s.note(1, (5, 77));
        assert!(!s.outdated(true, 9, 1), "no answer yet");
        s.answers.insert((5, 77), Answer::Found(8));
        assert_eq!((s.outdated(true, 9, 1), s.outdated(true, 9, 1), s.outdated(true, 10, 1)), (true, false, true));
        assert_eq!((s.outdated(false, 9, 1), s.outdated(false, 9, 1), s.outdated(true, 9, 2)), (true, false, false));
    }

    #[test]
    fn another_message_means_the_original_is_gone() {
        assert_eq!(the_message(r#"[{"id":"7","content":"a"}]"#, 7), Ok(r#"{"content":"a","id":"7"}"#.into()));
        assert_eq!(the_message(r#"[{"id":"8"}]"#, 7), Err(true));
        for body in ["[]", r#"{"message":"Missing Access","code":50001}"#, "x"] { assert_eq!(the_message(body, 7), Err(false)); }
        assert_eq!(understood(r#"[{"id":"8"}]"#, 7), Answer::Gone);
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in GUARDED.into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        for r in [FIND, STATE_OF, KEPT[0], KEPT[1]] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
    }
}
