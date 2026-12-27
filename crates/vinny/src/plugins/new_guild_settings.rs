//! NewGuildSettings (port of Vencord's, by Glitch, Nuckyz, carince, Mopi and GabiRP): when you join
//! a server, your own notification settings are put on it. The host sees the join, saves the
//! settings and has the "Apply NewGuildSettings" menu lines (`loader/src/new_guild_settings.rs`).

use serde_json::Value;

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};
use crate::util::iso_to_unix;

/// How far back a join may be, by this Mac's clock, to be the one just made here.
const JUST_NOW: i64 = 120;

/// The server a GUILD_CREATE says `me` has just joined. The event also comes for servers you are
/// in already (after an outage) and for one you make, which Vencord leaves alone.
pub fn joined(d: &Value, me: u64, now: i64) -> Option<u64> {
    let at = iso_to_unix(d.get("joined_at")?.as_str()?)?;
    let owner = d.pointer("/properties/owner_id").or_else(|| d.get("owner_id")).and_then(Value::as_str);
    ((now - at).abs() <= JUST_NOW && owner != Some(me.to_string().as_str())).then(|| id(d.get("id")?)).flatten()
}

/// The server whose GUILD_JOIN_REQUEST_UPDATE says `me` was let in.
pub fn approved(d: &Value, me: u64) -> Option<u64> {
    (d.get("status")?.as_str()? == "APPROVED" && id(d.pointer("/request/user_id")?)? == me).then(|| id(d.get("guild_id")?)).flatten()
}

fn id(v: &Value) -> Option<u64> { v.as_str()?.parse().ok() }

pub struct NewGuildSettings;

impl Plugin for NewGuildSettings {
    fn name(&self) -> &'static str { "NewGuildSettings" }
    fn description(&self) -> &'static str { "Automatically mute new servers and change various other settings upon joining" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("newGuildSettings") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "guild", title: "Guild", description: "Mute Guild automatically", kind: OptKind::Bool(true) },
            Opt { key: "messages", title: "Messages", description: "Server Notification Settings", kind: OptKind::Select { options: &[("all", "All messages"), ("mentions", "Only @mentions"), ("nothing", "Nothing"), ("default", "Server default")], default: "default" } },
            Opt { key: "everyone", title: "Everyone", description: "Suppress @everyone and @here", kind: OptKind::Bool(true) },
            Opt { key: "role", title: "Role", description: "Suppress All Role @mentions", kind: OptKind::Bool(true) },
            Opt { key: "highlights", title: "Highlights", description: "Suppress Highlights automatically", kind: OptKind::Bool(true) },
            Opt { key: "events", title: "Events", description: "Mute New Events automatically", kind: OptKind::Bool(true) },
            Opt { key: "showAllChannels", title: "Show All Channels", description: "Show all channels automatically", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        // So that the gateway hook hands these over; the host reads them.
        ctx.subscribe(0, "GUILD_CREATE")?;
        ctx.subscribe(1, "GUILD_JOIN_REQUEST_UPDATE")?;
        ctx.tweak("new-guild-settings")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_server_just_joined() {
        let now = iso_to_unix("2026-12-27T12:00:30+00:00").unwrap();
        let g = |at: Value, owner: &str| json!({"id": "3", "joined_at": at, "properties": {"owner_id": owner}});
        assert_eq!(joined(&g(json!("2026-12-27T12:00:00.123000+00:00"), "8"), 9, now), Some(3));
        assert_eq!(joined(&g(json!("2024-01-01T00:00:00+00:00"), "8"), 9, now), None, "back from an outage");
        assert_eq!(joined(&g(json!("2026-12-27T12:00:00+00:00"), "9"), 9, now), None, "made by you");
        assert_eq!(joined(&g(Value::Null, "8"), 9, now), None, "only looking around");
    }

    #[test]
    fn only_your_own_approval() {
        let d = |status: &str, user: &str| json!({"guild_id": "3", "status": status, "request": {"user_id": user}});
        assert_eq!(approved(&d("APPROVED", "9"), 9), Some(3));
        assert_eq!(approved(&d("SUBMITTED", "9"), 9), None);
        assert_eq!(approved(&d("APPROVED", "8"), 9), None);
    }
}
