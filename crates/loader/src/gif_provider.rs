//! GifProviderSwitcher: Discord's GIF requests are answered by Tenor or Giphy
//! (Vencord's GifProviderSwitcher). What is asked of them, and how their answers become
//! Discord's JSON, is in `vinny::plugins::gif_provider_switcher`.
//!
//! Research: `vault/Research/GIF Plugins - Provider.md`.
//!
//! Stable 2.0.102170 [V]: each GIF route is a function that gives back a boxed future (data in
//! x0, vtable in x1). Polled, it writes 0x78 bytes: -2 while waiting, -1 and the value, or an
//! error. While a provider is chosen the route gives back Vinny's own future instead. A thread
//! asks the provider, and the poll hands the JSON to the same decoder Discord uses on its
//! server's answer. With the plugin off, or on Klipy, Discord's own future is given back.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};
use std::time::Duration;

use vinny::plugins::gif_provider_switcher::{answer, Ask, Provider};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// (client, words, their length, locale, its length, format, its length, has a limit, limit). Replaced.
const SEARCH: Range = (0xcfa40f0, 0xcfa437c, 0xbcb3d47fb18bb507);
/// (client, id, its length, words, their length): tells the server which GIF was picked. Replaced.
const SELECTED: Range = (0xcfa437c, 0xcfa43b4, 0x0fb851b8a9b16a28);
/// (client, words, their length, locale, its length, limit). Replaced.
const SUGGEST: Range = (0xcfa43b4, 0xcfa45b8, 0x9b17fb00aec3d1d0);
/// (client, locale, its length, format, its length). Replaced.
const CATEGORIES: Range = (0xcfa45b8, 0xcfa4794, 0x62a0f29d7da92063);
/// (client, locale, its length, format, its length, has a limit, limit). Replaced.
const TRENDING: Range = (0xcfa4794, 0xcfa49f4, 0x4ec38ac7d4bb6f94);
/// Called: (JSON, its length) to a list of GIFs, a list of words, the front page. They write the
/// value, or -1 and an error.
const READ_GIFS: Range = (0xcea888c, 0xcea88ec, 0x9a3b002c5d80b9b2);
const READ_WORDS: Range = (0xc8634e8, 0xc863548, 0x6fd1df3a6369f4d1);
const READ_FRONT: Range = (0xcead004, 0xcead064, 0x2383cc063e78dced);
/// Called: () to the error Discord itself gives when a server's answer can't be read.
const NO_VALUE: Range = (0xee1d478, 0xee1d4f0, 0x5e1ef75b7fab04f7);
/// Relied on: the futures' own polls, for the shape of what they write.
const POLLS: [Range; 4] = [(0xd00b878, 0xd00b968, 0x0699f778332bda95), (0xd008a88, 0xd008b78, 0x2c76d08d5c4c3438), (0xd017cbc, 0xd017dc0, 0xb232f47f57125ee8), (0xcf3ad4c, 0xcf3b260, 0x30808fc40fa5a071)];
const HOOKED: [Range; 5] = [SEARCH, SELECTED, SUGGEST, CATEGORIES, TRENDING];
const CALLED: [Range; 4] = [READ_GIFS, READ_WORDS, READ_FRONT, NO_VALUE];

const PENDING: u64 = -2i64 as u64;
const DONE: u64 = -1i64 as u64;
/// The most a provider's answer may weigh.
const LARGEST: u64 = 8_000_000;

/// 0: the plugin is off. 1: Tenor. 2: Giphy. 3: Klipy, Discord's own.
static PROVIDER: AtomicU8 = AtomicU8::new(0);
static ORIGINAL: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static BASE: AtomicU64 = AtomicU64::new(0);

/// The provider in the plugin's tweak; `Some(None)` for Klipy.
pub fn settings(id: &str) -> Option<Option<Provider>> {
    let name = id.strip_prefix("gif-provider-")?;
    (name == "klipy" || Provider::named(name).is_some()).then(|| Provider::named(name))
}

/// Any thread. `None`: the plugin is off. `Some(None)`: Klipy.
pub fn set(provider: Option<Option<Provider>>) {
    PROVIDER.store(match provider { None => 0, Some(Some(Provider::Tenor)) => 1, Some(Some(Provider::Giphy)) => 2, Some(None) => 3 }, Ordering::Relaxed);
}

pub(crate) fn on() -> bool { PROVIDER.load(Ordering::Relaxed) != 0 }
pub(crate) fn chosen() -> Option<Provider> { match PROVIDER.load(Ordering::Relaxed) { 1 => Some(Provider::Tenor), 2 => Some(Provider::Giphy), _ => None } }

/// What `gif_picker` adds to the format in the front page's cache key: Discord then keeps one
/// front page per provider, as Vencord's `useTrendingKey` does.
pub(crate) fn mark(provider: Provider) -> &'static str { match provider { Provider::Tenor => "+tenor", Provider::Giphy => "+giphy" } }

/// The provider a format is marked with, and the length without the mark.
unsafe fn marked(at: *const u8, len: usize) -> (Option<Provider>, usize) {
    let Some(format) = (unsafe { words(at, len) }) else { return (None, len) };
    [Provider::Tenor, Provider::Giphy].into_iter().find_map(|p| Some((Some(p), format.strip_suffix(mark(p))?.len()))).unwrap_or((None, len))
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Boxed { data: u64, vtable: u64 }

/// What a poll writes.
#[repr(C)]
struct Output([u64; 15]);

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    #[cfg(test)]
    fn free(at: *mut c_void);
}

type Read = unsafe extern "C-unwind" fn(*const u8, usize) -> Output;

#[repr(C)]
struct Vtable { drop: unsafe extern "C-unwind" fn(*mut c_void), size: usize, align: usize, poll: unsafe extern "C-unwind" fn(*mut c_void, *mut Context<'_>) -> Output }

enum State { Waiting(Option<Waker>), Here(Option<String>), Taken }

struct Shared(Mutex<State>);

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
    fn finish(&self, json: Option<String>) {
        let was = std::mem::replace(&mut *self.lock(), State::Here(json));
        if let State::Waiting(Some(waker)) = was { waker.wake(); }
    }
}

/// `read`: the offset of the decoder, or 0 for a request whose answer nobody reads.
struct Future { shared: Arc<Shared>, read: u64 }

static VTABLE: Vtable = Vtable { drop: drop_future, size: size_of::<Future>(), align: align_of::<Future>(), poll };

unsafe extern "C-unwind" fn drop_future(at: *mut c_void) { unsafe { std::ptr::drop_in_place(at as *mut Future) } }

/// Discord polls it on one of its own threads.
unsafe extern "C-unwind" fn poll(at: *mut c_void, context: *mut Context<'_>) -> Output {
    let (future, mut out) = (unsafe { &*(at as *const Future) }, Output([0; 15]));
    let mut state = future.shared.lock();
    match std::mem::replace(&mut *state, State::Taken) {
        State::Waiting(_) => {
            *state = State::Waiting(Some(unsafe { (*context).waker() }.clone()));
            out.0[0] = PENDING;
        }
        State::Here(_) if future.read == 0 => out.0[0] = DONE,
        State::Here(json) => {
            drop(state);
            let base = BASE.load(Ordering::Relaxed);
            let value = json.map(|json| unsafe { std::mem::transmute::<usize, Read>((base + future.read) as usize)(json.as_ptr(), json.len()) });
            match value {
                Some(value) if value.0[0] != DONE => {
                    out.0[0] = DONE;
                    out.0[1..].copy_from_slice(&value.0[..14]);
                }
                // An answer Discord can't read: its own error for that. The decoder's is a small
                // box, left where it is.
                _ => out = unsafe { std::mem::transmute::<usize, unsafe extern "C-unwind" fn() -> Output>((base + NO_VALUE.0) as usize)() },
            }
        }
        // Never polled again after an answer; an error is the safe thing to say.
        State::Taken => out = unsafe { std::mem::transmute::<usize, unsafe extern "C-unwind" fn() -> Output>((BASE.load(Ordering::Relaxed) + NO_VALUE.0) as usize)() },
    }
    out
}

fn boxed(future: Future) -> Option<Boxed> {
    // Discord frees it with the system's `free`.
    let at = unsafe { malloc(size_of::<Future>()) } as *mut Future;
    if at.is_null() { return None; }
    unsafe { at.write(future) };
    Some(Boxed { data: at as u64, vtable: &VTABLE as *const Vtable as u64 })
}

fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::AgentBuilder::new().https_only(true).timeout(Duration::from_secs(15)).build())
}

/// Never logged: the address holds what was searched (D15).
fn fetch(address: &str) -> Option<serde_json::Value> {
    let answer = agent().get(address).call().ok()?;
    serde_json::from_reader(std::io::Read::take(answer.into_reader(), LARGEST)).ok()
}

/// The future for `ask`, or nothing if Discord should do it itself.
fn ours(ask: Option<Ask>, locale: String, webp: bool, read: u64) -> Option<Boxed> { ours_from(chosen()?, ask, locale, webp, read) }

fn ours_from(provider: Provider, ask: Option<Ask>, locale: String, webp: bool, read: u64) -> Option<Boxed> {
    let ask = ask?;
    let shared = Arc::new(Shared(Mutex::new(if read == 0 { State::Here(None) } else { State::Waiting(None) })));
    let theirs = shared.clone();
    std::thread::Builder::new().name("vinny-gifs".into()).spawn(move || {
        let got = std::panic::catch_unwind(|| answer(provider, &ask, &locale, webp, &mut fetch)).ok().flatten();
        if read == 0 { return; }
        if got.is_none() { crate::log("GifProviderSwitcher: the provider didn't answer a request"); }
        theirs.finish(got.map(|v| v.to_string()));
    }).ok()?;
    boxed(Future { shared, read })
}

unsafe fn words(at: *const u8, len: usize) -> Option<String> {
    if len == 0 { return Some(String::new()); }
    if at.is_null() || len > 10_000 { return None; }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(at, len) }).ok().map(Into::into)
}

unsafe fn is_webp(at: *const u8, len: usize) -> bool { unsafe { words(at, len) }.is_some_and(|f| f == "tinywebp") }

macro_rules! original { ($n:expr, $t:ty) => { std::mem::transmute::<usize, $t>(ORIGINAL[$n].load(Ordering::Relaxed) as usize) } }

type P = *const u8;
type SearchFn = unsafe extern "C-unwind" fn(u64, P, usize, P, usize, P, usize, u64, u64) -> Boxed;
type SelectedFn = unsafe extern "C-unwind" fn(u64, P, usize, P, usize) -> Boxed;
type SuggestFn = unsafe extern "C-unwind" fn(u64, P, usize, P, usize, u64) -> Boxed;
type CategoriesFn = unsafe extern "C-unwind" fn(u64, P, usize, P, usize) -> Boxed;
type TrendingFn = unsafe extern "C-unwind" fn(u64, P, usize, P, usize, u64, u64) -> Boxed;

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn search(client: u64, q: P, ql: usize, l: P, ll: usize, f: P, fl: usize, limited: u64, limit: u64) -> Boxed {
    let own = chosen().and_then(|_| unsafe { ours(words(q, ql).map(Ask::Search), words(l, ll)?, is_webp(f, fl), READ_GIFS.0) });
    own.unwrap_or_else(|| unsafe { original!(0, SearchFn)(client, q, ql, l, ll, f, fl, limited, limit) })
}
unsafe extern "C-unwind" fn selected(client: u64, id: P, idl: usize, q: P, ql: usize) -> Boxed {
    let own = chosen().and_then(|_| unsafe { ours(Some(Ask::Selected { id: words(id, idl)?, query: words(q, ql)? }), "en-US".into(), false, 0) });
    own.unwrap_or_else(|| unsafe { original!(1, SelectedFn)(client, id, idl, q, ql) })
}
unsafe extern "C-unwind" fn suggest(client: u64, q: P, ql: usize, l: P, ll: usize, limit: u64) -> Boxed {
    let own = chosen().and_then(|_| unsafe { ours(words(q, ql).map(Ask::Suggest), words(l, ll)?, false, READ_WORDS.0) });
    own.unwrap_or_else(|| unsafe { original!(2, SuggestFn)(client, q, ql, l, ll, limit) })
}
unsafe extern "C-unwind" fn categories(client: u64, l: P, ll: usize, f: P, fl: usize) -> Boxed {
    // Without a mark it is Klipy's page, unless the picker's hooks aren't in.
    let (provider, fl) = unsafe { marked(f, fl) };
    let own = provider.or_else(|| chosen().filter(|_| !crate::gif_picker::installed())).and_then(|p| unsafe { ours_from(p, Some(Ask::Categories), words(l, ll)?, is_webp(f, fl), READ_FRONT.0) });
    own.unwrap_or_else(|| unsafe { original!(3, CategoriesFn)(client, l, ll, f, fl) })
}
unsafe extern "C-unwind" fn trending(client: u64, l: P, ll: usize, f: P, fl: usize, limited: u64, limit: u64) -> Boxed {
    let (provider, fl) = unsafe { marked(f, fl) };
    let own = provider.or_else(chosen).and_then(|p| unsafe { ours_from(p, Some(Ask::Trending), words(l, ll)?, is_webp(f, fl), READ_GIFS.0) });
    own.unwrap_or_else(|| unsafe { original!(4, TrendingFn)(client, l, ll, f, fl, limited, limit) })
}

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in HOOKED.iter().chain(&CALLED).chain(&POLLS) {
        if crate::settings_menu::section_hash(m, *range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let hooks = [search as *const (), selected as *const (), suggest as *const (), categories as *const (), trending as *const ()];
    for (n, (range, to)) in HOOKED.iter().zip(hooks).enumerate() {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, to as usize)? };
        ORIGINAL[n].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_future_waits_wakes_and_is_freed() {
        struct Woken(AtomicU8);
        impl std::task::Wake for Woken { fn wake(self: Arc<Self>) { self.0.fetch_add(1, Ordering::Relaxed); } }
        let woken = Arc::new(Woken(AtomicU8::new(0)));
        let waker = Waker::from(woken.clone());
        let mut context = Context::from_waker(&waker);
        let shared = Arc::new(Shared(Mutex::new(State::Waiting(None))));
        let made = boxed(Future { shared: shared.clone(), read: 0 }).unwrap();
        let vtable = unsafe { &*(made.vtable as *const Vtable) };
        let at = made.data as *mut c_void;
        assert_eq!(unsafe { (vtable.poll)(at, &mut context) }.0[0], PENDING);
        shared.finish(None);
        assert_eq!(woken.0.load(Ordering::Relaxed), 1);
        assert_eq!(unsafe { (vtable.poll)(at, &mut context) }.0[0], DONE);
        unsafe { (vtable.drop)(at); free(at) };
        assert_eq!(Arc::strong_count(&shared), 1);
        drop(waker);
        assert_eq!(Arc::strong_count(&woken), 1, "no waker kept");
    }

    #[test]
    fn the_tweak_names_a_provider() {
        assert_eq!(settings("gif-provider-tenor"), Some(Some(Provider::Tenor)));
        assert_eq!(settings("gif-provider-klipy"), Some(None));
        let of = |f: &str| unsafe { marked(f.as_ptr(), f.len()) };
        assert_eq!((of("tinywebp"), of("tinywebp+tenor"), of("mp4+giphy")), ((None, 8), (Some(Provider::Tenor), 8), (Some(Provider::Giphy), 3)));
        assert_eq!((settings("gif-provider-x"), settings("gif-paste")), (None, None));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKED.iter().chain(&CALLED).chain(&POLLS) { assert_eq!(crate::settings_menu::section_hash(&m, *range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKED { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
