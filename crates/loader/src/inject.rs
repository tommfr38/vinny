//! Handing Discord an event Vinny built (`Effect::Enqueue`): a MESSAGE_UPDATE
//! applied as if it had come from the gateway. MessageLogger's "Clear Message
//! History" uses it to drop the attachments it kept after an edit; DeArrow and
//! ValidUser send partial updates (only `id`, `channel_id` and the field they
//! change).
//!
//! Discord's own way (stable 2.0.101652, `vault/Research/MessageLogger
//! Media.md` § "Applying an update Vinny builds"): `+0xad3f43c(&Client, &Args,
//! &Location) -> x8 Out` takes an event's name and JSON text, takes the cache
//! write lock itself, applies it through the same `+0xd265194` the gateway's
//! batches use (so the same MESSAGE_UPDATE reducer, `+0xd39bb40`), releases
//! the lock and tells the views. `+0xb087280` (Remove Attachment, Suppress
//! Embeds, …) does exactly this with the server's answer, then sends local
//! event 9 `{channel}` through `+0xafb4fb8`; Vinny does the same, with its own
//! JSON. The event never passes Vinny's gateway hooks, so plugins don't
//! rewrite what they built themselves.
//!
//! Partial updates: only `id` and `channel_id` are required by Discord's
//! `MessageUpdate`; every other field left out is None, and the reducer keeps
//! what the message had (attachments are replaced only when the update has
//! them).
//!
//! Discord's own local MESSAGE_UPDATEs (the server's answer to Remove
//! Attachment, Modify, Suppress Embeds, …: `+0xb087280` turns it into JSON and
//! calls the local apply) never pass the gateway either, so Vinny stands in
//! for the local apply too ([`install_own`]): a MESSAGE_UPDATE that a running
//! plugin rewrites gets the same rewrite as the gateway's, as Vencord's patch
//! of the store's handler sees every source. Not Vinny's own (`vinny-inject`)
//! and not the optimistic edit (the gateway's echo carries the edit, as in
//! Vencord; a refused one leaves nothing behind). `vault/Research/MessageLogger
//! Media.md` § "Own edits' local apply (agent 12)".
//!
//! The lock's order check panics (a panic in Discord's code ends the app) if
//! the thread already holds a cache guard, and the plugin thread is the one
//! the gateway waits on while holding that lock. So every update is applied on
//! Vinny's own thread, `vinny-inject`, in the order asked; nothing of Vinny's
//! is locked during the call. Logging is counts only (D15).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use vinny_hook::inline::safe_read;

/// Stable 2.0.101652, (start, end, FNV of its code): the local apply (whole),
const APPLY: (u64, u64, u64) = (0xad3f43c, 0xad3f5d8, 0xf2b21956e88a58ad);
/// the cache write lock it takes (with the lock-order check),
const LOCK: (u64, u64, u64) = (0xb7d3068, 0xb7d313c, 0x827d56ef5a7c5c6c);
/// its "on the client's own runtime?" test (off it, waiters are signalled),
const RUNTIME: (u64, u64, u64) = (0xb5944ac, 0xb5945b0, 0xae9b34e6dde632ad);
/// apply by name under the lock, the name → kind step and the kind's apply
/// (the one the gateway's batches use),
const BY_NAME: (u64, u64, u64) = (0xb76c738, 0xb76c82c, 0x690cf09d232c304a);
const PARSE: (u64, u64, u64) = (0xd27c838, 0xd27c898, 0x564e8e4bb4e82503);
const KIND: (u64, u64, u64) = (0xd597d54, 0xd597f5c, 0x6cbe8d043157cb03);
const APPLY_KIND: (u64, u64, u64) = (0xd265194, 0xd265378, 0xc4aee9ae0141bdb7);
/// the release that tells the views (its result: the 0x18 bytes after the flag),
const PUBLISH: (u64, u64, u64) = (0xb0fdc10, 0xb0fe154, 0x9d2a1e0f1be9e5c8);
/// how that result is dropped (its 0xa8-byte items, then its buffer),
const DROP_ITEMS: (u64, u64, u64) = (0xd62dab0, 0xd62db48, 0xd2684680e007d48d);
const DROP_BUF: (u64, u64, u64) = (0x6a68f1c, 0x6a68f28, 0xf71f881f8bc38281);
/// local event dispatch (event 9 `{channel}` redraws a channel),
const LOCAL_EVENT: (u64, u64, u64) = (0xafb4fb8, 0xafb5a14, 0xd525d03c71247c3b);
/// Discord's own local MESSAGE_UPDATE (the name, the key and event 9 come from it),
const DISCORDS_OWN: (u64, u64, u64) = (0xb087280, 0xb087494, 0xe522a46b2d855db5);
/// MessageUpdate's JSON visitor (only `id` and `channel_id` required),
const VISITOR: (u64, u64, u64) = (0xdb07dfc, 0xdb0a5c0, 0x2e7b666cbe6e18d7);
/// and the MESSAGE_UPDATE reducer (attachments kept unless the update has them).
const REDUCER: (u64, u64, u64) = (0xd39bb40, 0xd39fc10, 0x23ae2371891bf275);
const GUARDS: [(u64, u64, u64); 14] = [APPLY, LOCK, RUNTIME, BY_NAME, PARSE, KIND, APPLY_KIND, PUBLISH, DROP_ITEMS, DROP_BUF, LOCAL_EVENT, DISCORDS_OWN, VISITOR, REDUCER];

/// For standing in for the local apply: the optimistic edit (its call returns
/// to [`OPTIMISTIC_RETURN`]), Remove Attachment's task, the JSON writer of the
/// Message (snowflakes as strings, `attachments` always written), the rollback
/// of a refused edit and the outbox that calls it only on a refusal.
const OPTIMISTIC_EDIT: (u64, u64, u64) = (0xb0f81e8, 0xb0f861c, 0x8cb2d8dcf86d1d52);
const OPTIMISTIC_RETURN: u64 = 0xb0f844c;
const REMOVE: (u64, u64, u64) = (0x547d34c, 0x547dc88, 0xcbfd6f905ac4e643);
const TO_JSON: (u64, u64, u64) = (0xdabd188, 0xdabd198, 0x763150e568e171e6);
const MESSAGE_JSON: (u64, u64, u64) = (0xda91f2c, 0xda926ac, 0x2f4e9519e831c639);
const MESSAGE_JSON_HEAD: (u64, u64, u64) = (0xda91ad4, 0xda91f2c, 0x225fa741cea619c6);
const SNOWFLAKE_JSON: (u64, u64, u64) = (0xdac3880, 0xdac3974, 0xb0ba8c5950ca1e4c);
const ROLLBACK: (u64, u64, u64) = (0xb0f6dd8, 0xb0f6fd4, 0x3e8932e256d66fc7);
const ROLLBACK_TAKE: (u64, u64, u64) = (0xb0f7fbc, 0xb0f81e8, 0xcf34be4260e32a39);
const OUTBOX: (u64, u64, u64) = (0xaefbde8, 0xaefeec4, 0xb5c34e2e48831cd2);
const OWN_GUARDS: [(u64, u64, u64); 10] = [OPTIMISTIC_EDIT, REMOVE, TO_JSON, MESSAGE_JSON, MESSAGE_JSON_HEAD, SNOWFLAKE_JSON, ROLLBACK, ROLLBACK_TAKE, OUTBOX, DISCORDS_OWN];
/// Discord's local apply, past the stand-in (0: not standing in).
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where Discord's code is loaded (`text_base + slide`).
static BASE: AtomicU64 = AtomicU64::new(0);
thread_local! {
    /// Set on `vinny-inject`: what Vinny applies isn't rewritten again.
    static VINNYS_OWN: Cell<bool> = const { Cell::new(false) };
}
/// The longest JSON a local MESSAGE_UPDATE is read for (a message is far less).
const MAX_JSON: usize = 4 << 20;

/// `core::panic::Location` of ops/group_dms.rs:49, the one every caller of
/// `APPLY` read passes (`+0xb087280`, `+0xb0f81e8`, `+0xafabcd4`, …).
const LOCATION: u64 = 0x18e786f0;
const LOCATION_FILE: &[u8] = b"ops/group_dms.rs";
const LOCATION_LINE: u32 = 49;

const MESSAGE_UPDATE: &str = "MESSAGE_UPDATE";
/// The "what changed" key Discord gives a MESSAGE_UPDATE: `Channel(channel)`'s
/// message list (`+0xb087280`: byte 1 at +0, the channel at +8, byte 0x0b at +0x18).
const KEY_CHANNEL: u8 = 1;
const KEY_MESSAGES: u8 = 0x0b;
/// Local event "this channel's messages changed".
const EVENT_CHANNEL: u8 = 9;

/// The local apply's second argument.
#[repr(C)]
struct Args { name: *const u8, name_len: usize, json: *const u8, json_len: usize, key: *const [u8; 32] }

/// What the local apply answers (0x20 bytes through x8): whether Discord
/// applied the event, then a `Vec` of 0xa8-byte changes Discord's own callers
/// drop (cap `u64::MAX`: none).
#[repr(C)]
#[derive(Clone, Copy)]
struct Out { applied: u8, _pad: [u8; 7], changes: [u64; 3] }

type ApplyFn = unsafe extern "C-unwind" fn(*const u64, *const Args, u64) -> Out;
type DropFn = unsafe extern "C-unwind" fn(*mut [u64; 3]);
type LocalEventFn = unsafe extern "C-unwind" fn(*const u64, *const [u8; 0xb0], u64, u64);

/// Discord's functions, once checked.
#[derive(Clone, Copy)]
struct Calls { apply: ApplyFn, drop_items: DropFn, drop_buf: DropFn, local_event: LocalEventFn, location: u64 }

static CALLS: OnceLock<Calls> = OnceLock::new();
/// 0: not tried yet; 1: on; 2: this build was refused.
static STATE: AtomicU8 = AtomicU8::new(0);

/// How long a plugin's start waits for the check below. Vinny's core boots
/// plugins on its own thread while the hooks are still going in (`lib.rs`
/// starts the core first), which takes about a second.
const WAIT: Duration = Duration::from_secs(5);
/// Set once a wait ran out: the check never ran (the hooks stopped early), and
/// later plugins aren't kept waiting again.
static GAVE_UP: AtomicBool = AtomicBool::new(false);

/// Whether plugins can hand Discord a MESSAGE_UPDATE ([`message_update`]):
/// waits (at most [`WAIT`], once) for this module's check, and needs the
/// gateway hook too, where Vinny meets Discord's clients. Err: a plugin that
/// needs it would run and do nothing.
pub fn ready() -> Result<(), String> {
    let until = Instant::now() + if cfg!(test) { Duration::ZERO } else { WAIT };
    loop {
        match STATE.load(Ordering::Relaxed) {
            1 => break,
            2 => return Err("this Discord build isn't one Vinny can hand events to".into()),
            _ if GAVE_UP.load(Ordering::Relaxed) || Instant::now() >= until => {
                GAVE_UP.store(true, Ordering::Relaxed);
                return Err("Vinny's hooks didn't get as far as handing Discord events".into());
            }
            _ => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    if !crate::gateway::PARSE_HOOKED.load(Ordering::Relaxed) {
        return Err("the gateway hook is off, so Vinny never meets Discord's clients".into());
    }
    Ok(())
}

/// Checks Discord's functions are the ones Vinny knows (nothing is patched).
fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    Ok(())
}

/// Finds Discord's local apply, if this is the build Vinny knows. Nothing is
/// hooked; Discord's clients are kept track of from here on (`forget.rs`).
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let r = check(m).and_then(|()| {
        let at = |o: u64| m.text_base + slide + o;
        let loc = at(LOCATION);
        let ok = safe_read(loc, 24).is_some_and(|l| {
            let word = |i: usize| u64::from_le_bytes(l[i * 8..i * 8 + 8].try_into().unwrap());
            let (ptr, len, line) = (word(0), word(1), u32::from_le_bytes(l[16..20].try_into().unwrap()));
            line == LOCATION_LINE && len < 256 && safe_read(ptr, len as usize).is_some_and(|f| f.ends_with(LOCATION_FILE))
        });
        if !ok { return Err("ops/group_dms.rs:49's location isn't where Vinny knows".into()); }
        // SAFETY: each address was checked above to hold the function Vinny read.
        let calls = unsafe {
            Calls {
                apply: std::mem::transmute::<usize, ApplyFn>(at(APPLY.0) as usize),
                drop_items: std::mem::transmute::<usize, DropFn>(at(DROP_ITEMS.0) as usize),
                drop_buf: std::mem::transmute::<usize, DropFn>(at(DROP_BUF.0) as usize),
                local_event: std::mem::transmute::<usize, LocalEventFn>(at(LOCAL_EVENT.0) as usize),
                location: loc,
            }
        };
        let _ = CALLS.set(calls);
        Ok(())
    });
    STATE.store(if r.is_ok() { 1 } else { 2 }, Ordering::Relaxed);
    if r.is_ok() { crate::forget::track(); }
    r
}

/// Stands in for Discord's local apply (after [`install`] found it): plugins
/// rewrite Discord's own local MESSAGE_UPDATEs as they do the gateway's.
pub fn install_own(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if STATE.load(Ordering::Relaxed) != 1 { return Err("Discord's local apply wasn't found".into()); }
    for range in OWN_GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    // The optimistic edit's call is the one passed over by its return address.
    let at = m.text_base + slide + OPTIMISTIC_RETURN - 4;
    let call = safe_read(at, 4).map(|b| u32::from_le_bytes(b[..4].try_into().unwrap())).ok_or("the optimistic edit's call isn't readable")?;
    if !calls_to(call, at, m.text_base + slide + APPLY.0) {
        return Err("the optimistic edit doesn't call the local apply where Vinny knows".into());
    }
    vinny_hook::points::hookable(m, m.text_base + APPLY.0)?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    // SAFETY: APPLY was checked to be Discord's local apply; the stand-in has its ABI.
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + APPLY.0) as usize, local_apply as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

/// Whether `word`, at `at`, is a `bl` to `target`.
fn calls_to(word: u32, at: u64, target: u64) -> bool {
    word & 0xfc00_0000 == 0x9400_0000 && at.wrapping_add(((((word << 6) as i32) >> 6) as i64 * 4) as u64) == target
}

/// The return address of the function this is inlined into (its frame record's).
#[inline(always)]
fn return_address() -> u64 {
    let fp: u64;
    #[cfg(target_arch = "aarch64")]
    unsafe { std::arch::asm!("mov {}, x29", out(reg) fp, options(nomem, nostack, preserves_flags)) };
    #[cfg(not(target_arch = "aarch64"))]
    { fp = 0; }
    if fp == 0 { return 0; }
    safe_read(fp + 8, 8).map_or(0, |b| u64::from_le_bytes(b[..8].try_into().unwrap()))
}

/// Discord's local apply, with Vinny in front.
unsafe extern "C-unwind" fn local_apply(client: *const u64, args: *const Args, location: u64) -> Out {
    let back = return_address();
    // SAFETY: set before the hook went in, to the trampoline of Discord's function.
    let original: ApplyFn = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    let json = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { rewritten(client, args, back) })).ok().flatten();
    match json {
        Some(json) => {
            let a = unsafe { &*args };
            let copy = Args { name: a.name, name_len: a.name_len, json: json.as_ptr(), json_len: json.len(), key: a.key };
            unsafe { original(client, &copy, location) }
        }
        None => unsafe { original(client, args, location) },
    }
}

/// What the plugins make of a local MESSAGE_UPDATE Discord is applying (None:
/// Discord's own goes ahead). `back`: where the call returns to.
///
/// # Safety
/// `args` is the local apply's live second argument.
unsafe fn rewritten(client: *const u64, args: *const Args, back: u64) -> Option<String> {
    static REWROTE: AtomicU64 = AtomicU64::new(0);
    static PASSED: AtomicU64 = AtomicU64::new(0);
    if VINNYS_OWN.with(Cell::get) { return None; }
    let a = unsafe { &*args };
    if a.name_len != MESSAGE_UPDATE.len() || safe_read(a.name as u64, a.name_len)? != MESSAGE_UPDATE.as_bytes() { return None; }
    if !crate::gateway::REWRITTEN.lock().is_ok_and(|w| w.iter().any(|e| e == MESSAGE_UPDATE)) { return None; }
    let from = back.wrapping_sub(BASE.load(Ordering::Relaxed));
    if from == OPTIMISTIC_RETURN {
        static SKIPPED: AtomicU64 = AtomicU64::new(0);
        log_first(&SKIPPED, 5, "local apply: Discord's optimistic edit passed over (the gateway's echo carries it)");
        return None;
    }
    if a.json_len == 0 || a.json_len > MAX_JSON { return None; }
    let json = String::from_utf8(safe_read(a.json as u64, a.json_len)?).ok()?;
    let me = crate::gateway::me_of(client as u64);
    match crate::native::rewrite_for(vec![(MESSAGE_UPDATE.into(), json)], me).into_iter().next().flatten() {
        Some((name, json)) if name == MESSAGE_UPDATE => {
            let n = REWROTE.fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 20 || n % 100 == 0 { crate::log(&format!("local apply: plugins rewrote one of Discord's own MESSAGE_UPDATEs (from +{from:#x}; {n} so far)")); }
            Some(json)
        }
        Some(_) => { log_first(&PASSED, 5, "local apply: a plugin wanted Discord's own MESSAGE_UPDATE turned into another event; it went ahead as it was"); None }
        None => {
            static WENT: AtomicU64 = AtomicU64::new(0);
            log_first(&WENT, 10, &format!("local apply: Discord's own MESSAGE_UPDATE from +{from:#x} went ahead as it was"));
            None
        }
    }
}

/// A snowflake as Discord's JSON has it: a string of digits, or a number.
fn snowflake(v: &Value) -> Option<u64> {
    match v {
        Value::String(s) if !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit()) => s.parse().ok(),
        Value::Number(n) => n.as_u64(),
        _ => None,
    }.filter(|&id| id != 0)
}

/// A MESSAGE_UPDATE ready for Discord: its channel and its JSON text (the
/// payload's `d`, as the gateway hands it on).
#[derive(Debug, PartialEq)]
struct Update { channel: u64, json: String }

/// Checks what a plugin built: an object (or a whole gateway payload, whose
/// `d` is taken) with the two fields Discord requires, `id` and `channel_id`.
/// Without them Discord would refuse it anyway, silently.
fn shape(data: &Value) -> Result<Update, &'static str> {
    let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { data };
    if !d.is_object() { return Err("not a JSON object"); }
    if d.get("id").and_then(snowflake).is_none() { return Err("no message id"); }
    let channel = d.get("channel_id").and_then(snowflake).ok_or("no channel id")?;
    Ok(Update { channel, json: d.to_string() })
}

/// The "what changed" key for `channel`'s messages.
fn key(channel: u64) -> [u8; 32] {
    let mut k = [0u8; 32];
    k[0] = KEY_CHANNEL;
    k[8..16].copy_from_slice(&channel.to_le_bytes());
    k[0x18] = KEY_MESSAGES;
    k
}

/// Local event 9: `channel`'s messages changed.
fn channel_event(channel: u64) -> [u8; 0xb0] {
    let mut e = [0u8; 0xb0];
    e[0] = EVENT_CHANNEL;
    e[8..16].copy_from_slice(&channel.to_le_bytes());
    e
}

/// Applies one MESSAGE_UPDATE on `client` (a `&Client`), as `+0xb087280`
/// does: the local apply, its result dropped, then event 9. True if Discord
/// applied it. Must run on a thread holding no cache guard.
///
/// # Safety
/// `calls` are Discord's functions (or stand-ins with their ABI) and `client`
/// a live `&Client` held strongly for the call.
unsafe fn apply_one(calls: &Calls, client: *const u64, channel: u64, json: &str) -> bool {
    let k = key(channel);
    let args = Args { name: MESSAGE_UPDATE.as_ptr(), name_len: MESSAGE_UPDATE.len(), json: json.as_ptr(), json_len: json.len(), key: &k };
    let out = unsafe { (calls.apply)(client, &args, calls.location) };
    // Discord's own callers drop the changes in both outcomes, unless there are none.
    let mut changes = out.changes;
    if changes[0] != u64::MAX {
        unsafe {
            (calls.drop_items)(&mut changes);
            (calls.drop_buf)(&mut changes);
        }
    }
    let event = channel_event(channel);
    unsafe { (calls.local_event)(client, &event, 0, 0) };
    out.applied & 1 == 1
}

/// (account, update); account 0: not known.
type Job = (u64, Update);
static WORK: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();

/// Logs `what` the first `n` times only.
fn log_first(counter: &AtomicU64, n: u64, what: &str) {
    if counter.fetch_add(1, Ordering::Relaxed) < n { crate::log(what); }
}

/// Hands Discord a MESSAGE_UPDATE a plugin built (`data`: the message, whole
/// or partial, with `id` and `channel_id`), for `account`'s client (none: the
/// client that last saw the channel). It is applied soon, on Vinny's own
/// thread, in the order asked. Err: it won't be (why, without any of its data).
pub fn message_update(account: Option<u64>, data: &Value) -> Result<(), String> {
    if STATE.load(Ordering::Relaxed) != 1 || CALLS.get().is_none() {
        return Err("off on this Discord build (or not set up yet)".into());
    }
    let update = shape(data).map_err(|e| e.to_string())?;
    let tx = WORK.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new().name("vinny-inject".into()).spawn(move || {
            VINNYS_OWN.with(|o| o.set(true));
            while let Ok(job) = rx.recv() {
                if let Err(e) = std::panic::catch_unwind(|| run(job)) {
                    let why = e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default();
                    crate::log(&format!("inject panicked: {}", why.chars().take(160).collect::<String>()));
                }
            }
        });
        if let Err(e) = spawned { crate::log(&format!("inject: couldn't start its thread: {e}")); }
        Mutex::new(tx)
    });
    tx.lock().map_err(|_| "its queue is broken".to_string())?.send((account.unwrap_or(0), update)).map_err(|_| "its thread is gone".to_string())
}

/// Any event a plugin hands Discord (`Effect::Enqueue`). Only MESSAGE_UPDATE
/// has Discord's local apply worked out; anything else is refused.
pub fn enqueue(account: Option<u64>, event: &str, data: &Value) -> Result<(), String> {
    match event {
        MESSAGE_UPDATE => message_update(account, data),
        _ => Err("only MESSAGE_UPDATE can be handed to Discord yet".into()),
    }
}

/// One update, on `vinny-inject`.
fn run((account, update): Job) {
    static APPLIED: AtomicU64 = AtomicU64::new(0);
    static REFUSED: AtomicU64 = AtomicU64::new(0);
    static NO_CLIENT: AtomicU64 = AtomicU64::new(0);
    let Some(mut calls) = CALLS.get().copied() else { return };
    // Past Vinny's stand-in, if it is in: what Vinny built isn't rewritten again.
    let original = ORIGINAL.load(Ordering::Relaxed);
    if original != 0 {
        // SAFETY: the trampoline of Discord's local apply, same ABI.
        calls.apply = unsafe { std::mem::transmute::<usize, ApplyFn>(original as usize) };
    }
    // SAFETY: the client is held strongly by `with_client` for the call; this
    // thread holds no cache guard of Discord's.
    match crate::forget::with_client(account, update.channel, |client| unsafe { apply_one(&calls, client, update.channel, &update.json) }) {
        Some(true) => {
            let n = APPLIED.fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 20 || n % 100 == 0 { crate::log(&format!("inject: Discord applied a MESSAGE_UPDATE Vinny built ({n} so far)")); }
        }
        Some(false) => {
            let n = REFUSED.load(Ordering::Relaxed) + 1;
            log_first(&REFUSED, 10, &format!("inject: Discord didn't apply a MESSAGE_UPDATE Vinny built ({} bytes; {n} so far)", update.json.len()));
        }
        None => log_first(&NO_CLIENT, 10, "inject: no Discord client to apply a MESSAGE_UPDATE on (none signed in yet)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_plugins_build_is_checked() {
        // MessageLogger: the whole message.
        let full = json!({"id": "1300000000000000001", "channel_id": "1200000000000000002", "content": "x", "attachments": []});
        let u = shape(&full).unwrap();
        assert_eq!(u.channel, 1200000000000000002);
        assert_eq!(serde_json::from_str::<Value>(&u.json).unwrap(), full);
        // DeArrow, ValidUser: partial ones.
        assert_eq!(shape(&json!({"id": "1", "channel_id": "2", "embeds": []})).unwrap().channel, 2);
        assert_eq!(shape(&json!({"id": 1, "channel_id": 2, "mentions": []})).unwrap().channel, 2, "numbers too");
        // A whole gateway payload: its d.
        let whole = json!({"op": 0, "t": "MESSAGE_UPDATE", "d": {"id": "5", "channel_id": "6"}});
        assert_eq!(shape(&whole).unwrap(), Update { channel: 6, json: r#"{"channel_id":"6","id":"5"}"#.into() });
        // What Discord would refuse.
        assert_eq!(shape(&json!({"channel_id": "2"})), Err("no message id"));
        assert_eq!(shape(&json!({"id": "1"})), Err("no channel id"));
        assert_eq!(shape(&json!({"id": "x1", "channel_id": "2"})), Err("no message id"));
        assert_eq!(shape(&json!({"id": "1", "channel_id": "0"})), Err("no channel id"));
        assert_eq!(shape(&json!({"id": "1", "channel_id": "-2"})), Err("no channel id"));
        assert_eq!(shape(&json!([1, 2])), Err("not a JSON object"));
        assert_eq!(shape(&json!({"id": "123456789012345678901", "channel_id": "2"})), Err("no message id"), "past u64");
    }

    #[test]
    fn key_and_event_are_discords() {
        let k = key(0x1122_3344_5566_7788);
        assert_eq!((k[0], &k[8..16], k[0x18]), (1, &0x1122_3344_5566_7788u64.to_le_bytes()[..], 0x0b));
        assert!(k[1..8].iter().chain(&k[16..0x18]).chain(&k[0x19..]).all(|&b| b == 0));
        let e = channel_event(7);
        assert_eq!((e[0], u64::from_le_bytes(e[8..16].try_into().unwrap())), (9, 7));
        assert!(e[16..].iter().all(|&b| b == 0));
    }

    #[test]
    fn not_ready_before_the_check() {
        // In tests nothing installs: the wait doesn't happen, and it says why.
        assert!(ready().is_err());
        assert!(message_update(None, &json!({"id": "1", "channel_id": "2"})).is_err(), "nothing queued without Discord's functions");
    }

    #[test]
    fn the_optimistic_edits_call_is_read_right() {
        // +0xb0f8448: `bl 0x10ad3f43c` (seen with llvm-objdump).
        let (at, target) = (0x10b0f8448u64, 0x10ad3f43cu64);
        let word = 0x9400_0000 | ((target.wrapping_sub(at) as i64 / 4) as u32 & 0x03ff_ffff);
        assert!(calls_to(word, at, target));
        assert!(!calls_to(word, at, target + 4));
        assert!(!calls_to(word & !0x8000_0000, at, target), "b, not bl");
        assert!(calls_to(0x97ff_ffff, 0x1000, 0xffc), "backwards");
    }

    #[test]
    fn only_message_update_is_handed_on() {
        assert!(enqueue(None, "MESSAGE_CREATE", &json!({"id": "1", "channel_id": "2"})).is_err());
    }

    /// What the stand-ins saw: (client word, name, json, key channel, key bytes ok, location).
    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    static ANSWER: Mutex<(u8, [u64; 3])> = Mutex::new((0, [0; 3]));

    unsafe extern "C-unwind" fn fake_apply(client: *const u64, args: *const Args, location: u64) -> Out {
        let a = unsafe { &*args };
        let text = |p: *const u8, n: usize| String::from_utf8(unsafe { std::slice::from_raw_parts(p, n) }.to_vec()).unwrap();
        let k = unsafe { *a.key };
        SEEN.lock().unwrap().push(format!("apply {:#x} {} {} {} {:#x}", unsafe { *client }, text(a.name, a.name_len), text(a.json, a.json_len),
            u64::from_le_bytes(k[8..16].try_into().unwrap()), location));
        let (applied, changes) = *ANSWER.lock().unwrap();
        Out { applied, _pad: [0; 7], changes }
    }
    unsafe extern "C-unwind" fn fake_drop_items(v: *mut [u64; 3]) { SEEN.lock().unwrap().push(format!("items {:?}", unsafe { *v })); }
    unsafe extern "C-unwind" fn fake_drop_buf(v: *mut [u64; 3]) { SEEN.lock().unwrap().push(format!("buffer {:?}", unsafe { *v })); }
    unsafe extern "C-unwind" fn fake_event(client: *const u64, e: *const [u8; 0xb0], a: u64, b: u64) {
        let e = unsafe { &*e };
        SEEN.lock().unwrap().push(format!("event {:#x} {} {} {a} {b}", unsafe { *client }, e[0], u64::from_le_bytes(e[8..16].try_into().unwrap())));
    }
    const FAKES: Calls = Calls { apply: fake_apply, drop_items: fake_drop_items, drop_buf: fake_drop_buf, local_event: fake_event, location: 0x4c0c };

    fn applied(answer: (u8, [u64; 3])) -> (bool, Vec<String>) {
        *ANSWER.lock().unwrap() = answer;
        SEEN.lock().unwrap().clear();
        let cell = 0xc11e_u64;
        let ok = unsafe { apply_one(&FAKES, &cell, 42, r#"{"id":"1","channel_id":"42"}"#) };
        (ok, std::mem::take(&mut *SEEN.lock().unwrap()))
    }

    #[test]
    fn applied_as_discord_applies_its_own() {
        let _one = ONE_AT_A_TIME.lock().unwrap();
        let (ok, seen) = applied((1, [4, 0x1000, 2]));
        assert!(ok);
        assert_eq!(seen, [
            r#"apply 0xc11e MESSAGE_UPDATE {"id":"1","channel_id":"42"} 42 0x4c0c"#,
            "items [4, 4096, 2]", "buffer [4, 4096, 2]", "event 0xc11e 9 42 0 0",
        ], "the changes dropped as Discord drops them, then the channel redrawn");
    }

    #[test]
    fn refused_or_without_changes() {
        let _one = ONE_AT_A_TIME.lock().unwrap();
        let (ok, seen) = applied((0, [0, 8, 0]));
        assert!(!ok, "Discord didn't apply it");
        assert_eq!(seen.len(), 4, "its (empty) changes are still dropped, as Discord's callers do: {seen:?}");
        let (ok, seen) = applied((1, [u64::MAX, 0, 0]));
        assert!(ok);
        assert_eq!(seen.iter().filter(|s| s.starts_with("items") || s.starts_with("buffer")).count(), 0, "no changes: nothing to drop");
        assert_eq!(seen.last().unwrap(), "event 0xc11e 9 42 0 0");
        let (ok, _) = applied((0xfe, [u64::MAX, 0, 0]));
        assert!(!ok, "only the low bit says applied");
    }

    // A stand-in written in assembly, called as Discord's function is: x0..x2
    // in, the 0x20-byte answer written through x8. It proves Rust passes `Out`'s
    // address in x8 and `Args`' fields where Discord reads them.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    std::arch::global_asm!(
        ".globl _vinny_inject_abi_probe",
        ".p2align 2",
        "_vinny_inject_abi_probe:",
        "mov w9, #1",
        "strb w9, [x8]",
        "ldr x9, [x1, #8]",
        "str x9, [x8, #8]",
        "ldr x9, [x1, #0x18]",
        "str x9, [x8, #0x10]",
        "ldr x9, [x1, #0x20]",
        "ldr x9, [x9, #8]",
        "add x9, x9, x2",
        "ldr x10, [x0]",
        "add x9, x9, x10",
        "str x9, [x8, #0x18]",
        "ret",
    );

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn the_answer_comes_back_through_x8() {
        unsafe extern "C-unwind" {
            fn vinny_inject_abi_probe(client: *const u64, args: *const Args, location: u64) -> Out;
        }
        let (cell, k, json) = (0x100u64, key(7), "{}abc");
        let args = Args { name: MESSAGE_UPDATE.as_ptr(), name_len: MESSAGE_UPDATE.len(), json: json.as_ptr(), json_len: json.len(), key: &k };
        let out = unsafe { vinny_inject_abi_probe(&cell, &args, 0x20) };
        assert_eq!(out.applied, 1);
        assert_eq!(out.changes, [14, 5, 7 + 0x20 + 0x100], "name len at +8, json len at +0x18, &key at +0x20, location in x2, &Client in x0");
        assert_eq!(std::mem::size_of::<Out>(), 0x20);
        assert_eq!(std::mem::size_of::<Args>(), 0x28);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101652.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101652/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        for range in OWN_GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + APPLY.0).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        for r in [APPLY, VISITOR, REDUCER] {
            let mut other = file.clone();
            let at = (text.offset + m.text_base + r.0 + 8 - text.addr) as usize;
            other[at] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit is refused");
        }
    }
}
