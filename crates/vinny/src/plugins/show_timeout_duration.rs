//! ShowTimeoutDuration (port of Vencord's): shows how long someone is still timed
//! out, on their messages.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, Plugin, Slot};
use crate::util::iso_to_unix;

const KEEP: usize = 5_000;

fn snow(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

/// 125 s → "2m 5s", 7_200 s → "2h"
pub fn remaining(secs: i64) -> String {
    let (d, h, m, s) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60, secs % 60);
    let parts: Vec<String> = [(d, "d"), (h, "h"), (m, "m"), (s, "s")].iter().filter(|(v, _)| *v > 0).take(2).map(|(v, u)| format!("{v}{u}")).collect();
    if parts.is_empty() { "0s".into() } else { parts.join(" ") }
}

#[derive(Default)]
struct State {
    /// (guild, user) → timed out until (unix seconds)
    until: HashMap<(u64, u64), i64>,
    /// message → (guild, author)
    messages: HashMap<u64, (u64, u64)>,
    order: VecDeque<u64>,
}

#[derive(Default)]
pub struct ShowTimeoutDuration { state: RefCell<State> }

impl ShowTimeoutDuration {
    fn learn_member(&self, guild: u64, m: &Value) {
        let Some(user) = snow(m.get("user").and_then(|u| u.get("id"))).or_else(|| snow(m.get("user_id"))) else { return };
        let until = m.get("communication_disabled_until").and_then(Value::as_str).and_then(iso_to_unix);
        let mut s = self.state.borrow_mut();
        match until { Some(t) => { s.until.insert((guild, user), t); } None => { s.until.remove(&(guild, user)); } }
    }
}

impl Plugin for ShowTimeoutDuration {
    fn name(&self) -> &'static str { "ShowTimeoutDuration" }
    fn description(&self) -> &'static str { "Shows how much longer someone is timed out, on their messages" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("showTimeoutDuration") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["MESSAGE_CREATE", "GUILD_MEMBER_UPDATE", "GUILD_CREATE"].iter().enumerate() { ctx.subscribe(i as u16 + 1, e)?; }
        ctx.decorate(0, Slot::MessageHeader, 0)
    }
    fn stop(&mut self) { *self.state.borrow_mut() = State::default(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        let Some(guild) = snow(d.get("guild_id")).or_else(|| if event == "GUILD_CREATE" { snow(d.get("id")) } else { None }) else { return vec![] };
        match event {
            "MESSAGE_CREATE" => {
                let (Some(id), Some(author)) = (snow(d.get("id")), snow(d.get("author").and_then(|a| a.get("id")))) else { return vec![] };
                if let Some(m) = d.get("member") { let mut m = m.clone(); m["user_id"] = Value::String(author.to_string()); self.learn_member(guild, &m); }
                let mut s = self.state.borrow_mut();
                s.messages.insert(id, (guild, author));
                s.order.push_back(id);
                while s.order.len() > KEEP { if let Some(old) = s.order.pop_front() { s.messages.remove(&old); } }
                vec![]
            }
            "GUILD_MEMBER_UPDATE" => { self.learn_member(guild, d); vec![Effect::Redraw(None)] }
            "GUILD_CREATE" => { for m in d.get("members").and_then(Value::as_array).into_iter().flatten() { self.learn_member(guild, m); } vec![] }
            _ => vec![],
        }
    }
    fn render(&self, _: u16, message: u64, now_ms: u64, _: &Config) -> Option<Decoration> {
        let s = self.state.borrow();
        let key = s.messages.get(&message)?;
        let left = s.until.get(key)? - (now_ms / 1000) as i64;
        (left > 0).then(|| Decoration { text: format!("🔇 timed out · {} left", remaining(left)), color: Some(0xFFF2_3F43) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn durations() { assert_eq!((remaining(125), remaining(7_200), remaining(90_061), remaining(0)), ("2m 5s".into(), "2h".into(), "1d 1h".into(), "0s".into())); }

    #[test]
    fn shows_on_timed_out_authors() {
        let owned = ShowTimeoutDuration::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        p.on_gateway(0, "MESSAGE_CREATE", &json!({"guild_id": "1", "id": "100", "author": {"id": "5"}}), None, &cfg);
        assert!(p.render(0, 100, 1_765_000_000_000, &cfg).is_none());
        p.on_gateway(0, "GUILD_MEMBER_UPDATE", &json!({"guild_id": "1", "user": {"id": "5"}, "communication_disabled_until": "2025-12-06T05:50:00+00:00"}), None, &cfg);
        // 2025-12-06T05:46:40Z = 1765000000
        assert_eq!(p.render(0, 100, 1_765_000_000_000, &cfg).unwrap().text, "🔇 timed out · 3m 20s left");
        assert!(p.render(0, 100, 1_765_000_300_000, &cfg).is_none(), "over");
        p.on_gateway(0, "GUILD_MEMBER_UPDATE", &json!({"guild_id": "1", "user": {"id": "5"}, "communication_disabled_until": null}), None, &cfg);
        assert!(p.render(0, 100, 1_765_000_000_000, &cfg).is_none(), "lifted");
    }
}
