//! Plugins change a message just before Discord sends it: Vencord's
//! `addMessagePreSendListener`, for the chat box.
//!
//! Stable 2.0.102170 (`vault/Research/Message Send.md`, `Port 989 Send.md`): Enter runs the chat
//! pane's submit (pane_submit.rs, `+0x3c6ff0c`). It reads the box, does
//! Discord's own checks (slash command, `s/old/new`, reaction, slowmode, too
//! long, "this pings everyone?") and, when the message may go, hands it to
//! `+0x3c6f410(pane, channel, typed text, message, window, cx)`. That message
//! owns one final string. The grey "sending" row and the request are both made
//! from it further down; the box is emptied and the reply taken further down
//! too. So a message changed here is the same everywhere, and one dropped here
//! leaves the box, the reply and the files as they were.
//!
//! Vinny stands in for that function. It asks the plugins, puts their text in
//! the place of Discord's (in memory from Discord's own allocator, as Discord
//! frees it), and goes on with Discord's function. Slash commands, `s/old/new`
//! and reactions pass through untouched; forwards, stickers sent at once, GIFs
//! from the picker, polls and voice messages never come here. A sticker waiting
//! above the box goes with the message (Discord takes it further down): plugins
//! that asked are told about it, even with no text, and may have it taken off
//! (`sticker_send.rs`), or sent as a GIF file (`sticker_file.rs`): the GIF is
//! added to the files waiting above the box, and a message without files
//! becomes Discord's own "text with files" message, so Discord's files route
//! sends the text and the GIF as one message, as Vencord's one Enter does. If
//! anything isn't as expected, the message goes out exactly as written; with a
//! GIF asked for, nothing is sent and the box keeps everything. Text is never
//! logged, only lengths.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Once, OnceLock};

use vinny::core::{EmojiFacts, Outgoing, Place, Question, StickerFacts, StickerGif, Verdict, Wait};
use vinny::drive_queue::{self as dq, AtEnter, Held};

use crate::sticker_file::Got;

type Range = (u64, u64, u64);

/// `(pane, channel id, typed ptr, typed len, *message, window, cx)`: sends the
/// message, and owns it from here. The one function replaced.
const SEND: Range = (0x3c6f410, 0x3c6f8bc, 0xfedb3a4018b6a728);

// What follows is checked, not patched: each one holds a fact used below.

/// Writes the message (`TEXT`, `TEXT_WITH_FILES` and where their string is).
const CLASSIFY: Range = (0xc6b9108, 0xc6b97cc, 0x134a8842e885f2d8);
/// `SEND`'s only caller: copies the message and leaves it to `SEND`.
const SEND_STEP: Range = (0x3c70734, 0x3c7083c, 0x69ac0f0de6d46ea2);
/// Where the string goes from `SEND`: plain text, text with files, scheduled.
const SEND_TEXT: Range = (0x3c6e89c, 0x3c6ed94, 0xd959702674201bfd);
const SEND_FILES: Range = (0x3bef6b0, 0x3bef7dc, 0x2c757214a6422e63);
const SEND_FILES_TEXT: Range = (0x3c719ec, 0x3c71e08, 0xb7b84d437c489fc3);
const SEND_LATER: Range = (0x3c8df94, 0x3c8e4b0, 0xf31a6b4347693e1f);

/// Frees what a message owns: `(*message)`. Called when nothing is sent.
const DROP_MESSAGE: Range = (0x3aa07d8, 0x3aa08d4, 0x24955536094bd28d);
/// `(pane, ptr, len, cx) -> 1` if the text is over this account's limit, after
/// showing Discord's own "too long" notice. Text with files runs it anyway.
const TOO_LONG: Range = (0x3c90824, 0x3c908cc, 0x79f2f109e8079a73);
/// The limit itself, under the cache's read lock, and the count.
const TOO_LONG_CHECK: Range = (0xbdb5954, 0xbdb5afc, 0xa5c2cf76848a570e);
const TOO_LONG_COUNT: Range = (0xc6ba7a0, 0xc6ba800, 0xd03f536b7ae757d4);
/// Discord's allocator: `(size, align) -> ptr` and `(ptr, size, align)`. The
/// system malloc and free, with Discord's own byte counts kept right.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const FREE: Range = (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3);

const CHECKED: [Range; 13] = [
    SEND, CLASSIFY, SEND_STEP, SEND_TEXT, SEND_FILES, SEND_FILES_TEXT, SEND_LATER,
    DROP_MESSAGE, TOO_LONG, TOO_LONG_CHECK, TOO_LONG_COUNT, ALLOC, FREE,
];

/// `(pane, channel, *link, *_, *_, window, cx)`: sends a GIF picked, and owns the link (a
/// `String`), which becomes the message's text. Hooked for SilentMessageToggle only.
const SEND_GIF: Range = (0x3c8522c, 0x3c855e8, 0xe01439bddd8383a2);
/// Where Discord takes a leading `@silent` off and sets the message's flag 0x1000 instead, before
/// the grey row and the request are made: the strip (two functions), and the tasks that call it
/// for a text (a GIF's too) and for files (two of them, and the request's maker).
const SILENT: [Range; 6] = [
    (0xe2eaffc, 0xe2eb050, 0xd8dc714ba6845f18),
    (0xe2eb050, 0xe2eb158, 0x81c1c53598a096c5),
    (0xba62740, 0xba65640, 0x437f414730d10ff7),
    (0xaf5fa68, 0xaf62cd4, 0x3f4986424d932913),
    (0xaf85bc8, 0xaf88e24, 0xf6072a877bb9e3ad),
    (0xbd95cb8, 0xbd965a8, 0x1519550a86f5a83d),
];
/// The GIF's own task, and the three steps from there to the text's.
const GIF_TASK: [Range; 4] = [
    (0x3bae6fc, 0x3baf14c, 0x9537f341137ef6f8),
    (0x3b90010, 0x3b9014c, 0x85bf35723766219f),
    (0xbc107c0, 0xbc108a8, 0xb1b66fa3be480104),
    (0xba624a4, 0xba62740, 0xba827e80eee21e73),
];

/// The pane's client from `cx`, as `TOO_LONG` gets it: `(cx) -> &store`.
const STORE: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
/// `(cache, channel id) -> (1, server id)` or `(0, _)`. Takes and gives back
/// the cache's read lock itself.
const SERVER_OF: Range = (0xbc8da00, 0xbc8dbc4, 0x4c392a7eb212c32d);
/// The client in the store, and the cache in the client.
const STORE_CLIENT: u64 = 0x20;
const CLIENT_CACHE: u64 = 0x7d8;

/// `(&Vec<String>)`: frees the list a plain-text message keeps after its string
/// (the emoji it uses), when the message becomes one with files.
const DROP_STRINGS: Range = (0x3a78b20, 0x3a78b5c, 0xc76ecd27b4ac746c);
/// In a plain-text message: the list, and a flag byte. In one with files: the
/// flag byte (its words `+0x8..+0x28` are never read nor freed by Discord).
const TEXT_LIST: usize = 0x20;
const TEXT_FLAG: usize = 0x38;
const FILES_FLAG: usize = 0x40;

/// The message's first word: plain text (string at `+0x8`), and text with
/// files (string at `+0x28`). Every other value is something plugins don't see.
const TEXT: i64 = 0xc;
const TEXT_WITH_FILES: i64 = -1;

/// No message's string is near this big; anything over it isn't a string.
const SANE: usize = 1 << 20;

/// A Rust `String` as Discord lays it out. `cap` 0 owns no memory.
#[repr(C)]
#[derive(Clone, Copy)]
struct Text { cap: usize, ptr: *mut u8, len: usize }

/// An `Option<u64>` returned in x0 and x1.
#[repr(C)]
struct Maybe { some: u64, value: u64 }

type SendGif = unsafe extern "C-unwind" fn(u64, u64, *mut Text, u64, u64, u64, u64);
type Send = unsafe extern "C-unwind" fn(u64, u64, *const u8, usize, *mut u8, u64, u64);

/// Discord's functions, where they are in this process.
#[derive(Clone, Copy)]
struct Discord {
    drop_message: unsafe extern "C-unwind" fn(*mut u8),
    too_long: unsafe extern "C-unwind" fn(u64, *const u8, usize, u64) -> u32,
    alloc: unsafe extern "C-unwind" fn(usize, usize) -> *mut u8,
    free: unsafe extern "C-unwind" fn(*mut u8, usize, usize),
    /// `None` if this build's lookup isn't the known one: plugins then aren't
    /// told the server, nor anything about emoji.
    server: Option<ServerOf>,
    /// What Discord knows about the text's emoji, if a plugin wants to know:
    /// `(cache, channel id, text)`.
    emoji: unsafe fn(u64, u64, &str) -> Option<EmojiFacts>,
    /// The sticker waiting above the box, if a plugin wants to know: `(cx,
    /// channel id) -> (sticker id, cache)`.
    staged: unsafe fn(u64, u64) -> Option<(u64, u64)>,
    /// What Discord knows about it: `(cache, channel id, sticker id)`.
    sticker: unsafe fn(u64, u64, u64) -> Option<StickerFacts>,
    /// Takes it off: `(cx, channel id) -> it was there`.
    unstage: unsafe fn(u64, u64) -> bool,
    /// An animated sticker's GIF, if it is made.
    gif: fn(StickerGif) -> Got,
    /// Adds it to the files waiting above the box: `(pane, gif, bytes, cx) -> taken`.
    add_file: unsafe fn(u64, StickerGif, &[u8], u64) -> Option<bool>,
    /// `DROP_STRINGS`, if it is the known one: without it a message with a GIF
    /// is held, and the next Enter sends it ([`Discord::hold`]).
    drop_strings: Option<unsafe extern "C-unwind" fn(*mut [u64; 3])>,
    /// Shows a plugin's question ([`crate::question::ask`]): `(question, where the message
    /// waits, window, cx) -> shown`.
    ask: unsafe fn(Question, Option<crate::question::Waiting>, u64, u64) -> bool,
    /// Holds the message for a plugin that waits for the web, and sends it once the answer is
    /// there ([`crate::send_wait::hold`]): `(wait, typed, where it waits, window, cx) -> it waits`.
    wait: unsafe fn(Wait, &str, Option<crate::question::Waiting>, u64, u64) -> bool,
    /// Whether a message in this channel may only go as the plugins made it, so not at all when
    /// they couldn't be asked ([`crate::send_wait::must_change`]), and saying so.
    must_change: fn(u64) -> bool,
    refused: fn(),
    /// FakeNitro's Drive files waiting for a message (`drive_upload.rs`).
    drive: Drive,
    /// Research only (`VINNY_RESEARCH_STICKER_GIF_HOLD=1`): a message with a GIF
    /// is held, the GIF and the text wait in the box, and the next Enter sends
    /// them (Vencord before 2026-12-05).
    hold: bool,
}

/// The Drive files' queue, as the send sees it.
#[derive(Clone, Copy)]
struct Drive {
    /// What waits for Enter in this channel (holding it as `Held` if it isn't done), and whether
    /// the links are in the text already (Vinny's own resend put them in an empty box).
    at_enter: fn(u64, Held) -> (AtEnter, bool),
    /// The message carrying the channel's links went on to Discord's send.
    sent: fn(u64),
}

#[derive(Clone, Copy)]
struct ServerOf {
    store: unsafe extern "C-unwind" fn(u64) -> u64,
    server_of: unsafe extern "C-unwind" fn(u64, u64) -> Maybe,
}

static DISCORD: OnceLock<Discord> = OnceLock::new();
/// Discord's `SEND`, as moved by the hook.
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static GIF_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Whether [`SILENT`] is what this build has.
static CAN_SILENCE: AtomicBool = AtomicBool::new(false);

/// What to do with the message once the plugins have answered.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    AsWritten,
    /// Send nothing; the box keeps its text, and the sticker waiting above it.
    Nothing(&'static str),
    /// This text, and (`true`) without the sticker waiting above the box.
    Changed(String, bool),
    /// This text, without the sticker, and with it as a GIF file.
    WithGif(String, StickerGif),
    /// Send nothing yet: a plugin asks this first. The box keeps its text and its sticker.
    Ask(Question),
    /// Send nothing yet: a plugin waits for the web. The box keeps everything.
    Wait(Wait),
}

/// Where the message keeps its string, and whether it has files.
fn text_at(tag: i64) -> Option<(usize, bool)> {
    match tag {
        TEXT => Some((0x8, false)),
        TEXT_WITH_FILES => Some((0x28, true)),
        _ => None,
    }
}

/// The string inside the message (it may be empty), and whether the message
/// has files. `None` for messages plugins don't see.
///
/// # Safety
/// `message` must be the message `SEND` was given.
unsafe fn find_text(message: *mut u8) -> Option<(*mut Text, bool)> {
    if message.is_null() || !(message as usize).is_multiple_of(8) { return None; }
    let (at, files) = text_at(unsafe { (message as *const i64).read() })?;
    let text = unsafe { message.add(at) } as *mut Text;
    let t = unsafe { text.read() };
    (t.len <= t.cap && t.cap <= SANE).then_some((text, files))
}

/// A copy of the text. `None` if it isn't readable, valid text.
///
/// # Safety
/// `text` must come from `find_text`.
unsafe fn copy(text: *const Text) -> Option<String> {
    let t = unsafe { text.read() };
    if t.len == 0 { return Some(String::new()); }
    String::from_utf8(vinny_hook::inline::safe_read(t.ptr as u64, t.len)?).ok()
}

/// Whether Discord would find nothing to send in `text`: only spaces, with or
/// without `@silent` in front. It finds out after it has emptied the box.
fn blank(text: &str) -> bool {
    let space = |c: char| c.is_whitespace() || c == '\u{feff}';
    let text = text.trim_matches(space);
    match text.strip_prefix("@silent") {
        Some(rest) => rest.is_empty(),
        None => text.is_empty(),
    }
}

/// Text length as Discord counts it (UTF-16 units: most emoji are 2). For the log.
pub(crate) fn length(text: &str) -> usize { text.encode_utf16().count() }

/// The plugins' answer as a plan, for a message with or without files and a
/// sticker waiting above the box.
pub(crate) fn plan(verdict: Verdict, typed: &str, files: bool, sticker: bool) -> Plan {
    match verdict {
        Verdict::Keep => Plan::AsWritten,
        Verdict::Drop => Plan::Nothing("a plugin stopped the message"),
        Verdict::Replace(new) if new == typed => Plan::AsWritten,
        Verdict::Replace(new) if !files && !sticker && blank(&new) => Plan::Nothing("the plugins left no text to send"),
        Verdict::Replace(new) => Plan::Changed(new, false),
        // Only a message with a sticker has one to take off (the runtime sees to it).
        Verdict::WithoutSticker(new) if !sticker => plan(Verdict::Replace(new), typed, files, sticker),
        Verdict::WithoutSticker(new) if !files && blank(&new) => Plan::Nothing("the plugins left nothing to send"),
        Verdict::WithoutSticker(new) => Plan::Changed(new, true),
        Verdict::WithStickerGif(new, _) if !sticker => plan(Verdict::Replace(new), typed, files, sticker),
        // A file goes, so even no text is something to send.
        Verdict::WithStickerGif(new, gif) => Plan::WithGif(new, gif),
        Verdict::Ask(question) => Plan::Ask(question),
        Verdict::Wait(wait) => Plan::Wait(wait),
    }
}

/// Makes a plain-text message (`TEXT`) one with files (`TEXT_WITH_FILES`), as
/// Discord's classifier writes it when files wait above the box: the string
/// moves to `+0x28` and the flag to `+0x40`, and the emoji list is freed.
///
/// # Safety
/// `message` must be a live `TEXT` message as `SEND` was given it.
unsafe fn as_files(drop_strings: unsafe extern "C-unwind" fn(*mut [u64; 3]), message: *mut u8) {
    let words = message as *mut u64;
    // Everything first: the string's new place covers the list's old one.
    let text: [u64; 3] = unsafe { [words.add(1).read(), words.add(2).read(), words.add(3).read()] };
    let mut list: [u64; 3] = unsafe { (message.add(TEXT_LIST) as *const [u64; 3]).read() };
    let flag = unsafe { message.add(TEXT_FLAG).read() };
    unsafe { drop_strings(&mut list) };
    unsafe {
        words.write(TEXT_WITH_FILES as u64);
        for i in 1..5 { words.add(i).write(0); }
        for (i, w) in text.into_iter().enumerate() { words.add(5 + i).write(w); }
        message.add(FILES_FLAG).write(flag);
    }
}

/// Puts `new` in the string's place, in memory Discord can free, and frees the
/// old text. `false` (and nothing changed) if Discord gives no memory.
///
/// # Safety
/// `text` must be a live string owned by the message, as `find_text` gives it.
unsafe fn put(discord: &Discord, text: *mut Text, new: &str) -> bool {
    // An empty String has no memory of its own: capacity 0 is never freed.
    let mut fresh = Text { cap: 0, ptr: std::ptr::without_provenance_mut(1), len: 0 };
    if !new.is_empty() {
        let ptr = unsafe { (discord.alloc)(new.len(), 1) };
        if ptr.is_null() { return false; }
        unsafe { std::ptr::copy_nonoverlapping(new.as_ptr(), ptr, new.len()) };
        fresh = Text { cap: new.len(), ptr, len: new.len() };
    }
    let old = unsafe { text.replace(fresh) };
    if old.cap != 0 { unsafe { (discord.free)(old.ptr, old.cap, 1) }; }
    true
}

/// Logs (lengths only). A panic stays inside Vinny.
fn say(line: impl FnOnce() -> String) {
    let _ = catch_unwind(AssertUnwindSafe(|| crate::log(&format!("send: {}", line()))));
}

/// The client's cache.
///
/// # Safety
/// `cx` must be the one `SEND` was given, on the thread it was given on.
unsafe fn cache_of(discord: &Discord, cx: u64) -> Option<u64> {
    let find = discord.server?;
    let store = unsafe { (find.store)(cx) };
    if store == 0 { return None; }
    let client = unsafe { ((store + STORE_CLIENT) as *const u64).read() };
    if client == 0 { return None; }
    let cache = unsafe { ((client + CLIENT_CACHE) as *const u64).read() };
    (cache != 0).then_some(cache)
}

/// The server `channel` is in, from Discord's own lookup.
///
/// # Safety
/// `cache` must come from `cache_of`, on the same thread.
unsafe fn server_of(discord: &Discord, cache: u64, channel: u64) -> Option<u64> {
    let found = unsafe { (discord.server?.server_of)(cache, channel) };
    (found.some == 1 && found.value != 0).then_some(found.value)
}

/// Sends nothing, for a message that may only go as the plugins made it. Always `false`.
///
/// # Safety
/// As [`go_on`].
unsafe fn refuse(discord: &Discord, message: *mut u8, why: &str) -> bool {
    unsafe { (discord.drop_message)(message) };
    say(|| format!("{why}, and it may not go as written; nothing was sent and the box keeps everything"));
    (discord.refused)();
    false
}

/// Asks the plugins about the message and does what they say to it. `true`:
/// go on and send it. `false`: nothing is sent, and the message is freed.
///
/// Discord's functions are called outside `catch_unwind`: a panic of its own
/// passes through to Discord, as it would without Vinny.
///
/// # Safety
/// The arguments must be the ones `SEND` was given.
unsafe fn go_on(discord: &Discord, ask: impl FnOnce(&str, Place, Option<EmojiFacts>, Option<StickerFacts>) -> Verdict, pane: u64, channel: u64, message: *mut u8, window: u64, cx: u64) -> bool {
    let Some((text, files)) = (unsafe { find_text(message) }) else { return true };
    // Discord's own peek, outside `catch_unwind` as its other functions are.
    let staged = unsafe { (discord.staged)(cx, channel) };
    // Files sent without text, and nothing at all: not the plugins' to see.
    if unsafe { (*text).len } == 0 && staged.is_none() { return true; }
    let Some(typed) = catch_unwind(|| unsafe { copy(text) }).ok().flatten() else {
        if (discord.must_change)(channel) { return unsafe { refuse(discord, message, "the text isn't where Vinny expects it") }; }
        static ONCE: Once = Once::new();
        ONCE.call_once(|| say(|| "the text isn't where Vinny expects it; messages go out as written".into()));
        return true;
    };
    let cache = unsafe { cache_of(discord, cx) };
    let place = Place { channel: (channel != 0).then_some(channel), guild: cache.and_then(|c| unsafe { server_of(discord, c, channel) }) };
    let emoji = cache.and_then(|c| unsafe { (discord.emoji)(c, channel, &typed) });
    let sticker = staged.and_then(|(id, cache)| unsafe { (discord.sticker)(cache, channel, id) });
    let planned = match catch_unwind(AssertUnwindSafe(|| plan(ask(&typed, place, emoji, sticker), &typed, files, staged.is_some()))) {
        Ok(planned) => planned,
        // Without text there is nothing to translate.
        Err(_) if !blank(&typed) && (discord.must_change)(channel) => return unsafe { refuse(discord, message, "Vinny failed while asking the plugins") },
        Err(_) => {
            say(|| "Vinny failed while asking the plugins; the message went out as written".into());
            Plan::AsWritten
        }
    };
    let (was, now, unstuck) = match planned {
        Plan::AsWritten => return true,
        Plan::Nothing(why) => {
            unsafe { (discord.drop_message)(message) };
            say(|| format!("{why}; nothing was sent and the text box keeps its text{}", if staged.is_some() { " and its sticker" } else { "" }));
            return false;
        }
        Plan::Changed(new, unstick) => {
            let (was, now) = (length(&typed), length(&new));
            // Always Discord's own check: it would refuse too long text later
            // too, but only after it has emptied the box.
            if unsafe { (discord.too_long)(pane, new.as_ptr(), new.len(), cx) } != 0 {
                unsafe { (discord.drop_message)(message) };
                say(|| format!("the plugins made the text too long ({was} to {now} characters); Discord says so, nothing was sent and the text box keeps its text"));
                return false;
            }
            if !unsafe { put(discord, text, &new) } {
                if (discord.must_change)(channel) { return unsafe { refuse(discord, message, "no memory for the changed text") }; }
                say(|| "no memory for the changed text; the message went out as written".into());
                return true;
            }
            // Last, once nothing can stop the message: Discord's send further
            // down then finds no sticker, and sends the text alone.
            (was, now, unstick && unsafe { (discord.unstage)(cx, channel) })
        }
        Plan::WithGif(new, gif) => return unsafe { with_gif(discord, pane, channel, message, text, files, &typed, new, gif, cx) },
        Plan::Ask(question) => {
            unsafe { (discord.drop_message)(message) };
            // Where it waits (for a "Send Anyway", or to take a sticker sent at once off): the pane, by its handle in `cx`.
            let waiting = unsafe { crate::question::Waiting::of(Outgoing::Send, pane, channel, cx) };
            let kept = if staged.is_some() { "its text and its sticker" } else { "its text" };
            if unsafe { (discord.ask)(question, waiting, window, cx) } {
                say(|| format!("{} asks first (\"{}\"); nothing was sent yet and the box keeps {kept}", question.by, question.title));
            } else {
                say(|| format!("{} would ask first, and Vinny can't ask here; nothing was sent and the box keeps {kept}", question.by));
            }
            return false;
        }
        Plan::Wait(wait) => {
            unsafe { (discord.drop_message)(message) };
            let waiting = unsafe { crate::question::Waiting::of(Outgoing::Send, pane, channel, cx) };
            let by = wait.by;
            if unsafe { (discord.wait)(wait, &typed, waiting, window, cx) } {
                say(|| format!("{by} works on the text first ({} characters); nothing was sent yet and the box keeps everything", length(&typed)));
            } else {
                say(|| format!("{by} would work on the text first, and Vinny can't wait here; nothing was sent and the box keeps everything"));
            }
            return false;
        }
    };
    say(|| format!("plugins changed the text ({was} to {now} characters){}", if unstuck { " and took the sticker off" } else { "" }));
    true
}

/// Sends the message with the sticker above the box as a GIF file instead: every
/// refusal first, then the text, the GIF into the waiting files, the sticker
/// off, and (unless held) the message made one with files. Anything that stops
/// it before the GIF is in leaves the box as it was; Discord's own refusal of
/// the file (too big, too many) leaves the sticker where it is, as Vencord's
/// "too many uploads" does.
///
/// # Safety
/// As [`go_on`], with `text` and `files` from `find_text`, and no lock of
/// Discord's held.
#[allow(clippy::too_many_arguments)]
unsafe fn with_gif(discord: &Discord, pane: u64, channel: u64, message: *mut u8, text: *mut Text, files: bool, typed: &str, new: String, gif: StickerGif, cx: u64) -> bool {
    let nothing = |why: &str| {
        unsafe { (discord.drop_message)(message) };
        say(|| format!("{why}; nothing was sent and the text box keeps its text and its sticker"));
        false
    };
    let bytes = match (discord.gif)(gif) {
        Got::Ready(bytes) => bytes,
        Got::Making => {
            crate::send_wait::tell("The animated sticker isn't a GIF yet, so your message wasn't sent. Press Enter again in a moment.");
            return nothing("the animated sticker isn't a GIF yet (Vinny is making it): press Enter again in a moment");
        }
        Got::Failed => {
            crate::send_wait::tell("The animated sticker couldn't be made into a GIF, so your message wasn't sent.");
            return nothing("the animated sticker couldn't be made into a GIF (Vencord sends nothing then either)");
        }
    };
    let hold = discord.hold || (!files && discord.drop_strings.is_none());
    let (was, now) = (length(typed), length(&new));
    if !hold && new != typed {
        if unsafe { (discord.too_long)(pane, new.as_ptr(), new.len(), cx) } != 0 {
            return nothing(&format!("the plugins made the text too long ({was} to {now} characters); Discord says so"));
        }
        if !unsafe { put(discord, text, &new) } { return nothing("no memory for the changed text"); }
    }
    match unsafe { (discord.add_file)(pane, gif, &bytes, cx) } {
        Some(true) => {}
        Some(false) => return nothing("Discord didn't take the animated sticker's GIF (it says why when the file is too big or there are too many)"),
        None => return nothing("Vinny couldn't hand the animated sticker's GIF to Discord"),
    }
    // From here the GIF waits above the box: the sticker goes, whatever comes next.
    let unstuck = unsafe { (discord.unstage)(cx, channel) };
    let off = if unstuck { "took the sticker off" } else { "found no sticker to take off" };
    if hold {
        unsafe { (discord.drop_message)(message) };
        say(|| format!("the animated sticker waits above the box as a GIF ({} bytes), and Vinny {off}; this message is held, and Enter sends the text and the GIF", bytes.len()));
        return false;
    }
    if let (false, Some(drop_strings)) = (files, discord.drop_strings) { unsafe { as_files(drop_strings, message) }; }
    say(|| format!("plugins {} ({was} to {now} characters), {off} and sent it as a GIF ({} bytes){}", if new == typed { "kept the text" } else { "changed the text" }, bytes.len(), if now == 0 { " alone" } else { " with the text" }));
    true
}

/// Before the plugins: a message in a channel whose Drive files still upload waits. Nothing is
/// sent, and the box keeps its text, its reply and its files (as for a plugin's Drop); Vinny
/// sends it again when the uploads are done. `true`: go on.
///
/// # Safety
/// As [`go_on`].
unsafe fn drive_before(discord: &Discord, channel: u64, message: *mut u8) -> bool {
    let Some((text, _)) = (unsafe { find_text(message) }) else { return true };
    let how = match catch_unwind(|| unsafe { copy(text) }).ok().flatten() {
        Some(t) if !dq::blank(&t) => Held::Message,
        _ => Held::LinksAlone,
    };
    let (at, _) = (discord.drive.at_enter)(channel, how);
    if at != AtEnter::Hold { return true; }
    unsafe { (discord.drop_message)(message) };
    say(|| "FakeNitro's Drive upload for this channel isn't done: the message waits (nothing sent yet, the box keeps it) and goes once it is".into());
    false
}

/// After the plugins: the links of the channel's finished Drive files go at the end of the text,
/// each on its own line (the links alone with no text). Discord's own length check first; too
/// long sends nothing (Discord says so) and the links keep waiting. `true`: go on.
///
/// # Safety
/// As [`go_on`], after it said to go on.
unsafe fn drive_after(discord: &Discord, pane: u64, channel: u64, message: *mut u8, cx: u64) -> bool {
    let Some((text, _)) = (unsafe { find_text(message) }) else { return true };
    let (AtEnter::Send(links), in_text) = (discord.drive.at_enter)(channel, Held::Message) else { return true };
    let Some(typed) = catch_unwind(|| unsafe { copy(text) }).ok().flatten() else {
        say(|| "the text isn't where Vinny expects it; FakeNitro's Drive links keep waiting".into());
        return true;
    };
    if in_text || dq::has_links(&typed, &links) {
        (discord.drive.sent)(channel);
        say(|| format!("sent FakeNitro's Drive link{} alone", if links.len() == 1 { "" } else { "s" }));
        return true;
    }
    let new = dq::with_links(&typed, &links);
    if unsafe { (discord.too_long)(pane, new.as_ptr(), new.len(), cx) } != 0 {
        unsafe { (discord.drop_message)(message) };
        say(|| format!("the Drive link{} made the text too long ({} characters); Discord says so, nothing was sent and the links keep waiting", if links.len() == 1 { "" } else { "s" }, length(&new)));
        return false;
    }
    if !unsafe { put(discord, text, &new) } {
        say(|| "no memory for the Drive links; the message went out without them and they keep waiting".into());
        return true;
    }
    (discord.drive.sent)(channel);
    say(|| format!("added {} FakeNitro Drive link{} ({} to {} characters)", links.len(), if links.len() == 1 { "" } else { "s" }, length(&typed), length(&new)));
    true
}

/// `typed` as Discord sends it silently, as if `@silent` had been typed first. `None`: it was.
fn silenced(typed: &str) -> Option<String> {
    let space = |c: char| c.is_whitespace() || c == '\u{feff}';
    if typed.strip_prefix("@silent").is_some_and(|rest| rest.is_empty() || rest.starts_with(space)) { return None; }
    Some(if typed.is_empty() { "@silent".into() } else { format!("@silent {typed}") })
}

/// Makes the message silent (SilentMessageToggle): Discord's own `@silent` in front of its text,
/// after the plugins, where nobody sees it; Discord takes it off again and sets the flag
/// ([`SILENT`]). `Some(true)`: it is silent. `Some(false)`: nothing to make silent (a slash
/// command). `None`: nothing is sent, and the message is freed.
///
/// # Safety
/// As [`go_on`], after it said to go on.
unsafe fn silence(discord: &Discord, pane: u64, message: *mut u8, cx: u64) -> Option<bool> {
    // Its first word says what it is, whatever else can't be read.
    if message.is_null() || text_at(unsafe { (message as *const i64).read() }).is_none() { return Some(false); }
    let found = unsafe { find_text(message) }.and_then(|(text, files)| Some((text, files, catch_unwind(|| unsafe { copy(text) }).ok()??)));
    let why = match found {
        // A message that should be silent never goes out loud.
        None => "the text isn't where Vinny expects it, so it can't be made silent",
        Some((text, files, typed)) => match silenced(&typed) {
            None => return Some(true),
            // Discord counts a text without its `@silent`, but one with files with it.
            Some(new) if files && unsafe { (discord.too_long)(pane, new.as_ptr(), new.len(), cx) } != 0 => "with files, @silent makes the text too long; Discord says so",
            Some(new) if unsafe { put(discord, text, &new) } => return Some(true),
            Some(_) => "no memory to make it silent",
        },
    };
    unsafe { (discord.drop_message)(message) };
    say(|| format!("{why}; nothing was sent and the box keeps everything"));
    None
}

/// A GIF picked: silent too while SilentMessageToggle's bell is on.
unsafe extern "C-unwind" fn send_gif(pane: u64, channel: u64, link: *mut Text, a3: u64, a4: u64, window: u64, cx: u64) {
    if crate::silent_message::on() && let Some(discord) = DISCORD.get() {
        let new = catch_unwind(|| unsafe { copy(link) }).ok().flatten().map(|l| silenced(&l));
        match new {
            Some(new) if new.as_ref().is_none_or(|n| unsafe { put(discord, link, n) }) => { say(|| "a GIF goes silently".into()); crate::silent_message::sent(); }
            _ => say(|| "a GIF couldn't be made silent; it goes as Discord sends it".into()),
        }
    }
    let original: SendGif = unsafe { std::mem::transmute(GIF_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(pane, channel, link, a3, a4, window, cx) }
}

unsafe extern "C-unwind" fn send(pane: u64, channel: u64, typed: *const u8, typed_len: usize, message: *mut u8, window: u64, cx: u64) {
    // FakeNitro's Drive files waiting for a message: their own switch, on only while some wait
    // (they don't need a plugin that changes text to be on).
    let drive = crate::drive_upload::active();
    if drive { crate::drive_upload::reached(channel); }
    if drive && let Some(discord) = DISCORD.get() && !unsafe { drive_before(discord, channel, message) } { return; }
    // With no such plugin on this is one atomic load, and nothing is looked at.
    let again = crate::send_wait::sending();
    if (crate::native::sends_watched() || again) && let Some(discord) = DISCORD.get() {
        let ask = |text: &str, place: Place, emoji: Option<EmojiFacts>, sticker: Option<StickerFacts>| {
            let waiting = unsafe { crate::question::Waiting::of(Outgoing::Send, pane, channel, cx) };
            let outgoing = |again| crate::native::outgoing(Outgoing::Send, text, place, emoji.clone(), sticker.clone(), again);
            crate::send_wait::ask(waiting, text, crate::drive_upload::links_alone(channel), crate::question::confirmed(Outgoing::Send, channel), outgoing)
        };
        if !unsafe { go_on(discord, ask, pane, channel, message, window, cx) } { return; }
        // Sent again by Vinny, and the plugins never saw it: it doesn't go as typed.
        if !crate::send_wait::may_go() {
            unsafe { refuse(discord, message, "the message sent again couldn't be read") };
            return;
        }
    }
    // After the plugins, as nobody should see it; before the links, whose length check counts it.
    let silent = crate::silent_message::on() && match DISCORD.get().map(|d| unsafe { silence(d, pane, message, cx) }) {
        Some(None) => return,
        Some(Some(silent)) => silent,
        None => false,
    };
    if drive && let Some(discord) = DISCORD.get() && !unsafe { drive_after(discord, pane, channel, message, cx) } { return; }
    if silent {
        say(|| "the message goes silently".into());
        crate::silent_message::sent();
    }
    unsafe { crate::send_wait::gone(pane, channel, cx) };
    let original: Send = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(pane, channel, typed, typed_len, message, window, cx) }
}

/// Hooks the chat box's send if this is the build Vinny knows. Runs before
/// Discord's main (no other threads yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let known = |range: Range| crate::settings_menu::section_hash(m, range) == Some(range.2);
    if let Some(range) = CHECKED.into_iter().find(|r| !known(*r)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    vinny_hook::points::hookable(m, m.text_base + SEND.0)?;
    let at = |range: Range| (m.text_base + slide + range.0) as usize;
    let server = (known(STORE) && known(SERVER_OF)).then(|| unsafe {
        ServerOf { store: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64) -> u64>(at(STORE)), server_of: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64) -> Maybe>(at(SERVER_OF)) }
    });
    if server.is_none() { say(|| "plugins won't know which server a message is sent in, nor about its emoji (that lookup isn't what Vinny knows)".into()); }
    let discord = unsafe {
        Discord {
            drop_message: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u8)>(at(DROP_MESSAGE)),
            too_long: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *const u8, usize, u64) -> u32>(at(TOO_LONG)),
            alloc: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(usize, usize) -> *mut u8>(at(ALLOC)),
            free: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u8, usize, usize)>(at(FREE)),
            server,
            emoji: crate::emoji_facts::of,
            staged: crate::sticker_send::staged,
            sticker: crate::sticker_facts::of,
            unstage: crate::sticker_send::unstage,
            gif: crate::sticker_file::get,
            add_file: crate::sticker_file::add,
            drop_strings: known(DROP_STRINGS).then(|| std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut [u64; 3])>(at(DROP_STRINGS))),
            ask: crate::question::ask,
            wait: crate::send_wait::hold,
            must_change: crate::send_wait::must_change,
            refused: crate::send_wait::refused,
            drive: Drive { at_enter: crate::drive_upload::at_enter, sent: crate::drive_upload::sent },
            hold: std::env::var("VINNY_RESEARCH_STICKER_GIF_HOLD").is_ok_and(|v| v == "1"),
        }
    };
    DISCORD.set(discord).map_err(|_| "already hooked".to_string())?;
    let hook = unsafe { vinny_hook::inline::install(at(SEND), send as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    CAN_SILENCE.store(SILENT.into_iter().all(known), Ordering::Relaxed);
    if !can_silence() { say(|| "Discord's @silent isn't what Vinny knows; SilentMessageToggle has no button".into()); }
    else if let Err(e) = unsafe { install_gif(m, at(SEND_GIF)) } { say(|| format!("SilentMessageToggle: a GIF picked isn't silent: {e}")); }
    Ok(())
}

unsafe fn install_gif(m: &vinny_hook::macho::MachO, at: usize) -> Result<(), String> {
    if let Some(r) = GIF_TASK.into_iter().chain([SEND_GIF]).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    vinny_hook::points::hookable(m, m.text_base + SEND_GIF.0)?;
    let hook = unsafe { vinny_hook::inline::install(at, send_gif as *const () as usize)? };
    GIF_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

/// Whether a message can be made silent here.
pub fn can_silence() -> bool { CAN_SILENCE.load(Ordering::Relaxed) }

/// Whether [`install`] hooked the send.
pub fn hooked() -> bool { ORIGINAL.load(Ordering::Relaxed) != 0 }

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const PANE: u64 = 0x50;
    const CHANNEL: u64 = 0xc4a;
    const SERVER: u64 = 0x5e7;
    const WINDOW: u64 = 0x3d0;

    /// What the stand-ins for Discord's functions saw on this test's thread.
    struct Seen {
        /// Blocks handed out and not freed yet: address → size.
        live: std::collections::HashMap<usize, usize>,
        dropped: usize,
        asked_length: Vec<(u64, usize, u64)>,
        limit: usize,
        no_memory: bool,
        store: Box<[u64; 5]>,
        client: Box<[u64; 0x7e0 / 8]>,
        /// The sticker waiting above the box, and how often it was taken off.
        staged: Option<u64>,
        unstaged: usize,
        /// The animated sticker's GIF as `sticker_file` has it, the files added
        /// (pane, GIF, size, cx), Discord's answer to an add, and the lists freed.
        gif: Got,
        added: Vec<(u64, StickerGif, usize, u64)>,
        add_answer: Option<bool>,
        dropped_strings: Vec<[u64; 3]>,
        /// Questions shown: (question, where the message waits, window), and whether they can be.
        questions: Vec<(Question, Option<crate::question::Waiting>, u64)>,
        can_ask: bool,
        /// Messages held for the web: (who waits, the text, window), and whether they can be.
        waits: Vec<(Wait, String, u64)>,
        can_wait: bool,
        /// Auto Translate is on, and how often it was said that nothing was sent.
        must_change: bool,
        refused: usize,
    }
    thread_local!(static SEEN: RefCell<Seen> = RefCell::new(Seen {
        live: Default::default(), dropped: 0, asked_length: vec![], limit: 2000, no_memory: false,
        store: Box::new([0; 5]), client: Box::new([0; 0x7e0 / 8]), staged: None, unstaged: 0,
        gif: Got::Making, added: vec![], add_answer: Some(true), dropped_strings: vec![],
        questions: vec![], can_ask: true, waits: vec![], can_wait: true, must_change: false, refused: 0,
    }));
    fn seen<T>(f: impl FnOnce(&mut Seen) -> T) -> T { SEEN.with(|s| f(&mut s.borrow_mut())) }

    unsafe extern "C-unwind" fn alloc(size: usize, align: usize) -> *mut u8 {
        assert!(size > 0 && align == 1, "a String's buffer");
        if seen(|s| s.no_memory) { return std::ptr::null_mut(); }
        let p = unsafe { std::alloc::alloc(std::alloc::Layout::from_size_align(size, align).unwrap()) };
        seen(|s| s.live.insert(p as usize, size));
        p
    }
    unsafe extern "C-unwind" fn free(p: *mut u8, size: usize, align: usize) {
        assert_eq!((seen(|s| s.live.remove(&(p as usize))), align), (Some(size), 1), "freed once, with the size it was made with");
        unsafe { std::alloc::dealloc(p, std::alloc::Layout::from_size_align(size, align).unwrap()) };
    }
    /// As `+0x3aa07d8`: frees the string of either kind of message.
    unsafe extern "C-unwind" fn drop_message(m: *mut u8) {
        seen(|s| s.dropped += 1);
        let at = text_at(unsafe { (m as *const i64).read() }).unwrap().0;
        let t = unsafe { (m.add(at) as *const Text).read() };
        if t.cap != 0 { unsafe { free(t.ptr, t.cap, 1) } }
    }
    unsafe extern "C-unwind" fn too_long(pane: u64, p: *const u8, len: usize, cx: u64) -> u32 {
        let units = length(std::str::from_utf8(unsafe { std::slice::from_raw_parts(p, len) }).unwrap());
        seen(|s| { s.asked_length.push((pane, units, cx)); (units > s.limit) as u32 })
    }
    unsafe extern "C-unwind" fn store(cx: u64) -> u64 { assert_eq!(cx, 0xc0); seen(|s| s.store.as_ptr() as u64) }
    unsafe extern "C-unwind" fn server(cache: u64, channel: u64) -> Maybe {
        assert_eq!(cache, 0xcac4e);
        if channel == CHANNEL { Maybe { some: 1, value: SERVER } } else { Maybe { some: 0, value: 0xdead } }
    }

    /// Knows about the emoji in text with a `<`.
    unsafe fn emoji(cache: u64, channel: u64, text: &str) -> Option<EmojiFacts> {
        assert_eq!(cache, 0xcac4e);
        text.contains('<').then(|| EmojiFacts { nitro: true, server: Some(channel), external: true, embed: true, emojis: vec![] })
    }

    const STICKER: u64 = 0x571c;
    unsafe fn staged(cx: u64, channel: u64) -> Option<(u64, u64)> {
        assert_eq!((cx, channel), (0xc0, CHANNEL));
        seen(|s| s.staged).map(|id| (id, 0xcac4e))
    }
    /// Knows the one sticker.
    unsafe fn sticker(cache: u64, channel: u64, id: u64) -> Option<StickerFacts> {
        assert_eq!((cache, channel), (0xcac4e, CHANNEL));
        (id == STICKER).then(|| StickerFacts {
            premium: 0, server: Some(SERVER), external: true, embed: true, attach: true,
            sticker: vinny::core::StickerFact { id, name: "s".into(), format: 1, available: true, standard: false, server: Some(1) },
        })
    }
    unsafe fn ask(question: Question, waiting: Option<crate::question::Waiting>, window: u64, cx: u64) -> bool {
        assert_eq!(cx, 0xc0);
        seen(|s| { s.questions.push((question, waiting, window)); s.can_ask })
    }

    unsafe fn wait(wait: Wait, typed: &str, _: Option<crate::question::Waiting>, window: u64, cx: u64) -> bool {
        assert_eq!(cx, 0xc0);
        assert_eq!(seen(|s| s.dropped), 1, "Discord's message is freed first");
        seen(|s| { s.waits.push((wait, typed.into(), window)); s.can_wait })
    }

    unsafe fn unstage(cx: u64, channel: u64) -> bool {
        assert_eq!((cx, channel), (0xc0, CHANNEL));
        seen(|s| { s.unstaged += 1; s.staged.take().is_some() })
    }

    fn gif(g: StickerGif) -> Got {
        assert_eq!(g, GIF);
        seen(|s| s.gif.clone())
    }
    unsafe fn add_file(pane: u64, g: StickerGif, bytes: &[u8], cx: u64) -> Option<bool> {
        seen(|s| { s.added.push((pane, g, bytes.len(), cx)); s.add_answer })
    }
    unsafe extern "C-unwind" fn drop_strings(list: *mut [u64; 3]) { seen(|s| s.dropped_strings.push(unsafe { list.read() })); }
    const GIF: StickerGif = StickerGif { id: STICKER, size: 160 };

    fn discord() -> Discord {
        seen(|s| {
            s.client[(CLIENT_CACHE / 8) as usize] = 0xcac4e;
            s.store[(STORE_CLIENT / 8) as usize] = s.client.as_ptr() as u64;
        });
        Discord {
            drop_message, too_long, alloc, free, server: Some(ServerOf { store, server_of: server }), emoji, staged, sticker, unstage,
            gif, add_file, drop_strings: Some(drop_strings), hold: false, ask, wait,
            must_change: |channel| { assert_eq!(channel, CHANNEL); seen(|s| s.must_change) }, refused: || seen(|s| s.refused += 1),
            drive: Drive { at_enter: drive_at_enter, sent: drive_sent },
        }
    }

    thread_local! {
        /// The Drive queue as the tests set it: what Enter finds, the holds asked, the sends told.
        static DRIVE: RefCell<(AtEnter, bool, Vec<(u64, Held)>, Vec<u64>)> = const { RefCell::new((AtEnter::Nothing, false, Vec::new(), Vec::new())) };
    }
    fn drive_at_enter(channel: u64, how: Held) -> (AtEnter, bool) {
        DRIVE.with_borrow_mut(|d| { if d.0 == AtEnter::Hold { d.2.push((channel, how)); } (d.0.clone(), d.1) })
    }
    fn drive_sent(channel: u64) { DRIVE.with_borrow_mut(|d| d.3.push(channel)); }
    fn set_drive(at: AtEnter, in_text: bool) { DRIVE.with_borrow_mut(|d| *d = (at, in_text, vec![], vec![])); }
    fn drive_seen() -> (Vec<(u64, Held)>, Vec<u64>) { DRIVE.with_borrow_mut(|d| (std::mem::take(&mut d.2), std::mem::take(&mut d.3))) }
    /// The send as the hook runs it with Drive files waiting: before, the plugins, after.
    fn run_drive(m: &mut [u64; 9], ask: impl FnOnce(&str) -> Verdict) -> bool {
        let d = discord();
        let p = m.as_mut_ptr() as *mut u8;
        unsafe { drive_before(&d, CHANNEL, p) && go_on(&d, |t, _, _, _| ask(t), PANE, CHANNEL, p, WINDOW, 0xc0) && drive_after(&d, PANE, CHANNEL, p, 0xc0) }
    }

    #[test]
    fn a_silent_message_has_discords_own_prefix() {
        let d = discord();
        let run = |m: &mut [u64; 9]| unsafe { silence(&d, PANE, m.as_mut_ptr() as *mut u8, 0xc0) };
        for (tag, typed, want) in [(TEXT, "hi", "@silent hi"), (TEXT_WITH_FILES, "hi", "@silent hi"), (TEXT_WITH_FILES, "", "@silent"),
            (TEXT, "@silent hi", "@silent hi"), (TEXT, "@silent", "@silent"), (TEXT, "@silently", "@silent @silently")] {
            let mut m = message(tag, typed);
            assert_eq!((run(&mut m), text(&m).as_str()), (Some(true), want));
            finish(m);
        }
        // Discord counts it only with files: then its notice, and nothing is sent.
        let long = "a".repeat(1995);
        let mut m = message(TEXT, &long);
        assert_eq!(run(&mut m), Some(true));
        finish(m);
        seen(|s| s.dropped = 0);
        assert_eq!(run(&mut message(TEXT_WITH_FILES, &long)), None);
        assert_eq!(seen(|s| (s.dropped, s.live.len())), (1, 0), "freed once");
        // A slash command isn't touched.
        let mut m = message(7, "x");
        let before = m;
        assert_eq!(run(&mut m), Some(false));
        assert_eq!(m, before);
        unsafe { free(m[2] as *mut u8, m[1] as usize, 1) };
    }

    #[test]
    fn a_message_waits_while_its_drive_files_upload() {
        set_drive(AtEnter::Hold, false);
        seen(|s| s.dropped = 0);
        let mut m = message(TEXT, "look");
        assert!(!run_drive(&mut m, |_| panic!("the plugins see it when it is sent")));
        assert_eq!(seen(|s| (s.dropped, s.live.len())), (1, 0), "Discord's message freed, the box keeps the text");
        assert_eq!(drive_seen(), (vec![(CHANNEL, Held::Message)], vec![]));
        // Files with no text: the links will go alone.
        let mut m = message(TEXT_WITH_FILES, "");
        assert!(!run_drive(&mut m, |_| Verdict::Keep));
        assert_eq!(drive_seen().0, vec![(CHANNEL, Held::LinksAlone)]);
    }

    #[test]
    fn the_links_go_after_what_the_plugins_made_of_the_text() {
        let links = vec!["https://a".to_string(), "https://b".to_string()];
        set_drive(AtEnter::Send(links.clone()), false);
        let mut m = message(TEXT, "hi :)");
        assert!(run_drive(&mut m, |t| Verdict::Replace(format!("{t}!"))));
        assert_eq!(text(&m), "hi :)!\nhttps://a\nhttps://b");
        assert_eq!(drive_seen(), (vec![], vec![CHANNEL]), "the entry is done");
        assert_eq!(seen(|s| std::mem::take(&mut s.asked_length)).last().map(|a| a.1), Some(26), "Discord's length check on the whole");
        finish(m);
        // Files alone (no text): the links alone.
        let mut m = message(TEXT_WITH_FILES, "");
        assert!(run_drive(&mut m, |_| panic!("files alone aren't the plugins'")));
        assert_eq!(text(&m), "https://a\nhttps://b");
        finish(m);
        // Vinny's resend put the links in an empty box itself: they aren't added twice.
        set_drive(AtEnter::Send(links), true);
        let mut m = message(TEXT, "https://a\nhttps://b");
        let before = m;
        assert!(run_drive(&mut m, |_| Verdict::Keep));
        assert_eq!((m, drive_seen().1), (before, vec![CHANNEL]));
        finish(m);
    }

    #[test]
    fn drive_links_that_dont_fit_keep_waiting() {
        set_drive(AtEnter::Send(vec!["https://a".into()]), false);
        seen(|s| { s.limit = 10; s.dropped = 0; });
        let mut m = message(TEXT, "hello");
        assert!(!run_drive(&mut m, |_| Verdict::Keep), "too long: nothing is sent");
        assert_eq!(seen(|s| (s.dropped, s.live.len())), (1, 0));
        assert_eq!(drive_seen().1, Vec::<u64>::new(), "the links still wait");
        seen(|s| s.limit = 2000);
        // No memory: the text goes as written, and the links wait for the next one.
        let mut m = message(TEXT, "hello");
        seen(|s| s.no_memory = true);
        assert!(run_drive(&mut m, |_| Verdict::Keep));
        assert_eq!((text(&m).as_str(), drive_seen().1), ("hello", vec![]));
        seen(|s| s.no_memory = false);
        finish(m);
        // A plugin stopped the message: the links wait too.
        let mut m = message(TEXT, "hello");
        assert!(!run_drive(&mut m, |_| Verdict::Drop));
        assert_eq!(drive_seen().1, Vec::<u64>::new());
        // Nothing waits: Discord's message as the plugins left it.
        set_drive(AtEnter::Nothing, false);
        let mut m = message(TEXT, "hello");
        let before = m;
        assert!(run_drive(&mut m, |_| Verdict::Keep));
        assert_eq!(m, before);
        finish(m);
        // Not a message with text (a slash command): never held.
        set_drive(AtEnter::Hold, false);
        let mut m = [0x2222_2222_2222_2222u64; 9];
        m[0] = 7;
        assert!(run_drive(&mut m, |_| panic!("no plugin is asked")));
        assert_eq!(drive_seen().0, vec![]);
    }

    /// A message as Discord lays it out, with spare room in its string.
    fn message(tag: i64, text: &str) -> [u64; 9] {
        let mut m = [0x1111_1111_1111_1111u64; 9];
        m[0] = tag as u64;
        let at = text_at(tag).map_or(1, |(at, _)| at / 8);
        let (cap, ptr) = if text.is_empty() { (0, 1) } else {
            let cap = text.len() + 5;
            let p = unsafe { alloc(cap, 1) };
            unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len()) };
            (cap, p as u64)
        };
        (m[at], m[at + 1], m[at + 2]) = (cap as u64, ptr, text.len() as u64);
        m
    }
    fn text(m: &[u64; 9]) -> String {
        let at = text_at(m[0] as i64).unwrap().0 / 8;
        String::from_utf8(unsafe { std::slice::from_raw_parts(m[at + 1] as *const u8, m[at + 2] as usize) }.to_vec()).unwrap()
    }
    fn run(m: &mut [u64; 9], ask: impl FnOnce(&str, Place) -> Verdict) -> bool {
        unsafe { go_on(&discord(), |text, place, _, _| ask(text, place), PANE, CHANNEL, m.as_mut_ptr() as *mut u8, WINDOW, 0xc0) }
    }
    /// Discord frees the message in the end; nothing may be left or freed twice.
    fn finish(mut m: [u64; 9]) {
        unsafe { drop_message(m.as_mut_ptr() as *mut u8) };
        assert!(seen(|s| s.live.is_empty()), "no text leaked");
    }

    #[test]
    fn changed_text_takes_the_place_of_the_typed_text() {
        for tag in [TEXT, TEXT_WITH_FILES] {
            let mut m = message(tag, "see https://a.b/?utm_source=x");
            let before = m;
            let go = run(&mut m, |text, place| {
                assert_eq!(text, "see https://a.b/?utm_source=x");
                assert_eq!(place, Place { channel: Some(CHANNEL), guild: Some(SERVER) });
                Verdict::Replace("see https://a.b/ é".into())
            });
            assert!(go);
            assert_eq!(text(&m), "see https://a.b/ é");
            let at = text_at(tag).unwrap().0 / 8;
            assert_eq!(m[at], m[at + 2], "the capacity is the size it was allocated with");
            for i in (0..9).filter(|i| !(at..at + 3).contains(i)) { assert_eq!(m[i], before[i], "word {i} isn't Vinny's to touch"); }
            assert_eq!(seen(|s| std::mem::take(&mut s.asked_length)), [(PANE, 18, 0xc0)], "Discord's own check ran on the new text");
            finish(m);
        }
    }

    #[test]
    fn kept_text_is_left_alone() {
        for verdict in [Verdict::Keep, Verdict::Replace("hi".into())] {
            let mut m = message(TEXT, "hi");
            let before = m;
            assert!(run(&mut m, |_, _| verdict));
            assert_eq!(m, before, "same words, same memory");
            finish(m);
        }
    }

    #[test]
    fn a_dropped_message_is_freed_once_and_not_sent() {
        for tag in [TEXT, TEXT_WITH_FILES] {
            seen(|s| s.dropped = 0);
            let mut m = message(tag, "hi");
            assert!(!run(&mut m, |_, _| Verdict::Drop));
            assert_eq!(seen(|s| (s.dropped, s.live.len())), (1, 0));
        }
    }

    #[test]
    fn text_over_the_limit_is_discords_to_refuse() {
        let long = "é".repeat(2001);
        let mut m = message(TEXT, "hi");
        assert!(!run(&mut m, |_, _| Verdict::Replace(long.clone())));
        assert_eq!(seen(|s| (s.dropped, s.live.len(), s.asked_length.clone())), (1, 0, vec![(PANE, 2001, 0xc0)]), "not bytes");

        // As many characters as before, but an emoji counts as two.
        let mut m = message(TEXT, &"a".repeat(2000));
        assert!(!run(&mut m, |_, _| Verdict::Replace("a".repeat(1999) + "\u{1f600}")));
        assert_eq!(seen(|s| (s.dropped, s.live.len(), s.asked_length.len())), (2, 0, 2));

        // With Nitro the same text fits.
        seen(|s| s.limit = 4000);
        let mut m = message(TEXT, "hi");
        assert!(run(&mut m, |_, _| Verdict::Replace(long.clone())));
        assert_eq!(text(&m), long);
        finish(m);
    }

    #[test]
    fn no_text_left() {
        for empty in ["", " \n\u{a0}\u{feff}", "@silent", " @silent  "] {
            assert!(blank(empty), "{empty:?}");
            let mut m = message(TEXT, "hi");
            assert!(!run(&mut m, |_, _| Verdict::Replace(empty.into())), "Discord would empty the box and then refuse");
            assert!(seen(|s| s.live.is_empty()));
        }
        for full in ["a", "@silent a", "@silently", "\u{200b}"] { assert!(!blank(full), "{full:?}"); }

        // Files can go without text.
        let mut m = message(TEXT_WITH_FILES, "hi");
        assert!(run(&mut m, |_, _| Verdict::Replace(String::new())));
        assert_eq!(m[5..8], [0, 1, 0], "an empty String: no memory to free");
        finish(m);
    }

    #[test]
    fn other_messages_are_not_looked_at() {
        // 3 to 11: nothing typed, blank, too long, slowmode, slash commands,
        // s/old/new and reactions; 0 to 2: the last two, with files.
        for tag in (0..0xc).chain([0xd, 0x100, -2, i64::MIN]) {
            let mut m = [0x2222_2222_2222_2222u64; 9];
            m[0] = tag as u64;
            let before = m;
            assert!(run(&mut m, |_, _| panic!("no plugin is asked")));
            assert_eq!(m, before);
        }
        // Files alone.
        let mut m = message(TEXT_WITH_FILES, "");
        assert!(run(&mut m, |_, _| panic!("no plugin is asked")));
        assert!(unsafe { find_text(std::ptr::null_mut()) }.is_none());
    }

    #[test]
    fn anything_odd_goes_out_as_written() {
        // Words that can't be a String, and one that points nowhere.
        for (cap, ptr, len) in [(1, 0x1000, 2), (usize::MAX as u64, 0x1000, 2), (8, 0x10, 8), (8, 0xdead_0000_0000, 8)] {
            let mut m = [0u64; 9];
            (m[0], m[1], m[2], m[3]) = (TEXT as u64, cap, ptr, len);
            let before = m;
            assert!(run(&mut m, |_, _| panic!("no plugin is asked")));
            assert_eq!(m, before);
        }
        // Not text.
        let mut m = message(TEXT, "hi");
        unsafe { (m[2] as *mut u8).write(0xff) };
        assert!(run(&mut m, |_, _| panic!("no plugin is asked")));
        finish(m);
        // A panic on Vinny's side.
        let mut m = message(TEXT, "hi");
        let before = m;
        assert!(run(&mut m, |_, _| panic!("a bug")));
        assert_eq!(m, before);
        finish(m);
        // No memory for the new text.
        let mut m = message(TEXT, "hi");
        let before = m;
        seen(|s| s.no_memory = true);
        assert!(run(&mut m, |_, _| Verdict::Replace("yo".into())));
        assert_eq!(m, before);
        finish(m);
    }

    #[test]
    fn with_auto_translate_on_nothing_goes_as_written_unasked() {
        seen(|s| (s.must_change, s.dropped, s.refused) = (true, 0, 0));
        let so_far = || seen(|s| (s.dropped, s.refused, s.live.len()));
        // Not text.
        let mut m = message(TEXT, "hi");
        unsafe { (m[2] as *mut u8).write(0xff) };
        assert!(!run(&mut m, |_, _| panic!("no plugin is asked")));
        assert_eq!(so_far(), (1, 1, 0));
        // A panic on Vinny's side.
        assert!(!run(&mut message(TEXT, "hi"), |_, _| panic!("a bug")));
        assert_eq!(so_far(), (2, 2, 0));
        // No memory for the translation.
        let mut m = message(TEXT, "hi");
        seen(|s| s.no_memory = true);
        assert!(!run(&mut m, |_, _| Verdict::Replace("yo".into())));
        seen(|s| s.no_memory = false);
        assert_eq!(so_far(), (3, 3, 0));
        // What the plugins said still goes, and a sticker alone has no text to translate.
        let mut m = message(TEXT, "hi");
        assert!(run(&mut m, |_, _| Verdict::Keep));
        finish(m);
        seen(|s| s.staged = Some(STICKER));
        let mut m = message(TEXT, "");
        assert!(run(&mut m, |_, _| panic!("a bug")));
        finish(m);
        seen(|s| (s.staged, s.must_change) = (None, false));
        assert_eq!(seen(|s| s.refused), 3);
    }

    #[test]
    fn a_channel_without_a_server() {
        let d = discord();
        let cache = unsafe { cache_of(&d, 0xc0) };
        assert_eq!(cache, Some(0xcac4e));
        assert_eq!(unsafe { server_of(&d, 0xcac4e, 7) }, None, "a DM");
        assert_eq!(unsafe { server_of(&d, 0xcac4e, CHANNEL) }, Some(SERVER));
        assert_eq!(unsafe { cache_of(&Discord { server: None, ..d }, 0xc0) }, None, "an unknown build's lookup isn't called");
        seen(|s| s.client[(CLIENT_CACHE / 8) as usize] = 0);
        assert_eq!(unsafe { cache_of(&d, 0xc0) }, None);
    }

    #[test]
    fn plugins_get_what_discord_knows_about_the_emoji() {
        for (typed, known) in [("hi <:a:1>", true), ("hi", false)] {
            let mut m = message(TEXT, typed);
            let mut got = None;
            let go = unsafe { go_on(&discord(), |_, _, emoji, _| { got = Some(emoji); Verdict::Keep }, PANE, CHANNEL, m.as_mut_ptr() as *mut u8, WINDOW, 0xc0) };
            assert!(go);
            assert_eq!(got.unwrap().map(|f| f.server), known.then_some(Some(CHANNEL)), "for this channel, with this text");
            finish(m);
        }
        // Without the known lookup there is no cache to ask, and the message still goes.
        let mut m = message(TEXT, "hi <:a:1>");
        assert!(unsafe { go_on(&Discord { server: None, ..discord() }, |_, place, emoji, _| { assert_eq!((place.guild, emoji), (None, None)); Verdict::Keep }, PANE, CHANNEL, m.as_mut_ptr() as *mut u8, WINDOW, 0xc0) });
        finish(m);
    }

    /// Sends `typed` with `staged` waiting above the box; the plugins answer `verdict`.
    /// What they were told about a sticker, whether the message goes, and how often
    /// the sticker was taken off.
    fn with_sticker(typed: &str, staged: Option<u64>, verdict: Verdict) -> (Option<Option<u64>>, bool, usize, [u64; 9]) {
        seen(|s| (s.staged, s.unstaged, s.dropped) = (staged, 0, 0));
        let mut m = message(TEXT, typed);
        let mut told = None;
        let go = unsafe { go_on(&discord(), |_, _, _, sticker| { told = Some(sticker.map(|f| f.sticker.id)); verdict }, PANE, CHANNEL, m.as_mut_ptr() as *mut u8, WINDOW, 0xc0) };
        (told, go, seen(|s| s.unstaged), m)
    }

    #[test]
    fn a_question_holds_the_message_and_is_asked_once() {
        let q = Question { title: "Hold on!", subtitle: None, body: None, confirm: "OK", cancel: "Cancel", critical: false, dont_show_again: None, resend: false, by: "FakeNitro" };
        seen(|s| { s.questions.clear(); s.can_ask = true; });
        let (_, go, unstaged, _) = with_sticker("hi", Some(STICKER), Verdict::Ask(q));
        assert!(!go, "nothing is sent while it asks");
        assert_eq!((unstaged, seen(|s| s.dropped)), (0, 1), "the sticker stays above the box; Discord's message is freed");
        assert_eq!(seen(|s| s.questions.clone()), vec![(q, None, WINDOW)], "asked in the window that sent it (this test's cx has no pane handle to wait in)");
        // Where it can't be asked, nothing is sent either.
        seen(|s| { s.questions.clear(); s.can_ask = false; });
        let (_, go, _, _) = with_sticker("hi", None, Verdict::Ask(Question { resend: true, ..q }));
        assert!(!go);
        seen(|s| s.can_ask = true);
    }

    #[test]
    fn a_message_that_waits_for_the_web_leaves_everything_in_the_box() {
        let w = Wait { url: "https://x/".into(), body: Some(vinny::core::Body::Form("q=hi".into())), read: vinny::core::Reading(|_, b| vinny::core::Read::Text(b.into())), instead: None, tell: None, after: vec![], by: "Translate" };
        for can in [true, false] {
            seen(|s| { s.waits.clear(); s.can_wait = can; s.asked_length.clear(); });
            let (_, go, unstaged, _) = with_sticker("hi", Some(STICKER), Verdict::Wait(w.clone()));
            assert!(!go, "never as typed, also where it can't wait");
            assert_eq!((unstaged, seen(|s| (s.dropped, s.staged, s.asked_length.len()))), (0, (1, Some(STICKER), 0)), "freed once, the sticker stays");
            assert_eq!(seen(|s| s.waits.clone()), vec![(w.clone(), "hi".to_string(), WINDOW)]);
        }
        seen(|s| s.can_wait = true);
        assert!(seen(|s| s.live.is_empty()));
    }

    #[test]
    fn a_sticker_waiting_above_the_box_goes_with_the_text() {
        // Enter with no text: Discord sends the sticker alone, and the plugins see it.
        let (told, go, unstaged, m) = with_sticker("", Some(STICKER), Verdict::WithoutSticker("[s](link)".into()));
        assert_eq!((told, go, unstaged), (Some(Some(STICKER)), true, 1), "taken off once");
        assert_eq!(text(&m), "[s](link)");
        assert_eq!(seen(|s| std::mem::take(&mut s.asked_length)), [(PANE, 9, 0xc0)], "Discord's own length check first");
        finish(m);
        // With text.
        let (_, go, unstaged, m) = with_sticker("hi", Some(STICKER), Verdict::WithoutSticker("hi [s](link)".into()));
        assert_eq!((go, unstaged, text(&m).as_str()), (true, 1, "hi [s](link)"));
        finish(m);
        // Left alone: it goes as Discord has it.
        for verdict in [Verdict::Keep, Verdict::Replace(String::new())] {
            let (_, go, unstaged, m) = with_sticker("", Some(STICKER), verdict);
            assert_eq!((go, unstaged, m[3]), (true, 0, 0), "no text, and the sticker stays for Discord's send");
            finish(m);
        }
        let (_, go, unstaged, m) = with_sticker("hi", Some(STICKER), Verdict::Replace("yo".into()));
        assert_eq!((go, unstaged, text(&m).as_str()), (true, 0, "yo"), "other plugins may change the text and keep the sticker");
        finish(m);
        // Stopped: nothing goes, and the box keeps its text and its sticker.
        let (_, go, unstaged, _) = with_sticker("", Some(STICKER), Verdict::Drop);
        assert_eq!((go, unstaged, seen(|s| (s.dropped, s.staged))), (false, 0, (1, Some(STICKER))));
        // A sticker Discord doesn't know: the plugins are told there is none.
        let (told, go, _, m) = with_sticker("", Some(7), Verdict::Keep);
        assert_eq!((told, go), (Some(None), true));
        finish(m);
        // No sticker and no text: not the plugins' to see.
        let (told, go, _, m) = with_sticker("", None, Verdict::Drop);
        assert_eq!((told, go), (None, true));
        finish(m);
    }

    #[test]
    fn the_sticker_stays_unless_the_new_text_goes() {
        // Too long: Discord says so, and the sticker stays with the box.
        seen(|s| s.limit = 5);
        let (_, go, unstaged, _) = with_sticker("", Some(STICKER), Verdict::WithoutSticker("[s](link)".into()));
        assert_eq!((go, unstaged, seen(|s| s.staged)), (false, 0, Some(STICKER)));
        seen(|s| s.limit = 2000);
        // No memory: the message goes as written, sticker and all, for Discord to judge.
        seen(|s| s.no_memory = true);
        let (_, go, unstaged, m) = with_sticker("", Some(STICKER), Verdict::WithoutSticker("[s](link)".into()));
        assert_eq!((go, unstaged, m[3]), (true, 0, 0));
        seen(|s| s.no_memory = false);
        finish(m);
        // Nothing left to send.
        let (_, go, unstaged, _) = with_sticker("", Some(STICKER), Verdict::WithoutSticker(" ".into()));
        assert_eq!((go, unstaged), (false, 0));
    }

    /// A message of kind `tag` with `typed`, its emoji list and flag set, and the
    /// sticker above the box; the plugins answer with its GIF and `new`.
    fn with_gif(tag: i64, typed: &str, new: &str, d: Discord) -> (bool, [u64; 9]) {
        seen(|s| {
            (s.staged, s.unstaged, s.dropped) = (Some(STICKER), 0, 0);
            s.added.clear();
            s.dropped_strings.clear();
        });
        let mut m = message(tag, typed);
        if tag == TEXT { (m[4], m[5], m[6], m[7]) = (0, 8, 0, 0x01); } else { m[8] = 0x01; }
        let go = unsafe { go_on(&d, |_, _, _, sticker| { assert!(sticker.is_some()); Verdict::WithStickerGif(new.into(), GIF) }, PANE, CHANNEL, m.as_mut_ptr() as *mut u8, WINDOW, 0xc0) };
        (go, m)
    }

    #[test]
    fn an_animated_sticker_goes_as_a_gif_with_the_text_in_one_message() {
        seen(|s| s.gif = Got::Ready(std::sync::Arc::new(vec![7; 300])));
        // Plain text becomes text with files, as Discord writes it when files wait above the box.
        let (go, m) = with_gif(TEXT, "hi", "hi", discord());
        assert!(go);
        assert_eq!(seen(|s| (s.added.clone(), s.unstaged, s.dropped)), (vec![(PANE, GIF, 300, 0xc0)], 1, 0), "the GIF in, the sticker off, the message sent");
        assert_eq!(m[0] as i64, TEXT_WITH_FILES);
        assert_eq!(&m[1..5], &[0; 4], "words Discord never reads for this kind, zero");
        assert_eq!(text(&m), "hi", "the text moved to its place for files");
        assert_eq!(m[8] & 0xff, 0x01, "the flag too");
        assert_eq!(seen(|s| s.dropped_strings.clone()), [[0, 8, 0]], "the emoji list freed once, with Discord's own drop");
        finish(m);
        // The text changed by another plugin: Discord's length check, then the new text.
        let (go, m) = with_gif(TEXT, "hi", "hi there", discord());
        assert!(go);
        assert_eq!((m[0] as i64, text(&m).as_str()), (TEXT_WITH_FILES, "hi there"));
        assert_eq!(seen(|s| std::mem::take(&mut s.asked_length)), [(PANE, 8, 0xc0)]);
        finish(m);
        // No text at all: the GIF alone.
        let (go, m) = with_gif(TEXT, "", "", discord());
        assert_eq!((go, m[0] as i64, text(&m).as_str()), (true, TEXT_WITH_FILES, ""));
        finish(m);
        // Files already: only the GIF joins them.
        let (go, m) = with_gif(TEXT_WITH_FILES, "hi", "hi", discord());
        assert_eq!((go, m[0] as i64, text(&m).as_str(), seen(|s| s.dropped_strings.len())), (true, TEXT_WITH_FILES, "hi", 0));
        finish(m);
    }

    #[test]
    fn a_gif_that_cant_go_leaves_the_box_as_it_was() {
        let box_kept = || seen(|s| (s.dropped, s.staged, s.unstaged));
        // Not made yet, or not at all: nothing added, nothing taken off.
        for got in [Got::Making, Got::Failed] {
            seen(|s| s.gif = got);
            let (go, _) = with_gif(TEXT, "hi", "hi", discord());
            assert_eq!((go, box_kept(), seen(|s| s.added.len())), (false, (1, Some(STICKER), 0), 0));
        }
        seen(|s| s.gif = Got::Ready(std::sync::Arc::new(vec![7; 300])));
        // Too long: Discord says so, before the GIF goes in.
        seen(|s| s.limit = 3);
        let (go, _) = with_gif(TEXT, "hi", "hi there", discord());
        assert_eq!((go, box_kept(), seen(|s| s.added.len())), (false, (1, Some(STICKER), 0), 0));
        seen(|s| s.limit = 2000);
        // Discord refuses the file (too big, too many: it says so), or Vinny can't add it.
        for answer in [Some(false), None] {
            seen(|s| s.add_answer = answer);
            let (go, _) = with_gif(TEXT, "hi", "hi", discord());
            assert_eq!((go, box_kept(), seen(|s| s.added.len())), (false, (1, Some(STICKER), 0), 1), "the sticker stays");
        }
        seen(|s| s.add_answer = Some(true));
        assert!(seen(|s| s.live.is_empty()), "nothing leaked");
    }

    #[test]
    fn a_held_message_leaves_the_gif_and_the_text_for_the_next_enter() {
        seen(|s| s.gif = Got::Ready(std::sync::Arc::new(vec![7; 300])));
        for d in [Discord { hold: true, ..discord() }, Discord { drop_strings: None, ..discord() }] {
            let (go, _) = with_gif(TEXT, "hi", "hi there", d);
            assert_eq!((go, seen(|s| (s.added.len(), s.unstaged, s.dropped, s.staged))), (false, (1, 1, 1, None)), "the GIF in, the sticker off, nothing sent");
            assert_eq!(seen(|s| (s.asked_length.len(), s.dropped_strings.len())), (0, 0), "the text is the next Enter's");
        }
        assert!(seen(|s| s.live.is_empty()));
    }

    #[test]
    fn what_becomes_of_each_answer() {
        assert_eq!(plan(Verdict::WithStickerGif(String::new(), GIF), "", false, true), Plan::WithGif(String::new(), GIF), "a file goes, so no text is fine");
        assert_eq!(plan(Verdict::WithStickerGif("hi".into(), GIF), "hi", false, false), Plan::AsWritten, "no sticker, no GIF");
        assert_eq!(plan(Verdict::Replace(String::new()), "hi", false, true), Plan::Changed(String::new(), false), "the sticker goes alone");
        assert_eq!(plan(Verdict::Replace(String::new()), "hi", false, false), Plan::Nothing("the plugins left no text to send"));
        assert_eq!(plan(Verdict::WithoutSticker("l".into()), "", false, true), Plan::Changed("l".into(), true));
        assert_eq!(plan(Verdict::WithoutSticker("l".into()), "", false, false), Plan::Changed("l".into(), false), "no sticker to take off");
        assert_eq!(plan(Verdict::WithoutSticker(String::new()), "", true, true), Plan::Changed(String::new(), true), "files go without text");
    }

    /// `cargo test -p vinny-loader -- --ignored`: every guard the send hook uses
    /// against the frozen copy of stable 2.0.102170, the optional ones too (a
    /// wrong `DROP_STRINGS` would quietly make a GIF take two Enters).
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let known = |m: &vinny_hook::macho::MachO, range: Range| crate::settings_menu::section_hash(m, range) == Some(range.2);
        for range in CHECKED.into_iter().chain([STORE, SERVER_OF, DROP_STRINGS, SEND_GIF]).chain(SILENT).chain(GIF_TASK) {
            assert!(known(&m, range), "+{:#x}", range.0);
        }
        for f in [SEND, SEND_GIF] { vinny_hook::points::hookable(&m, m.text_base + f.0).unwrap(); }
        let text = m.section("__TEXT", "__text").unwrap();
        for range in [SEND, DROP_STRINGS] {
            let mut other = file.clone();
            other[(text.offset + m.text_base + range.0 + 4 - text.addr) as usize] ^= 1;
            assert!(!known(&vinny_hook::macho::MachO::parse(&other).unwrap(), range), "one changed bit at +{:#x} is refused", range.0);
        }
    }
}
