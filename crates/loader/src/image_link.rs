//! ImageLink (port of Vencord's): a message that is only an image or GIF link keeps
//! showing the link. `vault/Research/ImageLink.md`.
//!
//! Discord asks one function whether such a message's text is left out; while the
//! plugin is on, the answer is no. Nothing is hooked unless it and its callers
//! still have the code measured here.
#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::message_row as row;
use crate::message_row::Range;

/// `(&nodes, len, &embeds, len, ..) -> bool`: one `image` or `gifv` embed, and the
/// text is one link to it. No stack arguments [V].
const HIDES: Range = (0xd6e2a7c, 0xd6e2b84, 0xcbfdd6727c5576c4);
/// Not hooked: two of the three functions that ask it.
const RELIED: [Range; 1] = [(0x7afd6c8, 0x7afd77c, 0xd954e1be9f08e68f)];

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

type Hides = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64) -> bool;

unsafe extern "C-unwind" fn hides(nodes: u64, count: u64, embeds: u64, len: u64, link: u64, link_len: u64) -> bool {
    if ON.load(Ordering::Relaxed) { return false; }
    let original: Hides = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    original(nodes, count, embeds, len, link, link_len)
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[HIDES])?;
    row::prepare(m, slide, &RELIED)?;
    vinny_hook::points::hookable(m, m.text_base + HIDES.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + HIDES.0) as usize, hides as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let data = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in [HIDES].into_iter().chain(RELIED) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        vinny_hook::points::hookable(&m, m.text_base + HIDES.0).unwrap();
    }
}
