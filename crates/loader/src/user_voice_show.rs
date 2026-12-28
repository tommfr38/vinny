//! UserVoiceShow: a speaker beside the name of whoever is in a voice channel. A click opens the
//! channel, a double click joins it (Vencord's UserVoiceShow).
//!
//! Research: `vault/Research/UserVoiceShow.md`.
//!
//! Stable 2.0.102170 [V]. The places are other modules': member lists and DMs (`member_rows.rs`),
//! profiles (`profile_badges.rs`), chat (`name_line.rs`). Only the friends list has a hook here:
//! [`ACTIONS`] adds a friend's "Message" button to the box of buttons; the speaker goes in before it.
//!
//! Who is in voice comes from Discord's cache. A draw may not take its lock, so a thread of Vinny's
//! reads it, after the events that can change it. Nothing is sent. No name or id is logged (D15).

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use vinny_hook::inline::safe_read;

use crate::composer::themed;
use crate::emoji_facts::{word, shared_text, ChannelOf, Location, Lock, Locked, Unlock, CHANNEL, CHANNELS, LOCK, PERMISSIONS, UNLOCK};
use crate::message_row::{self as row, f, Range};
use crate::name_extras::{self, ChatName, Colour, Extra, Look, Picture, Table};
use crate::name_facts::{name, DISPLAY_NAME, USERNAME, USERS};
use crate::settings_page::Element;
use crate::ui;
use crate::who_reacted::{PICTURE, USER};

/// `(&box of buttons moved in, &[flag, &user, ..]) -> box`: a friend's "Message" button. Replaced.
const ACTIONS: Range = (0x1e385dc, 0x1e38a0c, 0xb4c91b4ea15f6bd2);
/// Relied on: its only caller, a row of the friends list.
const FRIEND: Range = (0x1e97c24, 0x1ea4f78, 0xade17aa21954c5e7);
/// `(name, name, app, boxed function, its table, 1, what runs without a workspace)`, as `mutual_groups.rs`.
const IN_WORKSPACE: Range = (0x7002870, 0x70028a0, 0xa1d6efbfcc0ea958);
const SKIPPED: Range = (0x19e19b80, 0, 0);
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
/// `(workspace, channel, whether to join, window, &cx)`: opens a channel.
const OPEN: Range = (0x6fb9d48, 0x6fba07c, 0xcb9a22a22a983448);
const CALLED: [Range; 9] = [LOCK, UNLOCK, CHANNEL, PERMISSIONS, USER, PICTURE, IN_WORKSPACE, ALLOC, OPEN];

/// In a channel's record.
const NAME: usize = 0x60;
const KIND: usize = 0xbc;
const STAGE: u16 = 13;
const VIEW_CHANNEL: u64 = 1 << 10;
const CONNECT: u64 = 1 << 20;

static LIST: AtomicBool = AtomicBool::new(false);
static PROFILES: AtomicBool = AtomicBool::new(false);
static MESSAGES: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
static ACTIONS_WAS: AtomicU64 = AtomicU64::new(0);
static HERE: Location = Location::of(b"vinny/user_voice_show.rs\0");

fn on() -> bool { [&LIST, &PROFILES, &MESSAGES].iter().any(|o| o.load(Ordering::Relaxed)) }
pub fn set_list(on: bool) { switch(&LIST, on) }
pub fn set_profiles(on: bool) { switch(&PROFILES, on) }
pub fn set_messages(on: bool) { switch(&MESSAGES, on) }
pub fn wants_list() -> bool { LIST.load(Ordering::Relaxed) }
pub fn wants_profiles() -> bool { PROFILES.load(Ordering::Relaxed) }

fn switch(which: &AtomicBool, now: bool) {
    if which.swap(now, Ordering::Relaxed) == now { return; }
    look_again(Duration::ZERO);
    crate::platform_status::redraw();
}

// ------------------------------------------------------------------ who is in voice

/// A channel with somebody in it.
#[derive(Debug, PartialEq)]
struct Room {
    channel: u64, name: Option<String>, stage: bool, private: bool,
    /// Your permission bits there.
    bits: u64,
    /// Everybody in it, sorted, and the first of them with what they are called and their picture's address.
    all: Vec<u64>, people: Vec<(String, Option<String>)>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Icon { Speaker, Locked, Muted, Deaf }
#[derive(Clone, Debug, PartialEq)]
struct Voice { room: Arc<Room>, mute: bool, deaf: bool }

impl Room {
    fn hidden(&self) -> bool { !self.private && self.bits & VIEW_CHANNEL == 0 }
    fn locked(&self) -> bool { !self.private && self.bits & (VIEW_CHANNEL | CONNECT) != VIEW_CHANNEL | CONNECT }
    fn heading(&self) -> &'static str {
        match (self.hidden(), self.stage) { (false, _) => "In Voice Chat", (_, false) => "In a hidden voice channel", _ => "In a hidden stage channel" }
    }
}
impl Voice {
    fn icon(&self) -> Icon {
        if self.room.locked() { Icon::Locked } else if self.deaf { Icon::Deaf } else if self.mute { Icon::Muted } else { Icon::Speaker }
    }
}

#[derive(Default)]
struct State {
    /// Whose Discord this is of, and who is in voice there.
    account: u64,
    voices: HashMap<u64, Voice>,
    /// When to read the cache again.
    due: Option<Instant>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();
/// An event is seen before Discord applies it.
const AFTER_EVENT: Duration = Duration::from_millis(250);
/// Vencord's most in a tooltip.
const MOST: usize = 13;

fn state() -> MutexGuard<'static, Option<State>> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }

fn look_again(wait: Duration) {
    let mut s = state();
    let s = s.get_or_insert_default();
    let at = Instant::now() + wait;
    if s.due.is_none_or(|due| due > at) { s.due = Some(at); }
    WAKE.notify_one();
}

/// An event came. On the vinny thread.
pub fn seen(event: &str) {
    if on() && matches!(event, "READY" | "READY_SUPPLEMENTAL" | "VOICE_STATE_UPDATE" | "PASSIVE_UPDATE_V2" | "GUILD_CREATE" | "GUILD_DELETE" | "CALL_CREATE" | "CALL_UPDATE" | "CALL_DELETE"
        | "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "CHANNEL_DELETE" | "GUILD_ROLE_UPDATE") { look_again(AFTER_EVENT); }
}

/// For draws.
fn of(user: u64) -> Option<Voice> {
    if !READY.load(Ordering::Relaxed) || user == 0 { return None; }
    let account = crate::gateway::screen_account()?;
    let voice = {
        let s = state();
        let s = s.as_ref()?;
        if s.account == account { s.voices.get(&user).cloned() } else { WAKE.notify_one(); None }
    }?;
    (!voice.room.hidden() || crate::hidden_channels::wanted().is_some()).then_some(voice)
}

fn work() {
    loop {
        let mut s = state();
        loop {
            // The account on screen can change without an event.
            let other = on() && crate::gateway::screen_account().is_some_and(|a| s.as_ref().is_none_or(|s| s.account != a));
            match s.as_ref().and_then(|s| s.due).map(|at| at.saturating_duration_since(Instant::now())) {
                _ if other => break,
                Some(Duration::ZERO) => break,
                Some(left) => s = WAKE.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0,
                None if on() => s = WAKE.wait_timeout(s, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0,
                None => s = WAKE.wait(s).unwrap_or_else(|e| e.into_inner()),
            }
        }
        s.get_or_insert_default().due = None;
        drop(s);
        if !on() { *state() = None; continue; }
        let Some(account) = crate::gateway::screen_account() else { std::thread::sleep(AFTER_EVENT); look_again(AFTER_EVENT); continue };
        let voices = catch_unwind(|| crate::forget::with_client(account, 0, |client| look(client as u64)).flatten()).ok().flatten();
        // No client yet: again soon.
        let Some(voices) = voices else { std::thread::sleep(AFTER_EVENT); look_again(AFTER_EVENT); continue };
        let changed = {
            let mut s = state();
            let s = s.get_or_insert_default();
            let changed = s.account != account || s.voices != voices;
            (s.account, s.voices) = (account, voices);
            changed
        };
        if changed { crate::platform_status::redraw(); }
    }
}

/// Asks Discord's cache. On Vinny's own thread, which holds no lock of Discord's.
fn look(client: u64) -> Option<HashMap<u64, Voice>> {
    struct Found { server: Option<u64>, room: Room, first: Vec<u64> }
    let cache = crate::cached_messages::cache_of(client)?;
    let (states, mut rooms) = unsafe {
        // SAFETY: Discord's functions, checked by `install`; `client` is alive while this runs.
        let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
        let cache = locked.cache();
        let states = crate::stream_preview::all_voices(cache);
        let mut rooms: HashMap<u64, Found> = HashMap::new();
        for s in &states {
            let found = rooms.entry(s.channel).or_insert_with(|| Found {
                server: s.server, first: vec![],
                room: Room { channel: 0, name: None, stage: false, private: s.server.is_none(), bits: 0, all: vec![], people: vec![] },
            });
            found.room.all.push(s.user);
        }
        rooms.retain(|channel, found| {
            let at = f::<ChannelOf>(CHANNEL)(cache + CHANNELS, channel);
            let Some(r) = (at != 0).then(|| safe_read(at, KIND + 2)).flatten() else { return false };
            let room = &mut found.room;
            room.channel = *channel;
            room.name = word(&r, NAME).zip(word(&r, NAME + 8)).and_then(|(at, len)| shared_text(at, len, 1 << 10)).filter(|n| !n.is_empty());
            room.stage = u16::from_le_bytes([r[KIND], r[KIND + 1]]) == STAGE;
            room.bits = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(PERMISSIONS)(cache, *channel);
            room.all.sort_unstable();
            let user = |id: &u64| f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(cache + USERS, id);
            for id in &room.all {
                if found.first.len() == MOST { break; }
                let at = user(id);
                if at == 0 { continue; }
                let Some(called) = name(at + DISPLAY_NAME).or_else(|| name(at + USERNAME)) else { continue };
                found.first.push(*id);
                room.people.push((called, None));
            }
            true
        });
        (states, rooms)
    };
    // SAFETY: as above. It locks the cache itself.
    for found in rooms.values_mut() {
        for (person, id) in found.room.people.iter_mut().zip(&found.first) { person.1 = unsafe { crate::who_reacted::picture(client, found.server, *id) }; }
    }
    let rooms: HashMap<u64, Arc<Room>> = rooms.into_iter().map(|(id, found)| (id, Arc::new(found.room))).collect();
    let mut voices = HashMap::new();
    for s in states {
        let Some(room) = rooms.get(&s.channel) else { continue };
        voices.entry(s.user).or_insert(Voice { room: room.clone(), mute: s.mute, deaf: s.deaf });
    }
    Some(voices)
}

// ------------------------------------------------------------------ what is drawn

// Vencord's pictures. In the lock's, its opening runs the other way round, so that it stays open without `evenodd`.
const SPEAKER: &[&str] = &["M12 3a1 1 0 0 0-1-1h-.06a1 1 0 0 0-.74.32L5.92 7H3a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h2.92l4.28 4.68a1 1 0 0 0 .74.32H11a1 1 0 0 0 1-1V3ZM15.1 20.75c-.58.14-1.1-.33-1.1-.92v-.03c0-.5.37-.92.85-1.05a7 7 0 0 0 0-13.5A1.11 1.11 0 0 1 14 4.2v-.03c0-.6.52-1.06 1.1-.92a9 9 0 0 1 0 17.5Z", "M15.16 16.51c-.57.28-1.16-.2-1.16-.83v-.14c0-.43.28-.8.63-1.02a3 3 0 0 0 0-5.04c-.35-.23-.63-.6-.63-1.02v-.14c0-.63.59-1.1 1.16-.83a5 5 0 0 1 0 9.02Z"];
const LOCKED: &[&str] = &["M16 4h.5v-.5a2.5 2.5 0 0 1 5 0V4h.5a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-6a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1ZM20 3.5a1 1 0 1 0-2 0V4h2v-.5Z", "M11 2a1 1 0 0 1 1 1v18a1 1 0 0 1-1 1h-.06a1 1 0 0 1-.74-.32L5.92 17H3a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1h2.92l4.28-4.68a1 1 0 0 1 .74-.32H11ZM20.5 12c-.28 0-.5.22-.52.5a7 7 0 0 1-5.13 6.25c-.48.13-.85.55-.85 1.05v.03c0 .6.52 1.06 1.1.92a9 9 0 0 0 6.89-8.25.48.48 0 0 0-.49-.5h-1ZM16.5 12c-.28 0-.5.23-.54.5a3 3 0 0 1-1.33 2.02c-.35.23-.63.6-.63 1.02v.14c0 .63.59 1.1 1.16.83a5 5 0 0 0 2.82-4.01c.02-.28-.2-.5-.48-.5h-1Z"];
const MUTED: &[&str] = &["m2.7 22.7 20-20a1 1 0 0 0-1.4-1.4l-20 20a1 1 0 1 0 1.4 1.4ZM10.8 17.32c-.21.21-.1.58.2.62V20H9a1 1 0 1 0 0 2h6a1 1 0 1 0 0-2h-2v-2.06A8 8 0 0 0 20 10a1 1 0 0 0-2 0c0 1.45-.52 2.79-1.38 3.83l-.02.02A5.99 5.99 0 0 1 12.32 16a.52.52 0 0 0-.34.15l-1.18 1.18ZM15.36 4.52c.15-.15.19-.38.08-.56A4 4 0 0 0 8 6v4c0 .3.03.58.1.86.07.34.49.43.74.18l6.52-6.52ZM5.06 13.98c.16.28.53.31.75.09l.75-.75c.16-.16.19-.4.08-.61A5.97 5.97 0 0 1 6 10a1 1 0 0 0-2 0c0 1.45.39 2.81 1.06 3.98Z"];
const DEAF: &[&str] = &["M22.7 2.7a1 1 0 0 0-1.4-1.4l-20 20a1 1 0 1 0 1.4 1.4l20-20ZM17.06 2.94a.48.48 0 0 0-.11-.77A11 11 0 0 0 2.18 16.94c.14.3.53.35.76.12l3.2-3.2c.25-.25.15-.68-.2-.76a5 5 0 0 0-1.02-.1H3.05a9 9 0 0 1 12.66-9.2c.2.09.44.05.59-.1l.76-.76ZM20.2 8.28a.52.52 0 0 1 .1-.58l.76-.76a.48.48 0 0 1 .77.11 11 11 0 0 1-4.5 14.57c-1.27.71-2.73.23-3.55-.74a3.1 3.1 0 0 1-.17-3.78l1.38-1.97a5 5 0 0 1 4.1-2.13h1.86a9.1 9.1 0 0 0-.75-4.72ZM10.1 17.9c.25-.25.65-.18.74.14a3.1 3.1 0 0 1-.62 2.84 2.85 2.85 0 0 1-3.55.74.16.16 0 0 1-.04-.25l3.48-3.48Z"];

/// After a name in the member list or the DM list.
pub fn in_list(user: u64) -> Vec<Extra> { if wants_list() { extra(user, SMALL) } else { vec![] } }
/// Before the badges of a profile.
pub fn in_profile(user: u64) -> Vec<Extra> { if wants_profiles() { extra(user, SMALL) } else { vec![] } }
/// After a message's author.
pub fn in_chat(name: &ChatName) -> Vec<Extra> { if MESSAGES.load(Ordering::Relaxed) { extra(name.author, LARGE) } else { vec![] } }

const SMALL: f32 = 16.0;
const LARGE: f32 = 20.0;
static TABLE: Table = Table::new(draw);

fn extra(user: u64, size: f32) -> Vec<Extra> {
    let Some(voice) = of(user) else { return vec![] };
    vec![Extra { look: Look::Drawn { number: token(user), width: size, height: size, table: &TABLE }, tooltip: Some(words(&voice.room)), gap_before: 0.0, gap_after: 0.0 }]
}

/// The tooltip where it is Discord's own, which can only be a text.
fn words(room: &Room) -> String {
    let mut lines = vec![room.heading().to_string()];
    lines.extend(room.name.clone());
    if !room.people.is_empty() {
        let mut names = room.people.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", ");
        if room.all.len() > room.people.len() { names += &format!(", +{}", room.all.len() - room.people.len()); }
        lines.push(names);
    }
    lines.join("\n")
}

/// The speaker as a gpui box: it reacts to the mouse.
unsafe extern "C-unwind" fn draw(what: *const Picture, _window: u64, app: u64) -> Element { unsafe {
    let what = *what;
    let made = catch_unwind(AssertUnwindSafe(|| speaker(what.number(), what.width, app)));
    ui::finish(made.unwrap_or_else(|_| ui::div()))
} }

unsafe fn speaker(token: u64, size: f32, app: u64) -> ui::Div { unsafe {
    const GROUP: &str = "vinny-voice-icon";
    let mut button = ui::div();
    ui::style(&mut button).size(size, size).keep_size().pointing_hand();
    let Some(voice) = person(token).and_then(of) else { return button };
    let paths = match voice.icon() { Icon::Speaker => SPEAKER, Icon::Locked => LOCKED, Icon::Muted => MUTED, Icon::Deaf => DEAF };
    let picture = |colour| Extra {
        look: Look::Icon { view_box: [0.0, 0.0, 24.0, 24.0], width: size, height: size, paths: paths.iter().map(|p| (*p, Colour::Theme(colour))).collect() },
        tooltip: None, gap_before: 0.0, gap_after: 0.0,
    };
    ui::add_div(&mut button, name_extras::build_div(&picture("interactive-icon-default"), app));
    if ui::group(&mut button, GROUP) {
        let mut over = ui::div();
        ui::style(&mut over).absolute().top(0.0).left(0.0).opacity(0.0);
        if let Some(shown) = ui::group_hover_style(&mut over, GROUP) { shown.opacity(1.0); }
        ui::add_div(&mut over, name_extras::build_div(&picture("interactive-icon-hover"), app));
        ui::add_div(&mut button, over);
    }
    // It doesn't block the mouse: Discord's box around it shows the tooltip while that is hovered.
    ui::on_press(&mut button, token);
    button
} }

/// [`extra`]'s tooltip for a gpui box: as Vencord's, with pictures.
pub(crate) unsafe fn tip(on: &mut ui::Div, number: u64, zoom: f32, app: u64) { unsafe {
    const GROUP: &str = "vinny-voice-tip";
    let Some(voice) = person(number).and_then(of) else { return };
    if !ui::group(on, GROUP) { return; }
    let room = &voice.room;
    crate::composer::tip_at(on, GROUP, |bubble| {
        ui::style(bubble).flex_column().gap(6.0).bold();
        ui::add_text(bubble, room.heading());
        if let Some(name) = &room.name { ui::add_string(bubble, crate::translation_row::string(name)); }
        let mut people = ui::div();
        ui::style(&mut people).flex_row().center().gap(6.0);
        let icon = Extra {
            look: Look::Icon { view_box: [0.0, 0.0, 24.0, 24.0], width: 18.0, height: 18.0,
                paths: (if room.locked() { LOCKED } else { SPEAKER }).iter().map(|p| (*p, Colour::Theme("text-default"))).collect() },
            tooltip: None, gap_before: 0.0, gap_after: 0.0,
        };
        ui::add_div(&mut people, name_extras::build_div(&icon, app));
        let shown: Vec<&str> = room.people.iter().filter_map(|p| p.1.as_deref()).collect();
        let mut pile = ui::div();
        ui::style(&mut pile).width_kept(14.0 * shown.len().saturating_sub(1) as f32 + 18.0).height(18.0);
        for (i, at) in shown.iter().enumerate() { ui::add_round_picture(&mut pile, crate::translation_row::string(at), 18.0, 14.0 * i as f32, app); }
        ui::add_div(&mut people, pile);
        if room.all.len() > shown.len() { ui::add_string(&mut people, crate::translation_row::string(&format!("+{}", room.all.len() - shown.len()))); }
        ui::add_div(bubble, people);
    }, false, |over| { over.left(-150.0 * zoom).right(-150.0 * zoom).bottom_fraction(1.0).justify_center().padding_bottom(8.0); });
} }

// ------------------------------------------------------------------ the friends list

type ActionsFn = unsafe extern "C-unwind" fn(*mut ui::Div, *const [u64; 7]) -> ui::Div;

/// In place of [`ACTIONS`].
unsafe extern "C-unwind" fn actions(buttons: *mut ui::Div, args: *const [u64; 7]) -> ui::Div { unsafe {
    let theirs: ActionsFn = std::mem::transmute(ACTIONS_WAS.load(Ordering::Relaxed) as usize);
    if wants_list() && ui::enabled() {
        let user = *((*args)[1] as *const u64);
        let ours = catch_unwind(|| {
            let (app, (zoom, _)) = (row::any_app()?, row::scales()?);
            of(user)?;
            let mut round = ui::div();
            ui::style(&mut round).size(36.0 * zoom, 36.0 * zoom).keep_size().flex_row().center().justify_center().radius(18.0 * zoom);
            if let Some(over) = ui::hover_style(&mut round) { over.background(themed("background-mod-subtle", ui::Color(0.0, 0.0, 0.5, 0.2))); }
            ui::add_div(&mut round, speaker(token(user), LARGE * zoom, app));
            tip(&mut round, token(user), zoom, app);
            Some(round)
        });
        if let Ok(Some(ours)) = ours { ui::add_div(&mut *buttons, ours); }
    }
    theirs(buttons, args)
} }

// ------------------------------------------------------------------ presses

/// "UVSH", then the person.
const TAG: u64 = 0x5556_5348_0000_0000;
pub fn owns(action: u64) -> bool { action >> 32 == TAG >> 32 }

static PEOPLE: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);
fn token(user: u64) -> u64 {
    // A user's id is mostly a time: its bits are spread over the half that is kept.
    let token = TAG | user.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
    PEOPLE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(token, user);
    token
}
fn person(token: u64) -> Option<u64> { PEOPLE.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&token).copied() }

/// The last press: on which channel, when, and its number. One with the same channel within
/// macOS's usual double click is its second.
static LAST: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
static PRESS: AtomicU64 = AtomicU64::new(0);
const DOUBLE: Duration = Duration::from_millis(500);
/// Vencord's wait for a second click.
const SINGLE: Duration = Duration::from_millis(250);

fn is_double(last: &mut Option<(u64, Instant)>, channel: u64, now: Instant) -> bool {
    last.replace((channel, now)).is_some_and(|(c, at)| c == channel && now.duration_since(at) <= DOUBLE)
}

pub fn clicked(token: u64, window: u64, app: u64) {
    if !matches!(crate::overlay::pressed_with(), crate::overlay::Button::Left { .. }) { return; }
    // SAFETY: the App of the event being handed out: the row under it isn't clicked.
    unsafe { ((app + crate::dearrow::PROPAGATE) as *mut u8).write(0) };
    let Some(voice) = person(token).and_then(of) else { return };
    let (channel, may) = (voice.room.channel, voice.room.private || voice.room.bits & CONNECT != 0);
    let mine = PRESS.fetch_add(1, Ordering::Relaxed) + 1;
    if is_double(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), channel, Instant::now()) {
        if !may { return crate::member_permissions::toast("You cannot join the user's Voice Channel"); }
        crate::log("UserVoiceShow: a double click joins");
        return unsafe { go(window, app, channel, true) };
    }
    later(window, app, channel, mine, SINGLE, 20);
}

/// On the main queue, where nothing of Discord's is on the stack. Another press cancels it.
fn later(window: u64, app: u64, channel: u64, mine: u64, wait: Duration, left: u32) {
    let work = move || { let _ = catch_unwind(move || {
        if PRESS.load(Ordering::Relaxed) != mine || !on() { return; }
        if crate::window_refresh::is_idle(app, window) {
            crate::log("UserVoiceShow: a click opens the channel");
            unsafe { go(window, app, channel, false) }
        } else if left > 0 { later(window, app, channel, mine, Duration::from_millis(50), left - 1) }
    }); };
    if let Ok(when) = dispatch2::DispatchTime::try_from(wait) { let _ = dispatch2::DispatchQueue::main().after(when, work); }
}

/// A boxed function's table: drop (none), size, align, and what is called.
#[repr(C)]
struct Run { drop: usize, size: usize, align: usize, call: unsafe extern "C-unwind" fn(*const [u64; 2], u64, u64, u64) }
static GO: Run = Run { drop: 0, size: 16, align: 8, call: open };

/// Opens `channel` once Discord is done with the click.
unsafe fn go(window: u64, app: u64, channel: u64, join: bool) { unsafe {
    let Some((_, name)) = crate::review_dialog::session_of(window, app) else { return crate::log("UserVoiceShow: this window has no session") };
    let data = f::<unsafe extern "C-unwind" fn(usize, usize) -> *mut [u64; 2]>(ALLOC)(GO.size, GO.align);
    if data.is_null() { return; }
    data.write([channel, join as u64]);
    f::<unsafe extern "C-unwind" fn(u64, u64, u64, *mut [u64; 2], *const Run, u64, u64)>(IN_WORKSPACE)(name[0], name[1], app, data, &GO, 1, f::<u64>(SKIPPED));
} }

unsafe extern "C-unwind" fn open(what: *const [u64; 2], workspace: u64, window: u64, cx: u64) { unsafe {
    let [channel, join] = *what;
    f::<unsafe extern "C-unwind" fn(u64, u64, u32, u64, u64)>(OPEN)(workspace, channel, join as u32, window, cx);
} }

// ------------------------------------------------------------------ installing

/// Finds what is needed. After the modules whose places it uses. Whether the friends list has it too.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<Result<(), String>, String> {
    if !crate::cached_messages::found() { return Err("Discord's cache can't be read".into()); }
    row::prepare(m, slide, &CALLED)?;
    crate::stream_preview::check(m)?;
    name_extras::prepare(m, slide)?;
    static ONCE: Once = Once::new();
    let mut started = Ok(());
    ONCE.call_once(|| if let Err(e) = std::thread::Builder::new().name("vinny-voices".into()).spawn(work) { started = Err(format!("no thread: {e}")); });
    started?;
    READY.store(true, Ordering::Relaxed);
    if on() { look_again(Duration::ZERO); }
    Ok(friends(m, slide))
}

fn friends(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[ACTIONS, FRIEND])?;
    vinny_hook::points::hookable(m, m.text_base + ACTIONS.0)?;
    // SAFETY: the code there is what the arguments were read from.
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + ACTIONS.0) as usize, actions as *const () as usize)? };
    ACTIONS_WAS.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(bits: u64, private: bool, stage: bool) -> Room { Room { channel: 5, name: Some("lounge".into()), stage, private, bits, all: vec![1, 2, 3], people: vec![("Ann".into(), None), ("Bo".into(), None)] } }
    fn icon(bits: u64, private: bool, mute: bool, deaf: bool) -> Icon { Voice { room: Arc::new(room(bits, private, false)), mute, deaf }.icon() }

    #[test]
    fn the_icon_is_vencords_choice() {
        const ALL: u64 = VIEW_CHANNEL | CONNECT;
        assert_eq!([icon(ALL, false, false, false), icon(ALL, false, true, false), icon(ALL, false, true, true)], [Icon::Speaker, Icon::Muted, Icon::Deaf]);
        assert_eq!([icon(VIEW_CHANNEL, false, true, true), icon(CONNECT, false, false, false)], [Icon::Locked, Icon::Locked], "locked comes first");
        assert_eq!(icon(0, true, false, false), Icon::Speaker, "a call has no permissions");
    }

    #[test]
    fn the_tooltip_says_where_and_who() {
        assert_eq!(words(&room(VIEW_CHANNEL, false, false)), "In Voice Chat\nlounge\nAnn, Bo, +1");
        assert!(words(&room(0, false, true)).starts_with("In a hidden stage channel\n"));
    }

    #[test]
    fn a_second_press_on_the_same_channel_joins() {
        let (mut last, start) = (None, Instant::now());
        let mut at = |channel, ms| is_double(&mut last, channel, start + Duration::from_millis(ms));
        assert_eq!([at(1, 0), at(1, 300), at(2, 400), at(2, 1000)], [false, true, false, false]);
    }

    #[test]
    fn a_press_names_its_person_and_is_nobody_elses() {
        let t = token(80_351_110_224_678_912);
        assert!(owns(t) && person(t) == Some(80_351_110_224_678_912));
        let theirs = [crate::who_reacted::owns, crate::typing_list::owns, crate::dearrow::owns, crate::connections::owns, crate::member_permissions::owns, crate::pin_dms::owns, crate::server_list::owns];
        assert!(theirs.iter().all(|owns| !owns(t)));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain([ACTIONS, FRIEND]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + ACTIONS.0).unwrap();
    }
}
