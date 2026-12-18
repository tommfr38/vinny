//! MessageLatency (port of Vencord's): shows ⏱ on messages that took a while to
//! send, measured from the client's nonce to the server's message id.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, Opt, OptKind, Plugin, Slot};

const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
const KEEP: usize = 2_000;

pub fn snowflake_ms(id: u64) -> u64 { (id >> 22) + DISCORD_EPOCH_MS }

/// How long a message took (ms), from its nonce to its id; `None` if the nonce
/// isn't a snowflake (some clients send other nonces) or the clocks disagree.
pub fn latency_ms(msg: &Value) -> Option<u64> {
    let id: u64 = msg.get("id")?.as_str()?.parse().ok()?;
    let nonce: u64 = msg.get("nonce").and_then(|n| n.as_str().map(str::to_string).or_else(|| n.as_u64().map(|x| x.to_string())))?.parse().ok()?;
    let (sent, made) = (snowflake_ms(nonce), snowflake_ms(id));
    // Nonces from far in the past/future aren't send times.
    (made >= sent && made - sent < 3_600_000 && sent > DISCORD_EPOCH_MS + 1).then(|| made - sent)
}

#[derive(Default)]
pub struct MessageLatency { seen: RefCell<(HashMap<u64, u64>, VecDeque<u64>)> }

impl Plugin for MessageLatency {
    fn name(&self) -> &'static str { "MessageLatency" }
    fn description(&self) -> &'static str { "Shows when a message took a long time to send" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("messageLatency") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "latency", title: "Threshold (seconds)", description: "Only show it when a message took at least this long", kind: OptKind::Number(2.0) },
            Opt { key: "showMillis", title: "Show milliseconds", description: "", kind: OptKind::Bool(false) },
            Opt { key: "ignoreBots", title: "Ignore bots", description: "", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.subscribe(1, "MESSAGE_CREATE")?;
        ctx.decorate(0, Slot::MessageHeader, 0)
    }
    fn stop(&mut self) { *self.seen.borrow_mut() = Default::default(); }
    fn on_gateway(&self, _: u16, _: &str, d: &Value, _me: Option<u64>, cfg: &Config) -> Vec<Effect> {
        if cfg.bool("ignoreBots") && d.get("author").and_then(|a| a.get("bot")).and_then(Value::as_bool) == Some(true) { return vec![]; }
        let (Some(ms), Some(id)) = (latency_ms(d), d.get("id").and_then(|i| i.as_str()?.parse().ok())) else { return vec![] };
        let threshold = (cfg.num("latency").max(0.0) * 1000.0) as u64;
        if ms < threshold { return vec![]; }
        let mut seen = self.seen.borrow_mut();
        seen.0.insert(id, ms);
        seen.1.push_back(id);
        while seen.1.len() > KEEP { if let Some(old) = seen.1.pop_front() { seen.0.remove(&old); } }
        vec![Effect::Redraw(Some(id))]
    }
    fn render(&self, _: u16, message: u64, _: u64, cfg: &Config) -> Option<Decoration> {
        let ms = *self.seen.borrow().0.get(&message)?;
        let text = if cfg.bool("showMillis") { format!("⏱ {:.3}s", ms as f64 / 1000.0) } else { format!("⏱ {}s", (ms as f64 / 1000.0).round() as u64) };
        let threshold = (cfg.num("latency").max(0.1) * 1000.0) as u64;
        let color = if ms >= threshold * 2 { 0xFFF2_3F43 } else { 0xFFF0_B232 };
        Some(Decoration { text, color: Some(color) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sf(ms: u64) -> u64 { (ms - DISCORD_EPOCH_MS) << 22 }

    #[test]
    fn measures_and_shows_slow_messages() {
        let owned = MessageLatency::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::new(&p.options(), None);
        let t = 1_765_000_000_000;
        let slow = json!({"id": sf(t + 4_600).to_string(), "nonce": sf(t).to_string(), "author": {"id": "5"}});
        assert_eq!(latency_ms(&slow), Some(4_600));
        let fx = p.on_gateway(0, "MESSAGE_CREATE", &slow, None, &cfg);
        let id = sf(t + 4_600);
        assert_eq!(fx, vec![Effect::Redraw(Some(id))]);
        assert_eq!(p.render(0, id, 0, &cfg), Some(Decoration { text: "⏱ 5s".into(), color: Some(0xFFF2_3F43) }));
        let fast = json!({"id": sf(t + 300).to_string(), "nonce": sf(t).to_string()});
        assert!(p.on_gateway(0, "MESSAGE_CREATE", &fast, None, &cfg).is_empty(), "under the threshold");
        assert_eq!(latency_ms(&json!({"id": "1", "nonce": "hello"})), None);
        let bot = json!({"id": sf(t + 9_000).to_string(), "nonce": sf(t).to_string(), "author": {"bot": true}});
        assert!(p.on_gateway(0, "MESSAGE_CREATE", &bot, None, &cfg).is_empty());
    }
}
