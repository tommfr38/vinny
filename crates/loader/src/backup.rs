//! Backup & Restore: Vinny's settings as one JSON file.
//!
//! A backup holds `storage.json` (plugins and their settings), `theme.json`
//! (the colour picker), `updater.json` and every theme in `themes/`. Restoring
//! first saves what's there now to `backups/`, so a restore can be undone.
//! Plugins you added yourself aren't in it: a backup someone sends you must not bring code along.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// The files a backup holds, besides `themes/*.css`.
const FILES: [&str; 3] = ["storage.json", "theme.json", "updater.json"];
/// What a backup file says it is.
const KIND: &str = "vinny-backup";
const FORMAT: u64 = 1;
/// A file bigger than this is refused. Themes with pictures in them can be large.
const MAX_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Working(&'static str),
    Exported(PathBuf),
    Restored { from: PathBuf, files: usize, undo: PathBuf },
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
static NEWS: AtomicBool = AtomicBool::new(false);

pub fn state() -> State { STATE.lock().unwrap_or_else(|e| e.into_inner()).clone() }
/// Whether the page should redraw: a job runs or finished since the last draw.
pub fn wants_frames() -> bool { NEWS.load(Ordering::Relaxed) || matches!(state(), State::Working(_)) }
pub fn drawn() { NEWS.store(false, Ordering::Relaxed); }

fn set(s: State) {
    match &s {
        State::Exported(p) => crate::log(&format!("backup: saved to {}", p.display())),
        State::Restored { files, .. } => crate::log(&format!("backup: restored {files} files")),
        State::Failed(e) => crate::log(&format!("backup: failed: {e}")),
        _ => {}
    }
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = s;
    NEWS.store(true, Ordering::Relaxed);
}

fn spawn(first: &'static str, job: impl FnOnce() -> Result<State, String> + Send + 'static) {
    if matches!(state(), State::Working(_)) { return; }
    set(State::Working(first));
    std::thread::spawn(move || set(job().unwrap_or_else(State::Failed)));
}

/// Whether `name` may be in a backup: one of [`FILES`], or `themes/<name>.css`
/// with no folders. Anything else in a backup file is refused.
fn allowed(name: &str) -> bool {
    if FILES.contains(&name) { return true; }
    let Some(theme) = name.strip_prefix("themes/") else { return false };
    theme.ends_with(".css") && theme.len() > 4 && !theme.contains(['/', '\\']) && !theme.starts_with('.')
}

/// The backup of the folder `dir`, as JSON.
pub fn collect(dir: &Path, created: u64) -> Result<Value, String> {
    let mut files = serde_json::Map::new();
    for name in FILES {
        match std::fs::read_to_string(dir.join(name)) {
            Ok(text) => { files.insert(name.into(), text.into()); }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{name}: {e}")),
        }
    }
    if let Ok(entries) = std::fs::read_dir(dir.join("themes")) {
        let mut names: Vec<String> = entries.flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
        names.sort();
        for theme in names {
            let name = format!("themes/{theme}");
            if !allowed(&name) { continue; }
            let text = std::fs::read_to_string(dir.join(&name)).map_err(|e| format!("{name}: {e}"))?;
            files.insert(name, text.into());
        }
    }
    Ok(json!({ "kind": KIND, "format": FORMAT, "vinny": crate::updater::VERSION, "created": created, "files": files }))
}

/// The files in a backup, checked: right kind and format, only [`allowed`] names, text only.
pub fn read(backup: &str) -> Result<Vec<(String, String)>, String> {
    let v: Value = serde_json::from_str(backup).map_err(|_| "this isn't a Vinny backup (not JSON)".to_string())?;
    if v["kind"] != KIND { return Err("this isn't a Vinny backup".into()); }
    if v["format"].as_u64() != Some(FORMAT) { return Err(format!("this backup is from a newer Vinny (format {})", v["format"])); }
    let files = v["files"].as_object().ok_or("the backup has no files")?;
    let mut out = Vec::new();
    for (name, text) in files {
        if !allowed(name) { return Err(format!("the backup has a file Vinny doesn't restore: {name}")); }
        let text = text.as_str().ok_or_else(|| format!("{name} isn't text"))?;
        if name.ends_with(".json") && serde_json::from_str::<Value>(text).is_err() { return Err(format!("{name} in the backup is damaged")); }
        out.push((name.clone(), text.to_string()));
    }
    if out.is_empty() { return Err("the backup is empty".into()); }
    Ok(out)
}

/// Writes `files` into `dir`. Themes not in the backup are left alone.
pub fn apply(dir: &Path, files: &[(String, String)]) -> Result<(), String> {
    std::fs::create_dir_all(dir.join("themes")).map_err(|e| e.to_string())?;
    for (name, text) in files {
        let path = dir.join(name);
        let tmp = path.with_extension(format!("restore.{}", std::process::id()));
        std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// `2026-12-13-091633` (UTC) for file names.
fn stamp(secs: u64) -> String {
    let (days, rest) = ((secs / 86400) as i64, secs % 86400);
    // Howard Hinnant's days-to-civil.
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}-{:02}{:02}{:02}", rest / 3600, rest / 60 % 60, rest % 60)
}

fn write_backup(dir: &Path, to: &Path) -> Result<(), String> {
    let backup = collect(dir, now())?;
    if let Some(parent) = to.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    std::fs::write(to, serde_json::to_vec_pretty(&backup).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

fn data() -> Result<PathBuf, String> { crate::data_dir().ok_or_else(|| "no home folder".to_string()) }

/// Saves a backup to Downloads and shows it in Finder.
pub fn export() {
    spawn("Saving a backup", || {
        let dir = data()?;
        let home = std::env::var_os("HOME").ok_or("no home folder")?;
        let to = Path::new(&home).join("Downloads").join(format!("vinny-backup-{}.json", stamp(now())));
        write_backup(&dir, &to)?;
        crate::settings_page::show_in_finder(&to);
        Ok(State::Exported(to))
    });
}

/// Asks for a backup file (a macOS file dialog), saves the current settings to
/// `backups/`, then restores. Cancelling the dialog changes nothing.
pub fn restore() {
    spawn("Choose a backup file", || {
        let out = std::process::Command::new("/usr/bin/osascript")
            .args(["-e", "POSIX path of (choose file with prompt \"Choose a Vinny backup to restore\" of type {\"public.json\"} default location (path to downloads folder))"])
            .output().map_err(|e| format!("file dialog: {e}"))?;
        if !out.status.success() { return Ok(State::Idle); } // cancelled
        let from = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        restore_from(&from)
    });
}

/// Restores the most recent automatic backup (the settings before the last restore).
pub fn undo() {
    let State::Restored { undo, .. } = state() else { return };
    spawn("Undoing the restore", move || restore_from(&undo));
}

fn restore_from(from: &Path) -> Result<State, String> {
    let size = std::fs::metadata(from).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES { return Err("the file is too big to be a Vinny backup".into()); }
    let text = std::fs::read_to_string(from).map_err(|e| e.to_string())?;
    let files = read(&text)?;
    let dir = data()?;
    let undo = dir.join("backups").join(format!("before-restore-{}.json", stamp(now())));
    write_backup(&dir, &undo)?;
    apply(&dir, &files)?;
    Ok(State::Restored { from: from.to_path_buf(), files: files.len(), undo })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vinny-backup-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("themes")).unwrap();
        d
    }

    #[test]
    fn a_backup_restores_into_an_empty_folder() {
        let a = folder("a");
        std::fs::write(a.join("storage.json"), r#"{"vinny.plugins":"{}"}"#).unwrap();
        std::fs::write(a.join("theme.json"), r#"{"colours":{}}"#).unwrap();
        std::fs::write(a.join("themes/Frosted.theme.css"), "body{}").unwrap();
        std::fs::write(a.join("themes/.hidden.css"), "x").unwrap();
        std::fs::write(a.join("loader.log"), "not backed up").unwrap();
        let text = collect(&a, 1).unwrap().to_string();
        let files = read(&text).unwrap();
        assert_eq!(files.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), ["storage.json", "theme.json", "themes/Frosted.theme.css"]);
        let b = folder("b");
        apply(&b, &files).unwrap();
        assert_eq!(std::fs::read_to_string(b.join("themes/Frosted.theme.css")).unwrap(), "body{}");
        assert!(!b.join("loader.log").exists());
    }

    #[test]
    fn foreign_and_unsafe_backups_are_refused() {
        assert!(read("{}").is_err());
        assert!(read("not json").is_err());
        let with = |name: &str| json!({"kind": KIND, "format": 1, "files": {name: "{}"}}).to_string();
        for bad in ["../evil.json", "themes/../../x.css", "themes/a/b.css", "Vinny.app", "libvinny_loader.dylib", "themes/.css"] {
            assert!(read(&with(bad)).is_err(), "{bad}");
        }
        assert!(read(&json!({"kind": KIND, "format": 2, "files": {}}).to_string()).unwrap_err().contains("newer"));
        assert!(read(&json!({"kind": KIND, "format": 1, "files": {"storage.json": "{broken"}}).to_string()).is_err());
        assert!(read(&with("storage.json")).is_ok());
    }

    #[test]
    fn stamps_are_dates() {
        assert_eq!(stamp(0), "1970-01-01-000000");
        assert_eq!(stamp(1_797_156_000), "2026-12-13-100000");
        assert_eq!(stamp(951_782_400), "2000-02-29-000000");
    }
}
