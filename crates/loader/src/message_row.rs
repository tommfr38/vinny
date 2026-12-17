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
//! Edits: a message's earlier versions (`Look::edits`) are drawn above its
//! text, under the name, dimmed (red once deleted), each with "(edited)", as
//! Vencord's inline edits look. They go into Discord's message box while it
//! is laid out: see "Earlier versions" below. The row's own draw can't place
//! them: what it builds ends up above the whole row, at its left edge.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use vinny_hook::inline::safe_read;


/// What a message should look like (set by MessageLogger).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Deleted, and kept on screen (Vencord's `message.deleted`).
    pub deleted: bool,
    /// "Toggle Deleted Highlight" turned a kept delete's red off (Vencord takes
    /// the `messagelogger-deleted` class off; the message stays deleted).
    pub plain: bool,
    /// Earlier versions of the text, oldest first.
    pub edits: Vec<String>,
}

impl Look {
    /// Drawn as deleted: what Vencord's `.messagelogger-deleted` CSS applies to
    /// (red text, and the hover toolbar's buttons hidden).
    pub fn drawn_deleted(&self) -> bool { self.deleted && !self.plain }
}

/// A deleted message MessageLogger kept, highlighted or not: Up arrow
/// ("edit your last message") passes over it, as Vencord's
/// `getLastEditableMessage` patch (`!m.deleted`). Only real looks count: the
/// research fakes (VINNY_ROW_FAKE_EDITS) are for drawing, never for which
/// message gets edited.
pub fn kept_delete(id: u64) -> bool {
    LOOKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|l| l.get(&id)).is_some_and(|l| l.deleted)
}

/// Drawn as deleted (see [`Look::drawn_deleted`]): the hover toolbar shows none
/// of Discord's buttons, as Vencord's `messageLogger.css`.
pub fn drawn_deleted(id: u64) -> bool {
    let real = LOOKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|l| l.get(&id)).map(Look::drawn_deleted);
    real.unwrap_or_else(|| FAKE.load(Ordering::Relaxed) && fake_deleted(id))
}

static LOOKS: Mutex<Option<HashMap<u64, Look>>> = Mutex::new(None);
pub static HOOKED: AtomicBool = AtomicBool::new(false);

pub fn set(id: u64, look: Look) {
    let was = self::look(id).unwrap_or_default();
    let newly_deleted = look.deleted && !was.deleted;
    // Your own edits made here are drawn by Discord before the gateway's
    // copy reaches the logger, so a new earlier version needs a redraw too.
    let changed = was != look;
    {
        let mut looks = LOOKS.lock().unwrap_or_else(|e| e.into_inner());
        let looks = looks.get_or_insert_with(HashMap::new);
        if look == Look::default() { looks.remove(&id); } else { looks.insert(id, look); }
    }
    if newly_deleted { save_deleted(id); }
    if changed {
        // Its hover toolbar (Discord's buttons, plugins' buttons) follows the look.
        crate::native::hover_changed(Some(id));
        redraw_soon(id);
    }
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
///
/// A row Discord never drew has nothing to redraw: it gets its look when it is
/// drawn. So only drawn rows are sent to the main thread (switching
/// MessageLogger off redraws every kept message, thousands of them).
pub fn redraw_soon(message: u64) {
    if cfg!(test) { return; }
    if !ROWS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|r| r.contains_key(&message)) { return; }
    extern "C" fn on_main(context: *mut u8) {
        let _ = std::panic::catch_unwind(|| {
            let message = context as u64;
            let row = ROWS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|r| r.get(&message).copied());
            if row.is_some_and(|(app, entity)| !crate::settings_page::notify_entity(app, entity)) {
                crate::log("MessageLogger: Discord refused a row redraw");
            }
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

/// Whether MessageLogger was running at the last [`follow`].
static FOLLOWING: AtomicBool = AtomicBool::new(false);

/// Follows MessageLogger being on or off (called from the vinny thread's loop).
/// The deleted messages of earlier runs are only drawn while it runs, and every
/// look goes when it stops: a switched-off plugin leaves Discord as it was (D25).
pub fn follow(running: bool) {
    if FOLLOWING.swap(running, Ordering::Relaxed) == running { return; }
    if running { load_deleted(); } else { forget_all(); }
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

/// Forgets every look and redraws the rows that had one.
pub fn forget_all() {
    let gone = LOOKS.lock().unwrap_or_else(|e| e.into_inner()).take();
    crate::native::hover_changed(None);
    for id in gone.into_iter().flat_map(|l| l.into_keys()) { redraw_soon(id); }
}

pub fn look(id: u64) -> Option<Look> {
    let real = LOOKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|l| l.get(&id).cloned());
    if real.is_none() && FAKE.load(Ordering::Relaxed) {
        // Research (VINNY_ROW_FAKE_EDITS): every row has an earlier version, every third is deleted.
        return Some(Look { deleted: fake_deleted(id), plain: false, edits: vec!["an earlier version".into()] });
    }
    real
}
static FAKE: AtomicBool = AtomicBool::new(false);
fn fake_deleted(id: u64) -> bool { (id >> 22) % 3 == 0 }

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
        if !look.drawn_deleted() { return None; }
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

/// Each earlier text once, kept for good (Discord's text elements borrow it).
fn kept(text: &str) -> &'static str {
    static KEPT: Mutex<Option<std::collections::HashSet<&'static str>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(Default::default);
    if let Some(k) = kept.get(text) { return k; }
    let leaked: &'static str = Box::leak(text.to_string().into_boxed_str());
    kept.insert(leaked);
    leaked
}

fn colour_of(c: u32, scale: f32) -> crate::ui::Color {
    let ch = |shift: u32| ((((c >> shift) & 0xff) as f32 * scale).round() as u32).min(255) << shift;
    let h = crate::colours::Hsla::from_rgba(ch(24) | ch(16) | ch(8) | (c & 0xff));
    crate::ui::Color(h.h, h.s, h.l, h.a)
}

// Earlier versions (Inline Edits). The row's draw doesn't make the name and
// text: it makes Discord's message box (an element of its own), which makes
// avatar, name and text when it is laid out, after the draw (stable 687742):
// its request_layout is `+0x3d3f7cc` (the box in x0; the message id at +0x78,
// again at +0x318). In there the markdown renderer fills each text block's
// box with `Div::children` (`+0x684dadc`) called at `+0x604cccc`; the first
// such call is the message's text, and the earlier versions go into that box
// before its text: under the name, in the text's column, as Vencord has them.

type Element = crate::settings_page::Element;

const BODY_LAYOUT: (u64, u64, u64) = (0x3d3f7cc, 0x3d3f7ec, 0x433306a5be22ecec);
const BOX_ID: [u64; 2] = [0x78, 0x318];
const CHILDREN: (u64, u64, u64) = (0x684dadc, 0x684dafc, 0x25d4859ff9a61c43);
const CHILDREN_RETURN_AT: u64 = 0x604ccd0;
static CHILDREN_RETURN: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The message whose box is being laid out, if it has earlier versions
    /// not drawn yet.
    static LAYING: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

fn read_word(at: u64) -> Option<u64> { safe_read(at, 8).map(|b| u64::from_le_bytes(b[..8].try_into().unwrap())) }

extern "C" fn body_before(_: u64, regs: *const [u64; 9]) {
    let at = unsafe { (*regs)[0] };
    let (a, b) = (read_word(at + BOX_ID[0]), read_word(at + BOX_ID[1]));
    let has_edits = |id: &Option<u64>| id.filter(|&id| look(id).is_some_and(|l| !l.edits.is_empty()));
    if a != b && (has_edits(&a).is_some() || has_edits(&b).is_some()) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log("MessageLogger: a message box's two ids differ; using the one with earlier versions"));
    }
    LAYING.with(|c| c.set(has_edits(&a).or(has_edits(&b))));
}
extern "C" fn body_after(_: u64, _: *const [u64; 9]) { LAYING.with(|c| c.set(None)); }

/// The first text block's box gets the earlier versions before its text.
extern "C" fn block_children(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| unsafe {
        let lr = *(regs as *const u64).sub(1);
        if lr != CHILDREN_RETURN.load(Ordering::Relaxed) { return; }
        let Some(id) = LAYING.with(|c| c.take()) else { return };
        let Some(look) = look(id) else { return };
        if look.edits.is_empty() || !crate::ui::enabled() { return; }
        let parent = &mut *((*regs)[0] as *mut crate::ui::Div);
        let (old_colour, label) = edit_colours(look.drawn_deleted());
        for old in &look.edits { crate::ui::add_element(parent, edit_line(old, old_colour, label)); }
    });
}

/// One earlier version: its text, then "(edited)", on a line of its own in
/// the text box (which flows its children).
unsafe fn edit_line(old: &str, old_colour: crate::ui::Color, label: crate::ui::Color) -> Element {
    let mut line = crate::ui::div();
    crate::ui::style(&mut line).flex_row().items_end().gap(4.0).width_fraction(1.0);
    let mut text = crate::ui::div();
    crate::ui::style(&mut text).text_color(old_colour);
    crate::ui::add_text(&mut text, kept(old));
    crate::ui::add_div(&mut line, text);
    let mut tag = crate::ui::div();
    crate::ui::style(&mut tag).text_color(label).text_size(10.0);
    crate::ui::add_text(&mut tag, "(edited)");
    crate::ui::add_div(&mut line, tag);
    crate::ui::finish(line)
}

/// Vencord's look: earlier versions in the message's colour at 80%
/// brightness (red once deleted), "(edited)" in the muted colour.
fn edit_colours(deleted: bool) -> (crate::ui::Color, crate::ui::Color) {
    let normal = crate::theme::colour("text-default").unwrap_or(0xdbdee1ff);
    let base = if deleted { RED_460 } else { normal };
    let label = crate::theme::colour("text-muted").map_or(crate::ui::Color(0.0, 0.0, 0.6, 1.0), |c| colour_of(c, 1.0));
    (colour_of(base, 0.8), label)
}

fn install_edits(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [BODY_LAYOUT, CHILDREN] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
        vinny_hook::points::hookable(m, m.text_base + range.0)?;
    }
    let at = |o: u64| (m.text_base + slide + o) as usize;
    CHILDREN_RETURN.store(m.text_base + slide + CHILDREN_RETURN_AT, Ordering::Relaxed);
    unsafe {
        std::mem::forget(vinny_hook::inline::around(at(BODY_LAYOUT.0), 209, body_before, body_after)?);
        std::mem::forget(vinny_hook::inline::probe(at(CHILDREN.0), 211, block_children)?);
    }
    Ok(())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [ROW] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
        vinny_hook::points::hookable(m, m.text_base + range.0)?;
    }
    let hook = unsafe { vinny_hook::inline::around((m.text_base + slide + ROW.0) as usize, 0, before, after)? };
    std::mem::forget(hook);
    FAKE.store(std::env::var_os("VINNY_ROW_FAKE_EDITS").is_some(), Ordering::Relaxed);
    match install_edits(m, slide) {
        Ok(()) => crate::log("hooked message boxes: MessageLogger can show earlier versions"),
        Err(e) => crate::log(&format!("MessageLogger: earlier versions won't be shown: {e}")),
    }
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
        set(7, Look { deleted: true, plain: false, edits: vec!["a".into()] });
        assert_eq!(look(7).map(|l| l.deleted), Some(true));
        set(7, Look::default());
        assert_eq!(look(7), None, "a plain look is forgotten");
    }

    #[test]
    fn a_kept_delete_stays_one_with_its_highlight_off() {
        set(8, Look { deleted: true, plain: false, edits: vec![] });
        assert!(kept_delete(8) && drawn_deleted(8));
        set(8, Look { deleted: true, plain: true, edits: vec![] });
        assert!(kept_delete(8), "Up arrow still passes over it");
        assert!(!drawn_deleted(8), "the toolbar and the red come back");
        set(8, Look::default());
        assert!(!kept_delete(8) && !drawn_deleted(8), "cleared: an ordinary message again");
        set(9, Look { deleted: false, plain: false, edits: vec!["old".into()] });
        assert!(!kept_delete(9) && !drawn_deleted(9), "an edited message is neither");
    }
}
