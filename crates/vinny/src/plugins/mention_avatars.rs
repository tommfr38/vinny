//! MentionAvatars (port of Vencord's): people's pictures and roles' icons inside mentions. The
//! loader's `mention_avatars.rs` draws them.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct MentionAvatars;

impl Plugin for MentionAvatars {
    fn name(&self) -> &'static str { "MentionAvatars" }
    fn description(&self) -> &'static str { "Shows user avatars and role icons inside mentions" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("mentionAvatars") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "showAtSymbol", title: "Show @ Symbol", description: "Whether the @ symbol should be displayed on user mentions", kind: OptKind::Bool(true) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if !ctx.config.bool("showAtSymbol") { ctx.tweak("mention-avatars-no-at")?; }
        ctx.tweak("mention-avatars")
    }
}
