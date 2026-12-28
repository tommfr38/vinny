//! VolumeBooster: the volume sliders of people and streams go past Discord's 200%.
//! `vault/Research/VolumeBooster.md`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// Vencord's slider goes on to 5, in the same steps. Discord's voice engine holds everything at
/// ten times the volume, which 2.5 is already past: those would show a volume nobody hears.
const MULTIPLIERS: [(&str, &str); 3] = [("1", "1"), ("1.5", "1.5"), ("2", "2")];

pub struct VolumeBooster;

/// The tweak for a multiplier, in tenths.
fn id(multiplier: &str) -> &'static str {
    match multiplier { "1" => "volume-booster-10", "1.5" => "volume-booster-15", _ => "volume-booster-20" }
}

impl Plugin for VolumeBooster {
    fn name(&self) -> &'static str { "VolumeBooster" }
    fn description(&self) -> &'static str { "Allows you to set the user and stream volume above the default maximum" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("volumeBooster") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "multiplier", title: "Volume Multiplier", description: "", kind: OptKind::Select { options: &MULTIPLIERS, default: "2" } }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak(id(ctx.config.str("multiplier"))) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_multiplier_has_its_tweak() {
        assert_eq!(super::MULTIPLIERS.map(|(key, _)| super::id(key)), ["volume-booster-10", "volume-booster-15", "volume-booster-20"]);
        assert_eq!(super::id(""), "volume-booster-20");
    }
}
