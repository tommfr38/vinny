//! My Plugins: plugins made by anybody, each a WebAssembly file (see `crates/plugin`).
//!
//! What keeps a bad one in: it runs in wasmi, an interpreter, and gets no imports at
//! all, so it can't call anything. Vinny hands it text and it hands text back. It has
//! [`MEMORY`] to work in and [`FUEL`] for each call; one that crashes or takes too long
//! is stopped. It is only called for what it says it does, which the page shows.
//! It never gets the internet, files, tokens or a way to open a page.
//!
//! One built-in plugin ([`Community`]) runs them all, so adding or switching one never
//! touches Vinny's own. The files are in `my-plugins/`, the list in `my-plugins.json`.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use vinny::core::{Clock, Config, Ctx, Effect, MenuKind, MenuStyle, MenuSubject, Outcome, Param, ParamKind, Place, Plugin, Verdict};
use vinny_plugin::wire::{self, Pairs};
use vinny_plugin::About;
use wasmi::{Config as Rules, Engine, Instance, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

use crate::commands::keep;

/// The name of the built-in plugin that runs them.
pub const NAME: &str = "My Plugins";

const FILE: usize = 8 << 20;
const MEMORY: usize = 32 << 20;
/// About one step each, for a command or button. Measured on an M-series Mac: up to 50 ms.
const FUEL: u64 = 30_000_000;
/// For each message sent or arriving: up to 10 ms, so that many plugins together stay under the
/// quarter of a second a message waits.
const QUICK_FUEL: u64 = 5_000_000;
/// The most time one plugin may take in [`BUSY_WINDOW`], over all its calls.
const BUSY: Duration = Duration::from_secs(if cfg!(debug_assertions) { 60 } else { 1 });
const BUSY_WINDOW: Duration = Duration::from_secs(10);
/// For being loaded and started.
const START_FUEL: u64 = 300_000_000;
/// The most text a plugin gives back in one call, and may have saved.
const ANSWER: usize = 256 << 10;
const SAVED: usize = 64 << 10;
const SAVES: usize = 1000;
/// Discord's own limit is lower; a longer "message" is a broken plugin.
const MESSAGE: usize = 8000;
/// The most commands, and the most buttons, of one plugin. With sending and new messages
/// they fit in [`PER_PLUGIN`] tags.
const EACH: usize = 5;
const PER_PLUGIN: u16 = 16;
/// How many numbers there are for running plugins: each new one gets the next.
const SLOTS: u16 = 4000;
const SEND: u16 = 0;
const NEW: u16 = 1;
const COMMAND: u16 = 2;
const BUTTON: u16 = COMMAND + EACH as u16;
/// The most plugins (the page has a switch and a button for each).
pub const MOST: usize = 64;
/// Discord's own commands: a plugin can't stand in for one.
const TAKEN: [&str; 24] = ["ban", "kick", "timeout", "nick", "me", "msg", "tts", "thread", "shrug", "tableflip", "unflip", "spoiler", "gif", "giphy", "tenor", "leave", "invite", "mute", "deafen", "search", "play", "report", "sticker", "help"];

// ------------------------------------------------------------------ the sandbox

struct Guest {
    store: Store<StoreLimits>,
    instance: Instance,
    memory: Memory,
    room: TypedFunc<u32, u32>,
    call: TypedFunc<(), u64>,
}

impl Guest {
    fn load(bytes: &[u8]) -> Result<Guest, String> {
        if bytes.len() > FILE { return Err("this file is too big to be a plugin".into()); }
        if !bytes.starts_with(b"\0asm") { return Err("this isn't a plugin file ".into()); }
        let mut rules = Rules::default();
        rules.consume_fuel(true);
        // Without these a made-up file takes seconds to read, before any fuel counts.
        rules.enforced_limits(wasmi::EnforcedLimits::strict());
        let engine = Engine::new(&rules);
        let module = Module::new(&engine, bytes).map_err(|e| format!("this plugin file is broken: {}", shorten(&e.to_string(), 200)))?;
        if let Some(i) = module.imports().next() { return Err(format!("it asks for something plugins don't get ({}.{}). It wasn't made with Vinny's plugin kit, or uses a part of Rust that needs files, the internet or the clock", shorten(i.module(), 40), shorten(i.name(), 40))); }
        let limits = StoreLimitsBuilder::new().memory_size(MEMORY).table_elements(100_000).instances(1).memories(1).tables(4).build();
        let mut store = Store::new(&engine, limits);
        store.limiter(|l| l);
        store.set_fuel(START_FUEL).map_err(|e| e.to_string())?;
        let instance = Linker::new(&engine).instantiate_and_start(&mut store, &module).map_err(|e| format!("it didn't start: {e}"))?;
        const NOT_OURS: &str = "it wasn't made with Vinny's plugin kit (is vinny_plugin!(...) at the end of the file?)";
        let api = instance.get_typed_func::<(), u32>(&store, "vinny_api").map_err(|_| NOT_OURS)?;
        let memory = instance.get_memory(&store, "memory").ok_or(NOT_OURS)?;
        let room = instance.get_typed_func(&store, "vinny_room").map_err(|_| NOT_OURS)?;
        let call = instance.get_typed_func(&store, "vinny_call").map_err(|_| NOT_OURS)?;
        if api.call(&mut store, ()).map_err(|e| e.to_string())? != wire::API { return Err("it was made for another version of Vinny".into()); }
        Ok(Guest { store, instance, memory, room, call })
    }

    fn ask(&mut self, fuel: u64, asked: &Pairs) -> Result<Pairs, String> {
        let bytes = wire::write(asked);
        self.store.set_fuel(fuel).map_err(|e| e.to_string())?;
        let answer = (|| {
            let at = self.room.call(&mut self.store, bytes.len() as u32)?;
            self.memory.write(&mut self.store, at as usize, &bytes)?;
            self.call.call(&mut self.store, ())
        })();
        match answer {
            Ok(at) => self.text(at).and_then(|b| wire::read(&b)).ok_or_else(|| "it gave an answer Vinny can't read".into()),
            Err(_) if self.store.get_fuel().is_ok_and(|left| left < 10_000) => Err("it took too long".into()),
            Err(e) => Err(self.panicked().unwrap_or_else(|| format!("it crashed: {e}"))),
        }
    }

    /// The bytes at an (address, length) the plugin gave.
    fn text(&self, at: u64) -> Option<Vec<u8>> {
        let (from, len) = ((at >> 32) as usize, at as u32 as usize);
        if len > ANSWER { return None; }
        self.memory.data(&self.store).get(from..from.checked_add(len)?).map(<[u8]>::to_vec)
    }

    /// What Rust said when the plugin panicked.
    fn panicked(&mut self) -> Option<String> {
        self.store.set_fuel(QUICK_FUEL).ok()?;
        let said = self.instance.get_typed_func::<(), u64>(&self.store, "vinny_panic").ok()?.call(&mut self.store, ()).ok()?;
        let said = String::from_utf8(self.text(said)?).ok().filter(|s| !s.is_empty())?;
        Some(format!("it crashed: {}", shorten(&said, 300)))
    }

    fn about(&mut self) -> Result<About, String> {
        let about = wire::read_about(&self.ask(START_FUEL, &vec![("do".into(), "about".into())])?);
        check(&about)?;
        Ok(about)
    }
}

fn shorten(s: &str, most: usize) -> String { s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(most).collect() }

/// Whether a plugin says it does things Vinny can do for it, in words that fit the page.
fn check(a: &About) -> Result<(), String> {
    // No control characters, and none that turn text around or can't be seen: a name must look like what it is.
    let hidden = |c: char| c.is_control() || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}');
    let plain = |s: &str, most: usize| s.chars().count() <= most && !s.chars().any(hidden);
    if a.name.trim().is_empty() || !plain(&a.name, 32) { return Err("its name must be 1 to 32 letters".into()); }
    let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let name = bare(&a.name);
    let official = |s: &str| ["vinny", "discord", "clyde"].iter().any(|n| s.contains(n));
    if official(&name) || name == bare(NAME) || vinny::plugins::all().iter().any(|p| name == bare(p.name())) { return Err(format!("it is called {}, which looks like something of Vinny's or Discord's own. Give it another name", a.name)); }
    if official(&bare(&a.by)) { return Err("it says Vinny or Discord made it".into()); }
    if !plain(&a.description, 200) { return Err("its description is longer than 200 letters".into()); }
    if !plain(&a.by, 40) || !plain(&a.version, 16) { return Err("its maker's name or its version is too long".into()); }
    if a.commands.len() > EACH || a.message_buttons.len() > EACH { return Err(format!("it has more than {EACH} commands or buttons")); }
    for (i, (name, what)) in a.commands.iter().enumerate() {
        if name.is_empty() || name.len() > 32 || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') { return Err(format!("the command \"{}\" isn't 1 to 32 small letters, numbers and dashes", shorten(name, 40))); }
        if TAKEN.contains(&name.as_str()) || a.commands[..i].iter().any(|(n, _)| n == name) { return Err(format!("the command /{name} is already taken")); }
        if what.is_empty() || !plain(what, 100) { return Err(format!("the command /{name} needs a description of at most 100 letters")); }
    }
    if let Some(label) = a.message_buttons.iter().find(|l| l.trim().is_empty() || !plain(l, 40)) { return Err(format!("the button \"{}\" isn't 1 to 40 letters", shorten(label, 40))); }
    Ok(())
}

// ------------------------------------------------------------------ the list

/// A plugin as the page shows it.
#[derive(Clone)]
pub struct Row { pub id: String, pub about: About, pub on: bool, /** Why it was stopped. */ pub wrong: Option<String>, /** Changes when it must be loaded afresh. */ turn: u64 }

#[derive(Default)]
struct Book { read: bool, agreed: bool, rows: Vec<Row>, /** What came of the last press; true: it went wrong. */ news: Option<(String, bool)>, /** One with the name of one you have, until you say whether it replaces it. */ waiting: Option<(About, Vec<u8>)>, busy: bool, turns: u64, /** The page hasn't drawn the latest yet. */ fresh: bool }

static BOOK: Mutex<Book> = Mutex::new(Book { read: false, agreed: false, rows: Vec::new(), news: None, waiting: None, busy: false, turns: 0, fresh: false });

fn folder() -> Option<PathBuf> { if cfg!(test) { None } else { crate::data_dir() } }

/// The list, read from the disk the first time.
fn book() -> MutexGuard<'static, Book> {
    let mut book = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    if !book.read {
        book.read = true;
        if let Some(text) = folder().and_then(|d| std::fs::read_to_string(d.join("my-plugins.json")).ok()) {
            (book.agreed, book.rows) = parse(&text);
        }
    }
    book
}

fn parse(text: &str) -> (bool, Vec<Row>) {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return (false, vec![]) };
    let rows = v["plugins"].as_array().into_iter().flatten().filter_map(|p| {
        let about: Pairs = serde_json::from_value(p["about"].clone()).ok()?;
        let about = wire::read_about(&about);
        // One this Vinny won't take any more stays in the list, off, and says why.
        let wrong = check(&about).err();
        Some(Row { id: id_of(&about.name), about, on: p["on"] == true && wrong.is_none(), wrong, turn: 0 })
    }).take(MOST).collect();
    (v["agreed"] == true, rows)
}

fn written(book: &Book) -> Value {
    json!({ "agreed": book.agreed, "plugins": book.rows.iter().map(|r| json!({ "about": wire::about(&r.about), "on": r.on })).collect::<Vec<_>>() })
}

/// Saves the list and has the plugins follow it.
fn changed(book: &mut Book) {
    book.fresh = true;
    let saved = folder().ok_or_else(|| "no home folder".to_string()).and_then(|d| replace(&d.join("my-plugins.json"), written(book).to_string().as_bytes()));
    if let Err(e) = saved { book.news = Some((format!("Couldn't save that: {e}"), true)); }
    crate::native::send(crate::native::Work::MyPlugins);
}

/// Writes a file whole or not at all.
fn replace(file: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = file.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, file)).map_err(|e| e.to_string())
}

/// The file name for a plugin's name: readable, and different for different names.
fn id_of(name: &str) -> String {
    let name = name.trim().to_lowercase();
    let readable: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!("{readable}-{:08x}", crate::settings_menu::fnv(name.as_bytes()) as u32)
}

fn file_of(id: &str) -> Option<PathBuf> { Some(folder()?.join("my-plugins").join(format!("{id}.wasm"))) }
fn data_of(id: &str) -> Option<PathBuf> { Some(folder()?.join("my-plugins").join(format!("{id}.json"))) }

/// What the page shows: whether the warning was accepted, the plugins, what came of the last press, and whether Vinny is busy.
pub fn shown() -> (bool, Vec<Row>, Option<(String, bool)>, bool) {
    let mut b = book();
    b.fresh = false;
    (b.agreed, b.rows.clone(), b.news.clone(), b.busy)
}

/// Whether the page has something new to draw.
pub fn wants_frames() -> bool { let b = book(); b.busy || b.fresh }

pub fn agree() {
    let mut b = book();
    b.agreed = true;
    changed(&mut b);
}

pub fn toggle(n: usize) {
    let mut b = book();
    b.turns += 1;
    let turn = b.turns;
    let Some(row) = b.rows.get_mut(n) else { return };
    // One that was stopped is tried again.
    (row.on, row.turn) = (!row.on || row.wrong.is_some(), turn);
    row.wrong = check(&row.about).err();
    row.on &= row.wrong.is_none();
    b.news = None;
    changed(&mut b);
}

/// Takes the plugin with this id away, with its file and what it saved.
pub fn remove(id: &str) {
    let mut b = book();
    let Some(n) = b.rows.iter().position(|r| r.id == id) else { return };
    let row = b.rows.remove(n);
    b.news = Some((format!("“{}” is removed.", row.about.name), false));
    unsaved().remove(id);
    for file in [file_of(id), data_of(id)].into_iter().flatten() { let _ = std::fs::remove_file(file); }
    changed(&mut b);
}

/// "Add a plugin": macOS's window to choose the file, outside this click.
pub fn choose() {
    {
        let mut b = book();
        if b.busy || !b.agreed { return; }
        (b.busy, b.news, b.waiting) = (true, None, None);
    }
    #[cfg(target_os = "macos")]
    crate::send_wait::on_main(Box::new(|| {
        use block2::RcBlock;
        use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
        use objc2_foundation::{ns_string, NSString};
        // SAFETY: AppKit on the main thread; the panel lives until its handler has run, which macOS sees to.
        unsafe {
            let panel: Retained<AnyObject> = msg_send![class!(NSOpenPanel), openPanel];
            let kind: Option<Retained<AnyObject>> = msg_send![class!(UTType), typeWithFilenameExtension: ns_string!("wasm")];
            if let Some(kind) = kind {
                let kinds: Retained<AnyObject> = msg_send![class!(NSArray), arrayWithObject: &*kind];
                let _: () = msg_send![&*panel, setAllowedContentTypes: &*kinds];
            }
            let _: () = msg_send![&*panel, setMessage: ns_string!("Choose a plugin file (.wasm)")];
            let its = panel.clone();
            let done = RcBlock::new(move |answer: isize| {
                let url: Option<Retained<AnyObject>> = msg_send![&*its, URL];
                let path: Option<Retained<NSString>> = url.and_then(|u| msg_send![&*u, path]);
                match path.filter(|_| answer == 1) {
                    Some(path) => { let path = PathBuf::from(path.to_string()); std::thread::spawn(move || add(&path)); }
                    None => { let mut b = book(); (b.busy, b.fresh) = (false, true); }
                }
            });
            let _: () = msg_send![&*panel, beginWithCompletionHandler: &*done];
        }
    }));
}

fn add(path: &Path) {
    let added = std::panic::catch_unwind(|| read_in(path)).unwrap_or_else(|_| Err("this plugin file is broken".into()));
    let mut b = book();
    (b.busy, b.fresh) = (false, true);
    let wrong = match added {
        Ok((about, bytes)) if b.rows.iter().any(|r| r.id == id_of(&about.name)) => { b.waiting = Some((about, bytes)); return; }
        Ok((about, bytes)) => match take_in(&mut b, about, &bytes) {
            Ok(news) => { b.news = Some((news, false)); changed(&mut b); return; }
            Err(e) => e,
        },
        Err(e) => e,
    };
    b.news = Some((format!("That plugin wasn't added: {wrong}."), true));
}

/// The plugin that waits to replace the one with its name.
pub fn waiting() -> Option<About> { book().waiting.as_ref().map(|w| w.0.clone()) }

pub fn replace_it(yes: bool) {
    let mut b = book();
    let Some((about, bytes)) = b.waiting.take().filter(|_| yes) else { return };
    match take_in(&mut b, about, &bytes) {
        Ok(news) => { b.news = Some((news, false)); changed(&mut b); }
        Err(e) => b.news = Some((format!("That plugin wasn't added: {e}."), true)),
    }
}

fn read_in(path: &Path) -> Result<(About, Vec<u8>), String> {
    use std::io::Read;
    // One byte past the limit is enough to know it is too big.
    let mut bytes = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(FILE as u64 + 1).read_to_end(&mut bytes)).map_err(|e| format!("the file can't be read ({e})"))?;
    Ok((Guest::load(&bytes)?.about()?, bytes))
}

/// Puts a plugin in the list, on. One with the same name is replaced, and keeps what it saved and
/// whether it is on.
fn take_in(b: &mut Book, about: About, bytes: &[u8]) -> Result<String, String> {
    let id = id_of(&about.name);
    let was = b.rows.iter().position(|r| r.id == id);
    if was.is_none() && b.rows.len() >= MOST { return Err(format!("you have {MOST} plugins, which is the most")); }
    if let Some((_, name)) = b.rows.iter().filter(|r| r.id != id).flat_map(|r| r.about.commands.iter().map(move |c| (c, &r.about.name))).find(|(c, _)| about.commands.iter().any(|n| n.0 == c.0)) { return Err(format!("it has a command that {name} already has")); }
    if let Some(file) = file_of(&id) { replace(&file, bytes)?; }
    b.turns += 1;
    let row = Row { id, on: was.is_none_or(|n| b.rows[n].on), wrong: None, turn: b.turns, about };
    let name = row.about.name.clone();
    Ok(match was {
        Some(n) => { b.rows[n] = row; format!("“{name}” is updated.") }
        None => { b.rows.push(row); format!("“{name}” is added and on.") }
    })
}

// ------------------------------------------------------------------ what they save

/// What plugins saved that isn't on the disk yet, by id.
static UNSAVED: Mutex<BTreeMap<String, Value>> = Mutex::new(BTreeMap::new());
fn unsaved() -> MutexGuard<'static, BTreeMap<String, Value>> { UNSAVED.lock().unwrap_or_else(|e| e.into_inner()) }

/// Saved within a second, so that a plugin that saves at every message writes once.
/// shortcut: what was saved in Discord's last second is lost; flush when Discord quits if it matters.
fn save_soon(id: &str, saved: &BTreeMap<String, String>) {
    let mut all = unsaved();
    let first = all.is_empty();
    all.insert(id.into(), json!(saved));
    if !first { return; }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(1));
        // Kept locked: a plugin removed meanwhile doesn't get its file back.
        let mut all = unsaved();
        for (id, value) in std::mem::take(&mut *all) {
            if let Some(Err(e)) = data_of(&id).map(|f| replace(&f, value.to_string().as_bytes())) { crate::log(&format!("my plugins: couldn't save a plugin's data: {e}")); }
        }
    });
}

fn saved_by(id: &str) -> BTreeMap<String, String> {
    if let Some(v) = unsaved().get(id) { return serde_json::from_value(v.clone()).unwrap_or_default(); }
    data_of(id).and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

// ------------------------------------------------------------------ running them

struct Running { /** Its number, in its tags. */ slot: u16, row: Row, guest: Option<Guest>, saved: BTreeMap<String, String>, /** When it last showed something. */ toasts: VecDeque<Instant>, /** Since when, and how long it has been at work. */ busy: (Instant, Duration) }

/// What a call is for, so a plugin gets only what fits it.
#[derive(PartialEq)]
enum From { Start, Typing, Arrived, Click }

impl Running {
    fn start(slot: u16, row: Row) -> Running {
        let saved = saved_by(&row.id);
        let mut r = Running { slot, row, guest: None, saved, toasts: VecDeque::new(), busy: (Instant::now(), Duration::ZERO) };
        let loaded = file_of(&r.row.id).ok_or_else(|| "no home folder".to_string())
            .and_then(|f| std::fs::read(f).map_err(|e| format!("its file can't be read ({e})")))
            .and_then(|b| safely(|| Guest::load(&b)));
        match loaded { Ok(g) => r.begin(g), Err(e) => r.stop(&e) }
        r
    }

    fn begin(&mut self, guest: Guest) {
        self.guest = Some(guest);
        let asked = std::iter::once(("do".into(), "start".into())).chain(self.saved.iter().map(|(k, v)| (format!("saved:{k}"), v.clone()))).collect();
        self.ask(From::Start, asked);
    }

    /// Asks the plugin, does what it asked for, and gives back the rest. Empty if it is stopped.
    fn ask(&mut self, from: From, mut asked: Pairs) -> (Pairs, Vec<Effect>) {
        let Some(guest) = &mut self.guest else { return Default::default() };
        let mut seed = [0; 8];
        let _ = getrandom::getrandom(&mut seed);
        asked.push(("seed".into(), u64::from_le_bytes(seed).to_string()));
        asked.push(("now".into(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()).to_string()));
        let fuel = match from { From::Start => START_FUEL, From::Click => FUEL, From::Typing | From::Arrived => QUICK_FUEL };
        let began = Instant::now();
        let answer = match safely(|| guest.ask(fuel, &asked)) {
            Ok(a) => a,
            Err(e) => { self.stop(&e); return Default::default() }
        };
        if self.busy.0.elapsed() > BUSY_WINDOW { self.busy = (began, Duration::ZERO); }
        if from != From::Start { self.busy.1 += began.elapsed(); }
        if self.busy.1 > BUSY { self.stop("it kept Vinny busy for too long"); return Default::default(); }
        let (mut rest, mut fx, mut save) = (Pairs::new(), vec![], false);
        for (key, value) in answer {
            if key == "toast" {
                // At most five in ten seconds, whatever it does.
                while self.toasts.front().is_some_and(|t| t.elapsed() > Duration::from_secs(10)) { self.toasts.pop_front(); }
                if self.toasts.len() < 5 {
                    self.toasts.push_back(Instant::now());
                    self.tell(shorten(&value, 300));
                }
            } else if key == "copy" {
                // Only when you asked for something: a plugin can't change your clipboard behind your back.
                if from == From::Click { fx.push(Effect::Copy(value)); }
            } else if let Some(name) = key.strip_prefix("save:") {
                self.saved.insert(name.into(), value);
                save = true;
            } else if let Some(name) = key.strip_prefix("forget:") {
                save |= self.saved.remove(name).is_some();
            } else { rest.push((key, value)); }
        }
        // Too much: what it had before stays on the disk.
        if save && (self.saved.len() > SAVES || self.saved.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>() > SAVED) {
            self.stop("it saved too much (64 KB and 1000 names is the most)");
            return Default::default();
        }
        if save { save_soon(&self.row.id, &self.saved); }
        (rest, fx)
    }

    /// Shows something with the plugin's own name on it, so it can't pass for Vinny or Discord.
    fn tell(&self, text: String) { if !cfg!(test) { crate::notifications::plugin(format!("Plugin: {}", self.row.about.name), Some(text), Some(Duration::from_secs(4))); } }

    fn stop(&mut self, why: &str) {
        self.guest = None;
        self.row.wrong = Some(why.into());
        // Not why: a crash's words can hold a message (D15).
        crate::log("my plugins: one was stopped (its card on the page says why)");
        let mut b = BOOK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = b.rows.iter_mut().find(|r| r.id == self.row.id && r.turn == self.row.turn) { r.wrong = Some(why.into()); b.fresh = true; }
        drop(b);
        self.tell("It stopped working. Settings → My Plugins says why.".into());
    }
}

/// wasmi has paths of its own that panic: that ends the plugin, never Vinny.
fn safely<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| Err("its file is broken".into()))
}

/// Whether the message stopped last was stopped by a plugin of yours, which said so itself.
static STOPPED: AtomicBool = AtomicBool::new(false);
pub fn stopped_it() -> bool { STOPPED.swap(false, Ordering::Relaxed) }

/// The built-in plugin that runs yours.
#[derive(Default)]
pub struct Community {
    next: u16,
    running: Vec<RefCell<Running>>,
    /// The last command and its outcome: Discord asks several times while sending one.
    last: RefCell<Option<(u16, String, Instant, Outcome)>>,
}

impl Community {
    fn of(&self, tag: u16) -> Option<(&RefCell<Running>, u16)> { Some((self.running.iter().find(|r| r.borrow().slot == tag / PER_PLUGIN)?, tag % PER_PLUGIN)) }
}

fn pairs<const N: usize>(all: [(&str, String); N]) -> Pairs { all.map(|(k, v)| (k.to_string(), v)).into() }
fn id(of: Option<u64>) -> String { of.map_or(String::new(), |n| n.to_string()) }

/// What a plugin sees of a message that came: these, whatever else Discord sent.
fn message(data: &Value, me: Option<u64>) -> Option<Pairs> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let author = &data["author"];
    let name = author["global_name"].as_str().or(author["username"].as_str())?.to_string();
    let mine = me.is_some_and(|me| author["id"].as_str() == Some(&me.to_string()));
    Some(pairs([("do", "message".into()), ("text", text(&data["content"])), ("author", name), ("author-id", text(&author["id"])),
        ("mine", if mine { "yes" } else { "no" }.into()), ("id", text(&data["id"])), ("channel", text(&data["channel_id"])), ("server", text(&data["guild_id"]))]))
}

impl Plugin for Community {
    fn name(&self) -> &'static str { NAME }
    fn description(&self) -> &'static str { "Runs the plugins you added yourself" }
    fn enabled_by_default(&self) -> bool { true }

    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let rows = { let b = book(); if b.agreed { b.rows.clone() } else { vec![] } };
        // One that didn't change goes on where it was.
        let mut before: Vec<Running> = std::mem::take(&mut self.running).into_iter().map(RefCell::into_inner).collect();
        for row in rows.into_iter().filter(|r| r.on && r.wrong.is_none()) {
            let same = before.iter().position(|r| r.row.id == row.id && r.row.turn == row.turn);
            self.running.push(RefCell::new(match same { Some(n) => before.swap_remove(n), None => {
                // A number of its own: what was meant for one that is gone reaches nobody.
                let taken = |n: u16| self.running.iter().any(|r| r.borrow().slot == n) || before.iter().any(|r| r.slot == n);
                while taken(self.next) { self.next = (self.next + 1) % SLOTS; }
                let slot = self.next;
                self.next = (slot + 1) % SLOTS;
                Running::start(slot, row)
            } }));
        }
        // One that was removed may have saved something while you did that.
        for gone in before {
            let b = book();
            if b.rows.iter().any(|r| r.id == gone.row.id) { continue; }
            unsaved().remove(&gone.row.id);
            if let Some(f) = data_of(&gone.row.id) { let _ = std::fs::remove_file(f); }
        }
        *self.last.borrow_mut() = None;
        for r in &self.running {
            let r = r.borrow();
            if r.guest.is_none() { continue; }
            let (first, a) = (r.slot * PER_PLUGIN, &r.row.about);
            // One thing that can't be had doesn't take the others away.
            let mut had = vec![];
            if a.changes_sent_messages { had.push(ctx.hook_send(first + SEND)); }
            if a.reads_new_messages { had.push(ctx.subscribe(first + NEW, "MESSAGE_CREATE")); }
            for (k, (name, what)) in a.commands.iter().enumerate() {
                if crate::commands::exists(name) { had.push(Err(format!("/{name} is already a command"))); continue; }
                had.push(ctx.command(first + COMMAND + k as u16, name, what, &[Param { name: "text", description: "What to give the command", kind: ParamKind::Text, required: false }]));
            }
            if !a.message_buttons.is_empty() { had.push(ctx.message_text()); }
            for (k, label) in a.message_buttons.iter().enumerate() { had.push(ctx.menu_item(first + BUTTON + k as u16, MenuKind::Message, keep(&format!("{label} ({})", a.name)), MenuStyle::default())); }
            for e in had.into_iter().filter_map(Result::err) { crate::log(&format!("my plugins: {e}")); }
        }
        Ok(())
    }

    fn on_send_at(&self, tag: u16, text: &str, _: &Clock, _: &Config) -> Verdict {
        let Some((r, SEND)) = self.of(tag) else { return Verdict::Keep };
        // Nothing but a file or a sticker: there are no words to change.
        if text.is_empty() { return Verdict::Keep; }
        let mut r = r.borrow_mut();
        let (said, _) = r.ask(From::Typing, pairs([("do", "send".into()), ("text", text.into())]));
        if let Some(why) = wire::get(&said, "stop") {
            r.tell(if why.is_empty() { "Your message wasn't sent.".into() } else { shorten(why, 300) });
            STOPPED.store(true, Ordering::Relaxed);
            return Verdict::Drop;
        }
        match wire::get(&said, "change") {
            Some(new) if !new.trim().is_empty() && new.len() <= MESSAGE => Verdict::Replace(new.into()),
            _ => Verdict::Keep,
        }
    }

    fn on_gateway(&self, tag: u16, _: &str, data: &Value, me: Option<u64>, _: &Config) -> Vec<Effect> {
        let (Some((r, NEW)), Some(m)) = (self.of(tag), message(data, me)) else { return vec![] };
        r.borrow_mut().ask(From::Arrived, m).1
    }

    fn on_command(&self, tag: u16, args: &Value, _: Place, _: &Config) -> Outcome {
        let text = args["text"].as_str().unwrap_or_default();
        if let Some((t, x, when, outcome)) = &*self.last.borrow() && *t == tag && x == text && when.elapsed() < Duration::from_millis(700) { return outcome.clone(); }
        let Some((r, which)) = self.of(tag) else { return Outcome::None };
        let mut r = r.borrow_mut();
        let Some(name) = which.checked_sub(COMMAND).and_then(|k| r.row.about.commands.get(k as usize)).map(|c| c.0.clone()) else { return Outcome::None };
        let (said, fx) = r.ask(From::Click, pairs([("do", "command".into()), ("name", name), ("text", text.into())]));
        crate::native::effects(fx);
        let fits = |t: &&str| !t.trim().is_empty() && t.len() <= MESSAGE;
        let outcome = if let Some(t) = wire::get(&said, "send").filter(fits) { Outcome::Send(t.into()) }
            else if let Some(t) = wire::get(&said, "only-me").filter(fits) { Outcome::Reply(format!("Plugin: {}\n{t}", r.row.about.name)) }
            else { Outcome::None };
        *self.last.borrow_mut() = Some((tag, text.into(), Instant::now(), outcome.clone()));
        outcome
    }

    fn on_menu_item(&self, tag: u16, target: &MenuSubject, _: &Config) -> Vec<Effect> {
        let Some((r, which)) = self.of(tag) else { return vec![] };
        let mut r = r.borrow_mut();
        let Some(label) = which.checked_sub(BUTTON).and_then(|k| r.row.about.message_buttons.get(k as usize)).cloned() else { return vec![] };
        r.ask(From::Click, pairs([("do", "button".into()), ("name", label), ("text", target.text.clone().unwrap_or_default()),
            ("id", id(target.message_id)), ("channel", id(target.channel_id)), ("server", id(target.guild_id)), ("author-id", id(target.user_id))])).1
    }
}

// ------------------------------------------------------------------ the starter

/// The guide's "Make a starter plugin": a folder with a plugin that works and what it needs.
/// One that is there already is left alone.
pub fn starter(home: &Path) -> Result<PathBuf, String> {
    let all = home.join("Vinny Plugins");
    let kit = all.join("vinny-plugin");
    replace(&kit.join("Cargo.toml"), include_bytes!("../../plugin/Cargo.toml"))?;
    replace(&kit.join("src/lib.rs"), include_bytes!("../../plugin/src/lib.rs"))?;
    replace(&kit.join("src/wire.rs"), include_bytes!("../../plugin/src/wire.rs"))?;
    let mine = all.join("my-first-plugin");
    if !mine.exists() {
        replace(&mine.join("Cargo.toml"), include_bytes!("../../plugin/starter/Cargo.toml.txt"))?;
        replace(&mine.join(".cargo/config.toml"), include_bytes!("../../plugin/starter/config.toml"))?;
        replace(&mine.join("src/lib.rs"), include_bytes!("../../plugin/starter/lib.rs"))?;
    }
    Ok(mine)
}

#[cfg(test)]
#[path = "my_plugins_tests.rs"]
mod tests;
