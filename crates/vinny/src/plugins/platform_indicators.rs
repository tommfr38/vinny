//! PlatformIndicators (port of Vencord's): shows which devices someone is online
//! on (desktop, mobile, web, console) next to their name.
//!
//! Presence comes from the gateway: READY_SUPPLEMENTAL's merged presences, then
//! PRESENCE_UPDATE. Glyphs are colored by status.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, Opt, OptKind, Plugin, Slot};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presence { pub desktop: Option<String>, pub mobile: Option<String>, pub web: Option<String>, pub embedded: Option<String> }

fn id_of(v: &Value) -> Option<u64> {
    v.get("user_id").or_else(|| v.get("user").and_then(|u| u.get("id"))).and_then(|i| i.as_str()?.parse().ok())
}

pub fn presence_of(v: &Value) -> Presence {
    let cs = v.get("client_status");
    let get = |k: &str| cs.and_then(|c| c.get(k)).and_then(Value::as_str).filter(|s| *s != "offline").map(str::to_string);
    Presence { desktop: get("desktop"), mobile: get("mobile"), web: get("web"), embedded: get("embedded") }
}

fn color(status: &str) -> u32 {
    match status { "online" => 0xFF23_A55A, "idle" => 0xFFF0_B232, "dnd" => 0xFFF2_3F43, _ => 0xFF80_848E }
}

/// The glyphs for a presence; color follows the "best" active status.
pub fn render(p: &Presence) -> Option<Decoration> {
    let parts = [(&p.desktop, "🖥"), (&p.mobile, "📱"), (&p.web, "🌐"), (&p.embedded, "🎮")];
    let on: Vec<_> = parts.iter().filter_map(|(s, g)| s.as_deref().map(|s| (s, *g))).collect();
    if on.is_empty() { return None; }
    let rank = |s: &str| match s { "online" => 0, "dnd" => 1, "idle" => 2, _ => 3 };
    let best = on.iter().map(|(s, _)| *s).min_by_key(|s| rank(s)).unwrap_or("online");
    Some(Decoration { text: on.iter().map(|(_, g)| *g).collect(), color: Some(color(best)) })
}

#[derive(Default)]
pub struct PlatformIndicators { seen: RefCell<HashMap<u64, Presence>> }

impl PlatformIndicators {
    /// Stores one presence; true if it changed.
    fn store(&self, v: &Value) -> Option<u64> {
        let id = id_of(v)?;
        let p = presence_of(v);
        let mut seen = self.seen.borrow_mut();
        let changed = if p == Presence::default() { seen.remove(&id).is_some() } else { seen.insert(id, p.clone()).as_ref() != Some(&p) };
        changed.then_some(id)
    }
}

impl Plugin for PlatformIndicators {
    fn name(&self) -> &'static str { "PlatformIndicators" }
    fn description(&self) -> &'static str { "Shows which devices people are online on, next to their names" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("platformIndicators") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "memberList", title: "In the member list", description: "", kind: OptKind::Bool(true) },
            Opt { key: "messages", title: "On messages", description: "", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.subscribe(1, "READY_SUPPLEMENTAL")?;
        ctx.subscribe(2, "PRESENCE_UPDATE")?;
        if ctx.config.bool("memberList") { ctx.decorate(0, Slot::MemberName, 0)?; }
        if ctx.config.bool("messages") { ctx.decorate(0, Slot::AuthorName, 0)?; }
        Ok(())
    }
    fn stop(&mut self) { self.seen.borrow_mut().clear(); }
    fn render(&self, _: u16, user: u64, _: u64, _: &Config) -> Option<Decoration> {
        render(self.seen.borrow().get(&user)?)
    }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        match event {
            "PRESENCE_UPDATE" => self.store(d).map(|id| vec![Effect::Redraw(Some(id))]).unwrap_or_default(),
            "READY_SUPPLEMENTAL" => {
                let mp = d.get("merged_presences");
                let friends = mp.and_then(|m| m.get("friends")).and_then(Value::as_array).into_iter().flatten();
                let guilds = mp.and_then(|m| m.get("guilds")).and_then(Value::as_array).into_iter().flatten()
                    .filter_map(Value::as_array).flatten();
                for p in friends.chain(guilds) { self.store(p); }
                vec![Effect::Redraw(None)]
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn glyphs_and_colors() {
        let p = presence_of(&json!({"client_status": {"desktop": "idle", "mobile": "online"}}));
        assert_eq!(render(&p), Some(Decoration { text: "🖥📱".into(), color: Some(0xFF23_A55A) }));
        assert_eq!(render(&presence_of(&json!({"client_status": {}}))), None);
    }

    #[test]
    fn tracks_updates() {
        let p = PlatformIndicators::default();
        let cfg = Config::default();
        let up = |s: &str| json!({"user": {"id": "5"}, "client_status": {"web": s}});
        assert_eq!(p.on_gateway(0, "PRESENCE_UPDATE", &up("dnd"), None, &cfg), vec![Effect::Redraw(Some(5))]);
        assert_eq!(p.render(0, 5, 0, &cfg).unwrap().text, "🌐");
        assert!(p.on_gateway(0, "PRESENCE_UPDATE", &up("dnd"), None, &cfg).is_empty(), "no change, no redraw");
        p.on_gateway(0, "PRESENCE_UPDATE", &json!({"user": {"id": "5"}, "client_status": {}}), None, &cfg);
        assert_eq!(p.render(0, 5, 0, &cfg), None, "went offline");
        p.on_gateway(0, "READY_SUPPLEMENTAL", &json!({"merged_presences": {"friends": [{"user_id": "7", "client_status": {"mobile": "online"}}], "guilds": [[{"user_id": "8", "client_status": {"embedded": "idle"}}]]}}), None, &cfg);
        assert_eq!(p.render(0, 7, 0, &cfg).unwrap().text, "📱");
        assert_eq!(p.render(0, 8, 0, &cfg).unwrap().text, "🎮");
    }
}
