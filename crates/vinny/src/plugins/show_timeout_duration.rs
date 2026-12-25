//! ShowTimeoutDuration (Vencord's `showTimeoutDuration`): how much longer someone is timed out,
//! at the timeout icon on their messages. The loader draws it (`timeout_left.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct ShowTimeoutDuration;

impl Plugin for ShowTimeoutDuration {
    fn name(&self) -> &'static str { "ShowTimeoutDuration" }
    fn description(&self) -> &'static str { "Shows how much longer a user's timeout will last, either in the timeout icon tooltip or next to it" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("showTimeoutDuration") }
    fn options(&self) -> Vec<Opt> {
        // The odd value is Vencord's own.
        vec![Opt { key: "displayStyle", title: "Display Style", description: "How to display the timeout duration", kind: OptKind::Select {
            options: &[("tooltip", "In the Tooltip"), ("ssalggnikool", "Next to the timeout icon")], default: "ssalggnikool" } }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = if ctx.config.str("displayStyle") == "tooltip" { "timeout-left-in-tooltip" } else { "timeout-left-beside" };
        ctx.tweak(id)
    }
}
