//! SendTimestamps (port of Vencord's): write `<t:13:37>`, `<t:2:30pm>`,
//! `<t:2026-12-31>` or `<t:2026-12-31 20:00>` (optionally ending in `:R`, `:f`...)
//! and it's sent as a Discord timestamp in your time zone.

use crate::core::{Category, Clock, Config, Opt, OptKind, Plugin, Verdict};

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

fn num(s: &str) -> Option<i64> { (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten() }

/// "13:37", "13:37:05", "2:30pm", "2pm" → seconds after midnight.
fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim().to_ascii_lowercase();
    let (body, pm) = match (s.strip_suffix("am"), s.strip_suffix("pm")) {
        (Some(b), _) => (b.trim(), Some(false)),
        (_, Some(b)) => (b.trim(), Some(true)),
        _ => (s.as_str(), None),
    };
    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() > 3 || (parts.len() == 1 && pm.is_none()) { return None; }
    let mut h = num(parts[0])?;
    let m = parts.get(1).map_or(Some(0), |p| num(p).filter(|_| p.len() == 2))?;
    let sec = parts.get(2).map_or(Some(0), |p| num(p).filter(|_| p.len() == 2))?;
    match pm {
        Some(pm) => { if !(1..=12).contains(&h) { return None; } h = h % 12 + if pm { 12 } else { 0 }; }
        None => if h > 23 { return None; },
    }
    (m < 60 && sec < 60).then_some(h * 3600 + m * 60 + sec)
}

/// "2026-12-31" or "2026/12/31" → days since 1970-01-01.
fn parse_date(s: &str) -> Option<i64> {
    let p: Vec<&str> = s.split(['-', '/']).collect();
    let [y, m, d] = p[..] else { return None };
    let (y, m, d) = (num(y).filter(|_| y.len() == 4)?, num(m)?, num(d)?);
    if !(1..=12).contains(&m) || d < 1 { return None; }
    let days = days_from_civil(y, m, d);
    // Reject 2026-02-31 and friends.
    (civil_from_days(days) == (y, m, d)).then_some(days)
}

/// A local date/time written by the user → unix seconds.
pub fn to_unix(text: &str, clock: &Clock) -> Option<i64> {
    let text = text.trim();
    let off = |at_s: i64| (clock.offset_min)((at_s.max(0) as u64) * 1000).unwrap_or(0) as i64 * 60;
    let (days, secs) = match text.split_once([' ', 'T']) {
        Some((d, t)) => (parse_date(d)?, parse_time(t)?),
        None => match parse_date(text) {
            Some(d) => (d, 0),
            None => {
                let now = (clock.now_ms / 1000) as i64;
                ((now + off(now)).div_euclid(86_400), parse_time(text)?)
            }
        },
    };
    let local = days * 86_400 + secs;
    // The offset depends on the moment itself (daylight saving): guess, then correct.
    let guess = local - off(local);
    Some(local - off(guess))
}

/// Rewrites every `<t:...>` that isn't already a unix timestamp.
pub fn rewrite(text: &str, clock: &Clock) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;
    while let Some(start) = rest.find("<t:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        let Some(end) = after.find('>') else { out.push_str(&rest[start..]); rest = ""; break };
        let inner = &after[..end];
        let (when, style) = match inner.rsplit_once(':') {
            Some((w, f)) if f.len() == 1 && "tTdDfFR".contains(f) => (w, Some(f)),
            _ => (inner, None),
        };
        match (num(when).is_none()).then(|| to_unix(when, clock)).flatten() {
            Some(unix) => {
                changed = true;
                match style { Some(f) => out.push_str(&format!("<t:{unix}:{f}>")), None => out.push_str(&format!("<t:{unix}>")) }
            }
            None => out.push_str(&rest[start..start + 3 + end + 1]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    changed.then_some(out)
}

pub struct SendTimestamps;

impl Plugin for SendTimestamps {
    fn name(&self) -> &'static str { "SendTimestamps" }
    fn description(&self) -> &'static str { "Write <t:13:37> or <t:2026-12-31 20:00> to send a timestamp in your time zone" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("sendTimestamps") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "replaceMessageContents", title: "Replace timestamps in messages you send", description: "", kind: OptKind::Bool(true) }]
    }
    fn start(&mut self, ctx: &mut crate::core::Ctx) -> Result<(), String> { ctx.hook_send(0) }
    fn on_send_at(&self, _: u16, text: &str, clock: &Clock, cfg: &Config) -> Verdict {
        if !cfg.bool("replaceMessageContents") { return Verdict::Keep; }
        rewrite(text, clock).map_or(Verdict::Keep, Verdict::Replace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-12 10:00:00 UTC
    const NOW: u64 = 1_797_069_600_000;
    fn cet(_: u64) -> Option<i32> { Some(60) }
    fn utc(_: u64) -> Option<i32> { Some(0) }

    #[test]
    fn times_today_in_your_zone() {
        let c = Clock::fixed(NOW, &cet);
        // 13:37 CET = 12:37 UTC on 2026-12-12
        assert_eq!(to_unix("13:37", &c), Some(1_797_069_600 - 10 * 3600 + 12 * 3600 + 37 * 60));
        assert_eq!(to_unix("1:37pm", &c), to_unix("13:37", &c));
        assert_eq!(to_unix("12am", &c), to_unix("0:00", &c));
    }

    #[test]
    fn dates() {
        let c = Clock::fixed(NOW, &utc);
        assert_eq!(to_unix("2026-12-31 20:00", &c), Some(1_798_747_200));
        assert_eq!(to_unix("2026-12-31", &c), Some(1_798_675_200));
        assert_eq!(to_unix("1970-01-01", &c), Some(0));
        assert_eq!(to_unix("2026-02-31", &c), None);
        assert_eq!(to_unix("25:00", &c), None);
        assert_eq!(to_unix("hello", &c), None);
    }

    #[test]
    fn rewrites_messages() {
        let c = Clock::fixed(NOW, &utc);
        assert_eq!(rewrite("party <t:2026-12-31 20:00:R>!", &c).as_deref(), Some("party <t:1798747200:R>!"));
        assert_eq!(rewrite("at <t:20:00> and <t:21:00:t>", &c).as_deref(), Some("at <t:1797105600> and <t:1797109200:t>"));
        assert_eq!(rewrite("already <t:1798747200:R>", &c), None);
        assert_eq!(rewrite("<t:nonsense> <t:", &c), None);
        assert_eq!(rewrite("no tags", &c), None);
    }
}
