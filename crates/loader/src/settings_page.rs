//! Vinny's page in the content area of Discord's settings.
//!
//! Discord builds most settings pages with their own functions, and a few
//! "section" pages with one shared renderer. So, as Sunbird's pages appear to,
//! a Vinny page is a section page wearing Vinny's content:
//!
//! 1. Clicking a Vinny row switches Discord to a hidden section page, with
//!    Discord's own page setter (which also redraws). Sunbird's rows use the
//!    same page, so the sidebar's "bring the selected row into view" is dropped
//!    while Vinny's page is open (see `sidebar_scroll`).
//! 2. The small function wrapping the section renderer is hooked: while a Vinny
//!    row is selected, the element it returns is swapped for Vinny's, built from
//!    Discord's own UI pieces (see `ui`). The Plugins page is laid
//!    out like Vencord's.
//! 3. Popups are drawn over the whole settings screen: while one is open, the
//!    function drawing that screen is wrapped (see `layer`).
//!
//! The wrapper is hooked rather than the renderer because Sunbird hooks the
//! renderer for its own pages; this way the two chain.
//!
//! The header's page name comes from one function, which Sunbird hooks too, so
//! there Vinny goes in front of Sunbird's hook (see `hook_title`).

#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::settings_menu::{fnv, CLICKED, ROWS};
use vinny::plugins::text_replace::{self as text_rules, RuleData};
use crate::{native, ui};

/// Offsets from the start of Discord's executable, for one build (see `builds`).
pub struct PageBuild {
    /// Wraps the section renderer: (id, &args) -> element in x8. args[0] is the
    /// settings view's state.
    pub content: u64,
    /// The state byte naming the Discord page on screen.
    pub page_at: u64,
    /// A page drawn by the section renderer that has no row of its own
    /// (Discord's staff-only "Phoenix Dev"; its number differs per build).
    pub section_page: u8,
    /// Wraps the sidebar builder: (closure, state, state's type, app). The view's
    /// handle is at closure[1].
    pub sidebar: u64,
    /// The name shown in a page's header: (page) -> SharedString in x8.
    pub title: u64,
    /// Sets the settings page and redraws: (state, page, &Context).
    pub set_page: u64,
    /// gpui `App::notify(app, id_low, id_high)`: redraw the view with this id.
    pub notify: u64,
    /// Where in the App notify's hash table is (control bytes, then its mask).
    pub notify_table: u64,
    /// (start, end, FNV-1a) of the code these addresses were read from: the
    /// wrapper, the renderer, the text builder (used by `ui`), the sidebar wrapper, the page
    /// setter (where `page_at` and `PAGE_FLAGS` come from), notify and the page name.
    pub check: [(u64, u64, u64); 7],
    /// Draws the whole settings screen: (its state, window, app) -> element in
    /// x8. Hooked for popups, and only if this check matches.
    pub layer: (u64, u64, u64),
    /// gpui `Window::request_animation_frame(window, app)`: draw again next
    /// frame. From 2.0.101989 on it takes only the window, and ignores the rest.
    /// Without a match popups appear without animation.
    pub next_frame: (u64, u64, u64),
    /// The settings sidebar's scroll handler (see `sidebar_scroll`).
    pub scroll: (u64, u64, u64),
}

/// The handler's request to bring one row into view (0 is none).
const REVEAL_ROW: u64 = 1;

fn build() -> &'static PageBuild { &crate::builds::get().page }

/// A byte of the settings screen's state that it sets (to 0 or 1) every time it
/// draws something, and leaves alone when settings are closed.
const LAYER_DREW: u64 = 0x68;

#[path = "my_plugins_page.rs"]
mod my_plugins_page;

/// What each row's page says for now, in the rows' order.
const PLACEHOLDERS: [&str; 7] = [
    "Vinny: this page isn't built yet",
    "Vinny Plugins: this page isn't built yet",
    "My Plugins: this page isn't built yet",
    "Vinny Themes: this page isn't built yet",
    "Vinny Updater: this page isn't built yet",
    "Vinny Backup & Restore: this page isn't built yet",
    "Vinny Patch Helper: this page isn't built yet",
];

/// A Discord element (`AnyElement`): 32 bytes, so returned through x8.
#[repr(C)]
pub struct Element(pub(crate) [u64; 4]);

/// gpui's `SharedString`: 24 bytes, so returned through x8.
#[repr(C)]
pub struct Name([u64; 3]);

/// A `SharedString` of text that is never freed.
pub(crate) fn static_string(text: &'static str) -> Name {
    Name([0x18, text.as_ptr() as u64, text.len() as u64])
}

/// The page is in x0; x1-x3 are only passed through.
type Title = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Name;
type Content = unsafe extern "C-unwind" fn(u64, *const u64) -> Element;
type Layer = unsafe extern "C-unwind" fn(u64, u64, u64) -> Element;
type NextFrame = unsafe extern "C-unwind" fn(u64, u64);
type SetPage = unsafe extern "C-unwind" fn(u64, u32, *const Context);
type Scroll = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64);
type Notify = unsafe extern "C-unwind" fn(u64, u32, u32);

/// gpui's `Context`: the app, then the view's weak handle (id, counts, type).
#[repr(C)]
struct Context { app: u64, handle: [u64; 4] }

/// The settings view as last drawn.
#[derive(Clone, Copy)]
struct View { state: u64, app: u64, handle: [u64; 4] }

static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TITLE: AtomicU64 = AtomicU64::new(0);
/// The settings screen's own drawing function, and whether it is hooked (without
/// it there are no popups).
static LAYER: AtomicU64 = AtomicU64::new(0);
/// The popup that is open: 0 none, 1 "Uh Oh!", 2 + n the nth plugin's.
static POPUP: AtomicU64 = AtomicU64::new(0);
/// When the open popup started appearing, or (if true) going away.
static FADE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
static NEXT_FRAME: AtomicU64 = AtomicU64::new(0);
/// What is typed in the Plugins page's search field. Made when the page is first
/// opened, and kept.
static SEARCH: Mutex<Option<ui::Entity>> = Mutex::new(None);
/// The Patch Helper's Find and Match boxes.
static FIND_INPUT: Mutex<Option<ui::Entity>> = Mutex::new(None);
static MATCH_INPUT: Mutex<Option<ui::Entity>> = Mutex::new(None);
/// Which plugins to show: all, enabled or disabled (an index into `SHOW_NAMES`).
static SHOW: AtomicU64 = AtomicU64::new(0);
/// The tags to show, a bit per entry of `TAGS`; none means every tag.
static TAGGED: AtomicU64 = AtomicU64::new(0);
/// The filter list that is open: 0 neither, else `SHOW_MENU` or `TAG_MENU`.
static MENU: AtomicU64 = AtomicU64::new(0);
/// Whether the open popup has been logged as drawn.
static SHOWN_LOGGED: AtomicBool = AtomicBool::new(false);
/// The test button's state.
static TEST_ON: AtomicBool = AtomicBool::new(false);
static SET_PAGE: AtomicU64 = AtomicU64::new(0);
static SCROLL: AtomicU64 = AtomicU64::new(0);
static NOTIFY: AtomicU64 = AtomicU64::new(0);
static LOG: AtomicBool = AtomicBool::new(false);
static VIEW: Mutex<Option<View>> = Mutex::new(None);
/// The settings view Vinny's page was opened in.
static OPENED_IN: AtomicU64 = AtomicU64::new(0);

/// Whether Vinny's page is still what's on screen: the same settings view, still
/// on the page Vinny switched it to.
fn still_open(opened_in: u64, state: u64, page: u8) -> bool {
    opened_in == state && page == build().section_page
}

fn page_of(state: u64) -> Option<u8> {
    vinny_hook::inline::safe_read(state + build().page_at, 1).map(|b| b[0])
}

/// The Vinny row (from 0) whose page a click opened and is still on screen.
fn row_on_screen(clicked: u64, opened_in: u64, state: u64, page: u8) -> Option<usize> {
    (clicked != 0 && still_open(opened_in, state, page)).then(|| clicked as usize - 1)
}

fn open_row(state: u64) -> Option<usize> {
    row_on_screen(CLICKED.load(Ordering::Relaxed), OPENED_IN.load(Ordering::Relaxed), state, page_of(state)?)
}

fn words<const N: usize>(at: u64) -> Option<[u64; N]> {
    let b = vinny_hook::inline::safe_read(at, N * 8)?;
    Some(std::array::from_fn(|i| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap())))
}

fn view() -> Option<View> {
    *VIEW.lock().unwrap_or_else(|e| e.into_inner())
}

/// Each time the sidebar is built: remember the view, and close Vinny's page if
/// Discord moved on by some other route (or settings were opened afresh).
extern "C" fn sidebar_drawn(_: u64, regs: *const [u64; 9]) {
    let regs = unsafe { &*regs };
    let (state, app) = (regs[1], regs[3]);
    let Some([_, handle_at]) = words::<2>(regs[0]) else { return };
    let Some(handle) = words::<4>(handle_at) else { return };
    let Some(page) = page_of(state) else { return };
    *VIEW.lock().unwrap_or_else(|e| e.into_inner()) = Some(View { state, app, handle });
    log_change(state, page);
    if CLICKED.load(Ordering::Relaxed) != 0 && !still_open(OPENED_IN.load(Ordering::Relaxed), state, page) {
        CLICKED.store(0, Ordering::Relaxed);
    }
}

/// The view to act on from a click: only if its `App` is one of the handler's
/// arguments, so the pointer is known to be the live one.
fn clicked_view(view: Option<View>, args: &[u64; 3]) -> Option<View> {
    let v = view.filter(|v| args.contains(&v.app));
    if v.is_none() && LOG.load(Ordering::Relaxed) {
        crate::log(&format!("page: no view to act on (view seen: {}, args {args:x?}, app {:x?})", view.is_some(), view.map(|v| v.app)));
    }
    v
}

/// A Vinny row was clicked (with gpui's click arguments): switch Discord to the
/// section page, or if it is there already, just redraw.
pub fn open(args: [u64; 3]) {
    let set = SET_PAGE.load(Ordering::Relaxed);
    if set == 0 { return; }
    let Some(v) = clicked_view(view(), &args) else { return };
    let Some(page) = page_of(v.state) else { return };
    MENU.store(0, Ordering::Relaxed);
    make_search(v.app, args);
    OPENED_IN.store(v.state, Ordering::Relaxed);
    POPUP.store(0, Ordering::Relaxed);
    if page == build().section_page { return redraw(args); }
    // What Discord's own page rows do. The handle is only borrowed: Context has
    // no Drop, so nothing is released.
    let set: SetPage = unsafe { std::mem::transmute(set as usize) };
    let cx = Context { app: v.app, handle: v.handle };
    unsafe { set(v.state, build().section_page as u32, &cx) };
}

fn search() -> Option<ui::Entity> {
    *SEARCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// The window the settings screen last drew in (from `layer`).
static SETTINGS_WINDOW: AtomicU64 = AtomicU64::new(0);

/// Makes the search field's state, from a click (event, window, app).
/// Which of the click's arguments are the window and the app differs between
/// Discord builds (stable: the app is second). Both must be there, matched
/// against what Vinny saw elsewhere, or no text field is made.
fn make_search(app: u64, args: [u64; 3]) {
    let window = SETTINGS_WINDOW.load(Ordering::Relaxed);
    let has = |x: u64| x != 0 && args.contains(&x);
    if !ui::enabled() || !has(app) || !has(window) || app == window {
        crate::log(&format!("settings: no text fields (builders {}, app at {:?}, window at {:?})", ui::enabled(),
            args.iter().position(|&a| a == app), args.iter().position(|&a| window != 0 && a == window)));
        return;
    }
    let args = [args[0], window, app];
    for field in [&SEARCH, &FIND_INPUT, &MATCH_INPUT] {
        let mut field = field.lock().unwrap_or_else(|e| e.into_inner());
        if field.is_none() { *field = Some(unsafe { ui::new_input(app, args[1]) }); }
    }
}

/// Tells Discord an entity changed, so the views showing it are drawn again.
pub fn notify_entity(app: u64, id: u64) -> bool {
    let notify = NOTIFY.load(Ordering::Relaxed);
    if notify == 0 { return false; }
    // Discord's notify looks the entity up in a hash table of the App's (control
    // bytes at `notify_table`, then the mask; measured on stable 687742, where a
    // wrong pointer crashed there). Only call it if that table is there.
    let Some(w) = words::<2>(app + build().notify_table) else { return false };
    if w[0] == 0 || !(w[1].wrapping_add(1)).is_power_of_two() || vinny_hook::inline::safe_read(w[0], 8).is_none() { return false; }
    let f: Notify = unsafe { std::mem::transmute(notify as usize) };
    unsafe { f(app, id as u32, (id >> 32) as u32) };
    true
}

/// The window the settings screen last drew in, if any.
pub fn settings_window() -> u64 { SETTINGS_WINDOW.load(Ordering::Relaxed) }

/// Whether a popup of Vinny's own is open over the settings.
pub(crate) fn popup_is_open() -> bool { POPUP.load(Ordering::Relaxed) != 0 }

/// Asks Discord to redraw the settings view. Call only from a click handler,
/// with its first three arguments.
pub fn redraw(args: [u64; 3]) {
    let notify = NOTIFY.load(Ordering::Relaxed);
    if notify == 0 { return; }
    let Some(v) = clicked_view(view(), &args) else { return };
    let f: Notify = unsafe { std::mem::transmute(notify as usize) };
    let id = v.handle[0];
    unsafe { f(v.app, id as u32, (id >> 32) as u32) };
}

unsafe extern "C-unwind" fn content(id: u64, args: *const u64) -> Element {
    let original: Content = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    // Discord's page is always built, so its own state stays as it expects.
    let element = original(id, args);
    let Some((row, text)) = open_row(*args).and_then(|row| Some((row, *PLACEHOLDERS.get(row)?))) else { return element };
    release(&element);
    page(row, text)
}

/// What a click means: a button, or (from the numbers below up) something of
/// the nth plugin's.
pub(crate) const TEST_BUTTON: u64 = 1;
const RESTART: u64 = 2;
const CLOSE: u64 = 3;
/// A plugin that can't run yet was pressed.
const UH_OH: u64 = 4;
/// Its switch.
const PLUGIN_SWITCH: u64 = 0x100;
/// Its cog or info icon.
const DETAILS: u64 = 0x1000;
/// Its kth setting's switch: `SETTING + 0x100 * n + k`.
const SETTING: u64 = 0x10000;
/// A popup's tab (+ its number), dropdown (+ 0x100 plugin + setting) and choice
/// (+ 0x1000 plugin + 0x40 setting + choice).
const TAB_PICK: u64 = 0x70;
/// "Reset all" in a plugin's popup (+ the plugin's number).
const RESET_PLUGIN: u64 = 0x80_0000;
const CHOICE_MENU: u64 = 0x100_0000;
const CHOICE_PICK: u64 = 0x200_0000;
/// A button setting (`Kind::Action`): `BUTTON_SETTING + 0x100 * plugin + setting`, up to `BUTTON_SETTING_END`.
const BUTTON_SETTING: u64 = 0x800_0000;
const BUTTON_SETTING_END: u64 = BUTTON_SETTING + 0x100 * 0x1000;
/// The boxes of the two filters, and (from the numbers below up) their choices.
const SHOW_MENU: u64 = 5;
const TAG_MENU: u64 = 6;
const SHOW_CHOICE: u64 = 0x20;
const TAG_CHOICE: u64 = 0x30;
const SHOW_NAMES: [&str; 3] = ["Show All", "Show Enabled", "Show Disabled"];
/// Every category's name.
const TAGS: [&str; 5] = ["Appearance", "Chat", "Fun", "Privacy", "Utility"];
/// The tag filter's box, by how many tags are picked.
const TAGS_PICKED: [&str; 6] = ["Filter by Tags", "1 tag", "2 tags", "3 tags", "4 tags", "5 tags"];
/// The Plugins row's place in the sidebar rows.
const VINNY_ROW: usize = 0;
const PLUGINS_ROW: usize = 1;
const MINE_ROW: usize = 2;
const THEMES_ROW: usize = 3;
const UPDATER_ROW: usize = 4;
const BACKUP_ROW: usize = 5;
const PATCH_ROW: usize = 6;
/// The Updater page's buttons and switches.
const UPDATE_CHECK: u64 = 0x40;
const UPDATE_NOW: u64 = 0x41;
const UPDATE_NOTIFY: u64 = 0x42;
const UPDATE_AUTO: u64 = 0x43;
const UPDATE_CHECK_SOURCE: u64 = 0x44;
const UPDATE_REBUILD: u64 = 0x45;
const UPDATE_EXPAND: u64 = 0x46;
const UPDATE_PREVIEW: u64 = 0x47;
const UPDATE_PREVIEW_AVAILABLE: u64 = 0x48;
const BACKUP_EXPORT: u64 = 0x50;
const BACKUP_RESTORE: u64 = 0x51;
const BACKUP_UNDO: u64 = 0x52;
const BACKUP_FOLDER: u64 = 0x53;
const PATCH_FIND: u64 = 0x60;
const PATCH_MATCH: u64 = 0x61;
const PATCH_CHECK_ALL: u64 = 0x62;
const PATCH_SAVE: u64 = 0x63;
const PATCH_TABLES: u64 = 0x64;
/// Whether the Updater's log is open.
static LOG_OPEN: AtomicBool = AtomicBool::new(false);

/// Whether the Updater page needs frames: the updater has news to draw.
fn updater_ticking() -> bool { crate::updater::wants_frames() || crate::backup::wants_frames() || crate::patch_helper::wants_frames() }

/// The colour picker's presses: a group's tab, the main colour, a shade, a
/// hue of the palette, then the buttons.
const PICK_GROUP: u64 = 0x400;
const PICK_MAIN: u64 = 0x410;
const PICK_SHADE: u64 = 0x420;
const PICK_HUE: u64 = 0x440;
const HUES: u64 = 36;
const PICK_GREY: u64 = 0x480;
const PICK_LIGHTER: u64 = 0x481;
const PICK_DARKER: u64 = 0x482;
const PICK_MORE: u64 = 0x483;
const PICK_LESS: u64 = 0x484;
const PICK_RESET: u64 = 0x485;
const PICK_RESET_ALL: u64 = 0x486;
/// A cell of the saturation (across) and lightness (down) square.
const PICK_AREA: u64 = 0x800;
const AREA_COLUMNS: u64 = 32;
const AREA_ROWS: u64 = 16;
const OPEN_FOLDER: u64 = 7;
const OPEN_LOG: u64 = 8;
/// ShowHiddenChannels: Discord's page on why hidden channels have no name.
const HIDDEN_ANNOUNCEMENT: u64 = 10;
/// Something on the Vinny page that doesn't work yet was pressed.
const NOT_YET: u64 = 9;
/// The popup number for that (1 is the same for a plugin, from 2 its details).
const NOT_YET_POPUP: u64 = u64::MAX;

/// How long a popup takes to appear and to go, in milliseconds.
const APPEAR: f32 = 180.0;
const VANISH: f32 = 120.0;

/// How visible a popup is, from 0 to 1, `ms` after it started appearing or
/// going; and whether it has finished moving.
fn fade_at(ms: f32, going: bool) -> (f32, bool) {
    let t = (ms / if going { VANISH } else { APPEAR }).clamp(0.0, 1.0);
    // Quick at first, settling at the end.
    let eased = 1.0 - (1.0 - t).powi(3);
    (if going { 1.0 - eased } else { eased }, t >= 1.0)
}

fn fade() -> std::sync::MutexGuard<'static, Option<(Instant, bool)>> {
    FADE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the filters let a plugin through: `query` (lower case) in its name,
/// description or tag; `show` and `tagged` as in `SHOW` and `TAGGED`.
fn listed(plugin: &native::PluginRow, query: &str, show: u64, tagged: u64) -> bool {
    let on = plugin.works && plugin.enabled;
    let shown = match show { 1 => on, 2 => !on, _ => true };
    let tag = tagged == 0 || TAGS.iter().position(|&t| t == plugin.tag).is_some_and(|k| tagged & 1 << k != 0);
    let found = [plugin.name, plugin.description, plugin.tag].iter().any(|s| s.to_lowercase().contains(query));
    shown && tag && found
}

/// What a press on a filter does, if `action` is one.
fn filter(action: u64) -> bool {
    let menu = MENU.load(Ordering::Relaxed);
    if action == SHOW_MENU || action == TAG_MENU {
        MENU.store(if menu == action { 0 } else { action }, Ordering::Relaxed);
    } else if let Some(show) = action.checked_sub(SHOW_CHOICE).filter(|&k| k < SHOW_NAMES.len() as u64) {
        SHOW.store(show, Ordering::Relaxed);
        MENU.store(0, Ordering::Relaxed);
    } else if let Some(k) = action.checked_sub(TAG_CHOICE).filter(|&k| k < TAGS.len() as u64) {
        // Several tags can be picked, so the list stays open.
        TAGGED.fetch_xor(1 << k, Ordering::Relaxed);
    } else {
        return false;
    }
    true
}

/// A filter: a box naming the choice, and while open the choices under it
/// (name, whether picked, action).
unsafe fn dropdown(label: &'static str, menu: u64, choices: &[(&'static str, bool, u64)]) -> ui::Div {
    let open = MENU.load(Ordering::Relaxed) == menu;
    let mut dropdown = ui::column(4.0);
    ui::style(&mut dropdown).width_fraction(0.5);
    let line = |text: &'static str, mark: Option<&'static str>, action: u64| {
        let mut line = ui::div();
        ui::style(&mut line).flex_row().center().gap(8.0).padding_sides(8.0, 12.0);
        let mut words = ui::div();
        ui::style(&mut words).width_fraction(1.0);
        ui::add_text(&mut words, text);
        ui::add_div(&mut line, words);
        if let Some(mark) = mark { ui::add_icon(&mut line, mark, 16.0, ICON); }
        ui::on_press(&mut line, action);
        line
    };
    let arrow = if open { "icons/ChevronSmallUp.svg" } else { "icons/ChevronSmallDown.svg" };
    let mut head = line(label, Some(arrow), menu);
    ui::style(&mut head).radius(8.0).border(1.0, OUTLINE);
    ui::add_div(&mut dropdown, head);
    if open {
        let mut list = card(OUTLINE);
        ui::style(&mut list).padding(4.0).gap(0.0);
        for &(name, picked, action) in choices {
            ui::add_div(&mut list, line(name, picked.then_some("icons/CheckmarkSmall.svg"), action));
        }
        ui::add_div(&mut dropdown, list);
    }
    dropdown
}

/// The "Filters" part of the Plugins page.
unsafe fn filters(page: &mut ui::Div) {
    heading(page, "Filters");
    if let Some(input) = search() { ui::add_field(page, &input, "Search for a plugin..."); }
    let (show, tagged) = (SHOW.load(Ordering::Relaxed), TAGGED.load(Ordering::Relaxed));
    let mut row = ui::div();
    ui::style(&mut row).flex_row().gap(12.0);
    let shows: Vec<_> = SHOW_NAMES.iter().enumerate().map(|(k, &name)| (name, show == k as u64, SHOW_CHOICE + k as u64)).collect();
    ui::add_div(&mut row, dropdown(SHOW_NAMES[show as usize % SHOW_NAMES.len()], SHOW_MENU, &shows));
    let tags: Vec<_> = TAGS.iter().enumerate().map(|(k, &name)| (name, tagged & 1 << k != 0, TAG_CHOICE + k as u64)).collect();
    ui::add_div(&mut row, dropdown(TAGS_PICKED[tagged.count_ones() as usize % TAGS_PICKED.len()], TAG_MENU, &tags));
    ui::add_div(page, row);
}

/// The popup an action opens, as kept in `POPUP`.
fn popup_for(action: u64) -> Option<u64> {
    match action {
        CLOSE => Some(0),
        UH_OH => Some(1),
        NOT_YET => Some(NOT_YET_POPUP),
        a if (DETAILS..SETTING).contains(&a) => Some(2 + a - DETAILS),
        _ => None,
    }
}

pub(crate) fn test_is_on() -> bool {
    TEST_ON.load(Ordering::Relaxed)
}

/// The page of the nth row; `line` is what it says until it is built.
unsafe fn page(row: usize, line: &'static str) -> Element {
    if !ui::enabled() { return ui::text(line); }
    if row == VINNY_ROW { return vinny_page(); }
    if row == PLUGINS_ROW { return plugins_page(); }
    if row == MINE_ROW { return my_plugins_page::page(); }
    if row == THEMES_ROW { return themes_page(); }
    if row == UPDATER_ROW { return updater_page(); }
    if row == BACKUP_ROW { return backup_page(); }
    if row == PATCH_ROW { return patch_page(); }
    let (state, label) = if test_is_on() {
        ("On. The click reached Vinny.", "Turn off")
    } else {
        ("Off. Click to check that Vinny's buttons work.", "Turn on")
    };
    let mut column = ui::column(16.0);
    ui::add_text(&mut column, line);
    let button = ui::button("vinny-test", label, TEST_BUTTON);
    ui::add_row(&mut column, "Test button", state, button);
    ui::finish(column)
}

/// The wordmark, kept inside the library and written out for Discord to read.
const WORDMARK: &[u8] = include_bytes!("../../../icons/out/vinny-wordmark-560.png");

fn wordmark() -> Option<&'static ui::SharedPath> {
    static PATH: std::sync::OnceLock<Option<ui::SharedPath>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| picture("vinny-wordmark.png", WORDMARK)).as_ref()
}

/// A picture of Vinny's own, written out for Discord to read.
fn picture(name: &str, bytes: &[u8]) -> Option<ui::SharedPath> {
    let file = crate::data_dir()?.join(name);
    if std::fs::read(&file).ok().as_deref() != Some(bytes) {
        std::fs::write(&file, bytes).map_err(|e| crate::log(&format!("couldn't save the logo: {e}"))).ok()?;
    }
    ui::SharedPath::new(file.as_os_str().as_encoded_bytes())
}

/// The banner's dark red, the light writing on it, the faint fill of a quick action
/// and the grey of its icon.
const BANNER: ui::Color = ui::Color(0.0, 0.8, 0.14, 1.0);
const BANNER_TEXT: ui::Color = ui::Color(0.0, 0.0, 0.95, 1.0);
const ACTION: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.04);
const ICON: ui::Color = ui::Color(0.0, 0.0, 0.75, 1.0);

/// Vencord's quick actions, those that do something first: label, icon, what
/// pressing it does, and whether that works yet.
const ACTIONS: [(&str, &str, u64, bool); 3] = [
    ("Relaunch Discord", "icons/Refresh.svg", RESTART, true),
    ("Open Settings Folder", "icons/Folder.svg", OPEN_FOLDER, true),
    ("Open Log", "icons/File.svg", OPEN_LOG, true),
];

unsafe fn banner() -> ui::Div {
    let mut banner = ui::div();
    ui::style(&mut banner).flex_row().center().gap(24.0).padding_sides(24.0, 32.0).radius(12.0).background(BANNER).text_color(BANNER_TEXT);
    let mut words = ui::column(8.0);
    ui::style(&mut words).width_fraction(1.0);
    title_sized(&mut words, "Welcome to Vinny", 28.0);
    let mut line = ui::div();
    ui::style(&mut line).text_size(20.0);
    ui::add_text(&mut line, "A client mod for Discord Phoenix. In rust, for rust.");
    ui::add_div(&mut words, line);
    ui::add_div(&mut banner, words);
    if let (Some(file), Some(v)) = (wordmark(), view()) {
        // The picture's own shape.
        ui::add_image(&mut banner, file, 212.0, 100.0, v.app);
    }
    banner
}

/// One quick action: its icon and name. Greyed if it does nothing yet.
unsafe fn action((label, icon, action, works): (&'static str, &'static str, u64, bool)) -> ui::Div {
    let mut tile = ui::div();
    let style = ui::style(&mut tile);
    style.flex_row().center().gap(12.0).padding_sides(14.0, 16.0).radius(10.0).background(ACTION).width_fraction(1.0 / 3.0);
    if !works { style.opacity(0.4); }
    ui::add_icon(&mut tile, icon, 20.0, ICON);
    ui::add_text(&mut tile, label);
    if works || popups() { ui::on_press(&mut tile, action); }
    tile
}

/// Laid out like Vencord's: a banner, the quick actions three to a row, then
/// settings.
unsafe fn vinny_page() -> Element {
    let mut page = ui::column(16.0);
    ui::add_div(&mut page, banner());
    heading(&mut page, "Quick Actions");
    let mut actions = card(OUTLINE);
    ui::style(&mut actions).padding(12.0).radius(12.0).gap(12.0);
    for three in ACTIONS.chunks(3) {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().gap(12.0);
        for &entry in three { ui::add_div(&mut row, action(entry)); }
        // A short row keeps its thirds.
        for _ in three.len()..3 {
            let mut space = ui::div();
            ui::style(&mut space).width_fraction(1.0 / 3.0);
            ui::add_div(&mut row, space);
        }
        ui::add_div(&mut actions, row);
    }
    ui::add_div(&mut page, actions);
    note(&mut page, "Vinny is made mostly with AI (Anthropic's Claude). Most plugins are ports of Vencord's, by Vendicated and contributors.");

    ui::finish(page)
}

/// What a button opens, inside Vinny's folder ("" is the folder itself).
fn opens(action: u64) -> Option<&'static str> {
    match action {
        OPEN_FOLDER => Some(""),
        OPEN_LOG => Some("loader.log"),
        _ => None,
    }
}

/// Opens it as Finder would.
fn open_in_finder(name: &str) {
    let Some(dir) = crate::data_dir() else { return };
    open_outside(if name.is_empty() { dir } else { dir.join(name) }.as_os_str());
}

/// Opens a file, folder or web page.
pub(crate) fn open_outside(what: &std::ffi::OsStr) { open_with(&[what]); }

/// Shows a file in Finder.
pub(crate) fn show_in_finder(file: &std::path::Path) { open_with(&["-R".as_ref(), file.as_os_str()]); }

fn open_with(what: &[&std::ffi::OsStr]) {
    // Without Vinny's library, which the new process has no use for.
    match std::process::Command::new("/usr/bin/open").args(what).env_remove("DYLD_INSERT_LIBRARIES").spawn() {
        // Waited for elsewhere, so no finished process is left behind.
        Ok(mut child) => { std::thread::spawn(move || child.wait()); }
        Err(e) => crate::log(&format!("couldn't open it: {e}")),
    }
}

const BLURPLE: ui::Color = ui::Color(0.66, 0.84, 0.70, 1.0);

/// A tab: its name, blurple with a line under it while open.
unsafe fn tab(name: &'static str, open: bool, action: u64) -> ui::Div {
    let mut tab = ui::column(8.0);
    let mut words = ui::div();
    let style = ui::style(&mut words);
    style.bold();
    if open { style.text_color(BLURPLE); } else { style.opacity(0.7); }
    ui::add_text(&mut words, name);
    ui::add_div(&mut tab, words);
    let mut line = ui::div();
    ui::style(&mut line).height(2.0).background(if open { BLURPLE } else { ui::Color(0.0, 0.0, 0.0, 0.0) });
    ui::add_div(&mut tab, line);
    ui::on_press(&mut tab, action);
    tab
}

/// Text made while drawing, kept for as long as Discord runs (each one once).
fn keep(text: &str) -> &'static str {
    static KEPT: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&old) = kept.iter().find(|&&k| k == text) { return old; }
    let new: &'static str = Box::leak(text.to_string().into_boxed_str());
    kept.push(new);
    new
}

/// A colour as Discord's own (red, green, blue, alpha) in gpui's terms.
fn gpui_colour(c: crate::colours::Hsla) -> ui::Color { ui::Color(c.h, c.s, c.l, c.a) }

/// A square of colour, outlined blurple while selected.
unsafe fn swatch(colour: crate::colours::Hsla, size: f32, selected: bool, action: u64) -> ui::Div {
    let mut square = ui::div();
    let style = ui::style(&mut square);
    style.size(size, size).radius(size / 5.0).background(gpui_colour(colour));
    if selected { style.border(3.0, BLURPLE); } else { style.border(1.0, OUTLINE); }
    ui::on_press(&mut square, action);
    square
}

/// One cell of the picker: no gap, outlined white where the colour is.
unsafe fn cell(colour: crate::colours::Hsla, width: f32, height: f32, here: bool, action: u64) -> ui::Div {
    let mut square = ui::div();
    let style = ui::style(&mut square);
    style.size(width, height).background(gpui_colour(colour));
    if here { style.border(2.0, ui::Color(0.0, 0.0, 1.0, 1.0)); }
    ui::on_press(&mut square, action);
    square
}

fn hex(c: crate::colours::Hsla) -> &'static str {
    let rgba = c.to_rgba();
    keep(&if rgba & 0xff == 0xff { format!("#{:06X}", rgba >> 8) } else { format!("#{:08X}", rgba) })
}

/// Discord's colour picker page: a main colour per part of Discord, and its
/// shades, worked out but each one changeable.
unsafe fn themes_page() -> Element {
    use crate::colours::{Hsla, GROUPS};
    let discord = |name: &str| crate::theme::discord_colour(name);
    let mut guard = crate::colours::PICKER.lock().unwrap_or_else(|e| e.into_inner());
    let picker = guard.get_or_insert_with(|| crate::colours::Picker::load(&saved_theme()));
    let group = &GROUPS[picker.group];
    let selected = picker.selected(&discord);

    let mut page = ui::column(16.0);
    let mut intro = card(OUTLINE);
    heading(&mut intro, "Colours");
    ui::add_text(&mut intro, "Pick a main colour for each part of Discord and Vinny works out its shades. Press a shade to change it on its own.");
    if !crate::theme::live() {
        let mut line = ui::div();
        ui::style(&mut line).text_color(RED);
        ui::add_text(&mut line, "Vinny can't change Discord's colours in this build. See loader.log.");
        ui::add_div(&mut intro, line);
    }
    ui::add_div(&mut page, intro);

    let mut tabs = ui::column(0.0);
    ui::style(&mut tabs).gap(10.0);
    for five in GROUPS.iter().enumerate().collect::<Vec<_>>().chunks(5) {
        let mut names = ui::div();
        ui::style(&mut names).flex_row().gap(20.0);
        for &(g, each) in five {
            ui::add_div(&mut names, tab(each.name, g == picker.group, PICK_GROUP + g as u64));
        }
        ui::add_div(&mut tabs, names);
    }
    let mut line = ui::div();
    ui::style(&mut line).height(1.0).background(OUTLINE);
    ui::add_div(&mut tabs, line);
    ui::add_div(&mut page, tabs);

    // The main colour, big, with what it is.
    if let Some(main) = group.main() {
        let colour = picker.picks.main(picker.group).or_else(|| discord(group.shades[main].names[0]).map(Hsla::from_rgba));
        let mut row = ui::div();
        ui::style(&mut row).flex_row().center().gap(16.0);
        if let Some(c) = colour { ui::add_div(&mut row, swatch(c, 56.0, picker.shade.is_none(), PICK_MAIN)); }
        let mut words = ui::column(2.0);
        title_sized(&mut words, if group.name == "Font" { "Font colour" } else { "Main colour" }, 16.0);
        let what = match (picker.picks.mains[picker.group], colour) {
            (Some(c), _) => hex(c),
            (None, Some(c)) if picker.picks.main(picker.group).is_some() && group.follows == Some("Backgrounds") => keep(&format!("{} (readable on your background)", hex(c))),
            (None, Some(c)) if picker.picks.main(picker.group).is_some() => keep(&format!("{} (from {})", hex(c), group.follows.unwrap_or(""))),
            (None, Some(c)) => keep(&format!("{} (Discord's)", hex(c))),
            _ => "Discord's",
        };
        note(&mut words, what);
        ui::add_div(&mut row, words);
        ui::add_div(&mut page, row);
    }

    // The shades, three to a row.
    heading(&mut page, if group.main().is_some() { "Shades" } else { "Colours" });
    let shades: Vec<_> = group.shades.iter().enumerate().filter(|&(k, _)| Some(k) != group.main()).collect();
    for three in shades.chunks(3) {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().gap(12.0).width_fraction(1.0);
        for &(k, shade) in three {
            let picked = picker.picks.shade(picker.group, k);
            let colour = picked.or_else(|| discord(shade.names[0]).map(Hsla::from_rgba));
            let mut tile = card(OUTLINE);
            ui::style(&mut tile).flex_row().center().gap(12.0).width_fraction(1.0 / 3.0);
            if let Some(c) = colour { ui::add_div(&mut tile, swatch(c, 36.0, picker.shade == Some(k), PICK_SHADE + k as u64)); }
            let mut words = ui::column(2.0);
            ui::add_text(&mut words, shade.label);
            let how = if picker.picks.shades[picker.group][k].is_some() { "Set by hand" } else if picked.is_some() { "From the main colour" } else { "Discord's" };
            note(&mut words, how);
            ui::add_div(&mut tile, words);
            ui::on_press(&mut tile, PICK_SHADE + k as u64);
            ui::add_div(&mut row, tile);
        }
        for _ in three.len()..3 {
            let mut space = ui::div();
            ui::style(&mut space).width_fraction(1.0 / 3.0);
            ui::add_div(&mut row, space);
        }
        ui::add_div(&mut page, row);
    }

    // The palette changes whatever is selected.
    let name = match picker.shade { Some(k) => group.shades[k].label, None if group.name == "Font" => "Font colour", None => "Main colour" };
    heading(&mut page, keep(&format!("Change {}: {}", name.to_lowercase(), hex(selected))));
    let mut palette = card(OUTLINE);
    ui::style(&mut palette).gap(12.0);
    // The square: saturation across, lightness down, in the selected hue.
    let near = |v: f32, n: u64| (v * (n - 1) as f32).round() as u64;
    let (col, row) = (near(selected.s, AREA_COLUMNS), near(1.0 - selected.l, AREA_ROWS));
    let mut area = ui::column(0.0);
    for r in 0..AREA_ROWS {
        let mut line = ui::div();
        ui::style(&mut line).flex_row();
        for c in 0..AREA_COLUMNS {
            let colour = Hsla { h: selected.h, s: c as f32 / (AREA_COLUMNS - 1) as f32, l: 1.0 - r as f32 / (AREA_ROWS - 1) as f32, a: 1.0 };
            ui::add_div(&mut line, cell(colour, 16.0, 12.0, (c, r) == (col, row), PICK_AREA + r * AREA_COLUMNS + c));
        }
        ui::add_div(&mut area, line);
    }
    ui::add_div(&mut palette, area);
    // The hue bar.
    let mut hues = ui::div();
    ui::style(&mut hues).flex_row();
    let hue_at = near(selected.h, HUES + 1) % HUES;
    for i in 0..HUES {
        ui::add_div(&mut hues, cell(Hsla { h: i as f32 / HUES as f32, s: 1.0, l: 0.5, a: 1.0 }, 512.0 / HUES as f32, 18.0, selected.s >= 0.05 && i == hue_at, PICK_HUE + i));
    }
    ui::add_div(&mut palette, hues);
    let mut buttons = ui::div();
    ui::style(&mut buttons).flex_row().gap(8.0);
    for (id, label, action) in [("vinny-pick-lighter", "Lighter", PICK_LIGHTER), ("vinny-pick-darker", "Darker", PICK_DARKER), ("vinny-pick-more", "More colour", PICK_MORE), ("vinny-pick-less", "Less colour", PICK_LESS), ("vinny-pick-grey", "Grey", PICK_GREY), ("vinny-pick-reset", "Reset", PICK_RESET)] {
        ui::add_button(&mut buttons, ui::button(id, label, action));
    }
    ui::add_div(&mut palette, buttons);
    ui::add_div(&mut page, palette);

    ui::add_row(&mut page, "Reset everything", "Back to Discord's own colours in every group.", ui::danger(ui::button("vinny-pick-reset-all", "Reset all", PICK_RESET_ALL)));
    ui::finish(page)
}

fn saved_theme() -> serde_json::Value {
    crate::theme::saved_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// What a press on the colour picker does, if `action` is one of its own.
fn themes_action(action: u64) -> bool {
    use crate::colours::{Change, GROUPS};
    let change = match action {
        a if (PICK_HUE..PICK_HUE + HUES).contains(&a) => Some(Change::Hue((a - PICK_HUE) as f32 / HUES as f32)),
        a if (PICK_AREA..PICK_AREA + AREA_COLUMNS * AREA_ROWS).contains(&a) => {
            let (r, c) = ((a - PICK_AREA) / AREA_COLUMNS, (a - PICK_AREA) % AREA_COLUMNS);
            Some(Change::Area(c as f32 / (AREA_COLUMNS - 1) as f32, 1.0 - r as f32 / (AREA_ROWS - 1) as f32))
        }
        PICK_GREY => Some(Change::Grey),
        PICK_LIGHTER => Some(Change::Lighter),
        PICK_DARKER => Some(Change::Darker),
        PICK_MORE => Some(Change::MoreColour),
        PICK_LESS => Some(Change::LessColour),
        PICK_RESET => Some(Change::Reset),
        _ => None,
    };
    let is_mine = change.is_some() || action == PICK_RESET_ALL || action == PICK_MAIN
        || (PICK_GROUP..PICK_GROUP + GROUPS.len() as u64).contains(&action)
        || (PICK_SHADE..PICK_HUE).contains(&action);
    if !is_mine { return false; }
    let discord = |name: &str| crate::theme::discord_colour(name);
    let mut guard = crate::colours::PICKER.lock().unwrap_or_else(|e| e.into_inner());
    let picker = guard.get_or_insert_with(|| crate::colours::Picker::load(&saved_theme()));
    let set = match (change, action) {
        (Some(change), _) => picker.change(change, &discord),
        (None, PICK_RESET_ALL) => picker.reset_all(),
        (None, PICK_MAIN) => { picker.shade = None; return true; }
        (None, a) if (PICK_SHADE..PICK_HUE).contains(&a) => {
            let k = (a - PICK_SHADE) as usize;
            if k < GROUPS[picker.group].shades.len() { picker.shade = Some(k); }
            return true;
        }
        (None, a) => {
            picker.group = (a - PICK_GROUP) as usize;
            // A group with no main colour starts on its first shade.
            picker.shade = if GROUPS[picker.group].main().is_some() { None } else { Some(0) };
            return true;
        }
    };
    let found = crate::theme::set_live(&set);
    let saved = picker.saved();
    drop(guard);
    if let Some(path) = crate::theme::saved_path() {
        // Written beside it first: on a full disk the colours saved before stay.
        let new = path.with_extension("new");
        if let Err(e) = std::fs::write(&new, serde_json::to_string_pretty(&saved).unwrap_or_default()).and_then(|()| std::fs::rename(&new, &path)) {
            crate::log(&format!("colours: couldn't save: {e}"));
        }
    }
    crate::log(&format!("colours: {} changed live, {} saved", found, saved["colours"].as_object().map_or(0, |c| c.len())));
    true
}


/// The faint outline of a card, and the red of the restart banner.
const OUTLINE: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.12);
const RED: ui::Color = ui::Color(0.0, 0.85, 0.55, 1.0);
const RED_DARK: ui::Color = ui::Color(0.0, 0.8, 0.06, 1.0);

/// A column with a border.
unsafe fn card(outline: ui::Color) -> ui::Div {
    let mut card = ui::column(8.0);
    ui::style(&mut card).padding(16.0).radius(8.0).border(1.0, outline);
    card
}

unsafe fn heading(parent: &mut ui::Div, line: &'static str) {
    let mut heading = ui::div();
    ui::style(&mut heading).bold().text_size(16.0);
    ui::add_text(&mut heading, line);
    ui::add_div(parent, heading);
}

fn updater_action(action: u64) -> bool {
    use crate::updater::{self, Options};
    let o = updater::options();
    match action {
        UPDATE_PREVIEW_AVAILABLE => crate::notifications::update(crate::notifications::Update::Available),
        UPDATE_PREVIEW => crate::notifications::plugin(
            "Vinny notifications".into(), Some("This preview closes in 5 seconds.".into()),
            Some(std::time::Duration::from_secs(5)),
        ),
        UPDATE_CHECK => updater::check(false),
        UPDATE_NOW => updater::update(),
        UPDATE_CHECK_SOURCE => updater::check_source(),
        UPDATE_REBUILD => updater::rebuild_from_source(),
        UPDATE_EXPAND => {
            LOG_OPEN.fetch_xor(true, Ordering::Relaxed);
        }
        UPDATE_NOTIFY => updater::set_options(Options { notify: !o.notify, ..o }),
        UPDATE_AUTO => updater::set_options(Options { auto: !o.auto, ..o }),
        _ => return false,
    }
    true
}

/// A line with a title and a note, and a switch at its end.
unsafe fn switch_line(parent: &mut ui::Div, id: &'static str, title: &'static str, description: &'static str, on: bool, action: u64) {
    let mut line = ui::div();
    ui::style(&mut line).flex_row().center().gap(12.0).width_fraction(1.0);
    let mut words = ui::column(2.0);
    ui::style(&mut words).width_fraction(1.0);
    ui::add_text(&mut words, title);
    note(&mut words, description);
    ui::add_div(&mut line, words);
    ui::add_div(&mut line, ui::switch(id, on, action));
    ui::add_div(parent, line);
}

/// Laid out like Vencord's: the switches, where Vinny comes from, what's new
/// and the buttons; then the Discord build and whether Vinny knows it.
unsafe fn updater_page() -> Element {
    use crate::updater::State;
    let state = crate::updater::state();
    crate::updater::drawn();
    let o = crate::updater::options();
    let source = crate::updater::source();
    let mut page = ui::column(16.0);

    let mut switches = card(OUTLINE);
    title_sized(&mut switches, "Updater Settings", 16.0);
    switch_line(&mut switches, "vinny-update-notify", "Automatically check for updates", "When Discord starts, let me know if a new Vinny release is available. If Discord has changed too much for this Vinny, the new one is installed without asking.", o.notify, UPDATE_NOTIFY);
    switch_line(&mut switches, "vinny-update-auto", "Automatically update", "When Discord starts, download and install a new release without asking. It applies at the next restart.", o.auto, UPDATE_AUTO);
    let mut preview = ui::div();
    ui::style(&mut preview).flex_row().gap(8.0);
    ui::add_button(&mut preview, ui::button("vinny-update-preview", "Test Notification", UPDATE_PREVIEW));
    ui::add_button(&mut preview, ui::button("vinny-update-preview-available", "Preview Update", UPDATE_PREVIEW_AVAILABLE));
    ui::add_div(&mut switches, preview);
    ui::add_div(&mut page, switches);

    heading(&mut page, "Repository");
    let mut repo = card(OUTLINE);
    ui::add_text(&mut repo, keep(&format!("Vinny {} from github.com/{}", crate::updater::VERSION, crate::updater::REPO)));
    note(&mut repo, "Updates are checked against Vinny's signature before anything is installed.");
    if let Some(src) = &source {
        let short = &src.commit[..src.commit.len().min(7)];
        note(&mut repo, keep(&format!("Built from source: {} (commit {short}{})", src.repo.display(), if src.local_changes { ", with changes that weren't committed" } else { "" })));
    }
    ui::add_div(&mut page, repo);

    heading(&mut page, "Updates");
    let mut updates = card(OUTLINE);
    let (line, commits): (&'static str, &[(String, String, String)]) = match &state {
        State::Idle => ("Not checked yet.", &[]),
        State::Checking => ("Checking for updates. This might take a while…", &[]),
        State::UpToDate => ("Vinny is up to date.", &[]),
        State::Available(r) => (keep(&format!("Vinny {} is out (you have {}).", r.version, crate::updater::VERSION)), &[]),
        State::NewCommits(c) => (keep(&format!("{} new commit{} in the source folder:", c.len(), if c.len() == 1 { "" } else { "s" })), c.as_slice()),
        State::Updating(step) => (keep(&format!("Updating: {step}…")), &[]),
        State::Updated(v) => (keep(&format!("Updated to {v}. Restart Discord to use it.")), &[]),
        State::Failed(e) => (keep(&format!("Couldn't update: {e}")), &[]),
    };
    ui::add_text(&mut updates, line);
    let log = crate::updater::log_lines();
    if !log.is_empty() {
        let open = LOG_OPEN.load(Ordering::Relaxed);
        let mut toggle = ui::div();
        ui::style(&mut toggle).flex_row().center().gap(4.0).opacity(0.8);
        ui::add_text(&mut toggle, if open { "Collapse" } else { "Expand" });
        ui::add_text(&mut toggle, if open { "↑" } else { "↓" });
        ui::on_press(&mut toggle, UPDATE_EXPAND);
        ui::add_div(&mut updates, toggle);
        if open {
            let mut lines = ui::column(2.0);
            ui::style(&mut lines).padding(12.0).radius(8.0).background(ui::Color(0.0, 0.0, 0.0, 0.25));
            let skip = log.len().saturating_sub(40);
            if skip > 0 { note(&mut lines, keep(&format!("({skip} earlier lines)"))); }
            for (t, l) in &log[skip..] {
                let mut row = ui::div();
                ui::style(&mut row).flex_row().gap(8.0).text_size(13.0);
                let mut at = ui::div();
                ui::style(&mut at).opacity(0.5).width(44.0);
                ui::add_text(&mut at, keep(&format!("{t:5.1}s")));
                ui::add_div(&mut row, at);
                ui::add_text(&mut row, keep(l));
                ui::add_div(&mut lines, row);
            }
            ui::add_div(&mut updates, lines);
        }
    }
    if let State::Available(r) = &state {
        for l in r.notes.lines().filter(|l| !l.trim().is_empty()).take(12) { note(&mut updates, keep(l.trim())); }
    }
    for (hash, author, subject) in commits.iter().take(20) {
        let mut entry = ui::div();
        ui::style(&mut entry).flex_row().gap(8.0);
        let mut h = ui::div();
        ui::style(&mut h).bold().text_color(BLURPLE);
        ui::add_text(&mut h, keep(hash));
        ui::add_div(&mut entry, h);
        ui::add_text(&mut entry, keep(subject));
        note(&mut entry, keep(&format!("— {author}")));
        ui::add_div(&mut updates, entry);
    }
    if commits.len() > 20 { note(&mut updates, keep(&format!("and {} more", commits.len() - 20))); }
    let mut buttons = ui::div();
    ui::style(&mut buttons).flex_row().gap(8.0);
    let busy = matches!(state, State::Checking | State::Updating(_));
    if !busy {
        ui::add_button(&mut buttons, ui::button("vinny-update-check", "Check for Updates", UPDATE_CHECK));
        if source.is_some() { ui::add_button(&mut buttons, ui::button("vinny-update-check-source", "Check Source Folder", UPDATE_CHECK_SOURCE)); }
    }
    if matches!(state, State::Available(_)) { ui::add_button(&mut buttons, ui::button("vinny-update-now", "Update Now", UPDATE_NOW)); }
    if matches!(state, State::NewCommits(_)) { ui::add_button(&mut buttons, ui::button("vinny-update-rebuild", "Rebuild from Source", UPDATE_REBUILD)); }
    if matches!(state, State::Updated(_)) { ui::add_button(&mut buttons, ui::danger(ui::button("vinny-update-restart", "Restart", RESTART))); }
    ui::add_div(&mut updates, buttons);
    ui::add_div(&mut page, updates);

    heading(&mut page, "Discord");
    let mut discord = card(OUTLINE);
    match crate::builds::chosen() {
        Some(b) => {
            ui::add_text(&mut discord, keep(&format!("Discord {}: Vinny knows this build.", b.name)));
            note(&mut discord, "When Discord updates, Vinny checks its code again; parts it can't find switch themselves off until Vinny learns the new build.");
        }
        None => {
            ui::add_text(&mut discord, "This Discord build is new to Vinny: its settings pages and themes are off.");
            note(&mut discord, "The Patch Helper finds Vinny's places in a new build.");
        }
    }
    ui::add_div(&mut page, discord);

    ui::finish(page)
}

/// What's typed in one of the Patch Helper's boxes.
fn typed(input: &Mutex<Option<ui::Entity>>) -> String {
    let input = *input.lock().unwrap_or_else(|e| e.into_inner());
    match (input, view()) {
        (Some(i), Some(v)) => unsafe { ui::field_text(&i, v.app) },
        _ => String::new(),
    }
}

/// Which Patch Helper button ran last: its progress and errors show in that button's card.
static PATCH_LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn patch_action(action: u64) -> bool {
    use crate::patch_helper as ph;
    if matches!(action, PATCH_FIND | PATCH_MATCH | PATCH_CHECK_ALL | PATCH_SAVE)
        && !matches!(ph::state(), ph::State::Working(_))
    {
        PATCH_LAST.store(action, std::sync::atomic::Ordering::Relaxed);
    }
    match action {
        PATCH_FIND => ph::find(typed(&FIND_INPUT)),
        PATCH_MATCH => ph::match_address(typed(&MATCH_INPUT)),
        PATCH_CHECK_ALL => ph::check_all(),
        PATCH_SAVE => ph::save_table(),
        PATCH_TABLES => {
            if let Some(d) = crate::data_dir().map(|d| d.join("builds")) {
                let _ = std::fs::create_dir_all(&d);
                open_outside(d.as_os_str());
            }
        }
        _ => return false,
    }
    true
}

const SURE_GREEN: ui::Color = ui::Color(0.36, 0.7, 0.5, 1.0);
const SURE_YELLOW: ui::Color = ui::Color(0.13, 0.9, 0.55, 1.0);

unsafe fn sure_dot(parent: &mut ui::Div, sure: crate::patch_helper::Sure) {
    use crate::patch_helper::Sure;
    let mut dot = ui::div();
    let c = match sure { Sure::Green => SURE_GREEN, Sure::Yellow => SURE_YELLOW, Sure::Red => RED };
    ui::style(&mut dot).size(10.0, 10.0).radius(5.0).background(c);
    ui::add_div(parent, dot);
}

unsafe fn match_row(parent: &mut ui::Div, r: &crate::patch_helper::Row) {
    let mut line = ui::div();
    ui::style(&mut line).flex_row().center().gap(10.0);
    sure_dot(&mut line, r.sure);
    let mut text = ui::column(2.0);
    ui::add_text(&mut text, keep(&format!("{}: {:#x} → {}", r.name, r.old, r.new.map_or("not found".to_string(), |n| format!("{n:#x}")))));
    note(&mut text, keep(&r.note));
    ui::add_div(&mut line, text);
    ui::add_div(parent, line);
}

/// Laid out like Vencord's Patch Helper: a box per tool, results under it.
unsafe fn patch_page() -> Element {
    use crate::patch_helper::{State, Sure};
    let state = crate::patch_helper::state();
    crate::patch_helper::drawn();
    let busy = matches!(state, State::Working(_));
    let mut page = ui::column(16.0);

    let mut intro = card(OUTLINE);
    title_sized(&mut intro, "Patch Helper", 16.0);
    ui::add_text(&mut intro, "When Discord updates, the places Vinny hooks into move. This finds them again.");
    note(&mut intro, "Green: same function, safe. Yellow: found but changed inside, check it first. Red: not found, use Find.");
    match crate::builds::chosen() {
        Some(b) => note(&mut intro, keep(&format!("This Discord: {} (Vinny knows it).", b.name))),
        None => note(&mut intro, "This Discord is new to Vinny: its settings pages and themes are off."),
    }
    ui::add_div(&mut page, intro);

    let last = PATCH_LAST.load(std::sync::atomic::Ordering::Relaxed);
    let status = |c: &mut ui::Div, section: u64| {
        if last != section { return; }
        match &state {
            State::Working(step) => ui::add_text(c, keep(&format!("{step}…"))),
            State::Failed(e) => {
                let mut f = card(RED);
                ui::add_text(&mut f, keep(&format!("Couldn't do that: {e}")));
                ui::add_div(c, f);
            }
            _ => {}
        }
    };

    heading(&mut page, "Find");
    let mut find = card(OUTLINE);
    ui::add_text(&mut find, "Text Discord shows or uses, like Log Out. Lists the functions that use it.");
    if let Some(i) = *FIND_INPUT.lock().unwrap_or_else(|e| e.into_inner()) { ui::add_field(&mut find, &i, "Log Out"); }
    let mut b = ui::div();
    ui::style(&mut b).flex_row();
    if !busy { ui::add_button(&mut b, ui::button("vinny-patch-find", "Find", PATCH_FIND)); }
    ui::add_div(&mut find, b);
    if let State::Found { text, functions, occurrences } = &state {
        ui::add_text(&mut find, keep(&format!("{text:?}: in Discord {occurrences} time{}, used by {} function{}.", if *occurrences == 1 { "" } else { "s" }, functions.len(), if functions.len() == 1 { "" } else { "s" })));
        let list: Vec<String> = functions.iter().take(24).map(|f| format!("{f:#x}")).collect();
        if !list.is_empty() { note(&mut find, keep(&list.join("  "))); }
        if functions.len() > 24 { note(&mut find, keep(&format!("and {} more", functions.len() - 24))); }
    }
    status(&mut find, PATCH_FIND);
    ui::add_div(&mut page, find);

    heading(&mut page, "Match");
    let mut m = card(OUTLINE);
    ui::add_text(&mut m, "An address from a build Vinny knows. Finds the same function in this Discord.");
    if let Some(i) = *MATCH_INPUT.lock().unwrap_or_else(|e| e.into_inner()) { ui::add_field(&mut m, &i, "0x53bc7fc"); }
    let mut b = ui::div();
    ui::style(&mut b).flex_row();
    if !busy { ui::add_button(&mut b, ui::button("vinny-patch-match", "Match", PATCH_MATCH)); }
    ui::add_div(&mut m, b);
    if let State::Matched(r) = &state { match_row(&mut m, r); }
    status(&mut m, PATCH_MATCH);
    ui::add_div(&mut page, m);

    heading(&mut page, "Check All");
    let mut all = card(OUTLINE);
    ui::add_text(&mut all, "Matches every place Vinny uses, from another Discord build installed on this Mac.");
    let mut b = ui::div();
    ui::style(&mut b).flex_row();
    if !busy { ui::add_button(&mut b, ui::button("vinny-patch-check-all", "Check All", PATCH_CHECK_ALL)); }
    ui::add_div(&mut all, b);
    if let State::Checked { reference, rows, by_hand } = &state {
        let count = |s| rows.iter().filter(|r| r.sure == s).count();
        ui::add_text(&mut all, keep(&format!("From {reference}: {} green, {} yellow, {} red.", count(Sure::Green), count(Sure::Yellow), count(Sure::Red))));
        for r in rows { match_row(&mut all, r); }
        title_sized(&mut all, "Needs a developer", 14.0);
        note(&mut all, "Numbers inside Discord's data, not functions: the matcher can't see them. These are the reference build's values.");
        for (name, value) in by_hand {
            let mut line = ui::div();
            ui::style(&mut line).flex_row().center().gap(10.0);
            sure_dot(&mut line, Sure::Red);
            ui::add_text(&mut line, keep(&format!("{name}: {value}")));
            ui::add_div(&mut all, line);
        }
    }
    status(&mut all, PATCH_CHECK_ALL);
    ui::add_div(&mut page, all);

    heading(&mut page, "Save Table");
    let mut save = card(OUTLINE);
    ui::add_text(&mut save, "Writes what Check All found as a table for this Discord, in Vinny's builds folder.");
    note(&mut save, "It's saved as a draft: Vinny won't use it until a developer has checked the yellow and red places and the numbers above, and marked it reviewed. A wrong table could crash Discord.");
    if let State::Saved { path, missing, to_check, known, differs } = &state {
        ui::add_text(&mut save, keep(&format!("Saved {}: {missing} not found, {to_check} to check.", path.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned()))));
        if let Some(k) = known {
            note(&mut save, keep(&format!("Vinny already has a table for this Discord ({k}). The draft differs from it in {} places:", differs.len())));
            for d in differs.iter().take(30) { note(&mut save, keep(d)); }
        }
    }
    let mut b = ui::div();
    ui::style(&mut b).flex_row().gap(8.0);
    if !busy { ui::add_button(&mut b, ui::button("vinny-patch-save", "Save Draft Table", PATCH_SAVE)); }
    ui::add_button(&mut b, ui::button("vinny-patch-tables", "Open Builds Folder", PATCH_TABLES));
    ui::add_div(&mut save, b);
    status(&mut save, PATCH_SAVE);
    ui::add_div(&mut page, save);

    ui::finish(page)
}

fn backup_action(action: u64) -> bool {
    use crate::backup;
    match action {
        BACKUP_EXPORT => backup::export(),
        BACKUP_RESTORE => backup::restore(),
        BACKUP_UNDO => backup::undo(),
        BACKUP_FOLDER => {
            if let Some(d) = crate::data_dir() { open_outside(d.join("backups").as_os_str()); }
        }
        _ => return false,
    }
    true
}

unsafe fn backup_page() -> Element {
    use crate::backup::State;
    let state = crate::backup::state();
    crate::backup::drawn();
    let mut page = ui::column(16.0);

    let mut intro = card(OUTLINE);
    title_sized(&mut intro, "Backup & Restore", 16.0);
    ui::add_text(&mut intro, "Save Vinny's settings to a file, or bring them back from one.");
    note(&mut intro, "A backup holds which plugins are on and their settings, your theme colours, your themes and the updater's settings. Keys you gave a plugin (Translate's DeepL key or Kagi session) are in it too: don't share it. Plugins under My Plugins aren't in it: add their files again.");
    let mut warn = card(RED);
    ui::style(&mut warn).background(RED_DARK);
    ui::add_text(&mut warn, "Restoring replaces those settings with the backup's. Vinny saves the current ones first, so you can undo it.");
    ui::add_div(&mut intro, warn);
    ui::add_div(&mut page, intro);

    heading(&mut page, "Backup");
    let mut card_ = card(OUTLINE);
    let line: &'static str = match &state {
        State::Idle => "Nothing saved or restored yet.",
        State::Working(step) => keep(&format!("{step}…")),
        State::Exported(p) => keep(&format!("Saved to {}", p.display())),
        State::Restored { from, files, .. } => keep(&format!("Restored {files} file{} from {}.", if *files == 1 { "" } else { "s" }, from.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned()))),
        State::Failed(e) => keep(&format!("Couldn't do that: {e}")),
    };
    ui::add_text(&mut card_, line);
    if matches!(state, State::Restored { .. }) {
        note(&mut card_, "Plugin settings apply now. Restart Discord for themes and everything else.");
    }
    let mut buttons = ui::div();
    ui::style(&mut buttons).flex_row().gap(8.0);
    if !matches!(state, State::Working(_)) {
        ui::add_button(&mut buttons, ui::button("vinny-backup-export", "Export Settings", BACKUP_EXPORT));
        ui::add_button(&mut buttons, ui::button("vinny-backup-restore", "Import Settings", BACKUP_RESTORE));
    }
    if matches!(state, State::Restored { .. }) {
        ui::add_button(&mut buttons, ui::button("vinny-backup-undo", "Undo Restore", BACKUP_UNDO));
        ui::add_button(&mut buttons, ui::danger(ui::button("vinny-backup-restart", "Restart", RESTART)));
    }
    ui::add_div(&mut card_, buttons);
    ui::add_div(&mut page, card_);

    heading(&mut page, "Automatic Backups");
    let mut auto = card(OUTLINE);
    ui::add_text(&mut auto, "Before every restore, Vinny keeps the settings it replaces.");
    let mut b = ui::div();
    ui::style(&mut b).flex_row();
    ui::add_button(&mut b, ui::button("vinny-backup-folder", "Open Backups Folder", BACKUP_FOLDER));
    ui::add_div(&mut auto, b);
    ui::add_div(&mut page, auto);

    ui::finish(page)
}

/// Laid out like Vencord's: what the page is, the restart banner if a choice is
/// waiting, then the plugins as tiles, two to a row.
unsafe fn plugins_page() -> Element {
    let plugins = native::plugins();
    let mut page = ui::column(12.0);
    let mut intro = card(OUTLINE);
    heading(&mut intro, "Plugin Management");
    ui::add_text(&mut intro, "Press the cog wheel or info icon to get more info on a plugin");
    ui::add_text(&mut intro, "Plugins with a cog wheel have settings you can modify!");
    ui::add_div(&mut page, intro);
    if native::restart_needed(&plugins) {
        let mut banner = card(RED);
        ui::style(&mut banner).background(RED_DARK);
        heading(&mut banner, "Restart required!");
        ui::add_text(&mut banner, "Restart now to apply new plugins and their settings");
        ui::add_button(&mut banner, ui::danger(ui::button("vinny-restart", "Restart", RESTART)));
        ui::add_div(&mut page, banner);
    }
    let mut found = Vec::new();
    if plugins.is_empty() {
        ui::add_text(&mut page, "Vinny is still starting.");
    } else {
        filters(&mut page);
        heading(&mut page, "Plugins");
        let query = match (search(), view()) {
            (Some(input), Some(v)) => ui::field_text(&input, v.app).trim().to_lowercase(),
            _ => String::new(),
        };
        let (show, tagged) = (SHOW.load(Ordering::Relaxed), TAGGED.load(Ordering::Relaxed));
        found = plugins.iter().enumerate().filter(|(_, p)| listed(p, &query, show, tagged)).collect();
        if found.is_empty() { ui::add_text(&mut page, "No plugins match."); }
    }
    for pair in found.chunks(2) {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().gap(12.0);
        // Each keeps its number in the whole list, which its actions use.
        for &(n, plugin) in pair {
            ui::add_div(&mut row, tile(n, plugin));
        }
        // An odd one out keeps its half.
        if pair.len() == 1 {
            let mut space = ui::div();
            ui::style(&mut space).width_fraction(0.5);
            ui::add_div(&mut row, space);
        }
        ui::add_div(&mut page, row);
    }
    ui::finish(page)
}

/// One plugin: name, cog or info button and switch, then what it does. One that
/// can't run yet is greyed out, and pressing it says so.
unsafe fn tile(n: usize, plugin: &native::PluginRow) -> ui::Div {
    let mut tile = card(OUTLINE);
    let style = ui::style(&mut tile);
    style.width_fraction(0.5);
    if !plugin.works { style.opacity(0.4); }
    if !plugin.works && popups() { ui::on_press(&mut tile, UH_OH); }
    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().gap(8.0);
    heading(&mut top, plugin.name);
    let mut right = ui::div();
    ui::style(&mut right).flex_row().center().gap(8.0);
    if popups() {
        let icon = if rows_of(plugin).next().is_none() && !["CustomCommands", "EditUsers"].contains(&plugin.name) { "icons/CircleInformation.svg" } else { "icons/Settings.svg" };
        let mut details = ui::div();
        ui::add_icon(&mut details, icon, 20.0, ICON);
        // On a greyed tile the tile itself takes the press.
        if plugin.works { ui::on_press(&mut details, DETAILS + n as u64); }
        ui::add_div(&mut right, details);
    }
    ui::add_div(&mut right, ui::switch(plugin.id, plugin.works && plugin.enabled, PLUGIN_SWITCH + n as u64));
    ui::add_div(&mut top, right);
    ui::add_div(&mut tile, top);
    ui::add_text(&mut tile, plugin.description);
    tile
}

fn popups() -> bool {
    LAYER.load(Ordering::Relaxed) != 0
}

/// Dims what is behind a popup, and the popup's own box and text.
const SHADE: ui::Color = ui::Color(0.0, 0.0, 0.0, 0.7);
const PANEL: ui::Color = ui::Color(0.0, 0.0, 0.0, 1.0);
const TEXT: ui::Color = ui::Color(0.0, 0.0, 0.88, 1.0);

/// Smaller, fainter text under or beside something.
unsafe fn note(parent: &mut ui::Div, line: &'static str) {
    let mut note = ui::div();
    ui::style(&mut note).text_size(14.0).opacity(0.55);
    ui::add_text(&mut note, line);
    ui::add_div(parent, note);
}

/// Vencord's red card above ShowHiddenChannels' settings.
unsafe fn limited(parent: &mut ui::Div) {
    use vinny::plugins::show_hidden_channels::LIMITED;
    let mut card = card(RED);
    ui::style(&mut card).background(RED_DARK);
    heading(&mut card, LIMITED.0);
    for line in LIMITED.1 {
        let mut text = ui::div();
        ui::style(&mut text).text_size(14.0);
        ui::add_text(&mut text, line);
        ui::add_div(&mut card, text);
    }
    let mut row = ui::div();
    ui::style(&mut row).flex_row();
    ui::add_button(&mut row, ui::button("vinny-hidden-announcement", "Read their announcement", HIDDEN_ANNOUNCEMENT));
    ui::add_div(&mut card, row);
    ui::add_div(parent, card);
}

unsafe fn title_sized(parent: &mut ui::Div, line: &'static str, size: f32) {
    let mut title = ui::div();
    ui::style(&mut title).bold().text_size(size);
    ui::add_text(&mut title, line);
    ui::add_div(parent, title);
}

/// Room inside a popup's card, around what is in it.
const POPUP_PADDING: f32 = 24.0;
/// The least room between a popup and the window's top and bottom edges.
const POPUP_MARGIN: f32 = 40.0;
/// How far a popup rises while it fades in.
const POPUP_RISE: f32 = 24.0;
/// What is under a popup's title when its tallest tab is open (CustomRPC's Presence,
/// measured on screen), with the description, the tag and the padding below. Every
/// tab is at least this tall, so the popup doesn't jump between them.
const TALLEST_TAB: f32 = 754.0;

/// The padding above and below a popup's card that puts it in its place, `shown` of
/// the way in (0 to 1). The two always add up to the same, so a card as tall as the
/// window allows keeps its height while it rises.
fn popup_room(shown: f32) -> (f32, f32) {
    let below = (1.0 - shown) * POPUP_RISE;
    (POPUP_MARGIN + below, POPUP_MARGIN - below)
}

/// What gpui remembers a popup's scrolling under: one name per plugin and tab, so each
/// tab starts at its top. None of Discord's own ids start like this.
fn scroll_name(plugin: &str, tab: &str) -> String { format!("vinny-popup-{plugin}-{tab}") }

/// A plugin's popup, laid out like Vencord's: name and a cross to close, what it
/// does, its tag, then its settings with their switches down the right. Everything
/// under the name scrolls once the window is too low for it.
unsafe fn details(window: &mut ui::Div, n: u64, plugin: &native::PluginRow) {
    let scrolls = ui::can_scroll();
    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().gap(12.0);
    if scrolls {
        // The padding moves inside, so the wheel works (and nothing is cut off) up to
        // the card's edges.
        ui::style(window).padding(0.0).padding_top(POPUP_PADDING);
        ui::style(&mut top).padding_sides(0.0, POPUP_PADDING);
    }
    let mut name = ui::div();
    ui::style(&mut name).width_fraction(1.0);
    title_sized(&mut name, plugin.name, 20.0);
    ui::add_div(&mut top, name);
    let mut cross = ui::div();
    ui::style(&mut cross).padding_sides(2.0, 6.0).opacity(0.6);
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, TEXT);
    ui::on_press(&mut cross, CLOSE);
    ui::add_div(&mut top, cross);
    ui::add_div(window, top);
    let mut body = ui::column(12.0);
    if scrolls { ui::style(&mut body).padding_sides(0.0, POPUP_PADDING).padding_bottom(POPUP_PADDING); }
    note(&mut body, plugin.description);
    let mut tags = ui::div();
    ui::style(&mut tags).flex_row();
    let mut tag = ui::div();
    ui::style(&mut tag).padding_sides(4.0, 14.0).radius(999.0).border(1.0, OUTLINE).text_size(14.0);
    ui::add_text(&mut tag, plugin.tag);
    ui::add_div(&mut tags, tag);
    ui::add_div(&mut body, tags);

    let mut settings = ui::column(16.0);
    ui::style(&mut settings).padding_top(12.0);
    title_sized(&mut settings, "Settings", 18.0);
    if plugin.name == "ShowHiddenChannels" { limited(&mut settings); }
    if rows_of(plugin).next().is_none() && !["CustomCommands", "EditUsers"].contains(&plugin.name) { note(&mut settings, "This mod has no settings."); }
    // Big plugins split their settings over tabs.
    let tabs = tabs_of(plugin.name);
    let mut open_tab = "";
    // None: the "Reset everything" row.
    let shown: Vec<(usize, Option<&native::Setting>)> = match tabs {
        Some(tabs) => {
            let tab = (TAB.load(Ordering::Relaxed) as usize).min(tabs.len() - 1);
            open_tab = tabs[tab].0;
            let mut bar = ui::div();
            ui::style(&mut bar).flex_row().gap(8.0);
            for (t, &(label, _)) in tabs.iter().enumerate() {
                let mut chip = ui::div();
                let style = ui::style(&mut chip);
                style.padding_sides(6.0, 14.0).radius(999.0).border(1.0, OUTLINE).text_size(14.0);
                if t == tab { style.background(OUTLINE).bold(); }
                ui::add_text(&mut chip, label);
                ui::block_presses(&mut chip);
                ui::on_press(&mut chip, TAB_PICK + t as u64);
                ui::add_div(&mut bar, chip);
            }
            ui::add_div(&mut settings, bar);
            // As tall as the tallest tab, so the popup stays put when the tab changes.
            // (Scrolling, the room for it is set below instead, so that a short tab
            // never scrolls to nothing.)
            if !scrolls { ui::style(&mut settings).min_height(580.0); }
            // In the tab's order, which pairs the boxes that belong together.
            tabs[tab].1.iter().filter_map(|key| match *key {
                RESET_ROW => Some((0, None)),
                key => rows_of(plugin).find(|(_, s)| s.key == key).map(|(k, s)| (k, Some(s))),
            }).collect()
        }
        None => rows_of(plugin).map(|(k, s)| (k, Some(s))).collect(),
    };
    let is_text = |item: &(usize, Option<&native::Setting>)| item.1.is_some_and(|s| s.kind == native::Kind::Text);
    let app = view().map(|v| v.app);
    let mut i = 0;
    while i < shown.len() {
        let (k, setting) = shown[i];
        let Some(setting) = setting else {
            ui::add_row(&mut settings, "Reset everything", "Removes all of your custom status: every setting goes back to empty.",
                ui::danger(ui::button("vinny-plugin-reset", "Reset all", RESET_PLUGIN + n)));
            i += 1;
            continue;
        };
        // A button (FakeNitro's "Connect my Drive"): its label comes from what it runs.
        if setting.kind == native::Kind::Action {
            action_setting(&mut settings, plugin.name, n, k, setting);
            i += 1;
            continue;
        }
        // A list of rules: its own editor, all the way across.
        if setting.kind == native::Kind::Rules {
            ui::add_div(&mut settings, rules_setting(plugin.name, n, k, setting, app));
            i += 1;
            continue;
        }
        // Text boxes two to a row, like Vencord's.
        if setting.kind == native::Kind::Text {
            let mut pair = ui::div();
            ui::style(&mut pair).flex_row().gap(12.0).width_fraction(1.0);
            let mut taken = 0;
            while taken < 2 && i < shown.len() && is_text(&shown[i]) {
                let Some(s) = shown[i].1 else { break };
                ui::add_div(&mut pair, text_setting(plugin.name, s, app));
                i += 1;
                taken += 1;
            }
            // A box alone is as wide as one of a pair.
            if taken == 1 {
                let mut room = ui::div();
                ui::style(&mut room).width_fraction(0.5);
                ui::add_div(&mut pair, room);
            }
            ui::add_div(&mut settings, pair);
            continue;
        }
        i += 1;
        match setting.kind {
            native::Kind::Choice(choices) => {
                let mut block = ui::column(6.0);
                ui::style(&mut block).width_fraction(1.0);
                ui::add_text(&mut block, setting.title);
                if !setting.description.is_empty() { note(&mut block, setting.description); }
                let now = native::text_setting(plugin.name, setting.key);
                let label = choices.iter().find(|c| c.0 == now).map_or("Choose...", |c| c.1);
                let menu = CHOICE_MENU + 0x100 * n + k as u64;
                let picks: Vec<_> = choices.iter().enumerate()
                    .map(|(c, &(value, name))| (name, value == now, CHOICE_PICK + 0x1000 * n + 0x40 * k as u64 + c as u64))
                    .collect();
                let mut list = dropdown(label, menu, &picks);
                ui::style(&mut list).width_fraction(1.0);
                ui::add_div(&mut block, list);
                ui::add_div(&mut settings, block);
            }
            _ => {
                let mut line = ui::div();
                ui::style(&mut line).flex_row().center().gap(12.0).width_fraction(1.0);
                // Takes all the room the switch leaves, which puts the switch at the end.
                let mut words = ui::column(2.0);
                // On tabs the switch sits by its words; otherwise at the end.
                if tabs.is_none() { ui::style(&mut words).width_fraction(1.0); } else { ui::style(&mut line).gap(24.0); }
                ui::add_text(&mut words, setting.title);
                if !setting.description.is_empty() { note(&mut words, setting.description); }
                ui::add_div(&mut line, words);
                match setting.value {
                    Some(on) => ui::add_div(&mut line, ui::switch(setting.id, on, SETTING + 0x100 * n + k as u64)),
                    None => note(&mut line, "Not changeable here yet"),
                }
                ui::add_div(&mut settings, line);
            }
        }
    }
    // Vencord's TextReplace ends with its Rule Tester.
    if plugin.name == "TextReplace" && plugin.settings.iter().any(|s| s.kind == native::Kind::Rules) {
        ui::add_div(&mut settings, rule_tester(plugin.name, app));
    }
    // Vencord's CustomCommands lists its tags in its settings.
    if plugin.name == "CustomCommands" { ui::add_div(&mut settings, crate::tag_dialog::settings_list()); }
    if plugin.name == "EditUsers" { ui::add_div(&mut settings, crate::edit_users_dialog::settings_block()); }
    if plugin.name == "FakeProfileThemes" { ui::add_div(&mut settings, crate::fake_profile_themes::settings_block(colour_boxes(), app)); }
    if plugin.name == "AutoDNDWhilePlaying" { ui::add_div(&mut settings, game_rules(plugin.name, app)); }
    if plugin.name == "IgnoreActivities" { ui::add_div(&mut settings, crate::ignore_activities::settings_list()); }
    if plugin.name == "MusicRichPresence" && let Some(about) = crate::music_presence::about() { ui::add_div(&mut settings, about); }
    ui::add_div(&mut body, settings);
    if scrolls {
        body = ui::scrolling(keep(&scroll_name(plugin.name, open_tab)), body, if tabs.is_some() { TALLEST_TAB } else { 0.0 });
    }
    ui::add_div(window, body);
}

/// The settings that have a row in the popup, each with its place among them all (which the
/// actions use): a hidden one is saved and reset like the others, but never shown. Nor is one
/// that is only for another choice of a setting (Translate's DeepL key, while it uses Google).
fn rows_of(plugin: &native::PluginRow) -> impl Iterator<Item = (usize, &native::Setting)> {
    plugin.settings.iter().enumerate().filter(|(_, s)| has_row(s.kind, s.shown_when, |key| native::text_setting(plugin.name, key)))
}
/// `now`: what the plugin's setting of this key is now.
fn has_row(kind: native::Kind, when: Option<(&'static str, &'static [&'static str])>, now: impl Fn(&str) -> String) -> bool {
    kind != native::Kind::Hidden && when.is_none_or(|(key, values)| values.contains(&now(key).as_str()))
}

/// A button setting's (plugin, setting) from its action.
fn action_of(action: u64) -> Option<(usize, usize)> {
    let at = action.checked_sub(BUTTON_SETTING).filter(|_| action < BUTTON_SETTING_END)?;
    Some(((at / 0x100) as usize, (at % 0x100) as usize))
}

/// What a button setting shows: (label, pressable, red, a line under it).
fn action_button(plugin: &str, key: &str) -> Option<crate::drive::Button> {
    match (plugin, key) {
        ("FakeNitro", vinny::plugins::fake_nitro::DRIVE_KEY) => Some(crate::drive::button()),
        ("Translate", "manageTranslateSettings") => Some(crate::translate_dialog::settings_button()),
        ("ReviewDB", key) => crate::review_dialog::settings_button(key),
        ("VcNarrator", _) => Some(crate::drive::Button { label: "Play", enabled: true, danger: false, line: None }),
        ("IgnoreActivities", _) => Some(crate::ignore_activities::import_button()),
        ("MusicRichPresence", _) => Some(crate::drive::Button { label: "Create API Key", enabled: true, danger: false, line: None }),
        ("MessageLinkEmbeds", _) => Some(crate::drive::Button { label: "Clear", enabled: true, danger: false, line: None }),
        _ => None,
    }
}

/// A button setting: Discord's row (title, description, the button on the right), then a
/// line with what happened last. A button that can't be pressed is left out, with its line
/// (Discord's button has no disabled look that Vinny knows of).
unsafe fn action_setting(settings: &mut ui::Div, plugin: &'static str, n: u64, k: usize, setting: &native::Setting) {
    let Some(b) = action_button(plugin, setting.key) else {
        let mut words = ui::column(2.0);
        ui::add_text(&mut words, setting.title);
        note(&mut words, "Not available here yet");
        ui::add_div(settings, words);
        return;
    };
    if b.enabled {
        let mut button = ui::button(setting.id, b.label, BUTTON_SETTING + 0x100 * n + k as u64);
        if b.danger { button = ui::danger(button); }
        ui::add_row(settings, setting.title, setting.description, button);
    } else {
        let mut words = ui::column(2.0);
        ui::add_text(&mut words, setting.title);
        if !setting.description.is_empty() { note(&mut words, setting.description); }
        ui::add_div(settings, words);
    }
    if let Some(line) = b.line { note(settings, keep(&line)); }
}

/// A text setting: its title over its box. What is typed is saved as it is
/// drawn (the box redraws the page on each key), so a box that isn't drawn saves nothing.
unsafe fn text_setting(plugin: &'static str, setting: &native::Setting, app: Option<u64>) -> ui::Div {
    let mut block = ui::column(6.0);
    ui::style(&mut block).width_fraction(0.5);
    ui::add_text(&mut block, setting.title);
    let mut fields = FIELDS.lock().unwrap_or_else(|e| e.into_inner());
    match (fields.get_mut(&(plugin, setting.key)), app) {
        (Some(b), Some(app)) if b.field.filled => {
            let typed = ui::field_text(&b.field.input, app);
            match b.news(&typed, &native::text_setting(plugin, setting.key)) {
                News::None => {}
                News::Typed => b.save(plugin, setting.key, typed),
                News::Changed => refill_soon(app),
            }
            ui::add_field(&mut block, &b.field.input, "Enter a value");
        }
        _ => note(&mut block, "Can't be edited here on this Discord yet"),
    }
    drop(fields);
    if !setting.description.is_empty() { note(&mut block, setting.description); }
    block
}

// ------------------------------------------------------------------ the rule editor

/// Rule editor actions: `RULES + op << 24 | plugin << 12 | setting << 8 | rule`. Its own
/// range, clear of every other action (see the test).
const RULES: u64 = 0x400_0000;
const RULES_END: u64 = 0x800_0000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum RuleOp {
    /// Delete the rule.
    Delete = 0,
    /// "Add Rule": makes boxes (every click does).
    Add = 1,
    /// Any click in the popup: tops up the spare boxes.
    TopUp = 2,
    /// Open the rule's boxes.
    Toggle = 3,
}

fn rule_action(op: RuleOp, plugin: usize, setting: usize, rule: usize) -> u64 {
    RULES + ((op as u64) << 24 | (plugin as u64 & 0xfff) << 12 | (setting as u64 & 0xf) << 8 | rule as u64 & 0xff)
}

fn rule_op(action: u64) -> Option<(RuleOp, usize, usize, usize)> {
    let at = action.checked_sub(RULES).filter(|_| action < RULES_END)?;
    let op = match at >> 24 { 0 => RuleOp::Delete, 1 => RuleOp::Add, 2 => RuleOp::TopUp, _ => RuleOp::Toggle };
    Some((op, (at >> 12 & 0xfff) as usize, (at >> 8 & 0xf) as usize, (at & 0xff) as usize))
}

/// Most rules a list has here (the action number holds the rule as one byte).
const MAX_RULES: usize = 200;
/// Boxes made ahead, past the empty rule at the end of a list.
const SPARE: usize = 4;

/// The four boxes of a rule: Name, Find, Replace, Only if includes.
#[derive(Clone, Copy)]
struct RuleBoxes([Field; 4]);

/// One list of rules in a popup: as many sets of boxes as it needs and a few spare, and
/// which rule is open.
struct Editor { slots: Vec<RuleBoxes>, open: usize, too_many: bool }

static EDITORS: Mutex<std::collections::BTreeMap<(&'static str, &'static str), Editor>> = Mutex::new(std::collections::BTreeMap::new());

/// The Rule Tester's box, the box that searches AutoDNDWhilePlaying's games (both by plugin), and
/// FakeProfileThemes' two.
static TESTERS: Mutex<std::collections::BTreeMap<&'static str, Field>> = Mutex::new(std::collections::BTreeMap::new());

/// How many rules count: up to the last with anything in it.
fn used(rules: &[RuleData]) -> usize { rules.iter().rposition(|r| !r.is_blank()).map_or(0, |p| p + 1) }

/// How many sets of boxes a list wants: its rules, the empty one at the end and the spares.
fn wanted_slots(used: usize) -> usize { (used + 1 + SPARE).min(MAX_RULES) }

/// Whether two lists differ in what they say (rules with nothing in them don't count).
fn changed(stored: &[RuleData], drawn: &[RuleData]) -> bool {
    let strip = |rules: &[RuleData]| rules.iter().filter(|r| !r.is_blank()).cloned().collect::<Vec<_>>();
    strip(stored) != strip(drawn)
}

/// What a rule is called in its heading, as Vencord's.
fn rule_title(index: usize, rule: &RuleData) -> String {
    if !rule.name.is_empty() { rule.name.clone() }
    else if rule.find.is_empty() { format!("Empty Rule {}", index + 1) }
    else { format!("Rule {} - {}", index + 1, rule.find) }
}

/// A list with its `index`th rule gone, as long as before (empty rules fill the end).
fn without(mut rules: Vec<RuleData>, index: usize) -> Vec<RuleData> {
    if index < rules.len() { rules.remove(index); rules.push(RuleData::default()); }
    rules
}

/// How many strings [`transient`] keeps.
const TRANSIENT_SLOTS: usize = 4096;
/// Those strings, the one used longest ago first.
static TRANSIENT: Mutex<std::collections::VecDeque<Box<str>>> = Mutex::new(std::collections::VecDeque::new());

/// Text made while drawing that changes with what is typed (a rule's title, the tester's
/// result): the last few thousand used are kept, older ones freed. Drawn text must be
/// `'static` (see [`keep`]); this is that for text that can't be kept for good. Safe because
/// a string is only read while the frame that drew it is built, painted and compared with the
/// next one, and it is freed only after 4096 others were used since: every use, also of a
/// string that is already there, puts it at the end again.
pub(crate) fn transient(text: &str) -> &'static str {
    let mut kept = TRANSIENT.lock().unwrap_or_else(|e| e.into_inner());
    let at = kept.iter().rposition(|k| &**k == text);
    let string = at.and_then(|at| kept.remove(at)).unwrap_or_else(|| text.into());
    if kept.len() >= TRANSIENT_SLOTS { kept.pop_front(); }
    // SAFETY: see above. The text is on the heap: moving its box doesn't move it.
    let shown: &'static str = unsafe { &*(&*string as *const str) };
    kept.push_back(string);
    shown
}

/// The app and window of a click, if they are the popup's own.
fn click_context(args: [u64; 3]) -> Option<(u64, u64)> {
    let window = SETTINGS_WINDOW.load(Ordering::Relaxed);
    let app = view()?.app;
    let has = |x: u64| x != 0 && args.contains(&x);
    (ui::enabled() && has(app) && has(window) && app != window).then_some((app, window))
}

/// A new text box with nothing in it.
fn empty_box(app: u64, window: u64) -> Field {
    let input = unsafe { ui::new_input(app, window) };
    Field { input, filled: unsafe { ui::set_field_text(&input, app, window, "") } }
}

/// Makes sets of boxes until there are `want`.
fn grow(editor: &mut Editor, want: usize, mut make: impl FnMut() -> Field) {
    while editor.slots.len() < want.min(MAX_RULES) {
        // One call per box: a `Field` is a handle, so `[make(); 4]` would put the same
        // box in all four places.
        editor.slots.push(RuleBoxes(std::array::from_fn(|_| make())));
    }
}

/// Puts `rule` in a set of boxes.
fn fill_slot(slot: &mut RuleBoxes, rule: &RuleData, app: u64, window: u64) {
    let texts = [&rule.name, &rule.find, &rule.replace, &rule.only_if];
    for (b, text) in slot.0.iter_mut().zip(texts) { b.filled = unsafe { ui::set_field_text(&b.input, app, window, text) }; }
}

/// What is typed in every set of boxes (none if a box couldn't be filled, so isn't the
/// rule's text).
unsafe fn typed_rules(editor: &Editor, app: u64) -> Option<Vec<RuleData>> {
    if editor.slots.is_empty() || editor.slots.iter().any(|s| s.0.iter().any(|b| !b.filled)) { return None; }
    Some(editor.slots.iter().map(|s| {
        let text = |i: usize| ui::field_text(&s.0[i].input, app);
        RuleData { name: text(0), find: text(1), replace: text(2), only_if: text(3) }
    }).collect())
}

/// Opens (or reopens) a list's editor with the saved rules in its boxes, from the click that
/// opens the popup.
fn fill_editor(plugin: &'static str, key: &'static str, app: u64, window: u64) {
    let stored = text_rules::data_from_json(&native::text_setting(plugin, key)).unwrap_or_default();
    let mut editors = EDITORS.lock().unwrap_or_else(|e| e.into_inner());
    let editor = editors.entry((plugin, key)).or_insert_with(|| Editor { slots: Vec::new(), open: 0, too_many: false });
    editor.too_many = stored.len() > MAX_RULES;
    if editor.too_many { return; }
    grow(editor, wanted_slots(used(&stored)).max(stored.len()), || empty_box(app, window));
    for (i, slot) in editor.slots.iter_mut().enumerate() {
        fill_slot(slot, stored.get(i).unwrap_or(&RuleData::default()), app, window);
    }
    editor.open = used(&stored);
}

/// The settings of the nth plugin that are lists of rules: (index, key).
fn rule_lists(n: usize) -> Vec<(usize, &'static str)> {
    native::plugins().get(n).map_or_else(Vec::new, |p| {
        p.settings.iter().enumerate().filter(|(_, s)| s.kind == native::Kind::Rules).map(|(k, s)| (k, s.key)).collect()
    })
}

/// Any click in the open popup: makes boxes for the rules typed since, so there is always
/// an empty rule at the end and a few more ready (boxes can only be made from a click).
fn top_up(args: [u64; 3]) {
    let Some(n) = POPUP.load(Ordering::Relaxed).checked_sub(2) else { return };
    let Some((app, window)) = click_context(args) else { return };
    let plugin = native::plugins().get(n as usize).map(|p| p.name);
    let Some(plugin) = plugin else { return };
    let mut editors = EDITORS.lock().unwrap_or_else(|e| e.into_inner());
    for (_, key) in rule_lists(n as usize) {
        let Some(editor) = editors.get_mut(&(plugin, key)) else { continue };
        let Some(drawn) = (unsafe { typed_rules(editor, app) }) else { continue };
        grow(editor, wanted_slots(used(&drawn)), || empty_box(app, window));
    }
}

/// A rule's Delete Rule button: the rules after it move up into its boxes.
fn delete_rule(n: usize, k: usize, i: usize, args: [u64; 3]) {
    let Some((app, window)) = click_context(args) else { return };
    let plugins = native::plugins();
    let Some((p, s)) = plugins.get(n).and_then(|p| p.settings.get(k).map(|s| (p, s))) else { return };
    let mut editors = EDITORS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(editor) = editors.get_mut(&(p.name, s.key)) else { return };
    let Some(drawn) = (unsafe { typed_rules(editor, app) }) else { return };
    let list = without(drawn, i);
    for (at, slot) in editor.slots.iter_mut().enumerate().skip(i) { fill_slot(slot, &list[at], app, window); }
    native::set_text_setting(p.name, s.key, text_rules::data_to_json(&list));
    crate::log(&format!("settings: {} {} rule {} deleted", p.name, s.key, i + 1));
}

/// A rule editor action was pressed.
fn rule_action_pressed(action: u64, args: [u64; 3]) -> bool {
    let Some((op, n, k, i)) = rule_op(action) else { return false };
    match op {
        // Boxes are made by the top-up that every click gets.
        RuleOp::Add | RuleOp::TopUp => {}
        RuleOp::Delete => delete_rule(n, k, i, args),
        RuleOp::Toggle => {
            let plugins = native::plugins();
            if let Some(key) = plugins.get(n).and_then(|p| p.settings.get(k).map(|s| (p.name, s.key))) {
                if let Some(editor) = EDITORS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&key) { editor.open = i; }
            }
        }
    }
    true
}

/// A label over one of a rule's boxes.
unsafe fn rule_box(label: &'static str, field: &Field, hint: &'static str) -> ui::Div {
    let mut block = ui::column(4.0);
    ui::style(&mut block).width_fraction(0.5);
    let mut words = ui::div();
    ui::style(&mut words).medium().text_size(14.0);
    ui::add_text(&mut words, label);
    ui::add_div(&mut block, words);
    ui::add_field(&mut block, &field.input, hint);
    block
}

/// A list of rules: its title and what it does, then a block per rule (open: its four
/// boxes and Delete Rule; shut: its heading), always ending in an empty one. What is typed is
/// saved as it is drawn, but only if it differs from what is saved.
unsafe fn rules_setting(plugin: &'static str, n: u64, k: usize, setting: &native::Setting, app: Option<u64>) -> ui::Div {
    let regex = setting.key == "regexRules";
    let mut block = ui::column(8.0);
    ui::style(&mut block).width_fraction(1.0);
    title_sized(&mut block, setting.title, 16.0);
    if !setting.description.is_empty() { note(&mut block, setting.description); }
    let mut editors = EDITORS.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(editor), Some(app)) = (editors.get_mut(&(plugin, setting.key)), app) else {
        note(&mut block, "Can't be edited here on this Discord yet");
        return block;
    };
    if editor.too_many {
        note(&mut block, "More rules than can be edited here (200 at most). Change them with the vinny command.");
        return block;
    }
    let Some(drawn) = typed_rules(editor, app) else {
        note(&mut block, "Can't be edited here on this Discord yet");
        return block;
    };
    let stored = text_rules::data_from_json(&native::text_setting(plugin, setting.key)).unwrap_or_default();
    if changed(&stored, &drawn) { native::set_text_setting(plugin, setting.key, text_rules::data_to_json(&drawn)); }
    let count = used(&drawn);
    let shown = (count + 1).min(editor.slots.len());
    let open = editor.open.min(shown.saturating_sub(1));
    for i in 0..shown {
        let rule = &drawn[i];
        let slot = editor.slots[i];
        let mut card = ui::column(8.0);
        ui::style(&mut card).width_fraction(1.0).padding_sides(8.0, 12.0).radius(8.0).border(1.0, if i == open { BLURPLE } else { OUTLINE });
        let mut head = ui::div();
        ui::style(&mut head).medium();
        ui::add_text(&mut head, transient(&rule_title(i, rule)));
        ui::block_presses(&mut head);
        ui::on_press(&mut head, rule_action(RuleOp::Toggle, n as usize, k, i));
        ui::add_div(&mut card, head);
        if i == open {
            let mut top = ui::div();
            ui::style(&mut top).flex_row().gap(12.0).width_fraction(1.0);
            ui::add_div(&mut top, rule_box("Name", &slot.0[0], "An optional name to help you identify this rule."));
            ui::add_div(&mut top, rule_box("Find", &slot.0[1], if regex { "The regex pattern" } else { "The text to replace" }));
            ui::add_div(&mut card, top);
            if regex {
                if let Some(error) = text_rules::find_error(&rule.find) {
                    let mut line = ui::div();
                    ui::style(&mut line).text_size(14.0).text_color(RED);
                    ui::add_text(&mut line, transient(&error));
                    ui::add_div(&mut card, line);
                }
            }
            let mut bottom = ui::div();
            ui::style(&mut bottom).flex_row().gap(12.0).width_fraction(1.0);
            ui::add_div(&mut bottom, rule_box("Replace", &slot.0[2], "The text to replace the found text with"));
            ui::add_div(&mut bottom, rule_box("Only if includes", &slot.0[3], "Optionally, only apply this rule if the message includes this text."));
            ui::add_div(&mut card, bottom);
            if i < count {
                let id = keep(&format!("vinny-rule-delete-{n}-{k}-{i}"));
                ui::add_button(&mut card, ui::danger(ui::button(id, "Delete Rule", rule_action(RuleOp::Delete, n as usize, k, i))));
            }
        }
        ui::add_div(&mut block, card);
    }
    // No boxes left for the empty rule at the end (a click makes more).
    if count + 1 > editor.slots.len() {
        if editor.slots.len() >= MAX_RULES {
            note(&mut block, "That's the most rules a list has here (200).");
        } else {
            let id = keep(&format!("vinny-rule-add-{n}-{k}"));
            ui::add_button(&mut block, ui::button(id, "Add Rule", rule_action(RuleOp::Add, n as usize, k, 0)));
        }
    }
    block
}

/// Vencord's Rule Tester: a message typed in a box, the same with the rules applied under it.
unsafe fn rule_tester(plugin: &'static str, app: Option<u64>) -> ui::Div {
    let mut block = ui::column(8.0);
    ui::style(&mut block).width_fraction(1.0);
    title_sized(&mut block, "Rule Tester", 16.0);
    let field = TESTERS.lock().unwrap_or_else(|e| e.into_inner()).get(plugin).copied();
    let (Some(field), Some(app)) = (field.filter(|f| f.filled), app) else {
        note(&mut block, "Can't be edited here on this Discord yet");
        return block;
    };
    ui::add_field(&mut block, &field.input, "Type a message to test rules on");
    let typed = ui::field_text(&field.input, app);
    let result = if typed.is_empty() { String::new() } else {
        text_rules::test_rules(&native::text_setting(plugin, "stringRules"), &native::text_setting(plugin, "regexRules"), &typed)
    };
    let mut out = ui::div();
    ui::style(&mut out).width_fraction(1.0).padding_sides(8.0, 12.0).radius(8.0).border(1.0, OUTLINE).opacity(0.7);
    // A message is at most a few thousand characters.
    let shown: String = result.chars().take(4000).collect();
    ui::add_text(&mut out, if shown.is_empty() { "Message with rules applied" } else { transient(&shown) });
    ui::add_div(&mut block, out);
    block
}

/// AutoDNDWhilePlaying's games, with their search box.
unsafe fn game_rules(plugin: &'static str, app: Option<u64>) -> ui::Div {
    let field = TESTERS.lock().unwrap_or_else(|e| e.into_inner()).get(plugin).copied().filter(|f| f.filled);
    crate::auto_dnd::settings_list(|block| match (field, app) {
        (Some(field), Some(app)) => {
            ui::add_field(block, &field.input, "Search registered games...");
            ui::field_text(&field.input, app)
        }
        _ => String::new(),
    })
}

/// FakeProfileThemes' two boxes.
fn colour_boxes() -> Option<[ui::Entity; 2]> {
    let testers = TESTERS.lock().unwrap_or_else(|e| e.into_inner());
    let [a, b] = crate::fake_profile_themes::BOXES.map(|name| testers.get(name).filter(|f| f.filled).map(|f| f.input));
    Some([a?, b?])
}
pub(crate) fn colours_clicked(action: u64, args: [u64; 3]) { crate::fake_profile_themes::clicked(action, args, colour_boxes()); }

/// In a tab's keys: the "Reset everything" row.
const RESET_ROW: &str = "@reset";

/// Plugins whose settings go on tabs: (tab, its settings' keys).
fn tabs_of(plugin: &str) -> Option<&'static [(&'static str, &'static [&'static str])]> {
    const CUSTOM_RPC: &[(&str, &[&str])] = &[
        ("Presence", &["enabled", RESET_ROW, "type", "appID", "appName", "details", "detailsURL", "state", "stateURL"]),
        ("Images", &["imageBig", "imageBigTooltip", "imageBigURL", "imageSmall", "imageSmallTooltip", "imageSmallURL"]),
        ("Buttons", &["buttonOneText", "buttonOneURL", "buttonTwoText", "buttonTwoURL", "partySize", "partyMaxSize", "streamLink"]),
        ("Time", &["timestampMode", "startTime", "endTime"]),
    ];
    const MESSAGE_LOGGER: &[(&str, &[&str])] = &[
        ("Logging", &["logDeletes", "logEdits", "logDeletedAttachments", "inlineEdits"]),
        ("People", &["ignoreBots", "ignoreSelf", "ignoreUsers"]),
        ("Places", &["ignoreChannels", "ignoreGuilds"]),
    ];
    match plugin {
        "CustomRPC" => Some(CUSTOM_RPC),
        "MessageLogger" => Some(MESSAGE_LOGGER),
        _ => None,
    }
}

/// A text setting's box: Discord's text state, and whether it was given the
/// saved value (if not, what it shows isn't saved).
#[derive(Clone, Copy)]
struct Field { input: ui::Entity, filled: bool }

/// A text setting's box, and what it and its setting said when they last agreed: which of the
/// two changed since is the one that counts. No `Debug`: it can hold the user's own key (D15).
struct TextBox { field: Field, text: String, saved: String }

/// What happened to a box or its setting since they last agreed.
#[derive(Clone, Copy, PartialEq, Debug)]
enum News {
    None,
    /// Something was typed in the box.
    Typed,
    /// The setting was changed elsewhere (`vinny set`, a backup, the plugin itself).
    Changed,
}

impl TextBox {
    fn news(&self, typed: &str, setting: &str) -> News {
        if typed != self.text { News::Typed } else if setting != self.saved { News::Changed } else { News::None }
    }
    /// Saves what was typed.
    fn save(&mut self, plugin: &'static str, key: &'static str, typed: String) {
        (self.text, self.saved) = (typed.clone(), typed.clone());
        native::set_text_setting(plugin, key, typed);
    }
    /// Puts the setting's value in the box. Outside any draw.
    unsafe fn fill(&mut self, setting: String, app: u64, window: u64) {
        self.field.filled = ui::set_field_text(&self.field.input, app, window, &setting);
        // What the box makes of it (it may leave out a line break) isn't something typed.
        self.text = if self.field.filled { ui::field_text(&self.field.input, app) } else { String::new() };
        self.saved = setting;
    }
}

static FIELDS: Mutex<std::collections::BTreeMap<(&'static str, &'static str), TextBox>> = Mutex::new(std::collections::BTreeMap::new());

/// The boxes of the open popup get what their settings became elsewhere: all of the plugin's,
/// also those that aren't shown now, so a box is right when it appears. One that isn't there yet
/// or couldn't be filled is tried again. What was typed and isn't saved yet stays.
/// Outside any draw.
fn refill(app: u64, window: u64) {
    let Some(n) = POPUP.load(Ordering::Relaxed).checked_sub(2) else { return };
    let plugins = native::plugins();
    let Some(p) = plugins.get(n as usize) else { return };
    let mut fields = FIELDS.lock().unwrap_or_else(|e| e.into_inner());
    for s in p.settings.iter().filter(|s| s.kind == native::Kind::Text) {
        let setting = native::text_setting(p.name, s.key);
        let b = fields.entry((p.name, s.key)).or_insert_with(|| new_box(app, window));
        let stale = !b.field.filled || b.news(&unsafe { ui::field_text(&b.field.input, app) }, &setting) == News::Changed;
        if stale { unsafe { b.fill(setting, app, window) }; }
    }
}

/// [`refill`], then a redraw, once the window is idle: from the draw that saw a setting changed.
fn refill_soon(app: u64) {
    static ASKED: AtomicBool = AtomicBool::new(false);
    let window = SETTINGS_WINDOW.load(Ordering::Relaxed);
    if window == 0 || window == app || ASKED.swap(true, Ordering::Relaxed) { return; }
    // Dropped with the work, whether it ran or not (the window was busy or gone): the next draw may ask again.
    struct Asked;
    impl Drop for Asked { fn drop(&mut self) { ASKED.store(false, Ordering::Relaxed); } }
    let asked = Asked;
    crate::overlay::from_queue(window, app, 0, Box::new(move || {
        let _asked = asked;
        refill(app, window);
        redraw([0, window, app]);
    }));
}

/// A text setting's box with nothing in it yet.
fn new_box(app: u64, window: u64) -> TextBox {
    TextBox { field: Field { input: unsafe { ui::new_input(app, window) }, filled: false }, text: String::new(), saved: String::new() }
}

/// The tab open in a plugin's popup.
static TAB: AtomicU64 = AtomicU64::new(0);

/// Makes (once) and fills the text boxes of the nth plugin's popup, from the
/// click that opens it (event, window, app). Those that aren't shown now too: choosing another
/// service shows its key's box at once.
fn make_fields(n: usize, args: [u64; 3]) {
    let window = SETTINGS_WINDOW.load(Ordering::Relaxed);
    let Some(app) = view().map(|v| v.app) else { return };
    let has = |x: u64| x != 0 && args.contains(&x);
    if !ui::enabled() || !has(app) || !has(window) || app == window { return; }
    let plugins = native::plugins();
    let Some(p) = plugins.get(n) else { return };
    let mut fields = FIELDS.lock().unwrap_or_else(|e| e.into_inner());
    let mut unfilled = 0;
    for s in p.settings.iter().filter(|s| s.kind == native::Kind::Text) {
        let b = fields.entry((p.name, s.key)).or_insert_with(|| new_box(app, window));
        unsafe { b.fill(native::text_setting(p.name, s.key), app, window) };
        if !b.field.filled { unfilled += 1; }
    }
    if unfilled > 0 { crate::log(&format!("settings: {unfilled} text box(es) of {} couldn't be filled", p.name)); }
    drop(fields);
    for s in p.settings.iter().filter(|s| s.kind == native::Kind::Rules) { fill_editor(p.name, s.key, app, window); }
    if (p.name == "TextReplace" && p.settings.iter().any(|s| s.kind == native::Kind::Rules)) || p.name == "AutoDNDWhilePlaying" {
        let mut testers = TESTERS.lock().unwrap_or_else(|e| e.into_inner());
        let field = testers.entry(p.name).or_insert_with(|| Field { input: unsafe { ui::new_input(app, window) }, filled: false });
        field.filled = unsafe { ui::set_field_text(&field.input, app, window, "") };
    }
    if p.name == "FakeProfileThemes" {
        let mut testers = TESTERS.lock().unwrap_or_else(|e| e.into_inner());
        for (i, name) in crate::fake_profile_themes::BOXES.into_iter().enumerate() {
            let field = testers.entry(name).or_insert_with(|| Field { input: unsafe { ui::new_input(app, window) }, filled: false });
            field.filled = unsafe { ui::set_field_text(&field.input, app, window, &crate::fake_profile_themes::start_with(i)) };
        }
    }
}

/// A plugin popup's tab, dropdown or choice was pressed.
fn setting_action(action: u64, args: [u64; 3]) -> bool {
    if rule_op(action).is_some() {
        return rule_action_pressed(action, args);
    }
    if let Some((n, k)) = action_of(action) {
        MENU.store(0, Ordering::Relaxed);
        let plugins = native::plugins();
        let Some(s) = plugins.get(n).and_then(|p| p.settings.get(k).filter(|s| s.kind == native::Kind::Action).map(|s| (p.name, s.key))) else { return true };
        // Saves nothing: no restart banner, nothing written to storage.json.
        match s {
            ("FakeNitro", vinny::plugins::fake_nitro::DRIVE_KEY) => crate::drive::press(),
            ("Translate", "manageTranslateSettings") => match click_context(args) {
                Some((app, window)) => crate::translate_dialog::open_from_settings(window, app),
                None => crate::log("settings: Translate's languages didn't open (the window isn't known)"),
            },
            ("VcNarrator", key) => crate::narrator::play(key),
            ("MessageLinkEmbeds", _) => crate::message_link_embeds::clear(),
            ("IgnoreActivities", _) => crate::ignore_activities::import(),
            ("MusicRichPresence", _) => open_outside(vinny::plugins::music_rich_presence::CREATE_KEY_URL.as_ref()),
            ("ReviewDB", key) => match click_context(args) {
                Some((app, window)) => crate::review_dialog::settings_pressed(key, window, app),
                None => crate::log("settings: ReviewDB's button did nothing (the window isn't known)"),
            },
            (name, key) => crate::log(&format!("settings: {name} {key} does nothing here")),
        }
    } else if let Some(t) = action.checked_sub(TAB_PICK).filter(|&t| t < 8) {
        TAB.store(t, Ordering::Relaxed);
        MENU.store(0, Ordering::Relaxed);
    } else if (CHOICE_MENU..CHOICE_PICK).contains(&action) {
        let menu = MENU.load(Ordering::Relaxed);
        MENU.store(if menu == action { 0 } else { action }, Ordering::Relaxed);
    } else if let Some(n) = action.checked_sub(RESET_PLUGIN).filter(|&n| n < 0x1000) {
        MENU.store(0, Ordering::Relaxed);
        if let Some(name) = native::reset_settings(n as usize) {
            crate::log(&format!("settings: {name} reset to its defaults"));
            // The boxes show what is saved now.
            make_fields(n as usize, args);
            if crate::composer::has_button(name) { crate::composer::redraw(args); }
        }
    } else if let Some(at) = action.checked_sub(CHOICE_PICK).filter(|&a| a < 0x1000 * 0x400) {
        let (n, k, c) = ((at / 0x1000) as usize, ((at % 0x1000) / 0x40) as usize, (at % 0x40) as usize);
        let plugins = native::plugins();
        let Some(p) = plugins.get(n) else { return true };
        let Some(s) = p.settings.get(k) else { return true };
        if let native::Kind::Choice(choices) = s.kind {
            if let Some(&(value, label)) = choices.get(c) {
                native::set_text_setting(p.name, s.key, value.to_string());
                crate::log(&format!("settings: {} {} set to {label}", p.name, s.key));
            }
        }
        MENU.store(0, Ordering::Relaxed);
    } else {
        return false;
    }
    true
}

/// The open popup: a box in the middle of the screen over everything else,
/// `shown` of the way in (0 to 1): it fades in while rising into place. A press on
/// the dark area around it closes it, like Vencord's.
unsafe fn popup(open: u64, shown: f32) -> ui::Div {
    let mut shade = ui::div();
    let style = ui::style(&mut shade);
    style.cover().flex_row().center().justify_center().background(SHADE);
    style.opacity(shown);
    if ui::can_scroll() {
        let (above, below) = popup_room(shown);
        style.padding_top(above).padding_bottom(below);
    } else {
        // Padding above moves the centred box down by half of it.
        style.padding_top((1.0 - shown) * 2.0 * POPUP_RISE);
    }
    ui::block_mouse(&mut shade);
    ui::on_press(&mut shade, CLOSE);
    let plugins = native::plugins();
    let chosen = open.checked_sub(2).and_then(|n| plugins.get(n as usize).map(|p| (n, p)));
    let mut window = card(OUTLINE);
    let width = if chosen.is_some() { 640.0 } else { 440.0 };
    ui::style(&mut window).width(width).padding(POPUP_PADDING).radius(12.0).gap(12.0).background(PANEL).text_color(TEXT);
    // All of the room the shade's padding leaves, and never more.
    if ui::can_scroll() { ui::style(&mut window).max_height_fraction(1.0); }
    // gpui's hit test stops here: a press on the card, or on anything in it, is never
    // also on the dark area behind.
    ui::block_mouse(&mut window);
    // A click anywhere in a popup with lists of rules makes the next boxes (see `top_up`).
    if chosen.is_some_and(|(n, _)| !rule_lists(n as usize).is_empty()) { ui::on_press(&mut window, rule_action(RuleOp::TopUp, 0, 0, 0)); }
    if let Some((n, plugin)) = chosen {
        details(&mut window, n, plugin);
    } else {
        heading(&mut window, "Uh Oh!");
        let what = if open == NOT_YET_POPUP { "This doesn't work yet..." } else { "This mod doesn't work yet..." };
        ui::add_text(&mut window, what);
        ui::add_button(&mut window, ui::button("vinny-popup-close", "OK", CLOSE));
    }
    ui::add_div(&mut shade, window);
    shade
}

/// The settings, or the popup in them, closed: so do the dialogs opened from there.
fn dialogs_gone(window: u64) {
    crate::translate_dialog::settings_gone(window);
    crate::review_dialog::settings_gone(window);
    crate::tag_dialog::settings_gone(window);
}

/// The settings screen (also a server's and a channel's), with ViewRaw's window over it.
unsafe extern "C-unwind" fn layer(state: u64, window: u64, cx: u64) -> Element {
    if !crate::raw_dialog::follows_layers() { return own_layer(state, window, cx); }
    // Whether settings are on screen: see `LAYER_DREW`.
    let drew = (state + LAYER_DREW) as *mut u8;
    let before = drew.read();
    drew.write(UNTOUCHED);
    let settings = own_layer(state, window, cx);
    let up = drew.read() != UNTOUCHED;
    if !up { drew.write(before); }
    crate::raw_dialog::over_layer(settings, up, window, cx)
}

/// No value Discord writes at [`LAYER_DREW`].
const UNTOUCHED: u8 = 0xee;

/// The settings screen, with Vinny's popup over it while one is open.
unsafe fn own_layer(state: u64, window: u64, cx: u64) -> Element {
    let original: Layer = std::mem::transmute(LAYER.load(Ordering::Relaxed) as usize);
    SETTINGS_WINDOW.store(window, Ordering::Relaxed);
    let open = POPUP.load(Ordering::Relaxed);
    // The Updater page keeps drawing while it has news (see `updater::wants_frames`).
    let (ticking, mine) = (updater_ticking(), crate::my_plugins::wants_frames());
    if open == 0 { dialogs_gone(window); }
    if open == 0 && !ticking && !mine { return original(state, window, cx); }
    // Whether settings are on screen: see `LAYER_DREW`.
    let drew = (state + LAYER_DREW) as *mut u8;
    let before = drew.read();
    drew.write(UNTOUCHED);
    let settings = original(state, window, cx);
    if drew.read() == UNTOUCHED {
        drew.write(before);
        dialogs_gone(window);
        return settings;
    }
    let row = view().and_then(|v| open_row(v.state));
    if row.is_none() { dialogs_gone(window); return settings; }
    let next_frame = NEXT_FRAME.load(Ordering::Relaxed);
    // gpui's Context starts with the App.
    let app = words::<1>(cx).map(|w| w[0]).filter(|&app| next_frame != 0 && view().is_some_and(|v| v.app == app));
    if open == 0 {
        let wants = match row { Some(UPDATER_ROW | BACKUP_ROW | PATCH_ROW) => ticking, Some(MINE_ROW) => mine, _ => false };
        if let (Some(app), true, Some(v)) = (app, wants, view()) {
            // The page is a view of its own, which Discord redraws only when it's
            // told it changed (a new frame alone repaints its last drawing). Measured:
            // frames came every second while the page stayed as it was.
            let notify = NOTIFY.load(Ordering::Relaxed);
            if notify != 0 {
                let f: Notify = std::mem::transmute(notify as usize);
                f(v.app, v.handle[0] as u32, (v.handle[0] >> 32) as u32);
            }
            let next: NextFrame = std::mem::transmute(next_frame as usize);
            next(window, app);
        }
        return settings;
    }
    let (shown, still, going) = match *fade() {
        Some((since, going)) => {
            let ms = if app.is_some() { since.elapsed().as_secs_f32() * 1000.0 } else { f32::MAX };
            let (shown, still) = fade_at(ms, going);
            (shown, still, going)
        }
        None => (1.0, true, false),
    };
    if going && still {
        POPUP.store(0, Ordering::Relaxed);
        dialogs_gone(window);
        return settings;
    }
    // Fading, or a button's job (the Drive's sign-in) changed what the popup shows.
    if let (Some(app), true) = (app, !still || crate::drive::wants_frames()) {
        let next: NextFrame = std::mem::transmute(next_frame as usize);
        next(window, app);
    }
    let mut screen = ui::div();
    ui::style(&mut screen).cover().flex_column();
    ui::add_element(&mut screen, settings);
    ui::add_div(&mut screen, popup(open, shown));
    // Translate's languages, ReviewDB's blocked users or CustomCommands' tag, opened from their popup.
    let (translate, reviews) = (crate::translate_dialog::draws_over_settings(window), crate::review_dialog::draws_over_settings(window));
    let tag = crate::tag_dialog::draws_over_settings(window);
    if (translate || reviews || tag) && let Some([its_app]) = words::<1>(cx) {
        let mut fading = translate && crate::translate_dialog::draw(&mut screen, window, its_app);
        fading |= reviews && crate::review_dialog::draw(&mut screen, window, its_app);
        if tag { crate::tag_dialog::draw(&mut screen, window, its_app); }
        if fading && let Some(app) = app {
            let next: NextFrame = std::mem::transmute(next_frame as usize);
            next(window, app);
        }
    }
    if !SHOWN_LOGGED.swap(true, Ordering::Relaxed) { crate::log("settings: popup drawn"); }
    ui::finish(screen)
}

/// A button, switch or tile on Vinny's page was clicked, with gpui's (event or
/// new value, window, app).
pub(crate) fn clicked(action: u64, args: [u64; 3]) {
    let on_off = |on: bool| if on { "on" } else { "off" };
    // Boxes for rules typed since the last click (a box can only be made from a click).
    top_up(args);
    if let Some(popup) = popup_for(action) {
        if popup == 0 {
            let mut fade = fade();
            // A second press doesn't start the fade over.
            if matches!(*fade, Some((_, true))) { return; }
            *fade = Some((Instant::now(), true));
            crate::log("settings: popup closed");
        } else {
            POPUP.store(popup, Ordering::Relaxed);
            TAB.store(0, Ordering::Relaxed);
            MENU.store(0, Ordering::Relaxed);
            if let Some(n) = popup.checked_sub(2) { make_fields(n as usize, args); }
            *fade() = Some((Instant::now(), false));
            SHOWN_LOGGED.store(false, Ordering::Relaxed);
            crate::log("settings: popup opened");
        }
    } else if filter(action) {
    } else if my_plugins_page::action(action) {
    } else if themes_action(action) {
    } else if updater_action(action) {
    } else if backup_action(action) {
    } else if patch_action(action) {
    } else if setting_action(action, args) {
    } else if action == crate::composer::SILENT_TOGGLE {
        crate::composer::toggle(args);
    } else if action == crate::composer::SILENT_MESSAGE_TOGGLE {
        crate::composer::toggle_silent_message(args);
    } else if action == crate::panel::GAME_ACTIVITY_TOGGLE {
        crate::panel::toggle();
    } else if action == TEST_BUTTON {
        let on = !TEST_ON.fetch_xor(true, Ordering::Relaxed);
        crate::log(&format!("settings: test button {}", on_off(on)));
    } else if action == RESTART {
        crate::log("settings: restarting Discord");
        return native::restart();
    } else if let Some(name) = opens(action) {
        open_in_finder(name);
    } else if action == HIDDEN_ANNOUNCEMENT {
        open_outside("https://docs.discord.com/developers/change-log#channel-obfuscation-for-users-and-bots".as_ref());
    } else if let Some(at) = action.checked_sub(SETTING) {
        let Some((name, key, on)) = native::toggle_setting((at >> 8) as usize, (at & 0xff) as usize) else { return };
        crate::log(&format!("settings: {name} {key} turned {}", on_off(on)));
        if crate::composer::has_button(name) { crate::composer::redraw(args); }
    } else if let Some(n) = action.checked_sub(PLUGIN_SWITCH) {
        match native::toggle_plugin(n as usize) {
            Some((name, on)) => {
                crate::log(&format!("settings: {name} turned {}", on_off(on)));
                // Its button in the message bar comes and goes with it.
                if crate::composer::has_button(name) { crate::composer::redraw(args); }
            }
            None => return,
        }
    }
    // A box the click made appear is there and right before it is drawn.
    if POPUP.load(Ordering::Relaxed) > 1 && let Some((app, window)) = click_context(args) { refill(app, window); }
    redraw(args);
}

/// The request to pass on to the sidebar's scroll handler: none, rather than
/// "bring a row into view", while a Vinny page is open.
fn scroll_request(request: u64, vinny_row: u64) -> u64 {
    if request == REVEAL_ROW && vinny_row != 0 { 0 } else { request }
}

/// Discord's sidebar scroll handler, run each frame. On a page change it brings
/// the selected row into view, but Vinny's page borrows its number from rows
/// further down (Sunbird's), so the sidebar would jump to those.
unsafe extern "C-unwind" fn sidebar_scroll(a0: u64, a1: u64, request: u64, row: u64, a4: u64, a5: u64, a6: u64, a7: u64) {
    let next = SCROLL.load(Ordering::Relaxed);
    if next == 0 { return; }
    let pass = scroll_request(request, CLICKED.load(Ordering::Relaxed));
    if pass != request {
        static TOLD: AtomicBool = AtomicBool::new(false);
        if !TOLD.swap(true, Ordering::Relaxed) { crate::log("settings: kept the sidebar from scrolling"); }
    }
    let next: Scroll = std::mem::transmute(next as usize);
    next(a0, a1, pass, row, a4, a5, a6, a7)
}

unsafe extern "C-unwind" fn title(page: u64, a1: u64, a2: u64, a3: u64) -> Name {
    if page as u8 == build().section_page {
        if let Some(&(_, name, _)) = view().and_then(|v| open_row(v.state)).and_then(|row| ROWS.get(row)) {
            return static_string(name);
        }
    }
    let original: Title = std::mem::transmute(TITLE.load(Ordering::Relaxed) as usize);
    original(page, a1, a2, a3)
}


/// Hooks a function Sunbird may hook too: in front of Sunbird's hook if that is
/// already there, else on Discord's own function (`on_disk` is its first bytes in
/// the file). `next` gets what to call for the previous behaviour. Says which it
/// did. Call before Discord's main().
unsafe fn hook_shared(at: u64, on_disk: &[u8], replacement: usize, next: &AtomicU64) -> Result<&'static str, String> {
    let now = vinny_hook::inline::safe_read(at, 20).ok_or("can't read the function")?;
    if let Some(theirs) = vinny_hook::inline::foreign_detour(&now) {
        next.store(theirs, Ordering::Relaxed);
        vinny_hook::inline::chain(at as usize, replacement)?;
        return Ok("in front of Sunbird's hook");
    }
    if now[..16] != on_disk[..16] { return Err("already patched by something unknown".into()); }
    let hook = vinny_hook::inline::install(at as usize, replacement)?;
    next.store(hook.original as u64, Ordering::Relaxed);
    Ok("on Discord's own function")
}

/// Drops an element Vinny won't show. It lives in Discord's per-frame arena,
/// which frees its contents; what it owns is one count of the arena's "still
/// valid" Rc (strong, weak, flag). Anything that doesn't look like that is left
/// alone (leaking a count, which is harmless).
unsafe fn release(element: &Element) {
    let rc = element.0[0];
    let Some(b) = vinny_hook::inline::safe_read(rc, 24) else { return };
    let strong = u64::from_le_bytes(b[0..8].try_into().unwrap());
    if rc % 8 == 0 && (2..1 << 32).contains(&strong) && b[16] <= 1 {
        *(rc as *mut u64) = strong - 1;
    }
}

/// Research (VINNY_PAGE_LOG=1): one line each time the sidebar shows a change.
fn log_change(state: u64, page: u8) {
    if !LOG.load(Ordering::Relaxed) { return; }
    static LAST: Mutex<(u64, u8, u64)> = Mutex::new((0, 0, 0));
    let clicked = CLICKED.load(Ordering::Relaxed);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == (state, page, clicked) { return; }
    let same = if last.0 == state { "same view" } else { "new view" };
    crate::log(&format!("page: {same}, discord page {page}, vinny row {clicked}"));
    *last = (state, page, clicked);
}

/// Hooks the wrappers, if this is the build the addresses are for.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let text = m.section("__TEXT", "__text").ok_or("no code section")?;
    let code = |a: u64, b: u64| {
        let off = (text.offset + (a + m.text_base).checked_sub(text.addr)?) as usize;
        m.data.get(off..off + (b - a) as usize)
    };
    for (a, b, want) in build().check {
        if code(a, b).map(fnv) != Some(want) {
            return Err(format!("this Phoenix build isn't the one Vinny's settings page was made for (code at +{a:#x})"));
        }
    }
    for f in [build().content, build().sidebar] {
        vinny_hook::points::hookable(m, m.text_base + f)?;
        // Someone else's patch can't be moved into a trampoline safely.
        if vinny_hook::inline::safe_read(m.text_base + f + slide, 16).as_deref() != code(f, f + 16) {
            return Err(format!("the function at +{f:#x} is already patched by something else"));
        }
    }
    let at = |f: u64| m.text_base + f + slide;
    // Text is built through `ui` whether or not the other builders are there.
    if !ui::prepare(m, slide) {
        crate::log("settings page: Discord's UI builders differ on this build; plain text only");
    }
    LOG.store(std::env::var_os("VINNY_PAGE_LOG").is_some(), Ordering::Relaxed);
    // Before Discord's main(), so nothing is running them, and ORIGINAL is set
    // before the first call.
    let hook = unsafe { vinny_hook::inline::install(at(build().content) as usize, content as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(unsafe { vinny_hook::inline::probe(at(build().sidebar) as usize, 0, sidebar_drawn)? });
    SET_PAGE.store(at(build().set_page), Ordering::Relaxed);
    NOTIFY.store(at(build().notify), Ordering::Relaxed);
    // Neither is needed for the pages themselves: without the first there are no
    // cog or info buttons, without the second the header keeps Discord's name.
    let shared = |from: u64, replacement: usize, next: &AtomicU64| {
        vinny_hook::points::hookable(m, m.text_base + from).and_then(|()| {
            let on_disk = code(from, from + 16).ok_or("function not in the file")?;
            unsafe { hook_shared(at(from), on_disk, replacement, next) }
        })
    };
    let (from, to, want) = build().layer;
    let popups = if ui::enabled() && code(from, to).map(fnv) == Some(want) {
        shared(from, layer as *const () as usize, &LAYER)
    } else {
        Err("the settings screen differs on this build".into())
    };
    let (from, to, want) = build().next_frame;
    if code(from, to).map(fnv) == Some(want) { NEXT_FRAME.store(at(from), Ordering::Relaxed); }
    match popups {
        Ok(how) => crate::log(&format!("hooked settings popups ({how})")),
        Err(e) => crate::log(&format!("settings popups off: {e}")),
    }
    let (from, to, want) = build().scroll;
    let scroll = if code(from, to).map(fnv) == Some(want) {
        shared(from, sidebar_scroll as *const () as usize, &SCROLL)
    } else {
        Err("the sidebar differs on this build".into())
    };
    match scroll {
        Ok(how) => crate::log(&format!("hooked settings sidebar scrolling ({how})")),
        Err(e) => crate::log(&format!("sidebar scroll fix off: {e}")),
    }
    match shared(build().title, title as *const () as usize, &TITLE) {
        Ok(how) => crate::log(&format!("hooked settings page title ({how})")),
        Err(e) => crate::log(&format!("settings page title off: {e}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_open_and_close_the_right_popup() {
        assert_eq!(popup_for(CLOSE), Some(0));
        assert_eq!(popup_for(UH_OH), Some(1));
        assert_eq!(popup_for(NOT_YET), Some(NOT_YET_POPUP));
        for (name, icon, action, works) in ACTIONS {
            assert_eq!(!works, action == NOT_YET, "{name}");
            assert!(icon.starts_with("icons/"), "{name}");
        }
        assert_eq!(popup_for(DETAILS + 56), Some(58));
        assert_eq!((opens(OPEN_FOLDER), opens(OPEN_LOG), opens(RESTART)), (Some(""), Some("loader.log"), None));
        for other in [TEST_BUTTON, RESTART, OPEN_FOLDER, OPEN_LOG, PLUGIN_SWITCH + 56, SETTING + 0x3801] {
            assert_eq!(popup_for(other), None);
        }
    }

    #[test]
    fn a_popup_fades_in_and_out() {
        assert_eq!(fade_at(0.0, false), (0.0, false));
        assert_eq!(fade_at(APPEAR, false), (1.0, true));
        assert_eq!(fade_at(0.0, true), (1.0, false));
        assert_eq!(fade_at(VANISH, true), (0.0, true));
        let half = fade_at(APPEAR / 2.0, false).0;
        assert!(half > 0.5 && half < 1.0, "eases out");
    }

    #[test]
    fn filters_narrow_the_list() {
        let row = |name, tag, works, enabled| native::PluginRow::sample(name, "Does things", tag, works, enabled);
        let (a, b) = (row("AlwaysTrust", "Privacy", true, true), row("FakeNitro", "Fun", false, true));
        assert!(listed(&a, "", 0, 0) && listed(&b, "", 0, 0));
        assert!(listed(&a, "trust", 0, 0) && listed(&a, "does", 0, 0) && !listed(&b, "trust", 0, 0));
        assert!(listed(&a, "", 1, 0) && !listed(&b, "", 1, 0), "one that can't run isn't enabled");
        assert!(!listed(&a, "", 2, 0) && listed(&b, "", 2, 0));
        let fun = 1 << TAGS.iter().position(|&t| t == "Fun").unwrap();
        assert!(!listed(&a, "", 0, fun) && listed(&b, "", 0, fun));
    }

    #[test]
    fn only_a_vinny_page_drops_the_scroll_request() {
        assert_eq!(scroll_request(REVEAL_ROW, 2), 0, "a Vinny page is open");
        assert_eq!(scroll_request(REVEAL_ROW, 0), REVEAL_ROW, "Discord's own pages scroll as before");
        assert_eq!(scroll_request(0, 2), 0);
        assert_eq!(scroll_request(2, 2), 2, "other requests pass");
    }

    #[test]
    fn page_closes_when_discord_moves_on() {
        assert!(still_open(1, 1, 24), "as Vinny left it");
        assert!(!still_open(1, 1, 0), "Discord switched page");
        assert!(!still_open(1, 2, 24), "settings opened afresh");
    }

    #[test]
    fn only_an_open_vinny_page_has_a_row() {
        assert_eq!(row_on_screen(2, 1, 1, 24), Some(1));
        assert_eq!(row_on_screen(0, 1, 1, 24), None, "no Vinny row clicked");
        assert_eq!(row_on_screen(2, 1, 1, 0), None, "Discord switched page");
    }

    #[test]
    fn a_click_only_acts_on_the_view_of_its_own_app() {
        let v = View { state: 1, app: 10, handle: [2, 0, 0, 0] };
        assert!(clicked_view(Some(v), &[5, 6, 10]).is_some());
        assert!(clicked_view(Some(v), &[5, 6, 7]).is_none(), "not the app we saw");
        assert!(clicked_view(None, &[10, 0, 0]).is_none());
    }

    #[test]
    fn release_gives_back_one_count_and_leaves_anything_else() {
        let mut rc = [2u64, 1, 1];
        unsafe { release(&Element([rc.as_mut_ptr() as u64, 0, 0, 0])) };
        assert_eq!(unsafe { std::ptr::read_volatile(&rc[0]) }, 1);
        let mut other = [1u64, 1, 1];
        unsafe { release(&Element([other.as_mut_ptr() as u64, 0, 0, 0])) };
        assert_eq!(unsafe { std::ptr::read_volatile(&other[0]) }, 1, "a last count is never taken");
        unsafe { release(&Element([8, 0, 0, 0])) };
    }

    fn rd(find: &str) -> RuleData { RuleData { find: find.into(), ..RuleData::default() } }

    #[test]
    fn hidden_settings_have_no_row() {
        use native::Kind::*;
        let nothing = |_: &str| String::new();
        assert!(!has_row(Hidden, None, nothing));
        for kind in [Switch, Text, Rules, Choice(&[]), Other, Action] { assert!(has_row(kind, None, nothing), "{kind:?}"); }
        let when = Some(("a", &["x", "y"][..]));
        for (now, shown) in [("x", true), ("y", true), ("z", false), ("", false)] {
            assert_eq!(has_row(Text, when, |key| { assert_eq!(key, "a"); now.into() }), shown, "{now}");
            assert!(!has_row(Hidden, when, |_| now.into()), "hidden is hidden");
        }
    }

    /// Translate's own settings, with each service chosen.
    #[test]
    fn a_service_shows_only_its_own_key() {
        use vinny::core::{OptKind, Plugin};
        let translate = vinny::plugins::translate::Translate;
        let kind = |k: &OptKind| match k { OptKind::Hidden(_) => native::Kind::Hidden, OptKind::Text(_) => native::Kind::Text, _ => native::Kind::Other };
        let options = translate.options();
        for (service, key) in [("google", None), ("deepl", Some("deeplApiKey")), ("deepl-pro", Some("deeplApiKey")), ("kagi", Some("kagiSession"))] {
            let rows: Vec<_> = options.iter().filter(|o| has_row(kind(&o.kind), translate.option_shown_when(o.key), |k| if k == "service" { service.into() } else { String::new() })).collect();
            let boxes: Vec<_> = rows.iter().filter(|o| matches!(o.kind, OptKind::Text(_))).map(|o| o.key).collect();
            assert_eq!(boxes, Vec::from_iter(key), "{service}");
            for always in ["service", "autoTranslate", "showAutoTranslateTooltip", "manageTranslateSettings"] { assert!(rows.iter().any(|o| o.key == always), "{service}: {always}"); }
        }
    }

    #[test]
    fn a_box_only_saves_what_was_typed_in_it() {
        let b = |text: &str, saved: &str| TextBox { field: Field { input: ui::Entity::sample(1), filled: true }, text: text.into(), saved: saved.into() };
        assert_eq!(b("a", "a").news("a", "a"), News::None);
        assert_eq!(b("a", "a").news("ab", "a"), News::Typed);
        assert_eq!(b("a", "a").news("", "a"), News::Typed, "emptied");
        assert_eq!(b("a", "a").news("a", "new"), News::Changed, "the old text isn't put back over it");
        assert_eq!(b("a", "a").news("a", ""), News::Changed, "a reset");
        assert_eq!(b("a", "a").news("ab", "new"), News::Typed, "what you type counts");
        assert_eq!(b("ab", "a\nb").news("ab", "a\nb"), News::None, "a box that leaves something out changes nothing by itself");
        // Saved: they agree again.
        let mut typed = b("", "");
        typed.save("a made-up plugin", "a key", "typed".into());
        assert_eq!(native::text_setting("a made-up plugin", "a key"), "typed");
        assert_eq!(typed.news("typed", "typed"), News::None);
    }

    #[test]
    fn rule_actions_have_a_range_of_their_own() {
        // Every other action: what they are and the room each takes.
        let others: &[(&str, u64, u64)] = &[
            ("REVEAL_ROW and the small ones", 0, 0x100),
            ("PLUGIN_SWITCH", PLUGIN_SWITCH, DETAILS),
            ("DETAILS", DETAILS, SETTING),
            ("SETTING", SETTING, RESET_PLUGIN),
            ("RESET_PLUGIN", RESET_PLUGIN, CHOICE_MENU),
            ("CHOICE_MENU", CHOICE_MENU, CHOICE_PICK),
            ("CHOICE_PICK", CHOICE_PICK, CHOICE_PICK + 0x1000 * 0x400),
            ("BUTTON_SETTING", BUTTON_SETTING, BUTTON_SETTING_END),
            ("My Plugins", my_plugins_page::AGREE, my_plugins_page::END),
            ("the buttons of the other pages", 0x400, PICK_AREA + AREA_COLUMNS * AREA_ROWS),
            ("SILENT_TOGGLE", crate::composer::SILENT_TOGGLE, crate::composer::SILENT_TOGGLE + 1),
            ("SILENT_MESSAGE_TOGGLE", crate::composer::SILENT_MESSAGE_TOGGLE, crate::composer::SILENT_MESSAGE_TOGGLE + 1),
            ("GAME_ACTIVITY_TOGGLE", crate::panel::GAME_ACTIVITY_TOGGLE, crate::panel::GAME_ACTIVITY_TOGGLE + 1),
        ];
        for &(name, from, to) in others {
            assert!(to <= RULES || from >= RULES_END, "{name} overlaps the rule editor's range");
        }
        // SETTING's actions: SETTING + 0x100 * plugin + setting stays below RESET_PLUGIN for every plugin there can be.
        assert!(SETTING + 0x100 * 0xfff + 0xff < RESET_PLUGIN);
        // Round trip at the corners, and no other part of the page takes one.
        for op in [RuleOp::Delete, RuleOp::Add, RuleOp::TopUp, RuleOp::Toggle] {
            for (n, k, i) in [(0, 0, 0), (0xfff, 0xf, 0xff), (57, 3, 199), (1, 0, 255)] {
                let a = rule_action(op, n, k, i);
                assert!((RULES..RULES_END).contains(&a), "{a:#x}");
                assert_eq!(rule_op(a), Some((op, n, k, i)));
                assert_eq!(popup_for(a), None);
                assert_eq!(opens(a), None);
                assert!(!filter(a) && !themes_action(a) && !updater_action(a) && !backup_action(a) && !patch_action(a), "{a:#x} belongs to a page");
            }
        }
        for other in [0, 1, 0x100, SETTING + 5, RESET_PLUGIN + 3, CHOICE_PICK + 9, RULES - 1, RULES_END, u64::MAX] {
            assert_eq!(rule_op(other), None, "{other:#x}");
        }
        assert!(MAX_RULES <= 0x100, "a rule's number is one byte of the action");
        // A button setting's action: its own range, round trip at the corners.
        for (n, k) in [(0, 0), (0xfff, 0xff), (57, 10)] {
            let a = BUTTON_SETTING + 0x100 * n as u64 + k as u64;
            assert!((BUTTON_SETTING..BUTTON_SETTING_END).contains(&a), "{a:#x}");
            assert_eq!(action_of(a), Some((n, k)));
            assert_eq!((rule_op(a), popup_for(a), opens(a)), (None, None, None));
            assert!(!filter(a) && !themes_action(a) && !updater_action(a) && !backup_action(a) && !patch_action(a), "{a:#x} belongs to a page");
        }
        for other in [BUTTON_SETTING - 1, BUTTON_SETTING_END, RULES, CHOICE_PICK + 9, SETTING + 5, crate::composer::SILENT_TOGGLE] {
            assert_eq!(action_of(other), None, "{other:#x}");
        }
        assert!(BUTTON_SETTING_END <= crate::composer::SILENT_TOGGLE);
    }

    #[test]
    fn every_box_of_a_list_is_its_own() {
        let mut made = 0;
        let mut make = || { made += 1; Field { input: ui::Entity::sample(made), filled: true } };
        let mut editor = Editor { slots: Vec::new(), open: 0, too_many: false };
        grow(&mut editor, 2, &mut make);
        let first: Vec<_> = editor.slots.iter().flat_map(|s| s.0).collect();
        grow(&mut editor, 5, &mut make);
        grow(&mut editor, 3, &mut make);
        let boxes: Vec<_> = editor.slots.iter().flat_map(|s| s.0).collect();
        assert_eq!(boxes.len(), 5 * 4, "never fewer than before");
        assert!(boxes.iter().zip(&first).all(|(a, b)| a.input == b.input), "growing keeps the boxes there are");
        for (i, a) in boxes.iter().enumerate() {
            assert!(boxes[i + 1..].iter().all(|b| a.input != b.input), "box {i} is in two places: typing in one would fill both");
        }
        grow(&mut editor, MAX_RULES + 5, &mut make);
        assert_eq!((editor.slots.len(), made), (MAX_RULES, MAX_RULES as u64 * 4));
    }

    #[test]
    fn a_popup_rises_without_changing_its_height() {
        for shown in [0.0, 0.3, 1.0] {
            let (above, below) = popup_room(shown);
            assert_eq!(above + below, 2.0 * POPUP_MARGIN, "the room left for the card");
            assert!(below > 0.0, "never over the window's edge");
        }
        assert_eq!(popup_room(1.0), (POPUP_MARGIN, POPUP_MARGIN));
        assert!(popup_room(0.0).0 > popup_room(0.5).0, "starts lower");
    }

    #[test]
    fn every_tab_scrolls_on_its_own() {
        let mut names = vec![scroll_name("TextReplace", ""), scroll_name("SilentTyping", "")];
        for p in ["CustomRPC", "MessageLogger"] {
            names.extend(tabs_of(p).unwrap().iter().map(|t| scroll_name(p, t.0)));
        }
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all);
    }

    #[test]
    fn a_list_always_ends_in_an_empty_rule_with_spares() {
        assert_eq!(used(&[]), 0);
        assert_eq!(used(&[rd("a"), RuleData::default()]), 1);
        assert_eq!(used(&[RuleData::default(), rd("a"), RuleData::default(), rd("b"), RuleData::default()]), 4);
        assert_eq!(wanted_slots(0), 1 + SPARE);
        assert_eq!(wanted_slots(3), 4 + SPARE);
        assert_eq!(wanted_slots(MAX_RULES + 5), MAX_RULES, "never more than the action number holds");
        let name_only = RuleData { name: "n".into(), ..RuleData::default() };
        assert_eq!(used(&[name_only]), 1, "a rule with only a name is still a rule");
    }

    #[test]
    fn opening_and_closing_changes_nothing() {
        let stored = text_rules::data_from_json(r#"[{"name":"a","find":"x","replace":"y","onlyIfIncludes":"","id":"1"},{"find":"z"}]"#).unwrap();
        // The boxes hold what was stored, plus empty ones: nothing to save.
        let mut drawn = stored.clone();
        drawn.extend(vec![RuleData::default(); 5]);
        assert!(!changed(&stored, &drawn));
        // A rule in the middle that is empty doesn't count either.
        drawn.insert(1, RuleData::default());
        assert!(!changed(&stored, &drawn));
        assert!(!changed(&[], &vec![RuleData::default(); 5]), "an empty list stays whatever it was saved as");
        // Typing, and typing it back.
        drawn[0].find = "xx".into();
        assert!(changed(&stored, &drawn));
        drawn[0].find = "x".into();
        assert!(!changed(&stored, &drawn));
        assert!(changed(&[], &[rd("a")]) && changed(&[rd("a")], &[]));
    }

    #[test]
    fn rules_are_titled_like_vencords() {
        assert_eq!(rule_title(0, &RuleData::default()), "Empty Rule 1");
        assert_eq!(rule_title(2, &rd("brb")), "Rule 3 - brb");
        let named = RuleData { name: "Shrug".into(), find: "x".into(), ..RuleData::default() };
        assert_eq!(rule_title(1, &named), "Shrug");
        assert_eq!(rule_title(4, &RuleData { replace: "only a replacement".into(), ..RuleData::default() }), "Empty Rule 5");
    }

    #[test]
    fn deleting_a_rule_moves_the_rest_up() {
        let list = vec![rd("a"), rd("b"), rd("c"), RuleData::default(), RuleData::default()];
        let out = without(list.clone(), 1);
        assert_eq!(out, vec![rd("a"), rd("c"), RuleData::default(), RuleData::default(), RuleData::default()]);
        assert_eq!(out.len(), list.len());
        assert_eq!(without(list.clone(), 9), list, "past the end changes nothing");
        assert_eq!(text_rules::data_to_json(&without(vec![rd("only")], 0)), "[]");
    }

    #[test]
    fn changing_text_is_kept_while_it_is_used() {
        let a = transient("hello");
        assert_eq!(a, "hello");
        assert!(std::ptr::eq(a, transient("hello")), "the same text is the same string");
        // A key press makes new text every time: far more than is kept. "hello" is drawn in
        // every one of those frames, so it must stay where it is.
        for n in 0..20_000 {
            assert!(std::ptr::eq(a, transient("hello")), "text still being drawn was freed");
            assert_eq!(transient(&format!("result {n}")), format!("result {n}"));
        }
        let kept = TRANSIENT.lock().unwrap();
        assert_eq!(kept.len(), TRANSIENT_SLOTS);
        assert!(!kept.iter().any(|k| &**k == "result 0"), "unused text goes");
        assert!(kept.iter().any(|k| &**k == "result 19999"));
        drop(kept);
        assert_eq!(transient(""), "");
        assert_eq!(transient("ünïcode ✓ 😀"), "ünïcode ✓ 😀");
    }
}
