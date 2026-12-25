//! Vencord's PlatformIndicators: a small picture for each kind of device somebody is on, in the
//! colour of their status there. After names in the member list and the DM list (`member_rows.rs`),
//! after a message's author (`name_extras.rs`) and before the badges of a profile
//! (`profile_badges.rs`).
//!
//! Research: `vault/Research/Name Plugins - Rows.md`.
//!
//! Stable 2.0.102170 [V]. Discord keeps one record a person with their status on each kind of
//! device. A draw may already hold the cache's lock, and Discord ends itself if a thread takes it
//! twice, so a draw only reads the table here; a thread of Vinny's own fills it. It asks for
//! people who are drawn, and again after events that can change a status.
//!
//! Your own devices aren't in that record. They come from the list of your sessions, in READY and
//! `SESSIONS_REPLACE`, as in Vencord. It is followed with the plugin off too: Discord only sends it
//! when it changes. Kept in memory, for each account by itself. No name or id is logged (D15).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use serde_json::Value;
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{Location, Locked, LOCK, UNLOCK};
use crate::message_row::{f, Range};
use crate::name_extras::{ChatName, Colour, Extra, Look};
use crate::who_reacted::USER;

/// `(cache, user) -> &record, or 0`: the one Discord's own "is on a phone" reads.
pub(crate) const RECORD: Range = (0xe157ca0, 0xe157da0, 0x215d4baadf74b728);
/// Relied on: what fills a record, in this order, and the names of its fields.
const FILLS: [Range; 2] = [(0xe736ba0, 0xe737394, 0x3004c4c79b3edf3e), (0xe74c2b4, 0xe74c460, 0xa2563a9c9de7481d)];
/// Relied on: where a user's record says it is a bot.
const USER_JSON: Range = (0xe6b2884, 0xe6b2ba4, 0x6ff9c9c05bc40d26);
/// In a presence record: a status for each of [`PLATFORMS`], [`NONE`] where they aren't on it.
pub(crate) const STATUSES: u64 = 0x10;
pub(crate) const NONE: u8 = 0xff;
const PLATFORMS: [&str; 5] = ["desktop", "mobile", "web", "embedded", "vr"];
const USERS: u64 = 0x3a90;
const USER_BOT: usize = 0x82;

pub const ONLINE: u8 = 0;
const IDLE: u8 = 1;
const DND: u8 = 2;
const OFFLINE: u8 = 3;
const STREAMING: u8 = 4;

/// Somebody's devices, in the order drawn, each with their status there.
pub type Devices = Vec<(Cow<'static, str>, u8)>;

static HERE: Location = Location::of(b"vinny/platform_status.rs\0");
static READY: AtomicBool = AtomicBool::new(false);
static LIST: AtomicBool = AtomicBool::new(false);
static MESSAGES: AtomicBool = AtomicBool::new(false);
static BADGES: AtomicBool = AtomicBool::new(false);
/// Discord's App, from the last DM row or profile drawn.
static APP: AtomicU64 = AtomicU64::new(0);

struct Person { devices: Devices, drawn: Instant, asked: Option<Instant>, due: bool }

#[derive(Default)]
struct Table {
    /// By account and user.
    people: HashMap<(u64, u64), Person>,
    /// Your own devices, by account.
    own: HashMap<u64, Devices>,
    /// Somebody new is drawn.
    ask: bool,
    /// When to ask about everybody again, after an event.
    again: Option<Instant>,
    /// When the windows were last drawn again for an answer.
    redrawn: Option<Instant>,
}

static TABLE: Mutex<Option<Table>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();

/// More than there can be names on screen.
const MOST: usize = 512;
/// The people of one frame are asked about together.
const TOGETHER: Duration = Duration::from_millis(30);
/// An event is seen before Discord applies it, and in a large server they never stop.
const AFTER_EVENT: Duration = Duration::from_millis(500);
/// Until then the windows have been drawn again.
const SETTLED: Duration = Duration::from_secs(2);
/// Asked again when drawn after this long, should an event have been missed.
const OLD: Duration = Duration::from_secs(5);

fn table() -> MutexGuard<'static, Option<Table>> { TABLE.lock().unwrap_or_else(|e| e.into_inner()) }
fn on() -> bool { [&LIST, &MESSAGES, &BADGES].iter().any(|o| o.load(Ordering::Relaxed)) }

pub fn set_list(on: bool) { switch(&LIST, on) }
pub fn set_messages(on: bool) { switch(&MESSAGES, on) }
pub fn set_badges(on: bool) { switch(&BADGES, on) }

fn switch(which: &AtomicBool, now: bool) {
    if which.swap(now, Ordering::Relaxed) == now { return; }
    redraw();
}

/// `app` was seen in a draw.
pub fn drawn_in(app: u64) { APP.store(app, Ordering::Relaxed) }
/// Draws the windows again, with the rows of the member lists made anew: Discord keeps them.
pub fn redraw() {
    let app = match APP.load(Ordering::Relaxed) { 0 => crate::message_row::any_app().unwrap_or(0), app => app };
    crate::window_refresh::rows_soon(app);
}

impl Table {
    /// The devices of `user`, as known now. Whether the thread must be woken.
    fn of(&mut self, account: u64, user: u64, now: Instant) -> (Devices, bool) {
        if account == user { return (self.own.get(&account).cloned().unwrap_or_default(), false); }
        let key = (account, user);
        if self.people.len() >= MOST && !self.people.contains_key(&key)
            && let Some(old) = self.people.iter().min_by_key(|(_, p)| p.drawn).map(|(k, _)| *k) { self.people.remove(&old); }
        let p = self.people.entry(key).or_insert_with(|| Person { devices: vec![], drawn: now, asked: None, due: false });
        p.drawn = now;
        let ask = !p.due && p.asked.is_none_or(|at| now.duration_since(at) >= OLD);
        p.due |= ask;
        self.ask |= ask;
        (p.devices.clone(), ask)
    }

    /// Whom to ask about now, by account. All of them if an event's time has come.
    fn take(&mut self, now: Instant) -> HashMap<u64, Vec<u64>> {
        let all = self.again.is_some_and(|at| at <= now);
        if all {
            self.again = None;
            // Whoever is on screen was drawn since then. The others needn't be followed.
            if let Some(at) = self.redrawn && now.duration_since(at) > SETTLED { self.people.retain(|_, p| p.drawn >= at); }
        }
        self.ask = false;
        let mut out: HashMap<u64, Vec<u64>> = HashMap::new();
        for ((account, user), p) in &mut self.people {
            if !(all || p.due) { continue; }
            (p.due, p.asked) = (false, Some(now));
            out.entry(*account).or_default().push(*user);
        }
        out
    }

    /// True if what is drawn changes.
    fn answered(&mut self, account: u64, answers: Vec<(u64, Devices)>) -> bool {
        let mut changed = false;
        for (user, devices) in answers {
            if let Some(p) = self.people.get_mut(&(account, user)) && p.devices != devices { p.devices = devices; changed = true; }
        }
        changed
    }
}

/// The devices of `user` for the account on screen. For draws.
fn of(user: u64) -> Devices {
    if !READY.load(Ordering::Relaxed) || user == 0 { return vec![]; }
    let Some(account) = crate::gateway::screen_account() else { return vec![] };
    let (devices, wake) = table().get_or_insert_with(Table::default).of(account, user, Instant::now());
    if wake { WAKE.notify_one(); }
    devices
}

/// After a name in the member list or the DM list: smaller there, as in Vencord.
pub fn in_list(user: u64) -> Vec<Extra> { if LIST.load(Ordering::Relaxed) { icons(&of(user), true) } else { vec![] } }
/// Before the badges of a profile.
pub fn in_profile(user: u64) -> Vec<Extra> { if BADGES.load(Ordering::Relaxed) { icons(&of(user), false) } else { vec![] } }
/// After a message's author.
pub fn in_chat(name: &ChatName) -> Vec<Extra> { if MESSAGES.load(Ordering::Relaxed) && !name.bot { icons(&of(name.author), false) } else { vec![] } }
pub fn wants_list() -> bool { LIST.load(Ordering::Relaxed) }
pub fn wants_badges() -> bool { BADGES.load(Ordering::Relaxed) }

// ------------------------------------------------------------------ what is drawn

// Vencord's pictures.
const DESKTOP: &str = "M4 2.5c-1.103 0-2 .897-2 2v11c0 1.104.897 2 2 2h7v2H7v2h10v-2h-4v-2h7c1.103 0 2-.896 2-2v-11c0-1.103-.897-2-2-2H4Zm16 2v9H4v-9h16Z";
const WEB: &str = "M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2Zm-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2v1.93Zm6.9-2.54c-.26-.81-1-1.39-1.9-1.39h-1v-3c0-.55-.45-1-1-1H8v-2h2c.55 0 1-.45 1-1V7h2c1.1 0 2-.9 2-2v-.41c2.93 1.19 5 4.06 5 7.41 0 2.08-.8 3.97-2.1 5.39Z";
const MOBILE: &str = "M 187 0 L 813 0 C 916.277 0 1000 83.723 1000 187 L 1000 1313 C 1000 1416.277 916.277 1500 813 1500 L 187 1500 C 83.723 1500 0 1416.277 0 1313 L 0 187 C 0 83.723 83.723 0 187 0 Z M 125 1000 L 875 1000 L 875 250 L 125 250 Z M 500 1125 C 430.964 1125 375 1180.964 375 1250 C 375 1319.036 430.964 1375 500 1375 C 569.036 1375 625 1319.036 625 1250 C 625 1180.964 569.036 1125 500 1125 Z";
const EMBEDDED: &str = "M3.06 20.4q-1.53 0-2.37-1.065T.06 16.74l1.26-9q.27-1.8 1.605-2.97T6.06 3.6h11.88q1.8 0 3.135 1.17t1.605 2.97l1.26 9q.21 1.53-.63 2.595T20.94 20.4q-.63 0-1.17-.225T18.78 19.5l-2.7-2.7H7.92l-2.7 2.7q-.45.45-.99.675t-1.17.225Zm14.94-7.2q.51 0 .855-.345T19.2 12q0-.51-.345-.855T18 10.8q-.51 0-.855.345T16.8 12q0 .51.345 .855T18 13.2Zm-2.4-3.6q.51 0 .855-.345T16.8 8.4q0-.51-.345-.855T15.6 7.2q-.51 0-.855.345T14.4 8.4q0 .51.345 .855T15.6 9.6ZM6.9 13.2h1.8v-2.1h2.1v-1.8h-2.1v-2.1h-1.8v2.1h-2.1v1.8h2.1v2.1Z";
const VR: &str = "M8.46 8.64a1 1 0 0 1 1 1c0 .44-.3.8-.72.92l-.11.07c-.08.06-.2.19-.2.41a.99.99 0 0 1-.98.86h-.06a1 1 0 0 1-.94-1.05l.02-.32c.05-1.06.92-1.9 1.99-1.9ZM15.55 5a5.5 5.5 0 0 1 5.15 3.67h.3a2 2 0 0 1 2 2v3.18a2 2 0 0 1-2 1.99h-.2A4.54 4.54 0 0 1 16.55 19a4.45 4.45 0 0 1-3.6-1.83 1.2 1.2 0 0 0-1.9 0 4.44 4.44 0 0 1-3.9 1.82 4.54 4.54 0 0 1-3.94-3.15H3a2 2 0 0 1-2-2v-3.18c0-1.1.9-1.99 2-1.99h.3A5.5 5.5 0 0 1 8.46 5h7.09Zm-7.1 2C6.6 7 5.06 8.5 4.97 10.41l-.02.66v3.18c0 1.43 1.05 2.66 2.34 2.74.85.06 1.63-.32 2.14-1.01a3.2 3.2 0 0 1 2.57-1.3c1 0 1.97.48 2.57 1.3.5.69 1.3 1.08 2.14 1.01 1.3-.08 2.34-1.31 2.34-2.74l-.02-3.84a3.54 3.54 0 0 0-3.49-3.43H8.45Z";
const SQUARE: [f32; 4] = [0.0, 0.0, 24.0, 24.0];

/// Vencord's, between the pictures. The one before the first is for whoever draws them.
const GAP: f32 = 2.0;

fn icons(devices: &[(Cow<'static, str>, u8)], small: bool) -> Vec<Extra> {
    devices.iter().enumerate().map(|(i, (platform, status))| {
        let (path, view_box, size) = match &**platform {
            "web" => (WEB, SQUARE, 20.0),
            "mobile" => (MOBILE, [0.0, 0.0, 1000.0, 1500.0], 17.0),
            "embedded" => (EMBEDDED, SQUARE, 20.0),
            "vr" => (VR, [0.0, 4.0, 24.0, 16.0], 20.0),
            _ => (DESKTOP, SQUARE, 20.0),
        };
        let size = if small { size - 3.0 } else { size };
        Extra {
            look: Look::Icon { view_box, width: size, height: size, paths: vec![(path, colour(*status))] },
            tooltip: Some(tooltip(platform)),
            gap_before: if i == 0 { 0.0 } else { GAP },
            gap_after: 0.0,
        }
    }).collect()
}

fn colour(status: u8) -> Colour {
    match status {
        ONLINE => Colour::Theme("icon-status-online"),
        IDLE => Colour::Theme("icon-status-idle"),
        DND => Colour::Theme("icon-status-dnd"),
        // Discord's own purple: its themes have no name for it.
        STREAMING => Colour::Rgb(0x9147ff),
        _ => Colour::Theme("icon-status-offline"),
    }
}

fn tooltip(platform: &str) -> String {
    match platform {
        "embedded" => "Embedded (Console or Game)".into(),
        "vr" => "VR".into(),
        _ => { let mut c = platform.chars(); c.next().map(|first| first.to_uppercase().chain(c).collect()).unwrap_or_default() }
    }
}

/// The tooltips there are for other people's devices, as text that is never freed (gpui boxes).
pub fn fixed(tooltip: &str) -> Option<&'static str> {
    ["Desktop", "Mobile", "Web", "Embedded (Console or Game)", "VR"].into_iter().find(|t| *t == tooltip)
}

// ------------------------------------------------------------------ your own devices

fn status(name: &str) -> u8 { match name { "online" => ONLINE, "idle" => IDLE, "dnd" => DND, "streaming" => STREAMING, _ => OFFLINE } }

/// Vencord's `getOwnStatus`: the sessions sorted by status, so that of two on the same kind of
/// device the better one counts. A device keeps the place its first session had.
fn own(sessions: &Value) -> Devices {
    let mut list: Vec<(&str, u8)> = sessions.as_array().into_iter().flatten()
        .filter_map(|s| Some((s["client_info"]["client"].as_str()?, status(s["status"].as_str()?)))).collect();
    list.sort_by_key(|(_, s)| match *s { ONLINE => 2, IDLE => 1, _ => 0 });
    let mut out: Devices = vec![];
    for (client, status) in list.into_iter().filter(|(c, _)| *c != "unknown") {
        match out.iter_mut().find(|(c, _)| c == client) {
            Some(d) => d.1 = status,
            None => out.push((PLATFORMS.iter().find(|p| **p == client).map_or_else(|| Cow::Owned(client.into()), |p| Cow::Borrowed(*p)), status)),
        }
    }
    out
}

/// An event came for account `me`. On the vinny thread, with the plugin off too.
pub fn seen(event: &str, json: &str, me: Option<u64>) {
    if matches!(event, "READY" | "SESSIONS_REPLACE") && let Ok(data) = serde_json::from_str::<Value>(json) {
        // Whole ({"t","s","op","d"}) or just "d".
        let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { &data };
        let (me, sessions) = if event == "READY" { (d["user"]["id"].as_str().and_then(|id| id.parse().ok()).or(me), &d["sessions"]) } else { (me, d) };
        if let Some(me) = me && sessions.is_array() {
            let now = own(sessions);
            let changed = table().get_or_insert_with(Table::default).own.insert(me, now.clone()).unwrap_or_default() != now;
            if changed && on() { redraw(); }
        }
    }
    if on() && matches!(event, "READY" | "READY_SUPPLEMENTAL" | "PRESENCE_UPDATE" | "GUILD_MEMBER_LIST_UPDATE" | "GUILD_MEMBERS_CHUNK" | "THREAD_MEMBER_LIST_UPDATE") {
        table().get_or_insert_with(Table::default).again.get_or_insert_with(|| Instant::now() + AFTER_EVENT);
        WAKE.notify_one();
    }
}

// ------------------------------------------------------------------ everybody else's

/// Waits until somebody must be asked about.
fn wait() {
    let mut t = table();
    loop {
        let (ask, again) = t.as_ref().map_or((false, None), |t| (t.ask, t.again));
        if ask { return; }
        t = match again.map(|at| at.saturating_duration_since(Instant::now())) {
            Some(Duration::ZERO) => return,
            Some(left) => WAKE.wait_timeout(t, left).unwrap_or_else(|e| e.into_inner()).0,
            None => WAKE.wait(t).unwrap_or_else(|e| e.into_inner()),
        };
    }
}

fn work() {
    loop {
        wait();
        std::thread::sleep(TOGETHER);
        let asked = table().get_or_insert_with(Table::default).take(Instant::now());
        let mut changed = false;
        for (account, users) in asked {
            // No client, or no answer: what was known stays.
            let Some(answers) = crate::forget::with_client(account, 0, |client| look(client as u64, &users)).flatten() else { continue };
            changed |= table().get_or_insert_with(Table::default).answered(account, answers);
        }
        if changed && on() {
            table().get_or_insert_with(Table::default).redrawn = Some(Instant::now());
            redraw();
        }
    }
}

/// Asks Discord's cache. On Vinny's own thread, which holds no lock of Discord's.
fn look(client: u64, users: &[u64]) -> Option<Vec<(u64, Devices)>> {
    let cache = crate::cached_messages::cache_of(client)?;
    // SAFETY: Discord's functions, checked by `install`; `client` is alive while this runs.
    unsafe {
        let locked = Locked::new(f(LOCK), f(UNLOCK), cache, &HERE);
        let record: unsafe extern "C-unwind" fn(u64, u64) -> u64 = f(RECORD);
        let user: unsafe extern "C-unwind" fn(u64, *const u64) -> u64 = f(USER);
        Some(users.iter().map(|id| {
            let who = user(locked.cache() + USERS, id);
            let bot = who != 0 && safe_read(who + USER_BOT as u64, 1).is_some_and(|b| b[0] == 1);
            let at = if bot { 0 } else { record(locked.cache(), *id) };
            let statuses = if at == 0 { None } else { safe_read(at + STATUSES, PLATFORMS.len()) };
            (*id, statuses.map(|s| devices(&s)).unwrap_or_default())
        }).collect())
    }
}

fn devices(statuses: &[u8]) -> Devices {
    PLATFORMS.into_iter().zip(statuses).filter(|(_, s)| **s != NONE).map(|(p, s)| (Cow::Borrowed(p), *s)).collect()
}

/// Finds what is needed, if this is the build Vinny knows. Hooks nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::cached_messages::found() { return Err("Discord's cache can't be read".into()); }
    crate::message_row::prepare(m, slide, &[LOCK, UNLOCK, USER, RECORD, FILLS[0], FILLS[1], USER_JSON])?;
    static ONCE: Once = Once::new();
    let mut started = Ok(());
    ONCE.call_once(|| if let Err(e) = std::thread::Builder::new().name("vinny-status".into()).spawn(work) { started = Err(format!("no thread: {e}")); });
    started?;
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list(d: &Devices) -> Vec<(&str, u8)> { d.iter().map(|(p, s)| (&**p, *s)).collect() }

    #[test]
    fn your_own_devices_are_worked_out_as_vencord_does() {
        let s = |client: &str, status: &str| json!({"session_id": "x", "status": status, "client_info": {"client": client}});
        assert_eq!(list(&own(&json!([s("desktop", "online"), s("mobile", "idle"), s("web", "dnd")]))), [("web", DND), ("mobile", IDLE), ("desktop", ONLINE)]);
        assert_eq!(list(&own(&json!([s("web", "online"), s("web", "dnd"), s("mobile", "idle")]))), [("web", ONLINE), ("mobile", IDLE)], "the better one counts, in the first one's place");
        assert_eq!(list(&own(&json!([s("unknown", "online"), s("desktop", "invisible"), s("fridge", "idle"), {"session_id": "all"}]))), [("desktop", OFFLINE), ("fridge", IDLE)]);
        assert!(own(&json!(null)).is_empty());
    }

    #[test]
    fn a_record_becomes_the_devices_somebody_is_on() {
        assert_eq!(list(&devices(&[DND, NONE, IDLE, NONE, ONLINE])), [("desktop", DND), ("web", IDLE), ("vr", ONLINE)]);
        assert!(devices(&[NONE; 5]).is_empty());
    }

    #[test]
    fn pictures_sizes_and_words_are_vencords() {
        let all = icons(&devices(&[ONLINE, IDLE, DND, OFFLINE, STREAMING]), true);
        let sizes: Vec<f32> = all.iter().map(|e| match &e.look { Look::Icon { width, height, .. } => { assert_eq!(width, height); *width } _ => panic!() }).collect();
        assert_eq!(sizes, [17.0, 14.0, 17.0, 17.0, 17.0]);
        assert_eq!(all.iter().map(|e| e.tooltip.as_deref().unwrap()).collect::<Vec<_>>(), ["Desktop", "Mobile", "Web", "Embedded (Console or Game)", "VR"]);
        assert!(all.iter().all(|e| fixed(e.tooltip.as_deref().unwrap()).is_some()));
        assert_eq!(all.iter().map(|e| e.gap_before).collect::<Vec<_>>(), [0.0, 2.0, 2.0, 2.0, 2.0]);
        let Look::Icon { width, paths, .. } = &icons(&vec![("fridge".into(), IDLE)], false)[0].look else { panic!() };
        assert_eq!((*width, paths[0]), (20.0, (DESKTOP, Colour::Theme("icon-status-idle"))), "an unknown one gets the desktop's");
        assert_eq!(tooltip("fridge"), "Fridge");
    }

    #[test]
    fn somebody_is_asked_about_once_and_again_after_an_event() {
        let (mut t, start) = (Table::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(t.of(1, 5, at(0)), (vec![], true));
        assert_eq!(t.of(1, 5, at(1)), (vec![], false), "asked already");
        assert_eq!(t.take(at(30)), HashMap::from([(1, vec![5])]));
        let phone = devices(&[NONE, ONLINE, NONE, NONE, NONE]);
        assert!(t.answered(1, vec![(5, phone.clone()), (6, phone.clone())]));
        assert!(!t.answered(1, vec![(5, phone.clone())]), "no change, no redraw");
        assert_eq!(t.of(1, 5, at(100)), (phone, false));
        assert!(t.take(at(100)).is_empty());
        t.again = Some(at(600));
        assert!(t.take(at(500)).is_empty() && !t.take(at(600)).is_empty() && t.again.is_none());
        assert!(t.of(1, 5, at(6000)).1, "drawn long after");
        for i in 0..MOST as u64 + 5 { t.of(1, 100 + i, at(7000 + i)); }
        assert_eq!(t.people.len(), MOST);
    }

    #[test]
    fn each_account_has_its_own_sessions() {
        let (a, b) = (9_200_001, 9_200_002);
        seen("READY", &format!(r#"{{"user":{{"id":"{a}"}},"sessions":[{{"status":"online","client_info":{{"client":"desktop"}}}}]}}"#), None);
        seen("SESSIONS_REPLACE", r#"{"t":"SESSIONS_REPLACE","s":1,"op":0,"d":[{"status":"idle","client_info":{"client":"mobile"}}]}"#, Some(b));
        let own = |id: u64| table().as_mut().unwrap().of(id, id, Instant::now()).0;
        assert_eq!((list(&own(a)), list(&own(b))), (vec![("desktop", ONLINE)], vec![("mobile", IDLE)]));
        seen("SESSIONS_REPLACE", "[]", Some(a));
        assert!(own(a).is_empty());
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [LOCK, UNLOCK, USER, RECORD, FILLS[0], FILLS[1], USER_JSON] { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for name in ["icon-status-online", "icon-status-idle", "icon-status-dnd", "icon-status-offline"] {
            assert!(file.windows(name.len()).any(|w| w == name.as_bytes()), "{name}");
        }
    }
}
