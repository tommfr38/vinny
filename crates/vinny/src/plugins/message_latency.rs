//! MessageLatency (port of Vencord's, by arHSM): three small bars before the name on messages that
//! took a while to send, from the sender's nonce to the server's message id. Only messages that
//! came through the gateway while the plugin is on have a nonce. The host draws them
//! ([`shown`], [`Settings`] in the tweak's id).

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin};

const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;

/// When a snowflake was made, in Unix ms.
pub fn snowflake_ms(id: u64) -> u64 { (id >> 22) + DISCORD_EPOCH_MS }

/// Old Discord Android clients count from another year: their nonces are 17 days off.
const KOTLIN_DELAY: i64 = 1_471_228_928;
const DAY: i64 = 86_400_000;
/// From here on nobody waited: the sender's clock is wrong.
const TROLL_LIMIT: i64 = 120_000;
const KEEP: usize = 2_000;

/// What one message said of itself.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sent { nonce: u64, mine: bool }

/// The last [`KEEP`] with a nonce. Not the plugin's own: the host reads it as it draws.
static SEEN: Mutex<Option<(HashMap<u64, Sent>, VecDeque<u64>)>> = Mutex::new(None);

/// The options, as the host gets them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings { pub latency: f64, pub kotlin: bool, pub millis: bool, pub ignore_self: bool }

impl Settings {
    fn of(c: &Config) -> Settings {
        // Saved as text; the command line saves a number.
        let latency = c.get("latency").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).filter(|l: &f64| l.is_finite()).unwrap_or(2.0);
        Settings { latency: latency.max(0.0), kotlin: c.bool("detectDiscordKotlin"), millis: c.bool("showMillis"), ignore_self: c.bool("ignoreSelf") }
    }
    /// The tweak that asks the host for these.
    pub fn tweak(&self) -> String { format!("message-latency:{}:{}:{}:{}", self.latency, self.kotlin, self.millis, self.ignore_self) }
    pub fn from_tweak(id: &str) -> Option<Settings> {
        let mut parts = id.strip_prefix("message-latency:")?.split(':');
        let latency = parts.next()?.parse().ok()?;
        let mut yes = || parts.next()?.parse().ok();
        Some(Settings { latency, kotlin: yes()?, millis: yes()?, ignore_self: yes()? })
    }
}

/// The three bars' colours, by Discord's names, and the tooltip.
#[derive(Clone, Debug, PartialEq)]
pub struct Indicator { pub fill: [&'static str; 3], pub tooltip: String }

/// The indicator of a message, if it has one.
pub fn shown(message: u64, s: &Settings) -> Option<Indicator> {
    let sent = *SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.0.get(&message)?;
    if s.ignore_self && sent.mine { return None; }
    indicator(message, sent.nonce, s)
}

fn indicator(id: u64, nonce: u64, s: &Settings) -> Option<Indicator> {
    let mut delta = (id >> 22) as i64 - (nonce >> 22) as i64;
    // JavaScript's `Math.round`: a half goes up.
    if !s.millis { delta = (delta + 500).div_euclid(1000) * 1000; }
    let mut kotlin = false;
    if -delta >= KOTLIN_DELAY - DAY {
        kotlin = s.kotlin;
        delta += KOTLIN_DELAY;
    }
    let (abs, ahead, limit) = (delta.abs(), delta < 0, s.latency * 1000.0);
    let late = abs as f64 >= limit;
    if !late && !kotlin { return None; }
    let fill = if kotlin { ["status-positive", "status-positive", "text-muted"] }
        else if delta >= TROLL_LIMIT || ahead { ["text-muted"; 3] }
        else if delta as f64 >= limit * 2.0 { ["status-danger", "text-muted", "text-muted"] }
        else { ["status-warning", "status-warning", "text-muted"] };
    const ANDROID: &str = "User is suspected to be on an old Discord Android client";
    let tooltip = if late {
        let time = words(abs, s.millis);
        let said = if ahead { format!("This user's clock is {time} ahead.") } else { format!("This message was sent with a delay of {time}.") };
        if kotlin { format!("{said} {ANDROID}.") } else { said }
    } else { ANDROID.into() };
    Some(Indicator { fill, tooltip })
}

fn words(ms: i64, millis: bool) -> String {
    let mut out = String::new();
    for (n, unit) in [(ms / DAY, "day"), (ms / 3_600_000 % 24, "hour"), (ms / 60_000 % 60, "minute"), (ms / 1000 % 60, "second"), (ms % 1000, "millisecond")] {
        if n == 0 { continue; }
        if !out.is_empty() { out += if unit == if millis { "millisecond" } else { "second" } { " and " } else { " " }; }
        out += &format!("{n} {unit}{}", if n > 1 { "s" } else { "" });
    }
    if out.is_empty() { "0 seconds".into() } else { out }
}

/// A message's id and [`Sent`]; none without a snowflake for a nonce, and none of a bot.
fn read(d: &Value, me: Option<u64>) -> Option<(u64, Sent)> {
    let id = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
    if d["author"]["bot"].as_bool() == Some(true) { return None; }
    Some((id(&d["id"])?, Sent { nonce: id(&d["nonce"])?, mine: me.is_some() && id(&d["author"]["id"]) == me }))
}

pub struct MessageLatency;

impl Plugin for MessageLatency {
    fn name(&self) -> &'static str { "MessageLatency" }
    fn description(&self) -> &'static str { "Displays an indicator for messages that took ≥n seconds to send" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("messageLatency") }
    fn options(&self) -> Vec<Opt> {
        vec![
            // Text: the settings page can't edit an `OptKind::Number`.
            Opt { key: "latency", title: "Latency", description: "Threshold in seconds for latency indicator", kind: OptKind::Text("2") },
            Opt { key: "detectDiscordKotlin", title: "Detect Discord Kotlin", description: "Detect old Discord Android clients", kind: OptKind::Bool(true) },
            Opt { key: "showMillis", title: "Show Millis", description: "Show milliseconds", kind: OptKind::Bool(false) },
            Opt { key: "ignoreSelf", title: "Ignore Self", description: "Don't add indicator to your own messages", kind: OptKind::Bool(false) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.subscribe(1, "MESSAGE_CREATE")?;
        let settings = Settings::of(ctx.config);
        ctx.tweak(&settings.tweak())
    }
    // What was seen stays: a changed option stops and starts the plugin.
    fn on_gateway(&self, _: u16, _: &str, d: &Value, me: Option<u64>, cfg: &Config) -> Vec<Effect> {
        let Some((id, sent)) = read(d, me) else { return vec![] };
        {
            let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
            let (by_id, order) = seen.get_or_insert_with(Default::default);
            if by_id.insert(id, sent).is_none() { order.push_back(id); }
            while order.len() > KEEP { if let Some(old) = order.pop_front() { by_id.remove(&old); } }
        }
        // Discord may have drawn it already.
        if shown(id, &Settings::of(cfg)).is_some() { vec![Effect::Redraw(Some(id))] } else { vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};
    use serde_json::json;

    const ON: Settings = Settings { latency: 2.0, kotlin: true, millis: false, ignore_self: false };
    /// Sent at `sent`, there at `made` (ms).
    fn at(made: i64, sent: i64, s: Settings) -> Option<Indicator> { indicator((made as u64) << 22, (sent as u64) << 22, &s) }
    const T: i64 = 345_000_000_000;

    #[test]
    fn bars_and_tooltip_are_vencords() {
        assert_eq!(at(T + 1_499, T, ON), None);
        let i = at(T + 1_500, T, ON).unwrap();
        assert_eq!((i.fill, i.tooltip.as_str()), (["status-warning", "status-warning", "text-muted"], "This message was sent with a delay of 2 seconds."));
        assert_eq!(at(T + 4_000, T, ON).unwrap().fill, ["status-danger", "text-muted", "text-muted"]);
        let troll = at(T + 125_000, T, ON).unwrap();
        assert_eq!((troll.fill, troll.tooltip.as_str()), (["text-muted"; 3], "This message was sent with a delay of 2 minutes and 5 seconds."));
        let ahead = at(T, T + 3_000, ON).unwrap();
        assert_eq!((ahead.fill, ahead.tooltip.as_str()), (["text-muted"; 3], "This user's clock is 3 seconds ahead."));
        assert_eq!(at(T, T + 2_500, ON).unwrap().tooltip, "This user's clock is 2 seconds ahead.", "Math.round(-2.5) is -2");
        let millis = Settings { millis: true, ..ON };
        assert_eq!(at(T + 1_999, T, millis), None);
        assert_eq!(at(T + 2_001, T, millis).unwrap().tooltip, "This message was sent with a delay of 2 seconds and 1 millisecond.");
        assert_eq!(at(T, T, Settings { latency: 0.0, ..ON }).unwrap().tooltip, "This message was sent with a delay of 0 seconds.");
    }

    #[test]
    fn an_old_android_client_is_known_by_its_seventeen_days() {
        let i = at(T, T + KOTLIN_DELAY, ON).unwrap();
        assert_eq!((i.fill, i.tooltip.as_str()), (["status-positive", "status-positive", "text-muted"], "User is suspected to be on an old Discord Android client"));
        assert_eq!(at(T + 3_000, T + KOTLIN_DELAY, Settings { millis: true, ..ON }).unwrap().tooltip,
            "This message was sent with a delay of 3 seconds. User is suspected to be on an old Discord Android client.");
        assert_eq!(at(T, T + KOTLIN_DELAY, Settings { kotlin: false, ..ON }), None, "in time, and not looked for");
        assert_eq!(words(2 * DAY + 3_600_000 + 60_000 + 1_000, false), "2 days 1 hour 1 minute and 1 second");
    }

    #[test]
    fn messages_from_the_gateway_are_remembered_and_the_host_gets_the_options() {
        let p = MessageLatency;
        let cfg = Config::new(&p.options(), None);
        let id = |ms: i64| ((ms as u64) << 22 | 77).to_string();
        let message = |made: i64, nonce: Value, author: Value| json!({ "id": id(made), "nonce": nonce, "author": author });
        let (slow, number) = ((T as u64 + 5_000) << 22 | 77, (T as u64 + 6_000) << 22 | 77);
        assert_eq!(p.on_gateway(1, "", &message(T + 5_000, json!(id(T)), json!({"id": "5"})), Some(5), &cfg), [Effect::Redraw(Some(slow))]);
        assert!(shown(slow, &ON).is_some() && shown(slow, &Settings { ignore_self: true, ..ON }).is_none(), "your own");
        assert_eq!(p.on_gateway(1, "", &message(T + 6_000, json!((T as u64) << 22), json!({"id": "6"})), Some(5), &cfg), [Effect::Redraw(Some(number))]);
        assert!(shown(number, &Settings { ignore_self: true, ..ON }).is_some());
        for (nonce, author) in [(json!(id(T)), json!({"id": "6", "bot": true})), (json!("hello"), json!({"id": "6"})), (Value::Null, json!({"id": "6"}))] {
            assert!(p.on_gateway(1, "", &message(T + 7_000, nonce, author), Some(5), &cfg).is_empty());
        }
        assert_eq!(shown((T as u64 + 7_000) << 22 | 77, &ON), None);

        let mut rt = Runtime::new(vec![Box::new(MessageLatency)]);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "MessageLatency", true);
        rt.set_option(&mut host, "MessageLatency", "latency", json!(0.5));
        assert_eq!(host.tweaks.iter().map(|t| Settings::from_tweak(t).unwrap()).collect::<Vec<_>>(), [ON, Settings { latency: 0.5, ..ON }]);
        assert!(shown(slow, &ON).is_some(), "a changed option forgets nothing");
        assert!(Settings::from_tweak("message-latency:x:true:true:true").is_none() && Settings::from_tweak("no-f1").is_none());
    }
}
