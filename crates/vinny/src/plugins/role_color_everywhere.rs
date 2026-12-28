//! RoleColorEverywhere (port of Vencord's): role colours in mentions, calls and lists. The loader
//! draws them (`role_colors.rs`); its tweak holds the options.

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

pub struct RoleColorEverywhere;

/// In the tweak's order.
const SWITCHES: [(&str, &str, &str, bool); 6] = [
    ("chatMentions", "Chat Mentions", "Show role colors in chat mentions (including in the message box)", true),
    ("memberList", "Member List", "Show role colors in member list role headers", true),
    ("voiceUsers", "Voice Users", "Show role colors in the voice chat user list", true),
    ("reactorsList", "Reactors List", "Show role colors in the reactors list", true),
    ("pollResults", "Poll Results", "Show role colors in the poll results", true),
    ("colorChatMessages", "Color Chat Messages", "Color chat messages based on the author's role color", false),
];

/// `role-colors:<each switch>:<messageSaturation>`
fn tweak(cfg: &Config) -> String {
    let saturation = cfg.get("messageSaturation").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()))
        .filter(|v| v.is_finite()).map_or(30, |v| v.round().clamp(0.0, 100.0) as u8);
    let switches: Vec<String> = SWITCHES.iter().map(|s| cfg.bool(s.0).to_string()).collect();
    format!("role-colors:{}:{saturation}", switches.join(":"))
}

impl Plugin for RoleColorEverywhere {
    fn name(&self) -> &'static str { "RoleColorEverywhere" }
    fn description(&self) -> &'static str { "Adds the top role color anywhere possible" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("roleColorEverywhere") }
    fn options(&self) -> Vec<Opt> {
        let mut all: Vec<Opt> = SWITCHES.iter().map(|(key, title, description, on)| Opt { key, title, description, kind: OptKind::Bool(*on) }).collect();
        // Text: the settings page can't edit an `OptKind::Number`.
        all.push(Opt { key: "messageSaturation", title: "Message Saturation", description: "Intensity of message coloring, 0 to 100.", kind: OptKind::Text("30") });
        all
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
    fn the_tweak_has_every_option() {
        let mut c = Config::new(&RoleColorEverywhere.options(), None);
        assert_eq!(tweak(&c), "role-colors:true:true:true:true:true:false:30", "Vencord's defaults");
        c.set("messageSaturation", json!("400"));
        c.set("colorChatMessages", json!(true));
        assert_eq!(tweak(&c), "role-colors:true:true:true:true:true:true:100");
    }
}
