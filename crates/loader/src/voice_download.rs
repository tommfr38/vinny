//! VoiceDownload (port of Vencord's): a download icon on the voice message player.
//! A click opens the file in the browser, as Vencord's does on desktop.
//! `vault/Research/VoiceDownload.md`.
//!
//! The player's view is rendered by Discord and put in a row with the icon after it.
//! The address is the view's string at +0x50, which starting playback loads [V]; it
//! is used only if it is one of Discord's file addresses, else there is no icon.
#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vinny_hook::inline::safe_read;

use crate::message_row as row;
use crate::message_row::Range;
use crate::name_extras::{self, Colour, Extra, Look};
use crate::settings_page::Element;
use crate::ui;

/// The player's render: `(&mut view, window, cx) -> element` (through x8), no stack arguments [V].
const RENDER: Range = (0x3cc6f8c, 0x3cc7964, 0x2895e17ed80b4784);
/// Not called: starting playback, which reads the address.
const RELIED: [Range; 1] = [(0x3bdc8a0, 0x3bdcd7c, 0x2ec4e3f763a79ce5)];
/// The view's address `String`: pointer and length.
const URL_AT: u64 = 0x58;

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on { crate::platform_status::redraw(); }
}

/// Click tokens: this tag and the address's hash, which finds it in [`URLS`].
const TAG: u64 = 0x564f_4943_0000_0000;
static URLS: Mutex<Option<HashMap<u64, String>>> = Mutex::new(None);

pub fn owns(action: u64) -> bool { action >> 32 == TAG >> 32 }

fn token(url: &str) -> u64 {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    let token = TAG | h.finish() >> 32;
    let mut urls = URLS.lock().unwrap_or_else(|e| e.into_inner());
    let urls = urls.get_or_insert_default();
    // An icon still on screen from before opens nothing until it is drawn again, never another file.
    if urls.len() >= 1024 && !urls.contains_key(&token) { urls.clear(); }
    urls.entry(token).or_insert_with(|| url.to_string());
    token
}
fn url_of(token: u64) -> Option<String> { URLS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&token).cloned() }

pub fn clicked(token: u64, app: u64) {
    if !matches!(crate::overlay::pressed_with(), crate::overlay::Button::Left { .. }) { return; }
    // SAFETY: the App of the event being handed out: the player under it isn't clicked.
    unsafe { ((app + crate::dearrow::PROPAGATE) as *mut u8).write(0) };
    let Some(url) = url_of(token) else { return };
    std::thread::spawn(move || { let _ = std::process::Command::new("/usr/bin/open").arg(url).status(); });
}

const PATH: &str = "M12 2a1 1 0 0 1 1 1v10.59l3.3-3.3a1 1 0 1 1 1.4 1.42l-5 5a1 1 0 0 1-1.4 0l-5-5a1 1 0 1 1 1.4-1.42l3.3 3.3V3a1 1 0 0 1 1-1ZM3 20a1 1 0 1 0 0 2h18a1 1 0 1 0 0-2H3Z";
const SIZE: f32 = 24.0;
const GROUP: &str = "vinny-voice-download";

fn address(view: u64) -> Option<String> {
    let word = |at| Some(u64::from_le_bytes(safe_read(at, 8)?.try_into().ok()?));
    let (from, len) = (word(view + URL_AT)?, word(view + URL_AT + 8)?);
    if !(9..=4096).contains(&len) { return None; }
    let url = String::from_utf8(safe_read(from, len as usize)?).ok()?;
    crate::direct_download::allowed(&url).then_some(url)
}

/// The icon, in its hover colour while the mouse is on it.
unsafe fn icon(url: &str, app: u64) -> ui::Div {
    let mut button = ui::div();
    ui::style(&mut button).size(SIZE, SIZE).keep_size().pointing_hand();
    let picture = |colour| Extra {
        look: Look::Icon { view_box: [0.0, 0.0, 24.0, 24.0], width: SIZE, height: SIZE, paths: vec![(PATH, Colour::Theme(colour))] },
        tooltip: None, gap_before: 0.0, gap_after: 0.0,
    };
    ui::add_div(&mut button, name_extras::build_div(&picture("interactive-icon-default"), app));
    if ui::group(&mut button, GROUP) {
        let mut over = ui::div();
        ui::style(&mut over).absolute().top(0.0).left(0.0).opacity(0.0);
        if let Some(shown) = ui::group_hover_style(&mut over, GROUP) { shown.opacity(1.0); }
        ui::add_div(&mut over, name_extras::build_div(&picture("interactive-icon-active"), app));
        ui::add_div(&mut button, over);
    }
    ui::on_press(&mut button, token(url));
    button
}

type Render = unsafe extern "C-unwind" fn(u64, u64, u64) -> Element;

unsafe extern "C-unwind" fn render(view: u64, window: u64, cx: u64) -> Element {
    let original: Render = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    let player = original(view, window, cx);
    if !ON.load(Ordering::Relaxed) { return player; }
    // `cx` is a Context: the App is its first word. Without that, drawing the icon crashed Discord.
    // Built before the player moves into the row, so a failure still leaves the player.
    let Ok(Some(button)) = catch_unwind(AssertUnwindSafe(|| address(view).map(|url| icon(&url, (cx as *const u64).read())))) else { return player };
    let mut line = ui::div();
    ui::style(&mut line).flex_row().center().gap(8.0);
    ui::add_element(&mut line, player);
    ui::add_div(&mut line, button);
    ui::finish(line)
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !ui::enabled() { return Err("Vinny's boxes aren't available".into()); }
    row::prepare(m, slide, &[RENDER])?;
    row::prepare(m, slide, &RELIED)?;
    name_extras::prepare(m, slide)?;
    vinny_hook::points::hookable(m, m.text_base + RENDER.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + RENDER.0) as usize, render as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_address_has_one_token() {
        let (a, b) = (token("https://cdn.discordapp.com/a.ogg"), token("https://cdn.discordapp.com/b.ogg"));
        assert!(owns(a) && a != b && a == token("https://cdn.discordapp.com/a.ogg"));
        assert!(!owns(0x7a11_0001));
        // The list is emptied on the way: an old icon never opens another file.
        for i in 0..1100 { token(&format!("https://cdn.discordapp.com/{i}.ogg")); }
        assert!(url_of(a).is_none_or(|u| u.ends_with("/a.ogg")) && url_of(b).is_none_or(|u| u.ends_with("/b.ogg")));
        assert!(URLS.lock().unwrap().as_ref().unwrap().len() <= 1024);
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let data = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in [RENDER].into_iter().chain(RELIED) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        vinny_hook::points::hookable(&m, m.text_base + RENDER.0).unwrap();
    }
}
