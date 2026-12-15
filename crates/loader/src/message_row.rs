//! How a message row looks, for MessageLogger: a deleted message is drawn in
//! Discord's danger colour, like Vencord's "Red text" delete style.
//!
//! Measured on stable 687742: each message is its own row view, drawn by
//! `+0x3bdb734` (`x0` = the row, its message id at `+0x88`). A row is drawn
//! again when its message changes or the mouse moves over it. Vinny runs code
//! around that function: while a deleted message's row is drawn, the theme
//! colours Vencord's CSS changes for `.messagelogger-deleted` hold red, and
//! they are put back as soon as the row is done.
//!
//! Deleted messages stay in Discord's cache (`cache.sqlite`) as they were, so
//! after a restart Discord shows them again: Vinny keeps their IDs (IDs only,
//! never text) in `deleted-messages.json` and draws them red again.
//!
//! Edits: Vinny knows each message's earlier versions (`Look::edits`) but does
//! not draw them yet. Where they belong, between the name and the text, is
//! inside an element Discord builds outside the row's draw. What was tried on
//! stable 687742, and where each attempt drew the lines:
//! - the row's draw result (`+0x3d41328`, x8): above the whole row, at its left edge;
//! - its two children, pushed by `+0x684d5f8` from `+0x3d42734` (the row with
//!   gutter, name and text) and by `+0x684da60` from `+0x3d42784` (what comes
//!   under it): above the row, and under it;
//! - `+0x3d1e188` (wraps `+0x3d13d60`, which calls the "(edited)" label's
//!   `+0x3c3238c`): inside the gutter's hover timestamp, and only for rows
//!   without a name.
//!
//! While a row draws, the only pushes (`+0x687f304`, `+0x687fb8c`) are those
//! two. Name and text are put in later, from the 16-byte value `+0x54501a4`
//! returns at `+0x3d155ac`.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use vinny_hook::inline::safe_read;


/// What a message should look like (set by MessageLogger).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub deleted: bool,
    /// Earlier versions of the text, oldest first.
    pub edits: Vec<String>,
}

static LOOKS: Mutex<Option<HashMap<u64, Look>>> = Mutex::new(None);
pub static HOOKED: AtomicBool = AtomicBool::new(false);

pub fn set(id: u64, look: Look) {
    let was = self::look(id).unwrap_or_default();
    let newly_deleted = look.deleted && !was.deleted;
    let changed = was.deleted != look.deleted;
    {
        let mut looks = LOOKS.lock().unwrap_or_else(|e| e.into_inner());
        let looks = looks.get_or_insert_with(HashMap::new);
        if look == Look::default() { looks.remove(&id); } else { looks.insert(id, look); }
    }
    if newly_deleted { save_deleted(id); }
    if changed { redraw_soon(id); }
}

/// Each message's row view as it last drew: (App, entity id). The row draw
/// gets its Context in x2, which starts (&mut App, entity id, ..), as the
/// composer's does (stable 687742).
static ROWS: Mutex<Option<HashMap<u64, (u64, u64)>>> = Mutex::new(None);

fn remember_row(message: u64, cx: u64) {
    let Some(b) = safe_read(cx, 16) else { return };
    let app = u64::from_le_bytes(b[0..8].try_into().unwrap());
    let entity = u64::from_le_bytes(b[8..16].try_into().unwrap());
    // An entity id: an odd version in the low half, a small slot above it.
    if entity & 1 == 0 || entity >> 48 != 0 || app == 0 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log(&format!("MessageLogger: a row's Context doesn't look like one (entity {entity:#x})")));
        return;
    }
    let mut rows = ROWS.lock().unwrap_or_else(|e| e.into_inner());
    let rows = rows.get_or_insert_with(HashMap::new);
    if rows.len() > 4096 { rows.clear(); }
    rows.insert(message, (app, entity));
}

#[link(name = "System")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
}

/// A message's look changed (on the gateway's thread): its row is drawn again.
/// Discord doesn't redraw it by itself, as the text it keeps is unchanged. The
/// view is marked changed on the main thread, where Discord's App lives.
fn redraw_soon(message: u64) {
    if cfg!(test) { return; }
    extern "C" fn on_main(context: *mut u8) {
        let _ = std::panic::catch_unwind(|| {
            let message = context as u64;
            let row = ROWS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|r| r.get(&message).copied());
            let done = row.is_some_and(|(app, entity)| crate::settings_page::notify_entity(app, entity));
            if !done { crate::log(&format!("MessageLogger: no row to redraw ({})", if row.is_some() { "notify refused" } else { "row never drawn" })); }
        });
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, message as usize as *mut u8, on_main) };
}

/// How many deleted messages Vinny remembers across restarts.
const KEEP_DELETED: usize = 20_000;

fn deleted_path() -> Option<std::path::PathBuf> {
    if cfg!(test) { return None; }
    Some(crate::data_dir()?.join("deleted-messages.json"))
}

fn read_deleted(path: &std::path::Path) -> Vec<u64> {
    let Ok(bytes) = std::fs::read(path) else { return vec![] };
    let ids: Vec<String> = serde_json::from_slice(&bytes).unwrap_or_default();
    ids.iter().filter_map(|i| i.parse().ok()).collect()
}

/// Remembers a deleted message's ID (the newest [`KEEP_DELETED`]).
fn save_deleted(id: u64) {
    let Some(path) = deleted_path() else { return };
    let mut ids = read_deleted(&path);
    if ids.contains(&id) { return; }
    ids.push(id);
    let skip = ids.len().saturating_sub(KEEP_DELETED);
    let text: Vec<String> = ids[skip..].iter().map(|i| i.to_string()).collect();
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let ok = serde_json::to_vec(&text).ok().and_then(|b| std::fs::write(&tmp, b).ok()).and_then(|_| std::fs::rename(&tmp, &path).ok());
    if ok.is_none() { crate::log("MessageLogger: couldn't save deleted-messages.json"); }
}

/// The deleted messages of earlier runs are drawn red again.
fn load_deleted() {
    let Some(path) = deleted_path() else { return };
    let ids = read_deleted(&path);
    let mut looks = LOOKS.lock().unwrap_or_else(|e| e.into_inner());
    let looks = looks.get_or_insert_with(HashMap::new);
    for id in &ids { looks.entry(*id).or_default().deleted = true; }
    crate::log(&format!("MessageLogger: {} deleted messages remembered", ids.len()));
}

pub fn forget_all() { *LOOKS.lock().unwrap_or_else(|e| e.into_inner()) = None; }

pub fn look(id: u64) -> Option<Look> {
    LOOKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&id).cloned()
}

/// Discord's row draw for stable 687742: (start, end, FNV of its code).
const ROW: (u64, u64, u64) = (0x3bdb734, 0x3bdbd44, 0xd1a2f1cc033139c7);
const MESSAGE_ID: u64 = 0x88;

/// Vencord's deleteStyleText.css: these colours turn red in a deleted message.
/// `None` is the danger colour; the others Vencord gives `--red-460`. Vencord
/// also turns `--text-muted` red; in Phoenix the day divider ("15 December")
/// is drawn inside the first row of a day with that colour, so Vinny leaves it.
const RED_460: u32 = 0xbe35_35ff;
const DELETED: &[(&str, Option<u32>)] = &[
    ("text-default", None),
    ("interactive-icon-default", None),
    ("text-link", Some(RED_460)),
    ("text-strong", Some(RED_460)),
];

thread_local! {
    /// For each row being drawn (rows can nest): its message, and the colours
    /// to put back when it is done.
    static SAVED: RefCell<Vec<(Option<u64>, Vec<(*mut u32, u32)>)>> = const { RefCell::new(Vec::new()) };
}

fn message_id(regs: &[u64; 9]) -> Option<u64> {
    let b = safe_read(regs[0].checked_add(MESSAGE_ID)?, 8)?;
    Some(u64::from_le_bytes(b.try_into().ok()?))
}

extern "C" fn before(_: u64, regs: *const [u64; 9]) {
    let id = message_id(unsafe { &*regs });
    if let Some(id) = id { remember_row(id, unsafe { (*regs)[2] }); }
    let saved = std::panic::catch_unwind(|| {
        let look = id.and_then(look)?;
        if !look.deleted { return None; }
        let danger = crate::theme::colour("status-danger")?;
        let wanted: Vec<(&str, u32)> = DELETED.iter().map(|(n, c)| (*n, c.unwrap_or(danger))).collect();
        Some(crate::theme::swap(&wanted))
    }).ok().flatten().unwrap_or_default();
    SAVED.with(|s| s.borrow_mut().push((id, saved)));
    BOXES.with(|b| b.set(0));
}

/// The message of the row being drawn now.
fn drawing() -> Option<u64> { SAVED.with(|s| s.borrow().last().and_then(|r| r.0)) }

thread_local! {
    /// Research (VINNY_ROW_MAP): boxes made so far in the row being drawn.
    static BOXES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Research (VINNY_ROW_MAP), stable 687742: Div → AnyElement (`+0x6b78320`).
/// While a row with earlier versions draws, the k-th box Discord finishes gets
/// a border of the k-th colour (1 px for k < 8, 2 px up to 15, ...), and the
/// log says (k, where it was finished). Offsets only, no text.
const INTO_ANY: u64 = 0x6b78320;

extern "C" fn map_box(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| unsafe {
        let Some(id) = drawing() else { return };
        if look(id).is_none_or(|l| l.edits.is_empty()) { return; }
        let k = BOXES.with(|b| { let k = b.get(); b.set(k + 1); k });
        if k >= 32 { return; }
        const PALETTE: [crate::ui::Color; 8] = [
            crate::ui::Color(0.0, 1.0, 0.5, 1.0), crate::ui::Color(0.33, 1.0, 0.5, 1.0), crate::ui::Color(0.66, 1.0, 0.5, 1.0),
            crate::ui::Color(0.16, 1.0, 0.5, 1.0), crate::ui::Color(0.83, 1.0, 0.5, 1.0), crate::ui::Color(0.5, 1.0, 0.5, 1.0),
            crate::ui::Color(0.08, 1.0, 0.5, 1.0), crate::ui::Color(0.0, 0.0, 1.0, 1.0),
        ];
        let div = (*regs)[0] as *mut crate::ui::Div;
        crate::ui::style(&mut *div).border(1.0 + (k / 8) as f32, PALETTE[(k % 8) as usize]);
        static LINES: AtomicU64 = AtomicU64::new(0);
        if LINES.fetch_add(1, Ordering::Relaxed) < 120 {
            let lr = *(regs as *const u64).sub(1);
            crate::log(&format!("row map: box {k} (colour {}, {} px) from {}", k % 8, 1 + k / 8,
                crate::image_offset(lr).map_or("?".into(), |o| format!("+{o:#x}"))));
        }
    });
}

extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        if let Some((_, saved)) = SAVED.with(|s| s.borrow_mut().pop()) { crate::theme::restore(&saved); }
    });
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    load_deleted();
    for range in [ROW] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
        vinny_hook::points::hookable(m, m.text_base + range.0)?;
    }
    let hook = unsafe { vinny_hook::inline::around((m.text_base + slide + ROW.0) as usize, 0, before, after)? };
    std::mem::forget(hook);
    if std::env::var_os("VINNY_ROW_MAP").is_some() {
        vinny_hook::points::hookable(m, m.text_base + INTO_ANY)?;
        let hook = unsafe { vinny_hook::inline::probe((m.text_base + slide + INTO_ANY) as usize, 207, map_box)? };
        std::mem::forget(hook);
        crate::log("row map: on (research)");
    }
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_are_kept_by_id() {
        set(7, Look { deleted: true, edits: vec!["a".into()] });
        assert_eq!(look(7).map(|l| l.deleted), Some(true));
        set(7, Look::default());
        assert_eq!(look(7), None, "a plain look is forgotten");
    }
}
