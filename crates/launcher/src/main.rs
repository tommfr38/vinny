//! `vinny`: starts Discord's own Phoenix (the newest `phoenix-*` that Discord keeps in
//! ~/Library/Application Support/discord) with vinny-loader in it, through Discord's own
//! launcher. How it gets in: see `official.rs`.
//!
//!   vinny            start Discord with Vinny (patches it first if needed)
//!   vinny patch      put Vinny in Discord's own Phoenix, and in its updates
//!   vinny unpatch    put Discord's untouched Phoenix back
//!   vinny --request-permissions  after quitting Discord, ask macOS for microphone, camera and screen sharing
//!   vinny theme      say what Vinny understands of the themes folder's .css files
//!                    (or of one file or https link), and log the rest
//!   vinny theme use <file or link>   show a theme's colours from the next start
//!   vinny theme off                  back to Discord's own colours
//!   vinny menu       interactive plugin settings
//!   vinny plugins    list plugins (on/off, and which run on Vinny's own hooks yet)
//!   vinny enable <plugin> / vinny disable <plugin>
//!   vinny --probe    count calls at Vinny's own hook points, in loader.log

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const LOADER_NAME: &str = "libvinny_loader.dylib";
const NOT_INSTALLED: &str = "Discord Phoenix isn't installed: turn it on in Discord (Settings → Phoenix).";

fn home() -> PathBuf { PathBuf::from(env::var_os("HOME").unwrap_or_default()) }
fn support() -> PathBuf { home().join("Library/Application Support/Vinny") }

/// Research only: what the loader reads from its environment (see vinny-loader).
/// MallocStackLogging=1 lets `malloc_history` show who allocated a block.
const RESEARCH: [&str; 14] = ["VINNY_PROBE_ADDRS", "VINNY_PROBE_MATCH", "VINNY_PROBE_DUMP", "VINNY_MENU_DUMP", "VINNY_MENU_PAGE", "VINNY_TEST_ID", "VINNY_PROBE_LR", "VINNY_PAGE_LOG", "MallocStackLogging", "VINNY_GATEWAY_LOG", "VINNY_SCAN_ADDR", "VINNY_ROW_MAP", "VINNY_ROW_FAKE_EDITS", "VINNY_PREMIUM"];

/// Discord's own Phoenix: the newest `phoenix-<version>/Discord.app` that Discord's
/// updater keeps (the one "Switch to Phoenix" starts).
fn discord_phoenix(dir: &Path) -> Result<PathBuf, String> {
    discord_phoenixes(dir)?.pop().ok_or_else(|| NOT_INSTALLED.into())
}

/// Every Phoenix in Discord's folder, the newest last.
fn discord_phoenixes(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let version = |name: &str| -> Option<Vec<u64>> { name.strip_prefix("phoenix-")?.split('.').map(|n| n.parse().ok()).collect() };
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(NOT_INSTALLED.into()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(format!("macOS won't let Vinny read Discord's folder, {} ({e}). Allow the app you ran this from (such as Terminal) in System Settings → Privacy & Security → Full Disk Access, then open that app again.", dir.display())),
        Err(e) => return Err(format!("can't read Discord's folder, {}: {e}", dir.display())),
    };
    let mut found: Vec<_> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| Some((version(e.file_name().to_str()?)?, e.path().join("Discord.app"))))
        .filter(|(_, app)| app.join("Contents/Info.plist").exists())
        .collect();
    found.sort();
    Ok(found.into_iter().map(|(_, app)| app).collect())
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("{cmd:?} failed: {}", String::from_utf8_lossy(&out.stderr).trim())) }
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

/// `--inspect`, `--probe`, or nothing.
fn probe_mode() -> &'static str {
    if env::args().any(|a| a == "--inspect") { "inspect" } else if env::args().any(|a| a == "--probe") { "1" } else { "" }
}

/// Copies of the Discord builds Vinny ran on, newest few. Discord's updater
/// deletes the old build, and the patch helper can only move Vinny's places to a
/// new one by comparing the two (2026-12-17: an update left no old copy).
const KEPT: usize = 3;

/// "2.0.101652" → [2, 0, 101652], to order builds by.
fn version_key(v: &str) -> Vec<u64> { v.split('.').map(|n| n.parse().unwrap_or(0)).collect() }

/// Which kept builds (folder names `stable-<version>`) are past the newest [`KEPT`].
fn to_drop(mut names: Vec<String>) -> Vec<String> {
    names.retain(|n| n.strip_prefix("stable-").is_some_and(|v| v.contains('.')));
    names.sort_by_key(|n| std::cmp::Reverse(version_key(&n["stable-".len()..])));
    names.split_off(names.len().min(KEPT))
}

/// Where the copy of this build goes: `reference/stable-<version>`.
fn kept_folder(phoenix: &Path) -> Result<PathBuf, String> {
    let out = Command::new("/usr/bin/plutil").args(["-extract", "CFBundleVersion", "raw"]).arg(phoenix.join("Contents/Info.plist")).output().map_err(|e| e.to_string())?;
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !version.contains('.') || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') { return Err("this Discord has no version number".into()); }
    Ok(support().join("reference").join(format!("stable-{version}")))
}

/// The kept copy of this build, if there is one.
fn kept(phoenix: &Path) -> Result<PathBuf, String> {
    let app = kept_folder(phoenix)?.join("Discord.app");
    if app.exists() { Ok(app) } else { Err(format!("Vinny's copy of Discord's own build is missing: {}", app.display())) }
}

/// Keeps a copy of `phoenix` in `reference/stable-<version>/Discord.app` (an APFS
/// clone: no disk space until Discord deletes its own). `vinny unpatch` puts it back.
fn keep(phoenix: &Path) -> Result<(), String> {
    let (dir, to) = (support().join("reference"), kept_folder(phoenix)?);
    if phoenix.starts_with(&dir) || to.join("Discord.app").exists() { return Ok(()); }
    if official::patched(phoenix) { return Err("Vinny is in this one already".into()); }
    fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    let tmp = to.join("Discord.app.copying");
    let _ = fs::remove_dir_all(&tmp);
    run(Command::new("/bin/cp").arg("-cR").arg(phoenix).arg(&tmp))?;
    fs::rename(&tmp, to.join("Discord.app")).map_err(|e| e.to_string())?;
    // Only folders this function made (they hold a Discord.app) are ever dropped.
    let names = fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten().filter(|e| e.path().join("Discord.app").exists()).filter_map(|e| e.file_name().into_string().ok()).collect();
    for old in to_drop(names) { let _ = fs::remove_dir_all(dir.join(old).join("Discord.app")); }
    Ok(())
}

#[cfg(test)]
mod kept_builds {
    use super::to_drop;

    #[test]
    fn only_the_oldest_numbered_builds_go() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(to_drop(names(&["stable-2.0.1", "stable-2.0.2", "stable-2.0.3"])).is_empty());
        assert_eq!(to_drop(names(&["stable-2.0.99", "stable-2.0.101652", "stable-2.0.100", "stable-2.1.0"])), names(&["stable-2.0.99"]), "by number, not by text");
        assert!(to_drop(names(&["stable-687742", "notes", "stable-2.0.1", "stable-2.0.2", "stable-2.0.3"])).is_empty(), "anything else is left alone");
    }
}

/// Starts Discord's own Phoenix, patched, the way people do: through Discord's launcher.
fn start(args: &[String]) -> Result<(), String> {
    if let Some(unknown) = args.iter().find(|a| !matches!(a.as_str(), "--probe" | "--inspect" | "--request-permissions")) {
        return Err(format!("{unknown} isn't something Vinny knows"));
    }
    // With Electron open, macOS would only bring that one forward.
    let electron = Command::new("/usr/bin/pgrep").args(["-f", "/discord/app-[0-9.]+/Discord.app/Contents/MacOS/Discord$"]).output().map_err(|e| e.to_string())?;
    if electron.status.success() { return Err("the older Discord (Electron) is open. Quit it (Cmd+Q), then run vinny again".into()); }
    let app = discord_phoenix(&official::discord_dir())?;
    if !official::patched(&app) { official::run_command(&["patch".into()])?; }
    let launcher = [PathBuf::from("/Applications/Discord.app"), home().join("Applications/Discord.app")].into_iter().find(|p| p.exists())
        .ok_or("Discord isn't in your Applications folder")?;
    let mut open = Command::new("/usr/bin/open");
    open.arg("-a").arg(launcher);
    let mut set = |key: &str, value: &str| { open.args(["--env", &format!("{key}={value}")]); };
    for key in RESEARCH { if let Ok(v) = env::var(key) { set(key, &v); } }
    if !probe_mode().is_empty() { set("VINNY_PROBE", probe_mode()); }
    if args.iter().any(|a| a == "--request-permissions") { set("VINNY_REQUEST_PERMISSIONS", "1"); }
    run(open.args(["--args", "--distribution=phoenix"]))?;
    println!("started Discord with Vinny. Loader log: {}", support().join("loader.log").display());
    Ok(())
}

mod official;
mod settings;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "theme") {
        let chosen = match (args.get(1).map(String::as_str), args.get(2)) {
            (Some("off"), None) => theme_off(),
            (Some("use"), Some(theme)) => use_theme(theme),
            (Some("use"), None) => Err("which theme? vinny theme use <file or https link>".into()),
            (one, _) => check_themes(one),
        };
        return match chosen { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE } };
    }
    if matches!(args.first().map(String::as_str), Some("plugins" | "enable" | "disable" | "settings" | "set" | "reset" | "menu")) {
        return match settings::run(&support(), &args) { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE } };
    }
    if matches!(args.first().map(String::as_str), Some("patch" | "unpatch")) {
        return match official::run_command(&args) { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE } };
    }
    match start(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE }
    }
}

/// The most a theme, or a file it imports, may weigh.
const THEME_MAX: usize = 2_000_000;

/// Fetches an https link with the system's curl.
fn fetch(address: &str) -> Result<String, String> {
    let out = Command::new("/usr/bin/curl")
        .args(["-sSfL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "20", "--max-filesize", &THEME_MAX.to_string(), "--", address])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()); }
    if out.stdout.len() > THEME_MAX { return Err("the file is too big".into()); }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Reads a theme from a file or an https link, fetching what it imports.
fn read_theme(theme: &str) -> Result<vinny::css::Theme, String> {
    let css = if theme.starts_with("https://") {
        fetch(theme)?
    } else {
        let size = fs::metadata(theme).map_err(|e| format!("{theme}: {e}"))?.len();
        if size > THEME_MAX as u64 { return Err(format!("{theme}: the file is too big")); }
        String::from_utf8_lossy(&fs::read(theme).map_err(|e| format!("{theme}: {e}"))?).into_owned()
    };
    let name = theme.rsplit('/').next().unwrap_or(theme);
    Ok(vinny::css::read(name, &css, &mut fetch))
}

/// Writes every error (and what was understood) to themes.log.
fn write_theme_log(log: &str) -> Result<(), String> {
    fs::create_dir_all(support()).map_err(|e| e.to_string())?;
    let path = support().join("themes.log");
    fs::write(&path, log).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("every error: {}", path.display());
    Ok(())
}

/// Reads themes and says what Vinny can and can't do with them.
fn check_themes(one: Option<&str>) -> Result<(), String> {
    let folder = support().join("themes");
    let themes: Vec<String> = match one {
        Some(theme) => vec![theme.to_string()],
        None => {
            fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            let mut found: Vec<String> = fs::read_dir(&folder).map_err(|e| e.to_string())?
                .filter_map(|entry| Some(entry.ok()?.path()))
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("css")))
                .map(|p| p.display().to_string())
                .collect();
            found.sort();
            found
        }
    };
    if themes.is_empty() { return Err(format!("no .css files in {}", folder.display())); }
    let mut log = String::new();
    for theme in &themes {
        let read = read_theme(theme)?;
        println!("{}", read.summary());
        log += &read.log();
        log += "\n";
    }
    write_theme_log(&log)
}

/// Saves a theme's colours where the loader reads them at Discord's start.
fn use_theme(theme: &str) -> Result<(), String> {
    let read = read_theme(theme)?;
    println!("{}", read.summary());
    write_theme_log(&read.log())?;
    let colours = read.colours();
    if colours.is_empty() { return Err("no colour in this theme means anything to Vinny yet".into()); }
    let colours: serde_json::Map<_, _> = colours.iter()
        .map(|(name, c)| ((*name).to_string(), format!("{:02x}{:02x}{:02x}{:02x}", c.0, c.1, c.2, (c.3 * 255.0).round() as u8).into()))
        .collect();
    let count = colours.len();
    let saved = serde_json::json!({ "name": read.name, "colours": colours });
    let path = support().join("theme.json");
    fs::write(&path, saved.to_string()).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{count} of Discord's colours set. Restart Vinny to see them.");
    Ok(())
}

fn theme_off() -> Result<(), String> {
    match fs::remove_file(support().join("theme.json")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    println!("theme off. Restart Vinny to get Discord's colours back.");
    Ok(())
}

/// The SHA-1 of the first "Developer ID Application" signing identity, if any.
fn signing_identity() -> Option<String> {
    let out = Command::new("/usr/bin/security").args(["find-identity", "-v", "-p", "codesigning"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines()
        .find(|l| l.contains("\"Developer ID Application:"))
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_blocked_discord_folder_isnt_called_missing() {
        let dir = env::temp_dir().join(format!("vinny-launcher-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(discord_phoenix(&dir), Err(NOT_INSTALLED.into()));

        for version in ["phoenix-2.0.9", "phoenix-2.0.10"] {
            fs::create_dir_all(dir.join(version).join("Discord.app/Contents")).unwrap();
            fs::write(dir.join(version).join("Discord.app/Contents/Info.plist"), "").unwrap();
        }
        assert_eq!(discord_phoenix(&dir), Ok(dir.join("phoenix-2.0.10/Discord.app")));

        fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
        let blocked = discord_phoenix(&dir);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(blocked.unwrap_err().starts_with("macOS won't let Vinny read"));
    }
}
