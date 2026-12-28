//! BetterYouTubeEmbeds on stable 2.0.102170: Vencord's two scripts in Discord's embed player.
//! `vault/Research/BetterYouTubeEmbeds.md`.
//!
//! Discord plays a YouTube embed in a web view: a page of its own with YouTube's player in a frame.
//! [`PAGE`] prepares that page, for embeds only, and gives it one script for all its frames with
//! [`ADD`]. Vinny adds its own the same way. The scripts themselves do nothing off YouTube's embed pages.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vinny::plugins::better_youtube_embeds::{FILTER, RECOVER};

use crate::message_row::Range;

/// `(&origin, html, player) -> page` through x8: what the web view of an embed's player is made from.
const PAGE: Range = (0x4a2a494, 0x4a2a5a4, 0x70258444b50ef137);
/// `(page, script, length) -> page` through x8: the page with one script more. The script is
/// borrowed, so it must live as long as Discord; the page given in is moved out of.
const ADD: Range = (0x84a73dc, 0x84a746c, 0x379a05ebe5505b5e);
/// Not touched: gives the web view a script, with "only the page itself" last: 0 for a page's scripts.
const RELIED_ON: [Range; 1] = [(0x883ffe4, 0x8840080, 0xdbac396797ae556)];

/// Discord's page description. Opaque; moved as Discord moves it.
#[repr(C)]
struct Page([u64; 0x170 / 8]);

type Make = unsafe extern "C-unwind" fn(u64, u64, u64) -> Page;
type Add = unsafe extern "C-unwind" fn(*mut Page, *const u8, usize) -> Page;

static BLOCK_ADS: AtomicBool = AtomicBool::new(false);
static FIX_BLOCKED: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static ADD_AT: AtomicU64 = AtomicU64::new(0);

/// Both count from the next player on: a page has its scripts from the start.
pub fn set_block_ads(on: bool) { BLOCK_ADS.store(on, Ordering::Relaxed); }
pub fn set_fix_blocked(on: bool) { FIX_BLOCKED.store(on, Ordering::Relaxed); }

fn scripts() -> impl Iterator<Item = &'static str> {
    [(&BLOCK_ADS, FILTER), (&FIX_BLOCKED, RECOVER)].into_iter().filter(|(on, _)| on.load(Ordering::Relaxed)).map(|(_, s)| s)
}

/// # Safety
/// `add` must be [`ADD`], or take a page the same way.
unsafe fn with_scripts(mut page: Page, add: Add) -> (Page, u32) {
    let mut added = 0;
    for script in scripts() {
        page = unsafe { add(&mut page, script.as_ptr(), script.len()) };
        added += 1;
    }
    (page, added)
}

unsafe extern "C-unwind" fn make(origin: u64, html: u64, player: u64) -> Page {
    let (page, added) = unsafe {
        let original: Make = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
        with_scripts(original(origin, html, player), std::mem::transmute::<usize, Add>(ADD_AT.load(Ordering::Relaxed) as usize))
    };
    if added > 0 { let _ = std::panic::catch_unwind(|| crate::log(&format!("BetterYouTubeEmbeds: {added} scripts given to an embed's player"))); }
    page
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(range) = [PAGE, ADD].into_iter().chain(RELIED_ON).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    vinny_hook::points::hookable(m, m.text_base + PAGE.0).map(|_| ())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let base = m.text_base + slide;
    ADD_AT.store(base + ADD.0, Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install((base + PAGE.0) as usize, make as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts in the page's first word, and keeps the last script's length in the second.
    unsafe extern "C-unwind" fn add(page: *mut Page, _: *const u8, len: usize) -> Page {
        let Page(mut words) = unsafe { page.read() };
        words[0] += 1;
        words[1] = len as u64;
        Page(words)
    }

    #[test]
    fn each_option_adds_its_own_script_and_off_adds_none() {
        for (ads, blocked, count, last) in [(false, false, 0, 0), (true, false, 1, FILTER.len()), (false, true, 1, RECOVER.len()), (true, true, 2, RECOVER.len())] {
            set_block_ads(ads);
            set_fix_blocked(blocked);
            let (Page(words), added) = unsafe { with_scripts(Page([0; 0x170 / 8]), add) };
            assert_eq!((words[0], words[1], added as u64), (count, last as u64, count));
        }
        set_block_ads(false);
        set_fix_blocked(false);
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
