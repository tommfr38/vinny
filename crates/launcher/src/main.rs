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
//!   vinny menu       interactive plugin settings
//!   vinny plugins    list plugins (on/off, and which run on Vinny's own hooks yet)
//!   vinny enable <plugin> / vinny disable <plugin>
//!   vinny --probe    count calls at Vinny's own hook points, in loader.log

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

/// Identifies what the clone was made from: the Phoenix build (executable mtime +
/// size) and the launch settings baked into it. Any change rebuilds the clone.
fn stamp(app: &Path) -> String {
    let exe = app.join("Contents/MacOS").join(executable(app));
    let build = fs::metadata(&exe).map(|m| format!("{:?} {}", m.modified().ok(), m.len())).unwrap_or_default();
    format!("{build}|{:?}|{:?}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}", signing_identity(), sunbird_library(), probe_mode(), env::var("VINNY_PROBE_ADDRS").ok(), env::var("VINNY_PROBE_MATCH").ok(), env::var("VINNY_PROBE_DUMP").ok(), env::var("VINNY_MENU_DUMP").ok(), env::var("VINNY_MENU_PAGE").ok(), env::var("VINNY_TEST_ID").ok(), env::var("VINNY_PROBE_LR").ok(), env::var("VINNY_PAGE_LOG").ok())
}

/// `--inspect`, `--probe`, or nothing.
fn probe_mode() -> &'static str {
    if env::args().any(|a| a == "--inspect") { "inspect" } else if env::args().any(|a| a == "--probe") { "1" } else { "" }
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
    match probe_mode() {
        "" => { let _ = plist(&info, &["-remove", "LSEnvironment.VINNY_PROBE"]); }
        mode => plist(&info, &["-replace", "LSEnvironment.VINNY_PROBE", "-string", mode])?,
    }
    // Research only: hook raw offsets / find a marker word (see vinny-loader).
    for key in ["VINNY_PROBE_ADDRS", "VINNY_PROBE_MATCH", "VINNY_PROBE_DUMP", "VINNY_MENU_DUMP", "VINNY_MENU_PAGE", "VINNY_TEST_ID", "VINNY_PROBE_LR", "VINNY_PAGE_LOG"] {
        match env::var(key) {
            Ok(v) => plist(&info, &["-replace", &format!("LSEnvironment.{key}"), "-string", &v])?,
            Err(_) => { let _ = plist(&info, &["-remove", &format!("LSEnvironment.{key}")]); }
        }
    }

    // Vinny's icon, if `cargo xtask icons` made one.
    let icon = dir.join("Vinny.icns");
    if icon.exists() {
        let _ = fs::copy(&icon, tmp.join("Contents/Resources/Vinny.icns"));
        let _ = plist(&info, &["-remove", "CFBundleIconName"]);
        plist(&info, &["-replace", "CFBundleIconFile", "-string", "Vinny"])?;
    }

    // Ad hoc, without --options runtime: no hardened runtime, so dyld honors the insert.
    // A stable identity (Developer ID) keeps keychain access across rebuilds;
    // ad hoc changes identity every build, so macOS asks for the password again.
    let identity = signing_identity().unwrap_or_else(|| "-".into());
    run(Command::new("/usr/bin/codesign").args(["--force", "--sign", &identity]).arg(&tmp))?;

    let clone = clone_path();
    let _ = fs::remove_dir_all(&clone);
    fs::rename(&tmp, &clone).map_err(|e| e.to_string())?;
    fs::write(dir.join("stamp"), stamp(phoenix)).map_err(|e| e.to_string())?;
    Ok(())
}

mod settings;
mod window;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "ui") {
        return match window::open(support()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE }
        };
    }
    if matches!(args.first().map(String::as_str), Some("plugins" | "enable" | "disable" | "settings" | "set" | "reset" | "menu")) {
        return match settings::run(&support(), &args) { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE } };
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

/// The SHA-1 of the first "Developer ID Application" signing identity, if any.
fn signing_identity() -> Option<String> {
    let out = Command::new("/usr/bin/security").args(["find-identity", "-v", "-p", "codesigning"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines()
        .find(|l| l.contains("\"Developer ID Application:"))
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_owned))
}
