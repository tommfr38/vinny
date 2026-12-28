//! IgnoreActivities (port of Vencord's): chosen games and activities aren't shown in your status.
//! Which ones is decided here; taking them out of what Discord sends and shows is the loader's
//! (`ignore_activities.rs`). Research: `vault/Research/IgnoreActivities.md`.

use serde_json::{json, Value};

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub const NAME: &str = "IgnoreActivities";
pub const IMPORT: &str = "importCustomRPC";
pub const MODE: &str = "listMode";
pub const IDS: &str = "idsList";
/// Vencord's `ignoredActivities`, as JSON text: `[{id, name, type}]`. Changed with the eyes.
pub const IGNORED: &str = "ignoredActivities";
/// The switches, each with the kind of activity it hides (Discord's own numbers).
pub const KINDS: [(&str, u8); 5] = [("ignorePlaying", 0), ("ignoreStreaming", 1), ("ignoreListening", 2), ("ignoreWatching", 3), ("ignoreCompeting", 5)];
const PLAYING: u8 = 0;

pub struct IgnoreActivities;

impl Plugin for IgnoreActivities {
    fn name(&self) -> &'static str { NAME }
    fn description(&self) -> &'static str { "Ignore activities from showing up on your status ONLY. You can configure which ones are specifically ignored from the Registered Games tab, or use the general settings below" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("ignoreActivities") }
    fn options(&self) -> Vec<Opt> {
        let switch = |key, title, description| Opt { key, title, description, kind: OptKind::Bool(false) };
        vec![
            Opt { key: IMPORT, title: "Import CustomRPC", description: "Import the application id of the CustomRPC plugin to the filter list", kind: OptKind::Action },
            Opt { key: MODE, title: "List Mode", description: "Change the mode of the filter list", kind: OptKind::Select { options: &[("whitelist", "Whitelist"), ("blacklist", "Blacklist")], default: "whitelist" } },
            Opt { key: IDS, title: "Filter List", description: "Comma separated list of activity IDs to filter (Useful for filtering specific RPC activities and CustomRPC)", kind: OptKind::Text("") },
            switch(KINDS[0].0, "Ignore Playing", "Ignore all playing activities (These are usually game and RPC activities)"),
            switch(KINDS[1].0, "Ignore Streaming", "Ignore all streaming activities"),
            switch(KINDS[2].0, "Ignore Listening", "Ignore all listening activities (These are usually Spotify activities)"),
            switch(KINDS[3].0, "Ignore Watching", "Ignore all watching activities"),
            switch(KINDS[4].0, "Ignore Competing", "Ignore all competing activities (These are normally special game activities)"),
            Opt { key: IGNORED, title: "Ignored activities", description: "", kind: OptKind::Hidden("") },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("ignore-activities") }
}

/// A game chosen with an eye. `id`: the application's, else Discord's key of the game (its path
/// and name). No `Debug`: it names what you play.
#[derive(Clone, PartialEq)]
pub struct Ignored { pub id: String, pub name: String }

/// What is saved of the eyes.
pub fn ignored(saved: &str) -> Vec<Ignored> {
    let list: Vec<Value> = serde_json::from_str(saved).unwrap_or_default();
    list.iter().filter_map(|v| Some(Ignored { id: v["id"].as_str()?.into(), name: v["name"].as_str()?.into() })).collect()
}

/// A press of `game`'s eye.
pub fn toggled(saved: &str, game: &Ignored) -> String {
    let mut list = ignored(saved);
    let before = list.len();
    list.retain(|g| g.id != game.id);
    if list.len() == before { list.push(game.clone()); }
    if list.is_empty() { return String::new(); }
    Value::Array(list.iter().map(|g| json!({"id": g.id, "name": g.name, "type": 0})).collect()).to_string()
}

fn ids(list: &str) -> Vec<&str> {
    let mut all = vec![];
    for id in list.split(',').map(str::trim).filter(|id| !id.is_empty()) { if !all.contains(&id) { all.push(id); } }
    all
}

/// The filter list with CustomRPC's application id in it, or what Vencord says instead.
pub fn with_id(list: &str, id: &str) -> Result<String, &'static str> {
    let id = id.trim();
    if id.is_empty() { return Err("CustomRPC application ID is not set."); }
    let mut all = ids(list);
    if all.contains(&id) { return Err("CustomRPC application ID is already added."); }
    all.push(id);
    Ok(all.join(", "))
}

/// The settings, ready to be asked about each activity.
#[derive(Clone, Default, PartialEq)]
pub struct Rules { blacklist: bool, ids: Vec<u64>, kinds: u8, ignored: Vec<Ignored> }

impl Rules {
    /// `text` and `switch`: the plugin's settings by key.
    pub fn read(text: impl Fn(&str) -> String, switch: impl Fn(&str) -> bool) -> Rules {
        Rules {
            blacklist: text(MODE) == "blacklist",
            ids: ids(&text(IDS)).iter().filter_map(|id| id.parse().ok()).collect(),
            kinds: KINDS.iter().filter(|k| switch(k.0)).fold(0, |all, k| all | 1 << k.1),
            ignored: ignored(&text(IGNORED)),
        }
    }

    /// Whether an activity is kept out of your status. `app`: its application's id. `playing`
    /// etc. are Discord's own numbers; a custom status (4) has neither id nor switch.
    pub fn hides(&self, kind: u8, app: Option<u64>, name: &str) -> bool {
        // The list decides before the switches and the eyes, both ways.
        if app.is_some_and(|id| self.ids.contains(&id)) { return self.blacklist; }
        if kind < 8 && self.kinds & 1 << kind != 0 { return true; }
        self.ignored.iter().any(|g| match (g.id.parse::<u64>(), app) {
            (Ok(id), Some(app)) => id == app,
            // A game Discord has no id for is known by its name.
            (Err(_), None) => kind == PLAYING && g.name == name,
            _ => false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(mode: &str, list: &str, switches: &[&str], eyes: &str) -> Rules {
        Rules::read(|key| match key { MODE => mode, IDS => list, _ => eyes }.to_string(), |key| switches.contains(&key))
    }
    fn game(id: &str, name: &str) -> Ignored { Ignored { id: id.into(), name: name.into() } }

    #[test]
    fn nothing_is_hidden_by_default() {
        let r = rules("whitelist", "", &[], "");
        assert!((0..=255).all(|kind| !r.hides(kind, Some(5), "A") && !r.hides(kind, None, "A")));
        assert!(r == Rules::default());
    }

    #[test]
    fn each_switch_hides_its_kind_only() {
        for (key, kind) in KINDS {
            let r = rules("whitelist", "", &[key], "");
            assert_eq!((0..=5).filter(|&k| r.hides(k, None, "") && r.hides(k, Some(1), "")).collect::<Vec<_>>(), [kind]);
        }
        let all = rules("blacklist", "", &KINDS.map(|k| k.0), "");
        assert!(!all.hides(4, None, "Custom Status"), "a custom status always stays");
    }

    #[test]
    fn the_list_comes_first() {
        let eye = toggled("", &game("7", "A"));
        let white = rules("whitelist", " 7, x,7 , 8", &["ignorePlaying"], &eye);
        assert!(!white.hides(0, Some(7), "A") && !white.hides(0, Some(8), "B"), "listed: shown, whatever else is set");
        assert!(white.hides(0, Some(9), "C"));
        let black = rules("blacklist", "7", &[], "");
        assert!(black.hides(0, Some(7), "A") && black.hides(2, Some(7), "A") && !black.hides(0, Some(8), "B") && !black.hides(0, None, "A"));
    }

    #[test]
    fn an_eye_hides_its_game() {
        let saved = toggled(&toggled("", &game("7", "A")), &game("/games/b:B", "B"));
        let r = rules("whitelist", "", &[], &saved);
        assert!(r.hides(0, Some(7), "anything") && !r.hides(0, Some(8), "A") && !r.hides(0, None, "A"));
        assert!(r.hides(0, None, "B") && !r.hides(2, None, "B") && !r.hides(0, Some(8), "B"));
        let one = toggled(&saved, &game("7", "A"));
        assert!(ignored(&one) == [game("/games/b:B", "B")]);
        assert_eq!(toggled(&one, &game("/games/b:B", "B")), "");
        assert!(ignored("not json").is_empty() && ignored(r#"[{"id":1},3]"#).is_empty());
    }

    #[test]
    fn custom_rpcs_id_goes_on_the_list_once() {
        assert_eq!(with_id("", " 5 ").unwrap(), "5");
        assert_eq!(with_id(" 7,8 ,7,", "5").unwrap(), "7, 8, 5");
        assert_eq!(with_id("7, 5", "5"), Err("CustomRPC application ID is already added."));
        assert_eq!(with_id("7", ""), Err("CustomRPC application ID is not set."));
    }
}
