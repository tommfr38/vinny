//! ReplaceGoogleSearch (port of Vencord's idea): "Search" on messages, with the
//! search engine of your choice. (Phoenix has no text-selection menu for plugins,
//! so it searches the whole message.)

use crate::core::{Category, Config, Ctx, Effect, MessageInfo, Opt, OptKind, Plugin};
use crate::plugins::reverse_image_search::encode;

pub const ENGINES: &[(&str, &str, &str)] = &[
    ("google", "Google", "https://www.google.com/search?q="),
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q="),
    ("brave", "Brave", "https://search.brave.com/search?q="),
    ("bing", "Bing", "https://www.bing.com/search?q="),
    ("kagi", "Kagi", "https://kagi.com/search?q="),
    ("startpage", "Startpage", "https://www.startpage.com/do/search?q="),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q="),
    ("yandex", "Yandex", "https://yandex.com/search/?text="),
    ("github", "GitHub", "https://github.com/search?q="),
];

pub fn search_url(cfg: &Config, query: &str) -> Option<String> {
    let custom = cfg.str("customEngineURL").trim();
    let base = if cfg.str("engine") == "custom" {
        custom.starts_with("https://").then_some(custom)?
    } else {
        ENGINES.iter().find(|e| e.0 == cfg.str("engine")).map_or(ENGINES[0].2, |e| e.2)
    };
    Some(format!("{base}{}", encode(query)))
}

pub struct ReplaceGoogleSearch;

impl Plugin for ReplaceGoogleSearch {
    fn name(&self) -> &'static str { "ReplaceGoogleSearch" }
    fn description(&self) -> &'static str { "Search a message's text with the search engine you choose" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("replaceGoogleSearch") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "engine", title: "Search engine", description: "", kind: OptKind::Select { options: &[
                ("google", "Google"), ("duckduckgo", "DuckDuckGo"), ("brave", "Brave"), ("bing", "Bing"), ("kagi", "Kagi"),
                ("startpage", "Startpage"), ("ecosia", "Ecosia"), ("yandex", "Yandex"), ("github", "GitHub"), ("custom", "Custom"),
            ], default: "duckduckgo" } },
            Opt { key: "customEngineURL", title: "Custom engine URL", description: "The search text is added to the end, e.g. https://example.com/search?q=", kind: OptKind::Text("") },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.message_action(0, "Search", &[]) }
    fn on_message_action(&self, _: u16, _: Option<u32>, msg: &MessageInfo, cfg: &Config) -> Vec<Effect> {
        let Some(text) = msg.content.as_deref().map(str::trim).filter(|t| !t.is_empty()) else { return vec![Effect::Toast("Nothing to search".into())] };
        match search_url(cfg, text) {
            Some(url) => vec![Effect::OpenUrl(url)],
            None => vec![Effect::Toast("Set an https custom engine URL in ReplaceGoogleSearch's settings".into())],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn urls() {
        let mut c = Config::new(&ReplaceGoogleSearch.options(), None);
        assert_eq!(search_url(&c, "rust lang").as_deref(), Some("https://duckduckgo.com/?q=rust%20lang"));
        c.set("engine", json!("custom"));
        assert_eq!(search_url(&c, "x"), None, "no custom URL yet");
        c.set("customEngineURL", json!("https://s.example/?q="));
        assert_eq!(search_url(&c, "a&b").as_deref(), Some("https://s.example/?q=a%26b"));
        c.set("customEngineURL", json!("javascript:alert(1)//"));
        assert_eq!(search_url(&c, "x"), None, "https only");
    }
}
