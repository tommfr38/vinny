//! AlwaysAnimate (port of Vencord's). `vault/Research/AlwaysAnimate.md`.

use crate::core::{Category, Ctx, Plugin};

pub struct AlwaysAnimate;

impl Plugin for AlwaysAnimate {
    fn name(&self) -> &'static str { "AlwaysAnimate" }
    fn description(&self) -> &'static str { "Animates anything that can be animated" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("alwaysAnimate") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("always-animate") }
}
