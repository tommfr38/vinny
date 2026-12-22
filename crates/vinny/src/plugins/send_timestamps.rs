//! SendTimestamps (port of Vencord's text shortcut): write a time in backticks, like
//! `` `13:37` `` or `` `3:51 PM` ``, and it is sent as a Discord timestamp (`<t:UNIX:t>`)
//! for the next moment that time shows on your clock.
//!
//! Vencord's chat-bar button and its "Timestamp Picker" are the loader's (`composer.rs`,
//! `timestamp_picker.rs`).
//!
//! Everything follows Vencord's `parseTime` and the way V8 reads the date string it builds:
//! `new Date("Thu Dec 17 2026 13:37")`. V8's rules for that string are on [`parse_clock`].

use crate::core::{Category, Clock, Config, Ctx, Opt, OptKind, Plugin, Verdict};

/// What V8's legacy date parser makes of the time part of `<today> <time>`, where `time` is
/// what Vencord's regex lets through, after `.replace(/(\d)(AM|PM)$/i, "$1 $2")`: `H:MM` or
/// `HH:MM`, then maybe a space, then maybe AM or PM (any case).
/// Returns the seconds after midnight (86400 for "24:00": tomorrow's midnight), or `None` for
/// an Invalid Date. Found by running V8 over every hour 0–99, minute 0–99 and suffix:
/// - a minute of 60 to 99 counts as 0 (no error);
/// - with AM or PM the hour must be 0 to 12 (0 and 12 are both "12"): AM keeps `hour % 12`,
///   PM adds 12 to it;
/// - without, the hour is 0 to 23, or 24 when the minute is (or counts as) 0.
fn parse_clock(time: &str) -> Option<i64> {
    let b = time.as_bytes();
    let hour_len = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if !(1..=2).contains(&hour_len) || b.get(hour_len) != Some(&b':') { return None; }
    let hour: i64 = time[..hour_len].parse().ok()?;
    let rest = &time[hour_len + 1..];
    if rest.len() < 2 || !rest.as_bytes()[..2].iter().all(u8::is_ascii_digit) { return None; }
    let minute: i64 = rest[..2].parse().ok()?;
    let minute = if minute >= 60 { 0 } else { minute };
    let tail = rest[2..].trim_start_matches(' ');
    let hour = match tail.to_ascii_lowercase().as_str() {
        "" => match hour { 0..=23 => hour, 24 if minute == 0 => 24, _ => return None },
        "am" if hour <= 12 => hour % 12,
        "pm" if hour <= 12 => hour % 12 + 12,
        _ => return None,
    };
    Some(hour * 3600 + minute * 60)
}

/// `Date`'s way back from local fields to an instant (ECMAScript's `UTC(t)`): a wall time that
/// happens twice (clocks going back) is the first one, and one that never happens (clocks
/// going forward) is read with the offset from before the change, so it lands after the gap.
/// `local` and the result are seconds; `offset` is the zone's offset in seconds at an instant.
pub fn local_to_utc(local: i64, offset: &dyn Fn(i64) -> i64) -> i64 {
    let before = offset(local - 86_400);
    let first = local - before;
    if offset(first) == before { return first; }
    let after = offset(local + 86_400);
    let second = local - after;
    if offset(second) == after { return second; }
    first
}

/// Vencord's `parseTime(time)` for `time` = a backticked match: `<t:UNIX:t>`, or the match
/// itself when the time isn't one (`24:30`, `13:00 PM`).
pub fn parse_time(time: &str, clock: &Clock) -> String {
    let Some(inner) = time.strip_prefix('`').and_then(|t| t.strip_suffix('`')) else { return time.into() };
    // `.replace(/(\d)(AM|PM)$/i, "$1 $2")` only changes the text, never what V8 makes of it:
    // "1:37PM" and "1:37 PM" read the same, so parse_clock accepts both.
    let Some(secs) = parse_clock(inner) else { return time.into() };
    let offset = |t: i64| i64::from((clock.offset_min)(u64::try_from(t).unwrap_or(0) * 1000).unwrap_or(0)) * 60;
    let now_ms = i64::try_from(clock.now_ms).unwrap_or(i64::MAX);
    // `new Date().toDateString()`: today on the user's clock.
    let today = (now_ms.div_euclid(1000) + offset(now_ms.div_euclid(1000))).div_euclid(86_400);
    let mut at = local_to_utc(today * 86_400 + secs, &offset);
    // `if (Date.now() > date.getTime()) date.setDate(date.getDate() + 1)`: the same wall time
    // tomorrow, taken from the date's own fields (so a time moved by a gap stays moved).
    if now_ms > at.saturating_mul(1000) {
        at = local_to_utc(at + offset(at) + 86_400, &offset);
    }
    format!("<t:{at}:t>")
}

/// Whether a `\d{1,2}:\d{2} ?(?:AM|PM)?` between backticks starts at `from`; returns the end
/// (one past the closing backtick).
fn time_at(text: &str, from: usize) -> Option<usize> {
    let b = text.as_bytes();
    if b.get(from) != Some(&b'`') { return None; }
    let mut i = from + 1;
    let digits = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    if !(1..=2).contains(&digits) { return None; }
    i += digits;
    if b.get(i) != Some(&b':') { return None; }
    i += 1;
    if !(b.get(i).is_some_and(u8::is_ascii_digit) && b.get(i + 1).is_some_and(u8::is_ascii_digit)) { return None; }
    i += 2;
    if b.get(i) == Some(&b' ') { i += 1; }
    if b.get(i..i + 2).is_some_and(|m| m.eq_ignore_ascii_case(b"am") || m.eq_ignore_ascii_case(b"pm")) { i += 2; }
    (b.get(i) == Some(&b'`')).then_some(i + 1)
}

/// `content.replace(/`\d{1,2}:\d{2} ?(?:AM|PM)?`/gi, parseTime)`; `None` if nothing changed.
pub fn rewrite(text: &str, clock: &Clock) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let (mut done, mut i) = (0, 0);
    while let Some(rel) = text[i..].find('`') {
        let start = i + rel;
        match time_at(text, start) {
            Some(end) => {
                out.push_str(&text[done..start]);
                out.push_str(&parse_time(&text[start..end], clock));
                done = end;
                i = end;
            }
            None => i = start + 1,
        }
    }
    if done == 0 && out.is_empty() { return None; }
    out.push_str(&text[done..]);
    (out != text).then_some(out)
}

pub struct SendTimestamps;

impl Plugin for SendTimestamps {
    fn name(&self) -> &'static str { "SendTimestamps" }
    fn description(&self) -> &'static str { "Send timestamps easily via chat box button & text shortcuts: write a time like `13:37` (with the backticks) and it is sent as a timestamp in your time zone" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("sendTimestamps") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "replaceMessageContents", title: "Replace timestamps in message contents", description: "Replace timestamps in message contents", kind: OptKind::Bool(true) }]
    }
    // Vencord's listener is for sends only: an edit keeps its backticked times.
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hook_send(0) }
    fn on_send_at(&self, _: u16, text: &str, clock: &Clock, cfg: &Config) -> Verdict {
        if !cfg.bool("replaceMessageContents") { return Verdict::Keep; }
        rewrite(text, clock).map_or(Verdict::Keep, Verdict::Replace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iso(y: i64, mo: i64, d: i64, h: i64, mi: i64) -> u64 {
        // days from civil (Howard Hinnant), enough for the tests
        let (y, m) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * m + 2) / 5 + d - 1;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        ((days * 86_400 + h * 3600 + mi * 60) * 1000) as u64
    }
    fn utc(_: u64) -> Option<i32> { Some(0) }
    /// Europe/Berlin in 2026: +1 h, +2 h from 2026-03-29 01:00 UTC to 2026-10-25 01:00 UTC.
    fn berlin(ms: u64) -> Option<i32> { Some(if (iso(2026, 3, 29, 1, 0)..iso(2026, 10, 25, 1, 0)).contains(&ms) { 120 } else { 60 }) }
    /// America/New_York in 2026: -5 h, -4 h from 2026-03-08 07:00 UTC to 2026-11-01 06:00 UTC.
    fn new_york(ms: u64) -> Option<i32> { Some(if (iso(2026, 3, 8, 7, 0)..iso(2026, 11, 1, 6, 0)).contains(&ms) { -240 } else { -300 }) }

    fn at(now: u64, zone: &'static (dyn Fn(u64) -> Option<i32> + 'static)) -> Clock<'static> { Clock::fixed(now, zone) }

    // The expectations come from running Vencord's `parseTime` (src/plugins/sendTimestamps)
    // in node with `TZ` set and `Date` pinned to the same moment.

    #[test]
    fn a_time_today_or_tomorrow_if_it_has_passed() {
        let c = at(iso(2026, 12, 17, 10, 0), &utc);
        assert_eq!(rewrite("meet at `13:37`!", &c).as_deref(), Some("meet at <t:1797514620:t>!"));
        assert_eq!(rewrite("`9:05`", &c).as_deref(), Some("<t:1797584700:t>"), "passed today: tomorrow");
        assert_eq!(rewrite("`10:00`", &at(iso(2026, 12, 17, 10, 0), &utc)).as_deref(), Some("<t:1797501600:t>"), "right now is not past");
        assert_eq!(rewrite("`3:15 PM` `3:15PM` `3:15 pm`", &c).as_deref(), Some("<t:1797520500:t> <t:1797520500:t> <t:1797520500:t>"));
        // In your zone: 13:37 on a Berlin clock is 12:37 UTC.
        assert_eq!(rewrite("`13:37`", &at(iso(2026, 12, 17, 10, 0), &berlin)).as_deref(), Some("<t:1797511020:t>"));
    }

    #[test]
    fn times_v8_reads_oddly() {
        let c = at(iso(2026, 12, 17, 10, 0), &utc);
        let t = |s: &str| rewrite(s, &c);
        // Hour 24 is tomorrow's midnight; a minute of 60-99 counts as 0 (V8 doesn't complain).
        assert_eq!(t("`24:00`").as_deref(), Some("<t:1797552000:t>"));
        assert_eq!(t("`24:01`"), None, "Invalid Date: left as typed");
        assert_eq!(t("`23:60`").as_deref(), Some("<t:1797548400:t>"));
        assert_eq!(t("`1:99`").as_deref(), Some("<t:1797555600:t>"));
        assert_eq!(t("`25:00`"), None);
        // AM/PM: hours 0 to 12.
        assert_eq!(t("`12:00 AM`").as_deref(), Some("<t:1797552000:t>"));
        assert_eq!(t("`0:13PM`").as_deref(), Some("<t:1797509580:t>"), "0 PM is 12 PM");
        assert_eq!(t("`13:00 PM`"), None);
        assert_eq!(t("`24:00 AM`"), None);
        // A space after the time without AM/PM is fine.
        assert_eq!(t("`3:51 `").as_deref(), Some("<t:1797565860:t>"));
    }

    #[test]
    fn what_the_shortcut_matches() {
        let c = at(iso(2026, 12, 17, 10, 0), &utc);
        // Without backticks, with more digits, or with two spaces: left alone.
        for s in ["13:37", "<t:13:37>", "<t:2026-12-31 20:00>", "`123:45`", "`1:2`", "`1:23  PM`", "`1:23 P`", "``", "`", "`1:23", "1:23`"] {
            assert_eq!(rewrite(s, &c), None, "{s}");
        }
        // Several in one message; backticks around text are kept.
        assert_eq!(rewrite("`code` `11:00` and `12:00`", &c).as_deref(), Some("`code` <t:1797505200:t> and <t:1797508800:t>"));
        // Back to back: the closing backtick of one is not the opening of the next.
        assert_eq!(rewrite("`11:00``12:00`", &c).as_deref(), Some("<t:1797505200:t><t:1797508800:t>"));
        // Unicode around it.
        assert_eq!(rewrite("é`11:00`😀", &c).as_deref(), Some("é<t:1797505200:t>😀"));
    }

    #[test]
    fn daylight_saving() {
        // Berlin, clocks go forward 2026-03-29 02:00 -> 03:00. 02:30 doesn't exist: V8 reads it as 03:30.
        let berlin_at = |now| at(now, &berlin);
        assert_eq!(rewrite("`02:30`", &berlin_at(iso(2026, 3, 29, 0, 0))).as_deref(), Some("<t:1774747800:t>"));
        assert_eq!(rewrite("`02:30`", &berlin_at(iso(2026, 3, 28, 12, 0))).as_deref(), Some("<t:1774747800:t>"), "tomorrow is the gap day");
        // Already past today (03:30 CEST), tomorrow from the moved time: 03:30 CEST, not 02:30.
        assert_eq!(rewrite("`02:30`", &berlin_at(iso(2026, 3, 29, 5, 0))).as_deref(), Some("<t:1774834200:t>"));
        assert_eq!(rewrite("`01:30 AM`", &berlin_at(iso(2026, 3, 29, 5, 0))).as_deref(), Some("<t:1774827000:t>"));
        // Clocks go back 2026-10-25 03:00 -> 02:00: 02:30 happens twice, V8 takes the first.
        assert_eq!(rewrite("`02:30`", &berlin_at(iso(2026, 10, 25, 0, 30))).as_deref(), Some("<t:1792888200:t>"), "exactly now: not past");
        assert_eq!(rewrite("`02:30`", &berlin_at(iso(2026, 10, 25, 0, 31))).as_deref(), Some("<t:1792978200:t>"));
        assert_eq!(rewrite("`02:30`", &berlin_at(iso(2026, 10, 24, 12, 0))).as_deref(), Some("<t:1792888200:t>"));
        // New York, clocks go forward 2026-03-08 02:00 -> 03:00; the gap day is today, then tomorrow.
        let ny = |now| at(now, &new_york);
        assert_eq!(rewrite("`02:30`", &ny(iso(2026, 3, 8, 6, 0))).as_deref(), Some("<t:1772955000:t>"));
        assert_eq!(rewrite("`02:30`", &ny(iso(2026, 3, 7, 20, 0))).as_deref(), Some("<t:1772955000:t>"));
        assert_eq!(rewrite("`02:30`", &ny(iso(2026, 3, 8, 12, 0))).as_deref(), Some("<t:1773041400:t>"));
        // Clocks go back 2026-11-01 02:00 -> 01:00: 01:30 happens twice; V8 takes the first.
        assert_eq!(rewrite("`01:30`", &ny(iso(2026, 11, 1, 5, 30))).as_deref(), Some("<t:1793511000:t>"));
        assert_eq!(rewrite("`01:30`", &ny(iso(2026, 11, 1, 5, 31))).as_deref(), Some("<t:1793601000:t>"));
    }

    #[test]
    fn only_sends_and_only_when_switched_on() {
        let p = SendTimestamps;
        let plugin: &dyn Plugin = &p;
        let mut cfg = Config::new(&plugin.options(), None);
        let c = at(iso(2026, 12, 17, 10, 0), &utc);
        assert_eq!(plugin.on_send_at(0, "`11:00`", &c, &cfg), Verdict::Replace("<t:1797505200:t>".into()));
        assert_eq!(plugin.on_edit_at(0, "`11:00`", &c, &cfg), Verdict::Keep, "Vencord has no edit listener here");
        cfg.set("replaceMessageContents", serde_json::Value::Bool(false));
        assert_eq!(plugin.on_send_at(0, "`11:00`", &c, &cfg), Verdict::Keep);
    }
}
