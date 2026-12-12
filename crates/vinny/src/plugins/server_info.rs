//! ServerInfo (port of Vencord's): server details. Vencord opens a modal from the
//! server menu; Phoenix plugins can't draw modals, so Vinny answers `/serverinfo`.

use serde_json::Value;

use crate::core::{Category, Config, Ctx, HttpMethod, Outcome, Place, Plugin, Then};

const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

pub fn summary(status: u16, body: &str) -> Outcome {
    if !(200..300).contains(&status) { return Outcome::Reply(format!("Couldn't load this server ({status}).")); }
    let Ok(g) = serde_json::from_str::<Value>(body) else { return Outcome::Reply("Couldn't read Discord's reply.".into()) };
    let s = |k: &str| g.get(k).and_then(Value::as_str).unwrap_or("?").to_string();
    let n = |k: &str| g.get(k).and_then(Value::as_u64).map_or("?".into(), |v| v.to_string());
    let len = |k: &str| g.get(k).and_then(Value::as_array).map_or(0, Vec::len);
    let created = s("id").parse::<u64>().ok().map(|id| ((id >> 22) + DISCORD_EPOCH_MS) / 1000);
    let verification = ["None", "Low", "Medium", "High", "Highest"];
    let level = g.get("verification_level").and_then(Value::as_u64).and_then(|v| verification.get(v as usize)).unwrap_or(&"?");
    let mut lines = vec![
        format!("**{}**", s("name")),
        format!("ID: `{}`", s("id")),
        format!("Owner: <@{}>", s("owner_id")),
    ];
    if let Some(t) = created { lines.push(format!("Created: <t:{t}:F> (<t:{t}:R>)")); }
    lines.push(format!("Members: {} ({} online)", n("approximate_member_count"), n("approximate_presence_count")));
    lines.push(format!("Boosts: {} (level {})", n("premium_subscription_count"), n("premium_tier")));
    lines.push(format!("Verification: {level}"));
    lines.push(format!("Roles: {} · Emojis: {} · Stickers: {}", len("roles"), len("emojis"), len("stickers")));
    if let Some(desc) = g.get("description").and_then(Value::as_str).filter(|d| !d.is_empty()) { lines.push(format!("> {desc}")); }
    Outcome::Reply(lines.join("\n"))
}

pub struct ServerInfo;

impl Plugin for ServerInfo {
    fn name(&self) -> &'static str { "ServerInfo" }
    fn description(&self) -> &'static str { "Allows you to view info about a server with /serverinfo" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("serverInfo") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.command(0, "serverinfo", "Shows info about this server (only you see it)", &[])
    }
    fn on_command(&self, _: u16, _: &Value, place: Place, _: &Config) -> Outcome {
        match place.guild {
            Some(id) => Outcome::Request { method: HttpMethod::Get, path: format!("/guilds/{id}?with_counts=true"), body: None, then: Then(summary) },
            None => Outcome::Reply("Use this in a server.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarises_a_guild() {
        let body = r#"{"id":"175928847299117063","name":"Rusty","owner_id":"1","approximate_member_count":10,"approximate_presence_count":3,"premium_subscription_count":2,"premium_tier":1,"verification_level":2,"roles":[{},{}],"emojis":[],"stickers":[],"description":""}"#;
        let Outcome::Reply(text) = summary(200, body) else { panic!() };
        assert!(text.contains("**Rusty**") && text.contains("Members: 10 (3 online)") && text.contains("Verification: Medium") && text.contains("Roles: 2"));
        assert!(text.contains("<t:1462015105:F>"));
    }

    #[test]
    fn only_in_servers() {
        let o = ServerInfo.on_command(0, &Value::Null, Place::default(), &Config::default());
        assert_eq!(o, Outcome::Reply("Use this in a server.".into()));
        let o = ServerInfo.on_command(0, &Value::Null, Place { guild: Some(5), channel: None }, &Config::default());
        assert!(matches!(o, Outcome::Request { ref path, .. } if path == "/guilds/5?with_counts=true"));
    }
}
