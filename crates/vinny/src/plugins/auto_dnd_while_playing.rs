//! AutoDNDWhilePlaying (port of Vencord's): your status while a game runs. The work is the
//! loader's (`auto_dnd.rs`); this file has the options and which games count.
//! Research: `vault/Research/AutoDNDWhilePlaying.md`.

use serde_json::{json, Map, Value};

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub const NAME: &str = "AutoDNDWhilePlaying";
pub const STATUS: &str = "statusToSet";
/// Vencord's `gameRules`, as JSON text: `{key: {name, rule}}`. Edited by the loader's list.
pub const RULES: &str = "gameRules";
/// In the order of Discord's own numbers for them (0 to 3).
pub const STATUSES: &[(&str, &str)] = &[("online", "Online"), ("idle", "Idle"), ("dnd", "Do Not Disturb"), ("invisible", "Invisible")];

pub struct AutoDndWhilePlaying;

impl Plugin for AutoDndWhilePlaying {
    fn name(&self) -> &'static str { NAME }
    fn description(&self) -> &'static str { "Automatically updates your online status when launching games" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("autoDndWhilePlaying") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: STATUS, title: "Status To Set", description: "Status to set while playing a game", kind: OptKind::Select { options: STATUSES, default: "dnd" } },
            Opt { key: RULES, title: "Game rules", description: "", kind: OptKind::Hidden("") },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("auto-dnd") }
}

/// A game as Discord lists it. No `Debug`: it names what you play.
#[derive(Clone, PartialEq)]
pub struct Game { pub id: Option<u64>, pub path: String, pub name: String }

impl Game {
    /// Vencord's key: the application's id, or path and name.
    pub fn key(&self) -> String {
        self.id.map_or_else(|| format!("{}:{}", self.path, self.name), |id| id.to_string())
    }
}

fn rules_of(saved: &str) -> Map<String, Value> { serde_json::from_str(saved).unwrap_or_default() }

/// The rule of a game: by its key, else by name (a registered game can stay without an id after
/// Discord starts reporting one).
fn rule_of<'a>(game: &Game, rules: &'a Map<String, Value>) -> Option<&'a str> {
    rules.get(&game.key()).or_else(|| rules.values().find(|r| r["name"] == game.name.as_str()))?["rule"].as_str()
}

/// Whether the games running now change your status.
pub fn applies(games: &[Game], saved: &str) -> bool {
    let rules = rules_of(saved);
    let running: Vec<_> = games.iter().map(|g| rule_of(g, &rules)).collect();
    if running.is_empty() || running.contains(&Some("block")) { return false; }
    let only_selected = rules.values().any(|r| r["rule"] == "set");
    !only_selected || running.contains(&Some("set"))
}

/// One line of the list in the settings.
#[derive(Clone, PartialEq)]
pub struct Row { pub key: String, pub name: String, pub registered: bool, pub rule: String }

/// The games with a rule and the registered ones whose name has `query` in it, by name.
pub fn rows(seen: &[Game], saved: &str, query: &str) -> Vec<Row> {
    let rules = rules_of(saved);
    let rule = |key: &str| rules.get(key).and_then(|r| r["rule"].as_str()).unwrap_or("default").to_string();
    let mut rows = std::collections::BTreeMap::new();
    for (key, r) in &rules {
        let name = r["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(key).to_string();
        rows.insert(key.clone(), Row { key: key.clone(), name, registered: false, rule: rule(key) });
    }
    for g in seen {
        let key = g.key();
        let name = if g.name.is_empty() { &g.path } else { &g.name }.clone();
        // A rule saved under the game's older key counts for it too ([`rule_of`]): one row, not two.
        rows.retain(|_, r: &mut Row| r.registered || r.name != name);
        rows.insert(key.clone(), Row { rule: rule_of(g, &rules).unwrap_or("default").into(), key, name, registered: true });
    }
    let query = query.trim().to_lowercase();
    let mut rows: Vec<_> = rows.into_values().filter(|r| r.name.to_lowercase().contains(&query)).collect();
    rows.sort_by_key(|r| r.name.to_lowercase());
    rows
}

/// The rules with this game's set to `rule` ("default" removes it). One under another key but
/// with its name goes as well: it would count for this game ([`rule_of`]).
pub fn with_rule(saved: &str, key: &str, name: &str, rule: &str) -> String {
    let mut rules = rules_of(saved);
    rules.retain(|k, r| k != key && (name.is_empty() || r["name"] != name));
    if rule != "default" { rules.insert(key.into(), json!({"name": name, "rule": rule})); }
    if rules.is_empty() { String::new() } else { Value::Object(rules).to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: Option<u64>, name: &str) -> Game { Game { id, path: format!("/games/{name}"), name: name.into() } }

    #[test]
    fn rules_decide_as_vencords_do() {
        let (a, b) = (game(Some(5), "A"), game(None, "B"));
        let both = [a.clone(), b.clone()];
        assert!(!applies(&[], "") && applies(&both, ""), "every game, by default");
        let blocked = with_rule("", &b.key(), "B", "block");
        assert!(!applies(&both, &blocked) && applies(&both[..1], &blocked));
        let set = with_rule("", "5", "A", "set");
        assert!(applies(&both, &set) && !applies(&both[1..], &set), "only the chosen ones");
        assert!(applies(&[game(None, "A")], &set), "the same game without its id");
        assert_eq!(with_rule(&set, "5", "A", "default"), "");
    }

    #[test]
    fn default_removes_the_rule_that_counts() {
        // Ruled while Discord had no id for it; now it has one.
        let (old, now) = (game(None, "A"), game(Some(5), "A"));
        for rule in ["set", "block"] {
            let saved = with_rule(&with_rule("", "9", "B", "block"), &old.key(), "A", rule);
            let list = rows(std::slice::from_ref(&now), &saved, "a");
            assert_eq!(list.iter().map(|r| (r.key.as_str(), r.registered, r.rule.as_str())).collect::<Vec<_>>(), [("5", true, rule)], "one row, with the rule that counts");
            let after = with_rule(&saved, &list[0].key, &list[0].name, "default");
            assert!(applies(&[now.clone()], &after) && applies(&[old.clone()], &after));
            assert_eq!(rules_of(&after).keys().collect::<Vec<_>>(), ["9"], "the other game's rule stays");
        }
        assert_eq!(with_rule(&with_rule("", "k", "", "set"), "other", "", "default"), with_rule("", "k", "", "set"), "no name says nothing");
    }

    #[test]
    fn the_list_has_ruled_and_registered_games_by_name() {
        let saved = with_rule("", "9", "zed", "block");
        let seen = [game(Some(5), "Beta"), game(None, "alpha")];
        let list = rows(&seen, &saved, "");
        assert_eq!(list.iter().map(|r| (r.name.as_str(), r.registered, r.rule.as_str())).collect::<Vec<_>>(),
            [("alpha", true, "default"), ("Beta", true, "default"), ("zed", false, "block")]);
        assert_eq!(rows(&seen, &saved, " ALP").len(), 1);
        assert!(rows(&seen, "not json", "zed").is_empty());
    }
}
