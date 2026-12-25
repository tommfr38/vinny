//! AnonymiseFileNames: files get another name when they are sent, and a file waiting above the
//! chat box has a button that says whether it will.
//!
//! Research: `vault/Research/Message Plugins - Files and GIFs.md`.
//!
//! Stable 2.0.102170 [V]. A waiting file is an entry of 0x478 bytes with its name at +0x1e8.
//! - Chat and threads: `+0xaf66dd8` is the only maker of send jobs. The entries have left the store
//!   by then and are the job's own; the grey row and the request both take the name from them. A
//!   send Discord refuses before that never gets here, so the waiting file keeps its name.
//! - A new forum post: its task reads the entries in the store, under the store's lock, and calls
//!   `+0xaf94928` with them just before it uses the names. That is its only caller. If the post
//!   then fails, the waiting files keep the new names, as in Vencord.
//!
//! The button: `+0x8094584` adds a button to a waiting file's bar and is called for nothing else.
//! When Discord adds "Spoiler Attachment" (only on files that can be edited), Vinny adds its own
//! first. A new forum post's files have a bar of another kind, without Vinny's button.
//!
//! D15: names and ids are never logged.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use vinny::plugins::anonymise_file_names::{settings, ANONYMOUS, NORMAL};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `(&client, &job) -> nonce`, and `(first entry, end) -> Vec` through x8. Wrapped.
const MAKE_JOB: Range = (0xaf66dd8, 0xaf67388, 0x1da9c8d121021775);
const FORUM_FILES: Range = (0xaf94928, 0xaf94a24, 0x8d27b25a648c8472);
/// Discord's `(size, align) -> ptr` and `(ptr, size, align)`.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const FREE: Range = (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3);
/// Relied on: the forum post's task, and what starts an upload (where the entry's layout is from).
const FORUM_TASK: Range = (0xaf58c44, 0xaf59968, 0xa6b951fac374d2ca);
const START_UPLOAD: Range = (0xaf698f4, 0xaf69e6c, 0x6dd6f6b1148e7c9f);
const RENAME_GUARDS: [Range; 6] = [MAKE_JOB, FORUM_FILES, ALLOC, FREE, FORUM_TASK, START_UPLOAD];

/// `(bar, &button) -> bar` through x8; it takes both over. Wrapped.
const ADD_BUTTON: Range = (0x8094584, 0x809462c, 0xc03917dd76b827a9);
/// `(&button, click's data, its vtable) -> button` through x8. Called.
const WITH_CLICK: Range = (0x3a1620c, 0x3a162bc, 0x1e0c0ebef8386ff6);
/// Relied on: the bar, what boxes a click, what drops it and what calls it.
const BAR: Range = (0x3afecc0, 0x3aff458, 0x27384b449227769f);
const BOX_CLICK: Range = (0x395bbfc, 0x395bc6c, 0x6fd140f5f07393a4);
const DROP_CLICK: Range = (0x3a7bee4, 0x3a7bf60, 0xe7e440dba0964054);
const CALL_CLICK: Range = (0xa253c80, 0xa253ccc, 0xa55b073da0eb0a6c);
const BUTTON_GUARDS: [Range; 6] = [ADD_BUTTON, WITH_CLICK, BAR, BOX_CLICK, DROP_CLICK, CALL_CLICK];

/// The job's `Vec` of entries: its pointer, then its length.
const JOB_FILES: usize = 0x60;
const ENTRY: usize = 0x478;
const NAME: usize = 0x1e8;
const ID: usize = 0x400;

/// Discord's icons, by their place in its list: EmojiDisguisedFace and EmojiNeutralFace. It has
/// none like Vencord's hat and glasses.
const DISGUISED: u64 = 0xb8;
const PLAIN: u64 = 0xdc;
/// The tags of an element's id (a number and a name) and of a text that is never freed.
const NUMBERED: u8 = 5;
const STATIC: u64 = 0x18;
const SPOILER: &[u8] = b"tile-spoiler";
const OURS: &str = "tile-anonymise";

/// Discord's `String`.
#[repr(C)]
struct Text { cap: usize, ptr: *mut u8, len: usize }
#[repr(C)]
struct Vec3([u64; 3]);
#[repr(C)]
struct Bar([u64; 0x2c8 / 8]);
/// Its id (tag, number, name's tag, pointer, length), label (three words), click (data, vtable)
/// and icon.
#[repr(C)]
struct Button([u64; 0x58 / 8]);
/// `Box<dyn Fn>`: drop, size, align, call_once, call_mut, call.
#[repr(C)]
struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}

type MakeJob = unsafe extern "C-unwind" fn(u64, u64) -> u64;
type ForumFiles = unsafe extern "C-unwind" fn(*mut u8, *mut u8) -> Vec3;
type Alloc = unsafe extern "C-unwind" fn(usize, usize) -> *mut u8;
type Free = unsafe extern "C-unwind" fn(*mut u8, usize, usize);
type AddButton = unsafe extern "C-unwind" fn(*mut Bar, *const Button) -> Bar;
type WithClick = unsafe extern "C-unwind" fn(*mut Button, u64, *const VTable) -> Button;

static ON: AtomicBool = AtomicBool::new(false);
static MAKE_JOB_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static FORUM_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static ADD_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static ALLOC_AT: AtomicU64 = AtomicU64::new(0);
static FREE_AT: AtomicU64 = AtomicU64::new(0);
static WITH_CLICK_AT: AtomicU64 = AtomicU64::new(0);

/// The files whose button was clicked, by id: whether they get another name.
static CHOSEN: Mutex<Option<HashMap<u64, bool>>> = Mutex::new(None);
/// The names Vinny gave its sticker GIFs. FakeNitro shows such a file as a sticker by its name.
static KEPT: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) {
    // A changed setting switches it off and on; the clicks count on, as in Vencord.
    if ON.swap(on, Ordering::Relaxed) != on { redraw(None); }
}

/// A file of this name is Vinny's own sticker GIF and keeps its name.
pub fn keep(name: &str) { locked(&KEPT).get_or_insert_default().insert(name.into()); }

/// Draws the bars again. `app` is Discord's App, if known.
fn redraw(app: Option<u64>) {
    if let Some(app) = crate::message_row::any_app().or(app) { crate::window_refresh::soon(app); }
}

fn anonymous(id: u64, by_default: bool) -> bool {
    locked(&CHOSEN).as_ref().and_then(|c| c.get(&id).copied()).unwrap_or(by_default)
}

/// Gives each of `count` entries its new name.
///
/// # Safety
/// Entries of Discord's that nothing else reads meanwhile.
unsafe fn rename(first: *mut u8, count: usize) {
    let Some(settings) = settings().filter(|_| ON.load(Ordering::Relaxed)) else { return };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    for i in 0..count {
        unsafe {
            let entry = first.add(i * ENTRY);
            if !anonymous((entry.add(ID) as *const u64).read(), settings.by_default) { continue; }
            let text = &mut *(entry.add(NAME) as *mut Text);
            if text.len == 0 { continue; }
            let Ok(old) = std::str::from_utf8(std::slice::from_raw_parts(text.ptr, text.len)) else { continue };
            if locked(&KEPT).as_ref().is_some_and(|k| k.contains(old)) { continue; }
            let new = settings.anonymise(old, now);
            // Discord takes an empty name for none.
            if new.is_empty() { continue; }
            let alloc: Alloc = std::mem::transmute(ALLOC_AT.load(Ordering::Relaxed) as usize);
            let ptr = alloc(new.len(), 1);
            if ptr.is_null() { continue; }
            std::ptr::copy_nonoverlapping(new.as_ptr(), ptr, new.len());
            let old = std::mem::replace(text, Text { cap: new.len(), ptr, len: new.len() });
            let free: Free = std::mem::transmute(FREE_AT.load(Ordering::Relaxed) as usize);
            if old.cap != 0 { free(old.ptr, old.cap, 1); }
        }
    }
}

unsafe extern "C-unwind" fn make_job(client: u64, job: u64) -> u64 {
    unsafe {
        let files = (job as usize + JOB_FILES) as *const usize;
        rename(files.read() as *mut u8, files.add(1).read());
        let original: MakeJob = std::mem::transmute(MAKE_JOB_ORIGINAL.load(Ordering::Relaxed) as usize);
        original(client, job)
    }
}

unsafe extern "C-unwind" fn forum_files(first: *mut u8, end: *mut u8) -> Vec3 {
    unsafe {
        rename(first, (end as usize - first as usize) / ENTRY);
        let original: ForumFiles = std::mem::transmute(FORUM_ORIGINAL.load(Ordering::Relaxed) as usize);
        original(first, end)
    }
}

/// The file's id, if this is its Spoiler button.
unsafe fn spoiler_of(button: *const Button) -> Option<u64> {
    let b = unsafe { &(*button).0 };
    let named = b[0] as u8 == NUMBERED && b[2] as u8 == STATIC as u8 && b[4] == SPOILER.len() as u64;
    (named && unsafe { std::slice::from_raw_parts(b[3] as *const u8, SPOILER.len()) } == SPOILER).then_some(b[1])
}

fn button(id: u64, anonymous: bool) -> Button {
    let (label, icon) = if anonymous { (ANONYMOUS, DISGUISED) } else { (NORMAL, PLAIN) };
    Button([NUMBERED as u64, id, STATIC, OURS.as_ptr() as u64, OURS.len() as u64, STATIC, label.as_ptr() as u64, label.len() as u64, 0, 0, icon])
}

unsafe extern "C-unwind" fn add_button(bar: *mut Bar, theirs: *const Button) -> Bar {
    unsafe {
        let original: AddButton = std::mem::transmute(ADD_ORIGINAL.load(Ordering::Relaxed) as usize);
        let ours = spoiler_of(theirs).filter(|_| ON.load(Ordering::Relaxed)).zip(settings());
        let Some((id, settings)) = ours else { return original(bar, theirs) };
        let with_click: WithClick = std::mem::transmute(WITH_CLICK_AT.load(Ordering::Relaxed) as usize);
        // The id is the click's whole data: nothing to allocate or free.
        let ours = with_click(&mut button(id, anonymous(id, settings.by_default)), id, &CLICK);
        let mut bar = original(bar, &ours);
        original(&mut bar, theirs)
    }
}

/// `(data, event, window, app)`.
unsafe extern "C-unwind" fn clicked(id: u64, _event: u64, _window: u64, app: u64) {
    let Some(settings) = settings() else { return };
    let now = anonymous(id, settings.by_default);
    locked(&CHOSEN).get_or_insert_default().insert(id, !now);
    redraw(Some(app));
}

static CLICK: VTable = VTable([std::ptr::null(), std::ptr::null(), 1 as *const (), clicked as *const (), clicked as *const (), clicked as *const ()]);

fn check(m: &vinny_hook::macho::MachO, guards: &[Range]) -> Result<(), String> {
    match guards.iter().find(|r| crate::settings_menu::section_hash(m, **r) != Some(r.2)) {
        Some(r) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)),
        None => Ok(()),
    }
}

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m, &RENAME_GUARDS)?;
    for r in [MAKE_JOB, FORUM_FILES] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let at = |r: Range| m.text_base + slide + r.0;
    ALLOC_AT.store(at(ALLOC), Ordering::Relaxed);
    FREE_AT.store(at(FREE), Ordering::Relaxed);
    let forum = unsafe { vinny_hook::inline::install(at(FORUM_FILES) as usize, forum_files as *const () as usize)? };
    FORUM_ORIGINAL.store(forum.original as u64, Ordering::Relaxed);
    std::mem::forget(forum);
    let job = unsafe { vinny_hook::inline::install(at(MAKE_JOB) as usize, make_job as *const () as usize)? };
    MAKE_JOB_ORIGINAL.store(job.original as u64, Ordering::Relaxed);
    std::mem::forget(job);
    Ok(())
}

/// The button, after [`install`] worked: without the renaming it would promise too much.
pub fn install_button(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m, &BUTTON_GUARDS)?;
    vinny_hook::points::hookable(m, m.text_base + ADD_BUTTON.0)?;
    let at = |r: Range| m.text_base + slide + r.0;
    WITH_CLICK_AT.store(at(WITH_CLICK), Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install(at(ADD_BUTTON) as usize, add_button as *const () as usize)? };
    ADD_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::Layout;
    use vinny::plugins::anonymise_file_names::{apply, Method, Settings};

    unsafe extern "C-unwind" fn alloc(size: usize, align: usize) -> *mut u8 { unsafe { std::alloc::alloc(Layout::from_size_align(size, align).unwrap()) } }
    unsafe extern "C-unwind" fn free(ptr: *mut u8, size: usize, align: usize) { unsafe { std::alloc::dealloc(ptr, Layout::from_size_align(size, align).unwrap()) } }

    /// Entries with these ids and names, in Discord's layout.
    fn entries(files: &[(u64, &str)]) -> Vec<u64> {
        let mut v = vec![0u64; files.len() * ENTRY / 8];
        for (i, (id, name)) in files.iter().enumerate() {
            let e = i * ENTRY / 8;
            let ptr = unsafe { alloc(name.len(), 1) };
            unsafe { std::ptr::copy_nonoverlapping(name.as_ptr(), ptr, name.len()) };
            v[e + NAME / 8..][..3].copy_from_slice(&[name.len() as u64, ptr as u64, name.len() as u64]);
            v[e + ID / 8] = *id;
        }
        v
    }

    fn names(v: &[u64]) -> Vec<String> {
        v.chunks(ENTRY / 8).map(|e| unsafe { String::from_utf8(std::slice::from_raw_parts(e[NAME / 8 + 1] as *const u8, e[NAME / 8 + 2] as usize).to_vec()).unwrap() }).collect()
    }
    static SEEN: Mutex<Vec<[u64; 11]>> = Mutex::new(Vec::new());
    unsafe extern "C-unwind" fn job(_: u64, _: u64) -> u64 { 77 }
    unsafe extern "C-unwind" fn forum(_: *mut u8, _: *mut u8) -> Vec3 { Vec3([1, 2, 3]) }
    unsafe extern "C-unwind" fn add(bar: *mut Bar, b: *const Button) -> Bar {
        unsafe {
            locked(&SEEN).push((*b).0);
            (*bar).0[88] += 1;
            Bar((*bar).0)
        }
    }
    unsafe extern "C-unwind" fn with_click(b: *mut Button, data: u64, vtable: *const VTable) -> Button {
        unsafe {
            (&mut (*b).0)[8..10].copy_from_slice(&[data, vtable as u64]);
            Button((*b).0)
        }
    }

    #[test]
    fn renames_what_is_sent_and_adds_the_button() {
        for (to, f) in [(&ALLOC_AT, alloc as *const ()), (&FREE_AT, free as *const ()), (&MAKE_JOB_ORIGINAL, job as *const ()), (&FORUM_ORIGINAL, forum as *const ()), (&ADD_ORIGINAL, add as *const ()), (&WITH_CLICK_AT, with_click as *const ())] {
            to.store(f as u64, Ordering::Relaxed);
        }
        let send = |files: &mut Vec<u64>| {
            let mut j = [0u64; 0x98 / 8];
            (j[JOB_FILES / 8], j[JOB_FILES / 8 + 1]) = (files.as_mut_ptr() as u64, (files.len() * 8 / ENTRY) as u64);
            assert_eq!(unsafe { make_job(0, j.as_ptr() as u64) }, 77, "Discord's answer");
        };
        let files = || entries(&[(1, "me.png"), (2, "a.tar.gz"), (3, "300.gif")]);
        let by_default = |by_default| apply(Settings { by_default, method: Method::Consistent("image".into()) });
        by_default(true);
        keep("300.gif");

        let mut f = files();
        send(&mut f);
        assert_eq!(names(&f), ["me.png", "a.tar.gz", "300.gif"], "off");

        set(true);
        send(&mut f);
        assert_eq!(names(&f), ["image.png", "image.tar.gz", "300.gif"], "Vinny's sticker keeps its name");

        unsafe { clicked(1, 0, 0, 0) };
        let mut f = files();
        let range = f.as_mut_ptr_range();
        assert_eq!(unsafe { forum_files(range.start as *mut u8, range.end as *mut u8) }.0, [1, 2, 3]);
        assert_eq!(names(&f), ["me.png", "image.tar.gz", "300.gif"], "the first was switched off");
        by_default(false);
        unsafe { clicked(2, 0, 0, 0) };
        let mut f = files();
        send(&mut f);
        assert_eq!(names(&f), ["me.png", "image.tar.gz", "300.gif"], "the second was switched on");

        let theirs = |name: &'static str| Button([NUMBERED as u64, 2, STATIC, name.as_ptr() as u64, name.len() as u64, 0, 0, 0, 0, 0, 0x11f]);
        let added = |name| {
            locked(&SEEN).clear();
            let bar = unsafe { add_button(&mut Bar([0; 89]), &theirs(name)) };
            (bar.0[88], locked(&SEEN).clone())
        };
        let (count, seen) = added("tile-spoiler");
        assert_eq!((count, seen.len()), (2, 2));
        let label = unsafe { std::slice::from_raw_parts(seen[0][6] as *const u8, seen[0][7] as usize) };
        assert_eq!((seen[0][1], label, seen[0][8], seen[0][10]), (2, ANONYMOUS.as_bytes(), 2, DISGUISED), "Vinny's comes first");
        assert_eq!(seen[1][3], theirs("tile-spoiler").0[3]);
        assert_eq!(added("tile-remove").0, 1);
        set(false);
        assert_eq!(added("tile-spoiler").0, 1, "off");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        check(&m, &RENAME_GUARDS).unwrap();
        check(&m, &BUTTON_GUARDS).unwrap();
        for r in [MAKE_JOB, FORUM_FILES, ADD_BUTTON] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
    }
}
