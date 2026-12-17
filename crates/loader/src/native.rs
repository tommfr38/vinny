//! Vinny's core and plugins, running natively inside Phoenix on Vinny's own
//! hooks: no Sunbird, no WebAssembly. One thread ("vinny") owns the runtime;
//! hooks hand it work through a channel.
//!
//! What runs on Vinny's own hooks so far: gateway events (`gateway.apply`).
//! Host calls for anything else (decorations, menus, commands, request hooks...)
//! fail with "not on Vinny's own hooks yet", so those plugins report that and
//! stay off, and effects that need Discord's UI are logged and skipped.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use vinny::core::{Effect, Handle, Host, HoverButton, Level, MenuPlan, MenuSubject, MenuTarget, Modifier, Param, RequestInfo, RequestVerdict, RewriteVerdict, Route, Runtime, Slot};

pub const STORE_PLUGINS: &str = "vinny.plugins";
const NOT_YET: &str = "not on Vinny's own hooks yet";

/// Work for the vinny thread.
pub enum Work {
    Gateway(Vec<(String, String)>),
    /// Save that a plugin is on or off, and apply it.
    SetEnabled(&'static str, bool),
    /// Save one of a plugin's on/off settings, and apply it.
    SetSetting(&'static str, &'static str, bool),
    /// Turn a plugin on or off now, without waiting for a restart.
    Live(&'static str, bool),
    /// Change one of a plugin's on/off settings now, without waiting for a restart.
    LiveSetting(&'static str, &'static str, bool),
    /// Put a plugin's settings back to these defaults, now if `live`.
    Reset(&'static str, Vec<(&'static str, Value)>, bool),
    /// Save one of a plugin's text or choice settings, and apply it now if `live`.
    SetValue(&'static str, &'static str, Value, bool),
    /// A request Discord is about to make: the plugins' verdict goes back on `reply`.
    Request(Route, std::sync::mpsc::SyncSender<RequestVerdict>),
    /// Gateway events Discord is about to parse, as (name, json): for each, the
    /// new (name, json) if a plugin changed it, goes back on `reply`.
    Rewrite(Vec<(String, String)>, std::sync::mpsc::SyncSender<Vec<Option<(String, String)>>>),
    /// A context menu is opening on `subject`: what running plugins add to it
    /// and take out of it goes back on `reply`.
    MenuPlan(MenuSubject, std::sync::mpsc::SyncSender<MenuPlan>),
    /// A plugin's context-menu item was clicked.
    MenuClick(u32, MenuSubject),
    /// A message is hovered: the hover-toolbar buttons running plugins show on it go back on `reply`.
    HoverButtons(MenuSubject, std::sync::mpsc::SyncSender<Vec<HoverButton>>),
    /// A plugin's hover-toolbar button was clicked.
    HoverClick(u32, MenuSubject),
}

/// Whether any running plugin has a hover-toolbar button (kept by the vinny
/// thread's loop): with none, hovering a message never asks the vinny thread.
static HOVER_ANY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The plugins' hover-toolbar buttons per message, as last answered. The
/// toolbar is drawn on Discord's UI thread whenever a hovered message redraws,
/// so it reads this instead of asking every time. A message's entry goes when
/// its look changes ([`hover_changed`]); all go when the set of buttons
/// running plugins registered changes.
static HOVER: Mutex<Option<HashMap<u64, Vec<HoverButton>>>> = Mutex::new(None);

/// Messages whose hover-toolbar buttons the vinny thread was asked for and hasn't answered yet.
static HOVER_ASKED: Mutex<Option<BTreeSet<u64>>> = Mutex::new(None);

/// The hover-toolbar buttons plugins show on the message `subject` (kind
/// Message, with its ids), from Discord's UI thread. The vinny thread is asked
/// once per message and answers into [`HOVER`]; this waits for it 5 ms at most,
/// so a busy vinny thread never holds Discord's UI up. A later answer redraws
/// the message's row.
pub fn hover_buttons(subject: MenuSubject) -> Vec<HoverButton> {
    let Some(id) = subject.message_id else { return Vec::new() };
    if !HOVER_ANY.load(std::sync::atomic::Ordering::Relaxed) { return Vec::new(); }
    if let Some(b) = HOVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&id)) { return b.clone(); }
    if !HOVER_ASKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(BTreeSet::new).insert(id) { return Vec::new(); }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::HoverButtons(subject, tx));
    rx.recv_timeout(Duration::from_millis(5)).unwrap_or_else(|_| {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log("hover toolbar: the plugins answered after 5 ms; the row is redrawn when they do"));
        Vec::new()
    })
}

/// The vinny thread's answer for one message's hover-toolbar buttons.
fn hover_answer(id: u64, buttons: Vec<HoverButton>) {
    let mut cache = HOVER.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    if cache.len() > 4096 { cache.clear(); }
    cache.insert(id, buttons);
    if let Some(asked) = HOVER_ASKED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { asked.remove(&id); }
}

/// A message's look changed (or every message's, with `None`): its hover-toolbar
/// buttons are asked again on the next draw.
pub fn hover_changed(id: Option<u64>) {
    let mut cache = HOVER.lock().unwrap_or_else(|e| e.into_inner());
    match (id, cache.as_mut()) {
        (Some(id), Some(m)) => { m.remove(&id); }
        (None, _) => *cache = None,
        _ => {}
    }
}

/// A plugin's hover-toolbar button was clicked (from Discord's UI thread; runs on the vinny thread).
pub fn hover_click(tag: u32, subject: MenuSubject) { send(Work::HoverClick(tag, subject)); }

/// What the plugins do to a context menu opening on `subject`, asked from
/// Discord's UI thread. Waits a short while at most; if the vinny thread doesn't
/// answer in time, the menu opens as Discord built it.
pub fn menu_plan(subject: MenuSubject) -> MenuPlan {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::MenuPlan(subject, tx));
    rx.recv_timeout(Duration::from_millis(60)).unwrap_or_else(|_| {
        crate::log("menu: plugins took over 60 ms; the menu opened as Discord built it");
        MenuPlan::default()
    })
}

/// The plugins' changes to gateway events, from the hook on Discord's event
/// thread. Waits a short while at most; if the vinny thread doesn't answer in
/// time, the events go ahead unchanged.
pub fn rewrite(events: Vec<(String, String)>) -> Vec<Option<(String, String)>> {
    let n = events.len();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::Rewrite(events, tx));
    rx.recv_timeout(Duration::from_millis(150)).unwrap_or_else(|_| {
        crate::log(&format!("gateway: plugins took over 150 ms; {} event(s) went by unchanged", n));
        vec![None; n]
    })
}

/// Whether a running plugin intercepts Discord's "you're typing" request:
/// checked on Discord's thread before asking the vinny thread.
pub static TYPING_WATCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The plugins' verdict on a request, from a hook on Discord's thread. Waits a
/// short while at most; if the vinny thread doesn't answer in time, the request goes ahead.
pub fn verdict(route: Route) -> RequestVerdict {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    send(Work::Request(route, tx));
    rx.recv_timeout(Duration::from_millis(100)).unwrap_or(RequestVerdict::Keep)
}

/// One of a plugin's settings, as its popup shows it.
#[derive(Clone, Copy)]
pub struct Setting {
    pub key: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// The id of its switch.
    pub id: &'static str,
    /// The saved choice, if it is an on/off setting; other kinds can't be
    /// changed here yet.
    pub value: Option<bool>,
    applied: Option<bool>,
    default: Option<bool>,
    /// How it is changed: a switch, a text box or a list of choices.
    pub kind: Kind,
}

/// The ways a setting is changed on the page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Switch,
    Text,
    /// (value, label) of each choice.
    Choice(&'static [(&'static str, &'static str)]),
    /// Numbers and anything else: not changeable on the page yet.
    Other,
}

/// The text and choice settings' values, by (plugin, setting): what the page shows.
static TEXTS: Mutex<BTreeMap<(&'static str, &'static str), String>> = Mutex::new(BTreeMap::new());

/// Whether a text or choice setting of a plugin that only reads its settings at
/// start was changed: it waits for a restart.
static TEXT_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Every setting's default, by (plugin, setting).
static DEFAULTS: Mutex<BTreeMap<(&'static str, &'static str), Value>> = Mutex::new(BTreeMap::new());

/// Puts all of a plugin's settings back to their defaults: saved, and at once
/// where the plugin follows its settings live. False if there is no such plugin.
pub fn reset_settings(index: usize) -> Option<&'static str> {
    let defaults = DEFAULTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (name, values) = {
        let mut rows = shown();
        let row = rows.get_mut(index)?;
        let name = row.name;
        let live = LIVE.contains(&name);
        let mut values = vec![];
        for s in &mut row.settings {
            let Some(value) = defaults.get(&(name, s.key)).cloned() else { continue };
            match s.kind {
                Kind::Switch => {
                    s.value = value.as_bool();
                    if live { s.applied = s.value; }
                }
                Kind::Text | Kind::Choice(_) => {
                    TEXTS.lock().unwrap_or_else(|e| e.into_inner()).insert((name, s.key), value.as_str().unwrap_or_default().to_string());
                }
                Kind::Other => {}
            }
            values.push((s.key, value));
        }
        if !live { TEXT_HELD.store(true, std::sync::atomic::Ordering::Relaxed); }
        (name, values)
    };
    send(Work::Reset(name, values, LIVE.contains(&name)));
    Some(name)
}

/// A text or choice setting's value as the page shows it.
pub fn text_setting(name: &str, key: &str) -> String {
    TEXTS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|((n, k), _)| *n == name && *k == key).map(|(_, v)| v.clone()).unwrap_or_default()
}

/// Sets a text or choice setting: saved, and at once where the plugin follows
/// its settings live. Nothing happens if it is already that.
pub fn set_text_setting(name: &'static str, key: &'static str, value: String) {
    {
        let mut texts = TEXTS.lock().unwrap_or_else(|e| e.into_inner());
        if texts.get(&(name, key)) == Some(&value) { return; }
        texts.insert((name, key), value.clone());
    }
    let live = LIVE.contains(&name);
    if !live { TEXT_HELD.store(true, std::sync::atomic::Ordering::Relaxed); }
    send(Work::SetValue(name, key, Value::String(value), live));
}

/// A plugin as the settings page shows it.
#[derive(Clone)]
pub struct PluginRow {
    pub name: &'static str,
    /// The id of its switch.
    pub id: &'static str,
    pub settings: Vec<Setting>,
    /// Its category, shown as a tag.
    pub tag: &'static str,
    pub description: &'static str,
    /// The saved choice.
    pub enabled: bool,
    /// Whether it can run at all on Vinny's hooks so far.
    pub works: bool,
    /// The choice that is in effect: what Discord started with, or what the
    /// launcher has applied since.
    applied: bool,
}

#[cfg(test)]
impl PluginRow {
    pub fn sample(name: &'static str, description: &'static str, tag: &'static str, works: bool, enabled: bool) -> Self {
        PluginRow { name, id: "", settings: vec![], tag, description, enabled, works, applied: enabled }
    }
}

/// What the settings page shows, published by the vinny thread: every plugin,
/// by name. The order never changes.
static SHOWN: Mutex<Vec<PluginRow>> = Mutex::new(Vec::new());

fn shown() -> std::sync::MutexGuard<'static, Vec<PluginRow>> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn plugins() -> Vec<PluginRow> {
    shown().clone()
}

/// Whether a choice made on the page is waiting for a restart.
pub fn restart_needed(rows: &[PluginRow]) -> bool {
    TEXT_HELD.load(std::sync::atomic::Ordering::Relaxed)
        || rows.iter().any(|r| r.enabled != r.applied || r.settings.iter().any(|s| s.value != s.applied))
}

/// Plugins whose hooks follow their switches and settings at once (the rest
/// wait for a restart).
const LIVE: &[&str] = &["SilentTyping", "CustomRPC", "GameActivityToggle"];

/// The nth plugin's switch was flipped: shows it at once and has the vinny
/// thread save it. Returns its name and new state, or nothing if it can't run.
pub fn toggle_plugin(index: usize) -> Option<(&'static str, bool)> {
    let (name, on) = {
        let mut rows = shown();
        let row = rows.get_mut(index).filter(|r| r.works)?;
        row.enabled = !row.enabled;
        if LIVE.contains(&row.name) { row.applied = row.enabled; }
        (row.name, row.enabled)
    };
    send(if LIVE.contains(&name) { Work::Live(name, on) } else { Work::SetEnabled(name, on) });
    Some((name, on))
}

/// The nth plugin's kth setting was switched. Returns the plugin, the setting
/// and its new state.
pub fn toggle_setting(index: usize, k: usize) -> Option<(&'static str, &'static str, bool)> {
    let (name, key, on) = {
        let mut rows = shown();
        let row = rows.get_mut(index).filter(|r| r.works)?;
        let name = row.name;
        let setting = row.settings.get_mut(k)?;
        let on = !setting.value?;
        setting.value = Some(on);
        if LIVE.contains(&name) { setting.applied = Some(on); }
        (name, setting.key, on)
    };
    send(if LIVE.contains(&name) { Work::LiveSetting(name, key, on) } else { Work::SetSetting(name, key, on) });
    // GameActivityToggle's "Is enabled" is Discord's own "Share my activity".
    if name == "GameActivityToggle" && key == "isEnabled" { crate::panel::apply(on); }
    Some((name, key, on))
}

/// Sets the named plugin's named on/off setting, if it isn't that already.
pub fn set_named_setting(plugin: &str, key: &str, on: bool) {
    let now = shown().iter().find(|r| r.name == plugin)
        .and_then(|r| r.settings.iter().find(|s| s.key == key)).and_then(|s| s.value);
    if now.is_some_and(|v| v != on) { toggle_named_setting(plugin, key); }
}

/// Switches the named plugin's named on/off setting, as its switch in the
/// plugin's popup would. Returns the new state.
pub fn toggle_named_setting(plugin: &str, key: &str) -> Option<bool> {
    let (index, k) = {
        let rows = shown();
        let index = rows.iter().position(|r| r.name == plugin)?;
        (index, rows[index].settings.iter().position(|s| s.key == key)?)
    };
    toggle_setting(index, k).map(|(_, _, on)| on)
}

/// The rows of the settings page, with everything but the choices made once.
fn describe(rt: &Runtime) -> Vec<PluginRow> {
    let leak = |s: String| &*Box::leak(s.into_boxed_str());
    let mut probe = Runtime::new(vinny::plugins::all());
    let mut host = NativeHost::probe();
    let mut rows: Vec<PluginRow> = rt.plugins().map(|p| {
        probe.set_enabled(&mut host, p.name, true);
        let settings = p.options.iter().map(|o| {
            let value = p.config.get(o.key).and_then(Value::as_bool);
            let default = o.default_value().as_bool();
            let kind = match o.kind {
                vinny::core::OptKind::Bool(_) => Kind::Switch,
                vinny::core::OptKind::Text(_) | vinny::core::OptKind::Multiline(_) => Kind::Text,
                vinny::core::OptKind::Select { options, .. } => Kind::Choice(options),
                vinny::core::OptKind::Number(_) => Kind::Other,
            };
            DEFAULTS.lock().unwrap_or_else(|e| e.into_inner()).insert((p.name, o.key), o.default_value());
            if matches!(kind, Kind::Text | Kind::Choice(_)) {
                TEXTS.lock().unwrap_or_else(|e| e.into_inner()).insert((p.name, o.key), p.config.str(o.key).to_string());
            }
            Setting { key: o.key, title: o.title, description: o.description, id: leak(format!("vinny-setting-{}-{}", p.name, o.key)), value, applied: value, default, kind }
        }).collect();
        PluginRow { name: p.name, id: leak(format!("vinny-plugin-{}", p.name)), settings, tag: p.category.label(), description: p.description, enabled: p.enabled, works: probe.is_running(p.name), applied: p.enabled }
    }).collect();
    rows.sort_by_key(|r| r.name.to_lowercase());
    rows
}

/// What was switched on the page since Discord started: (plugin, "") for the
/// plugin itself, else (plugin, setting).
type Held = BTreeSet<(&'static str, &'static str)>;

/// Takes the choices on disk into the rows. Those made on the page (`held`)
/// wait for a restart, so `saved` is given back with them as they were applied.
fn refresh(rows: &mut [PluginRow], saved: &mut Value, held: &Held) {
    for row in rows {
        if let Some(on) = saved["enabled"][row.name].as_bool() { row.enabled = on; }
        if held.contains(&(row.name, "")) {
            saved["enabled"][row.name] = row.applied.into();
        } else {
            row.applied = row.enabled;
        }
        for s in &mut row.settings {
            if matches!(s.kind, Kind::Text | Kind::Choice(_)) {
                if let Some(v) = saved["options"][row.name][s.key].as_str() {
                    TEXTS.lock().unwrap_or_else(|e| e.into_inner()).insert((row.name, s.key), v.to_string());
                }
                continue;
            }
            s.value = saved["options"][row.name][s.key].as_bool().or(s.default);
            match s.applied {
                Some(applied) if held.contains(&(row.name, s.key)) => saved["options"][row.name][s.key] = applied.into(),
                _ => s.applied = s.value,
            }
        }
    }
}

/// Quits Discord and opens it again, so held-back choices take effect.
pub fn restart() {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    unsafe extern "C" { fn kill(pid: i32, signal: i32) -> i32; }
    const SIGTERM: i32 = 15;
    let Some(app) = std::env::current_exe().ok().and_then(|e| e.ancestors().nth(3).map(PathBuf::from)) else { return };
    let pid = std::process::id();
    // A shell of its own waits for this process to go, then opens the app.
    let script = "while /bin/kill -0 \"$1\" 2>/dev/null; do /bin/sleep 0.2; done; /bin/sleep 1; /usr/bin/open -a \"$2\"";
    let waiter = std::process::Command::new("/bin/sh")
        .args(["-c", script, "sh", &pid.to_string()])
        .arg(app)
        .env_remove("DYLD_INSERT_LIBRARIES")
        .process_group(0)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn();
    match waiter {
        Ok(_) => unsafe { kill(pid as i32, SIGTERM); },
        Err(e) => crate::log(&format!("couldn't restart: {e}")),
    }
}

/// Saves one plugin's on/off choice. Takes the same lock as the launcher, so
/// neither loses the other's change.
pub fn write_enabled(path: &std::path::Path, name: &str, on: bool) -> Result<(), String> {
    write_choice(path, |saved| saved["enabled"][name] = on.into())
}

fn write_choice(path: &std::path::Path, change: impl FnOnce(&mut Value)) -> Result<(), String> {
    let lock = std::fs::File::create(path.with_file_name("settings.lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let (mut store, mut saved) = load_store(path)?;
    change(&mut saved);
    store.insert(STORE_PLUGINS.into(), saved.to_string());
    save_store(path, &store).map_err(|e| e.to_string())
}

static TX: OnceLock<Mutex<Sender<Work>>> = OnceLock::new();

/// Called from hooks on Discord's threads: never blocks for long, never panics.
pub fn send(work: Work) {
    if let Some(tx) = TX.get() { if let Ok(tx) = tx.lock() { let _ = tx.send(work); } }
}

#[derive(Default)]
pub struct NativeHost {
    next: u32,
    /// handle → (tag, event)
    subs: HashMap<u32, (u32, String)>,
    /// handle → (tag, route): requests plugins intercept.
    intercepts: HashMap<u32, (u32, Route)>,
    /// handle → (tag, event): gateway events plugins rewrite.
    rewrites: HashMap<u32, (u32, String)>,
    /// Handles of statuses shown (CustomRPC): one at a time.
    activities: std::collections::HashSet<u32>,
    quiet: bool,
}

impl NativeHost {
    pub fn probe() -> Self { Self { quiet: true, ..Self::default() } }
    fn grant(&mut self) -> Handle { self.next += 1; Handle(self.next) }
    /// Tags subscribed to `event`.
    /// Tags intercepting `route`.
    pub fn tags_for_route(&self, route: Route) -> Vec<u32> {
        let mut t: Vec<u32> = self.intercepts.values().filter(|(_, r)| *r == route).map(|(t, _)| *t).collect();
        t.sort_unstable();
        t
    }
    fn publish_intercepts(&self) {
        if self.quiet { return; }
        TYPING_WATCHED.store(!self.tags_for_route(Route::Typing).is_empty(), std::sync::atomic::Ordering::Relaxed);
    }
    /// Tags rewriting `event`.
    pub fn tags_for_rewrite(&self, event: &str) -> Vec<u32> {
        let mut t: Vec<u32> = self.rewrites.values().filter(|(_, e)| e == event).map(|(t, _)| *t).collect();
        t.sort_unstable();
        t
    }
    fn publish_rewrites(&self) {
        if self.quiet { return; }
        let mut names: Vec<String> = self.rewrites.values().map(|(_, e)| e.clone()).collect();
        names.sort();
        names.dedup();
        if let Ok(mut w) = crate::gateway::REWRITTEN.lock() { *w = names; }
    }
    pub fn tags_for(&self, event: &str) -> Vec<u32> {
        let mut t: Vec<u32> = self.subs.values().filter(|(_, e)| e == event).map(|(t, _)| *t).collect();
        t.sort_unstable();
        t
    }
}

impl Host for NativeHost {
    fn require_requests(&self) -> Result<(), String> { Err("Discord API requests unavailable".into()) }
    fn log(&self, level: Level, text: &str) {
        // Plugin messages can name people (friends, servers), which no pattern
        // can reliably spot: they go to stderr only, never the log file.
        if !self.quiet { eprintln!("[vinny] [{level:?}] {}", crate::scrub::scrub(text)); }
    }
    fn now_ms(&self) -> u64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }
    fn subscribe(&mut self, tag: u32, event: &str) -> Result<Handle, String> {
        let h = self.grant();
        self.subs.insert(h.0, (tag, event.to_string()));
        Ok(h)
    }
    fn release(&mut self, handle: Handle) {
        self.subs.remove(&handle.0);
        if self.intercepts.remove(&handle.0).is_some() { self.publish_intercepts(); }
        if self.rewrites.remove(&handle.0).is_some() { self.publish_rewrites(); }
        if self.activities.remove(&handle.0) && !self.quiet { crate::rpc::set(None); }
    }
    fn activity(&mut self, _: u32, activity: &Value) -> Result<Handle, String> {
        let h = self.grant();
        self.activities.insert(h.0);
        if !self.quiet { crate::rpc::set(Some(activity.clone())); }
        Ok(h)
    }
    fn local_offset_ms(&self) -> i64 { crate::rpc::local_offset_ms() }
    fn decorate(&mut self, _: u32, _: Slot, _: i32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn hook_send(&mut self, _: u32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn intercept(&mut self, tag: u32, route: Route) -> Result<Handle, String> {
        // Only "you're typing" is on Vinny's own hooks so far (ops.typing).
        if route != Route::Typing { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.intercepts.insert(h.0, (tag, route));
        self.publish_intercepts();
        Ok(h)
    }
    fn mount(&mut self, _: u32, slot: &str) -> Result<Handle, String> {
        // Only the account panel's buttons are on Vinny's own hooks so far
        // (`panel`, which draws while the plugin is on).
        if slot != "account-actions" { return Err(NOT_YET.into()); }
        Ok(self.grant())
    }
    fn user_panel(&mut self, _: u32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn profile_section(&mut self, _: u32, _: &str, _: i32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn intercept_responses(&mut self, _: u32, _: Route) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn command(&mut self, _: u32, _: &str, _: &str, _: &[Param]) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn menu_action(&mut self, _: u32, _: MenuTarget, _: &str, _: &[&str]) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn message_action(&mut self, _: u32, _: &str, _: &[&str]) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn tweak(&mut self, _: &str) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn double_tap(&mut self, _: u32, _: Option<Modifier>) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn rewrite(&mut self, tag: u32, event: &str) -> Result<Handle, String> {
        // Changed when Discord starts parsing a batch (`gateway.prepare`). The hook is
        // installed after the plugins start; where it's refused the log says so.
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) { return Err(NOT_YET.into()); }
        let h = self.grant();
        self.rewrites.insert(h.0, (tag, event.to_string()));
        self.publish_rewrites();
        Ok(h)
    }
}

/// Vinny's own storage: a JSON object of string values (`~/Library/Application Support/Vinny/storage.json`).
pub type Store = BTreeMap<String, String>;

pub fn load_store(path: &std::path::Path) -> Result<(Store, Value), String> {
    let store: Store = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("invalid storage.json: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store::new(),
        Err(e) => return Err(e.to_string()),
    };
    let saved: Value = match store.get(STORE_PLUGINS) {
        Some(text) => serde_json::from_str(text).map_err(|e| format!("invalid plugin settings: {e}"))?,
        None => serde_json::json!({"version":1,"enabled":{},"options":{}}),
    };
    if !saved.is_object() || ["enabled", "options"].iter().any(|k| saved.get(k).is_some_and(|v| !v.is_object()))
        || saved["options"].as_object().is_some_and(|opts| opts.values().any(|v| !v.is_object())) {
        return Err("invalid plugin settings structure".into());
    }
    Ok((store, saved))
}

pub fn save_store(path: &std::path::Path, store: &Store) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(store)?)?;
    std::fs::rename(tmp, path)
}

pub struct Vinny {
    pub rt: Runtime,
    pub host: NativeHost,
    store_path: PathBuf,
    store_seen: Option<SystemTime>,
    held: Held,
    timers: Vec<(Instant, Vec<Effect>)>,
    /// The runtime's generation at the last [`Vinny::follow_plugins`] (`u64::MAX`: never looked).
    generation: u64,
}

impl Vinny {
    pub fn boot(store_path: PathBuf) -> Vinny {
        let mut rt = Runtime::new(vinny::plugins::all());
        let store_seen = std::fs::metadata(&store_path).and_then(|m| m.modified()).ok();
        match load_store(&store_path) {
            Ok((_, saved)) => rt.load(&saved),
            Err(e) => crate::log(&e),
        }
        let mut host = NativeHost::default();
        rt.start_enabled(&mut host);
        Vinny { rt, host, store_path, store_seen, held: BTreeSet::new(), timers: vec![], generation: u64::MAX }
    }

    /// Writes only ever change one choice in what is on disk (`write_enabled`).
    /// Never echo a stale snapshot back.
    fn reload_if_changed(&mut self) {
        let now = std::fs::metadata(&self.store_path).and_then(|m| m.modified()).ok();
        if now == self.store_seen { return; }
        self.store_seen = now;
        self.reload();
    }

    /// If a choice couldn't be saved, shows what is on disk again.
    fn saved(&mut self, wrote: Result<(), String>) {
        if let Err(e) = wrote {
            crate::log(&format!("couldn't save settings: {e}"));
            self.reload();
        }
    }

    /// Shows what is on disk and applies it, except what waits for a restart.
    fn reload(&mut self) {
        match load_store(&self.store_path) {
            Ok((_, mut saved)) => {
                refresh(&mut shown(), &mut saved, &self.held);
                self.rt.reload(&mut self.host, &saved);
            }
            Err(e) => crate::log(&e),
        }
    }

    /// Delivers one gateway event to the plugins subscribed to it; returns their effects.
    pub fn gateway(&mut self, event: &str, json: &str) -> Vec<Effect> {
        let tags = self.host.tags_for(event);
        if tags.is_empty() { return vec![]; }
        let data: Value = serde_json::from_str(json).unwrap_or(Value::Null);
        // Gateway payloads arrive whole ({"t","s","op","d"}) or as just "d".
        let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { &data };
        let mut fx: Vec<Effect> = tags.into_iter().flat_map(|t| self.rt.on_gateway(t, event, d)).collect();
        fx.extend(self.rt.take_later());
        fx
    }

    /// What the plugins make of one gateway event before Discord parses it:
    /// the new (name, json), or None to leave it. An event can be changed or
    /// turned into one other event; dropping events or adding more isn't
    /// possible yet (they are kept, and the log says so).
    pub fn rewrite_event(&mut self, event: &str, json: &str) -> Option<(String, String)> {
        let tags = self.host.tags_for_rewrite(event);
        if tags.is_empty() { return None; }
        let data: Value = serde_json::from_str(json).ok()?;
        // Gateway payloads arrive whole ({"t","s","op","d"}) or as just "d".
        let whole = data.get("op").is_some() && data.get("d").is_some();
        let mut d = if whole { data["d"].clone() } else { data.clone() };
        let mut name = event.to_string();
        let mut changed = false;
        for t in tags {
            let r = self.rt.on_rewrite(t, &name, &d, crate::gateway::me());
            self.apply(r.later);
            let extra = match r.verdict {
                RewriteVerdict::Keep => r.enqueue.len(),
                RewriteVerdict::Replace(v) => { d = v; changed = true; r.enqueue.len() }
                RewriteVerdict::Drop if r.enqueue.len() == 1 => {
                    let (n, v) = r.enqueue.into_iter().next().unwrap();
                    (name, d, changed) = (n, v, true);
                    0
                }
                RewriteVerdict::Drop => { crate::log(&format!("gateway: a plugin wanted a {event} dropped, which Vinny can't do yet; kept it")); r.enqueue.len() }
            };
            if extra > 0 { crate::log(&format!("gateway: {extra} event(s) a plugin added after a {event} were skipped (not possible yet)")); }
            if name != event { break; }
        }
        if !changed {
            if event == "MESSAGE_DELETE" { crate::log("gateway: a MESSAGE_DELETE went by unchanged: no plugin kept that message"); }
            return None;
        }
        let out = if whole {
            let mut data = data;
            data["d"] = d;
            if data.get("t").is_some() { data["t"] = Value::String(name.clone()); }
            data
        } else { d };
        Some((name, out.to_string()))
    }

    /// Carries out effects. Ones that need Discord's UI or API aren't on Vinny's own hooks yet.
    pub fn apply(&mut self, effects: Vec<Effect>) {
        for e in effects {
            match e {
                Effect::Notify { title, body, timeout } => crate::notifications::plugin(title, body, timeout),
                Effect::Toast(t) => crate::notifications::plugin("Vinny".into(), Some(t), Some(Duration::from_secs(3))),
                Effect::Copy(t) => copy(&t),
                Effect::OpenUrl(u) if u.starts_with("https://") || u.starts_with("http://") => { let _ = std::process::Command::new("/usr/bin/open").arg(&u).spawn(); }
                Effect::Fetch { url, then } => {
                    let (status, body) = fetch(&url);
                    let next = (then.0)(status, &body);
                    self.apply(next);
                }
                Effect::Delay { ms, then } => self.timers.push((Instant::now() + Duration::from_millis(ms as u64), then)),
                Effect::MessageLook { id, deleted, plain, edits } => crate::message_row::set(id, crate::message_row::Look { deleted, plain, edits }),
                Effect::DropMessage { channel_id, message_id } => crate::forget::request(channel_id, message_id),
                other => crate::log(&format!("skipped effect ({NOT_YET}): {}", effect_name(&other))),
            }
        }
    }

    /// Keeps what Vinny changed in Discord for a plugin in step with that plugin
    /// running (D25): what switched-off plugins undo is done, CustomRPC's
    /// Streaming patch, MessageLogger's looks, and the hover toolbar's buttons.
    fn follow_plugins(&mut self) {
        let undone = self.rt.take_undone();
        if !undone.is_empty() { self.apply(undone); }
        crate::rpc::streaming(self.rt.is_running("CustomRPC"));
        crate::message_row::follow(self.rt.is_running("MessageLogger"));
        // A plugin started or stopped (or restarted, which resets what it
        // knows): the hover toolbar's buttons are asked again.
        if self.rt.generation() != self.generation {
            self.generation = self.rt.generation();
            HOVER_ANY.store(!self.rt.hover_button_tags().is_empty(), std::sync::atomic::Ordering::Relaxed);
            hover_changed(None);
        }
    }

    /// The vinny thread's loop.
    pub fn run(mut self, rx: Receiver<Work>) {
        let (mut seen, mut delivered, mut last_report) = (0u64, 0u64, Instant::now());
        loop {
            if last_report.elapsed() >= Duration::from_secs(30) && seen > 0 {
                crate::log(&format!("gateway: {seen} events seen, {delivered} delivered to plugins (last 30 s)"));
                (seen, delivered, last_report) = (0, 0, Instant::now());
            }
            let wait = self.timers.iter().map(|(at, _)| at.saturating_duration_since(Instant::now())).min().unwrap_or(Duration::from_secs(2)).min(Duration::from_secs(2));
            match rx.recv_timeout(wait) {
                Ok(Work::Rewrite(events, reply)) => {
                    let out = events.iter().map(|(name, json)| self.rewrite_event(name, json)).collect();
                    let _ = reply.try_send(out);
                }
                Ok(Work::MenuPlan(subject, reply)) => {
                    let _ = reply.try_send(self.rt.menu_plan(&subject));
                }
                Ok(Work::MenuClick(tag, subject)) => {
                    let fx = self.rt.on_menu_item(tag, &subject);
                    self.apply(fx);
                }
                Ok(Work::HoverButtons(subject, reply)) => {
                    let buttons = self.rt.hover_buttons(&subject);
                    if let Some(id) = subject.message_id {
                        hover_answer(id, buttons.clone());
                        // The toolbar was drawn without them: draw it again.
                        if reply.try_send(buttons).is_err() { crate::message_row::redraw_soon(id); }
                    }
                }
                Ok(Work::HoverClick(tag, subject)) => {
                    let fx = self.rt.on_hover_button(tag, &subject);
                    self.apply(fx);
                }
                Ok(Work::Gateway(events)) => {
                    for (name, json) in events {
                        seen += 1;
                        if !self.host.tags_for(&name).is_empty() { delivered += 1; }
                        let fx = self.gateway(&name, &json);
                        self.apply(fx);
                    }
                }
                Ok(Work::Request(route, reply)) => {
                    let req = RequestInfo { now_ms: self.host.now_ms(), ..RequestInfo::default() };
                    let v = self.host.tags_for_route(route).into_iter()
                        .map(|t| self.rt.on_request(t, route, &req))
                        .find(|v| *v != RequestVerdict::Keep)
                        .unwrap_or(RequestVerdict::Keep);
                    let _ = reply.try_send(v);
                }
                Ok(Work::Live(name, on)) => {
                    self.rt.set_enabled(&mut self.host, name, on);
                    self.held.remove(&(name, ""));
                    let wrote = write_enabled(&self.store_path, name, on);
                    self.saved(wrote);
                }
                Ok(Work::LiveSetting(name, key, on)) => {
                    self.rt.set_option(&mut self.host, name, key, on.into());
                    self.held.remove(&(name, key));
                    let wrote = write_choice(&self.store_path, |saved| saved["options"][name][key] = on.into());
                    self.saved(wrote);
                }
                Ok(Work::Reset(name, values, live)) => {
                    for (key, value) in &values {
                        if live {
                            self.rt.set_option(&mut self.host, name, key, value.clone());
                            self.held.remove(&(name, *key));
                        } else {
                            self.held.insert((name, *key));
                        }
                    }
                    let wrote = write_choice(&self.store_path, |saved| {
                        for (key, value) in values { saved["options"][name][key] = value; }
                    });
                    self.saved(wrote);
                }
                Ok(Work::SetValue(name, key, value, live)) => {
                    if live {
                        self.rt.set_option(&mut self.host, name, key, value.clone());
                    } else {
                        self.held.insert((name, key));
                    }
                    let wrote = write_choice(&self.store_path, |saved| saved["options"][name][key] = value);
                    self.saved(wrote);
                }
                Ok(Work::SetEnabled(name, on)) => {
                    self.held.insert((name, ""));
                    let wrote = write_enabled(&self.store_path, name, on);
                    self.saved(wrote);
                }
                Ok(Work::SetSetting(name, key, on)) => {
                    self.held.insert((name, key));
                    let wrote = write_choice(&self.store_path, |saved| saved["options"][name][key] = on.into());
                    self.saved(wrote);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            let due: Vec<Vec<Effect>> = { let (due, keep) = std::mem::take(&mut self.timers).into_iter().partition(|(at, _)| *at <= now); self.timers = keep; due.into_iter().map(|(_, f)| f).collect() };
            for fx in due { self.apply(fx); }
            self.reload_if_changed();
            self.follow_plugins();
        }
    }
}

/// Starts the vinny thread; hooks reach it with [`send`].
pub fn start(store_path: PathBuf) {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = TX.set(Mutex::new(tx));
    let spawned = std::thread::Builder::new().name("vinny".into()).spawn(move || {
        let mut v = Vinny::boot(store_path);
        let rows = describe(&v.rt);
        *shown() = rows;
        let (running, total) = (v.rt.plugins().filter(|p| p.running).count(), v.rt.plugins().count());
        crate::log(&format!("Vinny {} running natively on its own hooks: {running} of {total} plugins started", vinny::VERSION));
        v.follow_plugins();
        v.run(rx);
    });
    if let Err(e) = spawned { crate::log(&format!("couldn't start the vinny thread: {e}")); }
}

/// The signed-in user's ID from READY (whole payload or just "d"). Once a session.
fn effect_name(e: &Effect) -> &'static str {
    match e {
        Effect::Copy(_) => "Copy", Effect::Toast(_) => "Toast", Effect::InsertComposer(_) => "InsertComposer", Effect::OpenUrl(_) => "OpenUrl",
        Effect::Notify { .. } => "Notify", Effect::Fetch { .. } => "Fetch", Effect::Sql { .. } => "Sql", Effect::Refresh => "Refresh",
        Effect::SetOwnOption { .. } => "SetOwnOption", Effect::ShowImage { .. } => "ShowImage", Effect::ShowCode { .. } => "ShowCode",
        Effect::Delay { .. } => "Delay", Effect::Enqueue { .. } => "Enqueue", Effect::Redraw(_) => "Redraw", Effect::Request { .. } => "Request", Effect::MessageLook { .. } => "MessageLook",
        Effect::DropMessage { .. } => "DropMessage",
    }
}

fn copy(text: &str) {
    use std::io::Write;
    if let Ok(mut c) = std::process::Command::new("/usr/bin/pbcopy").stdin(std::process::Stdio::piped()).spawn() {
        if let Some(mut i) = c.stdin.take() { let _ = i.write_all(text.as_bytes()); }
        let _ = c.wait();
    }
}

fn fetch(url: &str) -> (u16, String) {
    match ureq::get(url).timeout(Duration::from_secs(15)).call() {
        Ok(r) => (r.status(), r.into_string().unwrap_or_default()),
        Err(ureq::Error::Status(code, r)) => (code, r.into_string().unwrap_or_default()),
        Err(e) => { crate::log(&format!("fetch {url}: {e}")); (0, String::new()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_logger_turns_a_delete_into_an_update() {
        let dir = std::env::temp_dir().join(format!("vinny-rewrite-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("storage.json");
        let plugins = serde_json::json!({"enabled": {"MessageLogger": true}, "options": {}});
        std::fs::write(&path, serde_json::json!({ STORE_PLUGINS: plugins.to_string() }).to_string()).unwrap();
        let mut v = Vinny::boot(path);
        v.host.quiet = true;
        let create = r#"{"id":"1","channel_id":"2","author":{"id":"5"},"content":"hi"}"#;
        assert_eq!(v.rewrite_event("MESSAGE_CREATE", create), None, "creates are only remembered");
        let (name, json) = v.rewrite_event("MESSAGE_DELETE", r#"{"id":"1","channel_id":"2"}"#).expect("kept");
        assert_eq!(name, "MESSAGE_UPDATE");
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["content"], "hi");
        assert_eq!(crate::message_row::look(1).map(|l| l.deleted), Some(true), "the row hook learns it is deleted");
        // A whole payload keeps its shape, with the new event name.
        v.rewrite_event("MESSAGE_CREATE", create);
        let (_, json) = v.rewrite_event("MESSAGE_DELETE", r#"{"t":"MESSAGE_DELETE","s":4,"op":0,"d":{"id":"1"}}"#).expect("kept");
        let out: Value = serde_json::from_str(&json).unwrap();
        assert_eq!((out["t"].as_str(), out["op"].as_i64(), out["d"]["id"].as_str()), (Some("MESSAGE_UPDATE"), Some(0), Some("1")));
        assert_eq!(v.rewrite_event("TYPING_START", "{}"), None, "nobody rewrites it");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_page_lists_every_plugin_by_name() {
        let rows = describe(&Runtime::new(vinny::plugins::all()));
        assert_eq!(rows.len(), vinny::plugins::all().len());
        assert!(rows.windows(2).all(|w| w[0].name.to_lowercase() <= w[1].name.to_lowercase()));
        assert!(rows.iter().any(|r| r.works) && rows.iter().any(|r| !r.works));
        assert!(rows.iter().all(|r| ["Appearance", "Chat", "Fun", "Privacy", "Utility"].contains(&r.tag)), "the tag filter knows every tag");
        assert!(!restart_needed(&rows));
    }

    #[test]
    fn a_page_choice_waits_for_a_restart_and_a_launcher_one_does_not() {
        let mut rows = describe(&Runtime::new(vinny::plugins::all()));
        let (a, b) = (rows[0].name, rows[1].name);
        let mut saved = serde_json::json!({"enabled": {a: true, b: true}});
        refresh(&mut rows, &mut saved, &BTreeSet::from([(a, "")]));
        assert_eq!(saved["enabled"][a], false, "held back from the runtime");
        assert_eq!(saved["enabled"][b], true);
        assert!(rows[0].enabled && restart_needed(&rows));
        let mut saved = serde_json::json!({"enabled": {a: false, b: true}});
        refresh(&mut rows, &mut saved, &BTreeSet::from([(a, "")]));
        assert!(!restart_needed(&rows), "switched back");
    }

    #[test]
    fn a_setting_switched_on_the_page_waits_for_a_restart_too() {
        let mut rows = describe(&Runtime::new(vinny::plugins::all()));
        let at = rows.iter().position(|r| r.name == "RelationshipNotifier").unwrap();
        assert_eq!(rows[at].settings[0].value, Some(true), "its default");
        let mut saved = serde_json::json!({"options": {"RelationshipNotifier": {"friends": false}}});
        refresh(&mut rows, &mut saved, &BTreeSet::from([("RelationshipNotifier", "friends")]));
        assert_eq!(saved["options"]["RelationshipNotifier"]["friends"], true, "held back from the runtime");
        assert_eq!(rows[at].settings[0].value, Some(false));
        assert!(restart_needed(&rows));
    }

    #[test]
    fn saving_one_choice_keeps_the_rest() {
        let dir = std::env::temp_dir().join(format!("vinny-write-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("storage.json");
        write_enabled(&path, "BetterSessions", true).unwrap();
        write_enabled(&path, "SilentTyping", true).unwrap();
        write_enabled(&path, "BetterSessions", false).unwrap();
        let (_, saved) = load_store(&path).unwrap();
        assert_eq!(saved["enabled"]["BetterSessions"], false);
        assert_eq!(saved["enabled"]["SilentTyping"], true);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
