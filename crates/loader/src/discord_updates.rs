//! Keeps Vinny in Discord's own Phoenix when Discord updates itself: an update is a new
//! `phoenix-<version>` folder, which `vinny patch` must patch before it starts.
//! This runs inside Discord because macOS lets only Discord into its folder.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The Phoenix apps in Discord's folder that Vinny isn't in.
fn unpatched(discord: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(discord).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("phoenix-")))
        .map(|e| e.path().join("Discord.app/Contents"))
        .filter(|c| c.join("Info.plist").exists() && !c.join("Resources").join(crate::PATCHED).exists())
        .collect()
}

/// Starts watching, if this Discord is one that Vinny was put in.
pub fn watch() {
    let Some(contents) = std::env::current_exe().ok().and_then(|e| e.ancestors().nth(2).map(PathBuf::from)) else { return };
    let marker = contents.join("Resources").join(crate::PATCHED);
    let (Some(discord), Some(vinny)) = (contents.ancestors().nth(3).map(PathBuf::from), crate::data_dir().map(|d| d.join("vinny"))) else { return };
    if !marker.exists() { return; }
    let _ = std::thread::Builder::new().name("vinny-updates".into()).spawn(move || {
        let mut tried = HashSet::new();
        loop {
            std::thread::sleep(Duration::from_secs(5));
            // `vinny unpatch` took Vinny out while this Discord is open: leave everything alone.
            if !marker.exists() { return; }
            for app in unpatched(&discord) {
                if !tried.insert(app) { continue; }
                crate::log("Discord downloaded an update: putting Vinny in it");
                match Command::new(&vinny).args(["patch", "--wait"]).env_remove("DYLD_INSERT_LIBRARIES").output() {
                    Ok(o) if o.status.success() => crate::log("Vinny is in Discord's update"),
                    Ok(o) => crate::log(&format!("Discord's update has no Vinny: {}", String::from_utf8_lossy(&o.stderr).trim())),
                    Err(e) => crate::log(&format!("Discord's update has no Vinny: {e}")),
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_a_phoenix_without_vinny_is_found() {
        let dir = std::env::temp_dir().join(format!("vinny-updates-{}", std::process::id()));
        for (name, patched) in [("phoenix-2.0.1", true), ("phoenix-2.0.2", false), ("app-0.0.429", false)] {
            let contents = dir.join(name).join("Discord.app/Contents");
            fs::create_dir_all(contents.join("Resources")).unwrap();
            fs::write(contents.join("Info.plist"), "").unwrap();
            if patched { fs::write(contents.join("Resources").join(crate::PATCHED), "").unwrap(); }
        }
        fs::create_dir_all(dir.join("phoenix-2.0.3")).unwrap();
        assert_eq!(unpatched(&dir), [dir.join("phoenix-2.0.2/Discord.app/Contents")]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
