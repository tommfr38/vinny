//! Rich Presence from inside: Vinny connects to the local socket its own Discord
//! serves for games (`$TMPDIR/discord-ipc-N`, the one whose other end is this
//! process) and sets the status the way a game would. Measured on stable
//! 687742: it takes the activity's own "name", image links and buttons.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

const COUNT_4: u32 = 0x5280_0084; // mov w4, #4
const COUNT_6: u32 = 0x5280_00c4; // mov w4, #6

/// Where the count is (0 until found), and whether it says 6 now.
static COUNT_AT: AtomicUsize = AtomicUsize::new(0);
static ALLOWED: AtomicBool = AtomicBool::new(false);
/// What CustomRPC wants: Streaming allowed while it runs, Discord's own
/// check otherwise. A switched-off plugin leaves Discord as it was.
static WANTED: AtomicBool = AtomicBool::new(false);
static SWITCHING: Mutex<()> = Mutex::new(());

/// Lets Discord's Rich Presence check take Streaming (type 1) while CustomRPC
/// runs, and puts Discord's own check back when it stops. Called by the vinny
/// thread whenever plugins may have changed; does nothing if nothing did.
pub fn streaming(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
    let _one = SWITCHING.lock().unwrap_or_else(|e| e.into_inner());
    let at = COUNT_AT.load(Ordering::Relaxed);
    if at == 0 || ALLOWED.load(Ordering::Relaxed) == on { return; }
    let (from, to) = if on { (COUNT_4, COUNT_6) } else { (COUNT_6, COUNT_4) };
    match unsafe { vinny_hook::inline::patch_word(at, from, to) } {
        Ok(()) => {
            ALLOWED.store(on, Ordering::Relaxed);
            crate::log(if on { "rpc: Streaming allowed (CustomRPC is on)" } else { "rpc: Discord's own activity check is back (CustomRPC is off)" });
        }
        Err(e) => {
            // Never guess around a changed instruction: stop switching (D20).
            COUNT_AT.store(0, Ordering::Relaxed);
            crate::log(&format!("rpc: Streaming switch stopped: {e}"));
        }
    }
}

/// Finds Discord's Rich Presence type check, without changing it; [`streaming`]
/// changes it while CustomRPC runs.
///
/// The check (in the function that also says "secrets cannot match the party
/// id") is `one_of("type", &[0, 2, 3, 5])`: a table and a count of 4 loaded
/// just before the call. The words after the table are 0 and 1 (the next
/// field's own list), so a count of 6 adds 1 and changes nothing else.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    COUNT_AT.store((find_count(m)? + slide) as usize, Ordering::Relaxed);
    // CustomRPC may have started before Discord's code was found.
    streaming(WANTED.load(Ordering::Relaxed));
    Ok(())
}

/// The address (unslid) of the instruction that sets the type list's count.
fn find_count(m: &vinny_hook::macho::MachO) -> Result<u64, String> {
    let refs = vinny_hook::locate::Refs::build(m);
    let fns = refs.functions_using(m, b"secrets cannot match the party id");
    let [check] = fns[..] else { return Err(format!("{} activity checks", fns.len())) };
    let end = m.functions.get(m.functions.partition_point(|&x| x <= check)).copied().ok_or("no end")?;
    let at = |a: u64, len: usize| -> Option<&[u8]> {
        let o = a.checked_sub(m.text_base)? as usize;
        m.data.get(o..o + len)
    };
    let words: Vec<u32> = at(check, (end - check) as usize).ok_or("out of range")?
        .chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
    let is_types = |table: u64| at(table, 48).is_some_and(|b| {
        b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).eq([0, 2, 3, 5, 0, 1])
    });
    let [count] = type_counts(&words, check, is_types)[..] else {
        return Err("no [0, 2, 3, 5] type list in the activity check".into());
    };
    Ok(check + count as u64 * 4)
}

/// Where in `words` (the check's code, which starts at `start`) the count of
/// the type list is set: `adrp x3` / `add x3, x3` with a table that `is_types`,
/// then `mov w2, #4` ("type") / `mov w4, #4`. Between the two pairs the compiler
/// puts the other arguments, in place (2.0.101652) or in a call (687742).
fn type_counts(words: &[u32], start: u64, is_types: impl Fn(u64) -> bool) -> Vec<usize> {
    const TYPE_LEN: u32 = 0x5280_0082; // mov w2, #4
    let mut out = Vec::new();
    for (i, pair) in words.windows(2).enumerate() {
        let (adrp, add) = (pair[0], pair[1]);
        if adrp & 0x9f00_001f != 0x9000_0003 || add & 0xffc0_03ff != 0x9100_0063 { continue; }
        let imm = (((adrp >> 29) & 3) | (((adrp >> 5) & 0x7ffff) << 2)) as i64;
        let page = (start + i as u64 * 4) & !0xfff;
        let table = (page as i64 + (((imm << 43) >> 43) << 12)) as u64 + ((add >> 10) & 0xfff) as u64;
        if !is_types(table) { continue; }
        out.extend((i + 2..i + 6).find(|&j| words.get(j..j + 2) == Some(&[TYPE_LEN, COUNT_4])).map(|j| j + 1));
    }
    out
}

/// Whose status it is. Each has a connection of its own: Discord keeps one activity per
/// connection (`"rpc:<connection>"`), so both show at once, as two games' would.
#[derive(Clone, Copy)]
pub enum Whose { CustomRpc, Music }

static TX: [OnceLock<Mutex<Sender<Option<Value>>>>; 2] = [OnceLock::new(), OnceLock::new()];

/// Shows `activity` (with "application_id") as the status, or clears it.
pub fn set(whose: Whose, activity: Option<Value>) {
    let tx = TX[whose as usize].get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("vinny-rpc".into()).spawn(move || run(rx));
        Mutex::new(tx)
    });
    if let Ok(tx) = tx.lock() { let _ = tx.send(activity); }
}

struct Conn { app: String, stream: UnixStream, account: Option<u64> }

/// Whether the account on screen is another one than `account`, the connection's. One not known
/// yet is taken over.
fn switched(account: &mut Option<u64>, now: Option<u64>) -> bool {
    now.is_some_and(|now| *account.get_or_insert(now) != now)
}

fn run(rx: std::sync::mpsc::Receiver<Option<Value>>) {
    let (mut wanted, mut conn, mut pending): (Option<Value>, Option<Conn>, bool) = (None, None, false);
    loop {
        // A shown status is looked after more often: you may switch accounts.
        let wait = Duration::from_secs(if pending || conn.is_some() { 5 } else { 30 });
        match rx.recv_timeout(wait) {
            Ok(a) => { wanted = a; pending = true; }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Only the latest matters: wait until changes stop for a moment (typing
        // in a setting changes it on every key; Discord limits status updates).
        if pending {
            loop {
                match rx.recv_timeout(Duration::from_millis(800)) {
                    Ok(a) => wanted = a,
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        }
        // Discord closing the socket ends the status: set it again.
        if wanted.is_some() && conn.as_ref().is_some_and(|c| closed(&c.stream)) {
            crate::log("rpc: Discord closed the connection; setting the status again");
            conn = None;
            pending = true;
        }
        // Discord shows nothing for the account you switched to from a connection made before.
        if wanted.is_some() && conn.as_mut().is_some_and(|c| switched(&mut c.account, crate::gateway::screen_account())) {
            crate::log("rpc: another account; setting the status again");
            conn = None;
            pending = true;
        }
        if pending { pending = !apply(&mut conn, &wanted); }
    }
}

/// Sends the wanted status. False to try again later.
fn apply(conn: &mut Option<Conn>, wanted: &Option<Value>) -> bool {
    let Some(activity) = wanted else {
        // Closing the connection is what clears a game's status.
        if conn.take().is_some() { crate::log("rpc: status cleared"); }
        return true;
    };
    let app = activity["application_id"].as_str().unwrap_or("").to_string();
    if conn.as_ref().is_some_and(|c| c.app != app) { *conn = None; }
    if conn.is_none() {
        match connect(&app) {
            Ok(c) => *conn = Some(c),
            Err(Retry::Later(why)) => { crate::log(&format!("rpc: {why}; trying again")); return false; }
            Err(Retry::Never(why)) => { crate::log(&format!("rpc: {why}")); return true; }
        }
    }
    let Some(c) = conn.as_mut() else { return false };
    let mut shown = activity.clone();
    if let Some(o) = shown.as_object_mut() { o.remove("application_id"); }
    let request = json!({ "cmd": "SET_ACTIVITY", "args": { "pid": std::process::id(), "activity": shown }, "nonce": "vinny" });
    match send(&mut c.stream, 1, &request).and_then(|_| receive(&mut c.stream)) {
        Ok(reply) if reply["evt"] == "ERROR" => {
            crate::log(&format!("rpc: Discord refused the status: {}", reply["data"]["message"].as_str().unwrap_or("no reason given")));
            true
        }
        Ok(_) => { crate::log(&format!("rpc: status set ({})", kind(activity["type"].as_u64().unwrap_or(0)))); true }
        Err(e) => { crate::log(&format!("rpc: {e}; trying again")); *conn = None; false }
    }
}

fn kind(t: u64) -> &'static str {
    match t { 1 => "Streaming", 2 => "Listening", 3 => "Watching", 5 => "Competing", _ => "Playing" }
}

enum Retry { Later(String), Never(String) }

/// Opens this Discord's own socket and says hello as `app`.
fn connect(app: &str) -> Result<Conn, Retry> {
    let dir = temp_dir().ok_or(Retry::Later("no temporary folder".into()))?;
    let me = std::process::id() as i32;
    for i in 0..10 {
        let Ok(mut stream) = UnixStream::connect(dir.join(format!("discord-ipc-{i}"))) else { continue };
        if peer_pid(&stream) != Some(me) { continue; }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let hello = json!({ "v": 1, "client_id": app });
        let reply = send(&mut stream, 0, &hello).and_then(|_| receive(&mut stream)).map_err(|e| Retry::Later(e))?;
        if reply["evt"] != "READY" {
            let why = reply["message"].as_str().or(reply["data"]["message"].as_str()).unwrap_or("no reason given").to_string();
            return Err(Retry::Never(format!("Discord didn't take the Application ID: {why}")));
        }
        crate::log(&format!("rpc: connected to Discord (discord-ipc-{i})"));
        return Ok(Conn { app: app.to_string(), stream, account: crate::gateway::screen_account() });
    }
    Err(Retry::Later("Discord's Rich Presence socket isn't open yet".into()))
}

fn send(stream: &mut UnixStream, op: u32, body: &Value) -> Result<(), String> {
    let b = body.to_string().into_bytes();
    let mut frame = Vec::with_capacity(8 + b.len());
    frame.extend_from_slice(&op.to_le_bytes());
    frame.extend_from_slice(&(b.len() as u32).to_le_bytes());
    frame.extend_from_slice(&b);
    stream.write_all(&frame).map_err(|e| format!("couldn't write to Discord: {e}"))
}

fn receive(stream: &mut UnixStream) -> Result<Value, String> {
    let mut head = [0u8; 8];
    stream.read_exact(&mut head).map_err(|e| format!("no answer from Discord: {e}"))?;
    let n = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
    if n > 1 << 20 { return Err("answer too big".into()); }
    let mut body = vec![0u8; n];
    stream.read_exact(&mut body).map_err(|e| format!("no answer from Discord: {e}"))?;
    serde_json::from_slice(&body).map_err(|e| format!("answer isn't JSON: {e}"))
}

/// Whether the other end has gone: a peek that doesn't wait finds end of file.
fn closed(stream: &UnixStream) -> bool {
    const MSG_PEEK: i32 = 0x2;
    const MSG_DONTWAIT: i32 = 0x80;
    let mut b = [0u8; 1];
    unsafe { recv(stream.as_raw_fd(), b.as_mut_ptr() as *mut _, 1, MSG_PEEK | MSG_DONTWAIT) == 0 }
}

unsafe extern "C" {
    fn getsockopt(fd: i32, level: i32, name: i32, value: *mut std::ffi::c_void, len: *mut u32) -> i32;
    fn confstr(name: i32, buf: *mut u8, len: usize) -> usize;
    fn recv(fd: i32, buf: *mut std::ffi::c_void, len: usize, flags: i32) -> isize;
}

/// The process at the other end of a local socket (macOS `LOCAL_PEERPID`).
fn peer_pid(stream: &UnixStream) -> Option<i32> {
    const SOL_LOCAL: i32 = 0;
    const LOCAL_PEERPID: i32 = 2;
    let (mut pid, mut len) = (0i32, 4u32);
    let r = unsafe { getsockopt(stream.as_raw_fd(), SOL_LOCAL, LOCAL_PEERPID, &mut pid as *mut i32 as *mut _, &mut len) };
    (r == 0).then_some(pid)
}

/// Where Discord makes its sockets: `$TMPDIR`, else the user's temporary folder.
fn temp_dir() -> Option<PathBuf> {
    if let Some(t) = std::env::var_os("TMPDIR").filter(|t| !t.is_empty()) { return Some(PathBuf::from(t)); }
    const DARWIN_USER_TEMP_DIR: i32 = 65537;
    let mut buf = [0u8; 1024];
    let n = unsafe { confstr(DARWIN_USER_TEMP_DIR, buf.as_mut_ptr(), buf.len()) };
    (n > 1 && n <= buf.len()).then(|| PathBuf::from(String::from_utf8_lossy(&buf[..n - 1]).into_owned()))
}

#[repr(C)]
struct Tm { sec: i32, min: i32, hour: i32, mday: i32, mon: i32, year: i32, wday: i32, yday: i32, isdst: i32, gmtoff: i64, zone: *const u8 }

unsafe extern "C" { fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm; }

/// Local time minus UTC at `at_s` (seconds since 1970), in seconds: summer time
/// counts as it is at that moment.
pub fn local_offset_s(at_s: i64) -> Option<i64> {
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    if unsafe { localtime_r(&at_s, &mut tm) }.is_null() { return None; }
    Some(tm.gmtoff)
}

/// Local time minus UTC now, in milliseconds.
pub fn local_offset_ms() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    local_offset_s(now).unwrap_or(0) * 1000
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 0x10d9a4130;
    const TABLE: u64 = 0x113600af0;
    const CALL: u32 = 0x9400_08ac;
    /// `adrp x3` / `add x3, x3` for TABLE from START, as 2.0.101652 has them.
    fn load() -> [u32; 2] {
        let pages = ((TABLE >> 12) - (START >> 12)) as u32;
        [0x9000_0003 | (pages & 3) << 29 | (pages >> 2) << 5, 0x9100_0063 | 0xaf0 << 10]
    }
    const TYPE: u32 = 0x5280_0082;

    #[test]
    fn another_account_needs_a_new_connection() {
        let mut account = None;
        assert!(!super::switched(&mut account, None) && !super::switched(&mut account, Some(1)) && !super::switched(&mut account, Some(1)));
        assert!(!super::switched(&mut account, None), "not known for a moment");
        assert!(super::switched(&mut account, Some(2)));
    }

    #[test]
    fn the_count_is_found_in_both_shapes() {
        let [adrp, add] = load();
        // 687742: the other arguments are set in a call.
        assert_eq!(type_counts(&[adrp, add, CALL, TYPE, COUNT_4, CALL], START, |t| t == TABLE), [4]);
        // 2.0.101652: they are set in place (add x8, sp, .. / add x0, sp, ..).
        assert_eq!(type_counts(&[adrp, add, 0x9106_83e8, 0x9100_a3e0, TYPE, COUNT_4, CALL], START, |t| t == TABLE), [5]);
    }

    #[test]
    fn anything_else_is_left_alone() {
        let [adrp, add] = load();
        // Another table, another count, the pair too far away, cut off.
        assert!(type_counts(&[adrp, add, CALL, TYPE, COUNT_4], START, |_| false).is_empty());
        assert!(type_counts(&[adrp, add, CALL, TYPE, COUNT_6], START, |t| t == TABLE).is_empty());
        assert!(type_counts(&[adrp, add, CALL, CALL, CALL, CALL, TYPE, COUNT_4], START, |t| t == TABLE).is_empty());
        assert!(type_counts(&[adrp, add, CALL, TYPE], START, |t| t == TABLE).is_empty());
    }

    /// `cargo test -- --ignored the_frozen_build`, on a Mac with Vinny's kept
    /// copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn the_frozen_build_has_its_type_list() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(find_count(&m).map(|a| a - m.text_base), Ok(0xe62a074));
    }
}
