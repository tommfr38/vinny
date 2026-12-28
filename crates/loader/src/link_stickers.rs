//! FakeNitro's "transform stickers" on Discord's side: a message's sticker links, and someone
//! else's GIF attachments of known stickers, are drawn as stickers, as Vencord's
//! `patchFakeNitroStickers` adds them wherever the message is drawn.
//!
//! Stable 2.0.102170 (`vault/Research/FakeNitro Transform.md` § Stickers; the addresses here and
//! their proof: `vault/Research/Port 989 Emoji.md`). Every view of a message reads its stickers
//! from the message itself: the main preparer `+0x7b19a20` (media `+0xd2441a4`), the layout
//! (`+0xa796c1c`), the chat list's view `+0xa90e054` (its sticker clone `+0xa8c0438`),
//! message_row's sticker element and row_body (a clone of the list). Measured on 2.0.101652,
//! 2026-12-19, with a read watchpoint on an added sticker: six readers. A row given its own copy
//! with the stickers (Discord's clone) still drew nothing, the list's view and row_body read
//! Discord's cached message; the same sticker written into the cached message drew.
//!
//! So the stickers are added to the cached message, once, by a probe at the main preparer's entry
//! (`x0` = the message; registers only, so its stack arguments stay as they are):
//! - only while the preparer's caller holds the client's cache lock (the preparer's second stack
//!   argument is the locked cache, `emoji_facts`'s lock), and only on the main thread, where every
//!   row reads its message, so no reader is part way through the list;
//! - the list is new, from Discord's allocator, so the message's own drop (`+0xdfbc2b4`) frees it;
//!   its pointer and length are stored by one 16-byte `stp` (single-copy atomic on Apple silicon),
//!   so a reader sees the old list or the new one, never a mix. The old list (a message's own
//!   stickers, rare beside a sticker link) is not freed: a reader off the main thread may hold it;
//!   that is 0x28 bytes a sticker, once a message;
//! - a message that already ends with them is left as it is (the preparer sees a message again
//!   whenever its row is prepared anew).
//!
//! What the client sends is untouched: edits send the text, forwards and replies a reference. The
//! cached message lives until Discord drops it or quits, so switching "transform stickers" off takes
//! a restart, as FakeNitro's options do.
//!
//! A sticker's name: Discord's sticker store, else the link's `name=`, else
//! "FakeNitroSticker" (Vencord's `getFakeSticker`); its `format_type` is 1 (PNG), as Vencord's.
//! The store is read with the cache the preparer was given (its second stack argument), whose
//! lock the preparer's caller holds. Nothing but counts is logged (D15).
//!
//! GIF stickers (Vencord's `getGifSticker` and `filterAttachments`): an `image/gif` attachment
//! whose link is `/attachments/<n>/<n>/<id>.gif` of a sticker Discord's store knows becomes that
//! sticker (the store's name and format), and the GIF is taken out of the message's attachments
//! (`+0xa0`, 0x230 bytes each), else message_row never reaches its sticker section (rows with
//! attachments skip it, `+0x6732be0`/`+0x6732be8`). Taken out the same way as stickers are added: a
//! new list, the old one left alone. Only someone else's message: Discord's "Remove Attachment"
//! sends back the attachments left on its copy of yours, so taking one out there could delete it;
//! nobody can edit someone else's. The author is the user record at message `+0x1d0` (its id at
//! `+0x38`), the account the cache belongs to at cache `+0x3898` (measured 2026-12-19
//! on 2.0.101652, where it was `+0x31a8`). Phoenix
//! fills its sticker store lazily (Discord's packs once the sticker picker opens, a server's
//! stickers once shown there), so a GIF sticker stays a GIF until its sticker is in the store.

#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;

use vinny::plugins::link_transform::{gif_sticker_id, sticker_items, Transforms};
use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);

/// The main preparer (`prepare.rs`); takes stack arguments, so only probed at its entry.
const PREPARER: Range = (0x7b19a20, 0x7b1c014, 0x872f406854c08f65);
/// Discord's allocator: `(size, align) -> ptr`.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
/// Discord's message drop, which frees the fields below as Vinny writes them (not called).
const MESSAGE_DROP: Range = (0xdfbc2b4, 0xdfbca48, 0x9b8916282482a7be);
/// The chat list's view, which asks "is this message yours" as Vinny does: the account the cache
/// belongs to (`[cache+0x3870]` against 2, then `[cache+0x3898]`, at `+0xa90e0b8`) against the
/// author (`[message+0x1d0]`, then its `+0x38`, at `+0xa9103ac`).
const VIEW: Range = (0xa90e054, 0xa911794, 0x71c7d0802e085ff1);

/// The message's text (`Arc<str>`: `ArcInner` pointer, length).
const CONTENT: u64 = 0x1d8;
/// The message's stickers: `Vec` (capacity, pointer, length) of 0x28-byte items: name `String`
/// (capacity, pointer, length), id, `format_type` byte.
const STICKERS: u64 = 0xe8;
const STICKER_SIZE: usize = 0x28;
/// Vencord's fake sticker: `format_type: 1` (PNG).
const PNG: u64 = 1;
/// The message's attachments: `Vec` (capacity, pointer, length) of 0x230-byte items (the message
/// drop frees them with `+0xe8cd7c4`). In an item: the content type, an `Option<String>`
/// (capacity, pointer, length) at `+0xa0`, and the link, an `Arc<str>` (`ArcInner`, length) at
/// `+0x1e0` (the proxy link at `+0x218`). Measured 2026-12-19: a PNG had `image/png` there, the
/// GIFs FakeNitro sent `image/gif` and `…/attachments/<n>/<n>/<sticker id>.gif?…`.
const ATTACHMENTS: u64 = 0xa0;
const ATTACHMENT_SIZE: u64 = 0x230;
const ATTACHMENT_TYPE: u64 = 0xa0;
const ATTACHMENT_URL: u64 = 0x1e0;
/// More attachments than this on one message is not a message Vinny expects (Discord allows 10).
const MOST_ATTACHMENTS: u64 = 16;
/// The message's author: a pointer to Discord's shared user record, whose id is at `+0x38`.
/// Measured 2026-12-19 over 32 messages of a DM: the only field taking two ids, split as the
/// two people's messages were.
const AUTHOR: u64 = 0x1d0;
const AUTHOR_ID: u64 = 0x38;
/// In the locked cache: whether a user is signed in (2: no; `emoji_facts.rs`), and that user's id,
/// read the same way by the chat list's view `+0xa90e054` (`[x21+0x3870]`, then `[x21+0x3898]`).
/// Measured 2026-12-19 over 90 messages of a DM: equal to the author of the 66 written there by the
/// account on screen, not of the other 24.
const CACHE_SIGNED_IN: u64 = 0x3870;
const NOBODY: u64 = 2;
const CACHE_ME: u64 = 0x3898;
/// The probe's frame: the hooked function's stack arguments start this far above the saved
/// registers ([`vinny_hook::inline::probe_stub`]: `regs` is `sp + 0x10` of a 0xe0 frame).
const STACK_ARGS: u64 = 0xd0;
/// The preparer's second stack argument: the client's cache, locked by its caller.
const CACHE_ARG: u64 = 1;
const LONGEST: u64 = 1 << 16;
/// More stickers than this on one message is not a message Vinny expects.
const MOST_STICKERS: u64 = 64;

#[derive(Clone, Copy)]
struct Discord {
    alloc: unsafe extern "C-unwind" fn(usize, usize) -> *mut u8,
}

static DISCORD: OnceLock<Discord> = OnceLock::new();
/// Whether sticker links are drawn as stickers (the probe is in).
static DRAWN: AtomicBool = AtomicBool::new(false);
/// GIF stickers Discord's store knew when a message's link to one was drawn as it: the text and
/// embed checks (`link_transform.rs`, inside the same preparer, after the probe) take that link
/// out and hide its picture. Ids only in memory, never logged (D15).
static KNOWN_GIFS: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
const MOST_KNOWN_GIFS: usize = 512;

fn remember_gif(id: u64) {
    let mut known = KNOWN_GIFS.lock().unwrap_or_else(|e| e.into_inner());
    if known.contains(&id) { return; }
    if known.len() >= MOST_KNOWN_GIFS { known.remove(0); }
    known.push(id);
}

/// Whether a link to a GIF a sticker was sent as is drawn as that sticker (see [`KNOWN_GIFS`]).
pub(crate) fn known_gif(id: u64) -> bool {
    drawn() && KNOWN_GIFS.lock().unwrap_or_else(|e| e.into_inner()).contains(&id)
}
static FLAGS: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" {
    fn pthread_main_np() -> i32;
}

/// Whether a sticker link is drawn as its sticker now (the link's text and picture go then).
pub fn drawn() -> bool { DRAWN.load(Ordering::Relaxed) }

/// The transforms the running plugins asked for ([`Transforms::bits`]).
pub fn set(bits: u8) { FLAGS.store(bits as u64, Ordering::Relaxed); }

fn words(at: u64, n: usize) -> Option<Vec<u64>> {
    Some(safe_read(at, n * 8)?.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect())
}

/// The message's text (its `Arc<str>`).
unsafe fn content(message: u64) -> Option<String> {
    let w = words(message + CONTENT, 2)?;
    let (inner, len) = (w[0], w[1]);
    if inner < 0x1000 || len == 0 || len > LONGEST { return None; }
    String::from_utf8(safe_read(inner + 0x10, len as usize)?).ok()
}

/// A sticker to add: id, name, `format_type`.
type Item = (u64, String, u64);

/// An `Arc<str>` (`ArcInner`, length) at `at`.
unsafe fn arc_text(at: u64) -> Option<String> {
    let w = words(at, 2)?;
    let (inner, len) = (w[0], w[1]);
    if inner < 0x1000 || len == 0 || len > LONGEST { return None; }
    String::from_utf8(safe_read(inner + 0x10, len as usize)?).ok()
}

/// A `String` (capacity, pointer, length) at `at`, or `None` (also an `Option<String>`'s None).
unsafe fn string_at(at: u64) -> Option<String> {
    let w = words(at, 3)?;
    let (cap, ptr, len) = (w[0], w[1], w[2]);
    // An `Option<String>`'s None is a capacity past `isize::MAX`.
    if cap > isize::MAX as u64 || ptr < 0x1000 || len == 0 || len > LONGEST || cap < len { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

/// The sticker ids of the message's GIF attachments that are stickers Discord knows (Vencord's
/// `getGifSticker`: `image/gif` and `fakeNitroGifStickerRegex`, and `StickersStore`), in order,
/// with each attachment's index.
pub(crate) unsafe fn gif_stickers(message: u64, cache: u64) -> Vec<(usize, u64, String, u8)> {
    let Some(v) = words(message + ATTACHMENTS, 3) else { return vec![] };
    let (cap, ptr, len) = (v[0], v[1], v[2]);
    if len == 0 || len > MOST_ATTACHMENTS || cap < len || ptr < 0x1000 { return vec![]; }
    (0..len).filter_map(|i| {
        let item = ptr + i * ATTACHMENT_SIZE;
        if string_at(item + ATTACHMENT_TYPE)? != "image/gif" { return None; }
        let id = gif_sticker_id(&arc_text(item + ATTACHMENT_URL)?)?;
        let (name, format) = crate::sticker_facts::known_while_locked(cache, id)?;
        Some((i as usize, id, name, format))
    }).collect()
}

/// The stickers of the message's links (Vencord's `getStickerContentItems` + `getFakeSticker`):
/// a sticker link's, and a link to a GIF a sticker was sent as whose sticker the store knows.
unsafe fn link_stickers(message: u64, cache: u64, t: Transforms) -> Vec<Item> {
    let Some(text) = content(message) else { return vec![] };
    if !text.contains("/stickers/") && !text.contains("/attachments/") { return vec![]; }
    let stored = |id| crate::sticker_facts::known_while_locked(cache, id);
    sticker_items(&text, t, |id| stored(id).is_some()).into_iter().filter_map(|s| {
        if s.gif {
            let (name, format) = stored(s.id)?;
            remember_gif(s.id);
            return Some((s.id, name, format as u64));
        }
        let name = stored(s.id).map(|(name, _)| name).or(s.name.filter(|n| !n.is_empty())).unwrap_or_else(|| "FakeNitroSticker".into());
        Some((s.id, name, PNG))
    }).collect()
}

/// A Discord id: a snowflake (milliseconds since 2015 above bit 22: every id is past 2^50, three
/// days into 2015, and below 2^63). A pointer (under 2^48) or a small number is not one.
fn snowflake(id: u64) -> bool { id > 1 << 50 && id < 1 << 63 }

/// Whether the message was written by someone other than the account whose cache it is in (each
/// signed-in account has its own client, cache and messages). `None` when that can't be told.
unsafe fn by_someone_else(message: u64, cache: u64) -> Option<bool> {
    let user = words(message + AUTHOR, 1)?[0];
    if user < 0x1000 { return None; }
    let author = words(user + AUTHOR_ID, 1)?[0];
    let me = words(cache + CACHE_SIGNED_IN, 1)?[0];
    let my_id = words(cache + CACHE_ME, 1)?[0];
    if me == NOBODY || !snowflake(author) || !snowflake(my_id) { return None; }
    Some(author != my_id)
}

/// A Discord-owned `String` with `s` in it: (capacity, pointer, length).
unsafe fn discord_string(d: &Discord, s: &str) -> Option<[u64; 3]> {
    if s.is_empty() { return Some([0, 1, 0]); }
    let p = (d.alloc)(s.len(), 1);
    if p.is_null() { return None; }
    std::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len());
    Some([s.len() as u64, p as u64, s.len() as u64])
}

/// Stores a list's pointer and length (16 bytes, 16-aligned) in one `stp`.
unsafe fn store_pair(at: *mut u64, ptr: u64, len: u64) {
    #[cfg(target_arch = "aarch64")]
    core::arch::asm!("stp {p}, {l}, [{a}]", p = in(reg) ptr, l = in(reg) len, a = in(reg) at, options(nostack, preserves_flags));
    #[cfg(not(target_arch = "aarch64"))]
    { *at = ptr; *at.add(1) = len; }
}

/// Adds `items` after the message's own stickers: a new list from Discord's allocator with the
/// old items copied in. The old list is left alone (see the module doc).
unsafe fn add_stickers(d: &Discord, message: u64, items: &[Item]) -> Option<()> {
    let v = words(message + STICKERS, 3)?;
    let (cap, ptr, len) = (v[0], v[1], v[2]);
    if len > MOST_STICKERS || cap < len || (message + STICKERS + 8) % 16 != 0 { return None; }
    if len != 0 { safe_read(ptr, len as usize * STICKER_SIZE)?; }
    let mut strings = Vec::with_capacity(items.len());
    for (_, name, _) in items { strings.push(discord_string(d, name)?); }
    let total = len as usize + items.len();
    let new = (d.alloc)(total * STICKER_SIZE, 8);
    if new.is_null() { return None; }
    if len != 0 { std::ptr::copy_nonoverlapping(ptr as *const u8, new, len as usize * STICKER_SIZE); }
    for (i, ((id, _, format), s)) in items.iter().zip(&strings).enumerate() {
        let at = new.add((len as usize + i) * STICKER_SIZE) as *mut u64;
        let item: [u64; 5] = [s[0], s[1], s[2], *id, *format];
        std::ptr::copy_nonoverlapping(item.as_ptr(), at, 5);
    }
    let at = (message + STICKERS) as *mut u64;
    // The capacity only matters to the drop; then the list itself, whole, at once.
    *at = total as u64;
    std::sync::atomic::fence(Ordering::Release);
    store_pair(at.add(1), new as u64, total as u64);
    Some(())
}

/// The message's stickers as (id, `format_type`).
unsafe fn stickers_of(message: u64) -> Option<Vec<(u64, u64)>> {
    let v = words(message + STICKERS, 3)?;
    let (ptr, len) = (v[1], v[2]);
    if len > MOST_STICKERS { return None; }
    if len == 0 { return Some(vec![]); }
    Some(words(ptr, len as usize * STICKER_SIZE / 8)?.chunks_exact(STICKER_SIZE / 8).map(|w| (w[3], w[4] & 0xff)).collect())
}

/// Whether the message's stickers have `items` one after another (as Vinny adds them).
unsafe fn has_them(message: u64, items: &[Item]) -> bool {
    let Some(list) = stickers_of(message) else { return false };
    let want: Vec<(u64, u64)> = items.iter().map(|(id, _, f)| (*id, *f)).collect();
    !want.is_empty() && list.windows(want.len()).any(|w| w == want.as_slice())
}

/// Takes the attachments at `drop` (indexes, ascending) out of the message's list: a new list
/// from Discord's allocator with the others moved in. The old list is left alone, with the taken
/// ones in it, never freed (a reader off the main thread may hold it). The list's pointer and
/// length (`+0xa8`, `+0xb0`) straddle 16 bytes, so they can't be stored in one go: the shorter
/// length first, then the pointer, then the capacity; a reader in between sees the old list cut
/// short, which is still memory it may read.
unsafe fn take_attachments(d: &Discord, message: u64, drop: &[usize]) -> Option<()> {
    let v = words(message + ATTACHMENTS, 3)?;
    let (cap, ptr, len) = (v[0], v[1], v[2]);
    if len > MOST_ATTACHMENTS || cap < len || drop.is_empty() { return None; }
    safe_read(ptr, (len * ATTACHMENT_SIZE) as usize)?;
    let kept: Vec<u64> = (0..len).filter(|i| !drop.contains(&(*i as usize))).collect();
    let (new, new_cap) = if kept.is_empty() {
        (8 as *mut u8, 0)
    } else {
        let p = (d.alloc)(kept.len() * ATTACHMENT_SIZE as usize, 8);
        if p.is_null() { return None; }
        for (j, i) in kept.iter().enumerate() {
            std::ptr::copy_nonoverlapping((ptr + i * ATTACHMENT_SIZE) as *const u8, p.add(j * ATTACHMENT_SIZE as usize), ATTACHMENT_SIZE as usize);
        }
        (p, kept.len() as u64)
    };
    let at = message + ATTACHMENTS;
    let word = |o: u64| &*((at + o) as *const AtomicU64);
    word(16).store(kept.len() as u64, Ordering::Release);
    word(8).store(new as u64, Ordering::Release);
    word(0).store(new_cap, Ordering::Release);
    Some(())
}

extern "C" fn preparing(_id: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe { prepare(regs) }));
    // After the stickers: the copy it hands on has them.
    unsafe { crate::message_link_embeds::preparing(regs as *mut [u64; 9]) };
}

unsafe fn prepare(regs: *const [u64; 9]) {
    let t = Transforms::from_bits(FLAGS.load(Ordering::Relaxed) as u8);
    if !t.stickers || !drawn() || pthread_main_np() != 1 { return; }
    let Some(d) = DISCORD.get() else { return };
    let (message, given) = ((*regs)[0], (*regs)[1]);
    if message < 0x1000 || (given != 0 && given + 0x10 != message) { return; }
    let cache = words(regs as u64 + STACK_ARGS + CACHE_ARG * 8, 1).map_or(0, |w| w[0]);
    if cache < 0x1000 { return; }
    let links = link_stickers(message, cache, t);
    // GIFs a sticker was sent as (Vencord's `getGifSticker` and `filterAttachments`): only on
    // someone else's message. A message of yours keeps its attachments as Discord has them, since
    // Discord's "Remove Attachment" sends back the ones left on its copy; its GIF stays a GIF.
    // Only when they are all of its attachments: message_row draws no sticker on a row that still
    // has one, so taking a GIF out beside a picture would lose the GIF and draw no sticker.
    let gifs = if by_someone_else(message, cache) == Some(true) {
        let gifs = gif_stickers(message, cache);
        let all = words(message + ATTACHMENTS + 16, 1).map_or(0, |w| w[0]);
        if gifs.len() as u64 == all { gifs } else { vec![] }
    } else { vec![] };
    if links.is_empty() && gifs.is_empty() { return; }
    let own = words(message + STICKERS + 16, 1).map_or(0, |w| w[0]);
    let mut items: Vec<Item> = vec![];
    if !links.is_empty() && !has_them(message, &links) { items.extend(links); }
    let have = stickers_of(message).unwrap_or_default();
    items.extend(gifs.iter().filter(|g| !have.contains(&(g.1, g.3 as u64))).map(|g| (g.1, g.2.clone(), g.3 as u64)));
    if items.is_empty() && gifs.is_empty() { return; }
    if !items.is_empty() && add_stickers(d, message, &items).is_none() {
        log_once("link transform: a message's stickers aren't as Vinny expects; its sticker links stay links");
        return;
    }
    // Its GIFs go only once their stickers are there.
    let have = stickers_of(message).unwrap_or_default();
    let drop: Vec<usize> = gifs.iter().filter(|g| have.contains(&(g.1, g.3 as u64))).map(|g| g.0).collect();
    if !drop.is_empty() && take_attachments(d, message, &drop).is_none() {
        log_once("link transform: a message's attachments aren't as Vinny expects; its GIF stickers stay GIFs");
    }
    static N: AtomicU64 = AtomicU64::new(0);
    if N.fetch_add(1, Ordering::Relaxed) < 20 {
        crate::log(&format!("link transform: a message gets {} sticker(s) from its links and GIFs (after {own} of its own), {} GIF(s) drawn as their stickers", items.len(), drop.len()));
    }
}

fn log_once(what: &str) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log(what));
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for r in [PREPARER, ALLOC, MESSAGE_DROP, VIEW] {
        if crate::settings_menu::section_hash(m, r) != Some(r.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + PREPARER.0)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    let discord = unsafe {
        Discord { alloc: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(usize, usize) -> *mut u8>(at(ALLOC)) }
    };
    DISCORD.set(discord).map_err(|_| "already found".to_string())?;
    std::mem::forget(unsafe { vinny_hook::inline::probe(at(PREPARER), 0, preparing)? });
    DRAWN.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_probes_frame_puts_stack_arguments_where_vinny_reads_them() {
        // probe_stub: `stp x29, x30, [sp, #-0xe0]!`, then `add x1, sp, #0x10`: the caller's sp
        // (its first stack argument) is 0xe0 - 0x10 above the saved registers.
        let stub = vinny_hook::inline::probe_stub(0, 0, 0);
        assert_eq!(stub[0] & 0xffc0_7fff, 0xa980_0000 | 30 << 10 | 31 << 5 | 29, "stp x29, x30, [sp, #-frame]!");
        let imm7 = ((stub[0] >> 15) & 0x7f) as i32;
        let frame = -(((imm7 << 25) >> 25) * 8);
        assert_eq!(stub.iter().find(|&&w| w == 0x9100_43e1).copied(), Some(0x9100_43e1), "regs = sp + 0x10");
        assert_eq!(frame as u64 - 0x10, STACK_ARGS);
    }

    #[test]
    fn an_attachments_type_and_link_are_read_as_discord_keeps_them() {
        let t = "image/gif";
        let some = [t.len() as u64, t.as_ptr() as u64, t.len() as u64];
        assert_eq!(unsafe { string_at(some.as_ptr() as u64) }.as_deref(), Some("image/gif"));
        let none = [1u64 << 63, 0x1234, 3];
        assert_eq!(unsafe { string_at(none.as_ptr() as u64) }, None, "Option<String>'s None");
        // Arc<str>: (ArcInner = strong, weak, text; length).
        let url = b"https://cdn.example/attachments/1/2/345.gif?x=1";
        let mut inner = vec![1u64, 1];
        inner.extend(url.chunks(8).map(|c| { let mut w = [0u8; 8]; w[..c.len()].copy_from_slice(c); u64::from_le_bytes(w) }));
        let arc = [inner.as_ptr() as u64, url.len() as u64];
        let read = unsafe { arc_text(arc.as_ptr() as u64) }.unwrap();
        assert_eq!(read.as_bytes(), url);
        assert_eq!(gif_sticker_id(&read), Some(345));
    }

    #[test]
    fn only_a_message_by_someone_else_counts_as_someone_elses() {
        const ME: u64 = 1_100_000_000_000_000_000;
        const OTHER: u64 = 1_200_000_000_000_000_000;
        let mut user = vec![0u64; 8];
        let mut message = vec![0u64; 0x2b0 / 8];
        let mut cache = vec![0u64; (CACHE_ME as usize + 8) / 8];
        message[AUTHOR as usize / 8] = user.as_ptr() as u64;
        let mut ask = |author: u64, signed_in: u64, me: u64| {
            user[AUTHOR_ID as usize / 8] = author;
            cache[CACHE_SIGNED_IN as usize / 8] = signed_in;
            cache[CACHE_ME as usize / 8] = me;
            unsafe { by_someone_else(message.as_ptr() as u64, cache.as_ptr() as u64) }
        };
        assert_eq!(ask(OTHER, 1, ME), Some(true));
        assert_eq!(ask(ME, 1, ME), Some(false));
        assert_eq!(ask(OTHER, NOBODY, ME), None, "nobody signed in");
        assert_eq!(ask(0x1_2345_6780, 1, ME), None, "a pointer is no author");
        assert_eq!(ask(OTHER, 1, 0x1_2345_6780), None, "a pointer is no account");
        assert_eq!(ask(OTHER, 1, 0), None);
        message[AUTHOR as usize / 8] = 0;
        assert_eq!(unsafe { by_someone_else(message.as_ptr() as u64, cache.as_ptr() as u64) }, None, "no author");
    }

    #[test]
    fn a_gif_sticker_attachment_is_taken_out_and_the_rest_kept_in_order() {
        unsafe extern "C-unwind" fn alloc(size: usize, align: usize) -> *mut u8 {
            std::alloc::alloc(std::alloc::Layout::from_size_align(size, align).unwrap())
        }
        let d = Discord { alloc };
        let n = 3usize;
        let words_per = ATTACHMENT_SIZE as usize / 8;
        let old: Vec<u64> = (0..n * words_per).map(|w| (w / words_per) as u64 + 100).collect();
        let mut message = vec![0u128; 0x2b0 / 16];
        let message: &mut [u64] = unsafe { std::slice::from_raw_parts_mut(message.as_mut_ptr() as *mut u64, 0x2b0 / 8) };
        let at = (ATTACHMENTS / 8) as usize;
        message[at..at + 3].copy_from_slice(&[n as u64, old.as_ptr() as u64, n as u64]);
        let base = message.as_mut_ptr() as u64;
        unsafe { take_attachments(&d, base, &[1]) }.unwrap();
        let (cap, ptr, len) = (message[at], message[at + 1], message[at + 2]);
        assert_eq!((cap, len), (2, 2));
        assert_ne!(ptr, old.as_ptr() as u64, "a new list: the old one may still be read");
        let kept = unsafe { std::slice::from_raw_parts(ptr as *const u64, 2 * words_per) };
        assert!(kept[..words_per].iter().all(|w| *w == 100) && kept[words_per..].iter().all(|w| *w == 102));
        assert_eq!(old[words_per], 101, "the old list is left as it was");
        unsafe { std::alloc::dealloc(ptr as *mut u8, std::alloc::Layout::from_size_align(2 * ATTACHMENT_SIZE as usize, 8).unwrap()) };
        // The only one taken: an empty list, as Rust's (capacity 0, dangling pointer).
        message[at..at + 3].copy_from_slice(&[1, old.as_ptr() as u64, 1]);
        unsafe { take_attachments(&d, base, &[0]) }.unwrap();
        assert_eq!((message[at], message[at + 1], message[at + 2]), (0, 8, 0));
    }

    #[test]
    fn an_added_sticker_is_laid_out_as_discords() {
        unsafe extern "C-unwind" fn alloc(size: usize, align: usize) -> *mut u8 {
            std::alloc::alloc(std::alloc::Layout::from_size_align(size, align).unwrap())
        }
        unsafe extern "C-unwind" fn free(p: *mut u8, size: usize, align: usize) {
            std::alloc::dealloc(p, std::alloc::Layout::from_size_align(size, align).unwrap())
        }
        let d = Discord { alloc };
        // 16-aligned, as Discord's messages are (an ArcInner from its allocator, + 0x10).
        let mut message = vec![0u128; 0x2b0 / 16];
        let message: &mut [u64] = unsafe { std::slice::from_raw_parts_mut(message.as_mut_ptr() as *mut u64, 0x2b0 / 8) };
        let own = unsafe { alloc(STICKER_SIZE, 8) } as *mut u64;
        unsafe { std::ptr::copy_nonoverlapping([4u64, 0x1234, 4, 777, 3].as_ptr(), own, 5) };
        let at = (STICKERS / 8) as usize;
        message[at..at + 3].copy_from_slice(&[1, own as u64, 1]);
        let base = message.as_mut_ptr() as u64;
        unsafe { add_stickers(&d, base, &[(123, "wave".into(), PNG)]) }.unwrap();
        let (cap, ptr, len) = (message[at], message[at + 1], message[at + 2]);
        assert_eq!((cap, len), (2, 2));
        let items = unsafe { std::slice::from_raw_parts(ptr as *const [u64; 5], 2) };
        assert_eq!(items[0], [4, 0x1234, 4, 777, 3], "Discord's own sticker kept as it was");
        assert_ne!(ptr, own as u64, "a new list: the old one may still be read");
        assert_eq!((items[1][0], items[1][2], items[1][3], items[1][4]), (4, 4, 123, PNG));
        let name = unsafe { std::slice::from_raw_parts(items[1][1] as *const u8, 4) };
        assert_eq!(name, b"wave");
        assert!(unsafe { has_them(base, &[(123, "wave".into(), PNG)]) }, "a message is never given them twice");
        assert!(!unsafe { has_them(base, &[(124, "wave".into(), PNG)]) });
        assert!(!unsafe { has_them(base, &[(123, "wave".into(), 4)]) }, "the same id as a GIF sticker is another sticker");
        assert!(!unsafe { has_them(base, &[(777, "x".into(), 3), (123, "wave".into(), PNG), (5, "y".into(), PNG)]) });
        unsafe {
            free(items[1][1] as *mut u8, 4, 1);
            free(ptr as *mut u8, 2 * STICKER_SIZE, 8);
            free(own as *mut u8, STICKER_SIZE, 8);
        }
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable
    /// 2.0.102170, and the instructions that show the fields are where Vinny reads them.
    #[test]
    #[ignore]
    fn these_are_the_functions_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in [PREPARER, ALLOC, MESSAGE_DROP, VIEW] {
            assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0);
        }
        vinny_hook::points::hookable(&m, m.text_base + PREPARER.0).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        let word = |off: u64| { let at = (text.offset + m.text_base + off - text.addr) as usize; u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) };
        // ldr Xt, [Xn, #imm]; add Xd, Xn, #imm.
        let ldr = |t: u32, n: u32, imm: u64| 0xf940_0000 | (imm as u32 / 8) << 10 | n << 5 | t;
        let add = |d: u32, n: u32, imm: u64| 0x9100_0000 | (imm as u32) << 10 | n << 5 | d;
        // The preparer: ldp x21, x6, [x29, #0x10] (its first two stack arguments), and the second
        // is the locked cache: ldr x8, [x6, #0x3870].
        assert_eq!((word(0x7b19a78), CACHE_ARG), (0xa941_1bb5, 1));
        assert_eq!(word(0x7b19a8c), ldr(8, 6, CACHE_SIGNED_IN));
        // The view: the account, then a message's author, and the two compared.
        assert_eq!([word(0xa90e0b8), word(0xa90e0cc)], [ldr(8, 21, CACHE_SIGNED_IN), ldr(9, 21, CACHE_ME)]);
        assert_eq!([word(0xa9103ac), word(0xa9103b0), word(0xa9103b8)], [ldr(8, 26, AUTHOR), ldr(8, 8, AUTHOR_ID), 0xeb08_013f]);
        // The message's drop frees the two lists, by items of these sizes.
        assert_eq!([word(0xdfbc334), word(0xdfbc3ac)], [add(0, 19, ATTACHMENTS), add(0, 19, STICKERS)]);
        assert_eq!([word(0xe8cd7f0), word(0xe8cd648)], [add(19, 19, ATTACHMENT_SIZE), add(19, 19, STICKER_SIZE as u64)]);
        // An attachment's drop: its link, and its type (a string that may not be there).
        assert_eq!([word(0xe82f948), word(0xe82f9ac)], [ldr(8, 19, ATTACHMENT_URL), 0xf840_0c00 | (ATTACHMENT_TYPE as u32) << 12 | 21 << 5 | 8]);
    }
}
