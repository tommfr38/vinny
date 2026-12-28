//! DirectFileDownload (port of Vencord's): an attachment's Download saves the file to
//! `~/Downloads` instead of opening the browser. `vault/Research/DirectFileDownload.md`.
//!
//! Four places, all Phoenix's own Download:
//! - a file card's button sends a `MessagesMsg` (variant 0x87, two strings), which
//!   `hover_bar.rs`'s delivers hand to [`pressed`];
//! - the Download among a card's hover buttons, a closure ([`TILE`]) that saves
//!   pictures and videos itself and opens any other file as a clicked link ([`LINK`]):
//!   during the closure that link is saved. Discord's "Potentially Dangerous Download"
//!   popup comes from the link, so it doesn't show, as with Vencord;
//! - the "Download" of the text preview's menu, in the chat and in the opened view:
//!   both handlers `(&closure, &id, cx)` are replaced.
//!
//! Only `https` on Discord's two CDN hosts. Anything else is Discord's, untouched;
//! a save that fails opens the browser, as Discord would have.
//!
//! Nothing is hooked unless every function still has the code measured here.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::message_row as row;
use crate::message_row::Range;

/// The text preview menu's handler in the chat: the address is the string at +0x0 [V].
const INLINE: Range = (0x66d394c, 0x66d3b58, 0x173aa8eb9f07c505);
/// The same in the opened view: it hands the strings at +0x38 and +0x50 to its download [V].
const OPENED: Range = (0x3d6d790, 0x3d6d954, 0xfbc586249a77d0c2);
/// A card's Download was clicked: `(&closure, _, window, app) -> work (x8)` [V].
const TILE: Range = (0x3ba604c, 0x3ba6108, 0xbaed6403171acaca);
/// `(address, len, window, app)`: what a clicked link does [V].
const LINK: Range = (0x723ba7c, 0x723badc, 0x04484da6069243c0);
/// A `SharedString`'s text: `(&string) -> (ptr, len)`.
const AS_STR: Range = (0xab87f04, 0xab87f40, 0x3358b26630209de8);
/// Not called: what makes and sends the file card's message.
const RELIED: [Range; 2] = [(0x7f62f54, 0x7f63320, 0x306325450843a5be), (0x7f46ae8, 0x7f46c10, 0x71b808e5dd76289e)];

/// The variant of the file card's `MessagesMsg` (its first word).
pub const MESSAGE: u64 = 0x87;

static ON: AtomicBool = AtomicBool::new(false);
static HOOKED: AtomicBool = AtomicBool::new(false);
static INLINE_WAS: AtomicU64 = AtomicU64::new(0);
static OPENED_WAS: AtomicU64 = AtomicU64::new(0);
static LINK_WAS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Inside [`TILE`].
    static CLICKED: Cell<bool> = const { Cell::new(false) };
}

/// More than Discord lets anyone upload.
const MOST_BYTES: u64 = 1 << 30;

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

fn on() -> bool { ON.load(Ordering::Relaxed) && HOOKED.load(Ordering::Relaxed) }

/// `https` on exactly one of Discord's two file hosts, with no port or user.
pub(crate) fn allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    matches!(host, "cdn.discordapp.com" | "media.discordapp.net") && !url.chars().any(|c| c.is_control() || c == ' ' || c == '\\')
}

/// The file's name from its address, safe to make in a folder: no path, no leading
/// dot, no control or direction characters, not too long.
fn file_name(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let last = path.rsplit('/').next().unwrap_or_default().as_bytes();
    let mut bytes = Vec::with_capacity(last.len());
    let mut i = 0;
    while i < last.len() {
        let escaped = (last[i] == b'%').then(|| last.get(i + 1..i + 3)).flatten()
            .filter(|h| h.iter().all(u8::is_ascii_hexdigit))
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        bytes.push(escaped.unwrap_or(last[i]));
        i += if escaped.is_some() { 3 } else { 1 };
    }
    let name: String = String::from_utf8_lossy(&bytes).chars()
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':') { '_' } else { c }).collect();
    let name = name.trim_start_matches(|c: char| c == '.' || c.is_whitespace()).trim_end();
    if name.is_empty() { return "file".into(); }
    // macOS takes 255 bytes; leave room for " (999)". The extension stays.
    let (stem, ext) = split(name);
    let ext = if ext.len() > 32 { "" } else { ext };
    let mut room = 200 - ext.len();
    while !stem.is_char_boundary(room.min(stem.len())) { room -= 1; }
    format!("{}{ext}", &stem[..room.min(stem.len())])
}

/// `a.tar.gz` -> (`a.tar`, `.gz`).
fn split(name: &str) -> (&str, &str) {
    name.rfind('.').filter(|&at| at > 0).map_or((name, ""), |at| name.split_at(at))
}

/// Gives `part` the name `name` in `folder`, or `name (1)` and so on: a file that is
/// there is never written over (a hard link fails on one).
fn keep(part: &Path, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    let (stem, ext) = split(name);
    for n in 0..1000 {
        let to = folder.join(if n == 0 { name.to_string() } else { format!("{stem} ({n}){ext}") });
        match std::fs::hard_link(part, &to) {
            Ok(()) => { let _ = std::fs::remove_file(part); return Ok(to); }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// Marks a saved file as downloaded, so macOS checks it before running it, as it
/// would have from the browser.
fn quarantine(file: &Path) {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn setxattr(path: *const u8, name: *const u8, value: *const u8, size: usize, position: u32, options: i32) -> i32;
        }
        let Ok(path) = std::ffi::CString::new(file.as_os_str().as_bytes()) else { return };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs());
        let value = format!("0081;{now:08x};Vinny;");
        if unsafe { setxattr(path.as_ptr().cast(), c"com.apple.quarantine".as_ptr().cast(), value.as_ptr(), value.len(), 0, 0) } != 0 {
            crate::log("DirectFileDownload: a saved file couldn't be marked as downloaded");
        }
    }
}

/// Streams `from` into a new file in `folder`, under a temporary name until whole.
fn write(from: impl Read, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let part = folder.join(format!(".vinny-{}-{}.part", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&part)?;
    let done = std::io::copy(&mut from.take(MOST_BYTES + 1), &mut file).and_then(|len| {
        if len > MOST_BYTES { return Err(std::io::Error::other("too large")); }
        file.flush()?;
        quarantine(&part);
        keep(&part, folder, name)
    });
    if done.is_err() { let _ = std::fs::remove_file(&part); }
    done
}

/// Saves `url` to `~/Downloads`; on failure opens it in the browser.
fn save(url: String) {
    std::thread::spawn(move || {
        // The kind of failure only: errors name the address.
        let saved = (|| {
            let folder = PathBuf::from(std::env::var_os("HOME").ok_or("no home folder")?).join("Downloads");
            let agent = ureq::AgentBuilder::new().https_only(true).redirects(0)
                .timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(60)).build();
            let answer = agent.get(&url).call().map_err(|_| "the request failed")?;
            if answer.status() != 200 { return Err("the server refused"); }
            // ureq checks the length against what the server announced.
            write(answer.into_reader(), &folder, &file_name(&url)).map_err(|_| "the file couldn't be written")
        })();
        match saved {
            Ok(_) => crate::log("DirectFileDownload: saved a file to Downloads"),
            Err(why) => {
                crate::log(&format!("DirectFileDownload: {why}; opening the browser"));
                let _ = std::process::Command::new("/usr/bin/open").arg(&url).status();
            }
        }
    });
}

/// The text of a `SharedString`, if it is one of Discord's file addresses.
unsafe fn address(string: *const u8) -> Option<String> {
    let [from, len] = row::f::<unsafe extern "C-unwind" fn(*const u8) -> [u64; 2]>(AS_STR)(string);
    if from == 0 || !(9..=4096).contains(&len) { return None; }
    let text = std::str::from_utf8(std::slice::from_raw_parts(from as *const u8, len as usize)).ok()?;
    allowed(text).then(|| text.to_string())
}

/// Saves the first of the strings at `at` that is a file's address.
unsafe fn take(of: *const u8, at: &[usize]) -> bool {
    if !on() { return false; }
    let Some(url) = at.iter().find_map(|&at| address(of.add(at))) else { return false };
    save(url);
    true
}

/// A file card's button, from the delivered message's data: whether Vinny saves the
/// file, so Discord must not see it.
pub unsafe fn pressed(data: *const u64) -> bool { take(data.cast(), &[8, 32]) }

type Select = unsafe extern "C-unwind" fn(*const u8, *const [u64; 3], u64);

/// The menu's "download": saved here, and Discord gets an id it doesn't know, so
/// it only closes the menu.
unsafe fn select(was: &AtomicU64, urls: &[usize], closure: *const u8, id: *const [u64; 3], cx: u64) {
    let original: Select = std::mem::transmute(was.load(Ordering::Relaxed) as usize);
    let download = on() && std::panic::catch_unwind(|| {
        let [from, len] = row::f::<unsafe extern "C-unwind" fn(*const [u64; 3]) -> [u64; 2]>(AS_STR)(id);
        len == 8 && std::slice::from_raw_parts(from as *const u8, 8) == b"download" && take(closure, urls)
    }).unwrap_or(false);
    if !download { return original(closure, id, cx); }
    let none = crate::settings_page::static_string("");
    original(closure, (&raw const none).cast(), cx)
}

unsafe extern "C-unwind" fn inline(closure: *const u8, id: *const [u64; 3], cx: u64) { select(&INLINE_WAS, &[0], closure, id, cx) }
unsafe extern "C-unwind" fn opened(closure: *const u8, id: *const [u64; 3], cx: u64) { select(&OPENED_WAS, &[0x38, 0x50], closure, id, cx) }

extern "C" fn clicked(_: u64, _: *const [u64; 9]) { CLICKED.set(true); }
extern "C" fn done(_: u64, _: *const [u64; 9]) { CLICKED.set(false); }

unsafe extern "C-unwind" fn link(from: *const u8, len: usize, window: u64, app: u64) {
    let original: unsafe extern "C-unwind" fn(*const u8, usize, u64, u64) = std::mem::transmute(LINK_WAS.load(Ordering::Relaxed) as usize);
    let url = (CLICKED.get() && on() && len <= 4096).then(|| std::slice::from_raw_parts(from, len))
        .and_then(|text| std::str::from_utf8(text).ok()).filter(|url| allowed(url));
    match url {
        Some(url) => save(url.to_string()),
        None => original(from, len, window, app),
    }
}

/// After `hover_bar::install`, whose delivers catch the file card's button.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::hover_bar::HOOKED.load(Ordering::Relaxed) { return Err("the hover toolbar isn't hooked".into()); }
    row::prepare(m, slide, &[INLINE, OPENED, AS_STR, TILE, LINK])?;
    row::prepare(m, slide, &RELIED)?;
    for range in [INLINE, OPENED, TILE, LINK] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, replacement, was) in [(INLINE, inline as *const () as usize, &INLINE_WAS), (OPENED, opened as *const () as usize, &OPENED_WAS),
        (LINK, link as *const () as usize, &LINK_WAS)] {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        was.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + TILE.0) as usize, 0, clicked, done)? });
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_discords_file_hosts_over_https() {
        assert!(allowed("https://cdn.discordapp.com/attachments/1/2/a.txt?ex=1&hm=2"));
        assert!(allowed("https://media.discordapp.net/attachments/1/2/a.png"));
        for no in ["http://cdn.discordapp.com/a", "https://cdn.discordapp.com.evil.test/a", "https://evil.test/https://cdn.discordapp.com/",
            "https://cdn.discordapp.com@evil.test/a", "https://cdn.discordapp.com:444/a", "https://cdn.discordapp.com\\@evil.test", "file:///etc/passwd"] {
            assert!(!allowed(no), "{no}");
        }
    }

    #[test]
    fn a_file_name_stays_in_its_folder() {
        let of = |tail: &str| file_name(&format!("https://cdn.discordapp.com/attachments/1/2/{tail}"));
        assert_eq!(of("report.final.pdf?ex=abc&is=d/e"), "report.final.pdf");
        assert_eq!(of("my%20notes.txt#x"), "my notes.txt");
        assert_eq!(of("..%2F..%2F.zshrc"), "_.._.zshrc");
        assert_eq!(of(".zshrc"), "zshrc");
        assert_eq!(of("a%E2%80%AEtxt.exe"), "atxt.exe");
        assert_eq!(of("%2e%2e"), "file");
        assert_eq!(of(""), "file");
        assert_eq!(of("100%.txt"), "100%.txt");
        let long = of(&format!("{}.txt", "é".repeat(300)));
        assert!(long.len() <= 200 && long.ends_with("é.txt"), "{}", long.len());
    }

    #[test]
    fn a_save_never_writes_over_a_file() {
        let folder = std::env::temp_dir().join(format!("vinny-download-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let one = write(&b"one"[..], &folder, "a.txt").unwrap();
        let two = write(&b"two"[..], &folder, "a.txt").unwrap();
        assert_eq!((one.file_name().unwrap().to_str(), two.file_name().unwrap().to_str()), (Some("a.txt"), Some("a (1).txt")));
        assert_eq!((std::fs::read(one).unwrap(), std::fs::read(two).unwrap()), (b"one".to_vec(), b"two".to_vec()));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2, "no temporary file left");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let data = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in [INLINE, OPENED, AS_STR, TILE, LINK].into_iter().chain(RELIED) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        for range in [INLINE, OPENED, TILE, LINK] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
