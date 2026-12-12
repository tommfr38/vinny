//! ShowConnections (port of Vencord's): a "Connections" section on profiles
//! listing someone's connected accounts (GitHub, Steam, ...).

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, Opt, OptKind, Plugin, Route};
use crate::plugins::profiles::Seen;

fn platform(kind: &str) -> String {
    match kind {
        "github" => "GitHub".into(), "youtube" => "YouTube".into(), "twitter" => "X".into(), "tiktok" => "TikTok".into(),
        "playstation" => "PlayStation".into(), "battlenet" => "Battle.net".into(), "leagueoflegends" => "League of Legends".into(),
        "riotgames" => "Riot Games".into(), "paypal" => "PayPal".into(), "ebay" => "eBay".into(), "bluesky" => "Bluesky".into(),
        other => { let mut c = other.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }
    }
}

/// "GitHub: octocat ✓ · Steam: gaben"
pub fn connections(profile: &Value, verified_only: bool) -> Option<String> {
    let list = profile.get("connected_accounts")?.as_array()?;
    let parts: Vec<String> = list.iter().filter_map(|c| {
        let verified = c.get("verified").and_then(Value::as_bool) == Some(true);
        if verified_only && !verified { return None; }
        let name = c.get("name")?.as_str()?;
        Some(format!("{}: {name}{}", platform(c.get("type")?.as_str()?), if verified { " ✓" } else { "" }))
    }).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[derive(Default)]
pub struct ShowConnections { seen: Seen<Value> }

impl Plugin for ShowConnections {
    fn name(&self) -> &'static str { "ShowConnections" }
    fn description(&self) -> &'static str { "Shows connected accounts on user profiles" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("showConnections") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "verifiedOnly", title: "Only verified connections", description: "", kind: OptKind::Bool(false) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.intercept_responses(1, Route::UserProfile)?;
        ctx.profile_section(0, "Connections", 0)
    }
    fn stop(&mut self) { self.seen.clear(); }
    fn on_response(&self, _: u16, route: Route, status: u16, body: &Value, _: &Config) -> Option<Value> {
        if route == Route::UserProfile && status == 200 { self.seen.learn(body, |p| p.get("connected_accounts").cloned()); }
        None
    }
    fn take_later(&self) -> Vec<Effect> { self.seen.take_redraws() }
    fn render(&self, _: u16, user: u64, _: u64, cfg: &Config) -> Option<Decoration> {
        let accounts = self.seen.get(user)?;
        let text = connections(&serde_json::json!({ "connected_accounts": accounts }), cfg.bool("verifiedOnly"))?;
        Some(Decoration { text, color: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_accounts() {
        let p = json!({"connected_accounts": [{"type": "github", "name": "octocat", "verified": true}, {"type": "steam", "name": "gaben", "verified": false}]});
        assert_eq!(connections(&p, false).as_deref(), Some("GitHub: octocat ✓ · Steam: gaben"));
        assert_eq!(connections(&p, true).as_deref(), Some("GitHub: octocat ✓"));
        assert_eq!(connections(&json!({"connected_accounts": []}), false), None);
    }

    #[test]
    fn section_follows_loaded_profiles() {
        let owned = ShowConnections::default();
        let pl: &dyn Plugin = &owned;
        let cfg = Config::new(&pl.options(), None);
        pl.on_response(0, Route::UserProfile, 200, &json!({"user": {"id": "5"}, "connected_accounts": [{"type": "spotify", "name": "me", "verified": true}]}), &cfg);
        assert_eq!(pl.render(0, 5, 0, &cfg).unwrap().text, "Spotify: me ✓");
    }
}
