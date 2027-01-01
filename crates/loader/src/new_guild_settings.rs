//! NewGuildSettings: puts your notification settings on a server you have just joined here, and
//! the "Apply NewGuildSettings" lines in a server's menus.
//!
//! Stable 2.0.102170 (`vault/Research/New Guild Settings.md`). [`SAVE`] is what Discord's own
//! notification settings use: it changes the cache at once and returns a future that sends the
//! change. Discord signs the request; Vinny never sees the token. D15: no ids or names are logged.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Wake, Waker};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use vinny::core::{MenuKind, MenuSubject};
use vinny::plugins::new_guild_settings as rules;
use vinny_hook::inline::safe_read;

use crate::cached_messages::cache_of;
use crate::emoji_facts::{word, Location, Locked, LOCK, UNLOCK};
use crate::menus::{icons, HeaderLine, Line, Place, Rich};
use crate::message_row::{f, Range};

/// `(x8 future, &client, 1, server, &patch, overrides, how many)`: takes the patch over.
const SAVE: Range = (0xbb84bc8, 0xbb84c10, 0x7eae8adc910022f5);
/// The future's poll: `(x8 out, future, context)`.
const POLL: Range = (0x56e9828, 0x56e9b14, 0x67c0e5a02dcff766);
/// Relied on: what `SAVE` does; the patch written as JSON, which names its fields, and an empty
/// one being made; and Discord's lookup of a server's settings, which has the table's layout.
const RELIED: [Range; 4] = [(0xbb83600, 0xbb84bc8, 0x681491bb647b13be), (0xc513fb4, 0xc514314, 0x9bbdd780a47dd1de),
    (0xc70c0f4, 0xc70c114, 0xe748f5e76c66a52c), (0x63e4fc4, 0x63e5140, 0xf1f258f73a6b9de2)];

/// The settings of servers in the cache: a hash table (control bytes, mask, room left, count).
/// An entry: 1 and the server's id, or 0 for direct messages; then the settings.
const SETTINGS: u64 = 0xc0b8;
const ENTRY: u64 = 0xb8;
const FLAGS: usize = 0xa0;
const MOST: u64 = 1 << 12;
/// Discord's flags for a server with channels to pick from: all are shown, or those picked.
const SHOWS_ALL: u64 = 1 << 13;
const SHOWS_PICKED: u64 = 1 << 14;

/// In a request about to be made: its address (pointer, length) and method.
const URL: u64 = 0xa0;
const METHOD: u64 = 0xd0;
const POST: u8 = 2;
const PUT: u8 = 3;
/// How long after a join was asked for here its server may come, in seconds.
const SOON: i64 = 60;

static HERE: Location = Location::of(b"vinny/new_guild_settings.rs\0");
static ON: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
/// When a join was last asked for here, and the last one that came of it: account, server, and when it says.
static ASKED: AtomicI64 = AtomicI64::new(0);
static LAST: Mutex<Option<(u64, u64, String)>> = Mutex::new(None);

const ID: &str = "vc-newguildsettings-apply";
const LABEL: &str = "Apply NewGuildSettings";

fn ready() -> bool { READY.load(Ordering::Relaxed) }
fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }

/// The plugin's switch. From any thread.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    crate::menus::set_header_line(HeaderLine { id: ID, label: LABEL, icon: icons::SETTINGS, act: |server, _, _| clicked(server), ready }, on);
}

/// The line for a server's right-click menu, which has no icon there.
pub(crate) fn lines(s: &MenuSubject) -> Option<(Place, Vec<Line>)> {
    if !ON.load(Ordering::Relaxed) || !ready() || s.kind != MenuKind::Guild { return None; }
    let server = s.guild_id?;
    Some((Place::GroupOf("privacy"), vec![Line::Rich(Rich { id: ID, label: LABEL.into(), icon: None, act: Rc::new(move |_, _| clicked(server)) })]))
}

fn clicked(server: u64) { if let Some(me) = crate::gateway::screen_account() { apply(me, server); } }

/// Whether this request joins a server, not only looks around in it.
fn joins(method: u8, url: &str) -> bool {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let Some(path) = path.split_once("/api/v").and_then(|(_, p)| p.split_once('/')).map(|(_, p)| p) else { return false };
    match (method, path.split('/').collect::<Vec<_>>().as_slice()) {
        (POST, ["invites", _]) => true,
        (PUT, ["guilds", _, "members", "@me"]) => !query.split('&').any(|p| p == "lurker=true"),
        _ => false,
    }
}

/// Discord is about to make the request at `at`. On a thread of its runtime.
pub fn requesting(at: u64) {
    if !ON.load(Ordering::Relaxed) { return; }
    let Some(method) = safe_read(at + METHOD, 1).map(|b| b[0]).filter(|m| [POST, PUT].contains(m)) else { return };
    let url = safe_read(at + URL, 16).and_then(|b| safe_read(word(&b, 0)?, word(&b, 8).filter(|n| *n < 4096)? as usize)).and_then(|b| String::from_utf8(b).ok());
    if url.is_some_and(|u| joins(method, &u)) { ASKED.store(now(), Ordering::Relaxed); }
}

/// Whether this join wasn't told of before. The event comes again after an outage, with the same
/// time in it; another account, or you after leaving, joins at another time.
fn is_new(last: &mut Option<(u64, u64, String)>, me: u64, server: u64, d: &Value) -> bool {
    let join = Some((me, server, d["joined_at"].as_str().unwrap_or_default().to_owned()));
    std::mem::replace(last, join.clone()) != join
}

/// An event came for account `me`. On the vinny thread.
pub fn seen(event: &str, json: &str, me: Option<u64>) {
    if !ON.load(Ordering::Relaxed) || !matches!(event, "GUILD_CREATE" | "GUILD_JOIN_REQUEST_UPDATE") { return; }
    // Vencord knows only the joins made in it, not those on your phone.
    if event == "GUILD_CREATE" && now() - ASKED.load(Ordering::Relaxed) > SOON { return; }
    let (Some(me), Ok(data)) = (me, serde_json::from_str::<Value>(json)) else { return };
    let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { &data };
    let server = if event == "GUILD_CREATE" { rules::joined(d, me, now()).filter(|s| is_new(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), me, *s, d)) } else { rules::approved(d, me) };
    let Some(server) = server else { return };
    crate::log("NewGuildSettings: a server was joined");
    // The event is applied to the cache after this returns.
    crate::send_wait::on_main_after(Duration::from_millis(500), Box::new(move || apply(me, server)));
}

/// The settings as chosen on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Choice { muted: bool, everyone: bool, role: bool, events: bool, highlights: bool, messages: Option<u8>, show_all: bool }

fn choice() -> Choice {
    let on = |key| crate::native::named_setting("NewGuildSettings", key).unwrap_or(true);
    let messages = match crate::native::text_setting("NewGuildSettings", "messages").as_str() { "all" => Some(0), "mentions" => Some(1), "nothing" => Some(2), _ => None };
    Choice { muted: on("guild"), everyone: on("everyone"), role: on("role"), events: on("events"), highlights: on("highlights"), messages, show_all: on("showAllChannels") }
}

/// Discord's patch of a server's settings; `flags` are those it has now.
fn patch(c: Choice, flags: u64) -> [u64; 8] {
    // muted, @everyone, roles, mobile push, hide muted channels, events (2: as it is),
    // highlights (1 off, 0 Discord's default), messages (0xff: as it is).
    let bytes = [c.muted as u8, c.everyone as u8, c.role as u8, 2, 2, c.events as u8, c.highlights as u8, c.messages.unwrap_or(0xff)];
    let show = c.show_all && flags & SHOWS_PICKED != 0;
    [show as u64, if show { flags & !SHOWS_PICKED | SHOWS_ALL } else { 0 }, u64::MAX, 0, 0, 0, 0, u64::from_le_bytes(bytes)]
}

/// The flags in the server's settings; 0 if Discord has none. `cache` is the locked cache.
fn flags(cache: u64, server: u64) -> Option<u64> {
    let table = safe_read(cache + SETTINGS, 0x20)?;
    let (control, slots) = (word(&table, 0)?, word(&table, 8)?.checked_add(1).filter(|n| n.is_power_of_two() && *n <= MOST)?);
    if word(&table, 0x18)? == 0 { return Some(0); }
    let full = safe_read(control, slots as usize)?;
    // The entries lie before the control bytes, the first one last.
    let entries = (0u64..).zip(full).filter(|(_, b)| b & 0x80 == 0).filter_map(|(i, _)| safe_read(control - (i + 1) * ENTRY, ENTRY as usize));
    Some(entries.into_iter().find(|e| word(e, 0) == Some(1) && word(e, 8) == Some(server)).and_then(|e| word(&e, FLAGS)).unwrap_or(0))
}

/// Puts the chosen settings on `server`. On Discord's main thread.
fn apply(me: u64, server: u64) {
    if !ON.load(Ordering::Relaxed) || !ready() { return; }
    let made = crate::forget::with_client(me, 0, |client| {
        // SAFETY: checked by `install`; the client is alive while this runs, and the lock is let go before `SAVE`.
        let flags = unsafe { let locked = Locked::new(f(LOCK), f(UNLOCK), cache_of(client as u64)?, &HERE); flags(locked.cache(), server) }?;
        let patch = patch(choice(), flags);
        crate::friend_invites::in_runtime(|| {
            let mut future = Box::new([0u64; 15]);
            // SAFETY: `SAVE` by its hash; it writes the future through x8 and takes a client of its own.
            *future = unsafe { f::<unsafe extern "C-unwind" fn(*const u64, u64, u64, *const [u64; 8], u64, u64) -> [u64; 15]>(SAVE)(client, 1, server, &patch, 8, 0) };
            future
        })
    }).flatten();
    match made {
        Some(future) => poll(Arc::new(Job(Mutex::new(Some(future))))),
        None => failed("the settings couldn't be made"),
    }
}

fn failed(why: &str) {
    crate::log(&format!("NewGuildSettings: {why}"));
    crate::notifications::plugin("Vinny".into(), Some("NewGuildSettings couldn't change this server's settings".into()), Some(Duration::from_secs(5)));
}

/// The future stays where it is: once polled, it points into itself.
struct Job(Mutex<Option<Box<[u64; 15]>>>);
impl Wake for Job {
    fn wake(self: Arc<Self>) { crate::send_wait::on_main(Box::new(move || poll(self))); }
}

fn poll(job: Arc<Job>) {
    let Ok(mut slot) = job.0.lock() else { return };
    let Some(future) = slot.as_mut() else { return };
    let waker = Waker::from(job.clone());
    // SAFETY: `POLL` by its hash, for the future `SAVE` made, never after it ended.
    let out = crate::friend_invites::in_runtime(|| unsafe { f::<unsafe extern "C-unwind" fn(*mut [u64; 15], *mut Context<'_>) -> [u64; 16]>(POLL)(&mut **future, &mut Context::from_waker(&waker)) });
    // Its first four bytes: -2 not done yet, -1 saved. The future has dropped what it held by then.
    match out.map(|o| o[0] as u32 as i32) {
        Some(-2) => return,
        Some(-1) => crate::log("NewGuildSettings: Discord saved a server's settings"),
        // shortcut: the error value is left allocated: its drop isn't proven.
        _ => failed("Discord refused a server's settings"),
    }
    *slot = None;
}

/// After the menus, the message rows and the requests, whose parts it uses.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::friend_invites::found() { return Err("no requests can be made".into()); }
    let all: Vec<Range> = [LOCK, UNLOCK, SAVE, POLL].into_iter().chain(RELIED).collect();
    crate::message_row::prepare(m, slide, &all)?;
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_ON: Choice = Choice { muted: true, everyone: true, role: true, events: true, highlights: true, messages: None, show_all: true };

    #[test]
    fn a_join_counts_once_but_joining_again_counts() {
        let (mut last, at) = (None, |t: &str| serde_json::json!({"joined_at": t}));
        assert!(is_new(&mut last, 1, 5, &at("a")));
        assert!(!is_new(&mut last, 1, 5, &at("a")), "the same event again");
        assert!(is_new(&mut last, 1, 5, &at("b")), "left and joined again");
        assert!(is_new(&mut last, 2, 5, &at("b")), "another account");
    }

    #[test]
    fn the_patch_is_as_discord_lays_it_out() {
        assert_eq!(patch(ALL_ON, 0), [0, 0, u64::MAX, 0, 0, 0, 0, u64::from_le_bytes([1, 1, 1, 2, 2, 1, 1, 0xff])]);
        assert_eq!(patch(ALL_ON, SHOWS_PICKED | 0x800)[..2], [1, SHOWS_ALL | 0x800], "other flags stay");
        assert_eq!(patch(Choice { show_all: false, messages: Some(1), muted: false, ..ALL_ON }, SHOWS_PICKED), [0, 0, u64::MAX, 0, 0, 0, 0, u64::from_le_bytes([0, 1, 1, 2, 2, 1, 1, 1])]);
    }

    #[test]
    fn which_requests_join() {
        let u = |p: &str| format!("https://discord.com/api/v9/{p}");
        assert!(joins(POST, &u("invites/abc")) && joins(PUT, &u("guilds/3/members/@me?lurker=false&location=x")));
        assert!(!joins(1, &u("invites/abc")), "only looked up");
        assert!(!joins(PUT, &u("guilds/3/members/@me?lurker=true")) && !joins(POST, &u("users/@me/invites")) && !joins(POST, "https://example.com/invites/a"));
    }

    #[test]
    fn a_servers_flags() {
        let mut t = vec![0u64; 4 * ENTRY as usize / 8 + 1];
        let last = 3 * ENTRY as usize / 8; // slot 0 is the last entry
        (t[last], t[last + 1], t[last + FLAGS / 8]) = (1, 77, 0x4800);
        let control = 4 * ENTRY as usize / 8;
        t[control] = u64::from_le_bytes([5, 0xff, 0xff, 0xff, 0, 0, 0, 0]);
        let head = [t.as_ptr() as u64 + 4 * ENTRY, 3, 2, 1];
        let cache = (head.as_ptr() as u64).wrapping_sub(SETTINGS);
        assert_eq!((flags(cache, 77), flags(cache, 78)), (Some(0x4800), Some(0)));
    }

    #[test]
    #[ignore = "needs the frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let file = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in [SAVE, POLL].into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
    }
}
