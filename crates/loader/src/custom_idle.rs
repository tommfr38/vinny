//! CustomIdle: how long until Discord calls you idle, and staying idle until you say otherwise
//! (Vencord's customIdle).
//!
//! Research: `vault/Research/Idle Counter Preview Jump.md`.
//!
//! Stable 2.0.102170 [V]:
//! - `+0xbc1402c` (out, app, what, why) is the one place your idle state is set: what 1 sets it,
//!   0 clears it (you are back), 2 leaves it and only tells the server again.
//! - Discord's 10 minutes are built into three places (`+0xbc128b0`, `+0xbc13554`, `+0xbb43550`,
//!   each beside a 10 s test value that is left alone), and the timer task started by the first
//!   two keeps its own copy 0x20 bytes in (`+0xbc141bc`), read on every poll (`+0xba65640`).
//! - The phone notifications' "away" time is another one (`+0xbc13ac4`, Discord's own setting,
//!   10 minutes at most) and is left alone, as Vencord's. But Discord also counts you away as soon
//!   as you are idle (`+0xbc12a9c`); Vencord separates the two, and so does this.
//! - Coming back after sleep or a locked screen clears the idle state directly (`+0xbb436a4`).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::settings_page::Element;
use crate::ui;

type Range = (u64, u64, u64);

/// (out, app, what, why). Replaced.
const SET: Range = (0xbc1402c, 0xbc141bc, 0x6846615c17250b4d);
/// (task, async context) -> 0 when done, 1 when not yet: the timer. Replaced.
const TIMER: Range = (0xba65640, 0xba668e0, 0x44955c506b05d906);
/// Patched: the presence update, the activity report and the power event.
const PATCHED: [Range; 3] = [
    (0xbc12780, 0xbc130dc, 0xce52f87d0019c602),
    (0xbc13500, 0xbc139f0, 0x8769928ab78801e9),
    (0xbb43400, 0xbb4390c, 0xc831fdae57a81071),
];

/// Discord's 10 minutes, and its test value beside it.
const DISCORDS: u64 = 600_000;
const DISCORDS_TEST: u64 = 10_000;
/// "0 = never": the largest the two instructions hold, 49 days.
const NEVER: u32 = u32::MAX;
/// Where the timer task keeps its time.
const TASK_TIME: u64 = 0x20;

const NOP: u32 = 0xd503201f;
/// `movz wN, #lo` and `movk wN, #hi, lsl #16` for `ms` in wN.
fn load(register: u32, ms: u32) -> [u32; 2] {
    [0x5280_0000 | (ms & 0xffff) << 5 | register, 0x72a0_0000 | (ms >> 16) << 5 | register]
}

/// The three loads of the 10 minutes, and their register.
const TIMES: [(u64, u32); 3] = [(0xbc128b0, 9), (0xbc13554, 8), (0xbb43550, 8)];
/// `cbnz x28, +0x34`: idle, so away.
const IDLE_IS_AWAY: (u64, u32) = (0xbc12a9c, 0xb500_01bc);
/// `str xzr, [x19, #0x18]`: back from sleep, so not idle.
const BACK_FROM_SLEEP: (u64, u32) = (0xbb436a4, 0xf900_0e7f);

/// What the plugin wants: off, or the idle time in ms and whether to stay idle.
static ON: AtomicBool = AtomicBool::new(false);
static TIME: AtomicU32 = AtomicU32::new(DISCORDS as u32);
static REMAIN: AtomicBool = AtomicBool::new(false);
/// Whether Discord has you as idle now.
static IDLE: AtomicBool = AtomicBool::new(false);
/// The bar is up.
static NOTICE: AtomicBool = AtomicBool::new(false);
/// The bar was closed, or its button pressed: not shown again for this idle time.
static SEEN: AtomicBool = AtomicBool::new(false);
/// "Exit idle" was pressed: the next sign of you ends the idle time.
static EXIT: AtomicBool = AtomicBool::new(false);

static SLIDE: AtomicU64 = AtomicU64::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static SET_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TIMER_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// The words in Discord's code now, in [`words`]' order.
static NOW: std::sync::Mutex<Option<[u32; 8]>> = std::sync::Mutex::new(None);

/// The tweak's settings: `custom-idle:<minutes>:<0|1 remain>`.
pub fn settings(id: &str) -> Option<(u32, bool)> {
    let (minutes, remain) = id.strip_prefix("custom-idle:")?.split_once(':')?;
    Some((minutes.parse().ok()?, remain == "1"))
}

/// The idle time for so many minutes.
fn ms(minutes: u32) -> u32 {
    if minutes == 0 { NEVER } else { (minutes as u64 * 60_000).min(NEVER as u64) as u32 }
}

/// The patched words for a wish, in the order of [`places`].
fn words(wish: Option<(u32, bool)>) -> [u32; 8] {
    let time = wish.map_or(DISCORDS as u32, |(m, _)| ms(m));
    let mut out = [0; 8];
    for (i, (_, register)) in TIMES.into_iter().enumerate() {
        out[2 * i..2 * i + 2].copy_from_slice(&load(register, time));
    }
    out[6] = if wish.is_some() { NOP } else { IDLE_IS_AWAY.1 };
    out[7] = if wish.is_some_and(|(_, remain)| remain) { NOP } else { BACK_FROM_SLEEP.1 };
    out
}

/// Where each word of [`words`] goes (as in the file, from the start of the code).
fn places() -> [u64; 8] {
    [TIMES[0].0, TIMES[0].0 + 4, TIMES[1].0, TIMES[1].0 + 4, TIMES[2].0, TIMES[2].0 + 4, IDLE_IS_AWAY.0, BACK_FROM_SLEEP.0]
}

/// The plugin was started (`Some`) or stopped. Any thread.
pub fn set(wish: Option<(u32, bool)>) {
    ON.store(wish.is_some(), Ordering::Relaxed);
    TIME.store(wish.map_or(DISCORDS as u32, |(m, _)| ms(m)), Ordering::Relaxed);
    REMAIN.store(wish.is_some_and(|(_, r)| r), Ordering::Relaxed);
    if !wish.is_some_and(|(_, r)| r) {
        SEEN.store(false, Ordering::Relaxed);
        EXIT.store(false, Ordering::Relaxed);
        if NOTICE.swap(false, Ordering::Relaxed) { redraw_soon(); }
    }
    apply();
}

/// Makes Discord's code say what is wanted now.
fn apply() {
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    if !READY.load(Ordering::Relaxed) { return; }
    let wish = ON.load(Ordering::Relaxed).then(|| {
        let time = TIME.load(Ordering::Relaxed);
        (if time == NEVER { 0 } else { time / 60_000 }, REMAIN.load(Ordering::Relaxed))
    });
    let (from, to) = (now.unwrap_or_else(|| words(None)), words(wish));
    let mut done = from;
    for (i, at) in places().into_iter().enumerate() {
        if from[i] == to[i] { continue; }
        let address = (SLIDE.load(Ordering::Relaxed) + at) as usize;
        match unsafe { vinny_hook::inline::patch_word(address, from[i], to[i]) } {
            Ok(()) => done[i] = to[i],
            // Never guess around a changed instruction (D20).
            Err(e) => {
                READY.store(false, Ordering::Relaxed);
                crate::log(&format!("custom idle: stopped at +{at:#x}: {e}"));
                break;
            }
        }
    }
    if done != from {
        crate::log(&format!("custom idle: {}", match wish {
            None => "Discord's own 10 minutes are back".into(),
            Some((0, _)) => "never idle by time".into(),
            Some((m, _)) => format!("idle after {m} min"),
        }));
    }
    *now = Some(done);
}

/// What the timer's own copy of the time should be, or `None` if it isn't one Vinny knows.
fn timer_time(current: u64, wanted: u32, last: u64) -> Option<u64> {
    if current == DISCORDS_TEST { return None; }
    (current == DISCORDS || current == last).then_some(wanted as u64)
}

type Timer = unsafe extern "C-unwind" fn(u64, u64) -> u64;
unsafe extern "C-unwind" fn timer(task: u64, context: u64) -> u64 {
    // What the last poll wrote: the task keeps it, and no other task has a value of its own.
    static LAST: AtomicU64 = AtomicU64::new(DISCORDS);
    static BEFORE: AtomicU64 = AtomicU64::new(DISCORDS);
    if task != 0 {
        let at = (task + TASK_TIME) as *mut u64;
        let current = unsafe { at.read() };
        let wanted = TIME.load(Ordering::Relaxed);
        // Another account's task may still have the value from before the last change.
        let known = timer_time(current, wanted, LAST.load(Ordering::Relaxed)).or_else(|| timer_time(current, wanted, BEFORE.load(Ordering::Relaxed)));
        if let Some(new) = known.filter(|&new| new != current) {
            unsafe { at.write(new) };
            if LAST.swap(new, Ordering::Relaxed) != new { BEFORE.store(current, Ordering::Relaxed); }
            crate::log("custom idle: the running timer has the new time");
        }
    }
    let original: Timer = unsafe { std::mem::transmute(TIMER_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(task, context) }
}

/// What to pass on for `what`, and whether the bar is now to be shown.
fn decide(what: u8, on_and_remain: bool) -> (u8, bool) {
    match what {
        1 => {
            // A new idle time asks again.
            if !IDLE.swap(true, Ordering::Relaxed) {
                SEEN.store(false, Ordering::Relaxed);
                EXIT.store(false, Ordering::Relaxed);
            }
            (what, false)
        }
        0 if on_and_remain && IDLE.load(Ordering::Relaxed) && !EXIT.load(Ordering::Relaxed) => {
            (2, !SEEN.load(Ordering::Relaxed) && !NOTICE.swap(true, Ordering::Relaxed))
        }
        0 => {
            IDLE.store(false, Ordering::Relaxed);
            EXIT.store(false, Ordering::Relaxed);
            NOTICE.store(false, Ordering::Relaxed);
            (what, false)
        }
        _ => (what, false),
    }
}

type Set = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64;
unsafe extern "C-unwind" fn set_idle(out: u64, app: u64, what: u64, why: u64) -> u64 {
    let (pass, show) = decide(what as u8, ON.load(Ordering::Relaxed) && REMAIN.load(Ordering::Relaxed));
    if show {
        crate::log("custom idle: you're back; staying idle until Exit idle");
        redraw_soon();
    }
    let original: Set = unsafe { std::mem::transmute(SET_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(out, app, what & !0xff | pass as u64, why) }
}

/// Every window draws again, from the main queue.
fn redraw_soon() {
    dispatch2::DispatchQueue::main().exec_async(|| {
        for (window, app) in crate::question::windows() { unsafe { crate::question::redraw(window, app) }; }
    });
}

// ------------------------------------------------------------------ the bar

const TAG: u64 = 0x4944_4c45_0000_0000;
const EXIT_IDLE: u64 = TAG | 1;
const CLOSE: u64 = TAG | 2;
/// A press on the bar itself does nothing.
const BAR: u64 = TAG | 3;
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// A press on the bar, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    if action == BAR { return; }
    press(action);
    crate::log(if action == EXIT_IDLE { "custom idle: Exit idle" } else { "custom idle: bar closed, staying idle" });
    unsafe { crate::question::redraw(window, app) };
    redraw_soon();
}

fn press(action: u64) {
    NOTICE.store(false, Ordering::Relaxed);
    SEEN.store(true, Ordering::Relaxed);
    if action == EXIT_IDLE { EXIT.store(true, Ordering::Relaxed); }
}

const WHITE: ui::Color = ui::Color(0.0, 0.0, 1.0, 1.0);
/// Discord's default notice colour, its brand blue.
const BLUE: ui::Color = ui::Color(0.653, 0.835, 0.649, 1.0);

/// The window's content, under Vencord's notice bar while it is up.
///
/// # Safety
/// While the window's root draws, with the UI builders on.
pub unsafe fn with_notice(element: Element) -> Element { unsafe {
    if !NOTICE.load(Ordering::Relaxed) || !ui::enabled() { return element; }
    let mut screen = ui::div();
    ui::style(&mut screen).cover().flex_column();
    let mut bar = ui::div();
    ui::style(&mut bar).flex_row().center().justify_center().gap(12.0).height(36.0).keep_size().background(BLUE).text_color(WHITE).text_size(14.0).medium();
    ui::block_mouse(&mut bar);
    ui::on_press(&mut bar, BAR);
    let mut words = ui::div();
    ui::add_text(&mut words, "Welcome back! Click the button to go online. Click the X to stay idle until reload.");
    ui::add_div(&mut bar, words);
    let mut button = ui::div();
    ui::style(&mut button).padding_sides(2.0, 12.0).radius(4.0).border(1.0, WHITE);
    ui::add_text(&mut button, "Exit idle");
    ui::block_mouse(&mut button);
    ui::on_press(&mut button, EXIT_IDLE);
    ui::add_div(&mut bar, button);
    let mut cross = ui::div();
    ui::style(&mut cross).absolute().top(8.0).right(12.0).size(20.0, 20.0).center().justify_center();
    ui::add_icon(&mut cross, "icons/XLarge.svg", 16.0, WHITE);
    ui::block_mouse(&mut cross);
    ui::on_press(&mut cross, CLOSE);
    ui::add_div(&mut bar, cross);
    ui::add_div(&mut screen, bar);
    let mut rest = ui::div();
    ui::style(&mut rest).grow().can_shrink().min_height(0.0).flex_column();
    ui::add_element(&mut rest, element);
    ui::add_div(&mut screen, rest);
    ui::finish(screen)
} }

/// Runs before Discord's main, like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in PATCHED.into_iter().chain([SET, TIMER]) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    let hooks: [(Range, usize, &AtomicU64); 2] = [
        (SET, set_idle as *const () as usize, &SET_ORIGINAL),
        (TIMER, timer as *const () as usize, &TIMER_ORIGINAL),
    ];
    for (range, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    SLIDE.store(m.text_base + slide, Ordering::Relaxed);
    READY.store(true, Ordering::Relaxed);
    // The plugin may have started before Discord's code was found.
    apply();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_times_are_written_as_discords_own() {
        assert_eq!(load(9, DISCORDS as u32), [0x5284_f809, 0x72a0_0129]);
        assert_eq!(load(8, DISCORDS as u32), [0x5284_f808, 0x72a0_0128]);
        assert_eq!((ms(0), ms(1), ms(60)), (NEVER, 60_000, 3_600_000));
        assert_eq!(words(None)[6..], [IDLE_IS_AWAY.1, BACK_FROM_SLEEP.1]);
        assert_eq!(words(Some((10, false)))[6..], [NOP, BACK_FROM_SLEEP.1]);
        assert_eq!(words(Some((10, true)))[6..], [NOP, NOP]);
        assert_eq!(words(Some((10, true)))[..6], words(None)[..6]);
        assert_eq!(settings("custom-idle:5:1"), Some((5, true)));
        assert_eq!(settings("custom-idle:0:0"), Some((0, false)));
        assert_eq!(settings("custom-idle:x:0"), None);
    }

    #[test]
    fn only_a_time_vinny_knows_is_changed_in_the_timer() {
        assert_eq!(timer_time(DISCORDS, 60_000, DISCORDS), Some(60_000));
        assert_eq!(timer_time(60_000, DISCORDS as u32, 60_000), Some(DISCORDS), "switched off");
        assert_eq!(timer_time(DISCORDS_TEST, 60_000, DISCORDS), None);
        assert_eq!(timer_time(12345, 60_000, DISCORDS), None);
    }

    #[test]
    fn idle_stays_until_exit_and_off_discord_decides() {
        // Not idle: coming back is Discord's.
        assert_eq!(decide(0, true), (0, false));
        assert_eq!(decide(1, true), (1, false));
        assert_eq!(decide(0, true), (2, true), "kept, and the bar asks");
        assert_eq!(decide(0, true), (2, false), "once");
        press(CLOSE);
        assert_eq!(decide(0, true), (2, false), "closed: idle, and not asked again");
        press(EXIT_IDLE);
        assert_eq!(decide(0, true), (0, false));
        // Off, or not to remain: Discord's own.
        assert_eq!(decide(1, false), (1, false));
        assert_eq!(decide(0, false), (0, false));
        assert_eq!(decide(2, true), (2, false));
        let other = [crate::question::owns, crate::server_list::owns, crate::pin_dms::owns, crate::drive_upload::owns];
        for a in [EXIT_IDLE, CLOSE, BAR] { assert!(owns(a) && !other.iter().any(|o| o(a))); }
    }

    /// Needs the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in PATCHED.into_iter().chain([SET, TIMER]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [SET, TIMER] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        for (place, word) in places().into_iter().zip(words(None)) { assert_eq!(at(place), word, "+{place:#x}"); }
    }
}
