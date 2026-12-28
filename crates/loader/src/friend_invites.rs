//! A bodyless request through Discord's own http client, for plugins' commands (FriendInvites).
//! Discord signs it; Vinny never sees the token, and logs neither the path nor the reply.
//!
//! Stable 2.0.102170 (`vault/Research/Command Plugins.md`). [`SEND`] boxes a request struct into
//! a future whose output is Discord's response; its body is a `bytes::Bytes` at +0x30.
//!
//! The future needs Discord's tokio runtime: without one it panics, and that ends Discord. A probe
//! on [`REQUEST`], which runs inside the runtime, keeps a handle to it; the future is polled and
//! dropped on the main queue with that handle entered.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Wake, Waker};

use vinny::core::HttpMethod;
use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);
pub(crate) const SEND: Range = (0xce6b910, 0xce6b990, 0x7ede54cdc1a47217);
const POLL: Range = (0xcf74bd4, 0xcf74fec, 0xcecbae546b506205);
pub(crate) const DROP_RESPONSE: Range = (0xce9f560, 0xce9f5e0, 0xb74a86d08f365d80);
pub(crate) const DROP_OPTIONS: Range = (0xce9e908, 0xce9ecfc, 0x68c097dc9a415a42);
/// The poll every request goes through (`http/src/response_cache.rs`); it spawns, so it runs
/// inside the runtime. Probed.
const REQUEST: Range = (0xcf1a32c, 0xcf1bca0, 0x219c3c573863c04a);
/// tokio 1.54: `(x8 out) -> [flavor, Arc]` of the current runtime (flavor 2: none),
/// `Handle::enter(x8 guard, &handle)` and the guard's drop.
const CURRENT: Range = (0xdc8db60, 0xdc8dc48, 0xa5b90a7bd47c2428);
const ENTER: Range = (0xdc8f144, 0xdc8f190, 0xb64005c48add0321);
const LEAVE: Range = (0xdc97e90, 0xdc97ea4, 0x10c061fd9a48b6e8);
/// Relied on by `ENTER` and `LEAVE`: what sets the thread's runtime and what puts it back.
const SET: Range = (0xdc975e4, 0xdc97688, 0xf02fb7689eea62e7);
const RESET: Range = (0xdc7ab5c, 0xdc7ac94, 0x539d999cd6f4571e);
const MULTI_THREAD: u64 = 1;
/// In a request: 0 before its first poll.
const POLLED: u64 = 0x448;
pub(crate) const GUARDS: [Range; 10] = [SEND, POLL, DROP_RESPONSE, DROP_OPTIONS, REQUEST, CURRENT, ENTER, LEAVE, SET, RESET];
/// In the client: the part that makes requests.
pub(crate) const CLIENT_HTTP: u64 = 0x7d0;
pub(crate) const PENDING: u64 = -2i64 as u64;
pub(crate) const DONE: u64 = -1i64 as u64;

static BASE: AtomicU64 = AtomicU64::new(0);
/// `[flavor, Arc]` of Discord's runtime; the clone is never dropped.
static RUNTIME: OnceLock<[u64; 2]> = OnceLock::new();

/// A poll of [`REQUEST`] is about to run.
extern "C" fn requesting(_: u64, regs: *const [u64; 9]) {
    // SAFETY: the probe hands over the nine registers; the request is the function's own.
    let request = unsafe { (*regs)[0] };
    if safe_read(request + POLLED, 1).is_some_and(|b| b[0] == 0) { crate::new_guild_settings::requesting(request); }
    if RUNTIME.get().is_some() { return; }
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: `CURRENT` by its hash; it writes the two words through x8.
    let found = unsafe { std::mem::transmute::<usize, unsafe extern "C-unwind" fn() -> [u64; 3]>((base + CURRENT.0) as usize)() };
    if found[0] == MULTI_THREAD { let _ = RUNTIME.set([found[0], found[1]]); }
}

/// Runs `work` with Discord's runtime entered on this thread.
///
/// # Safety
/// `runtime` came from [`RUNTIME`].
unsafe fn entered<R>(base: u64, runtime: &[u64; 2], work: impl FnOnce() -> R) -> R {
    // SAFETY: `ENTER` and `LEAVE` by their hashes; the guard is left on the thread that made it.
    unsafe {
        let enter: unsafe extern "C-unwind" fn(*const [u64; 2]) -> [u64; 3] = std::mem::transmute((base + ENTER.0) as usize);
        let leave: unsafe extern "C-unwind" fn(*mut [u64; 3]) = std::mem::transmute((base + LEAVE.0) as usize);
        let mut guard = enter(runtime);
        let done = work();
        leave(&mut guard);
        done
    }
}

/// The same for other modules' futures. None: no request can be made (yet).
pub(crate) fn in_runtime<R>(work: impl FnOnce() -> R) -> Option<R> {
    let runtime = RUNTIME.get()?;
    // SAFETY: `BASE` is set before anything fills `RUNTIME`.
    Some(unsafe { entered(BASE.load(Ordering::Acquire), runtime, work) })
}

pub(crate) fn found() -> bool { BASE.load(Ordering::Acquire) != 0 }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = GUARDS.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    vinny_hook::points::hookable(m, m.text_base + REQUEST.0)?;
    BASE.store(m.text_base + slide, Ordering::Release);
    // SAFETY: the hash says this is the function probed.
    std::mem::forget(unsafe { vinny_hook::inline::probe((m.text_base + slide + REQUEST.0) as usize, 0, requesting)? });
    Ok(())
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Boxed { pub(crate) data: *mut c_void, pub(crate) vtable: *const Vtable }
#[repr(C)]
pub(crate) struct Vtable { pub(crate) drop: Option<unsafe extern "C-unwind" fn(*mut c_void)>, pub(crate) size: usize, align: usize, pub(crate) poll: unsafe extern "C-unwind" fn(*mut c_void, *mut Context<'_>) -> [u64; 15] }

/// Discord's `http::Method` in the request (read off its match at +0xcf1aba0).
fn method(m: HttpMethod) -> u8 {
    match m { HttpMethod::Get => 1, HttpMethod::Post => 2, HttpMethod::Put => 3, HttpMethod::Delete => 4, HttpMethod::Patch => 8 }
}

/// The options Discord's routes build when they set none, as `/checkpoint` does (+0xcf1d204).
pub(crate) fn options() -> Box<[u64; 88]> {
    let mut o = Box::new([0u64; 88]);
    let word = |o: &mut [u64; 88], at: usize, v: u64| o[at / 8] = v;
    word(&mut o, 0, 2);
    word(&mut o, 0xd8, 8); // an empty Vec: capacity 0, pointer 8
    word(&mut o, 0xf0, 8);
    for at in [0xb0, 0x100, 0x148, 0x160, 0x178, 0x1b0, 0x1e0, 0x1f8, 0x210] { word(&mut o, at, DONE); }
    for at in [0x230, 0x240, 0x250] { word(&mut o, at, 0xffff_ffff); }
    o
}

/// The request struct [`SEND`] boxes. `path` and `options` must outlive the future.
pub(crate) fn request(m: HttpMethod, path: &str, http: u64, options: &[u64; 88]) -> [u64; 11] {
    let tag = u64::from(method(m)) * 0x0101_0101_0101_0101;
    [0, 0, path.as_ptr() as u64, path.len() as u64, 0, http, options.as_ptr() as u64, tag, 0, 0, 0]
}

type Then = Box<dyn FnOnce(Option<String>) + Send>;
struct Running { future: Boxed, options: Box<[u64; 88]>, client: u64, then: Then }
// Only touched on the main queue.
unsafe impl Send for Running {}
struct Job(Mutex<Option<Running>>);

impl Wake for Job {
    fn wake(self: Arc<Self>) { crate::send_wait::on_main(Box::new(move || poll(self))); }
}

fn poll(job: Arc<Job>) {
    let Ok(mut slot) = job.0.lock() else { return };
    let (base, Some(runtime)) = (BASE.load(Ordering::Acquire), RUNTIME.get()) else { return };
    let Some(running) = slot.as_ref() else { return };
    let waker = Waker::from(job.clone());
    // SAFETY: the future is the one `SEND` made, polled as its vtable says, never after it ended.
    let mut out = unsafe { entered(base, runtime, || ((*running.future.vtable).poll)(running.future.data, &mut Context::from_waker(&waker))) };
    if out[0] == PENDING { return; }
    let Some(mut done) = slot.take() else { return };
    drop(slot);
    // shortcut: an error value (refused, offline) is left allocated: its drop isn't proven.
    let body = (out[0] == DONE).then(|| {
        let (at, len) = (out[8], out[9] as usize);
        (len < 1 << 22).then(|| safe_read(at, len)).flatten().and_then(|b| String::from_utf8(b).ok())
    }).flatten();
    // SAFETY: the future has ended. The response, the future and the options it borrowed are
    // dropped once each, inside the runtime as the future ran.
    unsafe {
        entered(base, runtime, || {
            if out[0] == DONE { std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u64)>((base + DROP_RESPONSE.0) as usize)(out[1..].as_mut_ptr()); }
            let v = &*done.future.vtable;
            if let Some(drop) = v.drop { drop(done.future.data); }
            if v.size > 0 { crate::commands::free(done.future.data); }
            std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u64)>((base + DROP_OPTIONS.0) as usize)(done.options.as_mut_ptr());
        });
    }
    crate::forget::release(done.client);
    (done.then)(body);
}

/// Makes the request on `inner` (a signed-in client's `ArcInner`) and hands `then` the reply's
/// body, or None if Discord refused or the request failed.
///
/// # Safety
/// On Discord's main queue, with `inner` a live client.
pub unsafe fn send(inner: u64, m: HttpMethod, path: &'static str, then: Then) -> Result<(), &'static str> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 { return Err("requests aren't known on this Discord"); }
    if RUNTIME.get().is_none() { return Err("Discord has made no request yet"); }
    if !crate::forget::upgrade(inner) { return Err("the account's client is gone"); }
    let options = options();
    let asked = request(m, path, inner + CLIENT_HTTP, &options);
    // SAFETY: `SEND` by its hash: moves the struct into a box and returns it with its vtable.
    let future = unsafe { std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const [u64; 11]) -> Boxed>((base + SEND.0) as usize)(&asked) };
    poll(Arc::new(Job(Mutex::new(Some(Running { future, options, client: inner, then })))));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_laid_out_as_the_route_does() {
        let o = options();
        assert_eq!((o[0], o[0xd8 / 8], o[0x230 / 8]), (2, 8, 0xffff_ffff));
        let r = request(HttpMethod::Delete, "/x", 0x1000, &o);
        assert_eq!((r[3], r[5], r[7] & 0xff, r[10]), (2, 0x1000, 4, 0));
        assert_eq!((method(HttpMethod::Get), method(HttpMethod::Post)), (1, 2));
    }

    #[test]
    #[ignore = "needs the frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let file = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
    }
}
