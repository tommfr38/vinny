//! MessageLogger (port of Vencord's): deleted messages stay in the chat, marked as
//! deleted, and edited messages show what they said before.
//!
//! As Vencord, it keeps any message Discord has loaded: right before an edit or
//! a delete the loader hands it Discord's own copy of the message ([`CACHED`]).
//! It also remembers the most recent messages that arrived (MESSAGE_CREATE),
//! which is all it has on a Discord build where the loader can't ask. It
//! rewrites MESSAGE_DELETE and MESSAGE_UPDATE before Discord sees them.
//! Changes are local; nobody else sees them.
//!
//! The text Discord keeps is never changed: a delete becomes an update with the
//! message as it was (so Discord keeps it; for a message you delete in Vinny
//! the loader also stops Discord dropping it itself), and how the message is drawn
//! goes to Vinny's message-row hook as an `Effect::MessageLook`: red once
//! deleted, with its earlier versions above the text (see the loader's
//! `message_row`).
//!
//! Settings follow Vencord's (same keys and defaults). Ignore Channels also
//! matches the channel's parent (a thread's channel, a channel's category), as
//! Vencord's does; the parent is known from [`CACHED`] only.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, HoverIcon, MenuIcon, MenuKind, MenuStyle, MenuSubject, Opt, OptKind, Plugin, Rewrite, RewriteVerdict, QUICK_REACTIONS};

const KEEP: usize = 5_000;

/// Vinny's own event, never Discord's: what Discord has of the messages the
/// next event is about, before that event is applied. `{"guild_id"?,
/// "parent_id"?, "messages": [message, ...]}`; the ids are the channel's
/// server and parent. The loader (`cached_messages.rs`) only asks Discord
/// while a running plugin registers for it with `Ctx::rewrite`.
pub const CACHED: &str = "VINNY_CACHED_MESSAGES";

/// Discord's EPHEMERAL message flag ("Only you can see this").
const EPHEMERAL: u64 = 1 << 6;

struct Logged {
    /// The message as last seen (with the real, current content).
    json: Value,
    /// Earlier versions of the content, oldest first.
    history: Vec<String>,
    /// Ids of its attachments marked deleted: ones an edit took away and the
    /// logger kept (Vencord's `attachment.deleted`, `logDeletedAttachments`).
    /// Their data stays in `json["attachments"]`, where Discord has it too.
    gone: Vec<u64>,
    /// Its channel's parent, once Discord was asked.
    parent: Option<String>,
    /// Discord's copy, if it was edited later than `json`: an edit the log
    /// missed (made while Discord was offline, then loaded).
    newer: Option<Value>,
}

impl Logged {
    fn new(json: Value) -> Logged { Logged { json, history: vec![], gone: vec![], parent: None, newer: None } }

    /// Takes Discord's later copy as the message, unless its text is the one an
    /// update is bringing just now (`coming`): then the log's is the earlier one.
    fn catch_up(&mut self, coming: Option<&str>) {
        let Some(m) = self.newer.take() else { return };
        if coming.is_some() && s(&m, "content") == coming { return; }
        self.json = m;
        let has: Vec<u64> = attachments(&self.json).iter().filter_map(attachment_id).collect();
        self.gone.retain(|id| has.contains(id));
    }
}

const MESSAGE_STYLE: MenuStyle = MenuStyle { danger: true, icon: Some(MenuIcon::Clock), after: None };
const CHANNEL_STYLE: MenuStyle = MenuStyle { danger: true, icon: None, after: None };
const TOGGLE_STYLE: MenuStyle = MenuStyle { danger: false, icon: Some(MenuIcon::Eye), after: None };

/// Discord's items Vencord takes off a deleted message's menu: its `buttonsToRemove`
/// (Phoenix uses the same ids), and what its "Remove the first section if message
/// is deleted" patch empties, read as the reactions section (the quick-reaction
/// row and Add Reaction): a reading of its regex, the web menu wasn't checked.
const OFF_DELETED: [&str; 12] = [QUICK_REACTIONS, "add-reaction", "edit", "reply", "forward", "thread", "pin", "delete", "mark-unread", "apps", "bookmark", "reminder"];

/// What a menu item clears.
#[derive(Clone, Copy)]
enum Scope { Message(u64), Channel(u64), Guild(u64), All }

impl Scope {
    /// The scope an item with `tag` clears for `t`; none if the target doesn't say
    /// (a user menu without its DM channel has nothing to match).
    fn of(tag: u16, t: &MenuSubject) -> Option<Scope> {
        match tag {
            TAG_MESSAGE | TAG_TOGGLE | TAG_HOVER_CLEAR => t.message_id.map(Scope::Message),
            TAG_CHANNEL | TAG_USER | TAG_GROUP_DM => t.channel_id.map(Scope::Channel),
            TAG_GUILD => t.guild_id.map(Scope::Guild),
            _ => None,
        }
    }
    fn has(self, id: u64, a: &Altered) -> bool {
        match self {
            Scope::Message(m) => id == m,
            Scope::Channel(c) => a.channel == c,
            Scope::Guild(g) => a.guild == Some(g),
            Scope::All => true,
        }
    }
}

/// A message the logger altered (kept after a delete, or with edit history).
/// For a kept delete: the earlier versions it is drawn with, and whether
/// "Toggle Deleted Highlight" turned its red off (it stays deleted either way).
#[derive(Clone)]
/// `gone`: its attachments marked deleted (all of them for a kept delete).
/// `gone_at`: where they are in its attachment list.
struct Altered { channel: u64, guild: Option<u64>, deleted: bool, edits: Vec<String>, plain: bool, gone: Vec<u64>, gone_at: Vec<u32> }

#[derive(Default)]
struct Log {
    messages: HashMap<String, Logged>,
    order: VecDeque<String>,
    /// Altered messages by id, for the menu's clears (the log forgets a message once deleted).
    altered: HashMap<u64, Altered>,
    altered_order: VecDeque<u64>,
}

impl Log {
    fn remember(&mut self, id: String, json: Value) {
        // A create for a message already logged (a resumed gateway replays
        // events) is the message as first sent: what was logged since, its
        // edits and latest text, stays.
        if self.messages.contains_key(&id) { return; }
        // One logged before and deleted since may still have its place in line.
        self.order.push_back(id.clone());
        while self.order.len() > KEEP {
            if let Some(old) = self.order.pop_front() { self.messages.remove(&old); }
        }
        self.messages.insert(id, Logged::new(json));
    }

    /// Discord's own copy of a message, right before an edit or delete of it.
    /// One the log has keeps what was logged (its history, and the text before
    /// your own edit, which Discord shows before the server answers), unless
    /// Discord's was edited later.
    fn cached(&mut self, id: &str, json: Value, parent: Option<&str>) {
        self.remember(id.into(), json.clone());
        let Some(l) = self.messages.get_mut(id) else { return };
        l.parent = parent.map(str::to_string);
        l.newer = (edited(&json) > edited(&l.json)).then_some(json);
    }

    fn alter(&mut self, id: u64, json: &Value, deleted: bool, edits: Vec<String>, gone: Vec<u64>) {
        let Some(channel) = s(json, "channel_id").and_then(|c| c.parse().ok()) else { return };
        let guild = s(json, "guild_id").and_then(|g| g.parse().ok());
        let gone_at = places(json, &gone);
        if self.altered.insert(id, Altered { channel, guild, deleted, edits, plain: false, gone, gone_at }).is_none() {
            self.altered_order.push_back(id);
            while self.altered_order.len() > KEEP {
                if let Some(old) = self.altered_order.pop_front() { self.altered.remove(&old); }
            }
        }
    }

    /// Forgets the altered messages `pick` selects and returns what resets them
    /// for `account` (whose log this is): kept deletes are dropped from
    /// Discord, edited ones lose their history and (Vencord's
    /// `attachments.filter(a => !a.deleted)`) the attachments kept as deleted:
    /// Discord is handed the message again without them.
    fn clear(&mut self, account: Option<u64>, scope: Scope) -> Vec<Effect> {
        let mut ids: Vec<u64> = self.altered.iter().filter(|(id, a)| scope.has(**id, a)).map(|(id, _)| *id).collect();
        ids.sort_unstable();
        let mut fx = Vec::new();
        for id in ids {
            let Some(a) = self.altered.remove(&id) else { continue };
            self.altered_order.retain(|x| *x != id);
            if a.deleted { fx.push(Effect::DropMessage { account, channel_id: a.channel, message_id: id }); }
            else if let Some(l) = self.messages.get_mut(&id.to_string()) {
                l.history.clear();
                if !a.gone.is_empty() {
                    let kept: Vec<Value> = attachments(&l.json).into_iter().filter(|x| !attachment_id(x).is_some_and(|i| a.gone.contains(&i))).collect();
                    l.json["attachments"] = Value::Array(kept);
                    l.gone.clear();
                    fx.push(Effect::Enqueue { account, event: "MESSAGE_UPDATE".into(), data: l.json.clone() });
                }
            }
            fx.push(Effect::MessageLook { account, id, deleted: false, plain: false, edits: vec![], gone: vec![], gone_at: vec![] });
        }
        fx
    }
}

/// When a message was last edited, to the millisecond, in a form that sorts by
/// time (Discord and its JSON writer give UTC, with more or fewer decimals).
fn edited(m: &Value) -> Option<String> {
    let t = s(m, "edited_timestamp")?;
    let (second, rest) = t.split_at_checked(19)?;
    let decimals: String = rest.strip_prefix('.').unwrap_or("").chars().take_while(char::is_ascii_digit).take(3).collect();
    Some(format!("{second}.{decimals:0<3}"))
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> { v.get(k).and_then(Value::as_str) }

/// Where the attachments `gone` are in a message's list (the list Discord is given).
fn places(m: &Value, gone: &[u64]) -> Vec<u32> {
    attachments(m).iter().enumerate().filter(|(_, a)| attachment_id(a).is_some_and(|i| gone.contains(&i))).map(|(n, _)| n as u32).collect()
}

/// A message's attachments (none if it has no list).
fn attachments(m: &Value) -> Vec<Value> { m.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default() }

/// An attachment's id (Discord sends ids as strings).
fn attachment_id(a: &Value) -> Option<u64> { s(a, "id").and_then(|i| i.parse().ok()) }

/// Vencord's `handleUpdateAttachments`: `old` is the message as logged, `new`
/// what the update says. The old attachments in their order, each replaced by
/// the new one with the same id or, if the update dropped it, kept (marked
/// deleted), then the new ones the message didn't have. An update with no
/// attachments keeps every old one, deleted. Returns the list and the ids of
/// the kept ones.
fn keep_removed(old: &[Value], new: &[Value]) -> (Vec<Value>, Vec<u64>) {
    let same = |a: &Value, b: &Value| s(a, "id") == s(b, "id");
    let mut list = Vec::new();
    let mut gone = Vec::new();
    for o in old {
        match new.iter().find(|n| same(n, o)) {
            Some(n) => list.push(n.clone()),
            None => { list.push(o.clone()); gone.extend(attachment_id(o)); }
        }
    }
    list.extend(new.iter().filter(|n| !old.iter().any(|o| same(o, n))).cloned());
    (list, gone)
}

/// The kept attachments of `list` after an update: the ones it just took away
/// (`newly`) and the ones taken away before (`before`) that are still in the
/// list, in the list's order. The same update can come twice (the gateway's
/// echo and Discord's own answer to Remove Attachment), and Discord can give
/// back a copy of the message that already holds the kept ones (the rollback
/// of a refused edit): neither clears a mark.
fn still_gone(list: &[Value], before: &[u64], newly: &[u64]) -> Vec<u64> {
    list.iter().filter_map(attachment_id).filter(|id| newly.contains(id) || before.contains(id)).collect()
}

/// The IDs in a comma-separated setting (spaces and new lines are allowed too).
fn listed(list: &str, id: Option<&str>) -> bool {
    let Some(id) = id.filter(|i| !i.is_empty()) else { return false };
    list.split(|c: char| c == ',' || c.is_whitespace()).any(|x| x == id)
}

/// Whether Vencord's settings say to leave this message alone (`edit`: for an edit, else a delete).
/// Whether `me` wrote this message.
fn mine(m: &Value, me: Option<u64>) -> bool {
    me.is_some() && m.get("author").and_then(|a| s(a, "id")).and_then(|i| i.parse::<u64>().ok()) == me
}

/// `parent`: the parent of the message's channel, if known.
fn ignored(m: &Value, parent: Option<&str>, edit: bool, me: Option<u64>, cfg: &Config) -> bool {
    let author = m.get("author");
    let author_id = author.and_then(|a| s(a, "id"));
    let bot = author.and_then(|a| a.get("bot")).and_then(Value::as_bool) == Some(true);
    let mine = mine(m, me);
    let ephemeral = m.get("flags").and_then(Value::as_u64).is_some_and(|f| f & EPHEMERAL != 0);
    ephemeral
        || (bot && cfg.bool("ignoreBots"))
        || (mine && cfg.bool("ignoreSelf"))
        || listed(cfg.str("ignoreUsers"), author_id)
        || listed(cfg.str("ignoreChannels"), s(m, "channel_id"))
        || listed(cfg.str("ignoreChannels"), parent)
        || listed(cfg.str("ignoreGuilds"), s(m, "guild_id"))
        || !cfg.bool(if edit { "logEdits" } else { "logDeletes" })
}

/// A log for each signed-in account, by the `me` its events come with. Each
/// account's client gets its own copy of every event in a chat they share, and
/// Ignore Self is decided for each account, as Vencord would in each one's own
/// client: one account's edit is history for the other, never for itself.
#[derive(Default)]
pub struct MessageLogger { logs: RefCell<HashMap<Option<u64>, Log>> }

const TAG_MESSAGE: u16 = 10;
const TAG_CHANNEL: u16 = 11;
const TAG_USER: u16 = 12;
const TAG_GROUP_DM: u16 = 13;
const TAG_GUILD: u16 = 14;
const TAG_TOGGLE: u16 = 15;
/// The hover toolbar's "Clear history" (Vencord's `messagePopoverButton`).
const TAG_HOVER_CLEAR: u16 = 16;

impl MessageLogger {
    /// `account`'s log, made when first needed.
    fn log(&self, account: Option<u64>) -> std::cell::RefMut<'_, Log> {
        std::cell::RefMut::map(self.logs.borrow_mut(), |l| l.entry(account).or_default())
    }

    /// Whether `account`'s log has `id` altered, and how.
    fn altered(&self, account: Option<u64>, id: u64) -> Option<Altered> {
        self.logs.borrow().get(&account).and_then(|l| l.altered.get(&id).cloned())
    }

    /// The message a message menu is on, if the logger kept it after a delete
    /// (for the account whose window the menu is in).
    fn kept_delete(&self, t: &MenuSubject) -> Option<u64> {
        if t.kind != MenuKind::Message { return None; }
        let id = t.message_id?;
        self.altered(t.me, id).is_some_and(|a| a.deleted).then_some(id)
    }

    /// The MESSAGE_UPDATE that keeps a deleted message on screen, and how to
    /// draw it, if it should stay.
    fn deleted(&self, id: &str, me: Option<u64>, cfg: &Config) -> Option<((String, Value), Effect)> {
        let mut log = self.log(me);
        // A deleted message can't come back; drop it from the log either way.
        let mut logged = log.messages.remove(id)?;
        logged.catch_up(None);
        if ignored(&logged.json, logged.parent.as_deref(), false, me, cfg) { return None; }
        let json = logged.json;
        let n: u64 = id.parse().ok()?;
        // Deleted again (a resumed gateway replays events): Discord still has
        // it, so it stays as it is drawn.
        let before = log.altered.get(&n).filter(|a| a.deleted).cloned();
        let plain = before.as_ref().is_some_and(|a| a.plain);
        let edits = match before {
            Some(a) => a.edits,
            None if cfg.bool("inlineEdits") => logged.history,
            None => vec![],
        };
        // Vencord's MESSAGE_DELETE handler marks every attachment deleted,
        // whatever `logDeletedAttachments` says (that setting is for edits).
        let gone: Vec<u64> = attachments(&json).iter().filter_map(attachment_id).collect();
        log.alter(n, &json, true, edits.clone(), gone.clone());
        if let Some(a) = log.altered.get_mut(&n) { a.plain = plain; }
        let gone_at = places(&json, &gone);
        let look = Effect::MessageLook { account: me, id: n, deleted: true, plain, edits, gone, gone_at };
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
        for (i, e) in ["MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE", "MESSAGE_DELETE_BULK", CACHED].iter().enumerate() { ctx.rewrite(i as u16, e)?; }
        // Vencord: "Toggle Deleted Highlight" (eye icon) on deleted messages, then
        // "Clear Message History" on messages with history, "Clear Message Log"
        // on channels, DMs and group DMs holding any. Vencord has no server item; this is Vinny's.
        // The clears are red ("danger"); the message one has Vencord's history icon, Discord's nearest is its clock.
        ctx.menu_item(TAG_TOGGLE, MenuKind::Message, "Toggle Deleted Highlight", TOGGLE_STYLE)?;
        // Vencord's hover-toolbar button, on every message with history; on a
        // deleted one it is the only button left (its messageLogger.css).
        ctx.hover_button(TAG_HOVER_CLEAR, "Clear history", HoverIcon::History)?;
        ctx.menu_item(TAG_MESSAGE, MenuKind::Message, "Clear Message History", MESSAGE_STYLE)?;
        for (t, k) in [(TAG_CHANNEL, MenuKind::Channel), (TAG_USER, MenuKind::User), (TAG_GROUP_DM, MenuKind::GroupDm), (TAG_GUILD, MenuKind::Guild)] {
            ctx.menu_item(t, k, "Clear Message Log", CHANNEL_STYLE)?;
        }
        Ok(())
    }
    fn menu_item_visible(&self, tag: u16, t: &MenuSubject, _: &Config) -> bool {
        if tag == TAG_TOGGLE { return self.kept_delete(t).is_some(); }
        let logs = self.logs.borrow();
        let Some(log) = logs.get(&t.me) else { return false };
        Scope::of(tag, t).is_some_and(|sc| log.altered.iter().any(|(id, a)| sc.has(*id, a)))
    }
    /// The clears: a kept delete is dropped from Discord and its look reset; an
    /// edited message stays (current text) with its history and look cleared.
    /// The toggle: a kept delete drawn without its red, or with it again.
    /// Targets the logger never altered, or a user menu without a DM channel, do nothing.
    fn on_menu_item(&self, tag: u16, t: &MenuSubject, _: &Config) -> Vec<Effect> {
        if tag == TAG_TOGGLE {
            let Some(id) = self.kept_delete(t) else { return Vec::new() };
            let mut log = self.log(t.me);
            let Some(a) = log.altered.get_mut(&id) else { return Vec::new() };
            a.plain = !a.plain;
            return vec![Effect::MessageLook { account: t.me, id, deleted: true, plain: a.plain, edits: a.edits.clone(), gone: a.gone.clone(), gone_at: a.gone_at.clone() }];
        }
        Scope::of(tag, t).map_or_else(Vec::new, |sc| self.log(t.me).clear(t.me, sc))
    }
    /// As Vencord: a deleted message can't be edited, replied to, reacted to...
    fn menu_hidden(&self, t: &MenuSubject, _: &Config) -> Vec<&'static str> {
        if self.kept_delete(t).is_some() { OFF_DELETED.to_vec() } else { Vec::new() }
    }
    /// Vencord's `doesMessageHaveHistory`: deleted (kept) or edited.
    fn hover_button_visible(&self, tag: u16, t: &MenuSubject, _: &Config) -> bool {
        tag == TAG_HOVER_CLEAR && t.message_id.is_some_and(|id| self.altered(t.me, id).is_some())
    }
    /// Vencord's `clearMessageHistory`, as the menu's Clear Message History.
    fn on_hover_button(&self, tag: u16, t: &MenuSubject, _: &Config) -> Vec<Effect> {
        Scope::of(tag, t).map_or_else(Vec::new, |sc| self.log(t.me).clear(t.me, sc))
    }
    /// Switched off: what Discord would show without the logger. Kept deletes
    /// go (Discord would have dropped them) and every look is reset, in every
    /// account's client.
    fn undo(&self) -> Vec<Effect> {
        let mut logs = self.logs.borrow_mut();
        let mut accounts: Vec<Option<u64>> = logs.keys().copied().collect();
        accounts.sort_unstable();
        accounts.into_iter().flat_map(|a| logs.get_mut(&a).map(|l| l.clear(a, Scope::All)).unwrap_or_default()).collect()
    }
    fn stop(&mut self) { self.logs.borrow_mut().clear(); }
    fn on_rewrite(&self, _: u16, event: &str, d: &Value, me: Option<u64>, cfg: &Config) -> Rewrite {
        match event {
            "MESSAGE_CREATE" => {
                // Ignore lists are checked on edit and delete, with the settings of that moment.
                let ephemeral = d.get("flags").and_then(Value::as_u64).is_some_and(|f| f & EPHEMERAL != 0);
                if let Some(id) = s(d, "id") { if !ephemeral { self.log(me).remember(id.into(), d.clone()); } }
                Rewrite::keep()
            }
            CACHED => {
                let (guild, parent) = (s(d, "guild_id"), s(d, "parent_id"));
                for m in d.get("messages").and_then(Value::as_array).into_iter().flatten() {
                    let Some(id) = s(m, "id") else { continue };
                    if m.get("flags").and_then(Value::as_u64).is_some_and(|f| f & EPHEMERAL != 0) { continue; }
                    let mut m = m.clone();
                    // A message loaded with its channel doesn't say its server.
                    if let (Some(g), None) = (guild, s(&m, "guild_id")) { m["guild_id"] = g.into(); }
                    self.log(me).cached(id, m, parent);
                }
                Rewrite::keep()
            }
            "MESSAGE_UPDATE" => {
                let Some(id) = s(d, "id") else { return Rewrite::keep() };
                let mut log = self.log(me);
                // A kept delete is still in Discord's cache: it stays a kept delete.
                if id.parse().is_ok_and(|id: u64| log.altered.get(&id).is_some_and(|a| a.deleted)) { return Rewrite::keep(); }
                let Some(logged) = log.messages.get_mut(id) else { return Rewrite::keep() };
                logged.catch_up(s(d, "content"));
                let parent = logged.parent.clone();
                let mut merged = logged.json.clone();
                if let (Some(m), Some(u)) = (merged.as_object_mut(), d.as_object()) { for (k, v) in u { m.insert(k.clone(), v.clone()); } }
                // Vencord's `handleUpdateAttachments` (only with Log Deleted Attachments, and
                // not for ignored messages): attachments the update took away stay, marked
                // deleted. Only an update that carries an `attachments` list says what the
                // message has: Discord's gateway leaves out what didn't change (an embed
                // loading sends no list), and reading that as "no attachments" would gray
                // out every image the moment a link unfurls. Vencord's patch sits where
                // Discord builds the record from a full message, so a list that is present
                // but empty (an edit removing the only attachment) is its "all deleted".
                let mut replaced = None;
                let mut touched = false;
                if let Some(list) = d.get("attachments") {
                    if cfg.bool("logDeletedAttachments") && !ignored(&merged, parent.as_deref(), true, me, cfg) {
                        let new = list.as_array().cloned().unwrap_or_default();
                        let (kept, gone) = keep_removed(&attachments(&logged.json), &new);
                        if kept != new { let mut nd = d.clone(); nd["attachments"] = Value::Array(kept.clone()); replaced = Some(nd); }
                        logged.gone = still_gone(&kept, &logged.gone, &gone);
                        merged["attachments"] = Value::Array(kept);
                        touched = true;
                    }
                }
                // Updates without content are embed loads etc.: merge, don't log.
                if let Some(new) = s(d, "content").map(str::to_string) {
                    touched = true;
                    let old = s(&logged.json, "content").unwrap_or("").to_string();
                    if new != old && !old.is_empty() && !ignored(&merged, parent.as_deref(), true, me, cfg) { logged.history.push(old); }
                }
                logged.json = merged;
                let verdict = replaced.map_or(RewriteVerdict::Keep, RewriteVerdict::Replace);
                if !touched || (logged.history.is_empty() && logged.gone.is_empty()) { return Rewrite { verdict, ..Rewrite::default() }; }
                let Ok(id) = id.parse() else { return Rewrite { verdict, ..Rewrite::default() } };
                let (history, gone, json) = (logged.history.clone(), logged.gone.clone(), logged.json.clone());
                log.alter(id, &json, false, vec![], gone.clone());
                let edits = if cfg.bool("inlineEdits") { history } else { vec![] };
                if edits.is_empty() && gone.is_empty() { return Rewrite { verdict, ..Rewrite::default() }; }
                let gone_at = places(&json, &gone);
                Rewrite { verdict, later: vec![Effect::MessageLook { account: me, id, deleted: false, plain: false, edits, gone, gone_at }], ..Rewrite::default() }
            }
            "MESSAGE_DELETE" => match s(d, "id").and_then(|id| self.deleted(id, me, cfg)) {
                Some((update, look)) => Rewrite { verdict: RewriteVerdict::Drop, enqueue: vec![update], later: vec![look] },
                None => Rewrite::keep(),
            },
            "MESSAGE_DELETE_BULK" => {
                // Discord takes out only the messages the event names, so one left
                // out of `ids` stays as it is: it needs no update of its own.
                let ids = d.get("ids").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
                let (mut update, mut looks, mut rest) = (None, Vec::new(), Vec::new());
                for v in ids {
                    let id = v.as_str().unwrap_or_default();
                    if let Some((u, look)) = self.deleted(id, me, cfg) {
                        update.get_or_insert(u);
                        looks.push(look);
                    } else if id.parse().is_ok_and(|n| self.altered(me, n).is_some_and(|a| a.deleted)) {
                        // Kept already (deleted on its own before the purge): Vencord's
                        // handler marks it deleted again.
                        update.get_or_insert_with(|| ("MESSAGE_UPDATE".into(), serde_json::json!({ "id": id, "channel_id": d["channel_id"] })));
                    } else {
                        // Never seen, or ignored: deleted as usual.
                        rest.push(v.clone());
                    }
                }
                if rest.len() == ids.len() { return Rewrite::keep(); }
                if rest.is_empty() {
                    // Nothing left to delete. An event can't be dropped, only turned into
                    // one other: the update of one kept message, as for a single delete.
                    return Rewrite { verdict: RewriteVerdict::Drop, enqueue: update.into_iter().collect(), later: looks };
                }
                let mut d = d.clone();
                d["ids"] = Value::Array(rest);
                Rewrite { later: looks, ..Rewrite::replace(d) }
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
        assert_eq!(r.later, vec![Effect::MessageLook { account: Some(9), id: 1, deleted: true, plain: false, edits: vec![], gone: vec![], gone_at: vec![] }]);
        assert_eq!(delete(&p, "1", &cfg()), Rewrite::keep(), "only once");
        assert_eq!(delete(&p, "404", &cfg()), Rewrite::keep(), "never seen");
    }

    /// What the loader hands over right before an edit or delete: Discord's copies.
    fn cached(p: &MessageLogger, messages: &[Value], me: u64) {
        assert_eq!(p.on_rewrite(4, CACHED, &json!({"guild_id": "3", "parent_id": "77", "messages": messages}), Some(me), &cfg()), Rewrite::keep());
    }
    /// A message as Discord writes one it loaded with its channel: no server.
    fn loaded(id: &str, author: &str, content: &str) -> Value {
        json!({"id": id, "channel_id": "2", "author": {"id": author}, "content": content, "attachments": [att("8")], "embeds": [{"type": "rich"}],
            "sticker_items": [{"id": "6"}], "message_reference": {"message_id": "1"}, "referenced_message": {"id": "1"}})
    }

    #[test]
    fn a_delete_of_an_older_message_is_kept_whole() {
        let p = MessageLogger::default();
        let m = loaded("1", "5", "old");
        cached(&p, std::slice::from_ref(&m), 9);
        let r = delete(&p, "1", &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Drop);
        for (k, v) in m.as_object().unwrap() { assert_eq!(&r.enqueue[0].1[k], v, "{k}"); }
        assert_eq!(r.later, vec![look(1, true, &[], &[8])]);
        assert_eq!(p.altered(Some(9), 1).unwrap().guild, Some(3), "its server, for Clear Message Log");
        // Bulk: those Discord has.
        cached(&p, &[loaded("2", "5", "a"), loaded("3", "5", "b")], 9);
        let r = p.on_rewrite(0, "MESSAGE_DELETE_BULK", &json!({"ids": ["2", "3"], "channel_id": "2"}), Some(9), &cfg());
        assert_eq!((r.enqueue.len(), r.later.len()), (1, 2), "one event in its place, both drawn deleted");
    }

    #[test]
    fn an_edit_of_an_older_message_shows_what_it_said() {
        let p = MessageLogger::default();
        cached(&p, &[loaded("1", "5", "old")], 9);
        assert_eq!(upd(&p, json!({"id": "1", "content": "new"}), &cfg()).later, vec![look(1, false, &["old"], &[])]);
        cached(&p, &[loaded("1", "5", "new")], 9);
        assert_eq!(upd(&p, json!({"id": "1", "content": "newer"}), &cfg()).later, vec![look(1, false, &["old", "new"], &[])], "the history goes on");
        // An attachment taken off an older one stays, gone.
        cached(&p, &[loaded("2", "5", "x")], 9);
        assert_eq!(upd(&p, json!({"id": "2", "attachments": []}), &cfg()).later, vec![look(2, false, &[], &[8])]);
        // An embed that loads changes nothing.
        cached(&p, &[loaded("3", "5", "x")], 9);
        assert_eq!(upd(&p, json!({"id": "3", "embeds": []}), &cfg()), Rewrite::keep());
    }

    #[test]
    fn older_messages_follow_the_ignore_rules() {
        for (key, list) in [("ignoreUsers", "5"), ("ignoreChannels", "2"), ("ignoreChannels", "77"), ("ignoreGuilds", "3")] {
            let (p, c) = (MessageLogger::default(), with(key, list.into()));
            cached(&p, &[loaded("1", "5", "x"), loaded("2", "5", "x")], 9);
            assert_eq!(delete(&p, "1", &c), Rewrite::keep(), "{key} {list}");
            assert_eq!(upd(&p, json!({"id": "2", "content": "y"}), &c), Rewrite::keep(), "{key} {list}");
        }
        let p = MessageLogger::default();
        let (mut bot, mut only_you) = (loaded("1", "5", "x"), loaded("2", "5", "x"));
        bot["author"]["bot"] = true.into();
        only_you["flags"] = EPHEMERAL.into();
        cached(&p, &[bot, only_you, loaded("3", "9", "x")], 9);
        for id in ["1", "2"] { assert_eq!(delete(&p, id, &cfg()), Rewrite::keep(), "a bot's, an ephemeral one"); }
        assert_eq!(delete(&p, "3", &with("ignoreSelf", true.into())), Rewrite::keep());
        // One that arrived: its thread's channel is known by then too.
        create(&p, msg("4", "5", "x"));
        cached(&p, &[loaded("4", "5", "x")], 9);
        assert_eq!(delete(&p, "4", &with("ignoreChannels", "77".into())), Rewrite::keep());
    }

    #[test]
    fn older_messages_are_each_accounts_own() {
        let p = MessageLogger::default();
        cached(&p, &[loaded("1", "5", "x")], 6);
        assert_eq!(delete(&p, "1", &cfg()), Rewrite::keep(), "account 9's Discord doesn't have it");
        assert_eq!(p.on_rewrite(0, "MESSAGE_DELETE", &json!({"id": "1"}), Some(6), &cfg()).verdict, RewriteVerdict::Drop);
    }

    /// Discord shows your edit before the server answers: its copy has the new
    /// text when the gateway's update comes, and the same edit time as before.
    #[test]
    fn your_own_edit_keeps_the_earlier_text() {
        for arrived in [true, false] {
            let p = MessageLogger::default();
            if arrived { create(&p, msg("1", "9", "old")); }
            cached(&p, &[loaded("1", "9", "old")], 9);
            cached(&p, &[loaded("1", "9", "new")], 9);
            assert_eq!(upd(&p, json!({"id": "1", "content": "new", "edited_timestamp": "2026-01-01T00:00:00+00:00"}), &cfg()).later, vec![look(1, false, &["old"], &[])]);
            // Refused instead: Discord puts the old text back, which is no edit.
            cached(&p, &[loaded("2", "9", "old")], 9);
            cached(&p, &[loaded("2", "9", "new")], 9);
            assert_eq!(upd(&p, loaded("2", "9", "old"), &cfg()), Rewrite::keep());
        }
        // Even if Discord gave its early copy an edit time.
        let p = MessageLogger::default();
        create(&p, msg("1", "9", "old"));
        let mut early = loaded("1", "9", "new");
        early["edited_timestamp"] = "2026-01-01T00:00:00Z".into();
        cached(&p, &[early], 9);
        assert_eq!(upd(&p, json!({"id": "1", "content": "new"}), &cfg()).later, vec![look(1, false, &["old"], &[])]);
    }

    /// Edited while Discord was offline, then loaded: Discord's copy is the message.
    #[test]
    fn an_edit_the_log_missed_is_taken_from_discord() {
        let p = MessageLogger::default();
        let later = |id: &str, t: &str| { let mut m = loaded(id, "5", "missed"); m["edited_timestamp"] = t.into(); m };
        for id in ["1", "2"] { create(&p, msg(id, "5", "first")); cached(&p, &[later(id, "2026-01-01T00:00:00.120000+00:00")], 9); }
        assert_eq!(delete(&p, "1", &cfg()).enqueue[0].1["content"], "missed");
        assert_eq!(upd(&p, json!({"id": "2", "content": "third", "edited_timestamp": "2026-01-02T00:00:00.5+00:00"}), &cfg()).later, vec![look(2, false, &["missed"], &[])]);
        // The same moment written another way is the same version.
        cached(&p, &[later("2", "2026-01-02T00:00:00.500Z")], 9);
        assert!(p.log(Some(9)).messages["2"].newer.is_none());
    }

    /// Discord keeps a kept delete in its cache, so it is handed over again.
    #[test]
    fn a_kept_delete_stays_one() {
        let (p, c) = (MessageLogger::default(), cfg());
        cached(&p, &[loaded("1", "5", "a")], 9);
        edit(&p, "1", "b");
        delete(&p, "1", &c);
        p.on_menu_item(TAG_TOGGLE, &target(MenuKind::Message, Some(1), Some(2), None), &c);
        cached(&p, &[loaded("1", "5", "b")], 9);
        assert_eq!(upd(&p, json!({"id": "1", "content": "c"}), &c), Rewrite::keep());
        assert!(p.altered(Some(9), 1).unwrap().deleted);
        let r = delete(&p, "1", &c);
        assert_eq!(r.verdict, RewriteVerdict::Drop, "a replayed delete");
        assert_eq!(r.later, vec![Effect::MessageLook { account: Some(9), id: 1, deleted: true, plain: true, edits: vec!["a".into()], gone: vec![8], gone_at: vec![0] }], "drawn as it was");
        assert!(p.altered(Some(9), 1).unwrap().plain);
    }

    #[test]
    fn asking_discord_keeps_the_log_bounded() {
        let p = MessageLogger::default();
        for i in 1..=KEEP + 10 { cached(&p, &[loaded(&i.to_string(), "5", "x")], 9); }
        let log = p.log(Some(9));
        assert_eq!((log.messages.len(), log.order.len()), (KEEP, KEEP));
    }

    /// Two accounts signed in, 5 and 6, in a chat they share: each one's client
    /// gets every event, in either order. Ignore Self is decided for each.
    #[test]
    fn each_account_has_its_own_log() {
        let on = with("ignoreSelf", true.into());
        let ev = |p: &MessageLogger, e: &str, d: &Value, me: u64| p.on_rewrite(0, e, d, Some(me), &on);
        for first in [5, 6] {
            let other = 11 - first;
            let p = MessageLogger::default();
            for me in [first, other] { ev(&p, "MESSAGE_CREATE", &msg("1", "5", "a"), me); }
            // 5 edits its own message twice: history for 6, none for 5.
            for text in ["ab", "abc"] {
                let upd = json!({"id": "1", "content": text});
                let r: Vec<(u64, Rewrite)> = [first, other].iter().map(|&me| (me, ev(&p, "MESSAGE_UPDATE", &upd, me))).collect();
                for (me, r) in r {
                    if me == 5 { assert_eq!(r, Rewrite::keep(), "your own edit has no history for you ({first} first)"); }
                    else { assert!(matches!(r.later.as_slice(), [Effect::MessageLook { account: Some(6), id: 1, deleted: false, .. }]), "the other account logs it ({first} first): {r:?}"); }
                }
            }
            assert!(p.altered(Some(5), 1).is_none() && p.log(Some(5)).messages["1"].history.is_empty());
            assert_eq!(p.log(Some(6)).messages["1"].history, vec!["a", "ab"], "each edit once ({first} first)");
            // 5 deletes it: gone for 5, kept for 6, whichever client hears first.
            let del = json!({"id": "1", "channel_id": "2"});
            for me in [first, other] {
                let r = ev(&p, "MESSAGE_DELETE", &del, me);
                if me == 5 { assert_eq!(r, Rewrite::keep(), "yours goes ({first} first)"); }
                else {
                    assert_eq!(r.verdict, RewriteVerdict::Drop, "the other account keeps it ({first} first)");
                    assert_eq!(r.later, vec![Effect::MessageLook { account: Some(6), id: 1, deleted: true, plain: false, edits: vec!["a".into(), "ab".into()], gone: vec![], gone_at: vec![] }]);
                }
            }
            // The menus are each account's own: 5 sees nothing to clear, 6 clears its kept delete.
            let t = |me| MenuSubject { me: Some(me), ..target(MenuKind::Message, Some(1), Some(2), Some(3)) };
            assert!(!p.menu_item_visible(TAG_TOGGLE, &t(5), &on) && !p.hover_button_visible(TAG_HOVER_CLEAR, &t(5), &on));
            assert!(p.menu_item_visible(TAG_TOGGLE, &t(6), &on) && p.hover_button_visible(TAG_HOVER_CLEAR, &t(6), &on));
            assert_eq!(p.on_menu_item(TAG_MESSAGE, &t(5), &on), vec![]);
            assert_eq!(p.on_menu_item(TAG_MESSAGE, &t(6), &on), vec![
                Effect::DropMessage { account: Some(6), channel_id: 2, message_id: 1 },
                Effect::MessageLook { account: Some(6), id: 1, deleted: false, plain: false, edits: vec![], gone: vec![], gone_at: vec![] },
            ]);
        }
        // Switched off: every account's looks reset, each in its own client.
        let p = MessageLogger::default();
        for me in [5, 6] {
            ev(&p, "MESSAGE_CREATE", &msg("1", "7", "a"), me);
            ev(&p, "MESSAGE_UPDATE", &json!({"id": "1", "content": "b"}), me);
        }
        let accounts: Vec<Option<u64>> = p.undo().iter().map(|e| match e { Effect::MessageLook { account, .. } => *account, _ => None }).collect();
        assert_eq!(accounts, vec![Some(5), Some(6)]);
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

    fn att(id: &str) -> Value { json!({"id": id, "filename": format!("{id}.png")}) }
    /// A message with attachments `ids`, created for account 9.
    fn with_atts(p: &MessageLogger, id: &str, ids: &[&str]) {
        let mut m = msg(id, "5", "x");
        m["attachments"] = Value::Array(ids.iter().map(|i| att(i)).collect());
        create(p, m);
    }
    fn upd(p: &MessageLogger, d: Value, c: &Config) -> Rewrite { p.on_rewrite(0, "MESSAGE_UPDATE", &d, Some(9), c) }
    fn look(id: u64, deleted: bool, edits: &[&str], gone: &[u64]) -> Effect {
        Effect::MessageLook { account: Some(9), id, deleted, plain: false, edits: edits.iter().map(|e| e.to_string()).collect(), gone: gone.to_vec(), gone_at: (0..gone.len() as u32).collect() }
    }
    fn ids_of(v: &Value) -> Vec<String> { v["attachments"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect() }

    #[test]
    fn a_kept_delete_marks_every_attachment_whatever_the_setting() {
        for setting in [true, false] {
            let p = MessageLogger::default();
            with_atts(&p, "1", &["8", "9"]);
            let r = delete(&p, "1", &with("logDeletedAttachments", setting.into()));
            assert_eq!(ids_of(&r.enqueue[0].1), ["8", "9"], "Discord keeps them (setting {setting})");
            assert_eq!(r.later, vec![look(1, true, &[], &[8, 9])], "all gone (setting {setting})");
            assert_eq!(p.altered(Some(9), 1).unwrap().gone, vec![8, 9]);
        }
        // No attachments: nothing gone. A message that already lost one: all of them, that one too.
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "hi"));
        assert_eq!(delete(&p, "1", &cfg()).later, vec![look(1, true, &[], &[])]);
        with_atts(&p, "2", &["8", "9"]);
        upd(&p, json!({"id": "2", "attachments": [att("9")]}), &cfg());
        assert_eq!(delete(&p, "2", &cfg()).later, vec![look(2, true, &[], &[8, 9])]);
        // Bulk deletes too.
        with_atts(&p, "3", &["7"]);
        let r = p.on_rewrite(0, "MESSAGE_DELETE_BULK", &json!({"ids": ["3"], "channel_id": "2"}), Some(9), &cfg());
        assert_eq!(r.later, vec![look(3, true, &[], &[7])]);
    }

    #[test]
    fn an_update_that_removes_one_keeps_it_in_place_and_marked() {
        let p = MessageLogger::default();
        with_atts(&p, "1", &["8", "9", "10"]);
        let new9 = json!({"id": "9", "filename": "renamed.png"});
        let r = upd(&p, json!({"id": "1", "attachments": [new9, att("10")]}), &cfg());
        // Old order; the new version of one that stays; the removed one kept.
        let RewriteVerdict::Replace(d) = &r.verdict else { panic!("{r:?}") };
        assert_eq!(ids_of(d), ["8", "9", "10"]);
        assert_eq!(d["attachments"][1]["filename"], "renamed.png");
        assert_eq!(d["attachments"][0], att("8"), "the old one, unchanged");
        assert_eq!(r.later, vec![look(1, false, &[], &[8])]);
        assert_eq!(p.altered(Some(9), 1).unwrap().gone, vec![8], "has history now");
        // The next update, still without it, keeps it gone; an edit's look carries it too.
        let r = upd(&p, json!({"id": "1", "content": "y", "attachments": [att("9"), att("10")]}), &cfg());
        assert_eq!(r.later, vec![look(1, false, &["x"], &[8])]);
        // Deleting after that: all three.
        assert_eq!(delete(&p, "1", &cfg()).later, vec![look(1, true, &["x"], &[8, 9, 10])]);
    }

    #[test]
    fn an_update_that_adds_one_appends_it() {
        let p = MessageLogger::default();
        with_atts(&p, "1", &["8"]);
        let r = upd(&p, json!({"id": "1", "attachments": [att("11"), att("8")]}), &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Replace(json!({"id": "1", "attachments": [att("8"), att("11")]})), "old first, then the new one");
        assert!(r.later.is_empty(), "nothing deleted, nothing edited");
        assert!(p.altered(Some(9), 1).is_none());
        // The same list again: Discord's update is left alone.
        assert_eq!(upd(&p, json!({"id": "1", "attachments": [att("8"), att("11")]}), &cfg()), Rewrite::keep());
        // From a message with none.
        create(&p, msg("2", "5", "x"));
        assert_eq!(upd(&p, json!({"id": "2", "attachments": [att("5")]}), &cfg()), Rewrite::keep());
    }

    #[test]
    fn an_empty_list_deletes_all_a_missing_one_changes_nothing() {
        let p = MessageLogger::default();
        with_atts(&p, "1", &["8", "9"]);
        // Embed-only update (no `attachments` key): Discord's gateway means "unchanged".
        assert_eq!(upd(&p, json!({"id": "1", "embeds": [{"type": "link"}]}), &cfg()), Rewrite::keep());
        assert!(p.altered(Some(9), 1).is_none());
        // An edit that removes every attachment (list present, empty): all kept, all gone.
        let r = upd(&p, json!({"id": "1", "attachments": []}), &cfg());
        let RewriteVerdict::Replace(d) = &r.verdict else { panic!("{r:?}") };
        assert_eq!(ids_of(d), ["8", "9"]);
        assert_eq!(r.later, vec![look(1, false, &[], &[8, 9])]);
        // A later embed-only update leaves them gone and sends nothing new.
        assert_eq!(upd(&p, json!({"id": "1", "embeds": []}), &cfg()), Rewrite::keep());
        assert_eq!(p.log(Some(9)).messages["1"].gone, vec![8, 9]);
    }

    #[test]
    fn log_deleted_attachments_off_leaves_discords_update_alone() {
        let p = MessageLogger::default();
        with_atts(&p, "1", &["8", "9"]);
        let off = with("logDeletedAttachments", false.into());
        assert_eq!(upd(&p, json!({"id": "1", "attachments": [att("9")]}), &off), Rewrite::keep());
        assert!(p.altered(Some(9), 1).is_none());
        // The log follows what Discord has: a later delete marks what is left.
        assert_eq!(delete(&p, "1", &off).later, vec![look(1, true, &[], &[9])]);
    }

    #[test]
    fn attachment_updates_follow_the_ignore_rules() {
        for (key, v) in [("ignoreUsers", "5"), ("ignoreChannels", "2"), ("ignoreGuilds", "3"), ("logEdits", "")] {
            let p = MessageLogger::default();
            with_atts(&p, "1", &["8", "9"]);
            let c = if key == "logEdits" { with(key, false.into()) } else { with(key, v.into()) };
            assert_eq!(upd(&p, json!({"id": "1", "attachments": [att("9")]}), &c), Rewrite::keep(), "{key}");
            assert!(p.altered(Some(9), 1).is_none(), "{key}");
        }
        let p = MessageLogger::default();
        create(&p, json!({"id": "1", "channel_id": "2", "author": {"id": "5", "bot": true}, "attachments": [att("8")]}));
        assert_eq!(upd(&p, json!({"id": "1", "attachments": []}), &cfg()), Rewrite::keep(), "bots");
        create(&p, json!({"id": "2", "channel_id": "2", "author": {"id": "5"}, "flags": 64, "attachments": [att("8")]}));
        assert_eq!(upd(&p, json!({"id": "2", "attachments": []}), &cfg()), Rewrite::keep(), "ephemeral is never logged");
        create(&p, json!({"id": "3", "channel_id": "2", "author": {"id": "9"}, "attachments": [att("8")]}));
        assert_eq!(upd(&p, json!({"id": "3", "attachments": []}), &with("ignoreSelf", true.into())), Rewrite::keep(), "self");
        // Never logged messages are left alone.
        assert_eq!(upd(&p, json!({"id": "404", "attachments": []}), &cfg()), Rewrite::keep());
    }

    /// Seen 2026-12-20: [A, B, zip]; Remove A, then Remove zip. Each removal
    /// reaches the log twice (the gateway's echo and Discord's own answer), and
    /// a refused edit's rollback hands back the list with the kept ones in it.
    #[test]
    fn the_same_update_twice_or_the_list_handed_back_keeps_the_marks() {
        let p = MessageLogger::default();
        let c = cfg();
        with_atts(&p, "1", &["5", "6", "7"]);
        let first = upd(&p, json!({"id": "1", "attachments": [att("6"), att("7")]}), &c);
        assert_eq!(first.later, vec![look(1, false, &[], &[5])]);
        let again = upd(&p, json!({"id": "1", "attachments": [att("6"), att("7")]}), &c);
        assert_eq!(again.later, first.later, "the echo of the same removal");
        let second = upd(&p, json!({"id": "1", "attachments": [att("6")]}), &c);
        let RewriteVerdict::Replace(d) = &second.verdict else { panic!("{second:?}") };
        assert_eq!(ids_of(d), ["5", "6", "7"]);
        let want = vec![Effect::MessageLook { account: Some(9), id: 1, deleted: false, plain: false, edits: vec![], gone: vec![5, 7], gone_at: vec![0, 2] }];
        assert_eq!(second.later, want);
        assert_eq!(upd(&p, json!({"id": "1", "attachments": [att("6")]}), &c).later, want, "Discord's own answer after the echo");
        let handed_back = upd(&p, json!({"id": "1", "attachments": [att("5"), att("6"), att("7")]}), &c);
        assert_eq!(handed_back.verdict, RewriteVerdict::Keep, "already the kept list");
        assert_eq!(handed_back.later, want, "the kept ones stay marked");
        assert_eq!(p.log(Some(9)).messages["1"].gone, vec![5, 7]);
    }

    #[test]
    fn clearing_drops_the_gone_attachments_of_an_edited_message() {
        let p = MessageLogger::default();
        let c = cfg();
        with_atts(&p, "1", &["8", "9"]);
        upd(&p, json!({"id": "1", "content": "y", "attachments": [att("9")]}), &c);
        let t = target(MenuKind::Message, Some(1), Some(2), Some(3));
        assert!(p.menu_item_visible(TAG_MESSAGE, &t, &c) && p.hover_button_visible(TAG_HOVER_CLEAR, &t, &c));
        let fx = p.on_menu_item(TAG_MESSAGE, &t, &c);
        let [Effect::Enqueue { account, event, data }, last] = fx.as_slice() else { panic!("{fx:?}") };
        assert_eq!(event, "MESSAGE_UPDATE");
        assert_eq!(*account, Some(9), "in the log's account's client");
        assert_eq!(ids_of(data), ["9"], "re-sent without the gone one");
        assert_eq!(data["content"], "y", "the message as it is");
        assert_eq!(last, &reset(1), "look back to plain, nothing gone");
        assert!(p.log(Some(9)).messages["1"].gone.is_empty() && p.log(Some(9)).messages["1"].history.is_empty());
        assert!(!p.menu_item_visible(TAG_MESSAGE, &t, &c));
        // Discord's re-sent update changes nothing more.
        assert_eq!(p.on_rewrite(0, "MESSAGE_UPDATE", data, Some(9), &c), Rewrite::keep());
        // A message with only gone attachments (no edits) counts as altered, and the hover button clears it.
        with_atts(&p, "2", &["5", "6"]);
        upd(&p, json!({"id": "2", "attachments": [att("6")]}), &c);
        let t2 = target(MenuKind::Message, Some(2), Some(2), Some(3));
        assert!(p.menu_item_visible(TAG_MESSAGE, &t2, &c) && p.hover_button_visible(TAG_HOVER_CLEAR, &t2, &c));
        assert!(p.menu_item_visible(TAG_CHANNEL, &target(MenuKind::Channel, None, Some(2), None), &c));
        assert!(!p.menu_hidden(&t2, &c).contains(&"edit"), "not deleted: Discord's items stay");
        let fx = p.on_hover_button(TAG_HOVER_CLEAR, &t2, &c);
        assert!(matches!(&fx[..], [Effect::Enqueue { data, .. }, l] if ids_of(data) == ["6"] && *l == reset(2)), "{fx:?}");
        // A deleted message is still just dropped.
        with_atts(&p, "3", &["5"]);
        delete(&p, "3", &c);
        assert_eq!(p.on_menu_item(TAG_MESSAGE, &target(MenuKind::Message, Some(3), Some(2), Some(3)), &c), vec![drop_in(2, 3), reset(3)]);
        // Switching off resets it the same way.
        with_atts(&p, "4", &["5", "6"]);
        upd(&p, json!({"id": "4", "attachments": [att("6")]}), &c);
        let fx = p.undo();
        assert!(matches!(&fx[..], [Effect::Enqueue { data, .. }, l] if ids_of(data) == ["6"] && *l == reset(4)), "{fx:?}");
    }

    #[test]
    fn the_toggle_keeps_the_gone_attachments() {
        let p = MessageLogger::default();
        let c = cfg();
        with_atts(&p, "1", &["8", "9"]);
        delete(&p, "1", &c);
        let t = target(MenuKind::Message, Some(1), Some(2), Some(3));
        let want = |plain| vec![Effect::MessageLook { account: Some(9), id: 1, deleted: true, plain, edits: vec![], gone: vec![8, 9], gone_at: vec![0, 1] }];
        assert_eq!(p.on_menu_item(TAG_TOGGLE, &t, &c), want(true));
        assert_eq!(p.on_menu_item(TAG_TOGGLE, &t, &c), want(false));
    }

    #[test]
    fn a_repeated_create_keeps_the_history() {
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "helo"));
        p.on_rewrite(0, "MESSAGE_UPDATE", &json!({"id": "1", "content": "hello"}), Some(9), &cfg());
        create(&p, msg("1", "5", "helo"));
        let r = delete(&p, "1", &cfg());
        assert_eq!(r.enqueue[0].1["content"], "hello", "the latest text, not the replayed one");
        assert_eq!(r.later, vec![Effect::MessageLook { account: Some(9), id: 1, deleted: true, plain: false, edits: vec!["helo".into()], gone: vec![], gone_at: vec![] }]);
    }

    #[test]
    fn edits_keep_history() {
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "helo"));
        let upd = |d: Value, c: &Config| p.on_rewrite(0, "MESSAGE_UPDATE", &d, Some(9), c);
        assert_eq!(upd(json!({"id": "1", "embeds": []}), &cfg()), Rewrite::keep(), "embed-only update");
        let r = upd(json!({"id": "1", "content": "hello"}), &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Keep, "Discord gets the edit as it is");
        assert_eq!(r.later, vec![Effect::MessageLook { account: Some(9), id: 1, deleted: false, plain: false, edits: vec!["helo".into()], gone: vec![], gone_at: vec![] }]);
        let r = upd(json!({"id": "1", "content": "hello!"}), &cfg());
        assert_eq!(r.later, vec![Effect::MessageLook { account: Some(9), id: 1, deleted: false, plain: false, edits: vec!["helo".into(), "hello".into()], gone: vec![], gone_at: vec![] }]);
        assert_eq!(upd(json!({"id": "1", "content": "hello?"}), &with("inlineEdits", false.into())), Rewrite::keep(), "Inline Edits off");
        let r = delete(&p, "1", &cfg());
        assert_eq!(r.enqueue[0].1["content"], "hello?");
        assert_eq!(r.later, vec![Effect::MessageLook { account: Some(9), id: 1, deleted: true, plain: false, edits: vec!["helo".into(), "hello".into(), "hello!".into()], gone: vec![], gone_at: vec![] }]);
        assert_eq!(r.enqueue[0].1["embeds"], json!([]), "merged updates are kept");
    }

    #[test]
    fn log_edits_off_records_nothing() {
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "a"));
        let off = with("logEdits", false.into());
        assert_eq!(p.on_rewrite(0, "MESSAGE_UPDATE", &json!({"id": "1", "content": "b"}), Some(9), &off), Rewrite::keep());
        assert_eq!(delete(&p, "1", &cfg()).later, vec![Effect::MessageLook { account: Some(9), id: 1, deleted: true, plain: false, edits: vec![], gone: vec![], gone_at: vec![] }]);
    }

    #[test]
    fn bulk_deletes_keep_what_was_seen() {
        let p = MessageLogger::default();
        create(&p, msg("2", "5", "a"));
        let r = p.on_rewrite(0, "MESSAGE_DELETE_BULK", &json!({"ids": ["2", "3"], "channel_id": "2"}), Some(9), &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Replace(json!({"ids": ["3"], "channel_id": "2"})));
        assert!(r.enqueue.is_empty(), "2 isn't in the event any more, so Discord leaves it");
        assert_eq!(r.later, vec![look(2, true, &[], &[])]);
    }

    fn bulk(p: &MessageLogger, ids: &[&str], c: &Config) -> Rewrite { p.on_rewrite(0, "MESSAGE_DELETE_BULK", &json!({"ids": ids, "channel_id": "2", "guild_id": "3"}), Some(9), c) }

    #[test]
    fn a_bulk_delete_of_known_messages_becomes_one_update() {
        let p = MessageLogger::default();
        for id in ["1", "2", "3"] { create(&p, msg(id, "5", id)); }
        edit(&p, "2", "two");
        let r = bulk(&p, &["1", "2", "3"], &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Drop);
        assert_eq!(r.enqueue, vec![("MESSAGE_UPDATE".to_string(), msg("1", "5", "1"))], "one event in its place, no more");
        assert_eq!(r.later, vec![look(1, true, &[], &[]), look(2, true, &["2"], &[]), look(3, true, &[], &[])], "every one drawn deleted, with its history");
        // Each can be cleared, as after a single delete.
        assert_eq!(p.on_menu_item(TAG_MESSAGE, &target(MenuKind::Message, Some(2), Some(2), Some(3)), &cfg()), vec![drop_in(2, 2), reset(2)]);
        assert_eq!(p.on_menu_item(TAG_CHANNEL, &target(MenuKind::Channel, None, Some(2), Some(3)), &cfg()), vec![drop_in(2, 1), reset(1), drop_in(2, 3), reset(3)]);
        // Cleared ones aren't kept any more: a delete naming them goes ahead.
        assert_eq!(bulk(&p, &["1", "2"], &cfg()), Rewrite::keep());
    }

    #[test]
    fn a_bulk_delete_leaves_out_what_the_logger_ignores() {
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "a"));
        create(&p, json!({"id": "4", "channel_id": "2", "author": {"id": "6", "bot": true}, "content": "beep"}));
        let r = bulk(&p, &["4", "1", "404"], &cfg());
        assert_eq!(r.verdict, RewriteVerdict::Replace(json!({"ids": ["4", "404"], "channel_id": "2", "guild_id": "3"})), "in their order, the rest of the event as it was");
        assert_eq!(r.later, vec![look(1, true, &[], &[])]);
        create(&p, msg("5", "5", "a"));
        assert_eq!(bulk(&p, &["5", "404"], &with("logDeletes", false.into())), Rewrite::keep(), "Log Deletes off");
        assert_eq!(bulk(&p, &["404"], &cfg()), Rewrite::keep(), "none known");
        assert_eq!(bulk(&p, &[], &cfg()), Rewrite::keep());
        assert_eq!(p.on_rewrite(0, "MESSAGE_DELETE_BULK", &json!({"channel_id": "2"}), Some(9), &cfg()), Rewrite::keep());
    }

    #[test]
    fn a_bulk_delete_spares_a_message_already_kept() {
        let p = MessageLogger::default();
        for id in ["1", "2"] { create(&p, msg(id, "5", "a")); }
        delete(&p, "1", &cfg());
        assert_eq!(bulk(&p, &["1", "404"], &cfg()).verdict, RewriteVerdict::Replace(json!({"ids": ["404"], "channel_id": "2", "guild_id": "3"})));
        let r = bulk(&p, &["1"], &cfg());
        assert_eq!((r.verdict, r.enqueue, r.later), (RewriteVerdict::Drop, vec![("MESSAGE_UPDATE".to_string(), json!({"id": "1", "channel_id": "2"}))], vec![]), "an update that changes nothing");
        // The same id twice in one event: kept once, and not left in to be deleted.
        let r = bulk(&p, &["2", "2"], &cfg());
        assert_eq!((r.verdict, r.enqueue.len(), r.later.len()), (RewriteVerdict::Drop, 1, 1));
        // Another account has its own log: it never saw them.
        let other = p.on_rewrite(0, "MESSAGE_DELETE_BULK", &json!({"ids": ["1", "2"], "channel_id": "2"}), Some(8), &cfg());
        assert_eq!(other, Rewrite::keep());
    }

    fn dm(id: &str, channel: &str) -> Value { json!({"id": id, "channel_id": channel, "author": {"id": "5"}, "content": "x"}) }
    fn edit(p: &MessageLogger, id: &str, text: &str) { p.on_rewrite(0, "MESSAGE_UPDATE", &json!({"id": id, "content": text}), Some(9), &cfg()); }
    fn target(kind: MenuKind, message: Option<u64>, channel: Option<u64>, guild: Option<u64>) -> MenuSubject {
        MenuSubject { kind, message_id: message, channel_id: channel, guild_id: guild, user_id: None, me: Some(9), text: None }
    }
    fn reset(id: u64) -> Effect { Effect::MessageLook { account: Some(9), id, deleted: false, plain: false, edits: vec![], gone: vec![], gone_at: vec![] } }
    fn drop_in(channel_id: u64, message_id: u64) -> Effect { Effect::DropMessage { account: Some(9), channel_id, message_id } }

    /// Messages: 1 deleted and 2 edited in channel 2 (guild 3); 4 deleted in channel 6 (guild 3); 7 deleted in DM 8.
    fn seeded() -> MessageLogger {
        let p = MessageLogger::default();
        for m in [msg("1", "5", "a"), msg("2", "5", "b"), json!({"id": "4", "channel_id": "6", "guild_id": "3", "author": {"id": "5"}, "content": "c"}), dm("7", "8")] { create(&p, m); }
        edit(&p, "2", "b2");
        for id in ["1", "4"] { delete(&p, id, &cfg()); }
        p.on_rewrite(0, "MESSAGE_DELETE", &json!({"id": "7"}), Some(9), &cfg());
        p
    }

    #[test]
    fn index_built_on_delete_and_edit() {
        let p = seeded();
        let log = p.log(Some(9));
        assert_eq!(log.altered.len(), 4);
        assert!(log.altered[&1].deleted && !log.altered[&2].deleted);
        assert_eq!((log.altered[&4].channel, log.altered[&4].guild), (6, Some(3)));
        assert_eq!((log.altered[&7].channel, log.altered[&7].guild), (8, None));
        drop(log);
        let p = MessageLogger::default();
        create(&p, msg("1", "5", "a"));
        edit(&p, "1", "a");
        assert!(p.log(Some(9)).altered.is_empty(), "unchanged text isn't an edit");
        let off = with("inlineEdits", false.into());
        p.on_rewrite(0, "MESSAGE_UPDATE", &json!({"id": "1", "content": "b"}), Some(9), &off);
        assert!(p.log(Some(9)).altered.contains_key(&1), "history is clearable even with Inline Edits off");
    }

    #[test]
    fn index_is_bounded() {
        let mut log = Log::default();
        for i in 0..(KEEP as u64 + 10) { log.alter(i, &msg("1", "5", "a"), true, vec![], vec![]); }
        assert_eq!((log.altered.len(), log.altered_order.len()), (KEEP, KEEP));
        assert!(!log.altered.contains_key(&0) && log.altered.contains_key(&(KEEP as u64 + 9)));
    }

    #[test]
    fn message_item_clears_one() {
        let p = seeded();
        let c = cfg();
        let t = |id| target(MenuKind::Message, Some(id), Some(2), Some(3));
        assert_eq!(p.on_menu_item(TAG_MESSAGE, &t(1), &c), vec![drop_in(2, 1), reset(1)], "deleted: dropped");
        assert_eq!(p.on_menu_item(TAG_MESSAGE, &t(2), &c), vec![reset(2)], "edited: stays, look reset");
        assert!(p.log(Some(9)).messages["2"].history.is_empty());
        assert!(!p.log(Some(9)).altered.contains_key(&1) && !p.log(Some(9)).altered.contains_key(&2));
        assert!(p.on_menu_item(TAG_MESSAGE, &t(1), &c).is_empty(), "already cleared");
        assert!(p.log(Some(9)).altered.contains_key(&4), "others untouched");
        edit(&p, "2", "b3");
        assert_eq!(p.log(Some(9)).messages["2"].history, vec!["b2"], "history starts over from the current text");
    }

    #[test]
    fn channel_clear_stays_in_the_channel() {
        let p = seeded();
        let fx = p.on_menu_item(TAG_CHANNEL, &target(MenuKind::Channel, None, Some(2), Some(3)), &cfg());
        assert_eq!(fx, vec![drop_in(2, 1), reset(1), reset(2)]);
        let log = p.log(Some(9));
        assert_eq!(log.altered.keys().copied().collect::<std::collections::BTreeSet<_>>(), [4, 7].into());
        assert!(log.messages["2"].history.is_empty());
    }

    #[test]
    fn dm_and_group_dm_use_their_channel() {
        let p = seeded();
        let c = cfg();
        let user = MenuSubject { user_id: Some(5), ..target(MenuKind::User, None, None, None) };
        assert!(p.on_menu_item(TAG_USER, &user, &c).is_empty(), "no DM channel known: nothing to match");
        assert_eq!(p.on_menu_item(TAG_USER, &MenuSubject { channel_id: Some(8), ..user }, &c), vec![drop_in(8, 7), reset(7)]);
        assert_eq!(p.on_menu_item(TAG_GROUP_DM, &target(MenuKind::GroupDm, None, Some(6), None), &c), vec![drop_in(6, 4), reset(4)]);
    }

    #[test]
    fn guild_clear_covers_its_channels_not_dms() {
        let p = seeded();
        let fx = p.on_menu_item(TAG_GUILD, &target(MenuKind::Guild, None, None, Some(3)), &cfg());
        assert_eq!(fx, vec![drop_in(2, 1), reset(1), reset(2), drop_in(6, 4), reset(4)]);
        assert_eq!(p.log(Some(9)).altered.keys().copied().collect::<Vec<_>>(), vec![7], "the DM message stays");
    }

    #[test]
    fn menu_item_visibility() {
        let p = seeded();
        let c = cfg();
        let vis = |tag, t: &MenuSubject| p.menu_item_visible(tag, t, &c);
        assert!(vis(TAG_MESSAGE, &target(MenuKind::Message, Some(1), None, None)));
        assert!(vis(TAG_MESSAGE, &target(MenuKind::Message, Some(2), None, None)), "edited");
        assert!(!vis(TAG_MESSAGE, &target(MenuKind::Message, Some(99), None, None)), "no history");
        assert!(!vis(TAG_MESSAGE, &target(MenuKind::Message, None, Some(2), None)));
        assert!(vis(TAG_CHANNEL, &target(MenuKind::Channel, None, Some(2), None)));
        assert!(!vis(TAG_CHANNEL, &target(MenuKind::Channel, None, Some(99), None)));
        assert!(vis(TAG_GUILD, &target(MenuKind::Guild, None, None, Some(3))));
        assert!(!vis(TAG_GUILD, &target(MenuKind::Guild, None, None, Some(99))));
        assert!(!vis(TAG_USER, &MenuSubject { user_id: Some(5), ..target(MenuKind::User, None, None, None) }));
    }

    #[test]
    fn deleted_messages_lose_vencords_items_and_can_drop_their_red() {
        let p = MessageLogger::default();
        let c = cfg();
        create(&p, msg("1", "5", "a"));
        edit(&p, "1", "a2");
        delete(&p, "1", &c);
        create(&p, msg("2", "5", "b"));
        edit(&p, "2", "b2");
        let t = |id| target(MenuKind::Message, Some(id), Some(2), Some(3));
        // Deleted: Vencord's list goes, the toggle shows.
        assert_eq!(p.menu_hidden(&t(1), &c), OFF_DELETED.to_vec());
        assert!(p.menu_item_visible(TAG_TOGGLE, &t(1), &c));
        // Edited only, unknown, or another kind of menu: Discord's items all stay, no toggle.
        for s in [t(2), t(99), target(MenuKind::Channel, None, Some(2), None)] {
            assert!(p.menu_hidden(&s, &c).is_empty());
            assert!(!p.menu_item_visible(TAG_TOGGLE, &s, &c));
        }
        // The toggle redraws it plain, then red again, with its earlier version
        // both times; it stays a kept delete either way (Up arrow passes over it).
        let look = |plain| vec![Effect::MessageLook { account: Some(9), id: 1, deleted: true, plain, edits: vec!["a".into()], gone: vec![], gone_at: vec![] }];
        assert_eq!(p.on_menu_item(TAG_TOGGLE, &t(1), &c), look(true));
        assert_eq!(p.menu_hidden(&t(1), &c), OFF_DELETED.to_vec(), "still deleted: still no edit, reply...");
        assert!(p.menu_item_visible(TAG_TOGGLE, &t(1), &c), "and it can be turned back on");
        assert_eq!(p.on_menu_item(TAG_TOGGLE, &t(1), &c), look(false));
        assert!(p.on_menu_item(TAG_TOGGLE, &t(2), &c).is_empty(), "not deleted: nothing to toggle");
        // A clear still drops it, highlighted or not.
        p.on_menu_item(TAG_TOGGLE, &t(1), &c);
        assert_eq!(p.on_menu_item(TAG_MESSAGE, &t(1), &c), vec![drop_in(2, 1), reset(1)]);
        assert!(p.menu_hidden(&t(1), &c).is_empty() && !p.menu_item_visible(TAG_TOGGLE, &t(1), &c), "gone");
    }

    #[test]
    fn the_hover_toolbar_clears_history_like_vencord() {
        let p = MessageLogger::default();
        let c = cfg();
        create(&p, msg("1", "5", "a"));
        delete(&p, "1", &c);
        create(&p, msg("2", "5", "b"));
        edit(&p, "2", "b2");
        create(&p, msg("3", "5", "c"));
        let t = |id| target(MenuKind::Message, Some(id), Some(2), Some(3));
        // Vencord's doesMessageHaveHistory: deleted or edited, not an untouched one.
        assert!(p.hover_button_visible(TAG_HOVER_CLEAR, &t(1), &c), "deleted");
        assert!(p.hover_button_visible(TAG_HOVER_CLEAR, &t(2), &c), "edited");
        assert!(!p.hover_button_visible(TAG_HOVER_CLEAR, &t(3), &c), "no history");
        assert!(!p.hover_button_visible(TAG_HOVER_CLEAR, &t(99), &c), "unknown");
        assert!(!p.hover_button_visible(TAG_MESSAGE, &t(1), &c), "only its own button");
        // Clearing: a kept delete is dropped, an edited one keeps its text and loses its history.
        assert_eq!(p.on_hover_button(TAG_HOVER_CLEAR, &t(1), &c), vec![drop_in(2, 1), reset(1)]);
        assert_eq!(p.on_hover_button(TAG_HOVER_CLEAR, &t(2), &c), vec![reset(2)]);
        assert!(!p.hover_button_visible(TAG_HOVER_CLEAR, &t(1), &c) && !p.hover_button_visible(TAG_HOVER_CLEAR, &t(2), &c));
        assert!(p.on_hover_button(TAG_HOVER_CLEAR, &t(3), &c).is_empty(), "nothing to clear");
    }

    #[test]
    fn switched_off_it_leaves_discord_as_it_was() {
        let p = MessageLogger::default();
        let c = cfg();
        create(&p, msg("1", "5", "a"));
        delete(&p, "1", &c);
        create(&p, msg("2", "5", "b"));
        edit(&p, "2", "b2");
        // D25: kept deletes go (Discord would have dropped them), edits lose their lines.
        assert_eq!(p.undo(), vec![drop_in(2, 1), reset(1), reset(2)]);
        assert!(p.undo().is_empty(), "once");
    }

    #[test]
    fn unknown_targets_emit_nothing() {
        let p = seeded();
        let c = cfg();
        assert!(p.on_menu_item(TAG_MESSAGE, &target(MenuKind::Message, Some(99), Some(2), None), &c).is_empty());
        assert!(p.on_menu_item(TAG_CHANNEL, &target(MenuKind::Channel, None, Some(99), None), &c).is_empty());
        assert!(p.on_menu_item(TAG_GUILD, &target(MenuKind::Guild, None, None, Some(99)), &c).is_empty());
        assert!(p.on_menu_item(TAG_GUILD, &MenuSubject::default(), &c).is_empty());
        assert!(p.on_menu_item(0, &MenuSubject::default(), &c).is_empty());
        assert_eq!(p.log(Some(9)).altered.len(), 4);
    }

    #[test]
    fn menu_items_listed_per_kind() {
        use crate::core::{encode_tag, tests::FakeHost, MenuItem, Runtime};
        let mut rt = Runtime::new(vec![Box::new(MessageLogger::default())]);
        let mut host = FakeHost::default();
        assert!(rt.menu_items_for(MenuKind::Message).is_empty(), "not started");
        rt.set_enabled(&mut host, "MessageLogger", true);
        let item = |tag, label, style| MenuItem { plugin: "MessageLogger", tag: encode_tag(0, tag), label, style };
        assert_eq!(rt.menu_items_for(MenuKind::Message), vec![
            item(TAG_TOGGLE, "Toggle Deleted Highlight", TOGGLE_STYLE),
            item(TAG_MESSAGE, "Clear Message History", MESSAGE_STYLE),
        ], "Vencord's order");
        for (k, t) in [(MenuKind::Channel, TAG_CHANNEL), (MenuKind::User, TAG_USER), (MenuKind::GroupDm, TAG_GROUP_DM), (MenuKind::Guild, TAG_GUILD)] {
            assert_eq!(rt.menu_items_for(k), vec![item(t, "Clear Message Log", CHANNEL_STYLE)]);
        }
        let tag = encode_tag(0, TAG_MESSAGE);
        assert!(!rt.menu_item_visible(tag, &target(MenuKind::Message, Some(1), None, None)));
        assert!(rt.on_menu_item(tag, &target(MenuKind::Message, Some(1), None, None)).is_empty());
        assert_eq!(rt.menu_plan(&target(MenuKind::Message, Some(1), None, None)), crate::core::MenuPlan::default(), "nothing logged: the menu as Discord built it");
        // A kept delete: the toggle and the clear go in, Vencord's list comes out.
        rt.on_rewrite(encode_tag(0, 0), "MESSAGE_CREATE", &msg("1", "5", "a"), Some(9));
        rt.on_rewrite(encode_tag(0, 2), "MESSAGE_DELETE", &json!({"id": "1", "channel_id": "2"}), Some(9));
        let plan = rt.menu_plan(&target(MenuKind::Message, Some(1), Some(2), None));
        assert_eq!(plan.items.iter().map(|i| i.label).collect::<Vec<_>>(), ["Toggle Deleted Highlight", "Clear Message History"]);
        assert_eq!(plan.hide, OFF_DELETED.to_vec());
        rt.set_enabled(&mut host, "MessageLogger", false);
        assert!(rt.menu_items_for(MenuKind::Message).is_empty(), "stopped");
    }
}
