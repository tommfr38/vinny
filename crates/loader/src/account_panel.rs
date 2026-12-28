//! AccountPanelServerProfile on stable 2.0.102170. `vault/Research/AccountPanelServerProfile.md`.
//!
//! - The account panel's view takes its messages in [`UPDATE`] `(view, &msg, window, cx)`.
//!   Kind [`TOGGLE`] is the left click on the avatar and name, opening or closing the account
//!   popout (`view+0x3e0` not 0: open).
//! - The box of the avatar and name is made with the id [`BOX_ID`], set by [`SET_ID`]; a layer
//!   of Vinny's goes over it, and a right press there opens Vinny's menu. With "Prioritize
//!   Server Profile" the left click opens the server profile instead, and the menu's "View
//!   Account Profile" clicks for Discord's own popout.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::menus::{Colour, Line};
use crate::name_extras::{Picture, Table};
use crate::overlay;
use crate::press::{self, VTable};

type Range = (u64, u64, u64);

const UPDATE: Range = (0x72ae2d0, 0x72aed64, 0x3d8e189e841aa291);
/// `(cx) -> session`; `(workspace, app) -> Option<server>`; `(&session.client) -> the name's end`;
/// `(name, name, app, &Who)`, a profile popout.
const SESSION: Range = (0x7069110, 0x706919c, 0xfdfbb45cb9c32cd7);
const ROUTE_SERVER: Range = (0x6f96aa4, 0x6f96b48, 0x2f53baca41c4a223);
const NAME_END: Range = crate::who_reacted::NAME_END;
const PROFILE: Range = crate::who_reacted::PROFILE;
/// `(node, ptr, len) -> node`: gives a box its id; also builds the account box, which is relied on.
const SET_ID: Range = (0x72b8d2c, 0x72b8dc0, 0xc2295ebd24500148);
const BOX_ID: &str = "user-panel-account-trigger";
/// The part's number, apart from a role header's.
const NUMBER: u64 = 0x6163_636f_756e_7401;
/// Not called: draws the panel, and builds the account box.
const RELIED_ON: [Range; 2] = [(0x72abfec, 0x72aca3c, 0xe47be25104dace91), (0x72b0ecc, 0x72b24d0, 0x95ac83afacca7290)];

const TOGGLE: u32 = 24;
/// In the view.
const POPOUT: u64 = 0x3e0;
const PLUGIN: &str = "AccountPanelServerProfile";
const PRESSES: &str = PLUGIN;

/// The last right press the app got: its window's number and where, for the click "View
/// Account Profile" sends.
static LAST: Mutex<(isize, (f32, f32))> = Mutex::new((0, (0.0, 0.0)));

static ON: AtomicBool = AtomicBool::new(false);
static FIRST: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static SET_ID_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// The panel's view, and the app and window it was last told something in.
static VIEW: AtomicU64 = AtomicU64::new(0);
static APP: AtomicU64 = AtomicU64::new(0);
static WINDOW: AtomicU64 = AtomicU64::new(0);
/// Set by "View Account Profile": the click it sends is Discord's.
static PASS: Mutex<Option<Instant>> = Mutex::new(None);

pub fn set(on: bool, prioritize: bool) {
    ON.store(on, Ordering::Relaxed);
    FIRST.store(prioritize, Ordering::Relaxed);
    // Monitors are the main thread's. The plugin starts before the hook is in: no view, nothing taken.
    crate::send_wait::on_main(Box::new(|| {
        if ON.load(Ordering::Relaxed) { overlay::take_presses(PRESSES, noted); } else { overlay::stop_input(PRESSES); }
    }));
}

unsafe fn at<F: Copy>(range: Range) -> F {
    let address = (BASE.load(Ordering::Relaxed) + range.0) as *const ();
    unsafe { std::mem::transmute_copy(&address) }
}

#[derive(Clone, Copy)]
struct Target { session: [u64; 2], app: u64, server: u64, user: u64 }

/// gpui's `Option<u64>` as two registers.
#[repr(C)]
struct Maybe { some: u64, value: u64 }

/// Your profile in the server on screen in the panel's window; `None` with no server there.
fn target() -> Option<(u64, Target)> {
    let app = APP.load(Ordering::Relaxed);
    let last = WINDOW.load(Ordering::Relaxed);
    let windows = std::iter::once(last).chain(crate::question::windows().into_iter().filter(|w| w.1 == app).map(|w| w.0));
    let (window, cx) = windows.filter(|&w| w != 0).find_map(|w| {
        let cx = crate::question::root_context(w, app)?;
        (cx[3..] == crate::pin_dms::WORKSPACE).then_some((w, cx))
    })?;
    let user = crate::gateway::screen_account()?;
    unsafe {
        let (workspace, _) = crate::question::entity(app, cx[1])?;
        let server = at::<unsafe extern "C-unwind" fn(u64, u64) -> Maybe>(ROUTE_SERVER)(workspace, app);
        if server.some & 1 == 0 { return None; }
        let session = at::<unsafe extern "C-unwind" fn(*const u64) -> u64>(SESSION)(cx.as_ptr());
        let first = crate::overlay::word(session + crate::who_reacted::SESSION_ACCOUNT)?;
        let end = at::<unsafe extern "C-unwind" fn(u64) -> u64>(NAME_END)(session + crate::who_reacted::SESSION_CLIENT);
        Some((window, Target { session: [first, end], app, server: server.value, user }))
    }
}

/// Right after what is running now: a popout isn't opened from inside an update.
fn open_profile(t: Target) {
    crate::send_wait::on_main(Box::new(move || {
        #[repr(C)]
        struct Who { in_server: u64, server: u64, user: u64, at: [u32; 6] }
        let who = Who { in_server: 1, server: t.server, user: t.user, at: [0; 6] };
        let open = unsafe { at::<unsafe extern "C-unwind" fn(u64, u64, u64, *const Who) -> u32>(PROFILE)(t.session[0], t.session[1], t.app, &who) };
        if open & 1 == 0 { crate::log("AccountPanelServerProfile: Discord has no window for that profile"); }
    }));
}

/// The menu's first item: Vencord's words.
fn first_item(prioritize: bool) -> &'static str { if prioritize { "View Account Profile" } else { "View Server Profile" } }

/// Notes a right press; every press stays Discord's.
fn noted(number: isize, point: (f32, f32), right: bool) -> bool {
    if right { *overlay::lock(&LAST) = (number, point); }
    false
}

static TABLE: Table = Table::new(draw);
static DOWN: VTable = VTable::new(down);

unsafe extern "C-unwind" fn draw(picture: *const Picture, _window: u64, _app: u64) -> crate::settings_page::Element {
    unsafe { press::element(picture, &DOWN) }
}

unsafe extern "C-unwind" fn down(_data: *const u64, event: u64, phase: u64, hitbox: u64, window: u64, app: u64) {
    if !ON.load(Ordering::Relaxed) { return; }
    let Some(at) = (unsafe { press::right(event, phase, hitbox, window) }) else { return };
    let _ = std::panic::catch_unwind(|| menu(window, app, at));
}

/// Vinny's menu; none with no server on screen.
fn menu(window: u64, app: u64, at: [f32; 2]) {
    let Some((_, t)) = target() else { return };
    let prioritize = FIRST.load(Ordering::Relaxed);
    let view_it: Rc<dyn Fn(u64, u64)> = if prioritize {
        // Once the menu is gone from the screen, or it would get the click.
        Rc::new(move |_, _| crate::send_wait::on_main_after(Duration::from_millis(150), Box::new(move || {
            let (number, point) = *overlay::lock(&LAST);
            *overlay::lock(&PASS) = Some(Instant::now());
            overlay::post_click(number, point);
        })))
    } else {
        Rc::new(move |_, _| open_profile(t))
    };
    let lines = [
        Line::Item(first_item(prioritize).to_string(), Colour::Normal, view_it),
        Line::Check("Prioritize Server Profile".to_string(), prioritize, Rc::new(|_, _| { crate::native::toggle_named_setting(PLUGIN, "prioritizeServerProfile"); })),
    ];
    if !unsafe { crate::menus::open_at(window, app, at, "vinny-account-panel", &lines) } {
        crate::log("AccountPanelServerProfile: the menu couldn't open");
    }
}

type SetId = unsafe extern "C-unwind" fn(u64, *const u8, usize) -> u64;

unsafe extern "C-unwind" fn set_id(node: u64, id: *const u8, len: usize) -> u64 {
    let original: SetId = unsafe { std::mem::transmute(SET_ID_ORIGINAL.load(Ordering::Relaxed)) };
    let node = unsafe { original(node, id, len) };
    let ours = ON.load(Ordering::Relaxed) && len == BOX_ID.len() && unsafe { std::slice::from_raw_parts(id, len) } == BOX_ID.as_bytes();
    if ours { unsafe { press::over(node, NUMBER, &TABLE) } } else { node }
}

/// Whether a left click opens the server profile and not Discord's popout.
fn ours(kind: u32, open: bool, on: bool, prioritize: bool, passing: bool) -> bool { kind == TOGGLE && !open && on && prioritize && !passing }

type Update = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64;

unsafe extern "C-unwind" fn update(view: u64, message: u64, window: u64, cx: u64) -> u64 {
    let original: Update = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    let taken = std::panic::catch_unwind(|| {
        VIEW.store(view, Ordering::Relaxed);
        APP.store(unsafe { *(cx as *const u64) }, Ordering::Relaxed);
        if window != 0 { WINDOW.store(window, Ordering::Relaxed); }
        let kind = unsafe { *(message as *const u32) };
        if kind != TOGGLE { return false; }
        let passing = overlay::lock(&PASS).take().is_some_and(|t| t.elapsed() < Duration::from_secs(1));
        let open = unsafe { *((view + POPOUT) as *const u32) } != 0;
        if !ours(kind, open, ON.load(Ordering::Relaxed), FIRST.load(Ordering::Relaxed), passing) { return false; }
        target().map(|(_, t)| open_profile(t)).is_some()
    });
    if taken.unwrap_or(false) { return 0; }
    unsafe { original(view, message, window, cx) }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    let all = [UPDATE, SET_ID, SESSION, ROUTE_SERVER, NAME_END, PROFILE].into_iter().chain(RELIED_ON);
    if let Some(range) = all.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    for r in [UPDATE, SET_ID] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    Ok(())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    press::prepare(m, slide)?;
    for (range, replacement, original) in [(UPDATE, update as *const () as usize, &ORIGINAL), (SET_ID, set_id as *const () as usize, &SET_ID_ORIGINAL)] {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_left_click_is_ours_only_when_prioritizing() {
        assert!(ours(TOGGLE, false, true, true, false));
        for (kind, open, on, first, passing) in [(25, false, true, true, false), (TOGGLE, true, true, true, false),
            (TOGGLE, false, false, true, false), (TOGGLE, false, true, false, false), (TOGGLE, false, true, true, true)] {
            assert!(!ours(kind, open, on, first, passing), "{kind} {open} {on} {first} {passing}");
        }
        assert_eq!((first_item(false), first_item(true)), ("View Server Profile", "View Account Profile"));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
