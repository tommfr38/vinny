//! Chosen games and activities stay out of your status (Vencord's IgnoreActivities).
//!
//! Research: `vault/Research/IgnoreActivities.md`. Discord has one function that puts your
//! presence together: for the gateway (IDENTIFY and op 3) and for what it shows of you itself.
//! It drops the activities you hid in Discord's own settings with [`RETAIN`]; Vinny drops its
//! own just before that, from the same list. After a change Discord is asked to look at its
//! presence again, as its status menu does; it sends only if something changed.
//!
//! On Discord's Registered Games page each game gets an eye beside it ([`ROW`]).

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use vinny::plugins::ignore_activities::{self as rules, Ignored, Rules, IDS, IGNORED, NAME};
use vinny_hook::inline::safe_read;

use crate::composer::themed;
use crate::overlay::{lock, word};
use crate::settings_page::Element;
use crate::ui;

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `(&mut Vec<activity>, &&state)`: drops the activities Discord itself hides. Probed.
const RETAIN: Range = (0xdcf3338, 0xdcf3448, 0x71bf462228edb751);
/// Relied on: its only caller, which makes the presence, and what it asks about each activity.
const PRESENCE: Range = (0xe157b68, 0xe157ca0, 0x99d500cb1a6fdca3);
const HIDDEN: Range = (0xe0dfd34, 0xe0dff48, 0x839c9e32a08c6901);
/// `(&activity)`: drops one in place.
const DROP: Range = (0xdd40874, 0xdd40cb0, 0x0c594c01bdff2bab);
/// `(out, &store, whether to send anyway, 0)`: makes the presence again and sends it if it
/// changed. Out begins with -1 when it worked.
const REFRESH: Range = (0xbc147ec, 0xbc14cc8, 0x364797c2a1955c22);
/// Frees such an `out`, when it is an error.
const FREE_ERROR: Range = (0xb9cbbac, 0xb9cbff0, 0x94538c34581b490a);
const PRESENCE_GUARDS: [Range; 6] = [RETAIN, PRESENCE, HIDDEN, DROP, REFRESH, FREE_ERROR];
/// `(page, place, &game, whether it is the current one, window, app) -> element` through x8: a
/// row of the Registered Games page.
const ROW: Range = (0x195f3c, 0x198464, 0x9791bf91d12e216d);
/// Relied on: makes the page's games, so says which field is which.
const ROW_GAME: Range = (0xc9bc854, 0xc9bcd80, 0x8b4524fbcae26764);

/// An activity in the list.
const ACTIVITY: usize = 0x190;
const APP: usize = 0x0;
const ACTIVITY_NAME: usize = 0x128;
const KIND: usize = 0x18a;
/// A game of the page: its application's id (option), Discord's key of it, its name.
const GAME_ID: u64 = 0x0;
const GAME_KEY: u64 = 0x10;
const GAME_NAME: u64 = 0x28;

static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
/// What to hide; `None` while the plugin is off. Read while Discord holds a lock of its own
/// ([`starts`]), so nothing of Discord's may run while this is held.
static RULES: Mutex<Option<Rules>> = Mutex::new(None);
/// The settings changed by a press: don't wait to look.
static NOW: AtomicBool = AtomicBool::new(false);
/// Discord has to look at its presence again.
static DUE: AtomicBool = AtomicBool::new(false);

pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    NOW.store(true, Ordering::Relaxed);
    again();
}

fn again() { crate::window_refresh::soon(crate::message_row::any_app().unwrap_or(0)); }

unsafe fn f<F: Copy>(at: Range) -> F {
    let at = (BASE.load(Ordering::Relaxed) + at.0) as usize;
    std::mem::transmute_copy(&at)
}

// ------------------------------------------------------------------ the settings

/// From Vinny's own thread, as often as it likes: follows the plugin's settings.
pub fn tick() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if BASE.load(Ordering::Relaxed) == 0 { return; }
    let mut last = lock(&LAST);
    if !NOW.swap(false, Ordering::Relaxed) && last.is_some_and(|l| l.elapsed() < Duration::from_secs(1)) { return; }
    *last = Some(Instant::now());
    drop(last);
    let new = ON.load(Ordering::Relaxed).then(|| Rules::read(|key| crate::native::text_setting(NAME, key), |key| crate::native::named_setting(NAME, key).unwrap_or(false)));
    {
        let mut now = lock(&RULES);
        if *now != new {
            *now = new;
            DUE.store(true, Ordering::Relaxed);
        }
    }
    // Before an account is on screen there is nobody to ask for; its first presence is made
    // with the rules above.
    if DUE.load(Ordering::Relaxed) && !crate::panel::stores().is_empty() {
        DUE.store(false, Ordering::Relaxed);
        crate::send_wait::on_main(Box::new(|| unsafe { refresh() }));
    }
}

/// On Discord's main thread, with nothing locked.
unsafe fn refresh() {
    let refresh: unsafe extern "C-unwind" fn(*mut [u64; 64], *const u64, u64, u64) = f(REFRESH);
    let free: unsafe extern "C-unwind" fn(*mut [u64; 64]) = f(FREE_ERROR);
    for store in crate::panel::stores() {
        if crate::gateway::account_of(store).is_none() { continue; }
        let mut out = [0u64; 64];
        refresh(&mut out, &store, 0, 0);
        if out[0] as u32 != u32::MAX {
            free(&mut out);
            crate::log("IgnoreActivities: Discord didn't look at your status again; it follows at its next change");
        }
    }
}

// ------------------------------------------------------------------ the presence

/// Takes what `hides` says out of a list of `size`-byte things, as `Vec::retain` does; `drop`
/// is called on each. The new length.
unsafe fn take_out(at: *mut u8, len: usize, size: usize, hides: impl Fn(*const u8) -> bool, drop: impl Fn(*mut u8)) -> usize {
    // Decided for all first, so nothing can go wrong halfway.
    let gone: Vec<bool> = (0..len).map(|i| hides(at.add(i * size))).collect();
    let mut kept = 0;
    for (i, gone) in gone.into_iter().enumerate() {
        let this = at.add(i * size);
        if gone { drop(this); continue; }
        if kept != i { std::ptr::copy_nonoverlapping(this, at.add(kept * size), size); }
        kept += 1;
    }
    kept
}

/// Name, kind and application of an activity.
unsafe fn hidden(rules: &Rules, activity: *const u8) -> bool {
    let app = (activity.add(APP) as *const [u64; 2]).read();
    let [name, len] = (activity.add(ACTIVITY_NAME) as *const [u64; 2]).read();
    let kind = activity.add(KIND).read();
    // The text of an `Arc<str>`, after its two counts.
    let name = if name == 0 || len > 0x1000 { "" } else { std::str::from_utf8(std::slice::from_raw_parts((name + 16) as *const u8, len as usize)).unwrap_or("") };
    rules.hides(kind, (app[0] & 1 != 0).then_some(app[1]), name)
}

extern "C" fn starts(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| unsafe {
        let Some(rules) = lock(&RULES).clone() else { return };
        let list = (*regs)[0] as *mut [u64; 3];
        let [_, at, len] = *list;
        // Discord has a handful of activities at most.
        if at == 0 || len == 0 || len > 64 { return; }
        let drop: unsafe extern "C-unwind" fn(*mut u8) = f(DROP);
        (*list)[2] = take_out(at as *mut u8, len as usize, ACTIVITY, |a| hidden(&rules, a), |a| drop(a)) as u64;
    });
}

// ------------------------------------------------------------------ the eyes

const TAG: u64 = 0x4947_4e41_0000_0000;
/// The games with an eye so far; an eye's action is its game's place here.
static EYES: Mutex<Vec<Ignored>> = Mutex::new(Vec::new());

pub(crate) fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// An eye was pressed.
pub(crate) fn clicked(action: u64) {
    let Some(game) = lock(&EYES).get((action & 0xffff_ffff) as usize).cloned() else { return };
    crate::native::set_text_setting(NAME, IGNORED, rules::toggled(&crate::native::text_setting(NAME, IGNORED), &game));
    NOW.store(true, Ordering::Relaxed);
    again();
}

fn action_of(game: &Ignored) -> u64 {
    let mut eyes = lock(&EYES);
    let at = eyes.iter().position(|g| g == game).unwrap_or_else(|| { eyes.push(game.clone()); eyes.len() - 1 });
    TAG | at as u64
}

unsafe fn eye(game: &Ignored, ignored: bool) -> ui::Div {
    let mut eye = crate::overlay::pressable(action_of(game));
    ui::style(&mut eye).padding(4.0).pointing_hand().keep_size();
    let (file, colour) = if ignored {
        ("icons/EyeSlash.svg", themed("status-danger", ui::Color(0.99, 0.7, 0.55, 1.0)))
    } else {
        ("icons/Eye.svg", themed("interactive-icon-default", ui::Color(0.0, 0.0, 0.7, 1.0)))
    };
    ui::add_icon(&mut eye, file, 24.0, colour);
    eye
}

/// Under the plugin's settings: the games that are ignored. One that isn't on Discord's page any
/// more can be shown again here.
///
/// # Safety
/// From a draw, on Discord's UI thread.
pub(crate) unsafe fn settings_list() -> ui::Div {
    use crate::question::line;
    let mut block = ui::column(8.0);
    ui::style(&mut block).width_fraction(1.0);
    line(&mut block, "Ignored activities", |s| { s.medium().text_size(16.0); });
    let list = rules::ignored(&crate::native::text_setting(NAME, IGNORED));
    if list.is_empty() { line(&mut block, "None. Press the eye beside a game in Discord's Registered Games to ignore it.", |s| { s.text_size(14.0); }); }
    for game in &list {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().center().gap(8.0).width_fraction(1.0);
        let mut words = ui::column(0.0);
        ui::style(&mut words).width_fraction(1.0);
        ui::add_text(&mut words, crate::settings_page::transient(&game.name));
        ui::add_div(&mut row, words);
        ui::add_div(&mut row, eye(game, true));
        ui::add_div(&mut block, row);
    }
    block
}

/// "Import CustomRPC ID", and what came of it.
static IMPORTED: Mutex<Option<&'static str>> = Mutex::new(None);
pub(crate) fn import_button() -> crate::drive::Button {
    crate::drive::Button { label: "Import CustomRPC ID", enabled: true, danger: false, line: lock(&IMPORTED).map(String::from) }
}
pub(crate) fn import() {
    let said = match rules::with_id(&crate::native::text_setting(NAME, IDS), &crate::native::text_setting("CustomRPC", "appID")) {
        Ok(list) => { crate::native::set_text_setting(NAME, IDS, list); None }
        Err(why) => Some(why),
    };
    *lock(&IMPORTED) = said;
    NOW.store(true, Ordering::Relaxed);
}

thread_local! {
    /// The row being made: where its element goes, and its game.
    static MAKING: Cell<Option<(u64, Ignored)>> = const { Cell::new(None) };
}

fn string(at: u64) -> Option<String> {
    let (ptr, len) = (word(at + 8)?, word(at + 16)?);
    if len == 0 || len > 0x1000 { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

fn game_of(at: u64) -> Option<Ignored> {
    let id = if word(at + GAME_ID)? & 1 != 0 { word(at + GAME_ID + 8)?.to_string() } else { string(at + GAME_KEY)? };
    Some(Ignored { id, name: string(at + GAME_NAME)? })
}

extern "C" fn row_starts(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| {
        let regs = unsafe { *regs };
        MAKING.set(if ON.load(Ordering::Relaxed) && ui::enabled() { game_of(regs[2]).map(|g| (regs[8], g)) } else { None });
    });
}

extern "C" fn row_done(_: u64, _: *const [u64; 9]) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        let Some((out, game)) = MAKING.take() else { return };
        let ignored = rules::ignored(&crate::native::text_setting(NAME, IGNORED)).iter().any(|g| g.id == game.id);
        let mut row = ui::div();
        ui::style(&mut row).flex_row().center().gap(8.0).width_fraction(1.0);
        let eye = eye(&game, ignored);
        let mut theirs = ui::div();
        ui::style(&mut theirs).grow().can_shrink();
        // Discord's row moves into Vinny's, which takes its place.
        let out = out as *mut Element;
        ui::add_element(&mut theirs, out.read());
        ui::add_div(&mut row, theirs);
        ui::add_div(&mut row, eye);
        out.write(ui::finish(row));
    }));
}

// ------------------------------------------------------------------ install

fn check(m: &vinny_hook::macho::MachO, ranges: &[Range]) -> Result<(), String> {
    match ranges.iter().find(|r| crate::settings_menu::section_hash(m, **r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Hooks what makes your presence, and the rows of the Registered Games page. The first is what
/// counts: without it there are no eyes either.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m, &PRESENCE_GUARDS)?;
    let at = |range: Range| (m.text_base + slide + range.0) as usize;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let hooked = unsafe { vinny_hook::inline::probe(at(RETAIN), 0, starts) }.inspect_err(|_| BASE.store(0, Ordering::Relaxed))?;
    std::mem::forget(hooked);
    match check(m, &[ROW, ROW_GAME]).and_then(|()| unsafe { vinny_hook::inline::around(at(ROW), 0, row_starts, row_done) }) {
        Ok(hook) => std::mem::forget(hook),
        Err(e) => crate::log(&format!("IgnoreActivities: no eyes beside registered games: {e}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_ones_are_dropped_and_the_rest_moves_up() {
        for (hide, left) in [(vec![], vec![1u64, 2, 3, 4]), (vec![1, 3], vec![2, 4]), (vec![4], vec![1, 2, 3]), (vec![1, 2, 3, 4], vec![])] {
            let mut list = [1u64, 2, 3, 4];
            let dropped = std::cell::RefCell::new(vec![]);
            let len = unsafe { take_out(list.as_mut_ptr() as *mut u8, 4, 8, |a| hide.contains(&*(a as *const u64)), |a| dropped.borrow_mut().push(*(a as *const u64))) };
            assert_eq!((&list[..len], dropped.into_inner()), (&left[..], hide));
        }
    }

    #[test]
    fn an_activity_is_read_where_discord_keeps_it() {
        let mut text = [0u8; 21];
        text[16..].copy_from_slice(b"Chess");
        let mut activity = [0u64; ACTIVITY / 8];
        activity[ACTIVITY_NAME / 8] = text.as_ptr() as u64;
        activity[ACTIVITY_NAME / 8 + 1] = 5;
        let by_name = Rules::read(|key| if key == IGNORED { rules::toggled("", &Ignored { id: "/a:Chess".into(), name: "Chess".into() }) } else { String::new() }, |_| false);
        let listens = Rules::read(|_| String::new(), |key| key == "ignoreListening");
        let at = activity.as_mut_ptr() as *mut u8;
        unsafe {
            assert!(hidden(&by_name, at) && !hidden(&listens, at));
            *at.add(KIND) = 2;
            assert!(!hidden(&by_name, at) && hidden(&listens, at));
            (at as *mut [u64; 2]).write([1, 77]);
            *at.add(KIND) = 0;
            assert!(!hidden(&by_name, at), "it has an id, so its name doesn't count");
        }
    }

    #[test]
    fn a_rows_game_goes_by_its_id_or_its_key() {
        let texts = ["/a:Chess", "Chess"].map(|t| [0, t.as_ptr() as u64, t.len() as u64]);
        let mut row = [0u64; 0x98 / 8];
        row[2..5].copy_from_slice(&texts[0]);
        row[5..8].copy_from_slice(&texts[1]);
        let at = row.as_ptr() as u64;
        assert!(game_of(at) == Some(Ignored { id: "/a:Chess".into(), name: "Chess".into() }));
        row[..2].copy_from_slice(&[1, 77]);
        assert!(game_of(row.as_ptr() as u64) == Some(Ignored { id: "77".into(), name: "Chess".into() }));
        assert!(game_of(8).is_none());
    }

    #[test]
    fn its_presses_are_its_own() {
        let game = Ignored { id: "1".into(), name: "A".into() };
        assert_eq!(action_of(&game), action_of(&game));
        assert!(owns(action_of(&game)) && !crate::auto_dnd::owns(TAG) && !owns(3));
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        check(&m, &PRESENCE_GUARDS).unwrap();
        check(&m, &[ROW, ROW_GAME]).unwrap();
        for hooked in [RETAIN, ROW] { vinny_hook::points::hookable(&m, m.text_base + hooked.0).unwrap(); }
    }
}
