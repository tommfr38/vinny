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
    Saved { path: PathBuf, missing: usize, to_check: usize, known: Option<&'static str>, differs: Vec<String> },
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
    crate::builds::all().iter().copied().find(|b| crate::settings_menu::section_hash(m, b.menu.check) == Some(b.menu.check.2))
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

/// Every leaf where `a` and `b` differ, as "path: a -> b".
fn diff(at: &str, a: &serde_json::Value, b: &serde_json::Value, out: &mut Vec<String>) {
    use serde_json::Value;
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => for (k, v) in x { diff(&format!("{at}{}{k}", if at.is_empty() { "" } else { "." }), v, y.get(k).unwrap_or(&Value::Null), out) },
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => for (i, (v, w)) in x.iter().zip(y).enumerate() { diff(&format!("{at}[{i}]"), v, w, out) },
        _ if a != b => out.push(format!("{at}: {a} -> {b}")),
        _ => {}
    }
}

fn fnv(bytes: &[u8]) -> u64 { bytes.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3)) }

/// Whether the table at `path` was checked by someone, whose work a new draft would undo.
fn is_reviewed(path: &Path) -> bool {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_some_and(|v| v["reviewed"] == true)
}

/// A draft table for the running Discord, from the reference build's table and
/// the matcher: functions moved, check ranges moved and hashed again, numbers
/// inside Discord's data copied for a developer to check. Saved to
/// `builds/` with `"reviewed": false`, so Vinny doesn't load it until someone
/// has checked it and set `"reviewed": true`.
pub fn save_table() {
    spawn("Starting", move || {
        let w = work()?;
        let (new, old) = (MachO::parse(&w.new)?, MachO::parse(&w.old)?);
        let table = w.reference.1;
        let text = new.section("__TEXT", "__text").ok_or("no code in this Discord")?;
        let (ot, nt) = (old.text_base, new.text_base);
        let mut red: Vec<String> = Vec::new();
        let mut yellow: Vec<String> = Vec::new();
        let names: std::collections::HashMap<u64, &str> = crate::builds::places(table).into_iter().map(|p| (p.at, p.name)).collect();
        // A function's new offset, 0 if it isn't found (a table with a 0 doesn't load).
        let mut moved = |at: u64| -> u64 {
            let name = names.get(&at).copied().unwrap_or("a function");
            match w.map.get(&(ot + at)) {
                Some(&g) => {
                    match judge(&old, ot + at, &new, g).0 { Sure::Green => {}, Sure::Yellow => yellow.push(format!("{name} ({:#x})", g - nt)), Sure::Red => red.push(name.to_string()) }
                    g - nt
                }
                None => { red.push(name.to_string()); 0 }
            }
        };
        // A check range, moved with its function and hashed in this Discord.
        let range = |c: (u64, u64, u64)| -> (u64, u64, u64) {
            let Some(f) = old.function_of(ot + c.0) else { return (0, 0, 0) };
            let Some(&g) = w.map.get(&f) else { return (0, 0, 0) };
            let size = |m: &MachO, s: u64| vinny_hook::rematch::function_hash(m, s).map_or(0, |k| k.1);
            let (s, e) = if size(&old, f) == size(&new, g) { (g + (ot + c.0 - f), g + (ot + c.1 - f)) } else { (g, g + size(&new, g)) };
            let o = (text.offset + s - text.addr) as usize;
            match new.data.get(o..o + (e - s) as usize) { Some(b) => (s - nt, e - nt, fnv(b)), None => (0, 0, 0) }
        };
        use crate::builds::{Build, UiBuild};
        use crate::settings_menu::MenuBuild;
        use crate::settings_page::PageBuild;
        let (m, p, u) = (&table.menu, &table.page, &table.ui);
        let b = Build {
            name: "New build (draft)",
            menu: MenuBuild { row: moved(m.row), ctx: moved(m.ctx), push: moved(m.push), logout_id: m.logout_id, list_from_slot: m.list_from_slot, check: range(m.check) },
            page: PageBuild {
                content: moved(p.content), page_at: p.page_at, section_page: p.section_page, sidebar: moved(p.sidebar), title: moved(p.title),
                set_page: moved(p.set_page), notify: moved(p.notify), notify_table: p.notify_table, check: p.check.map(range), layer: range(p.layer), next_frame: range(p.next_frame), scroll: range(p.scroll),
            },
            ui: UiBuild {
                div_new: moved(u.div_new), style_mut: moved(u.style_mut), push: moved(u.push), child_div: moved(u.child_div), child_button: moved(u.child_button),
                into_any: moved(u.into_any), button_new: moved(u.button_new), row: moved(u.row), switch_new: moved(u.switch_new), switch_into_div: moved(u.switch_into_div),
                interactivity_mut: moved(u.interactivity_mut), listen: moved(u.listen), hovered: moved(u.hovered), input_new: moved(u.input_new), field_new: moved(u.field_new),
                field_into_any: moved(u.field_into_any), field_text: moved(u.field_text), img_new: moved(u.img_new), img_into_any: moved(u.img_into_any), svg_new: moved(u.svg_new),
                svg_path: moved(u.svg_path), svg_into_any: moved(u.svg_into_any), text: moved(u.text), check: u.check.map(range),
                hitbox_behavior: u.hitbox_behavior, element_id: u.element_id, source: u.source, svg_transform: u.svg_transform,
                style_default: if u.style_default == 0 { 0 } else { moved(u.style_default) }, hover_style: u.hover_style, group: u.group, group_hover: u.group_hover,
                text_replace: if u.text_replace == 0 { 0 } else { moved(u.text_replace) }, downgrade: if u.downgrade == 0 { 0 } else { moved(u.downgrade) },
                layout: u.layout,
            },
            theme: table.theme.map(range),
            colour_table: table.colour_table,
            icons: table.icons,
        };
        let known_table = table_of(&new);
        let known = known_table.map(|k| k.name);
        let mut v = crate::builds::to_json(&b);
        // Against Vinny's own table for this Discord, if it has one: what the draft got wrong.
        let differs: Vec<String> = known_table.map(|k| {
            let mut out = Vec::new();
            diff("", &crate::builds::to_json(k), &v, &mut out);
            out.retain(|d| !d.starts_with("name"));
            out
        }).unwrap_or_default();
        if known.is_some() { crate::log(&format!("patch helper: the draft differs from Vinny's table in {} places", differs.len())); }
        v["reviewed"] = false.into();
        v["review"] = serde_json::json!({
            "how": "Check each item below in this Discord (lldb, vinny-locate), fix the table, then set \"reviewed\": true and restart Discord. A 0 means not found: Vinny refuses the table until it's filled in.",
            "reference": table.name,
            "not_found": red,
            "changed_inside_check_their_fields": yellow,
            "differs_from_vinnys_table": differs,
            "copied_from_the_reference_check_by_hand": crate::builds::by_hand(table).into_iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>(),
        });
        let dir = crate::data_dir().ok_or("no home folder")?.join("builds");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("draft-{:016x}.json", b.menu.check.2));
        if is_reviewed(&path) { return Err(format!("{} is reviewed already and stays as it is: move it away first to make a new draft", path.file_name().unwrap_or_default().to_string_lossy())); }
        std::fs::write(&path, serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        crate::settings_page::show_in_finder(&path);
        crate::log(&format!("patch helper: saved a draft table ({} not found, {} to check)", red.len(), yellow.len()));
        Ok(State::Saved { path, missing: red.len(), to_check: yellow.len(), known, differs })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reviewed_table_is_told_from_a_draft() {
        let path = std::env::temp_dir().join(format!("vinny-patch-helper-{}.json", std::process::id()));
        assert!(!is_reviewed(&path), "none yet");
        for (text, reviewed) in [(r#"{"reviewed": false}"#, false), ("{", false), (r#"{"reviewed": true}"#, true)] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(is_reviewed(&path), reviewed, "{text}");
        }
        std::fs::remove_file(&path).unwrap();
    }
}
