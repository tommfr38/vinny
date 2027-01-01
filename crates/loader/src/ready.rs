//! READY for plugins: your Nitro tier, your servers with their emoji and
//! channels, your friends. Reduced to what plugins read before anything else
//! in Vinny sees it, because READY also holds your token, session ids, e-mail
//! and phone number.
//!
//! No hook of its own. READY is an ordinary gateway event that takes a detour
//! in Discord's connection task (`+0xba37680`, stable 2.0.102170): its JSON
//! moves behind an `Arc` (`+0xce369c4`, form 2 in `gateway.rs`), it is parsed
//! in steps, and then the same event goes through "apply_batch" like any
//! other, so it ends in the batch `gateway.apply` sees. Nothing in the task
//! changes or drops its text on the way ([`TASK`] and [`APPLY`] guard both
//! functions whole).
//! `lib.rs` gives every batch to [`settle`] before it goes to the vinny
//! thread. READY and READY_SUPPLEMENTAL come back reduced, or not at all: on a
//! build Vinny doesn't know, or when the text isn't what it should be, plugins
//! get nothing, never the raw text.
//!
//! **What stays** is listed field by field, with its type, in [`READY`] and
//! [`SUPPLEMENTAL`]. A field that isn't listed is never copied out of
//! Discord's text, so a secret added to READY later stays out by itself. A
//! plugin that needs another field of READY gets it by adding it there.
//!
//! **Servers can come without their lists.** Discord tells the gateway which
//! version of each server its own cache has, and the gateway may then leave out
//! `channels` and `emojis` and send only `partial_updates`. A missing list
//! stays missing (unknown); an empty one means there are none.
//!
//! The log says that READY came, and counts. Never a name or an id, and never
//! a parser's own message, which can quote the text (D15).

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

/// What may stay of a piece of JSON. Anything of another type is dropped.
enum Keep {
    /// A Discord id: a string of up to 20 digits.
    Id,
    Num,
    Flag,
    Text,
    List(&'static Keep),
    Obj(&'static [(&'static str, Keep)]),
}
use Keep::{Flag, Id, List, Num, Obj, Text};

const USER: Keep = Obj(&[("id", Id), ("username", Text), ("global_name", Text)]);
const EMOJIS: Keep = List(&Obj(&[("id", Id), ("name", Text), ("animated", Flag), ("available", Flag), ("managed", Flag), ("roles", List(&Id))]));
/// Permission bits are written as digits, like ids.
const ROLES: Keep = List(&Obj(&[("id", Id), ("permissions", Id)]));
const OVERWRITES: Keep = List(&Obj(&[("id", Id), ("type", Num), ("allow", Id), ("deny", Id)]));
const CHANNELS: Keep = List(&Obj(&[("id", Id), ("nsfw", Flag), ("last_message_id", Id), ("permission_overwrites", OVERWRITES)]));
const THREADS: Keep = List(&Obj(&[("id", Id), ("parent_id", Id), ("last_message_id", Id)]));
const GUILD: Keep = Obj(&[
    ("id", Id),
    ("unavailable", Flag),
    ("data_mode", Text),
    ("owner_id", Id),
    ("name", Text),
    ("properties", Obj(&[("name", Text), ("owner_id", Id)])),
    ("channels", CHANNELS),
    ("threads", THREADS),
    ("emojis", EMOJIS),
    ("roles", ROLES),
    ("partial_updates", Obj(&[
        ("channels", CHANNELS), ("deleted_channel_ids", List(&Id)),
        ("emojis", EMOJIS), ("deleted_emoji_ids", List(&Id)),
        ("roles", ROLES), ("deleted_role_ids", List(&Id)),
    ])),
]);
const READ_STATE: Keep = List(&Obj(&[("id", Id), ("last_message_id", Id)]));
const ACTIVITY: Keep = Obj(&[
    ("name", Text),
    ("type", Num),
    // Tells MusicRichPresence its own activity from the others.
    ("application_id", Id),
    ("sync_id", Text),
    ("party", Obj(&[("id", Text)])),
    ("metadata", Obj(&[("album_id", Text), ("artist_ids", List(&Text))])),
]);
/// What plugins get of READY. Left out, among the rest: auth_token,
/// session_id, resume_gateway_url, the user's e-mail, phone and MFA state,
/// connected accounts (they hold tokens), session ids, settings.
const READY: Keep = Obj(&[
    // Your own name: with two accounts signed in, a plugin can say which one it means.
    ("user", Obj(&[("id", Id), ("username", Text), ("global_name", Text), ("premium_type", Num)])),
    ("users", List(&USER)),
    ("relationships", List(&Obj(&[("id", Id), ("user_id", Id), ("type", Num), ("since", Text), ("user_ignored", Flag), ("user", USER)]))),
    ("private_channels", List(&Obj(&[("id", Id), ("type", Num), ("name", Text), ("recipient_ids", List(&Id)), ("recipients", List(&Obj(&[("id", Id)])))]))),
    ("guilds", List(&GUILD)),
    // The members of each server, in the order of `guilds`; only yours stay.
    ("merged_members", List(&List(&Obj(&[("user_id", Id), ("user", Obj(&[("id", Id)])), ("roles", List(&Id))])))),
    ("read_state", Obj(&[("entries", READ_STATE)])),
    ("sessions", List(&Obj(&[("activities", List(&ACTIVITY)), ("status", Text), ("client_info", Obj(&[("client", Text)]))]))),
]);
const PRESENCES: Keep = List(&Obj(&[
    ("user_id", Id),
    ("user", Obj(&[("id", Id)])),
    ("status", Text),
    ("client_status", Obj(&[("desktop", Text), ("mobile", Text), ("web", Text), ("embedded", Text)])),
]));
/// What plugins get of READY_SUPPLEMENTAL: who is online, and on what.
const SUPPLEMENTAL: Keep = Obj(&[("merged_presences", Obj(&[("friends", PRESENCES), ("guilds", List(&PRESENCES))]))]);

/// Reads JSON and builds only what its [`Keep`] allows. The rest is passed over
/// without being stored.
struct Filter(&'static Keep);

impl<'de> DeserializeSeed<'de> for Filter {
    type Value = Option<Value>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Option<Value>, D::Error> { d.deserialize_any(self) }
}

impl<'de> Visitor<'de> for Filter {
    type Value = Option<Value>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("JSON") }
    fn visit_unit<E>(self) -> Result<Option<Value>, E> { Ok(None) }
    fn visit_bool<E>(self, b: bool) -> Result<Option<Value>, E> { Ok(matches!(self.0, Flag).then_some(Value::Bool(b))) }
    fn visit_u64<E>(self, n: u64) -> Result<Option<Value>, E> { Ok(matches!(self.0, Num).then(|| n.into())) }
    fn visit_i64<E>(self, n: i64) -> Result<Option<Value>, E> { Ok(matches!(self.0, Num).then(|| n.into())) }
    fn visit_f64<E>(self, n: f64) -> Result<Option<Value>, E> { Ok(matches!(self.0, Num).then(|| n.into())) }
    fn visit_str<E>(self, s: &str) -> Result<Option<Value>, E> {
        let id = || !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit());
        Ok((matches!(self.0, Text) || matches!(self.0, Id) && id()).then(|| s.into()))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Option<Value>, A::Error> {
        let List(item) = self.0 else {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            return Ok(None);
        };
        // Lists are paired by position (`guilds` with `merged_members`), so an
        // object or list that isn't one still holds its place.
        let place = matches!(item, Obj(_) | List(_)).then_some(Value::Null);
        let mut out = vec![];
        while let Some(v) = seq.next_element_seed(Filter(item))? { out.extend(v.or_else(|| place.clone())); }
        Ok(Some(Value::Array(out)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Option<Value>, A::Error> {
        let Obj(fields) = self.0 else {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            return Ok(None);
        };
        let mut out = Map::new();
        while let Some(field) = map.next_key_seed(Field(fields))? {
            match field {
                Some((name, keep)) => if let Some(v) = map.next_value_seed(Filter(keep))? { out.insert(name.to_string(), v); },
                None => { map.next_value::<IgnoredAny>()?; }
            }
        }
        Ok(Some(Value::Object(out)))
    }
}

/// The listed field a key names, if any.
struct Field(&'static [(&'static str, Keep)]);

impl<'de> DeserializeSeed<'de> for Field {
    type Value = Option<&'static (&'static str, Keep)>;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> { d.deserialize_str(self) }
}

impl<'de> Visitor<'de> for Field {
    type Value = Option<&'static (&'static str, Keep)>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("a key") }
    fn visit_str<E>(self, s: &str) -> Result<Self::Value, E> { Ok(self.0.iter().find(|(name, _)| *name == s)) }
}

/// Only the account a READY is for.
const READY_SESSION: Keep = Obj(&[("session_id", Text)]);
const READY_USER: Keep = Obj(&[("user", Obj(&[("id", Id)]))]);

/// The id of the account a READY is for: nothing else is copied out of its
/// text. `None` if it has none.
pub fn user_id(json: &str) -> Option<u64> {
    filter(&READY_USER, json)?["user"]["id"].as_str()?.parse().ok().filter(|&id| id != 0)
}

/// The id of the session a READY is for. Secret: `narrator.rs` hashes it and keeps only that.
pub fn session_id(json: &str) -> Option<String> { filter(&READY_SESSION, json)?["session_id"].as_str().map(str::to_owned) }

/// `json` cut down to `keep`; `None` if it isn't JSON of that kind.
fn filter(keep: &'static Keep, json: &str) -> Option<Value> {
    let mut d = serde_json::Deserializer::from_str(json);
    let out = Filter(keep).deserialize(&mut d).ok()?;
    d.end().ok()?;
    out
}

/// The events that carry your account's state when Discord connects. They only
/// reach plugins through [`settle`], and plugins can't rewrite them.
pub fn is_ready(event: &str) -> bool { matches!(event, "READY" | "READY_SUPPLEMENTAL") }

/// The reduced text of one of those events and a line for the log, or why there is none.
fn reduce(event: &str, json: &str) -> Result<(String, String), &'static str> {
    if event == "READY_SUPPLEMENTAL" {
        let v = filter(&SUPPLEMENTAL, json).ok_or("it isn't a JSON object")?;
        if !v["merged_presences"].is_object() { return Err("it has no presences"); }
        return Ok((v.to_string(), "READY_SUPPLEMENTAL arrived".into()));
    }
    let mut v = filter(&READY, json).ok_or("it isn't a JSON object")?;
    // Without these it isn't the READY plugins know: an empty one would say
    // "no Nitro, no servers".
    if !v["user"]["id"].is_string() { return Err("it has no user"); }
    let Some(guilds) = v["guilds"].as_array() else { return Err("it has no servers") };
    let with = |list: &str| guilds.iter().filter(|g| g[list].is_array()).count();
    let emojis: usize = guilds.iter().filter_map(|g| g["emojis"].as_array()).map(Vec::len).sum();
    let named = guilds.iter().filter(|g| g["name"].is_string() || g["properties"]["name"].is_string()).count();
    let mut line = format!("READY arrived: {} servers ({named} with their name, {} with their emoji list, {} with their channels), {emojis} emoji", guilds.len(), with("emojis"), with("channels"));
    name_friends(&mut v);
    let people: Vec<&Value> = v["relationships"].as_array().into_iter().flatten().collect();
    line.push_str(&format!(", {} relationships ({} with a name)", people.len(), people.iter().filter(|r| r["user"]["username"].is_string()).count()));
    let me = v["user"]["id"].clone();
    for members in v.get_mut("merged_members").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_array_mut) {
        members.retain(|m| m["user_id"] == me || m["user"]["id"] == me);
    }
    Ok((v.to_string(), line))
}

/// READY lists every user once, in `users`, and its relationships and DMs
/// only have their ids. Plugins look for the name in the relationship, where
/// Discord's other events have it, and in a DM's `recipients` (a group without
/// a name is called by its members' names).
fn name_friends(ready: &mut Value) {
    let Some(Value::Array(users)) = ready.as_object_mut().and_then(|r| r.remove("users")) else { return };
    let users: HashMap<&str, &Value> = users.iter().filter_map(|u| Some((u["id"].as_str()?, u))).collect();
    for r in ready.get_mut("relationships").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        if r.contains_key("user") { continue; }
        let user = r.get("user_id").or_else(|| r.get("id")).and_then(Value::as_str).and_then(|id| users.get(id));
        if let Some(&user) = user { r.insert("user".into(), user.clone()); }
    }
    for c in ready.get_mut("private_channels").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        let Some(ids) = c.get("recipient_ids").and_then(Value::as_array) else { continue };
        let named: Vec<Value> = ids.iter().filter_map(|id| users.get(id.as_str()?)).map(|&u| u.clone()).collect();
        if !named.is_empty() { c.insert("recipients".into(), named.into()); }
    }
}

/// A reduced READY with its number. A plugin that starts again gets the same READY again, which
/// it can tell from a new one by that.
fn numbered(reduced: &str) -> String {
    static READIES: AtomicU64 = AtomicU64::new(1);
    format!("{{\"vinny_ready\":{},{}", READIES.fetch_add(1, Ordering::Relaxed), &reduced[1..])
}

/// Whether this is the build whose READY Vinny has followed.
static ARMED: AtomicBool = AtomicBool::new(false);

/// The events of a batch as plugins may have them. Runs on Discord's
/// connection task, after it applied the batch. Never panics.
pub fn settle(events: Vec<(String, String)>) -> Vec<(String, String)> { settle_if(ARMED.load(Ordering::Relaxed), events) }

fn settle_if(armed: bool, events: Vec<(String, String)>) -> Vec<(String, String)> {
    events.into_iter().filter_map(|(name, json)| {
        if !is_ready(&name) { return Some((name, json)); }
        if !armed { return None; }
        match std::panic::catch_unwind(|| reduce(&name, &json)).unwrap_or(Err("Vinny panicked")) {
            Ok((reduced, line)) => { crate::log(&format!("ready: {line}")); let text = if name == "READY" { numbered(&reduced) } else { reduced }; Some((name, text)) }
            Err(why) => { crate::log(&format!("ready: plugins don't get this {name} ({} bytes): {why}", json.len())); None }
        }
    }).collect()
}

/// Stable 2.0.102170, (start, end, FNV of its code): the gateway's connection
/// task, whole: what happens to READY between arriving and `gateway.apply`,
const TASK: (u64, u64, u64) = (0xba37680, 0xba3d170, 0xf5e7ca058f5a5a57);
/// "apply_batch", whole: READY's event moves into its result as it came,
const APPLY: (u64, u64, u64) = (0xbc68614, 0xbc6b180, 0xb2c536571b230207);
/// how READY's JSON moves behind an `Arc`,
const SHARE: (u64, u64, u64) = (0xce369c4, 0xce36b68, 0x458e54777705fe59);
/// and how it is read from there (`gateway.rs` does the same).
const JSON: (u64, u64, u64) = (0xce368dc, 0xce369c4, 0x84a6f9843e5257cf);

/// Lets READY through to plugins if this is the build Vinny knows. Changes
/// nothing in Discord. Until it returns `Ok`, [`settle`] drops READY.
pub fn install(m: &vinny_hook::macho::MachO, _slide: u64) -> Result<(), String> {
    for range in [TASK, APPLY, SHARE, JSON] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    ARMED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_ready_says_whose_it_is_and_nothing_else_is_copied() {
        assert_eq!(user_id(r#"{"v":9,"user":{"id":"42","email":"x"},"guilds":[{"id":"1"}],"auth_token":"t"}"#), Some(42));
        assert_eq!(user_id(r#"{"guilds":[]}"#), None);
        assert_eq!(user_id(r#"{"user":{"id":"0"}}"#), None);
        assert_eq!(user_id("not json"), None);
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn each_ready_has_a_number_of_its_own() {
        let number = || {
            let out = settle_if(true, vec![("READY".into(), r#"{"user":{"id":"1"},"guilds":[]}"#.into())]);
            let v: Value = serde_json::from_str(&out[0].1).unwrap();
            assert_eq!(v["user"]["id"], "1");
            v["vinny_ready"].as_u64().unwrap()
        };
        assert_ne!(number(), number());
    }

    /// Every made-up secret and every field that must not come out holds this.
    const SECRET: &str = "S3CRET";

    /// A made-up READY with the fields Discord's has, secrets at every level.
    fn ready() -> Value {
        serde_json::from_str(r#"{
            "v": 9, "auth_token": "S3CRET", "session_id": "S3CRET", "static_client_session_id": "S3CRET",
            "resume_gateway_url": "S3CRET", "analytics_token": "S3CRET", "session_type": "normal",
            "user": {"id": "1", "premium_type": 2, "email": "S3CRET", "phone": "S3CRET", "username": "me", "global_name": "Me", "mfa_enabled": true, "verified": true, "bio": "S3CRET"},
            "connected_accounts": [{"type": "spotify", "access_token": "S3CRET", "id": "S3CRET"}],
            "users": [{"id": "42", "username": "amy", "global_name": "Amy", "avatar": "S3CRET"}, {"id": "43", "username": "bo", "email": "S3CRET"}],
            "relationships": [
                {"id": "42", "user_id": "42", "type": 1, "nickname": "S3CRET", "since": "2026-01-02T03:04:05+00:00"},
                {"id": "43", "type": 2, "user_ignored": false},
                {"id": "44", "type": 1, "user": {"id": "44", "username": "cy", "phone": "S3CRET"}}
            ],
            "private_channels": [{"id": "90", "type": 3, "name": "group", "recipient_ids": ["42", "43"], "last_message_id": "5", "icon": "S3CRET", "safety_warnings": ["S3CRET"]}],
            "read_state": {"version": 7, "partial": false, "entries": [{"id": "201", "last_message_id": "300", "mention_count": 2}]},
            "sessions": [{"session_id": "S3CRET", "status": "idle", "client_info": {"os": "S3CRET", "client": "desktop"}, "activities": [
                {"name": "Spotify", "type": 2, "session_id": "S3CRET", "sync_id": "track", "party": {"id": "spotify:1", "secret": "S3CRET"}, "metadata": {"album_id": "al", "artist_ids": ["ar"], "context_uri": "S3CRET"}, "secrets": {"join": "S3CRET"}}
            ]}],
            "merged_members": [[{"user_id": "42", "roles": ["8"], "nick": "S3CRET"}, {"user_id": "1", "roles": ["7"], "nick": "S3CRET"}], [], [], [{"user": {"id": "1", "email": "S3CRET"}, "roles": []}]],
            "user_settings_proto": "S3CRET", "notification_settings": {"flags": 1}, "experiments": [[1, 2, 3]],
            "guilds": [
                {"id": "100", "data_mode": "full", "joined_at": "S3CRET", "owner_id": "42",
                 "properties": {"id": "100", "name": "Home", "owner_id": "42", "description": "S3CRET"},
                 "members": [{"user": {"id": "1"}, "nick": "S3CRET"}], "roles": [{"id": "100", "name": "S3CRET", "permissions": "1024"}],
                 "channels": [{"id": "201", "type": 0, "name": "S3CRET", "topic": "S3CRET", "nsfw": true, "last_message_id": "301", "permission_overwrites": [{"id": "100", "type": 0, "allow": "0", "deny": "16384"}]}],
                 "threads": [{"id": "202", "parent_id": "201", "name": "S3CRET", "last_message_id": null}],
                 "emojis": [{"id": "500", "name": "wave", "managed": false, "animated": true, "available": true, "roles": ["7"], "user": {"id": "1", "email": "S3CRET"}}, {"id": "501", "animated": false, "available": false, "roles": []}]},
                {"id": "101", "data_mode": "partial", "properties": {"name": "Away", "owner_id": "43"},
                 "partial_updates": {"channels": [{"id": "203", "name": "S3CRET", "nsfw": false}], "deleted_channel_ids": ["204"], "emojis": [{"id": "502", "animated": false}], "deleted_emoji_ids": ["503"], "roles": [{"id": "101", "name": "S3CRET", "permissions": "8"}], "deleted_role_ids": ["9"]}},
                {"id": "102", "unavailable": true},
                {"id": "103", "data_mode": "full", "properties": {"name": "No emoji"}, "channels": [], "emojis": []}
            ]
        }"#).unwrap()
    }
    fn reduced(event: &str, v: &Value) -> Value { serde_json::from_str(&reduce(event, &v.to_string()).unwrap().0).unwrap() }

    #[test]
    fn plugins_get_exactly_these_fields() {
        assert_eq!(reduced("READY", &ready()), json!({
            "user": {"id": "1", "username": "me", "global_name": "Me", "premium_type": 2},
            "relationships": [
                {"id": "42", "user_id": "42", "type": 1, "since": "2026-01-02T03:04:05+00:00", "user": {"id": "42", "username": "amy", "global_name": "Amy"}},
                {"id": "43", "type": 2, "user_ignored": false, "user": {"id": "43", "username": "bo"}},
                {"id": "44", "type": 1, "user": {"id": "44", "username": "cy"}},
            ],
            "private_channels": [{"id": "90", "type": 3, "name": "group", "recipient_ids": ["42", "43"],
                                  "recipients": [{"id": "42", "username": "amy", "global_name": "Amy"}, {"id": "43", "username": "bo"}]}],
            "read_state": {"entries": [{"id": "201", "last_message_id": "300"}]},
            "sessions": [{"status": "idle", "client_info": {"client": "desktop"}, "activities": [{"name": "Spotify", "type": 2, "sync_id": "track", "party": {"id": "spotify:1"}, "metadata": {"album_id": "al", "artist_ids": ["ar"]}}]}],
            "guilds": [
                {"id": "100", "data_mode": "full", "owner_id": "42", "properties": {"name": "Home", "owner_id": "42"},
                 "channels": [{"id": "201", "nsfw": true, "last_message_id": "301", "permission_overwrites": [{"id": "100", "type": 0, "allow": "0", "deny": "16384"}]}],
                 "threads": [{"id": "202", "parent_id": "201"}], "roles": [{"id": "100", "permissions": "1024"}],
                 "emojis": [{"id": "500", "name": "wave", "managed": false, "animated": true, "available": true, "roles": ["7"]}, {"id": "501", "animated": false, "available": false, "roles": []}]},
                {"id": "101", "data_mode": "partial", "properties": {"name": "Away", "owner_id": "43"},
                 "partial_updates": {"channels": [{"id": "203", "nsfw": false}], "deleted_channel_ids": ["204"], "emojis": [{"id": "502", "animated": false}], "deleted_emoji_ids": ["503"],
                                     "roles": [{"id": "101", "permissions": "8"}], "deleted_role_ids": ["9"]}},
                {"id": "102", "unavailable": true},
                {"id": "103", "data_mode": "full", "properties": {"name": "No emoji"}, "channels": [], "emojis": []},
            ],
            "merged_members": [[{"user_id": "1", "roles": ["7"]}], [], [], [{"user": {"id": "1"}, "roles": []}]],
        }));
    }

    #[test]
    fn no_secret_comes_out_wherever_it_sits() {
        assert!(!reduce("READY", &ready().to_string()).unwrap().0.contains(SECRET));
        // The same secrets in every place a listed field could be: under a
        // listed name with another type, and under an unlisted name.
        let secrets = json!({"auth_token": SECRET, "email": SECRET, "deep": [{"phone": SECRET}]});
        let mut fields = 0;
        each_field(&READY, "", &mut |path| {
            let mut v = ready();
            let Some(at) = v.pointer_mut(path) else { return };
            *at = secrets.clone();
            if let Ok((out, line)) = reduce("READY", &v.to_string()) { assert!(!out.contains(SECRET) && !line.contains(SECRET), "{path}"); }
            fields += 1;
        });
        assert!(fields > 25, "{fields} fields tried");
        // An id only ever holds digits.
        let mut v = ready();
        v["guilds"][0]["id"] = SECRET.into();
        v["user"]["premium_type"] = SECRET.into();
        assert!(!reduced("READY", &v).to_string().contains(SECRET));
    }

    /// Every listed field as a JSON pointer (the first item of each list).
    fn each_field(keep: &'static Keep, path: &str, f: &mut dyn FnMut(&str)) {
        if !path.is_empty() { f(path); }
        match keep {
            List(item) => each_field(item, &format!("{path}/0"), f),
            Obj(fields) => for (name, k) in fields.iter() { each_field(k, &format!("{path}/{name}"), f); },
            _ => {}
        }
    }

    #[test]
    fn a_secret_behind_an_escaped_or_repeated_key_stays_out() {
        let t = r#"{"\u0061uth_token":"S3CRET","user":{"\u0065mail":"S3CRET","\u0069d":"1","id":"2"},"guilds":[]}"#;
        let (out, _) = reduce("READY", t).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), json!({"user": {"id": "2"}, "guilds": []}));
    }

    #[test]
    fn a_missing_list_stays_missing() {
        let r = reduced("READY", &ready());
        let g = |i: usize| r["guilds"][i].clone();
        assert_eq!(r["guilds"].as_array().unwrap().len(), 4, "no server is dropped");
        assert!(g(1).get("emojis").is_none() && g(1).get("channels").is_none(), "partial: unknown, not empty");
        assert!(g(2).get("emojis").is_none());
        assert_eq!(g(3)["emojis"], json!([]), "none, and Discord said so");
        let mut v = ready();
        v["guilds"][0]["emojis"] = Value::Null;
        assert!(reduced("READY", &v)["guilds"][0].get("emojis").is_none());
    }

    #[test]
    fn lists_keep_their_places() {
        let v = json!({"user": {"id": "1"}, "guilds": ["odd", {"id": "100"}, 5], "merged_members": [null, [{"user_id": "1", "roles": ["x", "7"]}, "odd"], {}]});
        assert_eq!(reduced("READY", &v), json!({
            "user": {"id": "1"}, "guilds": [null, {"id": "100"}, null],
            "merged_members": [null, [{"user_id": "1", "roles": ["7"]}], null],
        }), "your member is still at its server's place");
    }

    #[test]
    fn the_log_line_only_counts() {
        let (_, line) = reduce("READY", &ready().to_string()).unwrap();
        assert_eq!(line, "READY arrived: 4 servers (3 with their name, 2 with their emoji list, 2 with their channels), 2 emoji, 3 relationships (3 with a name)");
    }

    #[test]
    fn what_isnt_a_ready_gives_nothing() {
        let good = ready().to_string();
        for cut in [0, 1, good.len() / 3, good.len() - 1] { assert_eq!(reduce("READY", &good[..cut]), Err("it isn't a JSON object"), "cut at {cut}"); }
        assert_eq!(reduce("READY", &format!("{good}x")), Err("it isn't a JSON object"), "something after it");
        assert_eq!(reduce("READY", "[]"), Err("it isn't a JSON object"), "not an object");
        assert_eq!(reduce("READY", "null"), Err("it isn't a JSON object"));
        assert_eq!(reduce("READY", "{}"), Err("it has no user"), "no READY that says you have no Nitro");
        assert_eq!(reduce("READY", r#"{"user":{"id":"1"}}"#), Err("it has no servers"));
        let deep = format!(r#"{{"user":{{"id":"1"}},"guilds":[],"x":{}{}}}"#, "[".repeat(100_000), "]".repeat(100_000));
        assert!(reduce("READY", &deep).is_ok(), "what is passed over can be as deep as it likes");
        assert_eq!(reduce("READY_SUPPLEMENTAL", "{}"), Err("it has no presences"));
    }

    #[test]
    fn supplemental_is_who_is_online() {
        let s = json!({
            "guilds": [{"id": "100", "voice_states": [{"user_id": "42", "session_id": SECRET}]}],
            "merged_members": [[{"user_id": "42", "nick": SECRET}]],
            "merged_presences": {
                "friends": [{"user_id": "42", "status": "online", "client_status": {"desktop": "online"}, "activities": [{"session_id": SECRET}], "last_modified": 5}],
                "guilds": [[{"user": {"id": "43", "email": SECRET}, "status": "idle", "client_status": {"mobile": "idle"}}], []],
            },
            "lazy_private_channels": [{"id": "90", "name": SECRET}],
        });
        assert_eq!(reduced("READY_SUPPLEMENTAL", &s), json!({"merged_presences": {
            "friends": [{"user_id": "42", "status": "online", "client_status": {"desktop": "online"}}],
            "guilds": [[{"user": {"id": "43"}, "status": "idle", "client_status": {"mobile": "idle"}}], []],
        }}));
    }

    fn batch() -> Vec<(String, String)> {
        [("MESSAGE_CREATE", r#"{"id":"1"}"#.to_string()), ("READY", ready().to_string()), ("READY_SUPPLEMENTAL", "{}".into()), ("GUILD_CREATE", r#"{"id":"2"}"#.into())]
            .map(|(n, j)| (n.to_string(), j)).to_vec()
    }
    fn names(b: &[(String, String)]) -> Vec<&str> { b.iter().map(|(n, _)| n.as_str()).collect() }

    #[test]
    fn ready_keeps_its_place_and_other_events_are_untouched() {
        let out = settle_if(true, batch());
        assert_eq!(names(&out), ["MESSAGE_CREATE", "READY", "GUILD_CREATE"], "the unreadable one is gone");
        assert!(!out[1].1.contains(SECRET));
        assert_eq!((out[0].1.as_str(), out[2].1.as_str()), (r#"{"id":"1"}"#, r#"{"id":"2"}"#));
    }

    #[test]
    fn on_an_unknown_build_ready_never_passes() {
        assert_eq!(names(&settle_if(false, batch())), ["MESSAGE_CREATE", "GUILD_CREATE"]);
        assert_eq!(names(&settle(batch())), ["MESSAGE_CREATE", "GUILD_CREATE"], "that is how Vinny starts");
    }

    /// Against the frozen build on this Mac (`--ignored`).
    #[test]
    #[ignore]
    fn the_guards_fit_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let mut file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let check = |file: &[u8]| { let m = vinny_hook::macho::MachO::parse(file).unwrap(); [TASK, APPLY, SHARE, JSON].map(|r| crate::settings_menu::section_hash(&m, r) == Some(r.2)) };
        assert_eq!(check(&file), [true; 4]);
        // One changed byte in READY's branch of the task is enough to refuse.
        let at = { let m = vinny_hook::macho::MachO::parse(&file).unwrap(); let t = m.section("__TEXT", "__text").unwrap(); m.data.as_ptr() as usize - file.as_ptr() as usize + (t.offset as u64 + 0xba39580 + m.text_base - t.addr) as usize };
        file[at] ^= 1;
        assert_eq!(check(&file), [false, true, true, true]);
    }

    /// What it costs on a big, made-up READY (`--ignored --nocapture`).
    #[test]
    #[ignore]
    fn cost_of_a_big_ready() {
        let guild = |g: u64| {
            let id = |n: u64| (100_000_000_000_000_000 + g * 10_000 + n).to_string();
            let channels: Vec<Value> = (0..100).map(|c| json!({"id": id(c), "type": 0, "name": "a-channel-name", "topic": "x".repeat(60), "nsfw": false, "position": c, "parent_id": id(0), "last_message_id": id(c + 5000), "rate_limit_per_user": 0, "flags": 0, "permission_overwrites": [{"id": id(1), "type": 0, "allow": "1024", "deny": "0"}, {"id": id(2), "type": 0, "allow": "0", "deny": "1024"}]})).collect();
            let emojis: Vec<Value> = (0..130).map(|e| json!({"id": id(e + 200), "name": "an_emoji", "animated": e % 3 == 0, "available": true, "managed": false, "require_colons": true, "roles": [], "version": 0})).collect();
            let roles: Vec<Value> = (0..60).map(|r| json!({"id": id(r + 400), "name": "a role", "permissions": "1071698660929", "color": 0, "position": r, "hoist": false, "tags": {}})).collect();
            json!({"id": id(0), "data_mode": "full", "properties": {"name": "A server", "owner_id": id(1), "description": "x".repeat(200)}, "channels": channels, "emojis": emojis, "roles": roles, "threads": []})
        };
        for servers in [70, 200] {
            let mut v = ready();
            v["guilds"] = (0..servers).map(guild).collect();
            let text = v.to_string();
            let t = std::time::Instant::now();
            let copy = vinny_hook::inline::safe_read(text.as_ptr() as u64, text.len()).unwrap();
            let copied = t.elapsed();
            let t = std::time::Instant::now();
            let (out, _) = reduce("READY", std::str::from_utf8(&copy).unwrap()).unwrap();
            let cut = t.elapsed();
            let t = std::time::Instant::now();
            let whole: Value = serde_json::from_str(&text).unwrap();
            println!("{servers} servers, {} KB: copy {copied:?}, reduce {cut:?} to {} KB (parsing it all: {:?})", text.len() >> 10, out.len() >> 10, t.elapsed());
            drop(whole);
        }
    }
}
