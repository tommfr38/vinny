//! `vinny patch`: loads Vinny into Discord's own Phoenix, `vinny unpatch` takes it out.
//!
//! Discord's launcher (/Applications/Discord.app) starts Phoenix by exec, so variables in
//! Phoenix's Info.plist never apply. Vinny's library is named in the executable itself
//! instead, as a weak one: without the file, Discord starts as if nothing was there.
//! That breaks Discord's signature, so the app is signed again without the hardened runtime
//! (which would refuse the library). Discord's untouched build is kept in `reference/`
//! first, and `unpatch` puts that one back.
//!
//! Discord's updates arrive as a new `phoenix-<version>` folder. Vinny's loader watches for
//! those from inside Discord and has this patch them (`discord_updates.rs`): macOS keeps
//! programs of their own, such as a LaunchAgent, out of Discord's folder.
use crate::{home, keep, kept, run, signing_identity, support, LOADER_NAME};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use std::{fs, thread};

const DISCORD_ID: &str = "com.hnc.Discord";
/// Apps signed by Discord, Inc. with Apple's Developer ID.
const BY_DISCORD: &str = r#"-R=anchor apple generic and certificate leaf[subject.OU] = "53Q6R32WPB""#;
/// How long a new build may take to be written completely: 24 looks, 5 s apart.
const LOOKS: u32 = 24;

pub fn discord_dir() -> PathBuf { home().join("Library/Application Support/discord") }

/// The file that says an app is patched, and with what. The loader looks for it too.
fn marker(app: &Path) -> PathBuf { app.join("Contents/Resources").join(vinny_loader::PATCHED) }
pub fn patched(app: &Path) -> bool { marker(app).exists() }

/// Whether `app` is complete and exactly as Discord signed it.
fn untouched(app: &Path) -> Result<(), String> {
    run(Command::new("/usr/bin/codesign").args(["--verify", "--deep", "--strict", BY_DISCORD]).arg(app))
}

/// Names `library` in the arm64 executable `file` as one to load, if it is there.
fn add_library(file: &mut (impl Read + Write + Seek), library: &str) -> Result<(), String> {
    const HEADER: usize = 32;
    const LC_SEGMENT_64: u32 = 0x19;
    const LC_LOAD_WEAK_DYLIB: u32 = 0x8000_0018;
    let io = |e: std::io::Error| format!("Discord's executable: {e}");
    let word = |b: &[u8], at: usize| b.get(at..at + 4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).ok_or("Discord's executable ends too early");

    let mut head = vec![0; HEADER];
    file.seek(SeekFrom::Start(0)).map_err(io)?;
    file.read_exact(&mut head).map_err(io)?;
    if word(&head, 0)? != 0xfeed_facf || word(&head, 4)? != 0x0100_000c { return Err("Discord's executable isn't a plain arm64 one".into()); }
    let (count, size) = (word(&head, 16)?, word(&head, 20)? as usize);
    let mut commands = vec![0; size];
    file.read_exact(&mut commands).map_err(io)?;

    // The new command goes between the last one and the first section's contents.
    let (mut at, mut first) = (0, usize::MAX);
    for _ in 0..count {
        let len = word(&commands, at + 4)? as usize;
        if len < 8 || at + len > size { return Err("Discord's executable has a broken load command".into()); }
        if word(&commands, at)? == LC_SEGMENT_64 {
            for s in 0..word(&commands, at + 64)? as usize {
                let offset = word(&commands, at + 72 + s * 80 + 48)? as usize;
                if offset > 0 { first = first.min(offset); }
            }
        }
        at += len;
    }
    let len = (24 + library.len() + 1).next_multiple_of(8);
    if first == usize::MAX || HEADER + size + len > first { return Err("Discord's executable has no room for Vinny's library".into()); }

    let mut command: Vec<u8> = [LC_LOAD_WEAK_DYLIB, len as u32, 24, 2, 0x10000, 0x10000].into_iter().flat_map(u32::to_le_bytes).collect();
    command.extend(library.as_bytes());
    command.resize(len, 0);
    file.seek(SeekFrom::Start((HEADER + size) as u64)).map_err(io)?;
    file.write_all(&command).map_err(io)?;
    file.seek(SeekFrom::Start(16)).map_err(io)?;
    file.write_all(&[(count + 1).to_le_bytes(), ((size + len) as u32).to_le_bytes()].concat()).map_err(io)
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let _ = fs::remove_dir_all(to);
    run(Command::new("/bin/cp").arg("-cR").arg(from).arg(to))
}

/// Puts `new` in `app`'s place. A Discord that is running from there keeps its open files.
fn swap(new: &Path, app: &Path) -> Result<(), String> {
    let old = app.with_file_name("Discord.app.vinny-old");
    let _ = fs::remove_dir_all(&old);
    fs::rename(app, &old).map_err(|e| format!("{}: {e}", app.display()))?;
    if let Err(e) = fs::rename(new, app) {
        let _ = fs::rename(&old, app);
        return Err(format!("{}: {e}", new.display()));
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

/// Patches Discord's Phoenix at `app`. False: it already was.
pub fn patch(app: &Path) -> Result<bool, String> {
    if patched(app) { return Ok(false); }
    untouched(app).map_err(|e| format!("this Phoenix isn't as Discord made it, so Vinny leaves it alone ({e})"))?;
    keep(app)?;
    let original = kept(app)?;
    untouched(&original).map_err(|e| format!("the kept copy of Discord isn't usable, so nothing was changed ({e})"))?;

    let library = support().join(LOADER_NAME);
    if !library.exists() { return Err(format!("Vinny's library is missing: {}", library.display())); }
    let library = library.to_str().ok_or("your home folder's name isn't readable text")?;
    let new = app.with_file_name("Discord.app.vinny-new");
    copy(app, &new)?;
    let made = (|| {
        run(Command::new("/usr/bin/xattr").arg("-cr").arg(&new))?;
        let exe = new.join("Contents/MacOS").join(crate::executable(&new));
        let mut file = fs::OpenOptions::new().read(true).write(true).open(&exe).map_err(|e| format!("{}: {e}", exe.display()))?;
        add_library(&mut file, library)?;
        drop(file);
        fs::write(marker(&new), env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?;
        // A stable identity keeps the sign-in and macOS's permissions across Discord's updates.
        let identity = signing_identity().unwrap_or_else(|| "-".into());
        run(Command::new("/usr/bin/codesign").args(["--force", "--identifier", DISCORD_ID, "--sign", &identity]).arg(&new))?;
        run(Command::new("/usr/bin/codesign").arg("--verify").arg(&new))?;
        swap(&new, app)
    })();
    if made.is_err() { let _ = fs::remove_dir_all(&new); }
    made.map(|()| true)
}

/// Puts Discord's own build back. False: it wasn't patched.
fn unpatch(app: &Path) -> Result<bool, String> {
    if !patched(app) { return Ok(false); }
    let original = kept(app)?;
    let new = app.with_file_name("Discord.app.vinny-new");
    copy(&original, &new)?;
    if let Err(e) = untouched(&new).and_then(|()| swap(&new, app)) {
        let _ = fs::remove_dir_all(&new);
        return Err(format!("{e}. Discord's Phoenix is still patched; reinstalling Discord gives you its own again"));
    }
    Ok(true)
}

/// A new build may still be being written when the loader sees its folder.
fn patch_when_complete(app: &Path) -> Result<bool, String> {
    let mut result = patch(app);
    for _ in 1..LOOKS {
        if result.is_ok() { break; }
        thread::sleep(Duration::from_secs(5));
        result = patch(app);
    }
    result
}

pub fn run_command(args: &[String]) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["patch"] => {
            let app = crate::discord_phoenix(&discord_dir())?;
            println!("{}", if patch(&app)? { "Vinny is in Discord's own Phoenix. Restart Discord if it is open." } else { "Vinny already is in Discord's own Phoenix." });
            Ok(())
        }
        // The loader's, for an update Discord is downloading.
        ["patch", "--wait"] => patch_when_complete(&crate::discord_phoenix(&discord_dir())?).map(|_| ()),
        ["unpatch"] => {
            let mut any = false;
            // Without Discord's folder there is nothing to put back.
            let gone = discord_dir().try_exists().is_ok_and(|there| !there);
            for app in if gone { Vec::new() } else { crate::discord_phoenixes(&discord_dir())? } { any |= unpatch(&app)?; }
            println!("{}", if any { "Discord's own Phoenix is back. Restart Discord if it is open." } else { "Vinny isn't in Discord's Phoenix." });
            Ok(())
        }
        _ => Err("usage: vinny patch | vinny unpatch".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A tiny arm64 executable: one segment with one section, whose contents start at `first`.
    fn executable(first: u32) -> Vec<u8> {
        let mut b: Vec<u8> = [0xfeed_facfu32, 0x0100_000c, 0, 2, 1, 152, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
        let mut segment = vec![0u8; 152];
        for (at, v) in [(0, 0x19u32), (4, 152), (64, 1), (72 + 48, first)] { segment[at..at + 4].copy_from_slice(&v.to_le_bytes()); }
        b.extend(segment);
        b.resize(first as usize, 0);
        b.extend(b"code");
        b
    }

    #[test]
    fn the_library_is_named_and_the_code_stays() {
        let before = executable(400);
        let mut file = Cursor::new(before.clone());
        add_library(&mut file, "/v/lib.dylib").unwrap();
        let after = file.into_inner();
        assert_eq!(after.len(), before.len());
        assert_eq!(after[400..], before[400..]);
        assert_eq!(after[32..184], before[32..184], "the other commands stay");
        assert_eq!(after[16..24], [2u32.to_le_bytes(), (152 + 40u32).to_le_bytes()].concat());
        assert_eq!(after[184..188], 0x8000_0018u32.to_le_bytes(), "weak");
        assert_eq!(&after[184 + 24..184 + 37], b"/v/lib.dylib\0");
    }

    #[test]
    fn an_executable_without_room_or_of_another_kind_is_left_alone() {
        for before in [executable(200), { let mut b = executable(400); b[4] = 7; b }, vec![0; 10]] {
            let mut file = Cursor::new(before.clone());
            assert!(add_library(&mut file, "/v/lib.dylib").is_err());
            assert_eq!(file.into_inner(), before);
        }
    }

    #[test]
    fn an_app_discord_didnt_sign_is_not_patched() {
        let app = std::env::temp_dir().join(format!("vinny-official-{}", std::process::id())).join("Discord.app");
        fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        fs::write(app.join("Contents/Info.plist"), "").unwrap();
        assert!(patch(&app).unwrap_err().contains("leaves it alone"));
        assert!(!patched(&app));
        assert_eq!(unpatch(&app), Ok(false));
        fs::remove_dir_all(app.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_failed_swap_puts_the_old_app_back() {
        let dir = std::env::temp_dir().join(format!("vinny-swap-{}", std::process::id()));
        let app = dir.join("Discord.app");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("old"), "").unwrap();
        assert!(swap(&dir.join("missing"), &app).is_err());
        assert!(app.join("old").exists());
        let new = dir.join("new");
        fs::create_dir_all(&new).unwrap();
        swap(&new, &app).unwrap();
        assert!(!app.join("old").exists() && !dir.join("Discord.app.vinny-old").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
