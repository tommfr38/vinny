//! "Authorize with ReviewDB": opens Discord's own authorize dialog for ReviewDB
//! and hands back the location its answer carries (with `?code=`), as Vencord's
//! ReviewDB does with `OAuth2AuthorizeModal` and its `callback`.
//!
//! Stable 2.0.102170, research in `vault/Research/ReviewDB - Login.md`. Calls
//! only, no hooks: `+0x5222de0` is Discord's "in-app consent" service (its own
//! bug reporter signs in through a sibling of it). It opens the dialog over the
//! window's Workspace, signed in as that window's account, and gives the
//! location to a callback instead of opening the redirect in a browser. The
//! dialog shows the app, what it asks for and the account. The only thing that
//! grants anything is its Authorize button, pressed by the user: Discord skips
//! the button for `prompt=none` only, which this entry can't pass on.
//!
//! The location holds a one-time code: it is never logged (D15), and Discord's
//! copy is wiped before it is freed.

use std::mem::MaybeUninit;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

type Range = (u64, u64, u64);

/// ReviewDB's Discord application, and where Discord sends its answers.
const CLIENT: u64 = 915703782174752809;
const REDIRECT: &str = "https://manti.vendicated.dev/api/reviewdb/auth";

/// Opens the consent dialog: (a weak handle, borrowed; the request, borrowed; the callback's
/// box, taken; the App).
const OPEN_DIALOG: Range = (0x5222de0, 0x5222ea0, 0x8d58cb7aca8b5ead);
/// What the call relies on, from the handle's check to the answer.
const RELIED: [Range; 26] = [
    // The handle: is it a Workspace that is still there.
    (0x7238d4c, 0x7238d50, 0xe2bf95ff946cab65),
    (0x6fc3b24, 0x6fc3c10, 0x44c91daa3c713055),
    (0xab54cc8, 0xab54e98, 0x148a6c7b258e0f97),
    // Copies the request, makes the dialog, and answers when its view is released.
    (0x5110328, 0x511053c, 0x87e3ea9e532e6f56),
    (0xcfd3a20, 0xcfd3fcc, 0x8548719731e306b1),
    (0x5130148, 0x51304d8, 0x98f678c3f3ac355c),
    (0x5110718, 0x51108b8, 0x553c8a5fcc9a4a81),
    (0x4fcb318, 0x4fcb58c, 0xb282b4ca9dcddd06),
    (0x4f61978, 0x4f61a20, 0x76cc05c18d3a3070),
    (0x5051594, 0x50516e0, 0xec0534727d4d1cb6),
    (0x5ea3b90, 0x5ea3c14, 0xb29cfc22feb8867c),
    // The answer when the window is gone.
    (0x4f65ba0, 0x4f65c28, 0x53fcf2e486ed175d),
    (0x4f65828, 0x4f658b0, 0xf156c77195ec386c),
    (0x505afec, 0x505b024, 0xff42217965e4e8be),
    // The dialog's "done", and the page that calls it instead of opening a browser.
    (0x4836484, 0x4836574, 0x8feff0b8f7318428),
    (0x312db9c, 0x312dc38, 0xe741b46b4e5d9e78),
    (0x31d90e4, 0x31d9228, 0x1473923bcf2e3885),
    (0x326efc8, 0x326f414, 0xabbe6d7a5ddb5541),
    (0x3267640, 0x3267738, 0x8a7fa31edb9b04fc),
    (0x3029088, 0x3029a50, 0x8d245dba59121f77),
    (0x3028054, 0x30286c4, 0x60170893500969e7),
    // Authorizing: only from the button, or for `prompt=none`.
    (0x3028c1c, 0x3029088, 0xf79bf9c78e91b7c6),
    (0xe614398, 0xe6144c4, 0x28157ff6c0ca514d),
    (0x326e330, 0x326e3b4, 0x2e170d43c4a7d6f8),
    (0x3271a38, 0x3271ee8, 0x0537e6a215e41b35),
    (0x326e408, 0x326e958, 0xa6e0a08a3a22dfef),
];

/// The TypeId of Discord's Workspace, a window's root view.
const WORKSPACE: [u64; 2] = [0x4ae0e8f979a64bb4, 0xeaf9cb88df5d46f9];
/// The App's entity reference counts (an `Arc`), which every handle points to.
const REF_COUNTS: u64 = 0x68;
/// The capacity that means "none" in an `Option<String>`.
const NONE: u64 = u64::MAX;

const CANCELLED: &str = "You didn't authorize ReviewDB.";
const CANT_OPEN: &str = "Vinny couldn't open Discord's authorize window here.";
const NO_CODE: &str = "Discord's answer had no code for ReviewDB. Try again.";
const ALREADY: &str = "Discord's authorize window for ReviewDB is already open.";
const UNKNOWN_BUILD: &str = "Vinny can't sign in to ReviewDB in this version of Discord.";

type Then = Box<dyn FnOnce(Result<String, String>) + Send>;
type OpenDialog = unsafe extern "C-unwind" fn(*const [u64; 4], *const Request, u64, *const Callback, u64);

/// The address of [`OPEN_DIALOG`], 0 until it is known to be right.
static DIALOG: AtomicU64 = AtomicU64::new(0);
/// Who waits for the open dialog's answer.
static WAITING: Mutex<Option<Then>> = Mutex::new(None);

/// What Discord's dialog is opened with (0x110 bytes).
#[repr(C)]
struct Request {
    permissions: [u64; 2],
    scopes: [u64; 3],
    integration: [u64; 3],
    redirect: [u64; 3],
    response_type: [u64; 3],
    state: [u64; 3],
    challenge: [u64; 3],
    challenge_method: [u64; 3],
    others: [[u64; 3]; 3],
    client: u64,
    flags: u64,
}

/// A `Box<dyn FnOnce(Option<String>, &mut App)>`'s vtable. Its closure has no size, so Discord
/// frees nothing.
#[repr(C)]
struct Callback {
    drop: unsafe extern "C" fn(u64),
    size: u64,
    align: u64,
    call: unsafe extern "C" fn(u64, *const [u64; 3], u64),
}
static CALLBACK: Callback = Callback { drop: dropped, size: 0, align: 8, call: answered };

/// Discord's `String` over text it only reads.
fn text(s: &'static str) -> [u64; 3] { [s.len() as u64, s.as_ptr() as u64, s.len() as u64] }

/// The request; `scopes` is read by Discord while it opens the dialog.
fn request(scopes: &[[u64; 3]]) -> Request {
    let none = [NONE, 0, 0];
    Request {
        permissions: [0, 0],
        scopes: [scopes.len() as u64, scopes.as_ptr() as u64, scopes.len() as u64],
        integration: none,
        redirect: text(REDIRECT),
        response_type: text("code"),
        state: none,
        challenge: none,
        challenge_method: none,
        others: [none; 3],
        client: CLIENT,
        flags: 0,
    }
}

/// Whether [`authorize`] can open Discord's dialog in this build.
pub fn ready() -> bool { DIALOG.load(Ordering::Relaxed) != 0 }

/// Opens Discord's authorize dialog for ReviewDB in `window`. `then` runs once, later, on the
/// main thread and outside any update: the location with `?code=`, or words to show.
/// Call on Discord's UI thread with its App, from a click (not while drawing).
pub fn authorize(window: u64, app: u64, then: impl FnOnce(Result<String, String>) + Send + 'static) {
    let then: Then = Box::new(then);
    let dialog = DIALOG.load(Ordering::Relaxed);
    if dialog == 0 { return tell(then, Err(UNKNOWN_BUILD.into())); }
    let Some(workspace) = workspace(window, app) else {
        crate::log("ReviewDB: this window's main view isn't what Vinny knows; no authorize dialog");
        return tell(then, Err(CANT_OPEN.into()));
    };
    if let Err(then) = wait(&WAITING, then) { return tell(then, Err(ALREADY.into())); }
    crate::log("ReviewDB: opening Discord's authorize dialog");
    let scopes = [text("identify")];
    let request = request(&scopes);
    let dialog: OpenDialog = unsafe { std::mem::transmute(dialog as usize) };
    // The box's data is any aligned address: the closure has no size.
    unsafe { dialog(&workspace, &request, CALLBACK.align, &CALLBACK, app) };
}

/// A weak handle to `window`'s Workspace, borrowed from the App's own reference counts.
fn workspace(window: u64, app: u64) -> Option<[u64; 4]> {
    #[repr(C)]
    struct TypeId([u64; 4]); // Discord writes the first two; this many are returned through x8.
    let id = crate::question::root_of(window, app)?;
    // None while it is gone or taken out for an update, where gpui would panic.
    let (data, vtable) = unsafe { crate::question::entity(app, id) }?;
    let word = |at: u64| Some(u64::from_le_bytes(vinny_hook::inline::safe_read(at, 8)?.try_into().ok()?));
    let type_id: extern "C-unwind" fn(u64) -> MaybeUninit<TypeId> = unsafe { std::mem::transmute(word(vtable + 0x18).filter(|&f| f != 0)? as usize) };
    let is = type_id(data);
    let is: [u64; 2] = unsafe { is.as_ptr().cast::<[u64; 2]>().read() };
    let counts = word(app + REF_COUNTS).filter(|&c| c != 0)?;
    (is == WORKSPACE).then_some([id, counts, WORKSPACE[0], WORKSPACE[1]])
}

/// Makes `then` the one waiting, or gives it back when a dialog is open.
fn wait(waiting: &Mutex<Option<Then>>, then: Then) -> Result<(), Then> {
    let mut waiting = waiting.lock().unwrap_or_else(|e| e.into_inner());
    if waiting.is_some() { return Err(then); }
    *waiting = Some(then);
    Ok(())
}

/// Discord's dialog closed, with a location or without.
unsafe extern "C" fn answered(_: u64, location: *const [u64; 3], _app: u64) {
    let _ = catch_unwind(AssertUnwindSafe(|| finish(answer(unsafe { take(*location) }))));
}

/// Discord let the callback go without calling it.
unsafe extern "C" fn dropped(_: u64) {
    let _ = catch_unwind(|| finish(Err(CANCELLED.into())));
}

fn finish(answer: Result<String, String>) {
    let then = WAITING.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(then) = then else { return };
    crate::log(if answer.is_ok() { "ReviewDB: Discord's authorize dialog gave a code" } else { "ReviewDB: Discord's authorize dialog closed without a code" });
    tell(then, answer);
}

/// Discord answers while it takes views apart, so `then` waits for the main queue.
fn tell(then: Then, answer: Result<String, String>) { crate::send_wait::on_main(Box::new(move || then(answer))); }

/// An `Option<String>` Discord gave away, copied; its own is wiped and freed.
unsafe fn take([capacity, start, len]: [u64; 3]) -> Option<String> {
    if capacity == NONE { return None; }
    if capacity == 0 || start == 0 || len > capacity { return Some(String::new()); }
    let copy = unsafe { std::slice::from_raw_parts(start as *const u8, len as usize) }.to_vec();
    for i in 0..len { unsafe { std::ptr::write_volatile((start + i) as *mut u8, 0) }; }
    unsafe { crate::gateway::free_block(start) };
    Some(String::from_utf8(copy).unwrap_or_default())
}

/// The location if it is ReviewDB's with a code. Cancel comes as none or as `error=access_denied`.
fn answer(location: Option<String>) -> Result<String, String> {
    let Some(location) = location else { return Err(CANCELLED.into()) };
    let Some(query) = location.strip_prefix(REDIRECT).and_then(|q| q.strip_prefix('?')) else { return Err(NO_CODE.into()) };
    let query = query.split('#').next().unwrap_or_default();
    let value = |name: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == name).map(|p| p.1);
    match (value("error"), value("code")) {
        (Some("access_denied"), _) => Err(CANCELLED.into()),
        (None, Some(code)) if !code.is_empty() => Ok(location),
        _ => Err(NO_CODE.into()),
    }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = RELIED.iter().chain([&OPEN_DIALOG]).find(|r| crate::settings_menu::section_hash(m, **r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    DIALOG.store(m.text_base + slide + OPEN_DIALOG.0, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn only_reviewdbs_location_with_a_code_is_an_answer() {
        let good = format!("{REDIRECT}?code=abc&state=x");
        assert_eq!(answer(Some(good.clone())), Ok(good));
        assert_eq!(answer(None), Err(CANCELLED.into()));
        assert_eq!(answer(Some(format!("{REDIRECT}?error=access_denied&error_description=no"))), Err(CANCELLED.into()));
        for bad in [String::new(), REDIRECT.into(), format!("{REDIRECT}?code="), format!("{REDIRECT}?error=x&code=a"), format!("{REDIRECT}web?code=a"), "https://example.com/?code=a".into()] {
            let said = answer(Some(bad)).unwrap_err();
            assert_eq!(said, NO_CODE, "and nothing of the location");
        }
    }

    #[test]
    fn a_second_dialog_waits_for_nothing() {
        let waiting = Mutex::new(None);
        assert!(wait(&waiting, Box::new(|_| ())).is_ok());
        assert!(wait(&waiting, Box::new(|_| ())).is_err());
        waiting.lock().unwrap().take();
        assert!(wait(&waiting, Box::new(|_| ())).is_ok(), "again once it is answered");
    }

    #[test]
    fn discords_string_is_taken_whole() {
        let at = crate::gateway::malloc_copy(b"a location").unwrap();
        assert_eq!(unsafe { take([10, at, 10]) }.as_deref(), Some("a location"));
        assert_eq!(unsafe { take([NONE, 0, 0]) }, None);
        assert_eq!(unsafe { take([0, 1, 0]) }.as_deref(), Some(""));
    }

    #[test]
    fn the_request_is_laid_out_as_discord_reads_it() {
        assert_eq!(size_of::<Request>(), 0x110);
        assert_eq!([offset_of!(Request, scopes), offset_of!(Request, integration), offset_of!(Request, redirect), offset_of!(Request, response_type)], [0x10, 0x28, 0x40, 0x58]);
        assert_eq!([offset_of!(Request, state), offset_of!(Request, challenge), offset_of!(Request, challenge_method), offset_of!(Request, others), offset_of!(Request, client), offset_of!(Request, flags)], [0x70, 0x88, 0xa0, 0xb8, 0x100, 0x108]);
        assert_eq!(offset_of!(Callback, call), 0x18);
        let scopes = [text("identify")];
        let r = request(&scopes);
        assert_eq!((r.client, r.scopes[2], r.redirect[2]), (CLIENT, 1, REDIRECT.len() as u64));
        assert!([r.integration, r.state, r.challenge, r.challenge_method].iter().chain(&r.others).all(|o| o[0] == NONE));
    }

    /// Needs the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn the_dialogs_code_is_the_frozen_builds() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).expect("the frozen build");
        for r in RELIED.iter().chain([&OPEN_DIALOG]) {
            assert_eq!(crate::settings_menu::section_hash(&m, *r), Some(r.2), "+{:#x}", r.0);
        }
    }
}
