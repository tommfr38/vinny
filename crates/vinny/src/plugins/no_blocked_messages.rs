//! NoBlockedMessages (port of Vencord's): new messages from people you've blocked
//! never reach the chat (instead of "1 blocked message").
//! Messages already in history come from REST, which this doesn't rewrite yet.

use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, Rewrite};

const BLOCKED: u64 = 2;

fn id(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

#[derive(Default)]
pub struct NoBlockedMessages { blocked: RefCell<HashSet<u64>> }

impl Plugin for NoBlockedMessages {
    fn name(&self) -> &'static str { "NoBlockedMessages" }
    fn description(&self) -> &'static str { "Hides new messages from blocked users completely" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("noBlockedMessages") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "replies", title: "Also hide replies to blocked users", description: "", kind: OptKind::Bool(false) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["READY", "RELATIONSHIP_ADD", "RELATIONSHIP_REMOVE", "MESSAGE_CREATE"].iter().enumerate() { ctx.rewrite(i as u16, e)?; }
        Ok(())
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
                let author = id(d.get("author").and_then(|a| a.get("id")));
                let replied = id(d.get("referenced_message").and_then(|m| m.get("author")).and_then(|a| a.get("id")));
                if author.is_some_and(|a| blocked.contains(&a)) || (cfg.bool("replies") && replied.is_some_and(|a| blocked.contains(&a))) {
                    return Rewrite::drop();
                }
            }
            _ => {}
        }
        Rewrite::keep()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn drops_blocked_authors() {
        let p = NoBlockedMessages::default();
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
    }
}
