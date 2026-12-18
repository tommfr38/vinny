//! BiggerStreamPreview (port of Vencord's): "View Stream Preview" on someone who's
//! streaming opens their stream's preview image in a big page.

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, HttpMethod, MenuTarget, Plugin, ThenFx};

fn snow(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

/// Discord's stream key: "guild:{guild}:{channel}:{user}" or "call:{channel}:{user}".
pub fn stream_key(guild: Option<u64>, channel: u64, user: u64) -> String {
    match guild { Some(g) => format!("guild:{g}:{channel}:{user}"), None => format!("call:{channel}:{user}") }
}

#[derive(Default)]
pub struct BiggerStreamPreview {
    /// user → (guild, channel) while they're streaming
    streams: RefCell<HashMap<u64, (Option<u64>, u64)>>,
}

impl BiggerStreamPreview {
    fn voice(&self, v: &Value, guild: Option<u64>) {
        let Some(user) = snow(v.get("user_id")) else { return };
        let guild = snow(v.get("guild_id")).or(guild);
        match (snow(v.get("channel_id")), v.get("self_stream").and_then(Value::as_bool) == Some(true)) {
            (Some(c), true) => { self.streams.borrow_mut().insert(user, (guild, c)); }
            _ => { self.streams.borrow_mut().remove(&user); }
        }
    }
}

impl Plugin for BiggerStreamPreview {
    fn name(&self) -> &'static str { "BiggerStreamPreview" }
    fn description(&self) -> &'static str { "View a bigger preview of someone's stream from their menu" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("biggerStreamPreview") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.subscribe(1, "GUILD_CREATE")?;
        ctx.subscribe(2, "VOICE_STATE_UPDATE")?;
        ctx.menu_action(0, MenuTarget::User, "View Stream Preview", &[])
    }
    fn stop(&mut self) { self.streams.borrow_mut().clear(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        match event {
            "GUILD_CREATE" => { let g = snow(d.get("id")); for v in d.get("voice_states").and_then(Value::as_array).into_iter().flatten() { self.voice(v, g); } }
            _ => self.voice(d, None),
        }
        vec![]
    }
    fn on_menu(&self, _: u16, _: Option<u32>, target: MenuTarget, user: u64, _: &Config) -> Vec<Effect> {
        if target != MenuTarget::User { return vec![]; }
        let Some((guild, channel)) = self.streams.borrow().get(&user).copied() else { return vec![Effect::Toast("They aren't streaming".into())] };
        vec![Effect::Request {
            method: HttpMethod::Get,
            path: format!("/streams/{}/preview", stream_key(guild, channel, user)),
            body: None,
            then: ThenFx::new(|status, body| {
                let url = (status == 200).then(|| serde_json::from_str::<Value>(body).ok()?.get("url")?.as_str().map(str::to_string)).flatten();
                match url {
                    Some(url) => vec![Effect::ShowImage { title: "Stream Preview".into(), url }],
                    None => vec![Effect::Toast("This stream has no preview yet".into())],
                }
            }),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn previews_streams() {
        let owned = BiggerStreamPreview::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        assert!(matches!(&p.on_menu(0, None, MenuTarget::User, 5, &cfg)[0], Effect::Toast(_)));
        p.on_gateway(0, "GUILD_CREATE", &json!({"id": "1", "voice_states": [{"user_id": "5", "channel_id": "2", "self_stream": true}]}), None, &cfg);
        let fx = p.on_menu(0, None, MenuTarget::User, 5, &cfg);
        let [Effect::Request { path, then, .. }] = &fx[..] else { panic!() };
        assert_eq!(path, "/streams/guild:1:2:5/preview");
        assert_eq!((then.0)(200, r#"{"url":"https://media/x.jpg"}"#), vec![Effect::ShowImage { title: "Stream Preview".into(), url: "https://media/x.jpg".into() }]);
        p.on_gateway(0, "VOICE_STATE_UPDATE", &json!({"user_id": "5", "guild_id": "1", "channel_id": "2", "self_stream": false}), None, &cfg);
        assert!(matches!(&p.on_menu(0, None, MenuTarget::User, 5, &cfg)[0], Effect::Toast(_)), "stopped");
        assert_eq!(stream_key(None, 3, 5), "call:3:5");
    }
}
