//! OpenInApp (port of Vencord's): links to a few sites open in their apps instead of the browser.
//! Which link becomes what is decided here; the click is the loader's (`open_in_app.rs` there).

use std::sync::OnceLock;

use regex_lite::Regex;

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct OpenInApp;

struct Rule {
    key: &'static str,
    title: &'static str,
    description: &'static str,
    tweak: &'static str,
    link: &'static str,
    /// Links that only lead to one of `link`'s.
    short: Option<&'static str>,
}

/// In Vencord's order.
const RULES: [Rule; 5] = [
    Rule {
        key: "spotify", title: "Spotify", description: "Open Spotify links in the Spotify app", tweak: "open-in-app-spotify",
        link: r"^https://open\.spotify\.com/(?:intl-[a-z]{2}/)?(track|album|artist|playlist|user|episode|prerelease)/(.+)(?:\?.+?)?$",
        short: Some(r"^https://spotify\.link/.+$"),
    },
    Rule {
        key: "steam", title: "Steam", description: "Open Steam links in the Steam app", tweak: "open-in-app-steam",
        link: r"^https://(steamcommunity\.com|(?:help|store)\.steampowered\.com)/.+$",
        short: Some(r"^https://s\.team/.+$"),
    },
    Rule {
        key: "epic", title: "Epic", description: "Open Epic Games links in the Epic Games Launcher", tweak: "open-in-app-epic",
        link: r"^https://store\.epicgames\.com/(.+)$", short: None,
    },
    Rule {
        key: "tidal", title: "Tidal", description: "Open Tidal links in the Tidal app", tweak: "open-in-app-tidal",
        link: r"^https://(?:listen\.)?tidal\.com/(?:browse/)?(track|album|artist|playlist|user|video|mix)/([a-f0-9-]+).*", short: None,
    },
    Rule {
        key: "itunes", title: "iTunes", description: "Open Apple Music links in the iTunes app", tweak: "open-in-app-itunes",
        link: r"^https://(?:geo\.)?music\.apple\.com/([a-z]{2}/)?(album|artist|playlist|song|curator)/([^/?#]+)/?([^/?#]+)?(?:\?.*)?(?:#.*)?$", short: None,
    },
];

/// What becomes of a clicked link.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Open this address, which belongs to an app.
    App(String),
    /// A short link: see where it leads, then ask again.
    Resolve,
}

fn rules() -> &'static [(Regex, Option<Regex>); 5] {
    static R: OnceLock<[(Regex, Option<Regex>); 5]> = OnceLock::new();
    R.get_or_init(|| RULES.each_ref().map(|r| (Regex::new(r.link).expect("a rule"), r.short.map(|s| Regex::new(s).expect("a rule")))))
}

/// `on`: a bit for each rule, in order. `None`: the link is Discord's.
pub fn plan(url: &str, on: u8) -> Option<Plan> {
    if !url.starts_with("https://") || url.chars().any(char::is_control) { return None; }
    for (i, (link, short)) in rules().iter().enumerate() {
        if on & 1 << i == 0 { continue; }
        if short.as_ref().is_some_and(|s| s.is_match(url)) { return Some(Plan::Resolve); }
        let Some(c) = link.captures(url) else { continue };
        let part = |n: usize| c.get(n).map_or("", |m| m.as_str());
        return Some(Plan::App(match i {
            0 => format!("spotify://{}/{}", part(1), part(2)),
            1 => format!("steam://openurl/{url}"),
            2 => format!("com.epicgames.launcher://store/{}", part(1)),
            3 => format!("tidal://{}/{}", part(1), part(2)),
            _ if part(4).is_empty() => format!("itunes://music.apple.com/us/{}/{}", part(2), part(3)),
            _ => format!("itunes://music.apple.com/us/{}/{}/{}", part(2), part(3), part(4)),
        }));
    }
    None
}

impl Plugin for OpenInApp {
    fn name(&self) -> &'static str { "OpenInApp" }
    fn description(&self) -> &'static str { "Open links in their respective apps instead of your browser" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("openInApp") }
    fn options(&self) -> Vec<Opt> {
        RULES.iter().map(|r| Opt { key: r.key, title: r.title, description: r.description, kind: OptKind::Bool(true) }).collect()
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for r in &RULES {
            if ctx.config.bool(r.key) { ctx.tweak(r.tweak)?; }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u8 = 0b11111;

    fn app(url: &str) -> Option<String> {
        match plan(url, ALL) { Some(Plan::App(a)) => Some(a), _ => None }
    }

    #[test]
    fn links_become_what_vencord_makes_of_them() {
        for (url, want) in [
            ("https://open.spotify.com/track/4cOdK2wG", "spotify://track/4cOdK2wG"),
            ("https://open.spotify.com/intl-de/album/abc?si=1", "spotify://album/abc?si=1"),
            ("https://open.spotify.com/user/someone", "spotify://user/someone"),
            ("https://store.steampowered.com/app/440/", "steam://openurl/https://store.steampowered.com/app/440/"),
            ("https://steamcommunity.com/profiles/7", "steam://openurl/https://steamcommunity.com/profiles/7"),
            ("https://store.epicgames.com/en-US/p/x", "com.epicgames.launcher://store/en-US/p/x"),
            ("https://listen.tidal.com/browse/track/123?u", "tidal://track/123"),
            ("https://music.apple.com/de/album/name/12?i=3", "itunes://music.apple.com/us/album/name/12"),
            ("https://geo.music.apple.com/artist/name", "itunes://music.apple.com/us/artist/name"),
        ] { assert_eq!(app(url).as_deref(), Some(want)); }
    }

    #[test]
    fn other_links_are_discords() {
        for url in ["https://open.spotify.com/", "https://open.spotify.com.evil.com/track/1", "http://open.spotify.com/track/1",
            "https://steamcommunity.com/", "https://example.com/?u=https://store.steampowered.com/app/1", "steam://run/1", "-a", ""] {
            assert_eq!(plan(url, ALL), None, "{url}");
        }
    }

    #[test]
    fn each_switch_counts_for_itself() {
        assert_eq!(plan("https://open.spotify.com/track/1", ALL & !1), None);
        assert_eq!(plan("https://spotify.link/x", 1), Some(Plan::Resolve));
        assert_eq!(plan("https://spotify.link/x", ALL & !1), None);
        assert_eq!(plan("https://s.team/x", 2), Some(Plan::Resolve));
        assert_eq!(plan("https://open.spotify.com/track/1", 0), None);
    }
}
