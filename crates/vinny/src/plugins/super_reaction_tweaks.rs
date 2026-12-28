//! SuperReactionTweaks: super reaction by default in the reaction picker, and how many super
//! reaction effects may play at once. `vault/Research/SuperReactionTweaks.md`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// Vencord's slider with `stickToMarkers`.
const LIMITS: [(&str, &str); 8] = [("0", "0"), ("5", "5"), ("10", "10"), ("20", "20"), ("40", "40"), ("60", "60"), ("80", "80"), ("100", "100")];

pub struct SuperReactionTweaks;

impl Plugin for SuperReactionTweaks {
    fn name(&self) -> &'static str { "SuperReactionTweaks" }
    fn description(&self) -> &'static str { "Customize the limit of Super Reactions playing at once, and super react by default" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("superReactionTweaks") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "superReactByDefault", title: "Reaction picker will default to Super Reactions", description: "", kind: OptKind::Bool(true) },
            Opt { key: "unlimitedSuperReactionPlaying", title: "Remove the limit on Super Reactions playing at once", description: "", kind: OptKind::Bool(false) },
            Opt { key: "superReactionPlayingLimit", title: "Max Super Reactions to play at once. 0 to disable playing Super Reactions", description: "", kind: OptKind::Select { options: &LIMITS, default: "20" } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if ctx.config.bool("superReactByDefault") { ctx.tweak("super-react-default")?; }
        let limit = if ctx.config.bool("unlimitedSuperReactionPlaying") {
            "all".to_string()
        } else {
            ctx.config.get("superReactionPlayingLimit").and_then(|v| v.as_str()?.parse::<u32>().ok()).unwrap_or(20).to_string()
        };
        ctx.tweak(&format!("super-reaction-limit-{limit}"))
    }
}
