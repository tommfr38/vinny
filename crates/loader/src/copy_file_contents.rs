//! CopyFileContents (port of Vencord's): a copy button on a text file's preview in
//! the chat. `vault/Research/CopyFileContents.md`.
//!
//! Discord's preview builder is wrapped and its box gets one more row with the
//! button (boxes of the account panel's kind, `panel.rs`). The box's click message
//! is one of Discord's own `MessagesMsg`, the file card's download variant with two
//! strings of Vinny's, so every place a chat button works takes it; `hover_bar.rs`'s
//! delivers hand it to [`pressed`] by its address. It is never freed.
//!
//! The file is fetched whole off the UI thread, from the attachment's address in the
//! message, and only from Discord's two file hosts.
//!
//! Not in the opened view: only the preview in the chat.
#![allow(unsafe_op_in_unsafe_fn)]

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
    if ON.load(Ordering::Relaxed) { copy(file, crate::gateway::screen_account()); }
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

fn copy(file: File, account: Option<u64>) {
    std::thread::spawn(move || {
        let text = crate::message_text::json(account, None, file.0).and_then(|json| url_of(&json, file.1)).and_then(|url| fetch(&url));
        let Some(text) = text else {
            crate::log("CopyFileContents: the file couldn't be fetched");
            return crate::native::effects(vec![Effect::Toast("Couldn't copy the file".into())]);
        };
        crate::native::effects(vec![Effect::Copy(text), Effect::Toast("Copied to clipboard!".into())]);
        *COPIED.lock().unwrap_or_else(|e| e.into_inner()) = Some((file, Instant::now()));
        crate::platform_status::redraw();
        std::thread::sleep(SHOWN);
        crate::platform_status::redraw();
    });
}

/// The preview's state: the file is longer than what is shown.
fn truncated(state: u64) -> bool {
    let word = |at| safe_read(at, 8).and_then(|b| Some(u64::from_le_bytes(b.try_into().ok()?)));
    // 1: the second word is how many bytes are left (0: how many lines).
    word(state) == Some(1) && word(state + 8).is_some_and(|left| left > 0)
}

unsafe fn with_button(preview: u64, file: File, state: u64) -> u64 {
    let too_large = truncated(state);
    let copied = COPIED.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|(f, at)| f == file && at.elapsed() < SHOWN);
    let tip = if copied { "Copied!" } else if too_large { "File too large to copy" } else { "Copy File Contents" };
    let rc = if too_large { None } else { click(file) };
    if !too_large && rc.is_none() { return preview; }
    let mut button = panel::new();
    let colour = crate::composer::themed(if too_large { "channel-icon" } else { "interactive-icon-default" }, ui::Color(0.0, 0.0, 0.7, 1.0));
    let over = crate::composer::themed("background-mod-subtle", ui::Color(0.0, 0.0, 0.5, 0.2));
    let style = panel::style(&mut button);
    style.flex_row().center().justify_center().size(28.0, 28.0).radius(6.0).text_color(colour);
    if too_large { style.opacity(0.5); } else { style.pointing_hand(); }
    button = panel::icon(button, crate::menus::icons::COPY, 18.0);
    if !too_large { panel::hovered(&mut button, |s| { s.background(over); }); }
    button = panel::child(button, panel::bubble_over(tip, |strip| { strip.bottom_fraction(1.0).padding_bottom(4.0); }));
    if let Some(rc) = rc { panel::on_click(&mut button, rc, MESSAGES.load(Ordering::Relaxed)); }
    let mut line = panel::new();
    panel::style(&mut line).flex_row().justify_end().padding_sides(2.0, 8.0);
    line = panel::child(line, button);
    panel::child(preview, line)
}

type Preview = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64;

unsafe extern "C-unwind" fn preview(message: u64, place: u64, a: u64, b: u64, state: u64, c: u64, d: u64, e: u64) -> u64 {
    let original: Preview = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    // Read before the call: the builder takes the state over.
    let on = ON.load(Ordering::Relaxed);
    let left = if on { safe_read(state, 16).and_then(|b| <[u8; 16]>::try_from(b).ok()) } else { None };
    let made = original(message, place, a, b, state, c, d, e);
    let Some(left) = left else { return made };
    catch_unwind(AssertUnwindSafe(|| with_button(made, (message, place), left.as_ptr() as u64))).unwrap_or(made)
}

/// After `panel::install` and `hover_bar::install`, whose delivers take the click.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !panel::ready() || !ui::enabled() { return Err("Vinny's boxes aren't available".into()); }
    if !crate::hover_bar::HOOKED.load(Ordering::Relaxed) { return Err("the hover toolbar isn't hooked".into()); }
    if !crate::cached_messages::found() { return Err("Discord's loaded messages can't be read".into()); }
    row::prepare(m, slide, &[PREVIEW])?;
    row::prepare(m, slide, &RELIED)?;
    let vtable = m.text_base + slide + VTABLE;
    let shape = safe_read(vtable + 8, 16);
    if shape.as_deref() != Some(&[(DATA_WORDS * 8) as u64, 8].map(u64::to_le_bytes).concat()[..]) {
        return Err("Discord's message type isn't what Vinny knows".into());
    }
    MESSAGES.store(vtable, Ordering::Relaxed);
    vinny_hook::points::hookable(m, m.text_base + PREVIEW.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + PREVIEW.0) as usize, preview as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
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
        for range in [PREVIEW].into_iter().chain(RELIED) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        vinny_hook::points::hookable(&m, m.text_base + PREVIEW.0).unwrap();
    }
}
