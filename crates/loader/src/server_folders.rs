//! Server folders that open and close by themselves, for BetterFolders: when
//! another server comes on screen, when another folder opens, on the home button
//! and on logging out. Which ones is the plugin's to say ([`Folders`]).
//!
//! Research: `vault/Research/Better Folders - Actions.md`.
//!
//! Stable 2.0.102170 [V]:
//! - Each client (account) keeps the ids of its open folders. `+0xbb332e4` reads
//!   them, `+0xbb33394` opens or closes one, `+0xbb33248` closes all; each takes
//!   the client and its cache's lock, never a view.
//! - The server list keeps a copy. It reads the ids again when told so
//!   ([`changes`], `folder_sidebar.rs`).
//! - `+0x94a8a2c` puts another place on screen, `+0x94a7b58` is the home button,
//!   `+0xbc2db54` ends a session.
//!
//! The first two of those run inside an update of Discord's, so what they lead to
//! is done right after it, on the main queue.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use vinny::core::Folders;
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{careful, word, Location, Lock, Locked, Unlock, CACHE_LOCK, LOCK, LOCKED, UNLOCK};

type Range = (u64, u64, u64);

/// `(&client, x8: &mut Vec<u64>)`: the open folders' ids.
const READ: Range = (0xbb332e4, 0xbb33394, 0x2cf0975af5ed3e30);
/// `(&mut Vec<u64>)`: frees it.
const FREE: Range = (0x498b0dc, 0x498b0e8, 0x11a7d77019a5012b);
/// `(&client, folder, open)`. Replaced.
const SET: Range = (0xbb33394, 0xbb33594, 0x70a0883d3958858b);
/// `(&client)`.
const CLOSE_ALL: Range = (0xbb33248, 0xbb332e4, 0xef5602cab9704b8b);
/// `(&mut PlaceModel, &Place, cx)`. Probed.
const PLACE: Range = (0x94a8a2c, 0x94a8d08, 0x6b21223fed35a966);
/// `(&Place) -> (whether it has a server, the server)`.
const PLACE_SERVER: Range = (0x94ae6b0, 0x94ae71c, 0x3d981baf1e4bbd82);
/// `(&mut PlaceModel, cx)`. Probed.
const HOME: Range = (0x94a7b58, 0x94a7bc8, 0x75ee127861aaac1a);
/// `(&client, reason, &account)`. Probed.
const SESSION_END: Range = (0xbc2db54, 0xbc2dbec, 0xe738b6be1e3aa869);
/// Relied on: who else changes the open folders, how a PlaceModel is laid out, and
/// who reads the ordered folders in the cache.
const TOGGLE: Range = (0xbb33210, 0xbb33248, 0x340c0a64e93fcef9);
const PLACE_NEW: Range = (0x94a88fc, 0x94a89d4, 0xc51d79e509f9ca81);
const FILTER: Range = (0xb7ebb94, 0xb7ebf88, 0xd864e925a13cd503);
const GUARDS: [Range; 13] = [READ, FREE, SET, CLOSE_ALL, PLACE, PLACE_SERVER, HOME, SESSION_END, TOGGLE, PLACE_NEW, FILTER, LOCK, UNLOCK];

/// In a PlaceModel: its client, and the place on screen until now.
const MODEL_CLIENT: u64 = 0xe0;
const MODEL_PLACE: u64 = 0x118;
/// Kinds of place: a page (Discover, the shop), and none yet.
const PAGE: u8 = 0;
const NOWHERE: u8 = 2;
/// Discord's own id for the list of favorite channels, which is no server.
const FAVORITES: u64 = 0x175;
/// Where a client keeps its cache, and the cache its ordered folders (address, count).
const CACHE: u64 = 0x7d8;
const FOLDERS_AT: u64 = 0x7c28;
const ENTRY: usize = 0x48;
/// More than anyone can have: a longer list isn't one.
const MOST: usize = 1000;
/// The servers you asked to join, in the web client. "Close others" leaves it alone.
const PENDING: u64 = 1;

static HERE: Location = Location::of(b"vinny/server_folders.rs\0");

struct Discord { read: u64, free: u64, close_all: u64, place_server: u64, lock: Lock, unlock: Unlock }
static DISCORD: OnceLock<Discord> = OnceLock::new();
static SET_ORIGINAL: AtomicU64 = AtomicU64::new(0);

static WANTED: Mutex<Option<Folders>> = Mutex::new(None);
/// Discord's App, from the last place or draw.
static APP: AtomicU64 = AtomicU64::new(0);
/// How often open folders changed: a server list that saw fewer reads them again.
static CHANGES: AtomicU64 = AtomicU64::new(1);
/// The last server of each window's PlaceModel (its address; 0: none).
static LAST: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

pub fn wanted() -> Option<Folders> { if DISCORD.get().is_some() { *WANTED.lock().unwrap_or_else(|e| e.into_inner()) } else { None } }

/// The plugin started, changed or stopped. Any thread.
pub fn set(new: Option<Folders>) {
    let old = std::mem::replace(&mut *WANTED.lock().unwrap_or_else(|e| e.into_inner()), new);
    if old != new { changed(); }
}

pub fn changes() -> u64 { CHANGES.load(Ordering::Relaxed) }

/// Discord's App, as a draw saw it.
pub fn app_seen(app: u64) { APP.store(app, Ordering::Relaxed); }

fn changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
    crate::window_refresh::soon(APP.load(Ordering::Relaxed));
}

#[repr(C)]
struct Ids { capacity: usize, at: *const u64, len: usize }

/// The open folders of `client` (a `&Client`). Takes the cache's lock.
unsafe fn open(d: &Discord, client: u64) -> Vec<u64> {
    let (read, free): (unsafe extern "C-unwind" fn(u64) -> Ids, unsafe extern "C-unwind" fn(*mut Ids)) = unsafe { (std::mem::transmute(d.read as usize), std::mem::transmute(d.free as usize)) };
    let mut ids = unsafe { read(client) };
    let out = if ids.len == 0 { vec![] } else { unsafe { std::slice::from_raw_parts(ids.at, ids.len) }.to_vec() };
    unsafe { free(&mut ids) };
    out
}

/// Opens or closes one folder without the rule for others ([`set_folder`]).
unsafe fn put(client: u64, folder: u64, open: bool) {
    let set: unsafe extern "C-unwind" fn(u64, u64, u32) = unsafe { std::mem::transmute(SET_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { set(client, folder, open as u32) }
}

/// What opening or closing `folder` leads to.
unsafe fn after_toggle(d: &Discord, want: &Folders, client: u64, folder: u64) {
    if !want.close_others || folder == PENDING { return; }
    for other in want.toggled(folder, &unsafe { open(d, client) }) {
        if other != PENDING { unsafe { put(client, other, false) }; }
    }
}

/// In place of [`SET`].
unsafe extern "C-unwind" fn set_folder(client: u64, folder: u64, open: u32) {
    unsafe { put(client, folder, open & 1 != 0) };
    if let (Some(d), Some(want)) = (DISCORD.get(), wanted()) {
        unsafe { after_toggle(d, &want, client, folder) };
        changed();
    }
}

/// The folder `server` is in, in a list of [`ENTRY`]s: 1 and an id for a folder, then at
/// +0x18 the servers' address and count.
fn folder_in(entries: &[u8], server: u64, servers: impl Fn(u64, usize) -> Option<Vec<u8>>) -> Option<u64> {
    entries.chunks_exact(ENTRY).filter(|e| word(e, 0).is_some_and(|w| w & 0xff == 1)).find_map(|e| {
        let (id, at, len) = (word(e, 8)?, word(e, 0x18)?, word(e, 0x20)? as usize);
        if len == 0 || len > MOST { return None; }
        servers(at, len * 8)?.chunks_exact(8).any(|s| word(s, 0) == Some(server)).then_some(id)
    })
}

/// The folder of `client`'s that `server` is in. Takes the cache's lock.
unsafe fn folder_of(d: &Discord, client: u64, server: u64) -> Result<Option<u64>, &'static str> {
    let cache = safe_read(client, 8).and_then(|b| word(&b, 0)).and_then(|c| safe_read(c + CACHE, 8)).and_then(|b| word(&b, 0)).ok_or("no cache")?;
    safe_read(cache + CACHE_LOCK + LOCKED, 8).ok_or("no cache")?;
    let locked = unsafe { Locked::new(d.lock, d.unlock, cache, &HERE) };
    careful(|| {
        let list = safe_read(locked.cache() + FOLDERS_AT, 16).ok_or("no folders")?;
        let (at, len) = (word(&list, 0).unwrap_or(0), word(&list, 8).unwrap_or(0) as usize);
        // Someone with servers has a list: this one isn't filled yet.
        if len == 0 { return Err("no folders yet"); }
        if len > MOST { return Err("too many folders"); }
        Ok(folder_in(&safe_read(at, len * ENTRY).ok_or("no folders")?, server, safe_read))
    })
}

/// Another server (0: none, a DM) is on screen in `model` for the client at `inner`. On the main queue.
/// The first place comes before the account's servers do: then it tries `again` a few times.
fn server_changed(model: u64, inner: u64, server: u64, again: u32) {
    let (Some(d), Some(want)) = (DISCORD.get(), wanted()) else { return };
    let acted = crate::forget::with_inner(inner, |client| unsafe {
        let client = client as u64;
        let folder = if server == 0 { None } else { folder_of(d, client, server)? };
        let now = open(d, client);
        let toggle = want.server_changed(&now, folder);
        for &f in &toggle {
            put(client, f, !now.contains(&f));
            if folder.is_some() { after_toggle(d, &want, client, f); }
        }
        Ok(!toggle.is_empty())
    });
    match acted.unwrap_or(Err("an account Vinny doesn't know yet")) {
        Ok(true) => changed(),
        Ok(false) => {}
        // Not if another server was opened since: that one has its own turn.
        Err(_) if again > 0 => if LAST.lock().unwrap_or_else(|e| e.into_inner()).contains(&(model, server)) {
            crate::send_wait::on_main_after(std::time::Duration::from_millis(500), Box::new(move || server_changed(model, inner, server, again - 1)));
        },
        Err(e) => crate::log(&format!("BetterFolders: couldn't tell which folder a server is in: {e}")),
    }
}

/// Closes every folder of the client at `inner`. On the main queue.
fn close_all(inner: u64) {
    let Some(d) = DISCORD.get() else { return };
    crate::forget::with_inner(inner, |client| unsafe { close(d, client as u64) });
    changed();
}

unsafe fn close(d: &Discord, client: u64) {
    let close: unsafe extern "C-unwind" fn(u64) = unsafe { std::mem::transmute(d.close_all as usize) };
    unsafe { close(client) }
}

/// Whether `model` shows another server than last time (0: none), and remembers it. `fresh`: it
/// had no place yet, so it is a new one, perhaps at an old one's address.
fn another(last: &mut Vec<(u64, u64)>, model: u64, fresh: bool, server: u64) -> bool {
    if fresh { last.retain(|l| l.0 != model); }
    match last.iter_mut().find(|l| l.0 == model) {
        Some(l) => std::mem::replace(&mut l.1, server) != server,
        // Vencord starts at "no server" too.
        None => { if last.len() > 32 { last.remove(0); } last.push((model, server)); server != 0 }
    }
}

fn first_word(at: u64) -> Option<u64> { safe_read(at, 8).and_then(|b| word(&b, 0)) }

/// Whether the probes are in (`keep_channel.rs` hears places through `place`).
pub fn installed() -> bool { DISCORD.get().is_some() }

/// Before [`PLACE`].
extern "C" fn place(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let [model, place, cx, ..] = unsafe { *regs };
        crate::keep_channel::placed(model, place, cx);
        let Some(d) = DISCORD.get() else { return };
        let (Some(kind), Some(before)) = (safe_read(place, 0x20).map(|b| b[0]), safe_read(model + MODEL_PLACE, 1).map(|b| b[0])) else { return };
        if let Some(app) = first_word(cx) { APP.store(app, Ordering::Relaxed); }
        // A page has no server, but isn't "no server" either.
        if kind == PAGE || kind == NOWHERE { return; }
        #[repr(C)]
        struct Server { some: u64, id: u64 }
        let of: unsafe extern "C-unwind" fn(u64) -> Server = unsafe { std::mem::transmute(d.place_server as usize) };
        let s = unsafe { of(place) };
        let server = if s.some & 1 == 1 && s.id != FAVORITES { s.id } else { 0 };
        if !another(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), model, before == NOWHERE, server) { return; }
        if !wanted().is_some_and(|w| w.close_all || w.close_own || w.force_open) { return; }
        let Some(inner) = first_word(model + MODEL_CLIENT) else { return };
        crate::send_wait::on_main(Box::new(move || server_changed(model, inner, server, 40)));
    });
}

/// Before [`HOME`].
extern "C" fn home(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let [model, ..] = unsafe { *regs };
        if !wanted().is_some_and(|w| w.close_all_home) { return; }
        let Some(inner) = first_word(model + MODEL_CLIENT) else { return };
        crate::send_wait::on_main(Box::new(move || close_all(inner)));
    });
}

/// Before [`SESSION_END`]. Now, not later: the client's store is taken away next.
extern "C" fn session_end(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let [client, ..] = unsafe { *regs };
        let Some(d) = DISCORD.get() else { return };
        if wanted().is_none() || !crate::forget::knows(client) { return; }
        unsafe { close(d, client) };
        CHANGES.fetch_add(1, Ordering::Relaxed);
        crate::log("BetterFolders: closed the folders of an account that logs out");
    });
    // Last: closing the folders may still ask whose client it is.
    let _ = std::panic::catch_unwind(|| crate::gateway::forget_client(unsafe { (*regs)[0] }));
}

/// Hooks what opens and closes folders if this is the build Vinny knows. Before
/// Discord's main (no other threads yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in [SET, PLACE, HOME, SESSION_END] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |r: Range| m.text_base + slide + r.0;
    unsafe {
        let hook = vinny_hook::inline::install(at(SET) as usize, set_folder as *const () as usize)?;
        SET_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
        for (range, before) in [(PLACE, place as extern "C" fn(u64, *const [u64; 9])), (HOME, home), (SESSION_END, session_end)] {
            std::mem::forget(vinny_hook::inline::probe(at(range) as usize, 0, before)?);
        }
        let (lock, unlock) = (std::mem::transmute::<usize, Lock>(at(LOCK) as usize), std::mem::transmute::<usize, Unlock>(at(UNLOCK) as usize));
        let _ = DISCORD.set(Discord { read: at(READ), free: at(FREE), close_all: at(CLOSE_ALL), place_server: at(PLACE_SERVER), lock, unlock });
    }
    crate::forget::track();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_servers_folder_is_found() {
        let bytes = |w: &[u64]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        // A server on its own, a folder of two, an empty folder.
        let list = [bytes(&[0, 0, 1, 0x100, 1, 0, 0, 0, 0]), bytes(&[1, 77, 2, 0x200, 2, 0, 0, 0, 0]), bytes(&[1, 78, 0, 8, 0, 0, 0, 0, 0])].concat();
        let servers = |at: u64, len: usize| Some(match (at, len) { (0x100, 8) => bytes(&[5]), (0x200, 16) => bytes(&[6, 7]), other => panic!("{other:x?}") });
        assert_eq!([5, 6, 7, 8].map(|s| folder_in(&list, s, servers)), [None, Some(77), Some(77), None]);
        assert_eq!(folder_in(&[], 5, servers), None);
    }

    #[test]
    fn only_another_server_counts() {
        let mut last = vec![];
        assert!(!another(&mut last, 1, true, 0), "starting in a DM");
        assert!(another(&mut last, 1, false, 5));
        assert!(!another(&mut last, 1, false, 5), "another channel of the same server");
        assert!(another(&mut last, 2, true, 5), "another window; starting in a server counts, as in Vencord");
        assert!(another(&mut last, 1, false, 0), "a DM");
        assert!(another(&mut last, 2, true, 5), "a new window at an old one's address");
        for m in 10..100 { another(&mut last, m, true, 1); }
        assert!(last.len() < 40);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [SET, PLACE, HOME, SESSION_END] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
