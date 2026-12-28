//! NoServerEmojis and FavoriteEmojiFirst: which emoji ":name" offers, and in which order.
//!
//! Research: `vault/Research/Emoji Autocomplete.md`.
//!
//! Stable 2.0.102170 [V]: one function searches every emoji by name for the autocomplete
//! ([`SEARCH`]; the picker's own search is another one). It asks "may use" about each server emoji
//! that matches (`emoji_unlock.rs`, which asks [`refuses`] here first), gives each find a score,
//! and has [`SORT`] sort them, best first, and cut the list. Vencord sorts the favourites to the
//! front of the uncut list; here they get a score above all others just before the sort, which is
//! the same: the order among them, and among the rest, stays Discord's.
//!
//! The search holds the lock on Discord's cache, so nothing here takes it.

use std::cell::Cell;
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};

type Range = (u64, u64, u64);

/// `(cache, channel, query, its length, scorer, emoji, their table, memo, limit, usage, what for)
/// -> Vec<find>` (x8). Hooked.
const SEARCH: Range = (0xc6af144, 0xc6afb58, 0x6071d4d9f1fcd451);
/// `(&mut Vec<find>, limit)`: called by the search only. Hooked.
const SORT: Range = (0xc6cbae4, 0xc6cbb4c, 0xedd0b5e80ad6ef99);
/// `(cache) -> Vec<String>` (x8): your favourite emoji, a server emoji by its id, any other by name.
const FAVORITES: Range = (0xe1d5a90, 0xe1d5afc, 0xc34904baa7431ae1);
/// `(&a default emoji) -> (address, length)`: its name.
const NAME: Range = (0xc6a5bf8, 0xc6a5c28, 0x5d64e8101baa6f2d);
const GUARDS: [Range; 4] = [SEARCH, SORT, FAVORITES, NAME];

/// A find: its name (a `String`), then these.
const FIND: u64 = 0x50;
const SCORE: u64 = 0x18;
const KIND: u64 = 0x20;
const DEFAULT_EMOJI: u64 = 2;
/// Of a default emoji: its record. Of the others: the emoji's id.
const RECORD: u64 = 0x28;
const ID: u64 = 0x40;
/// `EmojiIntention` REACTION: "+:name", which Vencord's FavoriteEmojiFirst leaves alone.
const REACTION: u8 = 0;
/// Discord's scores are far below.
const AHEAD: f64 = 1e12;

/// NoServerEmojis: server emoji that ":name" leaves out.
const NONE: u8 = 0;
const OTHER_SERVERS: u8 = 1;
const EVERY_SERVER: u8 = 2;
static LEAVE_OUT: AtomicU8 = AtomicU8::new(NONE);
static FAVORITES_FIRST: AtomicBool = AtomicBool::new(false);

static SEARCHES: AtomicU64 = AtomicU64::new(0);
static SORTS: AtomicU64 = AtomicU64::new(0);
static BASE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The cache a search under way on this thread looks in, and what it is for.
    static SEARCHING: Cell<Option<(u64, u8)>> = const { Cell::new(None) };
}

/// Only default emoji. Any thread.
pub fn set_only_default(on: bool) { LEAVE_OUT.store(if on { EVERY_SERVER } else { NONE }, Ordering::Relaxed); }
/// Default emoji and the current server's.
pub fn set_only_here(on: bool) { LEAVE_OUT.store(if on { OTHER_SERVERS } else { NONE }, Ordering::Relaxed); }
pub fn set_favorites_first(on: bool) { FAVORITES_FIRST.store(on, Ordering::Relaxed); }

fn left_out(rule: u8, here: Option<u64>, server: u64) -> bool {
    match rule { EVERY_SERVER => true, OTHER_SERVERS => here != Some(server), _ => false }
}

/// Whether the search under way leaves out the emoji of `server`; `here`: the server searched in.
pub fn refuses(here: Option<u64>, server: u64) -> bool {
    SEARCHING.get().is_some() && left_out(LEAVE_OUT.load(Ordering::Relaxed), here, server)
}

/// A `Vec`: its room, address and length.
#[repr(C)]
#[derive(Clone, Copy)]
struct List(u64, u64, u64);
#[repr(C)]
struct Str(u64, u64);
type Search = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u8) -> List;
type Sort = unsafe extern "C-unwind" fn(*mut List, u64);
type Favorites = unsafe extern "C-unwind" fn(u64) -> List;
type NameOf = unsafe extern "C-unwind" fn(u64) -> Str;
unsafe extern "C" { fn free(at: *mut c_void); }

/// Puts back what was there, also when Discord's code unwinds.
struct Until(Option<(u64, u8)>);
impl Drop for Until { fn drop(&mut self) { SEARCHING.set(self.0); } }

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn search(cache: u64, channel: u64, query: u64, len: u64, scorer: u64, emoji: u64, table: u64, memo: u64, limit: u64, usage: u64, what_for: u8) -> List {
    let original: Search = unsafe { std::mem::transmute(SEARCHES.load(Ordering::Relaxed) as usize) };
    let _until = Until(SEARCHING.replace(Some((cache, what_for))));
    unsafe { original(cache, channel, query, len, scorer, emoji, table, memo, limit, usage, what_for) }
}

unsafe fn text<'a>(at: u64, len: u64) -> &'a [u8] {
    if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) } }
}

/// The strings of a `Vec<String>` of Discord's, whose memory (the system's `malloc`) is given back.
unsafe fn take(list: List) -> HashSet<Vec<u8>> { unsafe {
    let List(room, at, len) = list;
    let texts = (0..len).map(|n| {
        let List(room, at, len) = *((at + n * 0x18) as *const List);
        let copy = text(at, len).to_vec();
        if room != 0 { free(at as *mut c_void); }
        copy
    }).collect();
    if room != 0 { free(at as *mut c_void); }
    texts
} }

/// Puts the favourites' scores above all others.
unsafe fn raise(finds: &List, favorites: &HashSet<Vec<u8>>, name: NameOf) { unsafe {
    for find in (0..finds.2).map(|n| finds.1 + n * FIND) {
        let key = if *((find + KIND) as *const u64) == DEFAULT_EMOJI {
            let Str(at, len) = name(*((find + RECORD) as *const u64));
            text(at, len).to_vec()
        } else {
            (*((find + ID) as *const u64)).to_string().into_bytes()
        };
        if favorites.contains(&key) { *((find + SCORE) as *mut f64) += AHEAD; }
    }
} }

unsafe extern "C-unwind" fn sort(finds: *mut List, limit: u64) { unsafe {
    if FAVORITES_FIRST.load(Ordering::Relaxed) && let Some((cache, what_for)) = SEARCHING.get() && what_for != REACTION && (*finds).2 > 1 {
        let at = |r: Range| (BASE.load(Ordering::Relaxed) + r.0) as usize;
        let favorites = take(std::mem::transmute::<usize, Favorites>(at(FAVORITES))(cache));
        if !favorites.is_empty() { raise(&*finds, &favorites, std::mem::transmute::<usize, NameOf>(at(NAME))); }
    }
    let original: Sort = std::mem::transmute(SORTS.load(Ordering::Relaxed) as usize);
    original(finds, limit)
} }

/// Runs before Discord's main, like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in [SEARCH, SORT] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    for (range, to, original) in [(SEARCH, search as *const () as usize, &SEARCHES), (SORT, sort as *const () as usize, &SORTS)] {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, to)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" { fn malloc(size: usize) -> *mut c_void; }

    #[test]
    fn what_is_left_out_follows_the_setting() {
        assert!(!left_out(NONE, Some(1), 2));
        assert!(!left_out(OTHER_SERVERS, Some(1), 1));
        assert!(left_out(OTHER_SERVERS, Some(1), 2));
        assert!(left_out(OTHER_SERVERS, None, 2), "in a DM there is no current server");
        assert!(left_out(EVERY_SERVER, Some(1), 1));
        LEAVE_OUT.store(EVERY_SERVER, Ordering::Relaxed);
        assert!(!refuses(Some(1), 2), "outside a search nothing is refused");
        SEARCHING.set(Some((0, 3)));
        assert!(refuses(Some(1), 2));
        SEARCHING.set(None);
        LEAVE_OUT.store(NONE, Ordering::Relaxed);
    }

    #[test]
    fn favourites_get_the_highest_scores_and_keep_their_order() {
        unsafe extern "C-unwind" fn name(record: u64) -> Str { unsafe { std::ptr::read(record as *const Str) } }
        let names = ["heart", "heartbeat"].map(|n| [n.as_ptr() as u64, n.len() as u64]);
        let find = |score: f64, kind: u64, record: u64, id: u64| [0, 0, 0, score.to_bits(), kind, record, 0, 0, id, 0u64];
        let mut finds = [find(9.0, 1, 5, 77), find(8.0, DEFAULT_EMOJI, &names[0] as *const _ as u64, 0), find(7.0, 1, 5, 78), find(6.0, DEFAULT_EMOJI, &names[1] as *const _ as u64, 0)];
        let list = List(4, finds.as_mut_ptr() as u64, 4);
        let favorites = HashSet::from([b"78".to_vec(), b"heartbeat".to_vec()]);
        unsafe { raise(&list, &favorites, name) };
        let scores = finds.map(|f| f64::from_bits(f[3]));
        assert_eq!(scores, [9.0, 8.0, AHEAD + 7.0, AHEAD + 6.0]);
    }

    #[test]
    fn discords_strings_are_read_and_freed() {
        unsafe {
            let string = |s: &str| { let at = malloc(s.len()); std::ptr::copy_nonoverlapping(s.as_ptr(), at.cast(), s.len()); List(s.len() as u64, at as u64, s.len() as u64) };
            let at = malloc(0x30).cast::<List>();
            at.write(string("12"));
            at.add(1).write(List(0, 1, 0));
            assert_eq!(take(List(2, at as u64, 2)), HashSet::from([b"12".to_vec(), Vec::new()]));
            assert!(take(List(0, 8, 0)).is_empty());
        }
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [SEARCH, SORT] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
