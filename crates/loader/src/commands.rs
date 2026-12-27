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
//!
//! D15: no text, name or id is logged.

// Arrays stand for Discord's structs returned through x8 and passed by pointer.
#![allow(improper_ctypes_definitions)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use serde_json::{json, Value};
use vinny::core::{Outcome, Param};

type Range = (u64, u64, u64);

const LIST: Range = (0xdee2a00, 0xdee2bbc, 0xcb96a71285041bca);
const CLASSIFY: Range = (0xe0cd858, 0xe0cdc4c, 0x3187e3f487209742);
const SUBMIT: Range = (0x3c6ed94, 0x3c6f410, 0xb51bd7d8dceb8a9f);
/// `(app) -> the window's session`, `(session) -> &Client`, `(app's entity) -> what clears the box`.
const SESSION: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
const CLEAR: Range = (0x3acef88, 0x3acefbc, 0x7f60cd4492935005);
const GUARDS: [Range; 6] = [LIST, CLASSIFY, SUBMIT, SESSION, CLIENT_REF, CLEAR];
/// The built-in table (17 records of 0x58 bytes).
const TABLE: u64 = 0x1a8086b8;
/// `/shrug`'s flags: no permissions, a plain text command.
const FLAGS: u64 = 0x101;
/// An option that is a string: optional.
const OPTIONAL_STRING: u64 = 0x3_0000_0000;
const ELEMENT: usize = 0xa0;

struct Command { tag: u32, name: &'static str, params: Vec<&'static str>, record: [u64; 11] }
static COMMANDS: Mutex<Vec<(u32, Command)>> = Mutex::new(Vec::new());
static BASE: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" {
    pub(crate) fn malloc(size: usize) -> *mut std::ffi::c_void;
    pub(crate) fn free(at: *mut std::ffi::c_void);
}

fn commands() -> MutexGuard<'static, Vec<(u32, Command)>> { COMMANDS.lock().unwrap_or_else(|e| e.into_inner()) }

/// A string Discord may keep for as long as it runs: each is leaked once.
fn keep(s: &str) -> &'static str {
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = kept.iter().find(|k| **k == s) { return found; }
    let new: &'static str = Box::leak(s.into());
    kept.push(new);
    new
}

fn record(name: &'static str, description: &'static str, params: &[(&'static str, &'static str, bool)]) -> [u64; 11] {
    let text = |s: &str| [s.as_ptr() as u64, s.len() as u64];
    let options: Vec<[u64; 11]> = params.iter().map(|(n, d, required)| {
        let ([np, nl], [dp, dl]) = (text(n), text(d));
        [0, 0, 0, 0, np, nl, dp, dl, dp, dl, OPTIONAL_STRING | if *required { 0x101 } else { 0 }]
    }).collect();
    let count = options.len() as u64;
    let options = if count == 0 { 8 } else { Box::leak(options.into_boxed_slice()).as_ptr() as u64 };
    let ([np, nl], [dp, dl]) = (text(name), text(description));
    // No translation has the description as its key, so Discord shows the description itself.
    [0, 0, np, nl, dp, dl, dp, dl, options, count, FLAGS]
}

/// Adds the command of `handle`; the plugins' runtime knows it by `tag`.
pub fn add(handle: u32, tag: u32, name: &str, description: &str, params: &[Param]) {
    let (name, description) = (keep(name), keep(description));
    let params: Vec<_> = params.iter().map(|p| (keep(p.name), keep(p.description), p.required)).collect();
    let command = Command { tag, name, params: params.iter().map(|p| p.0).collect(), record: record(name, description, &params) };
    commands().push((handle, command));
}

pub fn remove(handle: u32) { commands().retain(|(h, _)| *h != handle); }

/// The command `text` (without its "/") names, the longest name first, and its arguments as
/// JSON: what follows goes to the first option.
fn parse(text: &str) -> Option<(u32, String)> {
    let all = commands();
    let (command, rest) = all.iter().map(|c| &c.1)
        .filter_map(|c| text.strip_prefix(c.name).filter(|r| r.is_empty() || r.starts_with(char::is_whitespace)).map(|r| (c, r.trim())))
        .max_by_key(|(c, _)| c.name.len())?;
    let mut args = json!({});
    if let Some(first) = command.params.first() {
        let rest = rest.strip_prefix(first).and_then(|r| r.strip_prefix(':')).map_or(rest, str::trim);
        if !rest.is_empty() { args[*first] = Value::from(rest); }
    }
    Some((command.tag, args.to_string()))
}

fn run(text: *const u8, len: usize) -> Option<Outcome> {
    if len == 0 || len > 8000 || commands().is_empty() { return None; }
    // SAFETY: the composer's text, as Discord hands it to its own function.
    let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(text, len) }).ok()?;
    let (tag, args) = parse(text.trim_end())?;
    crate::native::command_run(tag, args)
}

type List = unsafe extern "C-unwind" fn(*const [u64; 10]) -> [u64; 3];
type Classify = unsafe extern "C-unwind" fn(u64, u64, *const u8, usize, u64, u64) -> [u64; 12];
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
    let records: Vec<[u64; 11]> = commands().iter().map(|c| c.1.record).collect();
    if records.is_empty() { return theirs; }
    ours[0] = records.as_ptr() as u64;
    ours[1] = ours[0] + (records.len() * 0x58) as u64;
    // SAFETY: the same function over records laid out as the table's.
    unsafe { join(theirs, was(&ours)) }
}

/// Action 0: `text` is sent as the message.
fn send_text(text: &str) -> Option<[u64; 12]> {
    let at = unsafe { malloc(text.len().max(1)) } as *mut u8;
    if at.is_null() { return None; }
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), at, text.len()) };
    let mut out = [0u64; 12];
    (out[0], out[2], out[3], out[4]) = (-2i64 as u64, text.len() as u64, at as u64, text.len() as u64);
    Some(out)
}

/// Action 10: nothing is sent and nothing happens. Its `String` is empty.
fn nothing() -> [u64; 12] {
    let mut out = [0u64; 12];
    (out[0], out[1], out[3]) = (-2i64 as u64, 10, 1);
    out
}

unsafe extern "C-unwind" fn classify(a: u64, b: u64, text: *const u8, len: usize, e: u64, f: u64) -> [u64; 12] {
    match std::panic::catch_unwind(|| run(text, len)).ok().flatten() {
        Some(Outcome::Send(s)) => if let Some(out) = send_text(&s) { return out },
        Some(_) => return nothing(),
        None => {}
    }
    let was: Classify = unsafe { std::mem::transmute::<usize, Classify>(CLASSIFY_WAS.load(Ordering::Acquire) as usize) };
    unsafe { was(a, b, text, len, e, f) }
}

unsafe extern "C-unwind" fn submit(pane: u64, b: u64, text: *const u8, len: usize, window: u64, app: u64) -> u32 {
    let outcome = std::panic::catch_unwind(|| run(text, len)).ok().flatten();
    if let Some(outcome @ (Outcome::Reply(_) | Outcome::Request { .. } | Outcome::None)) = outcome {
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
fn clyde_message(channel: u64, id: u64, iso: &str, text: &str) -> Value {
    json!({
        "id": id.to_string(), "channel_id": channel.to_string(), "type": 0, "flags": 64,
        "author": {"id": "1", "username": "Clyde", "discriminator": "0000", "avatar": "clyde", "bot": true},
        "content": text, "timestamp": iso, "edited_timestamp": null, "tts": false, "pinned": false,
        "mention_everyone": false, "mentions": [], "mention_roles": [], "attachments": [], "embeds": [],
    })
}

/// Milliseconds since 1970 as Discord writes a time.
fn iso(ms: u64) -> String {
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

fn clyde(me: u64, channel: u64, text: &str) {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let id = ms.saturating_sub(1_420_070_400_000) << 22;
    let message = clyde_message(channel, id, &iso(ms), text);
    if let Err(why) = crate::inject::enqueue(Some(me), "MESSAGE_CREATE", &message) { crate::log(&format!("commands: no reply shown: {why}")); }
}

/// Hooks the three functions, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = GUARDS.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    let base = m.text_base + slide;
    BASE.store(base, Ordering::Release);
    let hooks: [(Range, usize, &AtomicU64); 3] = [
        (LIST, list as *const () as usize, &LIST_WAS),
        (CLASSIFY, classify as *const () as usize, &CLASSIFY_WAS),
        (SUBMIT, submit as *const () as usize, &SUBMIT_WAS),
    ];
    for (r, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    // Submit and classify before the list: a listed command must not be sent as text.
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
    use vinny::core::ParamKind;

    #[test]
    fn parses_names_with_spaces_and_the_option() {
        add(9001, 1, "zz friend", "d", &[]);
        add(9002, 2, "zz friend invite", "d", &[]);
        add(9003, 3, "zzshare", "d", &[Param { name: "message", description: "m", kind: ParamKind::Text, required: false }]);
        assert_eq!(parse("zz friend invite").map(|p| p.0), Some(2));
        assert_eq!(parse("zzshare hi there"), Some((3, r#"{"message":"hi there"}"#.into())));
        assert_eq!(parse("zzshare message: hi"), Some((3, r#"{"message":"hi"}"#.into())));
        assert_eq!(parse("zzshared"), None);
        for h in [9001, 9002, 9003] { remove(h); }
        assert_eq!(parse("zzshare"), None);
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
