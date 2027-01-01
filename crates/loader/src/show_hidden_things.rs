//! ShowHiddenThings (Vencord's `showHiddenThings`): things Discord shows only to
//! moderators. `vault/Research/ShowHiddenThings.md`.
//!
//! Three answers of Discord's change, each only for the views in question; the
//! account's permissions stay as they are, so no moderator action is offered:
//! whether a message's author has the timeout icon, whether a server's tooltip says
//! that its invites are paused, and whether Mod View may be offered and opened.
//!
//! Mod View asks for the server's audit log without looking at the permission for it.
//! Where only this plugin opened it and the account may not read the log, the request
//! isn't made: Mod View gets an empty log.
//!
//! All of the hooked functions are called with Discord's cache locked: no lock of
//! Discord's is taken here.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::message_row::{self as row, f, Range};

/// `(cache, server, user) -> (bool, until)`: timed out, and you may time them out.
const TIMEOUT: Range = (0xe16b468, 0xe16b4e0, 0x83c0a3c43cd35c7e);
/// `(cache, server, user, now) -> (bool, until)`: timed out.
const TIMED_OUT: Range = (0xe1a4600, 0xe1a4654, 0xdf7f5ee5d7c02f17);
const TIMEOUT_RELIED: [Range; 2] = [(0x67536d0, 0x6754888, 0x45973d28394ea071), (0x677574c, 0x6775844, 0xe7dd5e456f78c440)]; // its two callers

/// `(cache, &server, context) -> bool`: invites are paused, and you may manage the server;
/// the server list's own question.
const PAUSED: Range = (0xa91d868, 0xa91d998, 0x50c60a4d72c6adeb);
/// `(features, their count, incidents, now) -> bool`: invites are paused.
const IS_PAUSED: Range = (0xe5b5194, 0xe5b51fc, 0x6897d9f48f3a6e4e);
/// `(context, when)`: this answer is asked for again at that time. PAUSED does it itself for
/// the end of a pause.
const ASK_AGAIN: Range = (0xe214cd8, 0xe214d18, 0x409c50d497eedc71);
const PAUSED_RELIED: [Range; 3] = [
    (0xde99a18, 0xde99bc0, 0xf8d68948399a8a56), // the permission, and the server's record
    (0x1bd05b0, 0x1bd062c, 0xabbdfbbfe01f083d), (0x1bd8440, 0x1bd84bc, 0x515ce2846c2c57f8), // its two callers
];
/// In the context: the time now, in ms.
const NOW: u64 = 0x250;
/// The server list keeps each answer until something about the server changes, so it wouldn't
/// notice the switch. A paused server you can't manage is therefore asked about once a second.
const RECHECK: u64 = 1000;
/// The servers in Discord's cache, a hashbrown table; each entry (its first word is
/// the server's id) lies before the control bytes. PAUSED reads it the same way.
const SERVERS: u64 = 0xbde8;
const SERVER_COUNT: u64 = 0xbe00;
const SERVER: u64 = 0x3c8;
/// From an entry's end.
const FEATURES: u64 = 0x328;
const FEATURE_COUNT: u64 = 0x320;
const INCIDENTS: u64 = 0x200;

/// `(cache, server) -> bool`: you have one of the moderator permissions.
const MODERATOR: Range = (0xa8f6ec4, 0xa8f6eec, 0xffd9e9ac91be978d);
/// Where the views in question ask it, by the address it returns to: the entry in a
/// user's menu, the one in a profile's menu, opening the panel (two), drawing it. Its
/// other callers (the Members page, the raid notice, server settings) keep the answer.
const VIEWS: [u64; 5] = [0x73d24a0, 0xcf6cb4, 0x3c30fd4, 0x3bb8bd4, 0x7028f80];
const VIEWS_RELIED: [Range; 6] = [
    (0x73d244c, 0x73d2768, 0x20578ac5585193ab), (0xcf268c, 0xcf953c, 0xc9cb08ebc1abf8f9), (0x3c30f74, 0x3c3105c, 0x2574c49fbab01b12), (0x3bb8b34, 0x3bb9260, 0x038eaeb76b70b5c2), (0x7028ee4, 0x70290b4, 0x4f19312ae0b76b8d),
    (0x7c15618, 0x7c1561c, 0xabbc35bd7616b433), // the jump the profile's menu goes through
];
/// `(cache, server) -> permissions`: your own.
const PERMISSIONS: Range = (0xe1aa088, 0xe1aa0e8, 0x0eef4dd2f70660c2);
const VIEW_AUDIT_LOG: u64 = 1 << 7;
/// `(http, server, &query) -> boxed future`: a page of the audit log.
const AUDIT_LOG: Range = (0xcfcfe9c, 0xcfd016c, 0xc668c814e1fd9edb);
const AUDIT_RELIED: [Range; 3] = [
    (0x35b1e60, 0x35b2208, 0x6ca127c64e6fecb5), // Mod View's, waiting for that future: what an answer looks like
    (0x3581858, 0x3581924, 0xe2f1ec20775eedb0), // frees the answer: eight lists
    (0x43c5368, 0x43c5378, 0xf23895fe67017236), // polls it
];

static TIMEOUTS_ON: AtomicBool = AtomicBool::new(false);
static PAUSED_ON: AtomicBool = AtomicBool::new(false);
static MOD_VIEW_ON: AtomicBool = AtomicBool::new(false);

fn set(which: &AtomicBool, on: bool) {
    if which.swap(on, Ordering::Relaxed) == on { return; }
    if let Some(app) = row::any_app() { crate::window_refresh::soon(app); }
}
pub fn set_timeouts(on: bool) { set(&TIMEOUTS_ON, on); }
pub fn set_paused(on: bool) { set(&PAUSED_ON, on); }
pub fn set_mod_view(on: bool) {
    set(&MOD_VIEW_ON, on);
    if !on { only_here(HashMap::clear); }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pair { first: u64, second: u64 }

static TIMEOUT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
type Timeout = unsafe extern "C-unwind" fn(u64, u64, u64) -> Pair;

unsafe extern "C-unwind" fn timeout(cache: u64, server: u64, user: u64) -> Pair {
    let real = std::mem::transmute::<usize, Timeout>(TIMEOUT_ORIGINAL.load(Ordering::Relaxed))(cache, server, user);
    if real.first & 1 != 0 || !TIMEOUTS_ON.load(Ordering::Relaxed) { return real; }
    f::<unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Pair>(TIMED_OUT)(cache, server, user, crate::name_facts::now_ms())
}

/// The end of the server's entry in the cache. The cache is locked by the caller.
unsafe fn server_end(cache: u64, server: u64) -> Option<u64> {
    let control = ((cache + SERVERS) as *const u64).read();
    let mut left = ((cache + SERVER_COUNT) as *const u64).read();
    let mut slot = 0;
    while left > 0 {
        // A used slot's control byte has its top bit clear.
        if ((control + slot) as *const u8).read() < 0x80 {
            let end = control - slot * SERVER;
            if ((end - SERVER) as *const u64).read() == server { return Some(end); }
            left -= 1;
        }
        slot += 1;
    }
    None
}

static PAUSED_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
type Paused = unsafe extern "C-unwind" fn(u64, *const u64, u64) -> bool;

unsafe extern "C-unwind" fn paused(cache: u64, server: *const u64, context: u64) -> bool {
    if std::mem::transmute::<usize, Paused>(PAUSED_ORIGINAL.load(Ordering::Relaxed))(cache, server, context) { return true; }
    let now = ((context + NOW) as *const u64).read();
    let Some(end) = server_end(cache, *server) else { return false };
    let at = |back: u64| ((end - back) as *const u64).read();
    if !f::<unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> bool>(IS_PAUSED)(at(FEATURES), at(FEATURE_COUNT), at(INCIDENTS), now) { return false; }
    // On or off: the answer has to follow the switch both ways.
    f::<unsafe extern "C-unwind" fn(u64, u64)>(ASK_AGAIN)(context, now + RECHECK);
    PAUSED_ON.load(Ordering::Relaxed)
}

/// Discord's image in memory.
static BASE: AtomicU64 = AtomicU64::new(0);
thread_local! { static ASKED: Cell<(u64, u64)> = const { Cell::new((0, 0)) }; }
/// An account (none: not known) and a server.
type Place = (Option<u64>, u64);
/// Where Mod View is there only because of this plugin; whether you may read the audit log there.
static ONLY_HERE: Mutex<Option<HashMap<Place, bool>>> = Mutex::new(None);
fn only_here<R>(with: impl FnOnce(&mut HashMap<Place, bool>) -> R) -> R {
    with(ONLY_HERE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

fn is_view(returns_to: u64, base: u64) -> bool { VIEWS.contains(&returns_to.wrapping_sub(base)) }

extern "C" fn before(_: u64, regs: *const [u64; 9]) {
    let regs = unsafe { &*regs };
    ASKED.set((regs[0], regs[1]));
}

extern "C" fn after(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        if !MOD_VIEW_ON.load(Ordering::Relaxed) { return; }
        let (cache, server) = ASKED.get();
        let place = (crate::gateway::screen_account(), server);
        let result = regs as *mut u64;
        // Whoever asks: you may have become a moderator with no menu open.
        if *result & 1 != 0 {
            only_here(|s| s.remove(&place));
            return;
        }
        if !is_view(*(regs as *const u64).sub(1), BASE.load(Ordering::Relaxed)) { return; }
        let permissions = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(PERMISSIONS)(cache, server);
        only_here(|s| s.insert(place, permissions & VIEW_AUDIT_LOG != 0));
        *result = 1;
    }));
}

/// An empty list of Discord's: capacity, pointer (none: its alignment), length.
const EMPTY: [u64; 3] = [0, 8, 0];
/// An answer without entries, as Discord itself makes one when it starts the log anew.
#[repr(C)]
struct Log([[u64; 3]; 8]);

unsafe extern "C" fn no_drop(_: *mut u8) {}
unsafe extern "C" fn empty_log(_: *mut u8, _: *mut u8) -> Log { Log([EMPTY; 8]) }
/// A future's table: drop, size, alignment, poll. With size 0 nothing is freed.
#[repr(C)]
struct Future {
    drop: unsafe extern "C" fn(*mut u8),
    size: usize,
    align: usize,
    poll: unsafe extern "C" fn(*mut u8, *mut u8) -> Log,
}
static NOTHING: Future = Future { drop: no_drop, size: 0, align: 1, poll: empty_log };

static AUDIT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
type Audit = unsafe extern "C-unwind" fn(u64, u64, u64) -> Pair;

/// Whether Discord's servers would refuse this account that audit log.
fn held_back(place: Place) -> bool { only_here(|s| s.get(&place) == Some(&false)) }

unsafe extern "C-unwind" fn audit_log(http: u64, server: u64, query: u64) -> Pair {
    if catch_unwind(|| held_back((if cfg!(test) { None } else { crate::gateway::screen_account() }, server))).unwrap_or(false) {
        return Pair { first: 1, second: &raw const NOTHING as u64 };
    }
    std::mem::transmute::<usize, Audit>(AUDIT_ORIGINAL.load(Ordering::Relaxed))(http, server, query)
}

type MachO<'a> = vinny_hook::macho::MachO<'a>;

unsafe fn replace(m: &MachO, slide: u64, at: Range, with: usize, original: &AtomicUsize) -> Result<(), String> {
    let hook = vinny_hook::inline::install((m.text_base + slide + at.0) as usize, with)?;
    original.store(hook.original as usize, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

fn check(m: &MachO, slide: u64, hooked: &[Range], relied: &[Range]) -> Result<(), String> {
    row::prepare(m, slide, hooked)?;
    row::prepare(m, slide, relied)?;
    hooked.iter().try_for_each(|at| vinny_hook::points::hookable(m, m.text_base + at.0).map(|_| ()))
}

pub fn install_timeouts(m: &MachO, slide: u64) -> Result<(), String> {
    check(m, slide, &[TIMEOUT], &[TIMED_OUT])?;
    row::prepare(m, slide, &TIMEOUT_RELIED)?;
    unsafe { replace(m, slide, TIMEOUT, timeout as *const () as usize, &TIMEOUT_ORIGINAL) }
}

pub fn install_paused(m: &MachO, slide: u64) -> Result<(), String> {
    check(m, slide, &[PAUSED], &[IS_PAUSED, ASK_AGAIN])?;
    row::prepare(m, slide, &PAUSED_RELIED)?;
    unsafe { replace(m, slide, PAUSED, paused as *const () as usize, &PAUSED_ORIGINAL) }
}

/// The audit log first: Mod View is opened up only if the request can be held back.
pub fn install_mod_view(m: &MachO, slide: u64) -> Result<(), String> {
    check(m, slide, &[MODERATOR, AUDIT_LOG], &VIEWS_RELIED)?;
    row::prepare(m, slide, &AUDIT_RELIED)?;
    row::prepare(m, slide, &[PERMISSIONS])?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    unsafe {
        replace(m, slide, AUDIT_LOG, audit_log as *const () as usize, &AUDIT_ORIGINAL)?;
        std::mem::forget(vinny_hook::inline::around((m.text_base + slide + MODERATOR.0) as usize, 0, before, after)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_views_in_question_get_another_answer() {
        const HERE: u64 = 0x1_0480_0000;
        assert!(VIEWS.iter().all(|at| is_view(HERE + at, HERE)));
        // The Members page in the channel list, and a caller below the image.
        assert!(!is_view(HERE + 0x6e62844, HERE) && !is_view(0x1000, HERE));
        // Each lies in a function whose code is checked.
        assert!(VIEWS.iter().all(|at| VIEWS_RELIED.iter().any(|r| (r.0..r.1).contains(at))));
    }

    #[test]
    fn a_server_is_found_by_its_id() {
        // Slots 0 and 2 are used, 1 is empty; entries lie before the control bytes.
        let words = SERVER as usize / 8;
        let mut table = vec![0u64; 4 * words + 1];
        let control = 4 * words;
        table[control] = u64::from_le_bytes([0x11, 0xff, 0x22, 0xff, 0xff, 0xff, 0xff, 0xff]);
        table[control - words] = 70;
        table[control - 3 * words] = 90;
        let mut cache = vec![0u64; 0xc000 / 8];
        let at = table.as_ptr() as u64 + control as u64 * 8;
        cache[SERVERS as usize / 8] = at;
        cache[SERVER_COUNT as usize / 8] = 2;
        let find = |id| unsafe { server_end(cache.as_ptr() as u64, id) };
        assert_eq!((find(70), find(90), find(80)), (Some(at), Some(at - 2 * SERVER), None));
    }

    #[test]
    fn the_audit_log_is_not_asked_for_without_the_permission() {
        unsafe extern "C-unwind" fn discords(_: u64, _: u64, _: u64) -> Pair { Pair { first: 5, second: 6 } }
        AUDIT_ORIGINAL.store(discords as *const () as usize, Ordering::Relaxed);
        only_here(|s| { s.insert((None, 11), false); s.insert((None, 12), true); s.insert((Some(1), 13), false); });
        let ask = |server| unsafe { audit_log(0, server, 0) };
        let asked = Pair { first: 5, second: 6 };
        // 13: Mod View is there without the plugin in this account, not in the other.
        assert_eq!((ask(12), ask(13)), (asked, asked));
        let held = ask(11);
        assert_eq!(held.second, &raw const NOTHING as u64);
        let table = unsafe { &*(held.second as *const Future) };
        assert_eq!((table.size, size_of::<Log>()), (0, 0xc0));
        assert_eq!(unsafe { (table.poll)(1 as *mut u8, std::ptr::null_mut()) }.0, [EMPTY; 8]);
        assert!(held_back((Some(1), 13)) && !held_back((Some(2), 13)));
        // Switched off, every request goes out again.
        set_mod_view(false);
        assert_eq!(ask(11), asked);
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let data = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        let hooked = [TIMEOUT, PAUSED, MODERATOR, AUDIT_LOG];
        let wrong: Vec<_> = hooked.into_iter().chain([TIMED_OUT, IS_PAUSED, ASK_AGAIN, PERMISSIONS]).chain(TIMEOUT_RELIED).chain(PAUSED_RELIED).chain(VIEWS_RELIED).chain(AUDIT_RELIED)
            .filter_map(|r| { let now = crate::settings_menu::section_hash(&m, r); (now != Some(r.2)).then(|| format!("({:#x}, {:#x}, {:#018x})", r.0, r.1, now.unwrap_or(0))) }).collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        for at in hooked { vinny_hook::points::hookable(&m, m.text_base + at.0).unwrap(); }
    }
}
