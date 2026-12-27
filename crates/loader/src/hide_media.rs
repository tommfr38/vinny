//! HideMedia (Vencord's hideAttachments): "Hide Media" in a message's hover toolbar; the message's
//! attachments, embeds, stickers and components are then left out, and "Media Hidden" stands there.
//!
//! Research: `vault/Research/Hide Media.md`.
//!
//! Stable 2.0.102170 [V]: a row gets its accessories from functions `(env, column) -> column`, one
//! per kind ([`KINDS`]). For a hidden message Vinny gives the column back as it is, and a forward is
//! drawn without what draws its media ([`FORWARDED`]).
//! "Media Hidden" goes in at the end of the column (`translation_row.rs`).

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::message_row::{self as row, Node, Range, KIT};

const PLUGIN: &str = "HideMedia";
static ON: AtomicBool = AtomicBool::new(false);
static HOOKED: AtomicBool = AtomicBool::new(false);
/// The hidden messages' ids; read from the disk once.
static HIDDEN: Mutex<Option<BTreeSet<u64>>> = Mutex::new(None);
/// Whether a hovered message has media, once its JSON was read.
static MEDIA: Mutex<Option<HashMap<u64, bool>>> = Mutex::new(None);
const MOST: usize = 1024;

fn dir() -> Option<std::path::PathBuf> { if cfg!(test) { None } else { Some(crate::data_dir()?.join("plugin-data")) } }

fn with_hidden<R>(f: impl FnOnce(&mut BTreeSet<u64>) -> R) -> R {
    let mut hidden = crate::overlay::lock(&HIDDEN);
    f(hidden.get_or_insert_with(|| {
        let saved = dir().and_then(|d| crate::native::read_data(&d, PLUGIN));
        saved.as_ref().and_then(|v| v.as_array()).into_iter().flatten().filter_map(|i| i.as_str()?.parse().ok()).collect()
    }))
}

pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on { return; }
    let ids: Vec<u64> = with_hidden(|h| h.iter().copied().collect());
    for id in ids { row::redraw_soon(id); }
}

/// Whether the message's media is hidden now.
fn hidden(id: u64) -> bool { ON.load(Ordering::Relaxed) && HOOKED.load(Ordering::Relaxed) && with_hidden(|h| h.contains(&id)) }

/// Vencord's `hasMedia`, for the message and what it forwards.
fn has_media(json: &str) -> bool {
    let Ok(m) = serde_json::from_str::<serde_json::Value>(json) else { return false };
    let any = |m: &serde_json::Value| ["attachments", "embeds", "sticker_items", "stickers", "components"].iter().any(|k| m[*k].as_array().is_some_and(|a| !a.is_empty()));
    any(&m) || m["message_snapshots"].as_array().is_some_and(|s| s.iter().any(|s| any(&s["message"])))
}

/// Which of the two buttons the hovered message has: `hide` is "Hide Media". While the message
/// draws, so its JSON is read on a thread (Discord's cache lock), and the row is drawn again.
pub fn shows(id: u64, hide: bool) -> bool {
    if !HOOKED.load(Ordering::Relaxed) { return false; }
    if hidden(id) { return !hide; }
    if !hide { return false; }
    let known = crate::overlay::lock(&MEDIA).get_or_insert_default().get(&id).copied();
    // Asked again at each draw without media: a link's embed comes later. One question at a time.
    if known != Some(true) {
        static ASKING: AtomicU64 = AtomicU64::new(0);
        if ASKING.compare_exchange(0, id, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            let account = crate::gateway::screen_account();
            let asked = std::thread::Builder::new().name("vinny-hide-media".into()).spawn(move || {
                let has = std::panic::catch_unwind(|| crate::message_text::json(account, None, id).is_some_and(|j| has_media(&j))).unwrap_or(false);
                {
                    let mut all = crate::overlay::lock(&MEDIA);
                    let all = all.get_or_insert_default();
                    if all.len() >= MOST { all.clear(); }
                    all.insert(id, has);
                }
                ASKING.store(0, Ordering::Relaxed);
                if has { row::redraw_soon(id); }
            });
            if asked.is_err() { ASKING.store(0, Ordering::Relaxed); }
        }
    }
    known == Some(true)
}

/// Either button was pressed.
pub fn pressed(id: u64) {
    let ids: Vec<String> = with_hidden(|h| {
        if !h.remove(&id) { h.insert(id); }
        h.iter().map(|i| i.to_string()).collect()
    });
    if let Some(d) = dir() && crate::native::write_data(&d, PLUGIN, &serde_json::json!(ids)).is_err() { crate::log("HideMedia: the list couldn't be saved"); }
    row::redraw_soon(id);
}

/// "Media Hidden" at the end of the message's column.
///
/// # Safety
/// While the message is drawn, with `column` its box.
pub unsafe fn note(column: u64, id: u64, has_text: bool) -> u64 { unsafe {
    if !hidden(id) { return column; }
    let Some((zoom, scale)) = row::scales() else { return column };
    let muted = crate::theme::colour("text-muted").map_or(crate::ui::Color(0.0, 0.0, 0.6, 1.0), |c| row::colour_of(c, 1.0));
    let mut note = Node::new().px(KIT.text_size, 16.0 * scale).px(KIT.line_height, 22.0 * scale).colour(muted)
        .with(crate::translation_row::ITALIC).text(crate::translation_row::string("Media Hidden"));
    if has_text { note = crate::translation_row::above(note, 8.0 * zoom); }
    Node(column).child(note).0
} }

type Add = unsafe extern "C-unwind" fn(u64, u64) -> u64;
/// Discord's own numbers for these accessories: attachments 4, embeds 6, stickers 9, components 10.
/// Reactions, polls (2) and forwards (0) stay.
const KINDS: [Range; 4] = [
    (0x677c5c4, 0x677c608, 0xb11ad0c30df59e48),
    (0x3d7bfbc, 0x3d7c000, 0xb14ac69cbb1ca445),
    (0x39a9e20, 0x39a9e94, 0xb3fce4c00d260e64),
    (0x39a99d4, 0x39a9ae8, 0x97051c8849a41f68),
];
static ORIGINALS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Whether the row being drawn hides its media.
fn hides_now() -> bool { std::panic::catch_unwind(|| row::drawing_row().is_some_and(|r| hidden(r.message))).unwrap_or(false) }

unsafe extern "C-unwind" fn add<const I: usize>(env: u64, column: u64) -> u64 {
    if hides_now() { return column; }
    let original: Add = unsafe { std::mem::transmute(ORIGINALS[I].load(Ordering::Relaxed) as usize) };
    unsafe { original(env, column) }
}
const ADDS: [Add; 4] = [add::<0>, add::<1>, add::<2>, add::<3>];

type Forwarded = unsafe extern "C-unwind" fn(*const [u64; 8], u64, u64, u64) -> u64;
/// What a forward shows: its text and its media. The second of the `&dyn Any`s it gets (the word at
/// +0x10) holds what draws each of its media, none when null; it is only read during the call.
const FORWARDED: Range = (0x39ff90c, 0x39ffea8, 0xda55b361898e0fab);
static FORWARD: AtomicU64 = AtomicU64::new(0);
const RENDERERS: usize = 2;
const RENDERERS_LEN: usize = 0x1b0;
/// Attachments, embeds, stickers, components.
const RENDERER: [usize; 4] = [0x70, 0x80, 0x90, 0xa0];

unsafe extern "C-unwind" fn forwarded(cx: *const [u64; 8], a: u64, b: u64, c: u64) -> u64 { unsafe {
    let original: Forwarded = std::mem::transmute(FORWARD.load(Ordering::Relaxed) as usize);
    let mut own = *cx;
    let mut renderers = [0u64; RENDERERS_LEN / 8];
    if hides_now() && let Some(b) = vinny_hook::inline::safe_read(own[RENDERERS], RENDERERS_LEN) {
        for (to, from) in renderers.iter_mut().zip(b.chunks_exact(8)) { *to = u64::from_le_bytes(from.try_into().unwrap()); }
        for at in RENDERER { renderers[at / 8] = 0; }
        own[RENDERERS] = renderers.as_ptr() as u64;
    }
    original(&own, a, b, c)
} }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &KINDS)?;
    row::prepare(m, slide, &[FORWARDED])?;
    for range in KINDS.into_iter().chain([FORWARDED]) { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + FORWARDED.0) as usize, forwarded as *const () as usize)? };
    FORWARD.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    for (i, range) in KINDS.into_iter().enumerate() {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, ADDS[i] as *const () as usize)? };
        ORIGINALS[i].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_as_vencord_counts_it() {
        assert!(!has_media(r#"{"content":"a","attachments":[],"embeds":[]}"#));
        for k in ["attachments", "embeds", "sticker_items", "components"] { assert!(has_media(&format!(r#"{{"{k}":[{{}}]}}"#)), "{k}"); }
        assert!(has_media(r#"{"message_snapshots":[{"message":{"embeds":[]}},{"message":{"embeds":[{}]}}]}"#), "a forward's");
        assert!(!has_media("nonsense"));
    }

    #[test]
    fn hidden_until_shown_and_only_while_on() {
        HOOKED.store(true, Ordering::Relaxed);
        set(true);
        pressed(77);
        assert!(hidden(77) && shows(77, false) && !shows(77, true));
        set(false);
        assert!(!hidden(77));
        set(true);
        pressed(77);
        assert!(!hidden(77) && !shows(77, false));
        set(false);
        HOOKED.store(false, Ordering::Relaxed);
    }

    /// Needs the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in KINDS.into_iter().chain([FORWARDED]) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
            vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0));
        }
    }
}
