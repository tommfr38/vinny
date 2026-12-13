//! BetterSessions (port of Vencord's background check): notifies you when a new
//! session logs in to your account. Vencord also lets you rename sessions in its
//! settings page; Phoenix doesn't let plugins add to that page yet.

use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin};

const EVENT: &str = "SESSIONS_REPLACE";

/// (id, "desktop on windows") for each session in a SESSIONS_REPLACE payload.
pub fn sessions(data: &Value) -> Vec<(String, String)> {
    let list = data.as_array().or_else(|| data.get("sessions").and_then(Value::as_array));
    list.map(|l| {
        l.iter()
            .filter_map(|s| {
                let id = s.get("session_id")?.as_str()?.to_string();
                if id == "all" { return None; } // Discord's aggregate entry
                let info = s.get("client_info");
                let get = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_str).filter(|v| !v.is_empty() && *v != "unknown");
                let what = match (get("client"), get("os")) {
                    (Some(c), Some(o)) => format!("{c} on {o}"),
                    (Some(c), None) => c.to_string(),
                    (None, Some(o)) => format!("a device on {o}"),
                    (None, None) => "an unknown device".into(),
                };
                Some((id, what))
            })
            .collect()
    })
    .unwrap_or_default()
}

#[derive(Default)]
pub struct BetterSessions { known: RefCell<Option<HashSet<String>>> }

impl Plugin for BetterSessions {
    fn name(&self) -> &'static str { "BetterSessions" }
    fn description(&self) -> &'static str { "Get a notification when a new session logs in to your account" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("betterSessions") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "sticky", title: "Keep the notification until dismissed", description: "Leave it on screen until you close it", kind: OptKind::Bool(true) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        *self.known.borrow_mut() = None; // the first update after starting is the baseline
        ctx.subscribe(0, EVENT)
    }
    fn stop(&mut self) { *self.known.borrow_mut() = None; }
    fn on_gateway(&self, _: u16, event: &str, data: &Value, cfg: &Config) -> Vec<Effect> {
        if event != EVENT { return vec![]; }
        let now = sessions(data);
        let mut known = self.known.borrow_mut();
        let Some(seen) = known.as_mut() else {
            *known = Some(now.into_iter().map(|(id, _)| id).collect());
            return vec![];
        };
        let mut out = Vec::new();
        for (id, what) in now {
            if seen.insert(id) {
                out.push(Effect::Notify {
                    title: "New login to your account".into(),
                    body: Some(format!("A session started from {what}. If this wasn't you, change your password.")),
                    timeout: (!cfg.bool("sticky")).then_some(std::time::Duration::from_secs(10)),
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn s(id: &str, client: &str, os: &str) -> Value { json!({ "session_id": id, "client_info": { "client": client, "os": os } }) }

    #[test]
    fn first_update_is_the_baseline_then_new_ones_notify() {
        let p = BetterSessions::default();
        let cfg = Config::default();
        assert!(p.on_gateway(0, EVENT, &json!([s("a", "desktop", "windows"), s("all", "", "")]), &cfg).is_empty());
        assert!(p.on_gateway(0, EVENT, &json!([s("a", "desktop", "windows")]), &cfg).is_empty());
        let fx = p.on_gateway(0, EVENT, &json!([s("a", "desktop", "windows"), s("b", "mobile", "android")]), &cfg);
        assert_eq!(fx.len(), 1);
        assert!(matches!(&fx[0], Effect::Notify { body: Some(b), .. } if b.contains("mobile on android")));
        assert!(p.on_gateway(0, EVENT, &json!([s("b", "mobile", "android")]), &cfg).is_empty(), "no repeat");
        assert!(matches!(&fx[0], Effect::Notify { timeout: Some(_), .. }), "follows the setting (unset = false here)");
    }

    #[test]
    fn sticky_logins_have_no_deadline() {
        let p = BetterSessions::default();
        let mut cfg = Config::default();
        cfg.set("sticky", json!(true));
        p.on_gateway(0, EVENT, &json!([]), &cfg);
        let fx = p.on_gateway(0, EVENT, &json!([s("a", "mobile", "ios")]), &cfg);
        assert!(matches!(fx.as_slice(), [Effect::Notify { timeout: None, .. }]));
    }

    #[test]
    fn describes_devices() {
        let v = json!([{ "session_id": "x", "client_info": { "client": "web", "os": "unknown" } }, { "session_id": "y" }]);
        assert_eq!(sessions(&v), [("x".into(), "web".into()), ("y".into(), "an unknown device".into())]);
        assert!(sessions(&json!({"nope": 1})).is_empty());
    }
}
