//! FakeNitro's Drive upload, Google's side: the pure half (no I/O).
//!
//! Everything the loader's `drive.rs` needs to talk to Google, as functions of their
//! inputs (random bytes, the time and file sizes are passed in), so all of it is
//! unit-tested here. The design is `vinny/Research/Drive Upload Google.md`; which link
//! goes in the message is `vinny/Research/Drive Upload Embeds.md` § 4.
//!
//! D15: nothing here logs. The types that hold a token or the client secret have no
//! `Debug`, so they can't end up in a log line by accident.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Vinny sees only the files it made (`drive.file` is a non-sensitive scope).
pub const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
pub const AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
pub const REVOKE_ENDPOINT: &str = "https://oauth2.googleapis.com/revoke";
pub const FILES_ENDPOINT: &str = "https://www.googleapis.com/drive/v3/files";
pub const UPLOAD_ENDPOINT: &str = "https://www.googleapis.com/upload/drive/v3/files";

/// Chunks of a resumable upload are multiples of this (Google: 256 KiB), but the last.
pub const QUANTUM: u64 = 256 * 1024;
/// 8 MiB: progress moves often and a retry repeats little.
pub const CHUNK: u64 = 32 * QUANTUM;
/// Refresh the access token when less than this is left of it.
pub const REFRESH_MARGIN_MS: u64 = 5 * 60 * 1000;
/// Above this, a video's direct link gets `&confirm=t`, which skips Google's virus-scan page.
/// Measured 2026-12-20: the page came at 76 MB and not at 44 MB (Embeds note § 2), so the
/// real limit lies between; 40 MiB (41.9 MB) is below every size that was seen to work.
/// Open decision: whether to add `confirm=t` to every video instead.
pub const SCAN_LIMIT: u64 = 40 * 1024 * 1024;
/// The folder uploads go to, found again by its private app property.
pub const FOLDER_NAME: &str = "Vinny uploads";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

// ------------------------------------------------------------------ the OAuth client

/// Vinny's OAuth client (a Desktop app client). Google calls a desktop app's secret
/// "obviously not treated as a secret"; it still stays out of the public repo and logs.
#[derive(Clone, PartialEq)]
pub struct Client { pub id: String, pub secret: String }

/// The client from the JSON Google's console downloads for a Desktop app client
/// (`{"installed": {"client_id", "client_secret", …}}`). Anything else: not configured.
pub fn parse_client(json: &str) -> Option<Client> {
    let v: Value = serde_json::from_str(json).ok()?;
    let installed = v.get("installed")?;
    let field = |k: &str| installed.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty() && !s.contains(char::is_whitespace)).map(String::from);
    let id = field("client_id")?;
    if !id.ends_with(".apps.googleusercontent.com") { return None; }
    Some(Client { id, secret: field("client_secret")? })
}

// ------------------------------------------------------------------ encoding

/// Base64url without padding (RFC 4648 § 5), as PKCE wants.
pub fn base64url(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let n = group.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..=group.len() { out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char); }
    }
    out
}

/// Percent-encodes everything but RFC 3986's unreserved characters.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') { out.push(b as char); } else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

/// Undoes form encoding: `%XX` and `+` for a space. Nothing on a bad escape or bad UTF-8.
pub fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => { out.push(b' '); i += 1; }
            b => { out.push(b); i += 1; }
        }
    }
    String::from_utf8(out).ok()
}

/// `a=1&b=2`, each value encoded: a form body or a query string.
pub fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v))).collect::<Vec<_>>().join("&")
}

// ------------------------------------------------------------------ signing in

/// A PKCE pair (RFC 7636): the verifier stays here, the challenge goes to Google.
pub struct Pkce { pub verifier: String, pub challenge: String }

impl Pkce {
    /// From 32 random bytes: a 43-character verifier and its S256 challenge.
    pub fn from_bytes(random: &[u8; 32]) -> Self {
        let verifier = base64url(random);
        Pkce { challenge: challenge_for(&verifier), verifier }
    }
}

/// `base64url(SHA-256(verifier))`, no padding.
pub fn challenge_for(verifier: &str) -> String { base64url(&Sha256::digest(verifier.as_bytes())) }

/// The CSRF `state`, from 16 random bytes.
pub fn state_from_bytes(random: &[u8; 16]) -> String { base64url(random) }

/// The loopback redirect: `127.0.0.1`, not `localhost` (Google: firewalls).
pub fn redirect_uri(port: u16) -> String { format!("http://127.0.0.1:{port}") }

/// Where the browser goes to sign in.
pub fn auth_url(client_id: &str, redirect: &str, challenge: &str, state: &str) -> String {
    format!("{AUTH_ENDPOINT}?{}", form(&[
        ("client_id", client_id),
        ("redirect_uri", redirect),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", state),
    ]))
}

/// What a request to the loopback listener was.
#[derive(Debug, PartialEq)]
pub enum Redirect {
    /// Google's redirect with the code (the state matched).
    Code(String),
    /// The user pressed Cancel on Google's page (`error=access_denied`).
    Refused,
    /// Google's redirect with another error (its code, letters and `_` only).
    Failed(String),
    /// A redirect whose `state` isn't ours: never trusted.
    WrongState,
    /// Anything else (a favicon, a browser's preconnect): answered 404, keep waiting.
    Other,
}

/// Sorts the first line of a request to the loopback listener (`GET /?state=…&code=… HTTP/1.1`).
pub fn parse_redirect(request: &str, state: &str) -> Redirect {
    let line = request.lines().next().unwrap_or("");
    let mut words = line.split(' ');
    let (Some("GET"), Some(target)) = (words.next(), words.next()) else { return Redirect::Other };
    let Some(query) = target.strip_prefix("/?") else { return Redirect::Other };
    let (mut code, mut error, mut got_state) = (None, None, None);
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let Some(v) = percent_decode(v) else { continue };
        match k {
            "code" => code = Some(v),
            "error" => error = Some(v),
            "state" => got_state = Some(v),
            _ => {}
        }
    }
    if code.is_none() && error.is_none() { return Redirect::Other; }
    if got_state.as_deref() != Some(state) { return Redirect::WrongState; }
    match (code, error) {
        (_, Some(e)) if e == "access_denied" => Redirect::Refused,
        (_, Some(e)) => Redirect::Failed(safe_word(&e)),
        (Some(c), None) if !c.is_empty() => Redirect::Code(c),
        _ => Redirect::Other,
    }
}

/// The loopback listener's answer to the browser: a small page, or a 404 for the rest.
pub fn loopback_answer(r: &Redirect) -> String {
    let (status, line) = match r {
        Redirect::Code(_) => ("200 OK", "Vinny is connected to your Google Drive. You can close this tab."),
        Redirect::Refused => ("200 OK", "Vinny wasn't given access to your Drive. You can close this tab."),
        Redirect::Failed(_) | Redirect::WrongState => ("400 Bad Request", "Vinny couldn't connect to your Drive. Close this tab and try again from Vinny's settings."),
        Redirect::Other => ("404 Not Found", ""),
    };
    let body = if line.is_empty() { String::new() } else {
        format!("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Vinny</title></head><body style=\"font-family:-apple-system,sans-serif;margin:4em;text-align:center\"><p>{line}</p></body></html>")
    };
    format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}", body.len())
}

// ------------------------------------------------------------------ tokens

/// Google's answer from the token endpoint. No `Debug`: it holds tokens.
pub struct Tokens {
    pub access: String,
    /// When the access token runs out (ms since 1970).
    pub expires_at_ms: u64,
    /// Only in the first exchange (a refresh keeps the old one).
    pub refresh: Option<String>,
    /// The scopes granted, space-separated, if Google said.
    pub scope: Option<String>,
}

/// The body that swaps the sign-in code for tokens. The secret is always sent: Google's
/// page calls it optional, but desktop clients commonly fail without it.
pub fn exchange_form(client: &Client, code: &str, verifier: &str, redirect: &str) -> String {
    form(&[("client_id", &client.id), ("client_secret", &client.secret), ("code", code), ("code_verifier", verifier), ("grant_type", "authorization_code"), ("redirect_uri", redirect)])
}

pub fn refresh_form(client: &Client, refresh: &str) -> String {
    form(&[("client_id", &client.id), ("client_secret", &client.secret), ("grant_type", "refresh_token"), ("refresh_token", refresh)])
}

/// Revoking the refresh token takes back every scope Vinny was given.
pub fn revoke_form(token: &str) -> String { form(&[("token", token)]) }

/// Reads the token endpoint's answer.
pub fn parse_tokens(status: u16, body: &str, now_ms: u64) -> Result<Tokens, DriveError> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        return Err(match v["error"].as_str() {
            Some("invalid_grant") => DriveError::Revoked,
            Some("invalid_client" | "unauthorized_client") => DriveError::ClientRejected,
            _ if status == 429 || status >= 500 => DriveError::Google(status, "tokenServer".into()),
            Some(e) => DriveError::Google(status, safe_word(e)),
            None => DriveError::Google(status, "token".into()),
        });
    }
    let access = v["access_token"].as_str().filter(|s| !s.is_empty()).ok_or(DriveError::Google(status, "noAccessToken".into()))?;
    // Google says about 3600; a missing one is taken as an hour.
    let secs = v["expires_in"].as_u64().unwrap_or(3600);
    Ok(Tokens {
        access: access.into(),
        expires_at_ms: now_ms.saturating_add(secs.saturating_mul(1000)),
        refresh: v["refresh_token"].as_str().filter(|s| !s.is_empty()).map(String::from),
        scope: v["scope"].as_str().map(String::from),
    })
}

/// Whether `drive.file` is among the granted scopes (users may untick scopes on the consent screen).
pub fn has_scope(granted: &str) -> bool { granted.split_whitespace().any(|s| s == SCOPE) }

/// Whether to refresh before using an access token that runs out at `expires_at_ms`.
pub fn needs_refresh(expires_at_ms: u64, now_ms: u64) -> bool { expires_at_ms <= now_ms.saturating_add(REFRESH_MARGIN_MS) }

/// What Vinny keeps in the Keychain: the refresh token and the folder's id. No `Debug`.
#[derive(Clone, PartialEq)]
pub struct Stored { pub refresh: String, pub folder: Option<String> }

impl Stored {
    pub fn to_json(&self) -> String { serde_json::json!({ "refresh_token": self.refresh, "folder_id": self.folder }).to_string() }
    pub fn from_json(bytes: &[u8]) -> Option<Stored> {
        let v: Value = serde_json::from_slice(bytes).ok()?;
        let refresh = v["refresh_token"].as_str().filter(|s| !s.is_empty())?.to_string();
        Some(Stored { refresh, folder: v["folder_id"].as_str().filter(|s| valid_id(s)).map(String::from) })
    }
}

// ------------------------------------------------------------------ errors

/// Why a Drive step didn't work, as the user is told. No personal data in any of them.
#[derive(Clone, Debug, PartialEq)]
pub enum DriveError {
    /// This build has no Google client (no `vinny-google-client.json` when it was built).
    NotConfigured,
    /// No Drive is connected.
    NotConnected,
    /// The user pressed Cancel on Google's page.
    Refused,
    /// Google's page came back without `drive.file`.
    ScopeMissing,
    /// The first exchange gave no refresh token.
    NoRefreshToken,
    /// The refresh token stopped working (`invalid_grant`): revoked, unused for 6 months,
    /// or a Testing project's 7 days ran out. Connect again.
    Revoked,
    /// Google refused Vinny's client itself (`invalid_client`).
    ClientRejected,
    /// Still 401 after a fresh token.
    AuthExpired,
    /// 403 `storageQuotaExceeded`.
    Quota,
    /// 403 `domainPolicy`: a school or work account's admin blocks the app.
    DomainPolicy,
    /// Uploaded, but "anyone with the link" was refused.
    SharingBlocked,
    /// Couldn't reach Google (after the retries).
    Network,
    /// Nobody finished signing in within the time allowed.
    TimedOut,
    /// Stopped on purpose.
    Cancelled,
    /// The file couldn't be read (what went wrong, no path or name).
    File(&'static str),
    /// Any other answer: its status and Google's reason word.
    Google(u16, String),
}

impl DriveError {
    /// One line for the user.
    pub fn message(&self) -> String {
        match self {
            DriveError::NotConfigured => "This build of Vinny has no Google client, so Drive uploads are off.".into(),
            DriveError::NotConnected => "No Google Drive is connected. Connect it in FakeNitro's settings.".into(),
            DriveError::Refused => "Google Drive wasn't connected: access wasn't given.".into(),
            DriveError::ScopeMissing => "Drive access wasn't granted. Connect again and leave the Drive box ticked.".into(),
            DriveError::NoRefreshToken => "Google didn't give Vinny a lasting sign-in. Disconnect Vinny at myaccount.google.com/permissions, then connect again.".into(),
            DriveError::Revoked => "Your Google Drive was disconnected (in your Google account, or the sign-in ran out). Connect it again.".into(),
            DriveError::ClientRejected => "Google refused Vinny's sign-in client. Update Vinny.".into(),
            DriveError::AuthExpired => "Google stopped accepting Vinny's sign-in. Connect your Drive again.".into(),
            DriveError::Quota => "Your Google Drive is full, so the file wasn't uploaded.".into(),
            DriveError::DomainPolicy => "Your Google account's admin doesn't allow Vinny. Ask them to allow it.".into(),
            DriveError::SharingBlocked => "Uploaded, but your Google account doesn't allow public links, so nobody could open it.".into(),
            DriveError::Network => "Couldn't reach Google Drive. Check your connection and try again.".into(),
            DriveError::TimedOut => "Signing in took too long. Press Connect my Drive to try again.".into(),
            DriveError::Cancelled => "Stopped.".into(),
            DriveError::File(why) => format!("Couldn't read the file: {why}."),
            DriveError::Google(status, reason) => format!("Google Drive answered {status} ({reason})."),
        }
    }
    /// The Keychain item no longer works: drop it and show "Connect my Drive" again.
    pub fn disconnects(&self) -> bool { matches!(self, DriveError::Revoked | DriveError::AuthExpired | DriveError::NotConnected) }
}

/// Keeps letters, digits and `_` of a word from Google, at most 40: safe to show and log.
fn safe_word(s: &str) -> String {
    let w: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(40).collect();
    if w.is_empty() { "unknown".into() } else { w }
}

/// Google's reason word in an API error (`error.errors[0].reason`, else
/// `error.details[].reason`, else `error.status`).
pub fn google_reason(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let e = &v["error"];
    let reason = e["errors"].as_array().and_then(|a| a.iter().find_map(|x| x["reason"].as_str()))
        .or_else(|| e["details"].as_array().and_then(|a| a.iter().find_map(|x| x["reason"].as_str())))
        .or_else(|| e["status"].as_str())
        .or_else(|| e.as_str())?;
    Some(safe_word(reason))
}

/// Which request an answer is to: the same status means different things.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Call { Folder, FolderCheck, Initiate, Chunk, Share }

/// What to do about an answer that wasn't a success.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// Get a fresh access token, then try once more.
    Refresh,
    /// Wait (see [`backoff_ms`]) and try again.
    Retry,
    /// Start over: a new upload session (chunks), or find the folder again (initiate).
    Restart,
    Fail(DriveError),
}

/// Sorts an error answer (Google's handle-errors guide and the research note's table).
pub fn verdict(call: Call, status: u16, body: &str) -> Verdict {
    let reason = google_reason(body).unwrap_or_default();
    match (status, reason.as_str()) {
        (401, _) => Verdict::Refresh,
        (429, _) | (500..=599, _) => Verdict::Retry,
        (403, "rateLimitExceeded" | "userRateLimitExceeded" | "RESOURCE_EXHAUSTED") => Verdict::Retry,
        (403, "storageQuotaExceeded") => Verdict::Fail(DriveError::Quota),
        (403, "domainPolicy") => Verdict::Fail(DriveError::DomainPolicy),
        (403, _) if call == Call::Share => Verdict::Fail(DriveError::SharingBlocked),
        // The session expired (a week), or the folder was deleted.
        (404 | 410, _) if matches!(call, Call::Chunk | Call::Initiate | Call::FolderCheck) => Verdict::Restart,
        // "Any other 4xx: start a new session."
        (400..=499, _) if call == Call::Chunk => Verdict::Restart,
        _ => Verdict::Fail(DriveError::Google(status, if reason.is_empty() { "error".into() } else { reason })),
    }
}

/// How long to wait before try `attempt` (0-based): 1, 2, 4 … 60 s, plus up to a second of
/// jitter (from `jitter`, any random number).
pub fn backoff_ms(attempt: u32, jitter: u64) -> u64 { (1000u64 << attempt.min(6)).min(60_000) + jitter % 1000 }

// ------------------------------------------------------------------ the folder

/// Finds Vinny's folder by its private app property, so a user's own folder of the same
/// name never matches.
pub const FOLDER_QUERY: &str = "mimeType = 'application/vnd.google-apps.folder' and appProperties has { key='vinny' and value='uploads' } and trashed = false";

pub fn folder_search_url() -> String {
    format!("{FILES_ENDPOINT}?{}", form(&[("q", FOLDER_QUERY), ("spaces", "drive"), ("fields", "files(id)"), ("pageSize", "1")]))
}

pub fn folder_create_url() -> String { format!("{FILES_ENDPOINT}?fields=id") }

pub fn folder_create_body() -> String {
    serde_json::json!({ "name": FOLDER_NAME, "mimeType": FOLDER_MIME, "appProperties": { "vinny": "uploads" } }).to_string()
}

/// Asks whether the remembered folder is still there and not in the Trash (Drive takes
/// uploads into a trashed folder without an error, and they go when the Trash is emptied).
pub fn folder_check_url(id: &str) -> String { format!("{FILES_ENDPOINT}/{id}?fields=trashed") }

/// Whether the folder-check answer says the folder may be used: there and not trashed.
pub fn folder_usable(body: &str) -> bool {
    serde_json::from_str::<Value>(body).ok().and_then(|v| v["trashed"].as_bool()) == Some(false)
}

/// A Drive id: letters, digits, `-` and `_` (checked before one goes in a URL).
pub fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 200 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }

/// The first file's id in a `files.list` answer.
pub fn parse_first_id(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    v["files"].as_array()?.iter().find_map(|f| f["id"].as_str()).filter(|id| valid_id(id)).map(String::from)
}

/// The `id` of a file answer.
pub fn parse_id(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    v["id"].as_str().filter(|id| valid_id(id)).map(String::from)
}

// ------------------------------------------------------------------ uploading

/// Starts a resumable upload; the last chunk's answer is the file with these fields.
pub fn initiate_url() -> String { format!("{UPLOAD_ENDPOINT}?uploadType=resumable&fields=id,mimeType,size") }

/// The file's name and folder. A name with folders or control characters is cleaned up.
pub fn initiate_body(name: &str, folder: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || c == '/' { '_' } else { c }).collect();
    let clean = if clean.trim().is_empty() { "upload".to_string() } else { clean };
    serde_json::json!({ "name": clean, "parents": [folder] }).to_string()
}

/// The session URI from the initiate answer's `Location`. Only Google's upload host is
/// taken: the token and the file never go anywhere else.
pub fn session_uri(location: Option<&str>) -> Option<String> {
    let l = location?.trim();
    (l.starts_with("https://www.googleapis.com/upload/") && !l.contains(char::is_whitespace)).then(|| l.to_string())
}

/// The chunk length: a multiple of [`QUANTUM`], at least one.
pub fn chunk_len(want: u64) -> u64 { (want / QUANTUM).max(1) * QUANTUM }

/// `Range: bytes=0-N` from a 308: the count of bytes Google has (N + 1). No header: none.
pub fn parse_range(range: Option<&str>) -> Option<u64> {
    let r = range?.trim().strip_prefix("bytes=")?;
    let (from, to) = r.split_once('-')?;
    if from.trim() != "0" { return None; }
    to.trim().parse::<u64>().ok()?.checked_add(1)
}

/// What Drive says the finished file is.
#[derive(Clone, Debug, PartialEq)]
pub struct DriveFile { pub id: String, pub mime: Option<String>, pub size: Option<u64> }

pub fn parse_file(body: &str) -> Option<DriveFile> {
    let v: Value = serde_json::from_str(body).ok()?;
    let id = v["id"].as_str().filter(|id| valid_id(id))?.to_string();
    // Drive v3 sends `size` as a string.
    let size = v["size"].as_str().and_then(|s| s.parse().ok()).or_else(|| v["size"].as_u64());
    Some(DriveFile { id, mime: v["mimeType"].as_str().map(String::from), size })
}

/// A resumable upload session: how much of the file Google has.
#[derive(Clone, Debug, PartialEq)]
pub struct Session { pub total: u64, pub received: u64, pub chunk: u64 }

/// What to do after a chunk's (or a status check's) answer.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Send the next chunk ([`Session::next`]).
    More,
    Done(DriveFile),
    Refresh,
    /// Wait, then a status check ([`Session::status_range`]) to learn what arrived.
    Retry,
    /// The session is gone: a new one from byte 0.
    Restart,
    Fail(DriveError),
}

impl Session {
    pub fn new(total: u64, chunk: u64) -> Self { Session { total, received: 0, chunk: chunk_len(chunk) } }

    /// The next chunk to send: (start, length). Nothing once everything was sent but not
    /// yet confirmed (an empty file is finished with [`Session::status_range`]).
    pub fn next(&self) -> Option<(u64, u64)> {
        (self.received < self.total).then(|| (self.received, self.chunk.min(self.total - self.received)))
    }

    /// `Content-Range` for a chunk.
    pub fn content_range(&self, start: u64, len: u64) -> String {
        if len == 0 { self.status_range() } else { format!("bytes {start}-{}/{}", start + len - 1, self.total) }
    }

    /// `Content-Range` of an empty PUT: "what do you have?" (and how an empty file is finished).
    pub fn status_range(&self) -> String { format!("bytes */{}", self.total) }

    /// Progress: what Google confirmed of the file.
    pub fn progress(&self) -> (u64, u64) { (self.received, self.total) }

    /// Takes in an answer to a chunk or a status check.
    pub fn on_answer(&mut self, status: u16, range: Option<&str>, body: &str) -> Step {
        match status {
            200 | 201 => match parse_file(body) {
                Some(file) => { self.received = self.total; Step::Done(file) }
                None => Step::Fail(DriveError::Google(status, "noFile".into())),
            },
            308 => {
                // "Don't assume the server received everything you sent." No Range: nothing.
                let got = parse_range(range).unwrap_or(0);
                if got > self.total { return Step::Fail(DriveError::Google(308, "badRange".into())); }
                self.received = got;
                Step::More
            }
            _ => match verdict(Call::Chunk, status, body) {
                Verdict::Refresh => Step::Refresh,
                Verdict::Retry => Step::Retry,
                Verdict::Restart => { self.received = 0; Step::Restart }
                Verdict::Fail(e) => Step::Fail(e),
            },
        }
    }
}

// ------------------------------------------------------------------ sharing and links

pub fn permission_url(id: &str) -> String { format!("{FILES_ENDPOINT}/{id}/permissions?fields=id") }

/// "Anyone with the link can view", kept out of search.
pub const PERMISSION_BODY: &str = r#"{"type":"anyone","role":"reader","allowFileDiscovery":false}"#;

/// Deletes a file Vinny made (the ignored live test cleans up with it).
pub fn file_url(id: &str) -> String { format!("{FILES_ENDPOINT}/{id}") }

/// How a file shows in chat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaKind { Image, Video, Other }

impl MediaKind {
    /// Only the formats Discord draws inline (Discord's link-preview docs).
    pub fn of(mime: &str) -> MediaKind {
        match mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" => MediaKind::Image,
            "video/mp4" | "video/webm" | "video/quicktime" => MediaKind::Video,
            _ => MediaKind::Other,
        }
    }
}

/// The type to tell Google from a file name's extension (Google also looks for itself).
pub fn mime_for_name(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "heic" => "image/heic",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// The link that goes in the message ([Drive Upload Embeds] § 4, to be confirmed in Discord):
/// - an image: `lh3.googleusercontent.com/d/ID`, which answers with the picture itself;
/// - a video: the direct `drive.usercontent.google.com` link, with `&confirm=t` above
///   [`SCAN_LIMIT`] so Google doesn't answer with its virus-scan page;
/// - anything else: the Drive viewer page (a card with the file's name).
pub fn share_link(kind: MediaKind, id: &str, size: u64) -> String {
    match kind {
        MediaKind::Image => format!("https://lh3.googleusercontent.com/d/{id}"),
        MediaKind::Video if size > SCAN_LIMIT => format!("https://drive.usercontent.google.com/download?id={id}&export=view&confirm=t"),
        MediaKind::Video => format!("https://drive.usercontent.google.com/download?id={id}&export=view"),
        MediaKind::Other => view_link(id),
    }
}

/// The Drive viewer page of a file.
pub fn view_link(id: &str) -> String { format!("https://drive.google.com/file/d/{id}/view") }

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> Client { Client { id: "123-abc.apps.googleusercontent.com".into(), secret: "GOCSPX-test".into() } }

    #[test]
    fn the_client_comes_from_googles_desktop_json() {
        let json = r#"{"installed":{"client_id":"123-abc.apps.googleusercontent.com","project_id":"vinny","auth_uri":"https://accounts.google.com/o/oauth2/auth","token_uri":"https://oauth2.googleapis.com/token","client_secret":"GOCSPX-test","redirect_uris":["http://localhost"]}}"#;
        assert!(parse_client(json) == Some(client()));
        // A web client's JSON, a missing secret, an empty file or junk: not configured.
        for bad in [
            r#"{"web":{"client_id":"123-abc.apps.googleusercontent.com","client_secret":"x"}}"#,
            r#"{"installed":{"client_id":"123-abc.apps.googleusercontent.com"}}"#,
            r#"{"installed":{"client_id":"not-a-client","client_secret":"x"}}"#,
            r#"{"installed":{"client_id":"123-abc.apps.googleusercontent.com","client_secret":" "}}"#,
            "", "{", "null",
        ] {
            assert!(parse_client(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn base64url_has_no_padding_and_url_letters() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn pkce_matches_rfc_7636_appendix_b() {
        let random: [u8; 32] = [116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212, 37, 77, 105, 214, 191, 240, 91, 88, 5, 88, 83, 132, 141, 121];
        let p = Pkce::from_bytes(&random);
        assert_eq!(p.verifier, "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(p.challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        // 43 characters from the allowed set.
        assert_eq!(p.verifier.len(), 43);
        assert!(p.verifier.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b)));
        assert_eq!(state_from_bytes(&[0; 16]).len(), 22);
    }

    #[test]
    fn percent_encoding_round_trips() {
        assert_eq!(percent_encode("a b/c?d=é~"), "a%20b%2Fc%3Fd%3D%C3%A9~");
        assert_eq!(percent_decode("a%20b%2Fc+d").as_deref(), Some("a b/c d"));
        assert_eq!(percent_decode("4%2F0Aabc").as_deref(), Some("4/0Aabc"));
        assert_eq!(percent_decode("%zz"), None);
        assert_eq!(percent_decode("%4"), None);
        assert_eq!(percent_decode("%FF"), None);
        let s = "drive.file & 'x' = {y}";
        assert_eq!(percent_decode(&percent_encode(s)).as_deref(), Some(s));
    }

    #[test]
    fn the_auth_url_asks_for_drive_file_with_pkce() {
        let url = auth_url("123-abc.apps.googleusercontent.com", &redirect_uri(54321), "CHAL", "STATE");
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?client_id=123-abc.apps.googleusercontent.com&"));
        assert!(url.contains("&redirect_uri=http%3A%2F%2F127.0.0.1%3A54321&"));
        assert!(url.contains("&response_type=code&"));
        assert!(url.contains("&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file&"));
        assert!(url.contains("&code_challenge=CHAL&code_challenge_method=S256&state=STATE"));
    }

    #[test]
    fn the_redirect_is_read_and_its_state_checked() {
        let ok = "GET /?state=S1&code=4%2F0Abc-d_e&scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n";
        assert_eq!(parse_redirect(ok, "S1"), Redirect::Code("4/0Abc-d_e".into()));
        assert_eq!(parse_redirect(ok, "S2"), Redirect::WrongState);
        assert_eq!(parse_redirect("GET /?code=x HTTP/1.1", "S1"), Redirect::WrongState);
        assert_eq!(parse_redirect("GET /?error=access_denied&state=S1 HTTP/1.1", "S1"), Redirect::Refused);
        assert_eq!(parse_redirect("GET /?error=server<b>error&state=S1 HTTP/1.1", "S1"), Redirect::Failed("serverberror".into()));
        // A wrong state wins over an error too.
        assert_eq!(parse_redirect("GET /?error=access_denied&state=S9 HTTP/1.1", "S1"), Redirect::WrongState);
        for other in ["GET /favicon.ico HTTP/1.1", "GET / HTTP/1.1", "", "POST /?code=x&state=S1 HTTP/1.1", "GET /?state=S1 HTTP/1.1", "GET /?code=&state=S1 HTTP/1.1"] {
            assert_eq!(parse_redirect(other, "S1"), Redirect::Other, "{other}");
        }
    }

    #[test]
    fn the_browser_gets_a_page_or_a_404() {
        let page = loopback_answer(&Redirect::Code("x".into()));
        assert!(page.starts_with("HTTP/1.1 200 OK\r\n") && page.contains("You can close this tab"));
        let (head, body) = page.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
        assert!(!body.contains(">x<"), "the code is never echoed");
        assert!(loopback_answer(&Redirect::Other).starts_with("HTTP/1.1 404"));
        assert!(loopback_answer(&Redirect::WrongState).starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn token_forms_carry_the_secret_and_verifier() {
        let c = client();
        assert_eq!(exchange_form(&c, "4/0A", "VER", "http://127.0.0.1:1"),
            "client_id=123-abc.apps.googleusercontent.com&client_secret=GOCSPX-test&code=4%2F0A&code_verifier=VER&grant_type=authorization_code&redirect_uri=http%3A%2F%2F127.0.0.1%3A1");
        assert_eq!(refresh_form(&c, "1//r"), "client_id=123-abc.apps.googleusercontent.com&client_secret=GOCSPX-test&grant_type=refresh_token&refresh_token=1%2F%2Fr");
        assert_eq!(revoke_form("1//r"), "token=1%2F%2Fr");
    }

    #[test]
    fn token_answers_are_read() {
        let t = parse_tokens(200, r#"{"access_token":"ya29.a","expires_in":3599,"refresh_token":"1//r","scope":"https://www.googleapis.com/auth/drive.file","token_type":"Bearer"}"#, 1_000).unwrap();
        assert_eq!((t.access.as_str(), t.expires_at_ms, t.refresh.as_deref()), ("ya29.a", 3_600_000, Some("1//r")));
        assert!(has_scope(t.scope.as_deref().unwrap()));
        // A refresh's answer has no refresh token; a missing expiry is an hour.
        let t = parse_tokens(200, r#"{"access_token":"ya29.b"}"#, 0).unwrap();
        assert_eq!((t.refresh.is_none(), t.expires_at_ms), (true, 3_600_000));
        assert!(matches!(parse_tokens(200, r#"{"expires_in":3599}"#, 0), Err(DriveError::Google(200, _))));
        assert!(matches!(parse_tokens(400, r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#, 0), Err(DriveError::Revoked)));
        assert!(matches!(parse_tokens(401, r#"{"error":"invalid_client"}"#, 0), Err(DriveError::ClientRejected)));
        assert!(matches!(parse_tokens(400, r#"{"error":"invalid_request"}"#, 0), Err(DriveError::Google(400, ref r)) if r == "invalid_request"));
        assert!(matches!(parse_tokens(503, "<html>", 0), Err(DriveError::Google(503, _))));
    }

    #[test]
    fn only_drive_file_counts_as_granted() {
        assert!(has_scope("openid https://www.googleapis.com/auth/drive.file"));
        assert!(!has_scope("https://www.googleapis.com/auth/drive.file.extra"));
        assert!(!has_scope(""));
    }

    #[test]
    fn a_token_is_refreshed_five_minutes_early() {
        let now = 10_000_000;
        assert!(!needs_refresh(now + REFRESH_MARGIN_MS + 1, now));
        assert!(needs_refresh(now + REFRESH_MARGIN_MS, now));
        assert!(needs_refresh(now - 1, now));
        assert!(needs_refresh(0, now));
    }

    #[test]
    fn the_keychain_item_round_trips() {
        let s = Stored { refresh: "1//r".into(), folder: Some("FOLDER_id-1".into()) };
        assert!(Stored::from_json(s.to_json().as_bytes()) == Some(s));
        let s = Stored { refresh: "1//r".into(), folder: None };
        assert!(Stored::from_json(s.to_json().as_bytes()) == Some(s));
        assert!(Stored::from_json(br#"{"refresh_token":"","folder_id":"x"}"#).is_none());
        assert!(Stored::from_json(b"junk").is_none());
        // A folder id that couldn't be a Drive id is dropped (found again later).
        assert!(Stored::from_json(br#"{"refresh_token":"r","folder_id":"../x"}"#).is_some_and(|s| s.folder.is_none()));
    }

    #[test]
    fn errors_are_sorted_as_the_research_table_says() {
        let reason = |r: &str| format!(r#"{{"error":{{"code":403,"message":"m","errors":[{{"domain":"usageLimits","reason":"{r}"}}]}}}}"#);
        assert_eq!(verdict(Call::Chunk, 403, &reason("storageQuotaExceeded")), Verdict::Fail(DriveError::Quota));
        assert_eq!(verdict(Call::Initiate, 403, &reason("storageQuotaExceeded")), Verdict::Fail(DriveError::Quota));
        assert_eq!(verdict(Call::Chunk, 403, &reason("rateLimitExceeded")), Verdict::Retry);
        assert_eq!(verdict(Call::Folder, 403, &reason("userRateLimitExceeded")), Verdict::Retry);
        assert_eq!(verdict(Call::Initiate, 403, &reason("domainPolicy")), Verdict::Fail(DriveError::DomainPolicy));
        assert_eq!(verdict(Call::Share, 403, &reason("cannotShareTeamDriveWithNonGoogleAccounts")), Verdict::Fail(DriveError::SharingBlocked));
        assert_eq!(verdict(Call::Share, 403, "<html>"), Verdict::Fail(DriveError::SharingBlocked));
        assert_eq!(verdict(Call::Share, 403, &reason("rateLimitExceeded")), Verdict::Retry);
        assert_eq!(verdict(Call::Folder, 403, &reason("insufficientFilePermissions")), Verdict::Fail(DriveError::Google(403, "insufficientFilePermissions".into())));
        for call in [Call::Folder, Call::Initiate, Call::Chunk, Call::Share] {
            assert_eq!(verdict(call, 401, r#"{"error":{"errors":[{"reason":"authError"}]}}"#), Verdict::Refresh);
            assert_eq!(verdict(call, 429, ""), Verdict::Retry);
            assert_eq!(verdict(call, 503, ""), Verdict::Retry);
        }
        assert_eq!(verdict(Call::Chunk, 404, ""), Verdict::Restart);
        assert_eq!(verdict(Call::Chunk, 400, ""), Verdict::Restart);
        assert_eq!(verdict(Call::Initiate, 404, &reason("notFound")), Verdict::Restart);
        assert_eq!(verdict(Call::FolderCheck, 404, &reason("notFound")), Verdict::Restart);
        assert!(matches!(verdict(Call::Folder, 404, ""), Verdict::Fail(_)));
        assert_eq!(verdict(Call::Initiate, 400, &reason("badRequest")), Verdict::Fail(DriveError::Google(400, "badRequest".into())));
        assert_eq!(verdict(Call::Share, 404, ""), Verdict::Fail(DriveError::Google(404, "error".into())));
        // The newer error shape: details[].reason, then status.
        assert_eq!(google_reason(r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","details":[{"reason":"RATE_LIMIT_EXCEEDED"}]}}"#).as_deref(), Some("RATE_LIMIT_EXCEEDED"));
        assert_eq!(google_reason(r#"{"error":{"code":403,"status":"PERMISSION_DENIED"}}"#).as_deref(), Some("PERMISSION_DENIED"));
        assert_eq!(google_reason(r#"{"error":"invalid_grant"}"#).as_deref(), Some("invalid_grant"));
        assert_eq!(google_reason("nope"), None);
        // Messages never carry more than the status and Google's word.
        assert_eq!(DriveError::Google(418, "teapot".into()).message(), "Google Drive answered 418 (teapot).");
        assert!(DriveError::Revoked.disconnects() && DriveError::AuthExpired.disconnects() && !DriveError::Quota.disconnects());
    }

    #[test]
    fn backoff_doubles_up_to_a_minute_with_jitter() {
        assert_eq!(backoff_ms(0, 0), 1000);
        assert_eq!(backoff_ms(1, 0), 2000);
        assert_eq!(backoff_ms(5, 0), 32_000);
        assert_eq!(backoff_ms(6, 0), 60_000);
        assert_eq!(backoff_ms(40, 0), 60_000);
        assert_eq!(backoff_ms(0, 1999), 1999);
    }

    #[test]
    fn the_folder_is_found_by_its_app_property() {
        let url = folder_search_url();
        assert!(url.starts_with("https://www.googleapis.com/drive/v3/files?q=mimeType%20%3D%20%27application%2Fvnd.google-apps.folder%27%20and%20appProperties%20has%20%7B%20key%3D%27vinny%27%20and%20value%3D%27uploads%27%20%7D%20and%20trashed%20%3D%20false&"));
        assert!(url.ends_with("&spaces=drive&fields=files%28id%29&pageSize=1"));
        let body: Value = serde_json::from_str(&folder_create_body()).unwrap();
        assert_eq!(body["name"], FOLDER_NAME);
        assert_eq!(body["mimeType"], FOLDER_MIME);
        assert_eq!(body["appProperties"]["vinny"], "uploads");
        assert_eq!(parse_first_id(r#"{"files":[{"id":"abc_D-1"},{"id":"z"}]}"#).as_deref(), Some("abc_D-1"));
        assert_eq!(parse_first_id(r#"{"files":[]}"#), None);
        assert_eq!(parse_first_id(r#"{"files":[{"id":"a/b"}]}"#), None);
        assert_eq!(parse_id(r#"{"id":"F1"}"#).as_deref(), Some("F1"));
        assert_eq!(parse_id(r#"{"kind":"x"}"#), None);
    }

    #[test]
    fn the_upload_starts_in_the_folder_and_only_on_googles_host() {
        let body: Value = serde_json::from_str(&initiate_body("clip.mp4", "F1")).unwrap();
        assert_eq!((body["name"].as_str(), body["parents"][0].as_str()), (Some("clip.mp4"), Some("F1")));
        let body: Value = serde_json::from_str(&initiate_body("a/b\nc", "F1")).unwrap();
        assert_eq!(body["name"], "a_b_c");
        let body: Value = serde_json::from_str(&initiate_body(" ", "F1")).unwrap();
        assert_eq!(body["name"], "upload");
        assert!(initiate_url().starts_with("https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&fields="));
        let uri = "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&upload_id=xa298sd_sdlkj2";
        assert_eq!(session_uri(Some(uri)).as_deref(), Some(uri));
        assert_eq!(session_uri(Some("https://evil.example/upload/")), None);
        assert_eq!(session_uri(Some("http://www.googleapis.com/upload/x")), None);
        assert_eq!(session_uri(None), None);
    }

    #[test]
    fn chunks_are_multiples_of_256_kib() {
        assert_eq!(chunk_len(CHUNK), 8 * 1024 * 1024);
        assert_eq!(chunk_len(1), QUANTUM);
        assert_eq!(chunk_len(QUANTUM * 3 + 5), QUANTUM * 3);
        let total = CHUNK * 2 + 1000;
        let mut s = Session::new(total, CHUNK);
        assert_eq!(s.next(), Some((0, CHUNK)));
        assert_eq!(s.content_range(0, CHUNK), format!("bytes 0-{}/{total}", CHUNK - 1));
        assert_eq!(s.on_answer(308, Some(&format!("bytes=0-{}", CHUNK - 1)), ""), Step::More);
        assert_eq!(s.next(), Some((CHUNK, CHUNK)));
        // Google kept less than was sent: go on from what it has.
        assert_eq!(s.on_answer(308, Some("bytes=0-262143"), ""), Step::More);
        assert_eq!(s.next(), Some((QUANTUM, CHUNK)));
        assert_eq!(s.progress(), (QUANTUM, total));
        // No Range: nothing arrived.
        assert_eq!(s.on_answer(308, None, ""), Step::More);
        assert_eq!(s.next(), Some((0, CHUNK)));
        s.received = CHUNK * 2;
        assert_eq!(s.next(), Some((CHUNK * 2, 1000)));
        assert_eq!(s.content_range(CHUNK * 2, 1000), format!("bytes {}-{}/{total}", CHUNK * 2, total - 1));
        assert_eq!(s.on_answer(200, None, r#"{"id":"F2","mimeType":"video/mp4","size":"16778216"}"#), Step::Done(DriveFile { id: "F2".into(), mime: Some("video/mp4".into()), size: Some(16_778_216) }));
        assert_eq!(s.next(), None);
        assert_eq!(s.status_range(), format!("bytes */{total}"));
    }

    #[test]
    fn a_session_answers_errors() {
        let mut s = Session::new(10 * QUANTUM, CHUNK);
        s.received = QUANTUM;
        assert_eq!(s.on_answer(401, None, ""), Step::Refresh);
        assert_eq!(s.on_answer(503, None, ""), Step::Retry);
        assert_eq!(s.received, QUANTUM, "a retry keeps what Google has");
        assert_eq!(s.on_answer(404, None, ""), Step::Restart);
        assert_eq!(s.received, 0);
        assert_eq!(s.on_answer(403, None, r#"{"error":{"errors":[{"reason":"storageQuotaExceeded"}]}}"#), Step::Fail(DriveError::Quota));
        assert_eq!(s.on_answer(308, Some("bytes=0-99999999999"), ""), Step::Fail(DriveError::Google(308, "badRange".into())));
        assert_eq!(s.on_answer(201, None, "{}"), Step::Fail(DriveError::Google(201, "noFile".into())));
        assert_eq!(parse_range(Some("bytes=5-9")), None);
        assert_eq!(parse_range(Some("junk")), None);
        assert_eq!(parse_range(Some("bytes=0-0")), Some(1));
    }

    #[test]
    fn an_empty_file_is_finished_with_a_status_put() {
        let s = Session::new(0, CHUNK);
        assert_eq!(s.next(), None);
        assert_eq!(s.content_range(0, 0), "bytes */0");
    }

    #[test]
    fn each_kind_gets_the_link_the_embeds_note_recommends() {
        assert_eq!(MediaKind::of("image/jpeg"), MediaKind::Image);
        assert_eq!(MediaKind::of("IMAGE/PNG; charset=binary"), MediaKind::Image);
        assert_eq!(MediaKind::of("video/quicktime"), MediaKind::Video);
        assert_eq!(MediaKind::of("video/x-matroska"), MediaKind::Other);
        assert_eq!(MediaKind::of("application/zip"), MediaKind::Other);
        assert_eq!(share_link(MediaKind::Image, "ID1", 50 << 20), "https://lh3.googleusercontent.com/d/ID1");
        assert_eq!(share_link(MediaKind::Video, "ID2", SCAN_LIMIT), "https://drive.usercontent.google.com/download?id=ID2&export=view");
        assert_eq!(share_link(MediaKind::Video, "ID2", SCAN_LIMIT + 1), "https://drive.usercontent.google.com/download?id=ID2&export=view&confirm=t");
        assert_eq!(share_link(MediaKind::Other, "ID3", 1), "https://drive.google.com/file/d/ID3/view");
        assert_eq!(mime_for_name("Clip.MOV"), "video/quicktime");
        assert_eq!(mime_for_name("a.tar.gz"), "application/octet-stream");
        assert_eq!(mime_for_name("noext"), "application/octet-stream");
        assert_eq!(permission_url("F1"), "https://www.googleapis.com/drive/v3/files/F1/permissions?fields=id");
        let p: Value = serde_json::from_str(PERMISSION_BODY).unwrap();
        assert_eq!((p["type"].as_str(), p["role"].as_str(), p["allowFileDiscovery"].as_bool()), (Some("anyone"), Some("reader"), Some(false)));
    }

    #[test]
    fn ids_are_checked_before_going_in_a_url() {
        assert!(valid_id("1AbC_d-E"));
        for bad in ["", "a/b", "a?b", "a b", "a&b", "a%2F"] { assert!(!valid_id(bad), "{bad}"); }
    }

    #[test]
    fn folder_check() {
        assert_eq!(folder_check_url("abc_1-2"), format!("{FILES_ENDPOINT}/abc_1-2?fields=trashed"));
        assert!(folder_usable(r#"{"trashed": false}"#));
        assert!(!folder_usable(r#"{"trashed": true}"#));
        assert!(!folder_usable(r#"{}"#));
        assert!(!folder_usable("not json"));
    }
}
