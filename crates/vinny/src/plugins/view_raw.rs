//! ViewRaw (port of Vencord's): copy a message's raw content or JSON.
//! Vencord opens a modal; Phoenix plugins can't open modals yet, so Vinny copies instead.

use crate::core::{Category, Config, Ctx, Effect, MessageInfo, Plugin};

pub struct ViewRaw;

impl Plugin for ViewRaw {
    fn name(&self) -> &'static str { "ViewRaw" }
    fn description(&self) -> &'static str { "Copy the raw content or JSON data of any message" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("viewRaw") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.message_action(0, "View Raw", &["Copy Raw Content", "Copy Message JSON"])
    }
    fn on_message_action(&self, _: u16, child: Option<u32>, msg: &MessageInfo, _: &Config) -> Vec<Effect> {
        let (text, what) = match child {
            Some(1) => (msg.json.clone(), "message JSON"),
            _ => (msg.content.clone(), "raw content"),
        };
        match text {
            Some(t) if !t.is_empty() => vec![Effect::Copy(t), Effect::Toast(format!("Copied {what}"))],
            _ => vec![Effect::Toast(format!("This message has no {what}"))],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_content_or_json() {
        let msg = MessageInfo { content: Some("**hi**".into()), json: Some("{}".into()), ..Default::default() };
        let cfg = Config::default();
        assert_eq!(ViewRaw.on_message_action(0, Some(0), &msg, &cfg)[0], Effect::Copy("**hi**".into()));
        assert_eq!(ViewRaw.on_message_action(0, Some(1), &msg, &cfg)[0], Effect::Copy("{}".into()));
        let empty = MessageInfo::default();
        assert!(matches!(ViewRaw.on_message_action(0, None, &empty, &cfg)[0], Effect::Toast(_)));
    }
}
