//! AccountAge (Vinny original): how old each account is, next to names.
//! A Discord id encodes its creation time, so this needs no network or cache lookups.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
const DAY_MS: u64 = 86_400_000;

/// Creation time (ms since the Unix epoch) of a Discord id. `None` for ids that can't be real.
pub fn created_at(id: u64) -> Option<u64> {
    (id >= 10_000_000_000_000_000).then(|| (id >> 22) + DISCORD_EPOCH_MS)
}

/// "new", "12d", "5mo", "3y".
pub fn short_age(age_ms: u64) -> String {
    let days = age_ms / DAY_MS;
    match days {
        0 => "new".into(),
        1..=29 => format!("{days}d"),
        30..=364 => format!("{}mo", (days / 30).min(11)),
        _ => format!("{}y", days / 365),
    }
}

/// The age of `user`'s account, and whether it is younger than `new_days`.
pub fn age(user: u64, now_ms: u64, new_days: u64) -> Option<(String, bool)> {
    let age = now_ms.saturating_sub(created_at(user)?); // clock skew → "new"
    Some((short_age(age), age < new_days.saturating_mul(DAY_MS)))
}

pub struct AccountAge;

impl Plugin for AccountAge {
    fn name(&self) -> &'static str { "AccountAge" }
    fn description(&self) -> &'static str { "Shows how old each account is next to their name. New accounts show in yellow." }
    fn category(&self) -> Category { Category::Utility }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "memberList", title: "Member list", description: "Next to names in the member list and DMs", kind: OptKind::Bool(true) },
            Opt { key: "messages", title: "Messages", description: "Next to message authors", kind: OptKind::Bool(false) },
            // Text: the settings page can't edit an `OptKind::Number`.
            Opt { key: "newDays", title: "New account threshold (days)", description: "Younger accounts show in yellow", kind: OptKind::Text("30") },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        // Saved as text; as a number by an earlier version.
        let days = ctx.config.get("newDays").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).filter(|d| d.is_finite()).unwrap_or(30.0);
        ctx.tweak(&format!("account-age-new-{}", days.max(0.0) as u64))?;
        if ctx.config.bool("memberList") { ctx.tweak("account-age-list")?; }
        if ctx.config.bool("messages") { ctx.tweak("account-age-messages")?; }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_discords_documented_example() {
        assert_eq!(created_at(175928847299117063), Some(1_462_015_105_796)); // 2016-04-30T11:18:25.796Z
    }

    #[test]
    fn rejects_ids_that_cant_be_real() {
        assert_eq!(created_at(0), None);
        assert_eq!(created_at(12345), None);
    }

    #[test]
    fn age_labels() {
        for (days, label) in [(0, "new"), (1, "1d"), (29, "29d"), (30, "1mo"), (364, "11mo"), (365, "1y"), (3000, "8y")] {
            assert_eq!(short_age(days * DAY_MS), label, "{days} days");
        }
    }

    #[test]
    fn new_accounts_are_marked() {
        let created = 1_700_000_000_000u64;
        let id = (created - DISCORD_EPOCH_MS) << 22;
        assert_eq!(age(id, created + 2 * DAY_MS, 30), Some(("2d".into(), true)));
        assert_eq!(age(id, created + 400 * DAY_MS, 30), Some(("1y".into(), false)));
        assert_eq!(age(id, created - DAY_MS, 30), Some(("new".into(), true)), "a clock that is behind");
        assert_eq!(age(12345, created, 30), None);
    }
}
