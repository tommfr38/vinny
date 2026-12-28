//! Clicks on Vinny's windows stay Vinny's, also where an embed's player is under them.
//! Stable 2.0.102170, `vault/Research/BetterYouTubeEmbeds.md` § "Windows over a player".
//!
//! Discord's web pages lie under its own view. That view's `hitTest:` answers "not me" wherever a
//! page is ([`PAGE_AT`]), so the page gets the click. For its own dialogs Discord keeps a list of
//! rectangles whose clicks it takes back; Vinny's windows aren't in it. While one is open, no page
//! is reported, and the clicks go where every other click goes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::message_row::Range;

/// `(Discord's view, x, y) -> bool`: whether a page is under that point.
const PAGE_AT: Range = (0x8518d34, 0x8518db4, 0x545b56ae329e83e0);
/// Not touched: the `hitTest:` that asks it, and the look through the pages.
const RELIED_ON: [Range; 2] = [(0x8518db4, 0x8518e60, 0x48a358ecb4636bc5), (0x82dbbc4, 0x82dbda0, 0xe5fe5b399f623f44)];

type PageAt = unsafe extern "C-unwind" fn(u64, f64, f64) -> u32;

static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// The windows, with their App, that one of Vinny's is drawn over.
static OVER: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

/// From every draw of `window`'s root: whether one of Vinny's windows is in it.
pub fn drawn(window: u64, app: u64, open: bool) { note(&mut crate::overlay::lock(&OVER), window, app, open); }

fn note(over: &mut Vec<(u64, u64)>, window: u64, app: u64, open: bool) {
    over.retain(|o| o.0 != window);
    if open { over.push((window, app)); }
}

/// shortcut: a player in another of Discord's windows waits too, until gpui's window can be told from its view.
fn vinnys() -> bool {
    let mut over = crate::overlay::lock(&OVER);
    // Closed with Vinny's window still in it: it is never drawn again.
    over.retain(|&(window, app)| crate::window_refresh::is_open(app, window));
    !over.is_empty()
}

unsafe extern "C-unwind" fn page_at(view: u64, x: f64, y: f64) -> u32 {
    if std::panic::catch_unwind(vinnys).unwrap_or(false) { return 0; }
    let original: PageAt = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(view, x, y) }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(range) = [PAGE_AT].into_iter().chain(RELIED_ON).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    vinny_hook::points::hookable(m, m.text_base + PAGE_AT.0).map(|_| ())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + PAGE_AT.0) as usize, page_at as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_counts_while_vinnys_is_open_in_it() {
        let mut over = Vec::new();
        note(&mut over, 1, 9, false);
        assert!(over.is_empty());
        note(&mut over, 1, 9, true);
        note(&mut over, 1, 9, true);
        note(&mut over, 2, 9, true);
        assert_eq!(over, [(1, 9), (2, 9)]);
        note(&mut over, 1, 9, false);
        assert_eq!(over, [(2, 9)]);
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
