//! TypingIndicator (port of Vencord's): shows ⌨ next to channels in the channel
//! list when someone is typing there.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, Opt, OptKind, Plugin, RenderCtx, Slot};

/// Discord's typing indicator lasts 10 seconds per TYPING_START.
const TYPING_MS: u64 = 10_000;

fn snow(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

#[derive(Default)]
pub struct TypingIndicator {
    /// channel → user → typing until (ms)
    typing: RefCell<HashMap<u64, HashMap<u64, u64>>>,
}

impl TypingIndicator {
    pub fn typers(&self, channel: u64, now_ms: u64, me: Option<u64>) -> usize {
        self.typing.borrow().get(&channel).map_or(0, |t| t.iter().filter(|(u, until)| **until > now_ms && Some(**u) != me).count())
    }
}

impl Plugin for TypingIndicator {
    fn name(&self) -> &'static str { "TypingIndicator" }
    fn description(&self) -> &'static str { "Shows who's typing next to channels in the channel list" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("typingIndicator") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "includeCurrentChannel", title: "Show it for the channel you're in", description: "", kind: OptKind::Bool(true) },
            Opt { key: "count", title: "Show how many are typing", description: "", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.subscribe(1, "TYPING_START")?;
        ctx.subscribe(2, "MESSAGE_CREATE")?;
        ctx.decorate(0, Slot::ChannelEnd, 0)
    }
    fn stop(&mut self) { self.typing.borrow_mut().clear(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        let Some(channel) = snow(d.get("channel_id")) else { return vec![] };
        match event {
            "TYPING_START" => {
                let (Some(user), Some(ts)) = (snow(d.get("user_id")), d.get("timestamp").and_then(Value::as_u64)) else { return vec![] };
                let mut typing = self.typing.borrow_mut();
                let channel_typers = typing.entry(channel).or_default();
                let until = ts * 1000 + TYPING_MS;
                channel_typers.retain(|_, u| *u > ts * 1000);
                channel_typers.insert(user, until);
                // Redraw now, and again when it runs out.
                vec![Effect::Redraw(Some(channel)), Effect::Delay { ms: TYPING_MS as u32 + 100, then: vec![Effect::Redraw(Some(channel))] }]
            }
            "MESSAGE_CREATE" => {
                let Some(author) = snow(d.get("author").and_then(|a| a.get("id"))) else { return vec![] };
                let removed = self.typing.borrow_mut().get_mut(&channel).is_some_and(|t| t.remove(&author).is_some());
                if removed { vec![Effect::Redraw(Some(channel))] } else { vec![] }
            }
            _ => vec![],
        }
    }
    fn render_at(&self, _: u16, channel: u64, ctx: &RenderCtx, cfg: &Config) -> Option<Decoration> {
        if !cfg.bool("includeCurrentChannel") && ctx.place.channel == Some(channel) { return None; }
        let n = self.typers(channel, ctx.now_ms, ctx.me);
        if n == 0 { return None; }
        let text = if n > 1 && cfg.bool("count") { format!("⌨ {n}") } else { "⌨".into() };
        Some(Decoration { text, color: Some(0xFFB5_BAC1) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Names, Place};
    use serde_json::json;

    #[test]
    fn shows_typers_until_they_stop() {
        let owned = TypingIndicator::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::new(&p.options(), None);
        let names = Names::default();
        let at = |now, me| RenderCtx { now_ms: now, names: &names, place: Place::default(), me };
        let fx = p.on_gateway(0, "TYPING_START", &json!({"channel_id": "1", "user_id": "5", "timestamp": 1000}), None, &cfg);
        assert_eq!(fx[0], Effect::Redraw(Some(1)));
        assert!(matches!(fx[1], Effect::Delay { ms: 10_100, .. }));
        p.on_gateway(0, "TYPING_START", &json!({"channel_id": "1", "user_id": "6", "timestamp": 1002}), None, &cfg);
        assert_eq!(p.render_at(0, 1, &at(1_003_000, None), &cfg).unwrap().text, "⌨ 2");
        assert_eq!(p.render_at(0, 1, &at(1_003_000, Some(6)), &cfg).unwrap().text, "⌨", "not counting yourself");
        p.on_gateway(0, "MESSAGE_CREATE", &json!({"channel_id": "1", "author": {"id": "6"}}), None, &cfg);
        assert_eq!(p.render_at(0, 1, &at(1_003_000, None), &cfg).unwrap().text, "⌨");
        assert!(p.render_at(0, 1, &at(1_010_001, None), &cfg).is_none(), "expired");
    }
}
