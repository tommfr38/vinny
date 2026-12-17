//! Plugins change a message just before Discord sends it: Vencord's
//! `addMessagePreSendListener`, for the chat box.
//!
//! Stable 2.0.101652 (`vinny/Research/Message Send.md`): Enter runs the chat
//! pane's submit (pane_submit.rs, `+0x52038dc`). It reads the box, does
//! Discord's own checks (slash command, `s/old/new`, reaction, slowmode, too
//! long, "this pings everyone?") and, when the message may go, hands it to
//! `+0x5202de0(pane, channel, typed text, message, window, cx)`. That message
//! owns one final string. The grey "sending" row and the request are both made
//! from it further down; the box is emptied and the reply taken further down
//! too. So a message changed here is the same everywhere, and one dropped here
//! leaves the box, the reply and the files as they were.
//!
//! Vinny stands in for that function. It asks the plugins, puts their text in
//! the place of Discord's (in memory from Discord's own allocator, as Discord
//! frees it), and goes on with Discord's function. Slash commands, `s/old/new`
//! and reactions pass through untouched; forwards, stickers, GIFs from the
//! picker, polls and voice messages never come here. If anything isn't as
//! expected, the message goes out exactly as written. Text is never logged,
//! only lengths.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Once, OnceLock};

use vinny::core::{EmojiFacts, Outgoing, Place, Verdict};

type Range = (u64, u64, u64);

/// `(pane, channel id, typed ptr, typed len, *message, window, cx)`: sends the
/// message, and owns it from here. The one function replaced.
const SEND: Range = (0x5202de0, 0x520328c, 0xeccd614276d7f119);

// What follows is checked, not patched: each one holds a fact used below.

/// Writes the message (`TEXT`, `TEXT_WITH_FILES` and where their string is).
const CLASSIFY: Range = (0xbacf95c, 0xbad0020, 0x4c54f428b62edcb6);
/// `SEND`'s only caller: copies the message and leaves it to `SEND`.
const SEND_STEP: Range = (0x5204104, 0x520420c, 0x2c8181c096871ada);
/// Where the string goes from `SEND`: plain text, text with files, scheduled.
const SEND_TEXT: Range = (0x5202270, 0x5202764, 0xd94ef91437359ef0);
const SEND_FILES: Range = (0x5134a04, 0x5134b30, 0xb45f8be8522c3a47);
const SEND_FILES_TEXT: Range = (0x520530c, 0x5205728, 0x0ca72238033fec2e);
const SEND_LATER: Range = (0x5220af4, 0x522100c, 0x17286efeea8e05de);

/// Frees what a message owns: `(*message)`. Called when nothing is sent.
const DROP_MESSAGE: Range = (0x4fffca0, 0x4fffd9c, 0xc917884d53b27819);
/// `(pane, ptr, len, cx) -> 1` if the text is over this account's limit, after
/// showing Discord's own "too long" notice. Text with files runs it anyway.
const TOO_LONG: Range = (0x5222fc0, 0x5223068, 0x95d6d7d23009098d);
/// The limit itself, under the cache's read lock, and the count.
const TOO_LONG_CHECK: Range = (0xb21042c, 0xb2105d4, 0x389314c8449afa43);
const TOO_LONG_COUNT: Range = (0xbad0fd8, 0xbad1038, 0x874c2f54dff8d70d);
/// Discord's allocator: `(size, align) -> ptr` and `(ptr, size, align)`. The
/// system malloc and free, with Discord's own byte counts kept right.
const ALLOC: Range = (0x5cac3ec, 0x5cac458, 0x6cfa2e52ed6002a1);
const FREE: Range = (0x5cac458, 0x5cac4a4, 0x0f59bf328bdffe71);

const CHECKED: [Range; 13] = [
    SEND, CLASSIFY, SEND_STEP, SEND_TEXT, SEND_FILES, SEND_FILES_TEXT, SEND_LATER,
    DROP_MESSAGE, TOO_LONG, TOO_LONG_CHECK, TOO_LONG_COUNT, ALLOC, FREE,
];

/// The pane's client from `cx`, as `TOO_LONG` gets it: `(cx) -> &store`.
const STORE: Range = (0x5299ecc, 0x5299f58, 0x4212d5676b76a9b2);
/// `(cache, channel id) -> (1, server id)` or `(0, _)`. Takes and gives back
/// the cache's read lock itself.
const SERVER_OF: Range = (0xb120de0, 0xb120fa4, 0xd447ae08becfd52e);
/// The client in the store, and the cache in the client.
const STORE_CLIENT: u64 = 0x20;
const CLIENT_CACHE: u64 = 0x798;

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
}

#[derive(Clone, Copy)]
struct ServerOf {
    store: unsafe extern "C-unwind" fn(u64) -> u64,
    server_of: unsafe extern "C-unwind" fn(u64, u64) -> Maybe,
}

static DISCORD: OnceLock<Discord> = OnceLock::new();
/// Discord's `SEND`, as moved by the hook.
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// What to do with the message once the plugins have answered.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    AsWritten,
    /// Send nothing; the box keeps its text.
    Nothing(&'static str),
    Changed(String),
}

/// Where the message keeps its string, and whether it has files.
fn text_at(tag: i64) -> Option<(usize, bool)> {
    match tag {
        TEXT => Some((0x8, false)),
        TEXT_WITH_FILES => Some((0x28, true)),
        _ => None,
    }
}

/// The string inside the message, and whether the message has files. `None`
/// for messages plugins don't see, and for files sent without text.
///
/// # Safety
/// `message` must be the message `SEND` was given.
unsafe fn find_text(message: *mut u8) -> Option<(*mut Text, bool)> {
    if message.is_null() || !(message as usize).is_multiple_of(8) { return None; }
    let (at, files) = text_at(unsafe { (message as *const i64).read() })?;
    let text = unsafe { message.add(at) } as *mut Text;
    let t = unsafe { text.read() };
    (t.len > 0 && t.len <= t.cap && t.cap <= SANE).then_some((text, files))
}

/// A copy of the text. `None` if it isn't readable, valid text.
///
/// # Safety
/// `text` must come from `find_text`.
unsafe fn copy(text: *const Text) -> Option<String> {
    let t = unsafe { text.read() };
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
fn length(text: &str) -> usize { text.encode_utf16().count() }

/// The plugins' answer as a plan.
fn plan(verdict: Verdict, typed: &str, files: bool) -> Plan {
    match verdict {
        Verdict::Keep => Plan::AsWritten,
        Verdict::Drop => Plan::Nothing("a plugin stopped the message"),
        Verdict::Replace(new) if new == typed => Plan::AsWritten,
        Verdict::Replace(new) if !files && blank(&new) => Plan::Nothing("the plugins left no text to send"),
        Verdict::Replace(new) => Plan::Changed(new),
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

/// Asks the plugins about the message and does what they say to it. `true`:
/// go on and send it. `false`: nothing is sent, and the message is freed.
///
/// Discord's functions are called outside `catch_unwind`: a panic of its own
/// passes through to Discord, as it would without Vinny.
///
/// # Safety
/// The arguments must be the ones `SEND` was given.
unsafe fn go_on(discord: &Discord, ask: impl FnOnce(&str, Place, Option<EmojiFacts>) -> Verdict, pane: u64, channel: u64, message: *mut u8, cx: u64) -> bool {
    let Some((text, files)) = (unsafe { find_text(message) }) else { return true };
    let Some(typed) = catch_unwind(|| unsafe { copy(text) }).ok().flatten() else {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| say(|| "the text isn't where Vinny expects it; messages go out as written".into()));
        return true;
    };
    let cache = unsafe { cache_of(discord, cx) };
    let place = Place { channel: (channel != 0).then_some(channel), guild: cache.and_then(|c| unsafe { server_of(discord, c, channel) }) };
    let emoji = cache.and_then(|c| unsafe { (discord.emoji)(c, channel, &typed) });
    let planned = catch_unwind(AssertUnwindSafe(|| plan(ask(&typed, place, emoji), &typed, files))).unwrap_or_else(|_| {
        say(|| "Vinny failed while asking the plugins; the message went out as written".into());
        Plan::AsWritten
    });
    let (was, now) = match planned {
        Plan::AsWritten => return true,
        Plan::Nothing(why) => {
            unsafe { (discord.drop_message)(message) };
            say(|| format!("{why}; nothing was sent and the text box keeps its text"));
            return false;
        }
        Plan::Changed(new) => {
            let (was, now) = (length(&typed), length(&new));
            // Always Discord's own check: it would refuse too long text later
            // too, but only after it has emptied the box.
            if unsafe { (discord.too_long)(pane, new.as_ptr(), new.len(), cx) } != 0 {
                unsafe { (discord.drop_message)(message) };
                say(|| format!("the plugins made the text too long ({was} to {now} characters); Discord says so, nothing was sent and the text box keeps its text"));
                return false;
            }
            if !unsafe { put(discord, text, &new) } {
                say(|| "no memory for the changed text; the message went out as written".into());
                return true;
            }
            (was, now)
        }
    };
    say(|| format!("plugins changed the text ({was} to {now} characters)"));
    true
}

unsafe extern "C-unwind" fn send(pane: u64, channel: u64, typed: *const u8, typed_len: usize, message: *mut u8, window: u64, cx: u64) {
    // With no such plugin on this is one atomic load, and nothing is looked at.
    if crate::native::sends_watched()
        && let Some(discord) = DISCORD.get()
        && !unsafe { go_on(discord, |text, place, emoji| crate::native::outgoing(Outgoing::Send, text, place, emoji), pane, channel, message, cx) }
    {
        return;
    }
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
        }
    };
    DISCORD.set(discord).map_err(|_| "already hooked".to_string())?;
    let hook = unsafe { vinny_hook::inline::install(at(SEND), send as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const PANE: u64 = 0x50;
    const CHANNEL: u64 = 0xc4a;
    const SERVER: u64 = 0x5e7;

    /// What the stand-ins for Discord's functions saw on this test's thread.
    struct Seen {
        /// Blocks handed out and not freed yet: address → size.
        live: std::collections::HashMap<usize, usize>,
        dropped: usize,
        asked_length: Vec<(u64, usize, u64)>,
        limit: usize,
        no_memory: bool,
        store: Box<[u64; 5]>,
        client: Box<[u64; 0x7a0 / 8]>,
    }
    thread_local!(static SEEN: RefCell<Seen> = RefCell::new(Seen {
        live: Default::default(), dropped: 0, asked_length: vec![], limit: 2000, no_memory: false,
        store: Box::new([0; 5]), client: Box::new([0; 0x7a0 / 8]),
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
    /// As `+0x4fffca0`: frees the string of either kind of message.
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

    fn discord() -> Discord {
        seen(|s| {
            s.client[(CLIENT_CACHE / 8) as usize] = 0xcac4e;
            s.store[(STORE_CLIENT / 8) as usize] = s.client.as_ptr() as u64;
        });
        Discord { drop_message, too_long, alloc, free, server: Some(ServerOf { store, server_of: server }), emoji }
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
        unsafe { go_on(&discord(), |text, place, _| ask(text, place), PANE, CHANNEL, m.as_mut_ptr() as *mut u8, 0xc0) }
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
            let go = unsafe { go_on(&discord(), |_, _, emoji| { got = Some(emoji); Verdict::Keep }, PANE, CHANNEL, m.as_mut_ptr() as *mut u8, 0xc0) };
            assert!(go);
            assert_eq!(got.unwrap().map(|f| f.server), known.then_some(Some(CHANNEL)), "for this channel, with this text");
            finish(m);
        }
        // Without the known lookup there is no cache to ask, and the message still goes.
        let mut m = message(TEXT, "hi <:a:1>");
        assert!(unsafe { go_on(&Discord { server: None, ..discord() }, |_, place, emoji| { assert_eq!((place.guild, emoji), (None, None)); Verdict::Keep }, PANE, CHANNEL, m.as_mut_ptr() as *mut u8, 0xc0) });
        finish(m);
    }
}
