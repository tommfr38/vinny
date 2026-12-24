//! The line under "Did you know" on Discord's loading screen: other quotes than Discord's
//! (Vencord's LoadingQuotes).
//!
//! Research: `vault/Research/Easy Ports - Quotes and Calls.md`.
//!
//! Stable 2.0.101989 (`discord_desktop::app::StartupScreen`, `discord-desktop-auth-view/src/connecting.rs`) [V]:
//! - When a loading screen opens and none was open, `+0x51b0140` picks a line: it asks
//!   `+0x6e13a54` how many there are (58, one more in English) and `+0x6e13a34` for a random one,
//!   and keeps its number for as long as a loading screen is open.
//! - Each time the screen is drawn, `+0x6e127f4` turns that number into text (its only caller is
//!   the screen, `+0x6d954d0`).
//!
//! While the plugin is on, the pick is made over Discord's lines (if they are wanted) and the
//! plugin's together. One of the plugin's gets a number Discord never uses, which the second
//! function answers with its text. Off, both run as they were called.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::settings_page::{static_string, Name};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// (how many, a random number from 0 to 1) -> which. Replaced.
const PICK: Range = (0x6e13a34, 0x6e13a54, 0x4e3d93d0fb65c0f4);
/// (which) -> its text. Replaced.
const TEXT: Range = (0x6e127f4, 0x6e139b8, 0x535f35cec8ba08d9);
/// Relied on: how many lines there are, the only caller of the pick, the screen (the only caller
/// of the text), and what draws the text.
const COUNT: Range = (0x6e13a54, 0x6e13a80, 0x7ad230b658e6c52b);
const OPEN: Range = (0x51b0140, 0x51b0488, 0x0c0a97b39bdbb08a);
const SCREEN: Range = (0x6d954d0, 0x6d9574c, 0x7e941dd873d9cf6c);
const DRAW: Range = (0x6d96498, 0x6d96718, 0xb5b91cdfa424abc0);
const GUARDS: [Range; 6] = [PICK, TEXT, COUNT, OPEN, SCREEN, DRAW];

/// The number of a line of Vinny's.
const OURS: usize = 0x5649_4e4e_59;
const NONE_LEFT: &str = "Did you really disable all loading quotes? What a buffoon you are...";

/// What to pick from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Discord's own lines too.
    pub discord: bool,
    pub own: Vec<String>,
}

static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);
/// The line picked last, for [`OURS`].
static PICKED: Mutex<&'static str> = Mutex::new(NONE_LEFT);
static PICK_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TEXT_ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// A line as the screen draws it: 0, then plain text.
#[repr(C)]
struct Line { kind: u64, text: Name }

type Pick = unsafe extern "C-unwind" fn(usize, f64) -> usize;
type Text = unsafe extern "C-unwind" fn(usize) -> Line;

/// The plugin's quotes, or none: Discord's own lines. Any thread. Counts from the next loading
/// screen on: the line of an open one stays.
pub fn set(quotes: Option<Settings>) { *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = quotes; }

#[derive(Debug, PartialEq, Eq)]
enum Picked<'a> { Discords(usize), Own(&'a str) }

/// Picks evenly among Discord's `count` lines, if wanted, and the plugin's.
fn choose(settings: &Settings, count: usize, random: f64) -> Picked<'_> {
    let discords = if settings.discord { count } else { 0 };
    let all = discords + settings.own.len();
    let at = ((random * all as f64) as usize).min(all.saturating_sub(1));
    if at < discords { return Picked::Discords(at); }
    Picked::Own(settings.own.get(at - discords).map_or(NONE_LEFT, String::as_str))
}

unsafe extern "C-unwind" fn pick(count: usize, random: f64) -> usize {
    let ours = std::panic::catch_unwind(|| {
        let settings = SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
        Some(match choose(settings.as_ref()?, count, random) {
            Picked::Discords(at) => at,
            Picked::Own(quote) => {
                // As a web page shows it: a line break is a space. Never freed, since the screen
                // may hold it; one is picked per loading screen.
                let quote = quote.split_whitespace().collect::<Vec<_>>().join(" ");
                *PICKED.lock().unwrap_or_else(|e| e.into_inner()) = Box::leak(quote.into_boxed_str());
                OURS
            }
        })
    });
    if let Ok(Some(at)) = ours { return at; }
    let original: Pick = unsafe { std::mem::transmute(PICK_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(count, random) }
}

unsafe extern "C-unwind" fn text(at: usize) -> Line {
    if at == OURS { return Line { kind: 0, text: static_string(*PICKED.lock().unwrap_or_else(|e| e.into_inner())) }; }
    let original: Text = unsafe { std::mem::transmute(TEXT_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(at) }
}

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    // The text first: without it a number of Vinny's would mean nothing.
    let hooks: [(Range, usize, &AtomicU64); 2] = [
        (TEXT, text as *const () as usize, &TEXT_ORIGINAL),
        (PICK, pick as *const () as usize, &PICK_ORIGINAL),
    ];
    for (range, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(discord: bool, own: &[&str]) -> Settings { Settings { discord, own: own.iter().map(|s| s.to_string()).collect() } }

    #[test]
    fn every_line_is_as_likely_as_the_others() {
        let s = settings(true, &["a", "b"]);
        let all: Vec<_> = (0..5).map(|i| choose(&s, 3, (i as f64 + 0.5) / 5.0)).collect();
        assert_eq!(all, [Picked::Discords(0), Picked::Discords(1), Picked::Discords(2), Picked::Own("a"), Picked::Own("b")]);
        assert_eq!(choose(&s, 3, 1.0), Picked::Own("b"), "never past the end");
    }

    #[test]
    fn discords_lines_only_when_wanted_and_never_nothing() {
        let s = settings(false, &["a"]);
        assert_eq!([0.0, 0.99].map(|r| choose(&s, 58, r)), [Picked::Own("a"), Picked::Own("a")]);
        assert_eq!(choose(&settings(false, &[]), 58, 0.5), Picked::Own(NONE_LEFT));
        assert_eq!(choose(&settings(true, &[]), 58, 0.5), Picked::Discords(29));
    }

    #[test]
    fn a_picked_quote_is_what_the_screen_gets() {
        set(Some(settings(false, &["two\nlines"])));
        assert_eq!(unsafe { pick(58, 0.3) }, OURS);
        set(None);
        assert_eq!(*PICKED.lock().unwrap(), "two lines");
        assert_eq!(unsafe { text(OURS) }.kind, 0, "still there after switching off");
        assert_eq!(std::mem::size_of::<Line>(), 0x20);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [PICK, TEXT] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
