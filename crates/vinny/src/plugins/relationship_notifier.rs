//! RelationshipNotifier (port of Vencord's): notifies you when a friend removes you,
//! a friend request is cancelled, or you're removed from a server.
//!
//! Names come from what the gateway already sent this session (READY / GUILD_CREATE /
//! RELATIONSHIP_ADD). A server it didn't name comes with one when you lose it: Vinny
//! adds it to GUILD_DELETE from Discord's own list. Otherwise the ID is shown.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin};

const EVENTS: [&str; 5] = ["READY", "GUILD_CREATE", "RELATIONSHIP_ADD", "RELATIONSHIP_REMOVE", "GUILD_DELETE"];

#[derive(Default)]
struct Names { users: HashMap<String, String>, guilds: HashMap<String, String> }

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> { v.get(k).and_then(Value::as_str) }

fn user_name(u: &Value) -> Option<String> {
    s(u, "global_name").or_else(|| s(u, "username")).map(str::to_string)
}

#[derive(Default)]
pub struct RelationshipNotifier { names: RefCell<Names> }

impl RelationshipNotifier {
    fn remember_relationship(&self, r: &Value) {
        if let (Some(id), Some(name)) = (s(r, "id"), r.get("user").and_then(user_name)) {
            self.names.borrow_mut().users.insert(id.into(), name);
        }
    }
    fn remember_guild(&self, g: &Value) {
        let name = s(g, "name").or_else(|| g.get("properties").and_then(|p| s(p, "name")));
        if let (Some(id), Some(name)) = (s(g, "id"), name) { self.names.borrow_mut().guilds.insert(id.into(), name.into()); }
    }
}

impl Plugin for RelationshipNotifier {
    fn name(&self) -> &'static str { "RelationshipNotifier" }
    fn description(&self) -> &'static str { "Notifies you when a friend removes you, a friend request is cancelled, or you're removed from a server" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("relationshipNotifier") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "friends", title: "Friends", description: "Notify when a friend removes you", kind: OptKind::Bool(true) },
            Opt { key: "friendRequestCancels", title: "Friend Request Cancels", description: "Notify when a friend request is cancelled", kind: OptKind::Bool(true) },
            Opt { key: "servers", title: "Servers", description: "Notify when removed from a server", kind: OptKind::Bool(true) },
            Opt { key: "duration", title: "Notification duration", description: "How long to show each notification",
                kind: OptKind::Select { options: &[("5", "5 seconds"), ("10", "10 seconds"), ("30", "30 seconds"), ("sticky", "Until dismissed")], default: "5" } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in EVENTS.iter().enumerate() { ctx.subscribe(i as u16, e)?; }
        Ok(())
    }
    fn stop(&mut self) { *self.names.borrow_mut() = Names::default(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, cfg: &Config) -> Vec<Effect> {
        let timeout = match cfg.str("duration") {
            "sticky" => None,
            "10" => Some(std::time::Duration::from_secs(10)),
            "30" => Some(std::time::Duration::from_secs(30)),
            _ => Some(std::time::Duration::from_secs(5)),
        };
        let notify = |title: &str, body: String| vec![Effect::Notify { title: title.into(), body: Some(body), timeout }];
        match event {
            "READY" => {
                for r in d.get("relationships").and_then(Value::as_array).into_iter().flatten() { self.remember_relationship(r); }
                for g in d.get("guilds").and_then(Value::as_array).into_iter().flatten() { self.remember_guild(g); }
                vec![]
            }
            "GUILD_CREATE" => { self.remember_guild(d); vec![] }
            "RELATIONSHIP_ADD" => { self.remember_relationship(d); vec![] }
            "RELATIONSHIP_REMOVE" => {
                let Some(id) = s(d, "id") else { return vec![] };
                let name = self.names.borrow().users.get(id).cloned().unwrap_or_else(|| format!("User {id}"));
                // type: 1 friend, 3 incoming request (they cancelled it). 2 = block, 4 = our own request.
                match d.get("type").and_then(Value::as_u64) {
                    Some(1) if cfg.bool("friends") => notify("Friend removed", format!("{name} is no longer your friend.")),
                    Some(3) if cfg.bool("friendRequestCancels") => notify("Friend request cancelled", format!("{name} cancelled their friend request.")),
                    _ => vec![],
                }
            }
            "GUILD_DELETE" => {
                // unavailable = an outage, not a removal.
                if d.get("unavailable").and_then(Value::as_bool) == Some(true) || !cfg.bool("servers") { return vec![]; }
                let Some(id) = s(d, "id") else { return vec![] };
                let remembered = self.names.borrow_mut().guilds.remove(id);
                let name = remembered.or_else(|| s(d, "name").filter(|n| !n.is_empty()).map(str::to_string)).unwrap_or_else(|| format!("Server {id}"));
                notify("Removed from a server", format!("You're no longer in {name}."))
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg() -> Config {
        let mut c = Config::default();
        for k in ["friends", "friendRequestCancels", "servers"] { c.set(k, json!(true)); }
        c
    }
    fn body(fx: &[Effect]) -> String {
        match fx.first() { Some(Effect::Notify { body: Some(b), .. }) => b.clone(), other => format!("{other:?}") }
    }

    #[test]
    fn notification_duration_is_a_plugin_choice() {
        let p = RelationshipNotifier::default();
        let mut cfg = cfg();
        for (value, seconds) in [("", Some(5)), ("5", Some(5)), ("10", Some(10)), ("30", Some(30)), ("sticky", None)] {
            cfg.set("duration", json!(value));
            let fx = p.on_gateway(0, "RELATIONSHIP_REMOVE", &json!({"id":"5","type":1}), &cfg);
            assert!(matches!(fx.as_slice(), [Effect::Notify { timeout, .. }] if *timeout == seconds.map(std::time::Duration::from_secs)));
        }
    }

    #[test]
    fn friends_and_requests() {
        let p = RelationshipNotifier::default();
        p.on_gateway(0, "READY", &json!({"relationships":[{"id":"5","type":1,"user":{"username":"amy","global_name":"Amy"}}]}), &cfg());
        assert_eq!(body(&p.on_gateway(0, "RELATIONSHIP_REMOVE", &json!({"id":"5","type":1}), &cfg())), "Amy is no longer your friend.");
        assert_eq!(body(&p.on_gateway(0, "RELATIONSHIP_REMOVE", &json!({"id":"9","type":3}), &cfg())), "User 9 cancelled their friend request.");
        assert!(p.on_gateway(0, "RELATIONSHIP_REMOVE", &json!({"id":"9","type":2}), &cfg()).is_empty(), "blocks aren't removals");
        assert!(p.on_gateway(0, "RELATIONSHIP_REMOVE", &json!({"id":"5","type":1}), &Config::default()).is_empty(), "option off");
    }

    #[test]
    fn servers() {
        let p = RelationshipNotifier::default();
        p.on_gateway(0, "GUILD_CREATE", &json!({"id":"7","properties":{"name":"Rust"}}), &cfg());
        assert!(p.on_gateway(0, "GUILD_DELETE", &json!({"id":"7","unavailable":true}), &cfg()).is_empty(), "outage");
        assert_eq!(body(&p.on_gateway(0, "GUILD_DELETE", &json!({"id":"7"}), &cfg())), "You're no longer in Rust.");
    }

    #[test]
    fn a_lost_server_is_named_from_memory_then_from_the_event() {
        let p = RelationshipNotifier::default();
        p.on_gateway(0, "GUILD_CREATE", &json!({"id":"7","properties":{"name":"Rust"}}), &cfg());
        let lost = |d: Value| body(&p.on_gateway(0, "GUILD_DELETE", &d, &cfg()));
        assert_eq!(lost(json!({"id":"7","name":"Other"})), "You're no longer in Rust.", "its own memory first");
        assert_eq!(lost(json!({"id":"7","name":"Other"})), "You're no longer in Other.", "then the event's name");
        for unnamed in [json!({"id":"8"}), json!({"id":"8","name":null}), json!({"id":"8","name":""})] {
            assert_eq!(lost(unnamed), "You're no longer in Server 8.");
        }
    }

    #[test]
    fn a_server_that_is_only_down_stays_silent() {
        let p = RelationshipNotifier::default();
        p.on_gateway(0, "GUILD_CREATE", &json!({"id":"7","properties":{"name":"Rust"}}), &cfg());
        for d in [json!({"id":"7","unavailable":true}), json!({"id":"8","unavailable":true,"name":"Other"})] {
            assert!(p.on_gateway(0, "GUILD_DELETE", &d, &cfg()).is_empty());
        }
        assert_eq!(body(&p.on_gateway(0, "GUILD_DELETE", &json!({"id":"7"}), &cfg())), "You're no longer in Rust.", "and is still remembered");
        let mut off = cfg();
        off.set("servers", json!(false));
        assert!(p.on_gateway(0, "GUILD_DELETE", &json!({"id":"8","name":"Other"}), &off).is_empty(), "option off");
    }
}
