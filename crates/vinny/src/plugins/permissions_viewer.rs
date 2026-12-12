//! PermissionsViewer (port of Vencord's): a "Permissions" section on profiles
//! showing what someone can do in the server you're looking at, from Discord's
//! local cache.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use serde_json::Value;

use crate::core::{cache_key, Category, Config, Ctx, Decoration, Effect, Plugin, RenderCtx, RowsFx};

pub const PERMISSIONS: &[(u32, &str)] = &[
    (3, "Administrator"), (5, "Manage Server"), (28, "Manage Roles"), (4, "Manage Channels"), (1, "Kick Members"), (2, "Ban Members"),
    (40, "Timeout Members"), (13, "Manage Messages"), (34, "Manage Threads"), (27, "Manage Nicknames"), (29, "Manage Webhooks"),
    (30, "Manage Expressions"), (33, "Manage Events"), (7, "View Audit Log"), (19, "View Server Insights"), (17, "Mention @everyone"),
    (22, "Mute Members"), (23, "Deafen Members"), (24, "Move Members"), (8, "Priority Speaker"), (0, "Create Invite"),
    (26, "Change Nickname"), (10, "View Channels"), (11, "Send Messages"), (38, "Send Messages in Threads"), (35, "Create Public Threads"),
    (36, "Create Private Threads"), (14, "Embed Links"), (15, "Attach Files"), (6, "Add Reactions"), (18, "Use External Emoji"),
    (37, "Use External Stickers"), (16, "Read Message History"), (12, "Send TTS Messages"), (46, "Send Voice Messages"), (49, "Create Polls"),
    (31, "Use Application Commands"), (50, "Use External Apps"), (20, "Connect"), (21, "Speak"), (9, "Video"), (25, "Use Voice Activity"),
    (42, "Use Soundboard"), (45, "Use External Sounds"), (39, "Use Activities"), (43, "Create Expressions"), (44, "Create Events"),
    (51, "Pin Messages"), (52, "Bypass Slowmode"),
];

fn perm_bits(v: Option<&Value>) -> u64 {
    v.and_then(|p| p.as_str().and_then(|s| s.parse().ok()).or_else(|| p.as_u64())).unwrap_or(0)
}

/// The permissions text for `user`, from the cached server and member JSON.
pub fn describe(guild_id: u64, guild: &Value, member: &Value, user: u64) -> String {
    let props = guild.get("properties").unwrap_or(guild);
    let owner = props.get("owner_id").or_else(|| guild.get("owner_id")).and_then(|o| o.as_str()?.parse::<u64>().ok());
    if owner == Some(user) { return "Server owner (every permission)".into(); }
    let roles = guild.get("roles").and_then(Value::as_array).cloned().unwrap_or_default();
    let mine: HashSet<&str> = member.get("roles").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    let everyone = guild_id.to_string();
    let bits = roles.iter()
        .filter(|r| r.get("id").and_then(Value::as_str).is_some_and(|id| id == everyone || mine.contains(id)))
        .fold(0u64, |acc, r| acc | perm_bits(r.get("permissions")));
    if bits & (1 << 3) != 0 { return "Administrator (every permission)".into(); }
    let names: Vec<&str> = PERMISSIONS.iter().filter(|(b, _)| bits & (1u64 << b) != 0).map(|(_, n)| *n).collect();
    if names.is_empty() { "No permissions".into() } else { names.join(" · ") }
}

const NOT_CACHED: &str = "Not cached yet: open the member list or their profile in this server first.";

type Cache = Rc<RefCell<HashMap<(u64, u64), String>>>;

#[derive(Default)]
pub struct PermissionsViewer { cache: Cache, loading: Rc<RefCell<HashSet<(u64, u64)>>>, queue: RefCell<Vec<(u64, u64)>> }

fn json_cell(rows: &[Vec<Value>]) -> Option<Value> { serde_json::from_str(rows.first()?.first()?.as_str()?).ok() }

impl Plugin for PermissionsViewer {
    fn name(&self) -> &'static str { "PermissionsViewer" }
    fn description(&self) -> &'static str { "Shows someone's permissions in this server on their profile" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("permissionsViewer") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.profile_section(0, "Permissions", 0) }
    fn stop(&mut self) { self.cache.borrow_mut().clear(); self.loading.borrow_mut().clear(); }
    fn render_at(&self, _: u16, user: u64, ctx: &RenderCtx, _: &Config) -> Option<Decoration> {
        let guild = ctx.place.guild?;
        let cached = self.cache.borrow().get(&(guild, user)).cloned();
        // Not cached yet (or not in the member cache last time): look (again).
        if cached.as_deref().is_none_or(|t| t == NOT_CACHED) && self.loading.borrow_mut().insert((guild, user)) {
            self.queue.borrow_mut().push((guild, user));
        }
        cached.map(|text| Decoration { text, color: None })
    }
    fn take_later(&self) -> Vec<Effect> {
        self.queue.borrow_mut().drain(..).map(|(guild, user)| {
            let (cache, loading) = (self.cache.clone(), self.loading.clone());
            Effect::Sql {
                query: "SELECT CAST(v AS TEXT) FROM guilds WHERE k = ? LIMIT 1".into(),
                args: vec![cache_key(guild)],
                then: RowsFx::new(move |rows| {
                    let Some(g) = json_cell(&rows) else { loading.borrow_mut().remove(&(guild, user)); return vec![] };
                    let (cache, loading) = (cache.clone(), loading.clone());
                    vec![Effect::Sql {
                        // Member keys are the guild id, a separator, then the user id.
                        query: "SELECT CAST(v AS TEXT) FROM members WHERE substr(k, 1, 20) = ? AND substr(k, 22) = ? LIMIT 1".into(),
                        args: vec![cache_key(guild), cache_key(user)],
                        then: RowsFx::new(move |rows| {
                            loading.borrow_mut().remove(&(guild, user));
                            let text = match json_cell(&rows) {
                                Some(m) => describe(guild, &g, &m, user),
                                None => NOT_CACHED.into(),
                            };
                            cache.borrow_mut().insert((guild, user), text);
                            vec![Effect::Redraw(Some(user))]
                        }),
                    }]
                }),
            }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Names, Place};
    use serde_json::json;

    #[test]
    fn computes_permissions() {
        let g = json!({"properties": {"owner_id": "1"}, "roles": [
            {"id": "100", "permissions": ((1u64 << 10) | (1u64 << 11)).to_string()},
            {"id": "7", "permissions": ((1u64 << 1) | (1u64 << 13)).to_string()},
            {"id": "8", "permissions": (1u64 << 3).to_string()},
        ]});
        assert_eq!(describe(100, &g, &json!({"roles": ["7"]}), 5), "Kick Members · Manage Messages · View Channels · Send Messages");
        assert_eq!(describe(100, &g, &json!({"roles": []}), 5), "View Channels · Send Messages", "just @everyone");
        assert_eq!(describe(100, &g, &json!({"roles": ["8"]}), 5), "Administrator (every permission)");
        assert_eq!(describe(100, &g, &json!({}), 1), "Server owner (every permission)");
    }

    #[test]
    fn loads_from_the_cache() {
        let owned = PermissionsViewer::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        let names = Names::default();
        let ctx = RenderCtx { now_ms: 0, names: &names, place: Place { channel: None, guild: Some(100) }, me: None };
        assert!(p.render_at(0, 5, &ctx, &cfg).is_none());
        let fx = p.take_later();
        let [Effect::Sql { args, then, .. }] = &fx[..] else { panic!() };
        assert_eq!(args, &vec![cache_key(100)]);
        let g = json!({"roles": [{"id": "100", "permissions": "1024"}]}).to_string();
        let next = (then.0)(vec![vec![Value::String(g)]]);
        let [Effect::Sql { args, then, .. }] = &next[..] else { panic!() };
        assert_eq!(args, &vec![cache_key(100), cache_key(5)]);
        assert_eq!((then.0)(vec![vec![Value::String(r#"{"roles":[]}"#.into())]]), vec![Effect::Redraw(Some(5))]);
        assert_eq!(p.render_at(0, 5, &ctx, &cfg).unwrap().text, "View Channels");
        assert!(p.take_later().is_empty(), "known: no new lookup");
        assert!(p.render_at(0, 5, &RenderCtx { place: Place::default(), ..ctx }, &cfg).is_none(), "DMs have no permissions");
    }
}
