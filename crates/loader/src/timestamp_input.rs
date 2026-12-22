//! The date and time field of SendTimestamps' picker, without any drawing: what Chromium's
//! `<input type="datetime-local">` (Vencord's `PickerModal` uses one) does with keys, and its
//! calendar's month grid.
//!
//! Everything is wall time, as in that input. Turning it into an instant (daylight saving
//! included) is `vinny::plugins::send_timestamps::local_to_utc`, ECMAScript's own rule.

/// One segment of the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part { Year, Month, Day, Hour, Minute, Half }

/// What the field shows, left to right: segments and the text between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece { Part(Part), Text(String) }

/// How this Mac writes a date and a time, and its calendar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locale {
    pub pieces: Vec<Piece>,
    /// Hours 0 to 23 (else 1 to 12 with AM and PM).
    pub h24: bool,
    pub half: [String; 2],
    /// 0: Sunday.
    pub first_weekday: u32,
    pub months: Vec<String>,
    /// From Sunday.
    pub weekdays: Vec<String>,
}

/// The pattern used when the Mac's can't be read.
const US: &str = "MM/dd/yyyy, hh:mm a";

impl Locale {
    /// From an ICU pattern ("dd.MM.y, HH:mm") and the calendar's names; anything missing or odd
    /// is the US English one.
    pub fn new(pattern: &str, half: [String; 2], first_weekday: u32, months: Vec<String>, weekdays: Vec<String>) -> Locale {
        let english = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (pieces, h24) = pieces(pattern).or_else(|| pieces(US)).unwrap_or_default();
        Locale {
            pieces, h24,
            half: if half.iter().any(|h| h.trim().is_empty()) { ["AM".into(), "PM".into()] } else { half },
            first_weekday: if first_weekday < 7 { first_weekday } else { 0 },
            months: if months.len() == 12 { months } else { english(&["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]) },
            weekdays: if weekdays.len() == 7 { weekdays } else { english(&["S", "M", "T", "W", "T", "F", "S"]) },
        }
    }

    pub fn parts(&self) -> Vec<Part> {
        self.pieces.iter().filter_map(|p| match p { Piece::Part(p) => Some(*p), Piece::Text(_) => None }).collect()
    }
}

/// An ICU pattern's segments, and whether its hours go to 23. `None` unless it has a year, a
/// month, a day, an hour and a minute once each (and AM/PM exactly where the hours need it).
fn pieces(pattern: &str) -> Option<(Vec<Piece>, bool)> {
    let mut out: Vec<Piece> = vec![];
    let mut h24 = None;
    let text = |out: &mut Vec<Piece>, c: char| {
        // ICU writes a narrow no-break space before AM/PM.
        let c = if c == '\u{202f}' || c == '\u{a0}' { ' ' } else { c };
        if let Some(Piece::Text(t)) = out.last_mut() { t.push(c) } else { out.push(Piece::Text(c.into())) }
    };
    let mut chars = pattern.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.peek() == Some(&'\'') { chars.next(); text(&mut out, '\''); } else { quoted = !quoted; }
            continue;
        }
        if quoted || !c.is_ascii_alphabetic() { text(&mut out, c); continue; }
        while chars.peek() == Some(&c) { chars.next(); }
        let part = match c {
            'y' | 'u' | 'r' => Part::Year,
            'M' | 'L' => Part::Month,
            'd' => Part::Day,
            'H' | 'k' => { h24 = Some(true); Part::Hour }
            'h' | 'K' => { h24 = Some(false); Part::Hour }
            'm' => Part::Minute,
            'a' | 'b' | 'B' => Part::Half,
            // An era or a weekday has no segment in Chromium's field either.
            _ => continue,
        };
        out.push(Piece::Part(part));
    }
    let h24 = h24?;
    let count = |p: Part| out.iter().filter(|x| **x == Piece::Part(p)).count();
    let whole = [Part::Year, Part::Month, Part::Day, Part::Hour, Part::Minute].iter().all(|&p| count(p) == 1);
    if !whole || count(Part::Half) != usize::from(!h24) { return None; }
    if let Some(Piece::Text(t)) = out.first_mut() { *t = t.trim_start().into(); }
    if let Some(Piece::Text(t)) = out.last_mut() { *t = t.trim_end().into(); }
    out.retain(|p| !matches!(p, Piece::Text(t) if t.is_empty()));
    Some((out, h24))
}

/// A wall-clock moment, to the minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wall { pub year: i32, pub month: u32, pub day: u32, pub hour: u32, pub minute: u32 }

/// Days from 1970-01-01 to a date of the Gregorian calendar.
pub fn days(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((i64::from(month) + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The date `days` after 1970-01-01.
pub fn date(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    ((yoe + era * 400 + i64::from(month <= 2)) as i32, month, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

pub fn month_length(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Wall {
    /// The wall clock showing `local` (seconds since 1970 as if it were UTC).
    pub fn at(local: i64) -> Wall {
        let (year, month, day) = date(local.div_euclid(86_400));
        let s = local.rem_euclid(86_400) as u32;
        Wall { year, month, day, hour: s / 3600, minute: s / 60 % 60 }
    }

    /// The other way round.
    pub fn local(self) -> i64 {
        days(self.year, self.month, self.day) * 86_400 + i64::from(self.hour * 3600 + self.minute * 60)
    }
}

/// The largest year the field takes (Chromium's goes to 275760, which no message needs).
const LAST_YEAR: u32 = 9999;

/// The field: what each segment holds (`None`: empty, "mm" or "--").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    year: Option<u32>,
    month: Option<u32>,
    day: Option<u32>,
    /// As shown: 0 to 23, or 1 to 12.
    hour: Option<u32>,
    minute: Option<u32>,
    pm: Option<bool>,
    /// The segment being typed in, and how many digits so far.
    typing: Option<(Part, u32)>,
}

impl Fields {
    fn slot(&mut self, part: Part) -> Option<&mut Option<u32>> {
        match part {
            Part::Year => Some(&mut self.year),
            Part::Month => Some(&mut self.month),
            Part::Day => Some(&mut self.day),
            Part::Hour => Some(&mut self.hour),
            Part::Minute => Some(&mut self.minute),
            Part::Half => None,
        }
    }

    /// The smallest and largest value a segment takes.
    fn range(part: Part, h24: bool) -> (u32, u32) {
        match part {
            Part::Year => (1, LAST_YEAR),
            Part::Month => (1, 12),
            Part::Day => (1, 31),
            Part::Hour if h24 => (0, 23),
            Part::Hour => (1, 12),
            Part::Minute => (0, 59),
            Part::Half => (0, 1),
        }
    }

    /// The time in the field, once every segment is filled and there is such a day. Anything else
    /// is an empty value, as in the browser (Vencord then uses the time now).
    pub fn value(&self, h24: bool) -> Option<Wall> {
        let (year, month, day, hour, minute) = (self.year?, self.month?, self.day?, self.hour?, self.minute?);
        let hour = if h24 { hour } else { hour % 12 + if self.pm? { 12 } else { 0 } };
        let year = i32::try_from(year).ok()?;
        ((1..=LAST_YEAR as i32).contains(&year) && (1..=12).contains(&month) && day >= 1 && day <= month_length(year, month) && hour < 24 && minute < 60)
            .then_some(Wall { year, month, day, hour, minute })
    }

    /// Fills the whole field.
    pub fn set(&mut self, w: Wall, h24: bool) {
        self.set_date(w.year, w.month, w.day);
        self.set_hour(w.hour, h24);
        self.set_minute(w.minute);
    }

    /// Fills the date, as picking a day does.
    pub fn set_date(&mut self, year: i32, month: u32, day: u32) {
        *self = Fields { year: Some(year.clamp(1, LAST_YEAR as i32) as u32), month: Some(month), day: Some(day), typing: None, ..self.clone() };
    }

    /// Fills the hour from 0 to 23 (and AM or PM).
    pub fn set_hour(&mut self, hour: u32, h24: bool) {
        let hour = hour % 24;
        self.typing = None;
        self.hour = Some(if h24 { hour } else { (hour + 11) % 12 + 1 });
        self.pm = Some(hour >= 12);
    }

    pub fn set_minute(&mut self, minute: u32) { self.typing = None; self.minute = Some(minute.min(59)); }

    /// The date, once its three segments make one.
    pub fn date(&self) -> Option<(i32, u32, u32)> {
        let (y, m, d) = (self.year?, self.month?, self.day?);
        ((1..=12).contains(&m) && d >= 1 && d <= month_length(y as i32, m) && y >= 1).then_some((y as i32, m, d))
    }

    /// The hour from 0 to 23, once it is known.
    pub fn hour(&self, h24: bool) -> Option<u32> {
        let h = self.hour?;
        if h24 { Some(h) } else { Some(h % 12 + if self.pm? { 12 } else { 0 }) }
    }
    pub fn minute(&self) -> Option<u32> { self.minute }

    /// Backspace or Delete: the segment is empty again.
    pub fn clear(&mut self, part: Part) {
        self.typing = None;
        match self.slot(part) { Some(s) => *s = None, None => self.pm = None }
    }

    /// A digit typed in a segment. True: the segment is full (no further digit could fit), and
    /// the next one gets the caret.
    pub fn digit(&mut self, part: Part, digit: u32, h24: bool) -> bool {
        let typed = match self.typing { Some((p, n)) if p == part => n, _ => 0 };
        let (_, max) = Self::range(part, h24);
        let Some(slot) = self.slot(part) else { return false };
        let value = if typed == 0 { digit } else { slot.unwrap_or(0) * 10 + digit };
        // One digit too many starts over with it, as in the browser.
        let (value, typed) = if value > max { (digit, 1) } else { (value, typed + 1) };
        *slot = Some(value);
        let full = value * 10 > max || typed >= if part == Part::Year { 4 } else { 2 };
        self.typing = (!full).then_some((part, typed));
        if full { self.settle(part, h24); }
        full
    }

    /// A value typed below the segment's smallest ("0" for a month) becomes the smallest.
    fn settle(&mut self, part: Part, h24: bool) {
        let (min, _) = Self::range(part, h24);
        if let Some(Some(v)) = self.slot(part).map(|s| s.as_mut()) { *v = (*v).max(min); }
    }

    /// Ends typing in `part`, fixing a lone "0".
    pub fn finish(&mut self, part: Part, h24: bool) { self.settle(part, h24); self.typing = None; }

    /// A letter typed in the AM/PM segment: the half whose name starts with it. True if one does.
    pub fn letter(&mut self, part: Part, letter: char, half: &[String; 2]) -> bool {
        if part != Part::Half { return false; }
        let starts = |name: &String| name.trim().chars().next().is_some_and(|c| c.to_lowercase().eq(letter.to_lowercase()));
        // Languages whose two names start alike (Korean, Chinese) still take a and p.
        let pick = match (starts(&half[0]), starts(&half[1])) {
            (true, false) => false,
            (false, true) => true,
            _ => match letter.to_ascii_lowercase() { 'a' => false, 'p' => true, _ => return false },
        };
        self.pm = Some(pick);
        true
    }

    /// The up and down arrows: one more or less, round at the ends. An empty segment gets its
    /// smallest (up) or largest (down) value, an empty year this year.
    pub fn step(&mut self, part: Part, up: bool, h24: bool, this_year: i32) {
        self.typing = None;
        let (min, max) = Self::range(part, h24);
        let Some(slot) = self.slot(part) else {
            self.pm = Some(match self.pm { Some(pm) => !pm, None => !up });
            return;
        };
        *slot = Some(match *slot {
            None if part == Part::Year => this_year.clamp(1, LAST_YEAR as i32) as u32,
            None => if up { min } else { max },
            Some(v) if up => if v >= max { min } else { v + 1 },
            Some(v) => if v <= min { max } else { v - 1 },
        });
    }

    /// What a segment shows.
    pub fn shown(&self, part: Part, half: &[String; 2]) -> String {
        let two = |v: Option<u32>, empty: &str| v.map_or(empty.into(), |v| format!("{v:02}"));
        match part {
            Part::Year => self.year.map_or("yyyy".into(), |v| format!("{v:04}")),
            Part::Month => two(self.month, "mm"),
            Part::Day => two(self.day, "dd"),
            Part::Hour => two(self.hour, "--"),
            Part::Minute => two(self.minute, "--"),
            Part::Half => self.pm.map_or("--".into(), |pm| half[usize::from(pm)].clone()),
        }
    }

    pub fn is_empty(&self, part: Part) -> bool {
        match part {
            Part::Year => self.year.is_none(),
            Part::Month => self.month.is_none(),
            Part::Day => self.day.is_none(),
            Part::Hour => self.hour.is_none(),
            Part::Minute => self.minute.is_none(),
            Part::Half => self.pm.is_none(),
        }
    }
}

/// The first of the 42 days a month's grid shows, in days since 1970, for weeks starting on
/// `first_weekday` (0: Sunday).
pub fn grid_start(year: i32, month: u32, first_weekday: u32) -> i64 {
    let first = days(year, month, 1);
    // 1970-01-01 was a Thursday.
    let weekday = (first + 4).rem_euclid(7);
    first - (weekday - i64::from(first_weekday)).rem_euclid(7)
}

/// The month `by` months on, kept between the years 1 and 9999.
pub fn month_after(year: i32, month: u32, by: i32) -> (i32, u32) {
    let at = (year * 12 + month as i32 - 1 + by).clamp(12, LAST_YEAR as i32 * 12 + 11);
    (at.div_euclid(12), at.rem_euclid(12) as u32 + 1)
}

/// The formats, in Vencord's order.
pub const FORMATS: [char; 9] = ['R', 't', 'T', 'd', 's', 'S', 'D', 'f', 'F'];

/// Vencord's `formatTimestamp`.
pub fn markdown(time: i64, format: char) -> String { format!("<t:{time}:{format}>") }

#[cfg(test)]
mod tests {
    use super::*;

    fn locale(pattern: &str) -> Locale { Locale::new(pattern, ["AM".into(), "PM".into()], 0, vec![], vec![]) }
    fn line(l: &Locale, f: &Fields) -> String {
        l.pieces.iter().map(|p| match p { Piece::Part(p) => f.shown(*p, &l.half), Piece::Text(t) => t.clone() }).collect()
    }
    /// Types `keys` from the first segment on, as the picker does; the caret's segment after it.
    fn type_in(l: &Locale, f: &mut Fields, keys: &str) -> usize {
        let parts = l.parts();
        let mut at = 0;
        for c in keys.chars() {
            let full = match c.to_digit(10) { Some(d) => f.digit(parts[at], d, l.h24), None => { f.letter(parts[at], c, &l.half); false } };
            if full && at + 1 < parts.len() { at += 1; }
        }
        at
    }

    #[test]
    fn patterns_give_the_segments_in_the_macs_order() {
        let f = Fields::default();
        assert_eq!(line(&locale("MM/dd/y, h:mm\u{202f}a"), &f), "mm/dd/yyyy, --:-- --");
        assert_eq!(line(&locale("dd.MM.y, HH:mm"), &f), "dd.mm.yyyy, --:--");
        assert_eq!(line(&locale("y/MM/dd H:mm"), &f), "yyyy/mm/dd --:--");
        assert_eq!(line(&locale("dd/MM/y 'à' HH 'h' mm"), &f), "dd/mm/yyyy à -- h --");
        // Nonsense, or AM/PM missing for 12 hours: the US one.
        for bad in ["", "MM/dd", "MM/dd/y h:mm", "MM/dd/y HH:mm a"] { assert_eq!(line(&locale(bad), &f), "mm/dd/yyyy, --:-- --", "{bad}"); }
    }

    #[test]
    fn typing_fills_the_segments_one_after_the_other() {
        let l = locale(US);
        let mut f = Fields::default();
        assert_eq!(type_in(&l, &mut f, "122520260351p"), 5);
        assert_eq!(line(&l, &f), "12/25/2026, 03:51 PM");
        assert_eq!(f.value(false), Some(Wall { year: 2026, month: 12, day: 25, hour: 15, minute: 51 }));
        // A digit nothing can follow moves on at once: 4/9/2026 9:7
        let mut f = Fields::default();
        type_in(&l, &mut f, "4920269");
        assert_eq!(line(&l, &f), "04/09/2026, 09:-- --");
        assert_eq!(f.value(false), None, "not all there yet");
    }

    #[test]
    fn hours_in_both_clocks() {
        let mut f = Fields::default();
        for (h, shown, pm) in [(0, 12, false), (1, 1, false), (11, 11, false), (12, 12, true), (13, 1, true), (23, 11, true)] {
            f.set_hour(h, false);
            assert_eq!((f.hour, f.pm, f.hour(false)), (Some(shown), Some(pm), Some(h)));
            f.set_hour(h, true);
            assert_eq!((f.hour, f.hour(true)), (Some(h), Some(h)));
        }
    }

    #[test]
    fn a_zero_and_a_digit_too_many() {
        let mut f = Fields::default();
        assert!(!f.digit(Part::Month, 0, false));
        assert!(f.digit(Part::Month, 0, false));
        assert_eq!(f.month, Some(1), "00 becomes the smallest");
        assert!(!f.digit(Part::Month, 1, false));
        assert!(f.digit(Part::Month, 5, false), "15 isn't a month: 5");
        assert_eq!(f.month, Some(5));
        f.digit(Part::Day, 0, false);
        f.finish(Part::Day, false);
        assert_eq!(f.day, Some(1), "a lone 0 when leaving");
        assert!(!f.digit(Part::Minute, 0, false));
        assert!(f.digit(Part::Minute, 0, false));
        assert_eq!(f.minute, Some(0));
    }

    #[test]
    fn a_day_that_isnt_there_is_no_value() {
        let l = locale("dd.MM.y, HH:mm");
        let mut f = Fields::default();
        type_in(&l, &mut f, "310220261200");
        assert_eq!(line(&l, &f), "31.02.2026, 12:00");
        assert_eq!((f.value(true), f.date()), (None, None));
        let mut f = Fields::default();
        type_in(&l, &mut f, "290220282359");
        assert_eq!(f.value(true), Some(Wall { year: 2028, month: 2, day: 29, hour: 23, minute: 59 }), "a leap year");
    }

    #[test]
    fn arrows_wrap_and_start_at_the_ends() {
        let mut f = Fields::default();
        f.step(Part::Month, true, false, 2026); assert_eq!(f.month, Some(1));
        f.step(Part::Month, false, false, 2026); assert_eq!(f.month, Some(12));
        f.step(Part::Month, true, false, 2026); assert_eq!(f.month, Some(1));
        f.step(Part::Minute, false, false, 2026); assert_eq!(f.minute, Some(59));
        f.step(Part::Year, false, false, 2026); assert_eq!(f.year, Some(2026));
        f.step(Part::Half, true, false, 2026); assert_eq!(f.pm, Some(false));
        f.step(Part::Half, true, false, 2026); assert_eq!(f.pm, Some(true));
        f.clear(Part::Half); f.clear(Part::Year);
        assert_eq!((f.pm, f.year), (None, None));
    }

    #[test]
    fn am_and_pm_by_their_first_letters() {
        let mut f = Fields::default();
        let greek = ["π.μ.".to_string(), "μ.μ.".to_string()];
        assert!(f.letter(Part::Half, 'μ', &greek)); assert_eq!(f.pm, Some(true));
        assert!(f.letter(Part::Half, 'a', &greek)); assert_eq!(f.pm, Some(false));
        let chinese = ["上午".to_string(), "下午".to_string()];
        assert!(f.letter(Part::Half, 'p', &chinese)); assert_eq!(f.pm, Some(true));
        assert!(!f.letter(Part::Half, 'x', &chinese));
        assert!(!f.letter(Part::Hour, 'a', &chinese));
    }

    #[test]
    fn dates_there_and_back() {
        for n in (-719_162..2_932_896).step_by(97) {
            let (y, m, d) = date(n);
            assert_eq!(days(y, m, d), n);
            assert!(d >= 1 && d <= month_length(y, m));
        }
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(days(2026, 12, 22), 20_809);
        let w = Wall { year: 2026, month: 12, day: 22, hour: 15, minute: 51 };
        assert_eq!(Wall::at(w.local() + 59), w);
        assert_eq!(Wall::at(-60), Wall { year: 1969, month: 12, day: 31, hour: 23, minute: 59 });
    }

    #[test]
    fn the_month_grid_starts_on_the_macs_first_weekday() {
        // 1 December 2026 is a Tuesday.
        assert_eq!(date(grid_start(2026, 12, 0)), (2026, 11, 29), "Sunday");
        assert_eq!(date(grid_start(2026, 12, 1)), (2026, 11, 30), "Monday");
        assert_eq!(date(grid_start(2026, 12, 6)), (2026, 11, 28), "Saturday");
        // 1 February 2026 is a Sunday: a week starting then has no day of January.
        assert_eq!(date(grid_start(2026, 2, 0)), (2026, 2, 1));
        for m in 1..=12 { let s = grid_start(2027, m, 1); assert!(s <= days(2027, m, 1) && s + 42 >= days(2027, m, month_length(2027, m)) + 1); }
    }

    #[test]
    fn months_go_round_the_year_and_stop_at_the_ends() {
        assert_eq!(month_after(2026, 12, 1), (2027, 1));
        assert_eq!(month_after(2026, 1, -1), (2025, 12));
        assert_eq!(month_after(1, 1, -1), (1, 1));
        assert_eq!(month_after(9999, 12, 1), (9999, 12));
    }

    #[test]
    fn what_is_inserted() { assert_eq!(markdown(1_798_000_000, 'f'), "<t:1798000000:f>"); }
}
