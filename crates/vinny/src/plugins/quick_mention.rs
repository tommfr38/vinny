//! QuickMention (port of Vencord's): a button in the message hover bar that mentions the
//! message's author in the chat box.
//!
//! The loader does the rest (`crates/loader/src/quick_mention.rs`): where the button shows, and
//! the click, which has to reach Discord's message box from its own mouse event.

use crate::core::{Category, Ctx, HoverIcon, Plugin};

pub struct QuickMention;

impl Plugin for QuickMention {
    fn name(&self) -> &'static str { "QuickMention" }
    fn description(&self) -> &'static str { "Adds a quick mention button to the message actions bar" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("quickMention") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hover_button(0, "Quick Mention", HoverIcon::Mention) }
}
