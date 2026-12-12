//! NoProfileThemes (port of Vencord's): shows profiles without their custom
//! Nitro theme colors.

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Plugin, Route};

/// Clears theme colors in a profile response; `None` if there were none.
pub fn strip(profile: &Value) -> Option<Value> {
    let mut out = profile.clone();
    let mut changed = false;
    for section in ["user_profile", "guild_member_profile"] {
        if let Some(s) = out.get_mut(section).and_then(Value::as_object_mut) {
            if s.get("theme_colors").is_some_and(|v| !v.is_null()) {
                s.insert("theme_colors".into(), Value::Null);
                changed = true;
            }
        }
    }
    changed.then_some(out)
}

pub struct NoProfileThemes;

impl Plugin for NoProfileThemes {
    fn name(&self) -> &'static str { "NoProfileThemes" }
    fn description(&self) -> &'static str { "Completely removes Nitro profile themes" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("noProfileThemes") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.intercept_responses(0, Route::UserProfile) }
    fn on_response(&self, _: u16, route: Route, status: u16, body: &Value, _: &Config) -> Option<Value> {
        if route != Route::UserProfile || status != 200 { return None; }
        strip(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_theme_colors() {
        let p = json!({"user_profile": {"bio": "hi", "theme_colors": [1, 2]}, "guild_member_profile": {"theme_colors": null}});
        assert_eq!(strip(&p), Some(json!({"user_profile": {"bio": "hi", "theme_colors": null}, "guild_member_profile": {"theme_colors": null}})));
        assert_eq!(strip(&json!({"user_profile": {"bio": "hi"}})), None);
        assert_eq!(NoProfileThemes.on_response(0, Route::UserProfile, 404, &p, &Config::default()), None);
    }
}
