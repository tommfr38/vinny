//! TypingIndicator (port of Vencord's): who is typing, at the end of a channel's
//! row in the channel list. The loader follows who types and draws it
//! (`typing_list.rs`); this has the settings.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct TypingIndicator;

impl Plugin for TypingIndicator {
    fn name(&self) -> &'static str { "TypingIndicator" }
    fn description(&self) -> &'static str { "Adds an indicator if someone is typing on a channel." }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("typingIndicator") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "includeCurrentChannel", title: "Include Current Channel", description: "Whether to show the typing indicator for the currently selected channel", kind: OptKind::Bool(true) },
            Opt { key: "includeMutedChannels", title: "Include Muted Channels", description: "Whether to show the typing indicator for muted channels.", kind: OptKind::Bool(false) },
            Opt { key: "includeIgnoredUsers", title: "Include Ignored Users", description: "Whether to show the typing indicator for ignored users.", kind: OptKind::Bool(false) },
            Opt { key: "includeBlockedUsers", title: "Include Blocked Users", description: "Whether to show the typing indicator for blocked users.", kind: OptKind::Bool(false) },
            Opt { key: "indicatorMode", title: "Indicator Mode", description: "How should the indicator be displayed?",
                kind: OptKind::Select { options: &[("both", "Avatars and animated dots"), ("dots", "Animated dots"), ("avatars", "Avatars")], default: "both" } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if !ctx.config.bool("includeCurrentChannel") { ctx.tweak("typing-indicator-elsewhere")?; }
        for (key, tweak) in [("includeMutedChannels", "typing-indicator-muted"), ("includeIgnoredUsers", "typing-indicator-ignored"), ("includeBlockedUsers", "typing-indicator-blocked")] {
            if ctx.config.bool(key) { ctx.tweak(tweak)?; }
        }
        let mode = ctx.config.str("indicatorMode").to_string();
        if mode != "dots" { ctx.tweak("typing-indicator-avatars")?; }
        if mode != "avatars" { ctx.tweak("typing-indicator-dots")?; }
        ctx.tweak("typing-indicator")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Config;

    #[test]
    fn options_are_vencords() {
        let defaults = Config::new(&TypingIndicator.options(), None);
        assert!(defaults.bool("includeCurrentChannel"));
        assert!(["includeMutedChannels", "includeIgnoredUsers", "includeBlockedUsers"].iter().all(|k| !defaults.bool(k)));
        assert_eq!(defaults.str("indicatorMode"), "both");
    }
}
