//! `vinny`: starts Discord Phoenix with vinny-loader injected. Doesn't need Sunbird;
//! while Sunbird is installed, its library is loaded too, so both run side by side
//! (set VINNY_WITHOUT_SUNBIRD=1 to run Vinny alone).
//!
//! macOS, like Sunbird's launcher: make an APFS clone of the Phoenix app (no disk
//! cost), rename it Vinny, set `DYLD_INSERT_LIBRARIES` in its Info.plist, re-sign it
//! ad hoc *without* the hardened runtime (dyld ignores inserted libraries under it),
//! then open it. The bundle id stays Discord's, so your login and data carry over.
//! The original app is never modified.
//!
//!   vinny            start Discord with Vinny
//!   vinny --rebuild  rebuild the clone first (after a Discord update it happens on its own)
//!   vinny --where    print the paths it uses
//!   vinny plugins    list plugins (on/off, and which run on Vinny's own hooks yet)
//!   vinny enable <plugin> / vinny disable <plugin>
//!   vinny --probe    (with --rebuild) count calls at Vinny's own hook points, in loader.log

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const LOADER_NAME: &str = "libvinny_loader.dylib";

fn home() -> PathBuf { PathBuf::from(env::var_os("HOME").unwrap_or_default()) }
fn support() -> PathBuf { home().join("Library/Application Support/Vinny") }
fn clone_path() -> PathBuf { support().join("Vinny.app") }

fn sunbird_dir() -> PathBuf { home().join("Library/Application Support/Sunbird") }

/// Finds Discord Phoenix: the "Discord Development" build in ~/Applications or
/// /Applications, else the copy Sunbird keeps.
fn find_phoenix() -> Option<PathBuf> {
    if let Some(p) = env::var_os("VINNY_PHOENIX") { return Some(PathBuf::from(p)); }
    [home().join("Applications").join("Discord Development.app"), PathBuf::from("/Applications/Discord Development.app"), sunbird_dir().join("Sunbird.app")]
        .into_iter()
        .find(|p| p.join("Contents/Info.plist").exists())
}

/// Sunbird's injected library, if Sunbird is installed and wanted alongside Vinny.
fn sunbird_library() -> Option<PathBuf> {
    if env::var_os("VINNY_WITHOUT_SUNBIRD").is_some() { return None; }
    Some(sunbird_dir().join("libphoenix.dylib")).filter(|p| p.exists())
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("{cmd:?} failed: {}", String::from_utf8_lossy(&out.stderr).trim())) }
}

fn plist(plist: &Path, args: &[&str]) -> Result<(), String> {
    run(Command::new("/usr/bin/plutil").args(args).arg(plist))
}

fn executable(app: &Path) -> String {
    Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleExecutable", "raw"])
        .arg(app.join("Contents/Info.plist"))
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Discord".into())
}

/// Identifies the Phoenix build the clone was made from: executable mtime + size.
fn stamp(app: &Path) -> String {
    let exe = app.join("Contents/MacOS").join(executable(app));
    fs::metadata(&exe)
        .map(|m| format!("{:?} {}", m.modified().ok(), m.len()))
        .unwrap_or_default()
}

/// The loader to inject: next to this executable (installed), or in target/ (development).
fn find_loader() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let dir = exe.parent()?;
    [dir.join(LOADER_NAME), support().join(LOADER_NAME)].into_iter().find(|p| p.exists())
}

fn rebuild(phoenix: &Path, loader: &Path) -> Result<(), String> {
    let dir = support();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("Vinny.app.building");
    let _ = fs::remove_dir_all(&tmp);
    // APFS clone (-c) costs no space until Discord updates; fall back to a plain copy.
    if run(Command::new("/bin/cp").arg("-cR").arg(phoenix).arg(&tmp)).is_err() {
        let _ = fs::remove_dir_all(&tmp);
        run(Command::new("/usr/bin/ditto").arg(phoenix).arg(&tmp))?;
    }
    run(Command::new("/usr/bin/xattr").arg("-cr").arg(&tmp))?;

    let info = tmp.join("Contents/Info.plist");
    plist(&info, &["-replace", "CFBundleName", "-string", "Vinny"])?;
    plist(&info, &["-replace", "CFBundleDisplayName", "-string", "Vinny"])?;
    if plist(&info, &["-extract", "LSEnvironment", "xml1", "-o", "-"]).is_err() {
        plist(&info, &["-insert", "LSEnvironment", "-xml", "<dict/>"])?;
    }
    let installed = dir.join(LOADER_NAME);
    if loader != installed { fs::copy(loader, &installed).map_err(|e| format!("copying the loader: {e}"))?; }
    // Sunbird's library first (as when Sunbird starts Discord), then Vinny's.
    let inserts: Vec<String> = sunbird_library().into_iter().chain([installed.clone()]).map(|p| p.display().to_string()).collect();
    plist(&info, &["-replace", "LSEnvironment.DYLD_INSERT_LIBRARIES", "-string", &inserts.join(":")])?;
    plist(&info, &["-replace", "LSEnvironment.VINNY", "-string", env!("CARGO_PKG_VERSION")])?;
    // `vinny --probe`: count calls at Vinny's own hook points (see loader.log).
    if env::args().any(|a| a == "--inspect") { plist(&info, &["-replace", "LSEnvironment.VINNY_PROBE", "-string", "inspect"])?; }
    else if env::args().any(|a| a == "--probe") { plist(&info, &["-replace", "LSEnvironment.VINNY_PROBE", "-string", "1"])?; }
    else { let _ = plist(&info, &["-remove", "LSEnvironment.VINNY_PROBE"]); }

    // Vinny's icon, if `cargo xtask icons` made one.
    let icon = dir.join("Vinny.icns");
    if icon.exists() {
        let _ = fs::copy(&icon, tmp.join("Contents/Resources/Vinny.icns"));
        let _ = plist(&info, &["-remove", "CFBundleIconName"]);
        plist(&info, &["-replace", "CFBundleIconFile", "-string", "Vinny"])?;
    }

    // Ad hoc, without --options runtime: no hardened runtime, so dyld honors the insert.
    run(Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&tmp))?;

    let clone = clone_path();
    let _ = fs::remove_dir_all(&clone);
    fs::rename(&tmp, &clone).map_err(|e| e.to_string())?;
    fs::write(dir.join("stamp"), stamp(phoenix)).map_err(|e| e.to_string())?;
    Ok(())
}

/// `vinny plugins`, `vinny enable <name>`, `vinny disable <name>`: Vinny's own
/// settings, outside Discord (a running Discord picks changes up within seconds).
fn plugins_cmd(args: &[String]) -> Result<(), String> {
    use vinny_loader::native::{load_store, save_store, NativeHost, STORE_PLUGINS};
    let path = support().join("storage.json");
    fs::create_dir_all(support()).map_err(|e| e.to_string())?;
    let mut store = load_store(&path);
    let saved: serde_json::Value = store.get(STORE_PLUGINS).and_then(|t| serde_json::from_str(t).ok()).unwrap_or(serde_json::Value::Null);
    let mut rt = vinny::core::Runtime::new(vinny::plugins::all());
    rt.load(&saved);
    match args.first().map(String::as_str) {
        Some("plugins") => {
            // Start each plugin against Vinny's native host, to see which run on Vinny's own hooks today.
            let mut probe = vinny::core::Runtime::new(vinny::plugins::all());
            let mut host = NativeHost::default();
            let names: Vec<&'static str> = probe.plugins().map(|p| p.name).collect();
            for n in &names { probe.set_enabled(&mut host, n, true); }
            let can: Vec<&str> = probe.plugins().filter(|p| p.running).map(|p| p.name).collect();
            println!("{:<28} {:<4} {}", "PLUGIN", "ON", "RUNS ON VINNY'S OWN HOOKS");
            for p in rt.plugins() {
                println!("{:<28} {:<4} {}", p.name, if p.enabled { "on" } else { "" }, if can.contains(&p.name) { "yes" } else { "not yet" });
            }
            println!("\n{} of {} plugins can run on Vinny's own hooks so far.", can.len(), names.len());
            return Ok(());
        }
        Some(verb @ ("enable" | "disable")) => {
            let want = args.get(1).ok_or(format!("usage: vinny {verb} <plugin>"))?;
            let name = rt.plugins().map(|p| p.name).find(|n| n.eq_ignore_ascii_case(want)).ok_or(format!("no plugin called {want} (see `vinny plugins`)"))?;
            // Change only the saved flag; the running Discord starts/stops it.
            let mut v = rt.save();
            v["enabled"][name] = serde_json::Value::Bool(verb == "enable");
            store.insert(STORE_PLUGINS.into(), v.to_string());
            save_store(&path, &store);
            println!("{name}: {}", if verb == "enable" { "on" } else { "off" });
            Ok(())
        }
        _ => Err("usage: vinny plugins | vinny enable <plugin> | vinny disable <plugin>".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("plugins" | "enable" | "disable")) {
        return match plugins_cmd(&args) { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE } };
    }
    let result = (|| -> Result<(), String> {
        let phoenix = find_phoenix().ok_or("Discord Phoenix (\"Discord Development.app\") isn't installed in ~/Applications or /Applications. Set VINNY_PHOENIX to its path.")?;
        let loader = find_loader().ok_or(format!("{LOADER_NAME} not found next to the launcher or in {}", support().display()))?;
        if args.iter().any(|a| a == "--where") {
            println!("phoenix: {}\nclone:   {}\nloader:  {}\nlog:     {}", phoenix.display(), clone_path().display(), loader.display(), support().join("loader.log").display());
            return Ok(());
        }
        let stale = fs::read_to_string(support().join("stamp")).ok().as_deref() != Some(stamp(&phoenix).as_str());
        let loader_changed = fs::read(&loader).ok() != fs::read(support().join(LOADER_NAME)).ok();
        if args.iter().any(|a| a == "--rebuild") || stale || loader_changed || !clone_path().exists() {
            println!("building {} ...", clone_path().display());
            rebuild(&phoenix, &loader)?;
        }
        run(Command::new("/usr/bin/open").arg("-a").arg(clone_path()))?;
        println!("started Vinny. Loader log: {}", support().join("loader.log").display());
        Ok(())
    })();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE }
    }
}
