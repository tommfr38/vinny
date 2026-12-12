//! Runs dist/vinny.wasm in wasmtime behind a fake Sunbird, and drives it the way
//! Sunbird would: init, open the menu, click things, send messages, restart.
//! This checks the real component (ABI, async exports, resources), not just the
//! pure Rust logic. Run: `cargo xtask harness` (or `cargo run -p harness`).

use std::collections::{BTreeMap, HashMap};

use wasmtime::component::{Component, Instance, Linker, ResourceDynamic, ResourceType, Val};
use wasmtime::{bail, format_err, Config, Engine, Result, Store, StoreContextMut};

const P: &str = "sunbird:plugin/";
const V: &str = "@0.1.0";

// Resource type ids for `ResourceType::host_dynamic`.
const NODE: u32 = 1;
const MOUNTED: u32 = 2;
const DECORATOR: u32 = 3;
const SEND_HOOK: u32 = 4;
const INTERCEPTOR: u32 = 5;
const ACTION: u32 = 6;
const HELD: u32 = 7;
const LOOK: u32 = 8;
const COMMAND: u32 = 9;
const SUBSCRIPTION: u32 = 10;

#[derive(Debug, Clone)]
struct UiNode { tag: u32, component: String, children: Vec<u32>, parent: Option<u32> }

/// Everything the fake Sunbird has seen.
#[derive(Default)]
struct Fake {
    logs: Vec<String>,
    storage: BTreeMap<String, String>,
    settings: Vec<String>,
    nodes: HashMap<u32, UiNode>,
    pages: Vec<u32>,
    live: HashMap<u32, u32>, // rep -> resource type, for registrations
    decorations: Vec<(u32, String)>,
    send_hooks: Vec<u32>,
    interceptors: Vec<u32>,
    tweaks: Vec<String>,
    commands: Vec<(u32, String)>,
    double_taps: Vec<u32>,
    subscriptions: Vec<String>,
    deferred: Vec<(u32, u64)>,
    invalidated: Vec<Option<u64>>,
    queries: Vec<String>,
    themes_css: Vec<String>,
    toasts: Vec<String>,
    next: u32,
}

impl Fake {
    fn rep(&mut self, ty: u32) -> u32 {
        self.next += 1;
        if ty != NODE { self.live.insert(self.next, ty); }
        self.next
    }
}

fn own(store: &mut StoreContextMut<'_, Fake>, ty: u32) -> Result<Val> { Ok(own_rep(store, ty)?.1) }

/// A new owned resource and its rep. (Reading the rep back out of an owned
/// `ResourceAny` would take it out of the table, so remember it here.)
fn own_rep(store: &mut StoreContextMut<'_, Fake>, ty: u32) -> Result<(u32, Val)> {
    let rep = store.data_mut().rep(ty);
    Ok((rep, Val::Resource(ResourceDynamic::new_own(rep, ty).try_into_resource_any(&mut *store)?)))
}

fn ok(v: Val) -> Val { Val::Result(Ok(Some(Box::new(v)))) }

fn rep_of(store: &mut StoreContextMut<'_, Fake>, v: &Val) -> Result<u32> {
    let Val::Resource(r) = v else { bail!("expected a resource, got {v:?}") };
    Ok(ResourceDynamic::try_from_resource_any(*r, &mut *store)?.rep())
}

fn field<'a>(v: &'a Val, name: &str) -> Option<&'a Val> {
    match v { Val::Record(fields) => fields.iter().find(|(n, _)| n == name).map(|(_, v)| v), _ => None }
}

fn string(v: &Val) -> String { if let Val::String(s) = v { s.clone() } else { format!("{v:?}") } }

fn define(linker: &mut Linker<Fake>) -> Result<()> {
    let mut log = linker.instance(&format!("{P}log{V}"))?;
    log.func_new("write", |mut s, _, p, _| {
        let line = format!("{:?} {}", p[0], string(&p[1]));
        println!("    log: {line}");
        s.data_mut().logs.push(line);
        Ok(())
    })?;

    let mut host = linker.instance(&format!("{P}host{V}"))?;
    host.func_new("now", |_, _, _, r| { r[0] = Val::U64(1_765_500_000_000); Ok(()) })?;
    host.func_new("defer", |mut s, _, p, _| {
        if let (Val::U32(t), Val::U64(id)) = (&p[0], &p[1]) { s.data_mut().deferred.push((*t, *id)); }
        Ok(())
    })?;

    // Discord's local cache: user 42 is "amy", display name "Pixel"; nobody has a nickname.
    let mut stores = linker.instance(&format!("{P}stores{V}"))?;
    stores.func_new_concurrent("sql", |a, _, p, r| {
        let q = string(&p[0]);
        a.with(|mut s| s.data_mut().queries.push(q.clone()));
        let rows = if q.contains("FROM users") && matches!(&p[1], Val::List(args) if args.first().map(string).as_deref() == Some("00000000000000000042")) {
            vec![Val::List(vec![Val::Variant("text".into(), Some(Box::new(Val::String("amy".into())))), Val::Variant("text".into(), Some(Box::new(Val::String("Pixel".into()))))])]
        } else { vec![] };
        r[0] = Val::Result(Ok(Some(Box::new(Val::Record(vec![("columns".into(), Val::List(vec![])), ("rows".into(), Val::List(rows))])))));
        Box::pin(async { Ok(()) })
    })?;

    let mut storage = linker.instance(&format!("{P}storage{V}"))?;
    storage.func_new("get", |s, _, p, r| {
        r[0] = Val::Option(s.data().storage.get(&string(&p[0])).map(|v| Box::new(Val::String(v.clone()))));
        Ok(())
    })?;
    storage.func_new("set", |mut s, _, p, r| {
        s.data_mut().storage.insert(string(&p[0]), string(&p[1]));
        r[0] = Val::Result(Ok(None));
        Ok(())
    })?;

    let mut settings = linker.instance(&format!("{P}settings{V}"))?;
    settings.func_new("define", |mut s, _, p, _| {
        if let Val::List(specs) = &p[0] {
            s.data_mut().settings = specs.iter().map(|sp| field(sp, "key").map(string).unwrap_or_default()).collect();
        }
        Ok(())
    })?;

    let mut ui = linker.instance(&format!("{P}ui{V}"))?;
    ui.resource("node", ResourceType::host_dynamic(NODE), |_, _| Ok(()))?;
    for (name, ty) in [("mounted", MOUNTED), ("decorator", DECORATOR), ("action", ACTION)] {
        ui.resource(name, ResourceType::host_dynamic(ty), |mut s, rep| { s.data_mut().live.remove(&rep); Ok(()) })?;
    }
    ui.func_new("[static]node.create", |mut s, _, p, r| {
        let tag = if let Val::U32(t) = p[0] { t } else { 0 };
        let component = format!("{:?}", p[1]);
        let (rep, v) = own_rep(&mut s, NODE)?;
        s.data_mut().nodes.insert(rep, UiNode { tag, component, children: vec![], parent: None });
        r[0] = ok(v);
        Ok(())
    })?;
    ui.func_new("[method]node.insert", |mut s, _, p, _| {
        let (parent, child) = (rep_of(&mut s, &p[0])?, rep_of(&mut s, &p[1])?);
        let d = s.data_mut();
        if let Some(old) = d.nodes.get(&child).and_then(|n| n.parent) {
            if let Some(n) = d.nodes.get_mut(&old) { n.children.retain(|c| *c != child); }
        }
        d.nodes.get_mut(&parent).ok_or_else(|| format_err!("insert into unknown node"))?.children.push(child);
        d.nodes.get_mut(&child).ok_or_else(|| format_err!("insert unknown child"))?.parent = Some(parent);
        Ok(())
    })?;
    ui.func_new("[method]node.remove", |mut s, _, p, _| {
        let (parent, child) = (rep_of(&mut s, &p[0])?, rep_of(&mut s, &p[1])?);
        let d = s.data_mut();
        d.nodes.get_mut(&parent).ok_or_else(|| format_err!("remove from unknown node"))?.children.retain(|c| *c != child);
        if let Some(n) = d.nodes.get_mut(&child) { n.parent = None; }
        Ok(())
    })?;
    ui.func_new("[method]node.update", |_, _, _, r| { r[0] = Val::Result(Ok(None)); Ok(()) })?;
    ui.func_new("open-page", |mut s, _, p, r| {
        let root = rep_of(&mut s, &p[1])?;
        s.data_mut().pages.push(root);
        r[0] = ok(own(&mut s, MOUNTED)?);
        Ok(())
    })?;
    ui.func_new("add-shortcut", |mut s, _, _, r| { r[0] = ok(own(&mut s, MOUNTED)?); Ok(()) })?;
    ui.func_new("decorate", |mut s, _, p, r| {
        let tag = if let Val::U32(t) = p[0] { t } else { 0 };
        s.data_mut().decorations.push((tag, string(&p[1])));
        r[0] = ok(own(&mut s, DECORATOR)?);
        Ok(())
    })?;
    ui.func_new("[method]decorator.invalidate", |mut s, _, p, _| {
        rep_of(&mut s, &p[0])?; // release the borrowed handle
        let id = if let Val::Option(Some(v)) = &p[1] { if let Val::U64(id) = **v { Some(id) } else { None } } else { None };
        s.data_mut().invalidated.push(id);
        Ok(())
    })?;
    for name in ["add-menu-action", "add-message-action"] {
        ui.func_new(name, |mut s, _, _, r| { r[0] = ok(own(&mut s, ACTION)?); Ok(()) })?;
    }
    ui.func_new("add-double-tap-with-modifier", |mut s, _, p, r| {
        let tag = if let Val::U32(t) = p[0] { t } else { 0 };
        s.data_mut().double_taps.push(tag);
        r[0] = ok(own(&mut s, MOUNTED)?);
        Ok(())
    })?;
    ui.func_new("toast", |mut s, _, p, _| { s.data_mut().toasts.push(string(&p[0])); Ok(()) })?;

    let mut messages = linker.instance(&format!("{P}messages{V}"))?;
    messages.resource("send-hook", ResourceType::host_dynamic(SEND_HOOK), |mut s, rep| { s.data_mut().live.remove(&rep); Ok(()) })?;
    messages.func_new("hook-send", |mut s, _, p, r| {
        let tag = if let Val::U32(t) = p[0] { t } else { 0 };
        s.data_mut().send_hooks.push(tag);
        r[0] = own(&mut s, SEND_HOOK)?;
        Ok(())
    })?;

    let mut discord = linker.instance(&format!("{P}discord{V}"))?;
    discord.resource("interceptor", ResourceType::host_dynamic(INTERCEPTOR), |mut s, rep| { s.data_mut().live.remove(&rep); Ok(()) })?;
    let mut write = linker.instance(&format!("{P}discord-write{V}"))?;
    write.func_new("intercept-requests", |mut s, _, p, r| {
        let tag = if let Val::U32(t) = p[0] { t } else { 0 };
        s.data_mut().interceptors.push(tag);
        r[0] = own(&mut s, INTERCEPTOR)?;
        Ok(())
    })?;

    let mut tweaks = linker.instance(&format!("{P}tweaks{V}"))?;
    tweaks.resource("held", ResourceType::host_dynamic(HELD), |mut s, rep| { s.data_mut().live.remove(&rep); Ok(()) })?;
    tweaks.func_new("take", |mut s, _, p, r| {
        s.data_mut().tweaks.push(string(&p[0]));
        r[0] = ok(own(&mut s, HELD)?);
        Ok(())
    })?;

    let mut cmds = linker.instance(&format!("{P}commands{V}"))?;
    cmds.resource("command", ResourceType::host_dynamic(COMMAND), |mut s, rep| { s.data_mut().live.remove(&rep); Ok(()) })?;
    cmds.func_new("declare", |mut s, _, p, r| {
        let tag = if let Val::U32(t) = p[0] { t } else { 0 };
        s.data_mut().commands.push((tag, string(&p[1])));
        r[0] = ok(own(&mut s, COMMAND)?);
        Ok(())
    })?;

    let mut gw = linker.instance(&format!("{P}gateway{V}"))?;
    gw.resource("subscription", ResourceType::host_dynamic(SUBSCRIPTION), |mut s, rep| { s.data_mut().live.remove(&rep); Ok(()) })?;
    gw.func_new("subscribe", |mut s, _, p, r| {
        s.data_mut().subscriptions.push(string(&p[1]));
        r[0] = ok(own(&mut s, SUBSCRIPTION)?);
        Ok(())
    })?;

    let mut look = linker.instance(&format!("{P}appearance{V}"))?;
    look.resource("look", ResourceType::host_dynamic(LOOK), |mut s, rep| { s.data_mut().live.remove(&rep); Ok(()) })?;
    look.func_new("theme-css", |mut s, _, p, r| {
        s.data_mut().themes_css.push(string(&p[0]));
        r[0] = ok(own(&mut s, LOOK)?);
        Ok(())
    })?;
    look.func_new("themes", |_, _, _, r| { r[0] = ok(Val::List(vec![])); Ok(()) })?;
    Ok(())
}

struct Vinny { store: Store<Fake>, instance: Instance }

impl Vinny {
    async fn call(&mut self, iface: &str, func: &str, params: Vec<Val>) -> Result<Vec<Val>> {
        let i = self.instance.get_export_index(&mut self.store, None, &format!("{P}{iface}{V}")).ok_or_else(|| format_err!("{}", format!("no export {iface}")))?;
        let f = self.instance.get_export_index(&mut self.store, Some(&i), func).ok_or_else(|| format_err!("{}", format!("no export {iface}#{func}")))?;
        let func = self.instance.get_func(&mut self.store, f).ok_or_else(|| format_err!("not a function"))?;
        let n = func.ty(&self.store).results().len();
        let mut results = vec![Val::Bool(false); n];
        self.store
            .run_concurrent(async |a| func.call_concurrent(a, &params, &mut results).await)
            .await??;
        Ok(results)
    }

    fn fake(&self) -> &Fake { self.store.data() }

    /// The tag of the first node (depth-first from the open page) whose component mentions `needle`.
    fn find(&self, needle: &str) -> Option<u32> {
        let d = self.fake();
        let root = *d.pages.last()?;
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            let node = &d.nodes[&n];
            if node.component.contains(needle) { return Some(n); }
            stack.extend(node.children.iter().rev());
        }
        None
    }

    /// The toggle on the plugin row whose name is `name`.
    fn plugin_toggle(&self, name: &str) -> Option<u32> {
        let d = self.fake();
        let text = self.find(&format!("String(\"{name}\")"))?;
        let row = d.nodes[&d.nodes[&text].parent?].parent?;
        d.nodes[&row].children.iter().map(|c| &d.nodes[c]).find(|n| n.component.contains("\"toggle\"")).map(|n| n.tag)
    }

    fn page_text(&self) -> String {
        let d = self.fake();
        let Some(&root) = d.pages.last() else { return String::new() };
        let mut out = String::new();
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            out.push_str(&d.nodes[&n].component);
            out.push('\n');
            stack.extend(d.nodes[&n].children.iter().rev());
        }
        out
    }

    async fn event(&mut self, tag: u32, event: Val) -> Result<()> {
        let place = Val::Record(vec![("channel".into(), Val::Option(None)), ("guild".into(), Val::Option(None))]);
        self.call("ui-handler", "on-event", vec![Val::U32(tag), event, place]).await?;
        Ok(())
    }

    async fn send(&mut self, tag: u32, text: &str) -> Result<Val> {
        let place = Val::Record(vec![("channel".into(), Val::Option(None)), ("guild".into(), Val::Option(None))]);
        Ok(self.call("messages-handler", "on-send", vec![Val::U32(tag), Val::String(text.into()), place]).await?.remove(0))
    }
}

async fn boot(engine: &Engine, component: &Component, storage: BTreeMap<String, String>) -> Result<Vinny> {
    let mut linker = Linker::new(engine);
    define(&mut linker)?;
    let mut store = Store::new(engine, Fake { storage, ..Default::default() });
    linker.define_unknown_imports_as_default_values(&mut store, component)?;
    let instance = linker.instantiate_async(&mut store, component).await?;
    let mut v = Vinny { store, instance };
    let r = v.call("lifecycle", "init", vec![]).await?;
    if !matches!(&r[0], Val::Result(Ok(_))) { bail!("init failed: {:?}", r[0]); }
    Ok(v)
}

macro_rules! check {
    ($ok:expr, $($msg:tt)*) => {{
        if $ok { println!("  ok   {}", format!($($msg)*)); } else { println!("  FAIL {}", format!($($msg)*)); FAILED.with(|f| f.set(f.get() + 1)); }
    }};
}
thread_local!(static FAILED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let path = std::env::args().nth(1).unwrap_or_else(|| "dist/vinny.wasm".into());
    let mut config = Config::new();
    config.wasm_component_model(true).wasm_component_model_async(true).concurrency_support(true);
    let engine = Engine::new(&config)?;
    let component = Component::from_file(&engine, &path).map_err(|e| format_err!("loading {path}: {e}"))?;

    println!("boot");
    let mut v = boot(&engine, &component, BTreeMap::new()).await?;
    check!(v.fake().settings == ["open"], "Sunbird settings has just the Open Vinny button: {:?}", v.fake().settings);
    check!(v.fake().logs.iter().any(|l| l.contains("plugins running")), "startup line logged");
    let regs: Vec<u32> = v.fake().live.values().copied().filter(|t| *t != MOUNTED).collect();
    check!(regs.is_empty(), "no plugins on by default, so nothing registered but the shortcut: {regs:?}");

    println!("open the menu");
    v.call("settings-handler", "on-press", vec![Val::String("open".into())]).await?;
    check!(v.fake().pages.len() == 1, "a page opened");
    let page = v.page_text();
    for tab in ["Plugins", "Themes", "About"] { check!(page.contains(&format!("\"{tab}\"")), "tab {tab} shown"); }
    check!(page.contains("ClearURLs") && page.contains("TextReplace"), "plugins listed");
    check!(!page.to_lowercase().contains("donat"), "no donation page");
    check!(page.contains("<svg"), "logo is drawn");

    println!("turn on ClearURLs from the menu");
    let toggle = v.plugin_toggle("ClearURLs").ok_or_else(|| format_err!("ClearURLs toggle"))?;
    v.event(toggle, Val::Variant("toggled".into(), Some(Box::new(Val::Bool(true))))).await?;
    check!(v.fake().send_hooks.len() == 1, "ClearURLs hooked sending");
    let hook = v.fake().send_hooks[0];
    let out = v.send(hook, "see https://e.com/?utm_source=x&id=1").await?;
    check!(format!("{out:?}").contains("https://e.com/?id=1"), "tracking removed: {out:?}");
    let out = v.send(hook, "plain text").await?;
    check!(format!("{out:?}").contains("Keep") || format!("{out:?}").contains("keep"), "plain text kept: {out:?}");
    check!(v.fake().storage.get("vinny.plugins").is_some_and(|s| s.contains("\"ClearURLs\":true")), "choice saved");

    println!("search narrows the list without closing the page");
    let search = v.find("Search plugins").map(|n| v.fake().nodes[&n].tag).ok_or_else(|| format_err!("search box"))?;
    v.event(search, Val::Variant("input".into(), Some(Box::new(Val::String("typing".into()))))).await?;
    let page = v.page_text();
    check!(page.contains("SilentTyping") && !page.contains("String(\"ClearURLs\")"), "list filtered");
    check!(v.find("Search plugins").is_some(), "search box survived the redraw");

    println!("SilentTyping drops typing requests");
    let toggle = v.plugin_toggle("SilentTyping").ok_or_else(|| format_err!("SilentTyping toggle"))?;
    v.event(toggle, Val::Variant("toggled".into(), Some(Box::new(Val::Bool(true))))).await?;
    check!(v.fake().interceptors.len() == 1, "typing intercepted");

    println!("Themes tab + QuickCSS");
    let tab = v.find("\"Themes\"").map(|n| v.fake().nodes[&n].tag).ok_or_else(|| format_err!("themes tab"))?;
    v.event(tab, Val::Variant("press".into(), None)).await?;
    let page = v.page_text();
    check!(page.contains("QuickCSS") && page.contains("Online themes"), "themes tab drawn");
    check!(!page.contains("Search plugins") && !page.contains("String(\"SilentTyping\")"), "the plugin list is gone from the Themes tab");
    let css_box = v.find("--background-primary").map(|n| v.fake().nodes[&n].tag).ok_or_else(|| format_err!("css box"))?;
    v.event(css_box, Val::Variant("input".into(), Some(Box::new(Val::String(":root{--x:1}".into()))))).await?;
    let save = v.find("Save & Apply").map(|n| v.fake().nodes[&n].tag).ok_or_else(|| format_err!("save button"))?;
    v.event(save, Val::Variant("press".into(), None)).await?;
    check!(v.fake().themes_css.last().is_some_and(|c| c == ":root{--x:1}"), "QuickCSS applied: {:?}", v.fake().themes_css);

    println!("tweak plugin via About -> Plugins -> NoF1");
    let tab = v.find("\"Plugins\"").map(|n| v.fake().nodes[&n].tag).ok_or_else(|| format_err!("plugins tab"))?;
    v.event(tab, Val::Variant("press".into(), None)).await?;
    let search = v.find("Search plugins").map(|n| v.fake().nodes[&n].tag).ok_or_else(|| format_err!("search box"))?;
    v.event(search, Val::Variant("input".into(), Some(Box::new(Val::String(String::new()))))).await?;
    let toggle = v.plugin_toggle("NoF1").ok_or_else(|| format_err!("NoF1 toggle"))?;
    v.event(toggle, Val::Variant("toggled".into(), Some(Box::new(Val::Bool(true))))).await?;
    check!(v.fake().tweaks == ["no-f1"], "no-f1 tweak taken: {:?}", v.fake().tweaks);

    println!("turning a plugin off releases its hook");
    let before = v.fake().live.len();
    let toggle = v.plugin_toggle("NoF1").ok_or_else(|| format_err!("NoF1 toggle"))?;
    v.event(toggle, Val::Variant("toggled".into(), Some(Box::new(Val::Bool(false))))).await?;
    check!(v.fake().live.len() == before - 1, "held tweak dropped ({before} -> {})", v.fake().live.len());

    println!("AccountAge renders through the real export");
    let toggle = v.plugin_toggle("AccountAge").ok_or_else(|| format_err!("AccountAge toggle"))?;
    v.event(toggle, Val::Variant("toggled".into(), Some(Box::new(Val::Bool(true))))).await?;
    let (tag, slot) = v.fake().decorations.last().cloned().ok_or_else(|| format_err!("decoration"))?;
    check!(slot == "member-name", "decorates the member list");
    let r = v.call("ui-handler", "render", vec![Val::U32(tag), Val::U64(175928847299117063)]).await?;
    check!(format!("{:?}", r[0]).contains("\"9y\""), "2016 account shows 9y: {:?}", r[0]);

    println!("ShowMeYourName: render queues a lookup, the deferred SQL fills the cache, the user redraws");
    let toggle = v.plugin_toggle("ShowMeYourName").ok_or_else(|| format_err!("ShowMeYourName toggle"))?;
    v.event(toggle, Val::Variant("toggled".into(), Some(Box::new(Val::Bool(true))))).await?;
    let (tag, _) = v.fake().decorations.last().cloned().ok_or_else(|| format_err!("decoration"))?;
    let r = v.call("ui-handler", "render", vec![Val::U32(tag), Val::U64(42)]).await?;
    check!(matches!(r[0], Val::Option(None)), "nothing before the name is known: {:?}", r[0]);
    let deferred = v.fake().deferred.clone();
    check!(deferred.len() == 1 && deferred[0].1 == 42, "one lookup deferred: {deferred:?}");
    v.call("ui-handler", "render", vec![Val::U32(tag), Val::U64(42)]).await?;
    check!(v.fake().deferred.len() == 1, "not deferred again while loading");
    v.call("lifecycle", "deferred", vec![Val::U32(deferred[0].0), Val::U64(42)]).await?;
    check!(v.fake().invalidated.contains(&Some(42)), "user 42 redrawn: {:?}", v.fake().invalidated);
    let r = v.call("ui-handler", "render", vec![Val::U32(tag), Val::U64(42)]).await?;
    check!(format!("{:?}", r[0]).contains("\"@amy\""), "shows @amy: {:?}", r[0]);

    println!("slash commands run, including async Discord requests");
    for name in ["FriendInvites", "ServerInfo", "MessageClickActions", "AnonymiseFileNames", "BetterSessions"] {
        let toggle = v.plugin_toggle(name).ok_or_else(|| format_err!("{name} toggle"))?;
        v.event(toggle, Val::Variant("toggled".into(), Some(Box::new(Val::Bool(true))))).await?;
    }
    let names: Vec<String> = v.fake().commands.iter().map(|c| c.1.clone()).collect();
    check!(names == ["create-friend-invite", "view-friend-invites", "revoke-friend-invites", "serverinfo"], "commands declared: {names:?}");
    check!(v.fake().double_taps.len() == 1, "double-tap registered");
    check!(v.fake().subscriptions == ["SESSIONS_REPLACE"], "BetterSessions subscribed: {:?}", v.fake().subscriptions);
    let in_guild = Val::Record(vec![("channel".into(), Val::Option(Some(Box::new(Val::U64(2))))), ("guild".into(), Val::Option(Some(Box::new(Val::U64(5)))))]);
    let dm = Val::Record(vec![("channel".into(), Val::Option(Some(Box::new(Val::U64(2))))), ("guild".into(), Val::Option(None))]);
    let (tag, _) = v.fake().commands[3].clone();
    let r = v.call("commands-handler", "run", vec![Val::U32(tag), Val::String("{}".into()), dm]).await?;
    check!(format!("{:?}", r[0]).contains("Use this in a server"), "serverinfo outside a server: {:?}", r[0]);
    let r = v.call("commands-handler", "run", vec![Val::U32(tag), Val::String("{}".into()), in_guild.clone()]).await?;
    check!(format!("{:?}", r[0]).contains("Couldn't load this server (0)"), "serverinfo fetched (stub answers status 0): {:?}", r[0]);
    let (tag, _) = v.fake().commands[0].clone();
    let r = v.call("commands-handler", "run", vec![Val::U32(tag), Val::String("{}".into()), in_guild]).await?;
    check!(format!("{:?}", r[0]).contains("Discord said no (0)"), "friend invite request made: {:?}", r[0]);

    println!("restart: everything comes back from storage");
    let storage = v.fake().storage.clone();
    let mut v2 = boot(&engine, &component, storage).await?;
    check!(v2.fake().send_hooks.len() == 1 && v2.fake().interceptors.len() == 2 && v2.fake().commands.len() == 4, "every enabled plugin restarted: {} hooks, {} interceptors, {} commands", v2.fake().send_hooks.len(), v2.fake().interceptors.len(), v2.fake().commands.len());
    check!(v2.fake().themes_css.iter().any(|c| c == ":root{--x:1}"), "QuickCSS re-applied");
    let hook = v2.fake().send_hooks[0];
    let out = v2.send(hook, "https://e.com/?fbclid=1").await?;
    check!(format!("{out:?}").contains("\"https://e.com/\""), "still cleaning: {out:?}");

    println!("an online theme that isn't cached downloads after init, without blocking it");
    let mut storage = BTreeMap::new();
    storage.insert("vinny.themes".to_string(), r#"{"online":["https://e.com/t.css"]}"#.to_string());
    let v3 = boot(&engine, &component, storage).await?;
    check!(v3.fake().logs.iter().any(|l| l.contains("couldn't download https://e.com/t.css")), "download attempted (stub fails): {:?}", v3.fake().logs.iter().filter(|l| l.contains("themes")).collect::<Vec<_>>());

    let failed = FAILED.with(|f| f.get());
    if failed > 0 { bail!("{failed} check(s) failed"); }
    println!("all harness checks passed");
    Ok(())
}
