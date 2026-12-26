//! BlurNSFW: pictures and videos in the messages of age-restricted channels are blurred until
//! the mouse is over them, as Vencord's `filter: blur(…)` with `transition: filter 0.2s`.
//!
//! Research: `vault/Research/Media Plugins - Blur.md`.
//!
//! Stable 2.0.102170 [V]:
//! - Which messages: the message renderer [`RENDER`] gets each message it draws (its id and
//!   channel) and the session. Vinny asks Discord's cache there whether the channel is
//!   age-restricted. The renderer takes the same lock itself a few lines on, so it is free there.
//! - The blur: Discord names each picture's box with [`SET_ID`]. Vinny then calls Discord's own
//!   setter for a box's blur, [`BLUR`]. Everything in the box is drawn as one blurred group.
//! - The hover: [`EFFECT`] paints such a group from a copy of its values. Vinny lowers the blur in
//!   the copy, and cuts the group off at the box's edges: a blur spreads three times its size.
//!
//! No id is logged (D15).
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::collections::HashMap;
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vinny_hook::inline::safe_read;

use crate::deleted_media::{cubic_bezier, inside, mouse, painting_row, read_rect, word, ENTITY_STACK};
use crate::emoji_facts::{ChannelOf, Location, Lock, Locked, Unlock, CHANNEL, CHANNELS, LOCK, UNLOCK};
use crate::message_row::{self as row, f, Range};
use crate::send_wait::{on_main, on_main_after};

/// `(&item, .., x5: session, ..)`: draws a message. Probed; it has arguments on the stack.
const RENDER: Range = (0x67317a0, 0x6733d34, 0x46ec59c87cbe3be3);
/// `(box, &mut String) -> box`: a box's id. Replaced (also by `deleted_media.rs`).
const SET_ID: Range = (0x916ca70, 0x916cb54, 0x5048b49bfe2c1cb2);
/// `(window, &bounds, &effect, &closure)`: paints a group. Replaced (also probed there).
const EFFECT: Range = (0x9daf964, 0x9db0140, 0xae9b83b306de5146);
/// `Window::dispatch_event`. Probed (also there).
const DISPATCH: Range = (0xaa02080, 0xaa05854, 0x905c1192ec82c3ea);
/// `(box, px) -> box`: its blur.
const BLUR: Range = (0x7d5b7c4, 0x7d5b82c, 0xf449e10e1907d89a);
/// `(session) -> &client`.
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// `(&key) -> f32`: a number kept per thread; and the one a box's blur is multiplied with.
const NUMBER: Range = (0xa73df64, 0xa73df94, 0x28914284f2fe2743);
const SCALE_KEY: u64 = 0x1a3be0f8;
const SCALE_OF: Range = (0x9da3f98, 0x9da3fb8, 0x44a2eb8b1cf9a7a6);
const HOOKED: [Range; 4] = [RENDER, SET_ID, EFFECT, DISPATCH];
const CALLED: [Range; 6] = [BLUR, CLIENT_REF, NUMBER, LOCK, UNLOCK, CHANNEL];
/// Not called; each shows that something used here still holds.
const RELIED: [Range; 16] = [
    // What the setter calls: the box's own copy of its style.
    (0x9c76ba8, 0x9c76c00, 0xcaf4d4d2c8811702),
    (0x9d01204, 0x9d012d0, 0x0a90b958e92e56d6),
    // From the style to the group: the lowering, the div builder, the group's maker, its paint,
    // the copy that paint hands on, its prepaint.
    (0x9caf2c0, 0x9cb4e80, 0x73da567bf2edbda6),
    (0xeccf8e4, 0xecd8e40, 0xc8546dd2c8495da3),
    (0x9e54144, 0x9e54268, 0xf986546905ef076d),
    (0x9f61364, 0x9f61880, 0x5a0c651e5856b066),
    (0x9eef088, 0x9eef350, 0x73f9389e08fb09f6),
    (0x9f61880, 0x9f61c54, 0x81cc449d2a1e4382),
    // The renderer's lock is `LOCK`; a message's JSON has its channel from beside its id.
    (0xbc73944, 0xbc73954, 0x3501121df55a4eb1),
    (0xe6b33ec, 0xe6b3b6c, 0x2549729d375d6189),
    // The boxes whose ids are read: tiles, embeds, their pictures and videos.
    (0x677c6d8, 0x677cca4, 0xf51f7748ad13c7f7),
    (0x67845cc, 0x6784adc, 0x3661bb2455ab09be),
    (0x67838e0, 0x6783d94, 0xc4bf89c902aefad3),
    (0x675a4c4, 0x675bba8, 0x6ddc7161d042dfd5),
    (0x6759e34, 0x675a08c, 0x34e4f1ee02ac380c),
    (0x66d60c8, 0x66d61e8, 0x2cb6c8d1055d8d38),
];

/// In the renderer's item: its message, counted. In that: the message's id, then its channel.
const ITEM_MESSAGE: u64 = 0x7e0;
const MESSAGE_ID: u64 = 0x1f8;
/// In a channel's record (as `hidden_page.rs` reads it): has it a server; its category, or a
/// thread's channel, and whether it has one; its type; whether it is age-restricted.
const SERVER: usize = 0x0;
const PARENT: usize = 0x10;
const KIND: usize = 0xbc;
const NSFW: usize = 0xbe;
const RECORD: usize = 0xc0;
const THREADS: [u16; 3] = [10, 11, 12];

/// In an effect: blur and saturation.
const EFFECT_BLUR: u64 = 0x74;
const SATURATION: u64 = 0x78;
/// Full colour to the eye, but still a group: its prepaint was one (as in `deleted_media.rs`).
const STILL_A_GROUP: f32 = 0.999;
/// In a window: the visible parts, innermost last (room, pointer, length), and its pixel scale.
const MASKS: u64 = 0x2e68;
const PIXELS: u64 = 0x43b8;
/// Discord's own upper end for a blur on one of its ways to the group, before the pixel scale.
const MOST_PIXELS: f32 = 532.0;

/// Added to the blur, so that Vinny's groups are told from Discord's own (whole numbers).
const MARK: f32 = 0.0137;

static HERE: Location = Location::of(b"vinny/blur_nsfw.rs\0");
static BASE: AtomicU64 = AtomicU64::new(0);
static SET_ID_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static EFFECT_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// The blur in px, as bits; 0: off.
static AMOUNT: AtomicU32 = AtomicU32::new(0);

fn amount() -> f32 { f32::from_bits(AMOUNT.load(Ordering::Relaxed)) }

// ------------------------------------------------------------------ the settings

#[derive(Clone, Debug, PartialEq)]
pub struct Settings { amount: f32, ignored: Vec<u64> }

/// The options in the plugin's tweak: `blur-nsfw:<px>:<id>,<id>`.
pub fn settings(id: &str) -> Option<Settings> {
    let (amount, ignored) = id.strip_prefix("blur-nsfw:")?.split_once(':')?;
    let amount = amount.parse().ok().filter(|a: &f32| a.is_finite() && *a >= 0.0)?;
    Some(Settings { amount, ignored: ignored.split(',').filter(|i| !i.is_empty()).map(|i| i.parse().ok()).collect::<Option<_>>()? })
}

pub fn set(to: Option<Settings>) {
    let to = to.unwrap_or(Settings { amount: 0.0, ignored: vec![] });
    {
        let mut s = state();
        s.ignored = to.ignored;
        s.messages.clear();
        s.boxes.clear();
    }
    AMOUNT.store(to.amount.to_bits(), Ordering::Relaxed);
    crate::window_refresh::soon(row::any_app().unwrap_or(0));
}

// ------------------------------------------------------------------ which messages

/// What the cache says about a channel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Channel { restricted: bool, parent: Option<u64> }

impl Channel {
    /// From its record, and its parent's if it has one. A thread is as its channel is.
    fn of(record: &[u8], parent: Option<&[u8]>) -> Option<Channel> {
        let at = |i: usize| Some(u64::from_le_bytes(record.get(i..i + 8)?.try_into().ok()?));
        let kind = u16::from_le_bytes(record.get(KIND..KIND + 2)?.try_into().ok()?);
        let marked = |r: &[u8]| r.get(NSFW) == Some(&1);
        // A direct message has no server, and is never blurred.
        let server = at(SERVER)? == 1;
        let thread = THREADS.contains(&kind);
        Some(Channel {
            restricted: server && (marked(record) || thread && parent.is_some_and(marked)),
            parent: if at(PARENT)? == 1 { at(PARENT + 8) } else { None },
        })
    }

    /// Vencord's `shouldBlur`.
    fn blurred(&self, id: u64, ignored: &[u64]) -> bool {
        self.restricted && !ignored.contains(&id) && !self.parent.is_some_and(|p| ignored.contains(&p))
    }
}

/// How long what the cache said about a channel is used.
const FRESH: Duration = Duration::from_secs(1);
/// With this many messages all are forgotten; those on screen are noted again as they are drawn.
const MOST_MESSAGES: usize = 8192;

/// # Safety
/// `client` is the session's, on a thread that doesn't have the cache's lock.
unsafe fn ask(client: u64, channel: u64) -> Option<Channel> {
    let cache = crate::cached_messages::cache_of(client)?;
    let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
    let record = |id: u64| {
        let at = f::<ChannelOf>(CHANNEL)(locked.cache() + CHANNELS, &id);
        if at == 0 { None } else { safe_read(at, RECORD) }
    };
    let own = record(channel)?;
    let parent = Channel::of(&own, None)?.parent.and_then(record);
    Channel::of(&own, parent.as_deref())
}

/// Discord draws a message.
extern "C" fn rendering(_: u64, regs: *const [u64; 9]) {
    if amount() == 0.0 { return; }
    let _ = catch_unwind(|| unsafe {
        let ids = word((*regs)[0] + ITEM_MESSAGE).and_then(|m| safe_read(m + MESSAGE_ID, 16));
        let Some(ids) = ids else { return };
        let id = |i: usize| u64::from_le_bytes(ids[i..i + 8].try_into().unwrap());
        let (message, channel) = (id(0), id(8));
        let now = Instant::now();
        let known = state().channels.get(&channel).filter(|(_, at)| now.duration_since(*at) < FRESH).map(|(c, _)| *c);
        let facts = known.unwrap_or_else(|| {
            let client = f::<unsafe extern "C-unwind" fn(u64) -> u64>(CLIENT_REF)((*regs)[5]);
            // Not in the cache: nothing says that it is age-restricted.
            let facts = ask(client, channel).unwrap_or_default();
            let mut s = state();
            s.channels.retain(|_, (_, at)| now.duration_since(*at) < FRESH);
            s.channels.insert(channel, (facts, now));
            facts
        });
        let mut s = state();
        if s.messages.len() >= MOST_MESSAGES { s.messages.clear(); }
        let blurred = facts.blurred(channel, &s.ignored);
        s.messages.insert(message, blurred);
    });
}

// ------------------------------------------------------------------ the blur

/// Stickers' boxes are `media-{message}-{3000 + i}`; a message has at most three. An embed's
/// pictures can have any other number.
const STICKERS: std::ops::Range<u64> = 3000..3100;

/// The two numbers in the id of a picture's or video's box.
fn picture(id: &[u8]) -> Option<(u64, u64)> {
    let id = std::str::from_utf8(id).ok()?;
    let (sticker_too, rest) = match id.strip_prefix("media-") {
        Some(rest) => (true, rest),
        None => (false, id.strip_prefix("embed-image-").or_else(|| id.strip_prefix("embed-placeholder-media-"))?),
    };
    let number = |s: &str| if s.bytes().all(|b| b.is_ascii_digit()) { s.parse::<u64>().ok() } else { None };
    let (a, b) = rest.split_once('-')?;
    let (a, b) = (number(a)?, number(b)?);
    (!(sticker_too && STICKERS.contains(&b))).then_some((a, b))
}

/// Whether the box about to get the id in `string` (room, pointer, length) is to be blurred.
unsafe fn to_blur(string: *const u64) -> bool {
    let (at, len) = (*string.add(1), *string.add(2));
    if !(9..=80).contains(&len) || !matches!(safe_read(at, 1).as_deref(), Some(b"m" | b"e")) { return false; }
    let Some((a, b)) = safe_read(at, len as usize).and_then(|id| picture(&id)) else { return false };
    let s = state();
    // A message drawn in another's place (the one a thread starts with) goes by the row it is in.
    let row = || row::drawing_row().and_then(|r| s.messages.get(&r.message));
    s.messages.get(&a).or_else(|| s.messages.get(&b)).or_else(row).copied().unwrap_or(false)
}

/// Discord's box id setter, replaced.
unsafe extern "C-unwind" fn set_id(handle: u64, id: *mut u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, *mut u64) -> u64 = std::mem::transmute(SET_ID_ORIGINAL.load(Ordering::Relaxed) as usize);
    let amount = amount();
    // The id is freed inside the setter: read it first.
    let blur = amount > 0.0 && catch_unwind(|| to_blur(id)).unwrap_or(false);
    let handle = original(handle, id);
    if !blur { return handle; }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log("BlurNSFW: blurred a picture"));
    f::<unsafe extern "C-unwind" fn(u64, f32) -> u64>(BLUR)(handle, amount + MARK)
}

/// Whether a group's blur is one Vinny set: `amount` and the mark, times Discord's scale, under
/// its upper end.
fn ours(blur: f32, amount: f32, scale: f32, pixels: f32) -> bool {
    let whole = (amount + MARK) * scale;
    let close = |to: f32| (blur - to).abs() <= to * 1e-5;
    amount > 0.0 && (close(whole) || pixels > 0.0 && whole > MOST_PIXELS / pixels && close(MOST_PIXELS / pixels))
}

/// Where two boxes (x, y, width, height) overlap.
fn overlap(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let (w, h) = ((a[0] + a[2]).min(b[0] + b[2]) - x, (a[1] + a[3]).min(b[1] + b[3]) - y);
    (w > 0.0 && h > 0.0).then_some([x, y, w, h])
}

/// The innermost visible part on `window`'s list: where it is kept.
fn mask_at(window: u64) -> Option<*mut [f32; 4]> {
    let (list, len) = (word(window + MASKS)?, word(window + MASKS + 8)?);
    (list != 0 && (1..=4096).contains(&len)).then(|| (list + (len - 1) * 16) as *mut [f32; 4])
}

thread_local! {
    /// Inside one of Vinny's groups: a picture's box can be in an embed's picture's box.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    /// The pictures under the mouse at the last check.
    static OVER: std::cell::RefCell<Vec<Key>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// While one of Vinny's groups paints; what it changed is put back at its end, or if Discord panics.
struct Painting { window: u64, mask: Option<[f32; 4]> }

impl Drop for Painting {
    fn drop(&mut self) {
        INSIDE.set(false);
        // The list is as long as before, but may have moved.
        if let (Some(was), Some(at)) = (self.mask, mask_at(self.window)) { unsafe { at.write_unaligned(was) }; }
    }
}

/// A group is about to paint: if it is Vinny's, its blur follows the mouse.
unsafe fn follow(window: u64, bounds: u64, effect: u64) -> Option<Painting> {
    let amount = amount();
    let blur = (effect + EFFECT_BLUR) as *mut f32;
    if amount == 0.0 || *blur <= 0.0 { return None; }
    let scale = f::<unsafe extern "C-unwind" fn(u64) -> f32>(NUMBER)(BASE.load(Ordering::Relaxed) + SCALE_KEY);
    let pixels = f32::from_le_bytes(safe_read(window + PIXELS, 4)?.try_into().ok()?);
    if !ours(*blur, amount, scale, pixels) { return None; }
    let saturation = (effect + SATURATION) as *mut f32;
    let clear = || { *blur = 0.0; if *saturation >= STILL_A_GROUP { *saturation = STILL_A_GROUP; } };
    if INSIDE.get() { clear(); return None; }
    let rect = read_rect(bounds)?;
    let mask = mask_at(window);
    let was = mask.map(|at| at.read_unaligned());
    let seen = was.map_or(Some(rect), |m| overlap(m, rect));
    let left = seen.map_or(1.0, |seen| {
        let Some(key) = key(window, rect) else { return 1.0 };
        let hovered = mouse(window).is_some_and(|p| inside(seen, p));
        let (left, running) = state().painted(key, seen, hovered, Instant::now());
        if running { tick_soon(); }
        left
    });
    if left <= 0.0 { clear(); } else { *blur *= left; }
    if let (Some(at), Some(seen)) = (mask, seen) { at.write_unaligned(seen); }
    INSIDE.set(true);
    Some(Painting { window, mask: was.filter(|_| seen.is_some()) })
}

/// Discord's paint of a group, replaced.
unsafe extern "C-unwind" fn effect(window: u64, bounds: u64, effect: u64, closure: u64) {
    let original: unsafe extern "C-unwind" fn(u64, u64, u64, u64) = std::mem::transmute(EFFECT_ORIGINAL.load(Ordering::Relaxed) as usize);
    let _painting = catch_unwind(|| follow(window, bounds, effect)).ok().flatten();
    original(window, bounds, effect, closure)
}

// ------------------------------------------------------------------ the hover

/// Vencord's `transition: filter 0.2s`, with CSS' usual `ease`.
const FADE: f32 = 0.2;
fn ease(x: f32) -> f32 { cubic_bezier(0.25, 0.1, 0.25, 1.0, f64::from(x)) as f32 }
const FRAME: Duration = Duration::from_millis(8);
/// A fade whose end no paint has drawn this long after it (its row is gone) is given up.
const LATE: Duration = Duration::from_millis(100);

/// How much of the blur is left (1 all, 0 none), on its way from `from` to `to` in `length` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade { from: f32, to: f32, start: Instant, length: f32 }

impl Fade {
    fn eased(&self, now: Instant) -> f32 {
        if self.length <= 0.0 { return 1.0; }
        ease((now.saturating_duration_since(self.start).as_secs_f32() / self.length).min(1.0))
    }
    fn value(&self, now: Instant) -> f32 { self.from + (self.to - self.from) * self.eased(now) }
    fn over(&self, now: Instant) -> bool { now >= self.start + Duration::from_secs_f32(self.length) }
    /// CSS turns a running transition back in the share of the time it has got through.
    fn toward(self, to: f32, now: Instant) -> Fade {
        if to == self.to { return self; }
        let part = if self.over(now) { 1.0 } else { let was = self.length / FADE; (self.eased(now) * was + 1.0 - was).clamp(0.0, 1.0) };
        Fade { from: self.value(now), to, start: now, length: FADE * part }
    }
}

/// A picture on screen: the App and window, its chat row and innermost view, and where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key { app: u64, window: u64, row: u64, view: u64, rect: [f32; 4] }
/// `seen`: its visible part.
#[derive(Clone, Copy, Debug)]
struct Picture { key: Key, seen: [f32; 4], fade: Fade, painted: Instant, settled: bool }

/// The picture painting now. Outside the chat (pins, search) there is only a view.
fn key(window: u64, rect: [f32; 4]) -> Option<Key> {
    if let Some((app, row, view)) = painting_row(window) { return Some(Key { app, window, row, view, rect }); }
    let (list, len) = (word(window + ENTITY_STACK)?, word(window + ENTITY_STACK + 8)?);
    if list == 0 || !(1..=256).contains(&len) { return None; }
    let view = word(list + (len - 1) * 8)?;
    Some(Key { app: row::any_app()?, window, row: view, view, rect })
}

#[derive(Default)]
struct State {
    ignored: Vec<u64>,
    channels: HashMap<u64, (Channel, Instant)>,
    /// The messages drawn, and whether their pictures are blurred.
    messages: HashMap<u64, bool>,
    boxes: Vec<Picture>,
}

/// Held for moments only, and never while Discord's functions run.
fn state() -> MutexGuard<'static, State> {
    static STATE: std::sync::LazyLock<Mutex<State>> = std::sync::LazyLock::new(Default::default);
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

const MOST_BOXES: usize = 512;

impl State {
    /// A picture paints: how much of its blur is left, and whether that is still changing.
    fn painted(&mut self, key: Key, seen: [f32; 4], hovered: bool, now: Instant) -> (f32, bool) {
        let to = if hovered { 0.0 } else { 1.0 };
        // A view paints all it has in one go: what it painted earlier is elsewhere now, or gone.
        self.boxes.retain(|b| b.key == key || (b.key.row, b.key.view) != (key.row, key.view) || now.duration_since(b.painted) < Duration::from_millis(30));
        let at = self.boxes.iter().position(|b| b.key == key).unwrap_or_else(|| {
            if self.boxes.len() >= MOST_BOXES { self.boxes.remove(0); }
            self.boxes.push(Picture { key, seen, fade: Fade { from: to, to, start: now, length: 0.0 }, painted: now, settled: true });
            self.boxes.len() - 1
        });
        let b = &mut self.boxes[at];
        b.fade = b.fade.toward(to, now);
        (b.seen, b.painted, b.settled) = (seen, now, b.fade.over(now));
        (b.fade.value(now), !b.settled)
    }

    /// The pictures to draw again for their fades.
    fn fading(&mut self, now: Instant) -> Vec<Key> {
        self.boxes.iter_mut().filter(|b| !b.settled).map(|b| {
            b.settled = now >= b.fade.start + Duration::from_secs_f32(b.fade.length) + LATE;
            b.key
        }).collect()
    }
}

fn redraw(pictures: &[Key]) {
    let mut views: Vec<(u64, u64)> = pictures.iter().flat_map(|k| [(k.app, k.row), (k.app, k.view)]).collect();
    views.sort_unstable();
    views.dedup();
    for (app, view) in views { crate::settings_page::notify_entity(app, view); }
}

/// One frame from now what fades is drawn again; one timer at a time, none while nothing fades.
fn tick_soon() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if WAITING.swap(true, Ordering::AcqRel) { return; }
    on_main_after(FRAME, Box::new(|| {
        WAITING.store(false, Ordering::Release);
        let fading = state().fading(Instant::now());
        if !fading.is_empty() { redraw(&fading); tick_soon(); }
    }));
}

/// The pictures the mouse went onto or off.
fn changed(was: &[Key], now: &[Key]) -> Vec<Key> {
    was.iter().filter(|k| !now.contains(k)).chain(now.iter().filter(|k| !was.contains(k))).copied().collect()
}

/// Moving the mouse draws nothing by itself: after an event, the picture it went onto or off is.
extern "C" fn dispatched(_: u64, _: *const [u64; 9]) {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if amount() == 0.0 || WAITING.swap(true, Ordering::AcqRel) { return; }
    on_main(Box::new(|| {
        WAITING.store(false, Ordering::Release);
        let mut last = (0, None);
        // All of them: one left by a closed popout may lie over the picture that is there now.
        let now: Vec<Key> = state().boxes.iter().filter(|b| {
            if last.0 != b.key.window { last = (b.key.window, mouse(b.key.window)); }
            last.1.is_some_and(|p| inside(b.seen, p))
        }).map(|b| b.key).collect();
        let changed = changed(&OVER.replace(now.clone()), &now);
        if !changed.is_empty() { redraw(&changed); }
    }));
}

// ------------------------------------------------------------------ hooks

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for r in HOOKED.into_iter().chain(CALLED).chain(RELIED).chain([SCALE_OF]) {
        if crate::settings_menu::section_hash(m, r) != Some(r.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)); }
    }
    for r in HOOKED { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    Ok(())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    row::prepare(m, slide, &CALLED)?;
    let base = m.text_base + slide;
    if word(base + SCALE_KEY) != Some(base + SCALE_OF.0) { return Err("the scale of a blur isn't where Vinny knows it".into()); }
    BASE.store(base, Ordering::Relaxed);
    let at = |r: Range| (base + r.0) as usize;
    unsafe {
        use vinny_hook::inline::{install, probe};
        // Until the last one is in, nothing shows: a blurred box needs the first two.
        let hook = install(at(EFFECT), effect as *const () as usize)?;
        EFFECT_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
        std::mem::forget(probe(at(DISPATCH), 0, dispatched)?);
        std::mem::forget(probe(at(RENDER), 0, rendering)?);
        let hook = install(at(SET_ID), set_id as *const () as usize)?;
        SET_ID_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_left_behind_does_not_hide_the_picture_under_it() {
        let k = |view| Key { app: 1, window: 2, row: view, view, rect: [0.0; 4] };
        let (left, chat) = (k(3), k(4));
        assert_eq!(changed(&[], &[left, chat]), [left, chat], "both are drawn again");
        assert_eq!(changed(&[left, chat], &[left]), [chat], "off the picture, still over the old box");
        assert!(changed(&[left], &[left]).is_empty());
    }

    #[test]
    fn the_options_come_from_the_tweak() {
        assert_eq!(settings("blur-nsfw:10:"), Some(Settings { amount: 10.0, ignored: vec![] }));
        assert_eq!(settings("blur-nsfw:2.5:12,34"), Some(Settings { amount: 2.5, ignored: vec![12, 34] }));
        for no in ["blur-nsfw", "blur-nsfw:x:", "blur-nsfw:-1:", "blur-nsfw:NaN:", "blur-nsfw:1:a", "show-connections:32:6"] { assert_eq!(settings(no), None, "{no}"); }
    }

    #[test]
    fn only_pictures_and_videos_are_blurred() {
        for (id, is) in [("media-12-0", Some((12, 0))), ("media-12-9", Some((12, 9))), ("embed-image-7-8", Some((7, 8))), ("embed-placeholder-media-7-8", Some((7, 8))),
            // An embed's own number, however big.
            ("media-12-987654321", Some((12, 987654321))), ("embed-image-7-3000", Some((7, 3000)))] { assert_eq!(picture(id.as_bytes()), is, "{id}"); }
        for no in ["media-12-3000", "media-12-3002", "non-visual-1-2", "embed-audio-1-2", "media-caption-1-2", "media-tile-1", "media-1", "media-1-2-box", "media--2", "media-+1-2", "embed-gallery-1-2"] {
            assert_eq!(picture(no.as_bytes()), None, "{no}");
        }
    }

    fn record(server: bool, parent: Option<u64>, kind: u16, nsfw: u8) -> Vec<u8> {
        let mut r = vec![0u8; RECORD];
        if server { (r[SERVER], r[SERVER + 8]) = (1, 5); }
        if let Some(p) = parent { r[PARENT] = 1; r[PARENT + 8..PARENT + 16].copy_from_slice(&p.to_le_bytes()); }
        r[KIND..KIND + 2].copy_from_slice(&kind.to_le_bytes());
        r[NSFW] = nsfw;
        r
    }

    #[test]
    fn a_thread_is_as_its_channel_and_a_dm_never() {
        let restricted = |r: Vec<u8>, p: Option<Vec<u8>>| Channel::of(&r, p.as_deref()).unwrap().restricted;
        assert!(restricted(record(true, None, 0, 1), None));
        assert!(!restricted(record(true, None, 0, 0), None));
        assert!(!restricted(record(false, None, 1, 1), None), "a direct message");
        assert!(restricted(record(true, Some(9), 11, 0), Some(record(true, None, 0, 1))), "a thread");
        assert!(!restricted(record(true, Some(9), 11, 0), Some(record(true, None, 0, 0))));
        assert!(!restricted(record(true, Some(9), 0, 0), Some(record(true, None, 4, 1))), "a channel isn't as its category");
        assert_eq!(Channel::of(&record(true, Some(9), 0, 1), None), Some(Channel { restricted: true, parent: Some(9) }));
        assert_eq!(Channel::of(&[0; 8], None), None);
    }

    #[test]
    fn ignored_by_its_own_id_or_its_parents() {
        let c = Channel { restricted: true, parent: Some(9) };
        assert!(c.blurred(1, &[]) && c.blurred(1, &[2, 3]));
        assert!(!c.blurred(1, &[2, 1]) && !c.blurred(1, &[9]));
        assert!(!Channel { restricted: false, parent: None }.blurred(1, &[]));
    }

    #[test]
    fn discords_own_blurs_are_left_alone() {
        for scale in [0.5, 0.67, 0.9, 1.0, 1.1, 1.25, 1.5, 2.0] {
            assert!(ours((10.0 + MARK) * scale, 10.0, scale, 2.0));
            for theirs in [4.0, 10.0, 16.0, 96.0, 200.0] { assert!(!ours(theirs * scale, 10.0, scale, 2.0), "{theirs} at {scale}"); }
        }
        assert!(ours(MOST_PIXELS / 2.0, 200.0, 2.0, 2.0), "cut to Discord's upper end");
        assert!(!ours(MOST_PIXELS / 2.0, 10.0, 1.0, 2.0));
        assert!(!ours(MARK, 0.0, 1.0, 2.0), "off");
    }

    const KEY: Key = Key { app: 1, window: 2, row: 3, view: 4, rect: [0.0, 0.0, 10.0, 10.0] };

    #[test]
    fn fades_as_css_does() {
        let (mut s, start) = (State::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        let mut paint = |hovered, ms| s.painted(KEY, KEY.rect, hovered, at(ms));
        assert_eq!(paint(false, 0), (1.0, false), "blurred from the first paint");
        assert_eq!(paint(true, 1000), (1.0, true));
        // CSS' ease is at 0.8024 half-way.
        let (left, running) = paint(true, 1100);
        assert!((left - 0.1976).abs() < 0.001 && running, "{left}");
        // Back again: from there, in 0.8024 of the time.
        let (left, _) = paint(false, 1100);
        assert!((left - 0.1976).abs() < 0.001);
        assert!(paint(false, 1255).1);
        assert_eq!(paint(false, 1262), (1.0, false));
        assert_eq!(paint(true, 2000), (1.0, true));
        assert_eq!(paint(true, 2201), (0.0, false));
    }

    #[test]
    fn one_picture_at_a_time_and_a_lost_fade_ends() {
        let (mut s, start) = (State::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        let other = Key { rect: [20.0, 0.0, 10.0, 10.0], ..KEY };
        for ms in [0, 100] { for (k, hovered) in [(KEY, ms == 100), (other, false)] { s.painted(k, k.rect, hovered, at(ms)); } }
        assert_eq!(s.fading(at(110)), [KEY]);
        assert_eq!(s.fading(at(100 + 200 + 101)), [KEY], "a last frame");
        assert!(s.fading(at(500)).is_empty(), "given up");
        // The view paints again without them.
        let moved = Key { rect: [0.0, 50.0, 10.0, 10.0], ..KEY };
        s.painted(moved, moved.rect, false, at(1000));
        assert_eq!(s.boxes.iter().map(|b| b.key).collect::<Vec<_>>(), [moved]);
    }

    #[test]
    fn what_is_cut_off_is_put_back() {
        assert_eq!(overlap([0.0, 0.0, 10.0, 10.0], [5.0, -5.0, 10.0, 10.0]), Some([5.0, 0.0, 5.0, 5.0]));
        assert_eq!(overlap([0.0, 0.0, 10.0, 10.0], [10.0, 0.0, 10.0, 10.0]), None);
        // A window with two visible parts on its list.
        let mut list = [[0.0f32, 0.0, 100.0, 100.0], [0.0, 0.0, 50.0, 50.0]];
        let mut window = vec![0u64; (MASKS / 8) as usize + 2];
        (window[(MASKS / 8) as usize], window[(MASKS / 8) as usize + 1]) = (list.as_mut_ptr() as u64, 2);
        let at = mask_at(window.as_ptr() as u64).unwrap();
        unsafe { at.write_unaligned([1.0; 4]) };
        INSIDE.set(true);
        drop(Painting { window: window.as_ptr() as u64, mask: Some([0.0, 0.0, 50.0, 50.0]) });
        assert!(!INSIDE.get());
        assert_eq!(unsafe { (&raw const list).read_volatile() }, [[0.0, 0.0, 100.0, 100.0], [0.0, 0.0, 50.0, 50.0]]);
    }

    /// `cargo test -p vinny-loader blur_nsfw -- --ignored`: the guards against the frozen copy of
    /// stable 2.0.102170, and the instructions the offsets come from.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        check(&m).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        let at = |a: u64| { let i = (text.offset as u64 + a + m.text_base - text.addr) as usize; u32::from_le_bytes(file[i..i + 4].try_into().unwrap()) };
        assert_eq!(at(0x6731934), 0xf943_f316, "ldr x22, [x24, #0x7e0] (the item's message)");
        assert_eq!(at(0x7d5b7f8), 0xbd00_7408, "str s8, [x0, #0x74] (the blur)");
        assert_eq!(at(0x9daf9b4), 0xbc47_4eed, "ldr s13, [x23, #0x74]! (an effect's blur)");
        assert_eq!(at(0x9dafe54), 0xf957_3668, "ldr x8, [x19, #0x2e68] (the visible parts)");
        assert_eq!(at(0xe6b3518), 0x9107_c2a3, "add x3, x21, #0x1f0 (a message's channel_id)");
        assert_eq!(at(0x67318c4), 0xaa14_03e0, "mov x0, x20 (the session, from x5)");
    }
}
