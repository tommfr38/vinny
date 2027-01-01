//! SpotifyShareCommands (port of Vencord's): /track, /album and /artist send a link
//! to what you're listening to on Spotify. Phoenix has no Spotify store for
//! plugins, so Vinny reads your Spotify activity from your own sessions.

use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, Outcome, Param, ParamKind, Place, Plugin};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track { pub track: String, pub album: Option<String>, pub artist: Option<String> }

/// The Spotify activity in a list of activities.
pub fn spotify(activities: &Value) -> Option<Track> {
    let a = activities.as_array()?.iter().find(|a| {
        a.get("party").and_then(|p| p.get("id")).and_then(Value::as_str).is_some_and(|id| id.starts_with("spotify:"))
            || a.get("name").and_then(Value::as_str) == Some("Spotify") && a.get("type").and_then(Value::as_u64) == Some(2)
    })?;
    let meta = a.get("metadata");
    Some(Track {
        track: a.get("sync_id")?.as_str()?.into(),
        album: meta.and_then(|m| m.get("album_id")).and_then(Value::as_str).map(str::to_string),
        artist: meta.and_then(|m| m.get("artist_ids")).and_then(|ids| ids.get(0)).and_then(Value::as_str).map(str::to_string),
    })
}

#[derive(Default)]
pub struct SpotifyShareCommands {
    /// By account: another one without Spotify says nothing about this one's.
    now: RefCell<BTreeMap<Option<u64>, Track>>,
}

impl Plugin for SpotifyShareCommands {
    fn name(&self) -> &'static str { "SpotifyShareCommands" }
    fn description(&self) -> &'static str { "Share your current Spotify track, album or artist with /track, /album and /artist" }
    fn category(&self) -> Category { Category::Fun }
    fn vencord(&self) -> Option<&'static str> { Some("spotifyShareCommands") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.subscribe(1, "READY")?;
        ctx.subscribe(2, "SESSIONS_REPLACE")?;
        let message = [Param { name: "message", description: "A message to send before the link", kind: ParamKind::Text, required: false }];
        ctx.command(0, "track", "Share your current Spotify track in chat", &message)?;
        ctx.command(1, "album", "Share your current Spotify album in chat", &message)?;
        ctx.command(2, "artist", "Share your current Spotify artist in chat", &message)
    }
    fn stop(&mut self) { self.now.borrow_mut().clear(); }
    fn on_gateway(&self, _: u16, event: &str, d: &Value, me: Option<u64>, _: &Config) -> Vec<Effect> {
        let sessions = if event == "READY" { d.get("sessions") } else { Some(d) };
        let found = sessions.and_then(Value::as_array).into_iter().flatten().find_map(|s| spotify(s.get("activities")?));
        let mut now = self.now.borrow_mut();
        match found { Some(t) => now.insert(me, t), None => now.remove(&me) };
        vec![]
    }
    fn on_command(&self, tag: u16, args: &Value, _: Place, _: &Config) -> Outcome {
        let Some(t) = self.now.borrow().values().next().cloned() else { return Outcome::Reply("You're not listening to any music.".into()) };
        let link = match tag {
            0 => Some(format!("https://open.spotify.com/track/{}", t.track)),
            1 => t.album.map(|a| format!("https://open.spotify.com/album/{a}")),
            _ => t.artist.map(|a| format!("https://open.spotify.com/artist/{a}")),
        };
        let message = args.get("message").and_then(Value::as_str);
        link.map_or_else(
            || Outcome::Reply("Failed to find the track on spotify.".into()),
            |link| Outcome::Send(message.map_or_else(|| link.clone(), |m| format!("{m} {link}"))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shares_what_you_listen_to() {
        let owned = SpotifyShareCommands::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        assert!(matches!(p.on_command(0, &Value::Null, Place::default(), &cfg), Outcome::Reply(_)));
        p.on_gateway(0, "SESSIONS_REPLACE", &json!([{"activities": []}, {"activities": [{"name": "Spotify", "type": 2, "sync_id": "T1", "party": {"id": "spotify:5"}, "metadata": {"album_id": "A1", "artist_ids": ["R1", "R2"]}}]}]), None, &cfg);
        let send = |tag| match p.on_command(tag, &Value::Null, Place::default(), &cfg) { Outcome::Send(s) => s, _ => panic!() };
        assert_eq!((send(0), send(1), send(2)), ("https://open.spotify.com/track/T1".into(), "https://open.spotify.com/album/A1".into(), "https://open.spotify.com/artist/R1".into()));
        let with = p.on_command(0, &json!({"message": "listen"}), Place::default(), &cfg);
        assert_eq!(with, Outcome::Send("listen https://open.spotify.com/track/T1".into()));
        p.on_gateway(0, "SESSIONS_REPLACE", &json!([{"activities": []}]), None, &cfg);
        assert!(matches!(p.on_command(0, &Value::Null, Place::default(), &cfg), Outcome::Reply(_)), "stopped");
    }

    #[test]
    fn an_account_without_spotify_leaves_the_others_track() {
        let owned = SpotifyShareCommands::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::default();
        let playing = json!([{"activities": [{"name": "Spotify", "type": 2, "sync_id": "T1"}]}]);
        p.on_gateway(1, "READY", &json!({"sessions": playing}), Some(1), &cfg);
        p.on_gateway(1, "READY", &json!({"sessions": []}), Some(2), &cfg);
        let track = || p.on_command(0, &Value::Null, Place::default(), &cfg);
        assert_eq!(track(), Outcome::Send("https://open.spotify.com/track/T1".into()));
        p.on_gateway(2, "SESSIONS_REPLACE", &json!([]), Some(1), &cfg);
        assert!(matches!(track(), Outcome::Reply(_)));
    }
}
