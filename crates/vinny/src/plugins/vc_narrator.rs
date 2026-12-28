//! VcNarrator (port of Vencord's): says who joins, leaves or moves in your voice channel, and that
//! you muted or deafened yourself. The loader follows the voice states and speaks (`narrator.rs`);
//! this has the settings and makes the text.

use std::sync::LazyLock;

use fancy_regex::Regex;
use serde_json::{json, Value};

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

pub struct VcNarrator;

/// What can be said: the name of its setting without "Message", as Vencord's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said { Join, Leave, Move, Mute, Unmute, Deafen, Undeafen }

impl Said {
    fn key(self) -> &'static str {
        match self {
            Said::Join => "joinMessage", Said::Leave => "leaveMessage", Said::Move => "moveMessage", Said::Mute => "muteMessage",
            Said::Unmute => "unmuteMessage", Said::Deafen => "deafenMessage", Said::Undeafen => "undeafenMessage",
        }
    }
    /// What a "Play Example Sounds" button says.
    pub fn of_button(key: &str) -> Option<Said> {
        Some(match key {
            "playJoin" => Said::Join, "playLeave" => Said::Leave, "playMove" => Said::Move, "playMute" => Said::Mute,
            "playUnmute" => Said::Unmute, "playDeafen" => Said::Deafen, "playUndeafen" => Said::Undeafen,
            _ => return None,
        })
    }
}

/// Who and where. Empty: not said (your own name, unless you want it).
#[derive(Clone, Default)]
pub struct Names { pub user: String, pub display: String, pub nick: String, pub channel: String }

#[derive(Clone, PartialEq)]
pub struct Settings { said: Value, pub voice: String, pub volume: f32, pub rate: f32, pub own_name: bool, latin: bool }

/// A number from its text box.
fn number(v: &Value, default: f64, from: f64, to: f64) -> f64 {
    let value = v.as_f64().or_else(|| v.as_str()?.trim().parse().ok());
    value.filter(|v| v.is_finite()).unwrap_or(default).clamp(from, to)
}

const PREFIX: &str = "vc-narrator:";

/// The plugin's tweak: its options as JSON after [`PREFIX`].
fn tweak(cfg: &Config) -> String {
    let keys = ["voice", "volume", "rate", "sayOwnName", "latinOnly", "joinMessage", "leaveMessage", "moveMessage", "muteMessage", "unmuteMessage", "deafenMessage", "undeafenMessage"];
    let options: serde_json::Map<String, Value> = keys.iter().filter_map(|k| Some((k.to_string(), cfg.get(k)?.clone()))).collect();
    format!("{PREFIX}{}", json!(options))
}

pub fn settings(id: &str) -> Option<Settings> {
    let said: Value = serde_json::from_str(id.strip_prefix(PREFIX)?).ok()?;
    Some(Settings {
        voice: said["voice"].as_str().unwrap_or("").trim().into(),
        volume: number(&said["volume"], 1.0, 0.0, 1.0) as f32,
        rate: number(&said["rate"], 1.0, 0.1, 10.0) as f32,
        own_name: said["sayOwnName"].as_bool().unwrap_or(false),
        latin: said["latinOnly"].as_bool().unwrap_or(false),
        said,
    })
}

impl Settings {
    /// Vencord's `clean`. The text is in its NFKC form already (the loader has macOS do that).
    fn clean(&self, text: &str) -> String {
        static ALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}\p{P}\s]").unwrap());
        static LATIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{Latin}\p{N}\p{P}\s]").unwrap());
        static LINES: LazyLock<Regex> = LazyLock::new(|| Regex::new("_{2,}").unwrap());
        let kept = if self.latin { &LATIN } else { &ALL }.replace_all(text, "");
        LINES.replace_all(&kept, "_").trim().to_string()
    }

    /// What is spoken. Empty: nothing.
    pub fn text(&self, said: Said, names: &Names) -> String {
        let or = |text: &str, instead: &str| { let clean = self.clean(text); if clean.is_empty() { instead.to_string() } else { clean } };
        let person = |name: &str| or(name, if name.is_empty() { "" } else { "Someone" });
        self.said[said.key()].as_str().unwrap_or("")
            .replace("{{USER}}", &person(&names.user))
            .replace("{{CHANNEL}}", &or(&names.channel, "channel"))
            .replace("{{DISPLAY_NAME}}", &person(&names.display))
            .replace("{{NICKNAME}}", &person(&names.nick))
    }
}

/// What a change of a voice state is, and the channel it is about. `old`, `new`: where they were
/// and are.
pub fn moved(old: Option<u64>, new: Option<u64>) -> Option<(Said, u64)> {
    match (old, new) {
        (old, new) if old == new => None,
        (None, Some(new)) => Some((Said::Join, new)),
        (Some(_), Some(new)) => Some((Said::Move, new)),
        (Some(old), None) => Some((Said::Leave, old)),
        (None, None) => None,
    }
}

impl Plugin for VcNarrator {
    fn name(&self) -> &'static str { "VcNarrator" }
    fn description(&self) -> &'static str { "Announces when users join, leave, or move voice channels via narrator" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("vcNarrator") }
    fn options(&self) -> Vec<Opt> {
        let text = |key, title, description, default| Opt { key, title, description, kind: OptKind::Text(default) };
        let button = |key, title| Opt { key, title, description: "", kind: OptKind::Action };
        vec![
            text("voice", "Voice", "Name of an installed macOS voice, such as Samantha. Empty: the system's", ""),
            text("volume", "Volume", "Narrator Volume, 0 to 1", "1"),
            text("rate", "Rate", "Narrator Speed, 0.1 to 10", "1"),
            Opt { key: "sayOwnName", title: "Say Own Name", description: "Say own name", kind: OptKind::Bool(false) },
            Opt { key: "latinOnly", title: "Latin Only", description: "Strip non latin characters from names before saying them", kind: OptKind::Bool(false) },
            text("joinMessage", "Join Message", "{{USER}}, {{DISPLAY_NAME}}, {{NICKNAME}} and {{CHANNEL}} are filled in. Empty: not said", "{{USER}} joined"),
            text("leaveMessage", "Leave Message", "Leave Message", "{{USER}} left"),
            text("moveMessage", "Move Message", "Move Message", "{{USER}} moved to {{CHANNEL}}"),
            text("muteMessage", "Mute Message", "Mute Message (only self for now)", "{{USER}} muted"),
            text("unmuteMessage", "Unmute Message", "Unmute Message (only self for now)", "{{USER}} unmuted"),
            text("deafenMessage", "Deafen Message", "Deafen Message (only self for now)", "{{USER}} deafened"),
            text("undeafenMessage", "Undeafen Message", "Undeafen Message (only self for now)", "{{USER}} undeafened"),
            button("playJoin", "Play Example: Join"),
            button("playLeave", "Play Example: Leave"),
            button("playMove", "Play Example: Move"),
            button("playMute", "Play Example: Mute"),
            button("playUnmute", "Play Example: Unmute"),
            button("playDeafen", "Play Example: Deafen"),
            button("playUndeafen", "Play Example: Undeafen"),
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = tweak(ctx.config);
        ctx.tweak(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(changes: &[(&str, Value)]) -> Settings {
        let mut c = Config::new(&VcNarrator.options(), None);
        for (key, value) in changes { c.set(key, value.clone()); }
        settings(&tweak(&c)).unwrap()
    }

    #[test]
    fn the_text_is_vencords() {
        let s = with(&[]);
        assert_eq!((s.volume, s.rate, s.own_name, s.voice.as_str()), (1.0, 1.0, false, ""));
        let names = |user: &str, channel: &str| Names { user: user.into(), channel: channel.into(), ..Names::default() };
        assert_eq!(s.text(Said::Join, &names("a__b 🎉", "x")), "a_b joined");
        assert_eq!(s.text(Said::Move, &names("🎉", "🎉")), "Someone moved to channel");
        assert_eq!(s.text(Said::Mute, &names("", "x")), " muted", "your own name isn't said");
        assert_eq!(s.text(Said::Leave, &names("Жук", "")), "Жук left");
        assert_eq!(with(&[("latinOnly", json!(true))]).text(Said::Leave, &names("Жук é", "")), "é left");
        assert_eq!(with(&[("joinMessage", json!(""))]).text(Said::Join, &names("a", "x")), "");
    }

    #[test]
    fn numbers_stay_in_range() {
        let s = with(&[("volume", json!("0.25")), ("rate", json!("99"))]);
        assert_eq!((s.volume, s.rate), (0.25, 10.0));
        assert_eq!(with(&[("volume", json!("loud"))]).volume, 1.0);
        assert!(settings("vc-narrator").is_none());
    }

    #[test]
    fn a_change_of_channel_is_told_apart() {
        assert_eq!(moved(None, Some(1)), Some((Said::Join, 1)));
        assert_eq!(moved(Some(1), Some(2)), Some((Said::Move, 2)));
        assert_eq!(moved(Some(1), None), Some((Said::Leave, 1)));
        assert_eq!((moved(Some(1), Some(1)), moved(None, None)), (None, None));
    }

    #[test]
    fn every_button_plays_something() {
        let buttons: Vec<_> = VcNarrator.options().into_iter().filter(|o| o.kind == OptKind::Action).collect();
        assert_eq!(buttons.len(), 7);
        assert!(buttons.iter().all(|b| Said::of_button(b.key).is_some()));
    }
}
