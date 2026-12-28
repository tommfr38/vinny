//! BetterRoleContext: more in the menu of a role in a profile, and a menu on a role's header in the
//! member list (Vencord's BetterRoleContext; `vault/Research/BetterRoleContext.md`).
//!
//! Profiles: Discord gives a role's pill its own right click only with Developer Mode on. While the
//! plugin is on, each pill is told it is on ([`PILL`]), which changes no setting, and Discord's own
//! menu opens, with "Copy Role ID". [`COPY_ID`] tells which role the menu is of, [`OPEN_MENU`] gets
//! its items, and Vinny's are put around Discord's.
//!
//! Member list: a header has no click of its own. Behind its title ([`header_text`], called by
//! `role_colors.rs`, which hooks the header) goes a layer that takes no room, with a box over the
//! title in it; a right click on it opens a menu of Vinny's.
//!
//! "Edit Role" opens the page Discord's "Open in Server Settings" of a role mention opens
//! ([`SETTINGS`]), "View Role Members" Discord's own role popout ([`POPOUT`]), the one a role
//! mention's click opens. Both want the window's Workspace, which a menu in a profile doesn't
//! give (its clicks get the profile's own view): they run in an update of it, after the click.
//!
//! D15: no id, name or address is logged.

#![allow(unsafe_op_in_unsafe_fn, improper_ctypes_definitions)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use vinny::core::Effect;
use vinny::plugins::better_role_context::{icon_url, may_edit_roles};

use crate::menus::{icons, Act, Line, Place, Rich};
use crate::message_row::{self as row, Node, Range};
use crate::name_extras::{Picture, Table};
use crate::raw_data::{Json, Of};

/// `(x0, x1, &role, shape, x4, theme) -> node`: a role's pill in a profile. The role's byte at
/// [`DEVELOPER`] is Developer Mode.
const PILL: Range = (0x73cbc18, 0x73cc294, 0xbd7987b53a8259b9);
const DEVELOPER: u64 = 0x3b;
/// `(role id) -> item` (x8): "Copy Role ID", in the menu a right click on a pill opens.
const COPY_ID: Range = (0xe07014, 0xe07138, 0xc0eb3c99ddc14d43);
/// `(&mut Workspace, key, &Vec<item>, &mut Context, x, y)`: opens that menu.
const OPEN_MENU: Range = (0xe24670, 0xe247a4, 0x4bcacdfe38c4c187);
/// `(&mut Workspace, server, role, window, &mut Context)`: the role's page in the server's settings.
const SETTINGS: Range = (0x7021af4, 0x7021c54, 0x43b0a2aceadadd98);
/// `(&mut Workspace, channel, 1, role, &anchor, side, window, &mut Context, x, y)`: the popout with a
/// role's members, in the server of that channel.
const POPOUT: Range = (0x3c2dc54, 0x3c2e054, 0x18af46ef2bfa3f5e);
/// gpui: adds a listener to a box's list; whether the mouse is on a hitbox (`message_click.rs`).
pub(crate) const LISTEN: Range = (0xdc10738, 0xdc107b4, 0xd02d2da183d6b4ea);
pub(crate) const HOVERED: Range = (0xa9ede7c, 0xa9edf3c, 0x863983e2a81cd66e);
/// Relied on: who calls `COPY_ID` (the menu), the pill's right click, the popout's caller and the
/// click on a role mention, gpui turning listeners into the window's.
const RELIED: [Range; 4] = [
    (0xe572c0, 0xe57470, 0xba007ef6a5bb79b3),
    (0x743c518, 0x743c5dc, 0x426d5cd9dddbf4c6),
    (0x38f9580, 0x38fa890, 0x8f8022237518c562),
    (0xab33400, 0xab355cc, 0xac5a929573e25fc2),
];
const GUARDS: [Range; 7] = [PILL, COPY_ID, OPEN_MENU, SETTINGS, POPOUT, LISTEN, HOVERED];

/// gpui's `Interactivity::mouse_down_listeners`, and `MouseButton::Right` as this build stores it.
pub(crate) const MOUSE_DOWN: usize = 0x198;
pub(crate) const RIGHT: u8 = 3;
/// How far a header's box reaches from the title's left edge, in pixels at normal zoom.
const REACH: f32 = 200.0;
const HEIGHT: f32 = 20.0;
/// shortcut: one entry for each role that had a header; clear it if anyone ever sees this many.
const MOST_ROLES: usize = 4096;

static ON: AtomicBool = AtomicBool::new(false);
static FORMAT: Mutex<&str> = Mutex::new("png");
static SETTINGS_AT: AtomicU64 = AtomicU64::new(0);
static POPOUT_AT: AtomicU64 = AtomicU64::new(0);
static LISTEN_AT: AtomicU64 = AtomicU64::new(0);
static HOVERED_AT: AtomicU64 = AtomicU64::new(0);
/// Roles that had a header; a box's number is its place here.
static HEADERS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

thread_local! {
    /// The role whose menu Discord is making.
    static MENU_OF: Cell<Option<u64>> = const { Cell::new(None) };
    /// The role whose header is being made.
    static HEADER_OF: Cell<Option<u64>> = const { Cell::new(None) };
}

/// `better-role-context:<roleIconFileFormat>`
pub fn format(id: &str) -> Option<&'static str> {
    let format = id.strip_prefix("better-role-context:")?;
    ["png", "webp", "jpg"].into_iter().find(|f| *f == format)
}

pub fn set(format: Option<&'static str>) {
    if let Some(format) = format { *FORMAT.lock().unwrap_or_else(|e| e.into_inner()) = format; }
    if ON.swap(format.is_some(), Ordering::Relaxed) != format.is_some() { crate::platform_status::redraw(); }
}

fn on() -> bool { ON.load(Ordering::Relaxed) }

// ------------------------------------------------------------------ what a role's menu has

#[derive(Clone, Debug, Default)]
struct Facts { server: u64, channel: Option<u64>, colour: u32, icon: Option<String>, may_edit: bool }

fn facts(role: u64, me: Option<u64>) -> Option<Facts> {
    let server = crate::raw_data::read(&Of::ServerOfRole(role), me)?;
    let own = |key: &str| server.get(key).or_else(|| server.get("properties")?.get(key));
    let id: u64 = match own("id")? { Json::Text(t) | Json::Plain(t) => t.parse().ok()?, _ => return None };
    let (_, owner, roles) = crate::member_permissions::server(&server)?;
    let found = roles.iter().find(|r| r.id == role)?;
    let mine = me.and_then(|me| crate::member_permissions::member(id, me, Some(me))).map(|m| m.roles).unwrap_or_default();
    let channel = crate::member_count::first_channel(me.unwrap_or(0), id);
    Some(Facts { server: id, channel, colour: found.colour, icon: found.icon.clone(), may_edit: may_edit_roles(me == Some(owner), id, &roles, &mine) })
}

/// Read on a thread of Vinny's own: `None` if Discord's cache is busy for longer than a menu may wait.
fn ask(role: u64) -> Option<Facts> {
    let me = crate::gateway::screen_account();
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || { let _ = tx.send(facts(role, me)); });
    rx.recv_timeout(Duration::from_millis(100)).ok().flatten()
}

fn item(id: &'static str, label: &str, icon: Option<u16>, act: impl Fn(u64, u64) + 'static) -> Line {
    Line::Rich(Rich { id, label: label.into(), icon, act: Rc::new(act) as Act })
}

fn copy(text: String) { crate::native::effects(vec![Effect::Copy(text)]); }

/// Vencord's lines before and after Discord's "Copy Role ID". `at`: where the menu is.
fn lines(role: u64, f: &Facts, at: [f32; 2]) -> (Vec<Line>, Vec<Line>) {
    let (server, mut before, mut after) = (f.server, vec![], vec![]);
    if f.may_edit {
        before.push(item("vc-edit-role", "Edit Role", Some(icons::PENCIL), move |window, app| edit(server, role, window, app)));
    }
    if f.colour != 0 {
        let colour = format!("#{:06x}", f.colour & 0xff_ffff);
        before.push(item("vc-copy-role-color", "Copy Role Color", Some(icons::COPY), move |_, _| copy(colour.clone())));
    }
    if let Some(hash) = &f.icon {
        let url = icon_url(role, hash, *FORMAT.lock().unwrap_or_else(|e| e.into_inner()));
        after.push(item("vc-view-role-icon", "View Role Icon", Some(icons::IMAGE), move |window, app| {
            // SAFETY: a click, on Discord's UI thread, outside any draw.
            if !unsafe { crate::image_viewer::open(window, app, &url, &url, 128, Some(128)) } { crate::log("BetterRoleContext: Discord's media viewer didn't open"); }
        }));
    }
    if let Some(channel) = f.channel {
        after.push(item("vc-view-role-members", "View Role Members", Some(icons::INFO), move |window, app| members(channel, role, window, app, at)));
    }
    (before, after)
}

/// Runs `run` with the window's Workspace and its Context, once the menu that was clicked is gone:
/// what opens during the click goes with the menu.
fn after_the_click(window: u64, app: u64, mut run: impl FnMut(u64, *const [u64; 5]) + Send + 'static) {
    crate::send_wait::on_main_after(Duration::from_millis(100), Box::new(move || {
        if !on() { return; }
        // SAFETY: on the main queue, outside any update.
        if let Err(why) = unsafe { crate::question::with_root(window, app, &mut |workspace, cx| run(workspace, cx)) } {
            crate::log(&format!("BetterRoleContext: nothing opened: {why}"));
        }
    }));
}

fn edit(server: u64, role: u64, window: u64, app: u64) {
    type Open = unsafe extern "C-unwind" fn(u64, u64, u64, u64, *const [u64; 5]);
    after_the_click(window, app, move |workspace, cx| {
        // SAFETY: `SETTINGS` by its hash, with what the item of a role mention gives it.
        unsafe { std::mem::transmute::<usize, Open>(SETTINGS_AT.load(Ordering::Acquire) as usize)(workspace, server, role, window, cx) }
    });
}

fn members(channel: u64, role: u64, window: u64, app: u64, at: [f32; 2]) {
    type Open = unsafe extern "C-unwind" fn(u64, u64, u64, u64, *const [u32; 5], u64, u64, *const [u64; 5], f32, f32);
    after_the_click(window, app, move |workspace, cx| {
        // SAFETY: `POPOUT` by its hash, with what a role mention's click gives it.
        unsafe { std::mem::transmute::<usize, Open>(POPOUT_AT.load(Ordering::Acquire) as usize)(workspace, channel, 1, role, &[0; 5], 3, window, cx, at[0], at[1]) }
    });
}

// ------------------------------------------------------------------ profiles

extern "C" fn pill(_: u64, regs: *const [u64; 9]) {
    if !on() { return; }
    // SAFETY: the stub's copy of the registers; x2 is the role `PILL` is about to read, and the byte
    // only says whether to give the pill its right click.
    unsafe { (((*regs)[2] + DEVELOPER) as *mut u8).write(1) };
}

extern "C" fn copy_id(_: u64, regs: *const [u64; 9]) {
    // SAFETY: the stub's copy of the registers.
    MENU_OF.set(on().then(|| unsafe { (*regs)[0] }));
}

extern "C" fn menu_opens(_: u64, regs: *const [u64; 9]) {
    let Some(role) = MENU_OF.take() else { return };
    let _ = std::panic::catch_unwind(|| {
        let Some(f) = ask(role) else { return };
        let at = crate::overlay::mouse_at().map_or([0.0; 2], |(x, y)| [x, y]);
        let (before, after) = lines(role, &f, at);
        // SAFETY: the Vec of items `OPEN_MENU` is about to take, on Discord's UI thread.
        unsafe {
            let items = (*regs)[2];
            crate::menus::add(items, Place::At(0), &before);
            crate::menus::add(items, Place::At(usize::MAX), &after);
        }
    });
}

// ------------------------------------------------------------------ the member list

pub(crate) fn in_header(role: Option<u64>) { HEADER_OF.set(role.filter(|_| on())) }

/// The node of a header's title, while that header is made.
pub(crate) fn header_text(node: u64) -> u64 {
    let Some(role) = HEADER_OF.get() else { return node };
    if LISTEN_AT.load(Ordering::Relaxed) == 0 || !crate::panel::ready() || !crate::ui::enabled() { return node; }
    let number = {
        let mut all = HEADERS.lock().unwrap_or_else(|e| e.into_inner());
        match all.iter().position(|r| *r == role) {
            Some(n) => n,
            None if all.len() < MOST_ROLES => { all.push(role); all.len() - 1 }
            None => return node,
        }
    };
    // SAFETY: while Discord draws, on its UI thread; the node is one of its boxes.
    unsafe {
        let Some((zoom, _)) = row::scales() else { return node };
        let reach = REACH * zoom;
        let over = crate::name_extras::own(number as u64, reach, HEIGHT * zoom, &TABLE);
        if over == 0 { return node; }
        // Out of the layout: as a child in it, the box would lie under the title and move it.
        let mut layer = crate::panel::new();
        crate::panel::style(&mut layer).cover();
        Node(node).child(Node(crate::panel::child(layer, over))).0
    }
}

static TABLE: Table = Table::new(draw);

/// The box's gpui element: nothing to see, one listener.
unsafe extern "C-unwind" fn draw(picture: *const Picture, _window: u64, _app: u64) -> crate::settings_page::Element {
    let picture = *picture;
    let mut over = crate::ui::div();
    crate::ui::style(&mut over).size(picture.width, picture.height);
    let inner = crate::ui::interactivity(&mut over);
    let data = malloc(8) as *mut u64;
    if !data.is_null() && !inner.is_null() {
        data.write(picture.number());
        let listen: unsafe extern "C-unwind" fn(*mut u8, *mut u64, *const VTable) = std::mem::transmute(LISTEN_AT.load(Ordering::Acquire) as usize);
        listen(inner.add(MOUSE_DOWN), data, &DOWN);
    }
    crate::ui::finish(over)
}

/// `Box<dyn Fn>`'s table: drop, size, align, call_once, call_mut, call. The data is plain, from the
/// system's memory, which Discord frees with the listener.
#[repr(C)]
struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}
unsafe extern "C" fn nothing_to_drop(_: *mut u8) {}
static DOWN: VTable = VTable([nothing_to_drop as *const (), 8 as *const (), 8 as *const (), down as *const (), down as *const (), down as *const ()]);
unsafe extern "C" { fn malloc(n: usize) -> *mut std::ffi::c_void; }

unsafe extern "C-unwind" fn down(data: *const u64, event: u64, phase: u64, hitbox: u64, window: u64, app: u64) {
    if phase as u8 != 0 || !on() { return; }
    let hovered: unsafe extern "C-unwind" fn(u64, u64) -> bool = std::mem::transmute(HOVERED_AT.load(Ordering::Relaxed) as usize);
    let number = *data as usize;
    if !hovered(hitbox, window) { return; }
    let _ = std::panic::catch_unwind(|| {
        let Some(e) = crate::message_click::event(event).filter(|e| e.button == RIGHT) else { return };
        let Some(role) = HEADERS.lock().unwrap_or_else(|e| e.into_inner()).get(number).copied() else { return };
        let Some(f) = ask(role) else { return };
        let (mut all, after) = lines(role, &f, [e.x, e.y]);
        all.extend(after);
        all.push(item("vc-better-role-context-copy-role-id", "Copy Role ID", Some(icons::COPY), move |_, _| copy(role.to_string())));
        if !crate::menus::open_at(window, app, [e.x, e.y], "vinny-role-menu", &all) { crate::log("BetterRoleContext: the role's menu couldn't open"); }
    });
}

// ------------------------------------------------------------------ installing

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = GUARDS.into_iter().chain(RELIED).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    // The header's box: an element of Vinny's in one of Discord's.
    crate::name_extras::prepare(m, slide)?;
    for r in [PILL, COPY_ID, OPEN_MENU] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let at = |r: Range| m.text_base + slide + r.0;
    for (to, range) in [(&SETTINGS_AT, SETTINGS), (&POPOUT_AT, POPOUT), (&HOVERED_AT, HOVERED), (&LISTEN_AT, LISTEN)] {
        to.store(at(range), Ordering::Release);
    }
    // SAFETY: the hashes say these are the functions the arguments were read from; the callbacks
    // don't unwind.
    unsafe {
        for (range, told) in [(PILL, pill as extern "C" fn(u64, *const [u64; 9])), (COPY_ID, copy_id), (OPEN_MENU, menu_opens)] {
            std::mem::forget(vinny_hook::inline::probe(at(range) as usize, 0, told)?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_vencords_formats() {
        assert_eq!(format("better-role-context:webp"), Some("webp"));
        assert_eq!((format("better-role-context:gif"), format("better-role-context:"), format("x:png")), (None, None, None));
    }

    #[test]
    fn a_menu_has_what_the_role_has() {
        let ids = |lines: &[Line]| lines.iter().map(|l| match l { Line::Rich(r) => r.id, _ => "?" }).collect::<Vec<_>>();
        let (before, after) = lines(1, &Facts::default(), [0.0; 2]);
        assert!(before.is_empty() && after.is_empty(), "no channel to open the members with");
        let all = Facts { server: 2, channel: Some(3), colour: 0x12_34ab, icon: Some("hash".into()), may_edit: true };
        let (before, after) = lines(1, &all, [0.0; 2]);
        assert_eq!((ids(&before), ids(&after)), (vec!["vc-edit-role", "vc-copy-role-color"], vec!["vc-view-role-icon", "vc-view-role-members"]));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in GUARDS.into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        for r in [PILL, COPY_ID, OPEN_MENU] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
    }
}
