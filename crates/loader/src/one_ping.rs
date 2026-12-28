//! One sound and notification per unread DM (Vencord's OnePingPerDM).
//!
//! Research: `vault/Research/OnePingPerDM.md`. `+0xe179a00` is what decides,
//! for a message already in the cache, whether it gets a sound and a desktop
//! notification [V]. Its one caller is the message alert. Where Vencord would
//! say no, its answer is made the one it gives itself for "nothing".

use std::mem::MaybeUninit;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `(cache, &Message, .., ..) -> Decision` (x8). Hooked.
const DECIDE: Range = (0xe179a00, 0xe179c0c, 0xfcc091b842639394);
/// Called: `(cache, channel record, now, 0) -> how many mentions` are unread in a channel; in a
/// DM every message is one. 0 if it is muted. `now` is only read for a server's channel.
const COUNT: Range = (0xe0fdd00, 0xe0fdfe8, 0x6934a9143638f05f);
const GUARDS: [Range; 3] = [DECIDE, COUNT, crate::emoji_facts::CHANNEL];

/// In a message: its channel, the people it mentions (pointer, then count, each
/// [`MENTION`] bytes with the id at [`MENTION_ID`]), and "@everyone or @here".
const MESSAGE_CHANNEL: u64 = 0x1f0;
const MENTIONS: u64 = 0x78;
const MENTION: u64 = 0x90;
const MENTION_ID: u64 = 0x28;
const EVERYONE: u64 = 0x2a9;
/// In the cache: whether someone is signed in (2: nobody), and their id.
const SIGNED_IN: u64 = 0x3870;
const MY_ID: u64 = 0x3898;
/// A channel's type, in its record.
const CHANNEL_TYPE: u64 = 0xbc;
const DM: u16 = 1;
const GROUP_DM: u16 = 3;

static USER_DMS: AtomicBool = AtomicBool::new(false);
static GROUP_DMS: AtomicBool = AtomicBool::new(false);
static ALLOW_MENTIONS: AtomicBool = AtomicBool::new(false);
static ALLOW_EVERYONE: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static CHANNEL_OF: AtomicU64 = AtomicU64::new(0);
static COUNT_AT: AtomicU64 = AtomicU64::new(0);

pub fn set_user_dms(on: bool) { USER_DMS.store(on, Ordering::Relaxed) }
pub fn set_group_dms(on: bool) { GROUP_DMS.store(on, Ordering::Relaxed) }
pub fn set_mentions(on: bool) { ALLOW_MENTIONS.store(on, Ordering::Relaxed) }
pub fn set_everyone(on: bool) { ALLOW_EVERYONE.store(on, Ordering::Relaxed) }

#[derive(Clone, Copy, Default)]
struct Wanted { user_dms: bool, group_dms: bool, mentions: bool, everyone: bool }

/// Vencord's `isPrivateChannelRead`, turned round. `unread` counts this
/// message, so the first one after reading is 1 (0 where you're looking at it).
fn silent(wanted: Wanted, kind: u16, mentions_me: bool, everyone: bool, unread: u32) -> bool {
    ((kind == DM && wanted.user_dms) || (kind == GROUP_DM && wanted.group_dms))
        && !(wanted.mentions && mentions_me)
        && !(wanted.everyone && everyone)
        && unread > 1
}

/// # Safety
/// `cache` and `message` are what [`DECIDE`] was just given.
unsafe fn quiet(cache: u64, message: u64) -> bool {
    let wanted = Wanted {
        user_dms: USER_DMS.load(Ordering::Relaxed), group_dms: GROUP_DMS.load(Ordering::Relaxed),
        mentions: ALLOW_MENTIONS.load(Ordering::Relaxed), everyone: ALLOW_EVERYONE.load(Ordering::Relaxed),
    };
    if !wanted.user_dms && !wanted.group_dms { return false; }
    unsafe {
        let word = |at: u64| (at as *const u64).read();
        let channel = word(message + MESSAGE_CHANNEL);
        let channel_of: unsafe extern "C-unwind" fn(u64, *const u64) -> u64 = std::mem::transmute(CHANNEL_OF.load(Ordering::Relaxed) as usize);
        let record = channel_of(cache + crate::emoji_facts::CHANNELS, &channel);
        if record == 0 { return false; }
        let kind = ((record + CHANNEL_TYPE) as *const u16).read();
        if kind != DM && kind != GROUP_DM { return false; }
        let mentions_me = word(cache + SIGNED_IN) != 2 && {
            let (list, count) = (word(message + MENTIONS), word(message + MENTIONS + 8));
            let me = word(cache + MY_ID);
            (0..count.min(1000)).any(|i| word(list + i * MENTION + MENTION_ID) == me)
        };
        let everyone = ((message + EVERYONE) as *const u8).read() & 1 != 0;
        let count: unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u32 = std::mem::transmute(COUNT_AT.load(Ordering::Relaxed) as usize);
        silent(wanted, kind, mentions_me, everyone, count(cache, record, 0, 0))
    }
}

type Decision = MaybeUninit<[u32; 5]>;
type Decide = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Decision;

unsafe extern "C-unwind" fn decide(cache: u64, message: u64, c: u64, d: u64) -> Decision {
    let original: Decide = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire) as usize) };
    let mut out = unsafe { original(cache, message, c, d) };
    if catch_unwind(AssertUnwindSafe(|| unsafe { quiet(cache, message) })).unwrap_or(false) {
        // What `DECIDE` itself writes for a message that gets neither.
        let words = out.as_mut_ptr() as *mut u32;
        unsafe {
            words.write(0);
            words.add(1).write(0);
            words.add(4).write(0);
        }
    }
    out
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match GUARDS.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => vinny_hook::points::hookable(m, m.text_base + DECIDE.0),
    }
}

/// Runs before Discord's main, like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let at = |range: Range| m.text_base + slide + range.0;
    CHANNEL_OF.store(at(crate::emoji_facts::CHANNEL), Ordering::Relaxed);
    COUNT_AT.store(at(COUNT), Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install(at(DECIDE) as usize, decide as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Release);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_unread_of_a_dm_is_heard() {
        let both = Wanted { user_dms: true, group_dms: true, mentions: false, everyone: false };
        assert!(!silent(both, DM, false, false, 0) && !silent(both, DM, false, false, 1));
        assert!(silent(both, DM, false, false, 2) && silent(both, GROUP_DM, true, true, 2));
        assert!(!silent(both, 0, false, false, 9), "a server's channel");
        let users = Wanted { group_dms: false, ..both };
        assert!(silent(users, DM, false, false, 2) && !silent(users, GROUP_DM, false, false, 2));
        let allowing = Wanted { mentions: true, everyone: true, ..both };
        assert!(!silent(allowing, DM, true, false, 2) && !silent(allowing, GROUP_DM, false, true, 2));
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        check(&m).unwrap();
    }
}
