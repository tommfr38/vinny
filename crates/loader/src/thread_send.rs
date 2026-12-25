//! Plugins change the first message of a new thread, and of a new forum or media post, just before
//! Discord creates it. The chat box's own messages: `send_hook.rs`.
//!
//! Vencord's listeners don't see these messages (Discord's web client sends them past the chat
//! box's submit); Vinny goes further here, so a link is cleaned or an emoji made a link in a first
//! message too.
//!
//! Stable 2.0.102170 (`vault/Research/Thread and Forum Send.md`). Both views have one submit, on
//! the UI thread, run before anything is read or created:
//! - a thread: `+0x20c22d4(view, &mut Option<String> text, &mut Option<Vec<u64>> stickers, cx)`.
//!   With no text it reads its box, with no stickers the one waiting above it. Vinny hands it the
//!   plugins' text as if a caller had, so the box is never touched, and Discord's own length check
//!   (which comes before the thread is created) runs on the new text;
//! - a post: `+0x60f6378(form, cx)`, which copies the body from the form. The plugins' text stands
//!   in the form while the submit runs, and the typed text goes back right after.
//!
//! The channel the plugins are told is the parent (the thread doesn't exist yet): Discord takes a
//! thread's permissions from it. The title, tags and files aren't touched. A GIF picked for a
//! thread passes as in the chat box. Where a plugin asks "Send Anyway?" about text, it goes out as
//! typed: the question's confirm button can only send from the chat box. About a sticker nothing is
//! created, and a dialog says why (Discord would refuse the sticker after making the thread).
//! Anything unexpected leaves Discord's submit as it was called. Only lengths are logged (D15).

use std::mem::MaybeUninit;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use vinny::core::{EmojiFacts, Outgoing, Place, Question, StickerFacts, StickerGif, Verdict};

use crate::send_hook::{length, plan, Plan};
use crate::sticker_file::Got;

type Range = (u64, u64, u64);

/// `(view, &mut Option<String>, &mut Option<Vec<u64>>, cx)`: creates the thread. Takes both.
const THREAD: Range = (0x20c22d4, 0x20c2ec4, 0x06779cd36c9feea9);
/// `(form, cx)`: creates the post.
const FORUM: Range = (0x60f6378, 0x60f6958, 0xce9b276f8fe97b36);

/// `(view + 0x368 or form) -> &client`.
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// `(ptr, len) -> (ptr, len)`: Discord's trim.
const TRIM: Range = (0x8fdf200, 0x8fdf440, 0x02f221f964aeae92);
/// `(&client, channel, ptr, len; x8 = result)`: the text as it is sent (`:name:` made an emoji),
/// if it isn't too long. First word 0 = the String after it; 1 = too long (numbers, nothing owned).
const THREAD_TEXT: Range = (0xbb400a0, 0xbb400d4, 0x40cb038a43832ba2);
/// The same for a post. First word (32 bits) -1 = the String after it; 7 = too long, with a String.
const FORUM_TEXT: Range = (0xb4740a8, 0xb474164, 0x732ac52ce81be276);
/// `(&client, channel, kind; x8 = item or -1)`: a copy of the sticker waiting in a view.
const PEEK: Range = (0x60df0d0, 0x60df19c, 0xefcc0e0b67832583);
/// `(&client, channel, kind, &item)`: puts a sticker there. Takes the item.
const STAGE: Range = (0x60df19c, 0x60df2a4, 0x66337c85d7997338);
/// `(&client, channel, kind) -> removed`.
const UNSTAGE: Range = (0x60df314, 0x60df3f4, 0x9a5a9cdcf06cc48f);
/// `(&item)`: frees a copy.
const DROP_ITEM: Range = (0x60ca884, 0x60ca8c0, 0x3854ff531bf4d18e);
/// Copies of the files waiting: `(&client, channel, kind; x8)`, `(&client, channel; x8)`, and
/// `(&Vec)` frees either.
const THREAD_FILES: Range = (0xb8daea8, 0xb8db090, 0x7c781ce29dbada0d);
const FORUM_FILES: Range = (0xb8dacec, 0xb8daea8, 0x120f6adb6ee3f344);
const DROP_FILES: Range = (0x60ca244, 0x60ca280, 0x784486c5cf0ee9f1);
/// `(form) -> 1` if posts can be made here; `(form, app) -> what is missing`, both reading only.
const FORUM_OPEN: Range = (0x60f69cc, 0x60f6a40, 0xcddff29c5591bd21);
const FORUM_MISSING: Range = (0x60f2680, 0x60f27c0, 0xdef30f42c7d29df4);
/// `(form)`: saves the body as the forum's draft.
const FORUM_DRAFT: Range = (0x60f6cdc, 0x60f6da8, 0x05832e9ab28c7684);
/// The views' own adds of a pasted file: `(view, &Vec<file>, cx)`, `(form, &Vec<file>, 0, cx)`.
const THREAD_ADD: Range = (0x20c14a4, 0x20c14b8, 0xd15c65f72ca9cd07);
const FORUM_ADD: Range = (0x60f22f4, 0x60f2508, 0xe0c26c578e27eb5e);
/// `(&String name, size; x8 = file)`: a file from its name, less the last 0x10 bytes. Takes the name.
const FILE: Range = (0xc3240a8, 0xc3243d8, 0xd220b7c31f8b8d82);
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const FREE: Range = (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3);
/// `(cache, channel) -> (1, server)`.
const SERVER_OF: Range = (0xbc8da00, 0xbc8dbc4, 0x4c392a7eb212c32d);

const CALLED: [Range; 22] = [
    CLIENT_REF, TRIM, THREAD_TEXT, FORUM_TEXT, PEEK, STAGE, UNSTAGE, DROP_ITEM, THREAD_FILES, FORUM_FILES, DROP_FILES,
    FORUM_OPEN, FORUM_MISSING, FORUM_DRAFT, THREAD_ADD, FORUM_ADD, FILE, ALLOC, FREE, SERVER_OF, THREAD, FORUM,
];
/// Relied on, not called: what the submits and the functions above are read from.
const MEANING: [Range; 19] = [
    // The text: the lock and the limit, and the post's copy of both.
    (0xb7da768, 0xb7da90c, 0x2c15987523ed01cb), (0xc6b99a4, 0xc6b9a50, 0x31a99f47c54da0cf),
    (0xc6b9a50, 0xc6b9ae8, 0xeb673f4b00bfcd49), (0xc6b8fe8, 0xc6b9070, 0x5b5aac857785c4f3),
    (0xbb400d4, 0xbb40188, 0x8ab114d4884a4631),
    // The submits' own read of the sticker, and the free of its name.
    (0x60df2a4, 0x60df314, 0xf7b922382b4c2221), (0x498b0d0, 0x498b0dc, 0x23059ea3f68689f6),
    // What each caller of the thread's submit passes: a GIF, Enter, the button, a sticker.
    (0x20a4c78, 0x20a4db8, 0xd2b28378db07e7ec), (0x20a5f0c, 0x20a5f64, 0x40e3ca63cffcda08),
    (0x215c1f4, 0x215c228, 0x4b994eb46c6e3afe), (0x20c3514, 0x20c3724, 0x6149fcc61220c220),
    // The files' way in, and how a pasted one is built.
    (0x2083690, 0x2083894, 0x22a645116e79e9bb), (0x20832f0, 0x2083690, 0xc54f33fbcdc30985),
    (0x20ab25c, 0x20ab394, 0x1d52009dee297e57), (0x60ba49c, 0x60ba52c, 0x25b2507f95180f00),
    (0x3c88b8c, 0x3c88d3c, 0xca3a0424f7ddfcac),
    // The post's task (it takes the body copied by the submit), its end, and the form's reset.
    (0x60e6f20, 0x60e88cc, 0x0e5f5ff64b962976), (0x60f6e38, 0x60f72a0, 0x5c942c5b3a54a53d),
    (0x60f62e0, 0x60f6378, 0x3aba7bca16878d0e),
];

/// In the thread view: where its client is kept, its box's entity, the parent channel, and
/// whether a thread is being created.
const THREAD_CLIENT: u64 = 0x368;
const THREAD_BOX: u64 = 0x7a0;
const THREAD_CHANNEL: u64 = 0x810;
const THREAD_BUSY: u64 = 0x84c;
/// In a box's entity: its text (ptr, then len).
const BOX_TEXT: u64 = 0x38;
/// In the post form: the body `String`, the forum, whether the form is open, whether it is posting.
const FORUM_BODY: u64 = 0x2f8;
const FORUM_CHANNEL: u64 = 0x520;
const FORUM_SHOWN: u64 = 0x582;
const FORUM_BUSY: u64 = 0x585;
/// What `FORUM_MISSING` answers when the submit goes no further (it tests the same bits).
const MISSING: u64 = 0x1_0100_0100;
/// In the client: the cache.
const CLIENT_CACHE: u64 = 0x7d8;
/// The stickers' and the thread's files' kind for these views (the chat box's is 0).
const KIND: u32 = 2;
/// A file: its size, where it says how it came, and where its bytes go.
const FILE_SIZE: usize = 0x3c8;
const FILE_SOURCE: usize = 0x390;
const FILE_BYTES: usize = 0x3b8;

/// The first word of a `None` text, sticker list or sticker.
const NONE: u64 = u64::MAX;
/// No text is near this big.
const SANE: u64 = 1 << 20;

/// A Rust `String` or `Vec` as Discord lays it out: capacity, pointer, length.
type Words = [u64; 3];
const EMPTY_TEXT: Words = [0, 1, 0];
const EMPTY_LIST: Words = [0, 8, 0];
/// A waiting sticker: its name, its id, a byte.
type Item = [u64; 5];
/// Room for what the text functions write (the first four words are read).
#[repr(C)]
struct Prepared([u64; 32]);
#[repr(C, align(8))]
struct File([u8; FILE_SIZE]);
/// Three words, which come back through x8.
#[repr(C)]
struct List(Words);
#[repr(C)]
struct Peeked(Item);
#[repr(C)]
struct Two(u64, u64);

type Thread = unsafe extern "C-unwind" fn(u64, *mut Words, *mut Words, u64);
type Forum = unsafe extern "C-unwind" fn(u64, u64);
type Prepare = unsafe extern "C-unwind" fn(u64, u64, *const u8, usize) -> MaybeUninit<Prepared>;

#[derive(Clone, Copy)]
struct Discord {
    client_ref: unsafe extern "C-unwind" fn(u64) -> u64,
    trim: unsafe extern "C-unwind" fn(u64, u64) -> Two,
    thread_text: Prepare,
    forum_text: Prepare,
    peek: unsafe extern "C-unwind" fn(u64, u64, u32) -> Peeked,
    stage: unsafe extern "C-unwind" fn(u64, u64, u32, *mut Item) -> u32,
    unstage: unsafe extern "C-unwind" fn(u64, u64, u32) -> u32,
    drop_item: unsafe extern "C-unwind" fn(*mut Item),
    thread_files: unsafe extern "C-unwind" fn(u64, u64, u32) -> List,
    forum_files: unsafe extern "C-unwind" fn(u64, u64) -> List,
    drop_files: unsafe extern "C-unwind" fn(*mut List),
    forum_open: unsafe extern "C-unwind" fn(u64) -> u32,
    forum_missing: unsafe extern "C-unwind" fn(u64, u64) -> u64,
    forum_draft: unsafe extern "C-unwind" fn(u64),
    thread_add: unsafe extern "C-unwind" fn(u64, *mut Words, u64) -> u32,
    forum_add: unsafe extern "C-unwind" fn(u64, *mut Words, u32, u64),
    file: unsafe extern "C-unwind" fn(*mut Words, u64) -> MaybeUninit<File>,
    alloc: unsafe extern "C-unwind" fn(usize, usize) -> *mut u8,
    free: unsafe extern "C-unwind" fn(*mut u8, usize, usize),
    server_of: unsafe extern "C-unwind" fn(u64, u64) -> Two,
    // Vinny's own, so that tests can stand in for them.
    /// `(app, entity id) -> its data`.
    entity: unsafe fn(u64, u64) -> Option<u64>,
    sticker_wanted: fn() -> bool,
    emoji: unsafe fn(u64, u64, &str) -> Option<EmojiFacts>,
    sticker: unsafe fn(u64, u64, u64) -> Option<StickerFacts>,
    gif: fn(StickerGif) -> Got,
    /// Shows a dialog that only tells why: `(question, cx) -> shown`.
    tell: unsafe fn(Question, u64) -> bool,
}

static DISCORD: OnceLock<Discord> = OnceLock::new();
/// Discord's two submits, as moved by the hooks.
static THREAD_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static FORUM_ORIGINAL: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View { Thread, Forum }

impl View {
    fn name(self) -> &'static str { match self { View::Thread => "thread", View::Forum => "post" } }
}

/// The view asked about: which, itself, its `&client`, the parent channel, and its `cx`.
#[derive(Clone, Copy)]
struct At { view: View, this: u64, client: u64, channel: u64, cx: u64 }

/// What to do with the first message.
enum Do {
    /// Discord's submit, as it was called.
    AsTyped,
    /// Nothing is created, and the view keeps everything.
    Nothing,
    /// This text, without the sticker (`true`), or with it as this GIF.
    Send(String, bool, Option<(StickerGif, std::sync::Arc<Vec<u8>>)>),
}

/// Logs (lengths only). A panic stays inside Vinny.
fn say(line: impl FnOnce() -> String) {
    let _ = catch_unwind(AssertUnwindSafe(|| crate::log(&format!("thread send: {}", line()))));
}

fn word(at: u64) -> Option<u64> { vinny_hook::inline::safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }
fn byte(at: u64) -> Option<u8> { vinny_hook::inline::safe_read(at, 1).and_then(|b| b.first().copied()) }

fn read(ptr: u64, len: u64) -> Option<String> {
    if len == 0 { return Some(String::new()); }
    if len > SANE { return None; }
    String::from_utf8(vinny_hook::inline::safe_read(ptr, len as usize)?).ok()
}

/// FakeNitro's "no Embed Links" question about a sticker, where its "Send Anyway" can't be done.
fn cant_embed(by: &'static str) -> Question {
    Question {
        title: "Hold on!",
        subtitle: None,
        body: Some("Nothing was created: the first message contains a FakeNitro sticker, and you do not have permissions to embed links in the current channel. Please remove the sticker to proceed."),
        confirm: "OK",
        cancel: "Cancel",
        critical: false,
        dont_show_again: None,
        resend: false,
        by,
    }
}

/// Shows `question` in Discord's window. Neither submit is told its window, so only when there is
/// one: with more, which one asked isn't known.
unsafe fn tell(question: Question, cx: u64) -> bool {
    let Some((window, _)) = word(cx).and_then(|app| crate::question::window_of_root(app, 0)) else { return false };
    unsafe { crate::question::ask(question, None, window, cx) }
}

impl Discord {
    /// The text as Discord sends it. `None`: too long (Discord says so itself).
    unsafe fn prepare(&self, at: At, text: &str) -> Option<String> {
        if text.is_empty() { return Some(String::new()); }
        let f = match at.view { View::Thread => self.thread_text, View::Forum => self.forum_text };
        let out = unsafe { f(at.client, at.channel, text.as_ptr(), text.len()) };
        let words = out.as_ptr() as *const u64;
        let tag = unsafe { (words as *const u32).read() };
        let string = || unsafe { [words.add(1).read(), words.add(2).read(), words.add(3).read()] };
        match (at.view, tag) {
            (View::Thread, 0) | (View::Forum, u32::MAX) => {
                let s = string();
                let copy = read(s[1], s[2]);
                unsafe { self.free_text(s) };
                copy
            }
            (View::Forum, 7) => { unsafe { self.free_text(string()) }; None }
            _ => None,
        }
    }

    unsafe fn free_text(&self, s: Words) {
        if s[0] != 0 && s[0] != NONE { unsafe { (self.free)(s[1] as *mut u8, s[0] as usize, 1) }; }
    }

    /// Frees a sticker list: ids, 8 bytes each.
    unsafe fn free_ids(&self, s: Words) {
        if s[0] != 0 && s[0] != NONE { unsafe { (self.free)(s[1] as *mut u8, s[0] as usize * 8, 8) }; }
    }

    /// `bytes` in memory Discord can free. `None` if it gives none.
    unsafe fn owned(&self, bytes: &[u8]) -> Option<Words> {
        if bytes.is_empty() { return Some(EMPTY_TEXT); }
        let ptr = unsafe { (self.alloc)(bytes.len(), 1) };
        if ptr.is_null() { return None; }
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len()) };
        Some([bytes.len() as u64, ptr as u64, bytes.len() as u64])
    }

    /// How many files wait in the view.
    unsafe fn files(&self, at: At) -> u64 {
        let mut list = match at.view {
            View::Thread => unsafe { (self.thread_files)(at.client, at.channel, KIND) },
            View::Forum => unsafe { (self.forum_files)(at.client, at.channel) },
        };
        let n = list.0[2];
        unsafe { (self.drop_files)(&mut list) };
        n
    }

    /// The sticker waiting in the view.
    unsafe fn staged(&self, at: At) -> Option<u64> {
        if !(self.sticker_wanted)() { return None; }
        let mut item = unsafe { (self.peek)(at.client, at.channel, KIND) }.0;
        if item[0] == NONE { return None; }
        unsafe { (self.drop_item)(&mut item) };
        (item[3] != 0).then_some(item[3])
    }

    /// Adds `gif` to the files waiting in the view, as a pasted file, built as `+0x3c88b8c` builds
    /// one. `true` if Discord took it (it says itself why not).
    unsafe fn add(&self, at: At, gif: StickerGif, bytes: &[u8]) -> bool {
        crate::file_names::keep(&gif.file_name());
        let Some(mut name) = (unsafe { self.owned(gif.file_name().as_bytes()) }) else { return false };
        let data = unsafe { self.owned(bytes) };
        let shared = unsafe { (self.alloc)(0x28, 8) } as *mut u64;
        let file = unsafe { (self.alloc)(FILE_SIZE, 8) };
        let (Some(data), false, false) = (data, shared.is_null(), file.is_null()) else {
            // Nothing was handed over, so all of it is still Vinny's to give back.
            unsafe {
                self.free_text(name);
                if let Some(d) = data { self.free_text(d); }
                if !shared.is_null() { (self.free)(shared as *mut u8, 0x28, 8); }
                if !file.is_null() { (self.free)(file, FILE_SIZE, 8); }
            }
            return false;
        };
        const SOURCE: &str = "clipboard";
        unsafe {
            let made = (self.file)(&mut name, bytes.len() as u64);
            std::ptr::copy_nonoverlapping(made.as_ptr() as *const u8, file, FILE_BYTES);
            // An `Arc<Vec<u8>>`: both counts 1, then the bytes.
            for (i, w) in [1, 1, data[0], data[1], data[2]].into_iter().enumerate() { shared.add(i).write(w); }
            (file.add(FILE_SOURCE) as *mut [u64; 2]).write([SOURCE.as_ptr() as u64, SOURCE.len() as u64]);
            (file.add(FILE_BYTES) as *mut [u64; 2]).write([0, shared as u64]);
        }
        let before = unsafe { self.files(at) };
        let mut list: Words = [1, file as u64, 1];
        crate::drive_upload::own_add(|| unsafe {
            match at.view {
                View::Thread => { (self.thread_add)(at.this, &mut list, at.cx); }
                View::Forum => (self.forum_add)(at.this, &mut list, 0, at.cx),
            }
        });
        unsafe { self.files(at) > before }
    }

    /// Asks the plugins about `typed` (trimmed, as Discord reads it) and the sticker with it.
    ///
    /// Discord's functions are called outside `catch_unwind`: a panic of its own passes through.
    unsafe fn consult(&self, at: At, typed: &str, sticker: Option<u64>, ask: impl FnOnce(&str, Place, Option<EmojiFacts>, Option<StickerFacts>) -> Verdict) -> Do {
        // Files alone, or nothing at all: not the plugins' to see, as in the chat box.
        if typed.is_empty() && sticker.is_none() { return Do::AsTyped; }
        let Some(text) = (unsafe { self.prepare(at, typed) }) else { return Do::AsTyped };
        let Some(cache) = word(at.client).filter(|&c| c != 0).and_then(|c| word(c + CLIENT_CACHE)).filter(|&c| c != 0) else { return Do::AsTyped };
        let server = unsafe { (self.server_of)(cache, at.channel) };
        let place = Place { channel: Some(at.channel), guild: (server.0 == 1 && server.1 != 0).then_some(server.1) };
        let emoji = unsafe { (self.emoji)(cache, at.channel, &text) };
        let facts = sticker.and_then(|id| unsafe { (self.sticker)(cache, at.channel, id) });
        let files = unsafe { self.files(at) } != 0;
        let what = at.view.name();
        let planned = catch_unwind(AssertUnwindSafe(|| plan(ask(&text, place, emoji, facts), &text, files, sticker.is_some()))).unwrap_or_else(|_| {
            say(|| format!("Vinny failed while asking the plugins; the {what}'s first message goes as written"));
            Plan::AsWritten
        });
        match planned {
            Plan::AsWritten => Do::AsTyped,
            Plan::Nothing(why) => { say(|| format!("{why}; no {what} was created and nothing typed is lost")); Do::Nothing }
            Plan::Changed(new, off) => {
                say(|| format!("plugins changed the {what}'s first message ({} to {} characters){}", length(&text), length(&new), if off { ", without its sticker" } else { "" }));
                Do::Send(new, off, None)
            }
            Plan::WithGif(new, gif) => {
                // Too long: Discord's own submit says so, with no file added.
                if unsafe { self.prepare(at, &new) }.is_none() { return Do::Send(new, true, None); }
                match (self.gif)(gif) {
                    Got::Ready(bytes) => Do::Send(new, true, Some((gif, bytes))),
                    Got::Making => { say(|| format!("the animated sticker isn't a GIF yet (Vinny is making it), so no {what} was created: create it again in a moment")); Do::Nothing }
                    Got::Failed => { say(|| format!("the animated sticker couldn't be made into a GIF, so no {what} was created (Vencord sends nothing then either)")); Do::Nothing }
                }
            }
            // Not reached: the runtime passes over a plugin that waits here (`ask` below says so).
            Plan::Wait(w) => { say(|| format!("{} can't wait for a new {what}'s first message; it goes as typed", w.by)); Do::AsTyped }
            Plan::Ask(q) if sticker.is_none() && q.resend => {
                say(|| format!("{} would ask first, and can't for a new {what}: the first message goes as typed", q.by));
                Do::AsTyped
            }
            Plan::Ask(q) => {
                let shown = unsafe { (self.tell)(if q.resend { cant_embed(q.by) } else { q }, at.cx) };
                say(|| format!("{} can't send this sticker here; no {what} was created{}", q.by, if shown { "" } else { " (and Vinny can't show why)" }));
                Do::Nothing
            }
        }
    }

    /// The new text for Discord, with the GIF among the view's files and its sticker off. `None`:
    /// nothing may be created.
    unsafe fn ready(&self, at: At, new: &str, gif: Option<(StickerGif, std::sync::Arc<Vec<u8>>)>, waiting: bool) -> Option<Words> {
        let Some(text) = (unsafe { self.owned(new.as_bytes()) }) else {
            say(|| format!("no memory for the changed text; no {} was created", at.view.name()));
            return None;
        };
        let Some((gif, bytes)) = gif else { return Some(text) };
        if !unsafe { self.add(at, gif, &bytes) } {
            unsafe { self.free_text(text) };
            say(|| format!("Discord didn't take the animated sticker's GIF; no {} was created", at.view.name()));
            return None;
        }
        // The GIF waits in the view now, whatever comes next: its sticker goes, as in the chat box.
        if waiting { unsafe { (self.unstage)(at.client, at.channel, KIND) }; }
        Some(text)
    }
}

/// The sticker waiting above the chat box in `channel` (kind 0), for `send_wait.rs`: `Some(None)`
/// if there is none, `None` if it can't be read here.
///
/// # Safety
/// On Discord's UI thread, with the `&client` of a chat pane.
pub(crate) unsafe fn chat_sticker(client: u64, channel: u64) -> Option<Option<u64>> {
    let d = DISCORD.get()?;
    let mut item = unsafe { (d.peek)(client, channel, 0) }.0;
    if item[0] == NONE { return Some(None); }
    unsafe { (d.drop_item)(&mut item) };
    Some(Some(item[3]))
}

/// `true`: go on with Discord's submit, with `text` and `stickers` as they are now. `false`:
/// nothing is created, and both are freed.
///
/// # Safety
/// The arguments of the thread view's submit, on Discord's UI thread.
unsafe fn thread_go(d: &Discord, ask: impl FnOnce(&str, Place, Option<EmojiFacts>, Option<StickerFacts>) -> Verdict, this: u64, text: *mut Words, stickers: *mut Words, cx: u64) -> bool {
    if text.is_null() || stickers.is_null() || byte(this + THREAD_BUSY) != Some(0) { return true; }
    let (given, list) = unsafe { (text.read(), stickers.read()) };
    let (Some(channel), Some(app)) = (word(this + THREAD_CHANNEL).filter(|&c| c != 0), word(cx)) else { return true };
    let client = unsafe { (d.client_ref)(this + THREAD_CLIENT) };
    let at = At { view: View::Thread, this, client, channel, cx };
    let typed = if given[0] == NONE {
        let Some(data) = word(this + THREAD_BOX).and_then(|id| unsafe { (d.entity)(app, id) }) else { return true };
        let (Some(ptr), Some(len)) = (word(data + BOX_TEXT), word(data + BOX_TEXT + 8)) else { return true };
        if len > SANE { return true; }
        let trimmed = if len == 0 { Two(1, 0) } else { unsafe { (d.trim)(ptr, len) } };
        read(trimmed.0, trimmed.1)
    } else if given[2] != 0 {
        // A GIF picked: its link goes as it is, as in the chat box.
        return true;
    } else {
        Some(String::new())
    };
    let Some(typed) = typed else { return true };
    let waiting = list[0] == NONE;
    let sticker = if waiting { unsafe { d.staged(at) } } else if list[2] == 1 && (d.sticker_wanted)() { word(list[1]).filter(|&id| id != 0) } else { None };
    let new = match unsafe { d.consult(at, &typed, sticker, ask) } {
        Do::AsTyped => return true,
        Do::Nothing => None,
        Do::Send(new, off, gif) => unsafe { d.ready(at, &new, gif, waiting) }.map(|t| (t, off)),
    };
    unsafe { d.free_text(given) };
    let Some((new, off)) = new else {
        unsafe { d.free_ids(list) };
        return false;
    };
    unsafe { text.write(new) };
    if off {
        unsafe { d.free_ids(list) };
        unsafe { stickers.write(EMPTY_LIST) };
    }
    true
}

/// Runs the form's submit (`original`) with what the plugins made of the body, or not at all.
///
/// # Safety
/// The arguments of the form's submit, on Discord's UI thread.
unsafe fn forum_go(d: &Discord, ask: impl FnOnce(&str, Place, Option<EmojiFacts>, Option<StickerFacts>) -> Verdict, this: u64, cx: u64, original: impl FnOnce()) {
    // A form not open yet, or posting already: this submit posts nothing.
    let posts = byte(this + FORUM_BUSY) == Some(0) && byte(this + FORUM_SHOWN).is_some_and(|b| b & 1 == 1);
    let (Some(channel), Some(app)) = (word(this + FORUM_CHANNEL).filter(|&c| c != 0), word(cx)) else { return original() };
    // Discord's own checks first (the title, the tags): what it refuses isn't asked about.
    if !posts || unsafe { (d.forum_open)(this) } == 0 || unsafe { (d.forum_missing)(this, app) } & MISSING != 0 { return original(); }
    let client = unsafe { (d.client_ref)(this) };
    let at = At { view: View::Forum, this, client, channel, cx };
    let body = (this + FORUM_BODY) as *mut Words;
    let typed_words = unsafe { body.read() };
    if typed_words[2] > typed_words[0] || typed_words[0] > SANE { return original(); }
    let trimmed = if typed_words[2] == 0 { Two(1, 0) } else { unsafe { (d.trim)(typed_words[1], typed_words[2]) } };
    let Some(typed) = read(trimmed.0, trimmed.1) else { return original() };
    let sticker = unsafe { d.staged(at) };
    let (new, off) = match unsafe { d.consult(at, &typed, sticker, ask) } {
        Do::AsTyped => return original(),
        Do::Nothing => return,
        Do::Send(new, off, gif) => {
            let as_gif = gif.is_some();
            match unsafe { d.ready(at, &new, gif, true) } { Some(t) => (t, off && !as_gif), None => return }
        }
    };
    // The submit takes the sticker from where it waits. It is put back for the form right after:
    // Discord takes it off itself once the post is made, and keeps it if that fails.
    let mut item = [NONE; 5];
    if off {
        item = unsafe { (d.peek)(client, channel, KIND) }.0;
        unsafe { (d.unstage)(client, channel, KIND) };
    }
    unsafe { body.write(new) };
    original();
    if unsafe { body.read() } == new {
        unsafe { body.write(typed_words) };
        unsafe { d.free_text(new) };
        // The submit saved the plugins' text as the forum's draft: the typed one again.
        if byte(this + FORUM_BUSY) == Some(1) { unsafe { (d.forum_draft)(this) }; }
    } else {
        unsafe { d.free_text(typed_words) };
    }
    if item[0] != NONE { unsafe { (d.stage)(client, channel, KIND, &mut item) }; }
}

/// The plugins, for a text that can't wait: Vencord's listeners don't see a new thread's or
/// post's first message at all, so a plugin that waits for the web (Translate) leaves it as it is,
/// and the plugins before and after it still change it.
fn ask(text: &str, place: Place, emoji: Option<EmojiFacts>, sticker: Option<StickerFacts>) -> Verdict {
    crate::native::outgoing(Outgoing::Send, text, place, emoji, sticker, crate::native::Again { cant_wait: true, ..Default::default() })
}

unsafe extern "C-unwind" fn thread(this: u64, text: *mut Words, stickers: *mut Words, cx: u64) {
    // With no such plugin on this is one atomic load, and nothing is looked at.
    if crate::native::sends_watched() && let Some(d) = DISCORD.get() && !unsafe { thread_go(d, ask, this, text, stickers, cx) } { return; }
    let original: Thread = unsafe { std::mem::transmute(THREAD_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(this, text, stickers, cx) }
}

unsafe extern "C-unwind" fn forum(this: u64, cx: u64) {
    let original: Forum = unsafe { std::mem::transmute(FORUM_ORIGINAL.load(Ordering::Relaxed) as usize) };
    match DISCORD.get().filter(|_| crate::native::sends_watched()) {
        Some(d) => unsafe { forum_go(d, ask, this, cx, || original(this, cx)) },
        None => unsafe { original(this, cx) },
    }
}

/// Hooks both submits if this is the build Vinny knows. Runs before Discord's main.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = CALLED.into_iter().chain(MEANING).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    for r in [THREAD, FORUM] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    // Each address is the function its field describes (checked above).
    macro_rules! f { ($r:expr) => { unsafe { std::mem::transmute::<usize, _>(at($r)) } } }
    let discord = Discord {
        client_ref: f!(CLIENT_REF), trim: f!(TRIM), thread_text: f!(THREAD_TEXT), forum_text: f!(FORUM_TEXT),
        peek: f!(PEEK), stage: f!(STAGE), unstage: f!(UNSTAGE), drop_item: f!(DROP_ITEM),
        thread_files: f!(THREAD_FILES), forum_files: f!(FORUM_FILES), drop_files: f!(DROP_FILES),
        forum_open: f!(FORUM_OPEN), forum_missing: f!(FORUM_MISSING), forum_draft: f!(FORUM_DRAFT),
        thread_add: f!(THREAD_ADD), forum_add: f!(FORUM_ADD), file: f!(FILE),
        alloc: f!(ALLOC), free: f!(FREE), server_of: f!(SERVER_OF),
        entity: |app, id| unsafe { crate::question::entity(app, id) }.map(|(data, _)| data),
        sticker_wanted: crate::native::sticker_facts_wanted,
        emoji: crate::emoji_facts::of,
        sticker: crate::sticker_facts::of,
        gif: crate::sticker_file::get,
        tell,
    };
    DISCORD.set(discord).map_err(|_| "already hooked".to_string())?;
    // No other thread runs yet: nothing calls a hook before its original is stored.
    let hook = unsafe { vinny_hook::inline::install(at(THREAD), thread as *const () as usize)? };
    THREAD_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    let hook = unsafe { vinny_hook::inline::install(at(FORUM), forum as *const () as usize) }.map_err(|e| format!("new threads are in, forum posts aren't: {e}"))?;
    FORUM_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::Layout;
    use std::cell::RefCell;
    use std::sync::Arc;

    const PARENT: u64 = 0xc4a;
    const SERVER: u64 = 0x5e7;
    const STICKER: u64 = 0x571c;
    const APP: u64 = 0xa99;
    const GIF: StickerGif = StickerGif { id: STICKER, size: 160 };

    /// What the stand-ins for Discord's functions saw on this test's thread.
    struct Seen {
        /// Blocks handed out and not freed yet: address → (size, align).
        live: std::collections::HashMap<usize, (usize, usize)>,
        limit: usize,
        no_memory: bool,
        staged: Option<u64>,
        restaged: usize,
        files: u64,
        takes_files: bool,
        /// The files added: name length, bytes, source.
        added: Vec<(u64, Vec<u8>, String)>,
        gif: Got,
        told: Vec<Question>,
        drafts: Vec<String>,
        missing: u64,
        open: u32,
        /// The client's word and its cache, the box's entity, the `cx`.
        client: Box<[u64; 0x7e0 / 8]>,
        client_at: Box<u64>,
        entity: Box<[u64; 16]>,
        cx: Box<[u64; 5]>,
    }
    thread_local!(static SEEN: RefCell<Seen> = RefCell::new(Seen {
        live: Default::default(), limit: 2000, no_memory: false, staged: None, restaged: 0, files: 0, takes_files: true, added: vec![],
        gif: Got::Making, told: vec![], drafts: vec![], missing: 0, open: 1,
        client: Box::new([0; 0x7e0 / 8]), client_at: Box::new(0), entity: Box::new([0; 16]), cx: Box::new([APP, 1, 0, 0, 0]),
    }));
    fn seen<T>(f: impl FnOnce(&mut Seen) -> T) -> T { SEEN.with(|s| f(&mut s.borrow_mut())) }
    fn live() -> usize { seen(|s| s.live.len()) }

    unsafe extern "C-unwind" fn alloc(size: usize, align: usize) -> *mut u8 {
        if seen(|s| s.no_memory) { return std::ptr::null_mut(); }
        let p = unsafe { std::alloc::alloc(Layout::from_size_align(size, align).unwrap()) };
        seen(|s| s.live.insert(p as usize, (size, align)));
        p
    }
    unsafe extern "C-unwind" fn free(p: *mut u8, size: usize, align: usize) {
        assert_eq!(seen(|s| s.live.remove(&(p as usize))), Some((size, align)), "freed once, as it was made");
        unsafe { std::alloc::dealloc(p, Layout::from_size_align(size, align).unwrap()) };
    }
    fn string(text: &str) -> Words {
        if text.is_empty() { return EMPTY_TEXT; }
        let cap = text.len() + 3;
        let p = unsafe { alloc(cap, 1) };
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len()) };
        [cap as u64, p as u64, text.len() as u64]
    }
    fn text_of(w: Words) -> String { String::from_utf8(unsafe { std::slice::from_raw_parts(w[1] as *const u8, w[2] as usize) }.to_vec()).unwrap() }
    fn drop_text(w: Words) { if w[0] != 0 && w[0] != NONE { unsafe { free(w[1] as *mut u8, w[0] as usize, 1) } } }

    unsafe extern "C-unwind" fn client_ref(_: u64) -> u64 { seen(|s| &*s.client_at as *const u64 as u64) }
    unsafe extern "C-unwind" fn trim(ptr: u64, len: u64) -> Two {
        let all = std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) }).unwrap();
        let t = all.trim();
        Two(t.as_ptr() as u64, t.len() as u64)
    }
    /// `:hi:` becomes an emoji, then the limit: as Discord does it.
    unsafe fn prepared(client: u64, channel: u64, p: *const u8, len: usize, ok: u64, bad: u64) -> MaybeUninit<Prepared> {
        assert_eq!((client, channel), (unsafe { client_ref(0) }, PARENT));
        let new = std::str::from_utf8(unsafe { std::slice::from_raw_parts(p, len) }).unwrap().replace(":hi:", "<:hi:7>");
        let mut out = Prepared([0x1111_1111_1111_1111; 32]);
        let fits = length(&new) <= seen(|s| s.limit);
        out.0[0] = if fits { ok } else { bad };
        let s = if fits || bad == 7 { string(&new) } else { [length(&new) as u64, 2000, 1] };
        out.0[1..4].copy_from_slice(&s);
        MaybeUninit::new(out)
    }
    unsafe extern "C-unwind" fn thread_text(a: u64, b: u64, p: *const u8, n: usize) -> MaybeUninit<Prepared> { unsafe { prepared(a, b, p, n, 0, 1) } }
    unsafe extern "C-unwind" fn forum_text(a: u64, b: u64, p: *const u8, n: usize) -> MaybeUninit<Prepared> { unsafe { prepared(a, b, p, n, 0x2222_2222_ffff_ffff, 7) } }
    unsafe extern "C-unwind" fn peek(_: u64, channel: u64, kind: u32) -> Peeked {
        assert_eq!((channel, kind), (PARENT, KIND));
        match seen(|s| s.staged) { None => Peeked([NONE; 5]), Some(id) => { let n = string("wave"); Peeked([n[0], n[1], n[2], id, 1]) } }
    }
    unsafe extern "C-unwind" fn stage(_: u64, channel: u64, kind: u32, item: *mut Item) -> u32 {
        assert_eq!((channel, kind), (PARENT, KIND));
        let id = unsafe { (*item)[3] };
        unsafe { drop_item(item) };
        seen(|s| { s.restaged += 1; s.staged.replace(id).is_some() as u32 })
    }
    unsafe extern "C-unwind" fn unstage(_: u64, channel: u64, kind: u32) -> u32 {
        assert_eq!((channel, kind), (PARENT, KIND));
        seen(|s| s.staged.take().is_some() as u32)
    }
    unsafe extern "C-unwind" fn drop_item(item: *mut Item) { let i = unsafe { item.read() }; drop_text([i[0], i[1], i[2]]); }
    unsafe extern "C-unwind" fn thread_files(_: u64, _: u64, kind: u32) -> List { assert_eq!(kind, KIND); List([0, 8, seen(|s| s.files)]) }
    unsafe extern "C-unwind" fn forum_files(_: u64, _: u64) -> List { List([0, 8, seen(|s| s.files)]) }
    unsafe extern "C-unwind" fn drop_files(_: *mut List) {}
    unsafe extern "C-unwind" fn forum_open(_: u64) -> u32 { seen(|s| s.open) }
    unsafe extern "C-unwind" fn forum_missing(_: u64, app: u64) -> u64 { assert_eq!(app, APP); seen(|s| s.missing) }
    unsafe extern "C-unwind" fn forum_draft(form: u64) {
        let t = text_of(unsafe { ((form + FORUM_BODY) as *const Words).read() });
        seen(|s| s.drafts.push(t));
    }
    /// Takes the list and frees the file whole, as Discord would once it is uploaded.
    unsafe fn take_files(list: *mut Words) {
        let [cap, file, len] = unsafe { list.read() };
        assert_eq!((cap, len), (1, 1));
        let at = |o: usize| unsafe { ((file + o as u64) as *const u64).read() };
        let shared = at(FILE_BYTES + 8);
        let w: [u64; 5] = unsafe { (shared as *const [u64; 5]).read() };
        assert_eq!((w[0], w[1], at(FILE_BYTES)), (1, 1, 0));
        let bytes = unsafe { std::slice::from_raw_parts(w[3] as *const u8, w[4] as usize) }.to_vec();
        let source = text_of([0, at(FILE_SOURCE), at(FILE_SOURCE + 8)]);
        drop_text([w[2], w[3], w[4]]);
        unsafe { free(shared as *mut u8, 0x28, 8) };
        let name = at(0);
        unsafe { free(file as *mut u8, FILE_SIZE, 8) };
        seen(|s| { s.added.push((name, bytes, source)); if s.takes_files { s.files += 1; } });
    }
    unsafe extern "C-unwind" fn thread_add(_: u64, list: *mut Words, _: u64) -> u32 { unsafe { take_files(list) }; 1 }
    unsafe extern "C-unwind" fn forum_add(_: u64, list: *mut Words, flag: u32, _: u64) { assert_eq!(flag, 0); unsafe { take_files(list) } }
    unsafe extern "C-unwind" fn file(name: *mut Words, size: u64) -> MaybeUninit<File> {
        let n = unsafe { name.read() };
        drop_text(n);
        assert_eq!(size, 3);
        let mut f = File([0; FILE_SIZE]);
        f.0[..8].copy_from_slice(&n[2].to_le_bytes());
        MaybeUninit::new(f)
    }
    unsafe extern "C-unwind" fn server_of(cache: u64, channel: u64) -> Two { assert_eq!((cache, channel), (0xcac4e, PARENT)); Two(1, SERVER) }
    unsafe fn entity(app: u64, id: u64) -> Option<u64> { assert_eq!(app, APP); (id == 0x2_0000_0001).then(|| seen(|s| s.entity.as_ptr() as u64)) }
    unsafe fn emoji(_: u64, _: u64, _: &str) -> Option<EmojiFacts> { None }
    unsafe fn sticker(cache: u64, channel: u64, id: u64) -> Option<StickerFacts> {
        assert_eq!((cache, channel, id), (0xcac4e, PARENT, STICKER));
        Some(StickerFacts {
            premium: 0, server: Some(SERVER), external: true, embed: true, attach: true,
            sticker: vinny::core::StickerFact { id, name: "s".into(), format: 1, available: true, standard: false, server: Some(1) },
        })
    }
    fn gif(g: StickerGif) -> Got { assert_eq!(g, GIF); seen(|s| s.gif.clone()) }
    unsafe fn told(q: Question, _: u64) -> bool { seen(|s| s.told.push(q)); true }

    fn discord() -> Discord {
        seen(|s| {
            s.client[(CLIENT_CACHE / 8) as usize] = 0xcac4e;
            *s.client_at = s.client.as_ptr() as u64;
        });
        Discord {
            client_ref, trim, thread_text, forum_text, peek, stage, unstage, drop_item, thread_files, forum_files, drop_files,
            forum_open, forum_missing, forum_draft, thread_add, forum_add, file, alloc, free, server_of,
            entity, sticker_wanted: || true, emoji, sticker, gif, tell: told,
        }
    }
    fn cx() -> u64 { seen(|s| s.cx.as_ptr() as u64) }

    /// A thread view with `typed` in its box.
    fn view(typed: &'static str) -> Box<[u64; 0x860 / 8]> {
        let mut v = Box::new([0u64; 0x860 / 8]);
        v[(THREAD_CHANNEL / 8) as usize] = PARENT;
        v[(THREAD_BOX / 8) as usize] = 0x2_0000_0001;
        seen(|s| { s.entity[7] = typed.as_ptr() as u64; s.entity[8] = typed.len() as u64; });
        v
    }
    /// Runs the thread submit's hook as Enter does (no text, no stickers given).
    fn enter(typed: &'static str, ask: impl FnOnce(&str, Place, Option<StickerFacts>) -> Verdict) -> (bool, Words, Words) {
        let v = view(typed);
        given(&v, [NONE, 0, 0], [NONE, 0, 0], ask)
    }
    fn given(v: &[u64; 0x860 / 8], mut text: Words, mut ids: Words, ask: impl FnOnce(&str, Place, Option<StickerFacts>) -> Verdict) -> (bool, Words, Words) {
        let go = unsafe { thread_go(&discord(), |t, p, _, s| ask(t, p, s), v.as_ptr() as u64, &mut text, &mut ids, cx()) };
        (go, text, ids)
    }

    #[test]
    fn a_threads_first_message_is_changed() {
        let (go, text, ids) = enter("  see :hi: https://a.b/?utm_source=x \n", |t, p, s| {
            assert_eq!((t, s.is_none()), ("see <:hi:7> https://a.b/?utm_source=x", true), "trimmed, and as Discord sends it");
            assert_eq!(p, Place { channel: Some(PARENT), guild: Some(SERVER) }, "the parent: the thread doesn't exist yet");
            Verdict::Replace("see é".into())
        });
        assert!(go);
        assert_eq!((text_of(text).as_str(), text[0], ids[0]), ("see é", 6, NONE), "Discord reads the stickers itself");
        drop_text(text);
        assert_eq!(live(), 0);
    }

    #[test]
    fn what_no_plugin_changes_goes_as_it_was_called() {
        for v in [Verdict::Keep, Verdict::Replace("hi".into())] {
            assert_eq!(enter("hi", |_, _, _| v), (true, [NONE, 0, 0], [NONE, 0, 0]));
        }
        assert!(enter("", |_, _, _| panic!("files alone, or nothing")).0);
        // Too long as typed: Discord says so.
        seen(|s| s.limit = 1);
        assert!(enter("hi", |_, _, _| panic!("not asked")).0);
        seen(|s| s.limit = 2000);
        // A thread is being created already.
        let mut v = view("hi");
        v[(THREAD_BUSY / 8) as usize] = 1 << (8 * (THREAD_BUSY % 8));
        assert!(given(&v, [NONE, 0, 0], [NONE, 0, 0], |_, _, _| panic!("not asked")).0);
        // The box can't be read.
        let mut v = view("hi");
        v[(THREAD_BOX / 8) as usize] = 9;
        assert!(given(&v, [NONE, 0, 0], [NONE, 0, 0], |_, _, _| panic!("not asked")).0);
        // A GIF picked.
        let link = string("https://gif");
        let (go, text, _) = given(&view("hi"), link, [NONE, 0, 0], |_, _, _| panic!("not asked"));
        assert_eq!((go, text), (true, link));
        drop_text(link);
        assert_eq!(live(), 0);
    }

    #[test]
    fn a_text_made_too_long_is_discords_to_refuse() {
        let (go, text, _) = enter("hi", |_, _, _| Verdict::Replace("a".repeat(2001)));
        assert!(go, "its submit checks the length before anything is created, and says so");
        assert_eq!(text[2], 2001);
        drop_text(text);
        assert_eq!(live(), 0);
    }

    #[test]
    fn a_dropped_message_creates_nothing() {
        assert!(!enter("hi", |_, _, _| Verdict::Drop).0);
        assert!(!enter("hi", |_, _, _| Verdict::Replace(" ".into())).0, "nothing left to send");
        assert_eq!(live(), 0);
    }

    fn ids(id: u64) -> Words {
        let p = unsafe { alloc(8, 8) } as *mut u64;
        unsafe { p.write(id) };
        [1, p as u64, 1]
    }

    #[test]
    fn a_sticker_becomes_a_link() {
        // Waiting above the box: it stays there (Discord takes it off once the thread is made).
        seen(|s| s.staged = Some(STICKER));
        let (go, text, list) = enter("hi", |_, _, s| { assert_eq!(s.unwrap().sticker.id, STICKER); Verdict::WithoutSticker("hi https://s".into()) });
        assert_eq!((go, text_of(text).as_str(), list), (true, "hi https://s", EMPTY_LIST));
        assert_eq!(seen(|s| s.staged.take()), Some(STICKER));
        drop_text(text);
        // Picked and sent at once.
        let (go, text, list) = given(&view("in the box"), EMPTY_TEXT, ids(STICKER), |t, _, s| { assert_eq!((t, s.is_some()), ("", true)); Verdict::WithoutSticker("https://s".into()) });
        assert_eq!((go, text_of(text).as_str(), list), (true, "https://s", EMPTY_LIST));
        drop_text(text);
        // Stopped: both are freed.
        assert!(!given(&view(""), EMPTY_TEXT, ids(STICKER), |_, _, _| Verdict::Drop).0);
        assert_eq!(live(), 0);
    }

    fn question(resend: bool) -> Question { Question { title: "t", subtitle: None, body: None, confirm: "c", cancel: "x", critical: true, dont_show_again: None, resend, by: "P" } }

    #[test]
    fn a_question_about_text_sends_it_as_typed_and_one_about_a_sticker_creates_nothing() {
        assert_eq!(enter("hi", |_, _, _| Verdict::Ask(question(true))), (true, [NONE, 0, 0], [NONE, 0, 0]));
        assert!(seen(|s| s.told.is_empty()));
        seen(|s| s.staged = Some(STICKER));
        assert!(!enter("hi", |_, _, _| Verdict::Ask(question(true))).0);
        assert!(!enter("hi", |_, _, _| Verdict::Ask(question(false))).0);
        let told = seen(|s| std::mem::take(&mut s.told));
        assert_eq!(told, [cant_embed("P"), question(false)], "no Send Anyway that couldn't send");
        assert!(!told[0].resend);
        assert_eq!(seen(|s| s.staged.take()), Some(STICKER), "the sticker still waits");
        assert_eq!(live(), 0);
    }

    #[test]
    fn an_animated_sticker_goes_as_a_gif() {
        seen(|s| { s.staged = Some(STICKER); s.gif = Got::Making; });
        let ask = |_: &str, _: Place, _: Option<StickerFacts>| Verdict::WithStickerGif("hi".into(), GIF);
        assert!(!enter("hi", ask).0, "not made yet");
        assert_eq!(seen(|s| (s.staged, s.added.len())), (Some(STICKER), 0));
        seen(|s| s.gif = Got::Ready(Arc::new(vec![1, 2, 3])));
        let (go, text, list) = enter("hi", ask);
        assert_eq!((go, text_of(text).as_str(), list), (true, "hi", EMPTY_LIST));
        assert_eq!(seen(|s| (s.staged, std::mem::take(&mut s.added))), (None, vec![(GIF.file_name().len() as u64, vec![1, 2, 3], "clipboard".to_string())]));
        drop_text(text);
        // Discord refuses the file: nothing is created, the sticker stays.
        seen(|s| { s.staged = Some(STICKER); s.takes_files = false; });
        assert!(!enter("hi", ask).0);
        assert_eq!(seen(|s| s.staged), Some(STICKER));
        // Too long with it: no file is added, and Discord's submit refuses the text.
        seen(|s| { s.takes_files = true; s.added.clear(); });
        let (go, text, _) = enter("hi", |_, _, _| Verdict::WithStickerGif("a".repeat(2001), GIF));
        assert_eq!((go, text[2], seen(|s| s.added.len())), (true, 2001, 0));
        drop_text(text);
        // Discord gives no memory: nothing is created.
        seen(|s| s.no_memory = true);
        let d = discord();
        let at = At { view: View::Thread, this: 0, client: unsafe { client_ref(0) }, channel: PARENT, cx: cx() };
        assert!(!unsafe { d.add(at, GIF, &[1, 2, 3]) });
        assert!(unsafe { d.ready(at, "hi", None, true) }.is_none());
        seen(|s| s.no_memory = false);
        assert_eq!(live(), 0);
    }

    // ---------------------------------------------------------------- posts

    fn form(body: &str) -> Box<[u64; 0x5c0 / 8]> {
        let mut f = Box::new([0u64; 0x5c0 / 8]);
        f[(FORUM_CHANNEL / 8) as usize] = PARENT;
        f[(FORUM_BODY / 8) as usize..][..3].copy_from_slice(&string(body));
        unsafe { ((f.as_mut_ptr() as u64 + FORUM_SHOWN) as *mut u8).write(1) };
        f
    }
    fn body(f: &[u64; 0x5c0 / 8]) -> Words { f[(FORUM_BODY / 8) as usize..][..3].try_into().unwrap() }
    /// The form's submit: what it posts (body, sticker), if it runs. `posts`: it isn't refused.
    fn post(f: &mut Box<[u64; 0x5c0 / 8]>, posts: bool, ask: impl FnOnce(&str, Place, Option<StickerFacts>) -> Verdict) -> Option<(String, Option<u64>)> {
        let this = f.as_mut_ptr() as u64;
        let mut out = None;
        unsafe {
            forum_go(&discord(), |t, p, _, s| ask(t, p, s), this, cx(), || {
                out = Some((text_of(((this + FORUM_BODY) as *const Words).read()), seen(|s| s.staged)));
                if posts { forum_draft(this); ((this + FORUM_BUSY) as *mut u8).write(1); }
            })
        };
        out
    }

    #[test]
    fn a_posts_body_is_changed_and_the_form_keeps_what_was_typed() {
        let mut f = form(" hi :hi: ");
        let before = *f;
        let sent = post(&mut f, true, |t, p, _| { assert_eq!((t, p.channel, p.guild), ("hi <:hi:7>", Some(PARENT), Some(SERVER))); Verdict::Replace("bye".into()) });
        assert_eq!(sent, Some(("bye".into(), None)));
        assert_eq!(body(&f), body(&before), "the same words in the same memory");
        for i in (0..f.len()).filter(|&i| i != (FORUM_BUSY / 8) as usize) { assert_eq!(f[i], before[i], "word {i} isn't Vinny's to touch"); }
        assert_eq!(seen(|s| std::mem::take(&mut s.drafts)), ["bye", " hi :hi: "], "the draft saved last is the typed text");
        drop_text(body(&f));
        // Refused (too long): the form as it was, and no draft of Vinny's.
        let mut f = form("hi");
        assert_eq!(post(&mut f, false, |_, _, _| Verdict::Replace("a".repeat(2001))).unwrap().0.len(), 2001, "Discord's submit checks it");
        assert_eq!((text_of(body(&f)).as_str(), seen(|s| s.drafts.len())), ("hi", 0));
        drop_text(body(&f));
        assert_eq!(live(), 0);
    }

    #[test]
    fn a_post_plugins_leave_alone_or_discord_refuses() {
        let mut f = form("hi");
        assert_eq!(post(&mut f, false, |_, _, _| Verdict::Keep).unwrap().0, "hi");
        assert_eq!(post(&mut f, false, |_, _, _| Verdict::Drop), None);
        for missing in [0x100, 0x100_0000, 0x1_0000_0000] {
            seen(|s| s.missing = missing);
            assert!(post(&mut f, false, |_, _, _| panic!("no title yet")).is_some());
        }
        seen(|s| { s.missing = 0; s.open = 0; });
        assert!(post(&mut f, false, |_, _, _| panic!("no posting here")).is_some());
        seen(|s| s.open = 1);
        unsafe { ((f.as_mut_ptr() as u64 + FORUM_SHOWN) as *mut u8).write(0) };
        assert!(post(&mut f, false, |_, _, _| panic!("the form only opens")).is_some());
        unsafe { ((f.as_mut_ptr() as u64 + FORUM_SHOWN) as *mut u8).write(1) };
        assert!(post(&mut f, true, |_, _, _| Verdict::Keep).is_some());
        assert!(post(&mut f, false, |_, _, _| panic!("posting already")).is_some());
        drop_text(body(&f));
        assert_eq!(live(), 0);
    }

    #[test]
    fn a_posts_sticker_is_off_only_while_it_is_sent() {
        seen(|s| s.staged = Some(STICKER));
        let mut f = form("hi");
        assert_eq!(post(&mut f, true, |_, _, s| { assert!(s.is_some()); Verdict::WithoutSticker("hi https://s".into()) }), Some(("hi https://s".into(), None)));
        assert_eq!(seen(|s| (s.staged, s.restaged)), (Some(STICKER), 1), "Discord takes it off once the post is made");
        drop_text(body(&f));
        // As a GIF: that waits among the files now, so the sticker is gone.
        seen(|s| s.gif = Got::Ready(Arc::new(vec![1, 2, 3])));
        let mut f = form("hi");
        assert_eq!(post(&mut f, true, |_, _, _| Verdict::WithStickerGif("hi".into(), GIF)), Some(("hi".into(), None)));
        assert_eq!(seen(|s| (s.staged, s.restaged, s.files)), (None, 1, 1));
        drop_text(body(&f));
        assert_eq!(live(), 0);
    }

    /// The addresses are this build's, on the frozen Discord, and say what the code relies on.
    #[test]
    #[ignore = "reads the frozen Discord"]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in CALLED.into_iter().chain(MEANING) {
            assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0);
            assert_ne!(crate::settings_menu::section_hash(&m, r), Some(r.2 ^ 1));
        }
        for r in [THREAD, FORUM] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        // ldrb wT, [xN, #o] / ldr xT, [xN, #o] / add xD, xN, #o, whatever T and D are.
        let ldrb = |i: u32, n: u32, o: u64| i & 0xffff_ffe0 == 0x3940_0000 | (o as u32) << 10 | n << 5;
        let ldr = |i: u32, n: u32, o: u64| i & 0xffff_ffe0 == 0xf940_0000 | (o as u32 / 8) << 10 | n << 5;
        let add = |i: u32, n: u32, o: u64| i & 0xffff_ffe0 == 0x9100_0000 | (o as u32) << 10 | n << 5;
        let bl = |o: u64| { let i = at(o); assert_eq!(i >> 26, 0b100101, "+{o:#x}"); (o as i64 + (((i << 6) as i32 >> 6) as i64) * 4) as u64 };
        assert!(ldrb(at(0x20c22fc), 0, THREAD_BUSY));
        assert!(add(at(0x20c235c), 0, THREAD_CLIENT));
        assert!(ldr(at(0x20c26e8), 23, THREAD_CHANNEL));
        assert_eq!(at(0x20c24a8), 0xb940_0000 | (THREAD_BOX as u32 / 4) << 10 | 23 << 5 | 1, "ldr w1, [x23, #0x7a0] (the box)");
        assert_eq!(at(0x20c2518), 0xa943_8700, "ldp x0, x1, [x24, #0x38] (its text)");
        assert_eq!(at(0x20c25a8), 0x5280_0042, "mov w2, #2 (the stickers' kind)");
        assert_eq!((bl(0x20c2360), bl(0x20c2524), bl(0x20c25ac)), (CLIENT_REF.0, TRIM.0, 0x60df2a4));
        assert!(ldrb(at(0x60f63a8), 21, FORUM_BUSY));
        assert!(ldrb(at(0x60f63b0), 21, FORUM_SHOWN));
        assert!(add(at(0x60f65bc), 21, FORUM_BODY));
        assert!(ldr(at(0x60f65d8), 21, FORUM_CHANNEL));
        assert_eq!((bl(0x60f63a0), bl(0x60f63c4), bl(0x60f6528), bl(0x60f65a4), bl(0x60f65e4)), (FORUM_OPEN.0, FORUM_MISSING.0, TRIM.0, FORUM_DRAFT.0, 0x60df2a4));
        // The bits that stop the submit.
        assert_eq!([at(0x60f64cc), at(0x60f64d0), at(0x60f64d4)], [0xd280_2008, 0xf2a0_2008, 0xf2c0_0028]);
    }
}
