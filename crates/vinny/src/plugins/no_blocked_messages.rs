//! NoBlockedMessages (port of Vencord's): messages from people you've blocked
//! never reach the chat (instead of "1 blocked message"): new ones from the
//! gateway, and older ones when history loads.

use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, Rewrite, Route};

const BLOCKED: u64 = 2;

fn id(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

#[derive(Default)]
pub struct NoBlockedMessages { blocked: RefCell<HashSet<u64>> }

impl NoBlockedMessages {
    fn hidden(&self, m: &Value, cfg: &Config) -> bool {
        let blocked = self.blocked.borrow();
        let author = id(m.get("author").and_then(|a| a.get("id")));
        let replied = id(m.get("referenced_message").and_then(|r| r.get("author")).and_then(|a| a.get("id")));
        author.is_some_and(|a| blocked.contains(&a)) || (cfg.bool("replies") && replied.is_some_and(|a| blocked.contains(&a)))
    }
}

impl Plugin for NoBlockedMessages {
    fn name(&self) -> &'static str { "NoBlockedMessages" }
    fn description(&self) -> &'static str { "Hides messages from blocked users completely" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("noBlockedMessages") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "replies", title: "Also hide replies to blocked users", description: "", kind: OptKind::Bool(false) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["READY", "RELATIONSHIP_ADD", "RELATIONSHIP_REMOVE", "MESSAGE_CREATE"].iter().enumerate() { ctx.rewrite(i as u16, e)?; }
        // Only for WhoReacted's pictures, as Vencord's asks this plugin. Messages are hidden without it too.
        let _ = ctx.leave_out_blocked();
        ctx.intercept_responses(10, Route::ChannelMessages)
    }
    fn on_response(&self, _: u16, route: Route, status: u16, body: &Value, cfg: &Config) -> Option<Value> {
        if route != Route::ChannelMessages || status != 200 { return None; }
        let list = body.as_array()?;
        let kept: Vec<Value> = list.iter().filter(|m| !self.hidden(m, cfg)).cloned().collect();
        (kept.len() != list.len()).then_some(Value::Array(kept))
    }
    fn stop(&mut self) { self.blocked.borrow_mut().clear(); }
    fn on_rewrite(&self, _: u16, event: &str, d: &Value, _: Option<u64>, cfg: &Config) -> Rewrite {
        let mut blocked = self.blocked.borrow_mut();
        match event {
            "READY" => {
                blocked.clear();
                for r in d.get("relationships").and_then(Value::as_array).into_iter().flatten() {
                    if r.get("type").and_then(Value::as_u64) == Some(BLOCKED) { if let Some(i) = id(r.get("id")) { blocked.insert(i); } }
                }
            }
            "RELATIONSHIP_ADD" if d.get("type").and_then(Value::as_u64) == Some(BLOCKED) => { if let Some(i) = id(d.get("id")) { blocked.insert(i); } }
            "RELATIONSHIP_REMOVE" => { if let Some(i) = id(d.get("id")) { blocked.remove(&i); } }
            "MESSAGE_CREATE" => {
                drop(blocked);
                if self.hidden(d, cfg) { return Rewrite::drop(); }
            }
            _ => {}
        }
        Rewrite::keep()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};
    use serde_json::json;

    #[test]
    fn blocked_people_stay_out_of_pictures_only_while_it_is_on() {
        let mut host = FakeHost::default();
        let mut rt = Runtime::new(vec![Box::new(NoBlockedMessages::default())]);
        assert!(host.leave_out_blocked.is_empty());
        rt.set_enabled(&mut host, "NoBlockedMessages", true);
        assert_eq!(host.leave_out_blocked.len(), 1);
        rt.set_enabled(&mut host, "NoBlockedMessages", false);
        assert!(host.leave_out_blocked.is_empty());
    }

    #[test]
    fn drops_blocked_authors() {
        let owned = NoBlockedMessages::default();
        // Through the trait, like the runtime calls it.
        let p: &dyn Plugin = &owned;
        let mut cfg = Config::new(&p.options(), None);
        p.on_rewrite(0, "READY", &json!({"relationships": [{"id": "5", "type": 2}, {"id": "6", "type": 1}]}), None, &cfg);
        let msg = |a: &str| json!({"author": {"id": a}, "content": "x"});
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &msg("5"), None, &cfg), Rewrite::drop());
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &msg("6"), None, &cfg), Rewrite::keep());
        p.on_rewrite(0, "RELATIONSHIP_ADD", &json!({"id": "6", "type": 2}), None, &cfg);
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &msg("6"), None, &cfg), Rewrite::drop());
        p.on_rewrite(0, "RELATIONSHIP_REMOVE", &json!({"id": "5", "type": 2}), None, &cfg);
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &msg("5"), None, &cfg), Rewrite::keep(), "unblocked");
        let reply = json!({"author": {"id": "1"}, "referenced_message": {"author": {"id": "6"}}});
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &reply, None, &cfg), Rewrite::keep());
        cfg.set("replies", json!(true));
        assert_eq!(p.on_rewrite(0, "MESSAGE_CREATE", &reply, None, &cfg), Rewrite::drop());
        let history = json!([msg("6"), msg("1"), msg("5")]);
        assert_eq!(p.on_response(0, Route::ChannelMessages, 200, &history, &cfg), Some(json!([msg("1"), msg("5")])));
        assert_eq!(p.on_response(0, Route::ChannelMessages, 200, &json!([msg("1")]), &cfg), None, "nothing hidden");
    }
}
