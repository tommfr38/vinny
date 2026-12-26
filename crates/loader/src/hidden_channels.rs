//! ShowHiddenChannels: channels the user can't view, in Discord's channel list.
//!
//! Which are listed is the plugin's to say ([`HiddenChannels::shows`]). Discord itself writes
//! "No Access" for a channel whose name it keeps, sorts and collapses it like any other, and
//! counts nothing unread in it. Nothing here asks Discord's servers for anything.
//!
//! Research: `vault/Research/Show Hidden Channels.md` and the notes it names.
//!
//! Stable 2.0.102170 [V]:
//! - `+0xc700458` builds the list of a server. In it, `+0xde56a8c` picks the channels, and asks
//!   `+0xde56eb8` for the user's permissions in each. Only there, a channel to show gets "View".
//! - `+0xc6eb9b8` keeps built lists. While the plugin is on it builds anew, so that no list with
//!   hidden channels is ever kept.
//! - `+0x2c28868` draws a voice or stage row, `+0x2c80cc4` a text row. Both take the facts for their icon from `+0xc73c6d8`, whose last byte is always 0
//!   and reaches `+0x7ed2c18`, which picks the icon: Vinny marks a hidden channel's facts there.
//!
//! The page a click opens is `hidden_page.rs`.

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use vinny::core::{HiddenChannels, HiddenFilter};
use vinny::plugins::show_hidden_channels::{can_hide, is_voice, EYE_TIP, OBFUSCATED, VIEW};

use crate::composer::themed;
use crate::emoji_facts::{ChannelOf, CHANNEL, CHANNELS};
use crate::message_row as row;
use crate::settings_page::Element;
use crate::ui;

type Range = (u64, u64, u64);
type Regs = *const [u64; 9];

/// `(cache, server, selected?, id, now, bool)`: the rows of a server's channel list. Around.
const BUILD: Range = (0xc700458, 0xc700bd8, 0xb53fdae842341057);
/// `(&ctx, selected?, id, &gated)`: the channels in it. Around.
const PICK: Range = (0xde56a8c, 0xde56eb8, 0x420399a179a10e86);
/// `(&ctx, &channel) -> permissions`. Replaced.
const PERMISSIONS: Range = (0xde56eb8, 0xde570fc, 0x60253fe44e99fd9d);
/// Gives a kept list or builds one. Around.
const KEPT: Range = (0xc6eb9b8, 0xc6ebb08, 0x5b1f1dbcc78543a5);
/// `(cache) -> bool`: whether kept results may be used. Replaced.
const MAY_KEEP: Range = (0xe18bbd4, 0xe18bce8, 0x0b35a28d3868578f);
/// `(&row, window, app) -> element`. Around.
const ROW: Range = (0x2c28868, 0x2c297f0, 0x69ed4258be4a207f);
/// `(&row, 6 more) -> node`: draws a text row; [`ROW`] is for voice and stage. Replaced.
pub(crate) const TEXT_ROW: Range = (0x2c80cc4, 0x2c827c8, 0x33e746a54f2ddce8);
/// A node is Discord's own kind of box, not gpui's element. `(&node) -> &mut what is in it`;
/// `(&mut that, &child)`: adds a child, moved in.
pub(crate) const IN_NODE: Range = (0x9d01204, 0x9d012d0, 0x0a90b958e92e56d6);
pub(crate) const ADD_CHILD: Range = (0x9c45dd4, 0x9c45ee0, 0x04a8f1a6f4eb1dd3);
/// Draws a node's child that draws itself ([`DRAWS_ITSELF`]). Relied on: how it asks one.
pub(crate) const ASK_CHILD: Range = (0x9974e30, 0x9975b80, 0xa26c2e5ae95bf8ab);
/// `(&style)`: lets go of the style such a child is asked to be drawn with.
pub(crate) const DROP_STYLE: Range = (0x967a3d0, 0x967a458, 0xcc12a422e42211eb);
/// What a child that never changes answers in Discord: no style of its own; nothing to watch (it
/// lets go of what would have been told); nothing to tell.
pub(crate) const NO_STYLE: Range = (0x9a0bb10, 0x9a0bb1c, 0x409960b7b99a8c27);
pub(crate) const NO_WATCH: Range = (0x9a0bb1c, 0x9a0bb94, 0xff9af03e226042e0);
pub(crate) const NO_TELL: Range = (0x9a47a10, 0x9a47a24, 0x91ccc2b10b774485);
/// `(&channel in the list) -> 14 bytes of facts for its icon`. Around.
const FACTS: Range = (0xc73c6d8, 0xc73c73c, 0xb14f28af0efd3643);
/// `(type, muted, selected) -> bool`: whether a row looks muted. Replaced.
const LOOKS_MUTED: Range = (0x5674484, 0x56744b0, 0x94777a2fcd19e352);
/// `(type, &facts) -> icon`. Replaced.
const ICON: Range = (0x7ed2c18, 0x7ed2ddc, 0xbc8b28871ad1648b);
/// `(cache, channel, bool) -> bool`: whether a row has the invite button. Replaced.
const INVITE: Range = (0xc73e364, 0xc73e3f8, 0x7a22401741eca8f6);
/// `(channel, window, app)`: load messages early, on hover and on press. Replaced.
const HOVER: Range = (0x2c21440, 0x2c215ac, 0xf19eded0687762ce);
const PRESS: Range = (0x2c215ac, 0x2c21790, 0xd6d2967d9d7a912c);
/// `(cache, channel) -> bool`: whether the user can view it. Replaced.
pub(crate) const CAN_VIEW: Range = (0xe174554, 0xe17456c, 0xa40472c9c490a8bc);
/// `(cache, &channel) -> bool`: whether the user can view it, and connect if it is a voice channel.
/// The message bar asks this. Replaced.
const CAN_USE: Range = (0xe1601a0, 0xe1601ec, 0x198136065759060a);
/// The message bar's list of channels for a `#`, and a server's tooltip. Around: in them, and
/// nowhere else, hidden channels can be viewed.
const HASHTAG: Range = (0xc6aee80, 0xc6af01c, 0xd4274f0b992e97c6);
const TOOLTIP: Range = (0xa81fc10, 0xa8202d8, 0x223976c884f077df);
/// `(workspace, entry, window, cx) -> bool`: goes to a place in the history. It first asks the
/// last of these, `(cache, channel) -> bool`, whether the user can go there. Around; replaced.
const GO_TO: Range = (0x6fa6558, 0x6fa673c, 0xf2726d1f577c30c3);
/// `(workspace, channel, 4 more) -> bool`: opens a link to a channel. It asks the same first. Around.
const FOLLOW: Range = (0x6faefa8, 0x6faf120, 0x3c3b95eb1b793ac2);
const CAN_GO: Range = (0xe056e54, 0xe056fdc, 0x235c3006b92be5c1);
/// `(&the list's rows) -> Vec<(kind, channel)>`: where the keys for the next and previous channel,
/// and unread channel, can stop. Replaced.
const STEPS: Range = (0x726d654, 0x726d790, 0xded22ad9b9b15643);
/// `(cache, &voice, user) -> (can view, channel)`: where someone is, for Active Now. Replaced.
const ACTIVE_NOW: Range = (0xe0d7078, 0xe0d7280, 0xaa7c453f9a033f6b);
/// `(cache, channel) -> Vec<&voice state>`.
const VOICE_USERS: Range = (0xe164e58, 0xe1651b0, 0x5168f280ebc7bc75);
/// Relied on: who asks for permissions in [`PICK`], and how a row's facts are laid out.
const ITERATOR: Range = (0xdf12704, 0xdf12a5c, 0xd0d20de78fd69705);
const SHAPE: Range = (0xc707ef0, 0xc70894c, 0xeedc360976007b87);
const GUARDS: [Range; 32] = [BUILD, PICK, PERMISSIONS, KEPT, MAY_KEEP, ROW, TEXT_ROW, FACTS, LOOKS_MUTED, ICON, INVITE, HOVER, PRESS, CAN_VIEW, CAN_USE, HASHTAG, TOOLTIP, ACTIVE_NOW, VOICE_USERS, ITERATOR, SHAPE,
    IN_NODE, ADD_CHILD, ASK_CHILD, DROP_STYLE, NO_STYLE, NO_WATCH, NO_TELL, GO_TO, FOLLOW, CAN_GO, STEPS];
const HOOKS: [Range; 22] = [BUILD, PICK, PERMISSIONS, KEPT, MAY_KEEP, ROW, TEXT_ROW, FACTS, LOOKS_MUTED, ICON, INVITE, HOVER, PRESS, CAN_VIEW, CAN_USE, HASHTAG, TOOLTIP, ACTIVE_NOW,
    GO_TO, FOLLOW, CAN_GO, STEPS];

type Side = extern "C" fn(u64, Regs);
/// What runs before and after some of them. These must take no arguments on the stack: they would get lost.
const AROUND: [(Range, Side, Side); 9] = [(BUILD, build_starts, build_ends), (PICK, pick_starts, pick_ends), (KEPT, kept_starts, kept_ends), (FACTS, facts_start, facts_end), (ROW, row_starts, row_ends),
    (HASHTAG, hashtag_starts, viewable_ends), (TOOLTIP, tooltip_starts, viewable_ends), (GO_TO, go_starts, go_ends), (FOLLOW, go_starts, go_ends)];

/// In a channel's record: its id, flags and type.
const ID: u64 = 0x58;
const FLAGS: u64 = 0x88;
const KIND: u64 = 0xbc;
/// In what [`PICK`] works with: the cache.
const PICK_CACHE: u64 = 0x58;
/// In the set of channels behind a paid role: how many.
const GATED_COUNT: u64 = 0x18;
/// In a row: its channel.
const ROW_CHANNEL: u64 = 0x48;
/// In a list's channel: its id, and whether it is muted.
const LISTED_ID: u64 = 0x90;
const LISTED_MUTED: u64 = 0xbb;
/// The last of the facts for an icon, and Vinny's mark there.
const MARK_AT: u64 = 0xd;
const MARK: u8 = 0xa5;
/// Discord's plain lock.
const LOCK_ICON: u64 = 0x187;

const GREY: ui::Color = ui::Color(0.0, 0.0, 0.6, 1.0);

static ORIGINALS: [AtomicU64; 13] = [const { AtomicU64::new(0) }; 13];
const REPLACED: [Range; 13] = [CAN_USE, STEPS, CAN_GO, TEXT_ROW, PERMISSIONS, MAY_KEEP, ICON, LOOKS_MUTED, INVITE, HOVER, PRESS, CAN_VIEW, ACTIVE_NOW];
pub(crate) fn redraw() { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }

static HOOKED: AtomicBool = AtomicBool::new(false);
/// Discord's App, from the last row drawn.
static APP: AtomicU64 = AtomicU64::new(0);

/// How they are shown; none: the plugin is off and Discord is as it was.
static SHOWN: Mutex<Option<HiddenChannels>> = Mutex::new(None);
/// The channels the lists built so far show only because of the plugin.
static HIDDEN: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

thread_local! {
    static BUILDING: Cell<bool> = const { Cell::new(false) };
    /// While the channels are picked: how to show them, and whether Discord itself lists some
    /// that can't be viewed (behind a paid role).
    static PICKING: Cell<Option<(HiddenChannels, bool)>> = const { Cell::new(None) };
    /// The channel asked about is the selected one, which Discord lists whatever the filter says.
    static SELECTED: Cell<bool> = const { Cell::new(false) };
    /// The next question whether a kept list may be used gets "no".
    static ANEW: Cell<bool> = const { Cell::new(false) };
    /// Hidden channels count as viewable, by the filter if it says so.
    static VIEWABLE: Cell<Option<bool>> = const { Cell::new(None) };
    /// The next question whether the user can go somewhere is [`GO_TO`]'s or [`FOLLOW`]'s.
    static GOING: Cell<bool> = const { Cell::new(false) };
    /// The row being drawn, if it is a hidden channel's shown with the eye.
    static DRAWING: Cell<Option<Row>> = const { Cell::new(None) };
    /// A hidden text channel's row is being drawn, with the eye.
    static DRAWING_TEXT: Cell<bool> = const { Cell::new(false) };
    /// Where the facts asked for go, if they are a hidden channel's.
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

/// Where the row's channel is, whether that was muted, and where its element goes.
#[derive(Clone, Copy)]
struct Row { channel: u64, muted: u8, element: u64 }

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn wanted() -> Option<HiddenChannels> { if HOOKED.load(Ordering::Relaxed) { *lock(&SHOWN) } else { None } }

/// The plugin started, changed or stopped. Any thread.
pub fn set(show: Option<HiddenChannels>) {
    let old = std::mem::replace(&mut *lock(&SHOWN), show);
    if old == show { return; }
    if show.is_none() { *lock(&HIDDEN) = None; }
    redraw();
}

/// Whether a list shows this channel only because of the plugin.
pub fn is_hidden(channel: u64) -> bool { wanted().is_some() && lock(&HIDDEN).as_ref().is_some_and(|h| h.contains(&channel)) }

fn original(of: Range) -> usize {
    let at = REPLACED.iter().position(|r| r.0 == of.0).expect("a replaced function");
    ORIGINALS[at].load(Ordering::Relaxed) as usize
}

/// Whether a channel the user has no View in is one for the plugin: one Discord keeps the name
/// of, or any if Discord lists none by itself.
fn ours(permissions: u64, flags: u64, discord_lists_some: bool) -> bool {
    permissions & VIEW == 0 && (flags & OBFUSCATED != 0 || !discord_lists_some)
}

unsafe extern "C-unwind" fn permissions(ctx: u64, channel: u64) -> u64 {
    let f: unsafe extern "C-unwind" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(original(PERMISSIONS)) };
    let has = unsafe { f(ctx, channel) };
    let Some((show, some)) = PICKING.get() else { return has };
    let (id, flags, kind) = unsafe { (((channel + ID) as *const u64).read(), ((channel + FLAGS) as *const u64).read(), ((channel + KIND) as *const u16).read()) };
    let ours = ours(has, flags, some) && (SELECTED.get() || show.shows(kind as u8, unsafe { how_many(((ctx + PICK_CACHE) as *const u64).read(), id, show, kind as u8) }));
    let mut hidden = lock(&HIDDEN);
    if !ours {
        if let Some(h) = hidden.as_mut() { h.remove(&id); }
        return has;
    }
    hidden.get_or_insert_default().insert(id);
    has | VIEW
}

/// How many people are in a channel, if the filter asks. `cache` is locked.
unsafe fn how_many(cache: u64, channel: u64, show: HiddenChannels, kind: u8) -> usize {
    if show.filter != HiddenFilter::VoiceWithUsers || !is_voice(kind) { return 0; }
    unsafe { voice_states(cache, channel, |s| s.len()) }
}

/// The voice states of a channel, sorted by name, from the locked cache.
pub(crate) unsafe fn voice_states<T>(cache: u64, channel: u64, look: impl FnOnce(&[u64]) -> T) -> T { unsafe {
    let [room, at, len] = row::f::<unsafe extern "C-unwind" fn(u64, u64) -> [u64; 3]>(VOICE_USERS)(cache, channel);
    let found = look(if len == 0 { &[] } else { std::slice::from_raw_parts(at as *const u64, len as usize) });
    if room != 0 { crate::gateway::free_block(at); }
    found
} }

/// Whether `channel` is a server's channel that Vinny shows where hidden ones are let through.
/// `cache` is locked.
unsafe fn let_through(cache: u64, channel: u64, by_filter: bool) -> bool {
    let Some(show) = wanted() else { return false };
    let at = unsafe { row::f::<ChannelOf>(CHANNEL)(cache + CHANNELS, &channel) };
    if at == 0 || unsafe { (at as *const u64).read() } != 1 { return false; }
    let kind = unsafe { ((at + KIND) as *const u16).read() } as u8;
    can_hide(kind) && (!by_filter || show.shows(kind, unsafe { how_many(cache, channel, show, kind) }))
}

unsafe extern "C-unwind" fn can_view(cache: u64, channel: u64) -> u64 {
    let f: unsafe extern "C-unwind" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(original(CAN_VIEW)) };
    let can = unsafe { f(cache, channel) };
    match VIEWABLE.get() {
        Some(by_filter) if can & 1 == 0 => unsafe { let_through(cache, channel, by_filter) as u64 },
        _ => can,
    }
}

unsafe extern "C-unwind" fn can_use(cache: u64, channel: u64) -> u64 {
    let f: unsafe extern "C-unwind" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(original(CAN_USE)) };
    let can = unsafe { f(cache, channel) };
    match VIEWABLE.get() {
        Some(by_filter) if can & 1 == 0 => unsafe { let_through(cache, ((channel + ID) as *const u64).read(), by_filter) as u64 },
        _ => can,
    }
}

/// Back and forward find a hidden channel's page again.
unsafe extern "C-unwind" fn can_go(cache: u64, channel: u64) -> u64 {
    let f: unsafe extern "C-unwind" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(original(CAN_GO)) };
    let can = unsafe { f(cache, channel) };
    if GOING.take() && can & 1 == 0 { unsafe { let_through(cache, channel, false) as u64 } } else { can }
}
extern "C" fn go_starts(_: u64, _: Regs) { GOING.set(wanted().is_some()); }
extern "C" fn go_ends(_: u64, _: Regs) { GOING.set(false); }

#[repr(C)]
struct Place { can_view: u64, channel: u64 }
unsafe extern "C-unwind" fn active_now(cache: u64, voice: u64, user: u64) -> Place {
    let f: unsafe extern "C-unwind" fn(u64, u64, u64) -> Place = unsafe { std::mem::transmute(original(ACTIVE_NOW)) };
    let at = unsafe { f(cache, voice, user) };
    // No channel: they are in none.
    if at.can_view & 1 != 0 || at.channel == 0 { return at; }
    Place { can_view: unsafe { let_through(cache, at.channel, false) } as u64, ..at }
}

extern "C" fn hashtag_starts(_: u64, _: Regs) { VIEWABLE.set(wanted().map(|_| true)); }
extern "C" fn tooltip_starts(_: u64, _: Regs) { VIEWABLE.set(wanted().map(|_| false)); }
extern "C" fn viewable_ends(_: u64, _: Regs) { VIEWABLE.set(None); }

unsafe extern "C-unwind" fn may_keep(cache: u64) -> u64 {
    let f: unsafe extern "C-unwind" fn(u64) -> u64 = unsafe { std::mem::transmute(original(MAY_KEEP)) };
    if ANEW.take() { 0 } else { unsafe { f(cache) } }
}

unsafe extern "C-unwind" fn icon(kind: u64, facts: u64) -> u64 {
    let f: unsafe extern "C-unwind" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(original(ICON)) };
    let mark = (facts + MARK_AT) as *mut u8;
    if unsafe { mark.read() } != MARK { return unsafe { f(kind, facts) }; }
    // Discord reads this byte too.
    unsafe { mark.write(0) };
    if wanted().is_some_and(|w| !w.muted_with_eye) { LOCK_ICON } else { unsafe { f(kind, facts) } }
}

/// Voice channels never look muted in Discord. A hidden one with the eye does.
unsafe extern "C-unwind" fn looks_muted(kind: u64, muted: u64, selected: u64) -> u64 {
    let f: unsafe extern "C-unwind" fn(u64, u64, u64) -> u64 = unsafe { std::mem::transmute(original(LOOKS_MUTED)) };
    if DRAWING_TEXT.get() || DRAWING.get().is_some() { (selected & 1 == 0) as u64 } else { unsafe { f(kind, muted, selected) } }
}

unsafe extern "C-unwind" fn invite(cache: u64, channel: u64, other: u64) -> u64 {
    let f: unsafe extern "C-unwind" fn(u64, u64, u64) -> u64 = unsafe { std::mem::transmute(original(INVITE)) };
    if is_hidden(channel) { 0 } else { unsafe { f(cache, channel, other) } }
}

/// Discord loads a channel's messages when the mouse is on its row, and again on the press.
/// A hidden one's can't be had, and aren't asked for.
unsafe extern "C-unwind" fn hover(channel: u64, a: u64, b: u64) {
    let f: unsafe extern "C-unwind" fn(u64, u64, u64) = unsafe { std::mem::transmute(original(HOVER)) };
    if !is_hidden(channel) { unsafe { f(channel, a, b) } }
}

unsafe extern "C-unwind" fn press(channel: u64, a: u64, b: u64) {
    let f: unsafe extern "C-unwind" fn(u64, u64, u64) = unsafe { std::mem::transmute(original(PRESS)) };
    if !is_hidden(channel) { unsafe { f(channel, a, b) } }
}

type Stop = [u64; 2];
#[repr(C)]
struct Stops { room: u64, at: *mut Stop, len: usize }
/// The keys don't stop at hidden channels, as in Vencord.
unsafe extern "C-unwind" fn steps(rows: u64) -> Stops {
    let f: unsafe extern "C-unwind" fn(u64) -> Stops = unsafe { std::mem::transmute(original(STEPS)) };
    let mut stops = unsafe { f(rows) };
    if stops.len != 0 && wanted().is_some() {
        stops.len = keep(unsafe { std::slice::from_raw_parts_mut(stops.at, stops.len) }, |[_, channel]| !is_hidden(channel));
    }
    stops
}

/// Moves what `stays` to the front, in order, and says how many that are.
fn keep<T: Copy>(channels: &mut [T], stays: impl Fn(T) -> bool) -> usize {
    let mut kept = 0;
    for i in 0..channels.len() {
        if stays(channels[i]) {
            channels[kept] = channels[i];
            kept += 1;
        }
    }
    kept
}

extern "C" fn build_starts(_: u64, _: Regs) { BUILDING.set(wanted().is_some()); }
extern "C" fn build_ends(_: u64, _: Regs) { BUILDING.set(false); }

extern "C" fn pick_starts(_: u64, regs: Regs) {
    if !BUILDING.get() { return; }
    let regs = unsafe { *regs };
    let gated = unsafe { ((regs[3] + GATED_COUNT) as *const u64).read() } > 0;
    PICKING.set(wanted().map(|w| (w, gated)));
    // Discord lists the selected channel without asking for the user's permissions in it.
    if regs[1] & 1 == 0 || PICKING.get().is_none() { return; }
    unsafe {
        let at = row::f::<ChannelOf>(CHANNEL)(((regs[0] + PICK_CACHE) as *const u64).read() + CHANNELS, &regs[2]);
        if at == 0 || !can_hide(((at + KIND) as *const u16).read() as u8) { return; }
        SELECTED.set(true);
        permissions(regs[0], at);
        SELECTED.set(false);
    }
}
extern "C" fn pick_ends(_: u64, _: Regs) { PICKING.set(None); }

extern "C" fn kept_starts(_: u64, _: Regs) { ANEW.set(wanted().is_some()); }
extern "C" fn kept_ends(_: u64, _: Regs) { ANEW.set(false); }

extern "C" fn facts_start(_: u64, regs: Regs) {
    let regs = unsafe { *regs };
    ASKED.set(if is_hidden(unsafe { ((regs[0] + LISTED_ID) as *const u64).read() }) { regs[8] } else { 0 });
}
extern "C" fn facts_end(_: u64, _: Regs) {
    let at = ASKED.take();
    if at != 0 { unsafe { ((at + MARK_AT) as *mut u8).write(MARK) } }
}

extern "C" fn row_starts(_: u64, regs: Regs) {
    let regs = unsafe { *regs };
    APP.store(regs[2], Ordering::Relaxed);
    let channel = regs[0] + ROW_CHANNEL;
    DRAWING.set(unsafe { has_eye(regs[0]) }.then(|| {
        let muted = (channel + LISTED_MUTED) as *mut u8;
        Row { channel, muted: unsafe { muted.replace(1) }, element: regs[8] }
    }));
}
extern "C" fn row_ends(_: u64, _: Regs) {
    let Some(row) = DRAWING.take() else { return };
    unsafe { ((row.channel + LISTED_MUTED) as *mut u8).write(row.muted) };
    let _ = std::panic::catch_unwind(|| unsafe { with_eye(row.element as *mut Element) });
}

unsafe fn has_eye(row: u64) -> bool {
    wanted().is_some_and(|w| w.muted_with_eye) && is_hidden(unsafe { ((row + ROW_CHANNEL + LISTED_ID) as *const u64).read() })
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn text_row(at: u64, a: u64, b: u64, c: u64, d: u64, e: u64, g: u64) -> u64 { unsafe {
    let f: unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(original(TEXT_ROW));
    if !has_eye(at) { return f(at, a, b, c, d, e, g); }
    struct Done;
    impl Drop for Done { fn drop(&mut self) { DRAWING_TEXT.set(false) } }
    DRAWING_TEXT.set(true);
    let done = Done;
    let node = f(at, a, b, c, d, e, g);
    drop(done);
    let inside = row::f::<unsafe extern "C-unwind" fn(*const u64) -> u64>(IN_NODE)(&node);
    row::f::<unsafe extern "C-unwind" fn(u64, *const [u64; 4])>(ADD_CHILD)(inside, &eye_child());
    node
} }

/// The kind of a node's child that is a counted object and draws itself.
const DRAWS_ITSELF: u64 = 4;

/// Draws such a child: `(&its word, the style it is asked to be drawn with, app)`.
pub(crate) type Drawn = unsafe extern "C-unwind" fn(*const u64, u64, u64) -> Element;

/// A node's child that `drawn` draws, with a word of its own. It is never let go of: Discord only counts it.
pub(crate) fn own_child(word: u64, drawn: Drawn) -> [u64; 4] {
    let theirs = |of: Range| unsafe { row::f::<u64>(of) };
    // Its count, its count of weak references, and its word.
    let object: &'static [u64; 3] = Box::leak(Box::new([1 << 40, 1, word]));
    // How to drop it, its size and alignment, and its methods.
    let methods: &'static [u64; 10] = Box::leak(Box::new([0, 8, 8, eye_id as *const () as u64, theirs(NO_STYLE), theirs(NO_WATCH), theirs(NO_TELL),
        drawn as *const () as u64, eye_kept as *const () as u64, eye_styled as *const () as u64]));
    [DRAWS_ITSELF, object.as_ptr() as u64, methods.as_ptr() as u64, 0]
}

/// The eye as a node's child. There is one.
fn eye_child() -> [u64; 4] {
    static CHILD: std::sync::OnceLock<[u64; 4]> = std::sync::OnceLock::new();
    *CHILD.get_or_init(|| own_child(0, eye_drawn))
}

#[repr(C)]
struct Id { index: u64, version: u64 }
/// No entity of Discord's has this id: the versions of its ids start at 1.
extern "C" fn eye_id(_: u64) -> Id { Id { index: u32::MAX as u64, version: 0 } }
#[repr(C)]
struct Key([u64; 5]);
/// No key to keep what was drawn under.
extern "C" fn eye_kept(_: u64) -> Key { Key([0; 5]) }
/// It takes no style.
extern "C" fn eye_styled(_: u64) -> u64 { 0 }
unsafe extern "C-unwind" fn eye_drawn(_: *const u64, style: u64, _app: u64) -> Element { unsafe {
    row::f::<unsafe extern "C-unwind" fn(u64)>(DROP_STYLE)(style);
    if !ui::enabled() { return Element([0; 4]); }
    std::panic::catch_unwind(|| ui::finish(eye(15.0))).unwrap_or(Element([0; 4]))
} }

const EYE_GROUP: &str = "vinny-hidden-channel";

/// Puts the row at `at` in a box of its own, with Vencord's eye at the right.
unsafe fn with_eye(at: *mut Element) { unsafe {
    if !ui::enabled() { return; }
    let mut row = ui::div();
    ui::style(&mut row).flex_column().width_fraction(1.0);
    ui::add_element(&mut row, at.read());
    ui::add_div(&mut row, eye(7.0));
    at.write(ui::finish(row));
} }

/// Vencord's eye with its tooltip, `right` pixels from the right edge of what it is put in: under
/// Discord's invite button.
unsafe fn eye(right: f32) -> ui::Div { unsafe {
    let mut eye = ui::div();
    ui::style(&mut eye).absolute().top(0.0).bottom(0.0).right(right).flex_row().center();
    ui::add_icon(&mut eye, "icons/EyeSlash.svg", 16.0, themed("channel-icon", GREY));
    if ui::group(&mut eye, EYE_GROUP) { crate::composer::add_tip(&mut eye, EYE_GROUP, EYE_TIP, false); }
    eye
} }

/// Hooks the channel list if this is the build Vinny knows. Before Discord's main (no other
/// threads yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &GUARDS)?;
    for range in HOOKS { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    crate::hidden_page::install(m, slide)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    let new = [can_use as *const () as usize, steps as *const () as usize, can_go as *const () as usize, text_row as *const () as usize, permissions as *const () as usize, may_keep as *const () as usize, icon as *const () as usize, looks_muted as *const () as usize, invite as *const () as usize, hover as *const () as usize, press as *const () as usize, can_view as *const () as usize, active_now as *const () as usize];
    for ((range, new), original) in REPLACED.into_iter().zip(new).zip(&ORIGINALS) {
        let hook = unsafe { vinny_hook::inline::install(at(range), new)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    for (range, before, after) in AROUND {
        std::mem::forget(unsafe { vinny_hook::inline::around(at(range), 0, before, after)? });
    }
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn what_discord_lists_by_itself_stays_discords() {
        assert!(ours(0, OBFUSCATED, true) && ours(0, 0, false));
        assert!(!ours(0, 0, true), "maybe behind a paid role: Discord shows its own page for it");
        assert!(!ours(VIEW, OBFUSCATED, false) && !ours(VIEW, 0, false));
    }

    #[test]
    fn the_keys_skip_hidden_channels() {
        let mut channels = [1, 2, 3, 4];
        assert_eq!(keep(&mut channels, |c| c % 2 == 0), 2);
        assert_eq!(channels[..2], [2, 4]);
        assert_eq!(keep(&mut [0; 0], |_| true), 0);
    }

    #[test]
    fn without_hooks_nothing_is_on() {
        set(Some(HiddenChannels { filter: vinny::core::HiddenFilter::All, muted_with_eye: false }));
        assert!(wanted().is_none());
        set(None);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKS { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        for (range, ..) in AROUND { assert!(!reads_stack_arguments(&code(&m, range)), "+{:#x} takes arguments on the stack", range.0); }
        // Discord's search takes two; hooking it crashed at the first letter typed.
        assert!(reads_stack_arguments(&code(&m, (0xb22fe60, 0xb230e00, 0))));
    }

    /// Whether it loads from above its frame: `[x29, #0x10]` and up.
    pub(crate) fn reads_stack_arguments(code: &[u32]) -> bool {
        code.iter().any(|&w| w >> 5 & 31 == 29 && (w & 0x3b40_0000 == 0x3940_0000 && w >> 10 & 0xfff != 0
            || w & 0x3bc0_0000 == 0x2940_0000 && (1..64).contains(&(w >> 15 & 0x7f))))
    }

    pub(crate) fn code(m: &vinny_hook::macho::MachO, range: Range) -> Vec<u32> {
        let text = m.section("__TEXT", "__text").unwrap();
        let at = (text.offset as u64 + range.0 + m.text_base - text.addr) as usize;
        m.data[at..at + (range.1 - range.0) as usize].chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect()
    }
}
