//! USRBG: banners from the public USRBG list on profiles and voice tiles.
//! Research: `vault/Research/USRBG.md`.
//!
//! Stable 2.0.102170. A profile's banner is a hash in what [`profile_themes`](crate::profile_themes)
//! already hooks: the profile view, and the popout's own record while its banner is drawn. Vinny puts
//! a word of its own there, and [`ADDRESS`], which makes an address of a hash, answers with one on
//! this computer (`preview_message.rs`). When Discord asks for that picture, Vinny gets it from USRBG:
//! so nothing of Discord's goes there, and the server only sees which banner is wanted.
//!
//! On a voice tile without video the avatar ([`LEAF`]) goes in a box as large as the tile, with the
//! banner behind it.
//!
//! No id and no address is logged (D15).

use std::cell::Cell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use vinny::plugins::usrbg::{Banners, LIST};

use crate::message_row::{self as row, Range};
use crate::settings_page::Element;
use crate::ui;

/// `(cdn, user, hash, its length, &size) -> String` through x8: a banner's address.
const ADDRESS: Range = (0xd32dbf8, 0xd32dd30, 0x8958979f59cd64be);
/// `(.., &who, ..)`: a tile of a call. `who`: [`A_USER`], then the user; or a stream or an activity.
const TILE: Range = (0x436f0f0, 0x43748fc, 0x210bd42926493cb6);
const A_USER: u64 = 1 << 63;
/// `(user, server?, server, &colour, size, muted, focus, focus, &theme, app) -> element` through x8:
/// the avatar on a tile without video, a child of a centred box as large as the tile.
const LEAF: Range = (0x42f6ee4, 0x42f7224, 0x48c635436b509430);

/// What stands where a banner's hash would.
static MARK: &str = "vinny-usrbg";
const NONE: u64 = u64::MAX;

/// In the profile view: whose server's banner it is (0: the account's own), and its hash, an `Option<String>`.
const VIEW_SERVER: u64 = 0x20;
const VIEW_BANNER: u64 = 0x378;
/// In the popout: the account's hash `(address, length)`, 0 for none; the server's part (first word
/// 2: none) and its hash, an `Option<String>`.
const POPOUT_OWN: u64 = 0x920;
const POPOUT_PART: u64 = 0xb60;
const POPOUT_SERVERS: u64 = 0xbe8;

static ON: AtomicBool = AtomicBool::new(false);
static FIRST: AtomicBool = AtomicBool::new(false);
static VOICE: AtomicBool = AtomicBool::new(false);
/// The hook that turns [`MARK`] into an address is there.
static READY: AtomicBool = AtomicBool::new(false);
static LEAF_BEFORE: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct Known { list: Option<Banners>, asking: bool, addresses: Option<HashMap<u64, &'static str>> }
static KNOWN: Mutex<Known> = Mutex::new(Known { list: None, asking: false, addresses: None });

thread_local! {
    /// While [`ADDRESS`] runs for a [`MARK`]: where its answer goes, and whose it is.
    static ASKED: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    /// The popout whose record is changed, and what was there: own address, own length, server's first word.
    static CHANGED: Cell<Option<(u64, [u64; 3])>> = const { Cell::new(None) };
    /// Whose tile is being made.
    static ON_TILE: Cell<u64> = const { Cell::new(0) };
}

fn known() -> MutexGuard<'static, Known> { KNOWN.lock().unwrap_or_else(|e| e.into_inner()) }
fn again() { crate::window_refresh::soon(row::any_app().unwrap_or(0)); }

/// As Vencord, the list is asked for once each time the plugin starts.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on { return; }
    again();
    if !on || std::mem::replace(&mut known().asking, true) { return; }
    let asked = std::thread::Builder::new().name("vinny-usrbg".into()).spawn(|| {
        let list = catch_unwind(|| Banners::read(&String::from_utf8(get(LIST, 64 << 20)?).ok()?)).ok().flatten();
        crate::log(&match &list { Some(l) => format!("USRBG: {} banners known", l.len()), None => "USRBG: no list, so no banners".into() });
        let mut k = known();
        k.asking = false;
        if list.is_some() { k.list = list; }
        drop(k);
        again();
    });
    if asked.is_err() { known().asking = false; }
}
pub fn set_first(on: bool) { if FIRST.swap(on, Ordering::Relaxed) != on { again(); } }
pub fn set_voice(on: bool) { if VOICE.swap(on, Ordering::Relaxed) != on { again(); } }

/// From USRBG's server, with nothing but the address.
fn get(address: &str, most: u64) -> Option<Vec<u8>> {
    let agent = ureq::AgentBuilder::new().https_only(true).redirects(0).timeout(Duration::from_secs(60)).build();
    let answer = agent.get(address).call().ok().filter(|a| a.status() == 200)?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(answer.into_reader(), most + 1), &mut bytes).ok()?;
    (!bytes.is_empty() && bytes.len() as u64 <= most).then_some(bytes)
}

/// A user's banner, for the server on this computer. Not on Discord's threads.
pub(crate) fn picture(user: u64) -> Option<Vec<u8>> {
    let address = known().list.as_ref()?.address(user)?;
    get(&address, 32 << 20)
}

fn has(user: u64) -> bool { ON.load(Ordering::Relaxed) && known().list.as_ref().is_some_and(|l| l.has(user)) }

/// The address Discord gets for a user's banner; it lives as long as Discord.
fn address(user: u64) -> Option<&'static str> {
    let mut k = known();
    let all = k.addresses.get_or_insert_default();
    if let Some(a) = all.get(&user) { return Some(a); }
    let new: &'static str = Box::leak(crate::preview_message::serve_banner(user)?.into_boxed_str());
    all.insert(user, new);
    Some(new)
}

/// USRBG's banner is to be shown for `user`, who has one of Discord's (`there`) or not.
fn wins(user: u64, there: bool) -> bool {
    READY.load(Ordering::Relaxed) && (!there || FIRST.load(Ordering::Relaxed)) && has(user)
}

/// A profile view was made, and isn't "none".
///
/// # Safety
/// `view` is what [`profile_themes`](crate::profile_themes)'s view function wrote, on its thread.
pub(crate) unsafe fn in_view(view: u64, user: u64) { unsafe {
    let banner = (view + VIEW_BANNER) as *mut [u64; 3];
    let [room, at, _] = *banner;
    if !wins(user, room != NONE) { return; }
    let Some(mark) = crate::gateway::malloc_copy(MARK.as_bytes()) else { return };
    banner.write([MARK.len() as u64, mark, MARK.len() as u64]);
    ((view + VIEW_SERVER) as *mut u64).write(0);
    if room != NONE && room != 0 { crate::gateway::free_block(at); }
} }

/// The popout's banner is about to be drawn.
///
/// # Safety
/// `popout` is what its banner's function was given; [`popout_after`] follows on the same thread.
pub(crate) unsafe fn popout_before(popout: u64, user: u64) { unsafe {
    let word = |at: u64| (popout + at) as *mut u64;
    let servers = *word(POPOUT_PART) != 2;
    let was = [*word(POPOUT_OWN), *word(POPOUT_OWN + 8), if servers { *word(POPOUT_SERVERS) } else { NONE }];
    if !wins(user, was[0] != 0 || was[2] != NONE) { return; }
    // Discord copies the text while it draws, and gets its own back right after.
    word(POPOUT_OWN).write(MARK.as_ptr() as u64);
    word(POPOUT_OWN + 8).write(MARK.len() as u64);
    if servers { word(POPOUT_SERVERS).write(NONE); }
    CHANGED.set(Some((popout, was)));
} }

/// # Safety
/// As for [`popout_before`].
pub(crate) unsafe fn popout_after() { unsafe {
    let Some((popout, was)) = CHANGED.take() else { return };
    let word = |at: u64| (popout + at) as *mut u64;
    word(POPOUT_OWN).write(was[0]);
    word(POPOUT_OWN + 8).write(was[1]);
    if *word(POPOUT_PART) != 2 { word(POPOUT_SERVERS).write(was[2]); }
} }

/// Before [`ADDRESS`] (0) and [`TILE`] (1).
extern "C" fn before(which: u64, args: *const [u64; 9]) { unsafe {
    let args = &*args;
    if which == 1 {
        let who = args[1] as *const [u64; 2];
        return ON_TILE.set(if (*who)[0] == A_USER { (*who)[1] } else { 0 });
    }
    let ours = args[3] == MARK.len() as u64 && args[2] != 0 && std::slice::from_raw_parts(args[2] as *const u8, MARK.len()) == MARK.as_bytes();
    ASKED.set(if ours { (args[8], args[1]) } else { (0, 0) });
} }

extern "C" fn after(which: u64, _: *const [u64; 9]) { unsafe {
    if which == 1 { return ON_TILE.set(0); }
    let (out, user) = ASKED.replace((0, 0));
    if out == 0 { return; }
    let Some(new) = catch_unwind(|| address(user)).ok().flatten() else { return };
    let Some(copy) = crate::gateway::malloc_copy(new.as_bytes()) else { return };
    let [room, at, _] = std::ptr::replace(out as *mut [u64; 3], [new.len() as u64, copy, new.len() as u64]);
    if room != 0 && room != NONE { crate::gateway::free_block(at); }
} }

type Leaf = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> Element;

/// In place of [`LEAF`].
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn leaf(user: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, theme: u64, app: u64) -> Element { unsafe {
    let theirs: Leaf = std::mem::transmute(LEAF_BEFORE.load(Ordering::Relaxed) as usize);
    let avatar = theirs(user, a, b, c, d, e, f, g, theme, app);
    if ON_TILE.get() != user || !VOICE.load(Ordering::Relaxed) || !ui::enabled() { return avatar; }
    let Some(banner) = catch_unwind(AssertUnwindSafe(|| has(user).then(|| address(user)).flatten())).ok().flatten() else { return avatar };
    let mut tile = ui::div();
    ui::style(&mut tile).flex_row().center().justify_center().width_fraction(1.0).height_fraction(1.0);
    ui::add_background_picture(&mut tile, banner, 8.0, app);
    ui::add_element(&mut tile, avatar);
    ui::finish(tile)
} }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let known_code = |ranges: &[Range]| {
        for range in ranges {
            if crate::settings_menu::section_hash(m, *range) != Some(range.2) {
                return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
            }
            vinny_hook::points::hookable(m, m.text_base + range.0)?;
        }
        Ok(())
    };
    let at = |range: Range| (m.text_base + slide + range.0) as usize;
    known_code(&[ADDRESS])?;
    // SAFETY: checked above: function starts of at least 16 bytes, no argument on the stack.
    std::mem::forget(unsafe { vinny_hook::inline::around(at(ADDRESS), 0, before, after)? });
    READY.store(true, Ordering::Relaxed);
    known_code(&[TILE, LEAF]).map_err(|e| format!("not behind voice tiles: {e}"))?;
    // SAFETY: as above; `leaf` takes what LEAF takes, the two arguments on the stack too.
    unsafe {
        let hook = vinny_hook::inline::install(at(LEAF), leaf as *const () as usize)?;
        LEAF_BEFORE.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
        std::mem::forget(vinny_hook::inline::around(at(TILE), 1, before, after)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: it owns the switches.
    #[test]
    fn a_banner_is_marked_addressed_and_put_back() {
        known().list = Banners::read(r#"{"endpoint":"https://usrbg.is-hardly.online","bucket":"b","prefix":"","users":{"5":"t"}}"#);
        READY.store(true, Ordering::Relaxed);
        let view = |user: u64, there: bool| unsafe {
            let mut v = vec![7u64; 0x3e8 / 8];
            let banner = VIEW_BANNER as usize / 8;
            v[banner..banner + 3].copy_from_slice(&if there { [4, crate::gateway::malloc_copy(b"hash").unwrap(), 4] } else { [NONE, 0, 0] });
            in_view(v.as_mut_ptr() as u64, user);
            let [room, at, len] = v[banner..banner + 3].try_into().unwrap();
            let marked = room != NONE && std::slice::from_raw_parts(at as *const u8, len as usize) == MARK.as_bytes();
            assert_eq!(v[VIEW_SERVER as usize / 8] == 0, marked);
            marked
        };
        assert!(!view(5, false), "off");
        ON.store(true, Ordering::Relaxed);
        assert_eq!([view(5, false), view(5, true), view(6, false)], [true, false, false]);
        FIRST.store(true, Ordering::Relaxed);
        assert!(view(5, true));

        let mut popout = vec![3u64; 0x2640 / 8];
        let was = popout.clone();
        let at = popout.as_mut_ptr() as u64;
        unsafe { popout_before(at, 5) };
        assert_eq!((popout[POPOUT_OWN as usize / 8], popout[POPOUT_SERVERS as usize / 8]), (MARK.as_ptr() as u64, NONE));
        unsafe { popout_after() };
        assert_eq!(popout, was);
        // No server part: what is where its hash would be isn't touched.
        popout[POPOUT_PART as usize / 8] = 2;
        let was = popout.clone();
        unsafe { popout_before(at, 5) };
        assert_eq!(popout[POPOUT_SERVERS as usize / 8], 3);
        unsafe { popout_after() };
        assert_eq!(popout, was);

        let made = |hash: &str| unsafe {
            let mut out = [3, crate::gateway::malloc_copy(b"old").unwrap(), 3];
            before(0, &[0, 5, hash.as_ptr() as u64, hash.len() as u64, 0, 0, 0, 0, out.as_mut_ptr() as u64]);
            after(0, std::ptr::null());
            String::from_utf8_lossy(std::slice::from_raw_parts(out[1] as *const u8, out[2] as usize)).into_owned()
        };
        assert_eq!((made("abcdefghijk"), made("short")), ("old".into(), "old".into()));
        let address = made(MARK);
        assert!(address.starts_with("http://127.0.0.1:") && address == made(MARK), "one address for each user");
        for s in [&ON, &FIRST, &READY] { s.store(false, Ordering::Relaxed); }
    }

    /// `cargo test -p vinny-loader -- --ignored usrbg::`
    #[test]
    #[ignore = "reads the frozen Discord.app"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [ADDRESS, TILE, LEAF] {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
            vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap();
        }
    }
}
