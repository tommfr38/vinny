//! SortFriendRequests on stable 2.0.102170. `vault/Research/SortFriendRequests.md`.
//!
//! - The friends page's Pending tab hands its people, in Discord's order, to [`SPLIT`], which
//!   moves them into two lists: received (type 3) and sent.
//! - Vinny lets it, then puts each list in order of `since`, newest first, from the gateway.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

const SPLIT: Range = (0x1f269e4, 0x1f26c0c, 0xeb9d67ef2a6c5620);
/// Not called: the friends page's list builder, whose Pending tab is the only caller.
const RELIED_ON: Range = (0x1e89e80, 0x1e8a690, 0x1a7009c8fa200078);

/// One person of the page's list: what kind it is at 0 (0: a Discord user), and then their id.
const SIZE: usize = 0x70;
const USER: usize = 0x60;
/// Far past Discord's own limit on requests.
const MOST: u64 = 100_000;

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on { crate::platform_status::redraw(); }
}

#[repr(C)]
struct People { capacity: u64, items: *mut [u8; SIZE], len: u64 }

/// Received and sent; too large for registers, so the caller says where (x8).
#[repr(C)]
struct Both { received: People, sent: People }

type Split = unsafe extern "C-unwind" fn(u64) -> Both;

/// Newest first; who isn't known stays where Discord had them, after the rest.
fn sort(people: &mut [[u8; SIZE]], since: &HashMap<u64, i64>) {
    let word = |p: &[u8; SIZE], at: usize| u64::from_le_bytes(p[at..at + 8].try_into().unwrap_or_default());
    people.sort_by_key(|p| {
        let when = (word(p, 0) == 0).then(|| since.get(&word(p, USER))).flatten();
        (when.is_none(), when.map(|w| Reverse(*w)))
    });
}

unsafe extern "C-unwind" fn split(people: u64) -> Both {
    let original: Split = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    let both = unsafe { original(people) };
    if ON.load(Ordering::Relaxed) {
        let _ = std::panic::catch_unwind(|| {
            let Some(me) = crate::gateway::screen_account() else { return };
            let since = crate::friends::since(me);
            for list in [&both.received, &both.sent] {
                if list.items.is_null() || list.len > MOST { continue; }
                // Plain data, moved byte for byte as Discord moved it here.
                sort(unsafe { std::slice::from_raw_parts_mut(list.items, list.len as usize) }, &since);
            }
        });
    }
    both
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(range) = [SPLIT, RELIED_ON].into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    vinny_hook::points::hookable(m, m.text_base + SPLIT.0).map(|_| ())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + SPLIT.0) as usize, split as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(kind: u64, id: u64) -> [u8; SIZE] {
        let mut p = [0; SIZE];
        p[..8].copy_from_slice(&kind.to_le_bytes());
        p[USER..USER + 8].copy_from_slice(&id.to_le_bytes());
        p
    }

    #[test]
    fn newest_first_and_the_unknown_last() {
        let mut people = [person(0, 1), person(0, 2), person(0, 3), person(1, 4), person(0, 5)];
        sort(&mut people, &HashMap::from([(2, 100), (3, 300), (4, 900), (5, 200)]));
        assert_eq!(people, [person(0, 3), person(0, 5), person(0, 2), person(0, 1), person(1, 4)]);
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
