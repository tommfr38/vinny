//! MemberCount (port of Vencord's): how many members of a server are online, how many it has, and
//! how many are in voice, in its tooltip and on top of the member list. The loader reads the
//! numbers from Discord and draws them (`member_count.rs`); this has the settings.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// 12345 → "12,345"
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(c);
    }
    out
}

pub struct MemberCount;

impl Plugin for MemberCount {
    fn name(&self) -> &'static str { "MemberCount" }
    fn description(&self) -> &'static str { "Shows the number of online members, total members, and users in voice channels on the server — in the member list and tooltip." }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("memberCount") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "toolTip", title: "Tool Tip", description: "Show member count on the server tooltip", kind: OptKind::Bool(true) },
            Opt { key: "memberList", title: "Member List", description: "Show member count in the member list", kind: OptKind::Bool(true) },
            Opt { key: "voiceActivity", title: "Voice Activity", description: "Show voice activity with member count in the member list", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (key, tweak) in [("toolTip", "member-count-tooltip"), ("memberList", "member-count-list"), ("voiceActivity", "member-count-voice")] {
            if ctx.config.bool(key) { ctx.tweak(tweak)?; }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Config;

    #[test]
    fn formats() { assert_eq!((thousands(0), thousands(999), thousands(1234), thousands(1_234_567)), ("0".into(), "999".into(), "1,234".into(), "1,234,567".into())); }

    #[test]
    fn options_are_vencords() {
        let defaults = Config::new(&MemberCount.options(), None);
        assert!(["toolTip", "memberList", "voiceActivity"].iter().all(|k| defaults.bool(k)));
    }
}
