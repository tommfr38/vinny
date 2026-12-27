//! ReplyTimestamp: "[time]" after the name in a reply's preview (`show_name.rs` draws it).
//!
//! Which message a reply answers comes from Discord's cache. A draw may not take the cache's
//! lock, so a thread of Vinny's asks and the row is drawn again. The time is in the message's id.
//!
//! shortcut: the time is written as Discord writes it in English, whatever its language.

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
    let answered = found?;
    Some(format!("[{}]", written(seconds(answered), seconds(message))?))
}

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

/// `(year, day of the year, hour, minute, month, day of the month)`, local.
type Parts = (i32, i32, i32, i32, i32, i32);

fn parts(at: i64) -> Option<Parts> {
    #[repr(C)]
    struct Tm { sec: i32, min: i32, hour: i32, mday: i32, mon: i32, year: i32, wday: i32, yday: i32, isdst: i32, gmtoff: i64, zone: *const u8 }
    unsafe extern "C" { fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm; }
    // SAFETY: a plain struct, filled by the system.
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    if unsafe { localtime_r(&at, &mut tm) }.is_null() { return None; }
    Some((tm.year + 1900, tm.yday, tm.hour, tm.min, tm.mon + 1, tm.mday))
}

/// Vencord's choice: only the time on the reply's own day, else the date too (`today` is the
/// reply's day: a message answers one of the same day or an older one).
fn written_from(then: Parts, today: Parts) -> String {
    let (year, day, hour, minute, month, date) = then;
    let time = format!("{}:{minute:02} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" });
    if (year, day) == (today.0, today.1) { time } else { format!("{month:02}/{date:02}/{year} {time}") }
}

fn written(then: i64, reply: i64) -> Option<String> { Some(written_from(parts(then)?, parts(reply)?)) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_alone_only_on_the_same_day() {
        let today = (2026, 360, 15, 0, 12, 27);
        assert_eq!(written_from((2026, 360, 0, 5, 12, 27), today), "12:05 AM");
        assert_eq!(written_from((2026, 360, 13, 40, 12, 27), today), "1:40 PM");
        assert_eq!(written_from((2026, 359, 12, 0, 12, 26), today), "12/26/2026 12:00 PM");
        assert_eq!(seconds(175928847299117063), 1_462_015_105);
        assert_eq!(referenced(r#"{"message_reference":{"message_id":"7"}}"#), Some(7));
        assert_eq!(referenced("{}"), None);
    }
}
