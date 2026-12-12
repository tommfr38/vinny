//! ShowMeYourName (port of Vencord's): shows people's usernames next to their
//! display names and nicknames, in the member list and on messages.

use crate::core::{Category, Config, Ctx, Decoration, Opt, OptKind, Plugin, RenderCtx, Slot, UserNames};
#[cfg(test)]
use crate::core::Names;

const MUTED: u32 = 0xFF94_9BA4;

/// "#f0b232" / "f0b232" → 0xFFF0B232.
pub fn parse_color(s: &str) -> Option<u32> {
    let hex = s.trim().trim_start_matches('#');
    (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok()).flatten().map(|c| 0xFF00_0000 | c)
}

/// The decoration for a user, or `None` when there's nothing worth showing.
pub fn label(names: &UserNames, cfg: &Config) -> Option<Decoration> {
    let differs = names.nicknamed || names.global_name.as_deref().is_some_and(|g| !g.eq_ignore_ascii_case(&names.username));
    if !differs && !cfg.bool("always") { return None; }
    let u = &names.username;
    let text = match cfg.str("style") { "plain" => u.clone(), "parens" => format!("({u})"), _ => format!("@{u}") };
    let color = match cfg.str("color") {
        "none" => None,
        "custom" => Some(parse_color(cfg.str("customColor")).unwrap_or(MUTED)),
        _ => Some(MUTED),
    };
    Some(Decoration { text, color })
}

pub struct ShowMeYourName;

impl Plugin for ShowMeYourName {
    fn name(&self) -> &'static str { "ShowMeYourName" }
    fn description(&self) -> &'static str { "Shows usernames next to display names and nicknames" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("showMeYourName") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "style", title: "Style", description: "", kind: OptKind::Select { options: &[("at", "@username"), ("plain", "username"), ("parens", "(username)")], default: "at" } },
            Opt { key: "color", title: "Color", description: "", kind: OptKind::Select { options: &[("muted", "Muted"), ("none", "Same as the name"), ("custom", "Custom")], default: "muted" } },
            Opt { key: "customColor", title: "Custom color", description: "A hex color like #f0b232, used when Color is Custom", kind: OptKind::Text("#f0b232") },
            Opt { key: "always", title: "Show matching usernames", description: "Also when the name already is the username", kind: OptKind::Bool(false) },
            Opt { key: "memberList", title: "In the member list", description: "", kind: OptKind::Bool(true) },
            Opt { key: "messages", title: "On messages", description: "", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if ctx.config.bool("memberList") { ctx.decorate(0, Slot::MemberName, 0)?; }
        if ctx.config.bool("messages") { ctx.decorate(0, Slot::AuthorName, 0)?; }
        Ok(())
    }
    fn render_at(&self, _: u16, user: u64, ctx: &RenderCtx, cfg: &Config) -> Option<Decoration> {
        label(&ctx.names.get(user)?, cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg(pairs: &[(&str, serde_json::Value)]) -> Config {
        let mut c = Config::new(&ShowMeYourName.options(), None);
        for (k, v) in pairs { c.set(k, v.clone()); }
        c
    }
    fn n(user: &str, global: Option<&str>, nick: bool) -> UserNames {
        UserNames { username: user.into(), global_name: global.map(Into::into), nicknamed: nick }
    }

    #[test]
    fn only_when_it_adds_something() {
        let c = cfg(&[]);
        assert_eq!(label(&n("amy", Some("Amy"), false), &c), None, "same name, different case");
        assert_eq!(label(&n("amy", None, false), &c), None);
        assert_eq!(label(&n("amy", Some("Pixel"), false), &c), Some(Decoration { text: "@amy".into(), color: Some(MUTED) }));
        assert_eq!(label(&n("amy", None, true), &c).unwrap().text, "@amy", "has a nickname somewhere");
        assert!(label(&n("amy", None, false), &cfg(&[("always", json!(true))])).is_some());
    }

    #[test]
    fn styles_and_colors() {
        let u = n("amy", Some("Pixel"), false);
        assert_eq!(label(&u, &cfg(&[("style", json!("parens")), ("color", json!("none"))])), Some(Decoration { text: "(amy)".into(), color: None }));
        assert_eq!(label(&u, &cfg(&[("color", json!("custom")), ("customColor", json!("#f0b232"))])).unwrap().color, Some(0xFFF0B232));
        assert_eq!(label(&u, &cfg(&[("color", json!("custom")), ("customColor", json!("nope"))])).unwrap().color, Some(MUTED));
    }

    #[test]
    fn queues_unknown_users_once() {
        let names = Names::default();
        let c = cfg(&[]);
        assert_eq!(ShowMeYourName.render_at(0, 7, &RenderCtx { now_ms: 0, names: &names, place: Default::default(), me: None }, &c), None);
        assert_eq!(ShowMeYourName.render_at(0, 7, &RenderCtx { now_ms: 0, names: &names, place: Default::default(), me: None }, &c), None);
        assert_eq!(names.take_queue(), vec![7], "looked up once, not per render");
        names.loaded(7, Some(n("amy", Some("Pixel"), false)));
        assert_eq!(ShowMeYourName.render_at(0, 7, &RenderCtx { now_ms: 0, names: &names, place: Default::default(), me: None }, &c).unwrap().text, "@amy");
    }
}
