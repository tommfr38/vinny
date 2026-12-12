//! GameActivityToggle (port of Vencord's): a 🎮 button next to your account
//! controls that turns "Share your detected activities" on and off.

use std::cell::Cell;
use std::rc::Rc;

use serde_json::{json, Value};

use crate::core::{Category, Config, Ctx, Effect, HttpMethod, Plugin, ThenFx, Widget};

const BUTTON: u32 = 1;

#[derive(Default)]
pub struct GameActivityToggle {
    /// Whether your activity is shown; `None` until loaded.
    showing: Rc<Cell<Option<bool>>>,
    load: Cell<bool>,
}

fn learn(showing: &Rc<Cell<Option<bool>>>, settings: &Value) -> bool {
    match settings.get("show_current_game").and_then(Value::as_bool) {
        Some(v) if showing.get() != Some(v) => { showing.set(Some(v)); true }
        _ => false,
    }
}

impl Plugin for GameActivityToggle {
    fn name(&self) -> &'static str { "GameActivityToggle" }
    fn description(&self) -> &'static str { "Adds a button to turn sharing your game activity on and off" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("gameActivityToggle") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        self.load.set(true);
        ctx.subscribe(1, "USER_SETTINGS_UPDATE")?;
        ctx.mount(0, "account-actions")
    }
    fn stop(&mut self) { self.showing.set(None); }
    fn take_later(&self) -> Vec<Effect> {
        if !self.load.replace(false) { return vec![]; }
        let showing = self.showing.clone();
        vec![Effect::Request { method: HttpMethod::Get, path: "/users/@me/settings".into(), body: None, then: ThenFx::new(move |status, body| {
            if status != 200 { return vec![]; }
            learn(&showing, &serde_json::from_str(body).unwrap_or_default());
            vec![Effect::Refresh]
        }) }]
    }
    fn on_gateway(&self, _: u16, _: &str, d: &Value, _: &Config) -> Vec<Effect> {
        if learn(&self.showing, d) { vec![Effect::Refresh] } else { vec![] }
    }
    fn widget(&self, _: u16, _: &Config) -> Option<Widget> {
        let on = self.showing.get()?;
        Some(Widget::Button { tag: BUTTON, label: if on { "🎮".into() } else { "🎮 off".into() }, active: !on })
    }
    fn on_widget(&self, _: u16, _: &Config) -> Vec<Effect> {
        let Some(on) = self.showing.get() else { return vec![] };
        let showing = self.showing.clone();
        vec![Effect::Request {
            method: HttpMethod::Patch,
            path: "/users/@me/settings".into(),
            body: Some(json!({ "show_current_game": !on }).to_string()),
            then: ThenFx::new(move |status, _| {
                if !(200..300).contains(&status) { return vec![Effect::Toast(format!("Couldn't change it ({status})"))]; }
                showing.set(Some(!on));
                vec![Effect::Refresh, Effect::Toast(if on { "Hiding your game activity".into() } else { "Showing your game activity".into() })]
            }),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_then_toggles() {
        let owned = GameActivityToggle::default();
        owned.load.set(true);
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        assert_eq!(p.widget(0, &cfg), None, "not loaded");
        let fx = p.take_later();
        let [Effect::Request { then, .. }] = &fx[..] else { panic!() };
        (then.0)(200, r#"{"show_current_game": true}"#);
        assert!(p.take_later().is_empty(), "loads once");
        assert_eq!(p.widget(0, &cfg), Some(Widget::Button { tag: BUTTON, label: "🎮".into(), active: false }));
        let fx = p.on_widget(1, &cfg);
        let [Effect::Request { method, body, then, .. }] = &fx[..] else { panic!() };
        assert_eq!((method, body.as_deref()), (&HttpMethod::Patch, Some(r#"{"show_current_game":false}"#)));
        (then.0)(200, "{}");
        assert_eq!(p.widget(0, &cfg).unwrap(), Widget::Button { tag: BUTTON, label: "🎮 off".into(), active: true });
        assert_eq!(p.on_gateway(0, "USER_SETTINGS_UPDATE", &json!({"show_current_game": true}), &cfg), vec![Effect::Refresh]);
    }
}
