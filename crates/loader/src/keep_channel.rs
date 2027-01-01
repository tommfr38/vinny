//! Back to the channel you were in, at start and after an account switch
//! (Vencord's KeepCurrentChannel).
//!
//! Research: `vault/Research/KeepCurrentChannel.md`. Where the window is goes by
//! `PlaceModel` putting a place on screen (`server_folders.rs` probes it and
//! tells [`placed`]). Going back calls the model's own "open a DM", "open a
//! server's channel" and "go to Favorites", which refuse what they can't find.
//!
//! The two ids are saved in `plugin-data/KeepCurrentChannel.json` and nowhere else.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Value};
use vinny_hook::inline::safe_read;

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `(&mut PlaceModel, channel, 0, 0, cx) -> found`: opens a DM.
const OPEN_DM: Range = (0x94a749c, 0x94a7540, 0xfe0086c261c0a420);
/// `(&mut PlaceModel, server, channel, 0, 0, cx) -> found`: a server's channel.
const OPEN_CHANNEL: Range = (0x94a7bc8, 0x94a7ca4, 0xda3917295de5fb78);
/// `(&mut PlaceModel, server, thread, cx) -> found`: Discord asks this one first.
const OPEN_THREAD: Range = (0x94a917c, 0x94a9248, 0x6ef600af1025ae0b);
/// `(&mut PlaceModel, _, cx)`.
const OPEN_FAVORITES: Range = (0x94a8340, 0x94a840c, 0xd6fdeaf27ad61143);
const GUARDS: [Range; 4] = [OPEN_DM, OPEN_THREAD, OPEN_FAVORITES, OPEN_CHANNEL];

/// In a PlaceModel: its client.
const MODEL_CLIENT: u64 = 0xe0;
/// How often a way back is tried, and how long between tries (the channel may
/// not be loaded yet).
const TRIES: u32 = 20;
const PAUSE: Duration = Duration::from_millis(500);
const FAVORITES: &str = "@favorites";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Server { None, Favorites, Id(u64) }

#[derive(Clone, Copy, PartialEq, Debug)]
struct Record { server: Server, channel: Option<u64> }

/// What a `Place` (its first three words) means for the saved record. `None`:
/// nothing to remember (a page, or nowhere yet).
fn record_of([kind, a, b]: [u64; 3]) -> Option<Record> {
    let (server, channel) = match kind {
        3 => (Server::None, None),
        4 => (Server::None, Some(a)),
        5 => (Server::Id(a), None),
        6 => (Server::Id(a), Some(b)),
        7 => (Server::Favorites, Some(b)),
        _ => return None,
    };
    Some(Record { server, channel })
}

/// As Vencord keeps it.
fn to_json(r: Record) -> String {
    let server = match r.server { Server::None => Value::Null, Server::Favorites => json!(FAVORITES), Server::Id(id) => json!(id.to_string()) };
    json!({"guildId": server, "channelId": r.channel.map(|c| c.to_string())}).to_string()
}

fn from_json(text: &str) -> Option<Record> {
    let v: Value = serde_json::from_str(text).ok()?;
    let server = match v.get("guildId")? {
        Value::Null => Server::None,
        Value::String(s) if s == FAVORITES => Server::Favorites,
        s => Server::Id(s.as_str()?.parse().ok()?),
    };
    Some(Record { server, channel: v["channelId"].as_str().and_then(|c| c.parse().ok()) })
}

#[derive(Default)]
struct State {
    on: bool,
    /// What was last saved, and where the window is.
    saved: Option<Record>,
    here: Option<Record>,
    loaded: bool,
    /// The account the window was last seen showing.
    account: u64,
    /// The way back being tried: its number. While there is one, nothing is saved.
    going: Option<u32>,
    ways: u32,
    /// (client, its PlaceModel, the model's Context).
    models: Vec<(u64, u64, [u64; 5])>,
}

static STATE: Mutex<State> = Mutex::new(State { on: false, saved: None, here: None, loaded: false, account: 0, going: None, ways: 0, models: Vec::new() });
/// [`GUARDS`] in this process, 0 until installed.
static AT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn state() -> MutexGuard<'static, State> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }

fn file() -> Option<std::path::PathBuf> {
    if cfg!(test) { return None; }
    Some(crate::data_dir()?.join("plugin-data/KeepCurrentChannel.json"))
}

fn save(s: &mut State, record: Record) {
    if s.saved == Some(record) { return; }
    s.saved = Some(record);
    let Some(path) = file() else { return };
    if let Err(e) = write(&path, record) { crate::log(&format!("KeepCurrentChannel: not saved: {e}")); }
}

/// Written beside it, then moved into place: a crash halfway leaves the last channel saved.
fn write(path: &std::path::Path, record: Record) -> std::io::Result<()> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
    let half = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&half, to_json(record))?;
    std::fs::rename(half, path)
}

fn load(s: &mut State) {
    if s.loaded { return; }
    s.loaded = true;
    s.saved = file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| from_json(&t));
}

pub fn set(on: bool) {
    let mut s = state();
    if std::mem::replace(&mut s.on, on) == on { return; }
    if !on { s.going = None; return; }
    load(&mut s);
    // Switched on in a running Discord: this is where you are; nothing moves.
    if let Some(here) = s.here { save(&mut s, here); }
}

impl State {
    /// Starts a way back to what is saved; its number.
    fn start_going(&mut self) -> Option<u32> {
        if !self.on || self.saved.is_none() { return None; }
        self.ways += 1;
        self.going = Some(self.ways);
        self.going
    }

    /// The window draws `account` now (0: not known). A way back, if that's a switch.
    fn shows(&mut self, account: u64) -> Option<u32> {
        if account == 0 || account == self.account { return None; }
        if std::mem::replace(&mut self.account, account) == 0 { return None; }
        self.start_going()
    }

    /// A client put a place on screen. A way back, if one starts with this. Only
    /// the account the window draws is saved: a switch puts places before the
    /// new account is drawn, and those mustn't replace what to go back to.
    fn put(&mut self, account: u64, place: Record) -> Option<u32> {
        let first = self.here.is_none();
        if self.account == 0 { self.account = account; }
        let shown = account == self.account;
        if shown { self.here = Some(place); }
        // The first place of this run: Discord has just started.
        let way = if first { self.start_going() } else { None };
        if shown && self.on && self.going.is_none() { save(self, place); }
        way
    }
}

fn begin(way: Option<u32>) {
    if let Some(way) = way { crate::send_wait::on_main_after(PAUSE * 2, Box::new(move || go(way, TRIES))); }
}

/// From `server_folders.rs`'s probe: `PlaceModel` `model` puts `place` on screen.
pub fn placed(model: u64, place: u64, cx: u64) {
    let words = |at: u64, n: usize| safe_read(at, n * 8).map(|b| b.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect::<Vec<_>>());
    let (Some(p), Some(c), Some(client)) = (words(place, 3), words(cx, 5), words(model + MODEL_CLIENT, 1)) else { return };
    let Some(record) = record_of([p[0], p[1], p[2]]) else { return };
    let client = client[0];
    let account = crate::gateway::account_of(client).unwrap_or(0);
    let way = {
        let mut s = state();
        load(&mut s);
        s.models.retain(|m| m.0 != client);
        s.models.push((client, model, [c[0], c[1], c[2], c[3], c[4]]));
        s.put(account, record)
    };
    begin(way);
}

/// From `gateway::screen_seen`, in a draw: the window draws with this client.
pub fn screen(client: u64) {
    let Some(account) = crate::gateway::account_of(client) else { return };
    let way = state().shows(account);
    begin(way);
}

/// Tries to go back; on the main queue, outside any update.
fn go(way: u32, left: u32) {
    let (to, model) = {
        let s = state();
        if !s.on || s.going != Some(way) { return; }
        let client = crate::gateway::screen_account().and_then(crate::gateway::client_of);
        (s.saved, client.and_then(|c| s.models.iter().find(|m| m.0 == c).copied()))
    };
    let arrived = match (to, model) {
        // Nothing to go to: Vencord stays where Discord is.
        (None, _) | (Some(Record { server: Server::None | Server::Id(_), channel: None }), _) => Ok(()),
        (Some(to), Some((_, model, cx))) => open(model, cx, to),
        (Some(_), None) => Err("the account on screen has put no place there yet"),
    };
    if arrived.is_err() && left > 1 {
        crate::send_wait::on_main_after(PAUSE, Box::new(move || go(way, left - 1)));
        return;
    }
    let mut s = state();
    if s.going == Some(way) { s.going = None; }
    match arrived {
        Ok(()) => crate::log("KeepCurrentChannel: done"),
        Err(e) => crate::log(&format!("KeepCurrentChannel: left as it is: {e}")),
    }
}

/// Asks the model to go to `to`; why not, if it can't (yet).
fn open(model: u64, cx: [u64; 5], to: Record) -> Result<(), &'static str> {
    let at = AT.each_ref().map(|a| a.load(Ordering::Relaxed) as usize);
    if at.contains(&0) { return Err("Vinny can't reach Discord's way to a channel"); }
    let app = cx[0];
    // SAFETY: the main queue; the model is the one the App still has under this id.
    if unsafe { crate::question::entity(app, cx[1]) }.is_none_or(|(data, _)| data != model) { return Err("the window's place is gone"); }
    let mut arrived = false;
    let updated = unsafe {
        crate::question::with_entity(app, [cx[1], cx[2], cx[3], cx[4]], &mut |model, cx| {
            // SAFETY: the functions checked by `install`, with the model leased and its Context.
            arrived = match (to.server, to.channel) {
                (Server::Favorites, _) => {
                    let favorites: unsafe extern "C-unwind" fn(u64, u64, *const [u64; 5]) -> bool = std::mem::transmute(at[2]);
                    favorites(model, 0, cx);
                    true
                }
                (Server::None, Some(channel)) => {
                    let dm: unsafe extern "C-unwind" fn(u64, u64, u64, u64, *const [u64; 5]) -> bool = std::mem::transmute(at[0]);
                    dm(model, channel, 0, 0, cx)
                }
                (Server::Id(server), Some(channel)) => {
                    let thread: unsafe extern "C-unwind" fn(u64, u64, u64, *const [u64; 5]) -> bool = std::mem::transmute(at[1]);
                    let in_server: unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, *const [u64; 5]) -> bool = std::mem::transmute(at[3]);
                    thread(model, server, channel, cx) || in_server(model, server, channel, 0, 0, cx)
                }
                _ => true,
            };
        })
    };
    updated?;
    if arrived { Ok(()) } else { Err("the channel isn't there for this account") }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match GUARDS.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Finds the four functions. Patches nothing: the probe is `server_folders.rs`'s.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    if !crate::server_folders::installed() { return Err("Vinny isn't following where the window is".into()); }
    for (at, range) in AT.iter().zip(GUARDS) { at.store(m.text_base + slide + range.0, Ordering::Relaxed); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DM: Record = Record { server: Server::None, channel: Some(5) };
    const IN_SERVER: Record = Record { server: Server::Id(1), channel: Some(2) };

    #[test]
    fn a_save_that_fails_leaves_the_last_one() {
        let dir = std::env::temp_dir().join(format!("vinny-keep-channel-{}", std::process::id()));
        let path = dir.join("KeepCurrentChannel.json");
        write(&path, DM).unwrap();
        // The file beside it can't be written: what was saved is untouched.
        let half = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::create_dir(&half).unwrap();
        assert!(write(&path, IN_SERVER).is_err());
        assert_eq!(from_json(&std::fs::read_to_string(&path).unwrap()), Some(DM));
        std::fs::remove_dir(&half).unwrap();
        write(&path, IN_SERVER).unwrap();
        assert_eq!(from_json(&std::fs::read_to_string(&path).unwrap()), Some(IN_SERVER));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn places_and_the_saved_record() {
        assert_eq!(record_of([4, 5, 0]), Some(DM));
        assert_eq!(record_of([6, 1, 2]), Some(IN_SERVER));
        assert_eq!(record_of([3, 9, 9]), Some(Record { server: Server::None, channel: None }));
        assert_eq!((record_of([2, 0, 0]), record_of([0, 0, 0])), (None, None));
        for r in [DM, IN_SERVER, record_of([7, 0, 3]).unwrap(), record_of([5, 1, 0]).unwrap(), record_of([3, 0, 0]).unwrap()] {
            assert_eq!(from_json(&to_json(r)), Some(r));
        }
        assert_eq!(from_json("{}"), None);
    }

    #[test]
    fn a_start_and_a_switch_go_back_without_saving_over_it() {
        let home = record_of([3, 0, 0]).unwrap();
        let mut s = State { on: true, saved: Some(IN_SERVER), ..State::default() };
        assert_eq!(s.put(10, home), Some(1), "Discord has just started");
        assert_eq!(s.put(10, DM), None);
        assert_eq!(s.saved, Some(IN_SERVER), "still going back");
        s.going = None;
        assert_eq!(s.put(10, DM), None);
        assert_eq!(s.saved, Some(DM));
        assert_eq!((s.put(20, home), s.put(0, home)), (None, None));
        assert_eq!(s.saved, Some(DM), "not the account on screen yet");
        assert_eq!(s.shows(20), Some(2), "another account");
        assert_eq!(s.shows(20), None);
        assert_eq!((s.put(20, home), s.saved), (None, Some(DM)));
        let mut off = State { saved: Some(IN_SERVER), ..State::default() };
        assert_eq!((off.put(10, DM), off.put(20, home)), (None, None));
        assert_eq!(off.saved, Some(IN_SERVER));
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        check(&m).unwrap();
    }
}
