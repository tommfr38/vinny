//! OnePingPerDM (port of Vencord's): one sound and notification per unread DM.
//! The loader holds back the others (`one_ping.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct OnePingPerDm;

impl Plugin for OnePingPerDm {
    fn name(&self) -> &'static str { "OnePingPerDM" }
    fn description(&self) -> &'static str { "If unread messages are sent by a user in DMs multiple times, you'll only receive one audio ping. Read the messages to reset the limit" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("OnePingPerDM") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "channelToAffect", title: "Channel To Affect", description: "Select the type of DM for the plugin to affect", kind: OptKind::Select { options: &[("both_dms", "Both"), ("user_dm", "User DMs"), ("group_dm", "Group DMs")], default: "both_dms" } },
            Opt { key: "allowMentions", title: "Allow Mentions", description: "Receive audio pings for @mentions", kind: OptKind::Bool(false) },
            Opt { key: "allowEveryone", title: "Allow Everyone", description: "Receive audio pings for @everyone and @here in group DMs", kind: OptKind::Bool(false) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let channels = ctx.config.str("channelToAffect").to_string();
        if channels != "group_dm" { ctx.tweak("one-ping-user-dms")?; }
        if channels != "user_dm" { ctx.tweak("one-ping-group-dms")?; }
        if ctx.config.bool("allowMentions") { ctx.tweak("one-ping-mentions")?; }
        if ctx.config.bool("allowEveryone") { ctx.tweak("one-ping-everyone")?; }
        Ok(())
    }
}
