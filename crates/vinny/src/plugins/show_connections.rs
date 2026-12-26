//! ShowConnections (port of Vencord's): the icons of someone's connected accounts on their
//! popout and beside their DM. The work is the loader's (`connections.rs`).

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

/// The options as one tweak: `show-connections:<icon px>:<gap px>`.
fn tweak(cfg: &Config) -> String {
    let size = cfg.get("iconSize").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).filter(|s| s.is_finite()).unwrap_or(32.0);
    let gap = match cfg.str("iconSpacing") { "compact" => 4, "roomy" => 8, _ => 6 };
    // At least Vencord's 1; the upper end is Vinny's, wider than any profile.
    format!("show-connections:{}:{gap}", size.round().clamp(1.0, 512.0) as u32)
}

pub struct ShowConnections;

impl Plugin for ShowConnections {
    fn name(&self) -> &'static str { "ShowConnections" }
    fn description(&self) -> &'static str { "Show connected accounts in user popouts and the DM sidebar" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("showConnections") }
    fn options(&self) -> Vec<Opt> {
        vec![
            // Text: the settings page can't edit an `OptKind::Number`.
            Opt { key: "iconSize", title: "Icon size (px)", description: "", kind: OptKind::Text("32") },
            Opt { key: "iconSpacing", title: "Icon margin", description: "", kind: OptKind::Select {
                options: &[("compact", "Compact"), ("cozy", "Cozy"), ("roomy", "Roomy")], default: "cozy",
            } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = tweak(ctx.config);
        ctx.tweak(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn options_go_into_the_tweak() {
        let of = |saved: serde_json::Value| tweak(&Config::new(&ShowConnections.options(), Some(&saved)));
        assert_eq!(of(json!({})), "show-connections:32:6", "Vencord's defaults");
        assert_eq!(of(json!({"iconSize": "20", "iconSpacing": "compact"})), "show-connections:20:4");
        assert_eq!(of(json!({"iconSize": " 0 ", "iconSpacing": "roomy"})), "show-connections:1:8");
        assert_eq!(of(json!({"iconSize": "big"})), "show-connections:32:6");
        assert_eq!(of(json!({"iconSize": "99999"})), "show-connections:512:6");
    }
}
