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
//!    Discord's own UI pieces (see `ui`). So far: the Plugins page, laid out
//!    like Vencord's; the other pages are a line of text and a test button.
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
use crate::{native, ui};

/// Offsets from the start of Discord's executable (build 2026-12-12).
struct Build {
    /// Wraps the section renderer: (id, &args) -> element in x8. args[0] is the
    /// settings view's state.
    content: u64,
    /// The state byte naming the Discord page on screen.
    page_at: u64,
    /// A page drawn by the section renderer that has no row of its own
    /// (Discord's staff-only "Phoenix Dev").
    section_page: u8,
    /// Wraps the sidebar builder: (closure, state, state's type, app). The view's
    /// handle is at closure[1].
    sidebar: u64,
    /// The name shown in a page's header: (page) -> SharedString in x8.
    title: u64,
    /// Sets the settings page and redraws: (state, page, &Context).
    set_page: u64,
    /// gpui `App::notify(app, id_low, id_high)`: redraw the view with this id.
    notify: u64,
    /// (start, end, FNV-1a) of the code these addresses were read from: the
    /// wrapper, the renderer, the text builder (used by `ui`), the sidebar wrapper, the page
    /// setter (where `page_at` and `PAGE_FLAGS` come from), notify and the page name.
    check: [(u64, u64, u64); 7],
    /// Draws the whole settings screen: (its state, window, app) -> element in
    /// x8. Hooked for popups, and only if this check matches.
    layer: (u64, u64, u64),
    /// gpui `Window::request_animation_frame(window, app)`: draw again next
    /// frame. Without a match popups appear without animation.
    next_frame: (u64, u64, u64),
    /// The settings sidebar's scroll handler (see `sidebar_scroll`).
    scroll: (u64, u64, u64),
}

/// The handler's request to bring one row into view (0 is none).
const REVEAL_ROW: u64 = 1;

const BUILD: Build = Build {
    content: 0x41f548,
    page_at: 0x63d,
    section_page: 24,
    sidebar: 0x454204,
    title: 0x50a8a98,
    set_page: 0x356cf0,
    notify: 0x67536e4,
    check: [
        (0x41f548, 0x41f5f8, 0x6352aaae3a320999),
        (0x359058, 0x35a750, 0x098c437b518024cc),
        (0x67cded0, 0x67ce0a0, 0x16f1dd532e96d645),
        (0x454204, 0x4542a4, 0x311fa4686967dc99),
        (0x356cf0, 0x356d44, 0x161a1cd96b8dfc7f),
        (0x67536e4, 0x6753fd8, 0xb584e4840b5effc8),
        (0x50a8a98, 0x50a9020, 0xd1b7832339b29b97),
    ],
    layer: (0x4146340, 0x4147368, 0x0aab66cd72019c41),
    scroll: (0x40fc060, 0x40fc7d4, 0x7259d47a7ff585da),
    next_frame: (0x5f7e8e4, 0x5f7e970, 0xe9a5be9e00b3f7a6),
};

/// A byte of the settings screen's state that it sets (to 0 or 1) every time it
/// draws something, and leaves alone when settings are closed.
const LAYER_DREW: u64 = 0x68;

/// What each row's page says for now, in the rows' order.
const PLACEHOLDERS: [&str; 6] = [
    "Vinny: this page isn't built yet",
    "Vinny Plugins: this page isn't built yet",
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
    opened_in == state && page == BUILD.section_page
}

fn page_of(state: u64) -> Option<u8> {
    vinny_hook::inline::safe_read(state + BUILD.page_at, 1).map(|b| b[0])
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
    if page == BUILD.section_page { return redraw(args); }
    // What Discord's own page rows do. The handle is only borrowed: Context has
    // no Drop, so nothing is released.
    let set: SetPage = unsafe { std::mem::transmute(set as usize) };
    let cx = Context { app: v.app, handle: v.handle };
    unsafe { set(v.state, BUILD.section_page as u32, &cx) };
}

fn search() -> Option<ui::Entity> {
    *SEARCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// Makes the search field's state, from a click (event, window, app).
fn make_search(app: u64, args: [u64; 3]) {
    if !ui::enabled() || args[2] != app || search().is_some() { return; }
    let input = unsafe { ui::new_input(app, args[1]) };
    *SEARCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(input);
}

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
const PLUGINS_ROW: usize = 1;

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
    let line = |text: &'static str, mark: &'static str, action: u64| {
        let mut line = ui::div();
        ui::style(&mut line).flex_row().center().gap(8.0).padding_sides(8.0, 12.0);
        let mut words = ui::div();
        ui::style(&mut words).width_fraction(1.0);
        ui::add_text(&mut words, text);
        ui::add_div(&mut line, words);
        ui::add_text(&mut line, mark);
        ui::on_press(&mut line, action);
        line
    };
    let mut head = line(label, if open { "\u{25b4}" } else { "\u{25be}" }, menu);
    ui::style(&mut head).radius(8.0).border(1.0, OUTLINE);
    ui::add_div(&mut dropdown, head);
    if open {
        let mut list = card(OUTLINE);
        ui::style(&mut list).padding(4.0).gap(0.0);
        for &(name, picked, action) in choices {
            ui::add_div(&mut list, line(name, if picked { "\u{2713}" } else { "" }, action));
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
    if row == PLUGINS_ROW { return plugins_page(); }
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
        let icon = if plugin.settings.is_empty() { "\u{24d8}" } else { "\u{2699}\u{fe0e}" };
        let mut details = ui::div();
        ui::style(&mut details).text_size(16.0);
        ui::add_text(&mut details, icon);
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

unsafe fn title_sized(parent: &mut ui::Div, line: &'static str, size: f32) {
    let mut title = ui::div();
    ui::style(&mut title).bold().text_size(size);
    ui::add_text(&mut title, line);
    ui::add_div(parent, title);
}

/// A plugin's popup, laid out like Vencord's: name and a cross to close, what it
/// does, its tag, then its settings with their switches down the right.
unsafe fn details(window: &mut ui::Div, n: u64, plugin: &native::PluginRow) {
    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().gap(12.0);
    let mut name = ui::div();
    ui::style(&mut name).width_fraction(1.0);
    title_sized(&mut name, plugin.name, 20.0);
    ui::add_div(&mut top, name);
    let mut cross = ui::div();
    ui::style(&mut cross).padding_sides(2.0, 6.0).text_size(18.0).opacity(0.6);
    ui::add_text(&mut cross, "\u{2715}");
    ui::on_press(&mut cross, CLOSE);
    ui::add_div(&mut top, cross);
    ui::add_div(window, top);
    note(window, plugin.description);
    let mut tags = ui::div();
    ui::style(&mut tags).flex_row();
    let mut tag = ui::div();
    ui::style(&mut tag).padding_sides(4.0, 14.0).radius(999.0).border(1.0, OUTLINE).text_size(14.0);
    ui::add_text(&mut tag, plugin.tag);
    ui::add_div(&mut tags, tag);
    ui::add_div(window, tags);

    let mut settings = ui::column(16.0);
    ui::style(&mut settings).padding_top(12.0);
    title_sized(&mut settings, "Settings", 18.0);
    if plugin.settings.is_empty() { note(&mut settings, "This mod has no settings."); }
    for (k, setting) in plugin.settings.iter().enumerate() {
        let mut line = ui::div();
        ui::style(&mut line).flex_row().center().gap(12.0).width_fraction(1.0);
        // Takes all the room the switch leaves, which puts the switch at the end.
        let mut words = ui::column(2.0);
        ui::style(&mut words).width_fraction(1.0);
        ui::add_text(&mut words, setting.title);
        if !setting.description.is_empty() { note(&mut words, setting.description); }
        ui::add_div(&mut line, words);
        match setting.value {
            Some(on) => ui::add_div(&mut line, ui::switch(setting.id, on, SETTING + 0x100 * n + k as u64)),
            None => note(&mut line, "Not changeable here yet"),
        }
        ui::add_div(&mut settings, line);
    }
    ui::add_div(window, settings);
}

/// The open popup: a box in the middle of the screen over everything else,
/// `shown` of the way in (0 to 1): it fades in while rising into place.
unsafe fn popup(open: u64, shown: f32) -> ui::Div {
    let mut shade = ui::div();
    let style = ui::style(&mut shade);
    style.cover().flex_row().center().justify_center().background(SHADE);
    // Padding above moves the centred box down by half of it.
    style.opacity(shown).padding_top((1.0 - shown) * 48.0);
    ui::block_mouse(&mut shade);
    let plugins = native::plugins();
    let chosen = open.checked_sub(2).and_then(|n| plugins.get(n as usize).map(|p| (n, p)));
    let mut window = card(OUTLINE);
    let width = if chosen.is_some() { 640.0 } else { 440.0 };
    ui::style(&mut window).width(width).padding(24.0).radius(12.0).gap(12.0).background(PANEL).text_color(TEXT);
    if let Some((n, plugin)) = chosen {
        details(&mut window, n, plugin);
    } else {
        heading(&mut window, "Uh Oh!");
        ui::add_text(&mut window, "This mod doesn't work yet...");
        ui::add_button(&mut window, ui::button("vinny-popup-close", "OK", CLOSE));
    }
    ui::add_div(&mut shade, window);
    shade
}

/// The settings screen, with Vinny's popup over it while one is open.
unsafe extern "C-unwind" fn layer(state: u64, window: u64, cx: u64) -> Element {
    let original: Layer = std::mem::transmute(LAYER.load(Ordering::Relaxed) as usize);
    let open = POPUP.load(Ordering::Relaxed);
    if open == 0 { return original(state, window, cx); }
    // Whether settings are on screen: see `LAYER_DREW`.
    const UNTOUCHED: u8 = 0xee;
    let drew = (state + LAYER_DREW) as *mut u8;
    let before = drew.read();
    drew.write(UNTOUCHED);
    let settings = original(state, window, cx);
    if drew.read() == UNTOUCHED {
        drew.write(before);
        return settings;
    }
    if view().and_then(|v| open_row(v.state)) != Some(PLUGINS_ROW) { return settings; }
    let next_frame = NEXT_FRAME.load(Ordering::Relaxed);
    // gpui's Context starts with the App.
    let app = words::<1>(cx).map(|w| w[0]).filter(|&app| next_frame != 0 && view().is_some_and(|v| v.app == app));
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
        return settings;
    }
    if let (Some(app), false) = (app, still) {
        let next: NextFrame = std::mem::transmute(next_frame as usize);
        next(window, app);
    }
    let mut screen = ui::div();
    ui::style(&mut screen).cover().flex_column();
    ui::add_element(&mut screen, settings);
    ui::add_div(&mut screen, popup(open, shown));
    if !SHOWN_LOGGED.swap(true, Ordering::Relaxed) { crate::log("settings: popup drawn"); }
    ui::finish(screen)
}

/// A button, switch or tile on Vinny's page was clicked, with gpui's (event or
/// new value, window, app).
pub(crate) fn clicked(action: u64, args: [u64; 3]) {
    let on_off = |on: bool| if on { "on" } else { "off" };
    if let Some(popup) = popup_for(action) {
        if popup == 0 {
            let mut fade = fade();
            // A second press doesn't start the fade over.
            if matches!(*fade, Some((_, true))) { return; }
            *fade = Some((Instant::now(), true));
            crate::log("settings: popup closed");
        } else {
            POPUP.store(popup, Ordering::Relaxed);
            *fade() = Some((Instant::now(), false));
            SHOWN_LOGGED.store(false, Ordering::Relaxed);
            crate::log("settings: popup opened");
        }
    } else if filter(action) {
    } else if action == TEST_BUTTON {
        let on = !TEST_ON.fetch_xor(true, Ordering::Relaxed);
        crate::log(&format!("settings: test button {}", on_off(on)));
    } else if action == RESTART {
        crate::log("settings: restarting Discord");
        return native::restart();
    } else if let Some(at) = action.checked_sub(SETTING) {
        let Some((name, key, on)) = native::toggle_setting((at >> 8) as usize, (at & 0xff) as usize) else { return };
        crate::log(&format!("settings: {name} {key} turned {}", on_off(on)));
    } else if let Some(n) = action.checked_sub(PLUGIN_SWITCH) {
        match native::toggle_plugin(n as usize) {
            Some((name, on)) => crate::log(&format!("settings: {name} turned {}", on_off(on))),
            None => return,
        }
    }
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
    if page as u8 == BUILD.section_page {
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
    for (a, b, want) in BUILD.check {
        if code(a, b).map(fnv) != Some(want) {
            return Err(format!("this Phoenix build isn't the one Vinny's settings page was made for (code at +{a:#x})"));
        }
    }
    for f in [BUILD.content, BUILD.sidebar] {
        vinny_hook::points::hookable(m, m.text_base + f)?;
        // Someone else's patch can't be moved into a trampoline safely.
        if vinny_hook::inline::safe_read(m.text_base + f + slide, 16).as_deref() != code(f, f + 16) {
            return Err(format!("the function at +{f:#x} is already patched by something else"));
        }
    }
    let at = |f: u64| m.text_base + f + slide;
    // Text is built through `ui` whether or not the other builders are there.
    ui::set_base(m.text_base + slide);
    if ui::CHECK.iter().all(|&(a, b, want)| code(a, b).map(fnv) == Some(want)) {
        ui::enable_builders();
    } else {
        crate::log("settings page: Discord's UI builders differ on this build; plain text only");
    }
    LOG.store(std::env::var_os("VINNY_PAGE_LOG").is_some(), Ordering::Relaxed);
    // Before Discord's main(), so nothing is running them, and ORIGINAL is set
    // before the first call.
    let hook = unsafe { vinny_hook::inline::install(at(BUILD.content) as usize, content as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(unsafe { vinny_hook::inline::probe(at(BUILD.sidebar) as usize, 0, sidebar_drawn)? });
    SET_PAGE.store(at(BUILD.set_page), Ordering::Relaxed);
    NOTIFY.store(at(BUILD.notify), Ordering::Relaxed);
    // Neither is needed for the pages themselves: without the first there are no
    // cog or info buttons, without the second the header keeps Discord's name.
    let shared = |from: u64, replacement: usize, next: &AtomicU64| {
        vinny_hook::points::hookable(m, m.text_base + from).and_then(|()| {
            let on_disk = code(from, from + 16).ok_or("function not in the file")?;
            unsafe { hook_shared(at(from), on_disk, replacement, next) }
        })
    };
    let (from, to, want) = BUILD.layer;
    let popups = if ui::enabled() && code(from, to).map(fnv) == Some(want) {
        shared(from, layer as *const () as usize, &LAYER)
    } else {
        Err("the settings screen differs on this build".into())
    };
    let (from, to, want) = BUILD.next_frame;
    if code(from, to).map(fnv) == Some(want) { NEXT_FRAME.store(at(from), Ordering::Relaxed); }
    match popups {
        Ok(how) => crate::log(&format!("hooked settings popups ({how})")),
        Err(e) => crate::log(&format!("settings popups off: {e}")),
    }
    let (from, to, want) = BUILD.scroll;
    let scroll = if code(from, to).map(fnv) == Some(want) {
        shared(from, sidebar_scroll as *const () as usize, &SCROLL)
    } else {
        Err("the sidebar differs on this build".into())
    };
    match scroll {
        Ok(how) => crate::log(&format!("hooked settings sidebar scrolling ({how})")),
        Err(e) => crate::log(&format!("sidebar scroll fix off: {e}")),
    }
    match shared(BUILD.title, title as *const () as usize, &TITLE) {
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
        assert_eq!(popup_for(DETAILS + 56), Some(58));
        for other in [TEST_BUTTON, RESTART, PLUGIN_SWITCH + 56, SETTING + 0x3801] {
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
}
