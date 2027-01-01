//! PreviewMessage (Vencord's previewMessage): an eye in the message bar that shows what is in the
//! box, and the files waiting above it, as a message of yours that only you see.
//!
//! Research: `vault/Research/Idle Counter Preview Jump.md`.
//!
//! The message is applied to this computer's cache as a command's reply is (`inject.rs`), and
//! never sent. A waiting file has no address Discord can fetch, so a picture is served to it on
//! this computer only (127.0.0.1, under a name nobody can guess) while Vinny runs.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use crate::drive_upload::{Copied, Data};

const TAG: u64 = 0x5052_4556_0000_0000;
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

pub fn action(bar: usize) -> u64 { TAG | (bar as u64 & 0xffff) }

// ------------------------------------------------------------------ the pictures

#[derive(Clone)]
enum Picture { Bytes(Arc<Vec<u8>>), Path(PathBuf) }

impl Picture {
    /// The start of it, where its size is: a waiting video can be larger than is good to read while the window waits.
    fn head(&self) -> Option<Arc<Vec<u8>>> {
        let Picture::Path(p) = self else { return self.read() };
        let mut head = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(p).ok()?, HEAD), &mut head).ok()?;
        Some(Arc::new(head))
    }
    fn read(&self) -> Option<Arc<Vec<u8>>> {
        match self { Picture::Bytes(b) => Some(b.clone()), Picture::Path(p) => std::fs::read(p).ok().map(Arc::new) }
    }
}

/// Served: (the secret part of the address, the picture). The newest few stay.
// shortcut: a preview older than the last 32 pictures loses them; Vencord keeps them until dismissed.
static SERVED: Mutex<Vec<(String, Picture)>> = Mutex::new(Vec::new());
const KEPT: usize = 32;
/// More than a photo has before its size (its thumbnail and colour profile).
const HEAD: u64 = 4 << 20;
/// EditUsers' pictures, which stay served while Vinny runs.
static LASTING: Mutex<Vec<(String, Picture)>> = Mutex::new(Vec::new());
static PORT: OnceLock<u16> = OnceLock::new();

/// The address of `picture`, served from now.
fn serve(picture: Picture) -> Option<String> {
    let (address, secret) = new_address()?;
    let mut all = SERVED.lock().unwrap_or_else(|e| e.into_inner());
    all.push((secret, picture));
    let extra = all.len().saturating_sub(KEPT);
    all.drain(..extra);
    Some(address)
}

/// The address of bytes until 31 others were served.
pub(crate) fn serve_for_now(bytes: Vec<u8>) -> Option<String> { serve(Picture::Bytes(Arc::new(bytes))) }
/// The address of a file (or bytes) that stays served.
pub(crate) fn serve_file(path: PathBuf) -> Option<String> { lasting(Picture::Path(path)) }
pub(crate) fn serve_bytes(bytes: Vec<u8>) -> Option<String> { lasting(Picture::Bytes(Arc::new(bytes))) }
fn lasting(picture: Picture) -> Option<String> {
    let (address, secret) = new_address()?;
    LASTING.lock().unwrap_or_else(|e| e.into_inner()).push((secret, picture));
    Some(address)
}

/// An address nobody can guess, on a server that listens from now, and its secret part.
fn new_address() -> Option<(String, String)> {
    let port = match PORT.get() {
        Some(p) => *p,
        None => {
            let listener = TcpListener::bind("127.0.0.1:0").ok()?;
            let port = listener.local_addr().ok()?.port();
            std::thread::Builder::new().name("vinny-preview".into()).spawn(move || {
                for stream in listener.incoming().flatten() { let _ = catch_unwind(AssertUnwindSafe(|| answer(stream))); }
            }).ok()?;
            *PORT.get_or_init(|| port)
        }
    };
    let mut random = [0u8; 16];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").ok()?, &mut random).ok()?;
    let secret: String = random.iter().map(|b| format!("{b:02x}")).collect();
    Some((format!("http://127.0.0.1:{port}/{secret}"), secret))
}

/// One request: the picture its path names, or nothing.
fn answer(mut stream: TcpStream) {
    let wait = Some(std::time::Duration::from_secs(2));
    let _ = (stream.set_read_timeout(wait), stream.set_write_timeout(wait));
    let mut lines = BufReader::new(std::io::Read::take(&stream, 8192)).lines();
    let Some(Ok(first)) = lines.next() else { return };
    for line in lines.map_while(Result::ok) { if line.is_empty() { break; } }
    let secret = first.strip_prefix("GET /").and_then(|r| r.split([' ', '?', '#']).next()).unwrap_or_default();
    let picture = [&SERVED, &LASTING].into_iter().find_map(|all| all.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.0 == secret).map(|s| s.1.clone()));
    let Some(bytes) = picture.and_then(|p| p.read()) else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let kind = vinny::plugins::edit_users::kind_of(&bytes).unwrap_or("application/octet-stream");
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&bytes));
}

/// A PNG's, GIF's or JPEG's width, height and type.
fn size_of(b: &[u8]) -> Option<(u32, u32, &'static str)> {
    let be = |at: usize, n: usize| b.get(at..at + n).map(|s| s.iter().fold(0u32, |v, &x| v << 8 | x as u32));
    if b.starts_with(b"\x89PNG\r\n\x1a\n") { return Some((be(16, 4)?, be(20, 4)?, "image/png")); }
    if b.starts_with(b"GIF8") {
        let le = |at: usize| b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as u32);
        return Some((le(6)?, le(8)?, "image/gif"));
    }
    if !b.starts_with(b"\xff\xd8") { return None; }
    let mut at = 2;
    while *b.get(at)? == 0xff {
        let marker = *b.get(at + 1)?;
        // A start-of-frame has the size (C4, C8 and CC are something else).
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) { return Some((be(at + 7, 2)?, be(at + 5, 2)?, "image/jpeg")); }
        at += 2 + be(at + 2, 2)? as usize;
    }
    None
}

// ------------------------------------------------------------------ the message

/// A waiting file as a message's attachment. A picture gets its size and an address.
fn attachment(id: u64, name: &str, size: u64, picture: Option<((u32, u32), String)>) -> Value {
    let url = picture.as_ref().map_or(String::new(), |p| p.1.clone());
    let mut a = json!({ "id": id.to_string(), "filename": name, "size": size, "url": url, "proxy_url": url });
    if let Some(((width, height), _)) = picture {
        a["width"] = width.into();
        a["height"] = height.into();
    }
    a
}

fn files(id: u64, waiting: Vec<Copied>) -> Vec<Value> {
    waiting.into_iter().zip(1..).map(|(f, i)| {
        let picture = match f.data {
            Data::Bytes(b) => Some(Picture::Bytes(b)),
            Data::Path(p) => Some(Picture::Path(p)),
            Data::Staged | Data::None => None,
        };
        let shown = picture.and_then(|p| {
            let (w, h, _) = size_of(&p.head()?)?;
            Some(((w, h), serve(p)?))
        });
        attachment(id + i, &f.name, f.size, shown)
    }).collect()
}

/// Your message: as a command's reply only you see, with you as its author.
fn message(channel: u64, id: u64, iso: &str, author: Value, content: &str, attachments: Vec<Value>) -> Value {
    let mut message = crate::commands::clyde_message(channel, id, iso, content);
    message["author"] = author;
    message["attachments"] = attachments.into();
    message
}

/// The fields of a user that a message's author has.
fn author(user: &Value) -> Value {
    let mut author = json!({});
    for key in ["id", "username", "discriminator", "avatar", "global_name", "public_flags", "bot"] {
        if let Some(v) = user.get(key) { author[key] = v.clone(); }
    }
    author
}

/// The eye was pressed, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    if let Err(why) = catch_unwind(AssertUnwindSafe(|| unsafe { preview((action & 0xffff) as usize, window, app) })).unwrap_or(Err("Vinny failed")) {
        crate::log(&format!("preview: not shown: {why}"));
    }
}

unsafe fn preview(bar: usize, window: u64, app: u64) -> Result<(), &'static str> {
    let waiting = crate::overlay::bar_pane(bar, window, app).ok_or("the bar that was pressed isn't known")?;
    let channel = waiting.channel;
    let mut found = None;
    unsafe { crate::question::with_pane(app, &waiting, &mut |pane, cx| {
        if crate::question::pane_channel(pane) != Some(channel) { return; }
        let text = crate::drive_upload::box_text(pane, app).unwrap_or_default();
        let Some((client, ids)) = crate::drive_upload::tray(cx, channel) else { return };
        let waiting = crate::drive_upload::staged(cx, channel, &ids).unwrap_or_default();
        found = crate::gateway::me_of(client).map(|me| (me, text, waiting));
    }) }?;
    let (me, text, waiting) = found.ok_or("the box or the account can't be read")?;
    if text.is_empty() && waiting.is_empty() { return Ok(()); }
    let user = crate::raw_data::read(&crate::raw_data::Of::User(me), Some(me)).and_then(|u| serde_json::from_str::<Value>(&u.pretty()).ok()).ok_or("you aren't in Discord's cache")?;
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let id = ms.saturating_sub(1_420_070_400_000) << 22;
    let count = waiting.len();
    let message = message(channel, id, &crate::commands::iso(ms), author(&user), &text, files(id, waiting));
    crate::inject::enqueue(Some(me), "MESSAGE_CREATE", &message).map_err(|_| "Discord didn't take it")?;
    // Lengths only (D15).
    crate::log(&format!("preview: shown ({} bytes of text, {count} files)", text.len()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_start_of_a_large_file_is_read_for_its_size() {
        let path = std::env::temp_dir().join(format!("vinny-preview-{}.gif", std::process::id()));
        std::fs::write(&path, b"GIF89a\x03\0\x04\0").unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_len(HEAD * 4).unwrap();
        let head = Picture::Path(path.clone()).head().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((head.len() as u64, size_of(&head)), (HEAD, Some((3, 4, "image/gif"))));
    }

    #[test]
    fn a_preview_is_your_message_that_only_you_see() {
        let user = json!({"id": "7", "username": "me", "avatar": null, "email": "x@example.com"});
        let m = message(5, 6, "t", author(&user), "hi", vec![attachment(8, "a.txt", 3, None)]);
        assert_eq!((&m["flags"], &m["channel_id"], &m["content"]), (&json!(64), &json!("5"), &json!("hi")));
        assert_eq!(m["author"], json!({"id": "7", "username": "me", "avatar": null}), "nothing else of you");
        assert_eq!(m["attachments"][0].get("width"), None);
        let picture = attachment(8, "a.png", 3, Some(((2, 3), "http://x".into())));
        assert_eq!((&picture["width"], &picture["height"], &picture["url"]), (&json!(2), &json!(3), &json!("http://x")));
        assert!(owns(action(3)) && !crate::question::owns(action(3)) && !crate::custom_idle::owns(action(3)));
    }

    #[test]
    fn pictures_are_measured_and_served_by_their_secret_only() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([0, 0, 1, 0, 0, 0, 0, 2, 8, 6]);
        assert_eq!(size_of(&png), Some((256, 2, "image/png")));
        assert_eq!(size_of(b"GIF89a\x03\0\x04\0"), Some((3, 4, "image/gif")));
        // JPEG: an APP0 of 4 bytes, then SOF0 with height 5 and width 6.
        assert_eq!(size_of(&[0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0, 5, 0, 6]), Some((6, 5, "image/jpeg")));
        assert_eq!(size_of(b"text"), None);
        assert_eq!(size_of(&[0xff, 0xd8, 0xff]), None);

        let address = serve(Picture::Bytes(Arc::new(png.clone()))).unwrap();
        let (host, secret) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let get = |path: &str| {
            let mut s = TcpStream::connect(host).unwrap();
            write!(s, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut out = Vec::new();
            std::io::Read::read_to_end(&mut s, &mut out).unwrap();
            out
        };
        let got = get(&format!("{secret}?format=webp"));
        assert!(got.starts_with(b"HTTP/1.1 200") && got.ends_with(&png));
        assert!(get("nothing").starts_with(b"HTTP/1.1 404"));
    }
}
