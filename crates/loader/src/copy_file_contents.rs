//! CopyFileContents (port of Vencord's): a copy button in the footer of a text
//! file's preview, in the chat and in the opened view.
//! `vault/Research/CopyFileContents.md`.
//!
//! In the chat, Discord's preview builder is wrapped to say which file is being
//! built, and the function that adds the footer's `<>` button puts Vinny's before
//! it. In the opened view, a probe at the builder's start keeps the view and one in
//! its footer adds the button. Boxes are of the account panel's kind (`panel.rs`).
//!
//! A button's click message is one of Discord's own `MessagesMsg`, the file card's
//! download variant with two strings of Vinny's, so every place a chat button works
//! takes it; `hover_bar.rs`'s delivers hand it to [`pressed`] by its address. It is
//! never freed. The opened view's click is taken one step earlier, in gpui's
//! release listener of a box, so that its view never gets the message.
//!
//! In the chat the file is fetched whole off the UI thread, from the attachment's
//! address in the message, and only from Discord's two file hosts. The opened view
//! has the text already.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vinny::core::Effect;
use vinny_hook::inline::safe_read;

use crate::message_row as row;
use crate::message_row::Range;
use crate::{panel, ui};

/// The chat's text preview: `(message, place, .., &state (x4), ..; x0-x7) -> box`.
/// No stack arguments [V].
const PREVIEW: Range = (0x678700c, 0x678731c, 0xe7c0c0cb1818370a);
/// `(footer box, &context) -> box`: adds the preview footer's `<>` button. Called
/// once, by the card the preview builder makes [V].
const LANGUAGE: Range = (0x66993cc, 0x66997ac, 0xaf8143cb16f5a98d);
/// The opened view's builder, `(&view, ..)`. Probed at its start and at
/// [`FOOTER`], inside it.
const OPENED: Range = (0x678afcc, 0x678c478, 0xeec88dbef8b98e1c);
/// Right after the footer's spacer is added: x0 is the footer box. The four
/// instructions there are moves, a store and an address [V].
const FOOTER: u64 = 0x678bb48;
/// A box's release listener, `(&data, &event, phase, window, app)`; the box's
/// message is at data+0x80 [V].
const RELEASE: Range = (0x9c0b980, 0x9c0bd10, 0x01c3b214ed61743e);
/// The opened view's button, in place of a message and a place.
const VIEW_FILE: File = (0, u64::MAX);
/// Not called: what makes the file card's message, whose type this one has.
const RELIED: [Range; 1] = [(0x7f46ae8, 0x7f46c10, 0x71b808e5dd76289e)];
/// The vtable of a `MessagesMsg` as `dyn Any`: drop, size 0x88, align 8, type id [V].
const VTABLE: u64 = 0x1a28c2a8;
const DATA_WORDS: usize = 17;

/// More than a preview that shows its whole file can hold.
const MOST_BYTES: u64 = 16 << 20;
const SHOWN: Duration = Duration::from_secs(2);

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static MESSAGES: AtomicU64 = AtomicU64::new(0);
static LANGUAGE_WAS: AtomicU64 = AtomicU64::new(0);
static RELEASE_WAS: AtomicU64 = AtomicU64::new(0);
/// The opened view's text, as its last draw had it: (ptr, len).
static TEXT: Mutex<(u64, u64)> = Mutex::new((0, 0));

thread_local! {
    /// The preview being built: its file, and whether it is too large.
    static PREVIEWED: Cell<Option<(File, bool)>> = const { Cell::new(None) };
    /// The opened view being built.
    static VIEW: Cell<u64> = const { Cell::new(0) };
}

/// A file: its message, and its place among the attachments (or its id).
type File = (u64, u64);
/// Each file's click message (the address of its `Rc`).
static CLICKS: Mutex<Vec<(u64, File)>> = Mutex::new(Vec::new());
static COPIED: Mutex<Option<(File, Instant)>> = Mutex::new(None);

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on { crate::platform_status::redraw(); }
}

/// The address of `file`'s click message, made once. At most 1024 are kept.
fn click(file: File) -> Option<u64> {
    let mut clicks = CLICKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(rc, _)) = clicks.iter().find(|c| c.1 == file) { return Some(rc); }
    if clicks.len() >= 1024 { return None; }
    let mut data = [0u64; 2 + DATA_WORDS];
    // A count Discord never brings to 0.
    (data[0], data[1], data[2]) = (1 << 32, 1, crate::direct_download::MESSAGE);
    for (at, text) in [(3, "vinny-copy-file"), (6, "")] {
        let string: [u64; 3] = unsafe { std::mem::transmute(crate::settings_page::static_string(text)) };
        data[at..at + 3].copy_from_slice(&string);
    }
    let rc = Box::leak(Box::new(data)).as_ptr() as u64;
    clicks.push((rc, file));
    Some(rc)
}

/// A delivered message, by its `Rc`'s address: whether it is one of the buttons'.
pub fn pressed(rc: u64) -> bool {
    let file = CLICKS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.0 == rc).map(|c| c.1);
    let Some(file) = file else { return false };
    if ON.load(Ordering::Relaxed) {
        if file == VIEW_FILE { copy_shown(); } else { copy(file, crate::gateway::screen_account()); }
    }
    true
}

/// The address of the attachment at place (or with id) `which`, from a message's JSON.
fn url_of(json: &str, which: u64) -> Option<String> {
    let message: serde_json::Value = serde_json::from_str(json).ok()?;
    let all = message.get("attachments")?.as_array()?;
    let one = if which < 10_000 { all.get(which as usize)? }
        else { all.iter().find(|a| a["id"].as_str().and_then(|id| id.parse().ok()) == Some(which))? };
    one.get("url")?.as_str().map(str::to_string)
}

fn fetch(url: &str) -> Option<String> {
    if !crate::direct_download::allowed(url) { return None; }
    let agent = ureq::AgentBuilder::new().https_only(true).redirects(0).timeout(Duration::from_secs(30)).build();
    let answer = agent.get(url).call().ok().filter(|a| a.status() == 200)?;
    let mut bytes = Vec::new();
    answer.into_reader().take(MOST_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MOST_BYTES).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

fn done(file: File, text: String) {
    crate::native::effects(vec![Effect::Copy(text), Effect::Toast("Copied to clipboard!".into())]);
    *COPIED.lock().unwrap_or_else(|e| e.into_inner()) = Some((file, Instant::now()));
    crate::platform_status::redraw();
    std::thread::spawn(|| {
        std::thread::sleep(SHOWN);
        crate::platform_status::redraw();
    });
}

fn copy(file: File, account: Option<u64>) {
    std::thread::spawn(move || {
        let text = crate::message_text::json(account, None, file.0).and_then(|json| url_of(&json, file.1)).and_then(|url| fetch(&url));
        let Some(text) = text else {
            crate::log("CopyFileContents: the file couldn't be fetched");
            return crate::native::effects(vec![Effect::Toast("Couldn't copy the file".into())]);
        };
        done(file, text);
    });
}

/// The opened view's text. Read at the click, on the UI thread: the view that was
/// just drawn still holds it.
fn copy_shown() {
    let (from, len) = *TEXT.lock().unwrap_or_else(|e| e.into_inner());
    if len > MOST_BYTES { return; }
    if let Some(bytes) = safe_read(from, len as usize) { done(VIEW_FILE, String::from_utf8_lossy(&bytes).into_owned()); }
}

/// The preview's state: the file is longer than what is shown.
fn truncated(state: u64) -> bool {
    let word = |at| safe_read(at, 8).and_then(|b| Some(u64::from_le_bytes(b.try_into().ok()?)));
    // 1: the second word is how many bytes are left (0: how many lines).
    word(state) == Some(1) && word(state + 8).is_some_and(|left| left > 0)
}

/// `parent` with `file`'s button as its next child.
unsafe fn with_button(parent: u64, file: File, too_large: bool) -> u64 {
    let copied = COPIED.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|(f, at)| f == file && at.elapsed() < SHOWN);
    let tip = if copied { "Copied!" } else if too_large { "File too large to copy" } else { "Copy File Contents" };
    let rc = if too_large { None } else { click(file) };
    if !too_large && rc.is_none() { return parent; }
    let mut button = panel::new();
    let colour = crate::composer::themed(if too_large { "channel-icon" } else { "interactive-icon-default" }, ui::Color(0.0, 0.0, 0.7, 1.0));
    let over = crate::composer::themed("background-mod-subtle", ui::Color(0.0, 0.0, 0.5, 0.2));
    let style = panel::style(&mut button);
    style.flex_row().center().justify_center().size(24.0, 24.0).radius(6.0).text_color(colour);
    if too_large { style.opacity(0.5); } else { style.pointing_hand(); }
    button = panel::icon(button, crate::menus::icons::COPY, 18.0);
    if !too_large { panel::hovered(&mut button, |s| { s.background(over); }); }
    button = panel::child(button, panel::bubble_over(tip, |strip| { strip.bottom_fraction(1.0).padding_bottom(4.0); }));
    if let Some(rc) = rc { panel::on_click(&mut button, rc, MESSAGES.load(Ordering::Relaxed)); }
    panel::child(parent, button)
}

type Language = unsafe extern "C-unwind" fn(u64, u64) -> u64;

unsafe extern "C-unwind" fn language(footer: u64, context: u64) -> u64 {
    let original: Language = std::mem::transmute(LANGUAGE_WAS.load(Ordering::Relaxed) as usize);
    let footer = match PREVIEWED.get() {
        Some((file, too_large)) => catch_unwind(AssertUnwindSafe(|| with_button(footer, file, too_large))).unwrap_or(footer),
        None => footer,
    };
    original(footer, context)
}

extern "C" fn view_starts(_: u64, registers: *const [u64; 9]) {
    VIEW.set(unsafe { (*registers)[0] });
}

extern "C" fn view_footer(_: u64, registers: *const [u64; 9]) {
    if !ON.load(Ordering::Relaxed) { return; }
    let _ = catch_unwind(|| unsafe {
        let word = |at| safe_read(at, 8).and_then(|b| Some(u64::from_le_bytes(b.try_into().ok()?)));
        // The view's loaded file: its text at +0x18, +0x20, the bytes left at +0x28.
        let Some(file) = word(VIEW.get() + 0x100) else { return };
        let (Some(from), Some(len), Some(left)) = (word(file + 0x18), word(file + 0x20), word(file + 0x28)) else { return };
        *TEXT.lock().unwrap_or_else(|e| e.into_inner()) = (from, len);
        // The probe's saved x0 goes back into the register.
        let footer = registers.cast::<u64>().cast_mut();
        footer.write(with_button(footer.read(), VIEW_FILE, left > 0));
    });
}

type Release = unsafe extern "C-unwind" fn(*mut u8, u64, u64, u64, *mut u8);

/// The opened view's button: its click stops here. Discord's listener calls the
/// view's handler only with a press pending (+0xbe not 2) on a box that takes
/// clicks (+0xa1 not 2), in the bubble phase (0).
unsafe extern "C-unwind" fn release(data: *mut u8, event: u64, phase: u64, window: u64, app: *mut u8) {
    let original: Release = std::mem::transmute(RELEASE_WAS.load(Ordering::Relaxed) as usize);
    let ours = phase as u32 == 0 && {
        let rc = data.add(0x80).cast::<u64>().read();
        CLICKS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|c| c.1 == VIEW_FILE && c.0 == rc)
    };
    if !ours || data.add(0xbe).read() == 2 || data.add(0xa1).read() == 2 { return original(data, event, phase, window, app); }
    data.add(0xbe).write(2);
    // stop_propagation.
    app.add(0x5f0).write(0);
    let rc = data.add(0x80).cast::<u64>().read();
    let _ = catch_unwind(|| pressed(rc));
}

type Preview = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64;

unsafe extern "C-unwind" fn preview(message: u64, place: u64, a: u64, b: u64, state: u64, c: u64, d: u64, e: u64) -> u64 {
    let original: Preview = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    // Read before the call: the builder takes the state over.
    let shown = ON.load(Ordering::Relaxed).then(|| safe_read(state, 16).and_then(|s| <[u8; 16]>::try_from(s).ok())).flatten();
    PREVIEWED.set(shown.map(|s| ((message, place), truncated(s.as_ptr() as u64))));
    let made = original(message, place, a, b, state, c, d, e);
    PREVIEWED.set(None);
    made
}

/// After `panel::install` and `hover_bar::install`, whose delivers take the click.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !panel::ready() || !ui::enabled() { return Err("Vinny's boxes aren't available".into()); }
    if !crate::hover_bar::HOOKED.load(Ordering::Relaxed) { return Err("the hover toolbar isn't hooked".into()); }
    if !crate::cached_messages::found() { return Err("Discord's loaded messages can't be read".into()); }
    row::prepare(m, slide, &[PREVIEW, LANGUAGE, OPENED, RELEASE])?;
    row::prepare(m, slide, &RELIED)?;
    let vtable = m.text_base + slide + VTABLE;
    let shape = safe_read(vtable + 8, 16);
    if shape.as_deref() != Some(&[(DATA_WORDS * 8) as u64, 8].map(u64::to_le_bytes).concat()[..]) {
        return Err("Discord's message type isn't what Vinny knows".into());
    }
    MESSAGES.store(vtable, Ordering::Relaxed);
    for at in [PREVIEW.0, LANGUAGE.0, OPENED.0, FOOTER, RELEASE.0] {
        vinny_hook::points::hookable(m, m.text_base + at)?;
    }
    let at = |offset: u64| (m.text_base + slide + offset) as usize;
    unsafe {
        for (from, to, was) in [(PREVIEW.0, preview as *const () as usize, &ORIGINAL), (LANGUAGE.0, language as *const () as usize, &LANGUAGE_WAS),
            (RELEASE.0, release as *const () as usize, &RELEASE_WAS)] {
            let hook = vinny_hook::inline::install(at(from), to)?;
            was.store(hook.original as u64, Ordering::Relaxed);
            std::mem::forget(hook);
        }
        std::mem::forget(vinny_hook::inline::probe(at(OPENED.0), 0, view_starts)?);
        std::mem::forget(vinny_hook::inline::probe(at(FOOTER), 0, view_footer)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_message_is_a_download_message_nothing_saves() {
        let rc = click((1, 0)).unwrap();
        assert_eq!((click((1, 0)), click((1, 1)) == Some(rc)), (Some(rc), false));
        let data = (rc + 16) as *const u64;
        assert_eq!(unsafe { data.read() }, crate::direct_download::MESSAGE);
        assert_eq!(std::mem::size_of::<[u64; 2 + DATA_WORDS]>(), 0x98);
    }

    #[test]
    fn the_attachment_by_place_or_id() {
        let json = r#"{"attachments":[{"id":"100000","url":"a"},{"id":"200000","url":"b"}]}"#;
        assert_eq!(url_of(json, 1).as_deref(), Some("b"));
        assert_eq!(url_of(json, 200000).as_deref(), Some("b"));
        assert_eq!(url_of(json, 2), None);
    }

    #[test]
    fn only_bytes_left_make_a_file_too_large() {
        let at = |state: [u64; 2]| truncated(state.as_ptr() as u64);
        assert!(at([1, 40]));
        assert!(!at([1, 0]) && !at([0, 12]) && !at([u64::MAX, 40]) && !at([2, 40]));
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let data = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in [PREVIEW, LANGUAGE, OPENED, RELEASE].into_iter().chain(RELIED) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        for at in [PREVIEW.0, LANGUAGE.0, OPENED.0, FOOTER, RELEASE.0] {
            vinny_hook::points::hookable(&m, m.text_base + at).unwrap();
        }
    }
}
