//! Vencord's `ConfirmModal`, for a plugin's [`Verdict::Ask`]: FakeNitro's two "Hold on!"
//! dialogs. Vinny draws it over the whole window, with Discord's own buttons, and nothing is
//! sent while it is open.
//!
//! Stable 2.0.102170 (research: `vault/Research/FakeNitro Hold On.md`; the addresses and how to
//! find them again: `vault/Research/Port 989 Drive.md`).
//!
//! **Where it is drawn.** The window's root view draw (`+0x4f4da0c(state, cx, window) ->
//! AnyElement` through x8; window_root.rs and frame_root.rs) is wrapped. While a question is open
//! in that window, the root's element goes in a box with the dialog over it. The root is drawn
//! only when it is told to. Outside a draw (opening the dialog, a press) that is gpui's notify of
//! the root (`+0xa9e8e0c(app, id)`). During the root's own draw (each frame of the fade) it is a
//! request for the next frame (`+0xa1d86ac`, gpui's `request_animation_frame`): that one needs the
//! view being drawn (`current_view()`, +0xaa0160c, which panics at window.rs:6150 outside a draw).
//!
//! **What the confirm button does.** It runs Discord's own send again, as Enter does, inside an
//! update of the chat pane. This is how Discord's own "pane action" runners (`+0x39181e8` is one) do it:
//! 1. gpui's entity read (`+0xab1a24c(app + 0x28, id) -> (data, vtable)`, null when the entity is
//!    gone or busy): the pane must still be the one that asked, still in the same channel;
//! 2. gpui's update (`+0xa9e7b14(app, &entity, type name, length, &mut closure, vtable)`), which
//!    leases the pane (`+0xab645a4`; a missing one would be a panic, hence the read first) and
//!    calls the closure's `call_mut` with (closure, pane, vtable, app);
//! 3. the closure makes the pane's Context and calls submit (`+0x3c6ff0c(pane, 1, window, cx)`,
//!    Enter's) or the edit's save (`+0x3ca318c(pane, window, cx)`).
//!
//! The plugins then see the message again, with [`vinny::core::Clock::confirmed`] naming the
//! plugin that asked. Any other way of closing the dialog sends nothing, and the box keeps its
//! text, as Vencord's `{ cancel: true }` leaves it. A sticker sent at once from the picker
//! (`sticker_send.rs`) is the exception: in Vencord it was never in the box, so a close that
//! doesn't send it takes it off the box again (Discord's own remove, in the same pane update).
//!
//! Nothing here runs unless a plugin asks: with none, the root's draw is one lock and Discord's own.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use vinny::core::{Outgoing, Question};

use crate::settings_page::Element;
use crate::ui;

type Range = (u64, u64, u64);

/// The window's root view draw. Wrapped.
const ROOT: Range = (0x4f4da0c, 0x4f4e20c, 0x1bb9c18d751048ba);
/// gpui's entity read: `(app + ENTITIES, id low, id high) -> (data, vtable)`.
const READ: Range = (0xab1a24c, 0xab1a318, 0x5aa004624a185d98);
/// gpui's update of an entity.
const UPDATE: Range = (0xa9e7b14, 0xa9e7d28, 0xa50d849f73b4cf23);
/// Relied on, not called: what `UPDATE` calls to lease the entity and run the closure.
const LEASE: Range = (0xab645a4, 0xab6468c, 0x4915c6afb54f6344);
/// gpui's notify: `(app, id low, id high)`.
const NOTIFY: Range = (0xa9e8e0c, 0xa9e9438, 0xae773ede3239888a);
/// Asks for another frame and notifies the view being drawn: `(window, app)`. Only during a draw.
const NEXT_FRAME: Range = (0xa1d86ac, 0xa1d8740, 0xa6a25f20b5009b19);
/// The chat pane's submit, what Enter does: `(pane, 1, window, cx)`.
const SUBMIT: Range = (0x3c6ff0c, 0x3c70734, 0x96658ed45f81edaf);
/// The chat pane's "save the edit", what Enter does in the edit box: `(pane, window, cx)`.
const SAVE: Range = (0x3ca318c, 0x3ca3b5c, 0xf897861af2c924d0);
const ALL: [Range; 8] = [ROOT, READ, UPDATE, LEASE, NOTIFY, NEXT_FRAME, SUBMIT, SAVE];

/// In gpui's App: its entities (what `READ` takes).
const ENTITIES: u64 = 0x28;
/// In the chat pane: the channel it shows.
const PANE_CHANNEL: u64 = 0x8;
/// The pane's type, as gpui names it in a panic.
const PANE_TYPE: &str = "discord_desktop_chat::chat::pane::ChatPaneView";

type Root = unsafe extern "C-unwind" fn(u64, u64, u64) -> Element;
type Read = unsafe extern "C-unwind" fn(u64, u32, u32) -> [u64; 2];
type Update = unsafe extern "C-unwind" fn(u64, *const [u64; 4], *const u8, usize, *mut Again, *const VTable);
type Notify = unsafe extern "C-unwind" fn(u64, u32, u32);
type NextFrame = unsafe extern "C-unwind" fn(u64, u64);
type Submit = unsafe extern "C-unwind" fn(u64, u64, u64, *const [u64; 5]);
type Save = unsafe extern "C-unwind" fn(u64, u64, *const [u64; 5]);

/// Discord's functions, where this is the build Vinny knows: `[root's original, read, update,
/// notify, next frame, submit, save]`.
static AT: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
const ORIGINAL: usize = 0;

fn at(i: usize) -> u64 { AT[i].load(Ordering::Relaxed) }

/// Where a message waits for the confirm button: the chat pane that sent it (or saves the edit),
/// by its gpui handle, and the channel it was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub kind: Outgoing,
    pub pane: u64,
    /// The pane's `Entity`: id, weak handle to the entity map, type.
    pub entity: [u64; 4],
    pub channel: u64,
}

impl Waiting {
    /// The pane `SUBMIT` or `SAVE` was given, with the `cx` it was given (gpui's `Context`: the
    /// app, then the pane's handle).
    ///
    /// # Safety
    /// `cx` must be that `Context`.
    pub unsafe fn of(kind: Outgoing, pane: u64, channel: u64, cx: u64) -> Option<Waiting> {
        let words = vinny_hook::inline::safe_read(cx + 8, 32)?;
        let mut entity = [0u64; 4];
        for (i, w) in words.chunks_exact(8).enumerate() { entity[i] = u64::from_le_bytes(w.try_into().ok()?); }
        (pane != 0 && entity[0] != 0).then_some(Waiting { kind, pane, entity, channel })
    }
}

/// What a question that isn't about a message does itself ([`tell`]): its "Don't show again"
/// box (whether it is ticked now, and ticking it), and its confirm button `(window, app)`.
#[derive(Clone, Copy)]
pub struct Own {
    pub ticked: fn() -> bool,
    pub tick: fn(bool),
    pub confirm: fn(u64, u64),
}

/// The question on screen.
struct Open {
    question: Question,
    /// For one that isn't about a message.
    own: Option<Own>,
    /// Where the message waits, for a question whose confirm button sends it again.
    waiting: Option<Waiting>,
    window: u64,
    app: u64,
    /// When it started appearing.
    since: Instant,
    /// When it started going, if it is.
    going: Option<Instant>,
    /// Whether it has been logged as drawn.
    drawn: bool,
    /// Asked about a sticker sent at once from the picker.
    at_once: bool,
}

static OPEN: Mutex<Option<Open>> = Mutex::new(None);

fn open() -> std::sync::MutexGuard<'static, Option<Open>> { OPEN.lock().unwrap_or_else(|e| e.into_inner()) }

/// Each window's root view, as it last drew: (window, app, root entity id).
static ROOTS: Mutex<Vec<(u64, u64, u64)>> = Mutex::new(Vec::new());

thread_local! {
    /// While the confirm button sends a message again: who asked, what is sent and where.
    static CONFIRMED: Cell<Option<(&'static str, Outgoing, u64)>> = const { Cell::new(None) };
    /// While a sticker picked is sent at once (`sticker_send.rs`).
    static AT_ONCE: Cell<bool> = const { Cell::new(false) };
}

/// Runs `send`, a sticker picked being sent at once: a question it asks takes the sticker off the
/// box again if it isn't sent.
pub fn at_once<T>(send: impl FnOnce() -> T) -> T {
    let before = AT_ONCE.try_with(|c| c.replace(true)).unwrap_or(false);
    let out = send();
    let _ = AT_ONCE.try_with(|c| c.set(before));
    out
}

/// Whether a sticker picked is being sent at once now ([`at_once`]).
pub(crate) fn sending_at_once() -> bool { AT_ONCE.try_with(|c| c.get()).unwrap_or(false) }

/// The plugin whose question the user just confirmed, while its message is sent (or its edit
/// saved) again in `channel`. For the send and edit hooks, which pass it to the plugins.
pub fn confirmed(kind: Outgoing, channel: u64) -> Option<&'static str> {
    CONFIRMED.try_with(|c| c.get()).ok().flatten().filter(|&(_, k, ch)| k == kind && ch == channel).map(|(by, _, _)| by)
}

/// Whether a question's "Send Anyway" is sending its message now.
pub(crate) fn sending_confirmed() -> bool { CONFIRMED.try_with(|c| c.get()).ok().flatten().is_some_and(|(_, k, _)| k == Outgoing::Send) }

/// Runs `f` as if a question's confirm button sent something (for the tests of what looks).
#[cfg(test)]
pub(crate) fn confirming(kind: Outgoing, f: impl FnOnce()) {
    CONFIRMED.with(|c| c.set(Some(("Test", kind, 1))));
    f();
    CONFIRMED.with(|c| c.set(None));
}

/// Whether Vinny can ask here: the build is the one it knows, and Discord's UI pieces are there.
pub fn can_ask() -> bool { at(ORIGINAL) != 0 && ui::enabled() }

/// Shows `question` in `window`. `waiting`: where the message waits, for a question whose
/// confirm button sends it again. False if it can't be shown (then nothing waits).
///
/// A question already open in this window stays as it is: pressing Enter again doesn't ask twice.
/// One open in another window gives way (that window may be gone).
///
/// # Safety
/// From Discord's UI thread, with the `cx` of the hook that asks (gpui's `Context`, the app first).
pub unsafe fn ask(question: Question, waiting: Option<Waiting>, window: u64, cx: u64) -> bool {
    let Some(app) = vinny_hook::inline::safe_read(cx, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) else { return false };
    unsafe { show(question, None, waiting, window, app) }
}

/// Shows a dialog that isn't about a message, from a press: its box and its confirm button do
/// what `own` says. As [`ask`] otherwise.
///
/// # Safety
/// From a press, on Discord's UI thread, with gpui's window and app.
pub unsafe fn tell(question: Question, own: Own, window: u64, app: u64) -> bool {
    unsafe { show(question, Some(own), None, window, app) }
}

/// Whether an open dialog stays when another is asked for. One about nothing being sent (`own`)
/// gives way to a message's question, which must be seen.
fn stays(open_here: bool, open_is_own: bool, new_is_own: bool) -> bool { open_here && (!open_is_own || new_is_own) }

unsafe fn show(question: Question, own: Option<Own>, waiting: Option<Waiting>, window: u64, app: u64) -> bool {
    if !can_ask() || window == 0 { return false; }
    let Some(root) = root_of(window, app) else {
        crate::log("question: this window's root hasn't drawn yet; nothing is asked");
        return false;
    };
    {
        let mut open = open();
        if open.as_ref().is_some_and(|o| stays(o.going.is_none() && o.window == window, o.own.is_some(), own.is_some())) { return true; }
        let at_once = AT_ONCE.try_with(|c| c.get()).unwrap_or(false);
        *open = Some(Open { question, own, waiting, window, app, since: Instant::now(), going: None, drawn: false, at_once });
    }
    crate::log(&format!("question: {} asks \"{}\"", question.by, question.title));
    NS_WINDOW.store(crate::overlay::key_window_number() as i64, Ordering::Relaxed);
    crate::overlay::take_input(KEYS, false, taken);
    unsafe { notify(app, root) };
    true
}

pub(crate) fn root_of(window: u64, app: u64) -> Option<u64> {
    ROOTS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.0 == window && r.1 == app).map(|r| r.2)
}

/// Each window's root's Context as last drawn: the App, then the root's weak handle.
static CONTEXTS: Mutex<Vec<(u64, [u64; 5])>> = Mutex::new(Vec::new());
pub(crate) fn root_context(window: u64, app: u64) -> Option<[u64; 5]> {
    CONTEXTS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.0 == window && c.1[0] == app).map(|c| c.1)
}

/// The windows whose root has been drawn, each with its App. One may be gone.
pub(crate) fn windows() -> Vec<(u64, u64)> { ROOTS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|r| (r.0, r.1)).collect() }

/// Whether `window`'s root has been drawn, so that Vinny can draw over it.
pub(crate) fn knows(window: u64, app: u64) -> bool { root_of(window, app).is_some() }

/// The window whose root view is the entity `root` (a window's root is Discord's Workspace).
/// With no match and exactly one window of `app` drawn so far, that one, and `false`.
pub(crate) fn window_of_root(app: u64, root: u64) -> Option<(u64, bool)> {
    let roots = ROOTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = roots.iter().find(|r| r.1 == app && r.2 == root) { return Some((r.0, true)); }
    let mut of_app = roots.iter().filter(|r| r.1 == app);
    match (of_app.next(), of_app.next()) {
        (Some(only), None) => Some((only.0, false)),
        _ => None,
    }
}

/// Whether a plugin's question is open (or going) in `window`.
pub(crate) fn is_open_in(window: u64) -> bool { open().as_ref().is_some_and(|o| o.window == window) }

/// Draws `window` again: gpui's notify of its root. Outside a draw, on Discord's UI thread
/// (a press, a hook, or a block on the main queue).
///
/// # Safety
/// On Discord's UI thread, with Discord's App.
pub(crate) unsafe fn redraw(window: u64, app: u64) {
    if let Some(root) = root_of(window, app) { unsafe { notify(app, root) }; }
}

/// gpui's entity read: the entity's data and its `dyn Any` vtable, if it is there and not
/// taken out for an update.
///
/// # Safety
/// On Discord's UI thread, with Discord's App.
pub(crate) unsafe fn entity(app: u64, id: u64) -> Option<(u64, u64)> {
    let read = at(1);
    if read == 0 || id == 0 { return None; }
    let read: Read = unsafe { std::mem::transmute(read as usize) };
    let [data, vtable] = unsafe { read(app + ENTITIES, id as u32, (id >> 32) as u32) };
    (data != 0 && vtable != 0).then_some((data, vtable))
}

/// Tells gpui the root changed: its window draws again. Outside a draw.
///
/// # Safety
/// On Discord's UI thread, with the app and a root entity's id.
unsafe fn notify(app: u64, root: u64) {
    let f = at(3);
    if f == 0 { return; }
    let f: Notify = unsafe { std::mem::transmute(f as usize) };
    unsafe { f(app, root as u32, (root >> 32) as u32) };
}

/// Draws the view being drawn again at the next frame.
///
/// # Safety
/// Only from inside a view's draw (gpui panics otherwise), on Discord's UI thread.
pub(crate) unsafe fn next_frame(window: u64, app: u64) {
    let f = at(4);
    if f == 0 { return; }
    let f: NextFrame = unsafe { std::mem::transmute(f as usize) };
    unsafe { f(window, app) };
}

/// How long the dialog takes to appear and to go (as Vinny's other popups), in milliseconds.
const APPEAR: f32 = 180.0;
const VANISH: f32 = 120.0;

/// How visible the dialog is, from 0 to 1, `ms` after it started appearing or going; and whether
/// it has finished moving.
pub(crate) fn fade_at(ms: f32, going: bool) -> (f32, bool) {
    let t = (ms / if going { VANISH } else { APPEAR }).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    (if going { 1.0 - eased } else { eased }, t >= 1.0)
}

thread_local! { static DRAWING: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }

/// Whether Discord is drawing a window's root view on this thread now. What it
/// reads for the account on screen is read here (the account panel's settings
/// store: `panel.rs`).
pub fn drawing() -> bool { DRAWING.with(|d| d.get() > 0) }

/// Marks the root draw while it runs, also if it unwinds.
struct Drawing;
impl Drawing {
    fn enter() -> Drawing { DRAWING.with(|d| d.set(d.get() + 1)); Drawing }
}
impl Drop for Drawing {
    fn drop(&mut self) { DRAWING.with(|d| d.set(d.get().saturating_sub(1))); }
}

unsafe extern "C-unwind" fn root(state: u64, cx: u64, window: u64) -> Element {
    let drawing = Drawing::enter();
    let original: Root = unsafe { std::mem::transmute(at(ORIGINAL) as usize) };
    if let Some(b) = vinny_hook::inline::safe_read(cx, 40) {
        let words: [u64; 5] = std::array::from_fn(|i| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()));
        let mut all = CONTEXTS.lock().unwrap_or_else(|e| e.into_inner());
        match all.iter_mut().find(|c| c.0 == window) { Some(c) => c.1 = words, None => all.push((window, words)) }
    }
    let ids = vinny_hook::inline::safe_read(cx, 16).map(|b| (u64::from_le_bytes(b[..8].try_into().unwrap()), u64::from_le_bytes(b[8..].try_into().unwrap())));
    if let Some((app, id)) = ids {
        let mut roots = ROOTS.lock().unwrap_or_else(|e| e.into_inner());
        match roots.iter_mut().find(|r| r.0 == window) {
            Some(r) => *r = (window, app, id),
            None => roots.push((window, app, id)),
        }
    }
    // None: no question in this window. Some(None): one that has just finished going.
    let shown = {
        let mut open = open();
        match open.as_mut().filter(|o| o.window == window) {
            None => None,
            Some(o) => {
                let (shown, still) = match o.going {
                    Some(since) => fade_at(since.elapsed().as_secs_f32() * 1000.0, true),
                    None => fade_at(o.since.elapsed().as_secs_f32() * 1000.0, false),
                };
                if o.going.is_some() && still {
                    *open = None;
                    Some(None)
                } else {
                    if !o.drawn { o.drawn = true; crate::log("question: drawn"); }
                    Some(Some((o.question, o.own, shown, still, o.app)))
                }
            }
        }
    };
    let element = unsafe { original(state, cx, window) };
    drop(drawing);
    // CustomIdle's "Welcome back" bar, above the window's content.
    let element = unsafe { crate::custom_idle::with_notice(element) };
    let question = match shown { Some(Some(q)) => Some(q), _ => None };
    // FakeNitro's Drive popup and the chip of files waiting for a message (`drive_upload.rs`).
    let drive = ids.filter(|_| crate::drive_upload::draws_in(window)).map(|(app, _)| app);
    // SendTimestamps' picker (`timestamp_picker.rs`).
    let picker = ids.filter(|_| crate::timestamp_picker::draws_in(window)).map(|(app, _)| app);
    // Translate's dialog (`translate_dialog.rs`).
    let translate = ids.filter(|_| crate::translate_dialog::draws_in(window)).map(|(app, _)| app);
    // PinDMs' "New Category" (`category_dialog.rs`).
    let category = ids.filter(|_| crate::category_dialog::draws_in(window)).map(|(app, _)| app);
    // CustomCommands' "Create Tag" (`tag_dialog.rs`).
    let tag = ids.filter(|_| crate::tag_dialog::draws_in(window)).map(|(app, _)| app);
    // EditUsers' "Edit User" (`edit_users_dialog.rs`).
    let edit_user = ids.filter(|_| crate::edit_users_dialog::draws_in(window)).map(|(app, _)| app);
    // ExpressionManager's popup (`expression_dialog.rs`).
    let expression = ids.filter(|_| crate::expression_dialog::draws_in(window)).map(|(app, _)| app);
    // ReviewDB's reviews and blocked users (`review_dialog.rs`).
    let reviews = ids.filter(|_| crate::review_dialog::draws_in(window)).map(|(app, _)| app);
    // ViewRaw's window (`raw_dialog.rs`).
    let raw = ids.filter(|_| crate::raw_dialog::draws_in(window)).map(|(app, _)| app);
    // PermissionsViewer's window and popout (`permissions_dialog.rs`).
    let permissions = ids.filter(|_| crate::permissions_dialog::draws_in(window)).map(|(app, _)| app);
    // ServerInfo's window (`server_info_dialog.rs`).
    let server = ids.filter(|_| crate::server_info_dialog::draws_in(window)).map(|(app, _)| app);
    // VoiceMessages' window (`voice_messages.rs`).
    let voice = crate::voice_messages::draws_in(window);
    if let Some((app, _)) = ids {
        // The Drive's chip alone is no window: a player beside it stays usable.
        let open = voice || question.is_some() || crate::drive_upload::popup_in(window) || [picker, translate, category, tag, edit_user, expression, reviews, raw, permissions, server].iter().any(Option::is_some);
        crate::player_clicks::drawn(window, app, open);
    }
    if !voice && question.is_none() && drive.is_none() && picker.is_none() && translate.is_none() && category.is_none() && tag.is_none() && edit_user.is_none() && expression.is_none() && reviews.is_none() && raw.is_none() && permissions.is_none() && server.is_none() { return element; }
    unsafe {
        let mut screen = ui::div();
        ui::style(&mut screen).cover().flex_column();
        ui::add_element(&mut screen, element);
        let mut frames = false;
        if let Some(app) = drive { frames |= crate::drive_upload::draw(&mut screen, window, app); }
        if let Some(app) = picker { frames |= crate::timestamp_picker::draw(&mut screen, window, app); }
        if let Some(app) = translate { frames |= crate::translate_dialog::draw(&mut screen, window, app); }
        if let Some(app) = category { frames |= crate::category_dialog::draw(&mut screen, window, app); }
        if let Some(app) = tag { crate::tag_dialog::draw(&mut screen, window, app); }
        if let Some(app) = edit_user { crate::edit_users_dialog::draw(&mut screen, window, app); }
        if let Some(app) = expression { crate::expression_dialog::draw(&mut screen, window, app); }
        if let Some(app) = reviews { frames |= crate::review_dialog::draw(&mut screen, window, app); }
        if let Some(app) = raw { frames |= crate::raw_dialog::draw(&mut screen, window, app); }
        if let Some(app) = permissions { frames |= crate::permissions_dialog::draw(&mut screen, window, app); }
        if let Some(app) = server { frames |= crate::server_info_dialog::draw(&mut screen, window, app); }
        if voice { crate::voice_messages::draw(&mut screen, window); }
        if let Some((question, own, shown, still, _)) = question {
            ui::add_div(&mut screen, dialog(&question, own, shown));
            frames |= !still;
        }
        // The root is the view being drawn here.
        if frames && let Some(app) = question.map(|q| q.4).or(drive).or(picker).or(translate).or(category).or(reviews).or(raw).or(permissions).or(server) { next_frame(window, app); }
        ui::finish(screen)
    }
}

// ------------------------------------------------------------------ the dialog

/// Actions of the dialog's presses: a tag no other of Vinny's actions has, and which one.
const TAG: u64 = 0x5155_4553_0000_0000;
const CANCEL: u64 = TAG | 1;
const CONFIRM: u64 = TAG | 2;
const DONT_SHOW_AGAIN: u64 = TAG | 3;
/// A press on the dim area around the dialog, which closes it as Discord's modals close.
const AROUND: u64 = TAG | 4;
/// A press on the card itself, which does nothing.
const CARD: u64 = TAG | 5;

/// Whether a press is the dialog's.
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// The dim area behind, and the card's look. Measured on Discord's own "Delete Message" dialog
/// (stable 2.0.101652, gpui pixels): 480 wide, 24 in from its edges, a 20 px title, a 16 px line
/// under it, a cross 18 px across, and two 40 px buttons side by side, 8 apart.
///
/// The colours are the theme's, as Discord's dialogs have them; the fallbacks are what was
/// measured in the darkest one.
fn themed(name: &str, h: f32, s: f32, l: f32, a: f32) -> ui::Color { crate::composer::themed(name, ui::Color(h, s, l, a)) }
pub(crate) fn scrim() -> ui::Color { themed("background-scrim", 0.0, 0.0, 0.0, 0.7) }
pub(crate) fn surface() -> ui::Color { themed("modal-background", 0.0, 0.0, 0.0, 1.0) }
pub(crate) fn outline() -> ui::Color { themed("border-subtle", 0.0, 0.0, 1.0, 0.12) }
pub(crate) fn ink() -> ui::Color { themed("text-default", 0.0, 0.0, 0.88, 1.0) }
pub(crate) fn brand() -> ui::Color { themed("control-primary-background-default", 0.653, 0.835, 0.649, 1.0) }
pub(crate) const WIDTH: f32 = 480.0;
pub(crate) const PADDING: f32 = 24.0;
/// Each button's width: half of what is inside the card's border and padding, less the gap.
pub(crate) const HALF: f32 = (WIDTH - 2.0 - 2.0 * PADDING - 8.0) / 2.0;
/// How far the card rises while it appears.
pub(crate) const RISE: f32 = 24.0;

/// Text in a box of its own, styled by `set`.
pub(crate) unsafe fn line(parent: &mut ui::Div, text: &'static str, set: impl FnOnce(&ui::Style)) {
    let mut line = ui::div();
    set(&ui::style(&mut line));
    ui::add_text(&mut line, text);
    ui::add_div(parent, line);
}

/// The open question, `shown` of the way in.
unsafe fn dialog(q: &Question, own: Option<Own>, shown: f32) -> ui::Div {
    let mut shade = ui::div();
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim()).opacity(shown).padding_top((1.0 - shown) * 2.0 * RISE);
    ui::block_mouse(&mut shade);
    ui::on_press(&mut shade, AROUND);
    let mut card = ui::column(0.0);
    ui::style(&mut card).width(WIDTH).padding(PADDING).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());
    ui::block_mouse(&mut card);
    ui::on_press(&mut card, CARD);

    // The title, with the cross at the right.
    let mut top = ui::div();
    ui::style(&mut top).flex_row().space_between();
    line(&mut top, q.title, |s| { s.bold().text_size(20.0); });
    let mut cross = ui::div();
    ui::style(&mut cross).size(20.0, 20.0).center().justify_center();
    ui::on_press(&mut cross, CANCEL);
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);
    if let Some(subtitle) = q.subtitle {
        line(&mut card, subtitle, |s| { s.text_size(16.0).padding_top(8.0).opacity(0.7); });
    }
    if let Some(body) = q.body {
        line(&mut card, body, |s| { s.text_size(16.0).padding_top(24.0); });
    }
    // Discord's ModalCheckbox in the action bar: ticked while the setting is on.
    let ticked = own.map(|o| (o.ticked)()).or_else(|| Some(crate::native::named_setting(q.by, q.dont_show_again?).unwrap_or(false)));
    if let Some(ticked) = ticked {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().center().gap(8.0).padding_top(24.0);
        ui::on_press(&mut row, DONT_SHOW_AGAIN);
        let mut tick = ui::div();
        ui::style(&mut tick).size(20.0, 20.0).radius(4.0).center().justify_center();
        if ticked {
            ui::style(&mut tick).background(brand());
            ui::add_icon(&mut tick, "icons/CheckmarkSmallBold.svg", 16.0, ui::Color(0.0, 0.0, 1.0, 1.0));
        } else {
            ui::style(&mut tick).border(1.0, themed("checkbox-border-default", 0.0, 0.0, 1.0, 0.4));
        }
        ui::add_div(&mut row, tick);
        line(&mut row, "Don't show again", |s| { s.text_size(14.0); });
        ui::add_div(&mut card, row);
    }
    // Cancel (secondary), then the confirm button: red for a critical one, else blue.
    let mut actions = ui::div();
    ui::style(&mut actions).flex_row().gap(8.0).padding_top(24.0);
    for (id, label, action, red) in [("vinny-question-cancel", q.cancel, CANCEL, false), ("vinny-question-confirm", q.confirm, CONFIRM, q.critical)] {
        let mut half = ui::div();
        ui::style(&mut half).width(HALF).flex_column();
        let button = ui::button(id, label, action);
        let button = if red { ui::danger(button) } else if action == CANCEL { ui::secondary(button) } else { button };
        ui::add_button(&mut half, button);
        ui::add_div(&mut actions, half);
    }
    ui::add_div(&mut card, actions);
    ui::add_div(&mut shade, card);
    shade
}

// ------------------------------------------------------------------ presses

/// The dialog's key monitor, and macOS's number of the window it is in.
const KEYS: &str = "question";
static NS_WINDOW: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// What a key does to the dialog, as in Discord's own: Enter confirms, Escape closes. The Enter
/// that sent the message, still held, doesn't confirm.
fn meant(key: crate::overlay::Key, repeat: bool) -> Option<u64> {
    match key {
        crate::overlay::Key::Enter if !repeat => Some(CONFIRM),
        crate::overlay::Key::Escape if !repeat => Some(CANCEL),
        _ => None,
    }
}

/// Keys while the dialog is open: none reaches the message box behind it.
fn taken(ns_window: isize, input: crate::overlay::Input) -> bool {
    if ns_window == 0 || ns_window as i64 != NS_WINDOW.load(Ordering::Relaxed) || crate::overlay::composing() { return false; }
    let Some((window, app)) = open().as_ref().filter(|o| o.going.is_none()).map(|o| (o.window, o.app)) else { return false };
    let crate::overlay::Input::Key { key, repeat } = input else { return false };
    if let Some(action) = meant(key, repeat) { crate::overlay::from_queue(window, app, 0, Box::new(move || clicked(action, window, app))); }
    true
}

/// The dialog's presses: from a button's click or a box's press, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    match action {
        CARD => {}
        DONT_SHOW_AGAIN => {
            let Some((q, own)) = open().as_ref().map(|o| (o.question, o.own)) else { return };
            let now = match (own, q.dont_show_again) {
                (Some(own), _) => { let now = !(own.ticked)(); (own.tick)(now); now }
                (None, Some(key)) => {
                    let now = !crate::native::named_setting(q.by, key).unwrap_or(false);
                    crate::native::set_named_setting(q.by, key, now);
                    now
                }
                (None, None) => return,
            };
            crate::log(&format!("question: \"Don't show again\" {}", if now { "ticked" } else { "unticked" }));
            if let Some(root) = root_of(window, app) { unsafe { notify(app, root) }; }
        }
        CONFIRM | CANCEL | AROUND => {
            let taken = {
                let mut open = open();
                match open.as_mut().filter(|o| o.going.is_none() && o.window == window) {
                    Some(o) => {
                        o.going = Some(Instant::now());
                        Some((o.question, o.own, o.waiting, o.at_once))
                    }
                    None => None,
                }
            };
            let Some((question, own, waiting, at_once)) = taken else { return };
            crate::overlay::stop_input(KEYS);
            if let Some(root) = root_of(window, app) { unsafe { notify(app, root) }; }
            let confirmed = action == CONFIRM;
            if let Some(own) = own {
                crate::log(&format!("question: {}", if confirmed { "confirmed" } else { "closed" }));
                if confirmed { (own.confirm)(window, app); }
                return;
            }
            crate::log(match (confirmed, question.resend) {
                (true, true) => "question: confirmed",
                (true, false) => "question: confirmed; nothing is sent (it only tells why)",
                (false, _) => "question: closed; nothing was sent",
            });
            match (closing(confirmed, question.resend, at_once), waiting) {
                (Some(Action::Again), Some(w)) => unsafe { run(Action::Again, Some(question.by), at_once, w, window, app) },
                (Some(Action::TakeBack), Some(w)) => unsafe { run(Action::TakeBack, None, at_once, w, window, app) },
                (Some(_), None) => crate::log("question: but the chat it was asked in can't be found; nothing more is done"),
                (None, _) => {}
            }
        }
        _ => {}
    }
}

/// What the closure does with the pane that asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// Sends the message again (or saves the edit again), as Enter does.
    Again,
    /// Takes the sticker sent at once off the box, as its ✕ does.
    TakeBack,
}

/// What closing the dialog does: send again (a confirmed question that sends), take a sticker
/// sent at once off the box (any other close of one: in Vencord it was never in the box), or
/// nothing (the box keeps what it had).
fn closing(confirmed: bool, resend: bool, at_once: bool) -> Option<Action> {
    match (confirmed && resend, at_once) {
        (true, _) => Some(Action::Again),
        (false, true) => Some(Action::TakeBack),
        (false, false) => None,
    }
}

/// What gpui's update hands the closure: the pane that asked, the window, its Context's handle,
/// the message's kind and channel, what to do, and whether it ran.
#[repr(C)]
struct Again { pane: u64, window: u64, entity: [u64; 4], kind: Outgoing, channel: u64, action: Action, at_once: bool, ran: bool }

#[repr(C)]
struct VTable([*const (); 5]);
unsafe impl Sync for VTable {}

unsafe extern "C" fn nothing_to_drop(_: *mut Again) {}

/// The closure's `call_mut`: gpui's update calls it with the pane leased.
unsafe extern "C-unwind" fn run_again(env: *mut Again, data: u64, _vtable: u64, app: u64) {
    let env = unsafe { &mut *env };
    // Only the pane the read found: the same one that asked.
    if data != env.pane { return; }
    let cx: [u64; 5] = [app, env.entity[0], env.entity[1], env.entity[2], env.entity[3]];
    match (env.action, env.kind) {
        (Action::Again, Outgoing::Send) => {
            let submit: Submit = unsafe { std::mem::transmute(at(5) as usize) };
            // Flag 0: the message got past Discord's own question about its files before the plugin
            // asked, and that question's button would send it without this yes.
            let send = || unsafe { submit(data, 0, env.window, &cx) };
            // Still a sticker sent at once, for whoever holds the message next.
            if env.at_once { at_once(send) } else { send() }
            env.ran = true;
        }
        (Action::Again, Outgoing::Edit) => {
            let save: Save = unsafe { std::mem::transmute(at(6) as usize) };
            unsafe { save(data, env.window, &cx) };
            env.ran = true;
        }
        (Action::TakeBack, _) => {
            // Discord's own remove, from the pane's own Context (as the send hook does during a send).
            env.ran = unsafe { crate::sticker_send::unstage(cx.as_ptr() as u64, env.channel) };
            // The box shows what is staged when the pane draws again.
            unsafe { notify(app, env.entity[0]) };
        }
    }
}

/// drop, size, align, call_once, call_mut.
static AGAIN: VTable = VTable([
    nothing_to_drop as *const (), std::mem::size_of::<Again>() as *const (), 8 as *const (),
    run_again as *const (), run_again as *const (),
]);

/// Does `action` with the pane that asked: sends the waiting message again (or saves the edit
/// again), as Enter would, with the plugins told `by` confirmed it; or takes a sticker sent at once
/// off its box. Nothing happens if the pane isn't the one that asked any more, or shows another
/// channel now (what is in its box isn't what was asked about).
///
/// # Safety
/// From a press, on Discord's UI thread, with gpui's window and app.
unsafe fn run(action: Action, by: Option<&'static str>, at_once: bool, w: Waiting, window: u64, app: u64) {
    let (read, update) = (at(1), at(2));
    if read == 0 || update == 0 { return; }
    let read: Read = unsafe { std::mem::transmute(read as usize) };
    let [data, _] = unsafe { read(app + ENTITIES, w.entity[0] as u32, (w.entity[0] >> 32) as u32) };
    if data != w.pane {
        crate::log("question: the chat that asked is gone; nothing was sent");
        return;
    }
    let channel = vinny_hook::inline::safe_read(w.pane + PANE_CHANNEL, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes);
    if channel != Some(w.channel) {
        crate::log("question: the chat shows another channel now; nothing was sent");
        return;
    }
    let mut env = Again { pane: w.pane, window, entity: w.entity, kind: w.kind, channel: w.channel, action, at_once, ran: false };
    if let Some(by) = by { let _ = CONFIRMED.try_with(|c| c.set(Some((by, w.kind, w.channel)))); }
    let update: Update = unsafe { std::mem::transmute(update as usize) };
    unsafe { update(app, &w.entity, PANE_TYPE.as_ptr(), PANE_TYPE.len(), &mut env, &AGAIN) };
    // Whether or not the send reached the plugins: the yes was for this one press.
    let _ = CONFIRMED.try_with(|c| c.set(None));
    crate::log(&match action {
        Action::Again => format!("question: confirmed; Discord's own {} ran again{}", match w.kind { Outgoing::Send => "send", Outgoing::Edit => "save" }, if env.ran { "" } else { " (no, the pane wasn't there)" }),
        Action::TakeBack => format!("question: the sticker sent at once was taken off the box again, as in Vencord{}", if env.ran { "" } else { " (no, none was there)" }),
    });
}

/// What gpui's update hands [`with_pane`]'s closure.
#[repr(C)]
struct WithPane<'a> { pane: u64, entity: [u64; 4], f: &'a mut dyn FnMut(u64, &[u64; 5]), ran: bool }

unsafe extern "C" fn nothing_to_drop_with(_: *mut WithPane) {}

/// The closure's `call_mut`: runs `f` with the pane leased and its Context.
unsafe extern "C-unwind" fn run_with_pane(env: *mut WithPane, data: u64, _vtable: u64, app: u64) {
    let env = unsafe { &mut *env };
    if data != env.pane { return; }
    let cx: [u64; 5] = [app, env.entity[0], env.entity[1], env.entity[2], env.entity[3]];
    (env.f)(data, &cx);
    env.ran = true;
}

static WITH_PANE: VTable = VTable([
    nothing_to_drop_with as *const (), std::mem::size_of::<WithPane>() as *const (), 8 as *const (),
    run_with_pane as *const (), run_with_pane as *const (),
]);

/// Runs `f(pane, &cx)` inside an update of the chat pane `w` names, as Discord's own pane-action
/// runner does (the same read, then the same update as "Send Anyway"). Refused, and `f` not run,
/// if the pane is gone or shows another channel than `w.channel`.
///
/// # Safety
/// On Discord's UI thread, outside any update of that pane (a press, a hook of another view,
/// or a block on the main queue), with Discord's App. `f` must not unwind.
pub(crate) unsafe fn with_pane(app: u64, w: &Waiting, f: &mut dyn FnMut(u64, &[u64; 5])) -> Result<(), &'static str> {
    let update = at(2);
    if update == 0 { return Err("Vinny can't reach Discord's chat here"); }
    let Some((data, _)) = (unsafe { entity(app, w.entity[0]) }) else { return Err("the chat it was for is gone") };
    if data != w.pane { return Err("the chat it was for is gone"); }
    let channel = vinny_hook::inline::safe_read(w.pane + PANE_CHANNEL, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes);
    if channel != Some(w.channel) { return Err("the chat shows another channel now"); }
    unsafe { with_entity(app, w.entity, f) }.map_err(|_| "the chat it was for is gone")
}

/// Runs `f(entity, &cx)` inside an update of any entity, as [`with_pane`] does for a chat pane.
/// gpui uses the type's name only in a panic's text.
///
/// # Safety
/// As [`with_pane`].
pub(crate) unsafe fn with_entity(app: u64, id: [u64; 4], f: &mut dyn FnMut(u64, &[u64; 5])) -> Result<(), &'static str> {
    let update = at(2);
    if update == 0 { return Err("Vinny can't update Discord's views here"); }
    let Some((data, _)) = (unsafe { entity(app, id[0]) }) else { return Err("it is gone") };
    let mut env = WithPane { pane: data, entity: id, f, ran: false };
    let update: Update = unsafe { std::mem::transmute(update as usize) };
    unsafe { update(app, &id, PANE_TYPE.as_ptr(), PANE_TYPE.len(), (&mut env as *mut WithPane).cast(), &WITH_PANE) };
    if env.ran { Ok(()) } else { Err("it is gone") }
}

/// As [`with_pane`], for `window`'s root view (Discord's Workspace), with the Context it last
/// drew with.
///
/// # Safety
/// As [`with_pane`].
pub(crate) unsafe fn with_root(window: u64, app: u64, f: &mut dyn FnMut(u64, &[u64; 5])) -> Result<(), &'static str> {
    let update = at(2);
    if update == 0 { return Err("Vinny can't reach Discord's window here"); }
    let [_, e0, e1, e2, e3] = root_context(window, app).ok_or("the window hasn't drawn yet")?;
    let (data, _) = unsafe { entity(app, e0) }.ok_or("the window is gone")?;
    let mut env = WithPane { pane: data, entity: [e0, e1, e2, e3], f, ran: false };
    let update: Update = unsafe { std::mem::transmute(update as usize) };
    let name = "discord_desktop_workspace::Workspace";
    unsafe { update(app, &env.entity.clone(), name.as_ptr(), name.len(), (&mut env as *mut WithPane).cast(), &WITH_PANE) };
    if env.ran { Ok(()) } else { Err("the window is gone") }
}

/// The channel a chat pane shows now.
pub(crate) fn pane_channel(pane: u64) -> Option<u64> {
    vinny_hook::inline::safe_read(pane + PANE_CHANNEL, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
}

// ------------------------------------------------------------------ install

/// Wraps the root's draw and finds the rest, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(range) = ALL.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    vinny_hook::points::hookable(m, m.text_base + ROOT.0)?;
    let place = |r: Range| m.text_base + slide + r.0;
    for (i, r) in [READ, UPDATE, NOTIFY, NEXT_FRAME, SUBMIT, SAVE].into_iter().enumerate() {
        AT[i + 1].store(place(r), Ordering::Relaxed);
    }
    // Before Discord's main(): nothing is drawing yet.
    let hook = unsafe { vinny_hook::inline::install(place(ROOT) as usize, root as *const () as usize)? };
    AT[ORIGINAL].store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_confirms_and_escape_closes() {
        use crate::overlay::Key;
        assert_eq!(meant(Key::Enter, false), Some(CONFIRM));
        assert_eq!(meant(Key::Enter, true), None, "the Enter that sent the message, still held");
        assert_eq!(meant(Key::Escape, false), Some(CANCEL));
        assert_eq!(meant(Key::Char('a'), false), None);
    }

    #[test]
    fn a_messages_question_is_never_hidden_by_another_dialog() {
        assert!(stays(true, false, false), "Enter pressed twice asks once");
        assert!(stays(true, false, true) && stays(true, true, true));
        assert!(!stays(true, true, false), "a message's question takes the place of one about a setting");
        assert!(!stays(false, false, false));
    }

    #[test]
    fn the_dialogs_presses_are_its_own() {
        for a in [CANCEL, CONFIRM, DONT_SHOW_AGAIN, AROUND, CARD] { assert!(owns(a)); }
        // Vinny's settings actions are small numbers, or tagged in the top byte.
        for a in [0, 4, 0x42, 1 << 56, u64::MAX >> 1] { assert!(!owns(a)); }
    }

    #[test]
    fn it_fades_in_and_out() {
        assert_eq!(fade_at(0.0, false), (0.0, false));
        assert_eq!(fade_at(APPEAR, false), (1.0, true));
        assert_eq!(fade_at(0.0, true), (1.0, false));
        assert_eq!(fade_at(VANISH * 2.0, true), (0.0, true));
    }

    #[test]
    fn a_yes_is_for_its_own_message_only() {
        assert_eq!(confirmed(Outgoing::Send, 7), None);
        CONFIRMED.with(|c| c.set(Some(("FakeNitro", Outgoing::Send, 7))));
        assert_eq!(confirmed(Outgoing::Send, 7), Some("FakeNitro"));
        assert_eq!(confirmed(Outgoing::Edit, 7), None, "an edit isn't the send");
        assert_eq!(confirmed(Outgoing::Send, 8), None, "nor another channel");
        CONFIRMED.with(|c| c.set(None));
    }

    #[test]
    fn closing_sends_only_a_confirmed_resend_and_takes_back_only_an_at_once_sticker() {
        // (confirmed, resend, at once)
        assert_eq!(closing(true, true, false), Some(Action::Again), "Send Anyway");
        assert_eq!(closing(true, true, true), Some(Action::Again), "Send Anyway on a sticker sent at once sends it");
        assert_eq!(closing(false, true, false), None, "Cancel: the box keeps its text and sticker");
        assert_eq!(closing(false, true, true), Some(Action::TakeBack), "Cancel on a sticker sent at once");
        assert_eq!(closing(true, false, false), None, "OK on the attach question sends nothing");
        assert_eq!(closing(true, false, true), Some(Action::TakeBack), "OK on an at-once animated sticker");
        assert_eq!(closing(false, false, false), None);
    }

    #[test]
    fn a_sticker_sent_at_once_is_marked_only_while_it_is_sent() {
        let now = || AT_ONCE.with(|c| c.get());
        assert!(!now());
        assert!(at_once(|| { assert!(at_once(now), "nested"); now() }));
        assert!(!now(), "unmarked after");
    }

    #[test]
    fn the_closure_has_rusts_layout() {
        // gpui reads call_mut at +0x20 (`LEASE`, +0xab64608).
        assert_eq!(std::mem::size_of::<VTable>(), 0x28);
        assert_eq!(AGAIN.0[4], run_again as *const ());
    }

    /// The addresses are this build's: each range hashes as written, on the frozen Discord.
    #[test]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in ALL { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        vinny_hook::points::hookable(&m, m.text_base + ROOT.0).unwrap();
        // What the calls rest on, decoded.
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |o: u64| { let i = (text.offset + o + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        assert_eq!(at(0x5074468), 0xaa0203e1, "mov x1, x2 (the root's draw takes its cx second...)");
        assert_eq!(at(0x5074470), 0x17fb6567, "b +0x4f4da0c (...and the window third)");
        assert_eq!(at(0x4f4da44), 0xf9400033, "ldr x19, [x1] (the cx: the app first)");
        assert_eq!(at(0xab645dc), 0x9100a000, "add x0, x0, #0x28 (the app's entities)");
        assert_eq!(at(0xab64608), 0xf9401328, "ldr x8, [x25, #0x20] (the closure's call_mut)");
        assert_eq!(at(0x39fb46c), 0x52800021, "mov w1, #1 (Enter's flag)");
        assert_eq!(at(0x3c8a11c), 0xf9400696, "ldr x22, [x20, #0x8] (the pane's channel)");
        let mut flipped = ROOT;
        flipped.2 ^= 1;
        assert_ne!(crate::settings_menu::section_hash(&m, flipped), Some(flipped.2));
    }
}
