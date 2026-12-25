//! The text of an edit, just before Discord saves it: plugins can change it, as
//! Vencord's `addMessagePreEditListener` (ClearURLs, Unindent, FakeNitro).
//!
//! Stable 2.0.102170 (research: `vault/Research/Message Edit Save.md`). Enter in
//! the edit box runs the chat pane's "save the edit" (pane_edit.rs:332-358,
//! `+0x3ca318c`). It copies the box's text and asks the client what to do with
//! it: `+0xbd655b8(client, channel, message, text, length) -> Outcome`
//! (ops/composer.rs:507/522). That function trims the text, resolves mentions and
//! emoji, compares it with the message as it is, and checks the length limit.
//! Only then does the box close and the request start, from the text in the
//! `Outcome`: one String for the pending row and for the request.
//!
//! Vinny stands in for that function and hands it the plugins' text instead of
//! the box's. Discord only borrows the text during the call and the caller frees
//! its own copy, so nothing changes hands. Because Discord's own checks run on
//! the plugins' text:
//! - turned back into the message as it was: nothing is sent (Vencord's order);
//! - over the limit: Discord's own notice, and the box stays open;
//! - nothing left of it: Discord would ask to delete the message. Vinny never
//!   lets a plugin cause that: the text goes in as it was written.
//!
//! A plugin that asks first (`Verdict::Ask`: FakeNitro's "Hold on!") gets the same, and its
//! question is shown. To save again on "Send Anyway", `SAVE` itself is wrapped: it notes the pane,
//! window and `cx` it was given while it runs ([`crate::question`] runs it again with them).
//!
//! A plugin that cancels the edit (`Verdict::Drop`) gets Vencord's
//! `{shouldClear: false, shouldRefocus: true}`: the answer is the one Discord
//! gives when you send too quickly, which saves nothing and leaves the box as it
//! is, and that one time its "slow down" notice isn't shown.
//!
//! `s/old/new` doesn't come through here (it is edited while it is being sent).
//! The text is never logged, only its length (D15).

use std::cell::Cell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vinny::core::{EmojiFacts, Outgoing, Place, Question, Verdict};

/// "What becomes of this edit?" (ops/composer.rs:507/522). Replaced.
const PREPARE: (u64, u64, u64) = (0xbd655b8, 0xbd65a1c, 0x8500f7914df68cc2);
/// Saves the edit (pane_edit.rs:332-358): the one caller of `PREPARE`. Checked:
/// it owns the text it passes, and reads the `Outcome` as described here.
const SAVE: (u64, u64, u64) = (0x3ca318c, 0x3ca3b5c, 0xf897861af2c924d0);
/// Discord's "you're sending messages too quickly" notice: `(pane, context)`.
/// Replaced, only to leave it out after a plugin cancelled an edit.
const TOO_QUICK: (u64, u64, u64) = (0x3c71678, 0x3c716f4, 0x954b54667690030b);
/// How `SAVE` gets to `TOO_QUICK`: it looks up the composer's table of functions
/// (`+0x3acef88`, which copies it with `+0x37bba1c`) and calls the second one, a
/// jump to `TOO_QUICK`. Checked.
const TABLE_LOOKUP: (u64, u64, u64) = (0x3acef88, 0x3acefbc, 0x7f60cd4492935005);
const TABLE_COPY: (u64, u64, u64) = (0x37bba1c, 0x37bbac8, 0xcbedcba28044f71b);
const TOO_QUICK_JUMP: (u64, u64, u64) = (0x3a00aa4, 0x3a00aa8, 0x6566b812779cc1bb);
/// Where that second function is in the table (a pointer in the file's data).
const TABLE_SECOND: u64 = 0x19f4fe98;

/// `Outcome` tags. Anything else is the text to save: a String's capacity.
/// Nothing to save: the box closes.
#[cfg(test)]
const UNCHANGED: u64 = 1 << 63;
/// No text left: Discord asks whether to delete the message.
const EMPTY: u64 = (1 << 63) | 1;
/// You're sending too quickly: the box stays open.
const WAIT: u64 = (1 << 63) | 3;

/// What `PREPARE` answers, in memory the caller gives it (x8): 32 bytes, of which
/// it only writes the ones its tag needs.
#[repr(C)]
#[derive(Clone, Copy)]
struct Outcome { tag: u64, rest: [MaybeUninit<u64>; 3] }

impl Outcome {
    /// The one answer that saves nothing and leaves the box open without using
    /// anything past the tag.
    const WAIT: Outcome = Outcome { tag: WAIT, rest: [MaybeUninit::uninit(); 3] };
}

// "C-unwind": in a build that unwinds, a panic in Discord's own function passes
// through here as if Vinny weren't there (with `panic = "abort"` it ends Discord).
type Prepare = unsafe extern "C-unwind" fn(client: u64, channel: u64, message: u64, text: *const u8, len: usize) -> Outcome;
type Notice = unsafe extern "C-unwind" fn(pane: u64, cx: u64);

/// Discord's `PREPARE` and `TOO_QUICK`, as moved by the hooks.
static PREPARE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static SAVE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
type Save = unsafe extern "C-unwind" fn(pane: u64, window: u64, cx: u64);
static TOO_QUICK_ORIGINAL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// When a plugin cancelled the edit being saved on this thread: the "slow
    /// down" notice Discord shows next isn't meant.
    static CANCELLED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// While `SAVE` runs on this thread: the pane, window and `cx` it was given.
    static SAVING: Cell<Option<(u64, u64, u64)>> = const { Cell::new(None) };
}

/// Discord shows the notice in the same breath. If it didn't (no table of
/// functions), one that comes later is Discord's own and must be seen.
const SAME_BREATH: Duration = Duration::from_secs(1);

/// Whether the notice about to show is the one for a cancelled edit. Asked once.
fn for_a_cancelled_edit(now: Instant) -> bool {
    CANCELLED.try_with(|c| c.take()).ok().flatten().is_some_and(|at| now.duration_since(at) < SAME_BREATH)
}

/// What plugins make of the text. `Keep` unless it is a real change: text that
/// is blank (Discord's own "delete this message?") is never shown to plugins,
/// and a plugin can't make it blank.
fn verdict(text: &[u8], ask: impl FnOnce(&str) -> Verdict) -> Verdict {
    let Ok(text) = std::str::from_utf8(text) else { return Verdict::Keep };
    if text.trim().is_empty() { return Verdict::Keep; }
    // An edit has no sticker to take off: only the text counts.
    let asked = match ask(text) { Verdict::WithoutSticker(new) | Verdict::WithStickerGif(new, _) => Verdict::Replace(new), v => v };
    match asked {
        Verdict::Replace(new) if new == text => Verdict::Keep,
        Verdict::Replace(new) if new.trim().is_empty() => {
            crate::log("edit: a plugin left nothing of an edit; it was saved as written");
            Verdict::Keep
        }
        v => v,
    }
}

/// Runs Discord's `original` on the text `ask` makes of `text`.
///
/// # Safety
/// `original` must be `PREPARE` (or work like it), called with the arguments
/// Discord gave: `text` is readable for `len` bytes during the call.
/// `question` shows a plugin's question, and says whether it could.
unsafe fn stand_in(original: Prepare, ask: impl FnOnce(&str) -> Verdict, question: impl FnOnce(Question) -> bool, client: u64, channel: u64, message: u64, text: *const u8, len: usize) -> Outcome {
    let as_written = || unsafe { original(client, channel, message, text, len) };
    if text.is_null() || len == 0 { return as_written(); }
    let bytes = unsafe { std::slice::from_raw_parts(text, len) };
    // Only Vinny's part is guarded; Discord's function runs outside it. (This
    // needs a build that unwinds: with `panic = "abort"` a panic ends Discord, so
    // nothing here may panic in the first place.)
    let verdict = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| verdict(bytes, ask))).unwrap_or(Verdict::Keep);
    match verdict {
        // An edit never waits (the runtime sees to that).
        Verdict::Keep | Verdict::Wait(_) => as_written(),
        Verdict::Drop => {
            crate::log("edit: a plugin cancelled an edit; nothing was saved and the box stays open");
            let _ = CANCELLED.try_with(|c| c.set(Some(Instant::now())));
            Outcome::WAIT
        }
        Verdict::Ask(q) => {
            let (by, title) = (q.by, q.title);
            if question(q) {
                crate::log(&format!("edit: {by} asks first (\"{title}\"); nothing was saved yet and the box stays open"));
            } else {
                crate::log(&format!("edit: {by} would ask first, and Vinny can't ask here; nothing was saved and the box stays open"));
            }
            let _ = CANCELLED.try_with(|c| c.set(Some(Instant::now())));
            Outcome::WAIT
        }
        Verdict::Replace(new) | Verdict::WithoutSticker(new) | Verdict::WithStickerGif(new, _) => {
            let out = unsafe { original(client, channel, message, new.as_ptr(), new.len()) };
            // Discord drops more than blank space (a last line that is only "> "),
            // so its own answer decides. An `EMPTY` outcome owns nothing.
            if out.tag == EMPTY {
                crate::log("edit: a plugin left nothing of an edit; it was saved as written");
                return as_written();
            }
            crate::log(&format!("edit: plugins changed the text ({len} -> {} bytes)", new.len()));
            out
        }
    }
}

/// The cache in the client.
const CLIENT_CACHE: u64 = 0x7d8;

/// What Discord knows about the text's custom emoji, if a plugin wants to know.
/// `PREPARE` takes the cache's lock for reading itself, whatever the text
/// (`+0xb80f1c0`), and `SAVE` holds none when it calls it, so it may be taken here.
///
/// # Safety
/// The arguments must be the ones Discord gave `PREPARE`, which gets to the
/// cache the same way.
unsafe fn emoji(client: u64, channel: u64, text: *const u8, len: usize) -> Option<EmojiFacts> {
    if !crate::native::emoji_facts_wanted() || client == 0 || text.is_null() || len == 0 { return None; }
    let text = std::str::from_utf8(unsafe { std::slice::from_raw_parts(text, len) }).ok()?;
    let client = unsafe { (client as *const u64).read() };
    if client == 0 { return None; }
    unsafe { crate::emoji_facts::of(((client + CLIENT_CACHE) as *const u64).read(), channel, text) }
}

unsafe extern "C-unwind" fn prepare(client: u64, channel: u64, message: u64, text: *const u8, len: usize) -> Outcome {
    let original: Prepare = unsafe { std::mem::transmute(PREPARE_ORIGINAL.load(Ordering::Relaxed) as usize) };
    let _ = CANCELLED.try_with(|c| c.set(None));
    let place = Place { channel: Some(channel), guild: None };
    let emoji = unsafe { emoji(client, channel, text, len) };
    let confirmed = crate::question::confirmed(Outgoing::Edit, channel);
    let question = |q: Question| {
        let Some((pane, window, cx)) = SAVING.try_with(|s| s.get()).ok().flatten() else { return false };
        let waiting = unsafe { crate::question::Waiting::of(Outgoing::Edit, pane, channel, cx) };
        unsafe { crate::question::ask(q, waiting, window, cx) }
    };
    unsafe { stand_in(original, |t| crate::native::outgoing(Outgoing::Edit, t, place, emoji, None, crate::native::Again { confirmed, answer: None, cant_wait: false }), question, client, channel, message, text, len) }
}

/// `SAVE`, noting what it was given while it runs.
unsafe extern "C-unwind" fn save(pane: u64, window: u64, cx: u64) {
    let original: Save = unsafe { std::mem::transmute(SAVE_ORIGINAL.load(Ordering::Relaxed) as usize) };
    let before = SAVING.try_with(|s| s.replace(Some((pane, window, cx)))).ok().flatten();
    unsafe { original(pane, window, cx) };
    let _ = SAVING.try_with(|s| s.set(before));
}

unsafe extern "C-unwind" fn too_quick(pane: u64, cx: u64) {
    if for_a_cancelled_edit(Instant::now()) { return; }
    let original: Notice = unsafe { std::mem::transmute(TOO_QUICK_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(pane, cx) }
}

/// The offset a pointer in the file's data leads to (a chained fixup keeps it in
/// the low 36 bits, as an offset or an address).
fn pointer(m: &vinny_hook::macho::MachO, at: u64) -> Option<u64> {
    let at = m.text_base + at;
    let s = m.sections.iter().find(|s| s.segment.starts_with("__DATA") && at >= s.addr && at + 8 <= s.addr + s.size)?;
    let off = (s.offset + at - s.addr) as usize;
    let target = u64::from_le_bytes(m.data.get(off..off + 8)?.try_into().ok()?) & 0xf_ffff_ffff;
    Some(if target >= m.text_base { target - m.text_base } else { target })
}

/// Whether this is the Discord the addresses are for, and both functions can be
/// hooked.
fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for range in [PREPARE, SAVE, TOO_QUICK, TABLE_LOOKUP, TABLE_COPY, TOO_QUICK_JUMP] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    if pointer(m, TABLE_SECOND) != Some(TOO_QUICK_JUMP.0) {
        return Err(format!("this Discord's table at +{TABLE_SECOND:#x} isn't what Vinny knows"));
    }
    vinny_hook::points::hookable(m, m.text_base + PREPARE.0)?;
    vinny_hook::points::hookable(m, m.text_base + TOO_QUICK.0)
}

/// Hooks the two functions if this is the build Vinny knows: both or neither.
/// Runs before Discord's main, like the other hooks: neither function is running
/// while it is patched.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let at = |f: u64| (m.text_base + slide + f) as usize;
    // The notice first: on its own it changes nothing.
    let notice = unsafe { vinny_hook::inline::install(at(TOO_QUICK.0), too_quick as *const () as usize)? };
    TOO_QUICK_ORIGINAL.store(notice.original as u64, Ordering::Relaxed);
    match unsafe { vinny_hook::inline::install(at(PREPARE.0), prepare as *const () as usize) } {
        Ok(hook) => {
            PREPARE_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
            std::mem::forget(hook);
            std::mem::forget(notice);
            // Last, and on its own: without it an edit's question isn't shown (the edit isn't saved).
            match vinny_hook::points::hookable(m, m.text_base + SAVE.0).and_then(|()| unsafe { vinny_hook::inline::install(at(SAVE.0), save as *const () as usize) }) {
                Ok(hook) => {
                    SAVE_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
                    std::mem::forget(hook);
                }
                Err(e) => crate::log(&format!("edit: a plugin's question about an edit can't be shown: {e}")),
            }
            Ok(())
        }
        Err(e) => {
            unsafe { notice.remove()? };
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;
    use std::sync::Mutex;

    #[test]
    fn plugins_get_the_text_and_only_real_changes_count() {
        assert_eq!(verdict(b"hi", |t| Verdict::Replace(format!("{t}!"))), Verdict::Replace("hi!".into()));
        assert_eq!(verdict(b"hi", |_| Verdict::Keep), Verdict::Keep);
        assert_eq!(verdict(b"hi", |_| Verdict::Drop), Verdict::Drop);
        assert_eq!(verdict(b"hi", |t| Verdict::Replace(t.into())), Verdict::Keep, "the same text is no change");
    }

    #[test]
    fn a_plugin_never_sees_or_makes_a_blank_edit() {
        for blank in ["", " ", "\n\t ", "\u{3000}\u{2003}"] {
            assert_eq!(verdict(blank.as_bytes(), |_| panic!("not asked")), Verdict::Keep);
            assert_eq!(verdict(b"hi", |_| Verdict::Replace(blank.into())), Verdict::Keep, "Discord would ask to delete");
        }
        assert_eq!(verdict(&[b'h', 0xff], |_| panic!("not asked")), Verdict::Keep, "not text");
    }

    /// What the stand-in for Discord's function was called with.
    static CALLS: Mutex<Vec<(u64, u64, u64, String)>> = Mutex::new(Vec::new());
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// The text Discord would save: kept so the test can read it back.
    static SAVED: Mutex<String> = Mutex::new(String::new());

    /// Like Discord's: drops blank space and a last empty quote line, answers
    /// through x8, and only writes what the tag needs.
    #[inline(never)]
    unsafe extern "C-unwind" fn discord(client: u64, channel: u64, message: u64, text: *const u8, len: usize) -> Outcome {
        let text = String::from_utf8(unsafe { std::slice::from_raw_parts(text, len) }.to_vec()).unwrap();
        CALLS.lock().unwrap().push((client, channel, message, text.clone()));
        let text = text.trim_end_matches("> ").trim().to_string();
        let tag = |tag| Outcome { tag, rest: [MaybeUninit::uninit(); 3] };
        if text.is_empty() { return tag(EMPTY); }
        if text == "as it was" { return tag(UNCHANGED); }
        let mut saved = SAVED.lock().unwrap();
        *saved = text;
        black_box(Outcome { tag: saved.capacity() as u64, rest: [MaybeUninit::new(saved.as_ptr() as u64), MaybeUninit::new(saved.len() as u64), MaybeUninit::new(1)] })
    }

    fn run(text: &str, ask: impl FnOnce(&str) -> Verdict) -> (u64, Vec<String>) {
        CALLS.lock().unwrap().clear();
        let out = unsafe { stand_in(discord, ask, |_| true, 1, 2, 3, text.as_ptr(), text.len()) };
        let calls = CALLS.lock().unwrap();
        assert!(calls.iter().all(|c| (c.0, c.1, c.2) == (1, 2, 3)), "Discord gets its own client, channel and message");
        (out.tag, calls.iter().map(|c| c.3.clone()).collect())
    }

    #[test]
    fn discord_decides_on_the_plugins_text() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(run("hi", |_| Verdict::Keep).1, ["hi"]);
        assert_eq!(run("hi", |_| Verdict::Replace("ho".into())).1, ["ho"], "asked once, with the new text");
        assert_eq!(run("new", |_| Verdict::Replace("as it was".into())).0, UNCHANGED, "turned back into the original: nothing is sent");
        assert_eq!(run("hi", |_| panic!("a bug in Vinny")).1, ["hi"], "a panic keeps the text");
    }

    #[test]
    fn a_plugin_never_gets_a_message_deleted() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let (tag, calls) = run("hi", |_| Verdict::Replace("> ".into()));
        assert_eq!(calls, ["> ", "hi"], "Discord found nothing in it, so it gets the text as written");
        assert!(tag != EMPTY);
        assert_eq!(run(" ", |_| panic!("not asked")), (EMPTY, vec![" ".to_string()]), "emptying it yourself still asks");
    }

    #[test]
    fn a_cancelled_edit_saves_nothing_and_shows_no_notice() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        CANCELLED.set(None);
        assert_eq!(run("hi", |_| Verdict::Drop), (WAIT, vec![]), "Discord isn't asked at all");
        let q = Question { title: "Hold on!", subtitle: None, body: None, confirm: "Send Anyway", cancel: "Cancel", critical: true, dont_show_again: None, resend: true, by: "FakeNitro" };
        assert_eq!(run("hi", |_| Verdict::Ask(q)), (WAIT, vec![]), "a question holds the edit as a cancel does: the box stays open");
        assert!(CANCELLED.get().is_some());
        static SHOWN: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C-unwind" fn notice(pane: u64, cx: u64) { SHOWN.fetch_add(pane + cx, Ordering::Relaxed); }
        TOO_QUICK_ORIGINAL.store(notice as *const () as u64, Ordering::Relaxed);
        unsafe { too_quick(1, 2) };
        assert_eq!(SHOWN.load(Ordering::Relaxed), 0, "left out this once");
        unsafe { too_quick(1, 2) };
        assert_eq!(SHOWN.load(Ordering::Relaxed), 3, "Discord's own notice still works");
        let at = Instant::now();
        CANCELLED.set(Some(at));
        assert!(!for_a_cancelled_edit(at + SAME_BREATH), "a later notice is Discord's own");
        assert!(CANCELLED.get().is_none(), "and the cancel is forgotten");
    }

    /// The same answer through a real hook: 32 bytes through x8, both ways.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn the_answer_survives_the_hook() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        static MOVED: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C-unwind" fn hooked(client: u64, channel: u64, message: u64, text: *const u8, len: usize) -> Outcome {
            let original: Prepare = unsafe { std::mem::transmute(MOVED.load(Ordering::Relaxed) as usize) };
            unsafe { stand_in(original, |t| Verdict::Replace(format!("{t} there")), |_| true, client, channel, message, text, len) }
        }
        let f: Prepare = black_box(discord);
        let hook = unsafe { vinny_hook::inline::install(discord as *const () as usize, hooked as *const () as usize) }.expect("hook");
        MOVED.store(hook.original as u64, Ordering::Relaxed);
        CALLS.lock().unwrap().clear();
        let out = unsafe { f(7, 8, 9, "hello".as_ptr(), 5) };
        unsafe { hook.remove() }.expect("remove");
        assert_eq!(*CALLS.lock().unwrap(), [(7, 8, 9, "hello there".to_string())]);
        let word = |i: usize| unsafe { out.rest[i].assume_init() };
        assert_eq!(unsafe { std::slice::from_raw_parts(word(0) as *const u8, word(1) as usize) }, b"hello there");
        assert_eq!(word(2), 1, "the last word too");
        assert_eq!(out.tag, SAVED.lock().unwrap().capacity() as u64);
        assert_eq!(size_of::<Outcome>(), 32);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen
    /// copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let mut other = file.clone();
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        let text = m.section("__TEXT", "__text").unwrap();
        let at = (text.offset + m.text_base + SAVE.0 + 8 - text.addr) as usize;
        other[at] ^= 1;
        assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit is refused");
    }
}
