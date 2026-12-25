//! `vinny`: starts Discord Phoenix with vinny-loader injected. Vinny runs on its
//! own: it starts Discord's own Phoenix (the newest `phoenix-*` that Discord keeps
//! in ~/Library/Application Support/discord), without Sunbird.
//! VINNY_SUNBIRD=1 starts the old way instead: the "Discord Development" build,
//! with Sunbird's library loaded alongside Vinny's.
//!
//! macOS, like Sunbird's launcher: make an APFS clone of the Phoenix app (no disk
//! cost), rename it Vinny, set `DYLD_INSERT_LIBRARIES` in its Info.plist, re-sign it
//! ad hoc *without* the hardened runtime (dyld ignores inserted libraries under it),
//! then open it. Vinny has its own identity for macOS privacy permissions.
//! The original app is never modified.
//!
//!   vinny            start Discord with Vinny
//!   vinny --rebuild  rebuild the clone first (after a Discord update it happens on its own)
//!   vinny --request-permissions  after quitting Vinny, ask macOS for microphone, camera and screen sharing
//!   vinny --where    print the paths it uses
//!   vinny theme      say what Vinny understands of the themes folder's .css files
//!                    (or of one file or https link), and log the rest
//!   vinny theme use <file or link>   show a theme's colours from the next start
//!   vinny theme off                  back to Discord's own colours
//!   vinny menu       interactive plugin settings
//!   vinny plugins    list plugins (on/off, and which run on Vinny's own hooks yet)
//!   vinny enable <plugin> / vinny disable <plugin>
//!   vinny switcher on / off   when Discord starts, close it and ask which build to open
//!   vinny --probe    count calls at Vinny's own hook points, in loader.log

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const LOADER_NAME: &str = "libvinny_loader.dylib";
const NOT_INSTALLED: &str = "Discord Phoenix isn't installed: turn it on in Discord (Settings → Phoenix), or set VINNY_PHOENIX to its path.";
// Keep this stable across rebuilds. Discord's signature and ours differ, so
// sharing its identifier makes macOS check our app against the wrong grant.
const BUNDLE_ID: &str = "com.tommfr38.vinny";

fn home() -> PathBuf { PathBuf::from(env::var_os("HOME").unwrap_or_default()) }
fn support() -> PathBuf { home().join("Library/Application Support/Vinny") }
fn clone_path() -> PathBuf { support().join("Vinny.app") }

fn sunbird_dir() -> PathBuf { home().join("Library/Application Support/Sunbird") }

fn with_sunbird() -> bool { env::var_os("VINNY_SUNBIRD").is_some() }

/// Discord's own Phoenix: the newest `phoenix-<version>/Discord.app` that Discord's
/// updater keeps (the one "Switch to Phoenix" starts).
fn discord_phoenix(dir: &Path) -> Result<PathBuf, String> {
    let version = |name: &str| -> Option<Vec<u64>> { name.strip_prefix("phoenix-")?.split('.').map(|n| n.parse().ok()).collect() };
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(NOT_INSTALLED.into()),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(format!("macOS won't let Vinny read Discord's folder, {} ({e}). Allow the app you ran this from (such as Terminal) in System Settings → Privacy & Security → Full Disk Access, then open that app again.", dir.display())),
        Err(e) => return Err(format!("can't read Discord's folder, {}: {e}", dir.display())),
    };
    entries
        .filter_map(|e| e.ok())
        .filter_map(|e| Some((version(e.file_name().to_str()?)?, e.path().join("Discord.app"))))
        .filter(|(_, app)| app.join("Contents/Info.plist").exists())
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, app)| app)
        .ok_or_else(|| NOT_INSTALLED.into())
}

/// Finds Discord Phoenix: VINNY_PHOENIX, else Discord's own (or, with
/// VINNY_SUNBIRD, the "Discord Development" build or the copy Sunbird keeps).
fn find_phoenix() -> Result<PathBuf, String> {
    if let Some(p) = env::var_os("VINNY_PHOENIX") { return Ok(PathBuf::from(p)); }
    if !with_sunbird() { return discord_phoenix(&home().join("Library/Application Support/discord")); }
    [home().join("Applications").join("Discord Development.app"), PathBuf::from("/Applications/Discord Development.app"), sunbird_dir().join("Sunbird.app")]
        .into_iter()
        .find(|p| p.join("Contents/Info.plist").exists())
        .ok_or_else(|| NOT_INSTALLED.into())
}

/// Sunbird's injected library, if asked for (VINNY_SUNBIRD) and installed.
fn sunbird_library() -> Option<PathBuf> {
    if !with_sunbird() { return None; }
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
    let build = fs::metadata(&exe).map(|m| format!("{BUNDLE_ID}|media link|{:?} {}", m.modified().ok(), m.len())).unwrap_or_default();
    format!("{build}|{:?}|{:?}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}", signing_identity(), sunbird_library(), probe_mode(), env::var("VINNY_PROBE_ADDRS").ok(), env::var("VINNY_PROBE_MATCH").ok(), env::var("VINNY_PROBE_DUMP").ok(), env::var("VINNY_MENU_DUMP").ok(), env::var("VINNY_MENU_PAGE").ok(), env::var("VINNY_TEST_ID").ok(), env::var("VINNY_PROBE_LR").ok(), env::var("VINNY_PAGE_LOG").ok(), env::var("MallocStackLogging").ok(), env::var("VINNY_GATEWAY_LOG").ok(), env::var("VINNY_SCAN_ADDR").ok(), env::var("VINNY_ROW_MAP").ok(), env::var("VINNY_ROW_FAKE_EDITS").ok(), env::var("VINNY_PREMIUM").ok())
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

/// Keeps a copy of `phoenix` in `reference/stable-<version>/Discord.app` (an APFS
/// clone: no disk space until Discord deletes its own). Start one again with
/// `VINNY_PHOENIX=<that path> vinny`.
fn keep(phoenix: &Path) -> Result<(), String> {
    let out = Command::new("/usr/bin/plutil").args(["-extract", "CFBundleVersion", "raw"]).arg(phoenix.join("Contents/Info.plist")).output().map_err(|e| e.to_string())?;
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !version.contains('.') || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') { return Err("this Discord has no version number".into()); }
    let dir = support().join("reference");
    let to = dir.join(format!("stable-{version}"));
    if phoenix.starts_with(&dir) || to.join("Discord.app").exists() { return Ok(()); }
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

/// Discord runs voice as a program of its own for some accounts. In an app with
/// another bundle id it looks for that program as `MacOS/discord_media`, but ships it
/// only as a helper app: without this link voice is off there and Discord says the
/// installation is corrupt.
fn link_media_helper(app: &Path) -> Result<(), String> {
    const HELPER: &str = "Helpers/Discord Helper (Media Engine).app/Contents/MacOS/Discord Helper (Media Engine)";
    let link = app.join("Contents/MacOS/discord_media");
    if link.exists() || !app.join("Contents").join(HELPER).exists() { return Ok(()); }
    std::os::unix::fs::symlink(Path::new("..").join(HELPER), &link).map_err(|e| format!("linking the voice helper: {e}"))
}

fn rebuild(phoenix: &Path, loader: &Path) -> Result<(), String> {
    if let Err(e) = keep(phoenix) { eprintln!("vinny: couldn't keep a copy of this Discord build: {e}"); }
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
    plist(&info, &["-replace", "CFBundleIdentifier", "-string", BUNDLE_ID])?;
    plist(&info, &["-replace", "CFBundleName", "-string", "Vinny"])?;
    plist(&info, &["-replace", "CFBundleDisplayName", "-string", "Vinny"])?;
    plist(&info, &["-replace", "NSMicrophoneUsageDescription", "-string", "Vinny uses your microphone for voice channels and calls."])?;
    plist(&info, &["-replace", "NSCameraUsageDescription", "-string", "Vinny uses your camera for video calls."])?;
    plist(&info, &["-replace", "NSScreenCaptureUsageDescription", "-string", "Vinny uses screen recording to share a window or screen in a call."])?;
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
    // MallocStackLogging=1 lets `malloc_history` show who allocated a block.
    for key in ["VINNY_PROBE_ADDRS", "VINNY_PROBE_MATCH", "VINNY_PROBE_DUMP", "VINNY_MENU_DUMP", "VINNY_MENU_PAGE", "VINNY_TEST_ID", "VINNY_PROBE_LR", "VINNY_PAGE_LOG", "MallocStackLogging", "VINNY_GATEWAY_LOG", "VINNY_SCAN_ADDR", "VINNY_ROW_MAP", "VINNY_ROW_FAKE_EDITS", "VINNY_PREMIUM"] {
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

    link_media_helper(&tmp)?;

    // Ad hoc, without --options runtime: no hardened runtime, so dyld honors the insert.
    // A stable identity (Developer ID) keeps keychain access across rebuilds;
    // ad hoc changes identity every build, so macOS asks for the password again.
    let identity = signing_identity().unwrap_or_else(|| "-".into());
    run(Command::new("/usr/bin/codesign").args(["--force", "--identifier", BUNDLE_ID, "--sign", &identity]).arg(&tmp))?;
    run(Command::new("/usr/bin/codesign").arg("--verify").arg(&tmp))?;

    let clone = clone_path();
    let _ = fs::remove_dir_all(&clone);
    fs::rename(&tmp, &clone).map_err(|e| e.to_string())?;
    fs::write(dir.join("stamp"), stamp(phoenix)).map_err(|e| e.to_string())?;
    Ok(())
}

mod settings;
mod switcher;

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
    if args.first().is_some_and(|arg| arg == "switcher") {
        return match switcher::run(args.get(1).map(String::as_str)) { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("vinny: {e}"); ExitCode::FAILURE } };
    }
    let result = (|| -> Result<(), String> {
        let phoenix = find_phoenix()?;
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
        let mut open = Command::new("/usr/bin/open");
        open.arg("-a").arg(clone_path());
        if args.iter().any(|a| a == "--request-permissions") {
            open.args(["--env", "VINNY_REQUEST_PERMISSIONS=1"]);
        }
        run(&mut open)?;
        println!("started Vinny. Loader log: {}", support().join("loader.log").display());
        Ok(())
    })();
    match result {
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
    fn the_voice_helper_is_found_under_the_name_discord_asks_for() {
        let app = env::temp_dir().join(format!("vinny-media-{}", std::process::id()));
        let _ = fs::remove_dir_all(&app);
        let link = app.join("Contents/MacOS/discord_media");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        link_media_helper(&app).unwrap();
        assert!(fs::symlink_metadata(&link).is_err(), "no helper, no dead link");

        let helper = app.join("Contents/Helpers/Discord Helper (Media Engine).app/Contents/MacOS");
        fs::create_dir_all(&helper).unwrap();
        fs::write(helper.join("Discord Helper (Media Engine)"), "voice").unwrap();
        link_media_helper(&app).unwrap();
        link_media_helper(&app).unwrap();
        assert_eq!(fs::read_to_string(&link).unwrap(), "voice");
        fs::remove_dir_all(&app).unwrap();
    }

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
