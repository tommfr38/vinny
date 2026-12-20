//! ValidUser (port of Vencord's): fixes "@unknown-user" mentions by looking the
//! user up and handing Discord their profile, so the mention shows their name.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use serde_json::{json, Value};

use crate::core::{Category, Config, Ctx, Effect, HttpMethod, Plugin, Rewrite, ThenFx};

/// At most this many lookups per message (each is one API call).
const PER_MESSAGE: usize = 3;

/// User ids mentioned as `<@id>` / `<@!id>` in `text`, in order, without repeats.
pub fn mentioned(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split("<@").skip(1) {
        let part = part.strip_prefix('!').unwrap_or(part);
        let Some(end) = part.find('>') else { continue };
        let id = &part[..end];
        if (15..=21).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()) && !out.iter().any(|o| o == id) { out.push(id.into()); }
    }
    out
}

type Cache = Rc<RefCell<HashMap<String, Option<Value>>>>;

/// Fetches `ids` one after another, then hands Discord the message with all
/// found users added to its mentions.
fn chain(cache: Cache, me: Option<u64>, msg: (String, String), mut found: Vec<Value>, mut ids: Vec<String>) -> Vec<Effect> {
    let Some(next) = ids.pop() else {
        if found.is_empty() { return vec![]; }
        return vec![Effect::Enqueue { account: me, event: "MESSAGE_UPDATE".into(), data: json!({ "id": msg.0, "channel_id": msg.1, "mentions": found }) }];
    };
    if let Some(known) = cache.borrow().get(&next).cloned() {
        if let Some(u) = known { found.push(u); }
        return chain(cache.clone(), me, msg, found, ids);
    }
    let path = format!("/users/{next}");
    vec![Effect::Request {
        method: HttpMethod::Get,
        path,
        body: None,
        then: ThenFx::new(move |status, body| {
            let user = (status == 200).then(|| serde_json::from_str::<Value>(body).ok()).flatten();
            // Remember misses too (deleted accounts), so we don't ask again.
            cache.borrow_mut().insert(next.clone(), user.clone());
            let mut found = found.clone();
            if let Some(u) = user { found.push(u); }
            chain(cache.clone(), me, msg.clone(), found, ids.clone())
        }),
    }]
}

#[derive(Default)]
pub struct ValidUser { cache: Cache, done: RefCell<HashSet<String>> }

impl Plugin for ValidUser {
    fn name(&self) -> &'static str { "ValidUser" }
    fn description(&self) -> &'static str { "Fixes mentions of unknown users showing up as \"@unknown-user\"" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("validUser") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.require_requests()?;
        ctx.require_events()?;
        ctx.rewrite(0, "MESSAGE_CREATE")?;
        ctx.rewrite(1, "MESSAGE_UPDATE")
    }
    fn stop(&mut self) { self.cache.borrow_mut().clear(); self.done.borrow_mut().clear(); }
    fn on_rewrite(&self, _: u16, _: &str, d: &Value, me: Option<u64>, _: &Config) -> Rewrite {
        let (Some(id), Some(channel), Some(content)) = (d.get("id").and_then(Value::as_str), d.get("channel_id").and_then(Value::as_str), d.get("content").and_then(Value::as_str)) else { return Rewrite::keep() };
        let mentions = d.get("mentions").and_then(Value::as_array);
        let known: HashSet<&str> = mentions.into_iter().flatten().filter_map(|u| u.get("id")?.as_str()).collect();
        let mut missing: Vec<String> = mentioned(content).into_iter().filter(|m| !known.contains(m.as_str())).take(PER_MESSAGE).collect();
        if missing.is_empty() || !self.done.borrow_mut().insert(id.to_string()) { return Rewrite::keep() }
        missing.reverse(); // chain pops from the end
        let existing = mentions.cloned().unwrap_or_default();
        Rewrite { later: chain(self.cache.clone(), me, (id.into(), channel.into()), existing, missing), ..Rewrite::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_mentions() {
        assert_eq!(mentioned("hi <@123456789012345678> and <@!223456789012345678> <@123456789012345678> <@&323456789012345678> <@x>"),
            vec!["123456789012345678".to_string(), "223456789012345678".into()]);
    }

    #[test]
    fn looks_up_missing_users_in_order() {
        let owned = ValidUser::default();
        let p: &dyn Plugin = &owned;
        let a = "111111111111111111";
        let b = "222222222222222222";
        let msg = json!({"id": "1", "channel_id": "2", "content": format!("<@{a}> <@{b}>"), "mentions": [{"id": b, "username": "bee"}]});
        let r = p.on_rewrite(0, "MESSAGE_CREATE", &msg, None, &Config::default());
        let [Effect::Request { path, then, .. }] = &r.later[..] else { panic!("{r:?}") };
        assert_eq!(path, &format!("/users/{a}"));
        let fx = (then.0)(200, &format!(r#"{{"id":"{a}","username":"ay"}}"#));
        assert_eq!(fx, vec![Effect::Enqueue { account: None, event: "MESSAGE_UPDATE".into(), data: json!({"id": "1", "channel_id": "2", "mentions": [{"id": b, "username": "bee"}, {"id": a, "username": "ay"}]}) }]);
        assert!(p.on_rewrite(0, "MESSAGE_UPDATE", &msg, None, &Config::default()).later.is_empty(), "once per message");
        // A later message mentioning the same user uses the cache: no request.
        let msg2 = json!({"id": "3", "channel_id": "2", "content": format!("<@{a}>"), "mentions": []});
        let r = p.on_rewrite(0, "MESSAGE_CREATE", &msg2, None, &Config::default());
        assert!(matches!(&r.later[..], [Effect::Enqueue { .. }]), "{r:?}");
    }

    #[test]
    fn misses_are_cached() {
        let owned = ValidUser::default();
        let p: &dyn Plugin = &owned;
        let a = "111111111111111111";
        let r = p.on_rewrite(0, "MESSAGE_CREATE", &json!({"id": "1", "channel_id": "2", "content": format!("<@{a}>")}), None, &Config::default());
        let [Effect::Request { then, .. }] = &r.later[..] else { panic!() };
        assert!((then.0)(404, "").is_empty());
        let r = p.on_rewrite(0, "MESSAGE_CREATE", &json!({"id": "9", "channel_id": "2", "content": format!("<@{a}>")}), None, &Config::default());
        assert!(r.later.is_empty(), "known missing: nothing to do");
    }
}
