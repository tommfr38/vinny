//! vinny-loader: the library vinny-launcher injects into Discord Phoenix.
//!
//! On load (before Discord's `main`) it logs one line, then, in Discord's main
//! process only, starts a background thread that runs `vinny.wasm` in wasmtime
//! behind Vinny's own implementation of the plugin interface (`wit/vinny.wit`).
//!
//! Stage 2 host: real `log` (→ `Vinny/loader.log`), `host.now`, and `storage`
//! (→ `Vinny/storage.json`). Imports that need Phoenix hooks (UI, messages,
//! Discord API...) don't exist yet and get wasmtime's default values, so plugins
//! that need them report they couldn't start. Nothing here may crash Discord.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use wasmtime::component::{Component, Instance, Linker, Val};
use wasmtime::{Config, Engine, Result, Store, format_err};

const P: &str = "sunbird:plugin/";
const V: &str = "@0.1.0";

pub fn data_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join("Library/Application Support/Vinny"))
}

static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Appends a line to the loader log (and stderr). Best-effort.
pub fn log(line: &str) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    eprintln!("[vinny-loader] {line}");
    let path = LOG_PATH.lock().ok().and_then(|p| p.clone()).or_else(|| data_dir().map(|d| d.join("loader.log")));
    if let Some(path) = path {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{secs} {line}");
        }
    }
}

/// What the host keeps between calls.
pub struct HostState {
    pub storage_path: PathBuf,
    pub storage: BTreeMap<String, String>,
    pub logs: Vec<String>,
}

impl HostState {
    fn save(&self) {
        if let Ok(text) = serde_json::to_string_pretty(&self.storage) {
            let tmp = self.storage_path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() { let _ = std::fs::rename(&tmp, &self.storage_path); }
        }
    }
}

fn string(v: &Val) -> String { if let Val::String(s) = v { s.clone() } else { format!("{v:?}") } }

fn define(linker: &mut Linker<HostState>) -> Result<()> {
    let mut l = linker.instance(&format!("{P}log{V}"))?;
    l.func_new("write", |mut s, _, p, _| {
        let level = match &p[0] { Val::Enum(e) => e.clone(), v => format!("{v:?}") };
        let line = format!("[{level}] {}", string(&p[1]));
        log(&line);
        s.data_mut().logs.push(line);
        Ok(())
    })?;

    let mut h = linker.instance(&format!("{P}host{V}"))?;
    h.func_new("now", |_, _, _, r| {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        r[0] = Val::U64(ms);
        Ok(())
    })?;
    h.func_new("running-on", |_, _, _, r| {
        let os = match std::env::consts::OS { "macos" => "macos", "windows" => "windows", "linux" => "linux", "ios" => "ios", "android" => "android", _ => "macos" };
        r[0] = Val::Enum(os.into());
        Ok(())
    })?;

    let mut st = linker.instance(&format!("{P}storage{V}"))?;
    st.func_new("get", |s, _, p, r| {
        r[0] = Val::Option(s.data().storage.get(&string(&p[0])).map(|v| Box::new(Val::String(v.clone()))));
        Ok(())
    })?;
    st.func_new("set", |mut s, _, p, r| {
        s.data_mut().storage.insert(string(&p[0]), string(&p[1]));
        s.data().save();
        r[0] = Val::Result(Ok(None));
        Ok(())
    })?;
    Ok(())
}

/// A running vinny.wasm.
pub struct Vinny { pub store: Store<HostState>, pub instance: Instance }

impl Vinny {
    pub async fn call(&mut self, iface: &str, func: &str, params: Vec<Val>) -> Result<Vec<Val>> {
        let i = self.instance.get_export_index(&mut self.store, None, &format!("{P}{iface}{V}")).ok_or_else(|| format_err!("no export {iface}"))?;
        let f = self.instance.get_export_index(&mut self.store, Some(&i), func).ok_or_else(|| format_err!("no export {iface}#{func}"))?;
        let func = self.instance.get_func(&mut self.store, f).ok_or_else(|| format_err!("{iface}#{func} isn't a function"))?;
        let mut results = vec![Val::Bool(false); func.ty(&self.store).results().len()];
        self.store.run_concurrent(async |a| func.call_concurrent(a, &params, &mut results).await).await??;
        Ok(results)
    }
}

/// Loads `wasm`, instantiates it with the Vinny host, and runs `lifecycle.init`.
pub async fn boot(wasm: &Path, storage_path: PathBuf) -> Result<Vinny> {
    let mut config = Config::new();
    config.wasm_component_model_async(true);
    let engine = Engine::new(&config)?;
    let component = Component::from_file(&engine, wasm)?;
    let storage = std::fs::read_to_string(&storage_path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut linker = Linker::new(&engine);
    define(&mut linker)?;
    let mut store = Store::new(&engine, HostState { storage_path, storage, logs: vec![] });
    linker.define_unknown_imports_as_default_values(&mut store, &component)?;
    let instance = linker.instantiate_async(&mut store, &component).await?;
    let mut v = Vinny { store, instance };
    let r = v.call("lifecycle", "init", vec![]).await?;
    match &r[0] {
        Val::Result(Ok(_)) => Ok(v),
        other => Err(format_err!("init failed: {other:?}")),
    }
}

/// True in Discord's main process (not CEF helpers, which inherit the insert).
fn is_main_process() -> bool {
    if std::env::var_os("VINNY").is_none() { return false; }
    let exe = std::env::current_exe().unwrap_or_default();
    let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or("");
    !name.contains("Helper") && exe.parent().is_some_and(|p| p.ends_with("Contents/MacOS"))
}

fn start() {
    // Only when started by vinny-launcher (it sets VINNY); stay silent anywhere else.
    if std::env::var_os("VINNY").is_none() { return; }
    let Some(dir) = data_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut p) = LOG_PATH.lock() { *p = Some(dir.join("loader.log")); }
    log(&format!("vinny-loader {} in pid {} ({})", env!("CARGO_PKG_VERSION"), std::process::id(), std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()));
    if !is_main_process() { return; }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if std::env::var_os("VINNY_PROBE").is_some() { install_probes(); }
    let spawned = std::thread::Builder::new().name("vinny".into()).spawn(move || {
        // Find Vinny's own hook points in this Phoenix build (read-only for now).
        if let Ok(exe) = std::env::current_exe() {
            match std::fs::read(&exe).map_err(|e| e.to_string()).and_then(|f| { let m = vinny_hook::macho::MachO::parse(&f)?; Ok(vinny_hook::points::survey(&m)) }) {
                Ok(lines) => for l in lines { log(&format!("hook point {l}")); },
                Err(e) => log(&format!("couldn't read {}: {e}", exe.display())),
            }
        }
        let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() { Ok(rt) => rt, Err(e) => return log(&format!("no runtime: {e}")) };
        rt.block_on(async {
            let wasm = dir.join("vinny.wasm");
            match boot(&wasm, dir.join("storage.json")).await {
                Ok(_vinny) => {
                    log("vinny.wasm running");
                    // Keep the instance alive for Discord's lifetime; events arrive in stage 3.
                    std::future::pending::<()>().await;
                }
                Err(e) => log(&format!("couldn't run {}: {e:#}", wasm.display())),
            }
        });
    });
    if let Err(e) = spawned { log(&format!("couldn't start thread: {e}")); }
}

/// Calls seen at each hook point (index = position in vinny_hook::points::POINTS).
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static PROBE_CALLS: [std::sync::atomic::AtomicU64; 16] = [const { std::sync::atomic::AtomicU64::new(0) }; 16];

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
extern "C" fn probe_hit(id: u64, regs: *const [u64; 9]) {
    let Some(c) = PROBE_CALLS.get(id as usize) else { return };
    let n = c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // VINNY_PROBE=inspect: describe the arguments of the first few calls.
    if n < 4 && INSPECT.load(std::sync::atomic::Ordering::Relaxed) {
        let regs = unsafe { *regs };
        let name = vinny_hook::points::POINTS.get(id as usize).map_or("?", |p| p.name);
        let _ = std::panic::catch_unwind(|| inspect(name, n, &regs));
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static INSPECT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Logs where readable text sits behind each argument register, following
/// pointers two levels deep: how Vinny learns a hook point's argument layout.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn inspect(name: &str, call: u64, regs: &[u64; 9]) {
    use vinny_hook::inline::safe_read;
    fn text_at(addr: u64) -> Option<String> {
        let b = safe_read(addr, 48)?;
        let n = b.iter().take_while(|&&c| (0x20..0x7f).contains(&c)).count();
        if n < 5 { return None; }
        let t = String::from_utf8_lossy(&b[..n]).into_owned();
        // Never log personal data: only the first 24 chars, and nothing that looks like an email, phone or token.
        let private = t.contains('@') || t.starts_with('+') || t.chars().filter(|c| c.is_ascii_digit()).count() > 8 && !t.contains('"');
        Some(if private { "<redacted>".into() } else { t.chars().take(24).collect() })
    }
    let mut lines = vec![format!("inspect {name} call {call}: x0..x8 = {}", regs.iter().map(|r| format!("{r:#x}")).collect::<Vec<_>>().join(" "))];
    for (ri, &r) in regs.iter().enumerate() {
        let Some(level1) = safe_read(r, 256) else { continue };
        for (o1, w) in level1.chunks_exact(8).enumerate() {
            let p1 = u64::from_le_bytes(w.try_into().unwrap());
            if let Some(t) = text_at(p1) { lines.push(format!("  x{ri}+{:#x} -> {t:?}", o1 * 8)); continue; }
            let Some(level2) = safe_read(p1, 128) else { continue };
            for (o2, w2) in level2.chunks_exact(8).enumerate() {
                let p2 = u64::from_le_bytes(w2.try_into().unwrap());
                if let Some(t) = text_at(p2) { lines.push(format!("  x{ri}+{:#x} -> +{:#x} -> {t:?}", o1 * 8, o2 * 8)); }
            }
        }
    }
    for l in lines.iter().take(80) { log(l); }
}

/// VINNY_PROBE=1: before Discord's main() (no other threads yet), put a counting
/// probe on every hook point found in this build, and log the counts every 30 s.
/// Proves each point is live without touching what it does.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn install_probes() {
    unsafe extern "C" { fn _NSGetMachExecuteHeader() -> *const u8; }
    let Ok(exe) = std::env::current_exe() else { return };
    let Ok(file) = std::fs::read(&exe) else { return log("probe: can't read the executable") };
    let m = match vinny_hook::macho::MachO::parse(&file) { Ok(m) => m, Err(e) => return log(&format!("probe: {e}")) };
    let slide = unsafe { _NSGetMachExecuteHeader() } as u64 - m.text_base;
    if std::env::var("VINNY_PROBE").as_deref() == Ok("inspect") { INSPECT.store(true, std::sync::atomic::Ordering::Relaxed); }
    let points = vinny_hook::points::resolve(&m);
    let mut names = Vec::new();
    for (i, f) in points {
        let name = vinny_hook::points::POINTS[i].name;
        match unsafe { vinny_hook::inline::probe((f + slide) as usize, i as u64, probe_hit) } {
            Ok(hook) => { std::mem::forget(hook); names.push((i, name)); log(&format!("probe on {name}")); }
            Err(e) => log(&format!("probe on {name} failed: {e}")),
        }
    }
    drop(file);
    let _ = std::thread::Builder::new().name("vinny-probes".into()).spawn(move || {
        let mut last = vec![0u64; names.len()];
        loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            let now: Vec<u64> = names.iter().map(|(i, _)| PROBE_CALLS[*i].load(std::sync::atomic::Ordering::Relaxed)).collect();
            if now != last {
                log(&format!("probe calls: {}", names.iter().zip(&now).map(|((_, n), c)| format!("{n}={c}")).collect::<Vec<_>>().join(" ")));
                last = now;
            }
        }
    });
}

extern "C" fn on_load() {
    // Never let a panic cross into Discord (release builds abort on panic, so this
    // only helps in debug; the code above avoids panicking paths).
    let _ = std::panic::catch_unwind(start);
}

// Runs when dyld loads the library, before Discord's main().
#[cfg(target_os = "macos")]
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static ON_LOAD: extern "C" fn() = on_load;
