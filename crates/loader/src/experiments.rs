//! Discord's own pages and cards for experiments (Vencord's Experiments).
//!
//! Research: `vault/Research/Experiments.md`.
//!
//! Stable 2.0.102170 [V]. The client has all of it, for staff only. Vinny doesn't touch the
//! question whether the user is staff (it also decides about network captures, calls and more), only
//! what is asked about these pages and links:
//! - [`VISIBLE`]: whether a settings page is listed and may be opened. Yes for two of them.
//! - [`UNLOCKED`]: whether a `dev://` link in a message gets its card. Yes for experiments and
//!   playgrounds; links that swap Discord's build keep Discord's answer.
//! - [`OPENS`]: whether the component playground may open, asked when a playground card's button is
//!   pressed. Yes. Nothing else asks it.
//! - [`LINK`] reads an experiment link. It knows no treatment below zero: Vinny shows it the number
//!   without its sign and puts the sign back.
//! - [`LIST`] draws the experiments page. Vencord's warning goes above it.
//!
//! An override stays on this computer, but setting one queues an analytics event
//! ([`TELL`]): that one isn't made while the plugin is on. An overridden experiment is never
//! reported as seen, by Discord's own rule.
//!
//! Discord reads the saved overrides back at every start and for anyone ([`RESTORE`]). Vencord's
//! only work while its plugin is on, so with the plugin switched off they are left out there. They
//! stay saved for when it is on again. This is also the way out if one crashes Discord.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::composer::themed;
use crate::message_row::Range;
use crate::ui::{self, Color, Div};

/// `(page, what the user may see) -> bool`.
const VISIBLE: Range = (0x90c8bbc, 0x90c8ca4, 0xffff5cda1c174e00);
/// `(&client, &link) -> bool`.
const UNLOCKED: Range = (0xbb74f9c, 0xbb75184, 0xda4249834f4f8fd6);
/// `(text, length) -> Option<experiment link>` in x8.
const LINK: Range = (0xd75be6c, 0xd75c308, 0x072cf40b6aef4b42);
/// `(&page, window, cx) -> Div` in x8.
const LIST: Range = (0x4601700, 0x4601dc4, 0x691da67cfe08151f);
/// `(&client, experiment, length, why)`: tells Discord that an experiment's exposure isn't counted.
const TELL: Range = (0xbca2cb0, 0xbca3578, 0xbf842778558ef86e);
/// `(&client, _, _, &[&saved setting; 4], _)`: puts saved settings into the client's state.
const RESTORE: Range = (0xb85ab34, 0xb85adc4, 0xe2496c5dbbb7132f);
/// `(&client) -> bool`: staff, or in the experiment "2026-02-mana-playground-access".
const OPENS: Range = (0xb077908, 0xb077934, 0xb0691ef7a3ad2d57);
const HOOKS: [Range; 7] = [VISIBLE, UNLOCKED, LINK, LIST, TELL, RESTORE, OPENS];
/// Relied on: the caller of [`RESTORE`], of [`TELL`] and of [`LINK`], and how a Div takes a child.
const READ: [Range; 4] = [(0xbb5eac0, 0xbb5f004, 0x50ea4b7fda6803cc), (0xbb76540, 0xbb76674, 0x6519453740d232ff),
    (0xd75f828, 0xd75f9c8, 0x08a6cbe3e1f85cf9), (0xaae4288, 0xaae44a0, 0x2c6a2516a10e5233)];

/// The settings pages, as Discord numbers them.
const EXPERIMENTS: u8 = 0x16;
const DEVELOPER_OPTIONS: u8 = 0x18;
/// The first word of a `dev://` link that swaps the build.
const BUILD_LINK: u64 = 1 << 63;
/// The reason [`TELL`] gets for an override the user sets ("client_override").
const OVERRIDE_REASON: u64 = 0x155a9836;
/// Which of [`RESTORE`]'s settings are the overrides. Its first word is 0 where there are none.
const OVERRIDES: usize = 2;

static ON: AtomicBool = AtomicBool::new(false);
/// The user has switched the plugin off, so it was theirs to have.
static LEFT_OFF: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
static ORIGINALS: [AtomicU64; HOOKS.len()] = [const { AtomicU64::new(0) }; HOOKS.len()];

/// An experiment link: 2 for none, or whether it has a treatment; the treatment; the link and the
/// experiment, each a string (room, pointer, length).
#[repr(C)]
struct Link([u64; 8]);
const NO_LINK: u64 = 2;
const TREATMENT: usize = 1;
const TEXT_AT: usize = 3;
const TEXT_LEN: usize = 4;
/// More digits than any treatment has, and few enough for its 32 bits.
const MOST_DIGITS: usize = 9;

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }
fn on() -> bool { ON.load(Ordering::Relaxed) }

unsafe fn original<T: Copy>(of: usize) -> T {
    const { assert!(std::mem::size_of::<T>() == 8) };
    let at = ORIGINALS[of].load(Ordering::Relaxed);
    unsafe { std::mem::transmute_copy(&at) }
}

unsafe extern "C-unwind" fn visible(page: u64, may: u64) -> u64 {
    if on() && matches!(page as u8, EXPERIMENTS | DEVELOPER_OPTIONS) { return 1; }
    unsafe { original::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(0)(page, may) }
}

unsafe extern "C-unwind" fn unlocked(client: u64, link: *const u64) -> u64 { unsafe {
    if on() && *link != BUILD_LINK { return 1; }
    original::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(1)(client, link)
} }

/// Where the sign of a link's treatment is, if it has one.
fn sign(text: &[u8]) -> Option<usize> {
    let at = text.iter().rposition(|b| *b == b'/')? + 1;
    let digits = text[at..].strip_prefix(b"-")?;
    ((1..=MOST_DIGITS).contains(&digits.len()) && digits.iter().all(u8::is_ascii_digit)).then_some(at)
}

type Read = unsafe extern "C-unwind" fn(*const u8, usize) -> Link;

unsafe extern "C-unwind" fn link(text: *const u8, len: usize) -> Link { unsafe {
    let read = original::<Read>(2);
    if on() && len != 0 { link_with(read, text, len) } else { read(text, len) }
} }

unsafe fn link_with(read: Read, text: *const u8, len: usize) -> Link { unsafe {
    let given = std::slice::from_raw_parts(text, len);
    let Some(at) = sign(given) else { return read(text, len) };
    let mut unsigned = given.to_vec();
    unsigned[at] = b'0';
    let mut found = read(unsigned.as_ptr(), len);
    if found.0[0] != NO_LINK {
        found.0[TREATMENT] = found.0[TREATMENT].wrapping_neg();
        // The link's own copy of the text, for its Copy Link button.
        if found.0[TEXT_LEN] == len as u64 { *(found.0[TEXT_AT] as *mut u8).add(at) = b'-'; }
    }
    found
} }

unsafe extern "C-unwind" fn list(page: u64, window: u64, cx: u64) -> Div { unsafe {
    let mut drawn = original::<unsafe extern "C-unwind" fn(u64, u64, u64) -> Div>(3)(page, window, cx);
    if on() && ui::enabled() { ui::add_first(&mut drawn, warning()); }
    drawn
} }

/// Vencord's card.
unsafe fn warning() -> Div { unsafe {
    let mut card = ui::column(8.0);
    let text = themed("text-default", Color(0.0, 0.0, 0.88, 1.0));
    ui::style(&mut card).keep_size().padding(16.0).radius(8.0).text_color(text).text_size(16.0).line_height(20.0)
        .border(1.0, themed("status-danger", Color(0.0, 0.85, 0.6, 1.0)))
        .background(themed("background-mod-subtle", Color(0.0, 0.0, 0.5, 0.1)));
    let mut heading = ui::div();
    ui::style(&mut heading).bold().text_size(20.0).line_height(24.0).text_color(themed("text-strong", Color(0.0, 0.0, 1.0, 1.0)));
    ui::add_text(&mut heading, "Hold on!!");
    ui::add_div(&mut card, heading);
    for line in [
        "Experiments are unreleased Discord features. They might not work, or even break your client or get your account disabled.",
        "Only use experiments if you know what you're doing. Vinny is not responsible for any damage caused by enabling experiments. If you don't know what an experiment does, ignore it. Do not ask us what experiments do either, we probably don't know.",
    ] {
        let mut paragraph = ui::div();
        ui::add_text(&mut paragraph, line);
        ui::add_div(&mut card, paragraph);
    }
    let mut last = ui::div();
    ui::style(&mut last).bold();
    ui::add_text(&mut last, "You cannot use server-side features like checking the \"Send to Client\" box.");
    ui::add_div(&mut card, last);
    // Vencord's margin below the card.
    let mut spaced = ui::column(0.0);
    ui::style(&mut spaced).keep_size().padding_bottom(16.0);
    ui::add_div(&mut spaced, card);
    spaced
} }

unsafe extern "C-unwind" fn tell(client: u64, experiment: u64, len: u64, why: u64) -> u64 {
    if on() && why == BASE.load(Ordering::Relaxed) + OVERRIDE_REASON { return 0; }
    unsafe { original::<unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64>(4)(client, experiment, len, why) }
}

unsafe extern "C-unwind" fn restore(client: u64, a: u64, b: u64, saved: *const [*const u64; 4], c: u64) -> u64 { unsafe {
    let restore = original::<unsafe extern "C-unwind" fn(u64, u64, u64, *const [*const u64; 4], u64) -> u64>(5);
    if on() || !LEFT_OFF.load(Ordering::Relaxed) || *(*saved)[OVERRIDES] == 0 { return restore(client, a, b, saved, c); }
    // Discord only looks at these, and frees its own afterwards.
    let none = [0u64; 6];
    let mut without = *saved;
    without[OVERRIDES] = none.as_ptr();
    crate::log("Experiments is off: Discord starts without the overrides set with it");
    restore(client, a, b, &without, c)
} }

unsafe extern "C-unwind" fn opens(client: u64) -> u64 {
    if on() { return 1; }
    unsafe { original::<unsafe extern "C-unwind" fn(u64) -> u64>(6)(client) }
}

/// Whether the user switched the plugin off, from Vinny's saved choices.
fn left_off(saved: &serde_json::Value) -> bool { saved["enabled"]["Experiments"] == serde_json::Value::Bool(false) }

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in HOOKS.iter().chain(&READ) {
        if crate::settings_menu::section_hash(m, *range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in HOOKS { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let saved = crate::data_dir().and_then(|d| crate::native::load_store(&d.join("storage.json")).ok());
    LEFT_OFF.store(saved.is_some_and(|(_, s)| left_off(&s)), Ordering::Relaxed);
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let ours = [visible as *const () as usize, unlocked as *const () as usize, link as *const () as usize, list as *const () as usize, tell as *const () as usize, restore as *const () as usize, opens as *const () as usize];
    for (i, range) in HOOKS.iter().enumerate() {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, ours[i])? };
        ORIGINALS[i].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: they share the switch.
    #[test]
    fn only_these_pages_links_and_reports_change_and_only_while_on() {
        unsafe extern "C-unwind" fn no(_: u64, _: u64) -> u64 { 0 }
        unsafe extern "C-unwind" fn told(_: u64, _: u64, _: u64, why: u64) -> u64 { why }
        /// Answers whether it got overrides, and how many of the other settings.
        unsafe extern "C-unwind" fn restored(_: u64, _: u64, _: u64, saved: *const [*const u64; 4], _: u64) -> u64 {
            unsafe { (*saved).iter().enumerate().map(|(i, at)| if i == OVERRIDES { **at * 10 } else { **at }).sum() }
        }
        for (i, at) in [no as *const (), no as *const ()].into_iter().enumerate() { ORIGINALS[i].store(at as u64, Ordering::Relaxed); }
        ORIGINALS[6].store(no as *const () as u64, Ordering::Relaxed);
        ORIGINALS[4].store(told as *const () as u64, Ordering::Relaxed);
        ORIGINALS[5].store(restored as *const () as u64, Ordering::Relaxed);
        let pages = || (0..0x1a).filter(|p| unsafe { visible(*p, 0) } == 1).collect::<Vec<u64>>();
        let links = || [BUILD_LINK, BUILD_LINK + 1, 12].map(|tag| unsafe { unlocked(0, &tag) });
        let why = [OVERRIDE_REASON, OVERRIDE_REASON + 15];
        let one = 1u64;
        let saved = [&one as *const u64; 4];
        let restored = || unsafe { restore(0, 0, 0, &saved, 0) };

        assert!(pages().is_empty() && links() == [0; 3] && unsafe { opens(0) } == 0);
        assert_eq!(why.map(|w| unsafe { tell(0, 0, 0, w) }), why);
        assert_eq!(restored(), 13, "never used: Discord's own overrides, if any, stay");
        LEFT_OFF.store(true, Ordering::Relaxed);
        assert_eq!(restored(), 3, "switched off: only the overrides are left out");
        set(true);
        assert_eq!(restored(), 13);
        assert_eq!(pages(), [EXPERIMENTS as u64, DEVELOPER_OPTIONS as u64]);
        assert_eq!(links(), [0, 1, 1], "links that swap the build stay closed");
        assert_eq!(unsafe { opens(0) }, 1);
        assert_eq!(why.map(|w| unsafe { tell(0, 0, 0, w) }), [0, why[1]]);
        set(false);
        LEFT_OFF.store(false, Ordering::Relaxed);
        assert!(pages().is_empty() && unsafe { opens(0) } == 0);
    }

    #[test]
    fn a_sign_is_only_the_treatments() {
        assert_eq!(sign(b"some-name/-1"), Some(10));
        assert_eq!(sign(b"some-name/-12"), Some(10));
        for other in ["", "some-name", "some-name/1", "some-name/-", "some-name/-1a", "some-1", "-1", "some-name/--1", "some-name/-1234567890", "some-name/-1/"] {
            assert_eq!(sign(other.as_bytes()), None, "{other}");
        }
    }

    /// The treatment comes back below zero, and the link as it was written.
    #[test]
    fn a_treatment_below_zero_is_read() {
        /// Discord's reader, for a link whose name is 5 long: only digits, then its own copy.
        unsafe extern "C-unwind" fn read(text: *const u8, len: usize) -> Link {
            let text = unsafe { std::slice::from_raw_parts(text, len) };
            let Some(value) = std::str::from_utf8(&text[6..]).ok().filter(|t| t.bytes().all(|b| b.is_ascii_digit())).and_then(|t| t.parse().ok()) else { return Link([NO_LINK, 0, 0, 0, 0, 0, 0, 0]) };
            let copy = Box::leak(text.to_vec().into_boxed_slice());
            Link([1, value, len as u64, copy.as_mut_ptr() as u64, len as u64, 0, 0, 0])
        }
        let ask = |text: &str| {
            let l = unsafe { link_with(read, text.as_ptr(), text.len()) };
            (l.0[0] != NO_LINK).then(|| (l.0[TREATMENT] as i64, unsafe { std::str::from_utf8(std::slice::from_raw_parts(l.0[TEXT_AT] as *const u8, l.0[TEXT_LEN] as usize)).unwrap() }))
        };
        assert_eq!(ask("names/3"), Some((3, "names/3")));
        assert_eq!(ask("names/-1"), Some((-1, "names/-1")));
        assert_eq!(ask("names/-1x"), None);
    }

    #[test]
    fn left_off_is_the_users_own_choice() {
        for (saved, off) in [(r#"{"enabled":{"Experiments":false}}"#, true), (r#"{"enabled":{"Experiments":true}}"#, false), (r#"{"enabled":{}}"#, false), ("{}", false)] {
            assert_eq!(left_off(&serde_json::from_str(saved).unwrap()), off, "{saved}");
        }
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKS.iter().chain(&READ) { assert_eq!(crate::settings_menu::section_hash(&m, *range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKS { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
