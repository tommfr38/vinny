//! QuickMention (port of Vencord's): mention a message's author from the message menu.

use crate::core::{Category, Config, Ctx, Effect, MessageInfo, Plugin};

pub struct QuickMention;

impl Plugin for QuickMention {
    fn name(&self) -> &'static str { "QuickMention" }
    fn description(&self) -> &'static str { "Adds a quick mention button to the message actions" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("quickMention") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.message_action(0, "Mention", &[]) }
    fn on_message_action(&self, _: u16, _: Option<u32>, msg: &MessageInfo, _: &Config) -> Vec<Effect> {
        msg.author.map(|id| vec![Effect::InsertComposer(format!("<@{id}> "))]).unwrap_or_default()
    }
}
