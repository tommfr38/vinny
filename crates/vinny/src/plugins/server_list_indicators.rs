//! ServerListIndicators (port of Vencord's): how many friends are online and how
//! many servers you're in, at the top of the server list.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin, Widget};

fn snow(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

#[derive(Default)]
struct Counts { friends: HashSet<u64>, online: HashMap<u64, bool>, guilds: HashSet<u64> }

#[derive(Default)]
pub struct ServerListIndicators { s: RefCell<Counts> }

impl ServerListIndicators {
    pub fn online_friends(&self) -> usize {
        let s = self.s.borrow();
        s.friends.iter().filter(|f| s.online.get(f).copied().unwrap_or(false)).count()
    }
    fn presence(&self, p: &Value) {
        let Some(id) = snow(p.get("user_id")).or_else(|| snow(p.get("user").and_then(|u| u.get("id")))) else { return };
        let on = p.get("status").and_then(Value::as_str).is_some_and(|s| s != "offline" && s != "invisible");
        self.s.borrow_mut().online.insert(id, on);
    }
}

impl Plugin for ServerListIndicators {
    fn name(&self) -> &'static str { "ServerListIndicators" }
    fn description(&self) -> &'static str { "Shows online friends and server count above the server list" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("serverListIndicators") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "mode", title: "Show", description: "", kind: OptKind::Select { options: &[("both", "Online friends and servers"), ("friends", "Online friends"), ("servers", "Servers")], default: "both" } }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["READY", "READY_SUPPLEMENTAL", "PRESENCE_UPDATE", "RELATIONSHIP_ADD", "RELATIONSHIP_REMOVE", "GUILD_CREATE", "GUILD_DELETE"].iter().enumerate() {
            ctx.subscribe(i as u16 + 1, e)?;
        }
        ctx.mount(0, "server-list")
    }
    fn stop(&mut self) { *self.s.borrow_mut() = Counts::default(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        let before = (self.online_friends(), self.s.borrow().guilds.len());
        match event {
            "READY" => {
                let mut s = self.s.borrow_mut();
                s.friends = d.get("relationships").and_then(Value::as_array).into_iter().flatten()
                    .filter(|r| r.get("type").and_then(Value::as_u64) == Some(1)).filter_map(|r| snow(r.get("id"))).collect();
                s.guilds = d.get("guilds").and_then(Value::as_array).into_iter().flatten().filter_map(|g| snow(g.get("id"))).collect();
            }
            "READY_SUPPLEMENTAL" => {
                let friends = d.get("merged_presences").and_then(|m| m.get("friends")).and_then(Value::as_array);
                for p in friends.into_iter().flatten() { self.presence(p); }
            }
            "PRESENCE_UPDATE" if d.get("guild_id").is_none() => self.presence(d),
            "RELATIONSHIP_ADD" if d.get("type").and_then(Value::as_u64) == Some(1) => { if let Some(id) = snow(d.get("id")) { self.s.borrow_mut().friends.insert(id); } }
            "RELATIONSHIP_REMOVE" => { if let Some(id) = snow(d.get("id")) { self.s.borrow_mut().friends.remove(&id); } }
            "GUILD_CREATE" => { if let Some(id) = snow(d.get("id")) { self.s.borrow_mut().guilds.insert(id); } }
            "GUILD_DELETE" if d.get("unavailable").and_then(Value::as_bool) != Some(true) => { if let Some(id) = snow(d.get("id")) { self.s.borrow_mut().guilds.remove(&id); } }
            _ => {}
        }
        let after = (self.online_friends(), self.s.borrow().guilds.len());
        if before != after { vec![Effect::Refresh] } else { vec![] }
    }
    fn widget(&self, _: u16, cfg: &Config) -> Option<Widget> {
        let (friends, servers) = (format!("{} online", self.online_friends()), format!("{} servers", self.s.borrow().guilds.len()));
        Some(match cfg.str("mode") {
            "friends" => Widget::Muted(friends),
            "servers" => Widget::Muted(servers),
            _ => Widget::Column(vec![Widget::Muted(friends), Widget::Muted(servers)]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn counts() {
        let owned = ServerListIndicators::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::new(&p.options(), None);
        p.on_gateway(0, "READY", &json!({"relationships": [{"id": "1", "type": 1}, {"id": "2", "type": 1}, {"id": "3", "type": 2}], "guilds": [{"id": "9"}]}), None, &cfg);
        assert_eq!(p.on_gateway(0, "READY_SUPPLEMENTAL", &json!({"merged_presences": {"friends": [{"user_id": "1", "status": "online"}, {"user_id": "3", "status": "online"}]}}), None, &cfg), vec![Effect::Refresh]);
        assert_eq!(p.widget(0, &cfg), Some(Widget::Column(vec![Widget::Muted("1 online".into()), Widget::Muted("1 servers".into())])));
        p.on_gateway(0, "PRESENCE_UPDATE", &json!({"user": {"id": "2"}, "status": "idle"}), None, &cfg);
        assert!(p.on_gateway(0, "PRESENCE_UPDATE", &json!({"user": {"id": "2"}, "status": "dnd"}), None, &cfg).is_empty(), "count unchanged");
        assert_eq!(owned.online_friends(), 2);
        p.on_gateway(0, "PRESENCE_UPDATE", &json!({"user": {"id": "2"}, "status": "offline"}), None, &cfg);
        assert_eq!(owned.online_friends(), 1);
    }
}
