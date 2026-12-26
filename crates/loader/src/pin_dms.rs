//! PinDMs in Discord's DM list, stable 2.0.102170. Research: vault `Research/Pin DMs.md`,
//! `Pin DMs - List.md` and `Pin DMs - Menus.md`.
//!
//! One function hands out the DM ids in the order shown (`+0x6fd1b90`). Vinny puts numbers no
//! channel can have among them, for headers and empty rows, and draws those rows itself: so the
//! list's own count, heights, scrolling and keys stay right. The list only takes new rows when
//! `+0xfd022c`, run at the start of every window draw, is told to; Vinny tells it when the pins or
//! the selected DM changed. Between two such passes the rows stay as they are, whatever changes.
//!
//! The first category's header stands where Discord's own was, at the end of the fixed rows;
//! Discord's comes later, among the ids. Once per visit Discord copies the ids into an event of its
//! analytics: that one copy gets Discord's own list, never the pins.
//!
//! All of it on Discord's UI thread. Names and ids are never logged (D15).
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use vinny::plugins::pin_dms::{Pinned, Step, CATEGORIES, COLLAPSED};
use vinny_hook::inline::safe_read;

use crate::category_dialog::{self, Draft, DEFAULT_COLOUR};
use crate::menus::{Colour, Line, Words};
use crate::settings_page::Element;
use crate::translation_row::STRING;
use crate::ui::{self, Color};

type Range = (u64, u64, u64);

/// Hooked: the pass before each draw, the ids in order, one row, the rows the keyboard can be on,
/// and the unread counts the Alt+Shift keys go by.
const PASS: Range = (0xfd022c, 0xfd05ec, 0x95b644b67323f4ff);
const IDS: Range = (0x6fd1b90, 0x6fd1c64, 0xefa248ae0e739d78);
const ROW: Range = (0xfad050, 0xfad774, 0xe4d779cf0b498adc);
const FOCUS: Range = (0xfa9b08, 0xfa9c28, 0xc712df182b39b5f7);
const COUNTS: Range = (0xa8b1b44, 0xa8b1cc8, 0xd99fa702787dcc98);
/// Called: where the window is, and that as a kind and an id (it takes the first's answer over);
/// a number of pixels at the interface's size; the density of the sidebar.
const PLACE: Range = (0x6fcb07c, 0x6fcb0f4, 0xb23fdb5ec2d14be6);
const PLACE_ID: Range = (0xfcf018, 0xfcf21c, 0x4481095785eaf51f);
const PIXELS: Range = (0xa729540, 0xa729570, 0x4c31a413ff0b5bbe);
const DENSITY: Range = (0x9c68880, 0x9c688b0, 0x537fd2368741fd33);
/// Relied on: the list's sync, the fixed rows and header, the index of a row to its id, the scroll
/// to the selected DM, the page's state, its sections, the keys, and what leads to the pass.
const RELIED: [Range; 11] = [
    (0xfac1d8, 0xfacbe0, 0x786102aaab95a849),
    (0xfaa97c, 0xfac1d8, 0xabc0c93cc2d3757d),
    (0xfacd38, 0xfacdfc, 0xfbdec657f6becba1),
    (0xfacdfc, 0xfacfc8, 0x383949f414f1eb23),
    (0xf8879c, 0xf88be4, 0x5f7368455017287f),
    (0xfaa85c, 0xfaa904, 0xbfd2bb50e7d0c4b4),
    (0x6fd41cc, 0x6fd4b44, 0xd3e7793b42f3fdac),
    (0x71b2098, 0x71b2514, 0x0a6222b697f2a0f6),
    (0x71125e4, 0x71128dc, 0xb9231f8b7b5390ef),
    (0xfc2ef4, 0xfc30f4, 0x3409fbc8b891fe3c),
    (0x94b494c, 0x94b4c60, 0xb51ad6867813fcee),
];
/// The thread-local the density is in, as the header asks for it.
const DENSITY_KEY: u64 = 0x19d4a388;
/// In the panel: the DM page's state. In that: whether the visit was told to analytics.
const STATE: u64 = 0x4f8;
const TOLD: u64 = 0x148;
/// `Workspace`'s type id, in its Context.
pub(crate) const WORKSPACE: [u64; 2] = [0x4ae0e8f979a64bb4, 0xeaf9cb88df5d46f9];
/// In the Workspace: its place model; in that: the client of the account it shows.
const MODEL: u64 = 0xaf8;
const CLIENT: u64 = 0xe0;
/// A place that is a DM or a group DM.
const DM: u64 = 7;

const PLUGIN: &str = "PinDMs";

/// Numbers among the ids that stand for Vinny's rows. No id is under 1 << 22. Each always has the
/// same height: the list keeps heights by them. Discord's own header; a row of nothing, so that the
/// list is never empty; and per category (after the first) its header, and the room of one DM.
const FIRST_ID: u64 = 1 << 22;
const DISCORDS: u64 = 1;
const NOTHING: u64 = 2;
const HEADER: u64 = 1 << 16;
const GAP: u64 = 2 << 16;

/// Actions of the headers ("PINS"): a category's by its place, and Discord's own.
const TAG: u64 = 0x5049_4e53_0000_0000;
const OWN_HEADER: u64 = TAG | 0xffff_ffff;
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }
/// Mouse buttons as this build stores them, and where in the event.
const BUTTON: u64 = 0x10;
const LEFT: u8 = 2;
const RIGHT: u8 = 3;

static BASE: AtomicU64 = AtomicU64::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static APP: AtomicU64 = AtomicU64::new(0);
static ORIGINALS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The pins, while the plugin is on.
static PINNED: Mutex<Option<Pinned>> = Mutex::new(None);
/// Counts up with each change.
static REVISION: AtomicU64 = AtomicU64::new(0);

fn pinned() -> std::sync::MutexGuard<'static, Option<Pinned>> { PINNED.lock().unwrap_or_else(|e| e.into_inner()) }
fn changed() {
    REVISION.fetch_add(1, Ordering::Relaxed);
    if HOOKED.load(Ordering::Relaxed) { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}

/// The plugin was switched on (or its settings changed), or off.
pub fn set(now: Option<Pinned>) {
    *pinned() = now;
    changed();
}

/// Changes the pins as the user asked: shown at once, and saved.
fn change(what: impl FnOnce(&mut Pinned)) {
    let (before, now) = {
        let mut all = pinned();
        let Some(p) = all.as_mut() else { return };
        let before = (p.saved(), p.collapsed);
        what(p);
        (before, (p.saved(), p.collapsed))
    };
    if now == before { return; }
    changed();
    if now.0 != before.0 { crate::native::set_text_setting(PLUGIN, CATEGORIES, now.0); }
    if now.1 != before.1 { crate::native::set_text_setting(PLUGIN, COLLAPSED, now.1.to_string()); }
}

// ------------------------------------------------------------------ the rows

/// A category's header as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Head { name: String, colour: u32, collapsed: bool }

/// The rows the list was last given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Rows { ids: Vec<u64>, heads: Vec<Head>, can_collapse: bool }

/// What stands from the first DM's place on, or `None` if it is as Discord has it.
fn rows(p: &Pinned, me: u64, discords: &[u64], selected: Option<u64>) -> Option<Rows> {
    if discords.is_empty() { return None; }
    let l = p.layout(me, discords, selected);
    if l.groups.is_empty() && !p.can_collapse { return None; }
    let mut ids = Vec::with_capacity(discords.len() + 2 * l.groups.len() + 1);
    for g in &l.groups {
        // The first one's header stands before the first DM.
        if g.category > 0 { ids.push(HEADER + g.category as u64); }
        ids.extend(&g.rows);
        if g.gap { ids.push(GAP + g.category as u64); }
    }
    if l.header && !l.groups.is_empty() { ids.push(DISCORDS); }
    ids.extend(&l.rest);
    // Discord shows its picture for "no DMs" for an empty list.
    if ids.is_empty() { ids.push(NOTHING); }
    let heads = p.categories(me).iter().map(|c| Head { name: c.name.clone(), colour: c.colour, collapsed: c.collapsed }).collect();
    Some(Rows { ids, heads, can_collapse: p.can_collapse })
}

/// What a row is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum What { Discords, DiscordsHeader { can_collapse: bool }, Header(usize, Head), Gap, Nothing }

impl Rows {
    /// The row `index`, with the first DM at `first`.
    fn what(&self, index: u64, first: u64) -> What {
        let head = |i: usize| self.heads.get(i).map_or(What::Nothing, |h| What::Header(i, h.clone()));
        if index + 1 == first { return if self.heads.is_empty() { What::DiscordsHeader { can_collapse: self.can_collapse } } else { head(0) }; }
        match index.checked_sub(first).and_then(|i| self.ids.get(i as usize)) {
            None => What::Discords,
            Some(&id) if id >= FIRST_ID => What::Discords,
            Some(&DISCORDS) => What::DiscordsHeader { can_collapse: self.can_collapse },
            Some(&id) if id >= GAP => What::Gap,
            Some(&id) if id >= HEADER => head((id - HEADER) as usize),
            Some(_) => What::Nothing,
        }
    }
}

/// One window's list, by its Workspace.
#[derive(Default)]
struct List {
    workspace: u64,
    window: u64,
    cx: [u64; 5],
    rows: Option<Rows>,
    /// What the rows were made of: the revision, the account, the selected DM (if it matters).
    of: Option<(u64, Option<u64>, Option<u64>)>,
    /// In a pass that takes new rows: they are still to be made.
    renew: bool,
    /// In such a pass: the page's state, whether the visit was told before, and whether the one
    /// answer that is for analytics was given.
    panel: u64,
    told: bool,
    selected: Option<u64>,
}
thread_local! {
    static LISTS: RefCell<Vec<List>> = const { RefCell::new(Vec::new()) };
    /// The Workspace whose list Discord is working on.
    static IN: Cell<u64> = const { Cell::new(0) };
    /// The order for the keys, until they ask again.
    static KEYS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// `f` with the list of `workspace`. Never while Discord's code runs.
fn list<T>(workspace: u64, f: impl FnOnce(&mut List) -> T) -> T {
    LISTS.with(|l| {
        let mut all = l.borrow_mut();
        let i = all.iter().position(|l| l.workspace == workspace).unwrap_or_else(|| {
            // Windows closed long ago; one that is still open just gets its rows again.
            if all.len() >= 16 { all.remove(0); }
            all.push(List { workspace, ..List::default() });
            all.len() - 1
        });
        f(&mut all[i])
    })
}

/// Marks that Discord works on a list, until it is dropped.
struct Inside(u64);
impl Inside { fn new(workspace: u64) -> Self { Inside(IN.replace(workspace)) } }
impl Drop for Inside { fn drop(&mut self) { IN.set(self.0); } }

fn word(at: u64) -> Option<u64> { safe_read(at, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap())) }
/// Whether this visit of the DM page was told to analytics.
fn told(panel: u64) -> bool { word(panel + STATE).filter(|&s| s != 0).and_then(|s| safe_read(s + TOLD, 1)).is_some_and(|b| b[0] != 0) }

unsafe fn f<T: Copy>(range: Range) -> T {
    const { assert!(std::mem::size_of::<T>() == 8) };
    std::mem::transmute_copy(&(BASE.load(Ordering::Relaxed) + range.0))
}
unsafe fn original<T: Copy>(i: usize) -> T {
    const { assert!(std::mem::size_of::<T>() == 8) };
    std::mem::transmute_copy(&ORIGINALS[i].load(Ordering::Relaxed))
}

/// The DM on screen in the window of `workspace`.
unsafe fn selected(workspace: u64, cx: *const [u64; 5]) -> Option<u64> {
    #[repr(C)]
    struct Place([u64; 0x118 / 8]);
    let place = f::<unsafe extern "C-unwind" fn(u64, *const [u64; 5]) -> Place>(PLACE)(workspace, cx);
    // Takes the place over.
    let place = std::mem::ManuallyDrop::new(place);
    let [kind, id] = f::<unsafe extern "C-unwind" fn(*const Place) -> [u64; 2]>(PLACE_ID)(&*place);
    (kind == DM).then_some(id)
}

/// The account the window of `workspace` shows. The one drawn last is another's right after a switch
/// of accounts, or with two windows.
unsafe fn account(workspace: u64, app: u64) -> Option<u64> {
    let client = word(workspace + MODEL).and_then(|id| crate::question::entity(app, id)).and_then(|(model, _)| word(model + CLIENT));
    let own = client.and_then(crate::gateway::account_of);
    static SAID: AtomicBool = AtomicBool::new(false);
    if own.is_some() && !SAID.swap(true, Ordering::Relaxed) { crate::log("PinDMs: a window's own account is known"); }
    own.or_else(crate::gateway::screen_account)
}

type Pass = unsafe extern "C-unwind" fn(u64, u64, *const u64, u32, u32, u64, *const [u64; 5]);
/// Before every draw: has the list take new rows if they are others now.
unsafe extern "C-unwind" fn pass(workspace: u64, panel: u64, server: *const u64, shown: u32, all: u32, window: u64, cx: *const [u64; 5]) {
    let run: Pass = original(0);
    // An `Option` of a server: 0 for none, the home page.
    if shown as u8 == 0 || *server != 0 || !HOOKED.load(Ordering::Relaxed) { return run(workspace, panel, server, shown, all, window, cx); }
    APP.store((*cx)[0], Ordering::Relaxed);
    let me = account(workspace, (*cx)[0]);
    // Only a collapsed category looks at it.
    let wanted = me.is_some_and(|me| pinned().as_ref().is_some_and(|p| p.categories(me).iter().any(|c| c.collapsed)));
    let selected = if wanted { selected(workspace, cx) } else { None };
    let now = (REVISION.load(Ordering::Relaxed), me, selected);
    // The window's Workspace before this one is hidden or gone.
    LISTS.with(|l| if let Ok(mut l) = l.try_borrow_mut() { l.retain(|l| l.workspace == workspace || l.window != window) });
    let again = catch_unwind(AssertUnwindSafe(|| list(workspace, |l| {
        (l.window, l.cx, l.selected) = (window, *cx, selected);
        // A list nothing was ever changed in stays Discord's.
        let other = l.of != Some(now) && (l.of.is_some() || now.0 != 0);
        l.of = Some(now);
        l.renew = all as u8 != 0 || other;
        if l.renew { (l.panel, l.told) = (panel, told(panel)); }
        l.renew
    }))).unwrap_or(false);
    let _inside = Inside::new(workspace);
    run(workspace, panel, server, shown, if again { 1 } else { all }, window, cx);
    let _ = catch_unwind(AssertUnwindSafe(|| list(workspace, |l| (l.renew, l.panel) = (false, 0))));
}

/// Two words, returned in x0 and x1.
#[repr(C)]
#[derive(Clone, Copy)]
struct Slice { at: *const u64, len: usize }

/// The ids in the order shown: for the list Vinny's rows, for the keys Vinny's order.
unsafe extern "C-unwind" fn ids(workspace: u64, app: u64) -> Slice {
    // Always asked: it brings the order up to date.
    let theirs = original::<unsafe extern "C-unwind" fn(u64, u64) -> Slice>(1)(workspace, app);
    if !HOOKED.load(Ordering::Relaxed) || theirs.len == 0 && IN.get() != workspace || theirs.len > 1 << 20 { return theirs; }
    let discords = if theirs.len == 0 { &[][..] } else { std::slice::from_raw_parts(theirs.at, theirs.len) };
    catch_unwind(AssertUnwindSafe(|| {
        if IN.get() != workspace {
            let ours = ordered(account(workspace, app)?, discords)?;
            // Read before the next question.
            return KEYS.with(|k| { let mut k = k.borrow_mut(); *k = ours; Some(Slice { at: k.as_ptr(), len: k.len() }) });
        }
        list(workspace, |l| {
            if std::mem::take(&mut l.renew) {
                l.rows = l.of.and_then(|(_, me, _)| rows(pinned().as_ref()?, me?, discords, l.selected));
            }
            // Set right before the one question that is for analytics.
            if l.panel != 0 && !l.told && told(l.panel) {
                l.told = true;
                return None;
            }
            l.rows.as_ref().map(|r| Slice { at: r.ids.as_ptr(), len: r.ids.len() })
        })
    })).ok().flatten().unwrap_or(theirs)
}

/// The order the keys go through `ids` in, if it is another one.
fn ordered(me: u64, ids: &[u64]) -> Option<Vec<u64>> {
    let keys = pinned().as_ref()?.keys(me, ids);
    (keys.len() <= ids.len() && keys != ids).then_some(keys)
}

/// The rows the keyboard can be on: (key, index) pairs. Takes Vinny's out.
unsafe extern "C-unwind" fn focus(iterator: *const u64) -> Words {
    // It has the first DM's index, by address.
    let first = word(iterator.add(3).read()).unwrap_or(0);
    let Words(mut out) = original::<unsafe extern "C-unwind" fn(*const u64) -> Words>(3)(iterator);
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let workspace = IN.get();
        if workspace == 0 || out[2] == 0 { return; }
        let pairs = std::slice::from_raw_parts_mut(out[1] as *mut [u64; 2], out[2] as usize);
        out[2] = list(workspace, |l| l.rows.as_ref().map(|r| keep(pairs, |&[_, i]| r.what(i, first) == What::Discords))).unwrap_or(pairs.len()) as u64;
    }));
    Words(out)
}

/// Moves what `stays` to the front, in order; how many.
fn keep<T: Copy>(all: &mut [T], stays: impl Fn(&T) -> bool) -> usize {
    let mut n = 0;
    for i in 0..all.len() {
        if stays(&all[i]) { all[n] = all[i]; n += 1; }
    }
    n
}

/// The unread counts for the Alt+Shift keys: `{buffer, next, capacity, end, cache}` of ids. Puts
/// them in Vinny's order, in place.
extern "C" fn counts(_: u64, regs: *const [u64; 9]) {
    if !HOOKED.load(Ordering::Relaxed) { return; }
    let _ = catch_unwind(|| unsafe {
        let it = (*regs)[0] as *mut u64;
        let (next, end) = (it.add(1).read(), it.add(3).read());
        let n = (end.saturating_sub(next) / 8) as usize;
        if n == 0 || n > 1 << 20 { return; }
        let ids = std::slice::from_raw_parts_mut(next as *mut u64, n);
        if let Some(ours) = crate::gateway::screen_account().and_then(|me| ordered(me, ids)) {
            ids[..ours.len()].copy_from_slice(&ours);
            it.add(3).write(next + ours.len() as u64 * 8);
        }
    });
}
extern "C" fn counted(_: u64, _: *const [u64; 9]) {}

// ------------------------------------------------------------------ drawing

type Row = unsafe extern "C-unwind" fn(u64, u64, u64, *const u8, u64, *const [u64; 5]) -> Element;

unsafe extern "C-unwind" fn row(workspace: u64, panel: u64, index: u64, sections: *const u8, window: u64, cx: *const [u64; 5]) -> Element {
    let discords: Row = original(2);
    let _inside = Inside::new(workspace);
    // The fixed rows, Message Requests if there is that row, then the header.
    let first = (sections.add(0x10) as *const u64).read() + sections.add(0x18).read() as u64 + 1;
    let what = catch_unwind(AssertUnwindSafe(|| list(workspace, |l| l.rows.as_ref().map_or(What::Discords, |r| r.what(index, first))))).unwrap_or(What::Discords);
    match what {
        What::Discords => discords(workspace, panel, index, sections, window, cx),
        What::DiscordsHeader { can_collapse } => {
            let theirs = discords(workspace, panel, first - 1, sections, window, cx);
            if can_collapse { pressable(theirs) } else { theirs }
        }
        What::Header(i, head) => header(i, &head),
        What::Gap => blank(pixels(44.0)),
        What::Nothing => blank(1.0),
    }
}

/// This many pixels, at the interface's size.
unsafe fn pixels(px: f32) -> f32 { px * f::<unsafe extern "C-unwind" fn(u32) -> f32>(PIXELS)(1) }

/// A SharedString of its own, freed by whoever it is moved into.
unsafe fn string(text: &str) -> [u64; 3] { f::<unsafe extern "C-unwind" fn(*const u8, usize) -> [u64; 3]>(STRING)(text.as_ptr(), text.len()) }

unsafe fn blank(height: f32) -> Element {
    let mut row = ui::div();
    ui::style(&mut row).width_fraction(1.0).height(height);
    ui::finish(row)
}

/// Discord's header with a press on its text; its two buttons at the right keep theirs, and the
/// mouse still reaches all of it.
unsafe fn pressable(theirs: Element) -> Element {
    let mut all = ui::div();
    ui::style(&mut all).width_fraction(1.0);
    ui::add_element(&mut all, theirs);
    let mut over = ui::div();
    ui::style(&mut over).absolute().left(0.0).right(pixels(64.0)).bottom(0.0).height(pixels(24.0));
    ui::on_press(&mut over, OWN_HEADER);
    ui::add_div(&mut all, over);
    ui::finish(all)
}

fn colour(rgb: u32) -> Color {
    let c = crate::colours::Hsla::from_rgba(rgb << 8 | 0xff);
    Color(c.h, c.s, c.l, c.a)
}

const GREY: Color = Color(0.0, 0.0, 0.7, 1.0);
const LINE: Color = Color(0.0, 0.0, 1.0, 0.08);

/// A category's header. The first stands in Discord's own header's place, with its divider, and
/// must be as high as that: 49. The others are 40, as in Vencord.
unsafe fn header(i: usize, head: &Head) -> Element {
    let mut all = ui::div();
    ui::style(&mut all).flex_column().width_fraction(1.0).height(pixels(if i == 0 { 49.0 } else { 40.0 }));
    if i == 0 {
        let mut divider = ui::div();
        ui::style(&mut divider).absolute().top(pixels(12.0)).left(pixels(8.0)).right(0.0).height(1.0).background(crate::composer::themed("border-subtle", LINE));
        ui::add_div(&mut all, divider);
    }
    // Where Discord's text starts, by the sidebar's density.
    let density = f::<unsafe extern "C-unwind" fn(u64) -> u32>(DENSITY)(BASE.load(Ordering::Relaxed) + DENSITY_KEY);
    let left = [12.0, 16.0, 20.0].get(density as u8 as usize).copied().unwrap_or(16.0);
    let mut line = ui::div();
    ui::style(&mut line).absolute().left(pixels(left)).right(0.0).bottom(pixels(4.0)).height(pixels(20.0))
        .flex_row().center().text_size(pixels(14.0)).medium().text_color(colour(head.colour));
    let mut name = ui::div();
    ui::style(&mut name).one_line();
    ui::add_string(&mut name, string(&head.name));
    ui::add_div(&mut line, name);
    let icon = if head.collapsed { "icons/ChevronSmallRight.svg" } else { "icons/ChevronSmallDown.svg" };
    let mut arrow = ui::div();
    ui::style(&mut arrow).keep_size();
    ui::add_icon(&mut arrow, icon, pixels(16.0), crate::composer::themed("interactive-icon-default", GREY));
    ui::add_div(&mut line, arrow);
    ui::add_div(&mut all, line);
    ui::on_press(&mut all, TAG | i as u64);
    ui::finish(all)
}

// ------------------------------------------------------------------ presses and menus

/// A press on a header: left opens or collapses, right opens the category's menu.
pub fn pressed(action: u64, event: u64, window: u64, _app: u64) {
    let button = safe_read(event + BUTTON, 1).map_or(0, |b| b[0]);
    if action == OWN_HEADER {
        if button == LEFT { change(|p| if p.can_collapse { p.collapsed = !p.collapsed }); }
        return;
    }
    let i = (action & 0xffff_ffff) as usize;
    // The window's Workspace and account, as its rows were made.
    let Some((workspace, cx, Some((_, Some(me), _)))) = LISTS.with(|l| l.borrow().iter().find(|l| l.window == window).map(|l| (l.workspace, l.cx, l.of))) else { return };
    let Some(id) = pinned().as_ref().and_then(|p| Some(p.categories(me).get(i)?.id.clone())) else { return };
    match button {
        LEFT => change(|p| p.toggle(me, &id)),
        RIGHT => {
            let Some(lines) = pinned().as_ref().map(|p| category_menu(p, me, &id)) else { return };
            if cx[3..] != WORKSPACE { return crate::log("PinDMs: this window's main view isn't what Vinny knows; no menu"); }
            // gpui panics on one that is gone.
            if unsafe { crate::question::entity(cx[0], cx[1]) }.is_none_or(|(data, _)| data != workspace) { return crate::log("PinDMs: the window's main view changed; no menu"); }
            unsafe { crate::menus::open(workspace, cx, event, window, "vinny-pin-dms-header", &lines) }
        }
        _ => {}
    }
}

fn item(label: impl Into<String>, colour: Colour, act: impl Fn(u64, u64) + 'static) -> Line { Line::Item(label.into(), colour, Rc::new(act)) }
/// An item that changes the pins.
fn changes(label: impl Into<String>, colour: Colour, what: impl Fn(&mut Pinned) + 'static) -> Line { item(label, colour, move |_, _| change(&what)) }

fn category_menu(p: &Pinned, me: u64, id: &str) -> Vec<Line> {
    let own = || id.to_string();
    let id = own();
    let mut out = vec![item("Edit Category", Colour::Normal, move |window, app| edit(me, &id, window, app))];
    for (label, step) in [("Move Up", Step::Up), ("Move Down", Step::Down)] {
        let id = own();
        if p.category_step(me, &id, step).is_some() { out.push(changes(label, Colour::Normal, move |p| p.move_category(me, &id, step))); }
    }
    out.push(Line::Separator);
    let id = own();
    out.push(changes("Delete Category", Colour::Danger, move |p| p.delete(me, &id)));
    out
}

/// What "Pin DMs" opens in the menu of a DM or group DM, while the plugin is on.
pub fn channel_menu(me: u64, channel: u64) -> Option<Vec<Line>> {
    if !HOOKED.load(Ordering::Relaxed) { return None; }
    pinned().as_ref().map(|p| pin_lines(p, me, channel))
}

fn pin_lines(p: &Pinned, me: u64, channel: u64) -> Vec<Line> {
    let mut out = Vec::new();
    if p.place(me, channel).is_none() {
        out.push(item("Add Category", Colour::Brand, move |window, app| create(me, channel, window, app)));
        if !p.categories(me).is_empty() { out.push(Line::Separator); }
        for c in p.categories(me) {
            let id = c.id.clone();
            out.push(changes(c.name.clone(), Colour::Normal, move |p| p.pin(me, &id, channel)));
        }
        return out;
    }
    out.push(changes("Unpin DM", Colour::Danger, move |p| p.unpin(me, channel)));
    for (label, step) in [("Move Up", Step::Up), ("Move Down", Step::Down)] {
        if p.channel_step(me, channel, step).is_some() { out.push(changes(label, Colour::Normal, move |p| p.move_channel(me, channel, step))); }
    }
    out
}

/// The popup, and what comes of it.
fn ask(title: &'static str, button: &'static str, draft: Draft, window: u64, app: u64, then: impl FnOnce(&mut Pinned, Draft) + Send + 'static) {
    category_dialog::open(window, app, title, button, draft, move |draft| change(|p| then(p, draft)));
}
fn create(me: u64, channel: u64, window: u64, app: u64) {
    let Some(name) = pinned().as_ref().map(|p| p.new_name(me)) else { return };
    ask("New Category", "Create", Draft { name, colour: DEFAULT_COLOUR }, window, app, move |p, d| p.create(me, new_id(), d.name, d.colour, channel));
}
fn edit(me: u64, id: &str, window: u64, app: u64) {
    let Some(draft) = pinned().as_ref().and_then(|p| p.categories(me).iter().find(|c| c.id == id).map(|c| Draft { name: c.name.clone(), colour: c.colour })) else { return };
    let id = id.to_string();
    ask("Edit Category", "Save", draft, window, app, move |p, d| p.edit(me, &id, d.name, d.colour));
}
/// An id no other category has: when it was made.
fn new_id() -> String {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_micros() as u64);
    let next = |last: u64| now.max(last + 1);
    let id = next(LAST.try_update(Ordering::Relaxed, Ordering::Relaxed, |last| Some(next(last))).unwrap_or(0));
    format!("{id:x}")
}

// ------------------------------------------------------------------ install

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in guards() {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    if !ui::prepare(m, slide) { return Err("Vinny can't build Discord's boxes on this Discord".into()); }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    for range in [PASS, IDS, ROW, FOCUS, COUNTS] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    let hooks = [(PASS, pass as *const () as usize), (IDS, ids as *const () as usize), (ROW, row as *const () as usize), (FOCUS, focus as *const () as usize)];
    for (i, (range, new)) in hooks.into_iter().enumerate() {
        let hook = unsafe { vinny_hook::inline::install(at(range), new)? };
        ORIGINALS[i].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    std::mem::forget(unsafe { vinny_hook::inline::around(at(COUNTS), 0, counts, counted)? });
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}
fn guards() -> impl Iterator<Item = Range> { [PASS, IDS, ROW, FOCUS, COUNTS, PLACE, PLACE_ID, PIXELS, DENSITY, STRING].into_iter().chain(RELIED) }

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u64 = 1;
    const A: u64 = 10 << 22;
    const B: u64 = 11 << 22;
    const C: u64 = 12 << 22;
    const D: u64 = 13 << 22;

    /// "a" holds A, "b" holds B.
    fn two() -> Pinned {
        let mut p = Pinned::default();
        p.create(ME, "a".into(), "First".into(), 1, A);
        p.create(ME, "b".into(), "Second".into(), 2, B);
        p
    }
    fn labels(lines: &[Line]) -> Vec<(String, Colour)> {
        lines.iter().map(|l| match l { Line::Separator => ("|".into(), Colour::Normal), Line::Item(label, colour, _) => (label.clone(), *colour), _ => unreachable!("PinDMs has no such line") }).collect()
    }
    fn names(lines: &[Line]) -> Vec<String> { labels(lines).into_iter().map(|l| l.0).collect() }

    #[test]
    fn the_first_header_stands_in_the_place_of_discords() {
        let r = rows(&two(), ME, &[C, B, A, D], None).unwrap();
        assert_eq!(r.ids, [A, HEADER + 1, B, DISCORDS, C, D]);
        let what: Vec<_> = (4..12).map(|i| r.what(i, 6)).collect();
        let head = |i: usize| What::Header(i, r.heads[i].clone());
        assert_eq!(what, [What::Discords, head(0), What::Discords, head(1), What::Discords, What::DiscordsHeader { can_collapse: false }, What::Discords, What::Discords]);
        assert_eq!(r.what(12, 6), What::Discords, "Discord's room at the end");
    }

    #[test]
    fn nothing_to_change_leaves_the_list_to_discord() {
        assert_eq!(rows(&Pinned::default(), ME, &[A], None), None);
        assert_eq!(rows(&two(), ME, &[], None), None, "no DMs: Discord's own picture");
        assert_eq!(rows(&two(), 2, &[A], None), None, "another account");
    }

    #[test]
    fn the_list_is_never_empty() {
        let mut p = two();
        p.toggle(ME, "a");
        p.delete(ME, "b");
        let r = rows(&p, ME, &[A], None).unwrap();
        assert_eq!((r.ids.clone(), r.what(6, 6)), (vec![NOTHING], What::Nothing));
        let mut p = Pinned::default();
        (p.can_collapse, p.collapsed) = (true, true);
        let r = rows(&p, ME, &[A, B], None).unwrap();
        assert_eq!((r.ids.clone(), r.what(5, 6)), (vec![NOTHING], What::DiscordsHeader { can_collapse: true }));
    }

    #[test]
    fn an_empty_category_has_the_room_of_one() {
        let mut p = two();
        p.unpin(ME, B);
        let r = rows(&p, ME, &[A, B], None).unwrap();
        assert_eq!(r.ids, [A, HEADER + 1, GAP + 1, DISCORDS, B]);
        assert_eq!(r.what(8, 6), What::Gap);
    }

    #[test]
    fn vinnys_rows_are_no_ids() {
        assert!([DISCORDS, NOTHING, HEADER + 999, GAP + 999].iter().all(|&id| id < FIRST_ID));
    }

    #[test]
    fn the_keyboard_skips_vinnys_rows() {
        let r = rows(&two(), ME, &[C, B, A], None).unwrap();
        let mut pairs = [[1u64, 0], [2, 6], [3, 7], [4, 8], [5, 9], [6, 10]];
        let n = keep(&mut pairs, |&[_, i]| r.what(i, 6) == What::Discords);
        assert_eq!(&pairs[..n], [[1, 0], [2, 6], [4, 8], [6, 10]]);
    }

    #[test]
    fn menus_say_what_vencords_do() {
        let p = two();
        assert_eq!(labels(&pin_lines(&p, ME, C)), [("Add Category".into(), Colour::Brand), ("|".into(), Colour::Normal), ("First".into(), Colour::Normal), ("Second".into(), Colour::Normal)]);
        assert_eq!(names(&pin_lines(&p, 2, C)), ["Add Category"]);
        assert_eq!(labels(&pin_lines(&p, ME, A)), [("Unpin DM".into(), Colour::Danger)]);
        let mut custom = two();
        custom.custom_order = true;
        custom.pin(ME, "a", C);
        assert_eq!(names(&pin_lines(&custom, ME, A)), ["Unpin DM", "Move Down"]);
        assert_eq!(names(&pin_lines(&custom, ME, C)), ["Unpin DM", "Move Up"]);
        assert_eq!(names(&category_menu(&p, ME, "a")), ["Edit Category", "Move Down", "|", "Delete Category"]);
        assert_eq!(labels(&category_menu(&p, ME, "b")).pop().unwrap(), ("Delete Category".into(), Colour::Danger));
    }

    #[test]
    fn ids_are_new_each_time() {
        let ids: std::collections::HashSet<_> = (0..200).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 200);
    }

    #[test]
    fn its_headers_are_nobody_elses() {
        for a in [TAG, OWN_HEADER] {
            assert!(owns(a) && !crate::question::owns(a) && !crate::drive_upload::owns(a) && !crate::timestamp_picker::owns(a) && !crate::server_list::owns(a)
                && !crate::translate_dialog::owns(a) && !crate::hidden_page::owns(a) && !crate::who_reacted::owns(a) && !category_dialog::owns(a));
        }
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in guards() { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [PASS, IDS, ROW, FOCUS, COUNTS] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
        assert!(!crate::hidden_channels::tests::reads_stack_arguments(&crate::hidden_channels::tests::code(&m, COUNTS)));
    }
}
