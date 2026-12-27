//! VoiceChatDoubleClick: a voice or stage channel's row in the channel list joins only on the
//! second click within 500 ms (Vencord's VoiceChatDoubleClick).
//!
//! Research: `vault/Research/VoiceChatDoubleClick.md`.
//!
//! Stable 2.0.102170 [V]: `+0x6fba8dc(workspace, channel, flag, window, cx)` is the row's click
//! and nothing else's. It alone opens a channel with "connect" on, so every other way into a
//! call ("Join" buttons, jumps, links, search) is left as it is. It also is what shows the
//! channel, so a first click that doesn't reach it does nothing at all.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vinny_hook::inline::safe_read;

use crate::emoji_facts::{ChannelOf, Location, Lock, Locked, Unlock, CHANNEL, CHANNELS, LOCK, UNLOCK};

type Range = (u64, u64, u64);

/// Hooked.
const CLICK: Range = (0x6fba8dc, 0x6fba90c, 0x4988dd237b7d570f);
/// `(cx) -> session`, `(session) -> &client`, `(&client, channel) -> bool`: you are in it.
const SESSION: Range = (0x7069110, 0x706919c, 0xfdfbb45cb9c32cd7);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
const CONNECTED: Range = (0xbd9eb74, 0xbd9ed04, 0x882a73b3b38968b4);
/// Relied on: the row's handler that calls the click, and the opener the click is for.
const ROW: Range = (0x2beed04, 0x2beed70, 0x61ca91fbdafc82e9);
const OPEN: Range = (0x6fb9d48, 0x6fba07c, 0xcb9a22a22a983448);
const GUARDS: [Range; 9] = [CLICK, SESSION, CLIENT_REF, CONNECTED, ROW, OPEN, LOCK, UNLOCK, CHANNEL];

const CLIENT_CACHE: u64 = 0x7d8;
/// In a channel's record.
const KIND: u64 = 0xbc;
const WITHIN: Duration = Duration::from_millis(500);

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where Discord's code is loaded (`text_base + slide`).
static BASE: AtomicU64 = AtomicU64::new(0);
static HERE: Location = Location::of(b"vinny/vc_double_click.rs\0");

thread_local! {
    /// The first click on each channel still waiting for its second.
    static FIRST: RefCell<HashMap<u64, Instant>> = RefCell::default();
}

type Click = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64);

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

/// Whether this click, on a voice channel you aren't in, is the second in time.
fn second(first: &mut HashMap<u64, Instant>, channel: u64, now: Instant) -> bool {
    first.retain(|_, at| now.duration_since(*at) <= WITHIN);
    let second = first.remove(&channel).is_some();
    if !second { first.insert(channel, now); }
    second
}

unsafe fn f<F: Copy>(at: Range) -> F {
    let at = (BASE.load(Ordering::Relaxed) + at.0) as usize;
    unsafe { std::mem::transmute_copy(&at) }
}

fn read(at: u64, len: usize) -> Option<u64> {
    let mut word = [0; 8];
    word[..len].copy_from_slice(&safe_read(at, len)?);
    Some(u64::from_le_bytes(word))
}

/// A voice or stage channel the user isn't connected to. Anything unreadable is `false`:
/// Discord's own click then.
unsafe fn waits(channel: u64, cx: u64) -> bool { unsafe {
    let session = f::<unsafe extern "C-unwind" fn(u64) -> u64>(SESSION)(cx);
    let client = f::<unsafe extern "C-unwind" fn(u64) -> u64>(CLIENT_REF)(session);
    let Some(cache) = read(client, 8).filter(|c| *c != 0).and_then(|c| read(c + CLIENT_CACHE, 8)).filter(|c| *c != 0) else { return false };
    let kind = {
        let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
        let record = f::<ChannelOf>(CHANNEL)(locked.cache() + CHANNELS, &channel);
        if record == 0 { None } else { read(record + KIND, 2) }
    };
    matches!(kind, Some(2 | 13)) && f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(CONNECTED)(client, channel) & 1 == 0
} }

unsafe extern "C-unwind" fn click(workspace: u64, channel: u64, flag: u64, window: u64, cx: u64) {
    if ON.load(Ordering::Relaxed) && unsafe { waits(channel, cx) }
        && !FIRST.with_borrow_mut(|first| second(first, channel, Instant::now())) { return; }
    let original: Click = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(workspace, channel, flag, window, cx) }
}

/// Runs before Discord's main, like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + CLICK.0)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + CLICK.0) as usize, click as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_click_in_time_joins_counted_per_channel() {
        let (mut first, start) = (HashMap::new(), Instant::now());
        let mut at = |channel, ms| second(&mut first, channel, start + Duration::from_millis(ms));
        assert!(!at(1, 0));
        assert!(!at(2, 100), "another channel counts for itself");
        assert!(at(1, 500));
        assert!(!at(1, 600), "a third starts again");
        assert!(!at(2, 700), "too late, and so a first one");
        assert!(at(2, 900));
    }

    #[test]
    fn off_every_click_is_discords() {
        static SEEN: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C-unwind" fn discords(a: u64, b: u64, c: u64, d: u64, e: u64) { SEEN.store(a + 10 * b + 100 * c + 1000 * d + 10000 * e, Ordering::Relaxed); }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        unsafe { click(1, 2, 3, 4, 5) };
        assert_eq!(SEEN.load(Ordering::Relaxed), 54321);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + CLICK.0).unwrap();
    }
}
