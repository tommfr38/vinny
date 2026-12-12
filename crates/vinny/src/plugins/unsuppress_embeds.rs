//! UnsuppressEmbeds (port of Vencord's): brings back embeds that were removed
//! (suppressed) from a message, from the message menu.

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, HttpMethod, MessageInfo, Plugin, ThenFx};

/// Discord's SUPPRESS_EMBEDS message flag.
pub const SUPPRESS_EMBEDS: u64 = 1 << 2;

fn done(status: u16, _: &str) -> Vec<Effect> {
    vec![Effect::Toast(match status {
        200..=299 => "Embeds restored".into(),
        403 => "You can't edit this message's embeds".into(),
        s => format!("Couldn't restore the embeds ({s})"),
    })]
}

/// The request that clears SUPPRESS_EMBEDS, or why there's nothing to do.
pub fn unsuppress(msg: &MessageInfo) -> Result<Effect, &'static str> {
    let json: Value = msg.json.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
    let flags = json.get("flags").and_then(Value::as_u64).unwrap_or(0);
    if flags & SUPPRESS_EMBEDS == 0 { return Err("This message's embeds aren't hidden"); }
    let (Some(channel), Some(id)) = (msg.channel, msg.id) else { return Err("Couldn't tell which message this is") };
    Ok(Effect::Request {
        method: HttpMethod::Patch,
        path: format!("/channels/{channel}/messages/{id}"),
        body: Some(serde_json::json!({ "flags": flags & !SUPPRESS_EMBEDS }).to_string()),
        then: ThenFx::new(done),
    })
}

pub struct UnsuppressEmbeds;

impl Plugin for UnsuppressEmbeds {
    fn name(&self) -> &'static str { "UnsuppressEmbeds" }
    fn description(&self) -> &'static str { "Restore embeds that were removed from a message" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("unsuppressEmbeds") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.message_action(0, "Unsuppress Embeds", &[]) }
    fn on_message_action(&self, _: u16, _: Option<u32>, msg: &MessageInfo, _: &Config) -> Vec<Effect> {
        vec![unsuppress(msg).unwrap_or_else(|why| Effect::Toast(why.into()))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(flags: u64) -> MessageInfo {
        MessageInfo { id: Some(9), channel: Some(3), guild: None, author: None, content: None, json: Some(format!(r#"{{"flags":{flags}}}"#)) }
    }

    #[test]
    fn clears_only_the_suppress_flag() {
        let Ok(Effect::Request { method, path, body, then }) = unsuppress(&msg(4 | 64)) else { panic!() };
        assert_eq!((method, path.as_str(), body.as_deref()), (HttpMethod::Patch, "/channels/3/messages/9", Some(r#"{"flags":64}"#)));
        assert_eq!((then.0)(200, "{}"), vec![Effect::Toast("Embeds restored".into())]);
        assert_eq!((then.0)(403, ""), vec![Effect::Toast("You can't edit this message's embeds".into())]);
    }

    #[test]
    fn nothing_to_do() {
        assert_eq!(UnsuppressEmbeds.on_message_action(0, None, &msg(0), &Config::default()), vec![Effect::Toast("This message's embeds aren't hidden".into())]);
    }
}
