//! Open server folders in a sidebar of their own, next to the server list: for
//! BetterFolders.
//!
//! Research: `vault/Research/Better Folders - Rail.md` and `Better Folders - Layout.md`.
//!
//! Stable 2.0.101989 [V]:
//! - The server list ("rail") is an entity of state, made by `+0x1b91ce0`, and a view
//!   of it. The workspace keeps the state at +0xe18; `+0x723fc1c` makes the view, with
//!   the callbacks that open servers, menus and so on. Vinny has both made once more,
//!   as the web client's Vencord draws `GuildsBar` twice.
//! - The rail makes its rows (`+0x1b84210`) out of the list at its +0x488. The second
//!   one gets a list of open folders there, or of their servers, for that call.
//! - The set of open folders is at +0x8a8. While the first rail draws it is empty, so
//!   every folder there is drawn closed; clicks see the real one.
//! - `+0x923a48c` lays out rail, channel list and page. The rail's element in its
//!   arguments becomes a row of both rails; the rest moves over by itself, but for what
//!   asks for the rail's width (`+0x94c178c`).
//!
//! All of it runs on the UI thread. Vinny's own state is never borrowed while Discord's
//! code runs.

use std::cell::{Cell, RefCell};
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vinny::core::Folders;
use vinny_hook::inline::safe_read;

use crate::emoji_facts::word;
use crate::settings_page::Element;
use crate::ui;

type Range = (u64, u64, u64);

/// `(weak workspace (moved), window, app) -> state`.
const STATE: Range = (0x1b91ce0, 0x1b920f0, 0x1517ff5743f5dc3c);
/// `(cx) -> weak entity`: the entity `cx` is of.
const WEAK: Range = (0x55ad4a8, 0x55ad4e0, 0xba62040f6b649936);
/// `(workspace, entity (moved), cx) -> `[`View`].
const VIEW: Range = (0x723fc1c, 0x72402fc, 0xf72f00440aca549c);
/// Relied on: the only caller of [`VIEW`], which shows what it is given.
const REGIONS: Range = (0x7228a64, 0x722a470, 0xa665ded1fde8156b);
/// What the view needs of the workspace: `(workspace + 0xad8) -> &entity`, and "a copy of it".
const OF_REGIONS: Range = (0x7048e8c, 0x7048f20, 0x4d881788e03db7d9);
const CLONE: Range = (0xab74bc8, 0xab74e18, 0x3543e07b1d2d537a);
/// Drops an entity's handle, and one of the view's subscriptions.
const DROP: Range = (0x1b5f6b8, 0x1b5f6f4, 0x15b133eccf262ba8);
const UNSUBSCRIBE: Range = (0x70f8b00, 0x70f8b3c, 0x2d391c82daa35fae);
/// `(&view, style (moved), whether to draw it every time) -> element`.
const INTO_ELEMENT: Range = (0xa715c70, 0xa715d9c, 0xf37cb81a2f60583b);
const NEXT_FRAME: Range = (0xa1d86ac, 0xa1d8740, 0xa6a25f20b5009b19);
/// `(window, app)`: whether a video fills the screen.
const FULL_SCREEN: Range = (0x90f5d08, 0x90f5d64, 0xbec2863bcfa6ac93);
/// `(rail, cx)`: reads the open folders again.
const LOAD: Range = (0x1b824d0, 0x1b825c0, 0x82b7ea2aae3dbafc);
/// `(&set, &id) -> bool`.
const CONTAINS: Range = (0x6033c10, 0x6033ce4, 0xd2621129815db59c);
/// `(&entry) -> entry`: a copy.
const COPY_ENTRY: Range = (0x1b77544, 0x1b77660, 0xf62a144e9881bc86);
/// `(0) -> &f32`: the zoom.
const ZOOM: Range = (0x6a0b304, 0x6a0b324, 0x3e17e7d332f23384);
const ALLOCATE: Range = (0x5063058, 0x50630c8, 0xd33211794d888c6c);
/// `(&list)`: frees one nobody holds any more.
const FREE_LIST: Range = (0xa8e1de8, 0xa8e1eac, 0x0781f39525ec95af);

/// Hooked: a frame of the workspace, the row of rail and page, the rail's width, its draw, its
/// rows, a row's height before it was drawn, how far a folder is open, and "forget folders that
/// aren't in this rail".
const FRAME: Range = (0x6f99a88, 0x6fa203c, 0xb52ec517860be7b6);
const BODY: Range = (0x923a48c, 0x923aa40, 0x244bc18af0926fd0);
const WIDTH: Range = (0x94c178c, 0x94c17b8, 0x47665b3d5d7a4c74);
const RENDER: Range = (0x1b790dc, 0x1b7c5d0, 0x69ff8084936c0a60);
const ROWS: Range = (0x1b84210, 0x1b88c5c, 0xc97be580bfbc61e2);
const GUESS: Range = (0x1be2c0c, 0x1be2d4c, 0x0600cc9182f99597);
const MOTION: Range = (0x1b67788, 0x1b67a1c, 0x85c7b4e7ad3214ab);
const TIDY: Range = (0x1b61820, 0x1b619b4, 0x6b65ee10111de04e);
const HOOKED: [Range; 8] = [FRAME, BODY, WIDTH, RENDER, ROWS, GUESS, MOTION, TIDY];

/// Who asks for the rail's width and means "where the channel list starts": the return address,
/// and its function. The user panel (four of them, only right together), the menu under a
/// server's name, and the room for pages, calls and stages.
const PANEL: Range = (0x7242598, 0x7247154, 0xed560ae8f8be9376);
const PAGE: Range = (0x3c35834, 0x3c358a0, 0x31b3501f37102979);
const SIDE_PAGE: Range = (0x3c369e0, 0x3c36b54, 0xc02a8f79e2348059);
const STARTS: [(u64, Range); 10] = [
    (0x91c4f20, (0x91c4db8, 0x91c526c, 0x73f92e13af5e976c)), (0x6f9c23c, FRAME), (0x724517c, PANEL), (0x7243b58, PANEL),
    (0x9247648, (0x9247628, 0x92476a4, 0x57f68a7bb64e1495)), (0x6f9d804, FRAME), (0x3c3586c, PAGE), (0x3c36a30, SIDE_PAGE),
    (0x4367fe0, (0x4367710, 0x436af2c, 0x5f9a28fd987fe1a8)), (0x43817c0, (0x4381048, 0x4383310, 0x00a237338ce32bdb)),
];
const CALLED: [Range; 18] = [STATE, WEAK, VIEW, REGIONS, OF_REGIONS, CLONE, DROP, UNSUBSCRIBE, INTO_ELEMENT, NEXT_FRAME, FULL_SCREEN, LOAD, CONTAINS,
    COPY_ENTRY, ZOOM, ALLOCATE, FREE_LIST, (0x1b8ef88, 0x1b9105c, 0x31cdc33cfab4355e)];

/// In the workspace: the rail's state, and where [`OF_REGIONS`] looks.
const RAIL_AT: u64 = 0xe18;
const REGIONS_AT: u64 = 0xad8;
/// In the second argument of [`FRAME`]: the rail's height (an f32, zoomed). It ends above the user
/// panel, so the last server can be scrolled clear of it.
const RAIL_HEIGHT: u64 = 0x1b8;
/// In the arguments of [`BODY`]: the rail's element.
const RAIL_ELEMENT: u64 = 0x80;
/// In a rail: its rows, the list they are made of, whether it read the open folders, and them.
const ROWS_AT: u64 = 0x380;
const ENTRIES_AT: u64 = 0x398;
const LIST: u64 = 0x488;
const LOADED: u64 = 0x729;
const OPEN: u64 = 0x8a8;
/// An empty set: the address of 16 empty control bytes, and three zeros. Discord's constant.
const EMPTY_SET: u64 = 0x19dd5b18;
/// Kinds of row: a server or folder, and the space at the end.
const SERVER: u32 = 10;
const SPACE: u32 = 16;
/// An entry's first word if it is a server on its own.
const ALONE: u64 = u64::MAX;
const ENTRY: usize = 0x48;
const FOLDER_ID: usize = 0x38;
const MOST: usize = 1000;

const SLIDE: Duration = Duration::from_millis(200);

type Entity = [u64; 4];
/// The view (its entity, how to draw it, its name) and five subscriptions that go with it.
#[repr(C)]
struct View { view: [u64; 7], subscriptions: [[u64; 2]; 5] }
struct Second { state: Entity, view: View }

/// A workspace (one per window and account) and its rails.
struct Rails {
    /// Its entity, and where Discord counts entities ([`alive`]).
    workspace: u64,
    counts: u64,
    first: u64,
    second: Option<Second>,
    /// Folders that are open and have servers.
    open: Vec<u64>,
    slide: Slide,
}

/// How wide the second rail is, as a share of the first: `from` where it was `since`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slide { to: bool, from: f32, since: Option<Instant> }

impl Slide {
    const SHUT: Slide = Slide { to: false, from: 0.0, since: None };
    fn at(&self, now: Instant) -> f32 {
        let end = self.to as u8 as f32;
        let Some(since) = self.since else { return end };
        let gone = now.saturating_duration_since(since).as_secs_f32() / SLIDE.as_secs_f32();
        if gone >= 1.0 { end } else { self.from + (end - self.from) * gone }
    }
    /// The share now, and whether it still moves.
    fn step(&mut self, open: bool, animate: bool, now: Instant) -> (f32, bool) {
        if !animate { *self = Slide { to: open, from: 0.0, since: None }; }
        else if open != self.to { *self = Slide { to: open, from: self.at(now), since: Some(now) }; }
        if self.since.is_some_and(|s| now.saturating_duration_since(s) >= SLIDE) { self.since = None; }
        (self.at(now), self.since.is_some())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Which { First, Second }

/// The list Vinny made for a second rail, and what it was made from.
struct Made { rail: u64, source: u64, open: Vec<u64>, icons: bool, list: u64 }

thread_local! {
    static RAILS: RefCell<Vec<Rails>> = const { RefCell::new(Vec::new()) };
    /// The rails drawn so far, by address.
    static KNOWN: RefCell<Vec<(u64, Which)>> = const { RefCell::new(Vec::new()) };
    /// How many changes of open folders a rail has read.
    static READ: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    static MADE: RefCell<Vec<Made>> = const { RefCell::new(Vec::new()) };
    /// What to put back when a hooked call ends: where, and the words.
    static BACK: RefCell<Vec<Option<(u64, [u64; 4])>>> = const { RefCell::new(Vec::new()) };
    /// The rails being drawn, innermost last.
    static DRAWING: RefCell<Vec<Option<Which>>> = const { RefCell::new(Vec::new()) };
    static BUILDING: RefCell<Vec<Option<(u64, u64, u64)>>> = const { RefCell::new(Vec::new()) };
    static MOVING: RefCell<Vec<Option<(u64, [u8; 12])>>> = const { RefCell::new(Vec::new()) };
    /// The folder of the row being drawn, if known: how it looks.
    static FOLDER: Cell<Option<(Which, bool)>> = const { Cell::new(None) };
    /// The workspace of this frame.
    static FRAMED: Cell<u64> = const { Cell::new(0) };
    /// The rail's height in this frame ([`RAIL_HEIGHT`]).
    static HEIGHT: Cell<f32> = const { Cell::new(0.0) };
}

static BASE: AtomicU64 = AtomicU64::new(0);
static ON: AtomicBool = AtomicBool::new(false);
/// The second rail's width in this frame, before the zoom (an f32's bits), for [`rail_width`].
static EXTRA: AtomicU32 = AtomicU32::new(0);
static WIDTH_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static GUESS_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TIDY_ORIGINAL: AtomicU64 = AtomicU64::new(0);

unsafe fn f<T: Copy>(range: Range) -> T {
    const { assert!(std::mem::size_of::<T>() == 8) };
    unsafe { std::mem::transmute_copy(&(BASE.load(Ordering::Relaxed) + range.0)) }
}

/// The settings, while the sidebar is wanted and can be drawn.
fn wanted() -> Option<Folders> {
    if !ON.load(Ordering::Relaxed) || !ui::enabled() { return None; }
    crate::server_folders::wanted().filter(|w| w.sidebar)
}

fn read(at: u64) -> Option<u64> { safe_read(at, 8).and_then(|b| word(&b, 0)) }

/// Whether an entity still exists: Discord's table of counts has a count (8 bytes) and a version
/// (4) in 16 bytes each, and the id is a version and a place in it.
fn alive(counts: u64, entity: u64) -> bool {
    let (version, index) = (entity as u32, entity >> 32);
    let (Some(slots), Some(len)) = (read(counts + 0x20), read(counts + 0x28)) else { return false };
    index < len && safe_read(slots + index * 16, 16).is_some_and(|s| word(&s, 0) != Some(0) && word(&s, 8).map(|v| v as u32) == Some(version))
}

fn which(rail: u64) -> Option<Which> { KNOWN.with_borrow(|k| k.iter().find(|k| k.0 == rail).map(|k| k.1)) }

/// Which rail an entity is, by the workspaces drawn.
fn role(rails: &[Rails], entity: u64) -> Option<Which> {
    rails.iter().find_map(|r| if r.first == entity { Some(Which::First) } else { r.second.as_ref().filter(|s| s.state[0] == entity).map(|_| Which::Second) })
}

// ------------------------------------------------------------------ the second rail

/// Has Discord make another rail for `workspace`, as it made the first.
unsafe fn make(workspace: u64, window: u64, cx: u64) -> Second {
    unsafe {
        let app = (cx as *const u64).read();
        let mut weak = f::<unsafe extern "C-unwind" fn(u64) -> Entity>(WEAK)(cx);
        let state = f::<unsafe extern "C-unwind" fn(*mut Entity, u64, u64) -> Entity>(STATE)(&mut weak, window, app);
        let regions = f::<unsafe extern "C-unwind" fn(u64) -> u64>(OF_REGIONS)(workspace + REGIONS_AT);
        let mut regions = f::<unsafe extern "C-unwind" fn(u64) -> Entity>(CLONE)(regions);
        // It copies the handle it finds in the workspace.
        let at = (workspace + RAIL_AT) as *mut Entity;
        let first = at.replace(state);
        let view = f::<unsafe extern "C-unwind" fn(u64, *mut Entity, u64) -> View>(VIEW)(workspace, &mut regions, cx);
        at.write(first);
        Second { state, view }
    }
}

/// Lets go of a second rail. Outside any draw.
unsafe fn unmake(mut second: Second) {
    unsafe {
        let drop = f::<unsafe extern "C-unwind" fn(*mut u64)>(DROP);
        for s in &mut second.view.subscriptions { f::<unsafe extern "C-unwind" fn(*mut [u64; 2])>(UNSUBSCRIBE)(s); }
        drop(second.view.view.as_mut_ptr());
        drop(second.state.as_mut_ptr());
    }
}

/// Lets go of the rails of workspaces that are gone, and of all of them if the plugin is off.
/// Looks again while there are any. On the main queue.
fn sweep() {
    static AGAIN: AtomicBool = AtomicBool::new(false);
    let on = wanted().is_some();
    let gone: Vec<Rails> = RAILS.with_borrow_mut(|all| all.extract_if(.., |r| !on || !alive(r.counts, r.workspace)).collect());
    let second: Vec<Second> = gone.into_iter().filter_map(|r| r.second).collect();
    if !second.is_empty() {
        let lists: Vec<Made> = MADE.with_borrow_mut(std::mem::take);
        for m in lists { unsafe { let_go(m.list); let_go(m.source); } }
        for s in second { unsafe { unmake(s) }; }
    }
    if RAILS.with_borrow(|r| r.is_empty()) || AGAIN.swap(true, Ordering::Relaxed) { return; }
    crate::send_wait::on_main_after(Duration::from_secs(5), Box::new(|| { AGAIN.store(false, Ordering::Relaxed); sweep(); }));
}

/// Before [`FRAME`]: how wide the second rail is in this frame.
extern "C" fn frame(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| unsafe {
        let [workspace, parts, window, cx, ..] = *regs;
        EXTRA.store(0, Ordering::Relaxed);
        FRAMED.set(0);
        let Some(want) = wanted() else {
            if RAILS.with_borrow(|r| !r.is_empty()) { crate::send_wait::on_main(Box::new(sweep)); }
            return;
        };
        let [app, entity, counts] = (cx as *const [u64; 3]).read();
        crate::server_folders::app_seen(app);
        let first = ((workspace + RAIL_AT) as *const u64).read();
        let new = RAILS.with_borrow_mut(|all| match all.iter_mut().find(|r| r.workspace == entity) {
            Some(r) => { r.first = first; false }
            None => { all.push(Rails { workspace: entity, counts, first, second: None, open: vec![], slide: Slide::SHUT }); true }
        });
        if new {
            crate::send_wait::on_main(Box::new(sweep));
            // Its rail may have been drawn already, and not be drawn again by itself.
            crate::window_refresh::soon(app);
        }
        let full = f::<unsafe extern "C-unwind" fn(u64, u64) -> u32>(FULL_SCREEN)(window, app) & 1 != 0;
        let (share, moves, made) = RAILS.with_borrow_mut(|all| {
            let r = all.iter_mut().find(|r| r.workspace == entity).unwrap();
            let (share, moves) = r.slide.step(!r.open.is_empty(), want.animate, Instant::now());
            (share, moves, r.second.is_some())
        });
        if moves { f::<unsafe extern "C-unwind" fn(u64, u64)>(NEXT_FRAME)(window, app); }
        if share <= 0.0 || full { return; }
        if !made {
            let second = make(workspace, window, cx);
            RAILS.with_borrow_mut(|all| if let Some(r) = all.iter_mut().find(|r| r.workspace == entity) { r.second = Some(second); });
            crate::log("BetterFolders: made a second server list for open folders");
        }
        EXTRA.store((full_width() * share).to_bits(), Ordering::Relaxed);
        FRAMED.set(entity);
        HEIGHT.set(((parts + RAIL_HEIGHT) as *const f32).read());
    });
}

/// The rail's width before the zoom.
unsafe fn full_width() -> f32 {
    let original: unsafe extern "C-unwind" fn() -> f32 = unsafe { std::mem::transmute(WIDTH_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original() }
}

/// Before [`BODY`]: puts the second rail next to the first.
extern "C" fn body(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| unsafe {
        let [args, ..] = *regs;
        let extra = f32::from_bits(EXTRA.load(Ordering::Relaxed));
        if extra <= 0.0 { return; }
        let zoom = f::<unsafe extern "C-unwind" fn(u64) -> *const f32>(ZOOM)(0);
        if zoom.is_null() { return; }
        let zoom = *zoom;
        // Only read by Discord, which copies it: the view stays Vinny's.
        let Some(view) = RAILS.with_borrow(|all| all.iter().find(|r| r.workspace == FRAMED.get())?.second.as_ref().map(|s| s.view.view)) else { return };
        let mut element = None;
        let (width, height) = (full_width() * zoom, HEIGHT.get());
        ui::with_refinement(|style| { style.width_kept(width).height(height).keep_size(); }, |style| {
            element = Some(f::<unsafe extern "C-unwind" fn(*const [u64; 7], *mut u8, u32) -> Element>(INTO_ELEMENT)(&view, style, 0));
        });
        let Some(element) = element else { return };
        let mut cut = ui::div();
        ui::style(&mut cut).flex_row().width_kept(extra * zoom).height(height).keep_size().cut_off_sides();
        ui::add_element(&mut cut, element);
        let mut both = ui::div();
        ui::style(&mut both).flex_row().height_fraction(1.0).keep_size();
        let rail = (args + RAIL_ELEMENT) as *mut Element;
        ui::add_element(&mut both, rail.read());
        ui::add_div(&mut both, cut);
        rail.write(ui::finish(both));
    });
}

/// What to add to the rail's width for who asked (a return address).
extern "C" fn wider(from: u64, width: f32) -> f32 {
    let from = from.wrapping_sub(BASE.load(Ordering::Relaxed));
    if STARTS.iter().any(|s| s.0 == from) { width + f32::from_bits(EXTRA.load(Ordering::Relaxed)) } else { width }
}

/// In place of [`WIDTH`]. By hand, for the return address.
#[unsafe(naked)]
unsafe extern "C-unwind" fn rail_width() {
    std::arch::naked_asm!(
        "stp x29, x30, [sp, #-0x10]!",
        "mov x29, sp",
        "adrp x16, {original}@PAGE",
        "ldr x16, [x16, {original}@PAGEOFF]",
        "blr x16",
        "ldr x0, [sp, #8]",
        "bl {wider}",
        "ldp x29, x30, [sp], #0x10",
        "ret",
        original = sym WIDTH_ORIGINAL,
        wider = sym wider,
    )
}

// ------------------------------------------------------------------ what a rail shows

/// The entries of the list at `list`: strong, weak, room, address, count.
fn entries(list: u64) -> Option<Vec<u8>> {
    let head = safe_read(list, 0x28)?;
    let len = word(&head, 0x20)? as usize;
    if len > MOST { return None; }
    if len == 0 { Some(vec![]) } else { safe_read(word(&head, 0x18)?, len * ENTRY) }
}

/// A folder's id and how many servers it has.
fn folder(entry: &[u8]) -> Option<(u64, u64)> { if word(entry, 0)? == ALONE { None } else { Some((word(entry, FOLDER_ID)?, word(entry, 0x10)?)) } }

unsafe fn is_open(rail: u64, id: u64) -> bool { unsafe { f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u32>(CONTAINS)(rail + OPEN, &id) & 1 != 0 } }

/// The rail's folders that are open and have servers, in order.
unsafe fn open_folders(rail: u64) -> Vec<u64> {
    let all = read(rail + LIST).and_then(entries).unwrap_or_default();
    all.chunks_exact(ENTRY).filter_map(folder).filter(|(id, servers)| *servers > 0 && unsafe { is_open(rail, *id) }).map(|(id, _)| id).collect()
}

/// Empties the rail's set of open folders until [`put_back`].
unsafe fn hide_open(rail: u64) {
    let at = (rail + OPEN) as *mut [u64; 4];
    unsafe {
        let real = at.replace(((BASE.load(Ordering::Relaxed) + EMPTY_SET) as *const [u64; 4]).read());
        BACK.with_borrow_mut(|b| b.push(Some((at as u64, real))));
    }
}
fn keep_open() { BACK.with_borrow_mut(|b| b.push(None)); }
fn put_back() {
    if let Some(Some((at, words))) = BACK.with_borrow_mut(|b| b.pop()) { unsafe { (at as *mut [u64; 4]).write(words) }; }
}

/// Before [`RENDER`].
extern "C" fn render(_: u64, regs: *const [u64; 9]) {
    let mut hidden = false;
    let which = catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        let [rail, _, cx, ..] = *regs;
        crate::server_folders::wanted()?;
        // Folders may have been opened elsewhere: the rail reads them only after its own clicks.
        let changes = crate::server_folders::changes();
        let current = READ.with_borrow_mut(|r| match r.iter_mut().find(|r| r.0 == rail) {
            Some(r) => std::mem::replace(&mut r.1, changes) == changes,
            None => { if r.len() > 32 { r.remove(0); } r.push((rail, changes)); false }
        });
        let loaded = (rail + LOADED) as *mut u8;
        if !current || loaded.read() == 0 {
            loaded.write(1);
            f::<unsafe extern "C-unwind" fn(u64, u64)>(LOAD)(rail, cx);
        }
        let [app, entity] = (cx as *const [u64; 2]).read();
        let which = wanted().and_then(|_| RAILS.with_borrow(|r| role(r, entity)));
        KNOWN.with_borrow_mut(|k| { k.retain(|k| k.0 != rail); if let Some(w) = which { k.push((rail, w)); } });
        if which == Some(Which::First) {
            let open = open_folders(rail);
            let changed = RAILS.with_borrow_mut(|all| all.iter_mut().find(|r| r.first == entity).is_some_and(|r| std::mem::replace(&mut r.open, open.clone()) != open));
            if changed { crate::window_refresh::soon(app); }
            hide_open(rail);
            hidden = true;
        }
        which
    })).unwrap_or(None);
    if !hidden { keep_open(); }
    DRAWING.with_borrow_mut(|d| d.push(which));
}
extern "C" fn rendered(_: u64, _: *const [u64; 9]) {
    DRAWING.with_borrow_mut(|d| d.pop());
    put_back();
}

/// Around a row's draw, for `server_list.rs`, which hooks it: the row to draw instead, and
/// whether the rail is Discord's own. [`row_drawn`] must follow.
pub fn row(rail: u64, index: usize) -> (usize, bool) {
    let which = if wanted().is_some() { which(rail) } else { None };
    let Some(which) = which else { keep_open(); FOLDER.set(None); return (index, true) };
    let row = row_at(rail, index);
    let folder = row.filter(|r| r.0 == SERVER).and_then(|r| {
        let all = safe_read(rail + ENTRIES_AT, 16)?;
        if r.1 >= word(&all, 8)? { return None; }
        folder(&safe_read(word(&all, 0)? + r.1 * ENTRY as u64, ENTRY)?)
    });
    FOLDER.set(folder.map(|(id, _)| (which, unsafe { is_open(rail, id) })));
    match which {
        Which::First => { unsafe { hide_open(rail) }; (index, true) }
        // Discord draws nothing for a row that isn't there.
        Which::Second => { keep_open(); (if row.is_some_and(|r| shown(r.0)) { index } else { usize::MAX }, false) }
    }
}
pub fn row_drawn() {
    FOLDER.set(None);
    put_back();
}

/// The kind of a row and the entry it is of.
fn row_at(rail: u64, index: usize) -> Option<(u32, u64)> {
    let rows = safe_read(rail + ROWS_AT, 16)?;
    if index as u64 >= word(&rows, 8)? { return None; }
    let row = safe_read(word(&rows, 0)? + index as u64 * 16, 16)?;
    Some((word(&row, 0)? as u32, word(&row, 8)?))
}

/// The rows of the second rail: no home, messages, buttons and so on.
fn shown(kind: u32) -> bool { matches!(kind, SERVER | SPACE) }

type Guess = unsafe extern "C-unwind" fn(u64, *const u32, u64, u64, u64, u64, u64, f32) -> f32;

/// In place of [`GUESS`].
unsafe extern "C-unwind" fn guess(a0: u64, row: *const u32, a2: u64, a3: u64, open: u64, a5: u64, a6: u64, height: f32) -> f32 {
    let original: Guess = unsafe { std::mem::transmute(GUESS_ORIGINAL.load(Ordering::Relaxed) as usize) };
    match wanted().and_then(|_| which(open.wrapping_sub(OPEN))) {
        Some(Which::Second) if !shown(unsafe { *row }) => 0.0,
        Some(Which::First) => {
            let words = unsafe { ((BASE.load(Ordering::Relaxed) + EMPTY_SET) as *const [u64; 4]).read() };
            let empty = [words[0], words[1], words[2], words[3], 0, 0];
            unsafe { original(a0, row, a2, a3, empty.as_ptr() as u64, a5, a6, height) }
        }
        _ => unsafe { original(a0, row, a2, a3, open, a5, a6, height) },
    }
}

/// How a folder is drawn: its servers' height, the icon (0: small icons, 1: the open folder's),
/// whether the servers are there at all, whether it counts as open.
fn look(which: Which, open: bool, keep_icons: bool) -> [u8; 12] {
    let (height, icon, servers, open) = match which {
        Which::First if open && !keep_icons => (1f32, 1f32, 0, 1),
        Which::First => (0.0, 0.0, 0, 0),
        Which::Second => (1.0, 1.0, 1, 1),
    };
    let mut out = [0; 12];
    out[..4].copy_from_slice(&height.to_le_bytes());
    out[4..8].copy_from_slice(&icon.to_le_bytes());
    (out[8], out[9]) = (servers, open);
    out
}

/// Around [`MOTION`].
extern "C" fn motion(_: u64, regs: *const [u64; 9]) {
    let out = unsafe { (*regs)[8] };
    let look = FOLDER.get().and_then(|(which, open)| Some((out, look(which, open, wanted()?.keep_icons))));
    MOVING.with_borrow_mut(|m| m.push(look));
}
extern "C" fn moved(_: u64, _: *const [u64; 9]) {
    if let Some(Some((out, look))) = MOVING.with_borrow_mut(|m| m.pop()) { unsafe { std::ptr::copy_nonoverlapping(look.as_ptr(), out as *mut u8, 10) }; }
}

/// A hash table: four words and its two keys.
#[repr(C)]
struct Table([u64; 6]);

/// In place of [`TIDY`]: a rail makes the window forget folders it doesn't have. The second one
/// has only some, so it leaves that to the first and gets an empty table.
unsafe extern "C-unwind" fn tidy(a0: u64, a1: u64, app: u64, folders: u64) -> Table {
    if DRAWING.with_borrow(|d| d.last().copied().flatten()) == Some(Which::Second) {
        let [a, b, c, d] = unsafe { ((BASE.load(Ordering::Relaxed) + EMPTY_SET) as *const [u64; 4]).read() };
        return Table([a, b, c, d, 0, 0]);
    }
    let original: unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Table = unsafe { std::mem::transmute(TIDY_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(a0, a1, app, folders) }
}

unsafe fn hold(list: u64) { unsafe { (*(list as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) }; }
unsafe fn let_go(list: u64) {
    unsafe {
        if (*(list as *const AtomicU64)).fetch_sub(1, Ordering::Release) == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            f::<unsafe extern "C-unwind" fn(*const u64)>(FREE_LIST)(&list);
        }
    }
}

/// A list of `open` folders of the list `source`, or of the servers in them. In Discord's memory:
/// Discord may be the last to hold it.
unsafe fn list_of(source: u64, open: &[u64], icons: bool) -> Option<u64> {
    let all = entries(source)?;
    let from = read(source + 0x18)?;
    let mut out: Vec<[u64; 9]> = vec![];
    for (i, e) in all.chunks_exact(ENTRY).enumerate() {
        let Some((id, servers)) = folder(e) else { continue };
        if !open.contains(&id) || servers as usize > MOST { continue; }
        if icons {
            out.push(unsafe { f::<unsafe extern "C-unwind" fn(u64) -> [u64; 9]>(COPY_ENTRY)(from + (i * ENTRY) as u64) });
        } else if servers > 0 {
            // A folder that can't be read is left out: what is held already must get into the list.
            for s in word(e, 8).and_then(|at| safe_read(at, servers as usize * 8)).unwrap_or_default().chunks_exact(8) {
                let Some(server) = word(s, 0) else { continue };
                unsafe { hold(server) };
                out.push([ALONE, server, 0, 0, 0, 0, 0, 0, 0]);
            }
        }
    }
    unsafe {
        let allocate = f::<unsafe extern "C-unwind" fn(usize, usize) -> *mut u64>(ALLOCATE);
        // An empty Vec's address is only its alignment.
        let at = if out.is_empty() { 8 as *mut u64 } else { allocate(out.len() * ENTRY, 8) };
        let list = allocate(0x28, 8);
        if at.is_null() || list.is_null() { return None; }
        std::ptr::copy_nonoverlapping(out.as_ptr() as *const u64, at, out.len() * 9);
        (list as *mut [u64; 5]).write([1, 1, out.len() as u64, at as u64, out.len() as u64]);
        Some(list as u64)
    }
}

/// Before [`ROWS`].
extern "C" fn rows(_: u64, regs: *const [u64; 9]) {
    let swapped = catch_unwind(|| unsafe {
        let [rail, ..] = *regs;
        let want = wanted()?;
        if which(rail) != Some(Which::Second) { return None; }
        let source = read(rail + LIST).filter(|s| *s != 0)?;
        let open = open_folders(rail);
        let icons = want.shows_icon(open.len());
        // The same list for the same folders: another one has every row made again.
        let kept = MADE.with_borrow(|m| m.iter().find(|m| m.rail == rail && m.source == source && m.open == open && m.icons == icons).map(|m| m.list));
        let list = match kept {
            Some(list) => list,
            None => {
                let list = list_of(source, &open, icons)?;
                hold(source);
                let old = MADE.with_borrow_mut(|m| {
                    let old: Vec<Made> = m.extract_if(.., |m| m.rail == rail).collect();
                    m.push(Made { rail, source, open, icons, list });
                    old
                });
                for m in old { let_go(m.list); let_go(m.source); }
                list
            }
        };
        // The rail's own hold on it, which goes if Discord puts in another.
        hold(list);
        ((rail + LIST) as *mut u64).write(list);
        Some((rail, source, list))
    }).unwrap_or(None);
    BUILDING.with_borrow_mut(|b| b.push(swapped));
}
extern "C" fn rows_made(_: u64, _: *const [u64; 9]) {
    let Some(Some((rail, source, list))) = BUILDING.with_borrow_mut(|b| b.pop()) else { return };
    let at = (rail + LIST) as *mut u64;
    unsafe {
        if at.read() == list { at.write(source); let_go(list); }
        // Discord put in a new one and let go of Vinny's in place of its own.
        else { let_go(source); }
    }
}

// ------------------------------------------------------------------ install

/// Hooks the server list if this is the build Vinny knows. After `server_list.rs`, whose
/// hook of a row it needs.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::server_list::hooked() { return Err("Vinny couldn't hook the server list's rows".into()); }
    for range in CALLED.into_iter().chain(HOOKED).chain(STARTS.map(|s| s.1)) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    unsafe {
        use vinny_hook::inline::{around, install, probe};
        for (range, new, original) in [(WIDTH, rail_width as *const () as usize, &WIDTH_ORIGINAL), (GUESS, guess as *const () as usize, &GUESS_ORIGINAL), (TIDY, tidy as *const () as usize, &TIDY_ORIGINAL)] {
            let hook = install(at(range), new)?;
            original.store(hook.original as u64, Ordering::Relaxed);
            std::mem::forget(hook);
        }
        std::mem::forget([
            probe(at(FRAME), 0, frame)?, probe(at(BODY), 0, body)?,
            around(at(RENDER), 0, render, rendered)?, around(at(ROWS), 0, rows, rows_made)?, around(at(MOTION), 0, motion, moved)?,
        ]);
    }
    ON.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_slides_in_200_ms_and_turns_around_where_it_is() {
        let (start, ms) = (Instant::now(), Duration::from_millis);
        let mut s = Slide::SHUT;
        assert_eq!(s.step(false, true, start), (0.0, false), "nothing open, nothing asked for");
        assert_eq!(s.step(true, true, start), (0.0, true));
        let (half, moves) = s.step(true, true, start + ms(100));
        assert!((half - 0.5).abs() < 0.01 && moves);
        let (back, moves) = s.step(false, true, start + ms(100));
        assert!((back - 0.5).abs() < 0.01 && moves, "shut on the way");
        assert_eq!(s.step(false, true, start + ms(300)), (0.0, false));
        assert_eq!(s.step(true, false, start + ms(300)), (1.0, false), "without the animation");
        assert_eq!(s.step(true, true, start + ms(301)), (1.0, false));
    }

    #[test]
    fn folders_look_as_the_settings_say() {
        let l = |w, open, keep| { let b = look(w, open, keep); (f32::from_le_bytes(b[..4].try_into().unwrap()), f32::from_le_bytes(b[4..8].try_into().unwrap()), b[8], b[9]) };
        assert_eq!(l(Which::First, true, false), (1.0, 1.0, 0, 1), "the open icon, no servers");
        assert_eq!(l(Which::First, true, true), (0.0, 0.0, 0, 0), "small icons");
        assert_eq!(l(Which::First, false, false), (0.0, 0.0, 0, 0));
        assert_eq!(l(Which::Second, true, true), (1.0, 1.0, 1, 1));
    }

    #[test]
    fn rows_and_folders_are_read() {
        assert_eq!((0..17).filter(|k| shown(*k)).collect::<Vec<_>>(), [SERVER, SPACE]);
        let entry = |w: [u64; 9]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        assert_eq!(folder(&entry([ALONE, 5, 0, 0, 0, 0, 0, 0, 0])), None);
        assert_eq!(folder(&entry([3, 5, 2, 0, 0, 0, 0, 77, 0])), Some((77, 2)));
        let all = [1u64, 2, 3, 4, 5, 6, 7, 8, 9];
        let list = [1u64, 1, 1, all.as_ptr() as u64, 1];
        assert_eq!(entries(list.as_ptr() as u64).unwrap(), entry(all));
        let rows = [SERVER as u64, 4, 0, 9];
        let mut rail = vec![0u64; 0x400 / 8];
        (rail[ROWS_AT as usize / 8], rail[ROWS_AT as usize / 8 + 1]) = (rows.as_ptr() as u64, 2);
        assert_eq!([0, 1, 2, usize::MAX].map(|i| row_at(rail.as_ptr() as u64, i)), [Some((SERVER, 4)), Some((0, 9)), None, None]);
    }

    #[test]
    fn an_entity_lives_while_it_is_counted() {
        let slots = [0u64, 0, 2, 7, 0, 7];
        let counts = [1u64, 1, 0, 0, slots.as_ptr() as u64, 3];
        let at = counts.as_ptr() as u64;
        assert!(alive(at, 1 << 32 | 7));
        assert!(!alive(at, 1 << 32 | 6), "another one in its place");
        assert!(!alive(at, 2 << 32 | 7), "counted down to nothing");
        assert!(!alive(at, 3 << 32 | 7));
    }

    #[test]
    fn only_the_places_that_mean_the_channel_lists_start_get_more() {
        EXTRA.store(72f32.to_bits(), Ordering::Relaxed);
        assert_eq!(wider(0x91c4f20, 72.0), 144.0);
        // The second question of the user panel.
        assert_eq!(wider(0x7245194, 72.0), 72.0);
        EXTRA.store(0, Ordering::Relaxed);
        assert_eq!(wider(0x91c4f20, 72.0), 72.0);
        for (from, range) in STARTS { assert!((range.0..range.1).contains(&from), "{from:#x}"); }
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let wrong: Vec<String> = CALLED.into_iter().chain(HOOKED).chain(STARTS.map(|s| s.1))
            .filter_map(|r| { let h = crate::settings_menu::section_hash(&m, r); (h != Some(r.2)).then(|| format!("+{:#x} is {:#x?}", r.0, h)) }).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        for range in HOOKED { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
