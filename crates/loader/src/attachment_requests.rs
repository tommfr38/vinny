//! MessageLogger: the requests Discord builds from a message's cached attachment list never carry
//! the attachments MessageLogger marked deleted.
//!
//! Why (stable 2.0.101989, `vault/Research/MessageLogger Media.md` § Requests that carry the
//! attachment list): with `logDeletedAttachments`, an attachment an edit removed stays in Discord's
//! cached message (the gateway's MESSAGE_UPDATE is rewritten to keep it; Vinny draws it gray). Some
//! of Discord's requests list the message's attachments as the cache has them, so the server was
//! sent an attachment it no longer has and refused the request (seen 2026-12-19: Remove Attachment
//! on a second image silently failed after the first was removed).
//!
//! The requests that list the cached attachments, all PATCHes of the message
//! (`endpoints.rs:793/796`) with an `attachments` key:
//! - **Remove Attachment** (`confirm_remove_attachment` `+0x3b7e144`, `attachments.rs:194`) and
//!   **Modify Attachment** (`+0x6a24984`, `uploads/modify.rs:267`) both ask
//!   `+0xbc11084(client, channel, message)` (`messages.rs:933`) for the message's attachment ids.
//!   It finds the message in the cache, under the cache lock, and returns `Ok(Vec<u64>)` (0x80-byte
//!   result through x8: u32 tag -1 at +0, the `Vec`'s capacity, pointer and length at +8/+0x10/+0x18),
//!   the `id` (item `+0x1f0`) of every 0x230-byte attachment (`+0xbeb3b58`). Remove leaves out the
//!   clicked id and sends `[{"id": …}, …]` (`+0x65710b4` → `+0x65769a4`); Modify checks the id is in
//!   the list (`+0xab7e6bc`) and maps every id to an item of the body (`+0x6a273dc`).
//!   Vinny stands in for `+0xbc11084`: Discord's own function runs, then the ids MessageLogger
//!   marked deleted are taken out of the list it returned (the caller's own `Vec` of plain `u64`s:
//!   the kept ones move down and the length drops; nothing to free, the capacity is unchanged).
//! - **Add media to a forum post** (`+0x60a9578`, `forum_post_media.rs`) sends the post's cached
//!   attachments, each serialized whole, then the new uploads: `+0x608da00(x0, &channel, &message,
//!   location)` locks the cache, finds the message (`+0xe1945a4`: `[x2]` is the message id) and maps
//!   `[message+0xa8 .. +len*0x230]` through `+0x60b19c8(begin, end)`, which only reads each item
//!   (`&item` to `+0x6085ef4`). Vinny stands in for both: around `+0x608da00` it notes the
//!   message's deleted attachment ids (asked before Discord's cache lock is taken) for this
//!   thread; in `+0x60b19c8` it hands Discord a copy of the items without the deleted ones (a
//!   bitwise copy in Vinny's memory, only read by Discord and freed by Vinny without dropping its
//!   items, which stay owned by the cache).
//!
//! Not affected (checked): the text edit (`+0x3b8d700`, the outbox's `+0xba79f48`) sends
//! `content`, `allowed_mentions`, `components` only; Suppress Embeds and the like (`+0x3b9014c`)
//! send `flags` only.
//!
//! When nothing of the message is marked deleted (MessageLogger off, `logDeletedAttachments` off,
//! or no deleted attachment), Discord's functions run with their own arguments and their results go
//! back untouched (D25). Only counts are logged (D15).

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::mem::MaybeUninit;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};

use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);

/// `messages.rs:933`: the attachment ids of a cached message. Replaced.
const CACHED_IDS: Range = (0xbc11084, 0xbc113f8, 0x02e64035e4d5d377);
/// What `CACHED_IDS` copies with: `[item+0x1f0]` of each 0x230-byte attachment, into a `Vec<u64>`.
const ID_COPY: Range = (0xbeb3b58, 0xbeb3ca0, 0xc49510cea49f49c8);
/// Remove Attachment (`attachments.rs:194`): reads the result as described above.
const REMOVE: Range = (0x3b7e144, 0x3b7ea40, 0x504c648cc14d7c8b);
/// Remove's filter: every id but the clicked one (`[x10]`), each as `{"id": …}` (`+0x65769a4`).
const REMOVE_FILTER: Range = (0x65710b4, 0x65711f0, 0xafbe688eda5e8210);
const ID_JSON: Range = (0x65769a4, 0x6576b44, 0x578c25b79bd7830b);
/// Modify Attachment (`uploads/modify.rs:267`): reads the same result, checks the attachment is in
/// it (`slice::contains`), and maps each id to an item of the body.
const MODIFY: Range = (0x6a24984, 0x6a25748, 0x57d0f61492de720e);
const CONTAINS: Range = (0xab7e6bc, 0xab7e780, 0xc068675b5d08eb6b);
const MODIFY_LIST: Range = (0x6a273dc, 0x6a274a4, 0x3017f36af04bd95b);
/// Add media to a forum post: the post's cached attachments, then the uploads.
const FORUM_POST: Range = (0x60a9578, 0x60aa828, 0xcd06563126dd8791);
/// `(x0, &channel, &message, location) -> Option<Vec<item>>`, under the cache lock. Replaced.
const FORUM_EXISTING: Range = (0x608da00, 0x608da9c, 0x40bcb5ec4655d5e7);
/// The message lookup it uses: `x2` is the message id (`[arc+0x1f8]`, message `+0x1e8`).
const FIND_MESSAGE: Range = (0xe1945a4, 0xe194788, 0xbad81740383b884d);
/// `(begin, end) -> Vec<item>` over the 0x230-byte attachments. Replaced.
const FORUM_MAP: Range = (0x60b19c8, 0x60b1b60, 0x5254c31dc8ecabb6);
/// What it runs on each attachment (`&item`) and its loop: they only read the items.
const FORUM_ITEM: Range = (0x6085ef4, 0x6085fb8, 0xa81b20c98f243510);
const FORUM_LOOP: Range = (0x608f08c, 0x608f1f8, 0x3f395990c82cb7c4);

/// A cached attachment: 0x230 bytes (`+0xbeb3b58`'s stride, the message drop's `+0xe8ccd84`).
const ATTACHMENT_SIZE: usize = 0x230;
/// Its id, as sent to Discord (`+0xbeb3b58` copies it, `+0x65769a4` sends it as `"id"`).
const ATTACHMENT_ID: usize = 0x1f0;
/// More attachments than this on one message is not a message Vinny expects (Discord allows 10;
/// MessageLogger keeps the removed ones beside them).
const MOST: u64 = 64;
/// `CACHED_IDS`' `Ok` tag (a u32 at +0).
const OK: u32 = u32::MAX;

/// `CACHED_IDS`' result, 0x80 bytes through x8. `Ok` writes only the tag and the `Vec`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Found { words: [MaybeUninit<u64>; 16] }

/// A `Vec` or `Option<Vec>` (capacity, pointer, length), 24 bytes through x8.
#[repr(C)]
#[derive(Clone, Copy)]
struct List { words: [MaybeUninit<u64>; 3] }

// "C-unwind": a panic in Discord's own function passes through as if Vinny weren't there.
type CachedIds = unsafe extern "C-unwind" fn(client: u64, channel: u64, message: u64) -> Found;
type Existing = unsafe extern "C-unwind" fn(x0: u64, channel: *const u64, message: *const u64, location: u64) -> List;
type Map = unsafe extern "C-unwind" fn(begin: u64, end: u64) -> List;

static CACHED_IDS_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static EXISTING_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static MAP_ORIGINAL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// While `FORUM_EXISTING` runs on this thread: the deleted attachment ids of its message.
    static FORUM_GONE: RefCell<Option<Vec<u64>>> = const { RefCell::new(None) };
}

/// The attachment ids MessageLogger marked deleted on `message` (none when it is off).
fn gone_of(message: u64) -> Vec<u64> {
    crate::message_row::look(message).map(|l| l.gone).unwrap_or_default()
}

fn left_out(n: usize, request: &str) {
    if n > 0 { crate::log(&format!("MessageLogger: {n} deleted attachment(s) left out of a request ({request})")); }
}

fn log_once(what: &str) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log(what));
}

/// Moves the ids not in `gone` to the front, in order; the new length.
fn keep_ids(ids: &mut [u64], gone: &[u64]) -> usize {
    let mut kept = 0;
    for i in 0..ids.len() {
        if !gone.contains(&ids[i]) {
            ids[kept] = ids[i];
            kept += 1;
        }
    }
    kept
}

/// Takes `gone` out of `CACHED_IDS`' result; how many were taken out. An error, or a list that
/// isn't as Discord makes it, is left as it is.
unsafe fn leave_out(found: &mut Found, gone: impl FnOnce() -> Vec<u64>) -> usize {
    let tag = (found.words.as_ptr() as *const u32).read();
    if tag != OK { return 0; }
    let [cap, ptr, len] = [1, 2, 3].map(|i| found.words[i].assume_init());
    if len == 0 { return 0; }
    if len > MOST || cap < len || ptr < 0x1000 || ptr % 8 != 0 || safe_read(ptr, len as usize * 8).is_none() {
        log_once("MessageLogger: a message's attachment list isn't as Vinny expects; a request may still list deleted attachments");
        return 0;
    }
    let gone = gone();
    if gone.is_empty() { return 0; }
    let ids = std::slice::from_raw_parts_mut(ptr as *mut u64, len as usize);
    let kept = keep_ids(ids, &gone);
    found.words[3] = MaybeUninit::new(kept as u64);
    len as usize - kept
}

/// Runs Discord's `original`, then leaves the deleted attachments out of its answer.
unsafe fn cached_ids_stand_in(original: CachedIds, gone: impl FnOnce(u64) -> Vec<u64>, client: u64, channel: u64, message: u64) -> Found {
    let mut found = original(client, channel, message);
    let n = catch_unwind(AssertUnwindSafe(|| leave_out(&mut found, || gone(message)))).unwrap_or(0);
    left_out(n, "remove or modify an attachment");
    found
}

unsafe extern "C-unwind" fn cached_ids(client: u64, channel: u64, message: u64) -> Found {
    let original: CachedIds = std::mem::transmute(CACHED_IDS_ORIGINAL.load(Ordering::Relaxed) as usize);
    cached_ids_stand_in(original, gone_of, client, channel, message)
}

/// The attachments in `items` (0x230 bytes each) whose id isn't in `gone`, copied, in order, and how
/// many were left out. `None` when none are left out.
fn kept_items(items: &[u8], gone: &[u64]) -> Option<(Vec<u128>, usize)> {
    let id = |item: &[u8]| u64::from_le_bytes(item[ATTACHMENT_ID..ATTACHMENT_ID + 8].try_into().unwrap());
    let all = items.len() / ATTACHMENT_SIZE;
    let kept: Vec<&[u8]> = items.chunks_exact(ATTACHMENT_SIZE).filter(|i| !gone.contains(&id(i))).collect();
    let left = all - kept.len();
    if left == 0 { return None; }
    // 16-aligned, as any field of Discord's item may need.
    let mut copy = vec![0u128; kept.len() * ATTACHMENT_SIZE / 16];
    let bytes = unsafe { std::slice::from_raw_parts_mut(copy.as_mut_ptr() as *mut u8, copy.len() * 16) };
    for (to, from) in bytes.chunks_exact_mut(ATTACHMENT_SIZE).zip(kept) { to.copy_from_slice(from); }
    Some((copy, left))
}

/// Runs Discord's map over the message's attachments without the deleted ones: a copy of the
/// others, which Discord only reads, freed here without dropping its items (the cache owns them).
unsafe fn map_stand_in(original: Map, gone: Option<Vec<u64>>, begin: u64, end: u64) -> List {
    let copy = catch_unwind(AssertUnwindSafe(|| {
        let gone = gone.filter(|g| !g.is_empty())?;
        let size = end.checked_sub(begin)?;
        if size == 0 { return None; }
        if size % ATTACHMENT_SIZE as u64 != 0 || size / ATTACHMENT_SIZE as u64 > MOST || begin < 0x1000 {
            log_once("MessageLogger: a forum post's attachment list isn't as Vinny expects; adding media may still list deleted attachments");
            return None;
        }
        let items = safe_read(begin, size as usize)?;
        kept_items(&items, &gone)
    })).ok().flatten();
    let Some((copy, n)) = copy else { return original(begin, end) };
    let at = copy.as_ptr() as u64;
    let list = original(at, at + (copy.len() * 16) as u64);
    drop(copy);
    left_out(n, "add media to a forum post");
    list
}

unsafe extern "C-unwind" fn forum_map(begin: u64, end: u64) -> List {
    let original: Map = std::mem::transmute(MAP_ORIGINAL.load(Ordering::Relaxed) as usize);
    let gone = FORUM_GONE.try_with(|g| g.borrow().clone()).ok().flatten();
    map_stand_in(original, gone, begin, end)
}

/// Runs Discord's `original` with the message's deleted attachment ids noted for this thread.
unsafe fn existing_stand_in(original: Existing, gone: impl FnOnce(u64) -> Vec<u64>, x0: u64, channel: *const u64, message: *const u64, location: u64) -> List {
    // Asked before Discord's cache lock is taken.
    let ids = catch_unwind(AssertUnwindSafe(|| {
        let id = u64::from_le_bytes(safe_read(message as u64, 8)?.try_into().ok()?);
        Some(gone(id)).filter(|g| !g.is_empty())
    })).ok().flatten();
    let before = FORUM_GONE.try_with(|g| g.replace(ids)).ok().flatten();
    let list = original(x0, channel, message, location);
    let _ = FORUM_GONE.try_with(|g| g.replace(before));
    list
}

unsafe extern "C-unwind" fn forum_existing(x0: u64, channel: *const u64, message: *const u64, location: u64) -> List {
    let original: Existing = std::mem::transmute(EXISTING_ORIGINAL.load(Ordering::Relaxed) as usize);
    existing_stand_in(original, gone_of, x0, channel, message, location)
}

/// Whether this is the Discord the addresses are for, and the three functions can be hooked.
fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for r in [CACHED_IDS, ID_COPY, REMOVE, REMOVE_FILTER, ID_JSON, MODIFY, CONTAINS, MODIFY_LIST, FORUM_POST, FORUM_EXISTING, FIND_MESSAGE, FORUM_MAP, FORUM_ITEM, FORUM_LOOP] {
        if crate::settings_menu::section_hash(m, r) != Some(r.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
        }
    }
    for r in [CACHED_IDS, FORUM_EXISTING, FORUM_MAP] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    Ok(())
}

/// Hooks all three, or none. Runs before Discord's main, like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    // The map first: on its own it changes nothing (nothing is noted for it yet).
    let map = unsafe { vinny_hook::inline::install(at(FORUM_MAP), forum_map as *const () as usize)? };
    MAP_ORIGINAL.store(map.original as u64, Ordering::Relaxed);
    let existing = match unsafe { vinny_hook::inline::install(at(FORUM_EXISTING), forum_existing as *const () as usize) } {
        Ok(h) => h,
        Err(e) => { unsafe { map.remove()? }; return Err(e); }
    };
    EXISTING_ORIGINAL.store(existing.original as u64, Ordering::Relaxed);
    let ids = match unsafe { vinny_hook::inline::install(at(CACHED_IDS), cached_ids as *const () as usize) } {
        Ok(h) => h,
        Err(e) => {
            unsafe { existing.remove()?; map.remove()?; }
            return Err(e);
        }
    };
    CACHED_IDS_ORIGINAL.store(ids.original as u64, Ordering::Relaxed);
    std::mem::forget(map);
    std::mem::forget(existing);
    std::mem::forget(ids);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;
    use std::sync::Mutex;

    const A: u64 = 1_300_000_000_000_000_001;
    const B: u64 = 1_300_000_000_000_000_002;
    const C: u64 = 1_300_000_000_000_000_003;
    const MESSAGE: u64 = 1_300_000_000_000_000_100;

    #[test]
    fn deleted_ids_are_left_out_and_the_rest_keep_their_order() {
        let mut ids = [A, B, C];
        assert_eq!(keep_ids(&mut ids, &[B]), 2);
        assert_eq!(ids[..2], [A, C]);
        let mut ids = [A, B, C];
        assert_eq!(keep_ids(&mut ids, &[]), 3, "nothing deleted: as it was");
        assert_eq!(ids, [A, B, C]);
        let mut ids = [A, B];
        assert_eq!(keep_ids(&mut ids, &[A, B, C]), 0, "every one deleted");
        let mut ids: [u64; 0] = [];
        assert_eq!(keep_ids(&mut ids, &[A]), 0);
    }

    /// Discord's `Ok(Vec<u64>)`: tag, then capacity, pointer, length; the rest never written.
    fn ok(ids: &mut Vec<u64>) -> Found {
        let mut f = Found { words: [MaybeUninit::uninit(); 16] };
        f.words[0] = MaybeUninit::new(0xdead_beef_0000_0000 | OK as u64);
        f.words[1] = MaybeUninit::new(ids.capacity() as u64);
        f.words[2] = MaybeUninit::new(ids.as_mut_ptr() as u64);
        f.words[3] = MaybeUninit::new(ids.len() as u64);
        f
    }

    fn list(f: &Found) -> (u64, u64, Vec<u64>) {
        let [cap, ptr, len] = [1, 2, 3].map(|i| unsafe { f.words[i].assume_init() });
        (cap, ptr, unsafe { std::slice::from_raw_parts(ptr as *const u64, len as usize) }.to_vec())
    }

    #[test]
    fn only_discords_ok_answer_is_changed() {
        let mut ids = vec![A, B, C];
        let mut f = ok(&mut ids);
        let (cap, ptr) = (ids.capacity() as u64, ids.as_ptr() as u64);
        assert_eq!(unsafe { leave_out(&mut f, || vec![A, C]) }, 2);
        assert_eq!(list(&f), (cap, ptr, vec![B]), "the same Vec, the same capacity: Discord frees it as it made it");
        let mut f = ok(&mut ids);
        assert_eq!(unsafe { leave_out(&mut f, Vec::new) }, 0);
        assert_eq!(list(&f).2, vec![B, B, C], "nothing deleted: untouched");
        // An error (tag 7): its words are Discord's error, never read as a list.
        let mut err = Found { words: [MaybeUninit::new(0); 16] };
        err.words[0] = MaybeUninit::new(7);
        err.words[3] = MaybeUninit::new(u64::MAX);
        assert_eq!(unsafe { leave_out(&mut err, || panic!("not asked")) }, 0);
        // A list that isn't as Discord makes it is left alone.
        let mut odd = ok(&mut ids);
        odd.words[3] = MaybeUninit::new(MOST + 1);
        assert_eq!(unsafe { leave_out(&mut odd, || vec![A]) }, 0);
        assert_eq!(unsafe { odd.words[3].assume_init() }, MOST + 1);
    }

    static IDS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    static ASKED: AtomicU64 = AtomicU64::new(0);

    /// Like Discord's: answers through x8, writing only the tag and the `Vec`.
    #[inline(never)]
    unsafe extern "C-unwind" fn discord(client: u64, channel: u64, message: u64) -> Found {
        ASKED.store(client + channel + message, Ordering::Relaxed);
        let mut ids = IDS.lock().unwrap();
        black_box(ok(&mut ids))
    }

    #[test]
    fn the_stand_in_asks_discord_then_leaves_the_deleted_out() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        *IDS.lock().unwrap() = vec![A, B, C];
        let f = unsafe { cached_ids_stand_in(discord, |m| { assert_eq!(m, MESSAGE); vec![A] }, 1, 2, MESSAGE) };
        assert_eq!(ASKED.load(Ordering::Relaxed), 3 + MESSAGE, "Discord gets its own arguments");
        assert_eq!(list(&f).2, vec![B, C]);
        *IDS.lock().unwrap() = vec![A, B, C];
        let f = unsafe { cached_ids_stand_in(discord, |_| panic!("a bug in Vinny"), 1, 2, MESSAGE) };
        assert_eq!(list(&f).2, vec![A, B, C], "a panic leaves Discord's answer");
    }

    /// The same through a real hook: 0x80 bytes through x8, both ways.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn the_answer_survives_the_hook() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        static MOVED: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C-unwind" fn hooked(client: u64, channel: u64, message: u64) -> Found {
            let original: CachedIds = unsafe { std::mem::transmute(MOVED.load(Ordering::Relaxed) as usize) };
            unsafe { cached_ids_stand_in(original, |_| vec![C], client, channel, message) }
        }
        *IDS.lock().unwrap() = vec![A, B, C];
        let f: CachedIds = black_box(discord);
        let hook = unsafe { vinny_hook::inline::install(discord as *const () as usize, hooked as *const () as usize) }.expect("hook");
        MOVED.store(hook.original as u64, Ordering::Relaxed);
        let out = unsafe { f(7, 8, 9) };
        unsafe { hook.remove() }.expect("remove");
        assert_eq!(ASKED.load(Ordering::Relaxed), 24);
        assert_eq!(unsafe { (out.words.as_ptr() as *const u32).read() }, OK);
        assert_eq!(list(&out).2, vec![A, B]);
        assert_eq!(size_of::<Found>(), 0x80);
    }

    /// Fake attachments: 0x230 bytes, the id at +0x1f0, every other byte a mark of the item.
    fn items(ids: &[u64]) -> Vec<u128> {
        let mut v = vec![0u128; ids.len() * ATTACHMENT_SIZE / 16];
        let bytes = unsafe { std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, v.len() * 16) };
        for (item, id) in bytes.chunks_exact_mut(ATTACHMENT_SIZE).zip(ids) {
            item.fill(*id as u8);
            item[ATTACHMENT_ID..ATTACHMENT_ID + 8].copy_from_slice(&id.to_le_bytes());
        }
        v
    }

    fn bytes(v: &[u128]) -> &[u8] { unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 16) } }

    #[test]
    fn deleted_attachments_are_left_out_of_a_copy_byte_for_byte() {
        let all = items(&[A, B, C]);
        let (copy, n) = kept_items(bytes(&all), &[B]).unwrap();
        assert_eq!(n, 1);
        assert_eq!(bytes(&copy), [&bytes(&all)[..ATTACHMENT_SIZE], &bytes(&all)[2 * ATTACHMENT_SIZE..]].concat());
        assert_eq!(copy.as_ptr() as usize % 16, 0);
        assert!(kept_items(bytes(&all), &[]).is_none(), "nothing deleted: no copy");
        assert!(kept_items(bytes(&all), &[0x1234]).is_none(), "another message's ids: no copy");
        let (copy, n) = kept_items(bytes(&all), &[A, B, C]).unwrap();
        assert_eq!((copy.len(), n), (0, 3));
    }

    /// What Discord's map was given: the ids of the items, read as Discord reads them.
    static SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());

    #[inline(never)]
    unsafe extern "C-unwind" fn discord_map(begin: u64, end: u64) -> List {
        let mut seen = SEEN.lock().unwrap();
        seen.clear();
        let mut at = begin;
        while at < end {
            seen.push(unsafe { ((at + ATTACHMENT_ID as u64) as *const u64).read() });
            at += ATTACHMENT_SIZE as u64;
        }
        black_box(List { words: [MaybeUninit::new(0), MaybeUninit::new(8), MaybeUninit::new(seen.len() as u64)] })
    }

    #[test]
    fn a_forum_post_is_mapped_without_its_deleted_attachments() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let all = items(&[A, B, C]);
        let (begin, end) = (all.as_ptr() as u64, all.as_ptr() as u64 + 3 * ATTACHMENT_SIZE as u64);
        let before = bytes(&all).to_vec();
        let out = unsafe { map_stand_in(discord_map, Some(vec![A]), begin, end) };
        assert_eq!(*SEEN.lock().unwrap(), [B, C]);
        assert_eq!(unsafe { out.words[2].assume_init() }, 2, "Discord's own answer");
        assert_eq!(bytes(&all), before, "the cache's items are left as they were");
        unsafe { map_stand_in(discord_map, None, begin, end) };
        assert_eq!(*SEEN.lock().unwrap(), [A, B, C], "nothing noted: Discord's own arguments");
        unsafe { map_stand_in(discord_map, Some(vec![]), begin, end) };
        assert_eq!(*SEEN.lock().unwrap(), [A, B, C]);
        unsafe { map_stand_in(discord_map, Some(vec![A, B, C]), begin, end) };
        assert!(SEEN.lock().unwrap().is_empty(), "every one deleted: an empty list");
        unsafe { map_stand_in(discord_map, Some(vec![A]), begin, begin + 0x231) };
        assert_eq!(*SEEN.lock().unwrap(), [A, B], "a range that isn't whole items: Discord's own arguments");
    }

    #[test]
    fn the_deleted_ids_are_noted_only_while_discords_function_runs() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        static NOTED: Mutex<Option<Vec<u64>>> = Mutex::new(None);
        unsafe extern "C-unwind" fn discord_existing(x0: u64, channel: *const u64, message: *const u64, location: u64) -> List {
            *NOTED.lock().unwrap() = FORUM_GONE.with(|g| g.borrow().clone());
            let sum = x0 + unsafe { *channel + *message } + location;
            List { words: [MaybeUninit::new(sum), MaybeUninit::new(0), MaybeUninit::new(0)] }
        }
        let (channel, message) = (5u64, MESSAGE);
        let out = unsafe { existing_stand_in(discord_existing, |m| { assert_eq!(m, MESSAGE); vec![B] }, 1, &channel, &message, 2) };
        assert_eq!(*NOTED.lock().unwrap(), Some(vec![B]));
        assert_eq!(unsafe { out.words[0].assume_init() }, 1 + 5 + MESSAGE + 2, "Discord gets its own arguments");
        assert_eq!(FORUM_GONE.with(|g| g.borrow().clone()), None, "and nothing is left noted");
        unsafe { existing_stand_in(discord_existing, |_| vec![], 1, &channel, &message, 2) };
        assert_eq!(*NOTED.lock().unwrap(), None, "nothing deleted: nothing noted");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable
    /// 2.0.101989.
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        let text = m.section("__TEXT", "__text").unwrap();
        for r in [CACHED_IDS, FORUM_MAP, REMOVE] {
            let mut other = file.clone();
            let at = (text.offset + m.text_base + r.0 + 8 - text.addr) as usize;
            other[at] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit is refused");
        }
    }
}
