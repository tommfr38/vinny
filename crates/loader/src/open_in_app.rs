//! OpenInApp (Vencord's): a clicked link to Spotify, Steam and a few more opens in its app.
//! `vault/Research/OpenInApp.md`.
//!
//! `always_trust.rs` holds the hook on Discord's answer to "what does this link do" and asks
//! [`takes`] here. A link taken gets the answer "open it", and the opening Discord then does
//! ([`OPENER`]) is left out: Vinny opens the app's address instead, on a thread of its own.
//!
//! D15: no address is logged.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::time::Duration;

use vinny::core::Effect;
use vinny::plugins::open_in_app::{plan, Plan};

use crate::message_row::Range;

/// `(app, address, len, x3, x4)`: hands an address to macOS. Every opening goes through it.
const OPENER: Range = (0xa6e057c, 0xa6e0670, 0x85719ba541d0bc44);

static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// A bit for each of the plugin's rules.
static ON: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// The next opening is one Vinny does itself.
    static OURS: Cell<bool> = const { Cell::new(false) };
}

fn switch(rule: u8, on: bool) {
    if on { ON.fetch_or(1 << rule, Ordering::Relaxed) } else { ON.fetch_and(!(1 << rule), Ordering::Relaxed) };
}
pub fn set_spotify(on: bool) { switch(0, on) }
pub fn set_steam(on: bool) { switch(1, on) }
pub fn set_epic(on: bool) { switch(2, on) }
pub fn set_tidal(on: bool) { switch(3, on) }
pub fn set_itunes(on: bool) { switch(4, on) }

/// Another link is being looked at: whatever was expected of the last one didn't come.
pub fn fresh() { OURS.set(false) }

/// A link was clicked. If its app is to have it, it is on its way there, and the opening that
/// follows on this thread is left out.
pub fn takes(url: &str) -> bool {
    if ORIGINAL.load(Ordering::Relaxed) == 0 || !open(url) { return false; }
    OURS.set(true);
    true
}

/// The same for a link of Vinny's own, which nobody else opens.
pub fn open(url: &str) -> bool {
    let on = ON.load(Ordering::Relaxed);
    if on == 0 { return false; }
    let Some(plan) = plan(url, on) else { return false };
    let url = url.to_owned();
    std::thread::Builder::new().name("vinny-open".into()).spawn(move || go(url, plan, on)).is_ok()
}

fn go(mut url: String, mut what: Plan, on: u8) {
    if what == Plan::Resolve {
        // Nowhere to be found: the browser gets the short link.
        if let Some(to) = leads_to(&url) { url = to; }
        what = match self::plan(&url, on) {
            Some(Plan::App(app)) => Plan::App(app),
            _ => { run(&url); return; }
        };
    }
    let Plan::App(app) = what else { return };
    // No app for it on this Mac: the browser, rather than nothing.
    if run(&app) { crate::native::effects(vec![Effect::Toast("Opened link in native app".into())]); } else { run(&url); }
}

/// Whether macOS found something to open it with.
fn run(url: &str) -> bool {
    std::process::Command::new("/usr/bin/open").arg(url).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

fn leads_to(short: &str) -> Option<String> {
    let agent = ureq::AgentBuilder::new().https_only(true).redirects(10).timeout(Duration::from_secs(10)).build();
    let answer = match agent.head(short).call() {
        // The site at the end may not like HEAD: where it is is known all the same.
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(_) => return None,
    };
    let to = answer.get_url().to_owned();
    to.starts_with("https://").then_some(to)
}

unsafe extern "C-unwind" fn opener(app: u64, url: *const u8, len: usize, x3: u64, x4: u64) {
    if OURS.replace(false) { return; }
    let original: unsafe extern "C-unwind" fn(u64, *const u8, usize, u64, u64) = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(app, url, len, x3, x4) }
}

/// Runs before Discord's main, after `always_trust.rs`.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if crate::settings_menu::section_hash(m, OPENER) != Some(OPENER.2) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", OPENER.0));
    }
    vinny_hook::points::hookable(m, m.text_base + OPENER.0)?;
    // SAFETY: the hash says this is the function the arguments were read from; it returns nothing.
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + OPENER.0) as usize, opener as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn only_the_opening_of_a_taken_link_is_left_out() {
        static OPENED: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C-unwind" fn discords(_: u64, _: *const u8, _: usize, _: u64, _: u64) { OPENED.fetch_add(1, Ordering::Relaxed); }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        let open = || { unsafe { opener(0, std::ptr::null(), 0, 0, 0) }; OPENED.swap(0, Ordering::Relaxed) };
        assert_eq!(open(), 1);
        OURS.set(true);
        assert_eq!(open(), 0);
        assert_eq!(open(), 1, "once");
        OURS.set(true);
        fresh();
        assert_eq!(open(), 1);
        assert!(!takes("https://open.spotify.com/track/1"), "off");
    }

    #[test]
    #[ignore = "needs the frozen build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(crate::settings_menu::section_hash(&m, OPENER), Some(OPENER.2));
        vinny_hook::points::hookable(&m, m.text_base + OPENER.0).unwrap();
    }
}
