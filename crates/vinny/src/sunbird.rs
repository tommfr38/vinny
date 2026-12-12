//! Binds Vinny to Sunbird's `sunbird:plugin@0.1.0` interface (see wit/).
//!
//! Everything lives in one `State` behind a `RefCell`. Sunbird calls in through
//! the exports below. Calls that arrive while the state is already borrowed (a
//! re-entrant call) are skipped instead of panicking.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::core::{self, Effect, Gesture, Handle, HttpMethod, Level, MenuTarget, MessageInfo, Modifier, Outcome, ParamKind, Place, RequestInfo, RequestVerdict, Route, Runtime, Slot, Verdict, MENU_TAG_BIT};
use crate::menu::{self, Action, ButtonStyle, Menu, Region, TextStyle, View};
use crate::themes::{ThemeFile, Themes};
use crate::util::png_svg;

wit_bindgen::generate!({
    path: "../../wit",
    world: "vinny",
    generate_all,
});

use exports::sunbird::plugin::{
    commands_handler, discord_write_handler, gateway_handler, lifecycle, rewrite_handler, menu_handler, messages_handler, settings_handler, ui_handler,
};
use sunbird::plugin::{appearance, commands, discord, discord_write, entities, gateway, host, rewrite, http, log, messages, settings, storage, stores, tweaks, types, ui};

struct Vinny;
export!(Vinny);

const STORE_PLUGINS: &str = "vinny.plugins";
const STORE_THEMES: &str = "vinny.themes";
const THEME_CACHE: &str = "vinny.theme:";
const OPEN_KEY: &str = "open";
/// Tag for the "open Vinny" keyboard shortcut. Menu tags have bit 31 set; this is the first.
const SHORTCUT_TAG: u32 = MENU_TAG_BIT;

static LOGO_24: &[u8] = include_bytes!("../assets/logo-24.png");
static LOGO_64: &[u8] = include_bytes!("../assets/logo-64.png");
static WORDMARK_48: &[u8] = include_bytes!("../assets/wordmark-48.png");

// ------------------------------------------------------------------ helpers

fn write_log(level: Level, text: &str) {
    let level = match level {
        Level::Debug => log::Level::Debug,
        Level::Info => log::Level::Info,
        Level::Warn => log::Level::Warn,
        Level::Error => log::Level::Error,
    };
    log::write(level, text);
}

/// `host.now` isn't documented; accept seconds or milliseconds.
fn now_ms() -> u64 {
    let now = host::now();
    if now < 100_000_000_000 { now * 1000 } else { now }
}

fn logo_icon() -> types::Icon { types::Icon::Svg(png_svg(LOGO_24, 24, 24)) }

fn route(r: Route) -> discord::Route {
    match r {
        Route::Typing => discord::Route { method: Some(discord::Method::Post), endpoint: discord::Endpoint::Named("typing".into()) },
        Route::SendMessage => discord::Route {
            method: Some(discord::Method::Post),
            endpoint: discord::Endpoint::Path(discord::Pattern { prefix: "/channels/".into(), suffix: Some("/messages".into()) }),
        },
        Route::UserProfile => discord::Route {
            method: Some(discord::Method::Get),
            endpoint: discord::Endpoint::Path(discord::Pattern { prefix: "/users/".into(), suffix: Some("/profile".into()) }),
        },
        Route::Gifs => discord::Route {
            method: Some(discord::Method::Get),
            endpoint: discord::Endpoint::Path(discord::Pattern { prefix: "/gifs/".into(), suffix: None }),
        },
        Route::ChannelMessages => discord::Route {
            method: Some(discord::Method::Get),
            endpoint: discord::Endpoint::Path(discord::Pattern { prefix: "/channels/".into(), suffix: Some("/messages".into()) }),
        },
    }
}

fn route_of(req: &discord::Request) -> Option<Route> {
    if req.endpoint.as_deref() == Some("typing") || req.path.ends_with("/typing") { return Some(Route::Typing); }
    let path = req.path.split('?').next().unwrap_or("");
    let get = req.method == discord::Method::Get;
    if path.starts_with("/channels/") && path.ends_with("/messages") { return Some(if get { Route::ChannelMessages } else { Route::SendMessage }); }
    if get && path.starts_with("/users/") && path.ends_with("/profile") { return Some(Route::UserProfile); }
    if get && path.starts_with("/gifs/") { return Some(Route::Gifs); }
    None
}

fn menu_target(t: MenuTarget) -> ui::MenuTarget {
    match t { MenuTarget::User => ui::MenuTarget::User, MenuTarget::Channel => ui::MenuTarget::Channel, MenuTarget::Guild => ui::MenuTarget::Guild }
}

fn from_menu_target(t: ui::MenuTarget) -> MenuTarget {
    match t { ui::MenuTarget::User => MenuTarget::User, ui::MenuTarget::Channel => MenuTarget::Channel, ui::MenuTarget::Guild => MenuTarget::Guild }
}

fn choice(label: &str) -> ui::Choice { ui::Choice { label: label.into(), icon: None, danger: false } }

fn place(p: types::Place) -> Place { Place { channel: p.channel, guild: p.guild } }

fn message_info(message: &entities::Message) -> MessageInfo {
    MessageInfo {
        id: message.id(),
        channel: message.channel(),
        guild: message.guild(),
        author: message.author().and_then(|u| u.id()),
        content: message.content(),
        json: Some(message.json().to_pretty_text()),
    }
}

async fn apply_effects(effects: Vec<Effect>) {
    // A request's follow-up may make another request; cap the chain.
    let mut queue: std::collections::VecDeque<(Effect, u8)> = effects.into_iter().map(|e| (e, 0)).collect();
    while let Some((e, depth)) = queue.pop_front() {
        match e {
            Effect::Enqueue { event, data } => {
                if let Err(e) = rewrite::enqueue(&event, &data.to_string()) { write_log(Level::Warn, &format!("[Vinny:core] couldn't enqueue {event}: {e:?}")); }
            }
            Effect::Sql { query, args, then } => {
                let rows = stores::sql(query, args).await.map(|r| r.rows).unwrap_or_default();
                let rows: Vec<Vec<serde_json::Value>> = rows.into_iter().map(|row| row.into_iter().map(|c| match c {
                    stores::Cell::Null | stores::Cell::Blob(_) => serde_json::Value::Null,
                    stores::Cell::Integer(i) => serde_json::Value::from(i),
                    stores::Cell::Real(f) => serde_json::Value::from(f),
                    stores::Cell::Text(t) => serde_json::Value::String(t),
                }).collect()).collect();
                if depth < 4 { for (i, next) in (then.0)(rows).into_iter().enumerate() { queue.insert(i, (next, depth + 1)); } }
            }
            Effect::Refresh => refresh_all(),
            Effect::SetOwnOption { .. } => {}
            Effect::ShowImage { title, url } => {
                if let Ok(root) = ui::Node::create(NO_ACTION, &ui::Component::Column(stack(false, ui::Align::Center))) {
                    if let Ok(img) = ui::Node::create(NO_ACTION, &ui::Component::Image(ui::Image { url, width: 960, height: 540 })) {
                        root.insert(&img, None);
                        if let Ok(page) = ui::open_page(&title, &root) { with_state(|s| s.image_page = Some((page, vec![root, img]))); }
                    }
                }
            }
            Effect::ShowCode { title, blocks } => {
                let Ok(root) = ui::Node::create(NO_ACTION, &ui::Component::Column(stack(false, ui::Align::Stretch))) else { continue };
                let mut nodes = vec![];
                for (lang, code) in blocks {
                    let label = if lang.is_empty() { "code".to_string() } else { lang };
                    if let Ok(l) = ui::Node::create(NO_ACTION, &ui::Component::Text(ui::Text { value: label, style: ui::TextStyle::Label, color: None })) { root.insert(&l, None); nodes.push(l); }
                    if let Ok(c) = ui::Node::create(NO_ACTION, &ui::Component::Text(ui::Text { value: code, style: ui::TextStyle::Code, color: None })) {
                        let _ = c.set_code_highlight(true);
                        root.insert(&c, None);
                        nodes.push(c);
                    }
                }
                nodes.insert(0, root);
                if let Ok(page) = ui::open_page(&title, &nodes[0]) { with_state(|s| s.image_page = Some((page, nodes))); }
            }
            Effect::Delay { ms, then } => {
                // Wait without blocking the rest of the queue.
                if depth < 8 { drop(wit_bindgen::spawn_local(async move { host::sleep(ms).await; Box::pin(apply_effects(then)).await })); }
            }
            Effect::Redraw(user) => { with_state(|s| s.host.invalidate_opt(user)); }
            Effect::Fetch { url, then } => {
                if depth >= 4 { continue; }
                http::require_grant();
                let request = http::Request { method: http::Method::Get, url, headers: vec![], body: None };
                let (status, text) = match http::fetch(request).await {
                    Ok(r) => (r.status, String::from_utf8_lossy(&r.body).into_owned()),
                    Err(e) => { ui::toast(&format!("Request failed: {e:?}")); continue; }
                };
                for (i, next) in (then.0)(status, &text).into_iter().enumerate() { queue.insert(i, (next, depth + 1)); }
            }
            Effect::Request { method, path, body, then } => {
                if depth >= 4 { ui::toast("Vinny: too many requests in a row"); continue; }
                let (status, text) = match discord_request(method, path, body).await {
                    Ok(r) => (r.status, r.body),
                    Err(e) => { ui::toast(&format!("Request failed: {e}")); continue; }
                };
                for (i, next) in (then.0)(status, &text).into_iter().enumerate() { queue.insert(i, (next, depth + 1)); }
            }
            Effect::Copy(t) => ui::copy(&t),
            Effect::Toast(t) => ui::toast(&t),
            Effect::InsertComposer(t) => { let _ = ui::insert_composer(&t); }
            Effect::OpenUrl(u) => { let _ = ui::open_url(&u); }
            Effect::Notify { title, body, sticky } => ui::notify(&title, body.as_deref(), sticky),
        }
    }
}

// ------------------------------------------------------------------ plugin host

/// A host registration. Dropping it tells Sunbird to undo it.
#[allow(dead_code)]
enum Reg {
    Decorator(ui::Decorator),
    SendHook(messages::SendHook),
    Interceptor(discord::Interceptor),
    Command(commands::Command),
    Action(ui::Action),
    Held(tweaks::Held),
    Mounted(ui::Mounted),
    /// A plugin's slot: its root node (refilled on refresh), the nodes inside, and the mount.
    Mount { tag: u32, root: ui::Node, nodes: Vec<ui::Node>, _mounted: ui::Mounted },
    Panel { tag: u32, panel: ui::UserPanel },
    Subscription(gateway::Subscription),
}

#[derive(Default)]
struct SunbirdHost { regs: HashMap<u32, Reg>, next: u32 }

impl SunbirdHost {
    /// Redraws `user` (or everyone) in every decoration.
    fn invalidate_opt(&self, user: Option<u64>) {
        for reg in self.regs.values() {
            if let Reg::Decorator(d) = reg { d.invalidate(user); }
        }
    }
    fn invalidate(&self, user: u64) { self.invalidate_opt(Some(user)) }

    fn keep(&mut self, reg: Reg) -> Handle {
        self.next += 1;
        self.regs.insert(self.next, reg);
        Handle(self.next)
    }
}

fn err(e: impl std::fmt::Debug) -> String { format!("{e:?}") }

impl core::Host for SunbirdHost {
    fn log(&self, level: Level, text: &str) { write_log(level, text) }
    fn now_ms(&self) -> u64 { now_ms() }

    fn decorate(&mut self, tag: u32, slot: Slot, priority: i32) -> Result<Handle, String> {
        Ok(self.keep(Reg::Decorator(ui::decorate(tag, slot.as_str(), priority).map_err(err)?)))
    }

    fn hook_send(&mut self, tag: u32) -> Result<Handle, String> {
        Ok(self.keep(Reg::SendHook(messages::hook_send(tag))))
    }

    fn intercept(&mut self, tag: u32, r: Route) -> Result<Handle, String> {
        Ok(self.keep(Reg::Interceptor(discord_write::intercept_requests(tag, &route(r)))))
    }

    fn mount(&mut self, tag: u32, slot: &str) -> Result<Handle, String> {
        let root = ui::Node::create(NO_ACTION, &ui::Component::Row(stack(false, ui::Align::Center))).map_err(err)?;
        let mounted = ui::mount(slot, &root).map_err(err)?;
        Ok(self.keep(Reg::Mount { tag, root, nodes: vec![], _mounted: mounted }))
    }

    fn user_panel(&mut self, tag: u32) -> Result<Handle, String> {
        Ok(self.keep(Reg::Panel { tag, panel: ui::add_user_panel(None).map_err(err)? }))
    }

    fn profile_section(&mut self, tag: u32, title: &str, priority: i32) -> Result<Handle, String> {
        Ok(self.keep(Reg::Decorator(ui::add_profile_section(tag, title, priority).map_err(err)?)))
    }

    fn intercept_responses(&mut self, tag: u32, r: Route) -> Result<Handle, String> {
        Ok(self.keep(Reg::Interceptor(discord_write::intercept_responses(tag, &route(r)))))
    }

    fn command(&mut self, tag: u32, name: &str, description: &str, params: &[core::Param]) -> Result<Handle, String> {
        let params: Vec<commands::Parameter> = params
            .iter()
            .map(|p| commands::Parameter {
                name: p.name.into(),
                description: p.description.into(),
                kind: match p.kind {
                    ParamKind::Text => commands::ParameterKind::Text,
                    ParamKind::Integer => commands::ParameterKind::Integer,
                    ParamKind::Number => commands::ParameterKind::Number,
                    ParamKind::Boolean => commands::ParameterKind::Boolean,
                    ParamKind::User => commands::ParameterKind::User,
                    ParamKind::Channel => commands::ParameterKind::Channel,
                    ParamKind::Role => commands::ParameterKind::Role,
                },
                required: p.required,
            })
            .collect();
        let cmd = commands::declare(tag, name, description, Some(&logo_icon()), &params).map_err(err)?;
        Ok(self.keep(Reg::Command(cmd)))
    }

    fn menu_action(&mut self, tag: u32, target: MenuTarget, label: &str, children: &[&str]) -> Result<Handle, String> {
        let action = ui::MessageAction { row: choice(label), priority: 0, conditional: false, children: children.iter().map(|c| choice(c)).collect() };
        Ok(self.keep(Reg::Action(ui::add_menu_action(tag, menu_target(target), &action).map_err(err)?)))
    }

    fn message_action(&mut self, tag: u32, label: &str, children: &[&str]) -> Result<Handle, String> {
        let action = ui::MessageAction { row: choice(label), priority: 0, conditional: false, children: children.iter().map(|c| choice(c)).collect() };
        Ok(self.keep(Reg::Action(ui::add_message_action(tag, &action).map_err(err)?)))
    }

    fn tweak(&mut self, id: &str) -> Result<Handle, String> {
        Ok(self.keep(Reg::Held(tweaks::take(id).map_err(err)?)))
    }

    fn subscribe(&mut self, tag: u32, event: &str) -> Result<Handle, String> {
        let filter = gateway::Filter { channel: None, guild: None, author: None };
        Ok(self.keep(Reg::Subscription(gateway::subscribe(tag, event, filter).map_err(err)?)))
    }

    fn rewrite(&mut self, tag: u32, event: &str) -> Result<Handle, String> {
        let filter = gateway::Filter { channel: None, guild: None, author: None };
        Ok(self.keep(Reg::Subscription(rewrite::intercept(tag, event, filter).map_err(err)?)))
    }

    fn double_tap(&mut self, tag: u32, modifier: Option<Modifier>) -> Result<Handle, String> {
        let modifier = modifier.map(|m| match m { Modifier::Ctrl => ui::TapModifier::Ctrl, Modifier::Shift => ui::TapModifier::Shift });
        Ok(self.keep(Reg::Mounted(ui::add_double_tap_with_modifier(tag, modifier).map_err(err)?)))
    }

    fn release(&mut self, h: Handle) { self.regs.remove(&h.0); }
}

// ------------------------------------------------------------------ menu page

/// A UI node and the nodes inside it. Dropping it drops them all
/// (`children` is only held, never read).
struct Owned { node: ui::Node, #[allow(dead_code)] children: Vec<Owned> }

struct RegionNodes { container: ui::Node, children: Vec<Owned> }

/// The open Vinny page.
struct Page {
    _mounted: Option<ui::Mounted>,
    _root: Option<Owned>,
    regions: HashMap<Region, RegionNodes>,
    actions: HashMap<u32, (Action, Region)>,
    next_tag: u32,
}

/// Regions inside another region; rebuilding the outer one replaces them.
fn nested(region: Region) -> &'static [Region] {
    match region { Region::Body => &[Region::PluginList, Region::ThemeStatus], _ => &[] }
}

fn stack(wrap: bool, align: ui::Align) -> ui::Stack { ui::Stack { gap: ui::Space::Sm, align, wrap } }

/// Tag for nodes that have no action.
const NO_ACTION: u32 = MENU_TAG_BIT | 0x7fff_ffff;

impl Page {
    fn new() -> Self {
        Page { _mounted: None, _root: None, regions: HashMap::new(), actions: HashMap::new(), next_tag: 0 }
    }

    fn tag_for(&mut self, action: &Action, region: Region) -> u32 {
        // Tag 0 (MENU_TAG_BIT alone) is the shortcut; NO_ACTION is the top. Wrap inside.
        self.next_tag = self.next_tag % 0x7fff_fffe + 1;
        let tag = MENU_TAG_BIT | self.next_tag;
        self.actions.insert(tag, (action.clone(), region));
        tag
    }

    fn component(&mut self, view: &View, region: Region) -> (u32, ui::Component) {
        match view {
            View::Column(_) | View::Region(..) => (NO_ACTION, ui::Component::Column(stack(false, ui::Align::Stretch))),
            View::Row(_) => (NO_ACTION, ui::Component::Row(stack(true, ui::Align::Center))),
            View::Scroll(_) => (NO_ACTION, ui::Component::Scroll(ui::Scroll { max_height: Some(560), columns: 1 })),
            View::Text(s, style) => {
                let style = match style {
                    TextStyle::Body => ui::TextStyle::Body,
                    TextStyle::Muted => ui::TextStyle::Muted,
                    TextStyle::Heading => ui::TextStyle::Heading,
                    TextStyle::Label => ui::TextStyle::Label,
                    TextStyle::Code => ui::TextStyle::Code,
                };
                (NO_ACTION, ui::Component::Text(ui::Text { value: s.clone(), style, color: None }))
            }
            View::Colored(s, argb) => (NO_ACTION, ui::Component::Text(ui::Text { value: s.clone(), style: ui::TextStyle::Body, color: Some(argb & 0x00ff_ffff) })),
            View::Button { label, style, active, action } => {
                let style = match style {
                    ButtonStyle::Primary => ui::ButtonStyle::Primary,
                    ButtonStyle::Secondary => ui::ButtonStyle::Secondary,
                    ButtonStyle::Ghost => ui::ButtonStyle::Ghost,
                    ButtonStyle::Pill => ui::ButtonStyle::Pill,
                    ButtonStyle::Danger => ui::ButtonStyle::Danger,
                };
                let tag = self.tag_for(action, region);
                (tag, ui::Component::Button(ui::Button { label: label.clone(), icon: None, style, active: *active, disabled: false }))
            }
            View::Toggle { label, on, action } => {
                let tag = self.tag_for(action, region);
                (tag, ui::Component::Toggle(ui::Toggle { label: label.clone(), on: *on }))
            }
            View::Input { initial, placeholder, multiline, search, action } => {
                let tag = self.tag_for(action, region);
                let style = if *search { ui::InputStyle::Search } else { ui::InputStyle::Plain };
                (tag, ui::Component::Input(ui::Input { initial: initial.clone(), placeholder: placeholder.clone(), style, multiline: *multiline }))
            }
            View::Logo => (NO_ACTION, ui::Component::Icon(types::Icon::Svg(png_svg(LOGO_64, 32, 32)))),
            View::Wordmark => (NO_ACTION, ui::Component::Icon(types::Icon::Svg(png_svg(WORDMARK_48, 192, 81)))),
            View::Divider => (NO_ACTION, ui::Component::Divider),
        }
    }

    /// Builds `view` and inserts it into `parent`, adding what it built to `out`.
    ///
    /// A `Region` becomes two nodes: a holder that goes in `out` like any other node,
    /// and the region's container inside it, kept in `self.regions` so it can be
    /// refilled later. Rebuilding an outer region detaches the holder, which takes
    /// the inner region off the screen with it.
    fn build_into(&mut self, parent: &ui::Node, view: &View, region: Region, out: &mut Vec<Owned>) -> Result<(), ui::UiError> {
        let (tag, component) = self.component(view, region);
        let node = ui::Node::create(tag, &component)?;
        match view {
            View::Region(r, children) => {
                let holder = ui::Node::create(NO_ACTION, &ui::Component::Column(stack(false, ui::Align::Stretch)))?;
                holder.insert(&node, None);
                parent.insert(&holder, None);
                let mut built = Vec::new();
                for child in children { self.build_into(&node, child, *r, &mut built)?; }
                // Replacing an old entry for this region drops its nodes.
                self.regions.insert(*r, RegionNodes { container: node, children: built });
                out.push(Owned { node: holder, children: vec![] });
                return Ok(());
            }
            _ => parent.insert(&node, None),
        }
        match view {
            View::Column(children) | View::Row(children) | View::Scroll(children) => {
                let mut built = Vec::new();
                for child in children { self.build_into(&node, child, region, &mut built)?; }
                out.push(Owned { node, children: built });
            }
            _ => out.push(Owned { node, children: vec![] }),
        }
        Ok(())
    }

    /// Empties one region and fills it with `views`.
    fn rebuild(&mut self, region: Region, views: &[View]) -> Result<(), ui::UiError> {
        let Some(mut entry) = self.regions.remove(&region) else { return Ok(()) };
        for inner in nested(region) {
            self.actions.retain(|_, (_, r)| r != inner);
            self.regions.remove(inner);
        }
        self.actions.retain(|_, (_, r)| *r != region);
        for child in entry.children.drain(..) { entry.container.remove(&child.node); }
        let mut built = Vec::new();
        let result = views.iter().try_for_each(|v| self.build_into(&entry.container, v, region, &mut built));
        entry.children = built;
        self.regions.insert(region, entry);
        result
    }

    fn open(view: &View) -> Result<Page, ui::UiError> {
        let mut page = Page::new();
        let root = ui::Node::create(NO_ACTION, &ui::Component::Column(stack(false, ui::Align::Stretch)))?;
        let mut built = Vec::new();
        page.build_into(&root, view, Region::Body, &mut built)?;
        page._mounted = Some(ui::open_page("Vinny", &root)?);
        page._root = Some(Owned { node: root, children: built });
        Ok(page)
    }
}

// ------------------------------------------------------------------ state

struct State {
    rt: Runtime,
    host: SunbirdHost,
    menu: Menu,
    themes: Themes,
    page: Option<Page>,
    looks: Vec<appearance::Look>,
    _shortcut: Option<ui::Mounted>,
    /// Effects queued from sync callbacks, run by the next `deferred(EFFECTS_TAG)`.
    later: Vec<Effect>,
    /// An open image page (stream preview) and its nodes.
    image_page: Option<(ui::Mounted, Vec<ui::Node>)>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Runs `f` on the state. `None` if Vinny isn't initialized or this call is re-entrant.
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| {
        let Ok(mut guard) = s.try_borrow_mut() else {
            write_log(Level::Warn, "[Vinny:core] skipped a re-entrant call from Sunbird");
            return None;
        };
        guard.as_mut().map(f)
    })
}

fn load_json(key: &str) -> serde_json::Value {
    storage::get(key).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(serde_json::Value::Null)
}

fn save_json(key: &str, value: &serde_json::Value) {
    if let Err(e) = storage::set(key, &value.to_string()) {
        write_log(Level::Error, &format!("[Vinny:core] couldn't save {key}: {e:?}"));
    }
}

fn cached_css(url: &str) -> Option<String> {
    load_json(&format!("{THEME_CACHE}{url}")).as_str().map(String::from)
}

impl State {
    fn save_plugins(&self) { save_json(STORE_PLUGINS, &self.rt.save()); }

    /// Drops every applied theme and applies the current settings again.
    fn apply_themes(&mut self) {
        save_json(STORE_THEMES, &self.themes.save());
        self.looks.clear();
        let mut problems = Vec::new();
        for file in &self.themes.enabled {
            match appearance::apply_theme(file) {
                Ok(look) => self.looks.push(look),
                Err(e) => problems.push(format!("{file}: {e:?}")),
            }
        }
        for url in &self.themes.online {
            match cached_css(url) {
                Some(css) => match appearance::theme_css(&css) {
                    Ok(look) => self.looks.push(look),
                    Err(e) => problems.push(format!("{url}: {e:?}")),
                },
                None => {} // still downloading; fetch_themes re-applies when it lands
            }
        }
        if self.themes.quick_css_on && !self.themes.quick_css.trim().is_empty() {
            match appearance::theme_css(&self.themes.quick_css) {
                Ok(look) => self.looks.push(look),
                Err(e) => problems.push(format!("QuickCSS: {e:?}")),
            }
        }
        for p in &problems { write_log(Level::Warn, &format!("[Vinny:themes] {p}")); }
        if !problems.is_empty() { self.menu.status = Some(problems.join("\n")); }
    }

    fn rescan_themes(&mut self) {
        match appearance::themes() {
            Ok(list) => {
                self.menu.theme_files = list
                    .into_iter()
                    .map(|t| ThemeFile { file: t.file, name: t.name, description: t.description, author: t.author })
                    .collect();
            }
            Err(e) => {
                self.menu.theme_files.clear();
                self.menu.status = Some(format!("Themes aren't available on this build ({e:?})"));
            }
        }
    }

    fn open_menu(&mut self) {
        let view = self.menu.render(&self.rt, &self.themes);
        match Page::open(&view) {
            Ok(page) => self.page = Some(page),
            Err(e) => {
                write_log(Level::Error, &format!("[Vinny:menu] couldn't open the menu: {e:?}"));
                ui::toast("Vinny: couldn't open the menu on this Discord build");
            }
        }
    }

    fn rerender(&mut self, region: Region) {
        let views = self.menu.region(region, &self.rt, &self.themes);
        if let Some(page) = &mut self.page {
            if let Err(e) = page.rebuild(region, &views) {
                write_log(Level::Error, &format!("[Vinny:menu] redraw failed: {e:?}"));
            }
        }
    }

    /// Runs menu outcomes that don't need to wait. Returns theme URLs to download.
    fn run_outcomes(&mut self, outcomes: Vec<menu::Outcome>) -> Vec<String> {
        let mut fetch = Vec::new();
        let mut redraw = Vec::new();
        for o in outcomes {
            match o {
                menu::Outcome::SavePlugins => self.save_plugins(),
                menu::Outcome::ApplyThemes => self.apply_themes(),
                menu::Outcome::RescanThemes => self.rescan_themes(),
                menu::Outcome::OpenThemesFolder => {
                    if let Err(e) = appearance::open_themes_folder() { ui::toast(&format!("Couldn't open the themes folder: {e:?}")); }
                }
                menu::Outcome::FetchTheme(url) => fetch.push(url),
                menu::Outcome::Rerender(r) => if !redraw.contains(&r) { redraw.push(r) },
            }
        }
        // A Body redraw already includes the regions inside it.
        if redraw.contains(&Region::Body) { redraw.retain(|r| *r == Region::Body); }
        for r in redraw { self.rerender(r); }
        fetch
    }
}

/// Builds a plugin widget's nodes under `parent`, keeping them alive in `out`.
fn build_widget(parent: &ui::Node, w: &core::Widget, out: &mut Vec<ui::Node>) {
    let (tag, component) = match w {
        core::Widget::Text(t) => (NO_ACTION, ui::Component::Text(ui::Text { value: t.clone(), style: ui::TextStyle::Body, color: None })),
        core::Widget::Muted(t) => (NO_ACTION, ui::Component::Text(ui::Text { value: t.clone(), style: ui::TextStyle::Muted, color: None })),
        core::Widget::Button { tag, label, active } => (*tag, ui::Component::Button(ui::Button { label: label.clone(), icon: None, style: ui::ButtonStyle::Icon, active: *active, disabled: false })),
        core::Widget::Image { url, width, height } => (NO_ACTION, ui::Component::Image(ui::Image { url: url.clone(), width: *width, height: *height })),
        core::Widget::Row(_) => (NO_ACTION, ui::Component::Row(stack(false, ui::Align::Center))),
        core::Widget::Column(_) => (NO_ACTION, ui::Component::Column(stack(false, ui::Align::Stretch))),
    };
    let Ok(node) = ui::Node::create(tag, &component) else { return };
    parent.insert(&node, None);
    if let core::Widget::Row(children) | core::Widget::Column(children) = w {
        for c in children { build_widget(&node, c, out); }
    }
    out.push(node);
}

fn to_panel(p: core::Panel) -> ui::Panel {
    ui::Panel {
        image: p.image,
        title: p.title,
        subtitle: p.subtitle,
        progress: None,
        buttons: p.buttons.into_iter().map(|(tag, label, active)| ui::PanelButton { tag: tag as u32, label, icon: None, active }).collect(),
    }
}

impl State {
    /// Redraws every mounted widget and panel. Returns true if a panel is ticking.
    fn refresh_mounts(&mut self) -> bool {
        let now = now_ms();
        let mut ticking = false;
        let State { rt, host, .. } = self;
        for reg in host.regs.values_mut() {
            match reg {
                Reg::Mount { tag, root, nodes, .. } => {
                    // build_widget pushes children before their parent: the last node is root's child.
                    if let Some(top) = nodes.last() { root.remove(top); }
                    nodes.clear();
                    if let Some(w) = rt.widget(*tag) { build_widget(root, &w, nodes); }
                }
                Reg::Panel { tag, panel } => {
                    let p = rt.panel(*tag, now);
                    ticking |= p.as_ref().is_some_and(|p| p.ticking);
                    // Panel buttons carry the plugin's global prefix.
                    let base = *tag & !0xffff;
                    let built = p.map(|p| to_panel_global(p, base));
                    panel.update(built.as_ref());
                }
                _ => {}
            }
        }
        ticking
    }
}

fn to_panel_global(p: core::Panel, base: u32) -> ui::Panel {
    let mut out = to_panel(p);
    for b in &mut out.buttons { b.tag = base | (b.tag & 0xffff); }
    out
}

thread_local! { static TICKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

/// Refreshes mounts; while a panel is ticking, does it again every second.
fn refresh_all() {
    let (ticking, later) = with_state(|s| (s.refresh_mounts(), s.rt.take_later())).unwrap_or_default();
    queue_later(later);
    if ticking && !TICKING.with(|t| t.replace(true)) {
        drop(wit_bindgen::spawn_local(async {
            loop {
                host::sleep(1000).await;
                if !with_state(State::refresh_mounts).unwrap_or(false) { break; }
            }
            TICKING.with(|t| t.set(false));
        }));
    }
}

/// Queues effects from a sync callback; `deferred(EFFECTS_TAG)` runs them.
fn queue_later(effects: Vec<Effect>) {
    if effects.is_empty() { return; }
    let queued = STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(|s| s.later.extend(effects)))).is_some();
    if queued { host::defer(EFFECTS_TAG, 0); }
}

/// `host.defer` tag for name lookups.
const NAMES_TAG: u32 = MENU_TAG_BIT | 0x7fff_fffe;
/// `host.defer` tag for effects queued by sync callbacks.
const EFFECTS_TAG: u32 = MENU_TAG_BIT | 0x7fff_fffd;

fn pad(id: u64) -> String { format!("{id:020}") }

fn text_cell(c: Option<&stores::Cell>) -> Option<String> {
    match c { Some(stores::Cell::Text(t)) if !t.is_empty() => Some(t.clone()), _ => None }
}

/// One user's names from Discord's local cache (`None` if it isn't cached).
async fn query_names(user: u64) -> Option<core::UserNames> {
    let rows = stores::sql(
        "SELECT json_extract(CAST(v AS TEXT), '$.username'), json_extract(CAST(v AS TEXT), '$.global_name') FROM users WHERE k = ? LIMIT 1".into(),
        vec![pad(user)],
    ).await.ok()?;
    let row = rows.rows.first()?;
    let username = text_cell(row.first())?;
    let global_name = text_cell(row.get(1));
    // Member keys are the guild id then the user id, both padded to 20 digits.
    let nicknamed = stores::sql(
        "SELECT 1 FROM members WHERE substr(k, 22) = ? AND json_extract(CAST(v AS TEXT), '$.nick') IS NOT NULL LIMIT 1".into(),
        vec![pad(user)],
    ).await.is_ok_and(|r| !r.rows.is_empty());
    Some(core::UserNames { username, global_name, nicknamed })
}

/// Loads a user's names into the cache (retrying while Discord hasn't cached the
/// user yet), then redraws them.
async fn load_names(user: u64) {
    let mut names = query_names(user).await;
    for wait in [3_000, 10_000, 30_000] {
        if names.is_some() { break; }
        host::sleep(wait).await;
        names = query_names(user).await;
    }
    let found = names.is_some();
    with_state(|s| {
        s.rt.names.loaded(user, names);
        if found { s.host.invalidate(user); }
    });
}

/// Calls Discord's API as the user.
async fn discord_request(method: HttpMethod, path: String, body: Option<String>) -> Result<discord::Response, String> {
    let write = |m| discord_write::Write { method: m, path: path.clone(), body: body.clone() };
    match method {
        HttpMethod::Get => discord::get(path.clone()).await,
        HttpMethod::Post => discord_write::send(write(discord_write::WriteMethod::Post)).await,
        HttpMethod::Put => discord_write::send(write(discord_write::WriteMethod::Put)).await,
        HttpMethod::Patch => discord_write::send(write(discord_write::WriteMethod::Patch)).await,
        HttpMethod::Delete => discord_write::send(write(discord_write::WriteMethod::Delete)).await,
    }
    .map_err(err)
}

/// Downloads a theme's CSS into the cache. Never holds the state across the await.
async fn fetch_theme(url: String) -> Result<(), String> {
    http::require_grant();
    let request = http::Request { method: http::Method::Get, url: Themes::raw_url(&url), headers: vec![], body: None };
    let response = http::fetch(request).await.map_err(err)?;
    if !(200..300).contains(&response.status) { return Err(format!("HTTP {}", response.status)); }
    let css = String::from_utf8(response.body).map_err(|_| "not text".to_string())?;
    if css.trim_start().starts_with('<') { return Err("that link is a web page, not a CSS file".into()); }
    save_json(&format!("{THEME_CACHE}{url}"), &serde_json::Value::String(css));
    Ok(())
}

async fn fetch_themes(urls: Vec<String>) {
    for url in urls {
        let result = fetch_theme(url.clone()).await;
        match &result {
            Ok(()) => write_log(Level::Info, &format!("[Vinny:themes] downloaded {url}")),
            Err(e) => write_log(Level::Warn, &format!("[Vinny:themes] couldn't download {url}: {e}")),
        }
        with_state(|s| {
            s.menu.status = Some(match &result {
                Ok(()) => format!("Downloaded {url}"),
                Err(e) => format!("Couldn't download {url}: {e}"),
            });
            s.apply_themes();
            s.rerender(Region::ThemeStatus);
        });
    }
}

// ------------------------------------------------------------------ exports

impl lifecycle::Guest for Vinny {
    async fn init() -> Result<(), String> {
        let mut rt = Runtime::new(crate::plugins::all());
        rt.load(&load_json(STORE_PLUGINS));
        let themes = Themes::load(&load_json(STORE_THEMES));
        let missing: Vec<String> = themes.online.iter().filter(|u| cached_css(u).is_none()).cloned().collect();

        settings::define(&[settings::Spec {
            key: OPEN_KEY.into(),
            title: "Open Vinny".into(),
            description: Some("Plugins, themes and settings. Shortcut: Ctrl+Alt+V".into()),
            kind: settings::Kind::Button(Some(logo_icon())),
        }]);

        let shortcut = ui::add_shortcut(SHORTCUT_TAG, &ui::Shortcut { key: "v".into(), ctrl: true, shift: false, alt: true }).ok();
        let mut state = State { rt, host: SunbirdHost::default(), menu: Menu::default(), themes, page: None, looks: Vec::new(), _shortcut: shortcut, later: Vec::new(), image_page: None };
        state.rt.start_enabled(&mut state.host);
        state.apply_themes();
        let (running, total) = (state.rt.plugins().filter(|p| p.running).count(), state.rt.plugins().count());
        write_log(Level::Info, &format!("[Vinny:core] Vinny {} on {:?}: {running} of {total} plugins running", crate::VERSION, host::running_on()));
        STATE.with(|s| *s.borrow_mut() = Some(state));

        refresh_all();
        // Download missing online themes after init returns, so a slow network doesn't hold up startup.
        if !missing.is_empty() { drop(wit_bindgen::spawn_local(fetch_themes(missing))); }
        Ok(())
    }

    async fn deferred(tag: u32, id: u64) {
        if tag == NAMES_TAG { load_names(id).await; }
        if tag == EFFECTS_TAG {
            let effects = with_state(|s| std::mem::take(&mut s.later)).unwrap_or_default();
            apply_effects(effects).await;
        }
    }
}

impl settings_handler::Guest for Vinny {
    async fn on_change(_key: String, _value: settings::Value) {}

    async fn on_press(key: String) {
        if key == OPEN_KEY { with_state(State::open_menu); }
    }
}

impl ui_handler::Guest for Vinny {
    fn render(tag: u32, id: u64) -> Option<ui::Rendered> {
        // Hot path, and may arrive re-entrantly: never block or log here.
        let place = place(ui::current_place());
        let (d, queued, later) = STATE.with(|s| {
            let s = s.try_borrow().ok()?;
            let rt = &s.as_ref()?.rt;
            Some((rt.render(tag, id, now_ms(), place, host::current_user()), rt.names.take_queue(), rt.take_later()))
        })?;
        // Names this render needed: look them up after it returns.
        for user in queued { host::defer(NAMES_TAG, user); }
        queue_later(later);
        let d = d?;
        Some(ui::Rendered { pieces: vec![ui::Piece { text: d.text, color: d.color, icons: vec![] }], tint: None })
    }

    async fn on_event(tag: u32, event: ui_handler::Event, _place: types::Place) {
        if tag == SHORTCUT_TAG {
            with_state(State::open_menu);
            return;
        }
        // A plugin's widget or panel button.
        if tag & MENU_TAG_BIT == 0 {
            if matches!(event, ui_handler::Event::Press) {
                let effects = with_state(|s| {
                    let fx = s.rt.on_widget(&mut s.host, tag);
                    s.save_plugins();
                    fx
                }).unwrap_or_default();
                refresh_all();
                apply_effects(effects).await;
            }
            return;
        }
        let event = match event {
            ui_handler::Event::Press => menu::Event::Press,
            ui_handler::Event::Input(s) => menu::Event::Input(s),
            ui_handler::Event::Submit(s) => menu::Event::Submit(s),
            ui_handler::Event::Toggled(b) => menu::Event::Toggled(b),
            ui_handler::Event::Dismissed => {
                with_state(|s| s.page = None);
                return;
            }
            ui_handler::Event::Opened(_) => return,
        };
        let fetch = with_state(|s| {
            let Some((action, _)) = s.page.as_ref().and_then(|p| p.actions.get(&tag).cloned()) else { return vec![] };
            let State { menu, rt, host, themes, .. } = s;
            let outcomes = menu.handle(action, event, rt, host, themes);
            s.run_outcomes(outcomes)
        })
        .unwrap_or_default();
        // A plugin may have been turned on or off, or its settings changed.
        refresh_all();
        if !fetch.is_empty() { fetch_themes(fetch).await; }
    }

    fn action_visible(tag: u32, _message: &entities::Message) -> bool { tag & MENU_TAG_BIT == 0 }

    async fn on_message_action(tag: u32, child: Option<u32>, message: &entities::Message) {
        let info = message_info(message);
        let effects = with_state(|s| s.rt.on_message_action(tag, child, &info)).unwrap_or_default();
        apply_effects(effects).await;
    }

    fn double_tapped(tag: u32, message: &entities::Message) -> Option<ui::Gesture> {
        if tag & MENU_TAG_BIT != 0 { return None; }
        let info = message_info(message);
        let me = host::current_user();
        match with_state(|s| s.rt.on_double_tap(tag, &info, me)).flatten()? {
            Gesture::Reply => Some(ui::Gesture::Reply),
            Gesture::Edit => Some(ui::Gesture::Edit),
        }
    }
}

impl menu_handler::Guest for Vinny {
    fn menu_action_visible(tag: u32, _target: ui::MenuTarget, _id: u64) -> bool { tag & MENU_TAG_BIT == 0 }

    fn menu_children(_tag: u32, _target: ui::MenuTarget, _id: u64) -> Vec<ui::Choice> { vec![] }

    async fn on_menu_action(tag: u32, child: Option<u32>, target: ui::MenuTarget, id: u64) {
        let effects = with_state(|s| s.rt.on_menu(tag, child, from_menu_target(target), id)).unwrap_or_default();
        apply_effects(effects).await;
    }
}

impl messages_handler::Guest for Vinny {
    fn on_send(tag: u32, text: String, at: types::Place) -> messages_handler::Verdict {
        let offset = |at_ms: u64| -> Option<i32> {
            // Units aren't documented: real offsets are within ±14h, so a value
            // beyond ±840 must be seconds rather than minutes.
            let raw = host::local_offset(at_ms)?;
            Some(if raw.abs() > 840 { raw / 60 } else { raw })
        };
        let clock = core::Clock { now_ms: now_ms(), offset_min: &offset, place: place(at) };
        match with_state(|s| s.rt.on_send(tag, &text, &clock)).unwrap_or(Verdict::Keep) {
            Verdict::Keep => messages_handler::Verdict::Keep,
            Verdict::Drop => messages_handler::Verdict::Drop,
            Verdict::Replace(t) => messages_handler::Verdict::Replace(t),
        }
    }

    fn on_emoji_pick(_tag: u32, _emoji: u64, _place: types::Place) -> Option<String> { None }

    fn on_sticker_pick(_tag: u32, _sticker: u64, _place: types::Place) -> bool { false }
}

impl discord_write_handler::Guest for Vinny {
    fn on_request(tag: u32, request: discord::Request, body: &entities::Body) -> discord_write_handler::RequestVerdict {
        let Some(route) = route_of(&request) else { return discord_write_handler::RequestVerdict::Keep };
        let uploads = if route == Route::SendMessage { body.uploads() } else { vec![] };
        let messages = if route == Route::SendMessage { body.messages() } else { vec![] };
        let content = messages.first().and_then(|m| m.content());
        let info = RequestInfo { upload_names: uploads.iter().map(|u| u.filename().unwrap_or_default()).collect(), now_ms: now_ms(), content };
        match with_state(|s| s.rt.on_request(tag, route, &info)).unwrap_or(RequestVerdict::Keep) {
            RequestVerdict::Keep => discord_write_handler::RequestVerdict::Keep,
            RequestVerdict::Drop => discord_write_handler::RequestVerdict::Drop,
            RequestVerdict::Silent { content } => {
                for m in &messages {
                    let flags = m.flags() | entities::MessageFlags::SUPPRESS_NOTIFICATIONS;
                    if let Err(e) = m.set_flags(flags) { write_log(Level::Warn, &format!("[Vinny:core] couldn't send silently: {e:?}")); }
                    if let Some(text) = &content { let _ = m.set_content(text); }
                }
                discord_write_handler::RequestVerdict::Keep
            }
            RequestVerdict::NoReplyPing => {
                for m in body.messages() {
                    if m.reply_to().is_some() { let _ = m.set_reply_ping(false); }
                }
                discord_write_handler::RequestVerdict::Keep
            }
            RequestVerdict::RenameUploads(names) => {
                for (upload, name) in uploads.iter().zip(names) {
                    if let Some(name) = name {
                        if let Err(e) = upload.set_filename(&name) { write_log(Level::Warn, &format!("[Vinny:core] couldn't rename an upload: {e:?}")); }
                    }
                }
                discord_write_handler::RequestVerdict::Keep
            }
        }
    }

    async fn on_response(tag: u32, request: discord::Request, status: u16, body: &entities::Body) -> Option<discord::Response> {
        let route = route_of(&request)?;
        if route == Route::Gifs {
            let path = request.path.split('?').next().unwrap_or("").to_string();
            let swap = with_state(|s| s.rt.swap_response(tag, route, &path, &request.query)).flatten()?;
            http::require_grant();
            let r = http::fetch(http::Request { method: http::Method::Get, url: swap.url, headers: vec![], body: None }).await.ok()?;
            if r.status != 200 { return None; }
            let new = (swap.map)(&String::from_utf8_lossy(&r.body))?;
            return Some(discord::Response { status: 200, body: new.to_string() });
        }
        let json: serde_json::Value = serde_json::from_str(&body.text()?).ok()?;
        let (new, later) = with_state(|s| (s.rt.on_response(tag, route, status, &json), s.rt.take_later()))?;
        apply_effects(later).await;
        Some(discord::Response { status, body: new?.to_string() })
    }
}

impl gateway_handler::Guest for Vinny {
    async fn on_event(tag: u32, payload: &gateway::Payload) {
        let event = payload.event();
        let data: serde_json::Value = serde_json::from_str(&payload.json().to_text()).unwrap_or_default();
        let effects = with_state(|s| s.rt.on_gateway(tag, &event, &data)).unwrap_or_default();
        apply_effects(effects).await;
    }
}

impl rewrite_handler::Guest for Vinny {
    fn on_event(tag: u32, payload: &gateway::Payload) -> rewrite_handler::Verdict {
        let event = payload.event();
        let data: serde_json::Value = serde_json::from_str(&payload.json().to_text()).unwrap_or_default();
        let me = host::current_user();
        let Some(r) = with_state(|s| {
            let mut r = s.rt.on_rewrite(tag, &event, &data, me);
            let queue = !r.later.is_empty();
            s.later.append(&mut r.later);
            (r, queue)
        }) else { return rewrite_handler::Verdict::Keep };
        let (r, queue) = r;
        if queue { host::defer(EFFECTS_TAG, 0); }
        for (name, json) in &r.enqueue {
            if let Err(e) = rewrite::enqueue(name, &json.to_string()) { write_log(Level::Warn, &format!("[Vinny:core] couldn't enqueue {name}: {e:?}")); }
        }
        match r.verdict {
            core::RewriteVerdict::Keep => rewrite_handler::Verdict::Keep,
            core::RewriteVerdict::Drop => rewrite_handler::Verdict::Drop,
            core::RewriteVerdict::Replace(v) => {
                if let Err(e) = rewrite::set_raw_json(payload, &v.to_string()) { write_log(Level::Warn, &format!("[Vinny:core] couldn't rewrite {event}: {e:?}")); }
                rewrite_handler::Verdict::Keep
            }
        }
    }
}

impl commands_handler::Guest for Vinny {
    async fn run(tag: u32, args: String, at: types::Place) -> commands::Outcome {
        let mut outcome = with_state(|s| s.rt.on_command(tag, &args, place(at))).unwrap_or(Outcome::None);
        // A command may chain requests; cap it so a buggy plugin can't loop forever.
        for _ in 0..4 {
            match outcome {
                Outcome::None => return commands::Outcome::None,
                Outcome::Reply(t) => return commands::Outcome::Reply(t),
                Outcome::Send(t) => return commands::Outcome::Send(t),
                Outcome::Request { method, path, body, then } => {
                    let (status, text) = match discord_request(method, path, body).await {
                        Ok(r) => (r.status, r.body),
                        Err(e) => return commands::Outcome::Reply(format!("Request failed: {e}")),
                    };
                    outcome = (then.0)(status, &text);
                }
            }
        }
        commands::Outcome::Reply("Vinny: that command made too many requests.".into())
    }
}

