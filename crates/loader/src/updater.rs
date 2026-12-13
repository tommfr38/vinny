//! Vinny's updater, like Vencord's for a copy built from source.
//!
//! `cargo xtask install` writes `source.json`: the folder Vinny was built from
//! and its commit. Checking compares that commit with the folder's (after a
//! `git fetch` when the folder has a remote to update from); updating pulls
//! (with a remote) and runs `cargo xtask install` there, and the new Vinny
//! starts with Discord's next restart. All of it runs on a thread of its own;
//! the page reads the state and asks for frames while there's news to draw.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// What Vinny was built from (written by `cargo xtask install`).
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub repo: PathBuf,
    pub commit: String,
    /// The folder had changes that weren't committed when it was built.
    pub local_changes: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Not checked yet.
    Idle,
    Checking,
    UpToDate,
    /// Newer commits, newest first: (short hash, author, subject).
    Behind(Vec<(String, String, String)>),
    /// The step being done.
    Updating(&'static str),
    /// Installed: the new Vinny starts with Discord's next restart.
    Updated,
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
/// The state changed since the page last drew it.
static NEWS: AtomicBool = AtomicBool::new(false);

pub fn state() -> State { STATE.lock().unwrap_or_else(|e| e.into_inner()).clone() }

fn set(s: State) {
    crate::log(&format!("updater: {}", match &s {
        State::Behind(c) => format!("{} new commit(s)", c.len()),
        State::Failed(e) => format!("failed: {e}"),
        State::Idle => "idle".into(),
        State::Checking => "checking".into(),
        State::UpToDate => "up to date".into(),
        State::Updating(step) => format!("updating: {step}"),
        State::Updated => "updated; the new Vinny starts with Discord's next restart".into(),
    }));
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = s;
    NEWS.store(true, Ordering::Relaxed);
}

fn busy() -> bool { matches!(state(), State::Checking | State::Updating(_)) }

/// Whether the page should keep drawing: work is going on, or its result
/// hasn't been drawn yet.
pub fn wants_frames() -> bool { busy() || NEWS.load(Ordering::Relaxed) }

/// The page drew the current state.
pub fn drawn() { if !busy() { NEWS.store(false, Ordering::Relaxed); } }

pub fn source() -> Option<Source> {
    let text = std::fs::read_to_string(crate::data_dir()?.join("source.json")).ok()?;
    parse_source(&text)
}

fn parse_source(text: &str) -> Option<Source> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    Some(Source {
        repo: PathBuf::from(v["repo"].as_str()?),
        commit: v["commit"].as_str()?.to_string(),
        local_changes: v["local_changes"].as_bool().unwrap_or(false),
    })
}

/// The two switches, kept in `updater.json`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options { pub notify: bool, pub auto: bool }

fn options_path() -> Option<PathBuf> { Some(crate::data_dir()?.join("updater.json")) }

pub fn options() -> Options {
    let v: serde_json::Value = options_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    Options { notify: v["notify"].as_bool().unwrap_or(true), auto: v["auto"].as_bool().unwrap_or(false) }
}

pub fn set_options(o: Options) {
    let Some(p) = options_path() else { return };
    let text = serde_json::json!({ "notify": o.notify, "auto": o.auto }).to_string();
    if let Err(e) = std::fs::write(&p, text) { crate::log(&format!("updater: couldn't save its options: {e}")); }
}

/// git in the source folder, without Vinny's library (the child has no use for it).
fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("/usr/bin/git").arg("-C").arg(repo).args(args)
        .env_remove("DYLD_INSERT_LIBRARIES")
        .output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) }
    else { Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim())) }
}

/// Whether the source folder follows a branch somewhere else.
fn has_upstream(repo: &Path) -> bool { git(repo, &["rev-parse", "--abbrev-ref", "@{u}"]).is_ok() }

/// `git log` lines "hash\x1fauthor\x1fsubject" → entries.
fn parse_log(text: &str) -> Vec<(String, String, String)> {
    text.lines().filter_map(|l| {
        let mut p = l.splitn(3, '\u{1f}');
        Some((p.next()?.to_string(), p.next()?.to_string(), p.next()?.to_string()))
    }).collect()
}

fn find_new(src: &Source) -> Result<Vec<(String, String, String)>, String> {
    let upstream = has_upstream(&src.repo);
    if upstream { git(&src.repo, &["fetch", "--quiet"])?; }
    let target = if upstream { "@{u}" } else { "HEAD" };
    let range = format!("{}..{target}", src.commit);
    Ok(parse_log(&git(&src.repo, &["log", "--format=%h%x1f%an%x1f%s", &range])?))
}

/// Looks for newer commits, on a thread of its own. With `then_update`, installs them too.
pub fn check(then_update: bool) {
    if busy() { return; }
    set(State::Checking);
    let _ = std::thread::Builder::new().name("vinny-updater".into()).spawn(move || {
        let Some(src) = source() else { return set(State::Failed("Vinny doesn't know where it was built from: install it with `cargo xtask install` once".into())) };
        match find_new(&src) {
            Ok(new) if new.is_empty() => set(State::UpToDate),
            Ok(new) if then_update => { set(State::Behind(new)); run_update(&src) }
            Ok(new) => set(State::Behind(new)),
            Err(e) => set(State::Failed(e)),
        }
    });
}

/// Pulls (with a remote) and installs, on a thread of its own.
pub fn update() {
    if busy() { return; }
    let Some(src) = source() else { return set(State::Failed("Vinny doesn't know where it was built from".into())) };
    set(State::Updating("starting"));
    let _ = std::thread::Builder::new().name("vinny-updater".into()).spawn(move || run_update(&src));
}

fn run_update(src: &Source) {
    if has_upstream(&src.repo) {
        set(State::Updating("pulling the new commits"));
        if let Err(e) = git(&src.repo, &["pull", "--ff-only", "--quiet"]) { return set(State::Failed(e)); }
    }
    set(State::Updating("building Vinny (this takes a minute or two)"));
    let cargo = ["/opt/homebrew/opt/rustup/bin/cargo", "/usr/local/opt/rustup/bin/cargo"].into_iter().map(PathBuf::from).find(|p| p.exists())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo/bin/cargo")).filter(|p| p.exists()));
    let Some(cargo) = cargo else { return set(State::Failed("cargo isn't installed (rustup)".into())) };
    let out = Command::new(cargo).args(["xtask", "install"]).current_dir(&src.repo)
        .env_remove("DYLD_INSERT_LIBRARIES").env_remove("VINNY")
        .output();
    match out {
        Ok(o) if o.status.success() => set(State::Updated),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            let line = err.lines().rev().find(|l| l.starts_with("error")).unwrap_or("the build failed").to_string();
            set(State::Failed(line))
        }
        Err(e) => set(State::Failed(format!("cargo: {e}"))),
    }
}

/// At Discord's start: check (and maybe update) as the switches say.
pub fn on_start() {
    let o = options();
    if o.notify || o.auto { check(o.auto); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_install_writes() {
        let s = parse_source(r#"{"repo":"/src/vinny","commit":"abc123","local_changes":true}"#).unwrap();
        assert_eq!(s, Source { repo: "/src/vinny".into(), commit: "abc123".into(), local_changes: true });
        assert!(parse_source(r#"{"repo":"/src/vinny"}"#).is_none(), "no commit: unknown");
    }

    #[test]
    fn reads_git_log() {
        let log = "1d5d67f\u{1f}Tomm\u{1f}Plugins page: tiles\n9e4d07a\u{1f}Tomm\u{1f}Settings pages: a | b\n";
        assert_eq!(parse_log(log), vec![
            ("1d5d67f".into(), "Tomm".into(), "Plugins page: tiles".into()),
            ("9e4d07a".into(), "Tomm".into(), "Settings pages: a | b".into()),
        ]);
        assert!(parse_log("").is_empty());
    }
}
