//! The Vinny menu: a page of its own, with Plugins, Themes and About tabs.
//!
//! This module is pure. `render` describes the page as a [`View`] tree and
//! `handle` applies a user action. `sunbird.rs` turns views into Sunbird UI nodes.
//! The page is split into regions so typing into a box only rebuilds what changed
//! (rebuilding the box itself would lose the cursor).

use serde_json::Value;

use crate::core::{Category, Host, OptKind, Runtime};
use crate::themes::{ThemeFile, Themes};

pub const VENCORD_PLUGIN_COUNT: usize = 168;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab { Plugins, Themes, About }

/// Parts of the page that can be rebuilt on their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Region { Body, PluginList, ThemeStatus }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle { Body, Muted, Heading, Label, Code }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle { Primary, Secondary, Ghost, Pill, Danger }

#[derive(Clone, Debug, PartialEq)]
pub enum View {
    Column(Vec<View>),
    Row(Vec<View>),
    Region(Region, Vec<View>),
    Scroll(Vec<View>),
    Text(String, TextStyle),
    Colored(String, u32),
    Button { label: String, style: ButtonStyle, active: bool, action: Action },
    Toggle { label: String, on: bool, action: Action },
    Input { initial: String, placeholder: String, multiline: bool, search: bool, action: Action },
    Logo,
    Wordmark,
    Divider,
}

/// Something the user can do in the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Tab(Tab),
    Search,
    Filter(Option<Category>),
    EnabledOnly,
    TogglePlugin(&'static str),
    Expand(&'static str),
    /// Input on a text/number option (kept as a draft until saved).
    OptDraft(&'static str, &'static str),
    OptSave(&'static str, &'static str),
    OptBool(&'static str, &'static str),
    OptSelect(&'static str, &'static str, &'static str),
    ThemeFile(String),
    RescanThemes,
    OpenThemesFolder,
    CssDraft,
    CssSave,
    CssToggle,
    UrlDraft,
    UrlAdd,
    UrlRemove(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event { Press, Input(String), Submit(String), Toggled(bool) }

/// What the host must do after an action.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Rerender(Region),
    /// Plugin state changed: save it.
    SavePlugins,
    /// Theme settings changed: save and re-apply them.
    ApplyThemes,
    RescanThemes,
    OpenThemesFolder,
    FetchTheme(String),
}

#[derive(Debug)]
pub struct Menu {
    pub tab: Tab,
    pub search: String,
    pub filter: Option<Category>,
    pub enabled_only: bool,
    pub expanded: Option<&'static str>,
    /// Unsaved text in option boxes, by (plugin, key).
    pub drafts: Vec<((&'static str, &'static str), String)>,
    pub css_draft: Option<String>,
    pub url_draft: String,
    pub theme_files: Vec<ThemeFile>,
    pub status: Option<String>,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            tab: Tab::Plugins,
            search: String::new(),
            filter: None,
            enabled_only: false,
            expanded: None,
            drafts: Vec::new(),
            css_draft: None,
            url_draft: String::new(),
            theme_files: Vec::new(),
            status: None,
        }
    }
}

fn text(s: impl Into<String>, style: TextStyle) -> View { View::Text(s.into(), style) }
fn button(label: impl Into<String>, style: ButtonStyle, action: Action) -> View {
    View::Button { label: label.into(), style, active: false, action }
}
fn pill(label: impl Into<String>, active: bool, action: Action) -> View {
    View::Button { label: label.into(), style: ButtonStyle::Pill, active, action }
}

impl Menu {
    fn draft(&self, plugin: &'static str, key: &'static str) -> Option<&String> {
        self.drafts.iter().find(|(k, _)| *k == (plugin, key)).map(|(_, v)| v)
    }
    fn set_draft(&mut self, plugin: &'static str, key: &'static str, value: String) {
        match self.drafts.iter_mut().find(|(k, _)| *k == (plugin, key)) {
            Some(d) => d.1 = value,
            None => self.drafts.push(((plugin, key), value)),
        }
    }

    pub fn render(&self, rt: &Runtime, themes: &Themes) -> View {
        View::Column(vec![
            View::Row(vec![View::Logo, text("Vinny", TextStyle::Heading), text(format!("v{}", crate::VERSION), TextStyle::Muted)]),
            View::Region(Region::Body, self.body(rt, themes)),
        ])
    }

    /// The tab bar and the current tab. Rebuilt together so the active tab stays highlighted.
    pub fn body(&self, rt: &Runtime, themes: &Themes) -> Vec<View> {
        let tabs = View::Row(vec![
            pill("Plugins", self.tab == Tab::Plugins, Action::Tab(Tab::Plugins)),
            pill("Themes", self.tab == Tab::Themes, Action::Tab(Tab::Themes)),
            pill("About", self.tab == Tab::About, Action::Tab(Tab::About)),
        ]);
        let mut out = vec![tabs, View::Divider];
        out.extend(match self.tab {
            Tab::Plugins => self.plugins_tab(rt),
            Tab::Themes => self.themes_tab(themes),
            Tab::About => self.about_tab(rt),
        });
        out
    }

    /// Children of a region, for a partial rebuild.
    pub fn region(&self, region: Region, rt: &Runtime, themes: &Themes) -> Vec<View> {
        match region {
            Region::Body => self.body(rt, themes),
            Region::PluginList => self.plugin_list(rt),
            Region::ThemeStatus => self.theme_status(),
        }
    }

    fn plugins_tab(&self, rt: &Runtime) -> Vec<View> {
        let mut filters = vec![pill("All", self.filter.is_none(), Action::Filter(None))];
        for c in [Category::Chat, Category::Privacy, Category::Appearance, Category::Utility, Category::Fun] {
            if rt.plugins().any(|p| p.category == c) {
                filters.push(pill(c.label(), self.filter == Some(c), Action::Filter(Some(c))));
            }
        }
        filters.push(pill("Enabled", self.enabled_only, Action::EnabledOnly));
        vec![
            View::Input { initial: self.search.clone(), placeholder: "Search plugins...".into(), multiline: false, search: true, action: Action::Search },
            View::Row(filters),
            View::Region(Region::PluginList, self.plugin_list(rt)),
        ]
    }

    pub fn visible_plugins<'a>(&self, rt: &'a Runtime) -> Vec<crate::core::PluginInfo<'a>> {
        let q = self.search.trim().to_lowercase();
        rt.plugins()
            .filter(|p| self.filter.is_none_or(|c| p.category == c))
            .filter(|p| !self.enabled_only || p.enabled)
            .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q) || p.description.to_lowercase().contains(&q))
            .collect()
    }

    fn plugin_list(&self, rt: &Runtime) -> Vec<View> {
        let plugins = self.visible_plugins(rt);
        let total = rt.plugins().count();
        let on = rt.plugins().filter(|p| p.enabled).count();
        let mut rows = vec![text(format!("{} of {total} plugins · {on} enabled", plugins.len()), TextStyle::Muted)];
        if plugins.is_empty() { rows.push(text("No plugins match.", TextStyle::Muted)); }
        let mut list = Vec::new();
        for p in plugins {
            let mut info = vec![text(p.name, TextStyle::Label), text(p.description, TextStyle::Muted)];
            if p.enabled && !p.running {
                info.push(View::Colored("Couldn't start on this Discord build. Check the logs.".into(), 0xffed_4245));
            }
            let mut row = vec![View::Column(info)];
            if !p.options.is_empty() {
                let open = self.expanded == Some(p.name);
                row.push(button(if open { "Close" } else { "Settings" }, ButtonStyle::Ghost, Action::Expand(p.name)));
            }
            row.push(View::Toggle { label: String::new(), on: p.enabled, action: Action::TogglePlugin(p.name) });
            list.push(View::Row(row));
            if self.expanded == Some(p.name) {
                list.push(View::Column(self.options_editor(&p)));
            }
            list.push(View::Divider);
        }
        rows.push(View::Scroll(list));
        rows
    }

    fn options_editor(&self, p: &crate::core::PluginInfo) -> Vec<View> {
        let mut out = Vec::new();
        for opt in &p.options {
            out.push(text(opt.title, TextStyle::Label));
            if !opt.description.is_empty() { out.push(text(opt.description, TextStyle::Muted)); }
            let current = p.config.get(opt.key).cloned().unwrap_or(Value::Null);
            match &opt.kind {
                OptKind::Bool(_) => out.push(View::Toggle {
                    label: opt.title.into(),
                    on: current.as_bool().unwrap_or(false),
                    action: Action::OptBool(p.name, opt.key),
                }),
                OptKind::Select { options, .. } => out.push(View::Row(
                    options.iter().map(|(value, label)| pill(*label, current.as_str() == Some(value), Action::OptSelect(p.name, opt.key, value))).collect(),
                )),
                // A button the loader draws and runs (it keeps the state behind its label).
                OptKind::Action | OptKind::Hidden(_) => {}
                OptKind::Text(_) | OptKind::Multiline(_) | OptKind::Rules | OptKind::Number(_) => {
                    let shown = match &current {
                        Value::String(s) => s.clone(),
                        // 30.0 shows as "30".
                        Value::Number(n) => match n.as_f64() { Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64), _ => n.to_string() },
                        _ => String::new(),
                    };
                    let initial = self.draft(p.name, opt.key).cloned().unwrap_or(shown);
                    out.push(View::Input {
                        initial,
                        placeholder: String::new(),
                        multiline: matches!(opt.kind, OptKind::Multiline(_) | OptKind::Rules),
                        search: false,
                        action: Action::OptDraft(p.name, opt.key),
                    });
                    out.push(button("Save", ButtonStyle::Secondary, Action::OptSave(p.name, opt.key)));
                }
            }
        }
        out
    }

    fn themes_tab(&self, themes: &Themes) -> Vec<View> {
        let mut v = vec![
            text("Themes", TextStyle::Heading),
            text(
                "Phoenix draws its UI natively (GPUI), not in a browser. Sunbird maps theme CSS onto Discord's colors and fonts, so color variables apply, but rules for specific Vencord-era class names won't.",
                TextStyle::Muted,
            ),
            View::Region(Region::ThemeStatus, self.theme_status()),
            text("Local themes", TextStyle::Label),
            View::Row(vec![
                button("Open Themes Folder", ButtonStyle::Secondary, Action::OpenThemesFolder),
                button("Reload", ButtonStyle::Ghost, Action::RescanThemes),
            ]),
        ];
        if self.theme_files.is_empty() {
            v.push(text("No themes in the folder yet. Drop .css files in it, then Reload.", TextStyle::Muted));
        }
        for t in &self.theme_files {
            let mut info = vec![text(t.name.clone(), TextStyle::Body)];
            let by = t.author.as_deref().map(|a| format!("by {a}"));
            if let Some(line) = [t.description.clone(), by].into_iter().flatten().reduce(|a, b| format!("{a} · {b}")) {
                info.push(text(line, TextStyle::Muted));
            }
            v.push(View::Row(vec![
                View::Column(info),
                View::Toggle { label: String::new(), on: themes.enabled.contains(&t.file), action: Action::ThemeFile(t.file.clone()) },
            ]));
        }

        v.push(View::Divider);
        v.push(View::Row(vec![
            text("QuickCSS", TextStyle::Label),
            View::Toggle { label: "On".into(), on: themes.quick_css_on, action: Action::CssToggle },
        ]));
        v.push(View::Input {
            initial: self.css_draft.clone().unwrap_or_else(|| themes.quick_css.clone()),
            placeholder: ":root {\n  --background-primary: #1e1e2e;\n}".into(),
            multiline: true,
            search: false,
            action: Action::CssDraft,
        });
        v.push(button("Save & Apply", ButtonStyle::Primary, Action::CssSave));

        v.push(View::Divider);
        v.push(text("Online themes", TextStyle::Label));
        v.push(View::Row(vec![
            View::Input { initial: self.url_draft.clone(), placeholder: "https://.../theme.css".into(), multiline: false, search: false, action: Action::UrlDraft },
            button("Add", ButtonStyle::Secondary, Action::UrlAdd),
        ]));
        for (i, url) in themes.online.iter().enumerate() {
            v.push(View::Row(vec![text(url.clone(), TextStyle::Code), button("Remove", ButtonStyle::Danger, Action::UrlRemove(i))]));
        }
        v
    }

    fn theme_status(&self) -> Vec<View> {
        self.status.iter().map(|s| text(s.clone(), TextStyle::Muted)).collect()
    }

    fn about_tab(&self, rt: &Runtime) -> Vec<View> {
        let total = rt.plugins().count();
        let ported = rt.plugins().filter(|p| p.vencord.is_some()).count();
        vec![
            View::Wordmark,
            text(format!("Vinny {}", crate::VERSION), TextStyle::Heading),
            text("A client mod for Discord Phoenix, written in Rust. Runs on Sunbird.", TextStyle::Body),
            text(format!("{total} plugins built in. {ported} are ports of Vencord's {VENCORD_PLUGIN_COUNT} plugins."), TextStyle::Muted),
            View::Divider,
            text("Credits", TextStyle::Label),
            text("Inspired by Vencord, by Vendicated and contributors. Runs on Sunbird.", TextStyle::Muted),
            text("Client mods break Discord's Terms of Service. Use at your own risk.", TextStyle::Muted),
        ]
    }

    /// Applies a user action and says what the host must do next.
    pub fn handle(&mut self, action: Action, event: Event, rt: &mut Runtime, host: &mut dyn Host, themes: &mut Themes) -> Vec<Outcome> {
        use Outcome::*;
        let typed = |e: &Event| match e { Event::Input(s) | Event::Submit(s) => Some(s.clone()), _ => None };
        match action {
            Action::Tab(t) => {
                if self.tab == t { return vec![]; }
                self.tab = t;
                self.status = None;
                let mut out = vec![Rerender(Region::Body)];
                if t == Tab::Themes { out.insert(0, RescanThemes); }
                out
            }
            Action::Search => match typed(&event) {
                Some(q) => { self.search = q; vec![Rerender(Region::PluginList)] }
                None => vec![],
            },
            Action::Filter(c) => { self.filter = c; vec![Rerender(Region::Body)] }
            Action::EnabledOnly => { self.enabled_only = !self.enabled_only; vec![Rerender(Region::Body)] }
            Action::TogglePlugin(name) => {
                let on = match event { Event::Toggled(b) => b, _ => !rt.plugins().any(|p| p.name == name && p.enabled) };
                rt.set_enabled(host, name, on);
                vec![SavePlugins, Rerender(Region::PluginList)]
            }
            Action::Expand(name) => {
                self.expanded = if self.expanded == Some(name) { None } else { Some(name) };
                vec![Rerender(Region::PluginList)]
            }
            Action::OptDraft(p, k) => {
                let Some(s) = typed(&event) else { return vec![] };
                let submit = matches!(event, Event::Submit(_));
                self.set_draft(p, k, s);
                if submit { self.handle(Action::OptSave(p, k), Event::Press, rt, host, themes) } else { vec![] }
            }
            Action::OptSave(p, k) => {
                let Some(draft) = self.draft(p, k).cloned() else { return vec![] };
                let numeric = rt.plugins().find(|x| x.name == p).and_then(|x| x.options.into_iter().find(|o| o.key == k)).is_some_and(|o| matches!(o.kind, OptKind::Number(_)));
                let value = if numeric {
                    match draft.trim().parse::<f64>().ok().and_then(serde_json::Number::from_f64) {
                        Some(n) => Value::Number(n),
                        None => return vec![], // not a number: keep the draft, change nothing
                    }
                } else {
                    Value::String(draft)
                };
                self.drafts.retain(|(key, _)| *key != (p, k));
                rt.set_option(host, p, k, value);
                vec![SavePlugins, Rerender(Region::PluginList)]
            }
            Action::OptBool(p, k) => {
                let on = matches!(event, Event::Toggled(true));
                rt.set_option(host, p, k, Value::Bool(on));
                vec![SavePlugins, Rerender(Region::PluginList)]
            }
            Action::OptSelect(p, k, v) => {
                rt.set_option(host, p, k, Value::String(v.into()));
                vec![SavePlugins, Rerender(Region::PluginList)]
            }
            Action::ThemeFile(file) => {
                let on = match event { Event::Toggled(b) => b, _ => !themes.enabled.contains(&file) };
                if on { themes.enabled.insert(file); } else { themes.enabled.remove(&file); }
                vec![ApplyThemes]
            }
            Action::RescanThemes => vec![RescanThemes, Rerender(Region::Body)],
            Action::OpenThemesFolder => vec![OpenThemesFolder],
            Action::CssDraft => {
                if let Some(s) = typed(&event) { self.css_draft = Some(s); }
                vec![]
            }
            Action::CssSave => {
                if let Some(css) = self.css_draft.take() { themes.quick_css = css; }
                self.status = Some("QuickCSS saved.".into());
                vec![ApplyThemes, Rerender(Region::ThemeStatus)]
            }
            Action::CssToggle => {
                themes.quick_css_on = match event { Event::Toggled(b) => b, _ => !themes.quick_css_on };
                vec![ApplyThemes]
            }
            Action::UrlDraft => {
                let submit = matches!(event, Event::Submit(_));
                if let Some(s) = typed(&event) { self.url_draft = s; }
                if submit { self.handle(Action::UrlAdd, Event::Press, rt, host, themes) } else { vec![] }
            }
            Action::UrlAdd => match themes.add_online(&self.url_draft) {
                Ok(()) => {
                    let url = themes.online.last().cloned().unwrap_or_default();
                    self.url_draft.clear();
                    self.status = Some("Downloading theme...".into());
                    vec![FetchTheme(url), ApplyThemes, Rerender(Region::Body)]
                }
                Err(e) => { self.status = Some(e.into()); vec![Rerender(Region::ThemeStatus)] }
            },
            Action::UrlRemove(i) => {
                if i < themes.online.len() { themes.online.remove(i); }
                vec![ApplyThemes, Rerender(Region::Body)]
            }
        }
    }
}

/// Every action in a view tree, in order. Used by tests, and by the renderer to wire tags.
pub fn actions(view: &View, out: &mut Vec<Action>) {
    match view {
        View::Column(c) | View::Row(c) | View::Region(_, c) | View::Scroll(c) => c.iter().for_each(|v| actions(v, out)),
        View::Button { action, .. } | View::Toggle { action, .. } | View::Input { action, .. } => out.push(action.clone()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::FakeHost;

    fn setup() -> (Menu, Runtime, FakeHost, Themes) {
        (Menu::default(), Runtime::new(crate::plugins::all()), FakeHost::default(), Themes::default())
    }

    fn texts(v: &View, out: &mut Vec<String>) {
        match v {
            View::Text(s, _) | View::Colored(s, _) => out.push(s.clone()),
            View::Button { label, .. } => out.push(label.clone()),
            View::Column(c) | View::Row(c) | View::Region(_, c) | View::Scroll(c) => c.iter().for_each(|x| texts(x, out)),
            _ => {}
        }
    }
    fn all_text(v: &View) -> String { let mut o = vec![]; texts(v, &mut o); o.join("\n") }

    #[test]
    fn has_three_tabs_and_no_donation_page() {
        let (mut m, mut rt, mut h, mut t) = setup();
        for tab in [Tab::Plugins, Tab::Themes, Tab::About] {
            m.handle(Action::Tab(tab), Event::Press, &mut rt, &mut h, &mut t);
            let page = all_text(&m.render(&rt, &t)).to_lowercase();
            assert!(page.contains("plugins") && page.contains("themes") && page.contains("about"));
            for word in ["donat", "patreon", "sponsor", "ko-fi", "support us"] {
                assert!(!page.contains(word), "{tab:?} mentions {word}");
            }
        }
    }

    #[test]
    fn toggling_a_plugin_starts_it_and_saves() {
        let (mut m, mut rt, mut h, mut t) = setup();
        let out = m.handle(Action::TogglePlugin("ClearURLs"), Event::Toggled(true), &mut rt, &mut h, &mut t);
        assert!(rt.is_running("ClearURLs"));
        assert!(out.contains(&Outcome::SavePlugins));
        m.handle(Action::TogglePlugin("ClearURLs"), Event::Toggled(false), &mut rt, &mut h, &mut t);
        assert!(!rt.is_running("ClearURLs"));
        assert!(h.live.is_empty());
    }

    #[test]
    fn search_and_filters() {
        let (mut m, mut rt, mut h, mut t) = setup();
        m.handle(Action::Search, Event::Input("tracking".into()), &mut rt, &mut h, &mut t);
        let names: Vec<_> = m.visible_plugins(&rt).iter().map(|p| p.name).collect();
        assert_eq!(names, ["ClearURLs"]);
        m.handle(Action::Search, Event::Input(String::new()), &mut rt, &mut h, &mut t);
        m.handle(Action::Filter(Some(Category::Privacy)), Event::Press, &mut rt, &mut h, &mut t);
        assert!(m.visible_plugins(&rt).iter().all(|p| p.category == Category::Privacy));
        m.handle(Action::Filter(None), Event::Press, &mut rt, &mut h, &mut t);
        m.handle(Action::EnabledOnly, Event::Press, &mut rt, &mut h, &mut t);
        assert!(m.visible_plugins(&rt).is_empty());
    }

    #[test]
    fn typing_in_search_only_rebuilds_the_list() {
        let (mut m, mut rt, mut h, mut t) = setup();
        let out = m.handle(Action::Search, Event::Input("a".into()), &mut rt, &mut h, &mut t);
        assert_eq!(out, vec![Outcome::Rerender(Region::PluginList)]);
    }

    #[test]
    fn text_options_save_only_on_save() {
        let (mut m, mut rt, mut h, mut t) = setup();
        rt.set_enabled(&mut h, "TextReplace", true);
        let out = m.handle(Action::OptDraft("TextReplace", "rules"), Event::Input("a => b".into()), &mut rt, &mut h, &mut t);
        assert!(out.is_empty(), "drafts don't restart the plugin or rebuild the box");
        m.handle(Action::OptSave("TextReplace", "rules"), Event::Press, &mut rt, &mut h, &mut t);
        let p = rt.plugins().find(|p| p.name == "TextReplace").unwrap();
        assert_eq!(p.config.str("rules"), "a => b");
        assert!(m.drafts.is_empty());
    }

    #[test]
    fn number_options_reject_non_numbers() {
        let (mut m, mut rt, mut h, mut t) = setup();
        m.handle(Action::OptDraft("NotificationVolume", "value"), Event::Input("ten".into()), &mut rt, &mut h, &mut t);
        m.handle(Action::OptSave("NotificationVolume", "value"), Event::Press, &mut rt, &mut h, &mut t);
        assert_eq!(rt.plugins().find(|p| p.name == "NotificationVolume").unwrap().config.num("value"), 50.0);
        m.handle(Action::OptDraft("NotificationVolume", "value"), Event::Submit("7".into()), &mut rt, &mut h, &mut t);
        assert_eq!(rt.plugins().find(|p| p.name == "NotificationVolume").unwrap().config.num("value"), 7.0);
    }

    #[test]
    fn themes_quick_css_and_online() {
        let (mut m, mut rt, mut h, mut t) = setup();
        m.handle(Action::CssDraft, Event::Input(":root{}".into()), &mut rt, &mut h, &mut t);
        assert_eq!(t.quick_css, "", "not saved yet");
        let out = m.handle(Action::CssSave, Event::Press, &mut rt, &mut h, &mut t);
        assert_eq!(t.quick_css, ":root{}");
        assert!(out.contains(&Outcome::ApplyThemes));

        m.handle(Action::UrlDraft, Event::Input("ftp://nope".into()), &mut rt, &mut h, &mut t);
        m.handle(Action::UrlAdd, Event::Press, &mut rt, &mut h, &mut t);
        assert!(t.online.is_empty());
        assert!(m.status.as_deref().unwrap().contains("https"));

        let out = m.handle(Action::UrlDraft, Event::Submit("https://e.com/t.css".into()), &mut rt, &mut h, &mut t);
        assert_eq!(t.online, ["https://e.com/t.css"]);
        assert!(out.contains(&Outcome::FetchTheme("https://e.com/t.css".into())));
        m.handle(Action::UrlRemove(0), Event::Press, &mut rt, &mut h, &mut t);
        assert!(t.online.is_empty());
    }

    #[test]
    fn theme_files_toggle() {
        let (mut m, mut rt, mut h, mut t) = setup();
        m.handle(Action::ThemeFile("a.css".into()), Event::Toggled(true), &mut rt, &mut h, &mut t);
        assert!(t.enabled.contains("a.css"));
        m.handle(Action::ThemeFile("a.css".into()), Event::Toggled(false), &mut rt, &mut h, &mut t);
        assert!(t.enabled.is_empty());
    }

    #[test]
    fn every_plugin_with_options_has_working_editors() {
        let (mut m, mut rt, mut h, mut t) = setup();
        let names: Vec<_> = rt.plugins().filter(|p| !p.options.is_empty()).map(|p| p.name).collect();
        for name in names {
            m.handle(Action::Expand(name), Event::Press, &mut rt, &mut h, &mut t);
            let mut acts = vec![];
            actions(&m.render(&rt, &t), &mut acts);
            assert!(acts.iter().any(|a| matches!(a, Action::OptBool(p, _) | Action::OptDraft(p, _) | Action::OptSelect(p, _, _) if *p == name)), "{name}");
        }
    }
}
