//! Vinny's updater, like Vencord's.
//!
//! Releases: Vinny asks GitHub for the newest release of [`REPO`] and compares
//! its version with its own. A release carries `vinny-release.json` (version,
//! and each file's size and SHA-256), its ed25519 signature
//! `vinny-release.json.sig`, and the files. Updating downloads the manifest and
//! the signature, refuses anything not signed by [`RELEASE_KEY`], downloads each
//! file and checks its hash, and only then replaces Vinny's files; the new Vinny
//! starts with Discord's next restart. `cargo xtask release` makes such a release.
//!
//! A copy built from source (`cargo xtask install` writes `source.json`) can also
//! be rebuilt from its folder, for development.
//!
//! All of it runs on a thread of its own; the page reads the state and asks for
//! frames while there's news to draw.

use crate::notifications::{self, Update};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Where releases come from.
pub const REPO: &str = "tommfr38/vinny";
/// The public half of the key releases are signed with (`cargo xtask keygen`).
pub const RELEASE_KEY: &str = "d4f09fc5b1cff870dc646c138badf3357afbbe843c4b9ffd0d7c868493f995d0";
/// This Vinny's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Which release files fit this machine.
const PLATFORM: &str = "macos-arm64";
/// The files a release may replace (anything else in a manifest is refused).
const FILES: [&str; 2] = ["libvinny_loader.dylib", "vinny"];

/// A release on GitHub.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// Download links by file name.
    pub assets: Vec<(String, String)>,
}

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
    /// A newer release.
    Available(Release),
    /// Newer commits in the source folder, newest first: (short hash, author, subject).
    NewCommits(Vec<(String, String, String)>),
    /// The step being done.
    Updating(String),
    /// Installed: the new Vinny starts with Discord's next restart.
    Updated(String),
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
/// What the current (or last) job did, for the page's "Expand": (seconds since
/// it started, line). Progress lines that only update a count replace the last one.
static LOG: Mutex<Vec<(f32, String)>> = Mutex::new(Vec::new());
static STARTED: Mutex<Option<std::time::Instant>> = Mutex::new(None);
/// A step with no output for this long is taken as stuck.
const SILENCE: std::time::Duration = std::time::Duration::from_secs(120);

pub fn log_lines() -> Vec<(f32, String)> { LOG.lock().unwrap_or_else(|e| e.into_inner()).clone() }

/// Adds a line to the job's log (and the page redraws).
fn note(line: &str) {
    let line = line.trim();
    if line.is_empty() { return; }
    let t = STARTED.lock().unwrap_or_else(|e| e.into_inner()).map_or(0.0, |s| s.elapsed().as_secs_f32());
    let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
    // "Receiving objects:  45% (9/20)" then "...  50% (10/20)": one line that counts up.
    let key = |l: &str| l.split_once(':').map(|(k, _)| k.to_string());
    if let (Some(last), Some(k)) = (log.last_mut(), key(line)) {
        if key(&last.1).as_ref() == Some(&k) && line.contains('%') { *last = (t, line.to_string()); NEWS.store(true, Ordering::Relaxed); return; }
    }
    log.push((t, line.to_string()));
    let excess = log.len().saturating_sub(400);
    log.drain(..excess);
    NEWS.store(true, Ordering::Relaxed);
}

/// Runs a command, putting each line it prints into the log. Stopped if it stays
/// silent for [`SILENCE`].
fn run_logged(mut cmd: Command) -> Result<String, String> {
    use std::io::Read;
    use std::process::Stdio;
    let name = cmd.get_program().to_string_lossy().rsplit('/').next().unwrap_or("").to_string();
    let mut child = cmd.env_remove("DYLD_INSERT_LIBRARIES").env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("{name}: {e}"))?;
    let last = std::sync::Arc::new(Mutex::new(std::time::Instant::now()));
    let output = std::sync::Arc::new(Mutex::new(String::new()));
    let mut readers = Vec::new();
    for stream in [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)].into_iter().flatten() {
        let (last, output) = (last.clone(), output.clone());
        readers.push(std::thread::spawn(move || {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            let mut pending = String::new();
            while let Ok(n) = stream.read(&mut buf) {
                if n == 0 { break; }
                *last.lock().unwrap_or_else(|e| e.into_inner()) = std::time::Instant::now();
                pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                // git redraws progress with \r; both end a line here.
                while let Some(i) = pending.find(['\n', '\r']) {
                    let line: String = pending.drain(..=i).collect();
                    note(&line);
                    output.lock().unwrap_or_else(|e| e.into_inner()).push_str(&line);
                }
            }
            note(&pending);
        }));
    }
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? { break status; }
        if last.lock().unwrap_or_else(|e| e.into_inner()).elapsed() > SILENCE {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{name} printed nothing for {} minutes and was stopped", SILENCE.as_secs() / 60));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    for r in readers { let _ = r.join(); }
    let out = output.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if status.success() { Ok(out) } else {
        Err(out.lines().rev().find(|l| l.starts_with("error") || l.starts_with("fatal")).unwrap_or(&format!("{name} failed")).trim().to_string())
    }
}
/// The state changed since the page last drew it.
static NEWS: AtomicBool = AtomicBool::new(false);

pub fn state() -> State { STATE.lock().unwrap_or_else(|e| e.into_inner()).clone() }

fn popup(state: &State) -> Option<Update> {
    match state {
        State::Updated(_) => Some(Update::Installed),
        State::Available(_) => Some(Update::Available),
        _ => None,
    }
}

fn set(s: State) {
    crate::log(&format!("updater: {}", match &s {
        State::Idle => "idle".into(),
        State::Checking => "checking".into(),
        State::UpToDate => "up to date".into(),
        State::Available(r) => format!("version {} is out", r.version),
        State::NewCommits(c) => format!("{} new commit(s) in the source folder", c.len()),
        State::Updating(step) => format!("updating: {step}"),
        State::Updated(v) => format!("updated to {v}; it starts with Discord's next restart"),
        State::Failed(e) => format!("failed: {e}"),
    }));
    match &s {
        State::Updating(step) => note(&format!("{step}…")),
        State::UpToDate => note("Up to date."),
        State::Updated(_) => note("Done. Restart Discord to use the new Vinny."),
        State::Failed(e) => note(&format!("Failed: {e}")),
        _ => {}
    }
    let popup = popup(&s);
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = s;
    NEWS.store(true, Ordering::Relaxed);
    if let Some(update) = popup { notifications::update(update); }
}

fn busy() -> bool { matches!(state(), State::Checking | State::Updating(_)) }

/// Whether the page should keep drawing: work is going on, or its result
/// hasn't been drawn yet.
pub fn wants_frames() -> bool { busy() || NEWS.load(Ordering::Relaxed) }

/// The page drew the current state.
pub fn drawn() { if !busy() { NEWS.store(false, Ordering::Relaxed); } }

/// Runs `job` on the updater's thread, unless one is running.
fn spawn(first: State, job: impl FnOnce() + Send + 'static) {
    if busy() { return; }
    LOG.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *STARTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    set(first);
    let _ = std::thread::Builder::new().name("vinny-updater".into()).spawn(job);
}

// ---- Releases ----

/// "1.2.10" > "1.2.9"; a leading "v" is ignored; missing parts are 0.
pub fn newer(candidate: &str, current: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.trim_start_matches('v').split(['.', '-']).map(|p| p.parse().unwrap_or(0)).collect() };
    let (a, b) = (parts(candidate), parts(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y { return x > y; }
    }
    false
}

fn agent() -> ureq::Agent {
    // For each step, not for the whole download: on a slow line that takes minutes.
    let wait = std::time::Duration::from_secs(30);
    ureq::AgentBuilder::new().timeout_connect(wait).timeout_read(wait).timeout_write(wait).user_agent(&format!("Vinny/{VERSION}")).build()
}

/// GitHub's answer for the newest release.
fn parse_release(text: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("GitHub's answer isn't JSON: {e}"))?;
    let version = v["tag_name"].as_str().ok_or("the release has no version tag")?.trim_start_matches('v').to_string();
    let assets = v["assets"].as_array().map(|a| a.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["browser_download_url"].as_str()?.to_string()))).collect()).unwrap_or_default();
    Ok(Release { version, notes: v["body"].as_str().unwrap_or("").trim().to_string(), assets })
}

fn latest_release() -> Result<Release, String> {
    note(&format!("Connecting to GitHub (github.com/{REPO})…"));
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    match agent().get(&url).set("Accept", "application/vnd.github+json").call() {
        Ok(r) => {
            note("Reading the newest release…");
            let r = parse_release(&r.into_string().map_err(|e| e.to_string())?)?;
            note(&format!("Newest release: {} (this is {VERSION})", r.version));
            Ok(r)
        }
        // Private repositories answer "not found" to anyone not signed in.
        Err(ureq::Error::Status(404, _)) => Err(format!("no releases to read at github.com/{REPO} (the repository is private, or has no release yet)")),
        Err(ureq::Error::Status(403, _)) => Err("GitHub is limiting requests; try again in a while".into()),
        Err(ureq::Error::Status(code, _)) => Err(format!("GitHub answered {code}")),
        Err(e) => Err(format!("couldn't reach GitHub: {e}")),
    }
}

fn download(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let r = agent().get(url).call().map_err(|e| format!("download failed: {e}"))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), limit), &mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 { return None; }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// The manifest's files, if `signature` is `key`'s over exactly these bytes and
/// the manifest is for this version and machine: (name, size, sha256).
pub fn verify_manifest(manifest: &[u8], signature: &str, key: &str, version: &str) -> Result<Vec<(String, u64, String)>, String> {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let key: [u8; 32] = unhex(key).and_then(|k| k.try_into().ok()).ok_or("Vinny's release key is broken")?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| "Vinny's release key is broken")?;
    let sig: [u8; 64] = unhex(signature).and_then(|s| s.try_into().ok()).ok_or("the release's signature is malformed")?;
    key.verify(manifest, &Signature::from_bytes(&sig)).map_err(|_| "the release isn't signed by Vinny's key: refused")?;
    let v: serde_json::Value = serde_json::from_slice(manifest).map_err(|_| "the release's manifest isn't JSON")?;
    if v["version"].as_str() != Some(version) { return Err("the manifest is for another version: refused".into()); }
    if v["platform"].as_str() != Some(PLATFORM) { return Err(format!("this release isn't for {PLATFORM}")); }
    let files: Vec<(String, u64, String)> = v["files"].as_array().ok_or("the manifest lists no files")?.iter()
        .map(|f| Some((f["name"].as_str()?.to_string(), f["size"].as_u64()?, f["sha256"].as_str()?.to_string())))
        .collect::<Option<_>>().ok_or("the manifest is malformed")?;
    if files.is_empty() || files.iter().any(|(n, _, _)| !FILES.contains(&n.as_str())) { return Err("the manifest names files Vinny doesn't replace: refused".into()); }
    Ok(files)
}

/// Downloads, checks and installs a release.
fn install_release(release: &Release) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let url = |name: &str| release.assets.iter().find(|(n, _)| n == name).map(|(_, u)| u.clone()).ok_or(format!("the release has no {name}"));
    set(State::Updating("downloading the release's manifest".into()));
    let manifest = download(&url("vinny-release.json")?, 1 << 20)?;
    let signature = String::from_utf8(download(&url("vinny-release.json.sig")?, 4096)?).map_err(|_| "the signature isn't text")?;
    note("Checking the release's signature…");
    let files = verify_manifest(&manifest, &signature, RELEASE_KEY, &release.version)?;
    note("Signed by Vinny's key.");
    let dir = crate::data_dir().ok_or("no data folder")?;
    let staging = dir.join("update");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    for (name, size, sha) in &files {
        set(State::Updating(format!("downloading {name}")));
        let bytes = download(&url(name)?, size + 1)?;
        if bytes.len() as u64 != *size || hex(&Sha256::digest(&bytes)) != *sha { return Err(format!("{name} doesn't match the signed manifest: refused")); }
        note(&format!("{name}: {} KB, matches the signed manifest", bytes.len() / 1024));
        std::fs::write(staging.join(name), bytes).map_err(|e| e.to_string())?;
    }
    set(State::Updating("installing".into()));
    for (name, _, _) in &files {
        use std::os::unix::fs::PermissionsExt;
        let to = dir.join(name);
        let new = staging.join(name);
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("{name}: {e}"))?;
        // Discord has the old library loaded: this replaces the file, and never writes into it.
        std::fs::rename(&new, &to).map_err(|e| format!("{name}: {e}"))?;
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

/// Looks for a newer release. With `then_update`, installs it too.
pub fn check(then_update: bool) {
    spawn(State::Checking, move || match latest_release() {
        Ok(r) if newer(&r.version, VERSION) => {
            // Auto-install goes straight into verification. Don't offer a
            // second install or flash an available card while it is running.
            if then_update { finish_release(&r); } else { set(State::Available(r)); }
        }
        Ok(_) => set(State::UpToDate),
        Err(e) => set(State::Failed(e)),
    });
}

fn finish_release(r: &Release) {
    match install_release(r) {
        Ok(()) => set(State::Updated(r.version.clone())),
        Err(e) => set(State::Failed(e)),
    }
}

/// Installs the release found by [`check`].
pub fn update() {
    let State::Available(r) = state() else { return };
    spawn(State::Updating("starting".into()), move || finish_release(&r));
}

// ---- Built from source (development) ----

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

/// git in the source folder, without Vinny's library (the child has no use for it).
fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("/usr/bin/git").arg("-C").arg(repo).args(args)
        .env_remove("DYLD_INSERT_LIBRARIES").env("GIT_TERMINAL_PROMPT", "0")
        .output().map_err(|e| format!("git: {e}"))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).into_owned()) }
    else { Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim())) }
}

/// A long git command (fetch, pull), its progress going into the log.
fn git_logged(repo: &Path, args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new("/usr/bin/git");
    cmd.arg("-C").arg(repo).args(args);
    run_logged(cmd).map(|_| ())
}

/// `git log` lines "hash\x1fauthor\x1fsubject" → entries.
fn parse_log(text: &str) -> Vec<(String, String, String)> {
    text.lines().filter_map(|l| {
        let mut p = l.splitn(3, '\u{1f}');
        Some((p.next()?.to_string(), p.next()?.to_string(), p.next()?.to_string()))
    }).collect()
}

/// Commits in the source folder newer than this build (after a fetch).
pub fn check_source() {
    spawn(State::Checking, || {
        let Some(src) = source() else { return set(State::Failed("this Vinny wasn't built from source".into())) };
        note(&format!("Source folder: {}", src.repo.display()));
        let upstream = git(&src.repo, &["rev-parse", "--abbrev-ref", "@{u}"]).ok();
        if let Some(u) = &upstream {
            note(&format!("Connecting to {}…", u.trim()));
            if let Err(e) = git_logged(&src.repo, &["fetch", "--progress"]) { return set(State::Failed(e)); }
        }
        note("Reading commits…");
        let upstream = upstream.is_some();
        let range = format!("{}..{}", src.commit, if upstream { "@{u}" } else { "HEAD" });
        match git(&src.repo, &["log", "--format=%h%x1f%an%x1f%s", &range]) {
            Ok(log) if log.trim().is_empty() => set(State::UpToDate),
            Ok(log) => set(State::NewCommits(parse_log(&log))),
            Err(e) => set(State::Failed(e)),
        }
    });
}

/// Pulls (with a remote) and runs `cargo xtask install` in the source folder.
pub fn rebuild_from_source() {
    let Some(src) = source() else { return };
    spawn(State::Updating("starting".into()), move || {
        if git(&src.repo, &["rev-parse", "--abbrev-ref", "@{u}"]).is_ok() {
            set(State::Updating("pulling the new commits".into()));
            if let Err(e) = git_logged(&src.repo, &["pull", "--ff-only", "--progress"]) { return set(State::Failed(e)); }
        }
        set(State::Updating("building Vinny (this takes a minute or two)".into()));
        let cargo = ["/opt/homebrew/opt/rustup/bin/cargo", "/usr/local/opt/rustup/bin/cargo"].into_iter().map(PathBuf::from).find(|p| p.exists())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo/bin/cargo")).filter(|p| p.exists()));
        let Some(cargo) = cargo else { return set(State::Failed("cargo isn't installed (rustup)".into())) };
        let mut cmd = Command::new(cargo);
        cmd.args(["xtask", "install"]).current_dir(&src.repo).env_remove("VINNY");
        match run_logged(cmd) {
            Ok(_) => set(State::Updated("the source folder's".into())),
            Err(e) => set(State::Failed(e)),
        }
    });
}

// ---- Options ----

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

/// Whether to install a new release without being asked. On a Discord this Vinny doesn't know
/// there is no Updater page to ask on.
fn installs_itself(o: Options, known_discord: bool) -> bool { o.auto || (o.notify && !known_discord) }

/// At Discord's start, once Vinny knows which Discord this is: check (and maybe update) as the switches say.
pub fn on_start(known_discord: bool) {
    // One-launch preview for checking the in-app overlay without a release.
    if std::env::var_os("VINNY_PREVIEW_UPDATE").as_deref() == Some(std::ffi::OsStr::new("1")) {
        notifications::update(Update::Available);
    }
    let o = options();
    if !known_discord {
        let body = "This Vinny doesn't know this Discord version yet, so most of it stays off until Vinny updates.";
        notifications::plugin("Discord has changed".into(), Some(body.into()), Some(std::time::Duration::from_secs(15)));
    }
    if o.notify || o.auto { check(installs_itself(o, known_discord)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn only_a_finished_install_offers_restart() {
        let release = Release { version: "0.3.0".into(), notes: String::new(), assets: vec![] };
        assert_eq!(popup(&State::Available(release)), Some(Update::Available));
        for state in [State::Idle, State::Checking, State::UpToDate, State::NewCommits(vec![]),
                      State::Updating("installing".into()), State::Failed("invalid signature".into())] {
            assert_eq!(popup(&state), None);
        }
        assert_eq!(popup(&State::Updated("0.3.0".into())), Some(Update::Installed));
        assert_eq!(popup(&State::Updated("the source folder's".into())), Some(Update::Installed));
    }

    #[test]
    fn an_unknown_discord_gets_the_new_vinny_unless_checks_are_off() {
        let o = |notify, auto| Options { notify, auto };
        assert!(!installs_itself(o(true, false), true));
        assert!(installs_itself(o(true, false), false));
        assert!(installs_itself(o(false, true), true));
        assert!(!installs_itself(o(false, false), false), "both off: Vinny never contacts GitHub");
    }

    #[test]
    fn compares_versions() {
        assert!(newer("0.3.0", "0.2.0"));
        assert!(newer("v1.2.10", "1.2.9"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.1.9", "0.2.0"));
    }

    #[test]
    fn reads_githubs_release() {
        let r = parse_release(r#"{"tag_name":"v0.3.0","body":"New stuff","assets":[{"name":"vinny","browser_download_url":"https://x/vinny"}]}"#).unwrap();
        assert_eq!(r, Release { version: "0.3.0".into(), notes: "New stuff".into(), assets: vec![("vinny".into(), "https://x/vinny".into())] });
    }

    fn signed(manifest: &str) -> (String, String) {
        let key = SigningKey::from_bytes(&[7; 32]);
        (hex(&key.sign(manifest.as_bytes()).to_bytes()), hex(key.verifying_key().as_bytes()))
    }

    const MANIFEST: &str = r#"{"version":"0.3.0","platform":"macos-arm64","files":[{"name":"vinny","size":3,"sha256":"ab"}]}"#;

    #[test]
    fn takes_only_what_the_key_signed() {
        let (sig, key) = signed(MANIFEST);
        assert_eq!(verify_manifest(MANIFEST.as_bytes(), &sig, &key, "0.3.0").unwrap(), vec![("vinny".into(), 3, "ab".into())]);
        let tampered = MANIFEST.replace("\"size\":3", "\"size\":4");
        assert!(verify_manifest(tampered.as_bytes(), &sig, &key, "0.3.0").is_err(), "changed after signing");
        let (_, other_key) = { let k = SigningKey::from_bytes(&[8; 32]); (0, hex(k.verifying_key().as_bytes())) };
        assert!(verify_manifest(MANIFEST.as_bytes(), &sig, &other_key, "0.3.0").is_err(), "someone else's key");
        assert!(verify_manifest(MANIFEST.as_bytes(), &sig, &key, "0.4.0").is_err(), "an old manifest replayed for a newer version");
    }

    #[test]
    fn refuses_files_it_shouldnt_replace() {
        let m = MANIFEST.replace("\"name\":\"vinny\"", "\"name\":\"../../.zshrc\"");
        let (sig, key) = signed(&m);
        assert!(verify_manifest(m.as_bytes(), &sig, &key, "0.3.0").is_err());
    }

    #[test]
    fn the_release_key_is_well_formed() {
        assert_eq!(unhex(RELEASE_KEY).map(|k| k.len()), Some(32));
    }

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
    }
}

/// `cargo xtask release --dry-run`, then `cargo test -p vinny-loader -- --ignored`:
/// the loader accepts what the release step signed, with the key built into it.
#[cfg(test)]
#[test]
#[ignore]
fn accepts_the_built_release() {
    use sha2::{Digest, Sha256};
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist").join(format!("v{VERSION}"));
    let manifest = std::fs::read(dist.join("vinny-release.json")).expect("run `cargo xtask release --dry-run` first");
    let sig = std::fs::read_to_string(dist.join("vinny-release.json.sig")).unwrap();
    let files = verify_manifest(&manifest, &sig, RELEASE_KEY, VERSION).unwrap();
    for (name, size, sha) in files {
        let bytes = std::fs::read(dist.join(&name)).unwrap();
        assert_eq!((bytes.len() as u64, hex(&Sha256::digest(&bytes))), (size, sha), "{name}");
    }
}
