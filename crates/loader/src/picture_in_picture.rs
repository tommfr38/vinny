//! PictureInPicture (port of Vencord's, by Lumap): a button on a chat video, left of Download,
//! that plays the video in a small window above all others. `vault/Research/PictureInPicture.md`.
//!
//! - The button is put into the box of a tile's hover buttons while Discord places that box in
//!   the tile's corner ([`CORNER`]); the address is the one of the tile's own Download action.
//! - Which of Discord's players shows that address is known from the players' own draws
//!   ([`VIEW`]). It is read, paused, moved and started with Discord's own calls on its handle,
//!   on the UI thread outside any update, and only while gpui still has the player's view.
//! - The small window is Vinny's own (`picture_window.rs`), one at a time.
//!
//! Nothing is fetched but the video, by macOS, from the address Discord's Download has.
#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use vinny_hook::inline::safe_read;

use crate::message_row as row;
use crate::message_row::Range;
use crate::name_extras::{self, Colour, Extra, Look};
use crate::overlay::{lock, word};
use crate::picture_window::{self as small, close, State, LOOP};
use crate::ui;

/// `(box moved in, &props' corner flag, &theme) -> box` (through x8): puts the box of a tile's
/// hover buttons in its corner; its only caller is [`RELIED`]'s first [V].
const CORNER: Range = (0x95dc5a4, 0x95dc794, 0x6d86e0731b7a455a);
/// A player's render: `(&mut view, window, cx) -> element` (through x8) [V].
const VIEW: Range = (0x6af79b8, 0x6af7e50, 0xa82d650c42e9e141);
/// Called on the view's handle, `(&handle, app)`: its address's text,
const SOURCE: Range = (0x921be24, 0x921be2c, 0x650437ad7a6becb9);
/// play and pause as Discord's own button does,
const PLAY: Range = (0x921be2c, 0x921be5c, 0x9daa40cc98886ba9);
const PAUSE: Range = (0x921c620, 0x921c650, 0xee4a19e17004e1d0);
/// go to a second (d0),
const SEEK: Range = (0x921c6b8, 0x921c6c0, 0x5ff4dc09082dfdd1);
/// its state (through x8), and what frees that.
const STATE: Range = (0x921be5c, 0x921c554, 0x62748fb2bb38ead5);
const FREE_STATE: Range = (0x91b3928, 0x91b3a2c, 0xea4d22a12fa5380e);
/// Not called: the row of hover buttons (the props' layout), what gives the props their Download
/// action, and that action (the address's place); the toggle that shows which call is pause;
/// the player's own play, pause and position.
const RELIED: [Range; 7] = [(0x95eccd8, 0x95eea4c, 0xef136ab253f0f110), (0x3a10f38, 0x3a10ffc, 0xb2e6dfa00546dd41), (0x3ba604c, 0x3ba6108, 0xbaed6403171acaca),
    (0x921c650, 0x921c6b0, 0x1cd741309f005a9e), (0x4ef2cc4, 0x4ef2eac, 0x0cf977ccd6cc9996), (0x4ef2eac, 0x4ef2f84, 0x2e3b98a1b120b4bb), (0x4ef3738, 0x4ef37c8, 0x3c3b73c60189dc83)];

/// In the props: the Download action (its `Rc`, its table) and the corner flag.
const ACTION: u64 = 0xa0;
const FLAG: u64 = 0xb0;
/// The table of the one action that has an address, and in its `Rc` the address: a counted text
/// (16 bytes of counts first) and its length.
const ACTION_TABLE: u64 = 0x19f59468;
const ADDRESS: u64 = 0x28;
/// The handle in a player's view, and the view's id in the context after the App.
const HANDLE: u64 = 0x8a0;
const CX_ID: u64 = 8;
/// In the state: position (f64), volume (f32), then whether it plays, and is muted.
const POSITION: usize = 0xc0;
const VOLUME: usize = 0xd0;
const PLAYING: usize = 0xda;
const MUTED: usize = 0xde;

static ON: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
static CORNER_WAS: AtomicU64 = AtomicU64::new(0);
static VIEW_WAS: AtomicU64 = AtomicU64::new(0);

/// Any thread.
pub fn set(on: bool, looped: bool) {
    if on { LOOP.store(looped, Ordering::Relaxed); }
    if ON.swap(on, Ordering::Relaxed) != on && let Some(app) = row::any_app() { crate::window_refresh::soon(app); }
    // A changed option turns the plugin off and on again: that keeps the window.
    if !on { crate::send_wait::on_main_after(Duration::from_millis(300), Box::new(|| if !ON.load(Ordering::Relaxed) { close("the plugin is off") })); }
}

unsafe fn call<F: Copy>(range: Range) -> F {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    let at = (BASE.load(Ordering::Relaxed) + range.0) as usize;
    std::mem::transmute_copy(&at)
}

// ------------------------------------------------------------------ the button

/// Click tokens: this tag and the address's place in [`URLS`].
const TAG: u64 = 0x5049_5049_0000_0000;
static URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn owns(action: u64) -> bool { action >> 32 == TAG >> 32 }

fn token(url: &str) -> u64 {
    let mut urls = lock(&URLS);
    // An old button's token after the list was emptied does nothing: it is drawn anew first.
    if urls.len() >= 1024 { urls.clear(); }
    let at = urls.iter().position(|u| u == url).unwrap_or_else(|| { urls.push(url.to_string()); urls.len() - 1 });
    TAG | at as u64
}

/// The address's path: Discord gives a player the same file from its other host, and with other
/// words after the `?`.
fn path(url: &str) -> Option<&str> { url.strip_prefix("https://")?.split(['?', '#']).next()?.split_once('/').map(|(_, path)| path).filter(|p| !p.is_empty()) }

/// A video that macOS plays, on Discord's file hosts.
fn fits(url: &str) -> bool {
    crate::direct_download::allowed(url)
        && path(url).and_then(|p| p.rsplit_once('.')).is_some_and(|(_, ext)| ["mp4", "mov", "m4v"].iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// The address the Download of `props` has.
fn address(props: u64) -> Option<String> {
    if word(props + ACTION + 8)? != BASE.load(Ordering::Relaxed) + ACTION_TABLE { return None; }
    let action = word(props + ACTION)?;
    let (text, len) = (word(action + ADDRESS)?, word(action + ADDRESS + 8)?);
    if !(9..=4096).contains(&len) { return None; }
    String::from_utf8(safe_read(text + 16, len as usize)?).ok().filter(|u| fits(u))
}

const PATH: &str = "M21 3a1 1 0 0 1 1 1v7h-2V5H4v14h6v2H3a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h18zm0 10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1h8zm-1 2h-6v4h6v-4z";
const TIP: &str = "Toggle Picture in Picture";
const GROUP: &str = "vinny-picture-in-picture";
/// Discord's own buttons there, before its zoom: the picture and the room around it.
const SIZE: f32 = 20.0;
const ROOM: f32 = 6.0;

unsafe fn button(url: &str, app: u64, zoom: f32) -> ui::Div {
    let (size, room) = (SIZE * zoom, ROOM * zoom);
    let picture = |colour| Extra {
        look: Look::Icon { view_box: [0.0, 0.0, 24.0, 24.0], width: size, height: size, paths: vec![(PATH, Colour::Theme(colour))] },
        tooltip: None, gap_before: 0.0, gap_after: 0.0,
    };
    let mut button = ui::div();
    ui::style(&mut button).size(size + 2.0 * room, size + 2.0 * room).flex_row().center().justify_center().keep_size().pointing_hand();
    ui::add_div(&mut button, name_extras::build_div(&picture("interactive-icon-default"), app));
    if ui::group(&mut button, GROUP) {
        let mut over = ui::div();
        ui::style(&mut over).absolute().top(room).left(room).opacity(0.0);
        if let Some(shown) = ui::group_hover_style(&mut over, GROUP) { shown.opacity(1.0); }
        ui::add_div(&mut over, name_extras::build_div(&picture("interactive-icon-hover"), app));
        ui::add_div(&mut button, over);
    }
    if let Some(over) = ui::hover_style(&mut button) && let Some(colour) = crate::theme::colour("background-mod-subtle") { over.background(row::colour_of(colour, 1.0)); }
    crate::member_count::tip_below(&mut button, "vinny-picture-in-picture-tip", TIP);
    ui::on_press(&mut button, token(url));
    button
}

type Corner = unsafe extern "C-unwind" fn(*mut ui::Div, u64, u64) -> ui::Div;

unsafe extern "C-unwind" fn corner(bar: *mut ui::Div, flag: u64, theme: u64) -> ui::Div {
    let original: Corner = std::mem::transmute(CORNER_WAS.load(Ordering::Relaxed) as usize);
    if ON.load(Ordering::Relaxed) {
        // Made before the bar is touched, so a failure leaves Discord's own.
        let made = catch_unwind(AssertUnwindSafe(|| Some(button(&address(flag - FLAG)?, row::any_app()?, row::scales()?.0))));
        // First in the bar: Discord adds its own buttons after this.
        if let Ok(Some(button)) = made { ui::add_div(&mut *bar, button); }
    }
    original(bar, flag, theme)
}

// ------------------------------------------------------------------ Discord's players

#[derive(Clone, PartialEq, Debug)]
struct Seen { id: u64, window: u64, app: u64, path: String }
static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
const MOST_SEEN: usize = 128;

/// The last drawn is last.
fn remember(seen: &mut Vec<Seen>, new: Seen) {
    seen.retain(|s| s.id != new.id);
    if seen.len() >= MOST_SEEN { seen.remove(0); }
    seen.push(new);
}

type Render = unsafe extern "C-unwind" fn(u64, u64, u64) -> crate::settings_page::Element;

unsafe extern "C-unwind" fn view(view: u64, window: u64, cx: u64) -> crate::settings_page::Element {
    let original: Render = std::mem::transmute(VIEW_WAS.load(Ordering::Relaxed) as usize);
    if ON.load(Ordering::Relaxed) {
        let [text, len] = call::<unsafe extern "C-unwind" fn(u64) -> [u64; 2]>(SOURCE)(view + HANDLE);
        let _ = catch_unwind(|| {
            let url = String::from_utf8(safe_read(text, (9..=4096).contains(&len).then_some(len as usize)?)?).ok()?;
            let (app, id) = (word(cx)?, word(cx + CX_ID)?);
            remember(&mut lock(&SEEN), Seen { id, window, app, path: path(&url)?.to_string() });
            Some(())
        });
    }
    original(view, window, cx)
}

/// For a video whose player wasn't found.
const FRESH: State = State { position: 0.0, volume: 1.0, muted: false, playing: false };

fn state_in(bytes: &[u8]) -> State {
    let position = f64::from_le_bytes(bytes[POSITION..POSITION + 8].try_into().unwrap());
    let volume = f32::from_le_bytes(bytes[VOLUME..VOLUME + 4].try_into().unwrap());
    State {
        position: if position.is_finite() && position > 0.0 { position } else { 0.0 },
        volume: if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 1.0 },
        muted: bytes[MUTED] == 1, playing: bytes[PLAYING] == 1,
    }
}

/// The handle of a player that is still there. UI thread.
unsafe fn handle(seen: &Seen) -> Option<u64> { crate::question::entity(seen.app, seen.id).map(|(view, _)| view + HANDLE) }

unsafe fn state(handle: u64, app: u64) -> State {
    // Discord's is 0xf0 long.
    #[repr(C)]
    struct Room([u8; 0x200]);
    let mut room = call::<unsafe extern "C-unwind" fn(u64, u64) -> Room>(STATE)(handle, app);
    let state = state_in(&room.0);
    call::<unsafe extern "C-unwind" fn(*mut Room)>(FREE_STATE)(&mut room);
    state
}

/// Of the players that show `path`, the one that plays, else the last drawn. UI thread.
unsafe fn player_of(path: &str) -> Option<(Seen, State)> {
    let seen: Vec<Seen> = lock(&SEEN).iter().rev().filter(|s| s.path == path).cloned().collect();
    let mut found = Vec::new();
    for s in seen { if let Some(h) = handle(&s) { let now = state(h, s.app); found.push((s, now)); } }
    let at = found.iter().position(|f| f.1.playing).unwrap_or(0);
    (!found.is_empty()).then(|| found.swap_remove(at))
}

/// Vencord's end: Discord's own goes on where the small one was.
fn go_on(seen: Seen, position: f64) {
    crate::overlay::from_queue(seen.window, seen.app, 0, Box::new(move || unsafe {
        let Some(at) = handle(&seen) else { return };
        call::<unsafe extern "C-unwind" fn(u64, u64, f64)>(SEEK)(at, seen.app, position);
        call::<unsafe extern "C-unwind" fn(u64, u64)>(PLAY)(at, seen.app);
        crate::window_refresh::soon(seen.app);
    }));
}

// ------------------------------------------------------------------ the click

pub fn clicked(token: u64, window: u64, app: u64) {
    if !matches!(crate::overlay::pressed_with(), crate::overlay::Button::Left { .. }) { return; }
    // SAFETY: the App of the event being handed out: the tile under the button isn't clicked.
    unsafe { ((app + crate::dearrow::PROPAGATE) as *mut u8).write(0) };
    let Some(url) = lock(&URLS).get((token & 0xffff_ffff) as usize).cloned() else { return };
    crate::overlay::from_queue(window, app, 0, Box::new(move || unsafe { toggle(&url) }));
}

/// UI thread, outside any update.
unsafe fn toggle(url: &str) {
    if !ON.load(Ordering::Relaxed) || !fits(url) { return; }
    let same = small::shows(url);
    close("the button");
    if same { return; }
    let found = path(url).and_then(|p| player_of(p));
    crate::log(&format!("PictureInPicture: opens; Discord's own player {}", if found.is_some() { "found" } else { "not found: starts at the beginning" }));
    let from = found.as_ref().map_or(FRESH, |f| f.1);
    let seen = found.as_ref().map(|f| f.0.clone());
    let then = Box::new(move |at: Option<f64>| if let (Some(seen), Some(at)) = (seen, at) { go_on(seen, at) });
    if !small::open(url, from, then) { crate::log("PictureInPicture: macOS gave no player"); return; }
    if let Some((seen, _)) = found && let Some(at) = handle(&seen) {
        call::<unsafe extern "C-unwind" fn(u64, u64)>(PAUSE)(at, seen.app);
        crate::window_refresh::soon(seen.app);
    }
}

// ------------------------------------------------------------------ install

fn all() -> impl Iterator<Item = Range> { [CORNER, VIEW, SOURCE, PLAY, PAUSE, SEEK, STATE, FREE_STATE].into_iter().chain(RELIED) }

/// After `question::install` (the entities) and `window_refresh::install`.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !ui::enabled() { return Err("Vinny's boxes aren't available".into()); }
    row::prepare(m, slide, &all().collect::<Vec<_>>())?;
    name_extras::prepare(m, slide)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    for (range, new, original) in [(VIEW, view as *const () as usize, &VIEW_WAS), (CORNER, corner as *const () as usize, &CORNER_WAS)] {
        vinny_hook::points::hookable(m, m.text_base + range.0)?;
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, new)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://cdn.discordapp.com/attachments/1/2/clip.mp4?ex=1&is=2";

    #[test]
    fn only_a_video_macos_plays_from_discords_hosts() {
        assert!(fits(URL) && fits("https://media.discordapp.net/attachments/1/2/A.MOV"));
        for no in ["https://cdn.discordapp.com/a/b.webm", "https://cdn.discordapp.com/a/b.png?x=.mp4", "https://example.com/a.mp4", "http://cdn.discordapp.com/a.mp4", "file:///a.mp4", ""] { assert!(!fits(no), "{no}"); }
    }

    #[test]
    fn a_player_is_found_by_its_path() {
        assert_eq!(path(URL), path("https://media.discordapp.net/attachments/1/2/clip.mp4?ex=9"));
        assert_ne!(path(URL), path("https://cdn.discordapp.com/attachments/1/3/clip.mp4"));
        assert_eq!((path("https://cdn.discordapp.com/"), path("clip.mp4")), (None, None));
    }

    #[test]
    fn each_address_has_one_token() {
        let (a, b) = (token(URL), token("https://cdn.discordapp.com/b.mp4"));
        assert!(owns(a) && a != b && a == token(URL) && !owns(0x564f_4943_0000_0000));
    }

    #[test]
    fn a_view_is_kept_once_and_the_oldest_goes() {
        let one = |id| Seen { id, window: 1, app: 2, path: "p".into() };
        let mut seen = vec![];
        for id in 0..MOST_SEEN as u64 + 1 { remember(&mut seen, one(id)); }
        remember(&mut seen, one(5));
        assert_eq!((seen.len(), seen[0].id, seen.last().unwrap().id), (MOST_SEEN, 1, 5));
    }

    #[test]
    fn a_state_is_read_and_kept_sane() {
        let mut bytes = [0u8; 0x200];
        bytes[POSITION..POSITION + 8].copy_from_slice(&12.5f64.to_le_bytes());
        bytes[VOLUME..VOLUME + 4].copy_from_slice(&0.25f32.to_le_bytes());
        bytes[PLAYING] = 1;
        assert_eq!(state_in(&bytes), State { position: 12.5, volume: 0.25, muted: false, playing: true });
        bytes[POSITION..POSITION + 8].copy_from_slice(&f64::NAN.to_le_bytes());
        bytes[VOLUME..VOLUME + 4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!((state_in(&bytes).position, state_in(&bytes).volume), (0.0, 1.0));
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let data = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in all() { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [CORNER, VIEW] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
