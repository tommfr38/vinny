//! CallTimer (port of Vencord's): how long you've been in the current call, in the
//! user panel.

use std::cell::Cell;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, Panel, Plugin};

fn snow(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

/// 75 s → "1:15", 3_725 s → "1:02:05"
pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[derive(Default)]
pub struct CallTimer {
    me: Cell<Option<u64>>,
    channel: Cell<Option<u64>>,
    /// When the call started; set on the first draw after joining.
    since: Cell<Option<u64>>,
}

impl Plugin for CallTimer {
    fn name(&self) -> &'static str { "CallTimer" }
    fn description(&self) -> &'static str { "Shows how long you've been in a call" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("callTimer") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.subscribe(1, "READY")?;
        ctx.subscribe(2, "VOICE_STATE_UPDATE")?;
        ctx.user_panel(0)
    }
    fn stop(&mut self) { self.channel.set(None); self.since.set(None); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        match event {
            "READY" => { self.me.set(snow(d.get("user").and_then(|u| u.get("id")))); vec![] }
            "VOICE_STATE_UPDATE" if snow(d.get("user_id")).is_some() && snow(d.get("user_id")) == self.me.get() => {
                let channel = snow(d.get("channel_id"));
                if channel == self.channel.get() { return vec![]; }
                // Moving to another channel restarts the timer, like Vencord's.
                self.channel.set(channel);
                self.since.set(None);
                vec![Effect::Refresh]
            }
            _ => vec![],
        }
    }
    fn panel(&self, _: u16, now_ms: u64, _: &Config) -> Option<Panel> {
        self.channel.get()?;
        let since = *self.since.get().get_or_insert(now_ms);
        self.since.set(Some(since));
        Some(Panel { title: "In call".into(), subtitle: clock(now_ms.saturating_sub(since) / 1000), image: None, buttons: vec![], ticking: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn times_your_calls() {
        assert_eq!((clock(75), clock(3_725), clock(0)), ("1:15".into(), "1:02:05".into(), "0:00".into()));
        let owned = CallTimer::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        p.on_gateway(0, "READY", &json!({"user": {"id": "5"}}), None, &cfg);
        assert!(p.on_gateway(0, "VOICE_STATE_UPDATE", &json!({"user_id": "6", "channel_id": "1"}), None, &cfg).is_empty(), "someone else");
        assert!(p.panel(0, 1_000, &cfg).is_none());
        assert_eq!(p.on_gateway(0, "VOICE_STATE_UPDATE", &json!({"user_id": "5", "channel_id": "1"}), None, &cfg), vec![Effect::Refresh]);
        assert_eq!(p.panel(0, 10_000, &cfg).unwrap().subtitle, "0:00");
        assert_eq!(p.panel(0, 85_000, &cfg).unwrap().subtitle, "1:15");
        p.on_gateway(0, "VOICE_STATE_UPDATE", &json!({"user_id": "5", "channel_id": null}), None, &cfg);
        assert!(p.panel(0, 90_000, &cfg).is_none(), "left");
    }
}
