//! MessageLogger (port of Vencord's): deleted messages stay in the chat, marked as
//! deleted, and edited messages show what they said before.
//!
//! Only messages that arrived while Discord was open (MESSAGE_CREATE) can be kept:
//! the logger remembers the most recent ones and rewrites MESSAGE_DELETE and
//! MESSAGE_UPDATE before Discord sees them. Changes are local; nobody else sees them.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, Rewrite};

const KEEP: usize = 5_000;

struct Logged {
    /// The message as last seen (with the real, current content).
    json: Value,
    /// Earlier versions of the content, oldest first.
    history: Vec<String>,
}

#[derive(Default)]
struct Log { messages: HashMap<String, Logged>, order: VecDeque<String> }

impl Log {
    fn remember(&mut self, id: String, json: Value) {
        if !self.messages.contains_key(&id) {
            self.order.push_back(id.clone());
            while self.order.len() > KEEP {
                if let Some(old) = self.order.pop_front() { self.messages.remove(&old); }
            }
        }
        self.messages.insert(id, Logged { json, history: vec![] });
    }
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> { v.get(k).and_then(Value::as_str) }

/// The content Discord shows: current text, then earlier versions, then a deleted marker.
pub fn shown(current: &str, history: &[String], deleted: bool) -> String {
    let mut out = current.to_string();
    for old in history.iter().rev() {
        out.push_str(&format!("\n-# ✏️ was: {}", old.replace('\n', " ")));
    }
    if deleted { out.push_str("\n-# 🗑️ deleted"); }
    out
}

#[derive(Default)]
pub struct MessageLogger { log: RefCell<Log> }

impl MessageLogger {
    fn ignored(&self, m: &Value, me: Option<u64>, cfg: &Config) -> bool {
        let author = m.get("author");
        let bot = author.and_then(|a| a.get("bot")).and_then(Value::as_bool) == Some(true);
        let mine = author.and_then(|a| s(a, "id")).and_then(|i| i.parse::<u64>().ok()) == me && me.is_some();
        (bot && cfg.bool("ignoreBots")) || (mine && cfg.bool("ignoreSelf"))
    }

    fn deleted(&self, id: &str, cfg: &Config) -> Option<(String, Value)> {
        if !cfg.bool("deletes") { return None; }
        let mut log = self.log.borrow_mut();
        let logged = log.messages.get_mut(id)?;
        let mut json = logged.json.clone();
        let current = s(&json, "content").unwrap_or("").to_string();
        json["content"] = Value::String(shown(&current, &logged.history, true));
        // A deleted message can't be edited again; drop it from the log once shown.
        log.messages.remove(id);
        Some(("MESSAGE_UPDATE".into(), json))
    }
}

impl Plugin for MessageLogger {
    fn name(&self) -> &'static str { "MessageLogger" }
    fn description(&self) -> &'static str { "Keeps deleted messages visible and shows what edited messages said before" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("messageLogger") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "deletes", title: "Keep deleted messages", description: "", kind: OptKind::Bool(true) },
            Opt { key: "edits", title: "Show edit history", description: "", kind: OptKind::Bool(true) },
            Opt { key: "ignoreBots", title: "Ignore bots", description: "", kind: OptKind::Bool(false) },
            Opt { key: "ignoreSelf", title: "Ignore your own messages", description: "", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE", "MESSAGE_DELETE_BULK"].iter().enumerate() { ctx.rewrite(i as u16, e)?; }
        Ok(())
    }
    fn stop(&mut self) { *self.log.borrow_mut() = Log::default(); }
    fn on_rewrite(&self, _: u16, event: &str, d: &Value, me: Option<u64>, cfg: &Config) -> Rewrite {
        match event {
            "MESSAGE_CREATE" => {
                if let Some(id) = s(d, "id") { if !self.ignored(d, me, cfg) { self.log.borrow_mut().remember(id.into(), d.clone()); } }
                Rewrite::keep()
            }
            "MESSAGE_UPDATE" => {
                let Some(id) = s(d, "id") else { return Rewrite::keep() };
                let mut log = self.log.borrow_mut();
                let Some(logged) = log.messages.get_mut(id) else { return Rewrite::keep() };
                // Updates without content are embed loads etc.: merge, don't log.
                let Some(new) = s(d, "content").map(str::to_string) else { return Rewrite::keep() };
                let old = s(&logged.json, "content").unwrap_or("").to_string();
                if new != old && cfg.bool("edits") && !old.is_empty() { logged.history.push(old); }
                let mut merged = logged.json.clone();
                if let (Some(m), Some(u)) = (merged.as_object_mut(), d.as_object()) { for (k, v) in u { m.insert(k.clone(), v.clone()); } }
                logged.json = merged;
                if logged.history.is_empty() { return Rewrite::keep(); }
                let mut out = d.clone();
                out["content"] = Value::String(shown(&new, &logged.history, false));
                Rewrite::replace(out)
            }
            "MESSAGE_DELETE" => match s(d, "id").and_then(|id| self.deleted(id, cfg)) {
                Some(update) => Rewrite { verdict: crate::core::RewriteVerdict::Drop, enqueue: vec![update], ..Rewrite::default() },
                None => Rewrite::keep(),
            },
            "MESSAGE_DELETE_BULK" => {
                let ids: Vec<&str> = d.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                let updates: Vec<_> = ids.iter().filter_map(|id| self.deleted(id, cfg)).collect();
                if updates.is_empty() { return Rewrite::keep(); }
                // Messages the logger never saw still get deleted normally.
                let rest: Vec<Value> = ids.iter().filter(|id| !updates.iter().any(|(_, j)| s(j, "id") == Some(**id))).map(|id| Value::String((*id).into())).collect();
                let mut r = if rest.is_empty() { Rewrite::drop() } else {
                    let mut d = d.clone();
                    d["ids"] = Value::Array(rest);
                    Rewrite::replace(d)
                };
                r.enqueue = updates;
                r
            }
            _ => Rewrite::keep(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::RewriteVerdict;
    use serde_json::json;

    fn cfg() -> Config { Config::new(&MessageLogger::default().options(), None) }
    fn msg(id: &str, author: &str, content: &str) -> Value { json!({"id": id, "channel_id": "2", "author": {"id": author}, "content": content}) }

    #[test]
    fn deletes_become_updates() {
        let p = MessageLogger::default();
        p.on_rewrite(0, "MESSAGE_CREATE", &msg("1", "5", "hi"), Some(9), &cfg());
        let r = p.on_rewrite(0, "MESSAGE_DELETE", &json!({"id": "1", "channel_id": "2"}), Some(9), &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Drop);
        assert_eq!(r.enqueue[0].0, "MESSAGE_UPDATE");
        assert_eq!(r.enqueue[0].1["content"], "hi\n-# 🗑️ deleted");
        assert_eq!(p.on_rewrite(0, "MESSAGE_DELETE", &json!({"id": "1"}), Some(9), &cfg()), Rewrite::keep(), "only once");
        assert_eq!(p.on_rewrite(0, "MESSAGE_DELETE", &json!({"id": "404"}), Some(9), &cfg()), Rewrite::keep(), "never seen");
    }

    #[test]
    fn edits_keep_history() {
        let p = MessageLogger::default();
        p.on_rewrite(0, "MESSAGE_CREATE", &msg("1", "5", "helo"), None, &cfg());
        assert_eq!(p.on_rewrite(0, "MESSAGE_UPDATE", &json!({"id": "1", "embeds": []}), None, &cfg()), Rewrite::keep(), "embed-only update");
        let r = p.on_rewrite(0, "MESSAGE_UPDATE", &json!({"id": "1", "content": "hello"}), None, &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Replace(json!({"id": "1", "content": "hello\n-# ✏️ was: helo"})));
        let r = p.on_rewrite(0, "MESSAGE_UPDATE", &json!({"id": "1", "content": "hello!"}), None, &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Replace(json!({"id": "1", "content": "hello!\n-# ✏️ was: hello\n-# ✏️ was: helo"})));
        let r = p.on_rewrite(0, "MESSAGE_DELETE", &json!({"id": "1"}), None, &cfg());
        assert_eq!(r.enqueue[0].1["content"], "hello!\n-# ✏️ was: hello\n-# ✏️ was: helo\n-# 🗑️ deleted");
    }

    #[test]
    fn ignores_self_and_bulk() {
        let p = MessageLogger::default();
        p.on_rewrite(0, "MESSAGE_CREATE", &msg("1", "9", "mine"), Some(9), &cfg());
        assert_eq!(p.on_rewrite(0, "MESSAGE_DELETE", &json!({"id": "1"}), Some(9), &cfg()), Rewrite::keep(), "own message");
        p.on_rewrite(0, "MESSAGE_CREATE", &msg("2", "5", "a"), Some(9), &cfg());
        let r = p.on_rewrite(0, "MESSAGE_DELETE_BULK", &json!({"ids": ["2", "3"], "channel_id": "2"}), Some(9), &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Replace(json!({"ids": ["3"], "channel_id": "2"})));
        assert_eq!(r.enqueue.len(), 1);
    }
}
