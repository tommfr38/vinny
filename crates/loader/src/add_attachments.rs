//! AddAttachments (port of Vencord's): adds files to a message of yours that is already sent.
//!
//! Stable 2.0.102170; `vault/Research/AddAttachments.md`. The button in the hover toolbar is
//! `hover_bar.rs`'s. The one in the edit box goes before Discord's emoji button, which the box's
//! builder hands to [`BOX`]. A paste goes through [`PASTE_TEXT`] (any text box) or [`PASTE_CHAT`]
//! (a chat); while a message is being edited, files in it are for that message.
//!
//! The way of the files is Vencord's: Discord makes a place for each, they are put there, and one
//! PATCH names them after those the message has. Unlike Vencord, nothing is sent if an upload
//! failed, one message gets one lot at a time, and what the message has is read from Discord's
//! cache right before the PATCH, as it would lose what isn't named. Nothing is tried again.
//! No name, id or address is logged (D15).

use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{ns_string, NSData, NSString};
use serde_json::{json, Value};
use vinny::core::HttpMethod;

use crate::emoji_facts::{where_to, ChannelOf, Location, Lock, Locked, PermissionsIn, Unlock, CHANNEL, LOCK, PERMISSIONS, UNLOCK};
use crate::expression_manager::toast;
use crate::message_actions::{open_in_pane, open_in_row, Open};
use crate::message_row::{f, redraw_soon};
use crate::overlay::lock;
use crate::settings_page::Element;
use crate::{composer, ui};

type Range = (u64, u64, u64);

/// `(props) -> element` (x8): the edit box from its parts, which it takes over.
const BOX: Range = (0x39bc884, 0x39bcc94, 0x1160dc087c58e22c);
/// In its props, in words: the editor's weak handle, and the emoji button.
const BOX_EDITOR: usize = 0xf0 / 8;
const BOX_EMOJI: usize = 0x120 / 8;
/// `(text box, &[app, ..])` and `(chat pane, &[app, ..])`: the Paste action.
const PASTE_TEXT: Range = (0xa12acec, 0xa12adb4, 0x8003789d1ab0d4ed);
const PASTE_CHAT: Range = (0x3c955e4, 0x3c95644, 0xe1014fbd90d7578e);
/// `(&Client, channel) -> bytes`: how large one file may be there. Takes the cache's lock.
const LIMIT: Range = (0xbb3fe78, 0xbb40020, 0x0cc9b911cb4e4d0d);
/// Relied on: the edit box's builder and its call, what the pastes go on to, and how a JSON
/// number, an array and its memory are laid out (`expression_requests::send_json`).
const RELIED_ON: [Range; 7] = [
    (0x6777c70, 0x67783dc, 0xb4a2f4fc666db903),
    (0x3d6d44c, 0x3d6d49c, 0x8886858888261c7f),
    (0x3c970c4, 0x3c97a78, 0x99f4cb9c0427db6e),
    (0xa12707c, 0xa127460, 0x155106baa681eb29),
    (0xe9e4f0c, 0xe9e4f8c, 0xf71150189f1c36d5),
    (0x882f270, 0x882f2a4, 0x971a721eb1a4bb67),
    (0x34729d8, 0x34729e4, 0xa13db536408a911e),
];
const CALLED: [Range; 5] = [LIMIT, LOCK, UNLOCK, CHANNEL, PERMISSIONS];
const HOOKED: [Range; 3] = [BOX, PASTE_TEXT, PASTE_CHAT];

const MOST: usize = 10;
const SEND_MESSAGES: u64 = 1 << 11;
const VOICE_MESSAGE: u64 = 1 << 13;
const LABEL: &str = "Add Attachments";
const GROUP: &str = "vinny-add-attachments";
static HERE: Location = Location::of(b"vinny/add_attachments.rs\0");

static ON: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static BOX_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TEXT_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static CHAT_ORIGINAL: AtomicU64 = AtomicU64::new(0);

fn on() -> bool { ON.load(Ordering::Relaxed) && READY.load(Ordering::Acquire) }
fn say(line: &str) { crate::log(&format!("AddAttachments: {line}")); }

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on { return; }
    let open: Vec<u64> = lock(&OPEN).iter().flatten().map(|o| o.message).collect();
    for message in open { redraw_soon(message); }
}

// ------------------------------------------------------------------ what a message has

fn id(v: &Value) -> Option<u64> { v.as_u64().or_else(|| v.as_str()?.parse().ok()).filter(|i| *i != 0) }

/// The message's attachments as a PATCH names them, without those deleted that MessageLogger still
/// shows. Vencord sends all of each; these are the parts Discord lets you set, and the id.
fn kept(message: &Value, gone: &[u64]) -> Option<Vec<Value>> {
    let Some(list) = message.get("attachments").filter(|a| !a.is_null()) else { return Some(vec![]) };
    let mut kept = vec![];
    for a in list.as_array()? {
        // One that can't be named would be deleted: then there is no list.
        let id = id(&a["id"])?;
        if gone.contains(&id) { continue; }
        let mut its = json!({ "id": id.to_string() });
        for part in ["filename", "title", "description"] { if let Some(text) = a[part].as_str() { its[part] = text.into(); } }
        kept.push(its);
    }
    Some(kept)
}

/// Vencord's `canAddAttachments`, but for the count: yours, plain or a reply, no voice message.
fn takes_files(message: &Value, me: u64) -> bool {
    matches!(message["type"].as_u64(), Some(0 | 19)) && message["flags"].as_u64().unwrap_or(0) & VOICE_MESSAGE == 0 && id(&message["author"]["id"]) == Some(me)
}

/// What Discord has of a message now.
struct Now { channel: u64, takes: bool, may_send: bool, kept: Vec<Value>, limit: u64 }

/// On a thread of Vinny's own, which holds no lock of Discord's.
fn now(message: u64, me: u64) -> Option<Now> {
    static NEAR: AtomicU64 = AtomicU64::new(0);
    let near = NEAR.load(Ordering::Relaxed);
    let (channel, json, may_send, limit) = crate::forget::with_client(me, near, |client| {
        let client = client as u64;
        let (channel, json) = crate::cached_messages::message(client, near, true, message)?;
        let cache = crate::cached_messages::cache_of(client)?;
        // SAFETY: Discord's functions, checked by `install`; `client` is alive while this runs.
        let (may, limit) = unsafe {
            let may = {
                let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
                where_to(f::<ChannelOf>(CHANNEL), f::<PermissionsIn>(PERMISSIONS), locked.cache(), channel).is_ok_and(|at| at.may(SEND_MESSAGES))
            };
            (may, f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(LIMIT)(client, channel))
        };
        Some((channel, json, may, limit))
    })??;
    NEAR.store(channel, Ordering::Relaxed);
    let json: Value = serde_json::from_str(&json).ok()?;
    if id(&json["id"]) != Some(message) { return None; }
    let look = crate::message_row::look(message).unwrap_or_default();
    if look.deleted { return None; }
    Some(Now { channel, takes: takes_files(&json, me), may_send, kept: kept(&json, &look.gone)?, limit })
}

// ------------------------------------------------------------------ whether a button shows

#[derive(Clone, Copy, Default)]
struct Facts { edit: bool, hover: bool }
struct Known { facts: Facts, asked: Instant, waiting: bool }
static KNOWN: Mutex<Option<HashMap<u64, Known>>> = Mutex::new(None);
/// Asked again when drawn this long after: files and permissions come and go.
const STALE: Duration = Duration::from_secs(1);

/// Whether `message`, being drawn, has the button: in its hover toolbar, or in its edit box, where
/// Vencord doesn't ask whether you may send. The first draw waits 5 ms for the answer at most.
pub fn shows(message: u64, hover: bool) -> bool {
    if !on() { return false; }
    let Some(me) = crate::gateway::screen_account() else { return false };
    let (first, ask) = {
        let mut known = lock(&KNOWN);
        let known = known.get_or_insert_default();
        if known.len() > 256 { known.clear(); }
        let first = !known.contains_key(&message);
        let k = known.entry(message).or_insert(Known { facts: Facts::default(), asked: Instant::now(), waiting: false });
        let ask = first || !k.waiting && k.asked.elapsed() >= STALE;
        if ask { (k.asked, k.waiting) = (Instant::now(), true); }
        (first, ask)
    };
    if ask {
        let (tell, told) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let now = catch_unwind(AssertUnwindSafe(|| now(message, me))).ok().flatten();
            let edit = now.as_ref().is_some_and(|n| n.takes && n.kept.len() < MOST);
            let facts = Facts { edit, hover: edit && now.is_some_and(|n| n.may_send) };
            let changed = lock(&KNOWN).as_mut().and_then(|k| k.get_mut(&message)).is_some_and(|k| {
                k.waiting = false;
                let before = std::mem::replace(&mut k.facts, facts);
                (before.edit, before.hover) != (facts.edit, facts.hover)
            });
            if (tell.try_send(()).is_err() || !first) && changed { redraw_soon(message); }
        });
        if first { let _ = told.recv_timeout(Duration::from_millis(5)); }
    }
    let facts = lock(&KNOWN).as_ref().and_then(|k| k.get(&message)).map(|k| k.facts).unwrap_or_default();
    if hover { facts.hover } else { facts.edit }
}

// ------------------------------------------------------------------ the edit box

/// Edit boxes drawn. A place here is in the button's action.
static OPEN: Mutex<[Option<Open>; 16]> = Mutex::new([None; 16]);

fn remember(open: Open) -> usize {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut places = lock(&OPEN);
    let at = places.iter().position(|o| o.is_some_and(|o| o.editor == open.editor))
        .unwrap_or_else(|| NEXT.fetch_add(1, Ordering::Relaxed) as usize % places.len());
    places[at] = Some(open);
    at
}

/// The message whose edit box has the text box `editor`: the row being drawn, else any row's.
fn edited_with(editor: u64) -> Option<Open> {
    if let Some(open) = crate::message_row::drawing_row().and_then(|r| open_in_row(r.view, r.message)) { return Some(open); }
    if let Some(open) = lock(&OPEN).iter().flatten().find(|o| o.editor == editor) { return Some(*open); }
    static MISSED: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
    if lock(&MISSED).is_some_and(|(e, at)| e == editor && at.elapsed() < STALE) { return None; }
    let found = crate::message_row::drawn_rows().into_iter().find_map(|(message, app, row)| {
        // SAFETY: Discord's UI thread; a view taken out for an update isn't found.
        let (view, _) = unsafe { crate::question::entity(app, row) }?;
        open_in_row(view, message).filter(|o| o.editor == editor)
    });
    if found.is_none() { *lock(&MISSED) = Some((editor, Instant::now())); }
    found
}

type Draw = unsafe extern "C-unwind" fn(*mut u64) -> Element;

unsafe extern "C-unwind" fn edit_box(props: *mut u64) -> Element {
    if on() {
        let place = catch_unwind(|| {
            let open = edited_with(unsafe { props.add(BOX_EDITOR).read() })?;
            let place = remember(open);
            shows(open.message, false).then_some(place)
        }).ok().flatten();
        if let Some(place) = place {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| say("the button is in the edit box"));
            // SAFETY: the props are this call's own; the button that was there goes into the row.
            unsafe {
                let emoji = props.add(BOX_EMOJI) as *mut Element;
                let mut row = ui::div();
                ui::style(&mut row).flex_row().center().gap(4.0);
                ui::add_div(&mut row, composer::bar_button(GROUP, LABEL, false, TAG | place as u64, |button| {
                    ui::add_icon_hovered(button, "icons/CirclePlus.svg", 20.0, composer::themed("interactive-icon-default", composer::GREY),
                        GROUP, composer::themed("interactive-icon-hover", composer::GREY));
                }));
                let theirs = emoji.read();
                if theirs.0[0] != 0 { ui::add_element(&mut row, theirs); }
                emoji.write(ui::finish(row));
            }
        }
    }
    unsafe { std::mem::transmute::<u64, Draw>(BOX_ORIGINAL.load(Ordering::Relaxed))(props) }
}

const TAG: u64 = 0x564d_4146_0000_0000;
pub(crate) fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }
pub(crate) fn clicked(action: u64) {
    let open = lock(&OPEN).get((action & 0xffff_ffff) as usize).copied().flatten();
    if let Some(open) = open { choose(open.message); }
}

// ------------------------------------------------------------------ pasting

type Paste = unsafe extern "C-unwind" fn(u64, *const u64);

unsafe extern "C-unwind" fn paste_text(text_box: u64, cx: *const u64) {
    let taken = on() && catch_unwind(|| took_paste(|| unsafe {
        let (app, editor) = (*cx, *cx.add(1));
        let places = *lock(&OPEN);
        let open: Vec<Open> = places.into_iter().flatten().filter(|o| o.still(app)).collect();
        // Vencord takes a paste anywhere while a message is edited; with two of them, only its own.
        open.iter().find(|o| o.editor == editor).or(if open.len() == 1 { open.first() } else { None }).map(|o| o.message)
    })).unwrap_or(false);
    if !taken { unsafe { std::mem::transmute::<u64, Paste>(TEXT_ORIGINAL.load(Ordering::Relaxed))(text_box, cx) } }
}

unsafe extern "C-unwind" fn paste_chat(pane: u64, cx: *const u64) {
    let taken = on() && catch_unwind(|| took_paste(|| open_in_pane(pane))).unwrap_or(false);
    if !taken { unsafe { std::mem::transmute::<u64, Paste>(CHAT_ORIGINAL.load(Ordering::Relaxed))(pane, cx) } }
}

/// Takes the files of a paste for the message `edited` names. False: Discord's to handle.
fn took_paste(edited: impl FnOnce() -> Option<u64>) -> bool {
    // One press can reach the text box and its chat.
    static TAKEN: Mutex<Option<f64>> = Mutex::new(None);
    let at = crate::overlay::event_time();
    if at.is_some() && *lock(&TAKEN) == at { return true; }
    let Some(message) = edited() else { return false };
    let files = pasted();
    if files.is_empty() { return false; }
    *lock(&TAKEN) = at;
    say(&format!("{} file(s) pasted while editing", files.len()));
    add(message, files);
    true
}

enum From { Disk(PathBuf), Png(Vec<u8>), Tiff(Vec<u8>) }

/// The files on the clipboard, or its picture if there is no text with it (a copied table has both).
fn pasted() -> Vec<From> {
    // SAFETY: AppKit on the main thread.
    unsafe {
        let board: Retained<AnyObject> = msg_send![class!(NSPasteboard), generalPasteboard];
        let kinds: Retained<AnyObject> = msg_send![class!(NSArray), arrayWithObject: class!(NSURL)];
        let yes: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithBool: true];
        let only: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionaryWithObject: &*yes, forKey: ns_string!("NSPasteboardURLReadingFileURLsOnlyKey")];
        let urls: Option<Retained<AnyObject>> = msg_send![&*board, readObjectsForClasses: &*kinds, options: &*only];
        let files: Vec<From> = urls.map(|u| paths(&u)).unwrap_or_default().into_iter().filter(|p| p.is_file()).map(From::Disk).collect();
        if !files.is_empty() { return files; }
        let text: Option<Retained<NSString>> = msg_send![&*board, stringForType: ns_string!("public.utf8-plain-text")];
        if text.is_some_and(|t| t.length() > 0) { return vec![]; }
        let data = |kind: &NSString| -> Option<Vec<u8>> { let d: Option<Retained<NSData>> = msg_send![&*board, dataForType: kind]; d.map(|d| d.to_vec()).filter(|d| !d.is_empty()) };
        data(ns_string!("public.png")).map(From::Png).or_else(|| data(ns_string!("public.tiff")).map(From::Tiff)).into_iter().collect()
    }
}

/// The paths of an `NSArray` of `NSURL`s.
unsafe fn paths(urls: &AnyObject) -> Vec<PathBuf> {
    unsafe {
        let count: usize = msg_send![urls, count];
        (0..count).filter_map(|i| {
            let url: Retained<AnyObject> = msg_send![urls, objectAtIndex: i];
            let path: Option<Retained<NSString>> = msg_send![&*url, path];
            path.map(|p| p.to_string().into())
        }).collect()
    }
}

fn png(tiff: &[u8]) -> Option<Vec<u8>> {
    const PNG: usize = 4;
    // SAFETY: AppKit's picture reader, which any thread may use.
    objc2::rc::autoreleasepool(|_| unsafe {
        let rep: Option<Retained<AnyObject>> = msg_send![class!(NSBitmapImageRep), imageRepWithData: &*NSData::with_bytes(tiff)];
        let none: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
        let png: Option<Retained<NSData>> = msg_send![&*rep?, representationUsingType: PNG, properties: &*none];
        png.map(|d| d.to_vec())
    })
}

// ------------------------------------------------------------------ choosing

/// A button was pressed: macOS's window to choose files, outside this event.
pub fn choose(message: u64) {
    if !on() { return; }
    crate::send_wait::on_main(Box::new(move || {
        static CHOOSING: AtomicBool = AtomicBool::new(false);
        if CHOOSING.swap(true, Ordering::Relaxed) { return; }
        // SAFETY: AppKit on the main thread; the panel lives until its handler has run, which macOS sees to.
        unsafe {
            let panel: Retained<AnyObject> = msg_send![class!(NSOpenPanel), openPanel];
            let _: () = msg_send![&*panel, setAllowsMultipleSelection: true];
            let its = panel.clone();
            let done = RcBlock::new(move |answer: isize| {
                CHOOSING.store(false, Ordering::Relaxed);
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    if answer != 1 { return; }
                    let urls: Retained<AnyObject> = msg_send![&*its, URLs];
                    add(message, paths(&urls).into_iter().map(From::Disk).collect());
                }));
            });
            let _: () = msg_send![&*panel, beginWithCompletionHandler: &*done];
        }
    }));
}

// ------------------------------------------------------------------ uploading

/// Messages files are being added to.
static BUSY: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
struct Busy(u64);
impl Busy {
    fn begin(message: u64) -> Option<Busy> { lock(&BUSY).get_or_insert_default().insert(message).then(|| Busy(message)) }
}
impl Drop for Busy {
    fn drop(&mut self) { if let Some(b) = lock(&BUSY).as_mut() { b.remove(&self.0); } }
}

fn add(message: u64, files: Vec<From>) {
    if files.is_empty() { return; }
    let Some(me) = crate::gateway::screen_account() else { return failed("Couldn't add the attachments: no account.".into()) };
    // Two lots at once would each leave out the other's files.
    let Some(busy) = Busy::begin(message) else { return toast("Files are still being added to this message.".into()) };
    std::thread::spawn(move || {
        let _busy = busy;
        let count = files.len();
        match catch_unwind(AssertUnwindSafe(|| run(message, files, me))) {
            Ok(Ok(had)) => {
                say(&format!("{count} file(s) added to {had}"));
                toast(format!("{} added successfully!", if count == 1 { "Attachment" } else { "Attachments" }));
                // Until Discord's cache has them, the next lot would leave them out.
                for _ in 0..50 {
                    if now(message, me).is_none_or(|n| n.kept.len() >= had + count) { break; }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            Ok(Err(why)) => failed(why),
            Err(_) => failed("Couldn't add the attachments.".into()),
        }
        lock(&KNOWN).get_or_insert_default().remove(&message);
        redraw_soon(message);
    });
}

fn failed(words: String) { say("nothing was added"); toast(words); }

/// Vencord's words if `new` files are too many for a message with `there`.
fn too_many(new: usize, there: usize) -> Option<String> {
    if new + there <= MOST { return None; }
    Some(match MOST.saturating_sub(there) {
        0 => "You cannot add more attachments to this message.".into(),
        1 => "You can only add 1 more attachment to this message.".into(),
        n => format!("You can only add {n} more attachments to this message."),
    })
}

struct File { name: String, size: u64, from: From }

fn file(from: From) -> Option<File> {
    Some(match from {
        From::Disk(path) => {
            let about = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
            File { name: path.file_name()?.to_str()?.into(), size: about.len(), from: From::Disk(path) }
        }
        From::Tiff(tiff) => return file(From::Png(png(&tiff)?)),
        From::Png(bytes) => File { name: "image.png".into(), size: bytes.len() as u64, from: From::Png(bytes) },
    })
}

/// A place Discord made for a file.
#[derive(Debug, PartialEq)]
struct Place { id: Value, url: String, uploaded: String }

/// The places in Discord's reply, one per file, in the files' order.
fn places(reply: &str, files: usize) -> Option<Vec<Place>> {
    let reply: Value = serde_json::from_str(reply).ok()?;
    let list = reply["attachments"].as_array().filter(|l| l.len() == files)?;
    // The id comes back as it was sent, in the order sent; a text or a number.
    list.iter().map(|p| Some(Place {
        id: Some(&p["id"]).filter(|i| i.is_string() || i.is_u64())?.clone(),
        url: p["upload_url"].as_str().filter(|u| u.starts_with("https://"))?.into(),
        uploaded: p["upload_filename"].as_str()?.into(),
    })).collect()
}

/// What the message is to have: `kept`, then the new ones.
fn body(kept: Vec<Value>, new: &[(Place, String)]) -> Value {
    json!({ "attachments": kept.into_iter().chain(new.iter().map(|(p, name)| json!({ "id": p.id, "uploaded_filename": p.uploaded, "filename": name }))).collect::<Vec<_>>() })
}

/// Puts the file at its place. ureq's own error text has the address: it isn't kept.
fn put(place: &Place, file: &File) -> Result<(), u16> {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let agent = AGENT.get_or_init(|| ureq::AgentBuilder::new().https_only(true).redirects(0)
        .timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(60)).timeout_write(Duration::from_secs(60)).build());
    let ask = agent.put(&place.url).set("Content-Type", "application/octet-stream").set("Content-Length", &file.size.to_string());
    let answer = match &file.from {
        From::Disk(path) => {
            let open = std::fs::File::open(path).map_err(|_| 0u16)?;
            // Changed since its size was told.
            if open.metadata().map(|m| m.len()).ok() != Some(file.size) { return Err(0); }
            ask.send(std::io::Read::take(open, file.size))
        }
        From::Png(bytes) | From::Tiff(bytes) => ask.send(&bytes[..]),
    };
    match answer {
        Ok(r) if (200..300).contains(&r.status()) => Ok(()),
        Ok(r) | Err(ureq::Error::Status(_, r)) => Err(r.status()),
        Err(ureq::Error::Transport(_)) => Err(0),
    }
}

/// One request, once. The error is what to say.
fn ask(me: u64, method: HttpMethod, path: String, body: Value) -> Result<String, String> {
    let (tell, told) = mpsc::channel();
    crate::send_wait::on_main(Box::new(move || {
        let heard = tell.clone();
        // SAFETY: on the main queue.
        if let Err(why) = unsafe { crate::expression_requests::send_json(me, method, path, &body, Box::new(move |r| { let _ = heard.send(r); })) } {
            say(&format!("nothing is asked: {why}"));
            let _ = tell.send(Err(String::new()));
        }
    }));
    match told.recv_timeout(Duration::from_secs(60)) {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(why)) if !why.is_empty() => Err(format!("Couldn't add the attachments: {why}")),
        _ => Err("Couldn't add the attachments: no answer from Discord.".into()),
    }
}

/// Adds `files`; how many attachments were there. The error is what to say.
fn run(message: u64, files: Vec<From>, me: u64) -> Result<usize, String> {
    const GONE: &str = "Couldn't add the attachments: the message can't be changed.";
    let before = now(message, me).filter(|n| n.takes).ok_or(GONE)?;
    if let Some(words) = too_many(files.len(), before.kept.len()) { return Err(words); }
    let files: Vec<File> = files.into_iter().map(file).collect::<Option<_>>().ok_or("Couldn't add the attachments: a file can't be read.")?;
    // An odd limit isn't believed: then Discord's server says it.
    if (1_000_000..1 << 40).contains(&before.limit) && files.iter().any(|f| f.size > before.limit) {
        return Err(format!("Your files are too powerful. Max file size is {}, please.", crate::drive_upload::size_text(before.limit)));
    }
    toast("Uploading, this can take a while...".into());
    let wanted: Vec<Value> = files.iter().enumerate().map(|(i, f)| json!({ "filename": f.name, "file_size": f.size, "id": i.to_string() })).collect();
    let reply = ask(me, HttpMethod::Post, format!("/channels/{}/attachments", before.channel), json!({ "files": wanted }))?;
    let places = places(&reply, files.len()).ok_or("Couldn't add the attachments: Discord's answer wasn't understood.")?;
    let mut new = vec![];
    for (place, file) in places.into_iter().zip(files) {
        if let Err(status) = put(&place, &file) {
            say(&format!("an upload failed ({status})"));
            return Err("An upload failed, so the message wasn't changed.".into());
        }
        new.push((place, file.name));
    }
    // Switched off meanwhile: the message stays as it is.
    if !on() { return Err("AddAttachments was switched off: the message wasn't changed.".into()); }
    let after = now(message, me).filter(|n| n.takes && n.channel == before.channel).ok_or(GONE)?;
    if let Some(words) = too_many(new.len(), after.kept.len()) { return Err(words); }
    let had = after.kept.len();
    ask(me, HttpMethod::Patch, format!("/channels/{}/messages/{message}", after.channel), body(after.kept, &new))?;
    Ok(had)
}

// ------------------------------------------------------------------ install

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for r in HOOKED.into_iter().chain(CALLED).chain(RELIED_ON) {
        if crate::settings_menu::section_hash(m, r) != Some(r.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)); }
    }
    for r in HOOKED { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    Ok(())
}

/// After `friend_invites.rs`, `message_actions.rs` and `cached_messages.rs`, whose parts it uses.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    if !crate::message_actions::ready() || !crate::cached_messages::found() { return Err("Discord's messages can't be read".into()); }
    if !crate::expression_requests::ready() { crate::expression_requests::install(m, slide)?; }
    crate::message_row::prepare(m, slide, &CALLED)?;
    for (range, ours, original) in [(BOX, edit_box as *const () as usize, &BOX_ORIGINAL), (PASTE_TEXT, paste_text as *const () as usize, &TEXT_ORIGINAL), (PASTE_CHAT, paste_chat as *const () as usize, &CHAT_ORIGINAL)] {
        // SAFETY: each is the function its type says, by the hash.
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, ours)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    READY.store(true, Ordering::Release);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_counts_words_are_vencords() {
        assert_eq!(too_many(10, 0), None);
        assert_eq!(too_many(1, 9), None);
        assert_eq!(too_many(1, 10).unwrap(), "You cannot add more attachments to this message.");
        assert_eq!(too_many(2, 9).unwrap(), "You can only add 1 more attachment to this message.");
        assert_eq!(too_many(4, 7).unwrap(), "You can only add 3 more attachments to this message.");
    }

    #[test]
    fn only_a_plain_message_or_reply_of_yours_takes_files() {
        let m = |kind: u64, flags: u64, author: &str| json!({ "type": kind, "flags": flags, "author": { "id": author } });
        assert!(takes_files(&m(0, 0, "5"), 5) && takes_files(&m(19, 4, "5"), 5));
        assert!(!takes_files(&m(0, 1 << 13, "5"), 5), "a voice message");
        assert!(!takes_files(&m(0, 0, "6"), 5) && !takes_files(&m(7, 0, "5"), 5) && !takes_files(&json!({}), 5));
    }

    #[test]
    fn the_patch_names_every_attachment_that_is_there_then_the_new_ones() {
        let m = json!({ "attachments": [{ "id": "1", "filename": "a.png", "description": "alt", "size": 3 }, { "id": "2", "filename": "b" }, { "id": 3, "filename": "c", "description": null }] });
        let kept_now = kept(&m, &[2]).unwrap();
        assert_eq!(kept_now, [json!({ "id": "1", "filename": "a.png", "description": "alt" }), json!({ "id": "3", "filename": "c" })]);
        let reply = r#"{"attachments":[{"id":0,"upload_url":"https://x/y","upload_filename":"u/new.txt"}]}"#;
        let new: Vec<_> = places(reply, 1).unwrap().into_iter().map(|p| (p, "new.txt".to_string())).collect();
        let body = body(kept_now, &new);
        assert_eq!(body["attachments"].as_array().unwrap().len(), 3);
        assert_eq!(body["attachments"][2], json!({ "id": 0, "uploaded_filename": "u/new.txt", "filename": "new.txt" }));
        assert_eq!(kept(&json!({}), &[]), Some(vec![]));
        assert_eq!(kept(&json!({ "attachments": [{ "filename": "a" }] }), &[]), None, "one that can't be named would be deleted");
    }

    #[test]
    fn a_reply_with_a_place_missing_is_refused() {
        let one = r#"{"attachments":[{"id":"0","upload_url":"https://x","upload_filename":"f"}]}"#;
        assert!(places(one, 1).is_some() && places(one, 2).is_none());
        for bad in ["", "{}", r#"{"attachments":[{"id":"0","upload_url":"http://x","upload_filename":"f"}]}"#, r#"{"attachments":[{"id":"0","upload_url":"https://x"}]}"#] { assert!(places(bad, 1).is_none()); }
    }

    #[test]
    fn one_lot_at_a_time_for_a_message() {
        let first = Busy::begin(71).unwrap();
        assert!(Busy::begin(71).is_none() && Busy::begin(72).is_some());
        drop(first);
        assert!(Busy::begin(71).is_some());
    }

    #[test]
    #[ignore = "needs the frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let file = std::fs::read(path).unwrap();
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
        // The hover bar's icon number and the file's name are the same icon.
        let at = 0x1a43a870 - (0x88 - 0x7e) * 0x50;
        let name = u64::from_le_bytes(file[at..at + 8].try_into().unwrap()) as u32 as usize;
        assert_eq!(&file[name..name + 10], b"CirclePlus");
    }
}
