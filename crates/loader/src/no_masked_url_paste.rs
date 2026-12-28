//! NoMaskedUrlPaste (port of Vencord's): a link pasted over selected text replaces it, instead of
//! turning it into a masked link.
//!
//! Stable 2.0.102170; `vault/Research/NoMaskedUrlPaste.md`. The text box's paste asks `MASK` for
//! `[selected](link)`; without an answer it pastes the plain text.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

/// `(selected, its length, pasted, its length) -> Option<String>` (x8).
const MASK: Range = (0xd73de2c, 0xd73df48, 0x8c02046fea03b0eb);
/// Not called: the paste, which gives the answer its meaning.
const RELIED_ON: Range = (0xa12707c, 0xa127460, 0x155106baa681eb29);

/// Discord's `Option<String>`: capacity, pointer, length.
#[repr(C)]
struct Answer([u64; 3]);
/// No text, as a capacity.
const NONE: u64 = u64::MAX;

type Mask = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Answer;

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

unsafe extern "C-unwind" fn mask(selected: u64, selected_len: u64, pasted: u64, pasted_len: u64) -> Answer {
    if ON.load(Ordering::Relaxed) { return Answer([NONE, 0, 0]); }
    unsafe { std::mem::transmute::<u64, Mask>(ORIGINAL.load(Ordering::Relaxed))(selected, selected_len, pasted, pasted_len) }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(range) = [MASK, RELIED_ON].into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    vinny_hook::points::hookable(m, m.text_base + MASK.0).map(|_| ())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + MASK.0) as usize, mask as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
