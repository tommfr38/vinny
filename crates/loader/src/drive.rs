//! FakeNitro's Drive upload, Google's side: signing in, the Keychain and uploading.
//!
//! The design is `vinny/Research/Drive Upload Google.md`; the pure half (URLs, forms,
//! parsing, the upload state machine, which link to send) is `vinny::drive`, unit-tested
//! there. This is its I/O, shaped like `backup.rs`: jobs on their own threads with `ureq`
//! (no async runtime) and a state the settings page draws (and redraws while a job runs).
//!
//! - [`press`] is the settings button: Connect my Drive / Cancel / Disconnect.
//! - [`start_upload`] uploads one file and gives an [`Upload`] handle: progress, the
//!   "first OK" the too-big popup waits on (Google returned the session URI), and the
//!   result: the link to send, once "anyone with the link can view" is set.
//!
//! It is FakeNitro's but needs none of FakeNitro's other options (D25).
//!
//! D15: nothing logged here has a token, the sign-in code, a URL with a file id or session,
//! a file name, a path or a link. Lines say the step and the status only (`drive: chunk 308`).
//! `ureq`'s own error text names the URL, so it is never logged or shown.

use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use vinny::drive::{self as g, Call, Client, DriveError, Redirect, Session, Step, Stored, Verdict};

/// Vinny's OAuth client, baked in by `build.rs` from the gitignored `vinny-google-client.json`
/// (empty when the build had none).
const CLIENT_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/google-client.json"));

/// How long the browser has to come back from Google's page.
const SIGN_IN_TIME: Duration = Duration::from_secs(5 * 60);
/// Tries of one request that Google answered "later" (429, 5xx, rate limits).
const MAX_TRIES: u32 = 5;
/// Without a network, uploads keep checking back for this long.
const OFFLINE_LIMIT: Duration = Duration::from_secs(10 * 60);
/// New upload sessions (or folder lookups) one upload may start.
const MAX_RESTARTS: u32 = 3;
/// A file is read in chunks of this; the buffer is one chunk.
const CHUNK: u64 = g::CHUNK;
/// The marker that a Drive is connected (no token in it): `is_connected` reads it, so
/// drawing the settings never touches the Keychain (which may ask for a password).
const MARKER: &str = "google-drive.json";

pub fn client() -> Option<&'static Client> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
    CLIENT.get_or_init(|| g::parse_client(CLIENT_JSON)).as_ref()
}

/// Whether this build has a Google client at all.
pub fn configured() -> bool { client().is_some() }

// ------------------------------------------------------------------ the Keychain

/// Where the refresh token and folder id are kept: the macOS Keychain, or (in tests) memory.
pub trait Vault: Send + Sync {
    fn load(&self) -> Result<Option<Vec<u8>>, String>;
    fn save(&self, data: &[u8]) -> Result<(), String>;
    fn delete(&self) -> Result<(), String>;
}

/// One generic-password item: service `com.tommfr38.vinny.google-drive`, account `default`.
///
/// **The prompt problem (owner's decision, Research/Drive Upload Google.md § 4).** The item's
/// access list remembers the app that made it. Vinny.app is signed ad hoc on each machine
/// (`crates/launcher/src/main.rs`), so after every re-sign (a Vinny or Discord update) macOS
/// sees a new app and asks for the login password before Vinny can read the item; Deny makes
/// it read as disconnected. Signing releases with a Developer ID would keep one identity.
/// Making the item readable by any app is not an option: any program could take the token.
/// To keep that prompt rare, the item is read only to upload or disconnect, never to draw.
pub struct Keychain;

const SERVICE: &str = "com.tommfr38.vinny.google-drive";
const ACCOUNT: &str = "default";

#[cfg(target_os = "macos")]
impl Vault for Keychain {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        use security_framework::passwords::get_generic_password;
        const NOT_FOUND: i32 = -25300; // errSecItemNotFound
        match get_generic_password(SERVICE, ACCOUNT) {
            Ok(data) => Ok(Some(data)),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(format!("Keychain error {}", e.code())),
        }
    }
    fn save(&self, data: &[u8]) -> Result<(), String> {
        security_framework::passwords::set_generic_password(SERVICE, ACCOUNT, data).map_err(|e| format!("Keychain error {}", e.code()))
    }
    fn delete(&self) -> Result<(), String> {
        const NOT_FOUND: i32 = -25300;
        match security_framework::passwords::delete_generic_password(SERVICE, ACCOUNT) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == NOT_FOUND => Ok(()),
            Err(e) => Err(format!("Keychain error {}", e.code())),
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl Vault for Keychain {
    fn load(&self) -> Result<Option<Vec<u8>>, String> { Err("no Keychain here".into()) }
    fn save(&self, _: &[u8]) -> Result<(), String> { Err("no Keychain here".into()) }
    fn delete(&self) -> Result<(), String> { Ok(()) }
}

fn vault() -> &'static dyn Vault {
    #[cfg(test)]
    { &tests::MEMORY }
    #[cfg(not(test))]
    { &Keychain }
}

fn marker() -> Option<PathBuf> {
    #[cfg(test)]
    { tests::marker() }
    #[cfg(not(test))]
    { crate::data_dir().map(|d| d.join(MARKER)) }
}

fn write_marker(on: bool) {
    let Some(path) = marker() else { return };
    if on {
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        let _ = std::fs::write(&path, "{\"connected\":true}\n");
    } else {
        let _ = std::fs::remove_file(&path);
    }
}

// ------------------------------------------------------------------ the state the page draws

/// The settings button's state.
#[derive(Clone, Debug, PartialEq)]
pub enum Conn {
    /// Not looked at yet.
    Unknown,
    NotConfigured,
    Off,
    /// The browser is open on Google's page.
    Connecting,
    On,
    Disconnecting,
}

struct Status { conn: Conn, line: Option<String> }

static STATUS: Mutex<Status> = Mutex::new(Status { conn: Conn::Unknown, line: None });
/// Set to stop a sign-in that is waiting for the browser.
static CANCEL: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

fn status() -> std::sync::MutexGuard<'static, Status> { STATUS.lock().unwrap_or_else(|e| e.into_inner()) }

/// The connection, looked at once (the marker file, not the Keychain).
pub fn state() -> Conn {
    let mut s = status();
    if s.conn == Conn::Unknown {
        s.conn = if !configured() { Conn::NotConfigured } else if marker().is_some_and(|m| m.exists()) { Conn::On } else { Conn::Off };
    }
    s.conn.clone()
}

/// Whether a Drive is connected (as far as Vinny knows: Google can revoke it any time,
/// which the next upload finds out).
pub fn is_connected() -> bool { state() == Conn::On }

fn set(conn: Conn, line: Option<String>) {
    let mut s = status();
    s.conn = conn;
    s.line = line;
}

/// Whether an open popup should keep drawing: a job runs, whose end changes the button
/// (as `backup::wants_frames`). The frame after it ends draws the new label.
pub fn wants_frames() -> bool { matches!(status().conn, Conn::Connecting | Conn::Disconnecting) }

/// What the settings button shows.
pub struct Button {
    pub label: &'static str,
    /// Pressable (a build with no client gets none).
    pub enabled: bool,
    /// Red, like Discord's other "take it away" buttons.
    pub danger: bool,
    /// A line under it: what happened last, or what to do.
    pub line: Option<String>,
}

pub fn button() -> Button {
    let conn = state();
    let line = status().line.clone();
    match conn {
        Conn::NotConfigured => Button { label: "Connect my Drive", enabled: false, danger: false, line: Some(DriveError::NotConfigured.message()) },
        Conn::Unknown | Conn::Off => Button { label: "Connect my Drive", enabled: true, danger: false, line },
        Conn::Connecting => Button { label: "Cancel", enabled: true, danger: false, line: Some("Finish signing in to Google in your browser.".into()) },
        Conn::On => Button { label: "Disconnect", enabled: true, danger: true, line: line.or_else(|| Some(format!("Connected. Uploads go to the \"{}\" folder in your Drive.", g::FOLDER_NAME))) },
        Conn::Disconnecting => Button { label: "Disconnecting…", enabled: false, danger: false, line: None },
    }
}

/// The settings button was pressed.
pub fn press() {
    match state() {
        Conn::Unknown | Conn::Off => connect(),
        Conn::Connecting => cancel_connect(),
        Conn::On => disconnect(),
        Conn::NotConfigured | Conn::Disconnecting => {}
    }
}

// ------------------------------------------------------------------ HTTP

fn user_agent() -> String { format!("Vinny/{}", crate::updater::VERSION) }

/// Short requests: tokens, the folder, sharing. Redirects off (Google sends none here).
fn api() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(30)).user_agent(&user_agent()).build())
}

/// Upload requests. Redirects off, so Drive's `308 Resume Incomplete` comes back as an
/// answer. No overall timeout, which would kill a slow 8 MiB chunk: per-step ones instead.
fn uploader() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().redirects(0)
        .timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(60)).timeout_write(Duration::from_secs(60))
        .user_agent(&user_agent()).build())
}

/// An answer from Google, whatever its status.
struct Answer { status: u16, location: Option<String>, range: Option<String>, body: String }

/// The request never got an answer (no network, a timeout). Its cause isn't kept: ureq's
/// text has the URL in it.
struct Offline;

enum Body<'a> { Empty, Form(&'a str), Json(&'a str), Bytes(&'a [u8]) }

fn send(req: ureq::Request, body: Body) -> Result<Answer, Offline> {
    let got = match body {
        Body::Empty => req.call(),
        Body::Form(f) => req.set("Content-Type", "application/x-www-form-urlencoded").send_string(f),
        Body::Json(j) => req.set("Content-Type", "application/json; charset=UTF-8").send_string(j),
        // Sets Content-Length (0 for a status check), so ureq doesn't chunk it.
        Body::Bytes(b) => req.send_bytes(b),
    };
    let resp = match got {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(ureq::Error::Transport(_)) => return Err(Offline),
    };
    let status = resp.status();
    let location = resp.header("Location").map(String::from);
    let range = resp.header("Range").map(String::from);
    Ok(Answer { status, location, range, body: resp.into_string().unwrap_or_default() })
}

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

fn random<const N: usize>() -> Result<[u8; N], DriveError> {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).map_err(|_| DriveError::Google(0, "noRandom".into()))?;
    Ok(b)
}

fn jitter() -> u64 { random::<8>().map_or(0, u64::from_le_bytes) }

fn wait(attempt: u32) { std::thread::sleep(Duration::from_millis(g::backoff_ms(attempt, jitter()))); }

// ------------------------------------------------------------------ tokens in memory

/// What is kept in memory while Discord runs. No `Debug`: it holds tokens.
struct Auth { refresh: String, access: Option<(String, u64)>, folder: Option<String> }

static AUTH: Mutex<Option<Auth>> = Mutex::new(None);
/// One refresh at a time.
static REFRESHING: Mutex<()> = Mutex::new(());

fn auth() -> std::sync::MutexGuard<'static, Option<Auth>> { AUTH.lock().unwrap_or_else(|e| e.into_inner()) }

/// Drops everything Vinny keeps about the Drive on this Mac (not at Google).
fn forget_here() -> Result<(), String> {
    *auth() = None;
    write_marker(false);
    vault().delete()
}

/// The Drive stopped working (revoked, or a Testing project's 7 days ran out).
fn lost(e: &DriveError) {
    crate::log("drive: sign-in no longer works, disconnected here");
    if let Err(k) = forget_here() { crate::log(&format!("drive: {k}")); }
    set(Conn::Off, Some(e.message()));
}

/// The refresh token, from memory or the Keychain.
fn refresh_token() -> Result<String, DriveError> {
    if let Some(a) = auth().as_ref() { return Ok(a.refresh.clone()); }
    let stored = match vault().load() {
        Ok(Some(bytes)) => Stored::from_json(&bytes),
        Ok(None) => None,
        Err(e) => {
            crate::log(&format!("drive: {e}"));
            return Err(DriveError::NotConnected);
        }
    };
    let Some(stored) = stored else {
        // The item is gone (deleted in Keychain Access, or never made).
        write_marker(false);
        set(Conn::Off, None);
        return Err(DriveError::NotConnected);
    };
    let refresh = stored.refresh.clone();
    *auth() = Some(Auth { refresh: stored.refresh, access: None, folder: stored.folder });
    Ok(refresh)
}

/// A working access token: the one in memory, or a fresh one (`force`: after a 401).
fn access_token(client: &Client, force: bool) -> Result<String, DriveError> {
    let _one = REFRESHING.lock().unwrap_or_else(|e| e.into_inner());
    let refresh = refresh_token()?;
    if !force {
        if let Some((token, until)) = auth().as_ref().and_then(|a| a.access.clone()) {
            if !g::needs_refresh(until, now_ms()) { return Ok(token); }
        }
    }
    let mut attempt = 0;
    let tokens = loop {
        let got = send(api().post(g::TOKEN_ENDPOINT), Body::Form(&g::refresh_form(client, &refresh)));
        let failed = match got {
            Ok(a) => match g::parse_tokens(a.status, &a.body, now_ms()) {
                Ok(t) => break t,
                Err(e @ DriveError::Revoked) => { lost(&e); return Err(e); }
                Err(DriveError::Google(s, _)) if s == 429 || s >= 500 => format!("token refresh {s}"),
                Err(e) => { crate::log(&format!("drive: token refresh {}", a.status)); return Err(e); }
            },
            Err(Offline) => "token refresh: no answer".to_string(),
        };
        crate::log(&format!("drive: {failed}"));
        attempt += 1;
        if attempt >= MAX_TRIES { return Err(DriveError::Network); }
        wait(attempt - 1);
    };
    crate::log("drive: token refreshed");
    if let Some(a) = auth().as_mut() { a.access = Some((tokens.access.clone(), tokens.expires_at_ms)); }
    Ok(tokens.access)
}

/// A request with the access token, retried as Google's answer says: a fresh token once on
/// a 401, waits on "later" answers and on no network. A restart verdict is given back.
enum Got { Fine(Answer), Restart }

fn authorized(client: &Client, call: Call, what: &str, mut make: impl FnMut(&str) -> Result<Answer, Offline>) -> Result<Got, DriveError> {
    let (mut attempt, mut refreshed, mut force) = (0, false, false);
    loop {
        let token = access_token(client, force)?;
        force = false;
        match make(&token) {
            Err(Offline) => crate::log(&format!("drive: {what}: no answer")),
            Ok(a) if (200..300).contains(&a.status) => return Ok(Got::Fine(a)),
            Ok(a) => {
                crate::log(&format!("drive: {what} {}", a.status));
                match g::verdict(call, a.status, &a.body) {
                    Verdict::Refresh if !refreshed => { refreshed = true; force = true; continue; }
                    Verdict::Refresh => { let e = DriveError::AuthExpired; lost(&e); return Err(e); }
                    Verdict::Retry => {}
                    Verdict::Restart => return Ok(Got::Restart),
                    Verdict::Fail(e) => return Err(e),
                }
            }
        }
        attempt += 1;
        if attempt >= MAX_TRIES { return Err(DriveError::Network); }
        wait(attempt - 1);
    }
}

// ------------------------------------------------------------------ signing in

/// Starts signing in: opens the browser at Google's page and waits for it on a thread.
pub fn connect() {
    if !configured() { set(Conn::NotConfigured, None); return; }
    {
        let s = status();
        if matches!(s.conn, Conn::Connecting | Conn::Disconnecting) { return; }
    }
    let cancel = Arc::new(AtomicBool::new(false));
    *CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    set(Conn::Connecting, None);
    crate::log("drive: signing in");
    std::thread::spawn(move || {
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sign_in(&cancel))).unwrap_or(Err(DriveError::Google(0, "crash".into())));
        match done {
            Ok(()) => { crate::log("drive: connected"); set(Conn::On, None); }
            Err(DriveError::Cancelled) => { crate::log("drive: sign-in cancelled"); set(Conn::Off, None); }
            Err(e) => { crate::log(&format!("drive: sign-in failed: {e:?}")); set(Conn::Off, Some(e.message())); }
        }
    });
}

fn cancel_connect() {
    if let Some(c) = CANCEL.lock().unwrap_or_else(|e| e.into_inner()).as_ref() { c.store(true, Ordering::Relaxed); }
}

/// Opens a URL in the user's browser, as Finder would (without Vinny's library).
fn open_browser(url: &str) -> Result<(), DriveError> {
    match std::process::Command::new("/usr/bin/open").arg(url).env_remove("DYLD_INSERT_LIBRARIES").spawn() {
        Ok(mut child) => { std::thread::spawn(move || child.wait()); Ok(()) }
        Err(_) => Err(DriveError::Google(0, "noBrowser".into())),
    }
}

fn sign_in(cancel: &AtomicBool) -> Result<(), DriveError> {
    let client = client().ok_or(DriveError::NotConfigured)?;
    let pkce = g::Pkce::from_bytes(&random::<32>()?);
    let state = g::state_from_bytes(&random::<16>()?);
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|_| DriveError::Google(0, "noListener".into()))?;
    let port = listener.local_addr().map_err(|_| DriveError::Google(0, "noListener".into()))?.port();
    let redirect = g::redirect_uri(port);
    open_browser(&g::auth_url(&client.id, &redirect, &pkce.challenge, &state))?;
    let code = wait_for_code(&listener, &state, Instant::now() + SIGN_IN_TIME, cancel)?;
    drop(listener);
    crate::log("drive: got the sign-in code");

    let mut attempt = 0;
    let tokens = loop {
        match send(api().post(g::TOKEN_ENDPOINT), Body::Form(&g::exchange_form(client, &code, &pkce.verifier, &redirect))) {
            Ok(a) => {
                crate::log(&format!("drive: code exchange {}", a.status));
                match g::parse_tokens(a.status, &a.body, now_ms()) {
                    Ok(t) => break t,
                    Err(DriveError::Google(s, _)) if (s == 429 || s >= 500) && attempt + 1 < MAX_TRIES => {}
                    Err(e) => return Err(e),
                }
            }
            Err(Offline) if attempt + 1 < MAX_TRIES => crate::log("drive: code exchange: no answer"),
            Err(Offline) => return Err(DriveError::Network),
        }
        attempt += 1;
        wait(attempt - 1);
    };
    // Users can untick the scope on Google's page: what was granted is what counts.
    let granted = tokens.scope.as_deref().is_some_and(g::has_scope);
    let Some(refresh) = tokens.refresh.clone().filter(|_| granted) else {
        // Give back whatever was granted, then say why.
        let _ = send(api().post(g::REVOKE_ENDPOINT), Body::Form(&g::revoke_form(tokens.refresh.as_deref().unwrap_or(&tokens.access))));
        return Err(if granted { DriveError::NoRefreshToken } else { DriveError::ScopeMissing });
    };
    let stored = Stored { refresh: refresh.clone(), folder: None };
    if let Err(e) = vault().save(stored.to_json().as_bytes()) {
        crate::log(&format!("drive: couldn't save to the Keychain: {e}"));
        let _ = send(api().post(g::REVOKE_ENDPOINT), Body::Form(&g::revoke_form(&refresh)));
        return Err(DriveError::Google(0, "keychain".into()));
    }
    *auth() = Some(Auth { refresh, access: Some((tokens.access, tokens.expires_at_ms)), folder: None });
    write_marker(true);
    Ok(())
}

/// Waits for the browser's redirect on the loopback listener: answers everything else with a
/// 404 (favicons, preconnects) and a redirect with the wrong `state` with an error page.
fn wait_for_code(listener: &TcpListener, state: &str, deadline: Instant, cancel: &AtomicBool) -> Result<String, DriveError> {
    listener.set_nonblocking(true).map_err(|_| DriveError::Google(0, "noListener".into()))?;
    loop {
        if cancel.load(Ordering::Relaxed) { return Err(DriveError::Cancelled); }
        if Instant::now() >= deadline { return Err(DriveError::TimedOut); }
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => { std::thread::sleep(Duration::from_millis(100)); continue; }
            Err(_) => { std::thread::sleep(Duration::from_millis(100)); continue; }
        };
        // An accepted socket keeps the listener's non-blocking mode on macOS.
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let mut request = Vec::new();
        let mut buf = [0u8; 2048];
        // The first line is all that's needed; stop at the end of the head or 8 KiB.
        while request.len() < 8192 && !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => request.extend_from_slice(&buf[..n]),
            }
        }
        let got = g::parse_redirect(&String::from_utf8_lossy(&request), state);
        let _ = stream.write_all(g::loopback_answer(&got).as_bytes());
        let _ = stream.flush();
        match got {
            Redirect::Code(code) => return Ok(code),
            Redirect::Refused => return Err(DriveError::Refused),
            Redirect::Failed(e) => return Err(DriveError::Google(400, e)),
            Redirect::WrongState => crate::log("drive: a redirect with the wrong state was ignored"),
            Redirect::Other => {}
        }
    }
}

// ------------------------------------------------------------------ disconnecting

/// Revokes Vinny's access at Google and deletes the Keychain item, on a thread. The item is
/// deleted even if Google can't be reached: the user asked to disconnect.
pub fn disconnect() {
    if matches!(status().conn, Conn::Connecting | Conn::Disconnecting) { return; }
    set(Conn::Disconnecting, None);
    std::thread::spawn(|| {
        let line = std::panic::catch_unwind(revoke_and_forget).unwrap_or_else(|_| Some("Disconnected here.".into()));
        set(Conn::Off, line);
    });
}

/// What to tell the user, if anything.
fn revoke_and_forget() -> Option<String> {
    let token = refresh_token().ok();
    let answered = match &token {
        None => true,
        Some(t) => match send(api().post(g::REVOKE_ENDPOINT), Body::Form(&g::revoke_form(t))) {
            // 400 `invalid_token`: already revoked.
            Ok(a) => { crate::log(&format!("drive: revoke {}", a.status)); a.status == 200 || a.status == 400 }
            Err(Offline) => { crate::log("drive: revoke: no answer"); false }
        },
    };
    let kept = forget_here().err();
    if let Some(e) = &kept { crate::log(&format!("drive: {e}")); }
    match (answered, kept) {
        (true, None) => { crate::log("drive: disconnected"); None }
        (false, None) => Some("Disconnected here; Google didn't answer. You can also remove Vinny at myaccount.google.com/permissions.".into()),
        (_, Some(_)) => Some("Disconnected, but the Keychain item couldn't be deleted. Remove \"com.tommfr38.vinny.google-drive\" in Keychain Access.".into()),
    }
}

// ------------------------------------------------------------------ uploading

/// How an upload is going.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Signing in, finding the folder, starting the session.
    Starting,
    /// Google has `sent` of `total` bytes.
    Sending { sent: u64, total: u64 },
    /// Setting "anyone with the link can view".
    Sharing,
    Done(Uploaded),
    Failed(DriveError),
}

/// A finished, shared upload. Its fields are personal data (D15): never log them.
#[derive(Clone, PartialEq)]
pub struct Uploaded {
    pub id: String,
    /// What goes in the message, per kind ([`g::share_link`]).
    pub link: String,
    /// The Drive viewer page, for anything that wants a plain link.
    pub view: String,
    pub kind: g::MediaKind,
    pub size: u64,
}

impl std::fmt::Debug for Uploaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Uploaded({:?}, {} bytes)", self.kind, self.size) }
}

struct Shared {
    inner: Mutex<Inner>,
    changed: Condvar,
    cancel: AtomicBool,
}

struct Inner { phase: Phase, first_ok: Option<Result<(), DriveError>> }

/// One upload, cheap to clone. Its thread runs whether or not anyone holds it.
#[derive(Clone)]
pub struct Upload(Arc<Shared>);

impl Upload {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> { self.0.inner.lock().unwrap_or_else(|e| e.into_inner()) }

    pub fn phase(&self) -> Phase { self.inner().phase.clone() }

    /// Waits for Google's first good answer (the session URI) or a failure, at most `limit`.
    /// `None`: no answer yet (the upload goes on).
    pub fn first_ok(&self, limit: Duration) -> Option<Result<(), DriveError>> {
        let guard = self.inner();
        let (guard, _) = self.0.changed.wait_timeout_while(guard, limit, |i| i.first_ok.is_none()).unwrap_or_else(|e| e.into_inner());
        guard.first_ok.clone()
    }

    /// Waits for the end: the link to send, or why not.
    pub fn wait(&self) -> Result<Uploaded, DriveError> {
        let guard = self.inner();
        let guard = self.0.changed.wait_while(guard, |i| !matches!(i.phase, Phase::Done(_) | Phase::Failed(_))).unwrap_or_else(|e| e.into_inner());
        match &guard.phase {
            Phase::Done(u) => Ok(u.clone()),
            Phase::Failed(e) => Err(e.clone()),
            _ => unreachable!("waited for the end"),
        }
    }

    /// Stops before the next chunk (Google drops an unfinished session after a week).
    pub fn cancel(&self) { self.0.cancel.store(true, Ordering::Relaxed); }

    fn set_phase(&self, phase: Phase) {
        let mut i = self.inner();
        if let Phase::Failed(e) = &phase { i.first_ok.get_or_insert(Err(e.clone())); }
        if let Phase::Done(_) = &phase { i.first_ok.get_or_insert(Ok(())); }
        i.phase = phase;
        drop(i);
        self.0.changed.notify_all();
    }

    fn signal_first_ok(&self) {
        self.inner().first_ok.get_or_insert(Ok(()));
        self.0.changed.notify_all();
    }

    fn cancelled(&self) -> bool { self.0.cancel.load(Ordering::Relaxed) }
}

/// Starts uploading `path` to the user's Drive on a thread of its own.
pub fn start_upload(path: PathBuf) -> Upload { start_upload_named(path, None) }

/// Starts uploading `path` under `name` in the Drive (default: the path's own file name), on a
/// thread of its own. For a file Vinny wrote to a folder of its own (a pasted image).
pub fn start_upload_named(path: PathBuf, name: Option<String>) -> Upload {
    let up = Upload(Arc::new(Shared { inner: Mutex::new(Inner { phase: Phase::Starting, first_ok: None }), changed: Condvar::new(), cancel: AtomicBool::new(false) }));
    let job = up.clone();
    std::thread::spawn(move || {
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_upload(&job, &path, name.as_deref()))).unwrap_or(Err(DriveError::Google(0, "crash".into())));
        match done {
            Ok(u) => { crate::log(&format!("drive: upload done, shared ({} bytes)", u.size)); job.set_phase(Phase::Done(u)); }
            Err(e) => { crate::log(&format!("drive: upload failed: {e:?}")); job.set_phase(Phase::Failed(e)); }
        }
    });
    up
}

/// Vinny's folder in the Drive: remembered, else found, else made. One lookup at a time, so
/// two first uploads don't make two folders.
fn folder(client: &Client) -> Result<String, DriveError> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // The saved sign-in (and folder) is read from the Keychain on first use: load it now, or a
    // fresh start would skip the check below and search instead.
    refresh_token()?;
    // Read and let go of the lock first: the check below takes it again for the token.
    let remembered = auth().as_ref().and_then(|a| a.folder.clone());
    if let Some(f) = remembered {
        // Still there, and not in the Trash? Drive takes uploads into a trashed folder without
        // an error, and they are gone once the Trash is emptied: then a new folder is used.
        let usable = match authorized(client, Call::FolderCheck, "folder check", |t| send(api().get(&g::folder_check_url(&f)).set("Authorization", &format!("Bearer {t}")), Body::Empty))? {
            Got::Fine(a) => g::folder_usable(&a.body),
            Got::Restart => false,
        };
        if usable { return Ok(f); }
        crate::log("drive: the uploads folder is in the Trash or gone; finding or making another");
        forget_folder();
    }
    let found = match authorized(client, Call::Folder, "folder lookup", |t| send(api().get(&g::folder_search_url()).set("Authorization", &format!("Bearer {t}")), Body::Empty))? {
        Got::Fine(a) => g::parse_first_id(&a.body),
        Got::Restart => None,
    };
    let id = match found {
        Some(id) => id,
        None => {
            crate::log("drive: making the uploads folder");
            let body = g::folder_create_body();
            match authorized(client, Call::Folder, "folder create", |t| send(api().post(&g::folder_create_url()).set("Authorization", &format!("Bearer {t}")), Body::Json(&body)))? {
                Got::Fine(a) => g::parse_id(&a.body).ok_or(DriveError::Google(a.status, "noFolder".into()))?,
                Got::Restart => return Err(DriveError::Google(404, "noFolder".into())),
            }
        }
    };
    let mut guard = auth();
    if let Some(a) = guard.as_mut() {
        a.folder = Some(id.clone());
        let stored = Stored { refresh: a.refresh.clone(), folder: Some(id.clone()) };
        drop(guard);
        if let Err(e) = vault().save(stored.to_json().as_bytes()) { crate::log(&format!("drive: folder not remembered: {e}")); }
    }
    Ok(id)
}

fn forget_folder() { if let Some(a) = auth().as_mut() { a.folder = None; } }

/// Starts a resumable session: its URI. A deleted folder is found or made again once.
fn initiate(client: &Client, name: &str, mime: &str, total: u64) -> Result<String, DriveError> {
    for _ in 0..2 {
        let parent = folder(client)?;
        let body = g::initiate_body(name, &parent);
        let got = authorized(client, Call::Initiate, "upload start", |t| send(
            api().post(&g::initiate_url()).set("Authorization", &format!("Bearer {t}"))
                .set("X-Upload-Content-Type", mime).set("X-Upload-Content-Length", &total.to_string()),
            Body::Json(&body)))?;
        match got {
            Got::Fine(a) => {
                crate::log(&format!("drive: upload start {}", a.status));
                return g::session_uri(a.location.as_deref()).ok_or(DriveError::Google(a.status, "noSession".into()));
            }
            Got::Restart => { crate::log("drive: the uploads folder is gone, looking again"); forget_folder(); }
        }
    }
    Err(DriveError::Google(404, "noFolder".into()))
}

fn run_upload(up: &Upload, path: &Path, name: Option<&str>) -> Result<Uploaded, DriveError> {
    let client = client().ok_or(DriveError::NotConfigured)?;
    if !is_connected() { return Err(DriveError::NotConnected); }
    let mut file = std::fs::File::open(path).map_err(|_| DriveError::File("it couldn't be opened"))?;
    let total = file.metadata().map_err(|_| DriveError::File("its size couldn't be read"))?.len();
    let name = name.map(str::to_string).unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mime = g::mime_for_name(&name);
    crate::log(&format!("drive: uploading {total} bytes"));

    let mut restarts = 0;
    let file_info = 'session: loop {
        if up.cancelled() { return Err(DriveError::Cancelled); }
        let uri = initiate(client, &name, mime, total)?;
        up.signal_first_ok();
        let mut session = Session::new(total, CHUNK);
        up.set_phase(Phase::Sending { sent: 0, total });
        let mut buf = Vec::new();
        // After a failure: ask what arrived before sending more.
        let mut check = false;
        let (mut attempt, mut refreshed) = (0u32, false);
        let mut offline_since: Option<Instant> = None;
        loop {
            if up.cancelled() { return Err(DriveError::Cancelled); }
            let (range, body): (String, &[u8]) = match session.next().filter(|_| !check) {
                Some((start, len)) => {
                    buf.resize(len as usize, 0);
                    file.seek(SeekFrom::Start(start)).and_then(|_| file.read_exact(&mut buf)).map_err(|_| DriveError::File("it changed or went away while uploading"))?;
                    (session.content_range(start, len), buf.as_slice())
                }
                None => (session.status_range(), &[][..]),
            };
            let token = access_token(client, false)?;
            let got = send(uploader().put(&uri).set("Authorization", &format!("Bearer {token}")).set("Content-Range", &range), Body::Bytes(body));
            let answer = match got {
                Err(Offline) => {
                    let since = *offline_since.get_or_insert_with(Instant::now);
                    crate::log("drive: chunk: no answer");
                    if since.elapsed() >= OFFLINE_LIMIT { return Err(DriveError::Network); }
                    wait(attempt);
                    attempt = attempt.saturating_add(1);
                    check = true;
                    continue;
                }
                Ok(a) => a,
            };
            check = false;
            let before = session.received;
            match session.on_answer(answer.status, answer.range.as_deref(), &answer.body) {
                Step::More => {
                    // Only progress starts the counts over: a status check that answers while
                    // every chunk fails must still run out of tries.
                    if session.received > before { attempt = 0; refreshed = false; offline_since = None; }
                    let (sent, total) = session.progress();
                    up.set_phase(Phase::Sending { sent, total });
                }
                Step::Done(f) => break 'session f,
                Step::Refresh if !refreshed => {
                    crate::log("drive: chunk 401");
                    refreshed = true;
                    access_token(client, true)?;
                    check = true;
                }
                Step::Refresh => { let e = DriveError::AuthExpired; lost(&e); return Err(e); }
                Step::Retry => {
                    crate::log(&format!("drive: chunk {}", answer.status));
                    if attempt + 1 >= MAX_TRIES { return Err(DriveError::Google(answer.status, "tooManyTries".into())); }
                    wait(attempt);
                    attempt += 1;
                    check = true;
                }
                Step::Restart => {
                    crate::log(&format!("drive: chunk {}, starting a new session", answer.status));
                    restarts += 1;
                    if restarts > MAX_RESTARTS { return Err(DriveError::Google(answer.status, "tooManyRestarts".into())); }
                    continue 'session;
                }
                Step::Fail(e) => { crate::log(&format!("drive: chunk {}", answer.status)); return Err(e); }
            }
        }
    };
    crate::log("drive: uploaded, sharing");

    up.set_phase(Phase::Sharing);
    let id = file_info.id;
    let shared = authorized(client, Call::Share, "share", |t| send(api().post(&g::permission_url(&id)).set("Authorization", &format!("Bearer {t}")), Body::Json(g::PERMISSION_BODY)))?;
    if let Got::Restart = shared { return Err(DriveError::SharingBlocked); }
    let kind = g::MediaKind::of(file_info.mime.as_deref().unwrap_or(mime));
    let size = file_info.size.unwrap_or(total);
    Ok(Uploaded { link: g::share_link(kind, &id, size), view: g::view_link(&id), kind, size, id })
}

/// Deletes a file Vinny uploaded (the live test cleans up with it).
#[cfg(test)]
fn delete_file(id: &str) -> Result<(), DriveError> {
    let client = client().ok_or(DriveError::NotConfigured)?;
    authorized(client, Call::Share, "delete", |t| send(api().delete(&g::file_url(id)).set("Authorization", &format!("Bearer {t}")), Body::Empty)).map(|_| ())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::TcpStream;

    /// The tests' Keychain.
    pub(crate) struct Memory(Mutex<Option<Vec<u8>>>);
    impl Vault for Memory {
        fn load(&self) -> Result<Option<Vec<u8>>, String> { Ok(self.0.lock().unwrap().clone()) }
        fn save(&self, data: &[u8]) -> Result<(), String> { *self.0.lock().unwrap() = Some(data.to_vec()); Ok(()) }
        fn delete(&self) -> Result<(), String> { *self.0.lock().unwrap() = None; Ok(()) }
    }
    pub(crate) static MEMORY: Memory = Memory(Mutex::new(None));

    pub(crate) fn marker() -> Option<PathBuf> {
        Some(std::env::temp_dir().join(format!("vinny-drive-test-{}", std::process::id())).join(MARKER))
    }

    fn get(port: u16, line: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("{line}\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn the_listener_skips_other_requests_until_the_redirect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let browser = std::thread::spawn(move || {
            // A preconnect that sends nothing, a favicon, a forged redirect, then Google's.
            drop(TcpStream::connect(("127.0.0.1", port)).unwrap());
            let favicon = get(port, "GET /favicon.ico HTTP/1.1");
            let forged = get(port, "GET /?code=evil&state=nope HTTP/1.1");
            let real = get(port, "GET /?state=S&code=4%2F0Ab&scope=x HTTP/1.1");
            (favicon, forged, real)
        });
        let cancel = AtomicBool::new(false);
        let code = wait_for_code(&listener, "S", Instant::now() + Duration::from_secs(20), &cancel);
        let (favicon, forged, real) = browser.join().unwrap();
        assert_eq!(code.ok().as_deref(), Some("4/0Ab"));
        assert!(favicon.starts_with("HTTP/1.1 404"), "{favicon}");
        assert!(forged.starts_with("HTTP/1.1 400"), "{forged}");
        assert!(real.starts_with("HTTP/1.1 200") && real.contains("You can close this tab"));
    }

    #[test]
    fn the_listener_stops_on_refusal_cancel_and_time() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let browser = std::thread::spawn(move || get(port, "GET /?error=access_denied&state=S HTTP/1.1"));
        let cancel = AtomicBool::new(false);
        assert_eq!(wait_for_code(&listener, "S", Instant::now() + Duration::from_secs(20), &cancel), Err(DriveError::Refused));
        assert!(browser.join().unwrap().contains("wasn't given access"));
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(wait_for_code(&listener, "S", Instant::now() + Duration::from_secs(20), &cancel), Err(DriveError::Cancelled));
        let cancel = AtomicBool::new(false);
        assert_eq!(wait_for_code(&listener, "S", Instant::now(), &cancel), Err(DriveError::TimedOut));
    }

    #[test]
    fn a_handle_reports_first_ok_and_the_end() {
        let up = Upload(Arc::new(Shared { inner: Mutex::new(Inner { phase: Phase::Starting, first_ok: None }), changed: Condvar::new(), cancel: AtomicBool::new(false) }));
        assert_eq!(up.first_ok(Duration::from_millis(20)), None);
        let job = up.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            job.signal_first_ok();
            job.set_phase(Phase::Sending { sent: 5, total: 10 });
            std::thread::sleep(Duration::from_millis(30));
            job.set_phase(Phase::Done(Uploaded { id: "F".into(), link: "L".into(), view: "V".into(), kind: g::MediaKind::Other, size: 10 }));
        });
        assert_eq!(up.first_ok(Duration::from_secs(5)), Some(Ok(())));
        assert_eq!(up.wait().map(|u| u.link), Ok("L".to_string()));
        t.join().unwrap();
        // Debug never shows the link or id.
        assert_eq!(format!("{:?}", up.phase()), "Done(Uploaded(Other, 10 bytes))");

        // A failure before the session counts as the first answer.
        let up = Upload(Arc::new(Shared { inner: Mutex::new(Inner { phase: Phase::Starting, first_ok: None }), changed: Condvar::new(), cancel: AtomicBool::new(false) }));
        up.set_phase(Phase::Failed(DriveError::Quota));
        assert_eq!(up.first_ok(Duration::from_millis(10)), Some(Err(DriveError::Quota)));
        assert_eq!(up.wait(), Err(DriveError::Quota));
    }

    /// The whole Drive side in tests that share the memory vault and marker, in order.
    #[test]
    fn connection_state_follows_the_marker_and_vault() {
        // Not connected: an upload fails at once, without touching the network.
        write_marker(false);
        *auth() = None;
        status().conn = Conn::Unknown;
        let expected = if configured() { Conn::Off } else { Conn::NotConfigured };
        assert_eq!(state(), expected);
        let up = start_upload(PathBuf::from("/nonexistent"));
        let err = up.wait().unwrap_err();
        assert!(err == DriveError::NotConnected || err == DriveError::NotConfigured, "{err:?}");
        assert_eq!(up.first_ok(Duration::ZERO), Some(Err(err)));
        let b = button();
        assert_eq!(b.label, "Connect my Drive");
        assert_eq!(b.enabled, configured());

        // The marker says connected but the item is gone: the token read finds out.
        write_marker(true);
        status().conn = Conn::Unknown;
        MEMORY.delete().unwrap();
        if configured() {
            assert_eq!(state(), Conn::On);
            assert_eq!(button().label, "Disconnect");
            assert!(matches!(refresh_token(), Err(DriveError::NotConnected)));
            assert_eq!(state(), Conn::Off);
        }
        // An item in the vault is read once and kept in memory.
        MEMORY.save(Stored { refresh: "r".into(), folder: Some("F".into()) }.to_json().as_bytes()).unwrap();
        *auth() = None;
        assert_eq!(refresh_token().ok().as_deref(), Some("r"));
        assert_eq!(auth().as_ref().and_then(|a| a.folder.clone()).as_deref(), Some("F"));
        // Forgetting drops all three.
        forget_here().unwrap();
        assert!(auth().is_none() && MEMORY.load().unwrap().is_none() && !marker().unwrap().exists());

        // An open popup keeps drawing only while a job runs.
        for (conn, frames) in [(Conn::Connecting, true), (Conn::Disconnecting, true), (Conn::On, false), (Conn::Off, false), (Conn::NotConfigured, false)] {
            set(conn.clone(), None);
            assert_eq!(wants_frames(), frames, "{conn:?}");
        }
        set(Conn::Connecting, None);
        assert_eq!((button().label, button().enabled), ("Cancel", true));
        set(Conn::Disconnecting, None);
        assert!(!button().enabled);
        set(Conn::Off, Some(DriveError::Quota.message()));
        assert_eq!(button().line, Some(DriveError::Quota.message()));
        status().conn = Conn::Unknown;
    }

    /// A real upload to the Drive connected on this Mac, then deleted again. Runs only with
    /// `--ignored`, and does nothing unless this build has the Google client and the
    /// Keychain has Vinny's item (connect once in Vinny first; macOS may ask for the
    /// password, as this test binary is another app).
    #[test]
    #[ignore]
    fn live_upload_to_a_real_drive() {
        let Some(_) = client() else { eprintln!("skipped: no vinny-google-client.json in this build"); return };
        let item = match Keychain.load() {
            Ok(Some(bytes)) => Stored::from_json(&bytes),
            _ => None,
        };
        let Some(item) = item else { eprintln!("skipped: no Drive connected in the Keychain"); return };
        MEMORY.save(item.to_json().as_bytes()).unwrap();
        *auth() = None;
        write_marker(true);
        status().conn = Conn::Unknown;

        // 600 KiB of made-up bytes (one chunk: chunking itself is unit-tested in vinny::drive).
        let path = std::env::temp_dir().join(format!("vinny-drive-live-{}.bin", std::process::id()));
        let data: Vec<u8> = (0..600 * 1024u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let up = start_upload(path.clone());
        assert_eq!(up.first_ok(Duration::from_secs(30)), Some(Ok(())));
        let done = up.wait();
        let _ = std::fs::remove_file(&path);
        let done = done.unwrap_or_else(|e| panic!("upload failed: {e:?}"));
        assert_eq!((done.kind, done.size), (g::MediaKind::Other, data.len() as u64));
        assert!(done.link.starts_with("https://drive.google.com/file/d/"));
        // Anyone can get it now: its bytes come back with no sign-in (a private file's links
        // end on Google's sign-in page, which also answers 200, so the bytes are compared).
        let url = format!("https://drive.usercontent.google.com/download?id={}&export=download", done.id);
        let mut got = Vec::new();
        let fetched = ureq::get(&url).call().ok().map(|r| r.into_reader().take(2 << 20).read_to_end(&mut got));
        delete_file(&done.id).expect("the test file is deleted again");
        // Only the memory copy is dropped: the real Keychain item is never written by a test.
        forget_here().unwrap();
        assert!(fetched.is_some_and(|r| r.is_ok()) && got == data, "the shared file's bytes come back without signing in");
    }
}
