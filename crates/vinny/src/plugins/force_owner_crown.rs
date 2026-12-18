//! ForceOwnerCrown (port of Vencord's): shows a crown next to the server owner's
//! name, even in large servers where Discord hides it.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, Plugin, RenderCtx, Slot};

fn id(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

#[derive(Default)]
pub struct ForceOwnerCrown { owners: RefCell<HashMap<u64, u64>> }

impl ForceOwnerCrown {
    /// Records a server's owner; true if it changed.
    fn learn(&self, g: &Value) -> bool {
        let owner = id(g.get("owner_id")).or_else(|| id(g.get("properties").and_then(|p| p.get("owner_id"))));
        let (Some(guild), Some(owner)) = (id(g.get("id")), owner) else { return false };
        self.owners.borrow_mut().insert(guild, owner) != Some(owner)
    }
}

impl Plugin for ForceOwnerCrown {
    fn name(&self) -> &'static str { "ForceOwnerCrown" }
    fn description(&self) -> &'static str { "Shows the owner crown next to the server owner, even in large servers" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("forceOwnerCrown") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["READY", "GUILD_CREATE", "GUILD_UPDATE"].iter().enumerate() { ctx.subscribe(i as u16 + 1, e)?; }
        ctx.decorate(0, Slot::MemberName, 0)?;
        ctx.decorate(0, Slot::AuthorName, 0)
    }
    fn stop(&mut self) { self.owners.borrow_mut().clear(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        let changed = match event {
            "READY" => d.get("guilds").and_then(Value::as_array).into_iter().flatten().fold(false, |c, g| self.learn(g) | c),
            _ => self.learn(d),
        };
        if changed { vec![Effect::Redraw(None)] } else { vec![] }
    }
    fn render_at(&self, _: u16, user: u64, ctx: &RenderCtx, _: &Config) -> Option<Decoration> {
        let guild = ctx.place.guild?;
        (self.owners.borrow().get(&guild) == Some(&user)).then(|| Decoration { text: "👑".into(), color: Some(0xFFF0_B232) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Names, Place};
    use serde_json::json;

    #[test]
    fn crown_for_the_owner_of_this_server() {
        let owned = ForceOwnerCrown::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        p.on_gateway(0, "READY", &json!({"guilds": [{"id": "1", "properties": {"owner_id": "5"}}]}), None, &cfg);
        p.on_gateway(0, "GUILD_CREATE", &json!({"id": "2", "owner_id": "6"}), None, &cfg);
        let names = Names::default();
        let at = |g| RenderCtx { now_ms: 0, names: &names, place: Place { channel: None, guild: g }, me: None };
        assert_eq!(p.render_at(0, 5, &at(Some(1)), &cfg).unwrap().text, "👑");
        assert!(p.render_at(0, 5, &at(Some(2)), &cfg).is_none(), "owns a different server");
        assert!(p.render_at(0, 6, &at(None), &cfg).is_none(), "DMs");
        p.on_gateway(0, "GUILD_UPDATE", &json!({"id": "2", "owner_id": "5"}), None, &cfg);
        assert!(p.render_at(0, 5, &at(Some(2)), &cfg).is_some(), "ownership transferred");
        assert!(p.on_gateway(0, "GUILD_CREATE", &json!({"id": "2", "owner_id": "5"}), None, &cfg).is_empty(), "no change, no redraw");
    }
}
