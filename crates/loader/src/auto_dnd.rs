//! Your status while a game runs (Vencord's AutoDNDWhilePlaying).
//!
//! Research: `vault/Research/AutoDNDWhilePlaying.md`. Every two seconds Discord is asked
//! which game it counts as played now, as its Registered Games page asks it; what follows is
//! [`Account::step`]. The status is set as Discord's own status menu sets it.
//!
//! The status is a setting of the account, so what it was is kept in
//! `plugin-data/AutoDNDWhilePlaying.json` until it is put back: when the game stops, when the
//! plugin is switched off, when another account comes on screen, or (after a quit in the middle of
//! a game) at the next start.

#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use vinny::plugins::auto_dnd_while_playing::{self as games, Game, NAME, RULES, STATUS, STATUSES};

use crate::overlay::lock;
use crate::ui;

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `(&store, place) -> status`: the account's own status setting (0 online, 1 idle, 2 do not
/// disturb, 3 invisible).
const STATUS_OF: Range = (0xb7f37cc, 0xb7f3980, 0x7b500916cbeea36b);
/// `(&store, &0, place) -> (whether, when in ms)`: when the status ends.
const EXPIRY_OF: Range = (0xb7d9564, 0xb7d9730, 0x677c43475322b6cd);
/// `(out, &store, status, whether it ends, after how many ms, null)`: what the status menu calls.
const SET: Range = (0xbb9e1b0, 0xbb9e828, 0x08168d531890e069);
/// What Discord's Registered Games page asks: `(&store) -> game`, the one running now (first word
/// 2: none), and `(&store, whether to leave that one out) -> Vec` of the registered ones. Discord's
/// longer lists of running and seen programs have some it doesn't count as games.
const CURRENT: Range = (0xbc01cdc, 0xbc01e14, 0x1f57b4b14f6ce6e0);
const REGISTERED: Range = (0xbbffcdc, 0xbbffda0, 0xd7b8549e0c4b84c8);
/// Drop such a game, and such a `Vec`.
const FREE_GAME: Range = (0xa75fcd4, 0xa75fea8, 0xba785a7a34b4b620);
const FREE: Range = (0xc9a638c, 0xc9a63d8, 0x045515f1c00552dd);
/// Makes a registered game: says which field is which.
const REGISTERED_GAME: Range = (0xc9bc854, 0xc9bcd80, 0x8b4524fbcae26764);
/// Makes a game's key out of its path and name: says which field is which.
const KEY: Range = (0xc9b1f68, 0xc9b2040, 0xfef7fd45dca5440b);
const GUARDS: [Range; 9] = [STATUS_OF, EXPIRY_OF, SET, CURRENT, REGISTERED, FREE_GAME, FREE, REGISTERED_GAME, KEY];

/// Where Discord's own calls say they are (`&'static Location`).
const STATUS_PLACE: u64 = 0x1a560ab0;
const EXPIRY_PLACE: u64 = 0x1a560a98;

/// The running game, and a registered one. Both begin with the application's id (option).
const GAME: usize = 0x108;
const GAME_NAME: u64 = 0x48;
const GAME_PATH: u64 = 0x60;
const ENTRY: u64 = 0x88;
const ENTRY_NAME: u64 = 0x28;
const ENTRY_PATH: u64 = 0x40;
const NO_GAME: u64 = 2;

const INVISIBLE: u8 = 3;
const EVERY: Duration = Duration::from_secs(2);
/// An account's settings are trusted this long after it is first seen signed in.
const SETTLED: Duration = Duration::from_secs(5);
/// How long Discord has to show the status it was given; and how long to wait after it refused.
const SHOWS_WITHIN: Duration = Duration::from_secs(10);
const AFTER_REFUSAL: Duration = Duration::from_secs(60);

static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed) }

// ------------------------------------------------------------------ what to do

/// A status, and when it ends (ms since 1970).
#[derive(Clone, Copy, PartialEq, Debug)]
struct Status { status: u8, until: Option<u64> }

/// The status to put back, and the one a game put there.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Override { original: Status, applied: u8 }

/// One account's state. `target`: what the games ask for.
struct Account { id: u64, target: Option<u8>, changed: Option<Override>, before: Option<(Status, Instant)>, wait: Option<Instant> }

impl Account {
    fn new(id: u64) -> Account { Account { id, target: None, changed: None, before: None, wait: None } }

    /// What to set now (status, how long in ms), as Vencord decides it; the state is then as if
    /// it was set. A status you chose yourself during a game stays until the game stops or the
    /// games ask for something else.
    fn step(&mut self, target: Option<u8>, now: Status, clock_ms: u64) -> Option<(u8, Option<u64>)> {
        if self.changed.is_some_and(|c| now != Status { status: c.applied, until: None }) { self.changed = None; }
        if self.target == target { return None; }
        self.target = target;
        if self.changed.is_none() && (target.is_none() || now.status == INVISIBLE) { return None; }
        if target == Some(now.status) && now.until.is_none() { return None; }
        let original = self.changed.map_or(now, |c| c.original);
        match target {
            Some(applied) => { self.changed = Some(Override { original, applied }); Some((applied, None)) }
            None => {
                self.changed = None;
                Some(match original.until {
                    Some(until) if until <= clock_ms => (0, None),
                    until => (original.status, until.map(|u| u - clock_ms)),
                })
            }
        }
    }
}

fn to_json(accounts: &[Account]) -> Value {
    accounts.iter().filter_map(|a| a.changed.map(|c| json!({"account": a.id.to_string(), "status": c.original.status, "until": c.original.until, "applied": c.applied}))).collect()
}

fn from_json(saved: &Value) -> Vec<Account> {
    let status = |v: &Value| v.as_u64().filter(|&s| s <= 3).map(|s| s as u8);
    saved.as_array().into_iter().flatten().filter_map(|v| {
        let applied = status(&v["applied"])?;
        let changed = Override { original: Status { status: status(&v["status"])?, until: v["until"].as_u64() }, applied };
        Some(Account { target: Some(applied), changed: Some(changed), ..Account::new(v["account"].as_str()?.parse().ok()?) })
    }).collect()
}

// ------------------------------------------------------------------ Discord

unsafe fn f<F: Copy>(at: Range) -> F {
    let at = (BASE.load(Ordering::Relaxed) + at.0) as usize;
    std::mem::transmute_copy(&at)
}

/// The account's status. `store`: an `Arc` that is kept alive (`panel.rs`).
unsafe fn read(store: u64) -> Option<Status> {
    let base = BASE.load(Ordering::Relaxed);
    let status: unsafe extern "C-unwind" fn(*const u64, u64) -> u8 = f(STATUS_OF);
    let expiry: unsafe extern "C-unwind" fn(*const u64, *const u8, u64) -> [u64; 2] = f(EXPIRY_OF);
    let status = status(&store, base + STATUS_PLACE);
    let [some, until] = expiry(&store, &0, base + EXPIRY_PLACE);
    (status <= 3).then_some(Status { status, until: (some & 1 != 0 && until != 0).then_some(until) })
}

/// Sets the account's status; false if Discord refused.
unsafe fn write(store: u64, status: u8, for_ms: Option<u64>) -> bool {
    let set: unsafe extern "C-unwind" fn(*mut [u64; 32], *const u64, u8, u64, u64, u64) = f(SET);
    let mut out = [0u64; 32];
    set(&mut out, &store, status, for_ms.is_some().into(), for_ms.unwrap_or(0), 0);
    out[0] as u32 == u32::MAX
}

unsafe fn text(at: u64) -> Option<String> {
    let [ptr, len] = ((at + 8) as *const [u64; 2]).read();
    if ptr == 0 || len > 0x10000 { return None; }
    Some(String::from_utf8_lossy(std::slice::from_raw_parts(ptr as *const u8, len as usize)).into_owned())
}

unsafe fn game(at: u64, name: u64, path: u64) -> Option<Game> {
    let id = (at as *const [u64; 2]).read();
    Some(Game { id: (id[0] & 1 != 0).then_some(id[1]), path: text(at + path)?, name: text(at + name)? })
}

/// The game Discord says you play.
unsafe fn current(store: u64) -> Option<Game> {
    let get: unsafe extern "C-unwind" fn(*const u64) -> [u64; GAME / 8] = f(CURRENT);
    let free: unsafe extern "C-unwind" fn(*mut u64) = f(FREE_GAME);
    let mut now = get(&store);
    if now[0] == NO_GAME { return None; }
    let found = game(now.as_ptr() as u64, GAME_NAME, GAME_PATH);
    free(now.as_mut_ptr());
    found
}

/// The registered games.
unsafe fn registered(store: u64) -> Vec<Game> {
    let get: unsafe extern "C-unwind" fn(*const u64, u64) -> [u64; 3] = f(REGISTERED);
    let free: unsafe extern "C-unwind" fn(*mut [u64; 3]) = f(FREE);
    let mut vec = get(&store, 0);
    let found = (0..vec[2]).filter_map(|i| game(vec[1] + i * ENTRY, ENTRY_NAME, ENTRY_PATH)).collect();
    free(&mut vec);
    found
}

// ------------------------------------------------------------------ every two seconds

/// The accounts with something to keep. Only used on Discord's main thread.
static ACCOUNTS: Mutex<Option<Vec<Account>>> = Mutex::new(None);
/// Whether [`run`] has something to do while the plugin is off.
static LEFT: AtomicBool = AtomicBool::new(true);

/// From Vinny's own thread, as often as it likes.
pub fn tick() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if BASE.load(Ordering::Relaxed) == 0 || !(ON.load(Ordering::Relaxed) || LEFT.load(Ordering::Relaxed)) { return; }
    let mut last = lock(&LAST);
    if last.is_some_and(|l| l.elapsed() < EVERY) { return; }
    *last = Some(Instant::now());
    drop(last);
    crate::send_wait::on_main(Box::new(|| {
        if catch_unwind(AssertUnwindSafe(|| unsafe { run() })).is_err() {
            crate::log("AutoDNDWhilePlaying: a check failed; it stops until the next start");
            BASE.store(0, Ordering::Relaxed);
        }
    }));
}

fn data() -> Option<std::path::PathBuf> { if cfg!(test) { None } else { Some(crate::data_dir()?.join("plugin-data")) } }

fn save(accounts: &[Account]) -> bool {
    data().is_some_and(|dir| crate::native::write_data(&dir, NAME, &to_json(accounts)).is_ok())
}

/// The account of a client that is signed in, once its settings can be trusted.
fn signed_in(store: u64) -> Option<u64> {
    static FIRST: Mutex<Vec<(u64, u64, Instant)>> = Mutex::new(Vec::new());
    let known = crate::gateway::account_of(store);
    let mut first = lock(&FIRST);
    first.retain(|f| f.0 != store || Some(f.1) == known);
    let id = known?;
    let since = first.iter().find(|f| f.0 == store).map(|f| f.2).unwrap_or_else(|| { first.push((store, id, Instant::now())); Instant::now() });
    (since.elapsed() >= SETTLED).then_some(id)
}

unsafe fn run() {
    // Taken out: no lock is held while Discord's functions run.
    let mut accounts = lock(&ACCOUNTS).take().unwrap_or_else(|| {
        data().and_then(|dir| crate::native::read_data(&dir, NAME)).map(|v| from_json(&v)).unwrap_or_default()
    });
    let on = ON.load(Ordering::Relaxed);
    let store = crate::panel::store_on_screen();
    if let Some(me) = signed_in(store) {
        if on && !accounts.iter().any(|a| a.id == me) { accounts.push(Account::new(me)); }
        for i in 0..accounts.len() {
            let here = accounts[i].id == me;
            // An account no longer on screen gets its status back, while it is still signed in.
            let its = if here { Some(store) } else { crate::panel::stores().into_iter().find(|&s| signed_in(s) == Some(accounts[i].id)) };
            let Some(its) = its else { continue };
            let target = (on && here && games::applies(current(store).as_slice(), &crate::native::text_setting(NAME, RULES)))
                .then(|| wanted(&crate::native::text_setting(NAME, STATUS)));
            one(&mut accounts, i, its, target);
        }
    }
    accounts.retain(|a| a.changed.is_some() || on);
    LEFT.store(accounts.iter().any(|a| a.changed.is_some()), Ordering::Relaxed);
    *lock(&ACCOUNTS) = Some(accounts);
}

fn wanted(setting: &str) -> u8 { STATUSES.iter().position(|s| s.0 == setting).unwrap_or(2) as u8 }

unsafe fn one(accounts: &mut [Account], i: usize, store: u64, target: Option<u8>) {
    let Some(now) = read(store) else { return };
    let a = &mut accounts[i];
    if a.wait.is_some_and(|w| w.elapsed() < AFTER_REFUSAL) { return; }
    a.wait = None;
    // Discord may take a moment to show the status it was given.
    if a.before.is_some_and(|(before, at)| before == now && at.elapsed() < SHOWS_WITHIN) { return; }
    a.before = None;
    let (was_target, was) = (a.target, a.changed);
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let Some((status, for_ms)) = a.step(target, now, clock) else {
        if a.changed != was { save(accounts); }
        return;
    };
    // What to put back is on disk before anything changes; without it nothing does.
    let restoring = a.changed.is_none();
    if !restoring && !save(accounts) {
        crate::log("AutoDNDWhilePlaying: your status can't be written down, so it isn't changed");
        accounts[i] = Account { target, changed: was, ..Account::new(accounts[i].id) };
        return;
    }
    if write(store, status, for_ms) {
        accounts[i].before = Some((now, Instant::now()));
        crate::log(if restoring { "AutoDNDWhilePlaying: your status is back" } else { "AutoDNDWhilePlaying: a game runs: your status is changed" });
    } else {
        accounts[i] = Account { target: was_target, changed: was, wait: Some(Instant::now()), ..Account::new(accounts[i].id) };
        crate::log("AutoDNDWhilePlaying: Discord refused to change your status; asked again in a minute");
    }
    save(accounts);
}

// ------------------------------------------------------------------ "Game rules" in the settings

const TAG: u64 = 0x4155_5444_0000_0000;
const OPEN: u64 = TAG | 0x100_0000;
const RESET: u64 = TAG | 0x200_0000;
/// Plus the row's place in [`DRAWN`] times four, plus the choice.
const PICK: u64 = TAG | 0x300_0000;
const CHOICES: [(&str, &str); 3] = [("default", "Default"), ("set", "Set status"), ("block", "Block changes")];

static LIST_OPEN: AtomicBool = AtomicBool::new(false);
/// The rows as last drawn: (key, name).
static DRAWN: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub(crate) fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// A press or a button of the list.
pub(crate) fn clicked(action: u64, args: [u64; 3]) {
    match action & !0xff_ffff {
        OPEN => { LIST_OPEN.fetch_xor(true, Ordering::Relaxed); }
        RESET => crate::native::set_text_setting(NAME, RULES, String::new()),
        PICK => {
            let at = (action & 0xff_ffff) as usize;
            let row = lock(&DRAWN).get(at / 4).cloned();
            if let (Some((key, name)), Some(choice)) = (row, CHOICES.get(at % 4)) {
                crate::native::set_text_setting(NAME, RULES, games::with_rule(&crate::native::text_setting(NAME, RULES), &key, &name, choice.0));
            }
        }
        _ => return,
    }
    crate::settings_page::redraw(args);
}

/// Vencord's "Game rules". `search`: draws the search box and says what is typed in it.
///
/// # Safety
/// From a draw, on Discord's UI thread.
pub(crate) unsafe fn settings_list(search: impl FnOnce(&mut ui::Div) -> String) -> ui::Div {
    use crate::overlay::pressable;
    use crate::question::{ink, line, outline};
    use crate::settings_page::transient;
    let mut block = ui::column(12.0);
    ui::style(&mut block).width_fraction(1.0);
    let open = LIST_OPEN.load(Ordering::Relaxed);
    let mut head = pressable(OPEN);
    ui::style(&mut head).flex_row().center().gap(8.0).width_fraction(1.0);
    line(&mut head, "Game rules", |s| { s.medium().text_size(16.0); });
    ui::add_icon(&mut head, if open { "icons/ChevronSmallUp.svg" } else { "icons/ChevronSmallDown.svg" }, 16.0, ink());
    ui::add_div(&mut block, head);
    if !open { return block; }
    for text in [
        "By default, your status is changed for all games.",
        "\u{2022} If you set a game to \"Set status\", only games set to \"Set status\" will change your status.",
        "\u{2022} If you set a game to \"Block changes\", your status will not be changed while that game is running.",
    ] { line(&mut block, text, |s| { s.text_size(14.0); }); }
    let query = search(&mut block);
    let saved = crate::native::text_setting(NAME, RULES);
    if !saved.is_empty() { ui::add_button(&mut block, ui::secondary(ui::button("vinny-game-rules-reset", "Reset all", RESET))); }

    let store = crate::panel::store_on_screen();
    let seen = if BASE.load(Ordering::Relaxed) == 0 || store == 0 { Vec::new() } else {
        let mut all = registered(store);
        all.extend(current(store));
        all
    };
    // shortcut: 200 games at most are listed; the search finds the rest.
    let rows: Vec<_> = games::rows(&seen, &saved, &query).into_iter().take(200).collect();
    if rows.is_empty() {
        let query = query.trim();
        line(&mut block, if query.is_empty() { "Launch a game or add one to Registered Games to see it here." } else { transient(&format!("No games match \"{query}\"")) }, |s| { s.text_size(14.0); });
    }
    for (i, r) in (0u64..).zip(&rows) {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().center().gap(8.0).width_fraction(1.0).padding_sides(8.0, 12.0).radius(8.0).border(1.0, outline());
        let mut words = ui::column(0.0);
        ui::style(&mut words).width_fraction(1.0);
        ui::add_text(&mut words, transient(&r.name));
        if !r.registered { line(&mut words, "Not registered. Choose \"Default\" to remove this rule.", |s| { s.text_size(12.0).opacity(0.7); }); }
        ui::add_div(&mut row, words);
        for (c, (value, label)) in (0u64..).zip(CHOICES) {
            let mut chip = ui::div();
            ui::block_presses(&mut chip);
            ui::on_press(&mut chip, PICK | (i * 4 + c));
            let style = ui::style(&mut chip);
            style.padding_sides(4.0, 10.0).radius(999.0).border(1.0, outline()).text_size(12.0);
            if r.rule == value { style.background(outline()).bold(); }
            ui::add_text(&mut chip, label);
            ui::add_div(&mut row, chip);
        }
        ui::add_div(&mut block, row);
    }
    *lock(&DRAWN) = rows.into_iter().map(|r| (r.key, r.name)).collect();
    block
}

// ------------------------------------------------------------------ install

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match GUARDS.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Finds Discord's functions. Patches nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONLINE: Status = Status { status: 0, until: None };
    const DND: Status = Status { status: 2, until: None };

    #[test]
    fn a_game_changes_the_status_and_its_end_puts_it_back() {
        let mut a = Account::new(1);
        assert_eq!(a.step(None, ONLINE, 0), None);
        assert_eq!(a.step(Some(2), ONLINE, 0), Some((2, None)));
        assert_eq!(a.step(Some(2), DND, 0), None);
        assert_eq!(a.step(Some(1), DND, 0), Some((1, None)), "another status was chosen in the settings");
        assert_eq!(a.step(None, Status { status: 1, until: None }, 0), Some((0, None)), "the first one is what comes back");
        assert_eq!((a.target, a.changed), (None, None));
    }

    #[test]
    fn a_status_that_ends_goes_on_where_it_was() {
        let idle = Status { status: 1, until: Some(1000) };
        for (clock, back) in [(400, (1, Some(600))), (1000, (0, None))] {
            let mut a = Account::new(1);
            assert_eq!(a.step(Some(2), idle, 100), Some((2, None)));
            assert_eq!(a.step(None, DND, clock), Some(back));
        }
    }

    #[test]
    fn your_own_choice_wins() {
        let mut a = Account::new(1);
        assert_eq!(a.step(Some(2), Status { status: 3, until: None }, 0), None, "invisible stays");
        let mut a = Account::new(1);
        assert_eq!(a.step(Some(2), DND, 0), None, "already that");
        assert_eq!(a.step(None, DND, 0), None, "so nothing to put back");
        let mut a = Account::new(1);
        a.step(Some(2), ONLINE, 0);
        assert_eq!(a.step(Some(2), Status { status: 1, until: None }, 0), None, "changed by hand during the game");
        assert_eq!(a.step(None, Status { status: 1, until: None }, 0), None);
        a.step(Some(2), ONLINE, 0);
        assert_eq!(a.step(None, Status { status: 2, until: Some(9) }, 0), None, "the same status with an end is a choice too");
    }

    #[test]
    fn what_to_put_back_survives_a_restart() {
        let mut a = Account::new(7);
        a.step(Some(2), Status { status: 1, until: Some(50) }, 0);
        let mut back = from_json(&serde_json::from_str(&to_json(&[Account::new(8), a]).to_string()).unwrap());
        assert_eq!((back.len(), back[0].id), (1, 7));
        assert_eq!(back[0].step(Some(2), DND, 0), None, "the game still runs");
        assert_eq!(back[0].step(None, DND, 20), Some((1, Some(30))));
        assert!(from_json(&json!([{"account": "7", "status": 9, "applied": 2}, 3])).is_empty() && from_json(&Value::Null).is_empty());
    }

    #[test]
    fn numbers_and_names_agree() {
        assert_eq!(["online", "idle", "dnd", "invisible", "?"].map(wanted), [0, 1, 2, 3, 2]);
        assert!(owns(PICK | 799) && !owns(3) && !crate::tag_dialog::owns(OPEN) && !crate::question::owns(OPEN) && !crate::category_dialog::owns(OPEN));
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&data).unwrap()).unwrap();
    }
}
