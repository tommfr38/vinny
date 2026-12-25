//! ShowTimeoutDuration (Vencord's `showTimeoutDuration`): how much longer someone is timed out,
//! next to the icon Discord shows on their messages or in its tooltip.
//!
//! Research: `vault/Research/Name Plugins - Names.md`.
//!
//! One function of Discord's makes that icon, for every layout; Vinny hooks it alone. Beside
//! the icon goes "<countdown> timeout remaining" in the danger colour, or the icon gets another
//! tooltip: Discord's own sentence from its "Remove Timeout" dialog. The countdown is
//! Discord's too. When someone is free again comes from Discord's cache (`name_facts.rs`).
//!
//! Discord's countdowns are drawn again by timers of their dialogs. Here a thread of Vinny's
//! draws the rows again once a second, only while such an icon was just drawn: it ends when
//! the last one is gone from the screen or over.
#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::message_row::{self as row, f, Node, Range, KIT};
use crate::name_facts;

/// (message id, &theme) -> box: the timeout icon, with its tooltip.
const ICON: Range = (0x6776d04, 0x6777030, 0x9e7aaed325e20c8b);
/// (box, &shared text) -> box: its tooltip, in the place of one it has.
const TOOLTIP: Range = (0x9aa52e4, 0x9aa5300, 0xfacf7b2a2f51bcf7);
/// Discord's sentence, and what it is in English.
const SENTENCE: (&str, &str) = ("GUILD_ENABLE_COMMUNICATION_TIME_REMAINING", "{username} has $[](countdown) remaining in timeout.");
pub(crate) const MARGIN_RIGHT: Range = (0x7f36554, 0x7f365b4, 0xf5f34e286a335d28);
/// align-items: center.
const CENTER: Range = (0x929c580, 0x929c5d0, 0xaa5ed29720a92262);
const CALLED: [Range; 5] = [TOOLTIP, MARGIN_RIGHT, CENTER, crate::translation_row::STRING, crate::cached_messages::FREE];
/// Not called, but relied on.
const RELIED: [Range; 3] = [
    (0x9aa51a8, 0x9aa52e4, 0xf4c8f87f7d2c46cc), // TOOLTIP's inside: it lets the old one go
    (0x65a6e8c, 0x65a70e0, 0xce8da4acfae49547), // the icon's hidden "Timed Out" label
    (0x9b9bccc, 0x9b9bdac, 0x292732c4face06b9), // the icon's own margin
];

/// Vencord's `Paragraph size="md"`.
const TEXT_SIZE: f32 = 16.0;
const LINE_HEIGHT: f32 = 22.0;
/// How old what is known about a timeout may be.
const FRESH: Duration = Duration::from_secs(10);
/// An icon not drawn for this long isn't on screen: each is drawn again every second.
const GONE: Duration = Duration::from_millis(2500);

const OFF: u8 = 0;
const IN_TOOLTIP: u8 = 1;
const BESIDE: u8 = 2;
static STYLE: AtomicU8 = AtomicU8::new(OFF);

pub fn on() -> bool { STYLE.load(Ordering::Relaxed) != OFF }

fn set(style: u8, on: bool) {
    // Switching from one to the other: the old one's end must not undo the new one.
    let changed = if on { STYLE.swap(style, Ordering::Relaxed) != style } else { STYLE.compare_exchange(style, OFF, Ordering::Relaxed, Ordering::Relaxed).is_ok() };
    if !changed { return; }
    if !on { name_facts::forget(); }
    if let Some(app) = row::any_app() { crate::window_refresh::soon(app); }
}
/// "In the Tooltip". Any thread.
pub fn set_tooltip(on: bool) { set(IN_TOOLTIP, on); }
/// "Next to the timeout icon".
pub fn set_beside(on: bool) { set(BESIDE, on); }

/// The icons on screen: message, when it was last drawn.
#[derive(Default)]
struct Shown { icons: HashMap<u64, Instant>, ticking: bool }

impl Shown {
    /// True: the thread has to be started.
    fn drawn(&mut self, message: u64, now: Instant) -> bool {
        self.icons.insert(message, now);
        !std::mem::replace(&mut self.ticking, true)
    }

    /// A second is over: the rows to draw again. None: no icon is left, the thread ends.
    fn tick(&mut self, now: Instant) -> Option<Vec<u64>> {
        self.icons.retain(|_, drawn| now.duration_since(*drawn) < GONE);
        self.ticking = !self.icons.is_empty();
        self.ticking.then(|| self.icons.keys().copied().collect())
    }
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
fn shown<R>(with: impl FnOnce(&mut Shown) -> R) -> R { with(SHOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Shown::default)) }

fn tick() {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let Some(messages) = shown(|s| if on() { s.tick(Instant::now()) } else { *s = Shown::default(); None }) else { return };
        for message in messages { row::redraw_soon(message); }
    }
}

/// The username and the countdown for the icon being drawn now.
fn left(message: u64) -> Option<(String, String)> {
    let facts = name_facts::about(message, 0, FRESH)?;
    let countdown = name_facts::countdown(facts.until, name_facts::now_ms())?;
    if shown(|s| s.drawn(message, Instant::now())) && std::thread::Builder::new().name("vinny-timeouts".into()).spawn(tick).is_err() {
        shown(|s| s.ticking = false);
    }
    Some((facts.username.clone(), countdown))
}

/// The sentence with both in it. None if it has something else to fill in.
fn filled(sentence: &str, username: &str, countdown: &str) -> Option<String> {
    let rest = sentence.replace("**", "").replace("$[](countdown)", "\u{1}").replace("{countdown}", "\u{1}").replace("{username}", "\u{2}");
    (!rest.contains(['{', '$'])).then(|| rest.replace('\u{1}', countdown).replace('\u{2}', username))
}

fn beside(countdown: &str) -> String { format!("{countdown} timeout remaining") }

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
type Icon = unsafe extern "C-unwind" fn(u64, u64) -> u64;

unsafe extern "C-unwind" fn icon(message: u64, theme: u64) -> u64 {
    let made = std::mem::transmute::<usize, Icon>(ORIGINAL.load(Ordering::Relaxed))(message, theme);
    let style = STYLE.load(Ordering::Relaxed);
    if style == OFF || made == 0 { return made; }
    // A panic of Vinny's own must not go into Discord's frames.
    let Some((username, countdown)) = catch_unwind(AssertUnwindSafe(|| left(message))).ok().flatten() else { return made };
    if style == IN_TOOLTIP {
        let discords = crate::typing_list::discords_text(SENTENCE.0);
        let sentence = discords.and_then(|s| filled(&s, &username, &countdown)).or_else(|| filled(SENTENCE.1, &username, &countdown)).unwrap_or_default();
        let text = crate::translation_row::string(&sentence);
        return f::<unsafe extern "C-unwind" fn(u64, *const [u64; 3]) -> u64>(TOOLTIP)(made, &text);
    }
    let Some((zoom, scale)) = row::scales() else { return made };
    let danger = crate::theme::colour("status-danger").map_or(crate::ui::Color(0.0, 0.7, 0.6, 1.0), |c| row::colour_of(c, 1.0));
    let text = Node::new().with(KIT.flex_none).px(KIT.text_size, TEXT_SIZE * scale).px(KIT.line_height, LINE_HEIGHT * scale).px(MARGIN_RIGHT, 8.0 * zoom)
        .colour(danger).text(crate::translation_row::string(&beside(&countdown)));
    Node::new().with(KIT.flex).with(KIT.flex_none).with(CENTER).child(Node(made).with(KIT.flex_none).px(MARGIN_RIGHT, 4.0 * zoom)).child(text).0
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    name_facts::install(m, slide)?;
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &RELIED)?;
    row::prepare(m, slide, &[ICON])?;
    vinny_hook::points::hookable(m, m.text_base + ICON.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + ICON.0) as usize, icon as *const () as usize)? };
    ORIGINAL.store(hook.original as usize, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tooltip_is_discords_sentence() {
        assert_eq!(filled(SENTENCE.1, "a$[](countdown)", "00h 00m 55s").unwrap(), "a$[](countdown) has 00h 00m 55s remaining in timeout.");
        assert_eq!(filled("Noch {countdown} für **{username}**", "amy", "5s").unwrap(), "Noch 5s für amy");
        assert_eq!(filled("{n, plural, one {x}}", "amy", "5s"), None);
    }

    #[test]
    fn the_text_is_vencords() { assert_eq!(beside("0h 5m 12s"), "0h 5m 12s timeout remaining"); }

    #[test]
    fn ticks_only_while_an_icon_is_on_screen() {
        let (mut s, t, sec) = (Shown::default(), Instant::now(), Duration::from_secs(1));
        assert!(s.drawn(1, t), "the first starts the thread");
        assert!(!s.drawn(2, t) && !s.drawn(1, t + sec));
        let mut both = s.tick(t + sec).unwrap();
        both.sort();
        assert_eq!(both, [1, 2]);
        assert_eq!(s.tick(t + sec * 3), Some(vec![1]), "2 was scrolled away");
        assert_eq!(s.tick(t + sec * 5), None);
        assert!(s.drawn(1, t + sec * 9), "a new one starts it again");
    }

    #[test]
    fn switching_the_style_keeps_the_new_one() {
        set_beside(true);
        set_tooltip(true);
        set_beside(false);
        assert_eq!(STYLE.load(Ordering::Relaxed), IN_TOOLTIP);
        set_tooltip(false);
        assert!(!on());
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain(RELIED).chain([ICON]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + ICON.0).unwrap();
    }
}
