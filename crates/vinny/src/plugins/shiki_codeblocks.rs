//! ShikiCodeblocks (port of Vencord's, adapted): Phoenix doesn't let plugins
//! restyle messages, so "View Highlighted Code" on a message opens its code blocks
//! with syntax highlighting in a page.

use crate::core::{Category, Config, Ctx, Effect, MessageInfo, Plugin};

/// The fenced code blocks in a message: (language, code).
pub fn code_blocks(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let Some(end) = after.find("```") else { break };
        let inner = &after[..end];
        let (lang, code) = match inner.split_once('\n') {
            Some((first, body)) if !first.trim().is_empty() && !first.trim().contains(' ') => (first.trim().to_string(), body),
            _ => (String::new(), inner.strip_prefix('\n').unwrap_or(inner)),
        };
        let code = code.strip_suffix('\n').unwrap_or(code);
        if !code.trim().is_empty() { out.push((lang, code.to_string())); }
        rest = &after[end + 3..];
    }
    out
}

pub struct ShikiCodeblocks;

impl Plugin for ShikiCodeblocks {
    fn name(&self) -> &'static str { "ShikiCodeblocks" }
    fn description(&self) -> &'static str { "View a message's code blocks with syntax highlighting" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("shikiCodeblocks") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.message_action(0, "View Highlighted Code", &[]) }
    fn on_message_action(&self, _: u16, _: Option<u32>, msg: &MessageInfo, _: &Config) -> Vec<Effect> {
        let blocks = code_blocks(msg.content.as_deref().unwrap_or(""));
        if blocks.is_empty() { return vec![Effect::Toast("No code blocks in this message".into())]; }
        vec![Effect::ShowCode { title: "Code".into(), blocks }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_code_blocks() {
        let text = "look:\n```rust\nfn main() {}\n```\nand ```inline one``` and\n```\nplain\n```";
        assert_eq!(code_blocks(text), vec![
            ("rust".into(), "fn main() {}".into()),
            (String::new(), "inline one".into()),
            (String::new(), "plain".into()),
        ]);
        assert!(code_blocks("no code ``` here").is_empty());
        let msg = MessageInfo { content: Some("```py\nprint(1)\n```".into()), ..Default::default() };
        assert_eq!(ShikiCodeblocks.on_message_action(0, None, &msg, &Config::default()), vec![Effect::ShowCode { title: "Code".into(), blocks: vec![("py".into(), "print(1)".into())] }]);
    }
}
