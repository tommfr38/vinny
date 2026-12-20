//! Handing Discord an event Vinny built (`Effect::Enqueue`): a MESSAGE_UPDATE
//! applied as if it had come from the gateway. MessageLogger's "Clear Message
//! History" uses it to drop the attachments it kept after an edit; DeArrow and
//! ValidUser send partial updates (only `id`, `channel_id` and the field they
//! change).
//!
//! Discord's own way (stable 2.0.101652, `vinny/Research/MessageLogger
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
//! The lock's order check panics (a panic in Discord's code ends the app) if
//! the thread already holds a cache guard, and the plugin thread is the one
//! the gateway waits on while holding that lock. So every update is applied on
//! Vinny's own thread, `vinny-inject`, in the order asked; nothing of Vinny's
//! is locked during the call. Logging is counts only (D15).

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
    let Some(calls) = CALLS.get().copied() else { return };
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
        let text = m.section("__TEXT", "__text").unwrap();
        for r in [APPLY, VISITOR, REDUCER] {
            let mut other = file.clone();
            let at = (text.offset + m.text_base + r.0 + 8 - text.addr) as usize;
            other[at] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit is refused");
        }
    }
}
