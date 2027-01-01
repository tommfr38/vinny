//! FakeNitro's "transform emojis/stickers" on Discord's side: a message that is a link to an
//! emoji's picture is drawn as that emoji (`vinny::plugins::link_transform` has Vencord's
//! rules). Only the drawing changes: the message, its cache and what you copy or edit keep
//! the text that was sent.
//!
//! Stable 2.0.102170 (`vault/Research/FakeNitro Transform.md`, measured on 2.0.101652; the
//! addresses here and their proof: `vault/Research/Port 989 Emoji.md`). Discord's caching parser
//! `+0xd71a804 (out, cache, key, &text, flag)` parses every message text the chat shows: a
//! cached result is used only while its text equals the text given, so a different text is
//! parsed afresh (measured: the parse core `+0xd7412b0` saw a new message's 13 bytes,
//! 2026-12-18). What is drawn comes from the chat model's preparers (`prepare.rs`):
//! `+0x7b19a20`, `+0x7b1c2f4` and `+0x7b1ca88` each call the parser through a small wrapper;
//! a message preview (search results) parses its text in `+0x3a312a8`. The view-data builder
//! `+0xa90e054` (`list_hub.rs`) parses the same texts for its own use; rewriting only there
//! changed nothing on screen (2026-12-18).
//!
//! A reply's quote parses its message's text in `+0xd6e2754` (measured 2026-12-18); only the
//! reply quote's own call chain into it counts ([`QUOTE_PARSE`]).
//!
//! Vinny replaces the caching parser. When the function that called the parser's wrapper is
//! one of those five, or the chain is the reply quote's, the parser is handed the rewritten text instead of the message's (as
//! a borrowed `(ptr, len)`, the variant whose first word isn't 0). The caller is read from
//! the frame records on this thread's stack (arm64 macOS always keeps them). Every other
//! caller (the outbox, history, embed texts) gets Discord's own parse, and all the drawing
//! callers get the same text, so the cache doesn't flip between the two. A
//! rewritten text is kept for the rest of the run (interned), so nothing Discord keeps can
//! point at freed memory. With the transforms off, the next parse of a message gets its own
//! text again, and the cache parses it afresh.
//!
//! The embed under a transformed link (Vencord's `shouldIgnoreEmbed`): the main preparer maps
//! each of the message's embeds to what is drawn (`+0x7ad7c90`, collected by `+0x7af5b9c`),
//! and an embed for which `+0xd6e2b84 (embed) -> bool` is true is drawn as nothing (Discord
//! uses it for some "article" embeds). Vinny replaces that check: an embed
//! [`hides_embed`] says to hide is hidden, else Discord's answer stands. The message comes
//! from the collect's frame (the preparer's x20, saved there), and is used only when the
//! embed is one of its embeds. Measured 2026-12-18: type `String` at embed `+0x30`, its link
//! (`Arc<str>`) at `+0x390`, the message's embeds at `+0xc0` (0x3a8 bytes each) and its text
//! (`Arc<str>`) at `+0x1d8`.
//!
//! A reply's quote (and a message preview built the same way) asks
//! `+0xd6e2c18 (message) -> bool` whether the message is only a link to its one image or GIF
//! embed; if so the quote says "Click to see attachment" (`REPLY_QUOTE_NO_TEXT_CONTENT`) and
//! not the text. Its callers are the quote builders (`+0xd6e2754`, `+0xd6e00a0`, both under
//! the reply quote of `+0x7afd77c`). Vencord's transform reaches the reply preview too, so a
//! message whose text Vinny rewrites isn't "only a link" (measured 2026-12-18: one call when
//! a reply to an emoji link was drawn, answer 1).

#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;

use vinny::plugins::link_transform::{hides_embed, sticker_items, transform_text, Transforms};
use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);

/// Discord's caching parser (whole function).
const CACHED_PARSE: Range = (0xd71a804, 0xd71b33c, 0x210c3a391bee73bc);
/// The functions whose parses are drawn (whole functions): the chat model's three
/// preparers, the chat's view-data builder, and a message preview's text (search results;
/// `ui/content.rs`, `chat/message/preview.rs`).
const DRAWERS: [Range; 5] = [
    (0x7b19a20, 0x7b1c014, 0x872f406854c08f65),
    (0x7b1c2f4, 0x7b1ca88, 0xa5d7d7b69fe155ce),
    (0x7b1ca88, 0x7b1cde8, 0x8911f0a5e9a1d055),
    (0xa90e054, 0xa911794, 0x71c7d0802e085ff1),
    (0x3a312a8, 0x3a315fc, 0xcdea0abd086fca1d),
];
/// A reply's quote: the quote builder `+0xd6e2754` (whole function) parses its message's text
/// through `+0xd6c1a80` (handed to it as a function) and the wrapper `+0xd71b494`. It is also
/// reached from `+0xd6df13c` (a vtable's view, not identified), so only the reply quote's own
/// chain counts: the return addresses above the wrapper's, into `+0xd6c1a80`, the builder and
/// `+0xd6e0f74` (the reply quote of the preparers `+0x7afd77c` and `+0x7b1c2f4`).
const QUOTE_BUILDER: Range = (0xd6e2754, 0xd6e2a2c, 0xfae3e6b697a61d01);
const QUOTE_PARSE: [u64; 3] = [0xd6c1b3c, 0xd6e292c, 0xd6e0fb0];
/// The return addresses above the image-link check when the reply quote asks.
const QUOTE_CHECK: [u64; 2] = [0xd6e29e4, 0xd6e0fb0];
/// Return addresses looked at above the parser: its wrapper's, then up to three callers'.
const DEPTH: usize = 4;
/// "Is this embed drawn as nothing" (whole function), and the two functions above it whose
/// frames are read: the per-embed map and its collect.
const EMBED_HIDDEN: Range = (0xd6e2b84, 0xd6e2bdc, 0x57dcfd79060a0ea3);
const EMBED_MAP: Range = (0x7ad7c90, 0x7ad7ef0, 0xd77fc0ecd3207384);
const EMBED_COLLECT: Range = (0x7af5b9c, 0x7af5c48, 0xa741f928035ce7f5);
/// The return addresses above `+0xd6e2b84` when the main preparer asks: into the map, into
/// the collect, into the preparer.
const EMBED_CALLERS: [u64; 3] = [0x7ad7de8, 0x7af5c08, 0x7b1a150];
/// The collect saves the preparer's x20 (the message) here, below its frame record.
const SAVED_MESSAGE: u64 = 0x10;
const EMBEDS: u64 = 0xc0;
const EMBED_SIZE: u64 = 0x3a8;
const EMBED_KIND: u64 = 0x30;
const EMBED_URL: u64 = 0x390;
const CONTENT: u64 = 0x1d8;
/// "Is this message only a link to its picture" (whole function), and where it reads a
/// forward's text instead of the message's: `[message+0x218]` with bytes `+0x60` set and
/// `+0x61` == 1, and `[message+0x158]` set, take the text at `[message+0x150]` `+0x28`.
const IMAGE_LINK_ONLY: Range = (0xd6e2c18, 0xd6e2e44, 0xd950568df06d9a01);
const FORWARD: u64 = 0x218;
const FORWARD_KIND: u64 = 0x60;
const SNAPSHOT_SET: u64 = 0x158;
const SNAPSHOT: u64 = 0x150;
const SNAPSHOT_TEXT: u64 = 0x28;

/// More than a message can be (4,000 characters of up to 4 bytes).
const LONGEST: u64 = 1 << 16;
/// Distinct rewritten texts kept; past this, messages are drawn as Discord has them.
const MOST: usize = 8192;

static FLAGS: AtomicU8 = AtomicU8::new(0);
static CACHED_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static EMBED_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static LINK_ONLY_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where Discord's code is loaded: `text_base + slide`.
static BASE: AtomicU64 = AtomicU64::new(0);
static INTERNED: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
/// Whether a sticker link's sticker is drawn: once `link_stickers.rs` gives the rows their
/// stickers. Until then a sticker link stays a link with its picture (Vencord removes the link
/// only when it draws the sticker).
fn stickers_drawn() -> bool { crate::link_stickers::drawn() }

/// The stickers drawn for a text: the ids its sticker links give, once they are drawn.
fn drawn_stickers(text: &str, t: Transforms) -> Vec<u64> {
    if !stickers_drawn() { return vec![]; }
    sticker_items(text, t, crate::link_stickers::known_gif).into_iter().map(|s| s.id).collect()
}

/// The native host: which transforms running plugins asked for ([`Transforms::bits`]).
pub fn set(bits: u8) {
    crate::link_stickers::set(bits);
    if FLAGS.swap(bits, Ordering::Relaxed) != bits {
        let t = Transforms::from_bits(bits);
        let on = |b: bool| if b { "on" } else { "off" };
        crate::log(&format!("link transform: transformEmojis {}, transformStickers {}, transformCompoundSentence {}", on(t.emojis), on(t.stickers), on(t.compound)));
    }
}

type CachedParse = unsafe extern "C" fn(u64, u64, u64, *const [u64; 2], u64) -> u64;

unsafe extern "C" fn cached_parse(out: u64, cache: u64, key: u64, text: *const [u64; 2], flag: u64) -> u64 {
    let original: CachedParse = std::mem::transmute(CACHED_ORIGINAL.load(Ordering::Relaxed) as usize);
    let bits = FLAGS.load(Ordering::Relaxed);
    if bits != 0 && !text.is_null() && drawn(&return_addresses(&records(frame())), BASE.load(Ordering::Relaxed)) {
        let new = catch_unwind(AssertUnwindSafe(|| rewritten(text, Transforms::from_bits(bits)))).ok().flatten();
        if let Some(new) = new {
            let borrowed: [u64; 2] = [new.as_ptr() as u64, new.len() as u64];
            return original(out, cache, key, &borrowed, flag);
        }
    }
    original(out, cache, key, text, flag)
}

/// This function's frame record. `inline(always)` keeps it the caller's own frame.
#[inline(always)]
fn frame() -> u64 {
    let fp: u64;
    #[cfg(target_arch = "aarch64")]
    unsafe { std::arch::asm!("mov {}, x29", out(reg) fp, options(nomem, nostack, preserves_flags)) };
    #[cfg(not(target_arch = "aarch64"))]
    { fp = 0; }
    fp
}

/// The first [`DEPTH`] frame records from `fp`: (where the record is, its return address).
/// A record holds the caller's record, then the return address; the walk stops at anything
/// that isn't a record further up this stack.
unsafe fn records(mut fp: u64) -> Vec<(u64, u64)> {
    let mut out = Vec::with_capacity(DEPTH);
    while out.len() < DEPTH && fp != 0 && fp % 8 == 0 {
        let [next, lr] = *(fp as *const [u64; 2]);
        out.push((fp, lr));
        if next <= fp || next - fp > 1 << 20 { break; }
        fp = next;
    }
    out
}

fn return_addresses(records: &[(u64, u64)]) -> Vec<u64> { records.iter().map(|r| r.1).collect() }

type EmbedHidden = unsafe extern "C" fn(u64) -> bool;

unsafe extern "C" fn embed_hidden(embed: u64) -> bool {
    let original: EmbedHidden = std::mem::transmute(EMBED_ORIGINAL.load(Ordering::Relaxed) as usize);
    let bits = FLAGS.load(Ordering::Relaxed);
    if bits != 0 && let Ok(true) = catch_unwind(AssertUnwindSafe(|| hidden_by_transform(embed, &records(frame()), bits))) {
        return true;
    }
    original(embed)
}

type LinkOnly = unsafe extern "C" fn(u64) -> bool;

unsafe extern "C" fn image_link_only(message: u64) -> bool {
    let original: LinkOnly = std::mem::transmute(LINK_ONLY_ORIGINAL.load(Ordering::Relaxed) as usize);
    let only = original(message);
    let bits = FLAGS.load(Ordering::Relaxed);
    if only && bits != 0 && let Ok(true) = catch_unwind(AssertUnwindSafe(|| {
        let base = BASE.load(Ordering::Relaxed);
        return_addresses(&records(frame())).starts_with(&QUOTE_CHECK.map(|o| base + o))
            // A text left empty (a lone sticker link) keeps Discord's quote.
            && quoted_text(message).is_some_and(|text| rewritten(&text, Transforms::from_bits(bits)).is_some_and(|t| !t.trim().is_empty()))
    })) {
        static N: AtomicU64 = AtomicU64::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 3 { crate::log("link transform: a quote of a transformed link shows its text"); }
        return false;
    }
    only
}

/// The text `+0xd6e2c18` parses: a forward's (a borrowed `(ptr, len)`), else the message's own.
unsafe fn quoted_text(message: u64) -> Option<[u64; 2]> {
    let word = |at: u64| -> Option<u64> { Some(u64::from_le_bytes(safe_read(at, 8)?.try_into().ok()?)) };
    let forward = word(message.checked_add(FORWARD)?)?;
    if forward != 0 {
        let kind = safe_read(forward.checked_add(FORWARD_KIND)?, 2)?;
        if kind[0] != 0 && kind[1] == 1 && word(message + SNAPSHOT_SET)? != 0 {
            let snapshot = word(message + SNAPSHOT)?;
            let at = snapshot.checked_add(SNAPSHOT_TEXT)?;
            return Some([word(at)?, word(at + 8)?]);
        }
    }
    Some([0, message.checked_add(CONTENT)?])
}

/// The message whose embed this is: the preparer's, read from the collect's frame, when
/// `records` (from the check's frame) are the main preparer's calls and the embed is one of
/// that message's.
unsafe fn message_of(embed: u64, records: &[(u64, u64)], base: u64) -> Option<u64> {
    let [(_, a), (_, b), (collect, c)] = *records.get(..3)? else { return None };
    if [a, b, c] != EMBED_CALLERS.map(|o| base + o) { return None; }
    let message = u64::from_le_bytes(safe_read(collect.checked_sub(SAVED_MESSAGE)?, 8)?.try_into().ok()?);
    let list = safe_read(message.checked_add(EMBEDS)?, 16)?;
    let (at, n) = (u64::from_le_bytes(list[..8].try_into().ok()?), u64::from_le_bytes(list[8..].try_into().ok()?));
    let within = embed >= at && embed < at.checked_add(n.checked_mul(EMBED_SIZE)?)? && (embed - at) % EMBED_SIZE == 0;
    within.then_some(message)
}

/// A Rust `String` (capacity, pointer, length) at `at`.
unsafe fn read_string(at: u64) -> Option<String> {
    let w = safe_read(at, 24)?;
    let (ptr, len) = (u64::from_le_bytes(w[8..16].try_into().ok()?), u64::from_le_bytes(w[16..].try_into().ok()?));
    if ptr == 0 || len > LONGEST { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

unsafe fn hidden_by_transform(embed: u64, records: &[(u64, u64)], bits: u8) -> bool {
    let Some(message) = message_of(embed, records, BASE.load(Ordering::Relaxed)) else { return false };
    // Only under a text that is drawn rewritten (the same text the preparer's parse gets),
    // so a picture is never hidden under a text left as a link.
    let text = [0, message + CONTENT];
    if rewritten(&text, Transforms::from_bits(bits)).is_none() { return false; }
    let kind = read_string(embed + EMBED_KIND);
    // The link is a shared string: (ArcInner, len), as a parse's text is given.
    let url = read_text(&[0, embed + EMBED_URL]);
    let content = read_text(&text);
    let (Some(kind), Some(url), Some(content)) = (kind, url, content) else { return false };
    // A sticker link's picture goes only when its sticker is drawn: else a lone sticker link
    // would be left blank (Discord hides that link's text).
    let t = Transforms::from_bits(bits);
    let t = Transforms { stickers: t.stickers && stickers_drawn(), ..t };
    let hide = hides_embed(&content, &kind, &url, t, crate::link_stickers::known_gif);
    if hide {
        static N: AtomicU64 = AtomicU64::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 3 { crate::log("link transform: a transformed link's picture isn't drawn under it"); }
    }
    hide
}

/// One of the drawing functions called the parser's wrapper, or the reply quote's chain did
/// (`addrs` from this hook's frame: the wrapper's return address first).
fn drawn(addrs: &[u64], base: u64) -> bool {
    addrs.iter().skip(1).take(2).any(|&a| a > base && DRAWERS.iter().any(|r| (base + r.0..base + r.1).contains(&a)))
        || addrs.get(1..4) == Some(&QUOTE_PARSE.map(|o| base + o)[..])
}

/// The text a parse is given: `(ptr, len)`, or (first word 0) a shared string `&(ArcInner, len)`.
unsafe fn read_text(text: *const [u64; 2]) -> Option<String> {
    let [first, second] = *text;
    let (at, len) = if first != 0 {
        (first, second)
    } else {
        let shared = safe_read(second, 16)?;
        let inner = u64::from_le_bytes(shared[..8].try_into().ok()?);
        (inner.checked_add(0x10)?, u64::from_le_bytes(shared[8..].try_into().ok()?))
    };
    if at == 0 || len == 0 || len > LONGEST { return None; }
    String::from_utf8(safe_read(at, len as usize)?).ok()
}

/// Cheap first: nothing to do in a text without a link to an emoji, a sticker or an attachment
/// (the GIF a sticker was sent as).
fn new_text(old: &str, t: Transforms, drawn: impl FnOnce() -> Vec<u64>) -> Option<String> {
    if !["/emojis/", "/stickers/", "/attachments/"].iter().any(|p| old.contains(p)) { return None; }
    transform_text(old, t, &drawn())
}

unsafe fn rewritten(text: *const [u64; 2], t: Transforms) -> Option<&'static str> {
    let old = read_text(text)?;
    let new = new_text(&old, t, || drawn_stickers(&old, t))?;
    let mut interned = INTERNED.lock().unwrap_or_else(|e| e.into_inner());
    let map = interned.get_or_insert_with(HashMap::new);
    if let Some(s) = map.get(&new) { return Some(s); }
    if map.len() >= MOST {
        static FULL: std::sync::Once = std::sync::Once::new();
        FULL.call_once(|| crate::log("link transform: too many messages this run; the rest are drawn as links"));
        return None;
    }
    let kept: &'static str = Box::leak(new.clone().into_boxed_str());
    map.insert(new, kept);
    static N: AtomicU64 = AtomicU64::new(0);
    if N.fetch_add(1, Ordering::Relaxed) < 5 { crate::log("link transform: a message's emoji link is drawn as the emoji"); }
    Some(kept)
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for r in DRAWERS.iter().chain([&CACHED_PARSE, &EMBED_HIDDEN, &EMBED_MAP, &EMBED_COLLECT, &IMAGE_LINK_ONLY, &QUOTE_BUILDER]) {
        if crate::settings_menu::section_hash(m, *r) != Some(r.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + CACHED_PARSE.0)?;
    vinny_hook::points::hookable(m, m.text_base + EMBED_HIDDEN.0)?;
    vinny_hook::points::hookable(m, m.text_base + IMAGE_LINK_ONLY.0)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let at = (m.text_base + slide + CACHED_PARSE.0) as usize;
    let cached = unsafe { vinny_hook::inline::install(at, cached_parse as *const () as usize)? };
    CACHED_ORIGINAL.store(cached.original as u64, Ordering::Relaxed);
    std::mem::forget(cached);
    let at = (m.text_base + slide + EMBED_HIDDEN.0) as usize;
    let hidden = unsafe { vinny_hook::inline::install(at, embed_hidden as *const () as usize)? };
    EMBED_ORIGINAL.store(hidden.original as u64, Ordering::Relaxed);
    std::mem::forget(hidden);
    let at = (m.text_base + slide + IMAGE_LINK_ONLY.0) as usize;
    let only = unsafe { vinny_hook::inline::install(at, image_link_only as *const () as usize)? };
    LINK_ONLY_ORIGINAL.store(only.original as u64, Ordering::Relaxed);
    std::mem::forget(only);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_text_shapes_are_read() {
        let s = "https://cdn.discordapp.com/emojis/200.webp?name=there";
        let borrowed = [s.as_ptr() as u64, s.len() as u64];
        assert_eq!(unsafe { read_text(&borrowed) }.as_deref(), Some(s));
        // An Arc<str>: two counts, then the bytes.
        let mut inner = vec![1u8; 16];
        inner.extend_from_slice(s.as_bytes());
        let shared = [inner.as_ptr() as u64, s.len() as u64];
        let by_shared = [0, shared.as_ptr() as u64];
        assert_eq!(unsafe { read_text(&by_shared) }.as_deref(), Some(s));
        assert_eq!(unsafe { read_text(&[0, 0]) }, None);
    }

    #[test]
    fn a_rewritten_text_is_kept_once() {
        let s = "https://cdn.discordapp.com/emojis/9.webp?name=kept_once_test";
        let text = [s.as_ptr() as u64, s.len() as u64];
        let t = Transforms { emojis: true, stickers: true, compound: false };
        let a = unsafe { rewritten(&text, t) }.unwrap();
        let b = unsafe { rewritten(&text, t) }.unwrap();
        assert_eq!(a, "<:kept_once_test:9>");
        assert_eq!(a.as_ptr(), b.as_ptr(), "the same text is handed out again");
        let plain = "no links here";
        assert_eq!(unsafe { rewritten(&[plain.as_ptr() as u64, plain.len() as u64], t) }, None);
    }

    #[test]
    fn a_link_to_a_stickers_gif_goes_once_the_sticker_is_drawn() {
        let t = Transforms { emojis: true, stickers: true, compound: false };
        let gif = "https://cdn.discordapp.com/attachments/1/2/300.gif";
        assert_eq!(new_text(gif, t, || vec![300]).as_deref().map(str::trim), Some(""));
        assert_eq!(new_text(gif, t, Vec::new), None, "no sticker drawn: the link stays");
    }

    #[test]
    fn the_caller_is_read_from_the_frame_records() {
        // Three records, as on a stack: each is (the caller's record, the return address).
        let base = 0x1_0000_0000u64;
        let mut stack = [0u64; 6];
        let at = stack.as_mut_ptr() as u64;
        stack[0] = at + 16; stack[1] = base + 0xd71c4e4; // the wrapper's return address
        stack[2] = at + 32; stack[3] = base + 0x7b19bc8; // the preparer, past the wrapper
        stack[4] = 0;       stack[5] = base + 0x3801930;
        let addrs = return_addresses(&unsafe { records(at) });
        assert_eq!(addrs, vec![base + 0xd71c4e4, base + 0x7b19bc8, base + 0x3801930]);
        assert!(drawn(&addrs, base));
        // The outbox's parse: no drawing function above it.
        assert!(!drawn(&[base + 0xd71ce58, base + 0xbcfa1ac, base + 0xbcf7d7c], base));
        // The wrapper's own return address doesn't count, even if it were in range.
        assert!(!drawn(&[base + 0x7b19bc8], base));
        // A record that doesn't go up the stack ends the walk.
        stack[0] = at;
        std::hint::black_box(&mut stack); // read through `at` below
        assert_eq!(unsafe { records(at) }.len(), 1);
        assert!(unsafe { records(0) }.is_empty());
    }

    #[test]
    fn this_frame_is_a_record() {
        #[inline(never)]
        fn inner() -> Vec<u64> { return_addresses(&unsafe { records(frame()) }) }
        let addrs = inner();
        assert!(!addrs.is_empty() && addrs.iter().all(|&a| a != 0), "{addrs:x?}");
    }

    /// Needs the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn the_parsers_are_the_frozen_builds() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in DRAWERS.iter().chain([&CACHED_PARSE, &EMBED_HIDDEN, &EMBED_MAP, &EMBED_COLLECT, &IMAGE_LINK_ONLY, &QUOTE_BUILDER]) {
            assert_eq!(crate::settings_menu::section_hash(&m, *r), Some(r.2), "+{:#x}", r.0);
        }
        vinny_hook::points::hookable(&m, m.text_base + CACHED_PARSE.0).unwrap();
        vinny_hook::points::hookable(&m, m.text_base + EMBED_HIDDEN.0).unwrap();
        vinny_hook::points::hookable(&m, m.text_base + IMAGE_LINK_ONLY.0).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        let word = |off: u64| { let at = (text.offset + m.text_base + off - text.addr) as usize; u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) };
        // Direct calls (bl) and tail calls (b) in a range.
        let calls = |from: u64, to: u64| -> Vec<u64> { (from..to).step_by(4).filter_map(|off| { let w = word(off); (w >> 26 == 0b100101 || w >> 26 == 0b000101).then(|| (off as i64 + (((w & 0x03ff_ffff) << 6) as i32 >> 6) as i64 * 4) as u64) }).collect() };
        // Each wrapper (whole function) calls the caching parser itself; the short entries set
        // an option, or only bridge the distance, and go on into one of them.
        let wrappers = [(0xd71c464, 0xd71c5c4), (0xd71c5cc, 0xd71c6f0), (0xd71c6f0, 0xd71c808), (0xd71c9ac, 0xd71cac0), (0xd71cc48, 0xd71cdc0), (0xd71cddc, 0xd71cfcc)];
        for (a, b) in wrappers { assert!(calls(a, b).contains(&CACHED_PARSE.0), "+{a:#x}"); }
        let entries = [(0xd71bc90, 0xd71bc98, 0xd71c464), (0xd71bcc8, 0xd71bcd0, 0xd71c5cc), (0xd71c5c4, 0xd71c5cc, 0xd71cc48), (0xd71cdc0, 0xd71cdc8, 0xd71cddc), (0x7c21760, 0x7c21764, 0xd71c464), (0x7c21764, 0x7c21768, 0xd71cddc)];
        for (a, b, to) in entries { assert_eq!(calls(a, b), vec![to], "+{a:#x}"); }
        let reach = |r: Range| calls(r.0, r.1).into_iter().filter(|c| wrappers.iter().any(|w| w.0 == *c) || entries.iter().any(|e| e.0 == *c)).count();
        // Every drawer parses through one of them, and the outbox's caller isn't a drawer.
        for r in DRAWERS { assert!(reach(r) > 0, "+{:#x}", r.0); }
        // The reply quote's chain: the wrapper `+0xd71b494` calls the caching parser;
        // `+0xd6c1a80` calls the wrapper; the builder calls `+0xd6c1a80` through a register
        // (blr); `+0xd6e0f74` calls the builder, and is called by the two preparers.
        let call_at = |ret: u64| calls(ret - 4, ret).first().copied();
        assert!(calls(0xd71b494, 0xd71b5ac).contains(&CACHED_PARSE.0));
        assert_eq!(call_at(QUOTE_PARSE[0]), Some(0xd71b494));
        assert_eq!(word(QUOTE_PARSE[1] - 4) & 0xffff_fc1f, 0xd63f_0000, "blr");
        assert!((QUOTE_BUILDER.0..QUOTE_BUILDER.1).contains(&QUOTE_PARSE[1]));
        assert_eq!(call_at(QUOTE_PARSE[2]), Some(QUOTE_BUILDER.0));
        assert_eq!(call_at(QUOTE_CHECK[0]), Some(IMAGE_LINK_ONLY.0));
        assert_eq!(QUOTE_CHECK[1], QUOTE_PARSE[2]);
        assert_eq!(calls(0x7afd77c, 0x7afe85c).iter().filter(|&&c| c == 0xd6e0f74).count(), 1);
        assert!(calls(0x7b1c2f4, 0x7b1ca88).contains(&0xd6e0f74));
        assert!(DEPTH >= 4);
        assert!(!DRAWERS.iter().any(|r| (r.0..r.1).contains(&0xbcfa1ac)));
        // The embed check's callers: each return address follows a call of the next one down.
        assert_eq!(call_at(EMBED_CALLERS[0]), Some(EMBED_HIDDEN.0));
        assert_eq!(call_at(EMBED_CALLERS[1]), Some(EMBED_MAP.0));
        assert_eq!(call_at(EMBED_CALLERS[2]), Some(EMBED_COLLECT.0));
        assert!((DRAWERS[0].0..DRAWERS[0].1).contains(&EMBED_CALLERS[2]), "the main preparer");
        // The collect saves x20 at x29 - 0x10 before using it: sub sp, #0x40;
        // stp x20, x19, [sp, #0x20]; stp x29, x30, [sp, #0x30]; add x29, sp, #0x30.
        let prologue: Vec<u32> = (0..4).map(|i| word(EMBED_COLLECT.0 + 4 * i)).collect();
        assert_eq!(prologue, [0xd10103ff, 0xa9024ff4, 0xa9037bfd, 0x9100c3fd]);
        // x29 = sp + 0x30 and x20 is at sp + 0x20.
        assert_eq!(SAVED_MESSAGE, 0x30 - 0x20);
        // The preparer maps the embeds of x20: ldp x8, x9, [x20, #0xc0].
        assert_eq!(word(0x7b1a0f0), 0xa94c2688);
        // The image-link check is asked by the two quote builders, and reads the text where
        // `quoted_text` does: ldr x21, [x0, #0x218]; ldrb w8, [x21, #0x60]; ldrb w8, [x21, #0x61];
        // ldr x9, [x20, #0x158]; ldp x8, x1, [x20, #0x1d8]; ldr x8, [x20, #0x150];
        // ldp x0, x1, [x8, #0x28].
        assert!(calls(0xd6e2754, 0xd6e2a2c).contains(&IMAGE_LINK_ONLY.0));
        assert!(calls(0xd6e00a0, 0xd6e02a4).contains(&IMAGE_LINK_ONLY.0));
        let reads = [(0xd6e2c30, 0xf9410c15), (0xd6e2c38, 0x394182a8), (0xd6e2c40, 0x394186a8), (0xd6e2c44, 0xf940ae89), (0xd6e2c54, 0xa95d8688), (0xd6e2dcc, 0xf940aa88), (0xd6e2dd0, 0xa9428500)];
        for (off, w) in reads { assert_eq!(word(off), w, "+{off:#x}"); }
        assert_eq!((FORWARD, FORWARD_KIND, SNAPSHOT_SET, SNAPSHOT, SNAPSHOT_TEXT, CONTENT), (0x218, 0x60, 0x158, 0x150, 0x28, 0x1d8));
    }
}
