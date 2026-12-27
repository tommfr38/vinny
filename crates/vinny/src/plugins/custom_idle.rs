//! CustomIdle (port of Vencord's customIdle): how long until you go idle, and whether you stay
//! idle when you come back. The work is the loader's (`custom_idle.rs`).

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

/// Vencord's slider (0 to 60), as a list: the page can't edit a number.
const MINUTES: &[(&str, &str)] = &[
    ("0", "0"), ("1", "1"), ("2", "2"), ("3", "3"), ("4", "4"), ("5", "5"), ("10", "10"), ("15", "15"), ("20", "20"),
    ("25", "25"), ("30", "30"), ("35", "35"), ("40", "40"), ("45", "45"), ("50", "50"), ("55", "55"), ("60", "60"),
];

/// The options as one tweak: `custom-idle:<minutes>:<0|1>`.
fn tweak(cfg: &Config) -> String {
    let minutes = cfg.get("idleTimeout").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).filter(|m| m.is_finite() && *m >= 0.0).unwrap_or(10.0);
    format!("custom-idle:{}:{}", minutes.min(1440.0).round() as u32, cfg.bool("remainInIdle") as u8)
}

pub struct CustomIdle;

impl Plugin for CustomIdle {
    fn name(&self) -> &'static str { "CustomIdle" }
    fn description(&self) -> &'static str { "Allows you to set the time before Discord goes idle (or disable auto-idle)" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("customIdle") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "idleTimeout", title: "Idle Timeout", description: "Minutes before Discord goes idle (0 to disable auto-idle)", kind: OptKind::Select { options: MINUTES, default: "10" } },
            Opt { key: "remainInIdle", title: "Remain In Idle", description: "When you come back to Discord, remain idle until you confirm you want to go online", kind: OptKind::Bool(true) },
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
        let of = |saved: serde_json::Value| tweak(&Config::new(&CustomIdle.options(), Some(&saved)));
        assert_eq!(of(json!({})), "custom-idle:10:1", "Vencord's defaults");
        assert_eq!(of(json!({"idleTimeout": "0", "remainInIdle": false})), "custom-idle:0:0");
        assert_eq!(of(json!({"idleTimeout": 7.0})), "custom-idle:7:1");
        assert_eq!(of(json!({"idleTimeout": "soon"})), "custom-idle:10:1");
    }
}
