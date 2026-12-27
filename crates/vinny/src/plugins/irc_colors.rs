//! IrcColors (Vencord's `ircColors`): every user's name in a colour of its own. The loader draws
//! them (`irc_colors.rs`); its tweak holds the options.

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

pub struct IrcColors;

/// A percentage from its text box, 0 to 100.
fn percent(cfg: &Config, key: &str, default: u8) -> u8 {
    let value = cfg.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
    value.filter(|v| v.is_finite()).map_or(default, |v| v.round().clamp(0.0, 100.0) as u8)
}

/// `irc-colors:<lightness>:<saturation>:<memberListColors>:<withoutColor>:<inDms>:<seed>`
fn tweak(cfg: &Config) -> String {
    format!("irc-colors:{}:{}:{}:{}:{}:{}", percent(cfg, "lightness", 70), percent(cfg, "saturation", 100),
        cfg.bool("memberListColors"), cfg.bool("applyColorOnlyToUsersWithoutColor"), cfg.bool("applyColorOnlyInDms"), cfg.str("seed"))
}

impl Plugin for IrcColors {
    fn name(&self) -> &'static str { "IrcColors" }
    fn description(&self) -> &'static str { "Makes username colors in chat unique, like in IRC clients" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("ircColors") }
    fn options(&self) -> Vec<Opt> {
        vec![
            // Text: the settings page can't edit an `OptKind::Number`.
            Opt { key: "lightness", title: "Lightness", description: "Lightness, in %. Change if the colors are too light or too dark", kind: OptKind::Text("70") },
            Opt { key: "saturation", title: "Saturation", description: "Saturation, in %. Change if the colors are too vibrant or dull", kind: OptKind::Text("100") },
            Opt { key: "seed", title: "Seed", description: "Changing this will shuffle everyone's username color to a new color", kind: OptKind::Text("") },
            Opt { key: "memberListColors", title: "Member List Colors", description: "Replace role colors in the member list", kind: OptKind::Bool(true) },
            Opt { key: "applyColorOnlyToUsersWithoutColor", title: "Apply Color Only To Users Without Color", description: "Apply colors only to users who don't have a predefined color", kind: OptKind::Bool(false) },
            Opt { key: "applyColorOnlyInDms", title: "Apply Color Only In DMs", description: "Apply colors only in direct messages; do not apply colors in servers.", kind: OptKind::Bool(false) },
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
    fn the_tweak_has_every_option() {
        let mut c = Config::new(&IrcColors.options(), None);
        assert_eq!(tweak(&c), "irc-colors:70:100:true:false:false:", "Vencord's defaults");
        for (key, value) in [("lightness", json!("400")), ("saturation", json!("x")), ("seed", json!("a:b")), ("memberListColors", json!(false)), ("applyColorOnlyInDms", json!(true))] { c.set(key, value); }
        assert_eq!(tweak(&c), "irc-colors:100:100:false:false:true:a:b");
    }
}
