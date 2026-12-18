//! ReadAllNotificationsButton (port of Vencord's): `/read-all` marks every server
//! channel as read at once. (A slash command, since Phoenix has no plugin button
//! above the server list.)

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::{json, Value};

use crate::core::{Category, Config, Ctx, Effect, HttpMethod, Outcome, Place, Plugin, Then};

/// Discord takes at most this many channels per bulk ack.
const BATCH: usize = 100;

fn snow(v: Option<&Value>) -> Option<u64> { v?.as_str()?.parse().ok() }

#[derive(Default)]
struct Unread {
    /// server channel → newest message id
    latest: HashMap<u64, u64>,
    /// channel → last read message id
    read: HashMap<u64, u64>,
}

#[derive(Default)]
pub struct ReadAllNotifications { state: RefCell<Unread> }

impl ReadAllNotifications {
    fn learn_guild(&self, g: &Value) {
        let mut s = self.state.borrow_mut();
        for c in g.get("channels").and_then(Value::as_array).into_iter().flatten().chain(g.get("threads").and_then(Value::as_array).into_iter().flatten()) {
            if let (Some(id), Some(last)) = (snow(c.get("id")), snow(c.get("last_message_id"))) { s.latest.insert(id, last); }
        }
    }

    /// Unread server channels as (channel, newest message), oldest first.
    pub fn unread(&self) -> Vec<(u64, u64)> {
        let s = self.state.borrow();
        let mut out: Vec<_> = s.latest.iter().filter(|(c, last)| s.read.get(c).is_none_or(|r| r < last)).map(|(c, l)| (*c, *l)).collect();
        out.sort_unstable();
        out
    }
}

fn done(status: u16, _: &str) -> Outcome {
    if (200..300).contains(&status) { Outcome::Reply("Marked everything as read.".into()) } else { Outcome::Reply(format!("Discord said no ({status}).")) }
}

impl Plugin for ReadAllNotifications {
    fn name(&self) -> &'static str { "ReadAllNotificationsButton" }
    fn description(&self) -> &'static str { "/read-all marks every server as read" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("readAllNotificationsButton") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (i, e) in ["READY", "GUILD_CREATE", "MESSAGE_CREATE", "MESSAGE_ACK", "CHANNEL_CREATE"].iter().enumerate() { ctx.subscribe(i as u16 + 1, e)?; }
        ctx.command(0, "read-all", "Mark every server channel as read", &[])
    }
    fn stop(&mut self) { *self.state.borrow_mut() = Unread::default(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, _me: Option<u64>, _: &Config) -> Vec<Effect> {
        match event {
            "READY" => {
                for g in d.get("guilds").and_then(Value::as_array).into_iter().flatten() { self.learn_guild(g); }
                let rs = d.get("read_state");
                let entries = rs.and_then(|r| r.get("entries")).or(rs).and_then(Value::as_array);
                let mut s = self.state.borrow_mut();
                for e in entries.into_iter().flatten() {
                    if let (Some(c), Some(m)) = (snow(e.get("id")), snow(e.get("last_message_id"))) { s.read.insert(c, m); }
                }
            }
            "GUILD_CREATE" => self.learn_guild(d),
            // Only server messages: DMs aren't "server notifications".
            "MESSAGE_CREATE" if d.get("guild_id").is_some() => {
                if let (Some(c), Some(m)) = (snow(d.get("channel_id")), snow(d.get("id"))) { self.state.borrow_mut().latest.insert(c, m); }
            }
            "MESSAGE_ACK" => {
                if let (Some(c), Some(m)) = (snow(d.get("channel_id")), snow(d.get("message_id"))) { self.state.borrow_mut().read.insert(c, m); }
            }
            "CHANNEL_CREATE" if d.get("guild_id").is_some() => {
                if let (Some(c), Some(m)) = (snow(d.get("id")), snow(d.get("last_message_id"))) { self.state.borrow_mut().latest.insert(c, m); }
            }
            _ => {}
        }
        vec![]
    }
    fn on_command(&self, _: u16, _: &Value, _: Place, _: &Config) -> Outcome {
        let unread = self.unread();
        if unread.is_empty() { return Outcome::Reply("Nothing unread.".into()); }
        let batch: Vec<Value> = unread.iter().take(BATCH).map(|(c, m)| json!({ "channel_id": c.to_string(), "message_id": m.to_string(), "read_state_type": 0 })).collect();
        // Assume success locally, so running it again moves on to the next batch.
        {
            let mut s = self.state.borrow_mut();
            for (c, m) in unread.iter().take(BATCH) { s.read.insert(*c, *m); }
        }
        let more = unread.len() > BATCH;
        Outcome::Request {
            method: HttpMethod::Post,
            path: "/read-states/ack-bulk".into(),
            body: Some(json!({ "read_states": batch }).to_string()),
            then: if more { Then(|s, b| match done(s, b) { Outcome::Reply(t) if (200..300).contains(&s) => Outcome::Reply(format!("{t} (Run /read-all again for the rest.)")), o => o }) } else { Then(done) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acks_only_unread_server_channels() {
        let owned = ReadAllNotifications::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        p.on_gateway(0, "READY", &json!({
            "guilds": [{"channels": [{"id": "10", "last_message_id": "100"}, {"id": "11", "last_message_id": "200"}, {"id": "12"}]}],
            "read_state": {"entries": [{"id": "10", "last_message_id": "100"}, {"id": "11", "last_message_id": "150"}]},
        }), None, &cfg);
        p.on_gateway(0, "MESSAGE_CREATE", &json!({"guild_id": "1", "channel_id": "10", "id": "101"}), None, &cfg);
        p.on_gateway(0, "MESSAGE_CREATE", &json!({"channel_id": "99", "id": "5"}), None, &cfg); // a DM
        assert_eq!(owned.unread(), vec![(10, 101), (11, 200)]);
        let Outcome::Request { method, path, body, then } = p.on_command(0, &json!({}), Place::default(), &cfg) else { panic!() };
        assert_eq!((method, path.as_str()), (HttpMethod::Post, "/read-states/ack-bulk"));
        assert!(body.unwrap().contains(r#"{"channel_id":"11","message_id":"200","read_state_type":0}"#));
        assert_eq!((then.0)(204, ""), Outcome::Reply("Marked everything as read.".into()));
        assert_eq!(p.on_command(0, &json!({}), Place::default(), &cfg), Outcome::Reply("Nothing unread.".into()));
    }
}
