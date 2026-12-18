//! NewGuildSettings (port of Vencord's): when you join a server, apply your
//! preferred notification settings (mute it, mentions only, suppress @everyone...).

use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::{json, Value};

use crate::core::{Category, Config, Ctx, Effect, HttpMethod, Opt, OptKind, Plugin, ThenFx};

fn applied(status: u16, _: &str) -> Vec<Effect> {
    if (200..300).contains(&status) { vec![] } else { vec![Effect::Toast(format!("NewGuildSettings: Discord said no ({status})"))] }
}

/// The PATCH body for a new server.
pub fn body(cfg: &Config) -> Value {
    let level = match cfg.str("messages") { "all" => 0, "nothing" => 2, "default" => 3, _ => 1 };
    json!({
        "muted": cfg.bool("guild"),
        "message_notifications": level,
        "suppress_everyone": cfg.bool("everyone"),
        "suppress_roles": cfg.bool("role"),
        "mute_scheduled_events": cfg.bool("events"),
        // 1 = highlights off, 0 = Discord's default.
        "notify_highlights": if cfg.bool("highlights") { 1 } else { 0 },
    })
}

#[derive(Default)]
pub struct NewGuildSettings {
    /// Servers you were already in (from READY); `None` until READY arrives.
    known: RefCell<Option<HashSet<String>>>,
}

impl Plugin for NewGuildSettings {
    fn name(&self) -> &'static str { "NewGuildSettings" }
    fn description(&self) -> &'static str { "Automatically applies your notification settings to servers you join" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("newGuildSettings") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "guild", title: "Mute the server", description: "", kind: OptKind::Bool(true) },
            Opt { key: "messages", title: "Message notifications", description: "", kind: OptKind::Select { options: &[("mentions", "Only @mentions"), ("all", "All messages"), ("nothing", "Nothing"), ("default", "Server default")], default: "mentions" } },
            Opt { key: "everyone", title: "Suppress @everyone and @here", description: "", kind: OptKind::Bool(true) },
            Opt { key: "role", title: "Suppress all role @mentions", description: "", kind: OptKind::Bool(true) },
            Opt { key: "highlights", title: "Suppress highlights", description: "", kind: OptKind::Bool(true) },
            Opt { key: "events", title: "Mute new events", description: "", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.require_requests()?;
        ctx.subscribe(0, "READY")?;
        ctx.subscribe(1, "GUILD_CREATE")?;
        ctx.subscribe(2, "GUILD_DELETE")
    }
    fn stop(&mut self) { *self.known.borrow_mut() = None; }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, cfg: &Config) -> Vec<Effect> {
        let mut known = self.known.borrow_mut();
        let id = d.get("id").and_then(Value::as_str).map(str::to_string);
        match event {
            "READY" => {
                let ids = d.get("guilds").and_then(Value::as_array).into_iter().flatten().filter_map(|g| g.get("id")?.as_str().map(str::to_string));
                *known = Some(ids.collect());
                vec![]
            }
            // Leaving (not an outage) means rejoining later counts as new again.
            "GUILD_DELETE" if d.get("unavailable").and_then(Value::as_bool) != Some(true) => {
                if let (Some(k), Some(id)) = (known.as_mut(), id) { k.remove(&id); }
                vec![]
            }
            "GUILD_CREATE" => {
                // Before READY, every server looks new: wait for it.
                let (Some(k), Some(id)) = (known.as_mut(), id) else { return vec![] };
                if !k.insert(id.clone()) { return vec![]; }
                vec![Effect::Request {
                    method: HttpMethod::Patch,
                    path: format!("/users/@me/guilds/{id}/settings"),
                    body: Some(body(cfg).to_string()),
                    then: ThenFx::new(applied),
                }]
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_servers() {
        let p = NewGuildSettings::default();
        let cfg = Config::new(&p.options(), None);
        assert!(p.on_gateway(0, "GUILD_CREATE", &json!({"id": "1"}), None, &cfg).is_empty(), "before READY");
        p.on_gateway(0, "READY", &json!({"guilds": [{"id": "1"}, {"id": "2", "unavailable": true}]}), None, &cfg);
        assert!(p.on_gateway(0, "GUILD_CREATE", &json!({"id": "2"}), None, &cfg).is_empty(), "came back from an outage");
        let fx = p.on_gateway(0, "GUILD_CREATE", &json!({"id": "3"}), None, &cfg);
        let Effect::Request { method, path, body, .. } = &fx[0] else { panic!("{fx:?}") };
        assert_eq!((method, path.as_str()), (&HttpMethod::Patch, "/users/@me/guilds/3/settings"));
        let b: Value = serde_json::from_str(body.as_deref().unwrap()).unwrap();
        assert_eq!(b, json!({"muted": true, "message_notifications": 1, "suppress_everyone": true, "suppress_roles": true, "mute_scheduled_events": true, "notify_highlights": 1}));
        assert!(p.on_gateway(0, "GUILD_CREATE", &json!({"id": "3"}), None, &cfg).is_empty(), "once");
        p.on_gateway(0, "GUILD_DELETE", &json!({"id": "3"}), None, &cfg);
        assert_eq!(p.on_gateway(0, "GUILD_CREATE", &json!({"id": "3"}), None, &cfg).len(), 1, "rejoined");
    }
}
