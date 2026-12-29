//! The lines of plugins that live in Discord's right-click menus: CopyUserURLs and
//! ReplaceGoogleSearch. `menus.rs` asks for them when a menu opens and puts them in; what they
//! say and do is the plugins' own (`crates/vinny/src/plugins`). `vault/Research/Menu Plugins.md`.
//!
//! D15: what is searched for is never logged.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use vinny::core::{Effect, MenuKind, MenuSubject};
use vinny::plugins::{copy_user_urls, replace_google_search as search};

use crate::menus::{icons, Line, Place, Rich};

static USER_URLS: AtomicBool = AtomicBool::new(false);
static SEARCH: AtomicBool = AtomicBool::new(false);
pub fn set_user_urls(on: bool) { USER_URLS.store(on, Ordering::Relaxed); }
pub fn set_search(on: bool) { SEARCH.store(on, Ordering::Relaxed); }

/// What a message menu's props say, read before its builder uses them up.
#[derive(Default)]
pub struct Props { selected: Option<String>, image: Option<String>, embeds: Option<crate::suppress_embeds::Found>, expression: Option<crate::expression_manager::Clicked> }

pub fn props(at: u64) -> Props {
    Props { selected: SEARCH.load(Ordering::Relaxed).then(|| crate::menus::selected(at)).flatten().filter(|t| !t.is_empty()), image: crate::picture_menu::clicked(at), embeds: crate::suppress_embeds::found(at), expression: crate::expression_manager::clicked(at) }
}

/// Lines by place: those before ReviewDB's in the alphabet, and those after.
#[derive(Default)]
pub struct Lines { pub early: Vec<(Place, Vec<Line>)>, pub late: Vec<(Place, Vec<Line>)> }

/// An item whose click runs a plugin's effects.
fn item(id: &'static str, label: impl Into<String>, icon: Option<u16>, fx: Vec<Effect>) -> Line {
    Line::Rich(Rich { id, label: label.into(), icon, act: Rc::new(move |_, _| crate::native::effects(fx.clone())) })
}

pub fn lines(s: &MenuSubject, props: Props) -> Lines {
    let mut out = Lines::default();
    out.early.extend(crate::stream_preview::lines(s));
    if USER_URLS.load(Ordering::Relaxed) && s.kind == MenuKind::User && let Some(id) = s.user_id {
        out.early.push((Place::End, vec![item("vc-copy-user-url", "Copy User URL", Some(icons::LINK), vec![Effect::Copy(copy_user_urls::user_url(id))])]));
    }
    out.early.extend(props.expression.map(|c| crate::expression_manager::lines(s, c)).unwrap_or_default());
    out.early.extend(crate::member_permissions::lines(s));
    if let Some(text) = props.selected {
        let set = |key| crate::native::text_setting("ReplaceGoogleSearch", key);
        out.early.push((Place::InsteadOf("search-google"), vec![searching(search::plan(&text, &set("customEngineName"), &set("customEngineURL"), &set("replacementEngine")))]));
    }
    if let Some(src) = props.image { out.early.push((Place::GroupOf("copy-link"), vec![crate::picture_menu::line(&src, Line::Rich)])); }
    out.late.extend(crate::new_guild_settings::lines(s));
    out.late.extend(crate::server_info::lines(s));
    out.late.extend(props.embeds.map(crate::suppress_embeds::line));
    out.late.extend(crate::view_icons::lines(s));
    out.late.extend(crate::raw_dialog::lines(s));
    out.late.extend(crate::edit_users_dialog::lines(s));
    out
}

/// For the menu of a profile's three dots, opened in `server`.
pub fn on_profile(user: u64, server: Option<u64>) -> Lines { Lines { late: crate::raw_dialog::profile_lines(user, server).into_iter().chain(crate::edit_users_dialog::on_profile(user)).collect(), ..Lines::default() } }

/// Each its own, for its highlight. The last is the custom engine's.
const ENGINE_IDS: [&str; search::ENGINES.len() + 1] = [
    "vc-search-content-Google", "vc-search-content-DuckDuckGo", "vc-search-content-Brave", "vc-search-content-Bing", "vc-search-content-Yahoo", "vc-search-content-Yandex",
    "vc-search-content-GitHub", "vc-search-content-Reddit", "vc-search-content-Wikipedia", "vc-search-content-Startpage", "vc-search-content-Kagi", "vc-search-content-custom",
];

fn searching(plan: search::Plan) -> Line {
    match plan {
        search::Plan::One(label, url) => item("vc-search-custom-engine", label, None, vec![Effect::OpenUrl(url)]),
        search::Plan::Menu(engines) => Line::Sub {
            id: "vc-search-text", label: "Search Text".into(), icon: Some(icons::SEARCH),
            lines: engines.into_iter().zip(ENGINE_IDS).map(|((name, url), id)| item(id, name, None, vec![Effect::OpenUrl(url)])).collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_while_their_plugin_is_on() {
        let user = MenuSubject { kind: MenuKind::User, user_id: Some(5), ..Default::default() };
        let count = |s: &MenuSubject| { let l = lines(s, Props::default()); l.early.len() + l.late.len() };
        assert_eq!(count(&user), 0);
        set_user_urls(true);
        assert_eq!(count(&user), 1);
        assert_eq!(count(&MenuSubject { kind: MenuKind::Guild, guild_id: Some(5), ..Default::default() }), 0);
        set_user_urls(false);
        assert_eq!(count(&user), 0);
        assert!(props(0).selected.is_none(), "off: the props aren't read");
        match searching(search::plan("a", "", "", "off")) { Line::Sub { lines, .. } => {
            assert_eq!(lines.len(), 11);
            for (l, e) in lines.iter().zip(search::ENGINES) { assert!(matches!(l, Line::Rich(r) if r.id.strip_prefix("vc-search-content-") == Some(e.0) && r.label == e.0)); }
        } _ => panic!("a submenu") }
    }
}
