//! Vinny's core and plugins, running natively inside Phoenix on Vinny's own
//! hooks: no Sunbird, no WebAssembly. One thread ("vinny") owns the runtime;
//! hooks hand it work through a channel.
//!
//! What runs on Vinny's own hooks so far: gateway events (`gateway.apply`).
//! Host calls for anything else (decorations, menus, commands, request hooks...)
//! fail with "not on Vinny's own hooks yet", so those plugins report that and
//! stay off, and effects that need Discord's UI are logged and skipped.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use vinny::core::{Effect, Handle, Host, Level, MenuTarget, Modifier, Param, Route, Runtime, Slot};

pub const STORE_PLUGINS: &str = "vinny.plugins";
const NOT_YET: &str = "not on Vinny's own hooks yet";

/// Work for the vinny thread.
pub enum Work { Gateway(Vec<(String, String)>) }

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
    quiet: bool,
}

impl NativeHost {
    pub fn probe() -> Self { Self { quiet: true, ..Self::default() } }
    fn grant(&mut self) -> Handle { self.next += 1; Handle(self.next) }
    /// Tags subscribed to `event`.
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
    fn release(&mut self, handle: Handle) { self.subs.remove(&handle.0); }
    fn decorate(&mut self, _: u32, _: Slot, _: i32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn hook_send(&mut self, _: u32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn intercept(&mut self, _: u32, _: Route) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn mount(&mut self, _: u32, _: &str) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn user_panel(&mut self, _: u32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn profile_section(&mut self, _: u32, _: &str, _: i32) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn intercept_responses(&mut self, _: u32, _: Route) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn command(&mut self, _: u32, _: &str, _: &str, _: &[Param]) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn menu_action(&mut self, _: u32, _: MenuTarget, _: &str, _: &[&str]) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn message_action(&mut self, _: u32, _: &str, _: &[&str]) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn tweak(&mut self, _: &str) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn double_tap(&mut self, _: u32, _: Option<Modifier>) -> Result<Handle, String> { Err(NOT_YET.into()) }
    fn rewrite(&mut self, _: u32, _: &str) -> Result<Handle, String> { Err(NOT_YET.into()) }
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
    timers: Vec<(Instant, Vec<Effect>)>,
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
        Vinny { rt, host, store_path, store_seen, timers: vec![] }
    }

    /// The launcher owns writes. Never echo a stale snapshot back to disk.
    fn reload_if_changed(&mut self) {
        let now = std::fs::metadata(&self.store_path).and_then(|m| m.modified()).ok();
        if now == self.store_seen { return; }
        self.store_seen = now;
        match load_store(&self.store_path) {
            Ok((_, saved)) => self.rt.reload(&mut self.host, &saved),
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

    /// Carries out effects. Ones that need Discord's UI or API aren't on Vinny's own hooks yet.
    pub fn apply(&mut self, effects: Vec<Effect>) {
        for e in effects {
            match e {
                Effect::Notify { title, body, .. } => notify(&title, body.as_deref().unwrap_or("")),
                Effect::Toast(t) => notify("Vinny", &t),
                Effect::Copy(t) => copy(&t),
                Effect::OpenUrl(u) if u.starts_with("https://") || u.starts_with("http://") => { let _ = std::process::Command::new("/usr/bin/open").arg(&u).spawn(); }
                Effect::Fetch { url, then } => {
                    let (status, body) = fetch(&url);
                    let next = (then.0)(status, &body);
                    self.apply(next);
                }
                Effect::Delay { ms, then } => self.timers.push((Instant::now() + Duration::from_millis(ms as u64), then)),
                other => crate::log(&format!("skipped effect ({NOT_YET}): {}", effect_name(&other))),
            }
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
                Ok(Work::Gateway(events)) => {
                    for (name, json) in events {
                        seen += 1;
                        if !self.host.tags_for(&name).is_empty() { delivered += 1; }
                        let fx = self.gateway(&name, &json);
                        self.apply(fx);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            let due: Vec<Vec<Effect>> = { let (due, keep) = std::mem::take(&mut self.timers).into_iter().partition(|(at, _)| *at <= now); self.timers = keep; due.into_iter().map(|(_, f)| f).collect() };
            for fx in due { self.apply(fx); }
            self.reload_if_changed();
        }
    }
}

/// Starts the vinny thread; hooks reach it with [`send`].
pub fn start(store_path: PathBuf) {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = TX.set(Mutex::new(tx));
    let spawned = std::thread::Builder::new().name("vinny".into()).spawn(move || {
        let v = Vinny::boot(store_path);
        let (running, total) = (v.rt.plugins().filter(|p| p.running).count(), v.rt.plugins().count());
        crate::log(&format!("Vinny {} running natively on its own hooks: {running} of {total} plugins started", vinny::VERSION));
        v.run(rx);
    });
    if let Err(e) = spawned { crate::log(&format!("couldn't start the vinny thread: {e}")); }
}

fn effect_name(e: &Effect) -> &'static str {
    match e {
        Effect::Copy(_) => "Copy", Effect::Toast(_) => "Toast", Effect::InsertComposer(_) => "InsertComposer", Effect::OpenUrl(_) => "OpenUrl",
        Effect::Notify { .. } => "Notify", Effect::Fetch { .. } => "Fetch", Effect::Sql { .. } => "Sql", Effect::Refresh => "Refresh",
        Effect::SetOwnOption { .. } => "SetOwnOption", Effect::ShowImage { .. } => "ShowImage", Effect::ShowCode { .. } => "ShowCode",
        Effect::Delay { .. } => "Delay", Effect::Enqueue { .. } => "Enqueue", Effect::Redraw(_) => "Redraw", Effect::Request { .. } => "Request",
    }
}

/// A macOS notification (until Vinny has its own toasts inside Discord).
pub fn notify(title: &str, body: &str) {
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("display notification \"{}\" with title \"{}\"", q(body), q(title));
    let _ = std::process::Command::new("/usr/bin/osascript").args(["-e", &script]).spawn();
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
