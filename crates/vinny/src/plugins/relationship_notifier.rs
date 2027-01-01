//! RelationshipNotifier (port of Vencord's): notifies you when a friend removes
//! you, a friend request is cancelled, or you're removed from a server or a
//! group, and, when Discord starts, of what you lost while it was closed.
//!
//! As in Vencord:
//! - Your own removals aren't told back to you. Vencord patches Discord's
//!   `removeRelationship`, `leaveGuild` and `closePrivateChannel`; Vinny's
//!   loader marks the gateway's event for a removal made in this Discord
//!   (`"vinny_yours"`, from its probes on those requests).
//! - It keeps a list of your servers, groups, friends and friend requests, saved
//!   on this computer (Vencord's DataStore). After READY it compares it with the
//!   saved one ("offline removals"), then saves the new one.
//! - READY doesn't always list every server you are in (seen on a second
//!   account). A server missing there counts as lost only once Discord's own
//!   cache, read right after READY (`VINNY_SERVER_NAMES`), hasn't got it either.
//! - A server only down for a while isn't a removal.
//!
//! Each signed-in account has its own lists and its own saved copy. A
//! notification says which account it is about; Vinny names that account in
//! its title when another one is on screen.
//!
//! Names: friends and requests from READY's relationships, groups from their
//! name or their members' usernames, servers from Discord's cache (the loader's
//! `VINNY_SERVER_NAMES` after each READY, which on this build names none) or
//! the server's own events.
//!
//! Not ported: Vencord's `notices` (a notice bar at the top of Discord; Vinny's
//! "Until dismissed" duration keeps a notification instead), and the click that
//! opens the user's profile.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Map, Value};

use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin};

const EVENTS: [&str; 11] = [
    "READY", "VINNY_SERVER_NAMES", "GUILD_CREATE", "GUILD_UPDATE", "GUILD_DELETE",
    "CHANNEL_CREATE", "CHANNEL_UPDATE", "CHANNEL_DELETE",
    "RELATIONSHIP_ADD", "RELATIONSHIP_UPDATE", "RELATIONSHIP_REMOVE",
];

const TITLE: &str = "Relationship Notifier";
const GROUP_DM: u64 = 3;
const FRIEND: u64 = 1;
const BLOCKED: u64 = 2;
const INCOMING: u64 = 3;
const OUTGOING: u64 = 4;

/// Id → name, for one kind of thing.
type Names = BTreeMap<String, String>;

/// What an account has (Vencord's guilds, groups and friends: friends and requests).
#[derive(Default, Clone, PartialEq, Debug)]
struct Lists { guilds: Names, groups: Names, friends: Names, requests: Names }

const KINDS: [&str; 4] = ["guilds", "groups", "friends", "requests"];

impl Lists {
    fn kind(&self, kind: &str) -> &Names {
        match kind { "guilds" => &self.guilds, "groups" => &self.groups, "friends" => &self.friends, _ => &self.requests }
    }
    fn kind_mut(&mut self, kind: &str) -> &mut Names {
        match kind { "guilds" => &mut self.guilds, "groups" => &mut self.groups, "friends" => &mut self.friends, _ => &mut self.requests }
    }
    fn to_json(&self) -> Value {
        Value::Object(KINDS.iter().map(|k| (k.to_string(), json!(self.kind(k)))).collect())
    }
    fn from_json(v: &Value) -> Lists {
        let mut lists = Lists::default();
        for k in KINDS {
            for (id, name) in v.get(k).and_then(Value::as_object).into_iter().flatten() {
                if let Some(name) = name.as_str() { lists.kind_mut(k).insert(id.clone(), name.into()); }
            }
        }
        lists
    }
}

#[derive(Default)]
struct Account {
    label: Option<String>,
    lists: Lists,
    /// Saved servers its READY didn't list: still in `lists` until Discord's cache tells.
    unsure: Vec<String>,
}

#[derive(Default)]
struct State {
    /// Signed-in accounts seen this run (each by its READY); `None`: not known.
    accounts: HashMap<Option<u64>, Account>,
    /// What is saved, by account id: compared with each account's READY, then replaced.
    saved: BTreeMap<String, Lists>,
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> { v.get(k).and_then(Value::as_str) }
fn num(v: &Value, k: &str) -> Option<u64> { v.get(k).and_then(Value::as_u64) }

/// Vencord's `getUniqueUsername`: the username (with its tag where it still has one).
fn unique_username(u: &Value) -> Option<String> {
    let name = s(u, "username").filter(|n| !n.is_empty())?;
    Some(match s(u, "discriminator").filter(|d| *d != "0" && !d.is_empty()) { Some(tag) => format!("{name}#{tag}"), None => name.into() })
}

fn guild_name(g: &Value) -> Option<String> {
    s(g, "name").or_else(|| g.get("properties").and_then(|p| s(p, "name"))).filter(|n| !n.is_empty()).map(str::to_string)
}

/// A group's name, or its members' usernames as Vencord names one without.
fn group_name(c: &Value) -> String {
    if let Some(name) = s(c, "name").filter(|n| !n.is_empty()) { return name.into(); }
    c.get("recipients").and_then(Value::as_array).into_iter().flatten().filter_map(|r| s(r, "username")).collect::<Vec<_>>().join(", ")
}

/// The other person of a relationship (its id, and its name if the event has the user).
fn person(r: &Value) -> Option<(String, Option<String>)> {
    let id = s(r, "id").or_else(|| s(r, "user_id")).or_else(|| r.get("user").and_then(|u| s(u, "id")))?;
    Some((id.into(), r.get("user").and_then(unique_username)))
}

/// A saved name, or the id where none was known.
fn or_id(name: &str, id: &str) -> String { if name.is_empty() { id.into() } else { name.into() } }

/// How the plugin's notifications look.
struct Say { timeout: Option<std::time::Duration>, about: Option<(u64, String)> }

impl Say {
    fn new(cfg: &Config, st: &State, me: Option<u64>) -> Say {
        let timeout = match cfg.str("duration") {
            "sticky" => None,
            "10" => Some(std::time::Duration::from_secs(10)),
            "30" => Some(std::time::Duration::from_secs(30)),
            _ => Some(std::time::Duration::from_secs(5)),
        };
        let about = me.zip(st.accounts.get(&me).and_then(|a| a.label.clone()));
        Say { timeout, about }
    }
    fn it(&self, body: String) -> Effect { Effect::Notify { title: TITLE.into(), body: Some(body), timeout: self.timeout, about: self.about.clone() } }
}

#[derive(Default)]
pub struct RelationshipNotifier {
    state: RefCell<State>,
    /// The session of each account's last READY. Kept when the plugin stops: the loader gives a
    /// restarted plugin the same READY again, which by then is older than what is saved.
    sessions: RefCell<HashMap<u64, String>>,
}

impl RelationshipNotifier {
    /// `me`'s lists changed: saved for its next start. An account Vinny
    /// doesn't know isn't saved.
    fn changed(st: &mut State, me: Option<u64>) -> Vec<Effect> {
        let (Some(id), Some(acc)) = (me, st.accounts.get(&me)) else { return vec![] };
        if st.saved.get(&id.to_string()) == Some(&acc.lists) { return vec![]; }
        st.saved.insert(id.to_string(), acc.lists.clone());
        let accounts: Map<String, Value> = st.saved.iter().map(|(id, l)| (id.clone(), l.to_json())).collect();
        vec![Effect::Remember { plugin: "RelationshipNotifier", value: json!({ "version": 1, "accounts": accounts }) }]
    }

    /// `again`: a READY it had before. What is saved has followed the account since then.
    fn ready(st: &mut State, d: &Value, me: Option<u64>, again: bool, cfg: &Config) -> Vec<Effect> {
        let known = me.and_then(|id| st.saved.get(&id.to_string())).cloned();
        if again && let Some(lists) = known {
            st.accounts.insert(me, Account { label: d.get("user").and_then(unique_username), lists, unsure: vec![] });
            return vec![];
        }
        let mut lists = Lists::default();
        for g in d.get("guilds").and_then(Value::as_array).into_iter().flatten() {
            let Some(id) = s(g, "id") else { continue };
            // A server only down for a while is still yours. Its name: its own,
            // or what was saved, until Discord's cache names it.
            let name = guild_name(g).or_else(|| known.as_ref().and_then(|k| k.guilds.get(id).cloned())).unwrap_or_default();
            lists.guilds.insert(id.into(), name);
        }
        for c in d.get("private_channels").and_then(Value::as_array).into_iter().flatten().filter(|c| num(c, "type") == Some(GROUP_DM)) {
            if let Some(id) = s(c, "id") { lists.groups.insert(id.into(), group_name(c)); }
        }
        let mut kinds: HashMap<String, u64> = HashMap::new();
        for r in d.get("relationships").and_then(Value::as_array).into_iter().flatten() {
            let Some((id, name)) = person(r) else { continue };
            let kind = num(r, "type").unwrap_or(0);
            kinds.insert(id.clone(), kind);
            match kind {
                FRIEND => { lists.friends.insert(id, name.unwrap_or_default()); }
                INCOMING => { lists.requests.insert(id, name.unwrap_or_default()); }
                _ => {}
            }
        }
        let label = d.get("user").and_then(unique_username);
        // Lost, or only not listed: `VINNY_SERVER_NAMES` tells.
        let mut unsure = vec![];
        for (id, name) in known.iter().flat_map(|k| &k.guilds) {
            if !lists.guilds.contains_key(id) { unsure.push(id.clone()); lists.guilds.insert(id.clone(), name.clone()); }
        }
        st.accounts.insert(me, Account { label, lists: lists.clone(), unsure });
        let say = Say::new(cfg, st, me);
        let mut fx = vec![];
        // Offline removals (Vencord's order): what the saved list has and this one hasn't.
        if let Some(old) = known.filter(|_| cfg.bool("offlineRemovals")) {
            let gone = |kind: &str| -> Vec<(String, String)> {
                old.kind(kind).iter().filter(|(id, _)| !lists.kind(kind).contains_key(*id)).map(|(id, n)| (id.clone(), or_id(n, id))).collect()
            };
            if cfg.bool("groups") { fx.extend(gone("groups").into_iter().map(|(_, n)| say.it(format!("You are no longer in the group {n}.")))); }
            if cfg.bool("friends") { fx.extend(gone("friends").into_iter().map(|(_, n)| say.it(format!("You are no longer friends with {n}.")))); }
            if cfg.bool("friendRequestCancels") {
                // Not one that became a friend, a block or your own request.
                let other = |id: &String| matches!(kinds.get(id), Some(&FRIEND | &BLOCKED | &OUTGOING));
                fx.extend(gone("requests").into_iter().filter(|(id, _)| !other(id)).map(|(_, n)| say.it(format!("Friend request from {n} has been revoked."))));
            }
        }
        fx.extend(Self::changed(st, me));
        fx
    }
}

impl Plugin for RelationshipNotifier {
    fn name(&self) -> &'static str { "RelationshipNotifier" }
    fn description(&self) -> &'static str { "Notifies you when a friend, group chat, or server removes you." }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("relationshipNotifier") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "offlineRemovals", title: "Offline removals", description: "Notify you when starting Discord if you were removed while offline.", kind: OptKind::Bool(true) },
            Opt { key: "friends", title: "Friends", description: "Notify when a friend removes you", kind: OptKind::Bool(true) },
            Opt { key: "friendRequestCancels", title: "Friend request cancels", description: "Notify when a friend request is cancelled", kind: OptKind::Bool(true) },
            Opt { key: "servers", title: "Servers", description: "Notify when removed from a server", kind: OptKind::Bool(true) },
            Opt { key: "groups", title: "Groups", description: "Notify when removed from a group chat", kind: OptKind::Bool(true) },
            Opt { key: "duration", title: "Notification duration", description: "How long to show each notification",
                kind: OptKind::Select { options: &[("5", "5 seconds"), ("10", "10 seconds"), ("30", "30 seconds"), ("sticky", "Until dismissed")], default: "5" } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let saved = ctx.remembered();
        let st = self.state.get_mut();
        *st = State::default();
        for (id, lists) in saved.as_ref().and_then(|v| v.get("accounts")).and_then(Value::as_object).into_iter().flatten() {
            st.saved.insert(id.clone(), Lists::from_json(lists));
        }
        for (i, e) in EVENTS.iter().enumerate() { ctx.subscribe(i as u16, e)?; }
        Ok(())
    }
    fn stop(&mut self) { *self.state.get_mut() = State::default(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, me: Option<u64>, cfg: &Config) -> Vec<Effect> {
        let mut st = self.state.borrow_mut();
        let st = &mut *st;
        // A removal you made in this Discord.
        let yours = d.get("vinny_yours").and_then(Value::as_bool) == Some(true);
        match event {
            "READY" => {
                let again = me.zip(s(d, "session_id")).is_some_and(|(me, now)| self.sessions.borrow_mut().insert(me, now.into()).as_deref() == Some(now));
                Self::ready(st, d, me, again, cfg)
            }
            "VINNY_SERVER_NAMES" => {
                let Some(acc) = st.accounts.get_mut(&me) else { return vec![] };
                let mut there = vec![];
                for g in d.get("guilds").and_then(Value::as_array).into_iter().flatten() {
                    if let (Some(id), Some(name)) = (s(g, "id"), guild_name(g)) { there.push(id); acc.lists.guilds.insert(id.into(), name); }
                }
                let mut lost = vec![];
                for id in std::mem::take(&mut acc.unsure).iter().filter(|id| !there.contains(&id.as_str())) {
                    if let Some(name) = acc.lists.guilds.remove(id) { lost.push(or_id(&name, id)); }
                }
                let mut fx = vec![];
                if cfg.bool("offlineRemovals") && cfg.bool("servers") {
                    let say = Say::new(cfg, st, me);
                    fx.extend(lost.into_iter().map(|n| say.it(format!("You are no longer in the server {n}."))));
                }
                fx.extend(Self::changed(st, me));
                fx
            }
            "GUILD_CREATE" | "GUILD_UPDATE" => {
                let (Some(acc), Some(id)) = (st.accounts.get_mut(&me), s(d, "id")) else { return vec![] };
                let name = guild_name(d).or_else(|| acc.lists.guilds.get(id).cloned()).unwrap_or_default();
                acc.lists.guilds.insert(id.into(), name);
                Self::changed(st, me)
            }
            "GUILD_DELETE" => {
                // An outage, not a removal.
                if d.get("unavailable").and_then(Value::as_bool) == Some(true) { return vec![]; }
                let Some(id) = s(d, "id") else { return vec![] };
                let known = st.accounts.get_mut(&me).and_then(|a| a.lists.guilds.remove(id));
                let mut fx = vec![];
                // As Vencord: only a server it knew; its name, or the one the loader read from Discord.
                if let Some(known) = known.filter(|_| !yours && cfg.bool("servers")) {
                    let name = if known.is_empty() { s(d, "name").map_or_else(|| id.to_string(), |n| or_id(n, id)) } else { known };
                    fx.push(Say::new(cfg, st, me).it(format!("You were removed from the server {name}.")));
                }
                fx.extend(Self::changed(st, me));
                fx
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
                if num(d, "type") != Some(GROUP_DM) { return vec![]; }
                let (Some(acc), Some(id)) = (st.accounts.get_mut(&me), s(d, "id")) else { return vec![] };
                acc.lists.groups.insert(id.into(), group_name(d));
                Self::changed(st, me)
            }
            "CHANNEL_DELETE" => {
                if num(d, "type") != Some(GROUP_DM) { return vec![]; }
                let Some(id) = s(d, "id") else { return vec![] };
                let known = st.accounts.get_mut(&me).and_then(|a| a.lists.groups.remove(id));
                let mut fx = vec![];
                if let Some(known) = known.filter(|_| !yours && cfg.bool("groups")) {
                    let name = if known.is_empty() { or_id(&group_name(d), id) } else { known };
                    fx.push(Say::new(cfg, st, me).it(format!("You were removed from the group {name}.")));
                }
                fx.extend(Self::changed(st, me));
                fx
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => {
                let (Some(acc), Some((id, name)), Some(kind)) = (st.accounts.get_mut(&me), person(d), num(d, "type")) else { return vec![] };
                let known = acc.lists.friends.remove(&id).or_else(|| acc.lists.requests.remove(&id));
                let name = name.or(known).unwrap_or_default();
                match kind {
                    FRIEND => { acc.lists.friends.insert(id, name); }
                    INCOMING => { acc.lists.requests.insert(id, name); }
                    _ => {}
                }
                Self::changed(st, me)
            }
            "RELATIONSHIP_REMOVE" => {
                let Some((id, name)) = person(d) else { return vec![] };
                let known = st.accounts.get_mut(&me).and_then(|a| a.lists.friends.remove(&id).or_else(|| a.lists.requests.remove(&id)));
                let name = name.or(known).map_or_else(|| id.clone(), |n| or_id(&n, &id));
                let mut fx = vec![];
                if !yours {
                    let say = Say::new(cfg, st, me);
                    match num(d, "type") {
                        Some(FRIEND) if cfg.bool("friends") => fx.push(say.it(format!("{name} removed you as a friend."))),
                        Some(INCOMING) if cfg.bool("friendRequestCancels") => fx.push(say.it(format!("A friend request from {name} has been removed."))),
                        _ => {}
                    }
                }
                fx.extend(Self::changed(st, me));
                fx
            }
            _ => vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{encode_tag, tests::FakeHost, Runtime};

    fn cfg() -> Config {
        let mut c = Config::default();
        for k in ["offlineRemovals", "friends", "friendRequestCancels", "servers", "groups"] { c.set(k, json!(true)); }
        c
    }
    fn said(fx: &[Effect]) -> Vec<String> {
        fx.iter().filter_map(|f| match f { Effect::Notify { body: Some(b), .. } => Some(b.clone()), _ => None }).collect()
    }
    fn abouts(fx: &[Effect]) -> Vec<Option<(u64, String)>> {
        fx.iter().filter_map(|f| match f { Effect::Notify { title, about, .. } if title == "Relationship Notifier" => Some(about.clone()), _ => None }).collect()
    }
    fn saved(fx: &[Effect]) -> Option<Value> {
        fx.iter().find_map(|f| match f { Effect::Remember { value, .. } => Some(value.clone()), _ => None })
    }
    const ME: Option<u64> = Some(1);
    fn ready() -> Value {
        json!({
            "user": {"id": "1", "username": "me"},
            "guilds": [{"id": "7"}, {"id": "8", "unavailable": true}],
            "private_channels": [
                {"id": "90", "type": 3, "name": "group"},
                {"id": "91", "type": 3, "recipients": [{"id": "42", "username": "amy"}, {"id": "43", "username": "bo"}]},
                {"id": "92", "type": 1},
            ],
            "relationships": [
                {"id": "42", "type": 1, "user": {"id": "42", "username": "amy", "global_name": "Amy"}},
                {"id": "43", "type": 3, "user": {"id": "43", "username": "bo"}},
                {"id": "44", "type": 2, "user": {"id": "44", "username": "cy"}},
            ],
        })
    }
    const NAMES: &str = r#"{"guilds": [{"id": "7", "name": "Rust"}, {"id": "8", "name": "Zed"}]}"#;
    fn started() -> RelationshipNotifier {
        let p = RelationshipNotifier::default();
        p.on_gateway(0, "READY", &ready(), ME, &cfg());
        p.on_gateway(0, "VINNY_SERVER_NAMES", &serde_json::from_str(NAMES).unwrap(), ME, &cfg());
        p
    }

    #[test]
    fn only_a_server_discord_no_longer_has_is_lost() {
        let p = started();
        // READY leaves Rust out, but Discord still has it.
        let without = json!({"user": {"id": "1"}, "guilds": [{"id": "8"}]});
        let of = |fx: &[Effect]| said(fx).into_iter().filter(|s| s.contains("server")).collect::<Vec<_>>();
        let names = |p: &RelationshipNotifier, v: Value| p.on_gateway(0, "VINNY_SERVER_NAMES", &v, ME, &cfg());
        for _ in 0..2 {
            assert_eq!(of(&p.on_gateway(0, "READY", &without, ME, &cfg())), [""; 0]);
            assert_eq!(of(&names(&p, serde_json::from_str(NAMES).unwrap())), [""; 0]);
        }
        // Now it hasn't: said once.
        let left = json!({"guilds": [{"id": "8", "name": "Zed"}]});
        p.on_gateway(0, "READY", &without, ME, &cfg());
        assert_eq!(of(&names(&p, left.clone())), ["You are no longer in the server Rust."]);
        p.on_gateway(0, "READY", &without, ME, &cfg());
        assert_eq!(of(&names(&p, left)), [""; 0]);
    }

    #[test]
    fn the_same_ready_after_a_restart_takes_nothing_away() {
        let mut host = FakeHost::default();
        let mut rt = Runtime::new(vec![Box::new(RelationshipNotifier::default())]);
        let go = |rt: &Runtime, host: &mut FakeHost, e: &str, d: Value| {
            let fx = rt.on_gateway(encode_tag(0, 0), e, &d, ME);
            for f in &fx { if let Effect::Remember { value, .. } = f { host.remembered = Some(value.clone()); } }
            said(&fx)
        };
        let mut first = ready();
        first["session_id"] = "a".into();
        rt.set_enabled(&mut host, "RelationshipNotifier", true);
        go(&rt, &mut host, "READY", first.clone());
        // A friend made, and one lost, since Discord connected.
        go(&rt, &mut host, "RELATIONSHIP_ADD", json!({"id": "50", "type": 1, "user": {"id": "50", "username": "dee"}}));
        go(&rt, &mut host, "RELATIONSHIP_REMOVE", json!({"id": "42", "type": 1}));
        rt.set_option(&mut host, "RelationshipNotifier", "duration", json!("10"));
        assert_eq!(go(&rt, &mut host, "READY", first.clone()), [""; 0], "dee is still a friend");
        assert_eq!(go(&rt, &mut host, "RELATIONSHIP_REMOVE", json!({"id": "50", "type": 1})), ["dee removed you as a friend."]);
        // A new session is compared as ever, and amy isn't there again because of the old READY.
        let mut second = first;
        second["session_id"] = "b".into();
        second["relationships"] = json!([]);
        assert_eq!(go(&rt, &mut host, "READY", second), ["Friend request from bo has been revoked."]);
    }

    #[test]
    fn vencords_texts() {
        let p = started();
        let gw = |e: &str, d: Value| said(&p.on_gateway(0, e, &d, ME, &cfg()));
        assert_eq!(gw("RELATIONSHIP_REMOVE", json!({"id": "42", "type": 1})), ["amy removed you as a friend."], "the username, as Vencord's getUniqueUsername");
        assert_eq!(gw("RELATIONSHIP_REMOVE", json!({"id": "43", "type": 3})), ["A friend request from bo has been removed."]);
        assert_eq!(gw("GUILD_DELETE", json!({"id": "7"})), ["You were removed from the server Rust."]);
        assert_eq!(gw("CHANNEL_DELETE", json!({"id": "91", "type": 3})), ["You were removed from the group amy, bo."], "a group without a name: its members");
        assert_eq!(gw("CHANNEL_DELETE", json!({"id": "90", "type": 3})), ["You were removed from the group group."]);
        let fx = p.on_gateway(0, "GUILD_DELETE", &json!({"id": "8"}), ME, &cfg());
        assert_eq!(abouts(&fx), [Some((1, "me".to_string()))], "Vencord's title; the account it is about, for Vinny to name if it isn't on screen");
    }

    #[test]
    fn a_server_without_a_saved_name_takes_the_one_the_loader_read() {
        let p = RelationshipNotifier::default();
        p.on_gateway(0, "READY", &ready(), ME, &cfg());
        let gw = |d: Value| said(&p.on_gateway(0, "GUILD_DELETE", &d, ME, &cfg()));
        assert_eq!(gw(json!({"id": "7", "name": "Rust"})), ["You were removed from the server Rust."]);
        assert_eq!(gw(json!({"id": "8"})), ["You were removed from the server 8."], "no name anywhere: its id");
    }

    #[test]
    fn what_isnt_a_removal_stays_quiet() {
        let p = started();
        let gw = |e: &str, d: Value| said(&p.on_gateway(0, e, &d, ME, &cfg()));
        assert!(gw("GUILD_DELETE", json!({"id": "7", "unavailable": true})).is_empty(), "an outage");
        assert!(gw("RELATIONSHIP_REMOVE", json!({"id": "44", "type": 2})).is_empty(), "a block going");
        assert!(gw("RELATIONSHIP_REMOVE", json!({"id": "45", "type": 4})).is_empty(), "your own request going");
        assert!(gw("CHANNEL_DELETE", json!({"id": "92", "type": 1})).is_empty(), "a DM closed");
        assert!(gw("GUILD_DELETE", json!({"id": "999", "name": "Never yours"})).is_empty(), "a server it never knew, as Vencord");
        assert_eq!(gw("GUILD_DELETE", json!({"id": "7"})), ["You were removed from the server Rust."], "still known after the outage");
    }

    #[test]
    fn your_own_removals_arent_told_back() {
        let p = started();
        let gw = |e: &str, d: Value| p.on_gateway(0, e, &d, ME, &cfg());
        for (e, d) in [
            ("RELATIONSHIP_REMOVE", json!({"id": "42", "type": 1, "vinny_yours": true})),
            ("RELATIONSHIP_REMOVE", json!({"id": "43", "type": 3, "vinny_yours": true})),
            ("GUILD_DELETE", json!({"id": "7", "vinny_yours": true})),
            ("CHANNEL_DELETE", json!({"id": "90", "type": 3, "vinny_yours": true})),
        ] {
            let fx = gw(e, d);
            assert!(said(&fx).is_empty(), "{e}");
            assert!(saved(&fx).is_some(), "{e}: and the list is saved without it");
        }
        let lists = saved(&gw("GUILD_CREATE", json!({"id": "9", "properties": {"name": "New"}}))).unwrap()["accounts"]["1"].clone();
        assert_eq!(lists["guilds"], json!({"8": "Zed", "9": "New"}));
        assert_eq!((lists["friends"].clone(), lists["requests"].clone(), lists["groups"].clone()), (json!({}), json!({}), json!({"91": "amy, bo"})));
    }

    #[test]
    fn each_option_turns_its_own_off() {
        for (key, e, d) in [
            ("friends", "RELATIONSHIP_REMOVE", json!({"id": "42", "type": 1})),
            ("friendRequestCancels", "RELATIONSHIP_REMOVE", json!({"id": "43", "type": 3})),
            ("servers", "GUILD_DELETE", json!({"id": "7"})),
            ("groups", "CHANNEL_DELETE", json!({"id": "90", "type": 3})),
        ] {
            let p = started();
            let mut c = cfg();
            c.set(key, json!(false));
            let fx = p.on_gateway(0, e, &d, ME, &c);
            assert!(said(&fx).is_empty(), "{key}");
            assert!(saved(&fx).is_some(), "{key}: the list still follows");
        }
    }

    #[test]
    fn notification_duration_is_a_plugin_choice() {
        for (value, seconds) in [("", Some(5)), ("5", Some(5)), ("10", Some(10)), ("30", Some(30)), ("sticky", None)] {
            let p = started();
            let mut c = cfg();
            c.set("duration", json!(value));
            let fx = p.on_gateway(0, "RELATIONSHIP_REMOVE", &json!({"id": "42", "type": 1}), ME, &c);
            assert!(fx.iter().any(|f| matches!(f, Effect::Notify { timeout, .. } if *timeout == seconds.map(std::time::Duration::from_secs))), "{value}");
        }
    }

    #[test]
    fn friends_groups_and_servers_follow_the_events() {
        let p = started();
        let gw = |e: &str, d: Value| p.on_gateway(0, e, &d, ME, &cfg());
        gw("RELATIONSHIP_ADD", json!({"id": "50", "type": 3, "user": {"id": "50", "username": "dee"}}));
        // Accepted: a friend now.
        gw("RELATIONSHIP_ADD", json!({"id": "50", "type": 1, "user": {"id": "50", "username": "dee"}}));
        assert_eq!(said(&gw("RELATIONSHIP_REMOVE", json!({"id": "50", "type": 1}))), ["dee removed you as a friend."]);
        gw("RELATIONSHIP_UPDATE", json!({"id": "43", "type": 1}));
        assert_eq!(said(&gw("RELATIONSHIP_REMOVE", json!({"id": "43", "type": 1}))), ["bo removed you as a friend."], "the name kept through an update without one");
        assert_eq!(said(&gw("RELATIONSHIP_REMOVE", json!({"id": "77", "type": 1}))), ["77 removed you as a friend."], "one it never knew: its id");
        gw("CHANNEL_CREATE", json!({"id": "93", "type": 3, "name": "new"}));
        gw("CHANNEL_UPDATE", json!({"id": "93", "type": 3, "name": "renamed"}));
        assert_eq!(said(&gw("CHANNEL_DELETE", json!({"id": "93", "type": 3}))), ["You were removed from the group renamed."]);
        gw("GUILD_UPDATE", json!({"id": "7", "name": "Rust 2"}));
        assert_eq!(said(&gw("GUILD_DELETE", json!({"id": "7"}))), ["You were removed from the server Rust 2."]);
    }

    #[test]
    fn each_account_has_its_own_lists_and_says_which_it_is() {
        let p = started();
        let alt = Some(2);
        p.on_gateway(0, "READY", &json!({"user": {"id": "2", "username": "alt"}, "guilds": [{"id": "7"}], "relationships": [{"id": "1", "type": 1, "user": {"id": "1", "username": "me"}}]}), alt, &cfg());
        let fx = p.on_gateway(0, "RELATIONSHIP_REMOVE", &json!({"id": "42", "type": 1}), alt, &cfg());
        assert_eq!(said(&fx), ["42 removed you as a friend."], "amy is the first account's friend, not this one's");
        let fx = p.on_gateway(0, "RELATIONSHIP_REMOVE", &json!({"id": "1", "type": 1}), alt, &cfg());
        assert_eq!((said(&fx), abouts(&fx)), (vec!["me removed you as a friend.".to_string()], vec![Some((2, "alt".to_string()))]));
        let fx = p.on_gateway(0, "GUILD_DELETE", &json!({"id": "7"}), ME, &cfg());
        assert_eq!(abouts(&fx), [Some((1, "me".to_string()))]);
        let both = saved(&p.on_gateway(0, "GUILD_DELETE", &json!({"id": "7"}), alt, &cfg())).unwrap();
        assert!(both["accounts"]["1"]["guilds"].get("7").is_none() && both["accounts"]["2"]["guilds"].get("7").is_none());
        assert_eq!(both["accounts"]["1"]["guilds"]["8"], "Zed", "one account's loss leaves the other's list");
        assert!(saved(&p.on_gateway(0, "GUILD_CREATE", &json!({"id": "5"}), None, &cfg())).is_none(), "an account Vinny doesn't know isn't saved");
    }

    /// Vencord's offline removals: what you lost while Discord was closed.
    #[test]
    fn offline_removals_from_what_was_saved() {
        let mut host = FakeHost::default();
        let mut rt = Runtime::new(vec![Box::new(RelationshipNotifier::default())]);
        rt.set_enabled(&mut host, "RelationshipNotifier", true);
        let gw = |rt: &Runtime, e: &str, d: Value| rt.on_gateway(encode_tag(0, 0), e, &d, ME);
        let first = gw(&rt, "READY", ready());
        assert!(said(&first).is_empty(), "nothing saved yet: nothing to compare");
        assert!(matches!(first.last(), Some(Effect::Remember { plugin: "RelationshipNotifier", .. })), "the runtime names the plugin");
        let named = saved(&gw(&rt, "VINNY_SERVER_NAMES", serde_json::from_str(NAMES).unwrap())).unwrap();
        // Discord closes; next time one of each is gone, and a request became a friend.
        host.remembered = Some(named);
        rt.set_enabled(&mut host, "RelationshipNotifier", false);
        rt.set_enabled(&mut host, "RelationshipNotifier", true);
        let next = json!({
            "user": {"id": "1", "username": "me"},
            "guilds": [{"id": "8", "unavailable": true}],
            "private_channels": [{"id": "91", "type": 3}],
            "relationships": [{"id": "43", "type": 1, "user": {"id": "43", "username": "bo"}}],
        });
        let fx = gw(&rt, "READY", next.clone());
        assert_eq!(said(&fx), [
            "You are no longer in the group group.",
            "You are no longer friends with amy.",
        ], "Vencord's texts; a request that became a friend isn't revoked");
        // Which servers are gone, Discord's own list tells right after.
        let there = json!({"guilds": [{"id": "8", "name": "Zed"}]});
        let fx = gw(&rt, "VINNY_SERVER_NAMES", there.clone());
        assert_eq!(said(&fx), ["You are no longer in the server Rust."], "a server only down is still yours");
        assert_eq!(saved(&fx).unwrap()["accounts"]["1"]["guilds"], json!({"8": "Zed"}));
        assert!(said(&gw(&rt, "READY", next)).is_empty(), "told once");
        assert!(said(&gw(&rt, "VINNY_SERVER_NAMES", there)).is_empty(), "told once");
    }

    #[test]
    fn offline_removals_are_per_account_and_have_a_switch() {
        let with_saved = || {
            let p = RelationshipNotifier::default();
            p.state.borrow_mut().saved.insert("1".into(), Lists { guilds: [("7".to_string(), "Rust".to_string())].into(), ..Lists::default() });
            p
        };
        let mut off = cfg();
        off.set("offlineRemovals", json!(false));
        let start = |p: &RelationshipNotifier, id: u64, cfg: &Config| {
            let mut fx = p.on_gateway(0, "READY", &json!({"user": {"id": id.to_string()}, "guilds": []}), Some(id), cfg);
            fx.extend(p.on_gateway(0, "VINNY_SERVER_NAMES", &json!({"guilds": [{"id": "8", "name": "Zed"}]}), Some(id), cfg));
            said(&fx)
        };
        assert!(start(&with_saved(), 1, &off).is_empty(), "the setting off");
        let p = with_saved();
        assert!(start(&p, 2, &cfg()).is_empty(), "not this account's list");
        assert_eq!(start(&p, 1, &cfg()), ["You are no longer in the server Rust."]);
    }

    #[test]
    fn requests_that_became_something_else_arent_revoked() {
        let p = RelationshipNotifier::default();
        p.state.borrow_mut().saved.insert("1".into(), Lists {
            requests: [("43", "bo"), ("44", "cy"), ("45", "dee"), ("46", "eve")].map(|(a, b)| (a.to_string(), b.to_string())).into(),
            ..Lists::default()
        });
        let fx = p.on_gateway(0, "READY", &json!({"user": {"id": "1"}, "guilds": [], "relationships": [
            {"id": "43", "type": 1}, {"id": "44", "type": 2}, {"id": "45", "type": 4},
        ]}), ME, &cfg());
        assert_eq!(said(&fx), ["Friend request from eve has been revoked."]);
    }
}
