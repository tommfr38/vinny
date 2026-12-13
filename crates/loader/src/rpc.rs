//! Rich Presence from inside: Vinny connects to the local socket its own Discord
//! serves for games (`$TMPDIR/discord-ipc-N`, the one whose other end is this
//! process) and sets the status the way a game would. Measured on stable
//! 687742: it takes the activity's own "name", image links and buttons.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

static TX: OnceLock<Mutex<Sender<Option<Value>>>> = OnceLock::new();

/// Shows `activity` (with "application_id") as the status, or clears it.
pub fn set(activity: Option<Value>) {
    let tx = TX.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("vinny-rpc".into()).spawn(move || run(rx));
        Mutex::new(tx)
    });
    if let Ok(tx) = tx.lock() { let _ = tx.send(activity); }
}

struct Conn { app: String, stream: UnixStream }

fn run(rx: std::sync::mpsc::Receiver<Option<Value>>) {
    let (mut wanted, mut conn, mut pending): (Option<Value>, Option<Conn>, bool) = (None, None, false);
    loop {
        let wait = if pending { Duration::from_secs(5) } else { Duration::from_secs(30) };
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
        return Ok(Conn { app: app.to_string(), stream });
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

/// Local time minus UTC now, in milliseconds.
pub fn local_offset_ms() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    if unsafe { localtime_r(&now, &mut tm) }.is_null() { return 0; }
    tm.gmtoff * 1000
}
