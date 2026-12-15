//! MessageLogger (port of Vencord's): deleted messages stay in the chat, marked as
//! deleted, and edited messages show what they said before.
//!
//! Only messages that arrived while Discord was open (MESSAGE_CREATE) can be kept:
//! the logger remembers the most recent ones and rewrites MESSAGE_DELETE and
//! MESSAGE_UPDATE before Discord sees them. Changes are local; nobody else sees them.
//!
//! The text Discord keeps is never changed: a delete becomes an update with the
//! message as it was (so Discord keeps it), and how the message is drawn goes
//! to Vinny's message-row hook as an `Effect::MessageLook`: red once deleted
//! (drawn), and its earlier versions (kept, not drawn yet: see the loader's
//! `message_row`).
//!
//! Settings follow Vencord's (same keys and defaults). Vencord's Ignore
//! Channels also matches a thread's parent channel; Vinny only matches the
//! channel the message is in.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin, Rewrite, RewriteVerdict};

const KEEP: usize = 5_000;

/// Discord's EPHEMERAL message flag ("Only you can see this").
const EPHEMERAL: u64 = 1 << 6;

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

/// The IDs in a comma-separated setting (spaces and new lines are allowed too).
fn listed(list: &str, id: Option<&str>) -> bool {
    let Some(id) = id.filter(|i| !i.is_empty()) else { return false };
    list.split(|c: char| c == ',' || c.is_whitespace()).any(|x| x == id)
}

/// Whether Vencord's settings say to leave this message alone (`edit`: for an edit, else a delete).
fn ignored(m: &Value, edit: bool, me: Option<u64>, cfg: &Config) -> bool {
    let author = m.get("author");
    let author_id = author.and_then(|a| s(a, "id"));
    let bot = author.and_then(|a| a.get("bot")).and_then(Value::as_bool) == Some(true);
    let mine = me.is_some() && author_id.and_then(|i| i.parse::<u64>().ok()) == me;
    let ephemeral = m.get("flags").and_then(Value::as_u64).is_some_and(|f| f & EPHEMERAL != 0);
    ephemeral
        || (bot && cfg.bool("ignoreBots"))
        || (mine && cfg.bool("ignoreSelf"))
        || listed(cfg.str("ignoreUsers"), author_id)
        || listed(cfg.str("ignoreChannels"), s(m, "channel_id"))
        || listed(cfg.str("ignoreGuilds"), s(m, "guild_id"))
        || !cfg.bool(if edit { "logEdits" } else { "logDeletes" })
}

#[derive(Default)]
pub struct MessageLogger { log: RefCell<Log> }

impl MessageLogger {
    /// The MESSAGE_UPDATE that keeps a deleted message on screen, and how to
    /// draw it, if it should stay.
    fn deleted(&self, id: &str, me: Option<u64>, cfg: &Config) -> Option<((String, Value), Effect)> {
        let mut log = self.log.borrow_mut();
        // A deleted message can't come back; drop it from the log either way.
        let logged = log.messages.remove(id)?;
        if ignored(&logged.json, false, me, cfg) { return None; }
        let mut json = logged.json;
        if !cfg.bool("logDeletedAttachments") { json["attachments"] = Value::Array(vec![]); }
        let edits = if cfg.bool("inlineEdits") { logged.history } else { vec![] };
        let look = Effect::MessageLook { id: id.parse().ok()?, deleted: true, edits };
        Some((("MESSAGE_UPDATE".into(), json), look))
    }
}

impl Plugin for MessageLogger {
    fn name(&self) -> &'static str { "MessageLogger" }
    fn description(&self) -> &'static str { "Temporarily logs deleted and edited messages." }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("messageLogger") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "logDeletes", title: "Log Deletes", description: "Whether to log deleted messages", kind: OptKind::Bool(true) },
            Opt { key: "logEdits", title: "Log Edits", description: "Whether to log edited messages", kind: OptKind::Bool(true) },
            Opt { key: "logDeletedAttachments", title: "Log Deleted Attachments", description: "Whether to log deleted attachments", kind: OptKind::Bool(true) },
            Opt { key: "inlineEdits", title: "Inline Edits", description: "Whether to display edit history as part of message content", kind: OptKind::Bool(true) },
            Opt { key: "ignoreBots", title: "Ignore Bots", description: "Whether to ignore messages by bots", kind: OptKind::Bool(true) },
            Opt { key: "ignoreSelf", title: "Ignore Self", description: "Whether to ignore messages by yourself", kind: OptKind::Bool(false) },
            Opt { key: "ignoreUsers", title: "Ignore Users", description: "Comma-separated list of user IDs to ignore", kind: OptKind::Multiline("") },
            Opt { key: "ignoreChannels", title: "Ignore Channels", description: "Comma-separated list of channel IDs to ignore", kind: OptKind::Multiline("") },
            Opt { key: "ignoreGuilds", title: "Ignore Guilds", description: "Comma-separated list of guild IDs to ignore", kind: OptKind::Multiline("") },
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
                // Ignore lists are checked on edit and delete, with the settings of that moment.
                let ephemeral = d.get("flags").and_then(Value::as_u64).is_some_and(|f| f & EPHEMERAL != 0);
                if let Some(id) = s(d, "id") { if !ephemeral { self.log.borrow_mut().remember(id.into(), d.clone()); } }
                Rewrite::keep()
            }
            "MESSAGE_UPDATE" => {
                let Some(id) = s(d, "id") else { return Rewrite::keep() };
                let mut log = self.log.borrow_mut();
                let Some(logged) = log.messages.get_mut(id) else { return Rewrite::keep() };
                let mut merged = logged.json.clone();
                if let (Some(m), Some(u)) = (merged.as_object_mut(), d.as_object()) { for (k, v) in u { m.insert(k.clone(), v.clone()); } }
                // Updates without content are embed loads etc.: merge, don't log.
                let Some(new) = s(d, "content").map(str::to_string) else { logged.json = merged; return Rewrite::keep() };
                let old = s(&logged.json, "content").unwrap_or("").to_string();
                if new != old && !old.is_empty() && !ignored(&merged, true, me, cfg) { logged.history.push(old); }
                logged.json = merged;
                if logged.history.is_empty() || !cfg.bool("inlineEdits") { return Rewrite::keep(); }
                let Ok(id) = id.parse() else { return Rewrite::keep() };
                Rewrite { later: vec![Effect::MessageLook { id, deleted: false, edits: logged.history.clone() }], ..Rewrite::default() }
            }
            "MESSAGE_DELETE" => match s(d, "id").and_then(|id| self.deleted(id, me, cfg)) {
                Some((update, look)) => Rewrite { verdict: RewriteVerdict::Drop, enqueue: vec![update], later: vec![look] },
                None => Rewrite::keep(),
            },
            "MESSAGE_DELETE_BULK" => {
                let ids: Vec<&str> = d.get("ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                let (updates, looks): (Vec<_>, Vec<_>) = ids.iter().filter_map(|id| self.deleted(id, me, cfg)).unzip();
                if updates.is_empty() { return Rewrite::keep(); }
                // Messages the logger never saw (or ignores) still get deleted normally.
                let rest: Vec<Value> = ids.iter().filter(|id| !updates.iter().any(|(_, j)| s(j, "id") == Some(**id))).map(|id| Value::String((*id).into())).collect();
                let mut r = if rest.is_empty() { Rewrite::drop() } else {
                    let mut d = d.clone();
                    d["ids"] = Value::Array(rest);
                    Rewrite::replace(d)
                };
                r.enqueue = updates;
                r.later = looks;
                r
            }
            _ => Rewrite::keep(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg() -> Config { Config::new(&MessageLogger::default().options(), None) }
    fn with(key: &str, v: Value) -> Config { let mut c = cfg(); c.set(key, v); c }
    fn msg(id: &str, author: &str, content: &str) -> Value { json!({"id": id, "channel_id": "2", "guild_id": "3", "author": {"id": author}, "content": content}) }
    fn create(p: &MessageLogger, m: Value) { p.on_rewrite(0, "MESSAGE_CREATE", &m, Some(9), &cfg()); }
    fn delete(p: &MessageLogger, id: &str, c: &Config) -> Rewrite { p.on_rewrite(0, "MESSAGE_DELETE", &json!({"id": id, "channel_id": "2"}), Some(9), c) }

    #[test]
    fn vencord_defaults() {
        let c = cfg();
        for k in ["logDeletes", "logEdits", "logDeletedAttachments", "inlineEdits", "ignoreBots"] { assert!(c.bool(k), "{k}"); }
        assert!(!c.bool("ignoreSelf"));
        assert_eq!(c.str("ignoreUsers"), "");
    }

    #[test]
    fn deletes_become_updates() {
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "hi"));
        let r = delete(&p, "1", &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Drop);
        assert_eq!(r.enqueue[0].0, "MESSAGE_UPDATE");
        assert_eq!(r.enqueue[0].1["content"], "hi", "the text Discord keeps is unchanged");
        assert_eq!(r.later, vec![Effect::MessageLook { id: 1, deleted: true, edits: vec![] }]);
        assert_eq!(delete(&p, "1", &cfg()), Rewrite::keep(), "only once");
        assert_eq!(delete(&p, "404", &cfg()), Rewrite::keep(), "never seen");
    }

    #[test]
    fn own_messages_are_kept_unless_ignore_self() {
        let p = MessageLogger::default();
        create(&p, msg("1", "9", "mine"));
        assert_eq!(delete(&p, "1", &cfg()).verdict, RewriteVerdict::Drop, "Ignore Self is off by default");
        create(&p, msg("2", "9", "mine"));
        assert_eq!(delete(&p, "2", &with("ignoreSelf", true.into())), Rewrite::keep());
    }

    #[test]
    fn ignores_bots_ephemeral_and_lists() {
        let p = MessageLogger::default();
        create(&p, json!({"id": "1", "channel_id": "2", "author": {"id": "5", "bot": true}, "content": "beep"}));
        assert_eq!(delete(&p, "1", &cfg()), Rewrite::keep(), "bots ignored by default");
        create(&p, json!({"id": "2", "channel_id": "2", "author": {"id": "5"}, "content": "x", "flags": 64}));
        assert_eq!(delete(&p, "2", &cfg()), Rewrite::keep(), "ephemeral");
        for (key, list) in [("ignoreUsers", "4, 5"), ("ignoreChannels", "7,2"), ("ignoreGuilds", "1\n3")] {
            create(&p, msg("3", "5", "x"));
            assert_eq!(delete(&p, "3", &with(key, list.into())), Rewrite::keep(), "{key}");
        }
        create(&p, msg("4", "55", "x"));
        assert_eq!(delete(&p, "4", &with("ignoreUsers", "5".into())).verdict, RewriteVerdict::Drop, "whole IDs only");
        create(&p, msg("5", "5", "x"));
        assert_eq!(delete(&p, "5", &with("logDeletes", false.into())), Rewrite::keep(), "Log Deletes off");
    }

    #[test]
    fn deleted_attachments_follow_the_setting() {
        let p = MessageLogger::default();
        let mut m = msg("1", "5", "");
        m["attachments"] = json!([{"id": "8", "filename": "a.png"}]);
        create(&p, m.clone());
        assert_eq!(delete(&p, "1", &cfg()).enqueue[0].1["attachments"][0]["id"], "8");
        create(&p, m);
        assert_eq!(delete(&p, "1", &with("logDeletedAttachments", false.into())).enqueue[0].1["attachments"], json!([]));
    }

    #[test]
    fn edits_keep_history() {
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "helo"));
        let upd = |d: Value, c: &Config| p.on_rewrite(0, "MESSAGE_UPDATE", &d, Some(9), c);
        assert_eq!(upd(json!({"id": "1", "embeds": []}), &cfg()), Rewrite::keep(), "embed-only update");
        let r = upd(json!({"id": "1", "content": "hello"}), &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Keep, "Discord gets the edit as it is");
        assert_eq!(r.later, vec![Effect::MessageLook { id: 1, deleted: false, edits: vec!["helo".into()] }]);
        let r = upd(json!({"id": "1", "content": "hello!"}), &cfg());
        assert_eq!(r.later, vec![Effect::MessageLook { id: 1, deleted: false, edits: vec!["helo".into(), "hello".into()] }]);
        assert_eq!(upd(json!({"id": "1", "content": "hello?"}), &with("inlineEdits", false.into())), Rewrite::keep(), "Inline Edits off");
        let r = delete(&p, "1", &cfg());
        assert_eq!(r.enqueue[0].1["content"], "hello?");
        assert_eq!(r.later, vec![Effect::MessageLook { id: 1, deleted: true, edits: vec!["helo".into(), "hello".into(), "hello!".into()] }]);
        assert_eq!(r.enqueue[0].1["embeds"], json!([]), "merged updates are kept");
    }

    #[test]
    fn log_edits_off_records_nothing() {
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "a"));
        let off = with("logEdits", false.into());
        assert_eq!(p.on_rewrite(0, "MESSAGE_UPDATE", &json!({"id": "1", "content": "b"}), Some(9), &off), Rewrite::keep());
        assert_eq!(delete(&p, "1", &cfg()).later, vec![Effect::MessageLook { id: 1, deleted: true, edits: vec![] }]);
    }

    #[test]
    fn bulk_deletes_keep_what_was_seen() {
        let p = MessageLogger::default();
        create(&p, msg("2", "5", "a"));
        let r = p.on_rewrite(0, "MESSAGE_DELETE_BULK", &json!({"ids": ["2", "3"], "channel_id": "2"}), Some(9), &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Replace(json!({"ids": ["3"], "channel_id": "2"})));
        assert_eq!(r.enqueue.len(), 1);
        assert_eq!(r.later.len(), 1);
    }
}
