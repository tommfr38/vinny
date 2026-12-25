//! What Vencord's ReadAllNotificationsButton and ServerListIndicators put above
//! the server list: "Read All", "14 ONLINE", "37 SERVERS". Either plugin works
//! without the other; with both off every row is drawn as Discord draws it.
//!
//! Research and hook recipe: `vault/Research/Server List.md`.
//!
//! Stable 2.0.102170 (`discord_desktop_guild_rail_view`) [V]:
//! - The server list is a list of rows, view+0x380 (address) and +0x388 (how
//!   many), 16 bytes each, the first word its kind: 0 is the Discord button, always
//!   first. `+0x1b7cddc` draws one row and gives back its element.
//! - The servers are at view+0x398 / +0x3a0, 0x48 bytes each: a server (first word
//!   -1, then the server) or a folder (a Vec of servers). A server's id is at +0x108.
//! - `+0x603e2e0` is what "Mark Folder As Read" runs for a folder's servers: it
//!   copies the ids, gathers what is unread itself and sends it. "Read All" is the
//!   same call with every server, so Discord sends its own requests, no more than
//!   for a folder holding them all.
//! - It wants a session: `+0x9586634` finds the view's (or none), `+0x9567020`
//!   names it, `+0x957ef20` finds it again by that name, or nothing if it is gone.
//!
//! Vencord adds its elements right after the Discord button, above unread DMs, so
//! they go in that button's row, below it.
//!
//! The list measures a row once and keeps its height, so a line that comes or goes
//! later would lie over the row below. When the lines change, Vinny has the list
//! forget that row's height with Discord's own function (`+0x9edb7b4`, by the row's
//! key: the first of view+0x360) and the windows drawn again. How far the list is
//! scrolled stays as it is.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::settings_page::Element;
use crate::ui::{self, Color};

type Range = (u64, u64, u64);

/// Draws one row. Replaced.
const ROW: Range = (0x1b7cddc, 0x1b8205c, 0x3209f525ffd9b7ed);
/// Called: a pixel size at the window's zoom, the view's session, its name, the
/// session of that name, and "mark these servers as read".
const SCALED: Range = (0x4c4c464, 0x4c4c490, 0x1c3b0715f1f0e373);
const SESSION: Range = (0x9586634, 0x9586808, 0x7a8d07fce818cc2b);
const NAME: Range = (0x9567020, 0x956704c, 0x5f19d91b9c525786);
const NAMED: Range = (0x957ef20, 0x957ef7c, 0x7f0fd06663b674ba);
const MARK_READ: Range = (0x603e2e0, 0x603e3f0, 0x6ecd967c4a320042);
/// Relied on: who builds the rows and draws them, how a row finds its session, and
/// what marking as read goes on to do.
const ROWS: Range = (0x1b84210, 0x1b88c5c, 0x1043a4a360787310);
const LIST: Range = (0x1b6b258, 0x1b6c4d0, 0x1c9cf182c26d8e70);
const ROW_SESSION: Range = (0x1bec70c, 0x1bec798, 0xbaadc7b8247419ba);
const SPAWN: Range = (0x6034c6c, 0x6034d7c, 0xa2179488aea7dfa5);
const GATHER: Range = (0x6056614, 0x6056b00, 0xbad8550d6f0f4406);
/// And for measuring the row again: the rail's draw, the rows' keys, and forgetting a height.
const RENDER: Range = (0x1b790dc, 0x1b7c5d0, 0x0c39a653888fe396);
const KEYS: Range = (0x1b59fe0, 0x1b5a15c, 0xb8f83986e62d0584);
const FORGET: Range = (0x9edb7b4, 0x9edbc48, 0x721b6c659d153a66);
const GUARDS: [Range; 14] = [RENDER, KEYS, FORGET, ROW, SCALED, SESSION, NAME, NAMED, MARK_READ, ROWS, LIST, ROW_SESSION, SPAWN, GATHER];

/// In the view: its rows and its servers, an address and a count each.
const ROWS_AT: usize = 0x380;
/// The keys of the list's rows, and the list itself: an `Rc<RefCell<…>>`.
const KEYS_AT: usize = 0x360;
const LIST_AT: usize = 0x370;
const SERVERS_AT: usize = 0x398;
/// A row of the Discord button.
const HOME: u32 = 0;
/// The first word of a server that is in no folder.
const NO_FOLDER: u64 = u64::MAX;
const ID: usize = 0x108;
/// More than anyone can be in: a longer list isn't one.
const MOST: usize = 1000;

/// Actions of this module's boxes ("RAIL").
const TAG: u64 = 0x5241_494c_0000_0000;
const READ_ALL: u64 = TAG | 1;
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

static HOOKED: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BASE: AtomicU64 = AtomicU64::new(0);
static APP: AtomicU64 = AtomicU64::new(0);

/// What plugins want above the servers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted { pub read_all: bool, pub friends: bool, pub servers: bool }
static WANTED: Mutex<Wanted> = Mutex::new(Wanted { read_all: false, friends: false, servers: false });

fn wanted() -> Wanted { *WANTED.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn set(new: Wanted) {
    let old = std::mem::replace(&mut *WANTED.lock().unwrap_or_else(|e| e.into_inner()), new);
    if old != new { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}

/// Another number of friends is online: drawn again if it is shown.
pub fn friends_changed() {
    if HOOKED.load(Ordering::Relaxed) && wanted().friends { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}

/// The servers on screen and the session they are of, from the last draw.
struct Shown { session: [u64; 2], servers: Vec<u64> }
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

/// One server or folder in the view.
#[repr(C)]
struct Entry([u64; 9]);

/// The ids of `entries`, each once.
unsafe fn ids(entries: &[Entry]) -> Vec<u64> {
    let id = |server: u64| unsafe { ((server as usize + ID) as *const u64).read() };
    let mut out = Vec::new();
    for e in entries {
        if e.0[0] == NO_FOLDER { if e.0[1] != 0 { out.push(id(e.0[1])); } continue; }
        if e.0[1] == 0 || e.0[2] as usize > MOST { continue; }
        out.extend(unsafe { std::slice::from_raw_parts(e.0[1] as *const u64, e.0[2] as usize) }.iter().filter(|&&s| s != 0).map(|&s| id(s)));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// What is above the servers in each view, by its lines' lengths: what its height goes by.
static LINES: Mutex<Vec<(u64, Vec<usize>)>> = Mutex::new(Vec::new());

/// Whether `lines` are other ones than `view` had. A view starts with none.
fn changed(all: &mut Vec<(u64, Vec<usize>)>, view: u64, lines: Vec<usize>) -> bool {
    let at = all.iter().position(|(v, _)| *v == view);
    let same = at.map_or(lines.is_empty(), |i| all[i].1 == lines);
    match at {
        _ if same => {}
        Some(i) if lines.is_empty() => { all.swap_remove(i); }
        Some(i) => all[i].1 = lines,
        None => all.push((view, lines)),
    }
    !same
}

/// The list and its first row's key.
unsafe fn first_row(view: *const u8) -> Option<(u64, u64)> {
    unsafe {
        let [keys, count] = (view.add(KEYS_AT) as *const [u64; 2]).read();
        let list = (view.add(LIST_AT) as *const u64).read();
        if keys == 0 || count == 0 || list == 0 { return None; }
        Some((list, (keys as *const u64).read()))
    }
}

/// Has the list measure its first row again. After this draw: the draw itself would
/// mark the row as measured. The list is held (an `Rc`: its count is the first word)
/// until then. Main thread.
unsafe fn measure_again(view: *const u8, app: u64) {
    unsafe {
        let Some((list, key)) = first_row(view) else { return };
        let holders = list as *mut u64;
        holders.write(holders.read() + 1);
        crate::send_wait::on_main(Box::new(move || {
            // Nobody is using it (its `RefCell`'s flag).
            if ((list + 0x10) as *const u64).read() == 0 {
                f::<unsafe extern "C-unwind" fn(u64, u64) -> bool>(FORGET)(list + 0x18, key);
            }
            // The last holder would have to free it; then it is left lying about.
            let holders = list as *mut u64;
            if holders.read() > 1 { holders.write(holders.read() - 1); }
            crate::window_refresh::soon(app);
        }));
    }
}

type Row = unsafe extern "C-unwind" fn(*const u8, usize, u64, u64, u64, u64, *const [u64; 2]) -> Element;

unsafe fn f<T: Copy>(range: Range) -> T {
    const { assert!(std::mem::size_of::<T>() == 8) };
    unsafe { std::mem::transmute_copy(&(BASE.load(Ordering::Relaxed) + range.0)) }
}

/// `text` for as long as Vinny runs, which Discord's text needs; each made once.
fn kept(text: String) -> &'static str {
    static ALL: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
    let mut all = ALL.lock().unwrap_or_else(|e| e.into_inner());
    all.get_or_insert_with(HashMap::new).entry(text).or_insert_with_key(|t| Box::leak(t.clone().into_boxed_str()))
}

/// The lines of the counter: friends first, as Vencord has them.
fn lines(wanted: Wanted, friends: Option<usize>, servers: usize) -> Vec<String> {
    let friends = friends.filter(|_| wanted.friends).map(|n| format!("{n} ONLINE"));
    friends.into_iter().chain(wanted.servers.then(|| format!("{servers} SERVERS"))).collect()
}

const GREY: Color = Color(0.0, 0.0, 0.7, 1.0);
const WHITE: Color = Color(0.0, 0.0, 0.9, 1.0);

/// A line in the middle of the server list's width.
unsafe fn line(text: &'static str, size: f32, height: f32, colour: Color) -> ui::Div {
    unsafe {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().justify_center().center().width_fraction(1.0).height(height).text_size(size).text_color(colour);
        ui::add_text(&mut row, text);
        row
    }
}

/// "Read All". A box's hover style doesn't reach the text in it, so there are two of
/// them, and the one with the line under it shows while the mouse is on the button.
unsafe fn read_all(scaled: unsafe extern "C-unwind" fn(f32) -> f32) -> ui::Div {
    const NAME: &str = "vinny-read-all";
    unsafe {
        let mut button = ui::div();
        ui::style(&mut button).width_fraction(1.0);
        ui::group(&mut button, NAME);
        let mut plain = line("Read All", scaled(14.0), scaled(21.0), crate::composer::themed("interactive-icon-default", GREY));
        if let Some(over) = ui::group_hover_style(&mut plain, NAME) { over.opacity(0.0); }
        ui::add_div(&mut button, plain);
        let mut lined = line("Read All", scaled(14.0), scaled(21.0), crate::composer::themed("interactive-icon-active", WHITE));
        ui::style(&mut lined).cover().underline(scaled(1.0)).opacity(0.0);
        if let Some(over) = ui::group_hover_style(&mut lined, NAME) { over.opacity(1.0); }
        ui::add_div(&mut button, lined);
        button
    }
}

unsafe extern "C-unwind" fn row(view: *const u8, index: usize, a2: u64, a3: u64, a4: u64, a5: u64, cx: *const [u64; 2]) -> Element {
    let original: Row = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    // BetterFolders: other rows than Discord's, in the second list only what is in it.
    let (drawn, discords) = crate::folder_sidebar::row(view as u64, index);
    let element = unsafe { original(view, drawn, a2, a3, a4, a5, cx) };
    crate::folder_sidebar::row_drawn();
    if !discords { return element; }
    unsafe {
        let [app, entity] = *cx;
        APP.store(app, Ordering::Relaxed);
        // The other callers draw a row being dragged or lying over the list.
        if (a2 as u8, a3 as u8, a4) != (0, 0, 0) { return element; }
        let [rows, count] = (view.add(ROWS_AT) as *const [u64; 2]).read();
        if index as u64 >= count || ((rows as usize + index * 16) as *const u32).read() != HOME { return element; }

        let mut wanted = if ui::enabled() { wanted() } else { Wanted::default() };
        let mut session = 0;
        if wanted != Wanted::default() {
            session = f::<unsafe extern "C-unwind" fn(u32, u32, u64) -> u64>(SESSION)(entity as u32, (entity >> 32) as u32, app);
            if session == 0 { wanted = Wanted::default(); }
        }
        let servers = if wanted == Wanted::default() { vec![] } else {
            let [entries, count] = (view.add(SERVERS_AT) as *const [u64; 2]).read();
            if entries == 0 || count as usize > MOST { vec![] } else { ids(std::slice::from_raw_parts(entries as *const Entry, count as usize)) }
        };
        let lines = lines(wanted, crate::gateway::screen_account().and_then(crate::friends::online), servers.len());
        let lengths = wanted.read_all.then_some(0).into_iter().chain(lines.iter().map(String::len)).collect();
        if changed(&mut LINES.lock().unwrap_or_else(|e| e.into_inner()), entity, lengths) {
            measure_again(view, app);
        }
        if wanted == Wanted::default() { return element; }

        let scaled: unsafe extern "C-unwind" fn(f32) -> f32 = f(SCALED);
        // The web's server list has 8 between its parts.
        let space = || { let mut s = ui::div(); ui::style(&mut s).height(scaled(8.0)); s };
        let mut all = ui::div();
        ui::style(&mut all).flex_column().width_fraction(1.0);
        ui::add_element(&mut all, element);
        if wanted.read_all {
            ui::add_div(&mut all, space());
            let mut button = read_all(scaled);
            ui::on_press(&mut button, READ_ALL);
            ui::add_div(&mut all, button);
        }
        if !lines.is_empty() {
            ui::add_div(&mut all, space());
            let mut counts = ui::div();
            // Vencord's margin is 4; this Discord already has 3 more above the divider than the web's.
            ui::style(&mut counts).flex_column().width_fraction(1.0).padding_bottom(scaled(1.0));
            for text in lines {
                let mut count = line(kept(text), scaled(12.0), scaled(18.0), crate::composer::themed("text-default", WHITE));
                ui::style(&mut count).bold();
                ui::add_div(&mut counts, count);
            }
            ui::add_div(&mut all, counts);
        }
        let name = f::<unsafe extern "C-unwind" fn(u64) -> [u64; 2]>(NAME)(session);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) { crate::log(&format!("server list: drew above {} server(s)", servers.len())); }
        *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Shown { session: name, servers });
        ui::finish(all)
    }
}

/// "Read All" was pressed: every server on screen, the way Discord marks a folder.
pub fn clicked(action: u64, _window: u64, app: u64) {
    if action != READ_ALL || !HOOKED.load(Ordering::Relaxed) || !wanted().read_all { return; }
    let Some(Shown { session, servers }) = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if servers.is_empty() { return; }
    unsafe {
        let named: unsafe extern "C-unwind" fn(u64, u64, u64) -> u64 = f(NAMED);
        let at = named(session[0], session[1], app);
        if at == 0 { return crate::log("read all: that account is no longer on screen; nothing done"); }
        crate::log(&format!("read all: Discord marks {} server(s) as read", servers.len()));
        let mark: unsafe extern "C-unwind" fn(u64, u64, u64, *const u64, usize, u64) = f(MARK_READ);
        // The client is at +0x20 of the session, as every caller of Discord's has it.
        mark(at + 0x20, session[0], session[1], servers.as_ptr(), servers.len(), app);
    }
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Shown { session, servers });
}

/// Whether [`row`] is in place.
pub fn hooked() -> bool { HOOKED.load(Ordering::Relaxed) }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    if !ui::prepare(m, slide) { return Err("Vinny can't build Discord's boxes on this Discord".into()); }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    vinny_hook::points::hookable(m, m.text_base + ROW.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + ROW.0) as usize, row as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_come_from_folders_and_outside_them_once_each() {
        let server = |id: u64| { let mut s = vec![0u64; ID / 8 + 1]; s[ID / 8] = id; s };
        let (a, b, c) = (server(30), server(10), server(20));
        let folder = [a.as_ptr() as u64, b.as_ptr() as u64];
        let entry = |w: [u64; 3]| Entry([w[0], w[1], w[2], 0, 0, 0, 0, 0, 0]);
        let all = [entry([2, folder.as_ptr() as u64, 2]), entry([NO_FOLDER, c.as_ptr() as u64, 0]), entry([NO_FOLDER, b.as_ptr() as u64, 0]),
            entry([0, 8, 0]), entry([0, 8, MOST as u64 + 1])];
        assert_eq!(std::mem::size_of::<Entry>(), 0x48);
        assert_eq!(unsafe { ids(&all) }, [10, 20, 30]);
        assert!(unsafe { ids(&[]) }.is_empty());
    }

    #[test]
    fn the_counter_shows_what_was_asked_for() {
        let w = |friends, servers| Wanted { read_all: true, friends, servers };
        assert_eq!(lines(w(true, false), Some(14), 3), ["14 ONLINE"]);
        assert_eq!(lines(w(false, true), Some(14), 3), ["3 SERVERS"]);
        assert_eq!(lines(w(true, true), Some(0), 3), ["0 ONLINE", "3 SERVERS"]);
        assert_eq!(lines(w(true, false), None, 3), [""; 0], "not a made-up number");
        assert!(lines(w(false, false), Some(14), 3).is_empty());
    }

    #[test]
    fn a_row_is_measured_again_only_when_its_lines_change() {
        let mut all = vec![];
        assert!(!changed(&mut all, 1, vec![]), "nothing there, as Discord drew it");
        assert!(changed(&mut all, 1, vec![0]));
        assert!(!changed(&mut all, 1, vec![0]));
        assert!(changed(&mut all, 1, vec![0, 9]), "the count came");
        assert!(changed(&mut all, 2, vec![0, 9]), "another window has its own");
        assert!(changed(&mut all, 1, vec![]), "switched off");
        assert!(!changed(&mut all, 1, vec![]));
        assert_eq!(all, [(2, vec![0, 9])]);
    }

    #[test]
    fn the_list_and_its_first_row_are_found() {
        let keys = [77u64, 0, 0];
        let mut view = vec![0u64; 0x400 / 8];
        assert_eq!(unsafe { first_row(view.as_ptr() as *const u8) }, None);
        (view[KEYS_AT / 8], view[KEYS_AT / 8 + 1], view[LIST_AT / 8]) = (keys.as_ptr() as u64, 1, 0x5000);
        assert_eq!(unsafe { first_row(view.as_ptr() as *const u8) }, Some((0x5000, 77)));
        view[KEYS_AT / 8 + 1] = 0;
        assert_eq!(unsafe { first_row(view.as_ptr() as *const u8) }, None);
    }

    #[test]
    fn its_button_is_nobody_elses() {
        assert!(owns(READ_ALL));
        assert!(!crate::question::owns(READ_ALL) && !crate::drive_upload::owns(READ_ALL) && !crate::timestamp_picker::owns(READ_ALL) && !crate::translate_dialog::owns(READ_ALL));
        for a in [0, 4, 1 << 56, crate::composer::SILENT_TOGGLE] { assert!(!owns(a)); }
    }

    #[test]
    fn a_press_without_the_hook_does_nothing() { clicked(READ_ALL, 0, 0); }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + ROW.0).unwrap();
    }
}
