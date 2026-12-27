//! QuickReply (port of Vencord's): reply to and edit messages with the arrow keys.
//!
//! All of it is the loader's (`quick_reply.rs`): it watches the keys while the plugin runs.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct QuickReply;

impl Plugin for QuickReply {
    fn name(&self) -> &'static str { "QuickReply" }
    fn description(&self) -> &'static str { "Reply to (cmd + up/down) and edit (cmd + shift + up/down) messages via keybinds" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("quickReply") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "shouldMention", title: "Should Mention", description: "Ping reply by default", kind: OptKind::Select {
                options: &[("follow", "Follow NoReplyMention plugin (if enabled)"), ("true", "Enabled"), ("false", "Disabled")], default: "follow" } },
            Opt { key: "ignoreBlockedAndIgnored", title: "Ignore Blocked And Ignored", description: "Ignore messages by blocked/ignored users when navigating", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("quick-reply") }
}
