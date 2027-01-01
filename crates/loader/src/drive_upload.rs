//! FakeNitro's "Upload and Send from Drive": Discord's "too big" popup gets Vinny's own copy with
//! one more button while a Google Drive is connected; the file goes to the Drive, and the next
//! message in that channel carries its link. Google's side is `drive.rs`; the pure half (queue,
//! texts, which file goes where) is `vinny::drive_queue`, unit-tested there.
//!
//! Stable 2.0.102170 (`vault/Research/Drive Upload Phoenix.md`; the addresses:
//! `vault/Research/Port 989 Drive.md`). Discord refuses a big file at
//! one of two places, by the account's tier (`+0xbb7d390`: any paid tier skips the add's check):
//!
//! - **At the add (free accounts).** Every way of adding a file (the + button's picker, drag and
//!   drop, paste) passes the chat pane's add `+0x3c88e5c(pane, channel, &Vec<item>, &vec, cx) ->
//!   bool` with the files still there; Discord's validator refuses the whole batch if one file is
//!   over the limit, frees the items, and defers the refusal to the workspace, which shows it
//!   through `+0x7005768(&mut Workspace, &error, cx)`: the Nitro upsell (`+0x723bfec`), or the
//!   alert "upload-error" (`+0x6ed9314`) for tier 3. Steps 1 to 3 below.
//! - **At Enter (Basic, Classic, Nitro).** The files sit in Discord's tray; the send's size check
//!   (`+0xbb7d198`) refuses, the pane's answer handler `+0x3c1abac` puts the text back and defers
//!   the error to the workspace, whose closure `+0x38d87b0` shows the plain alert `+0x3abad4c`
//!   ("Your files are too powerful", "Okay"). That handler is wrapped to note the tray's files
//!   (Discord's own read, `+0xb8dacec`), the closure to mark that one call, and the alert to give
//!   Vinny the words instead, for the same popup. Its press takes the files over the limit out of
//!   the tray (Discord's own remove, the tile's ✕, `+0x3c8a0f0`) and uploads them; the others
//!   stay, and the message (its text back in the box) is sent by itself once they are done.
//!
//! 1. **The add** is wrapped: while FakeNitro runs and a Drive is connected, each file's name,
//!    size and path (or its bytes, for a pasted one) is copied before Discord's add, which moves
//!    them. A refused batch is kept for two seconds.
//! 2. **The popup** is wrapped: only for a "too big" refusal (tag 0) of a batch copied just now,
//!    some file over the limit Discord names. Discord's own function still runs, so it decides
//!    which popup (its tier and experiment lookups), but its two sinks are wrapped too and, for
//!    that one call, hand Vinny what they would have shown instead of showing it: the upsell's
//!    sizes, or the alert's own title and body (Discord's localized text, freed as its no-host
//!    branch frees it). Vinny draws its copy over the window (the root draw `question.rs` wraps)
//!    with Discord's texts, Discord's dismiss button and "Upload and Send from Drive". Every other
//!    refusal, and every other caller of the popup, is Discord's, untouched.
//! 3. **The press** starts the uploads (a pasted file is written to a private file first) and
//!    puts the files Discord dropped along with them back into its tray (Discord's own pasted-
//!    file add, in the same pane update Hold On uses). The popup waits for Google's first good
//!    answer, at most five seconds (on a thread: the UI never waits), then closes; an error
//!    before that shows in it.
//! 4. **The send.** The files wait for the next message in their channel (`vinny::drive_queue`).
//!    Enter there while they upload holds the message (`send_hook.rs`, before the plugins); once
//!    they are done Vinny presses Enter again for the user (Discord's own submit in a pane
//!    update, from the main queue) and the send hook adds the links. An empty box doesn't reach
//!    the send hook at all (Discord's submit stops at "nothing to send", `+0x3c70558`), so the
//!    submit is wrapped too: with files waiting and an empty box, the links are put in the box
//!    (Discord's own `replace_text_in_range`, what typing does) and the submit runs again.
//!    The resend goes only to the pane it was added in, still showing that channel, in a live
//!    window; otherwise the links wait for the user's next Enter in that channel. Never another.
//! 5. **The chip** above the chat box says what waits and how far it is, with a ✕ to take it off.
//!
//! With FakeNitro off or no Drive connected every hook passes straight through: Discord as it was
//! (D25). D15: no name, path, link or text is logged; counts and sizes only.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vinny::core::Outgoing;
use vinny::drive_queue::{self as dq, AtEnter, Held, Queue, Refused};

use crate::question::Waiting;
use crate::send_wait::{on_main, Place};
use crate::ui;

type Range = (u64, u64, u64);

/// The chat pane's add of new files, `(pane, channel, &Vec<item>, &vec, cx) -> added`. Wrapped.
const PANE_ADD: Range = (0x3c88e5c, 0x3c890b4, 0xafd11ad71b9be484);
/// The workspace's "show this upload error", `(&mut Workspace, &error, cx)`. Wrapped.
const SHOW_ERROR: Range = (0x7005768, 0x70058b0, 0xf14fed11532b2b00);
/// Its two sinks: the upsell `(workspace, &{max, premium max, .., kind}, Option<Rc>, _, cx)` and the
/// alert `(workspace, id, id len, &title String, &body String, &button, cx)`. Wrapped.
const UPSELL_OPEN: Range = (0x723bfec, 0x723c0b8, 0x31b05c573f5f1833);
const ALERT_OPEN: Range = (0x6ed9314, 0x6ed9480, 0x03ea11697ca47ca8);
/// The chat pane's submit, what Enter does: `(pane, flag, window, cx)`. Wrapped.
const SUBMIT: Range = (0x3c6ff0c, 0x3c70734, 0x96658ed45f81edaf);
/// The send-time route (accounts with any paid tier: their add skips the per-file check,
/// `+0xbb7d390`). The chat pane's handling of its send task's answer, `(pane, channel, &answer,
/// _, _, cx)`: answer tag 1 is a refusal, Discord's error at +8 (its tag byte; the limit at
/// +0x10), the text it puts back at +0x20. Wrapped.
const PANE_ANSWER: Range = (0x3c1abac, 0x3c1ae40, 0x085b97e2b3fdc547);
/// The workspace's alert for that refusal, a deferred closure's call `(env, &mut Workspace,
/// vtable, app)`; the env's first word points at the error (tag byte, limit at +8). Wrapped.
const SEND_ERROR: Range = (0x38d87b0, 0x38d88dc, 0x48fda3153c5fe8cb);
/// Its sink, the plain alert with Discord's "Okay": `(&mut Workspace, title, body, cx)`, owning
/// both Strings (its no-host branch frees them). Wrapped.
const SEND_ALERT: Range = (0x3abad4c, 0x3abae50, 0x91f648a9a1b184e3);
/// `RichTextState::replace_text_in_range(&mut state, &Option<Range>, text, len, window, &cx)`
/// and `Entity::downgrade(&entity) -> WeakEntity`: what typing in the box calls.
const TEXT_REPLACE: Range = (0xa232b4c, 0xa232f84, 0xea8c7c34b2a9b02a);
const DOWNGRADE: Range = (0xab29d18, 0xab29d50, 0xd4eeebe9097f943f);
/// Bytes as Discord writes a size ("10 MB"): `(bytes) -> String` through x8.
const FORMAT_SIZE: Range = (0xd23da64, 0xd23dd70, 0xd2581cccaf9260ab);
/// Discord's free `(ptr, size, align)`, for the alert's strings Vinny takes.
const FREE: Range = (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3);
/// The files in Discord's tray for a channel, `(&client, channel) -> Vec<entry>` through x8
/// (uploads.rs: a clone under the store's lock), and that Vec's drop `(&mut Vec)`.
const STAGED: Range = (0xb8dacec, 0xb8daea8, 0x120f6adb6ee3f344);
const STAGED_DROP: Range = (0x3a7a69c, 0x3a7a6d8, 0xa7d202fc4374be63);
/// The client, as the pane reaches it: `global(&cx)`, then `(global) -> &client`.
const CLIENT: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// The chat pane's remove of a file from its tray (the tile's ✕), `(pane, id, cx)`.
const TRAY_REMOVE: Range = (0x3c8a0f0, 0x3c8a188, 0x5ddeba2acdd67be3);
/// Relied on, not called: the validator (tag 0 = too big, the limit at +8), the add's wrapper,
/// the defer of the error, its closure and the workspace call, the error's (title, body) and the
/// "upsell or not" check the popup runs, and the root draw's caller (a window's root is the
/// Workspace). Then the send-time route: the remove the tray's ✕ calls and the store's remove
/// (by the id at +0x400), the defer of the send's refusal and its closure, the native size check
/// and its error, the "skip the add's check" switch (any paid tier), the send check's choice, the
/// send, the text put back, and the clone of a tray entry (name +0x1e8, size +0x388, data
/// +0x3b8/+0x3c0, id +0x400) into the 0x418-byte entries `STAGED` hands out; the remove's
/// store call (slot 0x68) and the alert's host lookup. New on this build: the function the send's
/// alert goes through (it makes the texts), and the upsell's title by kind (`UPSELL_KIND`).
const MEANING: [Range; 25] = [
    (0xd23ef50, 0xd23f01c, 0x1dfb9205325a528a),
    (0x60ba49c, 0x60ba52c, 0x25b2507f95180f00),
    (0x37d69d4, 0x37d6a58, 0xcf644e97a37cefe9),
    (0x3904dd8, 0x3904f34, 0x2589fdb3fdd7f09f),
    (0x38d4060, 0x38d418c, 0xcbb82c02166891b3),
    (0x92676a4, 0x92676b4, 0xc2a4b8169d1167da),
    (0xd20be48, 0xd20c8d0, 0x5654c0e5fc8e7120),
    (0xd20be30, 0xd20be48, 0x54a2a596d3cb556b),
    (0x4ff07e4, 0x4ff0924, 0x0be2fd664c3db475),
    (0xb8db090, 0xb8db280, 0x8aa7fe3ba0b9d2d3),
    (0xaf65d10, 0xaf65e30, 0x69e8bba1f29dd449),
    (0x37d7a5c, 0x37d7ae0, 0x33cd4b9390bd864f),
    (0x3907ff4, 0x3908150, 0x61fe3e0d6b6462c0),
    (0xbb7d198, 0xbb7d390, 0x1162f24876362e0e),
    (0xbb7c974, 0xbb7cb80, 0x881a9fea8557e6c0),
    (0xbb7d390, 0xbb7d560, 0x8f17a30e2b67550d),
    (0xaf6e0f8, 0xaf6e4dc, 0x3c68e6e6d08d10ed),
    (0x3c1a7a0, 0x3c1abac, 0xf01d0ca0e60bc51f),
    (0x3c716f4, 0x3c719b0, 0x26855379b352379d),
    (0xc0dfad4, 0xc0e0c34, 0x1615580eaf594daa),
    (0xbebe8e8, 0xbebe9d8, 0x0729db8a84a5daed),
    (0xaf6dab8, 0xaf6dbcc, 0xaab2c58d10cedaeb),
    (0x7005ed8, 0x7005f98, 0x0dd024502aabd146),
    (0x3c64fec, 0x3c65060, 0xd08b9f24bf38eb4a),
    (0x91417f8, 0x9141a9c, 0x97d64659f0ca448f),
];
const WRAPPED: [Range; 8] = [PANE_ADD, SHOW_ERROR, UPSELL_OPEN, ALERT_OPEN, SUBMIT, PANE_ANSWER, SEND_ERROR, SEND_ALERT];
const CALLED: [Range; 9] = [TEXT_REPLACE, DOWNGRADE, FORMAT_SIZE, FREE, STAGED, STAGED_DROP, CLIENT, CLIENT_REF, TRAY_REMOVE];

/// A file in the add's `Vec` (0x3c8 bytes): its name (String), size, what holds its data (0:
/// bytes in memory, else a path) and that `Arc` (its bytes or path at +0x18, length +0x20).
const ITEM: u64 = 0x3c8;
const ITEM_NAME: u64 = 0x1e8;
const ITEM_SIZE: u64 = 0x388;
const ITEM_DATA_TAG: u64 = 0x3b8;
const ITEM_DATA: u64 = 0x3c0;
const ARC_DATA: u64 = 0x18;
/// A file in Discord's tray, as `STAGED` hands it out (0x418 bytes): the add's item, then its id.
const STAGED_ITEM: u64 = 0x418;
const STAGED_ID: u64 = 0x400;
/// The send task's answer: tag 1 (refused), the error's tag byte at +8 and its limit at +0x10.
const ANSWER_REFUSED: u64 = 1;
const ANSWER_ERROR: u64 = 0x8;
const ANSWER_LIMIT: u64 = 0x10;
/// The error: its tag byte (0: a file over the limit), and the limit at +8.
const ERROR_LIMIT: u64 = 0x8;
/// What the upsell is about, for an upload: `{max, Nitro's max, .., kind byte at +0x38}`, kind 3
/// (what its title function `+0x91417f8` reads). And the alert's id.
const UPSELL_KIND: u64 = 0x38;
const UPSELL_UPLOAD: u8 = 3;
const ALERT_ID: &[u8] = b"upload-error";
/// The chat pane's box: its `Entity<RichTextState>` (submit reads it there, +0x3c70014), whose
/// text is at +0x38 (pointer) and +0x40 (length), checked by this TypeId.
const PANE_BOX: u64 = 0x1a80;
const BOX_TEXT: u64 = 0x38;
const RICH_TEXT: [u64; 2] = [0x3506f3ce1040e63f, 0x960ca65a8c998c7a];
/// No name or path is near this long.
const SANE: usize = 1 << 16;

type PaneAdd = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> u32;
type ShowError = unsafe extern "C-unwind" fn(u64, u64, u64);
type UpsellOpen = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64);
type AlertOpen = unsafe extern "C-unwind" fn(u64, *const u8, usize, *mut Owned, *mut Owned, u64, u64);
type Submit = unsafe extern "C-unwind" fn(u64, u64, u64, u64);
type TextReplace = unsafe extern "C-unwind" fn(u64, *const [u64; 3], *const u8, usize, u64, *const [u64; 5]);
type Downgrade = unsafe extern "C-unwind" fn(u64) -> [u64; 4];
type FormatSize = unsafe extern "C-unwind" fn(u64) -> Owned;
type Free = unsafe extern "C-unwind" fn(*mut u8, usize, usize);
type TypeIdOf = unsafe extern "C-unwind" fn(u64) -> [u64; 3];
type PaneAnswer = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64);
type SendError = unsafe extern "C-unwind" fn(u64, u64, u64, u64);
type SendAlert = unsafe extern "C-unwind" fn(u64, *mut Owned, *mut Owned, u64);
type StagedRead = unsafe extern "C-unwind" fn(u64, u64) -> RawVec;
type StagedDrop = unsafe extern "C-unwind" fn(*mut RawVec);
type Client = unsafe extern "C-unwind" fn(*const [u64; 5]) -> u64;
type ClientRef = unsafe extern "C-unwind" fn(u64) -> u64;
type TrayRemove = unsafe extern "C-unwind" fn(u64, u64, *const [u64; 5]);

/// A Rust `String` as Discord lays it out.
#[repr(C)]
struct Owned { cap: usize, ptr: *mut u8, len: usize }

/// A Rust `Vec` as Discord lays it out.
#[repr(C)]
struct RawVec { cap: usize, ptr: u64, len: usize }

/// Discord's functions: the eight originals, then the nine called (in `CALLED`'s order).
static AT: [AtomicU64; 17] = [const { AtomicU64::new(0) }; 17];
const O_PANE_ADD: usize = 0;
const O_SHOW_ERROR: usize = 1;
const O_UPSELL: usize = 2;
const O_ALERT: usize = 3;
const O_SUBMIT: usize = 4;
const O_ANSWER: usize = 5;
const O_SEND_ERROR: usize = 6;
const O_SEND_ALERT: usize = 7;
const F_REPLACE: usize = 8;
const F_DOWNGRADE: usize = 9;
const F_FORMAT: usize = 10;
const F_FREE: usize = 11;
const F_STAGED: usize = 12;
const F_STAGED_DROP: usize = 13;
const F_CLIENT: usize = 14;
const F_CLIENT_REF: usize = 15;
const F_TRAY_REMOVE: usize = 16;

fn at(i: usize) -> u64 { AT[i].load(Ordering::Relaxed) }

/// FakeNitro runs (fed by the vinny thread: `native.rs`).
static ON: AtomicBool = AtomicBool::new(false);
/// Files wait for a message (the send hook's and submit's one load while none do).
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Vinny's popup is open somewhere.
static DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Vinny's own add of a file (a sticker's GIF, a file put back): not the user's.
    static OWN_ADD: Cell<bool> = const { Cell::new(false) };
    /// While Discord's popup runs for a refusal Vinny takes over: what its sink would have shown.
    static TAKING: Cell<bool> = const { Cell::new(false) };
    static TAKEN: RefCell<Option<Texts>> = const { RefCell::new(None) };
    /// While Discord's alert for a send it refused runs, for a refusal Vinny takes over.
    static TAKING_SEND: Cell<bool> = const { Cell::new(false) };
    /// The channel the send hook last saw a message for (the submit wrapper asks).
    static REACHED: Cell<Option<u64>> = const { Cell::new(None) };
    /// The channel whose links Vinny put in its empty box just now (not to be added twice).
    static IN_BOX: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Runs Vinny's own add of a file: the watch on Discord's adds leaves it alone.
pub fn own_add<T>(add: impl FnOnce() -> T) -> T {
    let before = OWN_ADD.try_with(|c| c.replace(true)).unwrap_or(false);
    let out = add();
    let _ = OWN_ADD.try_with(|c| c.set(before));
    out
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

fn say(line: impl FnOnce() -> String) { let _ = catch_unwind(AssertUnwindSafe(|| crate::log(&format!("drive upload: {}", line())))); }

fn word(at: u64) -> Option<u64> { vinny_hook::inline::safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }

/// Whether the feature may act now: FakeNitro runs and a Drive is connected.
fn enabled() -> bool { ON.load(Ordering::Relaxed) && crate::drive::is_connected() }

// ------------------------------------------------------------------ 1. the add

/// A refused file's data.
#[derive(Clone)]
pub(crate) enum Data {
    Path(PathBuf),
    Bytes(Arc<Vec<u8>>),
    /// Bytes still in Discord's tray (read when the press needs them).
    Staged,
    None,
}

/// `id`: the file's id in Discord's tray (the send-time route; 0 for a refused add).
#[derive(Clone)]
pub(crate) struct Copied { pub(crate) name: String, pub(crate) size: u64, pub(crate) data: Data, pub(crate) id: u64 }

impl Copied {
    fn refused(&self) -> Refused { Refused { size: self.size, has_data: !matches!(self.data, Data::None) } }
}

/// A batch Discord was handed: where, and its files.
#[derive(Clone)]
struct Batch { at: Instant, waiting: Waiting, app: u64, files: Vec<Copied> }

/// The last batch Discord refused.
static REFUSED: Mutex<Option<Batch>> = Mutex::new(None);

/// The files in Discord's `Vec<item>`, read before Discord moves them. `None` if they aren't
/// what Vinny knows (then nothing is offered).
unsafe fn copy_items(items: u64) -> Option<Vec<Copied>> {
    let (ptr, len) = (word(items + 8)?, word(items + 16)?);
    if len == 0 || len > 64 { return None; }
    (0..len).map(|i| copy_item(ptr + i * ITEM, true)).collect()
}

/// One file (an add's item, or the same layout in a tray entry). `bytes`: read a pasted file's
/// bytes now; else they are left in Discord's tray (`Data::Staged`).
unsafe fn copy_item(item: u64, bytes: bool) -> Option<Copied> {
    let (cap, at, n) = (word(item + ITEM_NAME)?, word(item + ITEM_NAME + 8)?, word(item + ITEM_NAME + 16)?);
    let name = if n == 0 || n > cap || n as usize > SANE { String::new() } else { String::from_utf8_lossy(&vinny_hook::inline::safe_read(at, n as usize)?).into_owned() };
    let size = word(item + ITEM_SIZE)?;
    let tag = word(item + ITEM_DATA_TAG)? as u32;
    let arc = word(item + ITEM_DATA)?;
    let (data_at, data_len) = (word(arc + ARC_DATA)?, word(arc + ARC_DATA + 8)?);
    let data = if tag == 0 {
        // Bytes in memory (a pasted image): their length is the size.
        if data_len == 0 || data_len != size { Data::None }
        else if !bytes { Data::Staged }
        else { vinny_hook::inline::safe_read(data_at, data_len as usize).map_or(Data::None, |b| Data::Bytes(Arc::new(b))) }
    } else if data_len == 0 || data_len as usize > SANE {
        Data::None
    } else {
        use std::os::unix::ffi::OsStringExt;
        vinny_hook::inline::safe_read(data_at, data_len as usize).map_or(Data::None, |b| Data::Path(PathBuf::from(std::ffi::OsString::from_vec(b))))
    };
    Some(Copied { name, size, data, id: 0 })
}

/// The files in Discord's tray for `channel` (Discord's own read, under its store's lock), with
/// the bytes of the pasted ones whose ids are in `bytes_of`. A path is kept only if that file
/// still has the size Discord knows. `None`: not readable here.
///
/// # Safety
/// On Discord's UI thread, with a chat pane's Context.
pub(crate) unsafe fn staged(cx: &[u64; 5], channel: u64, bytes_of: &[u64]) -> Option<Vec<Copied>> {
    let fs = [at(F_STAGED), at(F_STAGED_DROP), at(F_CLIENT), at(F_CLIENT_REF)];
    if fs.contains(&0) { return None; }
    let read: StagedRead = std::mem::transmute(fs[0] as usize);
    let drop_vec: StagedDrop = std::mem::transmute(fs[1] as usize);
    let client: Client = std::mem::transmute(fs[2] as usize);
    let client_ref: ClientRef = std::mem::transmute(fs[3] as usize);
    let mut vec = read(client_ref(client(cx)), channel);
    let out = catch_unwind(AssertUnwindSafe(|| {
        if vec.len > 64 { return None; }
        (0..vec.len as u64).map(|i| {
            let entry = vec.ptr + i * STAGED_ITEM;
            let id = word(entry + STAGED_ID)?;
            let mut f = copy_item(entry, bytes_of.contains(&id))?;
            f.id = id;
            if let Data::Path(p) = &f.data && std::fs::metadata(p).map(|m| m.len()).ok() != Some(f.size) { f.data = Data::None; }
            Some(f)
        }).collect::<Option<Vec<Copied>>>()
    })).ok().flatten();
    drop_vec(&mut vec);
    out
}

/// The `&client` of a chat pane's Context, and the ids of the files in its tray for `channel`.
/// `None`: not readable here.
///
/// # Safety
/// As [`staged`].
pub(crate) unsafe fn tray(cx: &[u64; 5], channel: u64) -> Option<(u64, Vec<u64>)> {
    let fs = [at(F_STAGED), at(F_STAGED_DROP), at(F_CLIENT), at(F_CLIENT_REF)];
    if fs.contains(&0) { return None; }
    let read: StagedRead = std::mem::transmute(fs[0] as usize);
    let drop_vec: StagedDrop = std::mem::transmute(fs[1] as usize);
    let client: Client = std::mem::transmute(fs[2] as usize);
    let client_ref: ClientRef = std::mem::transmute(fs[3] as usize);
    let client = client_ref(client(cx));
    let mut vec = read(client, channel);
    let ids = if vec.len > 64 { None } else { (0..vec.len as u64).map(|i| word(vec.ptr + i * STAGED_ITEM + STAGED_ID)).collect() };
    drop_vec(&mut vec);
    Some((client, ids?))
}

/// Takes the file `id` off the tray, as its tile's ✕ does.
///
/// # Safety
/// In an update of `pane`, with its Context.
pub(crate) unsafe fn take_off(pane: u64, id: u64, cx: &[u64; 5]) {
    let remove = at(F_TRAY_REMOVE);
    if remove == 0 { return; }
    let remove: TrayRemove = std::mem::transmute(remove as usize);
    remove(pane, id, cx);
}

/// How many Drive files wait for a message in `channel`.
pub(crate) fn files_for(channel: u64) -> usize { if active() { lock(&QUEUE).get(channel).map_or(0, |e| e.files.len()) } else { 0 } }

/// Whether the message being sent in `channel` is the links Vinny put in its empty box itself.
pub(crate) fn links_alone(channel: u64) -> bool { IN_BOX.try_with(|c| c.get()).ok().flatten() == Some(channel) }

unsafe extern "C-unwind" fn pane_add(pane: u64, channel: u64, items: u64, other: u64, cx: u64) -> u32 {
    let original: PaneAdd = std::mem::transmute(at(O_PANE_ADD) as usize);
    let watch = !OWN_ADD.try_with(|c| c.get()).unwrap_or(true) && enabled();
    // Before Discord's add, which takes the items; no lock of Vinny's is held across it.
    let copied = if watch { catch_unwind(AssertUnwindSafe(|| copy_items(items))).ok().flatten() } else { None };
    let added = original(pane, channel, items, other, cx);
    if let Some(files) = copied {
        let refused = added & 1 == 0;
        // Keyed by the channel the pane shows (what the submit and the resend read), not by the
        // add's own argument, which isn't proven to be the same value.
        let shown = crate::question::pane_channel(pane);
        if refused && let Some(shown) = shown && let Some(waiting) = Waiting::of(Outgoing::Send, pane, shown, cx) && let Some(app) = word(cx) {
            say(|| format!("Discord refused {} file(s) ({} bytes in all); kept for its popup (the add's channel {} the pane's)", files.len(), files.iter().map(|f| f.size).sum::<u64>(), if shown == channel { "is" } else { "ISN'T" }));
            *lock(&REFUSED) = Some(Batch { at: Instant::now(), waiting, app, files });
        }
    }
    added
}

// ------------------------------------------------------------------ 2. the popup

/// What Discord's popup would have said.
enum Texts {
    /// The Nitro upsell: the max size it names, and Nitro's.
    Upsell { max: u64, premium: u64 },
    /// The "upload-error" alert: Discord's own title and body.
    Alert { title: String, body: String },
}

unsafe extern "C-unwind" fn show_error(workspace: u64, error: u64, cx: u64) {
    let original: ShowError = std::mem::transmute(at(O_SHOW_ERROR) as usize);
    // Only for a fresh copy of a batch Discord refused; taken once either way.
    let batch = if enabled() { lock(&REFUSED).take().filter(|b| b.at.elapsed() <= Duration::from_millis(dq::FRESH_MS)) } else { None };
    let Some(batch) = batch else { return original(workspace, error, cx) };
    let facts = catch_unwind(AssertUnwindSafe(|| {
        let tag = vinny_hook::inline::safe_read(error, 1)?[0];
        let limit = word(error + ERROR_LIMIT)?;
        let refused: Vec<Refused> = batch.files.iter().map(Copied::refused).collect();
        let app = word(cx)?;
        let root = word(cx + 8)?;
        Some((dq::take_over(tag, limit, &refused, batch.at.elapsed().as_millis() as u64), limit, app, root))
    })).ok().flatten();
    let Some((true, limit, app, root)) = facts else { return original(workspace, error, cx) };
    if app != batch.app { return original(workspace, error, cx); }
    let Some((window, exact)) = crate::question::window_of_root(app, root) else {
        say(|| "the window of Discord's popup isn't known; Discord shows its own".into());
        return original(workspace, error, cx);
    };
    if !crate::question::can_ask() || crate::question::is_open_in(window) || popup_in(window) {
        say(|| "Vinny can't show its popup here now; Discord shows its own".into());
        return original(workspace, error, cx);
    }
    // Discord decides which popup (its own lookups); its sink hands Vinny the words instead.
    let _ = TAKEN.try_with(|t| t.borrow_mut().take());
    let _ = TAKING.try_with(|t| t.set(true));
    original(workspace, error, cx);
    let _ = TAKING.try_with(|t| t.set(false));
    let Some(texts) = TAKEN.try_with(|t| t.borrow_mut().take()).ok().flatten() else {
        say(|| "Discord's popup took another way; it showed its own".into());
        return;
    };
    let (title, body, dismiss, which) = match texts {
        Texts::Upsell { max, premium } => {
            let (t, b) = dq::upsell_texts(&size_text(max), &size_text(premium));
            (t, b, "Close", "upsell")
        }
        Texts::Alert { title, body } => (title, body, "Got It", "alert"),
    };
    say(|| format!("Vinny's popup in place of Discord's {which} ({} file(s), limit {limit} bytes; window {})", batch.files.len(), if exact { "by its root" } else { "the only one" }));
    *lock(&DIALOG) = Some(Dialog {
        window, app, title: keep(&title), body: keep(&body), dismiss, batch, limit, at_send: false,
        state: State::Idle, put_back: false, taken: None, since: Instant::now(), going: None,
    });
    DIALOG_OPEN.store(true, Ordering::Relaxed);
    // Not now: the root is the Workspace, which is being updated right here.
    on_main(Box::new(move || unsafe { crate::question::redraw(window, app) }));
}

/// The upsell's sink: for the refusal Vinny takes over, the sizes instead of Discord's modal.
unsafe extern "C-unwind" fn upsell_open(workspace: u64, kind: u64, rc: u64, a3: u64, cx: u64) {
    if TAKING.try_with(|t| t.get()).unwrap_or(false) && rc == 0
        && vinny_hook::inline::safe_read(kind + UPSELL_KIND, 1).is_some_and(|b| b[0] == UPSELL_UPLOAD)
        && let (Some(max), Some(premium)) = (word(kind), word(kind + 8))
    {
        let _ = TAKING.try_with(|t| t.set(false));
        let _ = TAKEN.try_with(|t| *t.borrow_mut() = Some(Texts::Upsell { max, premium }));
        return;
    }
    let original: UpsellOpen = std::mem::transmute(at(O_UPSELL) as usize);
    original(workspace, kind, rc, a3, cx)
}

/// The alert's sink: for the refusal Vinny takes over, Discord's title and body (freed here as
/// its own no-host branch frees them) instead of Discord's alert.
unsafe extern "C-unwind" fn alert_open(workspace: u64, id: *const u8, id_len: usize, title: *mut Owned, body: *mut Owned, button: u64, cx: u64) {
    let ours = TAKING.try_with(|t| t.get()).unwrap_or(false) && id_len == ALERT_ID.len()
        && vinny_hook::inline::safe_read(id as u64, id_len).is_some_and(|b| b == ALERT_ID);
    if ours {
        let _ = TAKING.try_with(|t| t.set(false));
        let (t, b) = (take_owned(title), take_owned(body));
        let _ = TAKEN.try_with(|x| *x.borrow_mut() = Some(Texts::Alert { title: t, body: b }));
        return;
    }
    let original: AlertOpen = std::mem::transmute(at(O_ALERT) as usize);
    original(workspace, id, id_len, title, body, button, cx)
}

/// Copies one of Discord's Strings and frees it with Discord's free.
unsafe fn take_owned(s: *mut Owned) -> String {
    let o = s.read();
    let text = if o.len == 0 || o.len > o.cap || o.len > SANE { String::new() } else {
        vinny_hook::inline::safe_read(o.ptr as u64, o.len).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
    };
    if o.cap != 0 && o.cap <= SANE && at(F_FREE) != 0 {
        let free: Free = std::mem::transmute(at(F_FREE) as usize);
        free(o.ptr, o.cap, 1);
    }
    text
}

// ------------------------------------------------------------------ 2b. refused at Enter

/// The last send Discord refused for a file's size, with the files in its tray then.
static SEND_REFUSED: Mutex<Option<(Batch, u64)>> = Mutex::new(None);

/// The pane's handling of its send's answer: a "too big" refusal notes the tray's files (they
/// stay there; Discord puts the text back) for the alert Discord defers to the workspace.
unsafe extern "C-unwind" fn pane_answer(pane: u64, a1: u64, answer: u64, a3: u64, a4: u64, cx: u64) {
    let original: PaneAnswer = std::mem::transmute(at(O_ANSWER) as usize);
    if enabled() { let _ = catch_unwind(AssertUnwindSafe(|| note_send_refusal(pane, a1, answer, cx))); }
    original(pane, a1, answer, a3, a4, cx)
}

unsafe fn note_send_refusal(pane: u64, a1: u64, answer: u64, cx: u64) {
    if word(answer) != Some(ANSWER_REFUSED) || vinny_hook::inline::safe_read(answer + ANSWER_ERROR, 1).map(|b| b[0]) != Some(0) { return; }
    let Some(limit) = word(answer + ANSWER_LIMIT) else { return };
    let Some(shown) = crate::question::pane_channel(pane) else { return };
    let Some(words) = vinny_hook::inline::safe_read(cx, 40) else { return };
    let mut c = [0u64; 5];
    for (i, w) in words.chunks_exact(8).enumerate() { c[i] = u64::from_le_bytes(w.try_into().unwrap_or_default()); }
    let (Some(waiting), Some(files)) = (Waiting::of(Outgoing::Send, pane, shown, cx), staged(&c, shown, &[])) else {
        say(|| "Discord refused a send for a file's size; its tray couldn't be read, so Discord shows its own".into());
        return;
    };
    let over = files.iter().filter(|f| f.size > limit).count();
    say(|| format!("Discord refused a send: {} file(s) in its tray, {over} over the limit of {limit} bytes (the answer's channel {} the pane's)", files.len(), if a1 == shown { "is" } else { "ISN'T" }));
    *lock(&SEND_REFUSED) = Some((Batch { at: Instant::now(), waiting, app: c[0], files }, limit));
}

/// The workspace's alert for a send's refusal: for one noted just now, its sink hands Vinny the
/// words instead of showing them.
unsafe extern "C-unwind" fn send_error(env: u64, workspace: u64, vtable: u64, app: u64) {
    let original: SendError = std::mem::transmute(at(O_SEND_ERROR) as usize);
    let ours = enabled() && catch_unwind(AssertUnwindSafe(|| {
        let error = word(env)?;
        let tag = vinny_hook::inline::safe_read(error, 1)?[0];
        let limit = word(error + ERROR_LIMIT)?;
        let r = lock(&SEND_REFUSED);
        let (batch, noted) = r.as_ref()?;
        Some(tag == 0 && limit == *noted && batch.app == app && batch.at.elapsed() <= Duration::from_millis(dq::FRESH_MS))
    })).ok().flatten().unwrap_or(false);
    if ours { let _ = TAKING_SEND.try_with(|t| t.set(true)); }
    original(env, workspace, vtable, app);
    let _ = TAKING_SEND.try_with(|t| t.set(false));
}

/// The alert's sink: for the refusal Vinny takes over, Vinny's popup with Discord's title and body
/// (freed here, as Discord's no-host branch frees them). Anything else: Discord's alert.
unsafe extern "C-unwind" fn send_alert(workspace: u64, title: *mut Owned, body: *mut Owned, cx: u64) {
    if TAKING_SEND.try_with(|t| t.replace(false)).unwrap_or(false)
        && catch_unwind(AssertUnwindSafe(|| open_for_send(title, body, cx))).unwrap_or(false)
    {
        return;
    }
    let original: SendAlert = std::mem::transmute(at(O_SEND_ALERT) as usize);
    original(workspace, title, body, cx)
}

/// Opens Vinny's popup for the send refused just now. False, with the texts untouched: Discord's.
unsafe fn open_for_send(title: *mut Owned, body: *mut Owned, cx: u64) -> bool {
    let Some((batch, limit)) = lock(&SEND_REFUSED).take() else { return false };
    let refused: Vec<Refused> = batch.files.iter().map(Copied::refused).collect();
    if !dq::take_over(0, limit, &refused, batch.at.elapsed().as_millis() as u64) {
        say(|| "a send refused for its size, but Vinny can't upload the big file(s); Discord shows its own".into());
        return false;
    }
    let (Some(app), Some(root)) = (word(cx), word(cx + 8)) else { return false };
    if app != batch.app { return false; }
    let Some((window, exact)) = crate::question::window_of_root(app, root) else {
        say(|| "the window of Discord's alert isn't known; Discord shows its own".into());
        return false;
    };
    if !crate::question::can_ask() || crate::question::is_open_in(window) || popup_in(window) {
        say(|| "Vinny can't show its popup here now; Discord shows its own".into());
        return false;
    }
    let (title, body) = (take_owned(title), take_owned(body));
    say(|| format!("Vinny's popup in place of Discord's alert at Enter ({} of {} file(s) over the limit of {limit} bytes; window {})", dq::over_limit(&refused, limit).len(), batch.files.len(), if exact { "by its root" } else { "the only one" }));
    *lock(&DIALOG) = Some(Dialog {
        window, app, title: keep(&title), body: keep(&body), dismiss: "Okay", batch, limit, at_send: true,
        state: State::Idle, put_back: false, taken: None, since: Instant::now(), going: None,
    });
    DIALOG_OPEN.store(true, Ordering::Relaxed);
    // Not now: the root is the Workspace, which is being updated right here.
    on_main(Box::new(move || unsafe { crate::question::redraw(window, app) }));
    true
}

/// A size as Discord writes it ("10 MB").
pub(crate) fn size_text(bytes: u64) -> String {
    let f = at(F_FORMAT);
    if f != 0 {
        let format: FormatSize = unsafe { std::mem::transmute(f as usize) };
        let mut s = unsafe { format(bytes) };
        let t = unsafe { take_owned(&mut s) };
        if !t.is_empty() { return t; }
    }
    format!("{} MB", bytes / 1_000_000)
}

/// Text the dialog and chip draw: kept for good (a few short lines; Discord's text builder wants
/// it to outlive the frame).
fn keep(text: &str) -> &'static str {
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut kept = lock(&KEPT);
    if let Some(&old) = kept.iter().find(|&&k| k == text) { return old; }
    if kept.len() >= 4096 { return "…"; }
    let new: &'static str = Box::leak(text.to_string().into_boxed_str());
    kept.push(new);
    new
}

// ------------------------------------------------------------------ the dialog

#[derive(Clone, Copy, PartialEq)]
enum State {
    Idle,
    /// Uploading, waiting for Google's first good answer.
    Starting(Instant),
    /// What went wrong, to show.
    Failed(&'static str),
}

struct Dialog {
    window: u64,
    app: u64,
    title: &'static str,
    body: &'static str,
    dismiss: &'static str,
    batch: Batch,
    limit: u64,
    /// Refused at Enter: the files are in Discord's tray, its text back in the box.
    at_send: bool,
    state: State,
    /// The smaller files were put back in Discord's tray (on the first press only).
    put_back: bool,
    /// At Enter: what the first press took off Discord's tray, for another try if Google fails.
    taken: Option<(Vec<Copied>, Held)>,
    since: Instant,
    going: Option<Instant>,
}

static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);

/// Presses: a tag none of Vinny's other actions has.
const TAG: u64 = 0x4452_4956_0000_0000;
const CLOSE: u64 = TAG | 1;
const UPLOAD: u64 = TAG | 2;
const AROUND: u64 = TAG | 3;
const CARD: u64 = TAG | 4;
/// The chip's ✕: `CHIP | n`, the n-th chip drawn.
const CHIP: u64 = TAG | 0x1000;

/// Whether a press is this feature's.
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// The chips as last drawn, (window, channel), for their ✕.
static CHIPS: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

/// Whether the root draw of `window` has something of this feature's to draw. Two loads while
/// nothing waits and no popup is open.
pub fn draws_in(window: u64) -> bool {
    if !DIALOG_OPEN.load(Ordering::Relaxed) && !ACTIVE.load(Ordering::Relaxed) { return false; }
    lock(&DIALOG).as_ref().is_some_and(|d| d.window == window) || lock(&QUEUE).entries.iter().any(|e| e.place.window == window)
}

/// Whether its popup, not only the chip, is over `window`. One in another window doesn't stop a new
/// one: that window may be gone, and nothing else would end its popup.
pub fn popup_in(window: u64) -> bool { DIALOG_OPEN.load(Ordering::Relaxed) && lock(&DIALOG).as_ref().is_some_and(|d| d.window == window) }

/// Draws the chip and the popup over `screen`. True: draw the next frame too (a fade, or the
/// popup waiting on Google).
///
/// # Safety
/// From the root's draw of `window`, on Discord's UI thread.
pub unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) -> bool {
    let mut frames = false;
    // The chip, right above the chat box.
    let lines: Vec<(u64, &'static str)> = {
        let q = lock(&QUEUE);
        q.entries.iter().filter(|e| e.place.window == window).filter_map(|e| Some((e.channel, keep(&dq::chip_text(q.chip(e.channel)?))))).collect()
    };
    if !lines.is_empty() {
        let mut chips = lock(&CHIPS);
        chips.retain(|c| c.0 != window);
        let mut column = ui::column(6.0);
        ui::style(&mut column).absolute().right(16.0).bottom(76.0);
        for (channel, text) in lines {
            let n = chips.len();
            if n >= 0xfff { break; }
            chips.push((window, channel));
            let mut row = ui::div();
            ui::style(&mut row).flex_row().center().gap(10.0).padding_sides(8.0, 12.0).radius(8.0)
                .border(1.0, crate::question::outline()).background(crate::question::surface()).text_color(crate::question::ink());
            ui::block_mouse(&mut row);
            ui::add_icon(&mut row, "icons/Upload.svg", 16.0, crate::question::ink());
            crate::question::line(&mut row, text, |s| { s.text_size(13.0); });
            let mut cross = ui::div();
            ui::style(&mut cross).size(16.0, 16.0).center().justify_center();
            ui::on_press(&mut cross, CHIP | n as u64);
            ui::add_icon(&mut cross, "icons/XSmall.svg", 16.0, crate::question::ink());
            ui::add_div(&mut row, cross);
            ui::add_div(&mut column, row);
        }
        ui::add_div(screen, column);
    }
    // The popup.
    let shown = {
        let mut d = lock(&DIALOG);
        match d.as_mut().filter(|d| d.window == window && d.app == app) {
            None => None,
            Some(dlg) => {
                let (shown, still) = match dlg.going {
                    Some(since) => crate::question::fade_at(since.elapsed().as_secs_f32() * 1000.0, true),
                    None => crate::question::fade_at(dlg.since.elapsed().as_secs_f32() * 1000.0, false),
                };
                if dlg.going.is_some() && still {
                    *d = None;
                    DIALOG_OPEN.store(false, Ordering::Relaxed);
                    None
                } else {
                    frames |= !still || matches!(dlg.state, State::Starting(_));
                    Some((dlg.title, dlg.body, dlg.dismiss, dlg.state, shown))
                }
            }
        }
    };
    if let Some((title, body, dismiss, state, shown)) = shown {
        ui::add_div(screen, dialog(title, body, dismiss, state, shown));
    }
    frames
}

/// The popup: Vinny's card (as the Hold On dialog's) with Discord's words and buttons.
unsafe fn dialog(title: &'static str, body: &'static str, dismiss: &'static str, state: State, shown: f32) -> ui::Div {
    use crate::question::{line, HALF, outline, PADDING, surface, RISE, scrim, ink, WIDTH};
    let mut shade = ui::div();
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim()).opacity(shown).padding_top((1.0 - shown) * 2.0 * RISE);
    ui::block_mouse(&mut shade);
    ui::on_press(&mut shade, AROUND);
    let mut card = ui::column(0.0);
    ui::style(&mut card).width(WIDTH).padding(PADDING).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());
    ui::block_mouse(&mut card);
    ui::on_press(&mut card, CARD);
    let mut top = ui::div();
    ui::style(&mut top).flex_row().space_between();
    line(&mut top, title, |s| { s.bold().text_size(20.0); });
    let mut cross = ui::div();
    ui::style(&mut cross).size(20.0, 20.0).center().justify_center();
    ui::on_press(&mut cross, CLOSE);
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);
    line(&mut card, body, |s| { s.text_size(16.0).padding_top(16.0); });
    match state {
        State::Idle => {}
        State::Starting(since) => {
            const DOTS: [&str; 3] = ["Uploading to your Google Drive.", "Uploading to your Google Drive..", "Uploading to your Google Drive..."];
            let dots = DOTS[(since.elapsed().as_millis() / 400 % 3) as usize];
            line(&mut card, dots, |s| { s.text_size(14.0).padding_top(16.0).opacity(0.8); });
        }
        State::Failed(why) => {
            line(&mut card, why, |s| { s.text_size(14.0).padding_top(16.0).text_color(ui::Color(0.0, 0.8, 0.7, 1.0)); });
        }
    }
    let mut actions = ui::div();
    ui::style(&mut actions).flex_row().gap(8.0).padding_top(24.0);
    let upload_label = if matches!(state, State::Starting(_)) { "Uploading…" } else { "Upload and Send from Drive" };
    for (id, label, action) in [("vinny-drive-dismiss", dismiss, CLOSE), ("vinny-drive-upload", upload_label, UPLOAD)] {
        // "Upload and Send from Drive" doesn't fit half the card: the close button takes less.
        const DISMISS: f32 = 140.0;
        let mut half = ui::div();
        ui::style(&mut half).width(if action == CLOSE { DISMISS } else { 2.0 * HALF - DISMISS }).flex_column();
        let button = ui::button(id, label, action);
        let button = if action == CLOSE { ui::secondary(button) } else { button };
        ui::add_button(&mut half, button);
        ui::add_div(&mut actions, half);
    }
    ui::add_div(&mut card, actions);
    ui::add_div(&mut shade, card);
    shade
}

/// The feature's presses, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    match action {
        CARD => {}
        CLOSE | AROUND => {
            let closed = lock(&DIALOG).as_mut().filter(|d| d.window == window && d.going.is_none()).map(|d| { d.going = Some(Instant::now()); d.state });
            if let Some(state) = closed {
                say(|| match state {
                    State::Starting(_) => "popup closed; the upload goes on".into(),
                    _ => "popup closed; nothing was uploaded".into(),
                });
                unsafe { crate::question::redraw(window, app) };
            }
        }
        UPLOAD => {
            let _ = catch_unwind(AssertUnwindSafe(|| unsafe { press_upload(window, app) }));
        }
        a if a & !0xfff == CHIP => {
            let channel = lock(&CHIPS).get((a & 0xfff) as usize).filter(|c| c.0 == window).map(|c| c.1);
            if let Some(channel) = channel && let Some(e) = lock(&QUEUE).remove(channel) {
                say(|| format!("{} file(s) taken off by the user; their upload stopped and nothing waits", e.files.len()));
            }
            update_active();
            unsafe { crate::question::redraw(window, app) };
        }
        _ => {}
    }
}

/// "Upload and Send from Drive": the big files to Drive, the rest back to Discord's tray, the
/// popup waiting for Google (on a thread).
unsafe fn press_upload(window: u64, app: u64) {
    let job = {
        let mut d = lock(&DIALOG);
        let Some(dlg) = d.as_mut().filter(|d| d.window == window && d.going.is_none() && !matches!(d.state, State::Starting(_))) else { return };
        dlg.state = State::Starting(Instant::now());
        (dlg.batch.clone(), dlg.limit, std::mem::replace(&mut dlg.put_back, true), dlg.at_send, dlg.taken.clone())
    };
    let (batch, limit, put_back, at_send, taken) = job;
    crate::question::redraw(window, app);
    if at_send { return press_upload_at_send(window, app, batch, limit, taken); }
    let refused: Vec<Refused> = batch.files.iter().map(Copied::refused).collect();
    let (to_drive, back) = dq::split(&refused, limit);
    // Back to the tray, as if Discord had never refused them: its own add of a pasted file.
    if !back.is_empty() && !put_back {
        let mut put = 0;
        let mut add = |pane: u64, cx: &[u64; 5]| {
            for &i in &back {
                let f = &batch.files[i];
                let bytes = match &f.data {
                    Data::Bytes(b) => Some(b.clone()),
                    Data::Path(p) => std::fs::read(p).ok().map(Arc::new),
                    Data::Staged | Data::None => None,
                };
                if let Some(bytes) = bytes && crate::sticker_file::add_named(pane, &f.name, &bytes, cx.as_ptr() as u64) == Some(true) { put += 1; }
            }
        };
        let done = crate::question::with_pane(app, &batch.waiting, &mut add);
        say(|| format!("{put} of {} smaller file(s) put back in Discord's tray{}", back.len(), done.err().map(|e| format!(" ({e})")).unwrap_or_default()));
    }
    let jobs: Vec<Job> = to_drive.iter().map(|&i| Job::start(&batch.files[i])).collect();
    let files = jobs.iter().zip(&to_drive).map(|(j, &i)| dq::File { upload: j.clone(), size: batch.files[i].size }).collect();
    let place = Place { waiting: batch.waiting, window, app };
    lock(&QUEUE).add(batch.waiting.channel, place, files);
    update_active();
    watch();
    say(|| format!("uploading {} file(s) to Drive ({} bytes)", to_drive.len(), to_drive.iter().map(|&i| batch.files[i].size).sum::<u64>()));
    close_when_answered(jobs, window, app);
}

/// The press, for a send Discord refused: the files over the limit are taken out of Discord's
/// tray (its own remove, the tile's ✕) and go to Drive; the rest stay. The message, its text back
/// in the box, goes by itself once the uploads are done. `taken`: an earlier press took them out
/// already, and its upload failed.
unsafe fn press_upload_at_send(window: u64, app: u64, batch: Batch, limit: u64, taken: Option<(Vec<Copied>, Held)>) {
    let refused: Vec<Refused> = batch.files.iter().map(Copied::refused).collect();
    let ids: Vec<u64> = dq::over_limit(&refused, limit).into_iter().map(|i| batch.files[i].id).collect();
    let remove = at(F_TRAY_REMOVE);
    let again = taken.is_some();
    let mut got = taken;
    let mut take = |pane: u64, cx: &[u64; 5]| {
        let Some(now) = staged(cx, batch.waiting.channel, &ids) else { return };
        let files: Vec<Copied> = ids.iter().filter_map(|id| now.iter().find(|f| f.id == *id && matches!(f.data, Data::Path(_) | Data::Bytes(_))).cloned()).collect();
        // The tray changed meanwhile (a file taken off, or no longer readable): nothing is taken.
        if files.len() != ids.len() || remove == 0 { return; }
        let remove: TrayRemove = std::mem::transmute(remove as usize);
        for f in &files { remove(pane, f.id, cx); }
        // Only what Discord really took off goes to Drive (what stays would be refused again).
        let left: Vec<u64> = staged(cx, batch.waiting.channel, &[]).map(|v| v.into_iter().map(|f| f.id).collect()).unwrap_or_else(|| ids.clone());
        let files: Vec<Copied> = files.into_iter().filter(|f| !left.contains(&f.id)).collect();
        let held = dq::held_for(box_text(pane, app).is_some_and(|t| dq::blank(&t)));
        got = Some((files, held));
    };
    let done = if again { Ok(()) } else { crate::question::with_pane(app, &batch.waiting, &mut take) };
    let why = match (&done, &got) {
        (Err(why), _) => Some(*why),
        (Ok(()), None) => Some("Discord's list of files changed; nothing was uploaded."),
        (Ok(()), Some((files, _))) if files.is_empty() => Some("Discord didn't take the file off its list; nothing was uploaded."),
        _ => None,
    };
    if let Some(why) = why {
        say(|| format!("the press found nothing to upload ({} of {} file(s) taken off Discord's tray)", got.as_ref().map_or(0, |g| g.0.len()), ids.len()));
        if let Some(d) = lock(&DIALOG).as_mut().filter(|d| d.window == window && d.going.is_none()) { d.state = State::Failed(why); }
        crate::question::redraw(window, app);
        return;
    }
    let Some((files, held)) = got else { return };
    if let Some(d) = lock(&DIALOG).as_mut().filter(|d| d.window == window && d.at_send) { d.taken = Some((files.clone(), held)); }
    let jobs: Vec<Job> = files.iter().map(Job::start).collect();
    let queued = jobs.iter().zip(&files).map(|(j, f)| dq::File { upload: j.clone(), size: f.size }).collect();
    let place = Place { waiting: batch.waiting, window, app };
    {
        let mut q = lock(&QUEUE);
        q.add(batch.waiting.channel, place, queued);
        q.send_when_done(batch.waiting.channel, held);
    }
    update_active();
    watch();
    say(|| format!("uploading {} of {} file(s) to Drive ({} bytes), taken off Discord's tray; {} stay; the message goes when they are done ({})",
        files.len(), batch.files.len(), files.iter().map(|f| f.size).sum::<u64>(), batch.files.len() - files.len(),
        if held == Held::Message { "with its text" } else { "the links alone" }));
    close_when_answered(jobs, window, app);
}

/// The popup waits for Google's first good answer, at most five seconds, then closes. A failure
/// comes back through the queue's poll, which shows it in the popup (`watch`).
fn close_when_answered(jobs: Vec<Job>, window: u64, app: u64) {
    std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_millis(dq::FIRST_OK_MS);
        let mut failed = false;
        for j in &jobs {
            if let Some(Err(_)) = j.first_ok(until) { failed = true; }
        }
        if failed { return; }
        on_main(Box::new(move || {
            let closed = lock(&DIALOG).as_mut().filter(|d| d.window == window && d.going.is_none() && matches!(d.state, State::Starting(_))).map(|d| d.going = Some(Instant::now())).is_some();
            if closed {
                say(|| "Google answered (or five seconds passed); the popup closed and the upload goes on".into());
                unsafe { crate::question::redraw(window, app) };
            }
        }));
    });
}

// ------------------------------------------------------------------ the uploads

/// One file's upload: written to a private file first if it was pasted, then Google's.
#[derive(Clone)]
pub struct Job(Arc<Mutex<JobState>>);

enum JobState {
    /// A pasted file being written to Vinny's private folder.
    Writing { size: u64 },
    /// `temp`: a pasted file's private copy, deleted as soon as its upload ends.
    Uploading { upload: crate::drive::Upload, temp: Option<Temp> },
    Failed(String),
    Cancelled,
}

/// A private folder of Vinny's holding one pasted file, deleted with it.
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// Where pasted files wait for their upload: a folder only your account can read, emptied at
/// each start (nothing waits across restarts).
fn temp_root() -> Option<PathBuf> {
    #[cfg(test)]
    { Some(std::env::temp_dir().join(format!("vinny-drive-upload-test-{}", std::process::id()))) }
    #[cfg(not(test))]
    { crate::data_dir().map(|d| d.join("drive-temp")) }
}

/// Writes `bytes` as `name` in a new private folder: (folder guard, file).
fn write_temp(name: &str, bytes: &[u8]) -> Result<(Temp, PathBuf), String> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let root = temp_root().ok_or("no folder for it")?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&root).map_err(|_| "its folder couldn't be made")?;
    let mut random = [0u8; 12];
    getrandom::getrandom(&mut random).map_err(|_| "no random name")?;
    let dir = root.join(random.iter().map(|b| format!("{b:02x}")).collect::<String>());
    std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|_| "its folder couldn't be made")?;
    let temp = Temp(dir.clone());
    let path = dir.join(dq::safe_name(name));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(|_| "it couldn't be saved")?;
    f.write_all(bytes).and_then(|_| f.flush()).map_err(|_| "it couldn't be saved (is the disk full?)")?;
    Ok((temp, path))
}

impl Job {
    /// Starts the upload of `file` on a thread of its own.
    fn start(file: &Copied) -> Job {
        let job = Job(Arc::new(Mutex::new(JobState::Writing { size: file.size })));
        let (file, me) = (file.clone(), job.clone());
        std::thread::spawn(move || {
            let next = match file.data {
                Data::Path(path) => JobState::Uploading { upload: crate::drive::start_upload(path), temp: None },
                Data::Bytes(bytes) => match write_temp(&file.name, &bytes) {
                    Ok((temp, path)) => {
                        if matches!(*lock(&me.0), JobState::Cancelled) { return; }
                        JobState::Uploading { upload: crate::drive::start_upload_named(path, Some(file.name.clone())), temp: Some(temp) }
                    }
                    Err(why) => { say(|| format!("a pasted file couldn't be saved for its upload: {why}")); JobState::Failed(format!("The pasted file couldn't be saved for the upload: {why}.")) }
                },
                Data::Staged | Data::None => JobState::Failed("Vinny couldn't read this file.".into()),
            };
            let mut state = lock(&me.0);
            match (&*state, next) {
                (JobState::Cancelled, JobState::Uploading { upload, .. }) => upload.cancel(),
                (JobState::Cancelled, _) => {}
                (_, next) => *state = next,
            }
        });
        job
    }

    /// Waits for Google's first good answer (or a failure) until `until`. `None`: not yet.
    fn first_ok(&self, until: Instant) -> Option<Result<(), String>> {
        loop {
            let upload = match &*lock(&self.0) {
                JobState::Uploading { upload, .. } => Some(upload.clone()),
                JobState::Failed(why) => return Some(Err(why.clone())),
                JobState::Cancelled => return Some(Err("Stopped.".into())),
                JobState::Writing { .. } => None,
            };
            let left = until.saturating_duration_since(Instant::now());
            match upload {
                Some(u) => return u.first_ok(left).map(|r| r.map_err(|e| e.message())),
                None if left.is_zero() => return None,
                None => std::thread::sleep(Duration::from_millis(50).min(left)),
            }
        }
    }
}

impl dq::Upload for Job {
    fn state(&self) -> dq::Up {
        use crate::drive::Phase;
        match &mut *lock(&self.0) {
            JobState::Writing { size } => dq::Up::Uploading { sent: 0, total: *size },
            JobState::Failed(why) => dq::Up::Failed(why.clone()),
            JobState::Cancelled => dq::Up::Failed("Stopped.".into()),
            JobState::Uploading { upload, temp } => {
                let up = match upload.phase() {
                    Phase::Starting => dq::Up::Uploading { sent: 0, total: 0 },
                    Phase::Sending { sent, total } => dq::Up::Uploading { sent, total },
                    Phase::Sharing => dq::Up::Uploading { sent: 1, total: 1 },
                    Phase::Done(u) => dq::Up::Done(u.link),
                    Phase::Failed(e) => dq::Up::Failed(e.message()),
                };
                // Google has it (or won't): the private copy goes now.
                if !matches!(up, dq::Up::Uploading { .. }) { *temp = None; }
                up
            }
        }
    }
    fn cancel(&self) {
        let mut s = lock(&self.0);
        if let JobState::Uploading { upload, .. } = &*s { upload.cancel(); }
        // Dropping the state deletes a pasted file's private copy.
        *s = JobState::Cancelled;
    }
}

/// The files, each entry with where it was added.
static QUEUE: Mutex<Queue<Job, Place>> = Mutex::new(Queue { entries: Vec::new() });

fn update_active() { ACTIVE.store(!lock(&QUEUE).is_empty(), Ordering::Relaxed); }

/// Whether files wait for a message (the send hook's switch).
pub fn active() -> bool { ACTIVE.load(Ordering::Relaxed) && ON.load(Ordering::Relaxed) }

/// The send hook saw a message for `channel`.
pub fn reached(channel: u64) { let _ = REACHED.try_with(|r| r.set(Some(channel))); }

/// Enter in `channel` (the send hook): what waits there, holding it as `how` if it isn't done;
/// and whether Vinny put the links in the box itself just now.
pub fn at_enter(channel: u64, how: Held) -> (AtEnter, bool) {
    let (at, place) = {
        let mut q = lock(&QUEUE);
        let at = q.at_enter(channel, how);
        (at, q.get(channel).map(|e| e.place))
    };
    if at == AtEnter::Hold && let Some(p) = place { on_main(Box::new(move || unsafe { crate::question::redraw(p.window, p.app) })); }
    (at, links_alone(channel))
}

/// The message carrying `channel`'s links went on to Discord's send: the files are done.
pub fn sent(channel: u64) {
    let e = lock(&QUEUE).sent(channel);
    update_active();
    if let Some(e) = e { let (w, a) = (e.place.window, e.place.app); on_main(Box::new(move || unsafe { crate::question::redraw(w, a) })); }
}

static WATCHING: AtomicBool = AtomicBool::new(false);

/// The queue's watcher: every quarter second it looks at the uploads; a failed one is told (in
/// the popup while it waits, else as a notice), a finished one whose message waits is sent, and
/// the chips are drawn again twice a second. It ends when nothing waits.
fn watch() {
    if cfg!(test) || WATCHING.swap(true, Ordering::AcqRel) { return; }
    std::thread::spawn(|| {
        let mut tick = 0u64;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            tick += 1;
            // Drive disconnected meanwhile: nothing waits for it any more (as `follow` does).
            if ON.load(Ordering::Relaxed) && !crate::drive::is_connected() && (ACTIVE.load(Ordering::Relaxed) || DIALOG_OPEN.load(Ordering::Relaxed)) {
                stop_all("Google Drive was disconnected");
            }
            let (events, windows, empty) = {
                let mut q = lock(&QUEUE);
                let events = q.poll();
                let mut windows: Vec<(u64, u64)> = q.entries.iter().map(|e| (e.place.window, e.place.app)).collect();
                windows.dedup();
                (events, windows, q.is_empty())
            };
            update_active();
            for event in events {
                let _ = catch_unwind(AssertUnwindSafe(|| finished(event)));
            }
            if tick % 2 == 0 && !windows.is_empty() {
                on_main(Box::new(move || for (w, a) in windows { unsafe { crate::question::redraw(w, a) }; }));
            }
            if empty && !DIALOG_OPEN.load(Ordering::Relaxed) {
                WATCHING.store(false, Ordering::Release);
                // Something may have been added between the look and the store.
                if lock(&QUEUE).is_empty() || WATCHING.swap(true, Ordering::AcqRel) { return; }
            }
        }
    });
}

/// What the watcher does with one of the queue's events.
fn finished(event: dq::Event) {
    match event {
        dq::Event::Failed { channel, why, held } => {
            // While the popup for these files still waits on Google, it shows the failure.
            let in_popup = {
                let mut d = lock(&DIALOG);
                match d.as_mut().filter(|d| d.batch.waiting.channel == channel && d.going.is_none() && matches!(d.state, State::Starting(_))) {
                    Some(dlg) => { dlg.state = State::Failed(keep(&why)); Some((dlg.window, dlg.app)) }
                    None => None,
                }
            };
            say(|| format!("an upload failed; nothing was sent{}", if in_popup.is_some() { " (shown in the popup)" } else { "" }));
            match in_popup {
                Some((w, a)) => on_main(Box::new(move || unsafe { crate::question::redraw(w, a) })),
                None => {
                    let kept = if held == Held::Message { " Nothing was sent; your message is still in the box." } else { " Nothing was sent." };
                    crate::notifications::plugin("FakeNitro".into(), Some(format!("The upload to Google Drive failed: {why}{kept}")), Some(Duration::from_secs(12)));
                }
            }
        }
        dq::Event::Resend { channel, .. } => on_main(Box::new(move || unsafe {
            let Some(place) = lock(&QUEUE).get(channel).map(|e| e.place) else { return };
            crate::send_wait::when_ready(place, 0, Box::new(move |ready| resend(channel, ready)));
        })),
    }
}

/// Every upload for `channel` is done and the user had pressed Enter: Enter again, in the pane
/// they were added in, if it still shows that channel in a live window. Else the links wait for
/// the user's next Enter there.
///
/// # Safety
/// On the main queue: Discord's UI thread, outside any update.
unsafe fn resend(channel: u64, ready: Result<(), &'static str>) {
    let Some(place) = lock(&QUEUE).get(channel).map(|e| e.place) else { return };
    let submit = at(O_SUBMIT);
    if let Err(why) = ready.and(if submit == 0 { Err("Vinny can't press Enter here") } else { Ok(()) }) {
        lock(&QUEUE).not_sent(channel);
        say(|| format!("the upload is done but the message wasn't sent: {why}; Enter in that chat sends it"));
        if crate::window_refresh::is_idle(place.app, place.window) { crate::question::redraw(place.window, place.app); }
        return;
    }
    let submit: Submit = std::mem::transmute(submit as usize);
    let mut ran = |pane: u64, cx: &[u64; 5]| {
        // The box was emptied meanwhile (or Enter was pressed on an empty one): the links go alone.
        let links = match lock(&QUEUE).at_enter(channel, Held::LinksAlone) { AtEnter::Send(l) => l, _ => return };
        let in_box = box_text(pane, place.app).is_some_and(|t| dq::blank(&t)) && put_in_box(pane, place.app, place.window, &links.join("\n"));
        let _ = IN_BOX.try_with(|c| c.set(in_box.then_some(channel)));
        submit(pane, 1, place.window, cx.as_ptr() as u64);
        let _ = IN_BOX.try_with(|c| c.set(None));
    };
    let done = crate::question::with_pane(place.app, &place.waiting, &mut ran);
    let left = lock(&QUEUE).get(channel).is_some();
    if left { lock(&QUEUE).not_sent(channel); }
    update_active();
    say(|| match (&done, left) {
        (Err(why), _) => format!("the upload is done but the message wasn't sent: {why}; Enter in that chat sends it"),
        (Ok(()), true) => "the upload is done; the message isn't sent yet (a plugin works on it, or Discord says why), and Enter in that chat sends it".into(),
        (Ok(()), false) => "the upload is done; the message went with its link(s)".into(),
    });
    crate::question::redraw(place.window, place.app);
}

/// The text in a chat pane's box, if it is where Vinny knows it.
///
/// # Safety
/// On Discord's UI thread, with Discord's App.
pub(crate) unsafe fn box_text(pane: u64, app: u64) -> Option<String> {
    let (data, vtable) = rich_text(pane, app)?;
    let _ = vtable;
    let (ptr, len) = (word(data + BOX_TEXT)?, word(data + BOX_TEXT + 8)?);
    if len == 0 { return Some(String::new()); }
    if len as usize > 4 * SANE * 16 { return None; }
    vinny_hook::inline::safe_read(ptr, len as usize).and_then(|b| String::from_utf8(b).ok())
}

/// The pane's box state (`RichTextState`), checked by its type as submit checks it.
pub(crate) unsafe fn rich_text(pane: u64, app: u64) -> Option<(u64, u64)> {
    let id = word(pane + PANE_BOX)?;
    let (data, vtable) = crate::question::entity(app, id)?;
    let type_of: TypeIdOf = std::mem::transmute(word(vtable + 0x18)? as usize);
    let t = type_of(data);
    (t[..2] == RICH_TEXT).then_some((data, vtable))
}

/// Puts `text` in the pane's box in place of what is there, as typing would.
///
/// # Safety
/// Inside an update of `pane`, on Discord's UI thread, with its window.
unsafe fn put_in_box(pane: u64, app: u64, window: u64, text: &str) -> bool {
    let (replace, downgrade) = (at(F_REPLACE), at(F_DOWNGRADE));
    if replace == 0 || downgrade == 0 { return false; }
    let Some((state, _)) = rich_text(pane, app) else { return false };
    let now = box_text(pane, app).map_or(0, |t| t.encode_utf16().count() as u64);
    let downgrade: Downgrade = std::mem::transmute(downgrade as usize);
    // The box's Context: the App, then a weak handle to its state (its count left up: a few
    // bytes per send, as the settings' text fields do).
    let weak = downgrade(pane + PANE_BOX);
    let cx: [u64; 5] = [app, weak[0], weak[1], weak[2], weak[3]];
    let replace: TextReplace = std::mem::transmute(replace as usize);
    replace(state, &[1, 0, now], text.as_ptr(), text.len(), window, &cx);
    true
}

// ------------------------------------------------------------------ 4. Enter on an empty box

unsafe extern "C-unwind" fn submit(pane: u64, flag: u64, window: u64, cx: u64) {
    let original: Submit = std::mem::transmute(at(O_SUBMIT) as usize);
    if !active() { return original(pane, flag, window, cx); }
    let channel = crate::question::pane_channel(pane);
    let waits = channel.is_some_and(|c| lock(&QUEUE).get(c).is_some());
    let app = word(cx);
    let (Some(channel), true, Some(app)) = (channel, waits, app) else { return original(pane, flag, window, cx) };
    let blank = box_text(pane, app).map(|t| dq::blank(&t));
    let _ = REACHED.try_with(|r| r.set(None));
    original(pane, flag, window, cx);
    let reached = REACHED.try_with(|r| r.take()).ok().flatten() == Some(channel);
    // Discord found nothing to send: an empty box (with files in its tray, the send hook saw it).
    if blank != Some(true) || reached { return; }
    let at = lock(&QUEUE).at_enter(channel, Held::LinksAlone);
    match at {
        AtEnter::Nothing => {}
        AtEnter::Hold => {
            say(|| "Enter on an empty box while FakeNitro's Drive upload runs: the link goes alone once it is done".into());
            crate::question::redraw(window, app);
        }
        AtEnter::Send(links) => {
            if !put_in_box(pane, app, window, &links.join("\n")) {
                say(|| "Enter on an empty box: Vinny couldn't put the Drive link in it; it keeps waiting".into());
                return;
            }
            let _ = IN_BOX.try_with(|c| c.set(Some(channel)));
            original(pane, flag, window, cx);
            let _ = IN_BOX.try_with(|c| c.set(None));
        }
    }
}

// ------------------------------------------------------------------ on and off

/// Follows FakeNitro running (the vinny thread's loop). Off: every upload stops, nothing waits,
/// the popup and the chip go, and pasted files' private copies are deleted (D25).
pub fn follow(running: bool) {
    let was = ON.swap(running, Ordering::Relaxed);
    if was && !running { return stop_all("FakeNitro was switched off"); }
    // Drive disconnected (in the settings, or Google stopped taking Vinny's sign-in).
    if running && !crate::drive::is_connected() && (ACTIVE.load(Ordering::Relaxed) || DIALOG_OPEN.load(Ordering::Relaxed) || lock(&REFUSED).is_some() || lock(&SEND_REFUSED).is_some()) {
        stop_all("Google Drive was disconnected");
    }
}

fn stop_all(why: &str) {
    *lock(&REFUSED) = None;
    *lock(&SEND_REFUSED) = None;
    let entries: Vec<(u64, u64)> = lock(&QUEUE).entries.iter().map(|e| (e.place.window, e.place.app)).collect();
    let n = lock(&QUEUE).clear();
    update_active();
    let dialog = lock(&DIALOG).take().map(|d| (d.window, d.app));
    DIALOG_OPEN.store(false, Ordering::Relaxed);
    if n > 0 || dialog.is_some() { say(|| format!("{why}: {n} waiting upload(s) stopped{}", if dialog.is_some() { ", popup closed" } else { "" })); }
    let windows: Vec<(u64, u64)> = entries.into_iter().chain(dialog).collect();
    if !windows.is_empty() && !cfg!(test) {
        on_main(Box::new(move || for (w, a) in windows { unsafe { crate::question::redraw(w, a) }; }));
    }
}

// ------------------------------------------------------------------ install

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match WRAPPED.into_iter().chain(CALLED).chain(MEANING).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(r) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)),
        None => Ok(()),
    }
}

/// Wraps the add, the popup and its sinks, and the submit, if this is the build Vinny knows and
/// Vinny can draw its popup (after `question::install` and `sticker_file::install`).
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::question::can_ask() { return Err("Vinny can't draw over the window on this build".into()); }
    if !crate::sticker_file::found() { return Err("Discord's own add of a file isn't known".into()); }
    check(m)?;
    for r in WRAPPED { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    // Nothing waits across restarts: pasted files left by an earlier run go.
    if let Some(root) = temp_root() { let _ = std::fs::remove_dir_all(root); }
    let place = |r: Range| (m.text_base + slide + r.0) as usize;
    for (i, r) in CALLED.into_iter().enumerate() { AT[F_REPLACE + i].store(place(r) as u64, Ordering::Relaxed); }
    let hooks: [(Range, usize, usize); 8] = [
        (PANE_ADD, O_PANE_ADD, pane_add as *const () as usize),
        (SHOW_ERROR, O_SHOW_ERROR, show_error as *const () as usize),
        (UPSELL_OPEN, O_UPSELL, upsell_open as *const () as usize),
        (ALERT_OPEN, O_ALERT, alert_open as *const () as usize),
        (SUBMIT, O_SUBMIT, submit as *const () as usize),
        (PANE_ANSWER, O_ANSWER, pane_answer as *const () as usize),
        (SEND_ERROR, O_SEND_ERROR, send_error as *const () as usize),
        (SEND_ALERT, O_SEND_ALERT, send_alert as *const () as usize),
    ];
    // Before Discord's main(): no other thread runs, so nothing calls a wrapper before its
    // original is stored.
    for (r, i, f) in hooks {
        let hook = unsafe { vinny_hook::inline::install(place(r), f)? };
        AT[i].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_presses_are_its_own() {
        for a in [CLOSE, UPLOAD, AROUND, CARD, CHIP, CHIP | 5] { assert!(owns(a)); assert!(!crate::question::owns(a)); }
        for a in [0, 4, 0x5155_4553_0000_0001, 1 << 56] { assert!(!owns(a)); }
    }

    #[test]
    fn vinnys_own_adds_are_marked_only_while_they_run() {
        let now = || OWN_ADD.with(|c| c.get());
        assert!(!now());
        assert!(own_add(|| { assert!(own_add(now)); now() }));
        assert!(!now());
    }

    #[test]
    fn a_pasted_file_is_written_privately_and_deleted_with_its_job() {
        use std::os::unix::fs::PermissionsExt;
        let (temp, path) = write_temp("../../a b.png", b"bytes").unwrap();
        assert_eq!(path.file_name().unwrap(), "a b.png", "the name, never a path");
        assert!(path.starts_with(temp_root().unwrap()));
        assert_eq!(std::fs::read(&path).unwrap(), b"bytes");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        drop(temp);
        assert!(!path.exists() && !path.parent().unwrap().exists());
        let _ = std::fs::remove_dir_all(temp_root().unwrap());
    }

    #[test]
    fn a_job_without_data_fails_and_a_cancelled_one_stays_cancelled() {
        let j = Job::start(&Copied { name: "x".into(), size: 5, data: Data::None, id: 0 });
        assert_eq!(j.first_ok(Instant::now() + Duration::from_secs(5)), Some(Err("Vinny couldn't read this file.".into())));
        assert_eq!(dq::Upload::state(&j), dq::Up::Failed("Vinny couldn't read this file.".into()));
        let j = Job(Arc::new(Mutex::new(JobState::Writing { size: 9 })));
        assert_eq!(dq::Upload::state(&j), dq::Up::Uploading { sent: 0, total: 9 });
        assert_eq!(j.first_ok(Instant::now()), None, "no answer yet");
        dq::Upload::cancel(&j);
        assert_eq!(j.first_ok(Instant::now()), Some(Err("Stopped.".into())));
    }

    #[test]
    fn switching_fakenitro_off_drops_what_waits() {
        ON.store(true, Ordering::Relaxed);
        let j = Job(Arc::new(Mutex::new(JobState::Writing { size: 9 })));
        let w = Waiting { kind: Outgoing::Send, pane: 1, entity: [1, 0, 0, 0], channel: 7 };
        lock(&QUEUE).add(7, Place { waiting: w, window: 2, app: 3 }, vec![dq::File { upload: j.clone(), size: 9 }]);
        update_active();
        assert!(active());
        assert!(draws_in(2) && !draws_in(4), "the chip, in its own window only");
        follow(false);
        assert!(!active() && lock(&QUEUE).is_empty());
        assert_eq!(dq::Upload::state(&j), dq::Up::Failed("Stopped.".into()), "its upload stopped");
        assert!(!draws_in(2));

        // In one test, since they share the queue. Google failed after Enter: the files are off
        // Discord's tray, and another press uploads them again.
        let file = Copied { name: "x".into(), size: 9, data: Data::None, id: 5 };
        *lock(&DIALOG) = Some(Dialog {
            window: 2, app: 0, title: "", body: "", dismiss: "", batch: Batch { at: Instant::now(), waiting: w, app: 0, files: vec![file.clone()] }, limit: 1, at_send: true,
            state: State::Failed(""), put_back: true, taken: Some((vec![file], Held::Message)), since: Instant::now(), going: None,
        });
        DIALOG_OPEN.store(true, Ordering::Relaxed);
        assert!(popup_in(2) && !popup_in(4), "a popup left in a closed window doesn't stop one in another");
        unsafe { press_upload(2, 0) };
        assert!(lock(&DIALOG).as_ref().is_some_and(|d| matches!(d.state, State::Starting(_))));
        assert_eq!(lock(&QUEUE).get(7).map(|e| (e.files.len(), e.held)), Some((1, Held::Message)));
        stop_all("the test is over");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable
    /// 2.0.102170, and what the reads rest on, decoded.
    #[test]
    #[ignore]
    fn these_are_the_functions_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        for r in WRAPPED { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        // The add walks items 0x3c8 apart and answers "added" as the error's absence.
        assert_eq!(at(0x3c88ea8), 0x5280790a, "mov w10, #0x3c8 (the item's size)");
        assert_eq!(at(0x3c89040), 0x520002e0, "eor w0, w23, #0x1");
        // A pasted file's item: tag 0 at +0x3b8, its Arc at +0x3c0.
        assert_eq!(at(0x3c88c74), 0xf901debf, "str xzr, [x21, #0x3b8]");
        assert_eq!(at(0x3c88c78), 0xf901e2b6, "str x22, [x21, #0x3c0]");
        // A path's: read from the Arc at +0x3c0 when the tag at +0x3b8 isn't 0.
        assert_eq!(at(0x72809dc), 0xf941dc48, "ldr x8, [x2, #0x3b8]");
        assert_eq!(at(0x72809f4), 0x910f0040, "add x0, x2, #0x3c0");
        // The popup reads the tag byte and the limit at +8, and asks for the upsell with the two
        // sizes first and kind 3 at +0x38, where the upsell's title reads it.
        assert_eq!(at(0x700578c), 0x39400028, "ldrb w8, [x1]");
        assert_eq!(at(0x7005794), 0xf94006b7, "ldr x23, [x21, #0x8]");
        assert_eq!(at(0x7005808), 0xa90027e8, "stp x8, x9, [sp]");
        assert_eq!(at(0x700580c), 0x52800068, "mov w8, #3");
        assert_eq!(at(0x7005810), 0x3900e3e8, "strb w8, [sp, #0x38]");
        assert_eq!(at(0x9141808), 0x3940e009, "ldrb w9, [x0, #0x38]");
        // Submit reads the box's entity at +0x1a80, its text at +0x38/+0x40, and the TypeId.
        assert_eq!(at(0x3c70018), 0xb95a82c1, "ldr w1, [x22, #0x1a80]");
        assert_eq!(at(0x3c70070), 0xa943d299, "ldp x25, x20, [x20, #0x38]");
        // Empty: Discord's submit leaves before the send (tag 3 → +0x3c70558).
        assert_eq!(at(0x3c703f4), 0xb4000b29, "cbz x9, +0x3c70558");
        // At Enter: the answer's tag, the defer of its refusal, the alert's error and its sink
        // (through the function that makes its texts).
        assert_eq!(at(0x3c1abd4), 0xf9400048, "ldr x8, [x2] (the answer's tag)");
        assert_eq!(at(0x3c1acc0), 0x97eef367, "bl +0x37d7a5c (the refusal deferred)");
        assert_eq!(at(0x38d87cc), 0x39400116, "ldrb w22, [x8] (the error's tag)");
        assert_eq!(at(0x38d8874), 0x940e31de, "bl +0x3c64fec (the texts)");
        assert_eq!(at(0x3c6504c), 0x97f95740, "bl +0x3abad4c (the plain alert)");
        assert_eq!(at(0x3abad78), 0xf9400060, "ldr x0, [x3] (its cx: the app first)");
        // The tray: its ✕ reads the pane's channel at +8 and calls the remove; the store finds a
        // file by the id at +0x400; its clone keeps the size at +0x388, the data at +0x3b8/+0x3c0
        // and the id at +0x400; the entries handed out are 0x418 bytes.
        assert_eq!(at(0x3c8a11c), 0xf9400696, "ldr x22, [x20, #0x8]");
        assert_eq!(at(0x3c8a134), 0x95f143d7, "bl +0xb8db090");
        assert_eq!(at(0xaf65d68), 0x9110014a, "add x10, x10, #0x400");
        assert_eq!(at(0xc0dfb1c), 0xf941c695, "ldr x21, [x20, #0x388]");
        assert_eq!(at(0xc0e0934), 0xf901de76, "str x22, [x19, #0x3b8]");
        assert_eq!(at(0xc0e0938), 0xf901e275, "str x21, [x19, #0x3c0]");
        assert_eq!(at(0xc0e0920), 0xf902027b, "str x27, [x19, #0x400]");
        assert_eq!(at(0xbebe93c), 0x52808303, "mov w3, #0x418");
        let mut flipped = SHOW_ERROR;
        flipped.2 ^= 1;
        assert_ne!(crate::settings_menu::section_hash(&m, flipped), Some(flipped.2));
        for r in WRAPPED.into_iter().chain(CALLED).chain(MEANING) {
            let mut other = file.clone();
            other[(text.offset + m.text_base + r.0 + 4 - text.addr) as usize] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit at +{:#x} is refused", r.0);
        }
    }
}
