//! TypingTweaks (port of Vencord's): pictures, role colours and more names in the line that says
//! who is typing. The loader draws it (`typing_tweaks.rs`); this has the settings.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct TypingTweaks;

const OPTIONS: [(&str, &str, &str, &str); 3] = [
    ("showAvatars", "Show Avatars", "Show avatars in the typing indicator", "typing-tweaks-avatars"),
    ("showRoleColors", "Show Role Colors", "Show role colors in the typing indicator", "typing-tweaks-colours"),
    ("alternativeFormatting", "Alternative Formatting", "Show a more useful message when several users are typing", "typing-tweaks-several"),
];

impl Plugin for TypingTweaks {
    fn name(&self) -> &'static str { "TypingTweaks" }
    fn description(&self) -> &'static str { "Show avatars and role colours in the typing indicator" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("typingTweaks") }
    fn options(&self) -> Vec<Opt> {
        OPTIONS.iter().map(|&(key, title, description, _)| Opt { key, title, description, kind: OptKind::Bool(true) }).collect()
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (key, _, _, tweak) in OPTIONS { if ctx.config.bool(key) { ctx.tweak(tweak)?; } }
        ctx.tweak("typing-tweaks")
    }
}
