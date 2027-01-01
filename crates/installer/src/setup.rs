//! Puts Vinny's files in place and has the `vinny` command patch or restore Discord.
use crate::page::{Action, Screen};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const VINNY: &str = "vinny";
/// What is installed; the app carries both in its Resources.
const FILES: [&str; 2] = ["libvinny_loader.dylib", VINNY];

fn application_support() -> PathBuf { PathBuf::from(env::var_os("HOME").unwrap_or_default()).join("Library/Application Support") }
fn support() -> PathBuf { application_support().join("Vinny") }
/// Where Discord keeps Phoenix.
pub fn discord() -> PathBuf { application_support().join("discord") }

fn installed_in(dir: &Path) -> bool { FILES.iter().all(|f| dir.join(f).exists()) }
pub fn installed() -> bool { installed_in(&support()) }

/// Copies Vinny's files from `from` to `to`.
fn place(from: &Path, to: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let new = |name: &str| to.join(format!("{name}.new"));
    for name in FILES {
        // Read and written, not copied: a copy keeps macOS's "downloaded" mark, and Discord couldn't load it.
        let bytes = fs::read(from.join(name)).map_err(|e| format!("This installer is incomplete: {name}: {e}"))?;
        fs::write(new(name), bytes).and_then(|()| fs::set_permissions(new(name), fs::Permissions::from_mode(0o755))).map_err(|e| format!("{name}: {e}"))?;
    }
    // An open Discord keeps the old files it has loaded.
    for name in FILES { fs::rename(new(name), to.join(name)).map_err(|e| format!("{name}: {e}"))?; }
    // That was for a Vinny built from source, which this one isn't.
    let _ = fs::remove_file(to.join("source.json"));
    Ok(())
}

fn remove(dir: &Path) -> Result<(), String> {
    for name in FILES {
        match fs::remove_file(dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{name}: {e}")),
            _ => {}
        }
    }
    Ok(())
}

/// Runs the installed `vinny`.
fn vinny(args: &[&str]) -> Result<(), String> {
    let out = Command::new(support().join(VINNY)).args(args).output().map_err(|e| format!("vinny: {e}"))?;
    if out.status.success() { return Ok(()); }
    let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(error.strip_prefix("vinny: ").map(str::to_owned).unwrap_or(error))
}

fn install() -> Result<Screen, String> {
    let resources = env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.join("Resources"))).ok_or("The installer can't find its own files.")?;
    let had = installed();
    place(&resources, &support())?;
    if let Err(e) = vinny(&["patch"]) {
        if !had { let _ = remove(&support()); }
        return Err(e);
    }
    Ok(Screen::Installed)
}

fn uninstall() -> Result<Screen, String> {
    vinny(&["unpatch"])?;
    remove(&support())?;
    Ok(Screen::Uninstalled)
}

/// Starts Discord. `None`: done, the installer can close.
fn open() -> Result<Option<Screen>, String> {
    let running = Command::new("/usr/bin/pgrep").args(["-f", "/discord/phoenix-[0-9.]+/Discord.app/Contents/MacOS/Discord( |$)"]).output().map_err(|e| e.to_string())?;
    if running.status.success() { return Ok(Some(Screen::QuitFirst)); }
    vinny(&[]).map(|()| None)
}

/// Does `action` and says what to show next; `None` closes the installer.
/// `chosen`: the user has already chosen Discord's folder.
pub fn run(action: Action, chosen: bool) -> Option<Screen> {
    let result = match action {
        Action::Install => install().map(Some),
        Action::Uninstall => uninstall().map(Some),
        Action::Open => open(),
        // The window does these itself.
        Action::Folder | Action::Settings => return None,
    };
    result.unwrap_or_else(|e| Some(failed(action, e, chosen)))
}

pub fn open_privacy_settings() {
    let _ = Command::new("/usr/bin/open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles").status();
}

fn failed(action: Action, error: String, chosen: bool) -> Screen {
    let blocked = error.contains("Full Disk Access") || error.contains("Operation not permitted");
    match (blocked, chosen) {
        (true, false) => Screen::ChooseFolder(action),
        (true, true) => Screen::NotAllowed(action),
        (false, _) => Screen::Failed(action, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_placed_replaced_and_removed_and_settings_stay() {
        let dir = env::temp_dir().join(format!("vinny-installer-{}", std::process::id()));
        let (from, to) = (dir.join("from"), dir.join("to"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        fs::write(to.join("storage.json"), "mine").unwrap();
        fs::write(from.join(FILES[0]), "1").unwrap();
        assert!(place(&from, &to).unwrap_err().contains("incomplete"));
        assert!(!installed_in(&to), "half an installer installs nothing");

        fs::write(from.join(VINNY), "1").unwrap();
        fs::write(to.join(VINNY), "old").unwrap();
        fs::write(to.join("source.json"), "{}").unwrap();
        place(&from, &to).unwrap();
        assert!(installed_in(&to) && !to.join("source.json").exists());
        assert_eq!(fs::read(to.join(VINNY)).unwrap(), b"1");

        remove(&to).unwrap();
        remove(&to).unwrap();
        assert!(!installed_in(&to));
        assert_eq!(fs::read(to.join("storage.json")).unwrap(), b"mine");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_blocked_folder_is_explained() {
        let blocked = "cp: Operation not permitted";
        assert_eq!(failed(Action::Uninstall, blocked.into(), false), Screen::ChooseFolder(Action::Uninstall));
        assert_eq!(failed(Action::Uninstall, blocked.into(), true), Screen::NotAllowed(Action::Uninstall));
        assert_eq!(failed(Action::Install, "no room".into(), false), Screen::Failed(Action::Install, "no room".into()));
    }
}
