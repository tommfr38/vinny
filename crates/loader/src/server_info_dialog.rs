//! ServerInfo's window (Vencord's `GuildInfoModal.tsx` and `UserRow.tsx`): a server's facts, and
//! the friends, blocked and ignored people in it. What it shows comes from `server_info.rs`.
//!
//! Stable 2.0.102170; `vault/Research/Server Plugins - Server Info.md`. Drawn over the window by
//! the root's draw (`question.rs`). D15: nothing shown is ever logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vinny::plugins::view_icons::Picture;

use crate::composer::themed;
use crate::overlay::{self, from_queue, lock, stop_input, word, Input, Key};
use crate::question::{fade_at, outline, PADDING, surface, RISE, scrim, ink};
use crate::review_dialog::{session_of, FOCUSED, IN_WINDOW};
use crate::server_info::{self as facts, Info, Person, Status};
use crate::translation_row::string;
use crate::ui::{self, Color};
use crate::who_reacted::{NAME_END, PROFILE};

/// What the window calls, for `server_info::install` to check.
pub(crate) const RANGES: [(u64, u64, u64); 4] = [IN_WINDOW, NAME_END, PROFILE, crate::translation_row::STRING];

fn say(line: &str) { crate::log(&format!("server info: {line}")); }

const TABS: [&str; 4] = ["Server Info", "Friends", "Blocked Users", "Ignored Users"];

struct Dialog {
    window: u64, app: u64, ns_window: isize,
    serial: u64,
    server: u64,
    account: u64,
    session: Option<[u64; 2]>,
    info: Arc<Info>,
    owner: Option<Arc<Person>>,
    tab: usize,
    /// How far the people are scrolled, and how tall their list was last drawn.
    scroll: f32, view: f32,
    /// Goes up when the list shown is another: it starts at the top, and older presses are dropped.
    version: u8,
    /// Friends, blocked, ignored: once their tab was opened.
    people: [Option<Arc<Vec<Person>>>; 3],
    /// How many Discord doesn't know as members: the owner, then of each list. None: not read yet.
    missing: [Option<usize>; 4],
    /// A profile, menu or picture was opened from here: what had the keyboard then.
    visiting: Option<u64>,
    since: Instant, going: Option<Instant>,
}
static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);
const NAME: &str = "server info";

fn with_open<R>(serial: u64, then: impl FnOnce(&mut Dialog) -> R) -> Option<R> {
    lock(&DIALOG).as_mut().filter(|d| d.serial == serial && d.going.is_none()).map(then)
}

/// Opens it, once `window` is idle and Discord's cache was read. From any press or menu.
pub(crate) fn open(server: u64, window: u64, app: u64) {
    from_queue(window, app, 0, Box::new(move || unsafe {
        let session = session_of(window, app);
        let Some(account) = session.and_then(|s| s.0).or_else(crate::gateway::screen_account) else { return say("not opened: the account on screen isn't known") };
        std::thread::spawn(move || {
            let read = catch_unwind(|| facts::read(server, account)).ok().flatten();
            let Some(info) = read else { return say("not opened: the server isn't in Discord's cache as Vinny knows it") };
            from_queue(window, app, 0, Box::new(move || begin(server, account, session.map(|s| s.1), info, window, app)));
        });
    }));
}

unsafe fn begin(server: u64, account: u64, session: Option<[u64; 2]>, info: Info, window: u64, app: u64) {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    if !facts::on() || !crate::question::knows(window, app) { return say("not opened: switched off, or a window Vinny can't draw over"); }
    let ns_window = overlay::key_window_number();
    if ns_window == 0 { return say("not opened: no Discord window has the keyboard"); }
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    let old = lock(&DIALOG).replace(Dialog {
        window, app, ns_window, serial, server, account, session, info: Arc::new(info), owner: None, tab: 0, scroll: 0.0, view: 0.0, version: serial as u8,
        people: [None, None, None], missing: [None; 4], visiting: None, since: Instant::now(), going: None,
    });
    let old = old.map(|d| (d.window, d.app)).filter(|d| d.0 != window);
    overlay::take_input(NAME, true, taken);
    if let Some((window, app)) = old && crate::window_refresh::is_idle(app, window) { crate::question::redraw(window, app); }
    load_owner(serial, true);
    crate::question::redraw(window, app);
    say("opened");
}

unsafe fn close(window: u64, app: u64) {
    let closed = lock(&DIALOG).as_mut().filter(|d| d.window == window && d.going.is_none()).map(|d| d.going = Some(Instant::now()));
    if closed.is_some() { stop_input(NAME); crate::question::redraw(window, app); }
}

pub(crate) fn switched_off() {
    let open = lock(&DIALOG).as_ref().map(|d| (d.window, d.app));
    if let Some((window, app)) = open { from_queue(window, app, 0, Box::new(move || unsafe { close(window, app) })); }
}

fn redraw_open(serial: u64) { if let Some((window, app)) = with_open(serial, |d| (d.window, d.app)) { overlay::redraw_soon(window, app); } }

/// How long to wait before each new look for those missing: an answer's event may not be seen, or
/// come before Discord has stored it, and a user's answer has none.
const LOOKS: [u64; 4] = [1, 2, 4, 8];

/// Notes that `missing` of list `of` (0: the owner) aren't known as members. At the first reading,
/// looks for them again for a while.
fn note(serial: u64, of: usize, missing: usize) {
    let list = if of == 0 { "owner" } else { TABS[of] };
    match with_open(serial, |d| d.missing[of].replace(missing)) {
        Some(None) if missing > 0 => say(&format!("asked for {missing} members ({list})")),
        Some(Some(before)) if before != missing => return say(&format!("still missing {missing} members ({list})")),
        _ => return,
    }
    std::thread::spawn(move || {
        for seconds in LOOKS {
            std::thread::sleep(Duration::from_secs(seconds));
            match with_open(serial, |d| d.missing[of]) { Some(Some(1..)) => load(serial, of, true), _ => return }
        }
        std::thread::sleep(Duration::from_secs(1));
        if let Some(Some(n @ 1..)) = with_open(serial, |d| d.missing[of]) { say(&format!("no longer waiting, still missing {n} members ({list})")); }
    });
}

/// Reads the owner (0) or a list again, and with `ask` has Discord get those missing.
fn load(serial: u64, of: usize, ask: bool) { if of == 0 { load_owner(serial, ask) } else { load_people(serial, of - 1, ask) } }

/// Has Discord get `missing`, and the user `owner`, on its UI thread as its own views do.
fn get(serial: u64, missing: Vec<u64>, owner: Option<u64>) {
    if missing.is_empty() && owner.is_none() { return; }
    let Some((window, app, server, account)) = with_open(serial, |d| (d.window, d.app, d.server, d.account)) else { return };
    from_queue(window, app, 0, Box::new(move || unsafe {
        facts::need(0, account, server, &missing);
        if let Some(owner) = owner { facts::fetch(account, owner); }
    }));
}

/// As Vencord, shows the owner's user even if they aren't known as a member; that only adds their
/// nickname and picture in the server.
fn load_owner(serial: u64, ask: bool) {
    let Some((server, account, Some(owner))) = with_open(serial, |d| (d.server, d.account, d.info.owner)) else { return };
    std::thread::spawn(move || {
        let Some((found, member)) = catch_unwind(|| facts::user(server, account, owner)).ok().flatten() else { return say("the owner can't be read") };
        let known = found.is_some();
        if let Some(p) = found {
            let was = with_open(serial, |d| {
                let was = (d.owner.is_some(), d.missing[0].is_some());
                if d.owner.as_deref() != Some(&p) { d.owner = Some(Arc::new(p)); }
                was
            });
            if let Some((false, asked)) = was { say(&format!("owner found {}", found_by(member, asked))); }
            redraw_open(serial);
        }
        if ask && !known { say("the owner isn't among Discord's users: fetching them"); }
        if ask { get(serial, if member { vec![] } else { vec![owner] }, (!known).then_some(owner)); }
        note(serial, 0, usize::from(!known || !member));
    });
}

fn found_by(member: bool, asked: bool) -> &'static str {
    match (member, asked) {
        (true, false) => "as a member",
        (false, false) => "among Discord's users",
        (true, true) => "as a member, once asked for",
        (false, true) => "among Discord's users, once asked for",
    }
}

/// Reads the people of list `n` (0: friends).
fn load_people(serial: u64, n: usize, ask: bool) {
    let Some((server, account)) = with_open(serial, |d| (d.server, d.account)) else { return };
    std::thread::spawn(move || {
        let ids = &crate::friends::people(account)[n];
        let Some((found, missing)) = catch_unwind(|| facts::members(server, account, ids)).ok().flatten() else { return say("Discord's cache can't be read") };
        with_open(serial, |d| {
            if d.people[n].as_deref() != Some(&found) { d.people[n] = Some(Arc::new(found)); if d.tab == n + 1 { d.version = d.version.wrapping_add(4); } }
        });
        redraw_open(serial);
        let count = missing.len();
        if ask { get(serial, missing, None); }
        note(serial, n + 1, count);
    });
}

/// The gateway sent members: Discord has them in its cache a little later. Doesn't ask again, or an
/// answer without them would go round in circles.
pub(crate) fn members_came() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if lock(&DIALOG).is_none() || WAITING.swap(true, Ordering::Relaxed) { return; }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(500));
        WAITING.store(false, Ordering::Relaxed);
        let Some((serial, missing)) = lock(&DIALOG).as_ref().map(|d| (d.serial, d.missing)) else { return };
        for (of, n) in missing.into_iter().enumerate() { if let Some(1..) = n { load(serial, of, false); } }
    });
}

// ------------------------------------------------------------------ presses and keys

/// Presses: a tag none of Vinny's other actions has, which, the list's version, and which row.
const TAG: u64 = 0x5356_494e_0000_0000;
const CLOSE: u64 = 1;
const CARD: u64 = 2;
const ICON: u64 = 3;
const BANNER: u64 = 4;
const OWNER_FACE: u64 = 5;
const OWNER: u64 = 6;
const TAB: u64 = 7;
const PERSON: u64 = 8;

const fn action(what: u64) -> u64 { TAG | what << 24 }
fn on_row(what: u64, version: u8, n: usize) -> u64 { if n > 0xffff { action(CARD) } else { action(what) | (version as u64) << 16 | n as u64 } }
fn parts(action: u64) -> (u64, u8, usize) { (action >> 24 & 0xff, (action >> 16) as u8, (action & 0xffff) as usize) }
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// A press on one of its boxes, with gpui's event, window and app.
pub fn clicked(action: u64, event: u64, window: u64, app: u64) {
    let done = catch_unwind(AssertUnwindSafe(|| unsafe { pressed(action, event, window, app) }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

unsafe fn pressed(action: u64, event: u64, window: u64, app: u64) {
    let (what, version, n) = parts(action);
    let right = match overlay::pressed_with() { overlay::Button::Right => true, overlay::Button::Other => return, _ => false };
    let mut dialog = lock(&DIALOG);
    let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app && d.going.is_none()) else { return };
    d.visiting = None;
    let (server, serial, session, info) = (d.server, d.serial, d.session, d.info.clone());
    let owner = d.owner.clone();
    let person = (what == PERSON && version == d.version && d.tab > 0).then(|| d.people[d.tab - 1].as_ref()?.get(n).map(|p| p.id)).flatten();
    let changed = what == TAB && !right && n < TABS.len() && d.tab != n;
    if changed { d.tab = n; d.scroll = 0.0; d.version = d.version.wrapping_add(1); }
    let load = changed && n > 0 && d.people[n - 1].is_none();
    drop(dialog);
    let now = word(window + FOCUSED).unwrap_or(0);
    let picture = |p: Option<&Picture>| {
        let Some(p) = p else { return };
        // Vencord's sizes: 512 for faces and icons, 1024 for the banner.
        let (width, height) = p.size();
        let (url, original) = p.urls("webp", if width == 1024 { "1024" } else { "512" });
        if crate::image_viewer::open(window, app, &url, &original, width, height) { with_open(serial, |d| d.visiting = Some(now)); } else { say("Discord's media viewer didn't open"); }
    };
    match (what, right) {
        (CLOSE, false) => close(window, app),
        (ICON, false) => picture(info.icon.as_ref()),
        (BANNER, false) => picture(info.banner.as_ref()),
        (OWNER_FACE, false) => picture(owner.as_ref().and_then(|o| o.in_server.as_ref().or(o.avatar.as_ref()))),
        (TAB, false) if changed => {
            if load { load_people(serial, n - 1, true); }
            crate::question::redraw(window, app);
        }
        (OWNER | PERSON, _) => {
            let Some(user) = (if what == OWNER { info.owner } else { person }) else { return };
            let opened = if right {
                crate::menus::open_user(user, server, event, window, app)
            } else { session.is_some_and(|name| crate::who_reacted::open_profile(name, app, Some(server), user)) };
            if opened { with_open(serial, |d| d.visiting = Some(now)); } else { say("Discord can't show that profile or menu here"); }
        }
        _ => {}
    }
}

/// A key press in the Discord window `window`. True: it was this window's.
fn taken(window: isize, input: Input) -> bool {
    let mut dialog = lock(&DIALOG);
    let Some(d) = dialog.as_mut().filter(|d| d.going.is_none() && d.ns_window == window) else { return false };
    let (window, app) = (d.window, d.app);
    if crate::question::is_open_in(window) { return false; }
    // Something opened from here has the keyboard.
    if d.visiting.is_some_and(|was| word(window + FOCUSED).is_some_and(|now| now as u32 != 0 && now != was)) { return false; }
    let page = d.view - ROW;
    let by = match input {
        Input::Wheel(by) => by,
        Input::Key { key: Key::Up, .. } => -ROW,
        Input::Key { key: Key::Down, .. } => ROW,
        Input::Key { key: Key::PageUp, .. } => -page,
        Input::Key { key: Key::PageDown | Key::Space, .. } => page,
        _ => 0.0,
    };
    let to = scrolled(d.scroll + by, d.tab.checked_sub(1).and_then(|n| d.people[n].as_ref()).map_or(0, |p| p.len()), d.view);
    let moved = d.tab > 0 && std::mem::replace(&mut d.scroll, to) != to;
    // The first tab is scrolled by gpui.
    let ours = d.tab > 0;
    drop(dialog);
    if moved { overlay::redraw_soon(window, app); }
    let Input::Key { key, repeat } = input else { return ours };
    if key == Key::Escape && !repeat { from_queue(window, app, 0, Box::new(move || unsafe { close(window, app) })); }
    true
}

// ------------------------------------------------------------------ drawing

/// Vencord's "lg" modal.
const WIDTH: f32 = 800.0;
const INSIDE: f32 = WIDTH - 2.0 - 2.0 * PADDING;
const MARGIN: f32 = 40.0;
/// A person's row, its margins counted in. Vinny scrolls these itself and draws only those in view.
const ROW: f32 = 52.0;
/// What the card has around the people: margins, padding and border, the header, the tabs, the list's padding.
const AROUND: f32 = 2.0 * MARGIN + 2.0 * PADDING + 2.0 + 64.0 + 39.0 + 32.0;
const BANNER_HEIGHT: f32 = 334.0;
const MUTED: Color = Color(0.0, 0.0, 0.6, 1.0);
const LINKED: Color = Color(0.58, 1.0, 0.7, 1.0);
const HOVER: Color = Color(0.0, 0.0, 1.0, 0.06);

/// `to`, as far as `count` rows can be scrolled in a list `view` tall.
fn scrolled(to: f32, count: usize, view: f32) -> f32 { to.min(count as f32 * ROW - view).max(0.0) }
/// Which of `count` rows are to be seen.
fn in_view(scroll: f32, view: f32, count: usize) -> std::ops::Range<usize> {
    let to = (((scroll + view) / ROW).ceil() as usize).min(count);
    ((scroll / ROW) as usize).min(to)..to
}

pub fn draws_in(window: u64) -> bool { lock(&DIALOG).as_ref().is_some_and(|d| d.window == window) }

fn muted() -> Color { themed("text-muted", MUTED) }

unsafe fn text(parent: &mut ui::Div, words: &str, set: impl FnOnce(&ui::Style)) {
    let mut line = ui::div();
    set(&ui::style(&mut line));
    ui::add_string(&mut line, string(words));
    ui::add_div(parent, line);
}

/// A time as the Mac writes it: short date, short time.
fn when(ms: u64) -> String {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    let text: Option<Retained<NSString>> = unsafe {
        let at: Option<Retained<AnyObject>> = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: ms as f64 / 1000.0];
        at.and_then(|at| msg_send![class!(NSDateFormatter), localizedStringFromDate: &*at, dateStyle: 1usize, timeStyle: 1usize])
    };
    text.map_or(String::new(), |t| t.to_string())
}

fn tab_label(tab: usize, count: Option<usize>) -> String { count.map_or(TABS[tab].into(), |n| format!("{} ({n})", TABS[tab])) }

/// Draws it over `screen`; true while it is still moving.
///
/// # Safety
/// Inside Discord's draw of `window`.
pub unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) -> bool {
    const LISTS: [&str; 4] = ["vinny-server-info-0", "vinny-server-info-1", "vinny-server-info-2", "vinny-server-info-3"];
    let mut dialog = lock(&DIALOG);
    let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app) else { return false };
    let ms = |since: Instant| since.elapsed().as_secs_f32() * 1000.0;
    let (seen, still) = d.going.map_or_else(|| fade_at(ms(d.since), false), |g| fade_at(ms(g), true));
    if d.going.is_some() && still { *dialog = None; return false; }

    if d.tab > 0 {
        let count = d.people[d.tab - 1].as_ref().map_or(0, |l| l.len());
        d.view = (overlay::window_size(d.ns_window).map_or(600.0, |s| s.1) - AROUND).max(ROW).min(count as f32 * ROW);
        d.scroll = scrolled(d.scroll, count, d.view);
    }
    let d = &*d;
    let mut shade = overlay::pressable(action(CLOSE));
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim()).opacity(seen).padding_top(MARGIN + (1.0 - seen) * 2.0 * RISE).padding_bottom(MARGIN);
    let mut card = overlay::pressable(action(CARD));
    ui::style(&mut card).flex_column().width(WIDTH).padding(PADDING).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());
    if ui::can_scroll() { ui::style(&mut card).max_height_fraction(1.0); }

    let mut body = ui::div();
    ui::style(&mut body).block().width(INSIDE);
    if d.tab == 0 && let Some(p) = &d.info.banner { ui::add_div(&mut body, banner(p, app)); }
    ui::add_div(&mut body, header(&d.info, d.tab > 0, app));
    ui::add_div(&mut body, tabs(d));
    let mut content = ui::div();
    ui::style(&mut content).block().width(INSIDE).padding(16.0);
    if d.tab == 0 { grid(&mut content, d, app); } else if let Some(all) = &d.people[d.tab - 1] { ui::add_div(&mut content, people(d, all, app)); }
    ui::add_div(&mut body, content);
    ui::add_div(&mut card, if ui::can_scroll() { ui::scrolling(LISTS[d.version as usize % 4], body, 48.0) } else { body });
    ui::add_div(&mut shade, card);
    ui::add_div(screen, shade);
    !still
}

unsafe fn banner(p: &Picture, app: u64) -> ui::Div {
    let mut b = overlay::pressable(action(BANNER));
    ui::style(&mut b).size(INSIDE, BANNER_HEIGHT).keep_size().radius(8.0).cut_off().cut_off_sides();
    // Discord's banners are 16:9: as wide as the box, and cut at the top and bottom.
    let tall = INSIDE * 9.0 / 16.0;
    ui::add_picture_at(&mut b, string(&p.urls("webp", "1024").0), (INSIDE, tall), (0.0, (BANNER_HEIGHT - tall) / 2.0), 0.0, app);
    b
}

unsafe fn header(i: &Info, short: bool, app: u64) -> ui::Div {
    const ICON_SIZE: f32 = 48.0;
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().gap(8.0).padding(8.0).width(INSIDE);
    let mut icon = overlay::pressable(action(if i.icon.is_some() { ICON } else { CARD }));
    ui::style(&mut icon).size(ICON_SIZE, ICON_SIZE).keep_size().radius(12.0).flex_row().center().justify_center();
    match &i.icon {
        Some(p) => ui::add_picture(&mut icon, string(&p.urls("webp", "512").0), ICON_SIZE, 0.0, 12.0, app),
        None => { ui::style(&mut icon).background(themed("background-surface-higher", HOVER)); text(&mut icon, &facts::acronym(&i.name), |s| { s.text_size(16.0).one_line(); }); }
    }
    ui::add_div(&mut row, icon);
    let mut words = ui::div();
    ui::style(&mut words).flex_column().gap(3.0).width(INSIDE - ICON_SIZE - 24.0);
    text(&mut words, &i.name, |s| { s.bold().text_size(20.0).line_height(24.0).one_line(); });
    if let Some(about) = &i.description { text(&mut words, about, |s| { s.text_size(16.0).line_height(20.0); if short { s.one_line(); } }); }
    ui::add_div(&mut row, words);
    row
}

unsafe fn tabs(d: &Dialog) -> ui::Div {
    let mut bar = ui::div();
    ui::style(&mut bar).flex_row().gap(40.0).padding_sides(0.0, 12.0).width(INSIDE);
    let line = themed("interactive-active", ink());
    for tab in 0..TABS.len() {
        let count = tab.checked_sub(1).and_then(|n| d.people[n].as_ref()).map(|p| p.len());
        let mut b = overlay::pressable(action(TAB) | tab as u64);
        ui::style(&mut b).flex_column().gap(8.0).padding_top(8.0).text_size(16.0).medium().line_height(20.0).text_color(if d.tab == tab { line } else { muted() });
        if let Some(over) = ui::hover_style(&mut b) { over.text_color(line); }
        ui::add_string(&mut b, string(&tab_label(tab, count)));
        let mut under = ui::div();
        ui::style(&mut under).height(2.0);
        if d.tab == tab { ui::style(&mut under).background(line); }
        ui::add_div(&mut b, under);
        ui::add_div(&mut bar, b);
    }
    let mut all = ui::div();
    ui::style(&mut all).flex_column().width(INSIDE).keep_size();
    ui::add_div(&mut all, bar);
    let mut under = ui::div();
    ui::style(&mut under).size(INSIDE, 1.0).background(themed("border-subtle", outline()));
    ui::add_div(&mut all, under);
    all
}

/// Three equal columns, 16 apart, in rows.
unsafe fn grid(content: &mut ui::Div, d: &Dialog, app: u64) {
    const COLUMN: f32 = (INSIDE - 4.0 * 16.0) / 3.0;
    let i = &d.info;
    let facts = [
        ("Server Owner", String::new()),
        ("Created At", when(i.created)),
        ("Joined At", i.joined.map_or("-".into(), when)),
        ("Vanity Link", i.vanity.as_ref().map_or("-".into(), |v| format!("discord.gg/{v}"))),
        ("Preferred Locale", i.locale.clone()),
        ("Verification Level", i.verification.into()),
        ("Server Boosts", i.boosts.clone()),
        ("Channels", i.channels.clone()),
        ("Roles", i.roles.clone()),
    ];
    for three in facts.chunks(3) {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().gap(16.0).padding_bottom(16.0);
        for (title, said) in three {
            let mut cell = ui::div();
            ui::style(&mut cell).flex_column().gap(8.0).width_kept(COLUMN);
            text(&mut cell, title, |s| { s.bold().text_size(16.0).line_height(20.0); });
            match (*title, &d.owner) {
                ("Server Owner", Some(p)) => ui::add_div(&mut cell, owner(p, app)),
                ("Server Owner", None) => text(&mut cell, "Loading...", |s| { s.text_size(16.0).line_height(20.0); }),
                _ => text(&mut cell, said, |s| { s.text_size(16.0).line_height(20.0); if *title == "Vanity Link" && i.vanity.is_some() { s.text_color(themed("text-link", LINKED)); } }),
            }
            ui::add_div(&mut row, cell);
        }
        ui::add_div(content, row);
    }
}

unsafe fn face(parent: &mut ui::Div, p: &Person, size: f32, app: u64) {
    if let Some(at) = p.in_server.as_ref().or(p.avatar.as_ref()) { ui::add_round_picture(parent, string(&at.urls("webp", "80").0), size, 0.0, app); }
}

unsafe fn owner(p: &Person, app: u64) -> ui::Div {
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().gap(4.0);
    let mut picture = overlay::pressable(action(OWNER_FACE));
    ui::style(&mut picture).size(20.0, 20.0).keep_size();
    face(&mut picture, p, 20.0, app);
    ui::add_div(&mut row, picture);
    let mut mention = overlay::pressable(action(OWNER));
    ui::style(&mut mention).padding_sides(0.0, 2.0).radius(3.0).medium().text_size(16.0).line_height(20.0)
        .text_color(themed("mention-foreground", LINKED)).background(themed("mention-background", HOVER));
    ui::add_string(&mut mention, string(&format!("@{}", p.nick.as_ref().unwrap_or(&p.name))));
    ui::add_div(&mut row, mention);
    row
}

/// The rows in view, and where in the list they are.
unsafe fn people(d: &Dialog, all: &[Person], app: u64) -> ui::Div {
    const WIDE: f32 = INSIDE - 32.0;
    let mut view = ui::div();
    ui::style(&mut view).size(WIDE, d.view).keep_size().cut_off().cut_off_sides();
    for n in in_view(d.scroll, d.view, all.len()) {
        let mut at = ui::div();
        ui::style(&mut at).absolute().left(0.0).top(n as f32 * ROW + 1.0 - d.scroll).size(WIDE - 12.0, ROW - 2.0);
        let mut row = person_row(&all[n], on_row(PERSON, d.version, n), app);
        ui::style(&mut row).width(WIDE - 12.0);
        ui::add_div(&mut at, row);
        ui::add_div(&mut view, at);
    }
    let tall = all.len() as f32 * ROW;
    if tall > d.view {
        let height = (d.view * d.view / tall).max(24.0);
        let mut thumb = ui::div();
        ui::style(&mut thumb).absolute().left(WIDE - 6.0).top(d.scroll / (tall - d.view) * (d.view - height)).size(6.0, height).radius(3.0)
            .background(themed("scrollbar-thin-thumb", Color(0.0, 0.0, 1.0, 0.25)));
        ui::add_div(&mut view, thumb);
    }
    view
}

unsafe fn person_row(p: &Person, press: u64, app: u64) -> ui::Div {
    const FACE: f32 = 32.0;
    const DOT: f32 = 10.0;
    let mut row = overlay::pressable(press);
    ui::style(&mut row).flex_row().center().gap(12.0).min_height(50.0).padding_sides(5.0, 8.0).radius(8.0);
    if let Some(over) = ui::hover_style(&mut row) { over.background(themed("background-modifier-hover", HOVER)); }
    let mut picture = ui::div();
    ui::style(&mut picture).size(FACE, FACE).keep_size();
    face(&mut picture, p, FACE, app);
    let (token, plain) = match p.status {
        Status::Online => ("status-online", Color(0.386, 0.56, 0.45, 1.0)),
        Status::Idle => ("status-idle", Color(0.11, 0.86, 0.54, 1.0)),
        Status::Dnd => ("status-dnd", Color(0.99, 0.86, 0.6, 1.0)),
        Status::Streaming => ("status-streaming", Color(0.74, 0.47, 0.46, 1.0)),
        Status::Offline => ("status-offline", Color(0.63, 0.05, 0.53, 1.0)),
    };
    let mut dot = ui::div();
    ui::style(&mut dot).absolute().left(FACE - DOT - 1.0).top(FACE - DOT - 1.0).size(DOT + 4.0, DOT + 4.0).radius(DOT).border(2.0, surface()).background(themed(token, plain));
    ui::add_div(&mut picture, dot);
    ui::add_div(&mut row, picture);
    let mut words = ui::div();
    ui::style(&mut words).flex_column();
    let mut names = ui::div();
    ui::style(&mut names).flex_row().center().gap(6.0);
    text(&mut names, &p.name, |s| { s.bold().text_size(16.0).line_height(20.0); });
    text(&mut names, &p.username, |s| { s.text_size(14.0).line_height(18.0).text_color(muted()); });
    ui::add_div(&mut words, names);
    if let Some(doing) = &p.activity { text(&mut words, doing, |s| { s.width(INSIDE - 120.0).one_line().text_size(14.0).line_height(18.0).text_color(muted()); }); }
    ui::add_div(&mut row, words);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_carry_their_row_and_are_its_own() {
        assert_eq!(parts(on_row(PERSON, 9, 700)), (PERSON, 9, 700));
        assert_eq!(on_row(PERSON, 0, 1 << 16), action(CARD));
        assert!(owns(on_row(PERSON, 255, 0xffff)) && !crate::raw_dialog::owns(action(CLOSE)) && !crate::review_dialog::owns(action(CLOSE)) && !crate::question::owns(action(CLOSE)));
    }

    #[test]
    fn only_rows_in_view_are_drawn() {
        assert_eq!((in_view(0.0, 520.0, 900), in_view(60.0, 520.0, 900), in_view(0.0, 156.0, 3)), (0..10, 1..12, 0..3));
        assert_eq!((scrolled(1e9, 900, 520.0), scrolled(50.0, 3, 156.0), scrolled(-5.0, 900, 520.0)), (900.0 * ROW - 520.0, 0.0, 0.0));
        assert_eq!(in_view(scrolled(1e9, 900, 520.0), 520.0, 900), 890..900);
        assert!(in_view(0.0, 0.0, 0).is_empty());
    }

    #[test]
    fn the_log_says_how_the_owner_was_found() {
        assert_eq!((found_by(true, false), found_by(false, true)), ("as a member", "among Discord's users, once asked for"));
    }

    #[test]
    fn a_tab_has_a_number_once_it_was_opened() {
        assert_eq!((tab_label(1, None), tab_label(2, Some(0))), ("Friends".into(), "Blocked Users (0)".into()));
    }

    #[test]
    fn macos_writes_the_time() { assert!(!when(1_462_015_105_000).is_empty()); }

    /// Every address is this build's, on the frozen Discord.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in facts::CALLED.into_iter().chain(facts::RELIED).chain(RANGES).chain(crate::menus::USER_MENU) { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        assert_eq!(at(0xe0e92b0), 0xf9401669, "ldr x9, [x19, #0x28] (the channel records)");
        assert_eq!(at(0xe0e92bc), 0xf9402d29, "ldr x9, [x9, #0x58] (a channel's id)");
        assert_eq!(at(0xe8726a0), 0x9104a016, "add x22, x0, #0x128 (an activity's name)");
        assert_eq!(at(0xe8726e0), 0x3946280a, "ldrb w10, [x0, #0x18a] (its type)");
        assert_eq!(at(0xbc105e0), 0xaa0303f4, "mov x20, x3 (how many members)");
        assert_eq!(at(0xbc105e4), 0xaa0203f5, "mov x21, x2 (their ids)");
        assert_eq!(at(0xbc105ec), 0xf90007e1, "str x1, [sp, #8] (the server)");
        assert_eq!(at(0xbb7b39c), 0xaa0203f5, "mov x21, x2 (how many users)");
        assert_eq!(at(0xbb7b3a0), 0xaa0103f4, "mov x20, x1 (their ids)");
        assert_eq!(at(0x7257774), 0xaa1803e0, "mov x0, x24 (the opener's Workspace, to the place's reader)");
        assert_eq!(at(0x7255714), 0xaa1503e0, "mov x0, x21 (what the user menu gets, to the same)");
        assert_eq!(at(0xa8a9858), 0x39405408, "ldrb w8, [x0, #0x15] (the status)");
    }
}
