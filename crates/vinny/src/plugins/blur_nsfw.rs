//! BlurNSFW (port of Vencord's blurNSFW): pictures and videos in age-restricted channels are
//! blurred until the mouse is over them. The work is the loader's (`blur_nsfw.rs`).

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

/// The options as one tweak: `blur-nsfw:<px>:<id>,<id>`.
fn tweak(cfg: &Config) -> String {
    let amount = cfg.get("blurAmount").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).filter(|a| a.is_finite()).unwrap_or(10.0);
    let ignored: Vec<&str> = cfg.str("ignoredChannels").split(|c: char| !c.is_ascii_digit()).filter(|id| id.parse::<u64>().is_ok()).collect();
    // 0 is Vencord's least. The upper end is Vinny's: nothing is left to see long before it.
    format!("blur-nsfw:{}:{}", amount.clamp(0.0, 200.0), ignored.join(","))
}

pub struct BlurNsfw;

impl Plugin for BlurNsfw {
    fn name(&self) -> &'static str { "BlurNSFW" }
    fn description(&self) -> &'static str { "Blur attachments in NSFW channels until hovered" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("blurNsfw") }
    fn options(&self) -> Vec<Opt> {
        vec![
            // Text: the settings page can't edit an `OptKind::Number`.
            Opt { key: "blurAmount", title: "Blur Amount (in pixels)", description: "", kind: OptKind::Text("10") },
            Opt { key: "ignoredChannels", title: "Ignored Channels", description: "List of channel IDs to not blur attachments in, separated by a space or comma", kind: OptKind::Multiline("") },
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
        let of = |saved: serde_json::Value| tweak(&Config::new(&BlurNsfw.options(), Some(&saved)));
        assert_eq!(of(json!({})), "blur-nsfw:10:", "Vencord's defaults");
        assert_eq!(of(json!({"blurAmount": " 2.5 ", "ignoredChannels": "12, 34 56\n78"})), "blur-nsfw:2.5:12,34,56,78");
        assert_eq!(of(json!({"blurAmount": "-3"})), "blur-nsfw:0:");
        assert_eq!(of(json!({"blurAmount": "much", "ignoredChannels": "general"})), "blur-nsfw:10:");
        assert_eq!(of(json!({"blurAmount": 99999})), "blur-nsfw:200:");
    }
}
