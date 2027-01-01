//! SpotifyControls on stable 2.0.102170: a Spotify player over the account panel.
//! `vault/Research/SpotifyControls.md`.
//!
//! - [`EVENTS`] `(text, length) -> events` reads each message of Discord's own connection to
//!   Spotify; Vinny reads the same text, on that thread, for what Discord leaves out (shuffle,
//!   which repeat).
//! - [`PANEL`] `(view, props, app) -> box` draws the account panel. While there is a player the box
//!   becomes a column: the player, then Discord's panel.
//! - The volume slider in the cover's menu is Discord's own, with a listener of Vinny's.
//!
//! The token is Discord's own for your connected account: asked of Discord when it is needed, kept
//! in memory, sent to api.spotify.com and nowhere else. What changes something at Spotify is sent
//! once, from a click. Names, ids, addresses and tokens are never logged.
#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use vinny::core::{Effect, HttpMethod};
use vinny::plugins::call_timer::format_duration;
use vinny::plugins::spotify_controls::{self as logic, Ask, Player, Repeat, Track, What};

use crate::composer::themed;
use crate::menus::{icons, Line, Rich};
use crate::name_extras::{Colour, Extra, Look, Picture, Table};
use crate::overlay::{lock, shown, word};
use crate::press::{self, VTable};
use crate::ui;

type Range = (u64, u64, u64);

/// Hooked, like the next three.
const EVENTS: Range = (0xe62e178, 0xe62e3d0, 0x87a6f378d2825b55);
const PANEL: Range = (0x72aca3c, 0x72acc28, 0x8fbbb780a87509e4);
/// What ends above the account panel: `(workspace, window, app) -> height` of the server rail;
/// `(workspace, server's view, window, cx; x8 out)`, the list beside it; `(workspace, u8, _, window,
/// cx; x8 out)`, a notice at that list's end. Each reads [`EXTRA`].
const RAIL: Range = (0x723fb20, 0x723fc1c, 0x0e1a798e7398e3f4);
const LIST: Range = (0x7249ea8, 0x724a6f8, 0x5c6ddb309cfe77fa);
const NOTICE: Range = (0x7227c7c, 0x7228744, 0xfb9280561c396be0);
/// In a workspace: an `Rc` with, at 0x10, how high what lies over the account's own row is (a call's
/// panel; f32, before zoom). Discord measures it and writes it when it isn't what it measured.
const EXTRA: u64 = 0x7b8;
/// `(app, &value) -> slider`: the state of a slider from 0 to 100.
const SLIDER: Range = (0x416d610, 0x416d824, 0x83916782d2004e1d);
/// `(app, slider's id, its other half, &{event's type, listener}) -> subscription`, and
/// `(subscription)`: keeps it for as long as the slider is there.
const SUBSCRIBE: Range = (0xa9e741c, 0xa9e74e0, 0x4416a7191f782db0);
const DETACH: Range = (0xab1ce08, 0xab1ce60, 0x6ff02ca77149c5e7);
/// `(&{label, element's name, slider}) -> Rc`: what a menu's slider item is drawn from, moved in.
const CONTENT: Range = (0x42a23b8, 0x42a2468, 0xba46e762af754512);
/// Relied on: where the panel's box goes; the view being drawn; the mouse's listeners of an element
/// (their lists, and the hitbox they are given) and its movement's; the item of Discord's own volume
/// slider and what draws and drops it; the subscription to a slider, and a listener.
const RELIED: [Range; 10] = [
    (0x7245040, 0x7245060, 0x3002804966d9df62),
    (0xaa0160c, 0xaa01638, 0xab8ac2476ea88bf8),
    (0xab33400, 0xab355cc, 0xac5a929573e25fc2),
    (0xaaeef70, 0xaaef05c, 0x821f3d9a865780ce),
    (0x4307220, 0x43072f0, 0xc0780a0a5996e331),
    (0x41d8ab0, 0x41d8c78, 0x29c62ff883b51887),
    (0x4264f84, 0x4264fc0, 0xdec37035812b5fd1),
    (0x40d9c50, 0x40d9cb4, 0xead2b86cbf1518f1),
    (0x40914c8, 0x40915a0, 0x6e47cea976b65b3a),
    (0x41c1da8, 0x41c1f64, 0x3dac2d814f2b32c4),
];
/// The table of [`CONTENT`]'s function, and a slider's event as Rust names its type.
const CONTENT_TABLE: u64 = 0x19fba5c0;
const SLIDER_EVENT: [u64; 2] = [0x19aa_49bc_593f_482b, 0x9cfb_1ed6_b8ef_22ff];
/// In a window: the views being drawn, outermost first, and how many.
const VIEWS: u64 = 0x2e38;
/// In an element: the lists of listeners for the mouse button's release and for movement.
const MOUSE_UP: usize = 0x1b0;
const MOUSE_MOVE: usize = 0x1e0;
const LEFT: u8 = 2;

/// The drawn part's number, apart from a role header's.
const NUMBER: u64 = 0x7370_6f74_6966_7901;

static ON: AtomicBool = AtomicBool::new(false);
static HOVER: AtomicBool = AtomicBool::new(false);
static URIS: AtomicBool = AtomicBool::new(false);
static RESTART: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);
static EVENTS_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static PANEL_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static RAIL_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static LIST_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static NOTICE_ORIGINAL: AtomicU64 = AtomicU64::new(0);

static PLAYER: Mutex<Option<Player>> = Mutex::new(None);
/// The Discord account the player is of (0: none asked yet).
static ACCOUNT: AtomicU64 = AtomicU64::new(0);
/// Its Spotify accounts, once Discord has said, and the one in use with its token.
static KNOWN: Mutex<Vec<String>> = Mutex::new(vec![]);
static IN_USE: Mutex<Option<(String, String)>> = Mutex::new(None);
/// When Discord said that it has none.
static NONE: Mutex<Option<Instant>> = Mutex::new(None);
/// One may be connected later: with Spotify events coming in, Discord is asked again after this.
const ASK_AGAIN: Duration = Duration::from_secs(60);

/// The view the player is drawn in, its window and app; how often it was drawn.
static VIEW: AtomicU64 = AtomicU64::new(0);
static WINDOW: AtomicU64 = AtomicU64::new(0);
static APP: AtomicU64 = AtomicU64::new(0);
static DRAWS: AtomicU64 = AtomicU64::new(0);

static EXPANDED: AtomicBool = AtomicBool::new(false);
/// The part under the mouse (0: none), whether the mouse is on the player, and where that is.
static HOT: AtomicU64 = AtomicU64::new(0);
static INSIDE: AtomicBool = AtomicBool::new(false);
static ROOM: Mutex<[f32; 4]> = Mutex::new([0.0; 4]);
/// The time the seek bar is dragged to.
static DRAGGED: Mutex<Option<u64>> = Mutex::new(None);

fn on(s: &AtomicBool) -> bool { s.load(Ordering::Relaxed) }

pub fn set(now: bool) {
    if ON.swap(now, Ordering::Relaxed) == now { return; }
    // Asked anew at the next draw.
    forget_all(0);
    redraw_all();
}
pub fn set_hover(now: bool) { if HOVER.swap(now, Ordering::Relaxed) != now { redraw_all(); } }
pub fn set_uris(now: bool) { URIS.store(now, Ordering::Relaxed); }
pub fn set_restart(now: bool) { RESTART.store(now, Ordering::Relaxed); }

fn forget_all(account: u64) {
    ACCOUNT.store(account, Ordering::Relaxed);
    *lock(&PLAYER) = None;
    lock(&KNOWN).clear();
    *lock(&NONE) = None;
    *lock(&IN_USE) = None;
    *lock(&DRAGGED) = None;
}

/// The player, if there is one to show.
fn player() -> Option<Player> { lock(&PLAYER).as_ref().filter(|p| on(&ON) && p.visible(Instant::now())).cloned() }

// ------------------------------------------------------------------ drawing again

/// Every window, whatever view keeps what: something came, went or changed its height.
fn redraw_all() { if let Some((_, app)) = crate::question::windows().first() { crate::window_refresh::soon(*app); } }

/// Telling the view alone turned out to draw nothing.
static MISSED: AtomicBool = AtomicBool::new(false);

/// Only the player's view, or every window if that doesn't work.
fn redraw() {
    let (view, window, app) = (VIEW.load(Ordering::Relaxed), WINDOW.load(Ordering::Relaxed), APP.load(Ordering::Relaxed));
    if view == 0 || on(&MISSED) { return redraw_all(); }
    crate::overlay::from_queue(window, app, 0, Box::new(move || { crate::settings_page::notify_entity(app, view); }));
}

/// Draws the time once a second for as long as there is a player, and once more when it goes.
fn clock() {
    static RUNS: AtomicBool = AtomicBool::new(false);
    if player().is_none() || RUNS.swap(true, Ordering::AcqRel) { return; }
    let started = std::thread::Builder::new().name("vinny-spotify".into()).spawn(|| { let (mut told, mut before) = (0, 0); loop {
        std::thread::sleep(Duration::from_secs(1));
        match player() {
            Some(p) => {
                if on(&INSIDE) { crate::send_wait::on_main(Box::new(left_the_window)); }
                if !p.playing { told = 0; continue; }
                // The view was told and didn't draw, then the windows were and it did: it isn't
                // hidden, telling it doesn't work.
                let drew = std::mem::replace(&mut before, DRAWS.load(Ordering::Relaxed)) != DRAWS.load(Ordering::Relaxed);
                if told == 2 && drew && !MISSED.swap(true, Ordering::Relaxed) {
                    crate::log("SpotifyControls: the panel's view didn't draw when told to; the windows are drawn instead");
                }
                told = if told == 1 && !drew { 2 } else { 1 };
                if told == 2 { redraw_all(); } else { redraw(); }
            }
            None => {
                RUNS.store(false, Ordering::Release);
                redraw_all();
                // One may have come right now, and found this still running.
                if player().is_none() || RUNS.swap(true, Ordering::AcqRel) { break; }
            }
        }
    } });
    if started.is_err() { RUNS.store(false, Ordering::Release); }
}

/// The mouse that left the window over the player's edge told nobody.
fn left_the_window() {
    let [x, y, w, h] = *lock(&ROOM);
    if crate::overlay::mouse_at().is_some_and(|(mx, my)| mx >= x && my >= y && mx < x + w && my < y + h) { return; }
    HOT.store(0, Ordering::Relaxed);
    if INSIDE.swap(false, Ordering::Relaxed) { redraw_all(); }
}

// ------------------------------------------------------------------ what Spotify says

type Events = unsafe extern "C-unwind" fn(*const u8, usize) -> Read;
/// What Discord read, passed on.
#[repr(C)]
struct Read([u64; 3]);

/// On a thread of Discord's connection to Spotify.
unsafe extern "C-unwind" fn events(text: *const u8, len: usize) -> Read {
    if on(&ON) && !text.is_null() {
        let _ = catch_unwind(|| {
            let message = std::str::from_utf8(std::slice::from_raw_parts(text, len)).unwrap_or_default();
            for e in logic::events(message) { heard(e); }
        });
    }
    let original: Events = std::mem::transmute(EVENTS_ORIGINAL.load(Ordering::Relaxed) as usize);
    original(text, len)
}

fn heard(e: logic::Event) {
    // Another signed-in account's connection is heard here too.
    let none = *lock(&NONE);
    if let Some(since) = none {
        if since.elapsed() >= ASK_AGAIN { ask_state(); }
        return;
    }
    {
        let known = lock(&KNOWN);
        if e.account.as_ref().is_some_and(|a| !known.is_empty() && !known.contains(a)) { return; }
    }
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| crate::log("SpotifyControls: Spotify's first event was read"));
    match e.what {
        What::State(s) => {
            // The token of the account that plays, from now on.
            if let Some(a) = e.account { lock(&IN_USE).take_if(|u| u.0 != a); lock(&KNOWN).sort_by_key(|k| *k != a); }
            took(&s);
        }
        What::Devices(d) => { if let Some(p) = lock(&PLAYER).as_mut() { p.devices(&d); } }
        What::Unsaid => return ask_state(),
    }
    redraw_all();
    clock();
}

fn took(state: &Value) { lock(&PLAYER).get_or_insert_default().state(state, Instant::now()); }

// ------------------------------------------------------------------ requests

/// Asks Discord, as itself. `None`: refused, or no answer. Not on the main thread.
fn discord(path: String) -> Option<String> {
    let (tell, told) = mpsc::channel::<Option<String>>();
    crate::send_wait::on_main(Box::new(move || {
        let account = ACCOUNT.load(Ordering::Relaxed);
        let own = crate::gateway::client_of(account);
        let path = crate::commands::keep(&path);
        // SAFETY: a `&Client` points to the word holding the client's Arc; on the main queue, and
        // `send` checks that the client is alive.
        let _ = crate::forget::with_client(account, 0, |c| unsafe { *c })
            // Never another account's, which it falls back to.
            .filter(|c| account != 0 && own == Some(*c)).map(|inner| unsafe { crate::friend_invites::send(inner, HttpMethod::Get, path, Box::new(move |body| { let _ = tell.send(body); })) });
    }));
    told.recv_timeout(Duration::from_secs(15)).ok().flatten()
}

/// A token for a Spotify account, from Discord.
fn token_of(spotify: &str) -> Option<String> {
    let token = logic::token(&discord(logic::token_path(spotify))?)?;
    *lock(&IN_USE) = Some((spotify.to_owned(), token.clone()));
    Some(token)
}
/// The one in use; `fresh`, or with none yet, a new one.
fn token(fresh: bool) -> Option<String> {
    let used = lock(&IN_USE).clone();
    match used {
        Some((_, token)) if !fresh => Some(token),
        Some((spotify, _)) => token_of(&spotify),
        None => { let first = lock(&KNOWN).first().cloned()?; token_of(&first) }
    }
}

/// The status (0: no answer) and body. The error's text names the address: never shown.
fn spotify(method: &str, address: &str, token: &str) -> (u16, String) {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    if !address.starts_with("https://api.spotify.com/") { return (0, String::new()); }
    let agent = AGENT.get_or_init(|| ureq::AgentBuilder::new().https_only(true).redirects(0).timeout(Duration::from_secs(15)).build());
    let request = agent.request(method, address).set("Authorization", &format!("Bearer {token}"));
    // An empty body, or Spotify misses its length.
    match if method == "GET" { request.call() } else { request.send_string("") } {
        Ok(r) | Err(ureq::Error::Status(_, r)) => (r.status(), r.into_string().unwrap_or_default()),
        Err(_) => (0, String::new()),
    }
}

/// Asks what plays now: Spotify tells changes only. Changes nothing.
fn ask_state() {
    static ASKING: AtomicBool = AtomicBool::new(false);
    if cfg!(test) || ASKING.swap(true, Ordering::AcqRel) { return; }
    let started = std::thread::Builder::new().name("vinny-spotify".into()).spawn(|| {
        loop {
            let account = ACCOUNT.load(Ordering::Relaxed);
            let _ = catch_unwind(|| if let Err(why) = learn_state(account) { crate::log(&format!("SpotifyControls: what plays now isn't known: {why}")); });
            // Another account came on screen meanwhile: that one's.
            if ACCOUNT.load(Ordering::Relaxed) == account { break; }
        }
        ASKING.store(false, Ordering::Release);
        redraw_all();
        clock();
    });
    if started.is_err() { ASKING.store(false, Ordering::Release); }
}

fn learn_state(account: u64) -> Result<(), String> {
    if account == 0 { return Ok(()); }
    let same = || on(&ON) && ACCOUNT.load(Ordering::Relaxed) == account;
    let mut known = lock(&KNOWN).clone();
    if known.is_empty() {
        // Early in a start Discord can't be asked yet.
        let answer = (0..5).find_map(|n| {
            if n > 0 { std::thread::sleep(Duration::from_secs(3)); }
            if same() { discord("/users/@me/connections".into()) } else { None }
        });
        known = logic::accounts(&answer.ok_or("Discord didn't say which accounts are connected")?);
        if !same() { return Ok(()); }
        *lock(&KNOWN) = known.clone();
        *lock(&NONE) = known.is_empty().then(Instant::now);
        // What another account's connection told before this was known.
        if known.is_empty() { *lock(&PLAYER) = None; }
    }
    if known.is_empty() { return Err("no Spotify account is connected".into()); }
    let mut status = 0;
    for spotify_account in known {
        let Some(token) = token_of(&spotify_account) else { continue };
        let (code, body) = spotify("GET", &logic::state_address(), &token);
        status = code;
        if !same() { return Ok(()); }
        // 204: nothing plays on this one.
        if code == 200 && let Ok(state) = serde_json::from_str(&body) { took(&state); return Ok(()); }
        if code == 204 { took(&Value::Null); }
    }
    match status { 200 | 204 => Ok(()), 0 => Err("no token or no answer".into()), code => Err(format!("Spotify answered {code}")) }
}

/// A click's request: sent once. (After a 401 nothing has happened: the token was old.)
fn send(ask: Ask) {
    let Some((method, address)) = lock(&PLAYER).as_ref().map(|p| p.request(ask)) else { return };
    if cfg!(test) { return; }
    let _ = std::thread::Builder::new().name("vinny-spotify".into()).spawn(move || {
        let _ = catch_unwind(|| {
            let mut status = 0;
            for fresh in [false, true] {
                let Some(token) = token(fresh) else { break };
                status = spotify(method, &address, &token).0;
                if status != 401 { break; }
            }
            answered(ask, status);
        });
    });
}

fn answered(ask: Ask, status: u16) {
    let done = (200..300).contains(&status);
    if !done { crate::log(&format!("SpotifyControls: Spotify answered {status} to a click")); }
    if let Some(p) = lock(&PLAYER).as_mut() {
        match ask {
            Ask::Shuffle(on) if done => p.shuffle = on,
            Ask::Volume(v) if done => p.volume = v.into(),
            Ask::Seek(_) if !done => p.seeking = false,
            _ => {}
        }
    }
    redraw();
}

/// Not while the last seek is on its way, as Vencord.
fn seek(to: u64) {
    if !lock(&PLAYER).as_mut().is_some_and(|p| !std::mem::replace(&mut p.seeking, true)) { return; }
    if let Some(p) = lock(&PLAYER).as_mut() { p.jump(to, Instant::now()); }
    send(Ask::Seek(to));
}

/// The slider moved: sent once it has rested for Vencord's 300 ms.
fn volume(to: f32) {
    static ASKED: Mutex<Option<(f32, Instant)>> = Mutex::new(None);
    if lock(&ASKED).replace((to, Instant::now())).is_some() { return; }
    let _ = std::thread::Builder::new().name("vinny-spotify".into()).spawn(|| loop {
        std::thread::sleep(Duration::from_millis(50));
        let mut asked = lock(&ASKED);
        if asked.is_some_and(|a| a.1.elapsed() < Duration::from_millis(300)) { continue; }
        let Some((to, _)) = asked.take() else { return };
        drop(asked);
        return send(Ask::Volume(to.round().clamp(0.0, 100.0) as u8));
    });
}

// ------------------------------------------------------------------ the panel

type Panel = unsafe extern "C-unwind" fn(u64, u64, u64) -> u64;

unsafe extern "C-unwind" fn panel(view: u64, props: u64, app: u64) -> u64 {
    let original: Panel = std::mem::transmute(PANEL_ORIGINAL.load(Ordering::Relaxed) as usize);
    let node = original(view, props, app);
    // Nothing that may panic once the box is being put into another.
    let Some(height) = catch_unwind(room).ok().flatten() else { return node };
    let mut player = crate::panel::new();
    crate::panel::style(&mut player).width_fraction(1.0).height(height).keep_size();
    let mut part = crate::panel::new();
    crate::panel::style(&mut part).cover();
    let player = crate::name_extras::part_on(player, part, NUMBER, &TABLE);
    let mut column = crate::panel::new();
    crate::panel::style(&mut column).flex_column().width_fraction(1.0);
    crate::panel::child(crate::panel::child(column, player), node)
}

/// The player counted into [`EXTRA`], until this is dropped: Discord's own measuring never sees it.
struct Counted(*mut f32, f32);
/// One of the three is drawing: what it draws inside itself has the player counted already.
static COUNTED: AtomicBool = AtomicBool::new(false);
impl Counted {
    unsafe fn new(workspace: u64) -> Option<Self> {
        let h = catch_unwind(room).ok().flatten()? / crate::panel::scaled(1.0);
        if COUNTED.swap(true, Ordering::Relaxed) { return None; }
        let at = (*((workspace + EXTRA) as *const u64) + 0x10) as *mut f32;
        let before = at.replace(*at + h);
        Some(Counted(at, before))
    }
}
impl Drop for Counted { fn drop(&mut self) { unsafe { *self.0 = self.1; } COUNTED.store(false, Ordering::Relaxed); } }

unsafe extern "C-unwind" fn rail(workspace: u64, window: u64, app: u64) -> f32 {
    let original: unsafe extern "C-unwind" fn(u64, u64, u64) -> f32 = std::mem::transmute(RAIL_ORIGINAL.load(Ordering::Relaxed) as usize);
    let _counted = Counted::new(workspace);
    original(workspace, window, app)
}

/// `out` is x8, and `original` says whose.
unsafe extern "C-unwind" fn counted(workspace: u64, b: u64, c: u64, d: u64, e: u64, out: u64, original: *const AtomicU64) {
    let _counted = Counted::new(workspace);
    with_out(workspace, b, c, d, e, out, (*original).load(Ordering::Relaxed));
}
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C-unwind" fn with_out(a: u64, b: u64, c: u64, d: u64, e: u64, out: u64, call: u64) { std::arch::naked_asm!("mov x8, x5", "br x6") }
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C-unwind" fn list() {
    std::arch::naked_asm!("mov x5, x8", "adrp x6, {o}@PAGE", "add x6, x6, {o}@PAGEOFF", "b {f}", o = sym LIST_ORIGINAL, f = sym counted)
}
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C-unwind" fn notice() {
    std::arch::naked_asm!("mov x5, x8", "adrp x6, {o}@PAGE", "add x6, x6, {o}@PAGEOFF", "b {f}", o = sym NOTICE_ORIGINAL, f = sym counted)
}
#[cfg(not(target_arch = "aarch64"))]
unsafe extern "C-unwind" fn with_out(_: u64, _: u64, _: u64, _: u64, _: u64, _: u64, _: u64) {}
#[cfg(not(target_arch = "aarch64"))]
unsafe extern "C-unwind" fn list() {}
#[cfg(not(target_arch = "aarch64"))]
unsafe extern "C-unwind" fn notice() {}

/// How high the player is now; `None` without one.
fn room() -> Option<f32> {
    if !on(&ON) || !crate::panel::ready() || !ui::enabled() { return None; }
    if let Some(account) = crate::gateway::screen_account() && ACCOUNT.load(Ordering::Relaxed) != account {
        forget_all(account);
        ask_state();
    }
    let p = player()?;
    Some(height(unsafe { crate::panel::scaled(1.0) }, p.track.as_ref().and_then(big_cover).map(|c| c.1), buttons_shown()))
}

fn buttons_shown() -> bool { !on(&HOVER) || on(&INSIDE) }

/// The cover over the whole width, while it is enlarged.
fn big_cover(t: &Track) -> Option<(f32, f32)> {
    let image = t.image.as_ref().filter(|_| on(&EXPANDED))?;
    let width = lock(&ROOM)[2] - 2.0 * PADDING * unsafe { crate::panel::scaled(1.0) };
    (width > 0.0).then(|| (width, width * image.height as f32 / image.width as f32))
}

/// Vencord's sizes: 12 around; the song; 8, the bar, 14 (over the times); the buttons; a line.
const PADDING: f32 = 12.0;
const SONG: f32 = 48.0;
const BAR: f32 = 24.0;
const BUTTON: f32 = 32.0;
fn height(zoom: f32, cover: Option<f32>, buttons: bool) -> f32 {
    cover.unwrap_or(SONG * zoom) + (2.0 * PADDING + 8.0 + BAR + 14.0 + if buttons { BUTTON } else { 0.0 } + 1.0) * zoom
}

/// What reacts to the mouse. An artist is [`ARTISTS`] and its place.
mod part {
    pub const ROOT: u64 = 1;
    pub const COVER: u64 = 2;
    pub const NAME: u64 = 3;
    pub const ALBUM: u64 = 4;
    pub const SEEK: u64 = 5;
    pub const SHUFFLE: u64 = 6;
    pub const PREVIOUS: u64 = 7;
    pub const PLAY: u64 = 8;
    pub const NEXT: u64 = 9;
    pub const REPEAT: u64 = 10;
    pub const ARTISTS: u64 = 100;
}

const PLAY_ICON: &str = "M8 6.82v10.36c0 .79.87 1.27 1.54.84l8.14-5.18c.62-.39.62-1.29 0-1.69L9.54 5.98C8.87 5.55 8 6.03 8 6.82z";
const PAUSE_ICON: &str = "M8 19c1.1 0 2-.9 2-2V7c0-1.1-.9-2-2-2s-2 .9-2 2v10c0 1.1.9 2 2 2zm6-12v10c0 1.1.9 2 2 2s2-.9 2-2V7c0-1.1-.9-2-2-2s-2 .9-2 2z";
const PREVIOUS_ICON: &str = "M7 6c.55 0 1 .45 1 1v10c0 .55-.45 1-1 1s-1-.45-1-1V7c0-.55.45-1 1-1zm3.66 6.82l5.77 4.07c.66.47 1.58-.01 1.58-.82V7.93c0-.81-.91-1.28-1.58-.82l-5.77 4.07c-.57.4-.57 1.24 0 1.64z";
const NEXT_ICON: &str = "M7.58 16.89l5.77-4.07c.56-.4.56-1.24 0-1.63L7.58 7.11C6.91 6.65 6 7.12 6 7.93v8.14c0 .81.91 1.28 1.58.82zM16 7v10c0 .55.45 1 1 1s1-.45 1-1V7c0-.55-.45-1-1-1s-1 .45-1 1z";
const REPEAT_ICON: &str = "M7 7h10v1.79c0 .45.54.67.85.35l2.79-2.79c.2-.2.2-.51 0-.71l-2.79-2.79c-.31-.31-.85-.09-.85.36V5H6c-.55 0-1 .45-1 1v4c0 .55.45 1 1 1s1-.45 1-1V7zm10 10H7v-1.79c0-.45-.54-.67-.85-.35l-2.79 2.79c-.2.2-.2.51 0 .71l2.79 2.79c.31.31.85.09.85-.36V19h11c.55 0 1-.45 1-1v-4c0-.55-.45-1-1-1s-1 .45-1 1v3z";
const SHUFFLE_ICON: &str = "M10.59 9.17L6.12 4.7c-.39-.39-1.02-.39-1.41 0-.39.39-.39 1.02 0 1.41l4.46 4.46 1.42-1.4zm4.76-4.32l1.19 1.19L4.7 17.88c-.39.39-.39 1.02 0 1.41.39.39 1.02.39 1.41 0L17.96 7.46l1.19 1.19c.31.31.85.09.85-.36V4.5c0-.28-.22-.5-.5-.5h-3.79c-.45 0-.67.54-.36.85zm-.52 8.56l-1.41 1.41 3.13 3.13-1.2 1.2c-.31.31-.09.85.36.85h3.79c.28 0 .5-.22.5-.5v-3.79c0-.45-.54-.67-.85-.35l-1.19 1.19-3.13-3.14z";

const WHITE: ui::Color = ui::Color(0.0, 0.0, 1.0, 1.0);
const GREY: ui::Color = ui::Color(0.0, 0.0, 0.7, 1.0);
/// Spotify's #1db954, this see-through.
fn green(alpha: f32) -> ui::Color { ui::Color(0.3912, 0.7290, 0.4196, alpha) }

static TABLE: Table = Table::new(draw);
static DOWN: VTable = VTable::new(down);
static UP: VTable = VTable::new(up);
static MOVED: VTable = VTable::new(moved);

unsafe extern "C-unwind" fn draw(_: *const Picture, window: u64, app: u64) -> crate::settings_page::Element {
    let mut root = ui::div();
    ui::style(&mut root).cover();
    // The view being drawn, so that it can be told alone when the time changes.
    let view = word(window + VIEWS + 8).filter(|n| (1..256).contains(n)).and_then(|n| word(word(window + VIEWS)? + 8 * (n - 1)));
    VIEW.store(view.unwrap_or(0), Ordering::Relaxed);
    WINDOW.store(window, Ordering::Relaxed);
    APP.store(app, Ordering::Relaxed);
    DRAWS.fetch_add(1, Ordering::Relaxed);
    if let Ok(Some(inside)) = catch_unwind(AssertUnwindSafe(|| whole(&player()?, app))) {
        ui::add_div(&mut root, inside);
        react(&mut root, part::ROOT);
    }
    ui::finish(root)
}

/// Gives a box the three listeners, each told which `part` it is.
unsafe fn react(div: &mut ui::Div, part: u64) {
    unsafe extern "C" { fn malloc(n: usize) -> *mut std::ffi::c_void; }
    for (list, table) in [(crate::better_role_context::MOUSE_DOWN, &DOWN), (MOUSE_UP, &UP), (MOUSE_MOVE, &MOVED)] {
        // The system's memory: Discord frees it with the listener.
        let data = malloc(8) as *mut u64;
        if data.is_null() { continue; }
        data.write(part);
        press::listen_in(div, list, data, table);
    }
}

fn hot(part: u64) -> bool { HOT.load(Ordering::Relaxed) == part }

unsafe fn space(parent: &mut ui::Div, px: f32) {
    let mut s = ui::div();
    ui::style(&mut s).height(px).keep_size();
    ui::add_div(parent, s);
}

unsafe fn whole(p: &Player, app: u64) -> Option<ui::Div> {
    let (z, t) = (crate::panel::scaled(1.0), p.track.as_ref()?);
    let mut all = ui::div();
    ui::style(&mut all).cover().flex_column().padding(PADDING * z).radius(8.0 * z).background(themed("background-surface-high", ui::Color(0.0, 0.0, 0.15, 1.0)));
    match big_cover(t) {
        Some((w, h)) => ui::add_div(&mut all, cover(t, w, h, z, app)),
        None => ui::add_div(&mut all, song(t, z, app)),
    }
    space(&mut all, 8.0 * z);
    ui::add_div(&mut all, seek_bar(p, t, z));
    if buttons_shown() {
        space(&mut all, 14.0 * z);
        ui::add_div(&mut all, buttons(p, z, app));
    }
    let mut line = ui::div();
    ui::style(&mut line).absolute().bottom(0.0).left(0.0).right(0.0).height(z).background(themed("border-subtle", ui::Color(0.0, 0.0, 1.0, 0.12)));
    ui::add_div(&mut all, line);
    Some(all)
}

unsafe fn cover(t: &Track, w: f32, h: f32, z: f32, app: u64) -> ui::Div {
    let mut c = ui::div();
    ui::style(&mut c).size(w, h).keep_size().pointing_hand();
    if let Some(i) = &t.image { ui::add_picture_at(&mut c, crate::translation_row::string(&i.url), (w, h), (0.0, 0.0), 3.0 * z, app); }
    if hot(part::COVER) {
        let mut light = ui::div();
        ui::style(&mut light).cover().radius(3.0 * z).background(ui::Color(0.0, 0.0, 1.0, 0.1));
        ui::add_div(&mut c, light);
    }
    react(&mut c, part::COVER);
    c
}

/// A name that opens what it names: underlined under the mouse.
unsafe fn name(text: &str, part: Option<u64>, size: f32, bold: bool) -> ui::Div {
    let mut n = ui::div();
    let s = ui::style(&mut n);
    s.one_line().text_size(size).line_height(size * 1.25).text_color(themed("text-strong", WHITE));
    if bold { s.bold(); }
    if let Some(part) = part {
        s.pointing_hand();
        if hot(part) { s.underline(1.0); }
        react(&mut n, part);
    }
    ui::add_text(&mut n, shown(text));
    n
}

unsafe fn song(t: &Track, z: f32, app: u64) -> ui::Div {
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().gap(8.0 * z).width_fraction(1.0).height(SONG * z).keep_size();
    if let Some(i) = &t.image {
        let h = SONG * 0.9 * z;
        ui::add_div(&mut row, cover(t, h * i.width as f32 / i.height as f32, h, z, app));
    }
    let mut titles = ui::div();
    ui::style(&mut titles).grow().can_shrink().flex_column().justify_center().cut_off_sides();
    let mut title = name(&t.name, t.id.as_ref().map(|_| part::NAME), 14.0 * z, true);
    ui::style(&mut title).width_fraction(1.0);
    ui::add_div(&mut titles, title);
    if !t.artists.is_empty() {
        let mut artists = ui::div();
        ui::style(&mut artists).flex_row().width_fraction(1.0).cut_off_sides();
        for (i, a) in t.artists.iter().enumerate() {
            let last = i + 1 == t.artists.len();
            let mut one = name(&a.name, a.id.as_ref().map(|_| part::ARTISTS + i as u64), 12.0 * z, false);
            // The last one is cut short with an ellipsis, the row does the rest.
            if last { ui::style(&mut one).can_shrink(); } else { ui::style(&mut one).keep_size(); }
            ui::add_div(&mut artists, one);
            if last { continue; }
            let mut comma = ui::div();
            ui::style(&mut comma).keep_size().text_size(12.0 * z).line_height(15.0 * z).text_color(themed("text-default", GREY));
            ui::add_text(&mut comma, ",\u{a0}");
            ui::add_div(&mut artists, comma);
        }
        ui::add_div(&mut titles, artists);
    }
    if !t.album.name.is_empty() {
        // As wide as its name, not as the row.
        let mut row = ui::div();
        ui::style(&mut row).flex_row().width_fraction(1.0);
        let mut album = name(&t.album.name, t.album.id.as_ref().map(|_| part::ALBUM), 12.0 * z, false);
        ui::style(&mut album).can_shrink();
        ui::add_div(&mut row, album);
        ui::add_div(&mut titles, row);
    }
    ui::add_div(&mut row, titles);
    row
}

unsafe fn seek_bar(p: &Player, t: &Track, z: f32) -> ui::Div {
    let dragged = *lock(&DRAGGED);
    let at = dragged.unwrap_or_else(|| p.position(Instant::now()));
    let share = if t.duration == 0 { 0.0 } else { (at as f64 / t.duration as f64).min(1.0) as f32 };
    let lit = hot(part::SEEK) || dragged.is_some();
    let active = themed("interactive-icon-active", WHITE);
    let mut all = ui::div();
    ui::style(&mut all).width_fraction(1.0).height(BAR * z).keep_size();
    let bar = |parent: &mut ui::Div, share: f32, colour: ui::Color| {
        let mut b = ui::div();
        ui::style(&mut b).absolute().top(10.0 * z).left(0.0).height(3.0 * z).width_fraction(share).radius(1.5 * z).background(colour);
        ui::add_div(parent, b);
    };
    bar(&mut all, 1.0, themed("slider-track-background", ui::Color(0.0, 0.0, 1.0, 0.24)));
    bar(&mut all, share, if lit { green(1.0) } else { active });
    if lit {
        let mut to = ui::div();
        ui::style(&mut to).absolute().top(3.5 * z).left(0.0).height(16.0 * z).width_fraction(share);
        let mut grabber = ui::div();
        ui::style(&mut grabber).absolute().top(0.0).right(-8.0 * z).size(16.0 * z, 16.0 * z).radius(8.0 * z).background(active).border(1.0, themed("interactive-icon-default", GREY));
        ui::add_div(&mut to, grabber);
        ui::add_div(&mut all, to);
    }
    for (ms, right) in [(at, false), (t.duration, true)] {
        let mut time = ui::div();
        let s = ui::style(&mut time);
        s.absolute().top(18.0 * z).mono().medium().text_size(12.0 * z).line_height(16.0 * z).text_color(themed("text-default", GREY));
        if right { s.right(0.0); } else { s.left(0.0); }
        ui::add_text(&mut time, shown(&format_duration(ms / 1000, false)));
        ui::add_div(&mut all, time);
    }
    let mut over = ui::div();
    ui::style(&mut over).cover().pointing_hand();
    react(&mut over, part::SEEK);
    ui::add_div(&mut all, over);
    all
}

unsafe fn buttons(p: &Player, z: f32, app: u64) -> ui::Div {
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().justify_center().gap(4.0 * z).width_fraction(1.0).height(BUTTON * z).keep_size();
    for (part, icon, size, active) in [
        (part::SHUFFLE, SHUFFLE_ICON, 22.0, p.shuffle), (part::PREVIOUS, PREVIOUS_ICON, 24.0, false),
        (part::PLAY, if p.playing { PAUSE_ICON } else { PLAY_ICON }, 24.0, false),
        (part::NEXT, NEXT_ICON, 24.0, false), (part::REPEAT, REPEAT_ICON, 22.0, p.repeat != Repeat::Off),
    ] {
        let hot = hot(part);
        let colour = if hot { "interactive-icon-hover" } else { "interactive-icon-default" };
        let mut b = ui::div();
        let s = ui::style(&mut b);
        s.flex_row().center().justify_center().size(BUTTON * z, BUTTON * z).keep_size().radius(8.0 * z).pointing_hand();
        if active { s.background(green(if hot { 0.2 } else { 0.1 })); }
        else if hot { s.background(themed("background-mod-strong", ui::Color(0.0, 0.0, 1.0, 0.12))); }
        let look = Look::Icon { view_box: [0.0, 0.0, 24.0, 24.0], width: size * z, height: size * z, paths: vec![(icon, Colour::Theme(colour))] };
        ui::add_div(&mut b, crate::name_extras::build_div(&Extra { look, tooltip: None, gap_before: 0.0, gap_after: 0.0 }, app));
        if part == part::REPEAT && p.repeat == Repeat::Track {
            let mut one = ui::div();
            ui::style(&mut one).cover().flex_row().center().justify_center().text_size(9.33 * z).line_height(12.0 * z).text_color(themed(colour, GREY));
            ui::add_text(&mut one, "1");
            ui::add_div(&mut b, one);
        }
        react(&mut b, part);
        ui::add_div(&mut row, b);
    }
    row
}

// ------------------------------------------------------------------ the mouse

/// Where a listener's element is in the window: left, top, width, height.
fn bounds(hitbox: u64) -> Option<[f32; 4]> {
    let b = vinny_hook::inline::safe_read(hitbox + 8, 16)?;
    let n = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap());
    Some([n(0), n(4), n(8), n(12)])
}

unsafe extern "C-unwind" fn down(data: *const u64, event: u64, phase: u64, hitbox: u64, window: u64, app: u64) {
    if !on(&ON) || phase as u8 != 0 || !press::hovered(hitbox, window) { return; }
    let part = *data;
    let _ = catch_unwind(|| {
        let e = crate::message_click::event(event)?;
        let p = player()?;
        match e.button {
            LEFT => pressed(part, &p, e.x, bounds(hitbox)?),
            crate::better_role_context::RIGHT => menu(part, p.track.as_ref()?, p.volume, window, app, [e.x, e.y]),
            _ => {}
        }
        Some(())
    });
}

fn pressed(part: u64, p: &Player, x: f32, [left, _, width, _]: [f32; 4]) {
    let Some(t) = &p.track else { return };
    match part {
        part::COVER => { EXPANDED.fetch_xor(true, Ordering::Relaxed); redraw_all(); }
        part::SEEK if !p.seeking => { *lock(&DRAGGED) = Some(logic::time_at(x, left, width, t.duration)); redraw(); }
        part::SHUFFLE => send(Ask::Shuffle(!p.shuffle)),
        part::PREVIOUS => match p.previous(on(&RESTART), Instant::now()) { Ask::Seek(to) => seek(to), ask => send(ask) },
        part::PLAY => send(Ask::Playing(!p.playing)),
        part::NEXT => send(Ask::Next),
        part::REPEAT => send(Ask::Repeat(p.repeat.next())),
        _ => if let Some(l) = link(part, t) { open(l.kind, &l.id); },
    }
}

/// Every movement in the window, wherever it is.
unsafe extern "C-unwind" fn moved(data: *const u64, event: u64, phase: u64, hitbox: u64, window: u64, _app: u64) {
    if !on(&ON) || phase as u8 != 0 { return; }
    let (part, over) = (*data, press::hovered(hitbox, window));
    let _ = catch_unwind(|| {
        if part == part::ROOT {
            if over && let Some(now) = bounds(hitbox) {
                let before = std::mem::replace(&mut *lock(&ROOM), now);
                if on(&EXPANDED) && before[2] != now[2] { redraw_all(); }
            }
            if INSIDE.swap(over, Ordering::Relaxed) != over && on(&HOVER) { redraw_all(); }
            return;
        }
        let was = if over { HOT.swap(part, Ordering::Relaxed) != part } else { HOT.compare_exchange(part, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok() };
        if part == part::SEEK && lock(&DRAGGED).is_some() {
            let (Some(x), Some([left, _, width, _])) = (word(event).map(|w| f32::from_bits(w as u32)), bounds(hitbox)) else { return };
            let Some(duration) = player().and_then(|p| p.track).map(|t| t.duration) else { *lock(&DRAGGED) = None; return };
            *lock(&DRAGGED) = Some(logic::time_at(x, left, width, duration));
            return redraw();
        }
        if was { redraw(); }
    });
}

unsafe extern "C-unwind" fn up(data: *const u64, _event: u64, phase: u64, _hitbox: u64, _window: u64, _app: u64) {
    if *data != part::SEEK || phase as u8 != 0 { return; }
    let _ = catch_unwind(|| { let to = lock(&DRAGGED).take(); if let Some(to) = to && on(&ON) { seek(to); redraw(); } });
}

struct Link { what: &'static str, kind: &'static str, name: String, id: String }

/// What a name leads to.
fn link(part: u64, t: &Track) -> Option<Link> {
    let (what, kind, name, id) = match part {
        part::NAME => ("Song", "track", &t.name, &t.id),
        part::ALBUM => ("Album", "album", &t.album.name, &t.album.id),
        _ => { let a = t.artists.get(part.checked_sub(part::ARTISTS)? as usize)?; ("Artist", "artist", &a.name, &a.id) }
    };
    Some(Link { what, kind, name: name.clone(), id: id.clone()? })
}

/// In the browser, or in Spotify with the option or OpenInApp on, as Vencord.
fn open(kind: &str, id: &str) {
    let uris = on(&URIS) || crate::native::plugins().iter().any(|p| p.name == "OpenInApp" && p.enabled);
    let address = logic::address(kind, id, uris);
    if cfg!(test) { return; }
    std::thread::spawn(move || { let _ = std::process::Command::new("/usr/bin/open").arg(address).stderr(std::process::Stdio::null()).status(); });
}

fn copy(text: String) { crate::native::effects(vec![Effect::Copy(text), Effect::Toast("Copied to clipboard!".into())]); }

fn rich(id: &'static str, label: String, icon: u16, act: impl Fn(u64, u64) + 'static) -> Line { Line::Rich(Rich { id, label, icon: Some(icon), act: Rc::new(act) }) }

/// A name's menu.
fn name_lines(l: Link) -> Vec<Line> {
    let Link { what, kind, name, id } = l;
    let address = logic::address(kind, &id, false);
    vec![
        rich("vc-spotify-copy-name", format!("Copy {what} Name"), icons::COPY, move |_, _| copy(name.clone())),
        rich("vc-spotify-copy-link", format!("Copy {what} Link"), icons::LINK, move |_, _| copy(address.clone())),
        rich("vc-spotify-open", format!("Open {what} in Spotify"), icons::OPEN_EXTERNAL, move |_, _| open(kind, &id)),
    ]
}

/// The cover's menu.
fn cover_lines(t: &Track, volume: f32, app: u64) -> Vec<Line> {
    let mut lines = vec![];
    if let Some(id) = t.album.id.clone() { lines.push(rich("open-album", "Open Album".into(), icons::OPEN_EXTERNAL, move |_, _| open("album", &id))); }
    if let Some(i) = t.image.clone() {
        lines.push(rich("view-cover", "View Album Cover".into(), icons::IMAGE, move |window, app| {
            if !unsafe { crate::image_viewer::open(window, app, &i.url, &i.url, i.width, Some(i.height)) } { crate::log("SpotifyControls: the cover couldn't be shown"); }
        }));
    }
    lines.push(Line::Drawn(Rc::new(move || unsafe { slider(app, volume) })));
    lines
}

fn menu(part: u64, t: &Track, volume: f32, window: u64, app: u64, at: [f32; 2]) {
    let lines = match part { part::COVER => cover_lines(t, volume, app), _ => match link(part, t) { Some(l) => name_lines(l), None => return } };
    if !unsafe { crate::menus::open_at(window, app, at, "vinny-spotify", &lines) } { crate::log("SpotifyControls: the menu couldn't open"); }
}

// ------------------------------------------------------------------ the volume slider

unsafe fn f<F: Copy>(range: Range) -> F { std::mem::transmute_copy(&(BASE.load(Ordering::Relaxed) + range.0)) }

/// A listener without data, as `Box<dyn FnMut>`'s table: drop, size, align, call_once, call_mut.
static HEARD: VTable = VTable::plain(slid as *const ());

/// `(_, event, its table, app) -> stay`. The event: moving or let go; whether it is a range (two
/// values); the value.
unsafe extern "C-unwind" fn slid(_: *const u8, event: *const u32, _: u64, _: u64) -> bool {
    let (range, value) = (*event.add(1) & 1 != 0, f32::from_bits(*event.add(2)));
    if !range && value.is_finite() { let _ = catch_unwind(|| volume(value)); }
    true
}

/// Discord's slider as a menu item's content, from 0 to 100, at `value`.
unsafe fn slider(app: u64, value: f32) -> Option<[u64; 2]> {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 { return None; }
    #[repr(C)]
    struct Content { label: [u64; 3], name: &'static str, slider: [u64; 4] }
    const _: () = assert!(size_of::<Content>() == 0x48);
    let slider = f::<unsafe extern "C-unwind" fn(u64, *const f32) -> [u64; 4]>(SLIDER)(app, &value);
    // No data: the pointer is only aligned, and nothing is freed.
    let listener = [SLIDER_EVENT[0], SLIDER_EVENT[1], 8, &raw const HEARD as u64];
    let subscription = f::<unsafe extern "C-unwind" fn(u64, u32, u32, *const [u64; 4]) -> [u64; 2]>(SUBSCRIBE)(app, slider[0] as u32, (slider[0] >> 32) as u32, &listener);
    f::<unsafe extern "C-unwind" fn(u64, u64)>(DETACH)(subscription[0], subscription[1]);
    let content = Content { label: crate::translation_row::string("Volume"), name: "spotify-volume", slider };
    let rc = f::<unsafe extern "C-unwind" fn(*const Content) -> u64>(CONTENT)(&content);
    (rc != 0).then_some([rc, base + CONTENT_TABLE])
}

// ------------------------------------------------------------------

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(r) = [EVENTS, PANEL, RAIL, LIST, NOTICE, SLIDER, SUBSCRIBE, DETACH, CONTENT].into_iter().chain(RELIED).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    [EVENTS, PANEL, RAIL, LIST, NOTICE].into_iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0))
}

/// After `friend_invites.rs` and `menus.rs`.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    if !crate::friend_invites::found() { return Err("no requests can be made".into()); }
    press::prepare(m, slide)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    for (range, new, original) in [(EVENTS, events as *const () as usize, &EVENTS_ORIGINAL), (PANEL, panel as *const () as usize, &PANEL_ORIGINAL),
        (RAIL, rail as *const () as usize, &RAIL_ORIGINAL), (LIST, list as *const () as usize, &LIST_ORIGINAL), (NOTICE, notice as *const () as usize, &NOTICE_ORIGINAL)] {
        // SAFETY: the hashes say these are the functions the arguments were read from.
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, new)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn track() -> Track {
        let mut p = Player::default();
        p.state(&json!({"item": {"id": "t", "name": "Song", "duration_ms": 1000, "album": {"id": "a", "name": "Album", "images": [{"url": "https://x/1"}]},
            "artists": [{"id": "b", "name": "One"}, {"name": "Local"}]}}), Instant::now());
        p.track.unwrap()
    }
    fn labels(lines: &[Line]) -> Vec<String> { lines.iter().map(|l| match l { Line::Rich(r) => format!("{} {}", r.id, r.label), Line::Drawn(_) => "slider".into(), _ => "?".into() }).collect() }

    #[test]
    fn menus_are_vencords() {
        let t = track();
        assert_eq!(labels(&cover_lines(&t, 1.0, 0)), ["open-album Open Album", "view-cover View Album Cover", "slider"]);
        assert_eq!(labels(&name_lines(link(part::ARTISTS, &t).unwrap())), ["vc-spotify-copy-name Copy Artist Name", "vc-spotify-copy-link Copy Artist Link", "vc-spotify-open Open Artist in Spotify"]);
        assert_eq!([part::NAME, part::ALBUM].map(|p| link(p, &t).unwrap().kind), ["track", "album"]);
        assert!([part::ARTISTS + 1, part::ARTISTS + 2, part::ROOT, part::PLAY].iter().all(|p| link(*p, &t).is_none()), "without an id, or no name at all");
    }

    #[test]
    fn an_account_without_spotify_shows_nobody_elses() {
        let plays = || heard(logic::Event { account: Some("another".into()), what: What::State(json!({"item": null})) });
        forget_all(1);
        *lock(&NONE) = Some(Instant::now());
        plays();
        assert!(lock(&PLAYER).is_none());
        // Another account came on screen: not known yet.
        forget_all(2);
        plays();
        assert!(lock(&PLAYER).is_some());
        forget_all(0);
    }

    #[test]
    fn it_is_as_high_as_vencords() {
        assert_eq!((height(1.0, None, true), height(1.0, None, false), height(2.0, Some(100.0), true)), (151.0, 119.0, 306.0));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
