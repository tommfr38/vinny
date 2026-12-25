//! ReplaceGoogleSearch (port of Vencord's, by Moxxie and Ethan): other search engines in the
//! place of "Search with Google" on selected text. The host draws it (`menu_plugins.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};
use crate::plugins::reverse_image_search::encode;

pub const ENGINES: [(&str, &str); 11] = [
    ("Google", "https://www.google.com/search?q="),
    ("DuckDuckGo", "https://duckduckgo.com/?q="),
    ("Brave", "https://search.brave.com/search?q="),
    ("Bing", "https://www.bing.com/search?q="),
    ("Yahoo", "https://search.yahoo.com/search?p="),
    ("Yandex", "https://yandex.com/search/?text="),
    ("GitHub", "https://github.com/search?q="),
    ("Reddit", "https://www.reddit.com/search?q="),
    ("Wikipedia", "https://wikipedia.org/w/index.php?search="),
    ("Startpage", "https://www.startpage.com/sp/search?query="),
    ("Kagi", "https://kagi.com/search?q="),
];
const OFF: &str = "off";
const CUSTOM: &str = "custom";

/// What stands in the menu: one engine (label, address), or a submenu of (name, address).
#[derive(Debug, PartialEq, Eq)]
pub enum Plan { One(String, String), Menu(Vec<(String, String)>) }

/// For the selected text and the three settings.
pub fn plan(text: &str, custom_name: &str, custom_url: &str, replacement: &str) -> Plan {
    let mut engines: Vec<(&str, &str)> = ENGINES.to_vec();
    let custom = !custom_name.is_empty() && !custom_url.is_empty();
    if custom {
        // Named like one of the others, it takes that one's place.
        match engines.iter_mut().find(|e| e.0 == custom_name) { Some(e) => e.1 = custom_url, None => engines.push((custom_name, custom_url)) }
    }
    let query = encode(text.trim());
    let name = if replacement == CUSTOM { custom.then_some(custom_name) } else { Some(replacement) };
    match name.and_then(|name| engines.iter().find(|e| e.0 == name)) {
        Some((name, url)) => Plan::One(format!("Search with {name}"), format!("{url}{query}")),
        None => Plan::Menu(engines.iter().map(|(name, url)| (name.to_string(), format!("{url}{query}"))).collect()),
    }
}

pub struct ReplaceGoogleSearch;

impl Plugin for ReplaceGoogleSearch {
    fn name(&self) -> &'static str { "ReplaceGoogleSearch" }
    fn description(&self) -> &'static str { "Replaces the Google search with different Engine(s)" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("replaceGoogleSearch") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "customEngineName", title: "Custom Engine Name", description: "Name of the custom search engine", kind: OptKind::Text("") },
            Opt { key: "customEngineURL", title: "Custom Engine URL", description: "The URL of your Engine, e.g. https://google.com/search?q=", kind: OptKind::Text("") },
            Opt { key: "replacementEngine", title: "Replacement Engine", description: "Replace with a specific search engine instead of adding a menu", kind: OptKind::Select { options: &[
                (OFF, "Off"), (CUSTOM, "Custom Engine"), ("Google", "Google"), ("DuckDuckGo", "DuckDuckGo"), ("Brave", "Brave"), ("Bing", "Bing"), ("Yahoo", "Yahoo"),
                ("Yandex", "Yandex"), ("GitHub", "GitHub"), ("Reddit", "Reddit"), ("Wikipedia", "Wikipedia"), ("Startpage", "Startpage"), ("Kagi", "Kagi"),
            ], default: OFF } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("replace-google-search") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_or_the_engine_chosen() {
        let Plan::Menu(all) = plan(" rust & go ", "", "", OFF) else { panic!("a menu") };
        assert_eq!((all.len(), all[1].1.as_str()), (11, "https://duckduckgo.com/?q=rust%20%26%20go"));
        assert_eq!(plan("x", "", "", "Kagi"), Plan::One("Search with Kagi".into(), "https://kagi.com/search?q=x".into()));
        // A custom engine needs both its name and its address.
        assert!(matches!(plan("x", "Mine", "", CUSTOM), Plan::Menu(m) if m.len() == 11));
        assert_eq!(plan("x", "Mine", "https://s.example/?q=", CUSTOM), Plan::One("Search with Mine".into(), "https://s.example/?q=x".into()));
        assert!(matches!(plan("x", "Mine", "https://s.example/?q=", OFF), Plan::Menu(m) if m.last().unwrap().0 == "Mine"));
        assert!(matches!(plan("x", "Bing", "https://s.example/?q=", OFF), Plan::Menu(m) if m.len() == 11 && m[3].1 == "https://s.example/?q=x"));
    }

    #[test]
    fn every_engine_can_be_chosen() {
        let OptKind::Select { options, .. } = ReplaceGoogleSearch.options().remove(2).kind else { panic!() };
        assert_eq!(options[2..].iter().map(|o| o.0).collect::<Vec<_>>(), ENGINES.map(|e| e.0));
    }
}
