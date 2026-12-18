//! MutualGroupDMs (port of Vencord's): a "Mutual Groups" section on profiles,
//! listing the group DMs you share with someone.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, Plugin};

const GROUP_DM: u64 = 3;

#[derive(Clone, Default)]
struct Group { name: Option<String>, members: BTreeSet<u64> }

fn ids(v: Option<&Value>) -> impl Iterator<Item = u64> + '_ {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().or_else(|| x.get("id")?.as_str())?.parse().ok())
}

#[derive(Default)]
pub struct MutualGroupDms { groups: RefCell<BTreeMap<String, Group>> }

impl MutualGroupDms {
    fn learn(&self, c: &Value) {
        if c.get("type").and_then(Value::as_u64) != Some(GROUP_DM) { return; }
        let Some(id) = c.get("id").and_then(Value::as_str) else { return };
        let members = ids(c.get("recipient_ids")).chain(ids(c.get("recipients"))).collect();
        let name = c.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).map(str::to_string);
        self.groups.borrow_mut().insert(id.into(), Group { name, members });
    }

    /// "Weekend crew · Unnamed group (3 people)"
    pub fn shared_with(&self, user: u64) -> Option<String> {
        let groups = self.groups.borrow();
        let names: Vec<String> = groups.values().filter(|g| g.members.contains(&user))
            .map(|g| g.name.clone().unwrap_or_else(|| format!("Unnamed group ({} people)", g.members.len() + 1)))
            .collect();
        (!names.is_empty()).then(|| names.join(" · "))
    }
}

impl Plugin for MutualGroupDms {
    fn name(&self) -> &'static str { "MutualGroupDMs" }
    fn description(&self) -> &'static str { "Shows the group DMs you share with someone on their profile" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("mutualGroupDMs") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["READY", "CHANNEL_CREATE", "CHANNEL_UPDATE", "CHANNEL_DELETE", "CHANNEL_RECIPIENT_ADD", "CHANNEL_RECIPIENT_REMOVE"].iter().enumerate() {
            ctx.subscribe(i as u16 + 1, e)?;
        }
        ctx.profile_section(0, "Mutual Groups", 0)
    }
    fn stop(&mut self) { self.groups.borrow_mut().clear(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        match event {
            "READY" => for c in d.get("private_channels").and_then(Value::as_array).into_iter().flatten() { self.learn(c) },
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => self.learn(d),
            "CHANNEL_DELETE" => { if let Some(id) = d.get("id").and_then(Value::as_str) { self.groups.borrow_mut().remove(id); } }
            "CHANNEL_RECIPIENT_ADD" | "CHANNEL_RECIPIENT_REMOVE" => {
                let (Some(ch), Some(user)) = (d.get("channel_id").and_then(Value::as_str), d.get("user").and_then(|u| u.get("id")?.as_str()?.parse().ok())) else { return vec![] };
                if let Some(g) = self.groups.borrow_mut().get_mut(ch) {
                    if event == "CHANNEL_RECIPIENT_ADD" { g.members.insert(user); } else { g.members.remove(&user); }
                }
            }
            _ => {}
        }
        vec![]
    }
    fn render(&self, _: u16, user: u64, _: u64, _: &Config) -> Option<Decoration> {
        Some(Decoration { text: self.shared_with(user)?, color: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_shared_groups() {
        let owned = MutualGroupDms::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        p.on_gateway(0, "READY", &json!({"private_channels": [
            {"id": "1", "type": 3, "name": "Weekend crew", "recipient_ids": ["5", "6"]},
            {"id": "2", "type": 3, "recipient_ids": ["5"]},
            {"id": "3", "type": 1, "recipient_ids": ["5"]},
        ]}), None, &cfg);
        assert_eq!(p.render(0, 5, 0, &cfg).unwrap().text, "Weekend crew · Unnamed group (2 people)");
        assert_eq!(p.render(0, 6, 0, &cfg).unwrap().text, "Weekend crew");
        p.on_gateway(0, "CHANNEL_RECIPIENT_REMOVE", &json!({"channel_id": "1", "user": {"id": "6"}}), None, &cfg);
        assert!(p.render(0, 6, 0, &cfg).is_none());
        p.on_gateway(0, "CHANNEL_DELETE", &json!({"id": "2"}), None, &cfg);
        assert_eq!(p.render(0, 5, 0, &cfg).unwrap().text, "Weekend crew");
    }
}
