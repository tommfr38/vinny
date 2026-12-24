//! Relative times ("5 hours ago") rounded down instead of to the nearest (Vencord's
//! DontRoundMyTimestamps: `moment.relativeTimeRounding(Math.floor)`).
//!
//! Research: `vault/Research/Easy Ports - Chat.md`.
//!
//! Stable 2.0.101989 [V]: Discord has one copy of moment's `relativeTime`:
//! - `+0xea1a1a4 (seconds, fine) -> {unit, has a count, count}` picks the unit and
//!   rounds, with moment's thresholds; `fine` is what `<t:...:R>` uses (seconds are
//!   counted, minutes go to 60).
//! - `+0xea1a53c (locale, length, target - now, fine)` is moment's `fromNow`, and
//!   `+0xea1a608` its `humanize` (call durations). Both only reach the text through
//!   the first one.
//! - `+0xea1b698 (age, fine)` is the next age at which the text changes, and
//!   `+0xea1b748` the last one: when Discord writes a text again. They round too.
//!
//! On, Vinny answers the first and the last two itself. For `fromNow` it also keeps
//! the difference at hand, because moment counts calendar months there: two years
//! are "2 years" on the day, though 730 days are 1.9987 average years, which rounding
//! down would show.
//!
//! Off, Discord's functions run as they were called.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

/// The unit and count, `fromNow`, the next and the last change. All replaced.
const SPLIT: Range = (0xea1a1a4, 0xea1a32c, 0x37f9295ad4925915);
const FROM_NOW: Range = (0xea1a53c, 0xea1a608, 0xfc2eaffb2149846c);
const NEXT: Range = (0xea1b698, 0xea1b748, 0x9f596579b703782f);
const LAST: Range = (0xea1b748, 0xea1b78c, 0x133dea5fbcf23592);
/// Relied on: `humanize`, and the text made from the unit and count.
const HUMANIZE: Range = (0xea1a608, 0xea1a618, 0x70e8d6e2f78fc60f);
const TEXT: Range = (0xea1b78c, 0xea1ba08, 0x56e1f8c5c5ae5aac);
const GUARDS: [Range; 6] = [SPLIT, FROM_NOW, NEXT, LAST, HUMANIZE, TEXT];

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
/// Days in 400 years, and months.
const DAYS_400Y: f64 = 146_097.0;
const MONTHS_400Y: f64 = 4_800.0;

static ON: AtomicBool = AtomicBool::new(false);
/// All four are hooked: with fewer, nothing changes.
static HOOKED: AtomicBool = AtomicBool::new(false);
static SPLIT_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static FROM_NOW_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static NEXT_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static LAST_ORIGINAL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Target - now, in seconds, while `fromNow` runs.
    static DELTA: Cell<Option<i64>> = const { Cell::new(None) };
}

/// Discord's answer: 0 seconds to 5 years; without a count it is "a minute".
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Split { unit: u64, counted: u64, count: f64 }

/// A Rust `String`, returned through x8.
#[repr(C)]
struct Text([u64; 3]);

type SplitFn = unsafe extern "C-unwind" fn(f64, u32) -> Split;
type FromNowFn = unsafe extern "C-unwind" fn(u64, u64, i64, u32) -> Text;
type ChangeFn = unsafe extern "C-unwind" fn(u64, u32) -> u64;

/// The plugin was switched on or off. Any thread. A text already written stays until
/// Discord writes it again, as in Vencord.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on || !HOOKED.load(Ordering::Relaxed) { return; }
    if let Some(app) = crate::message_row::any_app() { crate::window_refresh::soon(app); }
}

fn on() -> bool { ON.load(Ordering::Relaxed) && HOOKED.load(Ordering::Relaxed) }

/// moment's `relativeTime` with everything rounded down. `months` are the calendar
/// months, if known.
fn split(seconds: f64, fine: bool, months: Option<f64>) -> Split {
    let one = |unit| Split { unit, counted: 0, count: 0.0 };
    let some = |unit, count: f64| if count <= 1.0 { one(unit) } else { Split { unit, counted: 1, count } };
    let whole = seconds.floor();
    if !fine && whole < 45.0 { return one(0); }
    if fine && whole < 60.0 { return Split { unit: 0, counted: 1, count: whole }; }
    let minutes = (seconds / MINUTE as f64).floor();
    if minutes < if fine { 60.0 } else { 45.0 } { return some(1, minutes); }
    let hours = (seconds / HOUR as f64).floor();
    if hours < 22.0 { return some(2, hours); }
    let days = seconds / DAY as f64;
    if days.floor() < 26.0 { return some(3, days.floor()); }
    let months = months.unwrap_or(days * MONTHS_400Y / DAYS_400Y);
    if months.floor() < 11.0 { return some(4, months.floor()); }
    some(5, (months / 12.0).floor())
}

/// The next age whose text can differ. Around each month and year the calendar
/// decides, up to 3 days from the average, so there it is every hour.
/// shortcut: a month or year can show up to an hour late, ask the calendar here if that matters.
fn next(age: u64, fine: bool) -> u64 {
    // Discord also walks from change to change up to a date (`+0xa839cd0`): over ages nobody
    // waits for, once a year is enough.
    if age > 100 * 366 * DAY { return age.saturating_add(365 * DAY); }
    let at = split(age as f64, fine, None);
    match at.unit {
        0 if fine => age + 1,
        0 => 45,
        1..=3 => [MINUTE, HOUR, DAY][at.unit as usize - 1] * (at.count.max(1.0) as u64 + 1),
        _ => {
            let hour = age / HOUR * HOUR;
            let window = |unit: f64| {
                let k = (((hour as f64 - (3 * DAY) as f64) / unit).floor() + 1.0).max(2.0);
                (k, ((k * unit) as u64 - 3 * DAY) / HOUR * HOUR)
            };
            let month = DAYS_400Y / MONTHS_400Y * DAY as f64;
            let (k, mut start) = window(month);
            if k > 11.0 { start = window(month * 12.0).1; }
            start.max(hour.saturating_add(HOUR))
        }
    }
}

/// The last age, up to this one, at which the text could change.
fn last(age: u64, fine: bool) -> u64 {
    // Every year has a change, so nothing older than two matters.
    let mut at = if age > 1500 * DAY { next(age - 730 * DAY, fine) } else { 0 };
    loop {
        let then = next(at, fine);
        if then > age || then <= at { return at; }
        at = then;
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Tm { sec: i32, min: i32, hour: i32, mday: i32, mon: i32, year: i32, wday: i32, yday: i32, isdst: i32, gmtoff: i64, zone: *const u8 }

unsafe extern "C" {
    fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    fn mktime(tm: *mut Tm) -> i64;
}

fn local(at: i64) -> Option<Tm> {
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    if unsafe { localtime_r(&at, &mut tm) }.is_null() { None } else { Some(tm) }
}

/// `at` some months later, on the month's last day if it has no such day.
fn plus_months(from: &Tm, months: i64) -> Option<i64> {
    let month = i64::from(from.year) * 12 + i64::from(from.mon) + months;
    let (year, mon) = (month.div_euclid(12), month.rem_euclid(12) as i32);
    let real = year + 1900;
    let leap = real % 4 == 0 && (real % 100 != 0 || real % 400 == 0);
    let days = match mon { 1 => 28 + i32::from(leap), 3 | 5 | 8 | 10 => 30, _ => 31 };
    // mktime says a failure by -1, which is also a time; it fills in the weekday only when it worked.
    let mut tm = Tm { year: i32::try_from(year).ok()?, mon, mday: from.mday.min(days), isdst: -1, wday: -1, ..*from };
    let at = unsafe { mktime(&mut tm) };
    (tm.wday != -1).then_some(at)
}

/// moment's `momentsDifference` in months: whole ones by the local calendar, and the
/// rest in average ones.
fn calendar_months(a: i64, b: i64) -> Option<f64> {
    let (from, to) = (a.min(b), a.max(b));
    let (first, second) = (local(from)?, local(to)?);
    let mut months = (i64::from(second.year) - i64::from(first.year)) * 12 + i64::from(second.mon - first.mon);
    if plus_months(&first, months)? > to { months -= 1; }
    let rest = (to - plus_months(&first, months)?) as f64;
    Some(months as f64 + rest / DAY as f64 * MONTHS_400Y / DAYS_400Y)
}

fn known_months(seconds: f64) -> Option<f64> {
    let delta = DELTA.get()?;
    if delta.unsigned_abs() as f64 != seconds || seconds < (26 * DAY) as f64 { return None; }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    calendar_months(now, now.checked_add(delta)?)
}

unsafe extern "C-unwind" fn split_hook(seconds: f64, fine: u32) -> Split {
    if on() { return split(seconds, fine != 0, known_months(seconds)); }
    let original: SplitFn = unsafe { std::mem::transmute(SPLIT_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(seconds, fine) }
}

/// Forgets the difference again, however `fromNow` ends.
struct Forget;
impl Drop for Forget {
    fn drop(&mut self) { DELTA.set(None); }
}

unsafe extern "C-unwind" fn from_now_hook(locale: u64, length: u64, delta: i64, fine: u32) -> Text {
    let original: FromNowFn = unsafe { std::mem::transmute(FROM_NOW_ORIGINAL.load(Ordering::Relaxed)) };
    let _forget = on().then(|| { DELTA.set(Some(delta)); Forget });
    unsafe { original(locale, length, delta, fine) }
}

unsafe extern "C-unwind" fn next_hook(age: u64, fine: u32) -> u64 {
    if on() { return next(age, fine != 0).max(age.saturating_add(1)); }
    let original: ChangeFn = unsafe { std::mem::transmute(NEXT_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(age, fine) }
}

unsafe extern "C-unwind" fn last_hook(age: u64, fine: u32) -> u64 {
    if on() { return last(age, fine != 0); }
    let original: ChangeFn = unsafe { std::mem::transmute(LAST_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(age, fine) }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    let hooks: [(Range, usize, &AtomicU64); 4] = [
        (FROM_NOW, from_now_hook as *const () as usize, &FROM_NOW_ORIGINAL),
        (NEXT, next_hook as *const () as usize, &NEXT_ORIGINAL),
        (LAST, last_hook as *const () as usize, &LAST_ORIGINAL),
        (SPLIT, split_hook as *const () as usize, &SPLIT_ORIGINAL),
    ];
    for (range, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, with, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, with)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: Split = Split { unit: 9, counted: 0, count: 0.0 };
    fn one(unit: u64) -> Split { Split { unit, ..N } }
    fn some(unit: u64, count: f64) -> Split { Split { unit, counted: 1, count } }
    fn at(year: i32, mon: i32, mday: i32, hour: i32) -> i64 {
        let mut tm: Tm = unsafe { std::mem::zeroed() };
        (tm.year, tm.mon, tm.mday, tm.hour, tm.isdst) = (year - 1900, mon - 1, mday, hour, -1);
        unsafe { mktime(&mut tm) }
    }

    #[test]
    fn rounds_down_with_moments_thresholds() {
        let fine = |s: u64| split(s as f64, true, None);
        assert_eq!(fine(0), some(0, 0.0));
        assert_eq!(fine(59), some(0, 59.0));
        assert_eq!(fine(119), one(1));
        assert_eq!(fine(120), some(1, 2.0));
        assert_eq!(fine(59 * 60 + 59), some(1, 59.0));
        assert_eq!(fine(2 * HOUR - 1), one(2));
        assert_eq!(fine(5 * HOUR + 45 * 60), some(2, 5.0));
        assert_eq!(fine(22 * HOUR), one(3));
        assert_eq!(fine(2 * DAY), some(3, 2.0));
        assert_eq!(fine(26 * DAY), one(4));
        assert_eq!(fine(239_850_000), some(5, 7.0));
        let coarse = |s: u64| split(s as f64, false, None);
        assert_eq!(coarse(44), one(0));
        assert_eq!(coarse(45), one(1));
        assert_eq!(coarse(45 * 60), one(2));
    }

    #[test]
    fn months_and_years_change_on_the_day() {
        let two = calendar_months(at(2023, 3, 10, 12), at(2025, 3, 10, 12)).unwrap();
        assert_eq!(two, 24.0);
        assert_eq!(split((731 * DAY) as f64, true, Some(two)), some(5, 2.0));
        let almost = calendar_months(at(2025, 3, 10, 11), at(2023, 3, 10, 12)).unwrap();
        assert!(almost > 23.9 && almost < 24.0);
        // The 31st and a month without one.
        assert_eq!(calendar_months(at(2025, 1, 31, 8), at(2025, 2, 28, 8)).unwrap(), 1.0);
        assert_eq!(calendar_months(at(2024, 1, 31, 8), at(2024, 2, 29, 8)).unwrap(), 1.0);
        assert!(calendar_months(at(2024, 1, 31, 8), at(2024, 2, 28, 8)).unwrap() < 1.0);
    }

    /// Every change of the text is at an age that `next` names, months and years within
    /// the hour before it.
    #[test]
    fn a_text_is_written_again_when_it_changes() {
        for fine in [false, true] {
            for then in [at(2019, 1, 31, 23), at(2020, 2, 29, 5), at(2021, 8, 15, 12), at(2022, 12, 1, 0)] {
                let text = |age: u64| split(age as f64, fine, calendar_months(then, then + age as i64));
                let mut age = 0;
                while age < 5 * 366 * DAY {
                    let until = next(age, fine);
                    assert!(until > age);
                    if text(until - 1) != text(age) { assert!(age > 26 * DAY && until - age <= HOUR, "{fine} {age} {until}"); }
                    age = until;
                }
            }
        }
    }

    #[test]
    fn last_is_the_change_before_next() {
        for fine in [false, true] {
            let (mut changes, mut age) = (vec![0], 0);
            while age < 9 * 366 * DAY { age = next(age, fine); changes.push(age); }
            for w in changes.windows(2) {
                assert_eq!(last(w[0], fine), w[0]);
                assert_eq!(last(w[1] - 1, fine), w[0]);
                assert_eq!(next(w[1] - 1, fine), w[1]);
            }
        }
        // Far away it stays quick, and nothing overflows.
        let (mut age, mut steps) = (0, 0);
        while age < 8_640_000_000_000 { age = next(age, true); steps += 1; }
        assert!(steps < 1_000_000, "{steps}");
        for age in [8_640_000_000_000, u64::MAX] { assert!(last(age, true) <= age); next(age, true); }
    }

    #[test]
    #[ignore = "needs the frozen 2.0.101989 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [SPLIT, FROM_NOW, NEXT, LAST] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
