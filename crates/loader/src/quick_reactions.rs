//! How many emoji the message hover bar offers to react with (Vencord's MoreQuickReactions).
//!
//! Research: `vault/Research/Message Plugins - Hover Toolbar.md`.
//!
//! Stable 2.0.102170 [V]:
//! - `+0xc6d90a8` makes the list: your most used emoji that still exist, at most 42
//!   of them, topped up from three fixed ones if there are fewer than three. Its last
//!   step is `into_iter().take(3).collect()`, in `+0xc69a5fc`, which nothing else calls
//!   (the message menu's row has its own).
//! - A chat keeps that list. `+0x66f7a34` makes each row's bar properties of it once,
//!   one item per emoji in the same order, and the bar draws every item it gets.
//! - A click carries the item's place, one byte. The chat looks that place up in the
//!   list it kept, with a check of the length, and reacts with what is there.
//!
//! What Vinny does: the list keeps all it has, whether the plugin is on or not, and
//! `hover_bar.rs` lets each draw of a bar see the first [`shown`] of it: three with the
//! plugin off, as Discord does. Neither the list nor a row's properties are made anew at
//! a switch, so an open chat would keep its old number if the cut came any earlier. The
//! place in a click is the same in the short and the long list. Without `hover_bar.rs`'s
//! hook the list stays Discord's, so no bar ever draws the long one by accident.

use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

type Range = (u64, u64, u64);

/// `(&mut Take<IntoIter<Emoji>>) -> Vec<Emoji>`: at most the number at +0x20. Replaced.
const TAKE: Range = (0xc69a5fc, 0xc69a6f4, 0x59d9a338ce493edf);
/// Relied on: the list's maker (the one caller of `TAKE`), your most used emoji, the value
/// a chat asks for, the chat's own copy of it, what hands it to the maker of a bar's
/// properties, that maker, the emoji's drawing (every item, its place in the click), and
/// the chat's handler of that click.
const RELIED_ON: [Range; 8] = [
    (0xc6d90a8, 0xc6d9240, 0x37b9a775b62d1f35),
    (0xc6d8d58, 0xc6d90a8, 0xbe204fbfa932da6b),
    (0x6586068, 0x65861c0, 0xc51f09234efcc89f),
    (0x3a10b88, 0x3a10d3c, 0x9493001671cc6dc1),
    (0x67536d0, 0x6754888, 0x45973d28394ea071),
    (0x66f7a34, 0x66f7c80, 0x09ec3327105faa09),
    (0x65c0cec, 0x65c1718, 0x290459f5ff316148),
    (0x3d2a910, 0x3d2dabc, 0xca73d030dc9f85fe),
];

/// Where `TAKE` has its number.
const LEFT: usize = 0x20 / 8;
/// What Discord takes, and the most there is.
const DISCORDS: usize = 3;
const MOST: u64 = 42;

/// How many a bar draws.
static SHOWN: AtomicUsize = AtomicUsize::new(DISCORDS);
static TAKE_ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// How many of its emoji a bar draws now.
pub(crate) fn shown() -> u64 { SHOWN.load(Ordering::Relaxed) as u64 }

/// The plugin was switched on with this number, or off. Any thread.
pub fn set(count: Option<u8>) {
    let count = count.map_or(DISCORDS, usize::from);
    if SHOWN.swap(count, Ordering::Relaxed) == count || TAKE_ORIGINAL.load(Ordering::Relaxed) == 0 { return; }
    if let Some(app) = crate::message_row::any_app() { crate::window_refresh::soon(app); }
}

/// What the function gives back, through x8. Moved, never looked into.
#[repr(C)]
struct List(MaybeUninit<[u64; 3]>);

type Take = unsafe extern "C-unwind" fn(*mut u64) -> List;

unsafe extern "C-unwind" fn take(from: *mut u64) -> List {
    let original: Take = unsafe { std::mem::transmute(TAKE_ORIGINAL.load(Ordering::Relaxed)) };
    // Discord wrote the number a moment ago; the function also stops at the list's end.
    unsafe {
        let left = from.add(LEFT);
        if *left == DISCORDS as u64 { *left = MOST; }
        original(from)
    }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match std::iter::once(TAKE).chain(RELIED_ON).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => vinny_hook::points::hookable(m, m.text_base + TAKE.0).map(|_| ()),
    }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    // The cut before the longer list.
    if !crate::hover_bar::HOOKED.load(Ordering::Relaxed) { return Err("the hover toolbar isn't hooked".into()); }
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + TAKE.0) as usize, take as *const () as usize)? };
    TAKE_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands for Discord's: the number the replacement handed on.
    unsafe extern "C-unwind" fn took(from: *mut u64) -> List { List(MaybeUninit::new([unsafe { *from.add(LEFT) }, 7, 8])) }

    #[test]
    fn the_list_is_long() {
        TAKE_ORIGINAL.store(took as *const () as u64, Ordering::Relaxed);
        let list = |left: u64| unsafe { take([0, 0, 0, 0, left].as_mut_ptr()).0.assume_init() };
        assert_eq!((list(3), list(4)), ([42, 7, 8], [4, 7, 8]));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
