//! NoServerEmojis (port of Vencord's): no server emoji in what ":name" offers. The loader leaves
//! them out (`emoji_search.rs`); this has the setting.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct NoServerEmojis;

impl Plugin for NoServerEmojis {
    fn name(&self) -> &'static str { "NoServerEmojis" }
    fn description(&self) -> &'static str { "Do not show server emojis in the autocomplete menu." }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("noServerEmojis") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "shownEmojis", title: "Shown Emojis", description: "The types of emojis to show in the autocomplete menu.", kind: OptKind::Select {
            default: "onlyUnicode",
            options: &[
                ("onlyUnicode", "Only unicode emojis"),
                ("currentServer", "Unicode emojis and server emojis from current server"),
                ("all", "Unicode emojis and all server emojis (Discord default)"),
            ],
        } }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        match ctx.config.str("shownEmojis") {
            "all" => Ok(()),
            "currentServer" => ctx.tweak("emoji-search-only-here"),
            _ => ctx.tweak("emoji-search-only-default"),
        }
    }
}
