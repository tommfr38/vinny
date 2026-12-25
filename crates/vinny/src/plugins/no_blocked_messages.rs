//! NoBlockedMessages (port of Vencord's): "N blocked messages" in the chat goes
//! away completely. The messages stay in Discord, so unblocking somebody or
//! switching this off brings them back; `keep-out-blocked-messages` (Vencord's
//! `ignoreMessages`) also keeps new ones from coming in at all.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct NoBlockedMessages;

impl Plugin for NoBlockedMessages {
    fn name(&self) -> &'static str { "NoBlockedMessages" }
    fn description(&self) -> &'static str { "Hides all blocked/ignored messages from chat completely" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("noBlockedMessages") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "ignoreMessages", title: "Ignore Messages", description: "Completely ignores incoming messages from blocked and ignored (if enabled) users", kind: OptKind::Bool(false) },
            Opt { key: "applyToIgnoredUsers", title: "Apply To Ignored Users", description: "Additionally apply to 'ignored' users", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if ctx.config.bool("applyToIgnoredUsers") { ctx.tweak("hide-ignored-messages")?; }
        if ctx.config.bool("ignoreMessages") {
            // The loader answers for it, by the account the message came to.
            ctx.rewrite(0, "MESSAGE_CREATE")?;
            ctx.tweak("keep-out-blocked-messages")?;
        }
        ctx.tweak("hide-blocked-messages")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Config;

    #[test]
    fn options_are_vencords() {
        let defaults = Config::new(&NoBlockedMessages.options(), None);
        assert!(!defaults.bool("ignoreMessages"));
        assert!(defaults.bool("applyToIgnoredUsers"));
    }
}
