//! Vinny's slash commands in Discord's own "/" list, and what runs when one is sent.
//!
//! Stable 2.0.102170 (`vault/Research/Command Plugins.md`).
//! - [`LIST`] collects the built-in commands from a static table. The hook runs it twice, the
//!   second time over Vinny's records, and joins the two lists.
//! - [`CLASSIFY`] turns composer text starting with "/" into an action. For Vinny's commands:
//!   action 0 ("send this text") when the plugin answers with a message, else action 10, which
//!   does nothing. It runs more than once per send, so it has no effects.
//! - [`SUBMIT`] is where an action is carried out. For Vinny's commands that don't send, the hook
//!   answers instead: a message only you see (Clyde), or a request.
//! - [`IS_BUILT_IN`] tells a built-in from a bot's command.
//! - [`LOOKUP`] finds the built-in command a picked row names, by the string "-<id>". Each of
//!   Vinny's commands has an id Discord's table does not use, and the hook answers for those.
//! - [`NAMED`] finds the command the box's text names, for the list, the command bar and sending.
//!   It is asked at every change of the text, and a picked command it doesn't find is dropped.
//!
//! D15: no text, name or id is logged.

// Arrays stand for Discord's structs returned through x8 and passed by pointer.
#![allow(improper_ctypes_definitions)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde_json::{json, Value};
use vinny::core::{Outcome, Param, ParamKind};

type Range = (u64, u64, u64);

const LIST: Range = (0xdee2a00, 0xdee2bbc, 0xcb96a71285041bca);
const CLASSIFY: Range = (0xe0cd858, 0xe0cdc4c, 0x3187e3f487209742);
const SUBMIT: Range = (0x3c6ed94, 0x3c6f410, 0xb51bd7d8dceb8a9f);
/// `(app) -> the window's session`, `(session) -> &Client`, `(app's entity) -> what clears the box`.
const SESSION: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
const CLEAR: Range = (0x3acef88, 0x3acefbc, 0x7f60cd4492935005);
/// `(x8: out, a, "-<id>", len, e, f)`: the built-in command of an id, -1 in `out` for none.
const LOOKUP: Range = (0xe1204d0, 0xe1206e8, 0x21d17959351658b3);
/// `(out, a, channel, text, len, _, _, e, f)`: the command `text` (without its "/") names, its
/// section's name and the text after the name (`Found`). -1 first: none.
const NAMED: Range = (0xe04f034, 0xe04fa08, 0x43520b70c6963270);
/// `(command) -> (name, len)`: a built-in's name, null for a bot's command (which is sent to the
/// bot instead of being run here). It compares with the table's names.
const IS_BUILT_IN: Range = (0xe23138c, 0xe2316d4, 0x75102895aadf644b);
/// `(x8: out, e, f, key, 8, 0)`: a translated text as a `String`; the key of "Built-In".
const TEXT: Range = (0xe231f5c, 0xe23205c, 0x2428674505a9203f);
const BUILT_IN: u64 = 0x1a80bcc8;
/// `(x8: out, a, record, e, f)`: a table record as a command. [`LOOKUP`] ends in this call.
const CONVERT: Range = (0xe04d100, 0xe04d720, 0xcd9acd3e6fb5f1a6);
const GUARDS: [Range; 11] = [LIST, CLASSIFY, SUBMIT, SESSION, CLIENT_REF, CLEAR, LOOKUP, NAMED, IS_BUILT_IN, TEXT, CONVERT];
/// The built-in table (17 records of 0x58 bytes).
const TABLE: u64 = 0x1a8086b8;
/// The flags word: byte 0 as `/shrug`'s (a plain text command), byte 1 the command's id.
const FLAGS: u64 = 0x1;
/// Discord's table uses ids 1-7 and 0xa-0x12. Its lookup answers "no command" above that.
const FIRST_ID: u8 = 0x80;
/// An option's flags word: byte 4 is its type, as Discord's API numbers them. 0: optional.
fn option_type(kind: ParamKind) -> u64 {
    use ParamKind::*;
    (match kind { Text => 3, Integer => 4, Boolean => 5, User => 6, Channel => 7, Role => 8, Number => 10, Attachment => 11 }) << 32
}
const ELEMENT: usize = 0xa0;

struct Command { tag: u32, id: u8, name: &'static str, params: Vec<&'static str>, record: &'static [u64; 11] }
static COMMANDS: Mutex<Vec<(u32, Command)>> = Mutex::new(Vec::new());
static BASE: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" {
    pub(crate) fn malloc(size: usize) -> *mut std::ffi::c_void;
    pub(crate) fn free(at: *mut std::ffi::c_void);
}

fn commands() -> MutexGuard<'static, Vec<(u32, Command)>> { COMMANDS.lock().unwrap_or_else(|e| e.into_inner()) }

/// A string Discord may keep for as long as it runs: each is leaked once.
pub(crate) fn keep(s: &str) -> &'static str {
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = kept.iter().find(|k| **k == s) { return found; }
    let new: &'static str = Box::leak(s.into());
    kept.push(new);
    new
}

/// The id of the command called `name`, the same each time it is added.
fn id_of(name: &'static str) -> Option<u8> {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    let at = names.iter().position(|n| *n == name).unwrap_or_else(|| {
        names.push(name);
        names.len() - 1
    });
    u8::try_from(at).ok().and_then(|at| at.checked_add(FIRST_ID))
}

fn record(id: u8, name: &'static str, description: &'static str, params: &[Param]) -> [u64; 11] {
    let text = |s: &str| [s.as_ptr() as u64, s.len() as u64];
    let options: Vec<[u64; 11]> = params.iter().map(|p| {
        let ([np, nl], [dp, dl]) = (text(p.name), text(p.description));
        [0, 0, 0, 0, np, nl, dp, dl, dp, dl, option_type(p.kind) | if p.required { 0x101 } else { 0 }]
    }).collect();
    let count = options.len() as u64;
    let options = if count == 0 { 8 } else { Box::leak(options.into_boxed_slice()).as_ptr() as u64 };
    let ([np, nl], [dp, dl]) = (text(name), text(description));
    // No translation has the description as its key, so Discord shows the description itself.
    [0, 0, np, nl, dp, dl, dp, dl, options, count, FLAGS | u64::from(id) << 8]
}

type Params = Vec<Param>;

/// [`record`], made once for each command as it is: Discord may keep what it was given, and a
/// plugin may list the same command again and again.
fn kept_record(id: u8, name: &'static str, description: &'static str, params: &[Param]) -> &'static [u64; 11] {
    type Made = (u8, &'static str, Params, &'static [u64; 11]);
    static MADE: Mutex<Vec<Made>> = Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = made.iter().find(|m| m.0 == id && m.1 == description && m.2 == params) { return m.3; }
    let new: &'static [u64; 11] = Box::leak(Box::new(record(id, name, description, params)));
    made.push((id, description, params.to_vec(), new));
    new
}

/// Adds the command of `handle`; the plugins' runtime knows it by `tag`.
pub fn add(handle: u32, tag: u32, name: &str, description: &str, params: &[Param]) {
    let (name, description) = (keep(name), keep(description));
    let params: Vec<_> = params.iter().map(|p| Param { name: keep(p.name), description: keep(p.description), ..p.clone() }).collect();
    // A command without an id of its own would be picked as some other command: not listed.
    let Some(id) = id_of(name) else { return };
    let record = kept_record(id, name, description, &params);
    let command = Command { tag, id, name, params: params.iter().map(|p| p.name).collect(), record };
    commands().push((handle, command));
}

pub fn exists(name: &str) -> bool { commands().iter().any(|(_, c)| c.name == name) }

pub fn remove(handle: u32) { commands().retain(|(h, _)| *h != handle); }

/// Removes every command with a handle of `first` or above.
pub(crate) fn remove_from(first: u32) { commands().retain(|(h, _)| *h < first); }

/// Vinny's record for Discord's id string, or null.
extern "C" fn ours(id: *const u8, len: usize) -> *const [u64; 11] {
    if !(2..=4).contains(&len) { return std::ptr::null(); }
    // SAFETY: the id string Discord hands its own lookup.
    let text = unsafe { std::slice::from_raw_parts(id, len) };
    let Some(id) = text.strip_prefix(b"-").and_then(|d| std::str::from_utf8(d).ok()?.parse::<u8>().ok()) else { return std::ptr::null() };
    commands().iter().find(|c| c.1.id == id).map_or(std::ptr::null(), |c| c.1.record)
}

/// What follows `name` in `text`, by Discord's rule: any case, then a space or the end.
fn after<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let (head, rest) = text.split_at_checked(name.len())?;
    (head.eq_ignore_ascii_case(name) && (rest.is_empty() || rest.starts_with(char::is_whitespace))).then_some(rest)
}

/// The command `text` starts with, the longest name first, and what follows the name.
fn find<'a>(all: &'a [(u32, Command)], text: &'a str) -> Option<(&'a Command, &'a str)> {
    all.iter().filter_map(|(_, c)| Some((c, after(text, c.name)?))).max_by_key(|(c, _)| c.name.len())
}

/// [`NAMED`]'s result: the command (0xa0 bytes), its section's name, a flag, the text's rest.
type Found = [u64; 26];
type Named = unsafe extern "C-unwind" fn(*mut Found, u64, u64, *const u8, usize, u64, u64, u64, u64);

#[allow(clippy::too_many_arguments)] // Discord's
unsafe extern "C-unwind" fn named(out: *mut Found, a: u64, channel: u64, text: *const u8, len: usize, t: u64, u: u64, e: u64, f: u64) {
    let ours = (1..=8000).contains(&len).then(|| {
        // SAFETY: the composer's text, as Discord hands it to its own search.
        let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(text, len) }).ok()?;
        find(&commands(), text.trim_start()).map(|(c, rest)| (c.record, rest.as_ptr() as u64, rest.len() as u64))
    }).flatten();
    // SAFETY: Discord's functions by their hashes, called as its own search (+0xe04ed70) calls them.
    unsafe {
        let Some((record, rest, rest_len)) = ours else {
            let was: Named = std::mem::transmute(NAMED_WAS.load(Ordering::Acquire) as usize);
            return was(out, a, channel, text, len, t, u, e, f);
        };
        let convert: unsafe extern "C-unwind" fn(u64, *const [u64; 11], u64, u64) -> [u64; 20] = std::mem::transmute(CONVERT_AT.load(Ordering::Acquire) as usize);
        let base = BASE.load(Ordering::Acquire);
        let translated: unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> [u64; 3] = std::mem::transmute((base + TEXT.0) as usize);
        let mut found = [0; 26];
        found[..20].copy_from_slice(&convert(a, record, e, f));
        found[20..23].copy_from_slice(&translated(e, f, base + BUILT_IN, 8, 0));
        (found[24], found[25]) = (rest, rest_len);
        out.write(found);
    }
}

/// In place of [`IS_BUILT_IN`]. A command starts with its id's `String`; Vinny's ids are its own.
unsafe extern "C-unwind" fn is_built_in(command: *const [u64; 3]) -> [u64; 2] {
    // SAFETY: Discord's own command and its own function.
    unsafe {
        let [_, id, len] = *command;
        if let Some(record) = ours(id as *const u8, len as usize).as_ref() { return [record[2], record[3]]; }
        let was: unsafe extern "C-unwind" fn(*const [u64; 3]) -> [u64; 2] = std::mem::transmute(IS_BUILT_IN_WAS.load(Ordering::Acquire) as usize);
        was(command)
    }
}

static IS_BUILT_IN_WAS: AtomicU64 = AtomicU64::new(0);
static LOOKUP_WAS: AtomicU64 = AtomicU64::new(0);
static NAMED_WAS: AtomicU64 = AtomicU64::new(0);
static CONVERT_AT: AtomicU64 = AtomicU64::new(0);

/// In place of [`LOOKUP`]. Assembly, because the result is written through x8 and its size is
/// Discord's business: every register is left as it came, and the end is a jump.
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C" fn lookup() {
    std::arch::naked_asm!(
        "stp x29, x30, [sp, #-0x50]!",
        "mov x29, sp",
        "stp x0, x1, [sp, #0x10]",
        "stp x2, x3, [sp, #0x20]",
        "stp x4, x5, [sp, #0x30]",
        "str x8, [sp, #0x40]",
        "mov x0, x2",
        "mov x1, x3",
        "bl {ours}",
        "mov x9, x0",
        "ldp x0, x1, [sp, #0x10]",
        "ldp x2, x3, [sp, #0x20]",
        "ldp x4, x5, [sp, #0x30]",
        "ldr x8, [sp, #0x40]",
        "ldp x29, x30, [sp], #0x50",
        "cbnz x9, 2f",
        "adrp x16, {was}@PAGE",
        "ldr x16, [x16, {was}@PAGEOFF]",
        "br x16",
        // Ours: convert(out, a, record, e, f).
        "2:",
        "mov x1, x9",
        "mov x2, x4",
        "mov x3, x5",
        "adrp x16, {convert}@PAGE",
        "ldr x16, [x16, {convert}@PAGEOFF]",
        "br x16",
        ours = sym ours,
        was = sym LOOKUP_WAS,
        convert = sym CONVERT_AT,
    )
}

/// The command `text` (without its "/") names, the longest name first, and its arguments as
/// JSON.
fn parse(text: &str) -> Option<(u32, String)> {
    let all = commands();
    let (command, rest) = find(&all, text)?;
    Some((command.tag, arguments(rest.trim(), &command.params).to_string()))
}

/// What follows a command's name, as its options. Written with labels (`name: value`), each
/// takes what follows it up to the next, and text before the first goes to the first option
/// without a value. Without labels each option takes one word and the last one the rest, but
/// for "ephemeral", which needs its label. A lone option takes it all.
fn arguments(rest: &str, params: &[&str]) -> Value {
    let mut labels: Vec<(usize, &str)> = params.iter().filter_map(|p| {
        let label = format!("{p}:");
        rest.match_indices(&label).find(|(i, _)| rest[..*i].chars().next_back().is_none_or(char::is_whitespace)).map(|(i, _)| (i, *p))
    }).collect();
    // One label can be part of another ("a b:" and "b:"), and a tag can have an argument called
    // "ephemeral" beside Vinny's own: where two meet, the longer counts, once.
    labels.sort_unstable_by_key(|(at, name)| (*at, std::cmp::Reverse(name.len())));
    let mut free = 0;
    labels.retain(|(at, name)| { let fits = *at >= free; if fits { free = at + name.len() + 1; } fits });
    let mut args = json!({});
    for (n, (at, name)) in labels.iter().enumerate() {
        let end = labels.get(n + 1).map_or(rest.len(), |next| next.0);
        let value = rest[at + name.len() + 1..end].trim();
        if !value.is_empty() { args[*name] = Value::from(value); }
    }
    let mut left = rest[..labels.first().map_or(rest.len(), |l| l.0)].trim();
    let mut open = params.iter().filter(|p| !labels.iter().any(|l| l.1 == **p) && (params.len() == 1 || **p != "ephemeral")).peekable();
    while let Some(name) = open.next() {
        if left.is_empty() { break; }
        let (word, after) = match open.peek() {
            Some(_) => left.split_once(char::is_whitespace).unwrap_or((left, "")),
            None => (left, ""),
        };
        args[*name] = Value::from(word);
        left = after.trim_start();
    }
    args
}

/// What the command in the composer's text does; `commit` once, when it is really sent.
fn run(text: *const u8, len: usize, commit: bool) -> Option<Outcome> {
    if len == 0 || len > 8000 || commands().is_empty() { return None; }
    // SAFETY: the composer's text, as Discord hands it to its own function.
    let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(text, len) }).ok()?;
    let (tag, args) = parse(text.trim_end())?;
    if tag >= crate::custom_commands::FIRST { return crate::custom_commands::run(tag, &args, commit); }
    crate::native::command_run(tag, args)
}

type List = unsafe extern "C-unwind" fn(*const [u64; 10]) -> [u64; 3];
/// [`CLASSIFY`]'s result. No word more: Discord keeps a lock guard right behind it.
type Action = [u64; 10];
type Classify = unsafe extern "C-unwind" fn(u64, u64, *const u8, usize, u64, u64) -> Action;
type Submit = unsafe extern "C-unwind" fn(u64, u64, *const u8, usize, u64, u64) -> u32;
static LIST_WAS: AtomicU64 = AtomicU64::new(0);
static CLASSIFY_WAS: AtomicU64 = AtomicU64::new(0);
static SUBMIT_WAS: AtomicU64 = AtomicU64::new(0);

/// Two of Discord's `Vec`s of commands as one. Discord frees with the system's `free`.
unsafe fn join(a: [u64; 3], b: [u64; 3]) -> [u64; 3] {
    let (na, nb) = (a[2] as usize, b[2] as usize);
    if nb == 0 { return a; }
    let all = unsafe { malloc((na + nb) * ELEMENT) } as *mut u8;
    if all.is_null() { return a; }
    unsafe {
        std::ptr::copy_nonoverlapping(a[1] as *const u8, all, na * ELEMENT);
        std::ptr::copy_nonoverlapping(b[1] as *const u8, all.add(na * ELEMENT), nb * ELEMENT);
        if a[0] != 0 { free(a[1] as *mut _); }
        if b[0] != 0 { free(b[1] as *mut _); }
    }
    [(na + nb) as u64, all as u64, (na + nb) as u64]
}

unsafe extern "C-unwind" fn list(closure: *const [u64; 10]) -> [u64; 3] {
    let was: List = unsafe { std::mem::transmute::<usize, List>(LIST_WAS.load(Ordering::Acquire) as usize) };
    // SAFETY: Discord's own closure; the call is its own.
    let mut ours = unsafe { closure.read() };
    let theirs = unsafe { was(closure) };
    // Only the whole built-in table is added to.
    if ours[0] != BASE.load(Ordering::Acquire) + TABLE { return theirs; }
    let records: Vec<[u64; 11]> = commands().iter().map(|c| *c.1.record).collect();
    if records.is_empty() { return theirs; }
    ours[0] = records.as_ptr() as u64;
    ours[1] = ours[0] + (records.len() * 0x58) as u64;
    // SAFETY: the same function over records laid out as the table's.
    unsafe { join(theirs, was(&ours)) }
}

/// Action 0: `text` is sent as the message.
fn send_text(text: &str) -> Option<Action> {
    let at = unsafe { malloc(text.len().max(1)) } as *mut u8;
    if at.is_null() { return None; }
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), at, text.len()) };
    let mut out = [0; 10];
    (out[0], out[2], out[3], out[4]) = (-2i64 as u64, text.len() as u64, at as u64, text.len() as u64);
    Some(out)
}

/// Action 10: nothing is sent and nothing happens. Its `String` is empty.
fn nothing() -> Action {
    let mut out = [0; 10];
    (out[0], out[1], out[3]) = (-2i64 as u64, 10, 1);
    out
}

unsafe extern "C-unwind" fn classify(a: u64, b: u64, text: *const u8, len: usize, e: u64, f: u64) -> Action {
    match std::panic::catch_unwind(|| run(text, len, false)).ok().flatten() {
        Some(Outcome::Send(s)) => if let Some(out) = send_text(&s) { return out },
        Some(_) => return nothing(),
        None => {}
    }
    let was: Classify = unsafe { std::mem::transmute::<usize, Classify>(CLASSIFY_WAS.load(Ordering::Acquire) as usize) };
    unsafe { was(a, b, text, len, e, f) }
}

unsafe extern "C-unwind" fn submit(pane: u64, b: u64, text: *const u8, len: usize, window: u64, app: u64) -> u32 {
    let outcome = std::panic::catch_unwind(|| run(text, len, true)).ok().flatten();
    // `app` is a Context here: the App is its first word.
    if crate::custom_commands::wants_dialog() { crate::tag_dialog::open(window, unsafe { *(app as *const u64) }, String::new()); }
    if let Some(outcome @ (Outcome::Reply(_) | Outcome::Request { .. } | Outcome::Petpet(_) | Outcome::None)) = outcome {
        // SAFETY: the arguments Discord's own submit has.
        if let Err(why) = unsafe { answer(outcome, pane, window, app) } { crate::log(&format!("commands: {why}")); }
        return 1;
    }
    let was: Submit = unsafe { std::mem::transmute::<usize, Submit>(SUBMIT_WAS.load(Ordering::Acquire) as usize) };
    unsafe { was(pane, b, text, len, window, app) }
}

/// Clears the box as Discord's submit does (+0x3c6f06c), then carries out `outcome`.
unsafe fn answer(outcome: Outcome, pane: u64, window: u64, app: u64) -> Result<(), &'static str> {
    let base = BASE.load(Ordering::Acquire);
    let at = |r: Range| (base + r.0) as usize;
    // SAFETY: Discord's functions by their hashes, called as its submit calls them.
    let inner = unsafe {
        let clear: unsafe extern "C-unwind" fn(u64) -> [u64; 16] = std::mem::transmute(at(CLEAR));
        let cleared = clear(*(app as *const u64));
        if cleared[0] != 0 {
            let done: unsafe extern "C-unwind" fn(u64, u64, u64) = std::mem::transmute(cleared[3] as usize);
            done(pane, window, app);
        }
        let session: unsafe extern "C-unwind" fn(u64) -> u64 = std::mem::transmute(at(SESSION));
        let client: unsafe extern "C-unwind" fn(u64) -> u64 = std::mem::transmute(at(CLIENT_REF));
        let client = client(session(app));
        let me = crate::gateway::me_of(client).ok_or("the window has no account")?;
        (*(client as *const u64), me)
    };
    let (inner, me) = inner;
    let channel = crate::question::pane_channel(pane).filter(|c| *c != 0).ok_or("the channel can't be read")?;
    match outcome {
        Outcome::Reply(text) => { clyde(me, channel, &text); Ok(()) }
        // SAFETY: the submit hook's own arguments.
        Outcome::Petpet(ask) => unsafe { crate::petpet::start(ask, me, channel, pane, window, app as *const [u64; 5]) },
        Outcome::Request { method, path, then, .. } => {
            // shortcut: requests go without a body; a plugin needing one needs Discord's serializer.
            // SAFETY: on the main thread, with the window's own client.
            unsafe { crate::friend_invites::send(inner, method, keep(&path), Box::new(move |body| {
                let status = if body.is_some() { 200 } else { 0 };
                if let Outcome::Reply(text) = (then.0)(status, body.as_deref().unwrap_or("")) { clyde(me, channel, &text); }
            })) }
        }
        _ => Ok(()),
    }.inspect_err(|_| clyde(me, channel, "That didn't work."))
}

/// A message from Clyde that only you see: applied to this computer's cache, never sent.
pub(crate) fn clyde_message(channel: u64, id: u64, iso: &str, text: &str) -> Value {
    json!({
        "id": id.to_string(), "channel_id": channel.to_string(), "type": 0, "flags": 64,
        "author": {"id": "1", "username": "Clyde", "discriminator": "0000", "avatar": "clyde", "bot": true},
        "content": text, "timestamp": iso, "edited_timestamp": null, "tts": false, "pinned": false,
        "mention_everyone": false, "mentions": [], "mention_roles": [], "attachments": [], "embeds": [],
    })
}

/// Milliseconds since 1970 as Discord writes a time.
pub(crate) fn iso(ms: u64) -> String {
    let (days, s) = ((ms / 86_400_000) as i64, ms / 1000 % 86_400);
    // Days to date (Howard Hinnant's `civil_from_days`).
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000+00:00", s / 3600, s / 60 % 60, s % 60)
}

pub(crate) fn clyde(me: u64, channel: u64, text: &str) {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let id = ms.saturating_sub(1_420_070_400_000) << 22;
    let message = clyde_message(channel, id, &iso(ms), text);
    if let Err(why) = crate::inject::enqueue(Some(me), "MESSAGE_CREATE", &message) { crate::log(&format!("commands: no reply shown: {why}")); }
}

/// Hooks the six functions, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = GUARDS.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    let base = m.text_base + slide;
    BASE.store(base, Ordering::Release);
    CONVERT_AT.store(base + CONVERT.0, Ordering::Release);
    let hooks: [(Range, usize, &AtomicU64); 6] = [
        (LIST, list as *const () as usize, &LIST_WAS),
        (CLASSIFY, classify as *const () as usize, &CLASSIFY_WAS),
        (SUBMIT, submit as *const () as usize, &SUBMIT_WAS),
        (LOOKUP, lookup as *const () as usize, &LOOKUP_WAS),
        (NAMED, named as *const () as usize, &NAMED_WAS),
        (IS_BUILT_IN, is_built_in as *const () as usize, &IS_BUILT_IN_WAS),
    ];
    for (r, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    // The list last: a listed command must be findable, and must not be sent as text.
    for (r, to, was) in hooks.into_iter().rev() {
        // SAFETY: the hash says this is the function `to` replaces, with its arguments.
        let hook = unsafe { vinny_hook::inline::install((base + r.0) as usize, to)? };
        was.store(hook.original as u64, Ordering::Release);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_with_spaces_and_the_option() {
        add(9001, 1, "zz friend", "d", &[]);
        add(9002, 2, "zz friend invite", "d", &[]);
        add(9003, 3, "zzshare", "d", &[Param { name: "message", description: "m", kind: ParamKind::Text, required: false }]);
        assert_eq!(parse("zz friend invite").map(|p| p.0), Some(2));
        assert_eq!(parse("zzshare hi there"), Some((3, r#"{"message":"hi there"}"#.into())));
        assert_eq!(parse("zzshare message: hi"), Some((3, r#"{"message":"hi"}"#.into())));
        let two = ["name", "message", "ephemeral"];
        assert_eq!(arguments("greet hello there", &two), json!({"name": "greet", "message": "hello there"}));
        assert_eq!(arguments("name: a b message: c: d ephemeral: true", &two), json!({"name": "a b", "message": "c: d", "ephemeral": "true"}));
        assert_eq!(arguments("hi message: yo", &two), json!({"name": "hi", "message": "yo"}));
        assert_eq!(arguments("ephemeral: true", &["ephemeral", "ephemeral"]), json!({"ephemeral": "true"}));
        assert_eq!(arguments("a b: 1", &["b", "a b"]), json!({"a b": "1"}));
        assert_eq!(arguments("a:b: 1", &["a", "a:b"]), json!({"a:b": "1"}));
        assert_eq!(parse("zzshared"), None);
        for h in [9001, 9002, 9003] { remove(h); }
        assert_eq!(parse("zzshare"), None);
    }

    #[test]
    fn each_command_has_an_id_of_its_own_and_the_lookup_answers_only_for_those() {
        add(9011, 1, "zzid one", "d", &[]);
        add(9012, 2, "zzid two", "d", &[]);
        let id = |h| commands().iter().find(|c| c.0 == h).unwrap().1.id;
        let (one, two) = (id(9011), id(9012));
        assert!(one >= FIRST_ID && two >= FIRST_ID && one != two);
        let find = |s: String| ours(s.as_ptr(), s.len());
        let record = find(format!("-{two}"));
        assert_eq!(unsafe { (*record)[10] }, FLAGS | u64::from(two) << 8);
        // /shrug's id, an application command's and junk go to Discord's own lookup.
        for other in ["-1", "1", "-", "-999", "123456789012345678", "-x"] { assert!(find(other.into()).is_null(), "{other}"); }
        {
            let all = commands();
            let named = |s| super::find(&all, s).map(|(c, rest)| (c.id, rest));
            assert_eq!(named("zzid two "), Some((two, " ")));
            assert_eq!(named("ZZid one hello"), Some((one, " hello")));
            assert_eq!(named("zzid one"), Some((one, "")));
            for other in ["zzid ones ", "zzid ", "shrug ", "", "zzid on\u{e9}"] { assert_eq!(named(other), None, "{other}"); }
        }
        remove(9011);
        remove(9012);
        assert!(find(format!("-{two}")).is_null());
        add(9012, 2, "zzid two", "d", &[]);
        assert_eq!(id(9012), two);
        remove(9012);
    }

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn the_hook_passes_on_what_it_was_given() {
        /// What Discord's lookup (arguments x0-x5) or converter (x0-x3) would get, through x8.
        extern "C" fn was(a: u64, b: u64, _: u64, _: u64, e: u64, f: u64) -> [u64; 4] { [a, b, e, f] }
        extern "C" fn convert(a: u64, record: *const [u64; 11], e: u64, f: u64) -> [u64; 4] { [a, unsafe { (*record)[10] }, e, f] }
        LOOKUP_WAS.store(was as *const () as u64, Ordering::Release);
        CONVERT_AT.store(convert as *const () as u64, Ordering::Release);
        add(9021, 1, "zzhook", "d", &[]);
        let id = commands().iter().find(|c| c.0 == 9021).unwrap().1.id;
        let call: extern "C" fn(u64, u64, *const u8, usize, u64, u64) -> [u64; 4] = unsafe { std::mem::transmute(lookup as *const ()) };
        let (theirs, mine) = ("-1", format!("-{id}"));
        assert_eq!(call(10, 11, theirs.as_ptr(), theirs.len(), 14, 15), [10, 11, 14, 15]);
        assert_eq!(call(10, 11, mine.as_ptr(), mine.len(), 14, 15), [10, FLAGS | u64::from(id) << 8, 14, 15]);
        remove(9021);
    }

    #[test]
    fn actions_and_messages() {
        let out = send_text("ab").unwrap();
        assert_eq!((out[0], out[1], out[2], out[4]), (-2i64 as u64, 0, 2, 2));
        unsafe { free(out[3] as *mut _) };
        assert_eq!(nothing()[1], 10);
        assert_eq!(iso(1_797_638_400_123), "2026-12-19T00:00:00.000+00:00");
        assert_eq!(clyde_message(5, 6, "t", "x")["flags"], 64);
    }

    #[test]
    #[ignore = "needs the frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let file = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
    }
}
