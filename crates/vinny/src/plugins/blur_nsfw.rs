//! BlurNSFW (port of Vencord's): blurs images and videos in NSFW channels until
//! you click them, by showing their attachments as spoilers.
//! (Vencord blurs embeds too; Phoenix only offers spoilers for attachments.)

use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Plugin, Rewrite, Route};

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> { v.get(k).and_then(Value::as_str) }

/// Marks every attachment as a spoiler; `None` if nothing changed.
pub fn spoil(msg: &Value) -> Option<Value> {
    let mut out = msg.clone();
    let mut changed = false;
    for a in out.get_mut("attachments")?.as_array_mut()? {
        let Some(name) = a.get("filename").and_then(Value::as_str) else { continue };
        if !name.starts_with("SPOILER_") {
            a["filename"] = Value::String(format!("SPOILER_{name}"));
            changed = true;
        }
    }
    changed.then_some(out)
}

#[derive(Default)]
pub struct BlurNsfw { nsfw: RefCell<HashSet<String>> }

impl BlurNsfw {
    fn track(&self, channel: &Value) {
        let Some(id) = s(channel, "id") else { return };
        let mut nsfw = self.nsfw.borrow_mut();
        if channel.get("nsfw").and_then(Value::as_bool) == Some(true) { nsfw.insert(id.into()); } else { nsfw.remove(id); }
    }
    fn is_nsfw(&self, channel: Option<&str>) -> bool { channel.is_some_and(|c| self.nsfw.borrow().contains(c)) }
}

impl Plugin for BlurNsfw {
    fn name(&self) -> &'static str { "BlurNSFW" }
    fn description(&self) -> &'static str { "Blurs attachments in NSFW channels until clicked" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("blurNsfw") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["READY", "GUILD_CREATE", "CHANNEL_CREATE", "CHANNEL_UPDATE", "MESSAGE_CREATE"].iter().enumerate() { ctx.rewrite(i as u16, e)?; }
        ctx.intercept_responses(10, Route::ChannelMessages)
    }
    fn stop(&mut self) { self.nsfw.borrow_mut().clear(); }
    fn on_rewrite(&self, _: u16, event: &str, d: &Value, _: Option<u64>, _: &Config) -> Rewrite {
        match event {
            "READY" => {
                for g in d.get("guilds").and_then(Value::as_array).into_iter().flatten() {
                    for c in g.get("channels").and_then(Value::as_array).into_iter().flatten() { self.track(c); }
                }
            }
            "GUILD_CREATE" => for c in d.get("channels").and_then(Value::as_array).into_iter().flatten() { self.track(c); },
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => self.track(d),
            "MESSAGE_CREATE" if self.is_nsfw(s(d, "channel_id")) => {
                if let Some(v) = spoil(d) { return Rewrite::replace(v); }
            }
            _ => {}
        }
        Rewrite::keep()
    }
    fn on_response(&self, _: u16, route: Route, status: u16, body: &Value, _: &Config) -> Option<Value> {
        if route != Route::ChannelMessages || status != 200 { return None; }
        let list = body.as_array()?;
        if !self.is_nsfw(list.first().and_then(|m| s(m, "channel_id"))) { return None; }
        let mut changed = false;
        let out: Vec<Value> = list.iter().map(|m| match spoil(m) { Some(v) => { changed = true; v } None => m.clone() }).collect();
        changed.then_some(Value::Array(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blurs_only_nsfw_channels() {
        let owned = BlurNsfw::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        p.on_rewrite(0, "GUILD_CREATE", &json!({"channels": [{"id": "1", "nsfw": true}, {"id": "2"}]}), None, &cfg);
        let msg = |c: &str| json!({"channel_id": c, "attachments": [{"filename": "a.png"}, {"filename": "SPOILER_b.png"}]});
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &msg("1"), None, &cfg),
            Rewrite::replace(json!({"channel_id": "1", "attachments": [{"filename": "SPOILER_a.png"}, {"filename": "SPOILER_b.png"}]})));
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &msg("2"), None, &cfg), Rewrite::keep());
        p.on_rewrite(0, "CHANNEL_UPDATE", &json!({"id": "1", "nsfw": false}), None, &cfg);
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &msg("1"), None, &cfg), Rewrite::keep(), "no longer NSFW");
        p.on_rewrite(0, "CHANNEL_UPDATE", &json!({"id": "2", "nsfw": true}), None, &cfg);
        assert!(p.on_response(0, Route::ChannelMessages, 200, &json!([msg("2")]), &cfg).is_some(), "history");
    }
}
