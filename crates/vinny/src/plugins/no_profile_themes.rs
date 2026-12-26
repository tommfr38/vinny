//! NoProfileThemes (port of Vencord's): other people's profiles without their Nitro theme.
//! The work is the loader's (`profile_themes.rs`).

use crate::core::{Category, Ctx, Plugin};

pub struct NoProfileThemes;

impl Plugin for NoProfileThemes {
    fn name(&self) -> &'static str { "NoProfileThemes" }
    fn description(&self) -> &'static str { "Completely removes Nitro profile themes from everyone but yourself" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("noProfileThemes") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("no-profile-themes") }
}
