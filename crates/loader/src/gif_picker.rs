//! GifProviderSwitcher in the GIF picker: a choice of provider beside the search box, "Search
//! Tenor" for "Search Klipy", and a new search when another one is picked. Whose GIFs come is in
//! `gif_provider`.
//!
//! Research: `vault/Research/GIF Plugins - Provider.md`.
//!
//! Stable 2.0.102170 [V]: the picker is made of `leyline` boxes, like the account panel, whose
//! box builders are used here. One function draws it from its props and gives back the outermost
//! box; the open list goes into that one last, so it lies over the GIFs. While it draws, the
//! search field it makes is put in a row with Vinny's button. The boxes' click messages all reach
//! one handler, which takes them for `GifMsg` and aborts if they aren't: Vinny's stop there. The
//! same handler takes a `GifMsg` made here, so a new search goes the way a typed one does.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use vinny::plugins::gif_provider_switcher::Provider;

use crate::composer::themed;
use crate::gif_provider::{chosen, mark, on};
use crate::settings_page::{static_string, Name};
use crate::{panel, ui};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// (&props, &env) -> the picker's outermost box. Replaced.
const DRAW: Range = (0x6320d2c, 0x6321cf8, 0x67a1c3ad4ae5d62a);
/// (field, theme) -> a search field's box. Replaced; other pickers use it too.
const FIELD: Range = (0x63ad298, 0x63ad4e8, 0xf077bb63d9b6a591);
/// () -> "Search Klipy" in Discord's language. Replaced.
const HINT: Range = (0x925c684, 0x925c6d8, 0x278bffb734a8466a);
/// (closure, &Rc<dyn Any>, window, app): a message to the GIF tab. Replaced.
const HANDLE: Range = (0x639d198, 0x639d288, 0xc9c16531a969ec24);
/// (client, format) -> the front page's cache key: two strings, language and format. Replaced.
const KEY: Range = (0xbb8ede4, 0xbb8eee0, 0x549ba4031f375c86);
/// (GIF tab, app): its draw, which calls `DRAW`. Replaced.
const TAB: Range = (0x6327e00, 0x6328274, 0x42cd41c3134a4f6e);
const HOOKED: [Range; 6] = [DRAW, FIELD, HINT, HANDLE, KEY, TAB];
/// Called, all as the tab's constructor does. (&client, format) -> the kept front page, or -1.
const KEPT: Range = (0xbb8efac, 0xbb8f244, 0x1f5e2992fed1a8cd);
/// (&client, format) -> a handle: asks for the front page if it isn't there or is old.
const ASK: Range = (0xbb8f300, 0xbb8f390, 0x92a010c97fdc0de3);
/// (&handle): the asking goes on without it. And its last count.
const LET_RUN: Range = (0xc4d9da0, 0xc4d9e88, 0x31323a401029fb9d);
const HANDLE_GONE: Range = (0xc4ae3cc, 0xc4ae4b0, 0x8a8a741e31421455);
/// (&page) -> an `Rc` of it. And the last count of one, by its slot.
const SHARE: Range = (0x63bb09c, 0x63bb128, 0x3e3b3238affd9917);
const PAGE_GONE: Range = (0x63ba330, 0x63ba3a8, 0x04d801ad47359530);
const CALLED: [Range; 6] = [KEPT, ASK, LET_RUN, HANDLE_GONE, SHARE, PAGE_GONE];
/// Relied on: what the GIF tab does with each message, the check of a message's type, and the
/// tab's constructor.
const RELIED: [Range; 3] = [(0x63057b4, 0x63065b4, 0x9c7b5d3494480de5), (0x6328274, 0x632a210, 0xa261f50df712412d), (0x6356508, 0x6356598, 0xbe12260c5e483a58)];

/// In the props: what is typed (a `SharedString`), and what is shown (0xff: the front page).
const TYPED: u64 = 0x50;
const SHOWN: u64 = 0xc0;
const FRONT: u8 = 0xff;

/// In the GIF tab: the client, the front page (an `Rc`), the format it asks for.
const CLIENT: u64 = 0x20;
const PAGE: u64 = 0x410;
const FORMAT: u64 = 0x47f;

const PLUGIN: &str = "GifProviderSwitcher";
const PROVIDERS: [(&str, &str); 3] = [("tenor", "Tenor"), ("giphy", "Giphy"), ("klipy", "Klipy")];
const CHEVRON: u16 = 117;

static ORIGINAL: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static BASE: AtomicU64 = AtomicU64::new(0);
static APP: AtomicU64 = AtomicU64::new(0);
macro_rules! original { ($n:expr, $t:ty) => { std::mem::transmute::<usize, $t>(ORIGINAL[$n].load(Ordering::Relaxed) as usize) } }

type DrawFn = unsafe extern "C-unwind" fn(u64, u64) -> u64;
type FieldFn = unsafe extern "C-unwind" fn(u64, u64) -> u64;
type HintFn = unsafe extern "C-unwind" fn() -> Name;
type HandleFn = unsafe extern "C-unwind" fn(u64, *const [u64; 2], u64, u64);

type KeyFn = unsafe extern "C-unwind" fn(u64, u64) -> Key;
type TabFn = unsafe extern "C-unwind" fn(u64, u64) -> u64;

#[repr(C)]
struct Key { language: [u64; 3], format: Text }
/// A `String` of Discord's: room, address, length. Its memory is the system's `malloc`.
#[repr(C)]
struct Text { room: usize, at: *mut u8, len: usize }

unsafe extern "C" { fn realloc(at: *mut c_void, size: usize) -> *mut c_void; }

thread_local! {
    /// The GIF tab drawn last, whose front page it has, and since when another one is awaited.
    static FRONT_OF: Cell<Option<(u64, Option<Provider>, Option<Instant>)>> = const { Cell::new(None) };
    /// The picker is being drawn, with the plugin on.
    static DRAWING: Cell<bool> = const { Cell::new(false) };
    /// The picker (its view's handle) whose list is open.
    static OPEN: Cell<Option<[u64; 2]>> = const { Cell::new(None) };
    /// The picker drawn last, and what was typed in it. Never logged.
    static LAST: RefCell<([u64; 2], String, u8)> = const { RefCell::new(([0; 2], String::new(), FRONT)) };
}

/// A message's `Rc`: two counts, then what it holds. Made once, never freed.
#[repr(C, align(8))]
struct Held<T> { strong: Cell<u64>, weak: Cell<u64>, value: T }

/// The table of a `dyn Any`: drop, size, align, `type_id`.
#[repr(C)]
struct AnyTable([*const (); 4]);
unsafe impl Sync for AnyTable {}

extern "C" fn keep(_: *mut u8) {}
unsafe extern "C" { fn vinny_gif_click_type(); fn vinny_gif_msg_type(); }
// `type_id` returns its 16 bytes through x8, as Rust does. The second is `GifMsg`'s, as
// `+0x6356508` compares it.
std::arch::global_asm!(
    ".globl _vinny_gif_click_type", ".globl _vinny_gif_msg_type",
    "_vinny_gif_click_type:",
    "mov x9, #0x6769", "movk x9, #0x6670, lsl #16", "movk x9, #0x6e79, lsl #32", "movk x9, #0x7669, lsl #48",
    "mov x10, #0x0001", "movk x10, #0x636b, lsl #16", "movk x10, #0x6c69, lsl #32", "movk x10, #0x6963, lsl #48",
    "stp x9, x10, [x8]", "ret",
    "_vinny_gif_msg_type:",
    "mov x9, #0x315e", "movk x9, #0x9713, lsl #16", "movk x9, #0x72c3, lsl #32", "movk x9, #0x6ae0, lsl #48",
    "mov x10, #0xfd17", "movk x10, #0x1597, lsl #16", "movk x10, #0x4a84, lsl #32", "movk x10, #0x756b, lsl #48",
    "stp x9, x10, [x8]", "ret",
);
static CLICK: AnyTable = AnyTable([keep as *const (), 8 as *const (), 8 as *const (), vinny_gif_click_type as *const ()]);
static MESSAGE: AnyTable = AnyTable([keep as *const (), 32 as *const (), 8 as *const (), vinny_gif_msg_type as *const ()]);

/// The clicks: 0 to 2 pick that provider, 3 is the button.
const BUTTON: usize = 3;
fn clicks() -> &'static [u64; 4] {
    static CLICKS: OnceLock<[u64; 4]> = OnceLock::new();
    CLICKS.get_or_init(|| std::array::from_fn(|n| Box::leak(Box::new(Held { strong: Cell::new(1 << 32), weak: Cell::new(1), value: n as u64 })) as *const Held<u64> as u64))
}

/// `GifMsg`, the two made here: 0 with a text (the search field changed), 1 (back to the front page).
#[repr(C)]
struct GifMsg { kind: u8, text: Text }

/// Discord copies what it needs of a message, so it is only lent.
unsafe fn send(closure: u64, window: u64, app: u64, kind: u8, text: &str) {
    let value = GifMsg { kind, text: Text { room: text.len(), at: text.as_ptr() as *mut u8, len: text.len() } };
    let held = Held { strong: Cell::new(1 << 32), weak: Cell::new(1), value };
    let message = [&held as *const Held<GifMsg> as u64, &MESSAGE as *const AnyTable as u64];
    unsafe { original!(3, HandleFn)(closure, &message, window, app) }
}

unsafe fn pick(n: usize, closure: u64, window: u64, app: u64) {
    let (id, _) = PROVIDERS[n];
    let was = crate::native::shown_value(PLUGIN, "provider");
    if was.as_ref().and_then(|v| v.as_str()) == Some(id) { return; }
    // At once, for the requests below; saving it sets the same.
    crate::gif_provider::set(Some(Provider::named(id)));
    FRONT_OF.set(FRONT_OF.get().map(|(tab, of, _)| (tab, of, None)));
    crate::native::change_own(PLUGIN, vec![("provider", id.into(), was)]);
    crate::log(&format!("GifProviderSwitcher: {id} picked in the GIF picker"));
    let (typed, shown) = LAST.with(|l| { let l = l.borrow(); (l.1.clone(), l.2) });
    unsafe {
        if typed.trim().is_empty() {
            if shown != FRONT { send(closure, window, app, 1, ""); }
        } else {
            // The same text again changes nothing in Discord, so it is emptied first (as Vencord does).
            send(closure, window, app, 0, "");
            send(closure, window, app, 0, &typed);
        }
    }
}

unsafe extern "C-unwind" fn handle(closure: u64, message: *const [u64; 2], window: u64, app: u64) {
    APP.store(app, Ordering::Relaxed);
    let [rc, table] = unsafe { *message };
    if table == &CLICK as *const AnyTable as u64 {
        let n = clicks().iter().position(|&c| c == rc);
        let open = OPEN.take();
        match n {
            Some(BUTTON) => { let last = LAST.with(|l| l.borrow().0); if open != Some(last) { OPEN.set(Some(last)); } }
            Some(n) => unsafe { pick(n, closure, window, app) },
            None => {}
        }
        return crate::window_refresh::soon(app);
    }
    // Typing, going back, opening something: the list closes.
    if rc != 0 && unsafe { *((rc + 16) as *const u8) } <= 5 && OPEN.take().is_some() { crate::window_refresh::soon(app); }
    unsafe { original!(3, HandleFn)(closure, message, window, app) }
}

const DARK: ui::Color = ui::Color(0.0, 0.0, 0.1, 1.0);
const RAISED: ui::Color = ui::Color(0.0, 0.0, 0.14, 1.0);
const LINE: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.1);
const LIGHT: ui::Color = ui::Color(0.0, 0.0, 0.9, 1.0);
const LIT: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.08);

fn name() -> &'static str { match chosen() { Some(Provider::Tenor) => "Tenor", Some(Provider::Giphy) => "Giphy", None => "Klipy" } }

unsafe fn button() -> u64 {
    unsafe {
        let px = |v: f32| panel::scaled(v);
        let mut node = panel::new();
        panel::style(&mut node).flex_row().center().keep_size().gap(px(4.0)).padding_sides(0.0, px(8.0)).radius(px(8.0)).pointing_hand()
            .background(themed("input-background-default", DARK)).border(1.0, themed("input-border-default", LINE))
            .text_color(themed("text-default", LIGHT)).text_size(px(14.0));
        let line = themed("input-border-hover", LINE);
        panel::hovered(&mut node, |s| { s.border(1.0, line); });
        node = panel::add_text(node, name());
        node = panel::icon(node, CHEVRON, 16.0);
        panel::on_click(&mut node, clicks()[BUTTON], &CLICK as *const AnyTable as u64);
        node
    }
}

unsafe fn list() -> u64 {
    unsafe {
        let px = |v: f32| panel::scaled(v);
        let mut list = panel::new();
        panel::style(&mut list).absolute().top(px(56.0)).right(px(16.0)).width(px(112.0)).flex_column().padding(px(4.0)).gap(px(2.0)).radius(px(8.0))
            .background(themed("background-surface-highest", RAISED)).border(1.0, themed("border-subtle", LINE))
            .text_color(themed("text-default", LIGHT)).text_size(px(14.0));
        for (n, (_, label)) in PROVIDERS.into_iter().enumerate() {
            let mut row = panel::new();
            let style = panel::style(&mut row);
            style.flex_row().center().height(px(32.0)).padding_sides(0.0, px(8.0)).radius(px(4.0)).pointing_hand();
            if label == name() { style.background(themed("background-mod-normal", LIT)).text_color(themed("text-strong", LIGHT)); }
            let lit = themed("background-mod-subtle", LIT);
            panel::hovered(&mut row, |s| { s.background(lit); });
            row = panel::add_text(row, label);
            panel::on_click(&mut row, clicks()[n], &CLICK as *const AnyTable as u64);
            list = panel::child(list, row);
        }
        list
    }
}

unsafe extern "C-unwind" fn draw(props: u64, env: u64) -> u64 {
    let original = unsafe { original!(0, DrawFn) };
    if !on() || !panel::ready() || !ui::enabled() { return unsafe { original(props, env) }; }
    let view = unsafe { *(props as *const [u64; 2]) };
    let (typed, shown) = (crate::menus::shared_string(props + TYPED).unwrap_or_default(), unsafe { *((props + SHOWN) as *const u8) });
    LAST.with(|l| *l.borrow_mut() = (view, typed, shown));
    DRAWING.set(true);
    let picker = unsafe { original(props, env) };
    DRAWING.set(false);
    if OPEN.get() == Some(view) { unsafe { panel::child(picker, list()) } } else { picker }
}

unsafe extern "C-unwind" fn field(field: u64, theme: u64) -> u64 {
    let theirs = unsafe { original!(1, FieldFn)(field, theme) };
    if !DRAWING.get() { return theirs; }
    unsafe {
        let mut room = panel::new();
        panel::style(&mut room).grow().can_shrink();
        let mut row = panel::new();
        panel::style(&mut row).flex_row().width_fraction(1.0).gap(panel::scaled(8.0));
        panel::child(panel::child(row, panel::child(room, theirs)), button())
    }
}

/// The provider's name for Klipy's, in Discord's own words.
unsafe extern "C-unwind" fn hint() -> Name {
    let theirs = unsafe { original!(2, HintFn)() };
    if chosen().is_none() { return theirs; }
    match crate::menus::shared_string(&theirs as *const Name as u64) {
        Some(text) if text.contains("Klipy") => static_string(crate::message_row::kept(&text.replace("Klipy", name()))),
        _ => theirs,
    }
}

unsafe extern "C-unwind" fn key(client: u64, format: u64) -> Key {
    let mut key = unsafe { original!(4, KeyFn)(client, format) };
    if let Some(provider) = chosen() { unsafe { add(&mut key.format, mark(provider)) } }
    key
}

unsafe fn add(text: &mut Text, more: &str) {
    let len = text.len + more.len();
    // An empty one has no memory yet.
    let at = unsafe { realloc(if text.room == 0 { std::ptr::null_mut() } else { text.at.cast() }, len) }.cast::<u8>();
    if at.is_null() { return; }
    unsafe { std::ptr::copy_nonoverlapping(more.as_ptr(), at.add(text.len), more.len()) };
    *text = Text { room: len, at, len };
}

unsafe extern "C-unwind" fn tab(tab: u64, app: u64) -> u64 {
    unsafe {
        fresh_front(tab);
        original!(5, TabFn)(tab, app)
    }
}

/// The tab takes its front page once, when it is made. With another provider since, it gets that
/// one's as soon as Discord has it; until then it is asked for and the old one stays.
unsafe fn fresh_front(tab: u64) {
    let now = chosen();
    let (was, since) = match FRONT_OF.get() { Some((of, was, since)) if of == tab => (was, since), _ => (now, None) };
    if was == now { return FRONT_OF.set(Some((tab, now, None))); }
    // The provider has 15 seconds to answer.
    if since.is_some_and(|s| s.elapsed().as_secs() > 16) { return; }
    let base = BASE.load(Ordering::Relaxed);
    unsafe {
        let at = |r: Range| (base + r.0) as usize;
        let format = *((tab + FORMAT) as *const u8) as u64;
        let page = std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64) -> [u64; 3]>(at(KEPT))(tab + CLIENT, format);
        if page[0] == u64::MAX {
            if since.is_none() {
                let mut handle = std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64) -> [u64; 32]>(at(ASK))(tab + CLIENT, format);
                if handle[0] != 0 {
                    let theirs = &raw mut handle[1];
                    std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u64)>(at(LET_RUN))(theirs);
                    if *theirs != 0 && (*(*theirs as *const AtomicU64)).fetch_sub(1, Ordering::AcqRel) == 1 {
                        std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u64)>(at(HANDLE_GONE))(theirs);
                    }
                }
            }
            FRONT_OF.set(Some((tab, was, since.or_else(|| Some(Instant::now())))));
            return look_again();
        }
        let new = std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const [u64; 3]) -> u64>(at(SHARE))(&page);
        let slot = (tab + PAGE) as *mut u64;
        let old = *slot;
        if old != 0 {
            *(old as *mut u64) -= 1;
            if *(old as *const u64) == 0 { std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u64)>(at(PAGE_GONE))(slot); }
        }
        *slot = new;
        FRONT_OF.set(Some((tab, now, None)));
    }
}

/// The picker draws again in a moment.
fn look_again() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if WAITING.swap(true, Ordering::Relaxed) { return; }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(150));
        WAITING.store(false, Ordering::Relaxed);
        crate::window_refresh::soon(APP.load(Ordering::Relaxed));
    });
}

/// Whether front pages are asked for with a provider's mark.
pub(crate) fn installed() -> bool { ORIGINAL[4].load(Ordering::Relaxed) != 0 }

/// After the account panel's and `gif_provider`'s hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in HOOKED.iter().chain(&CALLED).chain(&RELIED) {
        if crate::settings_menu::section_hash(m, *range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let hooks = [draw as *const (), field as *const (), hint as *const (), handle as *const (), key as *const (), tab as *const ()];
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    for (n, (range, to)) in HOOKED.iter().zip(hooks).enumerate() {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, to as usize)? };
        ORIGINAL[n].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" { fn malloc(size: usize) -> *mut c_void; fn free(at: *mut c_void); }

    #[test]
    fn a_mark_is_added_to_a_string() {
        unsafe {
            let at = malloc(8).cast::<u8>();
            std::ptr::copy_nonoverlapping(b"tinywebp".as_ptr(), at, 8);
            let mut text = Text { room: 8, at, len: 8 };
            add(&mut text, mark(Provider::Tenor));
            assert_eq!(std::slice::from_raw_parts(text.at, text.len), b"tinywebp+tenor");
            free(text.at.cast());
            let mut empty = Text { room: 0, at: std::ptr::dangling_mut(), len: 0 };
            add(&mut empty, "+giphy");
            assert_eq!((std::slice::from_raw_parts(empty.at, empty.len), empty.room), (&b"+giphy"[..], 6));
            free(empty.at.cast());
        }
    }

    #[test]
    fn the_message_types_are_as_written() {
        type TypeId = unsafe extern "C" fn(u64) -> [u64; 3];
        // Three words, so the answer is asked for through x8; the third stays as it was.
        let ask = |f: unsafe extern "C" fn()| unsafe { let a = std::mem::transmute::<unsafe extern "C" fn(), TypeId>(f)(0); [a[0], a[1]] };
        assert_eq!(ask(vinny_gif_msg_type), [0x6ae0_72c3_9713_315e, 0x756b_4a84_1597_fd17]);
        assert_ne!(ask(vinny_gif_click_type), ask(vinny_gif_msg_type));
        assert_eq!((size_of::<GifMsg>(), std::mem::offset_of!(GifMsg, text), size_of::<Key>()), (32, 8, 48));
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKED.iter().chain(&CALLED).chain(&RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, *range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKED { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
