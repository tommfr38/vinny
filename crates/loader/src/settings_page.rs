//! Vinny's page in the content area of Discord's settings.
//!
//! Discord builds most settings pages with their own functions, and a few
//! "section" pages with one shared renderer. So, as Sunbird's pages appear to,
//! a Vinny page is a section page wearing Vinny's content:
//!
//! 1. Clicking a Vinny row switches Discord to a hidden section page, with
//!    Discord's own page setter (which also redraws).
//! 2. The small function wrapping the section renderer is hooked: while a Vinny
//!    row is selected, the element it returns is swapped for Vinny's, built from
//!    Discord's own UI pieces (see `ui`). So far: a line of text and a settings
//!    row with a test button.
//!
//! The wrapper is hooked rather than the renderer because Sunbird hooks the
//! renderer for its own pages; this way the two chain.
//!
//! The header's page name comes from one function, which Sunbird hooks too, so
//! there Vinny goes in front of Sunbird's hook (see `hook_title`).

#![allow(unsafe_op_in_unsafe_fn)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::settings_menu::{fnv, CLICKED, ROWS};
use crate::ui;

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
    /// setter, notify and the page name.
    check: [(u64, u64, u64); 7],
}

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
};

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
type SetPage = unsafe extern "C-unwind" fn(u64, u32, *const Context);
type Notify = unsafe extern "C-unwind" fn(u64, u32, u32);

/// gpui's `Context`: the app, then the view's weak handle (id, counts, type).
#[repr(C)]
struct Context { app: u64, handle: [u64; 4] }

/// The settings view as last drawn.
#[derive(Clone, Copy)]
struct View { state: u64, app: u64, handle: [u64; 4] }

static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TITLE: AtomicU64 = AtomicU64::new(0);
/// The test button's state.
static TEST_ON: AtomicBool = AtomicBool::new(false);
static SET_PAGE: AtomicU64 = AtomicU64::new(0);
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
    OPENED_IN.store(v.state, Ordering::Relaxed);
    if page == BUILD.section_page { return redraw(args); }
    // What Discord's own page rows do. The handle is only borrowed: Context has
    // no Drop, so nothing is released.
    let set: SetPage = unsafe { std::mem::transmute(set as usize) };
    let cx = Context { app: v.app, handle: v.handle };
    unsafe { set(v.state, BUILD.section_page as u32, &cx) };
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
    let Some(text) = open_row(*args).and_then(|row| PLACEHOLDERS.get(row)) else { return element };
    release(&element);
    page(text)
}

/// The button on the placeholder pages.
pub(crate) const TEST_BUTTON: u64 = 1;

pub(crate) fn test_is_on() -> bool {
    TEST_ON.load(Ordering::Relaxed)
}

/// Vinny's page, so far the same shape on every row.
unsafe fn page(line: &'static str) -> Element {
    if !ui::enabled() { return ui::text(line); }
    let (state, label) = if test_is_on() {
        ("On. The click reached Vinny.", "Turn off")
    } else {
        ("Off. Click to check that Vinny's buttons work.", "Turn on")
    };
    let mut column = ui::column(16.0);
    ui::add_text(&mut column, line);
    let button = ui::button("vinny-test", label, TEST_BUTTON);
    ui::finish(ui::add_row(column, "Test button", state, button))
}

/// A button on Vinny's page was clicked, with gpui's click arguments.
pub(crate) fn button_clicked(action: u64, args: [u64; 3]) {
    if action != TEST_BUTTON { return; }
    let on = !TEST_ON.fetch_xor(true, Ordering::Relaxed);
    crate::log(&format!("settings: test button {}", if on { "on" } else { "off" }));
    redraw(args);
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

/// Hooks the page name: in front of Sunbird's hook if that is already there,
/// else on Discord's own function (`on_disk` is its first bytes in the file).
/// Says which it did. Call before Discord's main().
unsafe fn hook_title(at: u64, on_disk: &[u8]) -> Result<&'static str, String> {
    let now = vinny_hook::inline::safe_read(at, 20).ok_or("can't read the page name function")?;
    let replacement = title as *const () as usize;
    if let Some(next) = vinny_hook::inline::foreign_detour(&now) {
        TITLE.store(next, Ordering::Relaxed);
        vinny_hook::inline::chain(at as usize, replacement)?;
        return Ok("in front of Sunbird's hook");
    }
    if now[..16] != on_disk[..16] { return Err("already patched by something unknown".into()); }
    let hook = vinny_hook::inline::install(at as usize, replacement)?;
    TITLE.store(hook.original as u64, Ordering::Relaxed);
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
    // Only the header: the pages work without it.
    let named = vinny_hook::points::hookable(m, m.text_base + BUILD.title).and_then(|()| {
        let on_disk = code(BUILD.title, BUILD.title + 16).ok_or("page name function not in the file")?;
        unsafe { hook_title(at(BUILD.title), on_disk) }
    });
    match named {
        Ok(how) => crate::log(&format!("hooked settings page title ({how})")),
        Err(e) => crate::log(&format!("settings page title off: {e}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
