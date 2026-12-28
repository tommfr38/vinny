//! BetterGifPicker: the GIF picker opens on the favourites (Vencord's BetterGifPicker).
//!
//! Research: `vault/Research/GIF Plugins - Favorites.md`.
//!
//! Stable 2.0.102170 [V]: the GIF tab has a byte that says what it shows: 0xff the front page, 0
//! trending GIFs, 1 the favourites. Vencord makes the web client start with its "Favorites"; here
//! the tab's constructor is let through and then does what a click on the front page's Favourites
//! does: that byte, and the favourites asked for with an empty search. "Back" leads to the front page.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

/// `(props, scroll handle, cx) -> GIF tab` (x8). Hooked.
const NEW: Range = (0x63057b4, 0x63065b4, 0x9c7b5d3494480de5);
/// `(&mut tab, &search, cx)`: asks for the favourites that match. The constructor calls it too.
const FIND: Range = (0x6304870, 0x6304c0c, 0xb04ba15c9f97281e);
/// Relied on: what a click on the front page's Favourites does.
const MESSAGE: Range = (0x6328274, 0x632a210, 0xa261f50df712412d);
const GUARDS: [Range; 3] = [NEW, FIND, MESSAGE];

/// The GIF tab, 0x488 bytes, and what it shows.
#[repr(C)]
struct Tab([u64; 0x91]);
const SHOWN: usize = 0x480;
const FRONT: u8 = 0xff;
const FAVORITES: u8 = 1;

/// An empty `String`, and that it is a search of the user's.
#[repr(C)]
struct Search { text: [u64; 3], typed: u8 }

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static FIND_AT: AtomicU64 = AtomicU64::new(0);

type New = unsafe extern "C-unwind" fn(u64, u64, u64) -> Tab;
type Find = unsafe extern "C-unwind" fn(*mut Tab, *const Search, u64);

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

unsafe extern "C-unwind" fn new(props: u64, scroll: u64, cx: u64) -> Tab { unsafe {
    let original: New = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    let mut tab = original(props, scroll, cx);
    let shown = (&raw mut tab).cast::<u8>().add(SHOWN);
    if ON.load(Ordering::Relaxed) && *shown == FRONT {
        *shown = FAVORITES;
        let find: Find = std::mem::transmute(FIND_AT.load(Ordering::Relaxed) as usize);
        find(&mut tab, &Search { text: [0, 1, 0], typed: 1 }, cx);
    }
    tab
} }

/// Runs before Discord's main, like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + NEW.0)?;
    FIND_AT.store(m.text_base + slide + FIND.0, Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + NEW.0) as usize, new as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn a_new_tab_shows_the_favourites_only_while_on() {
        static ASKED: AtomicU32 = AtomicU32::new(0);
        unsafe extern "C-unwind" fn discords(a: u64, b: u64, c: u64) -> Tab {
            assert_eq!((a, b, c), (1, 2, 3));
            let mut tab = Tab([7; 0x91]);
            tab.0[SHOWN / 8] = 0xff;
            tab
        }
        unsafe extern "C-unwind" fn find(_: *mut Tab, search: *const Search, cx: u64) {
            assert_eq!((unsafe { ((*search).text, (*search).typed) }, cx), (([0, 1, 0], 1), 3));
            ASKED.fetch_add(1, Ordering::Relaxed);
        }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        FIND_AT.store(find as *const () as u64, Ordering::Relaxed);
        assert_eq!((unsafe { new(1, 2, 3) }.0[0x90], ASKED.load(Ordering::Relaxed)), (0xff, 0));
        set(true);
        assert_eq!((unsafe { new(1, 2, 3) }.0[0x90], ASKED.load(Ordering::Relaxed)), (1, 1));
        set(false);
        assert_eq!(size_of::<Tab>(), 0x488);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + NEW.0).unwrap();
    }
}
