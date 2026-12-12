//! UserMessagesPronouns (port of Vencord's): shows people's pronouns next to
//! their name on messages, once Discord has loaded their profile.

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Decoration, Effect, Opt, OptKind, Plugin, Route, Slot};
use crate::plugins::profiles::Seen;

pub fn pronouns(profile: &Value) -> Option<String> {
    let p = |section: &str| profile.get(section)?.get("pronouns")?.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    // A server profile's pronouns win over the global ones.
    p("guild_member_profile").or_else(|| p("user_profile"))
}

#[derive(Default)]
pub struct UserMessagesPronouns { seen: Seen<String> }

impl Plugin for UserMessagesPronouns {
    fn name(&self) -> &'static str { "UserMessagesPronouns" }
    fn description(&self) -> &'static str { "Shows pronouns next to names on messages" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("userMessagesPronouns") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "style", title: "Style", description: "", kind: OptKind::Select { options: &[("dot", "• she/her"), ("parens", "(she/her)")], default: "dot" } }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.intercept_responses(1, Route::UserProfile)?;
        ctx.decorate(0, Slot::AuthorName, -1)
    }
    fn stop(&mut self) { self.seen.clear(); }
    fn on_response(&self, _: u16, route: Route, status: u16, body: &Value, _: &Config) -> Option<Value> {
        if route == Route::UserProfile && status == 200 { self.seen.learn(body, pronouns); }
        None
    }
    fn take_later(&self) -> Vec<Effect> { self.seen.take_redraws() }
    fn render(&self, _: u16, user: u64, _: u64, cfg: &Config) -> Option<Decoration> {
        let p = self.seen.get(user)?;
        let text = if cfg.str("style") == "parens" { format!("({p})") } else { format!("• {p}") };
        Some(Decoration { text, color: Some(0xFF94_9BA4) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn learns_from_loaded_profiles() {
        let owned = UserMessagesPronouns::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::new(&p.options(), None);
        assert!(p.render(0, 5, 0, &cfg).is_none());
        let profile = json!({"user": {"id": "5"}, "user_profile": {"pronouns": "she/her"}, "guild_member_profile": {"pronouns": ""}});
        assert_eq!(p.on_response(0, Route::UserProfile, 200, &profile, &cfg), None, "never changes the response");
        assert_eq!(p.take_later(), vec![Effect::Redraw(Some(5))]);
        assert_eq!(p.render(0, 5, 0, &cfg).unwrap().text, "• she/her");
        p.on_response(0, Route::UserProfile, 200, &profile, &cfg);
        assert!(p.take_later().is_empty(), "same answer, no redraw");
        p.on_response(0, Route::UserProfile, 200, &json!({"user": {"id": "5"}, "guild_member_profile": {"pronouns": "they/them"}}), &cfg);
        assert_eq!(p.render(0, 5, 0, &cfg).unwrap().text, "• they/them");
    }
}
