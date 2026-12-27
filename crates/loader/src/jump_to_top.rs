//! JumpToTop (Vencord's jumpToTop): an arrow in the channel header that goes to the channel's
//! first message.
//!
//! Research: `vault/Research/Idle Counter Preview Jump.md`.
//!
//! Stable 2.0.102170 [V]:
//! - [`ITEM`]: the first of the functions that each add their buttons to the header's toolbar, a
//!   `Div`. Its context has the workspace's `Context` (fourth word) and `&channel` (fifth). Vinny
//!   adds its button first, then lets it run.
//! - [`GO`]: `(workspace, channel, message, cx)`, Discord's "go to this message" (`chat_jump.rs`).
//!   The message with the channel's own id is the first one, or there is none that old: either
//!   way Discord shows the top.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use vinny_hook::inline::safe_read;

use crate::composer::{themed, tip_at, GREY, HOVER};
use crate::message_row::Range;
use crate::raw_data::{self, Of};
use crate::settings_page::Element;
use crate::ui;

const ITEM: Range = (0x6f13d40, 0x6f13f70, 0xac07539781caebc8);
const GO: Range = (0x6fc20c4, 0x6fc22d0, 0x4595a8c999b87bc4);

/// The toolbar, as Discord moves it about: a `Div`.
#[repr(C)]
struct Toolbar([u64; 17]);
type Item = unsafe extern "C-unwind" fn(*mut Toolbar, *const [u64; 5]) -> Toolbar;
type Go = unsafe extern "C-unwind" fn(u64, u64, u64, *const [u64; 5]);

static ITEM_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static GO_AT: AtomicU64 = AtomicU64::new(0);
static ON: AtomicBool = AtomicBool::new(false);
/// The headers that have the button: (app, the workspace's `Entity`, the channel). A button's
/// place here is in its action.
static HEADERS: Mutex<Vec<(u64, [u64; 4], u64)>> = Mutex::new(Vec::new());

const TAG: u64 = 0x4a55_4d50_0000_0000;
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// The plugin started or stopped. The header follows at its next draw.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

/// Whether a channel of `kind` whose parent is of `parent` is a post of a forum or media channel.
fn is_post(kind: u64, parent: Option<u64>) -> bool { matches!(kind, 10..=12) && matches!(parent, Some(15 | 16)) }

/// [`is_post`] for a channel in the cache, asked of Discord once. `false` while it isn't known.
fn post(channel: u64) -> bool {
    static KNOWN: Mutex<Option<HashMap<u64, bool>>> = Mutex::new(None);
    if let Some(known) = crate::overlay::lock(&KNOWN).get_or_insert_default().get(&channel) { return *known; }
    let read = |id| raw_data::read(&Of::Channel(id), None).and_then(|c| serde_json::from_str::<serde_json::Value>(&c.pretty()).ok());
    let Some(c) = read(channel) else { return false };
    let kind = c["type"].as_u64().unwrap_or(0);
    let parent = c["parent_id"].as_str().and_then(|p| p.parse().ok()).filter(|_| matches!(kind, 10..=12));
    let parent_kind = match parent { Some(p) => match read(p) { Some(p) => p["type"].as_u64(), None => return false }, None => None };
    let is = is_post(kind, parent_kind);
    crate::overlay::lock(&KNOWN).get_or_insert_default().insert(channel, is);
    is
}

/// The button of this header's place in [`HEADERS`].
unsafe fn place(context: *const [u64; 5]) -> Option<(u64, u64)> {
    let words = |at: u64| safe_read(at, 40).map(|b| std::array::from_fn::<u64, 5, _>(|i| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap())));
    let context = words(context as u64)?;
    let cx = words(context[3])?;
    let channel = crate::overlay::word(context[4])?;
    let header = (cx[0], [cx[1], cx[2], cx[3], cx[4]], channel);
    let mut all = crate::overlay::lock(&HEADERS);
    let at = match all.iter().position(|h| h.1[0] == header.1[0]) {
        Some(at) => { all[at] = header; at }
        None => { all.push(header); all.len() - 1 }
    };
    Some((TAG | at as u64, channel))
}

unsafe fn button(action: u64) -> Element { unsafe {
    const NAME: &str = "vinny-jump-to-top";
    let mut button = ui::div();
    ui::style(&mut button).flex_row().center().justify_center().size(32.0, 32.0).radius(8.0).keep_size();
    ui::add_icon_hovered(&mut button, "icons/ArrowLargeUp.svg", 20.0, themed("interactive-icon-default", GREY), NAME, themed("interactive-icon-hover", GREY));
    if let Some(hover) = ui::hover_style(&mut button) { hover.background(themed("control-icon-only-background-hover", HOVER)); }
    if ui::group(&mut button, NAME) {
        tip_at(&mut button, NAME, |bubble| ui::add_text(bubble, "Jump to top"), false, |over| { over.top(38.0).left(-48.0).right(-48.0).justify_center(); });
    }
    ui::block_mouse(&mut button);
    ui::on_press(&mut button, action);
    ui::finish(button)
} }

unsafe extern "C-unwind" fn item(toolbar: *mut Toolbar, context: *const [u64; 5]) -> Toolbar {
    let original: Item = unsafe { std::mem::transmute(ITEM_ORIGINAL.load(Ordering::Relaxed) as usize) };
    if ON.load(Ordering::Relaxed) && ui::enabled() {
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            let Some((action, channel)) = place(context) else { return };
            if post(channel) { return; }
            // The toolbar is a `Div`: Discord's own items are added to it the same way.
            ui::add_element(&mut *toolbar.cast::<ui::Div>(), button(action));
        }));
    }
    unsafe { original(toolbar, context) }
}

/// The arrow was pressed, with gpui's app.
pub fn clicked(action: u64, app: u64) {
    let done = catch_unwind(AssertUnwindSafe(|| {
        let header = crate::overlay::lock(&HEADERS).get((action & 0xffff) as usize).copied();
        let Some((_, entity, channel)) = header.filter(|h| h.0 == app) else { return Err("the header that was pressed isn't known") };
        let go: Go = unsafe { std::mem::transmute(GO_AT.load(Ordering::Relaxed) as usize) };
        unsafe { crate::question::with_entity(app, entity, &mut |workspace, cx| go(workspace, channel, channel, cx)) }
    }));
    if let Err(why) = done.unwrap_or(Err("Vinny failed")) { crate::log(&format!("JumpToTop: not moved: {why}")); }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [ITEM, GO] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + ITEM.0)?;
    GO_AT.store(m.text_base + slide + GO.0, Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + ITEM.0) as usize, item as *const () as usize)? };
    ITEM_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_forums_posts_have_no_button() {
        assert!(is_post(11, Some(15)) && is_post(11, Some(16)));
        assert!(!is_post(11, Some(0)) && !is_post(0, Some(4)) && !is_post(15, None) && !is_post(11, None));
        assert!(owns(TAG | 2) && !owns(crate::composer::SILENT_TOGGLE) && !crate::preview_message::owns(TAG));
    }

    #[test]
    #[ignore = "needs the installed Discord binary"]
    fn guards_match_the_frozen_build() {
        let build = std::env::var("HOME").unwrap() + "/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord";
        let data: &'static [u8] = Box::leak(std::fs::read(build).unwrap().into_boxed_slice());
        let m = vinny_hook::macho::MachO::parse(data).unwrap();
        for range in [ITEM, GO] { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + ITEM.0).unwrap();
    }
}
