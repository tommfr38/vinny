//! Patch Helper: finds Vinny's places in a Discord build it doesn't know yet.
//!
//! Three tools, like Vencord's Find / Match / Replacement:
//! - Find: which functions use a piece of text (text survives updates).
//! - Match: where a function of a known build is in this one, and how sure.
//! - Check All: Match for every place in a known build's table.
//!
//! Matching needs a known build's executable on disk (the "reference"): another
//! Discord install whose table Vinny has. The running one is read from disk too.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use vinny_hook::macho::MachO;

/// How sure a match is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sure {
    /// Same function, same fields: safe to use.
    Green,
    /// Same function, changed inside: check the fields it uses first.
    Yellow,
    /// Not found, several candidates, or too unlike to trust.
    Red,
}

/// Below this, a "match" is a different function (the 8% button match was one).
const LIKE_ENOUGH: f32 = 0.6;

#[derive(Clone, Debug)]
pub struct Row {
    pub name: String,
    pub old: u64,
    pub new: Option<u64>,
    pub sure: Sure,
    pub note: String,
}

#[derive(Clone, Debug)]
pub enum State {
    Idle,
    Working(String),
    Found { text: String, functions: Vec<u64>, occurrences: usize },
    Matched(Row),
    Checked { reference: String, rows: Vec<Row>, by_hand: Vec<(&'static str, String)> },
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
static NEWS: AtomicBool = AtomicBool::new(false);

pub fn state() -> State { STATE.lock().unwrap_or_else(|e| e.into_inner()).clone() }
pub fn wants_frames() -> bool { NEWS.load(Ordering::Relaxed) || matches!(state(), State::Working(_)) }
pub fn drawn() { NEWS.store(false, Ordering::Relaxed); }

fn set(s: State) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = s;
    NEWS.store(true, Ordering::Relaxed);
}

fn spawn(first: &str, job: impl FnOnce() -> Result<State, String> + Send + 'static) {
    if matches!(state(), State::Working(_)) { return; }
    set(State::Working(first.into()));
    std::thread::spawn(move || {
        let s = job().unwrap_or_else(State::Failed);
        if let State::Failed(e) = &s { crate::log(&format!("patch helper: {e}")); }
        set(s);
    });
}

fn step(s: &str) { set(State::Working(s.into())); }

/// The running Discord's executable.
fn running() -> Result<PathBuf, String> { std::env::current_exe().map_err(|e| e.to_string()) }

/// Other Discord executables on this Mac, newest Phoenix first.
fn installed() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return vec![] };
    let mut out = Vec::new();
    if let Ok(dir) = std::fs::read_dir(home.join("Library/Application Support/discord")) {
        let mut v: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("phoenix-"))).collect();
        v.sort();
        v.reverse();
        out.extend(v.into_iter().map(|p| p.join("Discord.app/Contents/MacOS/Discord")));
    }
    for app in ["Applications/Discord Development.app/Contents/MacOS/Discord Development", "Applications/Discord Canary.app/Contents/MacOS/Discord Canary"] {
        out.push(home.join(app));
    }
    out.push("/Applications/Discord Development.app/Contents/MacOS/Discord Development".into());
    out.into_iter().filter(|p| p.is_file()).collect()
}

/// The section hash of `m` against each table: the table that fits it.
fn table_of(m: &MachO) -> Option<&'static crate::builds::Build> {
    crate::builds::all().iter().find(|b| crate::settings_menu::section_hash(m, b.menu.check) == Some(b.menu.check.2))
}

/// A known build that isn't the running one, for Match and Check All.
fn reference(now: &MachO) -> Result<(PathBuf, Vec<u8>, &'static crate::builds::Build), String> {
    let mine = table_of(now).map(|b| b.name);
    for path in installed() {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(m) = MachO::parse(&bytes) else { continue };
        if let Some(b) = table_of(&m) && Some(b.name) != mine { drop(m); return Ok((path, bytes, b)); }
    }
    Err("no other Discord build Vinny knows is installed, so there's nothing to match against".into())
}

/// Both builds and the matcher's work, kept after the first run: matching
/// takes about a minute, then every Match and Check All is instant.
struct Work {
    new: Vec<u8>,
    old: Vec<u8>,
    reference: (PathBuf, &'static crate::builds::Build),
    index: std::collections::HashMap<(u64, u64), Vec<u64>>,
    map: std::collections::HashMap<u64, u64>,
}

static WORK: Mutex<Option<std::sync::Arc<Work>>> = Mutex::new(None);

static LAST_USE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
const KEEP: std::time::Duration = std::time::Duration::from_secs(300);

fn work() -> Result<std::sync::Arc<Work>, String> {
    *LAST_USE.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    if let Some(w) = WORK.lock().unwrap_or_else(|e| e.into_inner()).clone() { return Ok(w); }
    step("Reading both Discord builds");
    let new_bytes = std::fs::read(running()?).map_err(|e| e.to_string())?;
    let (index, map, old_bytes, reference) = {
        let new = MachO::parse(&new_bytes)?;
        let (path, old_bytes, table) = reference(&new)?;
        let old = MachO::parse(&old_bytes)?;
        step("Matching every function of both builds. This takes about a minute, once");
        let index = vinny_hook::rematch::index(&new);
        let map = vinny_hook::rematch::propagate(&old, &new, &index, 12);
        drop(old);
        (index, map, old_bytes, (path, table))
    };
    let w = std::sync::Arc::new(Work { new: new_bytes, old: old_bytes, reference, index, map });
    *WORK.lock().unwrap_or_else(|e| e.into_inner()) = Some(w.clone());
    // Both programs are several hundred MB: let them go when unused for a while.
    std::thread::spawn(|| loop {
        std::thread::sleep(KEEP);
        let mut slot = WORK.lock().unwrap_or_else(|e| e.into_inner());
        if LAST_USE.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() >= KEEP) || slot.is_none() {
            *slot = None;
            return;
        }
    });
    Ok(w)
}

fn hex(s: &str) -> Option<u64> { u64::from_str_radix(s.trim().trim_start_matches('+').trim_start_matches("0x"), 16).ok() }

/// Find: the functions that use `text`.
pub fn find(text: String) {
    if text.trim().is_empty() { return set(State::Failed("type some text to find first".into())); }
    spawn("Reading Discord", move || {
        let bytes = std::fs::read(running()?).map_err(|e| e.to_string())?;
        let m = MachO::parse(&bytes)?;
        step("Indexing Discord's code");
        let refs = vinny_hook::locate::Refs::build(&m);
        let occurrences = vinny_hook::locate::find_bytes(&m, text.as_bytes()).len();
        let functions = refs.functions_using(&m, text.as_bytes()).into_iter().map(|f| f - m.text_base).collect();
        Ok(State::Found { text, functions, occurrences })
    });
}

/// How sure the match of `f` (old) to `g` (new) is.
fn judge(old: &MachO, f: u64, new: &MachO, g: u64) -> (Sure, String) {
    let (a, b, like) = vinny_hook::rematch::likeness(old, f, new, g);
    let raw = |m: &MachO, at: u64, len: u64| {
        let t = m.section("__TEXT", "__text").unwrap();
        let o = (t.offset + at - t.addr) as usize;
        m.data.get(o..o + len as usize).map(vinny_hook::rematch::exact_shape)
    };
    let same = a == b && raw(old, f, a).is_some() && raw(old, f, a) == raw(new, g, b);
    let pct = (like * 100.0).round();
    if like < LIKE_ENOUGH { return (Sure::Red, format!("only {pct}% alike: probably another function")); }
    if like >= 0.999 && same { return (Sure::Green, "100% alike, fields the same".into()); }
    (Sure::Yellow, format!("{pct}% alike, changed inside: check its fields"))
}

fn match_one(old: &MachO, new: &MachO, map: &std::collections::HashMap<u64, u64>, index: &std::collections::HashMap<(u64, u64), Vec<u64>>, name: String, at: u64) -> Row {
    let abs = old.text_base + at;
    if let Some(&g) = map.get(&abs) {
        let (sure, note) = judge(old, abs, new, g);
        return Row { name, old: at, new: Some(g - new.text_base), sure, note };
    }
    let note = match vinny_hook::rematch::find(old, index, abs) {
        vinny_hook::rematch::Found::Ambiguous(k) => format!("{k} functions look exactly like it"),
        _ => "changed too much to recognise: use Find with a text it uses".into(),
    };
    Row { name, old: at, new: None, sure: Sure::Red, note }
}

/// Match: where the reference build's function at `at` is in the running build.
pub fn match_address(at: String) {
    let Some(v) = hex(&at) else { return set(State::Failed(format!("{:?} isn't an address (like 0x3c8e58)", at.trim()))) };
    spawn("Starting", move || {
        let w = work()?;
        let (new, old) = (MachO::parse(&w.new)?, MachO::parse(&w.old)?);
        Ok(State::Matched(match_one(&old, &new, &w.map, &w.index, format!("From Discord {}", w.reference.1.name), v)))
    });
}

/// Check All: every place of the reference build's table, matched into this one.
pub fn check_all() {
    spawn("Starting", move || {
        let w = work()?;
        let (new, old) = (MachO::parse(&w.new)?, MachO::parse(&w.old)?);
        let (path, table) = (&w.reference.0, w.reference.1);
        let (map, index) = (&w.map, &w.index);
        let known = table_of(&new);
        let rows = crate::builds::places(table).into_iter().map(|p| {
            let mut row = match_one(&old, &new, map, index, p.name.into(), p.at);
            // Where this build's own table already says (if Vinny knows it): agreeing is a check.
            if let Some(k) = known.and_then(|k| crate::builds::places(k).into_iter().find(|q| q.name == p.name)) {
                match row.new {
                    Some(n) if n == k.at => row.note.push_str(", agrees with Vinny's table"),
                    Some(_) => { row.sure = Sure::Red; row.note = format!("Vinny's table says {:#x} instead", k.at); }
                    None => row.note.push_str(&format!(" (Vinny's table: {:#x})", k.at)),
                }
            }
            row
        }).collect::<Vec<_>>();
        let count = |s| rows.iter().filter(|r| r.sure == s).count();
        crate::log(&format!("patch helper: checked against {}: {} green, {} yellow, {} red", table.name, count(Sure::Green), count(Sure::Yellow), count(Sure::Red)));
        let reference = format!("Discord {} ({})", table.name, Path::new(path).file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned()));
        Ok(State::Checked { reference, rows, by_hand: crate::builds::by_hand(table) })
    });
}
