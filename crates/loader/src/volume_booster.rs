//! VolumeBooster: the volume sliders of people and streams go past Discord's 200%.
//! `vault/Research/VolumeBooster.md`.
//!
//! Discord's voice engine holds a person's volume at 2x, whatever it is asked for [V]. It has a
//! second gain for each person, "source gain", which it multiplies in and holds at 10x [V];
//! Discord's own voice session never lets that one go above 1. What is above 200% goes there.
//!
//! What Discord stores and syncs stays at its own limit, 200. The rest is Vinny's, on this Mac,
//! and counts only while Discord's own value still is that limit: a volume changed on another
//! device wins.
//!
//! D15: ids and volumes are never logged.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::cached_messages::cache_of;
use crate::emoji_facts::{Location, Lock, Locked, Unlock, LOCK, UNLOCK};
use crate::member_count::entries;

type Range = (u64, u64, u64);

/// `(&client, place, person, volume)`: stores, syncs and applies a volume. Both hooked.
const SET_USER: Range = (0xbaf4fd0, 0xbaf5454, 0x1eb0abba8fba83e5);
const SET_STREAM: Range = (0xbaf61e4, 0xbaf6670, 0x57fc42beab91bcec);
/// `(settings, person) -> volume`: the stored one, for the menus and for the voice sessions.
/// What Discord sends to its servers doesn't read them this way. Both hooked.
const OF_USER: Range = (0xe496870, 0xe4968c0, 0x5ad725ff9e34f81a);
const OF_STREAM: Range = (0xe496948, 0xe496990, 0x4d01648afdd85207);
/// `(volume) -> where that is on a slider`, 200 at most. Hooked.
const ON_SLIDER: Range = (0x926b7c0, 0x926b848, 0xb9a5a234e6628c56);
/// `(session, name, length, muted, volume) -> commands` for the engine. Hooked.
const AUDIO: Range = (0xcccae2c, 0xcccb078, 0xc7bc84f0fb06bc87);
/// `(kept, &slider) -> slider or none`: the menu's sliders of the last 32 people are kept, each
/// with the end it was made with. Without one the menu makes a new one in its place. Hooked.
const KEPT: Range = (0x3f13df8, 0x3f13f40, 0xc123b6e52a162f74);
/// `(session, name, length, gain) -> commands`: the source gain, kept for who joins later.
const SOURCE: Range = (0xcccb630, 0xcccb814, 0xbe601a962dc397ca);
/// `(&commands, &iterator)`: adds the iterator's, and frees it.
const EXTEND: Range = (0xcdb027c, 0xcdb0368, 0x65ad9d8a9022b40e);
/// `(&client, person)`: tells the voice sessions the volume that is stored now.
const APPLY_USER: Range = (0xbaf4034, 0xbaf42a0, 0x33eae968ab6a4b44);
const APPLY_STREAM: Range = (0xbaf4444, 0xbaf4548, 0x89e0df4f81df0c05);
/// Relied on: the two ways to the lookups; the slider's curve; the command from the client to the
/// session, and where the session takes it and the source gain; what it repeats for who joins;
/// and the slider in the menu, with how a new one takes the old one's place and what it does when
/// it moves.
const RELIED: [Range; 16] = [
    LOCK, UNLOCK,
    (0xb817fe8, 0xb818060, 0x6241fd89b3b262ca),
    (0xbaf4ed8, 0xbaf4fd0, 0xd9f7d36a2b1cace0),
    (0xe1fdda0, 0xe1fddac, 0x7e2d319514d97609),
    (0xe1ffbac, 0xe1ffbb8, 0x8af9b20d53f31939),
    (0x911a2e8, 0x911a360, 0xd7f896cf4d58771d),
    (0xb9e2a04, 0xb9e2a80, 0x4cbb63c0ea5af4fc),
    (0xade1c08, 0xade1c5c, 0x381d57e21945f994),
    (0xade1dbc, 0xade1e0c, 0x64a4953096ff7047),
    (0xccc9f98, 0xccca214, 0xc05d8b84ed1bbcac),
    (0xcd05278, 0xcd05330, 0x19abad359cb78c47),
    (0x3f29b00, 0x3f29ca4, 0xc681ba3dda512d30),
    (0x3f13f40, 0x3f13ffc, 0x37e035ae7c5e15f1),
    (0x3daced0, 0x3dacfd0, 0x5836f615a2adf2bc),
    (0x41c1da8, 0x41c1ea8, 0x45f3043c19b39dc4),
];
/// The code with a slider's 200, and where in it: the menu's; and on a stream, where it is
/// dragged, drawn, and moved by a step.
const CEILINGS: [(Range, u64); 4] = [
    ((0x416d3fc, 0x416d4a0, 0x561ac0ad0242d34f), 0x416d47c),
    ((0x3f3150c, 0x3f3162c, 0x4bc44457c13f1ecd), 0x3f315d0),
    ((0x3f31658, 0x3f31830, 0x424ea08e6ec70974), 0x3f31814),
    ((0x3f32f28, 0x3f330ec, 0xa0e715000898365d), 0x3f33074),
];

/// The largest volume Discord stores, and its sliders' end.
const DISCORDS: f32 = 200.0;
/// From here on a stored volume is that largest one: Discord's own slider ends at 199.53.
const AT_LIMIT: f32 = 199.9;
/// Vencord's multiplier goes to 5, but the engine's mixer holds everything at 10x: 433 on a slider.
const MOST_TENTHS: u32 = 20;

/// Back from a person's settings: whether an account is signed in (2: no), and which.
const SIGNED_IN: u64 = 0x2f88;
const ACCOUNT: u64 = 0x2f60;
/// The same, from the start of the cache.
const CACHE_SIGNED_IN: u64 = 0x3870;
const CACHE_ACCOUNT: u64 = 0x3898;

/// In a voice session: the source gains by name. An entry is a string and the gain.
const GAINS: u64 = 0x1408;
const GAIN_SIZE: u64 = 0x20;
const GAIN: u64 = 0x18;
/// A command for the engine: its kind, and a source gain's name and value.
const COMMAND: u64 = 0xb8;
const KIND: u64 = 0x8;
const SOURCE_GAIN: u64 = 0x8000_0000_0000_0013;
const VALUE: u64 = 0x28;

/// The sliders' end while the plugin is on, in tenths of Discord's; 0 while it is off.
static TENTHS: AtomicU32 = AtomicU32::new(0);
/// Whether [`install`] found everything it knows.
static KNOWN: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
/// The originals, in the order of [`HOOKS`].
static ORIGINALS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
/// The tenths the code of [`CEILINGS`] says now.
static WRITTEN: Mutex<u32> = Mutex::new(10);
static HERE: Location = Location::of(b"vinny/volume_booster.rs\0");

/// A volume above Discord's limit, as the engine takes it (100: as it is).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Boost { account: u64, person: u64, stream: bool, volume: f32 }

static BOOSTS: Mutex<Vec<Boost>> = Mutex::new(Vec::new());
/// Held from a look at [`BOOSTS`] to its end on the disk: an older one never lands on a newer.
static SAVING: Mutex<()> = Mutex::new(());

fn held<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// [`TENTHS`], once everything is in its place.
fn tenths_now() -> u32 { if KNOWN.load(Ordering::Relaxed) { TENTHS.load(Ordering::Relaxed) } else { 0 } }

/// The multiplier in the plugin's tweak, in tenths.
pub fn settings(id: &str) -> Option<u32> { id.strip_prefix("volume-booster-")?.parse().ok().filter(|t| (10..=MOST_TENTHS).contains(t)) }

/// Discord's curve above 100: 6 dB for each 100 on the slider.
fn volume_at(slider: f32) -> f32 { 100.0 * 10f32.powf((slider / 100.0 - 1.0) * 6.0 / 20.0) }
fn slider_at(volume: f32) -> f32 { ((volume / 100.0).log10() * 20.0 / 6.0 + 1.0) * 100.0 }
/// The end of the sliders.
fn end(tenths: u32) -> f32 { DISCORDS * tenths.max(10) as f32 / 10.0 }

/// `mov w8, #end`: every end has zeroes in its lower half.
fn ceiling(tenths: u32) -> u32 { 0x52a0_0008 | (end(tenths).to_bits() >> 16) << 5 }

/// What to store at Discord, and what is left to Vinny: nothing while the plugin is off, also from
/// a slider that is still open from before.
fn split(volume: f32, tenths: u32) -> (f32, Option<f32>) {
    if volume > DISCORDS { (DISCORDS, (tenths > 10).then(|| volume.min(volume_at(end(tenths))))) } else { (volume, None) }
}

fn note(list: &mut Vec<Boost>, account: u64, person: u64, stream: bool, volume: Option<f32>) -> bool {
    let at = list.iter().position(|b| (b.account, b.person, b.stream) == (account, person, stream));
    match (at, volume) {
        (Some(i), Some(v)) if list[i].volume == v => return false,
        (Some(i), Some(v)) => list[i].volume = v,
        (Some(i), None) => { list.swap_remove(i); }
        (None, Some(volume)) => list.push(Boost { account, person, stream, volume }),
        (None, None) => return false,
    }
    true
}

fn file() -> Option<PathBuf> {
    if cfg!(test) { return None; }
    Some(crate::data_dir()?.join("plugin-data/VolumeBooster.json"))
}

fn load() -> Vec<Boost> {
    let list: Vec<(u64, u64, bool, f32)> = file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    list.into_iter().map(|(account, person, stream, volume)| Boost { account, person, stream, volume }).filter(|b| b.volume.is_finite() && b.volume > DISCORDS).collect()
}

fn save() {
    let Some(path) = file() else { return };
    let _one = held(&SAVING);
    let list: Vec<_> = held(&BOOSTS).iter().map(|b| (b.account, b.person, b.stream, b.volume)).collect();
    let Ok(json) = serde_json::to_vec(&list) else { return };
    let new = path.with_extension("new");
    let done = path.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok())
        && std::fs::write(&new, json).is_ok() && std::fs::rename(&new, &path).is_ok();
    if !done { crate::log("volume booster: the volumes couldn't be saved"); }
}

/// The volume to use where Discord has `stored`; and whether a boost ended with a change made
/// elsewhere. The default is also what Discord says before it has loaded anything: that ends none.
fn boosted(list: &mut Vec<Boost>, account: u64, person: u64, stream: bool, stored: f32, tenths: u32) -> (f32, bool) {
    let Some(b) = list.iter().find(|b| (b.account, b.person, b.stream) == (account, person, stream)) else { return (stored, false) };
    if stored >= AT_LIMIT { return (if tenths > 10 { b.volume.min(volume_at(end(tenths))).max(stored) } else { stored }, false); }
    let default = if stream { 18.0 } else { 100.0 };
    (stored, stored != default && note(list, account, person, stream, None))
}

unsafe fn at<T: Copy>(at: u64) -> T { unsafe { (at as *const T).read_unaligned() } }
fn original(i: usize) -> u64 { ORIGINALS[i].load(Ordering::Relaxed) }
/// A function of Discord's that isn't hooked here.
unsafe fn f<F: Copy>(r: Range) -> F { unsafe { std::mem::transmute_copy(&(BASE.load(Ordering::Relaxed) + r.0)) } }

unsafe fn account_of(client: u64) -> Option<u64> { unsafe {
    let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache_of(client)?, &HERE);
    let cache = locked.cache();
    (at::<u64>(cache + CACHE_SIGNED_IN) != 2).then(|| at(cache + CACHE_ACCOUNT))
} }

type Set = unsafe extern "C-unwind" fn(u64, u64, u64, f32);
unsafe fn set_either(stream: bool, client: u64, place: u64, person: u64, volume: f32) { unsafe {
    // Noted first: Discord applies the volume before it comes back.
    let volume = catch_unwind(AssertUnwindSafe(|| {
        let (stored, more) = split(volume, tenths_now());
        if (more.is_some() || !held(&BOOSTS).is_empty()) && let Some(account) = account_of(client) {
            let changed = note(&mut held(&BOOSTS), account, person, stream, more);
            if changed { save(); }
        }
        stored
    })).unwrap_or(volume.min(DISCORDS));
    std::mem::transmute::<u64, Set>(original(stream as usize))(client, place, person, volume)
} }
unsafe extern "C-unwind" fn set_user(client: u64, place: u64, person: u64, volume: f32) { unsafe { set_either(false, client, place, person, volume) } }
unsafe extern "C-unwind" fn set_stream(client: u64, place: u64, person: u64, volume: f32) { unsafe { set_either(true, client, place, person, volume) } }

type Of = unsafe extern "C-unwind" fn(u64, u64) -> f32;
unsafe fn of_either(stream: bool, settings: u64, person: u64) -> f32 { unsafe {
    let stored = std::mem::transmute::<u64, Of>(original(2 + stream as usize))(settings, person);
    catch_unwind(AssertUnwindSafe(|| {
        let mut list = held(&BOOSTS);
        if list.is_empty() || at::<u64>(settings - SIGNED_IN) == 2 { return stored; }
        let (volume, ended) = boosted(&mut list, at(settings - ACCOUNT), person, stream, stored, tenths_now());
        drop(list);
        // This may be a frame being drawn, under Discord's lock: the disk waits.
        if ended { std::thread::spawn(save); }
        volume
    })).unwrap_or(stored)
} }
unsafe extern "C-unwind" fn of_user(settings: u64, person: u64) -> f32 { unsafe { of_either(false, settings, person) } }
unsafe extern "C-unwind" fn of_stream(settings: u64, person: u64) -> f32 { unsafe { of_either(true, settings, person) } }

unsafe extern "C-unwind" fn on_slider(volume: f32) -> f32 {
    let tenths = tenths_now();
    if tenths > 10 && volume > DISCORDS { return slider_at(volume).min(end(tenths)); }
    unsafe { std::mem::transmute::<u64, unsafe extern "C-unwind" fn(f32) -> f32>(original(4))(volume) }
}

/// What a slider in the menu is kept by: the person, whether it is their stream's, and the place.
type Slider = (u64, u8, u8);
/// The sliders made since their end last changed.
static FRESH: Mutex<Vec<Slider>> = Mutex::new(Vec::new());

/// Whether the kept slider has today's end. If not, the one made next has.
fn fresh(list: &mut Vec<Slider>, slider: Slider) -> bool {
    let known = list.contains(&slider);
    if !known { list.push(slider); }
    known
}

/// An `Option` of Discord's: none if its first number is 0.
#[repr(C)]
struct Kept([u32; 8]);
unsafe extern "C-unwind" fn kept(list: u64, slider: u64) -> Kept { unsafe {
    let known = catch_unwind(AssertUnwindSafe(|| fresh(&mut held(&FRESH), (at(slider), at(slider + 8), at(slider + 9))))).unwrap_or(true);
    if !known { return Kept([0; 8]); }
    std::mem::transmute::<u64, unsafe extern "C-unwind" fn(u64, u64) -> Kept>(original(6))(list, slider)
} }

/// Discord's list of commands, and the iterator that takes one apart.
#[repr(C)]
struct Commands { cap: u64, ptr: u64, len: u64 }
#[repr(C)]
struct Iter { buffer: u64, next: u64, cap: u64, end: u64 }
type Audio = unsafe extern "C-unwind" fn(u64, *const u8, usize, u64, f32) -> Commands;
type Source = unsafe extern "C-unwind" fn(u64, *const u8, usize, f32) -> Commands;

/// The source gain for a volume, on top of the 2x the engine makes of the volume itself.
fn source_gain(volume: f32) -> f32 { if volume > DISCORDS { (volume / DISCORDS).min(volume_at(end(MOST_TENTHS)) / DISCORDS) } else { 1.0 } }

/// The place of this person's source gain in a table of them.
unsafe fn gain_of(table: u64, name: &[u8]) -> Option<*mut f32> { unsafe {
    entries(table, GAIN_SIZE).map(|end| end - GAIN_SIZE)
        .find(|e| at::<u64>(e + 0x10) == name.len() as u64 && std::slice::from_raw_parts(at::<u64>(e + 0x8) as *const u8, name.len()) == name)
        .map(|e| (e + GAIN) as *mut f32)
} }

/// On the session's own thread, which alone changes its tables.
unsafe extern "C-unwind" fn audio(session: u64, name: *const u8, len: usize, muted: u64, volume: f32) -> Commands { unsafe {
    let mut out = std::mem::transmute::<u64, Audio>(original(5))(session, name, len, muted, volume);
    let gain = source_gain(volume);
    let who = || if len == 0 { &[] } else { std::slice::from_raw_parts(name, len) };
    // Discord's own gains are below 1 (sound with a direction); those it keeps.
    let wanted = catch_unwind(AssertUnwindSafe(|| match gain_of(session + GAINS, who()).map(|g| g.read()) {
        Some(now) if now < 1.0 => false,
        Some(now) => now != gain,
        None => gain > 1.0,
    })).unwrap_or(false);
    if !wanted { return out; }
    // Discord takes 1 and more for "none": it is told a half, and what it made of it is put right,
    // in its table for who joins later and in the command for who is there. At 1 it forgets it.
    let more = f::<Source>(SOURCE)(session, name, len, if gain > 1.0 { 0.5 } else { 1.0 });
    if gain > 1.0 {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Some(g) = gain_of(session + GAINS, who()) { g.write(gain); }
            for c in (0..more.len).map(|i| more.ptr + i * COMMAND) {
                if at::<u64>(c + KIND) == SOURCE_GAIN { ((c + VALUE) as *mut f32).write(gain); }
            }
        }));
    }
    if more.len != 0 {
        f::<unsafe extern "C-unwind" fn(*mut Commands, *mut Iter)>(EXTEND)(&mut out, &mut Iter { buffer: more.ptr, next: more.ptr, cap: more.cap, end: more.ptr + more.len * COMMAND });
    }
    out
} }

/// What is hooked, in the order of [`ORIGINALS`].
fn hooks() -> [(Range, usize); 7] {
    [(SET_USER, set_user as *const () as usize), (SET_STREAM, set_stream as *const () as usize), (OF_USER, of_user as *const () as usize),
     (OF_STREAM, of_stream as *const () as usize), (ON_SLIDER, on_slider as *const () as usize), (AUDIO, audio as *const () as usize),
     (KEPT, kept as *const () as usize)]
}

/// The plugin was switched on with this multiplier, in tenths, or off. A call that is on follows.
pub fn set(tenths: Option<u32>) {
    let tenths = tenths.unwrap_or(0);
    let before = TENTHS.swap(tenths, Ordering::Relaxed);
    if !KNOWN.load(Ordering::Relaxed) || before == tenths { return; }
    write_ceilings(tenths.max(10));
    // Only now: a slider made a moment ago may still have the old end.
    held(&FRESH).clear();
    let list = held(&BOOSTS).clone();
    for b in list {
        // Only through this account's own client; before Discord has one there is no call either.
        crate::forget::with_client(b.account, 0, |client| unsafe {
            if crate::gateway::account_of(crate::gateway::client_key(client as u64)) != Some(b.account) { return; }
            f::<unsafe extern "C-unwind" fn(*const u64, u64)>(if b.stream { APPLY_STREAM } else { APPLY_USER })(client, b.person);
        });
    }
}

fn write_ceilings(tenths: u32) {
    let mut now = held(&WRITTEN);
    if *now == tenths { return; }
    for (i, (_, at)) in CEILINGS.iter().enumerate() {
        let place = |at: u64| (BASE.load(Ordering::Relaxed) + at) as usize;
        if let Err(e) = unsafe { vinny_hook::inline::patch_word(place(*at), ceiling(*now), ceiling(tenths)) } {
            // Never guess around a changed instruction (D20): the sliders before it go back.
            for (_, at) in &CEILINGS[..i] { let _ = unsafe { vinny_hook::inline::patch_word(place(*at), ceiling(tenths), ceiling(*now)) }; }
            TENTHS.store(0, Ordering::Relaxed);
            KNOWN.store(false, Ordering::Relaxed);
            return crate::log(&format!("VolumeBooster: stopped at +{at:#x}: {e}"));
        }
    }
    *now = tenths;
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    let all = hooks().map(|h| h.0).into_iter().chain([SOURCE, EXTEND, APPLY_USER, APPLY_STREAM]).chain(RELIED).chain(CEILINGS.map(|c| c.0));
    for r in all {
        if crate::settings_menu::section_hash(m, r) != Some(r.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)); }
    }
    for (r, _) in hooks() { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    Ok(())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    // Also while the plugin is off: a volume that is changed then ends its boost.
    *held(&BOOSTS) = load();
    // Nothing of this runs before Discord starts, so the originals are known by then.
    for (i, (r, new)) in hooks().into_iter().enumerate() {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + r.0) as usize, new)? };
        ORIGINALS[i].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    KNOWN.store(true, Ordering::Relaxed);
    write_ceilings(TENTHS.load(Ordering::Relaxed).max(10));
    held(&FRESH).clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_discords() {
        for (slider, volume) in [(100.0, 100.0), (200.0, 199.526), (300.0, 398.107), (400.0, 794.328)] {
            assert!((volume_at(slider) - volume).abs() < 0.01, "{slider}");
            assert!((slider_at(volume) - slider).abs() < 0.01, "{slider}");
        }
        // The mixer's 10x is above the furthest slider, at Discord's own output volume of 100%.
        assert!(volume_at(end(MOST_TENTHS)) < 1000.0 && volume_at(end(25)) > 1000.0);
    }

    #[test]
    fn the_sliders_end_fits_the_instruction() {
        assert_eq!(ceiling(10), 0x52a8_6908);
        for tenths in [10, 15, 20] { assert_eq!(f32::from_bits((ceiling(tenths) >> 5 & 0xffff) << 16), end(tenths)); }
        assert_eq!((end(0), end(20)), (200.0, 400.0));
        assert_eq!(["volume-booster-15", "volume-booster-50", "volume-booster-0", "x"].map(settings), [Some(15), None, None, None]);
    }

    #[test]
    fn discord_never_stores_more_than_its_limit() {
        assert_eq!(split(150.0, 20), (150.0, None));
        assert_eq!(split(200.0, 20), (200.0, None));
        assert_eq!(split(794.0, 20), (200.0, Some(794.0)));
        assert_eq!((split(794.0, 0), split(794.0, 10)), ((200.0, None), (200.0, None)), "a slider from before the plugin went off");
        assert_eq!(split(794.0, 15), (200.0, Some(volume_at(300.0))));
        assert_eq!((source_gain(100.0), source_gain(200.0), source_gain(400.0)), (1.0, 1.0, 2.0));
        assert!(source_gain(1e9) < 3.98, "never more than the slider can ask for");
        assert_eq!(source_gain(f32::NAN), 1.0);
    }

    #[test]
    fn a_boost_counts_only_at_discords_limit() {
        let mut list = Vec::new();
        assert!(note(&mut list, 1, 7, false, Some(600.0)) && !note(&mut list, 1, 7, false, Some(600.0)));
        let mut of = |account, stream, stored, tenths| boosted(&mut list, account, 7, stream, stored, tenths);
        assert_eq!(of(1, false, 200.0, 20), (600.0, false));
        assert_eq!(of(2, false, 200.0, 20), (200.0, false), "another account");
        assert_eq!(of(1, true, 200.0, 20), (200.0, false), "their stream");
        assert_eq!(of(1, false, 200.0, 0), (200.0, false), "off");
        assert_eq!(of(1, false, 200.0, 10), (200.0, false));
        assert!((of(1, false, 200.0, 15).0 - 398.107).abs() < 0.01, "a smaller multiplier");
        assert_eq!(of(1, false, 100.0, 20), (100.0, false), "not loaded yet");
        assert_eq!(of(1, false, 200.0, 20), (600.0, false));
        assert_eq!(of(1, false, 150.0, 0), (150.0, true), "changed elsewhere");
        assert_eq!(of(1, false, 200.0, 20), (200.0, false), "and gone for good");
    }

    #[test]
    fn a_kept_slider_is_made_again_once_for_each_end() {
        let mut list = Vec::new();
        assert_eq!([(7, 0, 1), (7, 0, 1), (7, 1, 1), (7, 0, 2), (7, 1, 1)].map(|s| fresh(&mut list, s)), [false, true, false, false, true]);
        list.clear();
        assert!(!fresh(&mut list, (7, 0, 1)), "another end");
    }

    /// A table as Discord keeps it, with one person.
    #[test]
    fn a_gain_is_found_by_its_whole_name() {
        let name = b"123";
        #[repr(C, align(8))]
        struct Table { entries: [[u64; 4]; 4], control: [u8; 16] }
        let mut t = Table { entries: [[0; 4]; 4], control: [0xff; 16] };
        // Entry 1 is the second one back from the control bytes.
        t.entries[2] = [3, name.as_ptr() as u64, 3, 0.25f32.to_bits() as u64];
        t.control[1] = 0x11;
        let table = [t.control.as_ptr() as u64, 3, 2, 1];
        unsafe {
            let find = |n: &[u8]| gain_of(table.as_ptr() as u64, n).map(|g| g.read());
            assert_eq!((find(b"123"), find(b"124"), find(b"12")), (Some(0.25), None, None));
        }
    }

    /// `cargo test -p vinny-loader -- --ignored volume_booster`: the guards, and the sliders' ends.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        check(&m).unwrap();
        let word = |at: u64| u32::from_le_bytes(data[at as usize..at as usize + 4].try_into().unwrap());
        for (r, at) in CEILINGS { assert!((r.0..r.1).contains(&at) && word(at) == ceiling(10), "+{at:#x}"); }
        // The session's own limits, for which the detour is: 1.0 for a source gain, 200 for a volume.
        assert_eq!([0xcccb67cu64, 0xcccae74].map(word), [0x1e2e_1000, 0x52a8_6909]);
        // The command's kind and value, and the table.
        assert_eq!([0xcccb774u64, 0xcccb78c, 0xcccb6a8].map(word), [0xd280_0269, 0xbd00_2ac8, 0x5282_8119]);
    }
}
