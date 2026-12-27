//! FriendInvites (port of Vencord's): create, list and revoke friend invite links.
//! The command names have spaces, as Vencord's do.

use serde_json::Value;

use crate::core::{Category, Config, Ctx, HttpMethod, Outcome, Place, Plugin, Then};
use crate::util::iso_to_unix;

const PATH: &str = "/users/@me/invites";

fn expires(v: &Value) -> String {
    v.get("expires_at").and_then(Value::as_str).and_then(iso_to_unix).map_or("never".into(), |t| format!("<t:{t}:R>"))
}

fn failed(status: u16, body: &str) -> Option<Outcome> {
    (!(200..300).contains(&status)).then(|| {
        let msg = serde_json::from_str::<Value>(body).ok().and_then(|v| v.get("message").and_then(Value::as_str).map(String::from));
        Outcome::Reply(format!("Discord said no ({status}){}", msg.map(|m| format!(": {m}")).unwrap_or_default()))
    })
}

pub fn created(status: u16, body: &str) -> Outcome {
    if let Some(o) = failed(status, body) { return o; }
    let Ok(v) = serde_json::from_str::<Value>(body) else { return Outcome::Reply("Couldn't read Discord's reply.".into()) };
    let Some(code) = v.get("code").and_then(Value::as_str) else { return Outcome::Reply("Couldn't read Discord's reply.".into()) };
    let uses = v.get("max_uses").and_then(Value::as_u64).unwrap_or(0);
    Outcome::Reply(format!("discord.gg/{code} · Expires: {} · Max uses: `{uses}`", expires(&v)))
}

pub fn listed(status: u16, body: &str) -> Outcome {
    if let Some(o) = failed(status, body) { return o; }
    let Some(invites) = serde_json::from_str::<Value>(body).ok().and_then(|v| v.as_array().cloned()) else { return Outcome::Reply("Couldn't read Discord's reply.".into()) };
    if invites.is_empty() { return Outcome::Reply("You have no active friend invites!".into()); }
    let lines: Vec<String> = invites
        .iter()
        .map(|i| {
            let code = i.get("code").and_then(Value::as_str).unwrap_or("?");
            let used = i.get("uses").and_then(Value::as_u64).unwrap_or(0);
            let max = i.get("max_uses").and_then(Value::as_u64).unwrap_or(0);
            format!("_discord.gg/{code}_ · Expires: {} · Times used: `{used}/{max}`", expires(i))
        })
        .collect();
    Outcome::Reply(lines.join("\n"))
}

pub fn revoked(status: u16, body: &str) -> Outcome {
    failed(status, body).unwrap_or_else(|| {
        // Discord answers with the list of what it revoked; anything else is a refusal.
        let done = serde_json::from_str::<Value>(body).is_ok_and(|v| v.is_array());
        Outcome::Reply(if done { "All friend invites have been revoked." } else { "Couldn't read Discord's reply." }.into())
    })
}

pub struct FriendInvites;

impl Plugin for FriendInvites {
    fn name(&self) -> &'static str { "FriendInvites" }
    fn description(&self) -> &'static str { "Create and manage friend invite links via slash commands" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("friendInvites") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.command(0, "create friend invite", "Generates a friend invite link.", &[])?;
        ctx.command(1, "view friend invites", "View a list of all generated friend invites.", &[])?;
        ctx.command(2, "revoke friend invites", "Revokes all generated friend invites.", &[])
    }
    fn on_command(&self, tag: u16, _: &Value, _: Place, _: &Config) -> Outcome {
        let (method, body, then): (HttpMethod, Option<String>, fn(u16, &str) -> Outcome) = match tag {
            0 => (HttpMethod::Post, None, created),
            1 => (HttpMethod::Get, None, listed),
            _ => (HttpMethod::Delete, None, revoked),
        };
        Outcome::Request { method, path: PATH.into(), body, then: Then(then) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_vencord() {
        let body = r#"{"code":"abc","max_uses":5,"expires_at":"2026-12-19T00:00:00+00:00"}"#;
        assert_eq!(created(200, body), Outcome::Reply("discord.gg/abc · Expires: <t:1797638400:R> · Max uses: `5`".into()));
        assert_eq!(listed(200, "[]"), Outcome::Reply("You have no active friend invites!".into()));
        let list = r#"[{"code":"x","uses":1,"max_uses":5,"expires_at":null}]"#;
        assert_eq!(listed(200, list), Outcome::Reply("_discord.gg/x_ · Expires: never · Times used: `1/5`".into()));
    }

    #[test]
    fn errors_are_shown() {
        assert_eq!(revoked(401, r#"{"message":"401: Unauthorized"}"#), Outcome::Reply("Discord said no (401): 401: Unauthorized".into()));
        assert!(matches!(created(200, "not json"), Outcome::Reply(m) if m.contains("Couldn't")));
    }

    #[test]
    fn commands_map_to_requests() {
        let o = FriendInvites.on_command(2, &Value::Null, Place::default(), &Config::default());
        assert!(matches!(o, Outcome::Request { method: HttpMethod::Delete, .. }));
    }
}
