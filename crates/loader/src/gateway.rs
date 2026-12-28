//! Gateway events: read out of Phoenix's event batches, and rewritten before
//! Discord applies them.
//!
//! An event is 9 words (stable 2.0.102170, read in the code that builds it,
//! `+0xce3c1ec`, and the code that frees it, `+0xba3a4e8`):
//! `[has seq (0/1; 2 = no event), seq, name.cap, name.ptr, name.len, ?, json tag, json, json.len]`.
//! The name is a `String`. The JSON (the payload's "d") has three forms, told
//! apart by the low byte of word 6 (`+0xce368dc` reads them):
//! 0 = its own text, pointer and length in words 7 and 8 (any payload up to
//! 1 MB); 1 = word 7 points at a box `{cap, ptr, len, start, end}`, a slice of
//! the whole payload (bigger ones); 2 = the same behind an `Arc` (16 bytes
//! further on). In a batch after applying, each event is followed by its
//! outcome, 0xe8 bytes in all. Everything is read with `safe_read` and
//! validated (an uppercase event name, JSON that starts with `{` or `[`), so a
//! layout change yields no events instead of a crash.
//!
//! Order inside Discord's connection task (`+0xba37680`): "apply_batch"
//! (`+0xbc68614`, `gateway.parse` here: the client in x0, the batch's first
//! event in x1) loops over events, taking the next one from a queue or
//! straight from the gateway's channel until the batch is full. For each it
//! calls connection.rs's "dispatch" closure (`+0xba12018`: the event in x1,
//! x2 = 0 before applying, 1 after), and only then decides the kind from the
//! name (`+0xde99594`), reads the JSON and applies it. It returns a Vec of the
//! applied events, which `gateway.apply` (in x1) finishes. An event has one
//! owner all the way: it is moved from x1 to the loop's next slot, to the
//! loop's current slot (`sp+0x2a8`, the closure's x1) and into that Vec, so
//! changing the one in x1 is enough. The first event is changed when
//! apply_batch starts (before it takes the cache lock), every later one when
//! the closure starts: under that lock, so plugins must answer fast
//! (`native::rewrite` waits 150 ms at most) and never wait for Discord's cache.
//!
//! Vinny gives the event new blocks and never frees the old ones: a few
//! hundred bytes per rewritten event, or the whole payload if it was over 1 MB. Discord frees the new ones itself: its
//! allocator ends in the system `free` (`+0x50630c8`).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use vinny_hook::inline::safe_read;

fn word(b: &[u8], i: usize) -> u64 { u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()) }

/// The 9 words of the event at `addr`, if it is one.
fn words(addr: u64) -> Option<[u64; 9]> {
    let b = safe_read(addr, 9 * 8)?;
    let w: [u64; 9] = std::array::from_fn(|i| word(&b, i));
    (w[0] <= 1).then_some(w)
}

fn name_of(w: &[u64; 9]) -> Option<String> {
    let (ptr, len) = (w[3], w[4]);
    if len == 0 || len > 64 { return None; }
    let name = safe_read(ptr, len as usize)?;
    if !name.iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_') { return None; }
    String::from_utf8(name).ok()
}

/// Where an event's JSON text is: (address, length), as Discord's own
/// `+0xce368dc` finds it.
fn json_span(w: &[u64; 9]) -> Option<(u64, u64)> {
    let slice = |at: u64| {
        let b = safe_read(at, 4 * 8)?;
        let (ptr, len, start, end) = (word(&b, 0), word(&b, 1), word(&b, 2), word(&b, 3));
        (start <= end && end <= len).then(|| (ptr.wrapping_add(start), end - start))
    };
    match w[6] as u8 {
        0 => Some((w[7], w[8])),
        1 => slice(w[7].wrapping_add(0x08)),
        2 => slice(w[7].wrapping_add(0x18)),
        _ => None,
    }
}

fn json_of(w: &[u64; 9]) -> Option<String> {
    let (ptr, len) = json_span(w)?;
    if len == 0 || len > 64 << 20 { return None; }
    if !matches!(safe_read(ptr, 1)?.first(), Some(b'{') | Some(b'[')) { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

/// (seq, name, json) of one event at `addr`, if it looks right.
fn event_at(addr: u64) -> Option<(u64, String, String)> {
    let w = words(addr)?;
    Some((w[1], name_of(&w)?, json_of(&w)?))
}

/// Size of one event in the batch `gateway.apply` gets (stable 2.0.102170:
/// the 9 words, then what applying it gave).
const IN_BATCH: usize = 0xe8;
/// The same, once known: set when the hooks go in, or (on a build they refuse)
/// learned from the first batch with two events.
static STRIDE: AtomicUsize = AtomicUsize::new(0);

/// Addresses of the events in one batch (`batch` = the address of its Vec).
fn event_addrs(batch: u64) -> Vec<u64> {
    let Some(v) = safe_read(batch, 24) else { return vec![] };
    let (ptr, len) = (word(&v, 1), word(&v, 2) as usize);
    if len == 0 || len > 4096 { return vec![]; }
    if len == 1 { return if event_at(ptr).is_some() { vec![ptr] } else { vec![] }; }
    let mut stride = STRIDE.load(Ordering::Relaxed);
    if stride == 0 {
        // An event has a tag word of 0 or 1 and a name wherever its size is right.
        let named = |a: u64| words(a).is_some_and(|w| name_of(&w).is_some());
        stride = if named(ptr + IN_BATCH as u64) { IN_BATCH } else {
            // The next event is the one whose sequence number follows the first's.
            let Some(first) = event_at(ptr) else { return vec![] };
            (9..=128).map(|k| k * 8).find(|&s| event_at(ptr + s as u64).is_some_and(|e| e.0 == first.0 + 1)).unwrap_or(0)
        };
        if stride == 0 { return vec![ptr]; }
        STRIDE.store(stride, Ordering::Relaxed);
    }
    // One whose JSON isn't an object (`null`) is passed over; the next still counts.
    (0..len).map(|i| ptr + (i * stride) as u64).filter(|&a| event_at(a).is_some()).collect()
}

/// The events in one `gateway.apply` call: (name, json).
pub fn read_batch(x1: u64) -> Vec<(String, String)> {
    event_addrs(x1).into_iter().filter_map(event_at).map(|(_, n, j)| (n, j)).collect()
}

/// Events a running plugin rewrites (published by the native host).
pub static REWRITTEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Whether the hook in front of Discord's parsing is in place.
pub static PARSE_HOOKED: AtomicBool = AtomicBool::new(false);
static REWRITES: AtomicU64 = AtomicU64::new(0);
/// The account id of the READY read last (`account.rs`), whatever plugins are
/// on; 0 until then. With two accounts signed in it is either of them: only
/// [`me_here`] falls back to it, and only while no client's own is known.
static ME: AtomicU64 = AtomicU64::new(0);
pub fn set_me(id: u64) { ME.store(id, Ordering::Relaxed); }

/// Logs, a few times, whose account a session list (`SESSIONS_REPLACE`) came
/// to (known or not, and whether it is the last READY's), how many sessions
/// it holds and how many weren't in that account's previous list. Counts
/// only, no ids (D15).
pub fn note_sessions(me: Option<u64>, json: &str) {
    static N: AtomicU64 = AtomicU64::new(0);
    static LAST: Mutex<Vec<(Option<u64>, Vec<u64>)>> = Mutex::new(Vec::new());
    if N.fetch_add(1, Ordering::Relaxed) >= 12 { return; }
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let d = if v.get("op").is_some() { &v["d"] } else { &v };
    let ids: Vec<u64> = d.as_array().into_iter().flatten()
        .filter_map(|s| s["session_id"].as_str())
        .filter(|id| *id != "all")
        .map(|id| { let mut h = 0xcbf29ce484222325u64; for b in id.bytes() { h = (h ^ b as u64).wrapping_mul(0x100000001b3); } h })
        .collect();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let before = last.iter().position(|(m, _)| *m == me);
    let new = before.map_or(ids.len(), |i| ids.iter().filter(|h| !last[i].1.contains(h)).count());
    let first = before.is_none();
    match before { Some(i) => last[i].1 = ids.clone(), None => last.push((me, ids.clone())) }
    let latest = me.is_some_and(|id| id == ME.load(Ordering::Relaxed));
    crate::log(&format!("gateway: a session list: account known {}, the last READY's {}, {} session(s), {}",
        if me.is_some() { "yes" } else { "NO" }, if latest { "yes" } else { "no" }, ids.len(),
        if first { "that account's first".to_string() } else { format!("{new} new since its last") }));
}

/// Each client's own account: (client, id), from the READY that client
/// applied. Each signed-in account has its own client, and its events come
/// through its own batches. Keyed by [`client_key`].
static ACCOUNTS: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

/// What identifies a client: Discord passes `&Client`, a pointer to one word
/// holding its `Arc<ClientInner>`, and different calls pass different
/// pointers to the same `Arc` (the gateway's batch and the delete task do:
/// seen 2026-12-18). The `Arc` is the client, as `forget.rs` keeps it. 0 if
/// unreadable.
pub fn client_key(client: u64) -> u64 {
    if client == 0 { return 0; }
    vinny_hook::inline::safe_read(client, 8).map_or(0, |b| u64::from_le_bytes(b[..8].try_into().unwrap()))
}

/// A READY is about to be applied by `client`: its account is remembered.
fn learn_account(client: u64, json: &str) {
    let Some(id) = crate::ready::user_id(json) else {
        crate::log("gateway: a READY without its account's id");
        return;
    };
    let mut accounts = ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let changed = remember(&mut accounts, client, id);
    if client == SCREEN.load(Ordering::Relaxed) { screen_known(client); }
    if changed {
        let mut ids: Vec<u64> = accounts.iter().map(|a| a.1).collect();
        ids.sort_unstable();
        ids.dedup();
        crate::log(&format!("gateway: {} client(s) known with their account ({} different accounts)", accounts.len(), ids.len()));
    }
}

/// `client` (a `&Client`) logs out: neither it nor its account is known any more.
/// Another client at the same address later would else get the old one's account.
pub fn forget_client(client: u64) {
    let client = client_key(client);
    let mut accounts = ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(id) = forget(&mut accounts, client) else { return };
    let _ = ME.compare_exchange(id, 0, Ordering::Relaxed, Ordering::Relaxed);
    crate::log(&format!("gateway: a client logged out; {} client(s) known", accounts.len()));
}

/// Takes `client` off the list: its account, if it was there.
fn forget(accounts: &mut Vec<(u64, u64)>, client: u64) -> Option<u64> {
    let i = accounts.iter().position(|a| a.0 == client && client != 0)?;
    Some(accounts.remove(i).1)
}

/// Puts (client, id) in the list; true if it is new or changed.
fn remember(accounts: &mut Vec<(u64, u64)>, client: u64, id: u64) -> bool {
    match accounts.iter_mut().find(|a| a.0 == client) {
        Some(a) if a.1 == id => false,
        Some(a) => { a.1 = id; true }
        None => { accounts.push((client, id)); true }
    }
}

/// The account whose event this thread is handling (the client of the batch
/// it is applying): who "you" are for that event. The last READY's id only
/// while no client's account is known yet (one account: the same).
pub fn me_here() -> Option<u64> { me_of(CLIENT.with(|c| c.get())) }

/// The own account of `client` (a `&Client`; see [`me_here`]).
pub fn me_of(client: u64) -> Option<u64> {
    let client = client_key(client);
    let accounts = ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let last_ready = ME.load(Ordering::Relaxed);
    let me = pick(&accounts, client, last_ready);
    if me.is_some_and(|id| id != last_ready) {
        static N: AtomicU64 = AtomicU64::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 3 { crate::log("gateway: an event for an account other than the last READY's (plugins get that account as you)"); }
    }
    if me.is_none() && !accounts.is_empty() {
        static M: AtomicU64 = AtomicU64::new(0);
        if M.fetch_add(1, Ordering::Relaxed) < 3 { crate::log("gateway: an event from a client whose account isn't known (plugins get nobody as you)"); }
    }
    me
}

fn pick(accounts: &[(u64, u64)], client: u64, last_ready: u64) -> Option<u64> {
    if accounts.is_empty() { return Some(last_ready).filter(|&id| id != 0); }
    accounts.iter().find(|a| a.0 == client && client != 0).map(|a| a.1)
}

/// The client on screen (its [`client_key`]): the `Arc<ClientInner>` Discord
/// reads while it draws a window's root view (`panel.rs`'s store probe; that
/// store is the client itself, measured 2026-12-18 with two accounts).
static SCREEN: AtomicU64 = AtomicU64::new(0);

/// The client whose `Arc` was read in a window's root draw.
pub fn screen_seen(key: u64) {
    if key == 0 { return; }
    SCREEN.store(key, Ordering::Relaxed);
    let accounts = ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    if accounts.iter().any(|a| a.0 == key) { screen_known(key); }
    drop(accounts);
    crate::keep_channel::screen(key);
}

/// Logs, once per client, that the window's client is one the gateway knows
/// with its account (the window is drawn before READY too, so this comes from
/// whichever is seen last). One that never is: see [`screen_account`]'s line.
fn screen_known(key: u64) {
    static CHECKED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut checked = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    if checked.contains(&key) || checked.len() >= 6 { return; }
    checked.push(key);
    crate::log("gateway: the window shows a client the gateway knows with its account: yes");
}

/// The account on screen: the one MessageLogger's looks are drawn for, and
/// whose window a menu is in.
pub fn screen_account() -> Option<u64> {
    let accounts = ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let me = on_screen(&accounts, SCREEN.load(Ordering::Relaxed), ME.load(Ordering::Relaxed));
    if me.is_none() && !accounts.is_empty() {
        static N: AtomicU64 = AtomicU64::new(0);
        if N.fetch_add(1, Ordering::Relaxed) == 0 { crate::log("gateway: the account on screen isn't known (several signed in; nothing is drawn for one of them only)"); }
    }
    me
}

/// The account on screen: the screen client's; with it unknown, the only
/// account signed in (or the last READY's, before any client is known). A
/// window whose client's READY hasn't come yet shows nobody known: not the
/// account of another client that has signed in.
fn on_screen(accounts: &[(u64, u64)], screen: u64, last_ready: u64) -> Option<u64> {
    if let Some(a) = accounts.iter().find(|a| a.0 == screen && screen != 0) { return Some(a.1); }
    if screen != 0 && !accounts.is_empty() { return None; }
    let mut ids = accounts.iter().map(|a| a.1);
    match ids.next() {
        None => Some(last_ready).filter(|&id| id != 0),
        Some(first) => ids.all(|id| id == first).then_some(first),
    }
}

/// The account of a client, by its [`client_key`].
pub fn account_of(client: u64) -> Option<u64> {
    ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|a| a.0 == client && client != 0).map(|a| a.1)
}

/// The client signed in as `account`, by its [`client_key`].
pub fn client_of(account: u64) -> Option<u64> {
    ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|a| a.1 == account).map(|a| a.0)
}

unsafe extern "C" {
    #[link_name = "malloc"] fn c_malloc(n: usize) -> *mut std::ffi::c_void;
    #[link_name = "free"] fn c_free(p: *mut std::ffi::c_void);
}

/// A copy of `bytes` in a `malloc` block (Discord frees its strings with the system `free`).
pub(crate) fn malloc_copy(bytes: &[u8]) -> Option<u64> {
    let p = unsafe { c_malloc(bytes.len().max(1)) } as *mut u8;
    if p.is_null() { return None; }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()) };
    Some(p as u64)
}

/// Gives back a `malloc` block of Discord's.
pub(crate) unsafe fn free_block(p: u64) { unsafe { c_free(p as *mut _) } }

/// Gives the event at `event` a new name and JSON, as text it owns (tag 0).
/// The old blocks are left alone (see the module notes).
unsafe fn replace(event: u64, name: &str, json: &str) -> bool {
    let Some(w) = words(event) else { return false };
    let same_name = name_of(&w).is_some_and(|n| n == name);
    let Some(new_json) = malloc_copy(json.as_bytes()) else { return false };
    let new_name = if same_name { None } else {
        match malloc_copy(name.as_bytes()) {
            Some(p) => Some(p),
            None => { unsafe { c_free(new_json as *mut _) }; return false }
        }
    };
    let slot = |i: usize| (event + i as u64 * 8) as *mut u64;
    unsafe {
        if let Some(p) = new_name { *slot(2) = name.len() as u64; *slot(3) = p; *slot(4) = name.len() as u64; }
        *slot(6) = 0;
        *slot(7) = new_json;
        *slot(8) = json.len() as u64;
    }
    true
}

/// Message ids whose MESSAGE_CREATE came by here (the latest few thousand).
static CREATED: Mutex<Option<(std::collections::HashSet<u64>, std::collections::VecDeque<u64>)>> = Mutex::new(None);
/// When Vinny started, as a Discord id would carry it (ms since 2015).
static STARTED_MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

/// Checks Vinny sees every message's MESSAGE_CREATE: an edit or delete of a
/// message written after Vinny started, whose create never came by here,
/// means one was missed (MessageLogger can't keep what it never saw). Logs
/// counts only.
fn watch(name: &str, json: &str) {
    if !matches!(name, "MESSAGE_CREATE" | "MESSAGE_UPDATE" | "MESSAGE_DELETE") { return; }
    let started = *STARTED_MS.get_or_init(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        now.saturating_sub(1_420_070_400_000)
    });
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return };
    let d = if v.get("op").is_some() { &v["d"] } else { &v };
    if let Some(ch) = d.get("channel_id").and_then(|i| i.as_str()).and_then(|i| i.parse::<u64>().ok()) { crate::forget::channel_seen(ch); }
    let Some(id) = d.get("id").and_then(|i| i.as_str()).and_then(|i| i.parse::<u64>().ok()) else { return };
    let mut c = CREATED.lock().unwrap_or_else(|e| e.into_inner());
    let (set, order) = c.get_or_insert_with(Default::default);
    if name == "MESSAGE_CREATE" {
        if set.insert(id) { order.push_back(id); }
        while order.len() > 5000 { if let Some(old) = order.pop_front() { set.remove(&old); } }
        return;
    }
    let edit = name == "MESSAGE_UPDATE" && d.get("edited_timestamp").is_some_and(|e| !e.is_null());
    if (edit || name == "MESSAGE_DELETE") && (id >> 22) > started && !set.contains(&id) {
        static MISSED: AtomicU64 = AtomicU64::new(0);
        let n = MISSED.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 10 { crate::log(&format!("gateway: a {name} for a message sent since Vinny started whose MESSAGE_CREATE never came by ({n} so far)")); }
    }
}

/// How plugins are asked about events: `native::rewrite`, or a stand-in in tests.
type Rewrite<'a> = &'a dyn Fn(Vec<(String, String)>) -> Vec<Option<(String, String)>>;

/// One event rewritten in the batch this thread is parsing: its sequence
/// number, its JSON block before, and what it became.
struct Done { seq: u64, old_json: u64, name: String, json: String }

thread_local! {
    /// The client whose batch this thread is applying (`parse`'s x0).
    static CLIENT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The event the parse hook settled (its sequence number and JSON block as
    /// it left them), so the dispatch hook doesn't ask plugins a second time.
    static SETTLED: std::cell::Cell<Option<(u64, u64)>> = const { std::cell::Cell::new(None) };
    /// Events rewritten in the batch this thread is applying. `gateway.apply`
    /// nearly always runs next on the same thread; if the task waits in between
    /// (`settle_owed_access`) it may run on another, which then finds nothing
    /// here. That is fine: the batch already holds the new events.
    static DONE: std::cell::RefCell<Vec<Done>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Runs the plugins on the event at `event` (which holds `name` and `json`)
/// and writes their answer into it. A delete you made in Vinny may have been
/// answered already, when Discord went to drop the message itself (see
/// `own_delete`).
fn rewrite_at(event: u64, name: String, json: String, at: &str, rewrite: Rewrite) {
    let Some((seq, old_json)) = words(event).map(|w| (w[1], w[7])) else { return };
    let deleted = if name == "MESSAGE_DELETE" { crate::own_delete::delete_id(&json) } else { None };
    let client = client_key(CLIENT.with(|c| c.get()));
    let verdict = match deleted.and_then(|id| crate::own_delete::answered(client, id)) {
        Some(answer) => Some(answer),
        None => {
            // Discord's loop holds its cache's lock at "dispatch", and nobody does at "parse".
            let held = if at == "dispatch" { crate::cached_messages::Held::Yes } else { crate::cached_messages::Held::No };
            let v = rewrite(crate::cached_messages::with_facts(CLIENT.with(|c| c.get()), held, name.clone(), json)).pop().flatten();
            if let (Some(id), Some(_)) = (deleted, &v) { crate::own_delete::kept(client, id); }
            v
        }
    };
    if std::env::var_os("VINNY_GATEWAY_LOG").is_some() {
        crate::log(&format!("gateway.{at}: {name}, {}", if verdict.is_some() { "changed" } else { "kept" }));
    }
    let Some((new_name, json)) = verdict else { return };
    if unsafe { replace(event, &new_name, &json) } {
        let n = REWRITES.fetch_add(1, Ordering::Relaxed);
        if n < 20 { crate::log(&format!("gateway: rewrote a {name} as {new_name} (json {} bytes, at {at})", json.len())); }
        DONE.with(|d| d.borrow_mut().push(Done { seq, old_json, name: new_name, json }));
    }
}

/// One event through the plugins that want it. Its JSON is only read if
/// somebody looks at it. READY isn't theirs to change, and its raw text goes
/// nowhere: they see it after, reduced (`ready.rs`).
fn handle(event: u64, wanted: &[String], at: &str, rewrite: Rewrite) {
    let Some(w) = words(event) else { return };
    let Some(name) = name_of(&w) else { return };
    let (watched, asked) = (matches!(name.as_str(), "MESSAGE_CREATE" | "MESSAGE_UPDATE" | "MESSAGE_DELETE"), wanted.contains(&name) && !crate::ready::is_ready(&name));
    if !watched && !asked { return; }
    let Some(json) = json_of(&w) else { return };
    if watched { watch(&name, &json); }
    if asked { rewrite_at(event, name, json, at, rewrite); }
}

/// Discord is about to apply a batch (`+0xbc68614`, the client in x0, its
/// first event in x1): that event is settled here, before Discord takes its
/// cache lock.
pub fn parse(regs: &[u64; 9]) {
    DONE.with(|d| d.borrow_mut().clear());
    SETTLED.with(|s| s.set(None));
    CLIENT.with(|c| c.set(regs[0]));
    crate::forget::seen(regs[0]);
    research_bulk(regs[1]);
    research_delete(regs[1]);
    let wanted = REWRITTEN.lock().map(|w| w.clone()).unwrap_or_default();
    if wanted.is_empty() { return; }
    first(regs[1], &wanted, &crate::native::rewrite);
}

fn first(event: u64, wanted: &[String], rewrite: Rewrite) {
    handle(event, wanted, "parse", rewrite);
    SETTLED.with(|s| s.set(words(event).map(|w| (w[1], w[7]))));
}

/// The event connection.rs's dispatch closure (`+0xba12018`) was called with,
/// if it is about to be applied (x2 = 0; it is called again after, x2 = 1).
fn about_to_apply(regs: &[u64; 9]) -> Option<u64> { (regs[2] == 0).then_some(regs[1]) }

/// Discord's loop is about to handle one event. Every event but the one
/// `parse` settled is rewritten here.
pub fn dispatch(regs: &[u64; 9]) {
    let Some(event) = about_to_apply(regs) else { return };
    if let Some(w) = words(event) && name_of(&w).is_some_and(|n| n == "READY") {
        let client = CLIENT.with(|c| c.get());
        let key = client_key(client);
        if key != 0 && let Some(json) = json_of(&w) { learn_account(key, &json); }
    }
    if let Some(name) = words(event).and_then(|w| name_of(&w)) {
        crate::narrator::before(CLIENT.with(|c| c.get()), &name, || words(event).and_then(|w| json_of(&w)));
        crate::streamer_on_stream::before(CLIENT.with(|c| c.get()), &name, || words(event).and_then(|w| json_of(&w)));
    }
    if crate::native::server_names_wanted() && let Some(name) = words(event).and_then(|w| name_of(&w)) {
        crate::server_names::before(CLIENT.with(|c| c.get()), &name, || words(event).and_then(|w| json_of(&w)));
    }
    research_bulk(event);
    research_delete(event);
    let wanted = REWRITTEN.lock().map(|w| w.clone()).unwrap_or_default();
    if wanted.is_empty() { return; }
    in_loop(event, &wanted, &crate::native::rewrite);
}

/// One event of the loop, through the plugins that want it.
fn in_loop(event: u64, wanted: &[String], rewrite: Rewrite) {
    let settled = SETTLED.with(|s| s.take());
    if settled.is_some() && settled == words(event).map(|w| (w[1], w[7])) { return; }
    handle(event, wanted, "dispatch", rewrite);
}

/// Discord has applied a batch and is about to finish it (`gateway.apply`, the
/// Vec of events in x1). They are the events the loop had, so one rewritten
/// there is already new; if one still has its old JSON, it gets the same new
/// name and JSON, so what Discord keeps matches what it applied. Plugins
/// aren't asked again.
pub fn apply(batch: u64) {
    let done = DONE.with(|d| std::mem::take(&mut *d.borrow_mut()));
    if done.is_empty() { return; }
    for a in event_addrs(batch) {
        let Some(w) = words(a) else { continue };
        let Some(d) = done.iter().find(|d| d.seq == w[1] && d.old_json == w[7]) else { continue };
        if unsafe { replace(a, &d.name, &d.json) } {
            static N: AtomicU64 = AtomicU64::new(0);
            if N.fetch_add(1, Ordering::Relaxed) < 5 { crate::log(&format!("gateway.apply: the batch still held the old event; now a {} too", d.name)); }
        }
    }
}

/// Stable 2.0.102170, (start, end, FNV of its code): "apply_batch" (whole),
const PARSE: (u64, u64, u64) = (0xbc68614, 0xbc6b180, 0xb2c536571b230207);
/// the gateway task's call to it (the client, the first event, the closures),
const PARSE_CALL: (u64, u64, u64) = (0xba3bfb8, 0xba3c0fc, 0x190d0d6a40f97f33);
/// the per-event "dispatch" closure its loop calls (whole),
const DISPATCH: (u64, u64, u64) = (0xba12018, 0xba12184, 0x5755dc1fe5e56167);
/// how an event's JSON is read (its three forms),
const JSON: (u64, u64, u64) = (0xce368dc, 0xce369c4, 0x84a6f9843e5257cf);
/// and how it is freed (form 0: the pointer, through the system `free`).
const JSON_DROP: (u64, u64, u64) = (0xb97d218, 0xb97d2e8, 0x62314ae4048287b0);

/// Hooks the parse step and its per-event closure, if this is the build
/// Vinny knows. `ids` are two free probe ids (parse, dispatch).
pub fn install(m: &vinny_hook::macho::MachO, slide: u64, ids: (u64, u64), hit: extern "C" fn(u64, *const [u64; 9])) -> Result<(), String> {
    for range in [PARSE, PARSE_CALL, DISPATCH, JSON, JSON_DROP] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    STRIDE.store(IN_BATCH, Ordering::Relaxed);
    vinny_hook::points::hookable(m, m.text_base + PARSE.0)?;
    vinny_hook::points::hookable(m, m.text_base + DISPATCH.0)?;
    std::mem::forget(unsafe { vinny_hook::inline::probe((m.text_base + slide + DISPATCH.0) as usize, ids.1, hit)? });
    std::mem::forget(unsafe { vinny_hook::inline::probe((m.text_base + slide + PARSE.0) as usize, ids.0, hit)? });
    PARSE_HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

/// Research (VINNY_RESEARCH_BULK_DELETE=<n>, 1 to 100): every n single deletes in
/// a channel become one MESSAGE_DELETE_BULK before anything of Vinny's looks at
/// them, as if a moderator had purged those messages. The ones before the n-th
/// become updates that change nothing, so those messages stay until then. Works
/// with every plugin off too, to compare. Only the gateway's events: delete from
/// another client (Discord drops a message you delete in Vinny by itself).
fn research_bulk(event: u64) {
    static SIZE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());
    let size = *SIZE.get_or_init(|| {
        let n = std::env::var("VINNY_RESEARCH_BULK_DELETE").ok().and_then(|n| n.parse().ok()).filter(|n| (1..=100).contains(n)).unwrap_or(0);
        if n > 0 { crate::log(&format!("research: every {n} single delete(s) in a channel become a MESSAGE_DELETE_BULK")); }
        n
    });
    if size == 0 { return; }
    let Some(w) = words(event) else { return };
    if name_of(&w).as_deref() != Some("MESSAGE_DELETE") { return; }
    let Some(json) = json_of(&w) else { return };
    let client = client_key(CLIENT.with(|c| c.get()));
    let made = as_bulk(&mut HELD.lock().unwrap_or_else(|e| e.into_inner()), size, client, &json);
    if let Some((name, json)) = made && unsafe { replace(event, name, &json) } {
        crate::log(&format!("research: a MESSAGE_DELETE became a {name}{}", if name == "MESSAGE_UPDATE" { " that changes nothing (held for the bulk delete)" } else { "" }));
    }
}

/// Research (VINNY_RESEARCH_DELETE=<ending>): editing a message so that its text ends with
/// this makes the gateway's MESSAGE_UPDATE a MESSAGE_DELETE. This Discord takes the message for
/// deleted until it starts again; nothing is deleted on the server.
fn research_delete(event: u64) {
    static ENDING: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let Some(ending) = ENDING.get_or_init(|| std::env::var("VINNY_RESEARCH_DELETE").ok().filter(|e| !e.is_empty())) else { return };
    let Some(w) = words(event) else { return };
    if name_of(&w).as_deref() != Some("MESSAGE_UPDATE") { return; }
    let Some(made) = json_of(&w).and_then(|json| as_delete(&json, ending)) else { return };
    if unsafe { replace(event, "MESSAGE_DELETE", &made) } { crate::log("research: a MESSAGE_UPDATE became a MESSAGE_DELETE"); }
}

fn as_delete(json: &str, ending: &str) -> Option<String> {
    let d: serde_json::Value = serde_json::from_str(json).ok()?;
    if !d.get("content")?.as_str()?.ends_with(ending) { return None; }
    let mut made = serde_json::Map::new();
    for k in ["id", "channel_id", "guild_id"] { if let Some(v) = d.get(k).filter(|v| v.is_string()) { made.insert(k.into(), v.clone()); } }
    (made.contains_key("id") && made.contains_key("channel_id")).then(|| serde_json::Value::Object(made).to_string())
}

/// Deletes held for a made-up bulk delete: (client, channel), message ids.
type Held = ((u64, String), Vec<String>);

/// What a single delete becomes for [`research_bulk`] (the payload's "d", as an
/// event holds it).
fn as_bulk(held: &mut Vec<Held>, size: usize, client: u64, json: &str) -> Option<(&'static str, String)> {
    let mut d: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = |k: &str| d.get(k).and_then(|v| v.as_str()).map(String::from);
    let (id, channel) = (text("id")?, text("channel_id")?);
    let key = (client, channel);
    let at = held.iter().position(|(k, _)| *k == key).unwrap_or_else(|| { held.push((key, vec![])); held.len() - 1 });
    let ids = &mut held[at].1;
    if !ids.contains(&id) { ids.push(id.clone()); }
    if ids.len() < size { return Some(("MESSAGE_UPDATE", serde_json::json!({ "id": id, "channel_id": d["channel_id"] }).to_string())); }
    let ids = held.swap_remove(at).1;
    let o = d.as_object_mut()?;
    o.remove("id");
    o.insert("ids".into(), ids.into());
    Some(("MESSAGE_DELETE_BULK", d.to_string()))
}

/// Research (VINNY_SCAN_ADDR=<offset>): where events sit among a function's
/// arguments: x0..x7, inside the first 64 words of each, and one pointer
/// further. Event names, sizes and addresses only.
pub fn scan(label: &str, regs: &[u64; 9]) {
    static N: AtomicU64 = AtomicU64::new(0);
    if N.fetch_add(1, Ordering::Relaxed) >= 40 { return; }
    let describe = |a: u64, e: (u64, String, String)| format!("{} #{} {}b at {a:#x} json {:#x}", e.1, e.0, e.2.len(), safe_read(a + 56, 8).map_or(0, |b| word(&b, 0)));
    let mut found = vec![];
    for (i, &r) in regs.iter().enumerate().take(8) {
        if !event_addrs(r).is_empty() { found.push(format!("x{i}=batch")); }
        let Some(b) = safe_read(r, 64 * 8) else { continue };
        for k in 0..62 {
            let a = r + k as u64 * 8;
            if !event_addrs(a).is_empty() { found.push(format!("x{i}+{:#x}=batch", k * 8)); }
            if let Some(e) = event_at(a) { found.push(format!("x{i}+{:#x}=event({})", k * 8, describe(a, e))); }
            let p = word(&b, k);
            if !event_addrs(p).is_empty() { found.push(format!("*(x{i}+{:#x})=batch", k * 8)); }
            if let Some(e) = event_at(p) { found.push(format!("*(x{i}+{:#x})=event({})", k * 8, describe(p, e))); }
        }
    }
    crate::log(&format!("scan {label}: {}", if found.is_empty() { "nothing".into() } else { found.join(" ") }));
}

#[cfg(test)]
mod tests {

    #[test]
    fn each_client_has_its_own_account() {
        let mut accounts = Vec::new();
        assert!(remember(&mut accounts, 0xa0, 5));
        assert!(remember(&mut accounts, 0xb0, 6));
        assert!(!remember(&mut accounts, 0xa0, 5), "the same READY again");
        assert_eq!(pick(&accounts, 0xa0, 6), Some(5), "not the last READY's");
        assert_eq!(pick(&accounts, 0xb0, 6), Some(6));
        assert_eq!(pick(&accounts, 0xc0, 6), None, "a client without its own: nobody");
        assert_eq!(pick(&accounts, 0, 6), None, "no client on this thread");
        assert_eq!(pick(&[], 0xa0, 6), Some(6), "none known by client yet: the last READY's");
        assert_eq!(pick(&[], 0xa0, 0), None);
    }

    #[test]
    fn a_client_that_logs_out_is_forgotten() {
        let mut accounts = vec![(0xa0, 5), (0xb0, 6)];
        assert_eq!(forget(&mut accounts, 0xc0), None);
        assert_eq!(forget(&mut accounts, 0), None);
        assert_eq!(forget(&mut accounts, 0xa0), Some(5));
        assert_eq!(accounts, [(0xb0, 6)]);
        assert_eq!(pick(&accounts, 0xa0, 5), None, "its late events are nobody's");
        assert_eq!(on_screen(&accounts, 0xa0, 5), None, "nor is its window anybody's");
    }

    #[test]
    fn a_pretend_delete() {
        let made = as_delete(r#"{"id":"1","channel_id":"2","guild_id":null,"content":"hola borrar","author":{"id":"3"}}"#, "borrar").unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&made).unwrap(), serde_json::json!({ "id": "1", "channel_id": "2" }));
        assert_eq!(as_delete(r#"{"id":"1","channel_id":"2","content":"hola"}"#, "borrar"), None);
        assert_eq!(as_delete(r#"{"id":"1","channel_id":"2"}"#, "borrar"), None, "an embed that loaded");
    }

    #[test]
    fn the_account_on_screen() {
        let two = [(0xa0, 5), (0xb0, 6)];
        assert_eq!(on_screen(&two, 0xa0, 6), Some(5), "the screen's client, not the last READY's");
        assert_eq!(on_screen(&two, 0xb0, 5), Some(6));
        assert_eq!(on_screen(&two, 0, 6), None, "two signed in, the screen's client unknown: nobody");
        assert_eq!(on_screen(&two, 0xc0, 6), None);
        assert_eq!(on_screen(&[(0xa0, 5)], 0, 6), Some(5), "one signed in: that one");
        assert_eq!(on_screen(&[(0xa0, 5)], 0xb0, 6), None, "the window's client hasn't had its READY: not the other one");
        assert_eq!(on_screen(&[(0xa0, 5), (0xb0, 5)], 0, 6), Some(5), "one account in two clients");
        assert_eq!(on_screen(&[], 0, 6), Some(6), "none known by client yet: the last READY's");
        assert_eq!(on_screen(&[], 0, 0), None);
    }

    #[test]
    fn a_client_is_its_arc_whatever_points_to_it() {
        let arc = Box::new(0x1234_5678u64);
        let (a, b) = (Box::new(&*arc as *const u64 as u64), Box::new(&*arc as *const u64 as u64));
        let word = |w: &u64| w as *const u64 as u64;
        // Two `&Client`s (different words) holding the same `Arc`.
        let (one, two) = (Box::new(*a), Box::new(*b));
        assert_ne!(word(&one), word(&two));
        assert_eq!(client_key(word(&one)), client_key(word(&two)));
        assert_eq!(client_key(word(&one)), *a);
        assert_eq!(client_key(0), 0, "no client");
        assert_eq!(client_key(8), 0, "unreadable");
    }

    use super::*;

    /// A fake event in memory, laid out like Discord's, at the size it has in a batch.
    type Event = [u64; IN_BATCH / 8];
    fn fake(seq: u64, name: &str, json: &str) -> Box<Event> {
        let mut e = Box::new([0u64; IN_BATCH / 8]);
        e[..9].copy_from_slice(&[1, seq, name.len() as u64, text(name), name.len() as u64, 0, 0, text(json), json.len() as u64]);
        e
    }
    fn text(s: &str) -> u64 { malloc_copy(s.as_bytes()).unwrap() }
    fn at(e: &mut [u64]) -> u64 { e.as_mut_ptr() as u64 }
    fn free_all(ps: &[u64]) { for &p in ps { unsafe { c_free(p as *mut _) } } }

    #[test]
    fn replaces_name_and_json() {
        let mut e = fake(7, "MESSAGE_DELETE", r#"{"id":"1"}"#);
        let (old_name, old_json, a) = (e[3], e[7], at(&mut e[..]));
        assert!(unsafe { replace(a, "MESSAGE_UPDATE", r#"{"id":"1","content":"hi"}"#) });
        assert_eq!(event_at(a).unwrap(), (7, "MESSAGE_UPDATE".into(), r#"{"id":"1","content":"hi"}"#.into()));
        assert_eq!(safe_read(old_name, 14).unwrap(), b"MESSAGE_DELETE", "the old blocks are left alone");
        assert_eq!((e[2], e[4]), (14, 14), "a String that owns exactly its text");
        let (name2, json2) = (e[3], e[7]);
        assert!(unsafe { replace(a, "MESSAGE_UPDATE", "{}") });
        assert_eq!(e[3], name2, "the same name stays");
        assert!(unsafe { replace(a, "MESSAGE_DELETE_BULK", "{}") });
        assert_eq!((e[2], e[4], event_at(a).unwrap().1.as_str()), (19, 19, "MESSAGE_DELETE_BULK"));
        free_all(&[old_name, old_json, name2, json2, e[3], e[7]]);
    }

    #[test]
    fn reads_json_that_is_a_slice_of_the_payload() {
        let payload = r#"{"t":"MESSAGE_CREATE","d":{"id":"5"}}"#;
        let (start, end) = (26u64, 36u64);
        let p = text(payload);
        // {cap, ptr, len, start, end}; behind an Arc, the two counts come first.
        let boxed = [99u64, p, payload.len() as u64, start, end, 0];
        let shared = [1u64, 1, 99, p, payload.len() as u64, start, end, 0];
        for (tag, block) in [(1u64, boxed.as_ptr() as u64), (2, shared.as_ptr() as u64)] {
            let mut e = fake(3, "MESSAGE_CREATE", "{}");
            let own = e[7];
            // Only the low byte is the tag; the rest of the word is whatever was there.
            (e[6], e[7], e[8]) = (0xabcd_ef00 | tag, block, 0xdead);
            let a = at(&mut e[..]);
            assert_eq!(event_at(a).unwrap().2, r#"{"id":"5"}"#);
            assert!(unsafe { replace(a, "MESSAGE_CREATE", r#"{"id":"6"}"#) });
            assert_eq!(e[6], 0, "now text of its own");
            assert_eq!(event_at(a).unwrap().2, r#"{"id":"6"}"#);
            free_all(&[own, e[3], e[7]]);
        }
        // A slice past the payload's end isn't read.
        let bad = [99u64, p, 10, start, end, 0];
        assert_eq!(json_span(&[1, 1, 0, 0, 0, 0, 1, bad.as_ptr() as u64, 0]), None);
        free_all(&[p]);
    }

    #[test]
    fn what_isnt_an_event_is_left_alone() {
        let mut e = fake(7, "MESSAGE_DELETE", "{}");
        let a = at(&mut e[..]);
        e[0] = 2; // the loop's "no more events"
        assert!(event_at(a).is_none() && !unsafe { replace(a, "MESSAGE_UPDATE", "{}") });
        e[0] = 0; // an event without a sequence number
        assert!(event_at(a).is_some());
        e[6] = 3;
        assert!(event_at(a).is_none(), "a form of JSON Vinny doesn't know");
        free_all(&[e[3], e[7]]);
    }

    /// Plugins that keep creates and turn deletes into updates, recording what they were asked.
    fn deletes_kept(asked: &Mutex<Vec<String>>) -> impl Fn(Vec<(String, String)>) -> Vec<Option<(String, String)>> + '_ {
        move |evs| evs.into_iter().map(|(n, j)| {
            asked.lock().unwrap().push(n.clone());
            (n == "MESSAGE_DELETE").then(|| ("MESSAGE_UPDATE".to_string(), j.replace('}', r#","deleted":true}"#)))
        }).collect()
    }
    fn wanted() -> Vec<String> { ["MESSAGE_CREATE", "MESSAGE_DELETE"].map(String::from).to_vec() }

    #[test]
    fn a_batch_is_rewritten_event_by_event() {
        // As Discord's loop: the first event at the start of the batch, then
        // each one (the first too, moved) as the closure is called with it.
        let mut evs = [fake(7, "MESSAGE_DELETE", r#"{"id":"900003"}"#), fake(8, "MESSAGE_CREATE", r#"{"id":"900004"}"#), fake(9, "MESSAGE_DELETE", r#"{"id":"900005"}"#)];
        let old: Vec<u64> = evs.iter().flat_map(|e| [e[3], e[7]]).collect();
        let asked = Mutex::new(vec![]);
        let keep = deletes_kept(&asked);
        first(at(&mut evs[0][..]), &wanted(), &keep);
        assert_eq!(event_at(at(&mut evs[0][..])).unwrap().1, "MESSAGE_UPDATE");
        let mut batch = vec![];
        for e in &evs {
            let mut slot = e.clone();
            in_loop(at(&mut slot[..]), &wanted(), &keep);
            batch.extend_from_slice(&slot[..]);
        }
        assert_eq!(*asked.lock().unwrap(), ["MESSAGE_DELETE", "MESSAGE_CREATE", "MESSAGE_DELETE"], "each asked once");
        let vec = [3u64, batch.as_ptr() as u64, 3];
        apply(vec.as_ptr() as u64);
        let got = read_batch(vec.as_ptr() as u64);
        assert_eq!(got.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["MESSAGE_UPDATE", "MESSAGE_CREATE", "MESSAGE_UPDATE"]);
        assert_eq!(got[2].1, r#"{"id":"900005","deleted":true}"#);
        assert!(DONE.with(|d| d.borrow().is_empty()));
        let w = IN_BATCH / 8;
        free_all(&old);
        free_all(&[batch[3], batch[7], batch[2 * w + 3], batch[2 * w + 7]]);
    }

    #[test]
    fn single_deletes_become_a_bulk_delete_for_research() {
        let mut held = vec![];
        let del = |id: &str, ch: &str| format!(r#"{{"id":"{id}","channel_id":"{ch}","guild_id":"3"}}"#);
        let value = |j: &str| serde_json::from_str::<serde_json::Value>(j).unwrap();
        let (name, json) = as_bulk(&mut held, 1, 7, &del("1", "2")).unwrap();
        assert_eq!((name, value(&json)), ("MESSAGE_DELETE_BULK", serde_json::json!({"ids": ["1"], "channel_id": "2", "guild_id": "3"})));
        assert!(held.is_empty());
        // Two at a time, each channel and each client on its own.
        let (name, json) = as_bulk(&mut held, 2, 7, &del("1", "2")).unwrap();
        assert_eq!((name, value(&json)), ("MESSAGE_UPDATE", serde_json::json!({"id": "1", "channel_id": "2"})), "only the two fields Discord needs: it changes nothing");
        assert_eq!(as_bulk(&mut held, 2, 7, &del("5", "4")).unwrap().0, "MESSAGE_UPDATE");
        assert_eq!(as_bulk(&mut held, 2, 8, &del("1", "2")).unwrap().0, "MESSAGE_UPDATE");
        assert_eq!(as_bulk(&mut held, 2, 7, &del("1", "2")).unwrap().0, "MESSAGE_UPDATE", "the same one again");
        let (name, json) = as_bulk(&mut held, 2, 7, &del("6", "2")).unwrap();
        assert_eq!((name, &value(&json)["ids"]), ("MESSAGE_DELETE_BULK", &serde_json::json!(["1", "6"])));
        assert_eq!(held.len(), 2, "the other two still wait");
        assert_eq!(as_bulk(&mut held, 1, 7, "[]"), None);
    }

    /// A bulk delete, first in its batch or later, gets the plugins' answer.
    #[test]
    fn a_bulk_delete_is_rewritten_wherever_it_is() {
        let shorter = |evs: Vec<(String, String)>| evs.into_iter().map(|(n, _)| (n == "MESSAGE_DELETE_BULK").then(|| (n, r#"{"ids":["2"]}"#.to_string()))).collect();
        let bulk = r#"{"ids":["1","2"]}"#;
        let mut evs = [fake(7, "MESSAGE_DELETE_BULK", bulk), fake(8, "MESSAGE_DELETE_BULK", bulk)];
        let old: Vec<u64> = evs.iter().flat_map(|e| [e[3], e[7]]).collect();
        let wanted = vec!["MESSAGE_DELETE_BULK".to_string()];
        first(at(&mut evs[0][..]), &wanted, &shorter);
        for e in &mut evs {
            in_loop(at(&mut e[..]), &wanted, &shorter);
            assert_eq!(event_at(at(&mut e[..])).unwrap().2, r#"{"ids":["2"]}"#);
        }
        DONE.with(|d| d.borrow_mut().clear());
        free_all(&old);
        free_all(&[evs[0][7], evs[1][7]]);
    }

    #[test]
    fn only_before_applying() {
        assert_eq!(about_to_apply(&[1, 0x1000, 0, 0, 0, 0, 0, 0, 0]), Some(0x1000));
        assert_eq!(about_to_apply(&[1, 0x1000, 1, 0, 0, 0, 0, 0, 0]), None, "the closure's second call, after");
    }

    #[test]
    fn apply_brings_the_batch_in_line() {
        // An event rewritten in the loop, and a batch that still has the old one.
        let mut e = fake(7, "MESSAGE_DELETE", r#"{"id":"900007"}"#);
        let (name, json) = (e[3], e[7]);
        let in_batch = e.clone();
        let asked = Mutex::new(vec![]);
        in_loop(at(&mut e[..]), &wanted(), &deletes_kept(&asked));
        let vec = [1u64, in_batch.as_ptr() as u64, 1];
        assert_eq!(read_batch(vec.as_ptr() as u64)[0].0, "MESSAGE_DELETE");
        apply(vec.as_ptr() as u64);
        assert_eq!(read_batch(vec.as_ptr() as u64), [("MESSAGE_UPDATE".to_string(), r#"{"id":"900007","deleted":true}"#.to_string())]);
        assert_eq!(asked.lock().unwrap().len(), 1, "plugins asked once");
        free_all(&[name, json, e[3], e[7], in_batch[3], in_batch[7]]);
    }

    #[test]
    fn reads_a_batch() {
        let events = [fake(7, "MESSAGE_CREATE", "{}"), fake(8, "RESUMED", "null"), fake(12, "TYPING_START", "{}")];
        let buf: Vec<u64> = events.iter().flat_map(|e| e.iter().copied()).collect();
        let vec = [3u64, buf.as_ptr() as u64, 3];
        let got: Vec<String> = read_batch(vec.as_ptr() as u64).into_iter().map(|(n, _)| n).collect();
        assert_eq!(got, ["MESSAGE_CREATE", "TYPING_START"], "the one without an object is passed over");
        for e in &events { free_all(&[e[3], e[7]]); }
    }
    /// Needs the frozen copy of stable 2.0.102170 (`--ignored`).
    #[test]
    #[ignore]
    fn the_guards_fit_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let mut file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let fits = |file: &[u8], r: (u64, u64, u64)| crate::settings_menu::section_hash(&vinny_hook::macho::MachO::parse(file).unwrap(), r) == Some(r.2);
        let (base, text) = { let m = vinny_hook::macho::MachO::parse(&file).unwrap(); let t = m.section("__TEXT", "__text").unwrap(); (m.text_base, m.data.as_ptr() as usize - file.as_ptr() as usize + t.offset as usize - (t.addr - m.text_base) as usize) };
        for r in [PARSE, PARSE_CALL, DISPATCH, JSON, JSON_DROP] {
            assert!(fits(&file, r), "+{:#x}", r.0);
            file[text + r.0 as usize + 8] ^= 1;
            assert!(!fits(&file, r), "one changed bit is refused");
            file[text + r.0 as usize + 8] ^= 1;
        }
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for at in [PARSE.0, DISPATCH.0] { vinny_hook::points::hookable(&m, base + at).unwrap(); }
        let word = |off: u64| u32::from_le_bytes(file[text + off as usize..][..4].try_into().unwrap());
        let calls = |from: u64, to: u64| word(from) >> 26 == 0b100101 && (from as i64 + (((word(from) << 6) as i32) >> 6) as i64 * 4) as u64 == to;
        assert!(calls(0xba3c0dc, PARSE.0), "the connection task calls it");
    }

    /// What keeping a purged message rests on (`vault/Research/Bulk Deletes.md`):
    /// single and bulk deletes go to one function, read whole, that takes out
    /// only the ids in the event. Nothing is hooked there. Needs the frozen build.
    #[test]
    #[ignore]
    fn the_delete_reducer_is_the_one_read() {
        const REDUCER: (u64, u64, u64) = (0xe257ae8, 0xe25a480, 0xd0fac611e5f6f63c);
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(crate::settings_menu::section_hash(&m, REDUCER), Some(REDUCER.2));
        // Discord's table of handlers: {name, length, function}.
        let data = |off: u64, n: usize| { let vm = m.text_base + off; let s = m.sections.iter().find(|s| s.addr <= vm && vm < s.addr + s.size).unwrap(); let at = (s.offset as u64 + vm - s.addr) as usize; file[at..at + n].to_vec() };
        for (row, name) in [(0x1a802930, "MESSAGE_DELETE"), (0x1a802948, "MESSAGE_DELETE_BULK")] {
            let r = data(row, 24);
            assert_eq!(&data(word(&r, 0) & 0xffff_ffff, word(&r, 1) as usize)[..], name.as_bytes());
            assert_eq!(word(&r, 2) & 0xffff_ffff, REDUCER.0, "{name}");
        }
    }
}
