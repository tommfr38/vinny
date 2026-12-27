//! ReplyTimestamp: "[time]" after the name in a reply's preview (`show_name.rs` draws it).
//!
//! Which message a reply answers comes from Discord's cache. A draw may not take the cache's
//! lock, so a thread of Vinny's asks and the row is drawn again. The time is in the message's id.
//!
//! The text is Discord's own (stable 2.0.102170, crate `intl`), so it follows Discord's language
//! and 12/24 hour: the time alone on the reply's own day, else Discord's calendar form
//! ("Yesterday at ...", then the date), as Vencord's `LT` and `calendarFormat`.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};

const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
const MOST: usize = 4096;

static ON: AtomicBool = AtomicBool::new(false);

/// The plugin starts or stops. Any thread.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on { return; }
    if let Some(app) = crate::message_row::any_app() { crate::window_refresh::soon(app); }
}

pub fn on() -> bool { ON.load(Ordering::Relaxed) }

/// A reply's id to the id it answers; `None`: asked, not known.
static KNOWN: Mutex<Option<HashMap<u64, Option<u64>>>> = Mutex::new(None);

fn known<R>(with: impl FnOnce(&mut HashMap<u64, Option<u64>>) -> R) -> R { with(KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new)) }

/// The text for the preview of the reply `message`, if it is known by now.
pub fn text(message: u64) -> Option<String> {
    if !on() || message == 0 { return None; }
    let (found, ask) = known(|k| {
        if let Some(found) = k.get(&message) { return (*found, false); }
        if k.len() >= MOST { k.clear(); }
        k.insert(message, None);
        (None, true)
    });
    if ask { send(message); }
    let (then, reply) = (seconds(found?), seconds(message));
    let (then_at, reply_at, now) = (parts(then)?, parts(reply)?, now());
    let written = discords(then, then_at.2, (then_at.0, then_at.1) == (reply_at.0, reply_at.1), now, parts(now)?.2)?;
    Some(format!("[{written}]"))
}

type Range = (u64, u64, u64);

/// (out `SmolStr`): the language Discord is in. It keeps it per thread.
const LANGUAGE: Range = (0xa19ca78, 0xa19cb5c, 0x89f1c5a4431aa8fa);
/// (&SmolStr) -> &str.
const AS_STR: Range = (0xab87f04, 0xab87f40, 0x3358b26630209de8);
/// (&Arc): frees a language name after its last count went.
const NAME_GONE: Range = (0x4995a90, 0x4995ac0, 0xae0d7c14bea5834d);
/// (language) -> its data; the pattern of a time alone ("LT") is a `&str` at `+0x7e8` [V: the
/// calendar form fills its `{time}` with it].
const DATA: Range = (0xea09564, 0xea095e4, 0x6865872c9593ff8e);
/// (out `String`, language, pattern, seconds, offset from UTC, 0).
const PATTERN: Range = (0xea16514, 0xea1659c, 0x907d2472ecfc09d5);
/// (out `String`, language, seconds, offset, now, now's offset): the calendar form.
const CALENDAR: Range = (0xea161b4, 0xea164fc, 0xcdfbccfb3fd2d9b3);
const GUARDED: [Range; 6] = [LANGUAGE, AS_STR, NAME_GONE, DATA, PATTERN, CALENDAR];

static AT: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = GUARDED.iter().find(|r| crate::settings_menu::section_hash(m, **r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    for (to, r) in AT.iter().zip(GUARDED) { to.store(m.text_base + slide + r.0, Ordering::Relaxed); }
    Ok(())
}

/// `then` as Discord writes it. Only in a draw (the UI thread).
fn discords(then: i64, offset: i64, time_alone: bool, now: i64, now_offset: i64) -> Option<String> {
    let [language, as_str, gone, data, pattern, calendar] = [0, 1, 2, 3, 4, 5].map(|i| AT[i].load(Ordering::Relaxed) as usize);
    if calendar == 0 { return None; }
    // SAFETY: the functions `install` checked, called as Discord's own wrappers of them call
    // them. The name is a `SmolStr` (24 bytes), with a count to give back from tag 0x19 on.
    unsafe {
        use std::mem::transmute;
        // A result over 16 bytes comes back through x8, as these functions write it.
        let name = transmute::<usize, unsafe extern "C-unwind" fn() -> [u64; 3]>(language)();
        let [at, len]: [u64; 2] = transmute::<usize, unsafe extern "C-unwind" fn(*const [u64; 3]) -> [u64; 2]>(as_str)(&name);
        let out = if time_alone {
            let locale = transmute::<usize, unsafe extern "C-unwind" fn(u64, u64) -> *const u64>(data)(at, len);
            let (p, n) = (*locale.byte_add(0x7e8), *locale.byte_add(0x7f0));
            transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64, u64, i64, i64, u64) -> [u64; 3]>(pattern)(at, len, p, n, then, offset, 0)
        } else {
            transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, i64, i64, i64, i64) -> [u64; 3]>(calendar)(at, len, then, offset, now, now_offset)
        };
        if name[0] as u8 >= 0x19 {
            let count = name[1] as *const AtomicU64;
            if (*count).fetch_sub(1, Ordering::Release) == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                transmute::<usize, unsafe extern "C-unwind" fn(*const u64)>(gone)(&name[1]);
            }
        }
        Some(crate::name_facts::taken(out)).filter(|t| !t.is_empty())
    }
}

fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }

fn send(message: u64) {
    static THREAD: OnceLock<Option<Mutex<mpsc::Sender<u64>>>> = OnceLock::new();
    let to = THREAD.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("vinny-replies".into()).spawn(move || answer(rx)).ok().map(|_| Mutex::new(tx))
    });
    if let Some(tx) = to { let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(message); }
}

fn answer(questions: mpsc::Receiver<u64>) {
    /// The channel the last message was found in.
    static NEAR: AtomicU64 = AtomicU64::new(0);
    for message in questions {
        let found = catch_unwind(AssertUnwindSafe(|| {
            let near = NEAR.load(Ordering::Relaxed);
            crate::forget::with_client(crate::gateway::screen_account().unwrap_or(0), near, |client| {
                let (channel, json) = crate::cached_messages::message(client as u64, near, true, message)?;
                NEAR.store(channel, Ordering::Relaxed);
                referenced(&json)
            })?
        })).ok().flatten();
        match found {
            Some(id) => {
                known(|k| k.insert(message, Some(id)));
                crate::message_row::redraw_soon(message);
            }
            // Asked again at a later draw.
            None => { known(|k| k.remove(&message)); }
        }
    }
}

fn referenced(json: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(json).ok()?["message_reference"]["message_id"].as_str()?.parse().ok()
}

fn seconds(id: u64) -> i64 { (((id >> 22) + DISCORD_EPOCH_MS) / 1000) as i64 }

/// `(year, day of the year, offset from UTC in seconds)`, local.
fn parts(at: i64) -> Option<(i32, i32, i64)> {
    #[repr(C)]
    struct Tm { sec: i32, min: i32, hour: i32, mday: i32, mon: i32, year: i32, wday: i32, yday: i32, isdst: i32, gmtoff: i64, zone: *const u8 }
    unsafe extern "C" { fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm; }
    // SAFETY: a plain struct, filled by the system.
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    if unsafe { localtime_r(&at, &mut tm) }.is_null() { return None; }
    Some((tm.year + 1900, tm.yday, tm.gmtoff))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_in_the_id() {
        assert_eq!(seconds(175928847299117063), 1_462_015_105);
        assert_eq!(referenced(r#"{"message_reference":{"message_id":"7"}}"#), Some(7));
        assert_eq!(referenced("{}"), None);
        assert_eq!(parts(1_462_015_105).map(|p| p.0), Some(2016));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in GUARDED { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
    }
}
