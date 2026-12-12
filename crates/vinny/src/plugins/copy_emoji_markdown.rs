//! CopyEmojiMarkdown (port of Vencord's): copy a message's custom emojis as
//! markdown (`<:blobcatcozy:1026533070955872337>`). Phoenix has no menu on emojis
//! in the picker, so this is a message action instead.

use crate::core::{Category, Config, Ctx, Effect, MessageInfo, Plugin};
use super::fake_nitro::emojis;

/// Each distinct custom emoji in `text`, as markdown, space-separated.
pub fn markdown(text: &str) -> String {
    let mut seen = Vec::new();
    for e in emojis(text) {
        let md = format!("<{}:{}:{}>", if e.animated { "a" } else { "" }, e.name, e.id);
        if !seen.contains(&md) { seen.push(md); }
    }
    seen.join(" ")
}

pub struct CopyEmojiMarkdown;

impl Plugin for CopyEmojiMarkdown {
    fn name(&self) -> &'static str { "CopyEmojiMarkdown" }
    fn description(&self) -> &'static str { "Copy a message's custom emojis as markdown" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("copyEmojiMarkdown") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.message_action(0, "Copy Emoji Markdown", &[]) }
    fn on_message_action(&self, _: u16, _: Option<u32>, msg: &MessageInfo, _: &Config) -> Vec<Effect> {
        let md = markdown(msg.content.as_deref().unwrap_or(""));
        if md.is_empty() { return vec![Effect::Toast("No custom emojis in this message".into())]; }
        vec![Effect::Copy(md), Effect::Toast("Copied emoji markdown".into())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_emojis() {
        assert_eq!(markdown("hi <:cat:1> and <a:dance:22> <:cat:1>"), "<:cat:1> <a:dance:22>");
        let msg = MessageInfo { content: Some("<:cat:1>".into()), ..Default::default() };
        assert_eq!(CopyEmojiMarkdown.on_message_action(0, None, &msg, &Config::default())[0], Effect::Copy("<:cat:1>".into()));
        assert!(matches!(CopyEmojiMarkdown.on_message_action(0, None, &MessageInfo::default(), &Config::default())[0], Effect::Toast(_)));
    }
}
