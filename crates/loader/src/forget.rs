//! Making Discord forget messages on demand: MessageLogger's "Clear Message
//! History" / "Clear Message Log" on a message it kept after a delete.
//!
//! Discord's own step for that (stable 2.0.102170): `+0xb85b0b4(client, &key,
//! 1, &channel, &message, &Location)` (1: how many keys) removes a message from
//! its channel if the channel is loaded (`+0xe19784c`: a lookup, never an
//! insert), and `+0xbb4c3b0(client, &event, 0, 0)` with local event 9 `{channel}` tells the
//! views (its last two are a list, none here, that only event 6 reads). That
//! is how Discord removes AutoMod-blocked messages (automod_blocked.rs:132,
//! the loop at `+0xbb597ac`); the redraw follows by itself.
//!
//! The remove takes Discord's cache write lock, and its lock-order check
//! panics (a panic in Discord's code aborts the app) if the thread already
//! holds a cache guard (`+0xc43bd68`, cache_lock.rs). So it runs on its own thread ("vinny-forget"), never
//! from a draw, a click or a gateway hook.
//!
//! `client` is `&Client`: a pointer to one word, the `Arc<ClientInner>`. The
//! gateway hook sees it (x0 of `gateway.parse`, every batch); Vinny keeps a
//! weak reference to each client it sees, and takes a strong one only while
//! calling. The weak count sits at +8 of the Arc's block, the strong at +0.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};

use vinny_hook::inline::safe_read;

/// Remove a message if its channel is loaded; the lookup it does that with;
/// local event dispatch.
const REMOVE: (u64, u64, u64) = (0xb85b0b4, 0xb85b22c, 0x05e884558a98e20f);
const LOOKUP: (u64, u64, u64) = (0xe19784c, 0xe197980, 0xf77dba5de5bd0d9d);
const LOCAL_EVENT: (u64, u64, u64) = (0xbb4c3b0, 0xbb4cf20, 0xbdf5a85ad4fda32d);
/// `core::panic::Location` of ops/messages.rs:1303 (Discord's own drop), for the remove's lock.
const LOCATION: u64 = 0x1a566840;
/// Where `ClientInner` keeps its cache (a pointer; the lock is 0x10 into it).
const CACHE: u64 = 0x7d8;

/// (remove, local event, location) addresses, once checked.
static FNS: OnceLock<(u64, u64, u64)> = OnceLock::new();

/// Clients Vinny holds a weak reference to (ArcInner addresses), the latest last.
static CLIENTS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
/// Channel → the client that saw it, once more than one client is known.
static CHANNELS: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);
thread_local! {
    /// The client of the gateway batch this thread is parsing.
    static BATCH_CLIENT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn word(b: &[u8], i: usize) -> u64 { u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()) }

/// A count word in Discord's memory, as an atomic.
fn count(at: u64) -> &'static AtomicUsize { unsafe { AtomicUsize::from_ptr(at as *mut usize) } }

/// Whether `inner` looks like a live `ArcInner<ClientInner>`.
fn looks_alive(inner: u64) -> bool {
    let Some(c) = safe_read(inner, 16) else { return false };
    let (strong, weak) = (word(&c, 0), word(&c, 1));
    (1..1 << 20).contains(&strong) && (1..1 << 20).contains(&weak) && safe_read(inner + CACHE, 8).is_some_and(|p| safe_read(word(&p, 0), 0x18).is_some())
}

/// `gateway.parse` is about to run with `client` (x0). Cheap when it's a client already known.
pub fn seen(client: u64) {
    let Some(inner) = safe_read(client, 8).map(|b| word(&b, 0)) else { return };
    BATCH_CLIENT.with(|c| c.set(inner));
    let mut clients = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
    if clients.last() == Some(&inner) { return; }
    if let Some(i) = clients.iter().position(|&c| c == inner) {
        clients.remove(i);
        clients.push(inner);
        return;
    }
    if (FNS.get().is_none() && !TRACK.load(Ordering::Relaxed)) || !looks_alive(inner) { return; }
    // A weak reference, as Arc::downgrade takes it (usize::MAX is its lock).
    let weak = count(inner + 8);
    loop {
        let w = weak.load(Ordering::Relaxed);
        if w == usize::MAX { std::hint::spin_loop(); continue; }
        if w >= 1 << 20 { return; }
        if weak.compare_exchange_weak(w, w + 1, Ordering::Acquire, Ordering::Relaxed).is_ok() { break; }
    }
    clients.push(inner);
    crate::log(&format!("forget: found Discord's client ({} so far)", clients.len()));
}

/// Clients are kept for another part of Vinny too (`inject.rs`), even if this
/// build refuses the remove: the list doesn't depend on its hashes.
static TRACK: AtomicBool = AtomicBool::new(false);

/// Keeps a weak reference to every client from now on, whatever `install` found.
pub fn track() { TRACK.store(true, Ordering::Relaxed); }

/// Runs `f` with a `&Client` (a pointer to the word holding the client's
/// `Arc`) for `account`'s client (0: not known), else the one that last saw
/// `channel`, holding a strong reference while it runs. None: no client alive.
/// No lock of Vinny's is held while `f` runs.
pub fn with_client<R>(account: u64, channel: u64, f: impl FnOnce(*const u64) -> R) -> Option<R> {
    let inner = client_for(account, channel).filter(|&c| upgrade(c))?;
    let cell: u64 = inner;
    let r = f(&cell);
    release(inner);
    Some(r)
}

/// The same for the client at `inner`, as Discord's own state names it, if it is still alive.
pub fn with_inner<R>(inner: u64, f: impl FnOnce(*const u64) -> R) -> Option<R> {
    if !CLIENTS.lock().is_ok_and(|c| c.contains(&inner)) || !upgrade(inner) { return None; }
    let r = f(&inner);
    release(inner);
    Some(r)
}

/// A message event in `channel` went through the batch this thread is parsing.
pub fn channel_seen(channel: u64) {
    if CLIENTS.lock().map_or(true, |c| c.len() < 2) { return; }
    let inner = BATCH_CLIENT.with(|c| c.get());
    if inner == 0 { return; }
    let mut m = CHANNELS.lock().unwrap_or_else(|e| e.into_inner());
    let m = m.get_or_insert_with(HashMap::new);
    if m.len() > 20_000 { m.clear(); }
    m.insert(channel, inner);
}

/// Whether `client` (a `&Client`, as Discord's functions get it) is one Vinny found.
pub fn knows(client: u64) -> bool {
    let Some(inner) = safe_read(client, 8).map(|b| word(&b, 0)) else { return false };
    CLIENTS.lock().is_ok_and(|c| c.contains(&inner))
}

/// The client to use for `channel`: `account`'s own (0: not known), else the
/// one that last saw the channel. With two accounts in one chat, each client
/// keeps its own copy, so the account says which. (`gateway`'s client keys
/// are the same `ArcInner` addresses as [`CLIENTS`].)
fn client_for(account: u64, channel: u64) -> Option<u64> {
    let own = (account != 0).then(|| crate::gateway::client_of(account)).flatten();
    let known = CHANNELS.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(&channel).copied()));
    let clients = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
    own.filter(|c| clients.contains(c)).or_else(|| known.filter(|c| clients.contains(c))).or_else(|| clients.last().copied())
}

/// A strong reference for a call, if the client is still alive.
pub(crate) fn upgrade(inner: u64) -> bool {
    let strong = count(inner);
    let mut s = strong.load(Ordering::Relaxed);
    loop {
        if s == 0 || s >= 1 << 20 { return false; }
        match strong.compare_exchange_weak(s, s + 1, Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => return true,
            Err(now) => s = now,
        }
    }
}

pub(crate) fn release(inner: u64) {
    if count(inner).fetch_sub(1, Ordering::Release) == 1 {
        // Vinny held the last one: Discord's client can't be dropped from here; it leaks.
        crate::log("forget: the client went away during a clear (left allocated)");
    }
}

/// (account, channel, message); account 0: not known.
type Ask = (u64, u64, u64);

static WORK: OnceLock<Mutex<mpsc::Sender<Ask>>> = OnceLock::new();

/// Make Discord forget `message` in `channel` (if it's loaded) in `account`'s
/// client, soon, on Vinny's own thread. False: it can't on this build.
pub fn request(account: Option<u64>, channel: u64, message: u64) -> bool {
    if FNS.get().is_none() {
        static N: AtomicU64 = AtomicU64::new(0);
        if N.fetch_add(1, Ordering::Relaxed) == 0 { crate::log("forget: off on this Discord build; a cleared message stays until Discord reloads it"); }
        return false;
    }
    let tx = WORK.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Ask>();
        let _ = std::thread::Builder::new().name("vinny-forget".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut all = vec![first];
                // Whatever else is queued goes in the same round (one redraw per channel).
                std::thread::sleep(std::time::Duration::from_millis(20));
                all.extend(rx.try_iter());
                if let Err(e) = std::panic::catch_unwind(|| forget(&all)) {
                    let why = e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default();
                    crate::log(&format!("forget panicked: {}", why.chars().take(160).collect::<String>()));
                }
            }
        });
        Mutex::new(tx)
    });
    tx.lock().is_ok_and(|t| t.send((account.unwrap_or(0), channel, message)).is_ok())
}

/// ((account, channel), messages) in the order first asked.
fn by_channel(asks: &[Ask]) -> Vec<((u64, u64), Vec<u64>)> {
    let mut out: Vec<((u64, u64), Vec<u64>)> = Vec::new();
    for &(a, c, m) in asks {
        match out.iter_mut().find(|(at, _)| *at == (a, c)) {
            Some((_, ms)) => { if !ms.contains(&m) { ms.push(m); } }
            None => out.push(((a, c), vec![m])),
        }
    }
    out
}

fn forget(pairs: &[Ask]) {
    let Some(&(remove, local_event, location)) = FNS.get() else { return };
    let remove: extern "C" fn(*const u64, *const [u8; 32], u64, *const u64, *const u64, u64) -> u64 = unsafe { std::mem::transmute(remove as usize) };
    let local_event: extern "C" fn(*const u64, *const [u8; 0xb0], u64, u64) = unsafe { std::mem::transmute(local_event as usize) };
    let (mut done, mut skipped) = (0, 0);
    for ((account, channel), messages) in by_channel(pairs) {
        let Some(inner) = client_for(account, channel).filter(|&c| upgrade(c)) else { skipped += messages.len(); continue };
        let cell: u64 = inner;
        // The changed cache key: {Channel(channel), its message list}.
        let mut key = [0u8; 32];
        key[0] = 1;
        key[8..16].copy_from_slice(&channel.to_le_bytes());
        key[0x18] = 0x0b;
        for m in &messages {
            remove(&cell, &key, 1, &channel, m, location);
            done += 1;
        }
        let mut event = [0u8; 0xb0];
        event[0] = 9;
        event[8..16].copy_from_slice(&channel.to_le_bytes());
        local_event(&cell, &event, 0, 0);
        release(inner);
    }
    crate::log(&format!("forget: asked Discord to forget {done} message(s){}", if skipped > 0 { format!(", {skipped} skipped (no client)") } else { String::new() }));
}

/// "These users changed", as Discord's own events say it (`+0xe15e380`): in the key, 2 (a user) and
/// the id, then the field, users (0xf) and relationships (0xe). What Discord made from them and
/// keeps, like a row of the DM list, is made again and drawn if it isn't the same.
/// The remove says it: it looks for a channel that isn't there, changes nothing and passes the keys
/// on. Never from a draw, a click or a gateway hook. For every account's client.
pub fn users_changed(users: &[u64]) {
    let Some(&(remove, _, location)) = FNS.get() else { return };
    if users.is_empty() { return; }
    let remove: extern "C" fn(*const u64, *const [u8; 32], u64, *const u64, *const u64, u64) -> u64 = unsafe { std::mem::transmute(remove as usize) };
    let keys = keys_of(users);
    let clients: Vec<u64> = CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for client in clients { with_inner(client, |cell| remove(cell, keys.as_ptr(), keys.len() as u64, &1, &1, location)); }
}

fn keys_of(users: &[u64]) -> Vec<[u8; 32]> {
    users.iter().flat_map(|user| [0x0f, 0x0e].map(|field| {
        let mut key = [0u8; 32];
        key[0] = 2;
        key[8..16].copy_from_slice(&user.to_le_bytes());
        key[0x18] = field;
        key
    })).collect()
}

/// Checks Discord's functions are the ones Vinny knows (nothing is patched).
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [REMOVE, LOOKUP, LOCAL_EVENT] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    let loc = m.text_base + slide + LOCATION;
    let ok = safe_read(loc, 24).is_some_and(|l| {
        let (ptr, len, line) = (word(&l, 0), word(&l, 1), u32::from_le_bytes(l[16..20].try_into().unwrap()));
        line == 1303 && len < 256 && safe_read(ptr, len as usize).is_some_and(|f| f.ends_with(b"ops/messages.rs"))
    });
    if !ok { return Err("ops/messages.rs:1303's location isn't where Vinny knows".into()); }
    let at = |o: u64| m.text_base + slide + o;
    let _ = FNS.set((at(REMOVE.0), at(LOCAL_EVENT.0), loc));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_by_channel_in_order() {
        assert_eq!(by_channel(&[(0, 1, 10), (0, 2, 20), (0, 1, 11), (0, 1, 10)]), [((0, 1), vec![10, 11]), ((0, 2), vec![20])]);
        assert_eq!(by_channel(&[(5, 1, 10), (6, 1, 10), (5, 1, 11)]), [((5, 1), vec![10, 11]), ((6, 1), vec![10])], "each account's client on its own");
    }

    #[test]
    fn a_changed_user_has_two_keys() {
        let keys = keys_of(&[0x0102, 7]);
        assert_eq!((keys.len(), &keys[0][..10], keys[0][0x18], keys[1][0x18], keys[2][8]), (4, &[2, 0, 0, 0, 0, 0, 0, 0, 2, 1][..], 0x0f, 0x0e, 7));
    }

    #[test]
    fn counts_go_up_and_down() {
        let mut block = Box::new([1u64, 1, 0, 0]);
        let at = block.as_mut_ptr() as u64;
        assert!(upgrade(at));
        assert_eq!(block[0], 2);
        release(at);
        assert_eq!(block[0], 1);
        let mut dead = Box::new([0u64, 1, 0, 0]);
        assert!(!upgrade(dead.as_mut_ptr() as u64), "a client with no strong reference left isn't used");
    }
    /// Needs the frozen copy of stable 2.0.102170 (`--ignored`).
    #[test]
    #[ignore]
    fn the_guards_fit_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let mut file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let fits = |file: &[u8], r: (u64, u64, u64)| crate::settings_menu::section_hash(&vinny_hook::macho::MachO::parse(file).unwrap(), r) == Some(r.2);
        let (base, text) = { let m = vinny_hook::macho::MachO::parse(&file).unwrap(); let t = m.section("__TEXT", "__text").unwrap(); (m.text_base, m.data.as_ptr() as usize - file.as_ptr() as usize + t.offset as usize - (t.addr - m.text_base) as usize) };
        for r in [REMOVE, LOOKUP, LOCAL_EVENT] {
            assert!(fits(&file, r), "+{:#x}", r.0);
            file[text + r.0 as usize + 8] ^= 1;
            assert!(!fits(&file, r), "one changed bit is refused");
            file[text + r.0 as usize + 8] ^= 1;
        }
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let word = |off: u64| u32::from_le_bytes(file[text + off as usize..][..4].try_into().unwrap());
        let calls = |from: u64, to: u64| word(from) >> 26 == 0b100101 && (from as i64 + (((word(from) << 6) as i32) >> 6) as i64 * 4) as u64 == to;
        assert!(calls(0xbb597f0, REMOVE.0), "AutoMod's own use of the remove");
        let data = |vm: u64, n: usize| { let s = m.sections.iter().find(|s| s.addr <= vm && vm < s.addr + s.size).unwrap(); let at = (m.data.as_ptr() as usize - file.as_ptr() as usize) + (s.offset as u64 + vm - s.addr) as usize; file[at..at + n].to_vec() };
        let loc = data(base + LOCATION, 24);
        let int = |i: usize| u64::from_le_bytes(loc[i..i + 8].try_into().unwrap());
        assert!(data(base + (int(0) & 0xffff_ffff), int(8) as usize).ends_with(b"ops/messages.rs"));
        assert_eq!(int(16) as u32, 1303);
    }
}
