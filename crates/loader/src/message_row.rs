//! How a message row looks, for MessageLogger: a deleted message is drawn in
//! Discord's danger colour, like Vencord's "Red text" delete style.
//!
//! Stable 2.0.102170 (`vault/Research/Port 989 Rows.md`; what and why:
//! `Port Rows.md`; first measured on 687742):
//! each message is its own row view, drawn by `+0x39491c4` (`x0` = the row, its
//! message id at `+0x88`). A row is drawn again when its message changes or the
//! mouse moves over it. Vinny runs code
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
//! Vencord's inline edits look. They go into Discord's own message column just
//! before Discord adds the text to it: see "Earlier versions" below. The row's
//! own draw can't place them: what it builds ends up above the whole row, at
//! its left edge.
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
    /// Ids of its attachments marked deleted (drawn gray until hovered).
    pub gone: Vec<u64>,
    /// Where they are in its attachment list (Discord's tiles are named by place).
    pub gone_at: Vec<u32>,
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
    real_look(id).is_some_and(|l| l.deleted)
}

/// Drawn as deleted (see [`Look::drawn_deleted`]): the hover toolbar shows none
/// of Discord's buttons, as Vencord's `messageLogger.css`.
pub fn drawn_deleted(id: u64) -> bool {
    let real = real_look(id).map(|l| l.drawn_deleted());
    real.unwrap_or_else(|| FAKE.load(Ordering::Relaxed) && fake_deleted(id))
}

/// Looks by (account, message): with several accounts signed in, each one's
/// client has its own copy of a shared chat, and MessageLogger decides for
/// each (Ignore Self). Account 0: drawn for any account (deleted messages of
/// earlier runs, kept by id only, and looks set before any account was known).
static LOOKS: Mutex<Option<HashMap<(u64, u64), Look>>> = Mutex::new(None);
/// Whether any look is deleted, kept in step with `LOOKS` under its lock.
static ANY_DELETED: AtomicBool = AtomicBool::new(false);

/// Whether any message could be drawn deleted now: a first test, with no
/// lock, for code that runs on every paint (`deleted_media`'s emoji).
pub fn any_deleted() -> bool {
    ANY_DELETED.load(Ordering::Relaxed) || FAKE.load(Ordering::Relaxed)
}
pub static HOOKED: AtomicBool = AtomicBool::new(false);

/// `id`'s look for the account on screen, else for any account.
fn real_look(id: u64) -> Option<Look> {
    let screen = crate::gateway::screen_account().unwrap_or(0);
    let looks = LOOKS.lock().unwrap_or_else(|e| e.into_inner());
    pick_look(looks.as_ref()?, screen, id)
}

fn pick_look(looks: &HashMap<(u64, u64), Look>, screen: u64, id: u64) -> Option<Look> {
    looks.get(&(screen, id)).or_else(|| looks.get(&(0, id))).cloned()
}

/// `id`'s look for `account` (0: any), as it is kept.
fn kept_look(account: u64, id: u64) -> Option<Look> {
    LOOKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|l| l.get(&(account, id)).cloned())
}

/// `account`'s look of `id` (none: for any account).
pub fn set(account: Option<u64>, id: u64, look: Look) {
    let account = account.unwrap_or(0);
    let was = kept_look(account, id).or_else(|| kept_look(0, id)).unwrap_or_default();
    let newly_deleted = look.deleted && !was.deleted;
    // Its media fades to gray (Vencord's 150 ms transition when the class goes on).
    // So does an attachment an edit just took away (it keeps its place, so the
    // boxes already gray keep their fades).
    let gone_more = look.gone_at.iter().any(|at| !was.gone_at.contains(at));
    if (look.drawn_deleted() && !was.drawn_deleted()) || gone_more { crate::deleted_media::turned_gray(id); }
    // Your own edits made here are drawn by Discord before the gateway's
    // copy reaches the logger, so a new earlier version needs a redraw too.
    let changed = was != look;
    {
        let mut looks = LOOKS.lock().unwrap_or_else(|e| e.into_inner());
        let looks = looks.get_or_insert_with(HashMap::new);
        // What the logger says now about this message replaces an earlier
        // run's "deleted" (kept by id only).
        looks.remove(&(0, id));
        if look == Look::default() { looks.remove(&(account, id)); } else { looks.insert((account, id), look); }
        ANY_DELETED.store(looks.values().any(|l| l.deleted), Ordering::Relaxed);
    }
    if newly_deleted { save_deleted(id); }
    if changed {
        // Its hover toolbar (Discord's buttons, plugins' buttons) follows the look.
        crate::native::hover_changed(Some(id));
        redraw_soon(id);
    }
}

/// `account`'s kept message `id` is being taken out of Discord (`forget.rs`): its look
/// goes once Discord has faded it out. Taken off first, the message would turn back
/// to a normal one, with Discord's whole toolbar, for the moment before it goes.
pub fn leaving(account: Option<u64>, id: u64) {
    /// The drop waits 20 ms on its own thread; Discord's fade is shorter than the rest.
    const GONE: std::time::Duration = std::time::Duration::from_millis(600);
    let was = kept_look(account.unwrap_or(0), id).or_else(|| kept_look(0, id));
    let late = dispatch2::DispatchTime::try_from(GONE).is_ok_and(|when| {
        let was = was.clone();
        !cfg!(test) && dispatch2::DispatchQueue::main().after(when, move || {
            let _ = std::panic::catch_unwind(|| left(account, id, was));
        }).is_ok()
    });
    if !late { left(account, id, was); }
}

/// Takes the look off, unless it isn't the one from before any more.
fn left(account: Option<u64>, id: u64, was: Option<Look>) {
    let now = kept_look(account.unwrap_or(0), id).or_else(|| kept_look(0, id));
    if now == was { set(account, id, Look::default()); }
}

/// Each message's row view as it last drew: (App, entity id). The row draw
/// gets its Context in x2, which starts (&mut App, entity id, ..), as the
/// composer's does (stable 2.0.102170).
static ROWS: Mutex<Option<HashMap<u64, (u64, u64)>>> = Mutex::new(None);

fn remember_row(message: u64, cx: u64) -> Option<u64> {
    let b = safe_read(cx, 16)?;
    let app = u64::from_le_bytes(b[0..8].try_into().unwrap());
    let entity = u64::from_le_bytes(b[8..16].try_into().unwrap());
    // An entity id: an odd version in the low half, a small slot above it.
    if entity & 1 == 0 || entity >> 48 != 0 || app == 0 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log(&format!("message rows: a row's Context doesn't look like one (entity {entity:#x})")));
        return None;
    }
    let mut rows = ROWS.lock().unwrap_or_else(|e| e.into_inner());
    let rows = rows.get_or_insert_with(HashMap::new);
    let mut by_entity = BY_ENTITY.lock().unwrap_or_else(|e| e.into_inner());
    let by_entity = by_entity.get_or_insert_with(HashMap::new);
    if rows.len() > 4096 { rows.clear(); by_entity.clear(); }
    // The view this message had before, if it still shows this message, no longer does.
    if let Some((_, old)) = rows.insert(message, (app, entity)) && old != entity && by_entity.get(&old) == Some(&message) {
        by_entity.remove(&old);
    }
    by_entity.insert(entity, message);
    let mut last = LAST_DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    last.retain(|r| r.0 != message);
    last.insert(0, (message, app, entity));
    last.truncate(8);
    Some(entity)
}

/// The rows drawn last, newest first.
static LAST_DRAWN: Mutex<Vec<(u64, u64, u64)>> = Mutex::new(Vec::new());

/// The message, App and view (entity id) of the rows drawn last, newest first.
pub(crate) fn last_drawn() -> Vec<(u64, u64, u64)> { LAST_DRAWN.lock().unwrap_or_else(|e| e.into_inner()).clone() }

/// The other way round: each row view's message (the view is reused for
/// another message as the chat scrolls, so the last draw wins).
static BY_ENTITY: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);

/// The message a row view (entity id) last drew, and its App.
pub fn row_message(entity: u64) -> Option<(u64, u64)> {
    let message = *BY_ENTITY.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&entity)?;
    let (app, now) = *ROWS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&message)?;
    (now == entity).then_some((message, app))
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
            // Its cached child views (the reaction bar) replay unless the window is refreshed.
            if let Some((app, _)) = row { crate::window_refresh::soon(app); }
            if row.is_some_and(|(app, entity)| !crate::settings_page::notify_entity(app, entity)) {
                crate::log("message rows: Discord refused a row redraw");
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
    for id in &ids { looks.entry((0, *id)).or_default().deleted = true; }
    ANY_DELETED.store(looks.values().any(|l| l.deleted), Ordering::Relaxed);
    crate::log(&format!("MessageLogger: {} deleted messages remembered", ids.len()));
}

/// Forgets every look and redraws the rows that had one.
pub fn forget_all() {
    let gone = {
        let mut looks = LOOKS.lock().unwrap_or_else(|e| e.into_inner());
        ANY_DELETED.store(false, Ordering::Relaxed);
        looks.take()
    };
    crate::native::hover_changed(None);
    let mut ids: Vec<u64> = gone.into_iter().flat_map(|l| l.into_keys()).map(|(_, id)| id).collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids { redraw_soon(id); }
}

/// How `id` is drawn now: its look for the account on screen.
pub fn look(id: u64) -> Option<Look> {
    let real = real_look(id);
    if real.is_none() && FAKE.load(Ordering::Relaxed) {
        // Research (VINNY_ROW_FAKE_EDITS): every row has an earlier version, every third is deleted.
        return Some(Look { deleted: fake_deleted(id), plain: false, edits: vec!["an earlier version".into()], gone: vec![], gone_at: vec![] });
    }
    real
}
static FAKE: AtomicBool = AtomicBool::new(false);
fn fake_deleted(id: u64) -> bool { (id >> 22) % 3 == 0 }

/// Discord's row draw for stable 2.0.102170: (start, end, FNV of its code).
const ROW: (u64, u64, u64) = (0x39491c4, 0x3949c1c, 0x8c390bdee95530ba);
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
    static SAVED: RefCell<Vec<(Option<u64>, crate::theme::Swapped)>> = const { RefCell::new(Vec::new()) };
    /// For each row being drawn: which it is, if its Context was read.
    static ROW_NOW: RefCell<Vec<Option<Row>>> = const { RefCell::new(Vec::new()) };
}

/// A row view while it draws: its message, its entity id, and where the view is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Row { pub message: u64, pub entity: u64, pub view: u64 }

/// The row being drawn now (Discord's UI thread).
pub(crate) fn drawing_row() -> Option<Row> { ROW_NOW.with(|r| r.borrow().last().copied().flatten()) }

/// The row views drawn so far: (message, App, entity id).
pub(crate) fn drawn_rows() -> Vec<(u64, u64, u64)> {
    ROWS.lock().unwrap_or_else(|e| e.into_inner()).iter().flatten().map(|(m, r)| (*m, r.0, r.1)).collect()
}

/// Discord's App, once a row was drawn.
pub(crate) fn any_app() -> Option<u64> {
    ROWS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.values().next().map(|r| r.0)
}

fn message_id(regs: &[u64; 9]) -> Option<u64> {
    let b = safe_read(regs[0].checked_add(MESSAGE_ID)?, 8)?;
    Some(u64::from_le_bytes(b.try_into().ok()?))
}

extern "C" fn before(_: u64, regs: *const [u64; 9]) {
    let id = message_id(unsafe { &*regs });
    let entity = id.and_then(|id| remember_row(id, unsafe { (*regs)[2] }));
    let row = id.zip(entity).map(|(message, entity)| Row { message, entity, view: unsafe { (*regs)[0] } });
    ROW_NOW.with(|r| r.borrow_mut().push(row));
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

/// Research (VINNY_ROW_MAP), stable 2.0.102170: Div → AnyElement.
/// While a row with earlier versions draws, the k-th box Discord finishes gets
/// a border of the k-th colour (1 px for k < 8, 2 px up to 15, ...), and the
/// log says (k, where it was finished). Offsets only, no text.
const INTO_ANY: (u64, u64, u64) = (0xaa696f4, 0xaa69904, 0x8aac5befd2698fe9);

extern "C" fn map_box(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| unsafe {
        // The border is set by Discord's own style code, known only if `ui` is on.
        if !crate::ui::enabled() { return; }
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
        ROW_NOW.with(|r| r.borrow_mut().pop());
        // Dropped, its colours are back.
        drop(SAVED.with(|s| s.borrow_mut().pop()));
    });
}

/// Each earlier text once, kept for good (Discord's boxes borrow it).
pub(crate) fn kept(text: &str) -> &'static str {
    static KEPT: Mutex<Option<std::collections::HashSet<&'static str>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(Default::default);
    if let Some(k) = kept.get(text) { return k; }
    let leaked: &'static str = Box::leak(text.to_string().into_boxed_str());
    kept.insert(leaked);
    leaked
}

pub(crate) fn colour_of(c: u32, scale: f32) -> crate::ui::Color {
    let ch = |shift: u32| ((((c >> shift) & 0xff) as f32 * scale).round() as u32).min(255) << shift;
    let h = crate::colours::Hsla::from_rgba(ch(24) | ch(16) | ch(8) | (c & 0xff));
    crate::ui::Color(h.h, h.s, h.l, h.a)
}

// Earlier versions (Inline Edits), stable 2.0.102170 (`Port 989 Rows.md`, section 3).
//
// Inside the row's draw, Discord's row renderer builds an ordinary message as a
// column: name, then text. One function adds the text to that column:
// `+0x6697044 (column, &args) -> column`, called from one place. Vinny replaces
// it: a message with earlier versions gets one line for each added to the
// column, then Discord's function runs and adds the text under them. A message
// without any goes straight to Discord's function.
//
// The column and everything in it are `leyline` boxes (Discord's UI kit): one
// pointer each, an `Rc`, moved into and out of every function here. The lines
// are built by Discord's own functions, with the ones it gives its own text and
// its own "(edited)" mark, so size, zoom and font scale are Discord's.

/// A function of this build: where it starts and ends, and its code's FNV-1a.
pub(crate) type Range = (u64, u64, u64);

/// What the earlier versions, and a translation (`translation_row`), are built with. Unless said otherwise a function takes a box
/// and gives it back.
pub(crate) struct Kit {
    /// (column, &[`Args`]) -> column: adds the message's text. Replaced.
    content: Range,
    /// () -> an empty box.
    pub(crate) new: Range,
    /// (box, child box) -> box.
    pub(crate) child: Range,
    /// (box, &SharedString) -> box: adds a text, moved in.
    pub(crate) text: Range,
    /// (&SharedString) -> its copy, through x8. Used as Discord does, only for
    /// the counted kind (first byte 0x19); the others are copied as they are.
    copy_string: Range,
    pub(crate) flex: Range,
    pub(crate) column: Range,
    pub(crate) wrap: Range,
    items_end: Range,
    pub(crate) full_width: Range,
    /// min-width 0: without it a long text wouldn't wrap in a flex row.
    pub(crate) can_shrink: Range,
    /// flex: none.
    pub(crate) flex_none: Range,
    /// (box, px) -> box, each of these.
    pub(crate) weight: Range,
    pub(crate) text_size: Range,
    pub(crate) line_height: Range,
    pub(crate) margin_left: Range,
    /// (box, &[h, s, l, a]) -> box.
    colour: Range,
    /// () -> &f32 (null once its thread ends): the zoom, and the chat font scale.
    zoom: Range,
    font_scale: Range,
    /// () -> whether the font scale is off here.
    font_fixed: Range,
    /// Not called, but relied on.
    relied: &'static [Range],
}

/// Stable 2.0.102170.
pub(crate) static KIT: Kit = Kit {
    content: (0x6697044, 0x6697548, 0xe24b15a74371c942),
    new: (0x9cec8a0, 0x9cec99c, 0x5f033a997332c4b7),
    child: (0x916c898, 0x916c918, 0x7d21ba11a1977277),
    text: (0x7f045d4, 0x7f04624, 0x6d92d0b9e5c91e0d),
    copy_string: (0xed7e420, 0xed7e4a0, 0x2824a157915f8df2),
    flex: (0x929c670, 0x929c6c0, 0xe4173b4b9da3a0d3),
    column: (0x929c98c, 0x929c9dc, 0x0104e1ce28713ad2),
    wrap: (0x929ca88, 0x929cad8, 0xed060d6b0da19585),
    items_end: (0x7f7a968, 0x7f7a9b8, 0xb61e07e897233bb1),
    full_width: (0x929c894, 0x929c8e8, 0x4781acbadef8a8c5),
    can_shrink: (0x7f7a854, 0x7f7a8a0, 0xf685b76023cecf50),
    flex_none: (0x929c720, 0x929c790, 0x25b73f6a523cc632),
    weight: (0x7f7a4fc, 0x7f7a55c, 0x432b5a4f49453749),
    text_size: (0x7f36800, 0x7f3685c, 0x785532d0e75135cd),
    line_height: (0x7f36494, 0x7f364f4, 0xde425ae236985287),
    margin_left: (0x7f364f4, 0x7f36554, 0x685180144a923250),
    colour: (0x91cff18, 0x91cff74, 0x72ae5cf6d28818c2),
    zoom: (0x6a0b304, 0x6a0b324, 0xbbc0db8c60219b24),
    font_scale: (0x6a0b2e4, 0x6a0b304, 0xb6c0fa56b51a1de4),
    font_fixed: (0xa728418, 0xa728424, 0xe2f785e2584948c5),
    relied: &[
        (0x66d5784, 0x66d5a24, 0x5085e6ca0873d58f), // the only caller: lays out the args
        (0x674fd74, 0x6753124, 0xc6e2322df17b85e4), // the row renderer: the column, the header, the mark
        (0x6699c58, 0x6699d38, 0x10fb9f42ee2271d1), // what it does to the column: padding only
        (0x6699d38, 0x6699e0c, 0x7f5c4f7cd57dc7ab),
        (0x6699e0c, 0x6699ef4, 0x2c8c39aba910c110),
        (0x6699ef4, 0x6699f7c, 0xfc36bca7f944d266),
        (0x6699f7c, 0x6699ff0, 0x328d9aa3067cdd60),
        (0x66a0204, 0x66a0284, 0xd215770129ebf297),
        (0x6699ff0, 0x669a98c, 0x1ca5e8893661d459), // avatar and name into it
        (0x6696fd8, 0x6697044, 0x3359019e5d4cac59), // the parts between name and text: absolute,
        (0x6697548, 0x6697a24, 0x9148788062c33626), // so they take no room,
        (0x669e72c, 0x669e7ac, 0x1f0d307f29f42f26), // or the inline editor
        (0x7f05318, 0x7f053a8, 0x1bf6a1eeb3a03cec), // an optional child
        (0x69a2908, 0x69a2f7c, 0xeeeb566243e33edd), // the text: the env's weight,
        (0x69a1f3c, 0x69a20e8, 0xdeeff7168a71679f), // its size and line height
        (0x64b7820, 0x64b78dc, 0x8650a6d4e8b06746), // the mark: the env's label,
        (0x6563480, 0x65636dc, 0x8ff304f0c5ff9915), // its size, line height and margin
        (0xa73df64, 0xa73df94, 0x28914284f2fe2743), // how Discord reads the two scales
        (0xa73df94, 0xa73e010, 0x96f31e0312ae4f12), // font_fixed's other half
        (0x928800c, 0x92880a8, 0x9654f00339c6e474), // the box's style, for every setter
        (0x929c57c, 0x929c580, 0x5f8254809f908e0d), // its text style
        (0x91692e8, 0x916933c, 0x9e230fba91229fdf), // text's other half
        (0x7f7b550, 0x7f7b5b0, 0x2dffb882ba790982),
        (0x9c45dd4, 0x9c45ee0, 0x04a8f1a6f4eb1dd3), // box and text children: the same push
    ],
};

/// What `+0x6697044` gets in x1: on its caller's stack, and its own from then on
/// (it drops the two boxes or uses them up).
#[repr(C)]
struct Args {
    /// 0: Discord draws no text here (something else takes its place, as the
    /// inline editor does, or there is no text, name or mark to draw).
    shown: *const u8,
    /// The message as the row renderer has it: its id at +0x1f8.
    message: *const u8,
    /// The colours: the text's first (red, green, blue, alpha from the high byte down).
    colours: *mut u32,
    _other: u64,
    /// The theme, locale and labels: the text's weight (f32) at +0x264, the
    /// "(edited)" label (SharedString) at +0x128.
    env: *const u8,
    _model: u64,
    /// Where a small text chip to draw before the text is, or a null (new on
    /// 989). It stays with the message's own text.
    _chip: u64,
    /// How far the leading box hangs out to the left (px, before the zoom).
    hang: *const f32,
    /// The chat's own functions the row renderer calls through (new on 989).
    _slots: u64,
    /// Compact mode: time and name, which the text then starts with. 0: none.
    leading: u64,
    /// Discord's own "(edited)" mark. 0: none.
    _mark: u64,
}
const _: () = assert!(size_of::<Args>() == 0x58 && std::mem::offset_of!(Args, colours) == 0x10 && std::mem::offset_of!(Args, env) == 0x20 && std::mem::offset_of!(Args, hang) == 0x38 && std::mem::offset_of!(Args, leading) == 0x48 && std::mem::offset_of!(Args, _mark) == 0x50);

pub(crate) const ARGS_MESSAGE_ID: usize = 0x1f8;
pub(crate) const ENV_WEIGHT: usize = 0x264;
const ENV_EDITED: usize = 0x128;
/// Discord's text: 16 px on 22 px lines; its "(edited)" 10 px, 4 px after the text.
const TEXT_SIZE: f32 = 16.0;
const LINE_HEIGHT: f32 = 22.0;
const MARK_SIZE: f32 = 10.0;
const MARK_GAP: f32 = 4.0;

/// Where `+0` of Discord's executable is loaded, and the original of `content`.
static BASE: AtomicU64 = AtomicU64::new(0);
static CONTENT: AtomicU64 = AtomicU64::new(0);

pub(crate) unsafe fn f<F: Copy>(at: Range) -> F {
    let at = (BASE.load(Ordering::Relaxed) + at.0) as usize;
    std::mem::transmute_copy(&at)
}

/// A box through functions that take it and give it back.
#[derive(Clone, Copy)]
pub(crate) struct Node(pub(crate) u64);

impl Node {
    pub(crate) unsafe fn new() -> Node { Node(f::<unsafe extern "C-unwind" fn() -> u64>(KIT.new)()) }
    pub(crate) unsafe fn with(self, set: Range) -> Node { Node(f::<unsafe extern "C-unwind" fn(u64) -> u64>(set)(self.0)) }
    pub(crate) unsafe fn px(self, set: Range, value: f32) -> Node { Node(f::<unsafe extern "C-unwind" fn(u64, f32) -> u64>(set)(self.0, value)) }
    pub(crate) unsafe fn colour(self, c: crate::ui::Color) -> Node {
        let hsla = [c.0, c.1, c.2, c.3];
        Node(f::<unsafe extern "C-unwind" fn(u64, *const [f32; 4]) -> u64>(KIT.colour)(self.0, &hsla))
    }
    pub(crate) unsafe fn child(self, child: Node) -> Node { Node(f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(KIT.child)(self.0, child.0)) }
    /// The string is moved in.
    pub(crate) unsafe fn text(self, text: [u64; 3]) -> Node { Node(f::<unsafe extern "C-unwind" fn(u64, *const [u64; 3]) -> u64>(KIT.text)(self.0, &text)) }
}

/// Discord's scales for sizes in pixels here: (zoom, zoom with the chat font scale).
pub(crate) unsafe fn scales() -> Option<(f32, f32)> {
    let read = |at: Range| {
        let at = f::<unsafe extern "C-unwind" fn(u64) -> *const f32>(at)(0);
        (!at.is_null()).then(|| *at)
    };
    let zoom = read(KIT.zoom)?;
    let fixed = f::<unsafe extern "C-unwind" fn() -> u32>(KIT.font_fixed)() & 1 != 0;
    Some((zoom, if fixed { zoom } else { zoom * read(KIT.font_scale)? }))
}

/// Discord's own "(edited)", in Discord's language: a copy to move into a box.
unsafe fn edited_label(env: *const u8) -> [u64; 3] {
    let label = env.add(ENV_EDITED);
    let mut copy = std::mem::MaybeUninit::<[u64; 3]>::uninit();
    if *label == 0x19 {
        // Returned through x8, as Rust returns three words.
        let copied: unsafe extern "C-unwind" fn(*const u8) -> [u64; 3] = f(KIT.copy_string);
        copy.write(copied(label));
    } else {
        std::ptr::copy_nonoverlapping(label, copy.as_mut_ptr() as *mut u8, 24);
    }
    copy.assume_init()
}

/// An earlier text as the lines it is drawn on. An empty one is a space: it
/// keeps its height, and its "(edited)" stays in the text's place.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).map(|l| if l.is_empty() { " " } else { l })
}

/// What to draw above a message's text.
struct Earlier { texts: Vec<&'static str>, colour: crate::ui::Color, mark: crate::ui::Color }

/// The earlier versions to draw with the text Discord is about to add, if any.
unsafe fn earlier(args: *const Args) -> Option<Earlier> {
    if *(*args).shown & 1 == 0 { return None; }
    let id = ((*args).message.add(ARGS_MESSAGE_ID) as *const u64).read_unaligned();
    let look = look(id).filter(|l| !l.edits.is_empty())?;
    let (colour, mark) = edit_colours(look.drawn_deleted());
    Some(Earlier { texts: look.edits.iter().map(|t| kept(t)).collect(), colour, mark })
}

/// Discord's "the text goes into the column", replaced.
unsafe extern "C-unwind" fn content(column: u64, args: *mut Args) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, *mut Args) -> u64 = std::mem::transmute(CONTENT.load(Ordering::Relaxed) as usize);
    // Vinny's own part: a panic in it must not unwind into Discord's frames. If
    // it fails, the message is drawn as Discord would.
    let found = std::panic::catch_unwind(|| earlier(args)).unwrap_or_else(|_| {
        static PANICKED: std::sync::Once = std::sync::Once::new();
        PANICKED.call_once(|| crate::log("MessageLogger: earlier versions failed on a message; it is drawn without them"));
        None
    });
    let column = match found {
        Some(e) => add_earlier(column, args, &e),
        None => column,
    };
    // RoleColorEverywhere: both the text's colour and the theme's are back when this returns.
    let colour = (*args).colours;
    let _colours = std::panic::catch_unwind(|| {
        let (theme, mixed) = crate::role_colors::message(safe_read(colour as u64, 4)?.try_into().map(u32::from_ne_bytes).ok()?)?;
        let was = ColourBack(colour, colour.read());
        colour.write(mixed);
        Some((theme, was))
    }).ok().flatten();
    original(column, args)
}

/// Writes a colour back when dropped.
struct ColourBack(*mut u32, u32);
impl Drop for ColourBack {
    // SAFETY: made where the colour was just read, and dropped before the call it was made for returns.
    fn drop(&mut self) { unsafe { self.0.write(self.1) } }
}

/// The earlier versions into the message's column, oldest first.
unsafe fn add_earlier(column: u64, args: *mut Args, e: &Earlier) -> u64 {
    let Some((zoom, scale)) = scales() else { return column };
    let mut column = Node(column);
    // Compact mode: time and name lead the text, on its first line. They go on
    // a line of their own above the earlier versions, as Discord puts them when
    // something else comes before the text (`+0x67517e4`).
    let leading = (*args).leading;
    if leading != 0 {
        let hang = *(*args).hang;
        (*args).leading = 0;
        let header = Node::new().with(KIT.flex_none).px(KIT.margin_left, -hang * zoom).child(Node(leading));
        column = column.child(Node::new().with(KIT.flex).with(KIT.wrap).with(KIT.items_end).child(header));
    }
    let weight = ((*args).env.add(ENV_WEIGHT) as *const f32).read_unaligned();
    for old in &e.texts {
        let mut text = Node::new().px(KIT.weight, weight).with(KIT.flex).with(KIT.column).with(KIT.can_shrink)
            .px(KIT.text_size, TEXT_SIZE * scale).px(KIT.line_height, LINE_HEIGHT * scale).colour(e.colour);
        // Each line in a box of its own, as Discord's paragraphs are, so they
        // stack. A static string: nothing to free when Discord drops it.
        for line in lines(old) {
            text = text.child(Node::new().text(std::mem::transmute::<_, [u64; 3]>(crate::settings_page::static_string(line))));
        }
        let mark = Node::new().with(KIT.flex_none).px(KIT.margin_left, MARK_GAP * zoom)
            .px(KIT.text_size, MARK_SIZE * scale).px(KIT.line_height, LINE_HEIGHT * scale).colour(e.mark)
            .text(edited_label((*args).env));
        let line = Node::new().with(KIT.flex).with(KIT.full_width).with(KIT.can_shrink).with(KIT.items_end).child(text).child(mark);
        column = column.child(line);
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log(&format!("MessageLogger: {} earlier version(s) drawn above a message's text", e.texts.len())));
    column.0
}

/// Vencord's look: earlier versions in the message's colour at 80%
/// brightness (red once deleted), "(edited)" in the muted colour.
fn edit_colours(deleted: bool) -> (crate::ui::Color, crate::ui::Color) {
    let normal = crate::theme::colour("text-default").unwrap_or(0xdbdee1ff);
    let base = if deleted { RED_460 } else { normal };
    let label = crate::theme::colour("text-muted").map_or(crate::ui::Color(0.0, 0.0, 0.6, 1.0), |c| colour_of(c, 1.0));
    (colour_of(base, 0.8), label)
}

/// Checks the code [`Node`], [`scales`] and `also` stand on, then lets them be
/// used. Whoever draws with them asks for itself, so MessageLogger's earlier
/// versions and a translation don't need each other's hook.
pub(crate) fn prepare(m: &vinny_hook::macho::MachO, slide: u64, also: &[Range]) -> Result<(), String> {
    let k = &KIT;
    let used = [k.new, k.child, k.text, k.copy_string, k.flex, k.column, k.wrap, k.items_end, k.full_width, k.can_shrink,
        k.flex_none, k.weight, k.text_size, k.line_height, k.margin_left, k.colour, k.zoom, k.font_scale, k.font_fixed];
    for range in used.into_iter().chain(also.iter().copied()) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    Ok(())
}

fn install_edits(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let k = &KIT;
    prepare(m, slide, &[k.content])?;
    prepare(m, slide, k.relied)?;
    vinny_hook::points::hookable(m, m.text_base + k.content.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + k.content.0) as usize, content as *const () as usize)? };
    CONTENT.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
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
        Ok(()) => crate::log("hooked message text: MessageLogger can show earlier versions"),
        Err(e) => crate::log(&format!("MessageLogger: earlier versions won't be shown: {e}")),
    }
    if std::env::var_os("VINNY_ROW_MAP").is_some() {
        if crate::settings_menu::section_hash(m, INTO_ANY) != Some(INTO_ANY.2) {
            return Err(format!("row map: this Discord's code at +{:#x} isn't what Vinny knows", INTO_ANY.0));
        }
        vinny_hook::points::hookable(m, m.text_base + INTO_ANY.0)?;
        let hook = unsafe { vinny_hook::inline::probe((m.text_base + slide + INTO_ANY.0) as usize, 207, map_box)? };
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
        set(None, 7, Look { deleted: true, plain: false, edits: vec!["a".into()], gone: vec![], gone_at: vec![] });
        assert_eq!(look(7).map(|l| l.deleted), Some(true));
        set(None, 7, Look::default());
        assert_eq!(look(7), None, "a plain look is forgotten");
    }

    #[test]
    fn a_kept_delete_stays_one_with_its_highlight_off() {
        set(None, 8, Look { deleted: true, plain: false, edits: vec![], gone: vec![], gone_at: vec![] });
        assert!(kept_delete(8) && drawn_deleted(8));
        set(None, 8, Look { deleted: true, plain: true, edits: vec![], gone: vec![], gone_at: vec![] });
        assert!(kept_delete(8), "Up arrow still passes over it");
        assert!(!drawn_deleted(8), "the toolbar and the red come back");
        set(None, 8, Look::default());
        assert!(!kept_delete(8) && !drawn_deleted(8), "cleared: an ordinary message again");
        set(None, 9, Look { deleted: false, plain: false, edits: vec!["old".into()], gone: vec![], gone_at: vec![] });
        assert!(!kept_delete(9) && !drawn_deleted(9), "an edited message is neither");
    }

    #[test]
    fn a_message_that_left_loses_only_the_look_it_left_with() {
        let kept = Look { deleted: true, ..Default::default() };
        set(Some(4), 70, kept.clone());
        left(Some(4), 70, Some(kept.clone()));
        assert_eq!(kept_look(4, 70), None);
        // Something new came meanwhile: it stays.
        let newer = Look { deleted: true, edits: vec!["a".into()], ..Default::default() };
        set(Some(4), 71, newer.clone());
        left(Some(4), 71, Some(kept));
        assert_eq!(kept_look(4, 71), Some(newer));
    }

    #[test]
    fn each_account_has_its_own_look() {
        let edited = Look { deleted: false, plain: false, edits: vec!["a".into()], gone: vec![], gone_at: vec![] };
        let old = Look { deleted: true, ..Look::default() };
        let looks = HashMap::from([((6, 1), edited.clone()), ((0, 2), old.clone()), ((6, 2), edited.clone())]);
        assert_eq!(pick_look(&looks, 6, 1), Some(edited.clone()), "the other account's history");
        assert_eq!(pick_look(&looks, 5, 1), None, "not drawn for your own account");
        assert_eq!(pick_look(&looks, 5, 2), Some(old), "an earlier run's delete, for any account");
        assert_eq!(pick_look(&looks, 6, 2), Some(edited), "unless the account has its own");
        assert_eq!(pick_look(&looks, 0, 1), None, "the screen's account unknown: only looks for any account");
    }

    #[test]
    fn earlier_texts_keep_their_lines() {
        let of = |t: &'static str| lines(t).collect::<Vec<_>>();
        assert_eq!(of("one"), ["one"]);
        assert_eq!(of("one\r\n\ntwo"), ["one", " ", "two"], "an empty line keeps its height");
        assert_eq!(of(""), [" "], "an empty earlier version still has a line");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let k = &KIT;
        let all = [ROW, INTO_ANY, k.content, k.new, k.child, k.text, k.copy_string, k.flex, k.column, k.wrap, k.items_end, k.full_width, k.can_shrink,
            k.flex_none, k.weight, k.text_size, k.line_height, k.margin_left, k.colour, k.zoom, k.font_scale, k.font_fixed]
            .into_iter().chain(k.relied.iter().copied());
        for range in all { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [ROW, INTO_ANY, k.content] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
