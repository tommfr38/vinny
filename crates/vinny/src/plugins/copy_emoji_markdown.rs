//! CopyEmojiMarkdown (port of Vencord's, by HappyEnderman and Vishnya): "Copy Emoji Markdown" in
//! the right-click menu of the emoji picker's emoji. The host draws it (`emoji_menu.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// A custom emoji as a message has it. A name that Discord numbered because another emoji has it
/// too (`cat~1`) loses the number.
pub fn custom(id: u64, name: &str, animated: bool) -> String {
    let name = match name.rsplit_once('~') {
        Some((plain, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => plain,
        _ => name,
    };
    format!("<{}:{name}:{id}>", if animated { "a" } else { "" })
}

pub struct CopyEmojiMarkdown;

impl Plugin for CopyEmojiMarkdown {
    fn name(&self) -> &'static str { "CopyEmojiMarkdown" }
    fn description(&self) -> &'static str { "Allows you to copy emojis as formatted string (<:blobcatcozy:1026533070955872337>)" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("copyEmojiMarkdown") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt {
            key: "copyUnicode",
            title: "Copy Unicode",
            description: "Copy the raw unicode character instead of :name: for default emojis (👽)",
            kind: OptKind::Bool(true),
        }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("copy-emoji-markdown") }
}

#[cfg(test)]
mod tests {
    use super::custom;

    #[test]
    fn as_a_message_has_it() {
        assert_eq!(custom(1026533070955872337, "blobcatcozy", false), "<:blobcatcozy:1026533070955872337>");
        assert_eq!(custom(22, "dance~12", true), "<a:dance:22>");
        assert_eq!([custom(1, "a~", false), custom(1, "a~b", false), custom(1, "a~1~2", false)], ["<:a~:1>", "<:a~b:1>", "<:a~1:1>"]);
    }
}
