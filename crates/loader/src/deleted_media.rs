//! MessageLogger: a deleted attachment is drawn gray, and in colour while the
//! mouse is over it, as Vencord's `messageLogger.css` (`filter: grayscale(1)`
//! on `.messagelogger-deleted-attachment` and on a deleted message's
//! `imageContainer`, `:hover` back to 0).
//!
//! Stable 2.0.102170 (`vault/Research/Port 989 Media.md`; how it was found:
//! `MessageLogger Media.md`, "Build-time gray"):
//! - Build: Discord names each attachment's box with the box id setter
//!   `+0x916ca70` (x0 = box handle, x1 = `&mut String` id, freed inside; the
//!   handle comes back). An image, GIF or video item is `media-{message}-
//!   {place}` (its place in the message's attachment list, seen live: the
//!   second number is not the attachment's id); a file, audio file or voice
//!   message sits in `non-visual-{message}-{place}`;
//!   an embed's own media in `embed-image-`, `embed-audio-` and
//!   `embed-placeholder-media-{}-{}`. Vinny stands in for the setter and,
//!   when that attachment is deleted, sets leyline's saturation 0 on the box
//!   the way Discord's own devtools story does (`+0x7d56afc`, through the setter
//!   `+0x7d5b5a4`): make the box's element unique (`+0x9d01204`), give it its
//!   rare part if it has none (`+0x9d95440`), make that unique (`+0x9c97394`)
//!   and set byte `+0x2d6` to 1 (1 + the percentage; 0 = not set).
//! - What that does: the lowering copies the value to the element, and the div
//!   builder wraps the box in mana's effect element with saturation 0. Its
//!   paint (`+0x9daf964`: x0 = window, x1 = &the box's bounds in logical
//!   pixels, x2 = &effect, saturation at `+0x78`) paints everything inside the
//!   box (images, every GIF frame, video, a file card's or voice player's
//!   shapes and text) into one desaturated group.
//! - Hover: the byte isn't a style, so no hover style can undo it. At that
//!   paint, a gray box with the mouse inside it fades to colour (saturation
//!   up to 0.999: full colour to the eye; it stays on the effect path the
//!   prepaint chose), and back to gray when the mouse leaves, as Vencord's
//!   `transition: 150ms filter ease-in-out` (below, "Fade").
//!   Nothing repaints when the mouse merely moves, so after each mouse event
//!   (`dispatch_event` `+0xaa02080`, mouse at window `+0x42e0`) Vinny checks
//!   whether it went onto or off a gray box and has its row drawn again.
//! - Fade: each gray box keeps its own fade (keyed by row, view and box), eased
//!   with CSS `ease-in-out` (`cubic-bezier(0.42, 0, 0.58, 1)`) over 150 ms; a
//!   fade interrupted half-way turns back from where it is, shortened as CSS
//!   Transitions shortens a reversed transition. The effect's shader applies
//!   CSS `saturate(s)` (`effect_fragment`), and `grayscale(g)` is `saturate(1 - g)`,
//!   so the box's saturation is `1 - grayness`. While a fade runs, its row and
//!   view are drawn again every frame (a timer on the main queue, re-armed only
//!   while a fade runs).
//! - Which row: while a row paints, its view's entity id is on the window's
//!   `rendered_entity_stack` (Vec at window `+0x2e38`, length `+0x2e40`), the
//!   same id the row's draw gets (seen with lldb).
//!
//! Stickers and emoji (Vencord: `.messagelogger-deleted :is(.emoji,
//! [data-type="sticker"])`, on the message's whole `li`, so only while the
//! message is drawn deleted, reactions and the reply preview included; research
//! note, "Emoji at paint time (agent 8)"):
//! - A sticker's box is `media-{message}-{3000 + i}` (the sticker accessory
//!   `+0x6568c7c`), and its picture (image, APNG/GIF or Lottie) is a child of
//!   that box, so the box id setter above grays it.
//! - Emoji are pictures: gpui `Img`s, each painted by the image fill
//!   `+0xa994de4` (x0 = its closure: `[+0]` = &Img, `[+0x38]` = &the Img's
//!   `grayscale` byte `+0x539`, which it hands to `paint_image` as `w6`,
//!   `[+0x50]` = &the box in window pixels; x1 = window). The Img's source
//!   (`+0x4f8`) says what it shows: a custom emoji is Discord's custom emoji
//!   loader (`ImageSource::Custom`, closure vtable `+0x1a37e520`, made only by
//!   `+0x947d5dc` for the custom emoji request `+0x94c933c`), or mana's URL
//!   loader (`+0x1a423b28`, `+0xa595c78`) on the CDN's `/emojis/{id}.{ext}`
//!   (rich text's custom emoji); a unicode emoji is `ImageSource` tag 0 with
//!   Discord's bundled Twemoji path `emoji/{code points}.svg` (rich text's icon
//!   node: `+0x99067d0` → `+0xa593e10`; Discord itself reads that path back
//!   with `+0x7eefa30`). Avatars, badges and decorations are other URLs, so
//!   they are never touched; a role icon that is a unicode emoji may be the
//!   same Twemoji path (not seen: research note).
//! - At the fill, an emoji inside a row whose message is drawn deleted gets
//!   `grayscale` 1, or 0 while the mouse is in its box (remembered as a spot,
//!   so the dispatch probe redraws its row and view when the mouse crosses
//!   it). Anywhere else an emoji Vinny grayed gets 0 back (Discord never sets
//!   it on emoji: its setter `+0x5a1e17c` is only gift_accept's).
//! - An emoji's fade: that byte becomes the sprite's `grayscale`, which the
//!   shader (`polychrome_sprite_fragment`) only tests against 0: gray or not,
//!   nothing in between. So at rest the byte does it, and while an emoji
//!   fades Vinny stands in for the fill and paints it, in colour, inside
//!   Discord's own effect paint `+0x9daf964` with the faded saturation: the
//!   same saturation group leyline puts around a gray attachment.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);
/// The box id setter Vinny stands in for.
const SET_ID: Range = (0x916ca70, 0x916cb54, 0x5048b49bfe2c1cb2);
/// Make a box's element unique (`Rc::make_mut`; may write a new handle back).
const MAKE_MUT: Range = (0x9d01204, 0x9d012d0, 0x0a90b958e92e56d6);
/// A default rare part (pooled or new).
const NEW_RARE: Range = (0x9d95440, 0x9d955e8, 0x7ba5659cfc851703);
/// Make the rare part unique.
const RARE_MUT: Range = (0x9c97394, 0x9c974a8, 0xda039700647bda1c);
/// Code Vinny relies on without calling: how Discord itself sets the
/// saturation (proves `+0x2d6` and its value), how it gets to the effect's
/// paint, and the callers of the id setter whose ids are read.
const RELIED: &[Range] = &[
    // The story, the saturation setter it calls with 0, the setter's way to the rare part.
    (0x7d56afc, 0x7d57468, 0x9cd59494770af64d),
    (0x7d5b5a4, 0x7d5b640, 0x383f823a0360cca5),
    (0x9c4594c, 0x9c45984, 0xf0996bb99e0282b1),
    // The recycled rare part's reset.
    (0x9d95aac, 0x9d95e78, 0x59eced368b2297c9),
    // The lowering, and the two checks that send a box with this byte to it (not to the light one).
    (0x9caf2c0, 0x9cb4e80, 0x73da567bf2edbda6),
    (0x9be9658, 0x9be96b0, 0x2ef3215ab20cc03e),
    (0x9cc7594, 0x9cc7704, 0x34130db332c6bd4a),
    // The div builder, the wrapper's maker, paint (with the copy it hands `EFFECT`) and prepaint.
    (0xeccf8e4, 0xecd8e40, 0xc8546dd2c8495da3),
    (0x9e54144, 0x9e54268, 0xf986546905ef076d),
    (0x9f61364, 0x9f61880, 0x5a0c651e5856b066),
    (0x9eef088, 0x9eef350, 0x73f9389e08fb09f6),
    (0x9f61880, 0x9f61c54, 0x81cc449d2a1e4382),
    // The tile, the list of files.
    (0x677c6d8, 0x677cca4, 0xf51f7748ad13c7f7),
    (0x65bff7c, 0x65c0950, 0xa4ad1c86f8aac0f2),
    // Stickers: the accessory that names each sticker's box `media-{message}-{3000 + i}`
    // and adds the picture (image or Lottie) to it, the loop over a message's stickers,
    // the row that runs it, and the builder that puts the message's id in it.
    (0x6568c7c, 0x65699d8, 0x1d2d3bc016dea138),
    (0x65c1718, 0x65c17ec, 0xb1ffb797b05bdeab),
    (0x6568bb0, 0x6568c7c, 0x26a7696abe462516),
    (0x6526500, 0x65265b8, 0x35315383be2fb851),
];
/// The effect's paint.
const EFFECT: Range = (0x9daf964, 0x9db0140, 0xae9b83b306de5146);
/// `Window::dispatch_event`.
const DISPATCH: Range = (0xaa02080, 0xaa05854, 0x905c1192ec82c3ea);

/// gpui's image fill: x0 = its closure, x1 = window (its four calls set
/// only those); returns nothing its caller uses, but one call is followed by
/// its caller's `ret`, so Vinny hands x0 back as it came.
const FILL: Range = (0xa994de4, 0xa995678, 0x4b29687106133428);
/// An emoji's fade paints the fill inside the effect paint `EFFECT`, which
/// paints its children with this: x0 = an `ArenaBox<dyn Element>` (`[+0]` =
/// &its arena's live flag, byte `+0x10`; `[+8]`, `[+0x10]` = data, vtable),
/// x1 = window, x2 = the App, then a tail call of the vtable's paint (`+0x30`)
/// with (data, window, App).
const CHILD_PAINT: Range = (0xab487fc, 0xab48838, 0xc0206bc5220024f4);
/// The closure: &Img, &its grayscale byte, &its box (logical window pixels).
const C_IMG: u64 = 0;
const C_GRAY: u64 = 0x38;
const C_BOUNDS: u64 = 0x50;
/// In an `Img`: its source (an `ImageSource`, 32 bytes), its grayscale byte.
const IMG_SOURCE: u64 = 0x4f8;
const IMG_GRAYSCALE: u64 = 0x539;
/// `ImageSource` tags: 0 = a path or URL as a 24-byte small string (at `+8`);
/// 4 = `Custom(Arc<dyn Fn>)`, the Arc and its vtable.
const SOURCE_PATH: u64 = 0;
const SOURCE_CUSTOM: u64 = 4;
/// Discord's custom emoji loader (vtable): size 0xd8, called through `+0x9498390`.
const EMOJI_LOADER: (u64, u64, u64) = (0x1a37e520, 0xd8, 0x9498390);
/// mana's URL loader (vtable): size 0x90, called through `+0xa56e870`. Its URL
/// (a 24-byte small string) is at `+0x40` of the closure, after the Arc's two counts.
const URL_LOADER: (u64, u64, u64) = (0x1a423b28, 0x90, 0xa56e870);
const URL_AT: u64 = 0x10 + 0x40;
/// Code the emoji part relies on without calling: the fill's only caller
/// (builds the closure), the div paint that hands it the Img, the `Img`
/// constructor (source at `+0x4f8`, grayscale `+0x539` = 0), `paint_image`
/// (grayscale into the sprite), the custom emoji source and request, the URL
/// source, both loaders' calls, Discord's `emoji/…svg` reader and writer, the
/// rich text icon node and its path-to-source choice (a bare `.svg` path is
/// tag 0, `+0xa593e10`; a URL goes to the URL loader, `+0x96d9230`), the
/// small string reader, and the view paint that pushes each view on the stack.
const EMOJI_RELIED: &[Range] = &[
    (0xa94d400, 0xa94d6a8, 0x1955208361efddbc),
    (0xab7e43c, 0xab7e6a0, 0x64eb39f4dc42a528),
    // From the div paint to the fill's caller, each handing the closure's words on.
    (0xa95065c, 0xa950abc, 0xa0db9c4e50ad910d),
    (0xa987594, 0xa9878b8, 0x5f36664b39b14fb6),
    (0xa934c04, 0xa9350fc, 0x1556413bd722191b),
    (0xa94c488, 0xa94c61c, 0xc2f22eaf225d63d9),
    (0xa993214, 0xa993474, 0xfcef1e349c0f302e),
    (0xa6c48e0, 0xa6c4964, 0x2bcd5ad78d382030),
    (0xaa007c0, 0xaa01480, 0xad6b0e49636d2f91),
    (0x947d5dc, 0x947d70c, 0x6808efb31c16bbb8),
    (0x94c933c, 0x94c93c0, 0x13df2eacb3ed01cb),
    (0xa595c78, 0xa595d94, 0x8569bc7185d97163),
    (0x9498390, 0x94983cc, 0xc90211be831611b9),
    (0xa56e870, 0xa56e8ac, 0xc21c6e97cec9bde7),
    (0x7eefa30, 0x7eefac4, 0x2724aa7085d2fdc1),
    (0x7edc638, 0x7edc9b4, 0x56ba467d93235380),
    (0x9972b40, 0x9973c48, 0x3d99897af5126189),
    (0x99067d0, 0x9906ca8, 0x1720ead423c0f833),
    (0xa593e10, 0xa593e84, 0x677c69c55947bef6),
    (0xa58c008, 0xa58c108, 0xcd40f4a52ba2e66d),
    (0x96d9230, 0x96d9354, 0xeb356225d9f48a49),
    (0xab87f04, 0xab87f40, 0x3358b26630209de8),
    (0xaa1427c, 0xaa15104, 0x036ae344a8982a25),
];

/// Rare part field of an element; in the rare part, leyline's saturation byte:
/// 0 = not set, else 1 + the percentage (0 % to 254 %), so 1 is saturation 0.
const EL_RARE: u64 = 0xa8;
const RARE_SATURATION: u64 = 0x2d6;
const NO_SATURATION: u8 = 1;
/// The effect's saturation.
const SATURATION: u64 = 0x78;
/// Window fields.
pub(crate) const ENTITY_STACK: u64 = 0x2e38;
const MOUSE: u64 = 0x42e0;
/// Saturation while hovered: full colour to the eye, still the effect path
/// (the wrapper's prepaint read the wrapper's own saturation, 0, and chose
/// the effect path; exactly 1.0 here would make the paint skip the effect).
/// The probe only ever writes the stack copy the wrapper's paint makes from
/// the wrapper (`+0x9eef088`), so the next paint reads 0 again: a faded value
/// is never taken for Discord's own saturation.
const HOVERED: f32 = 0.999;

static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BASE: AtomicU64 = AtomicU64::new(0);

/// Vencord's `transition: 150ms filter ease-in-out` (messageLogger.css).
const FADE: Duration = Duration::from_millis(150);
/// How often a running fade has its row drawn again: each frame, up to 120 Hz.
const FRAME: Duration = Duration::from_millis(8);
/// A fade whose last frame hasn't been drawn this long after its end (its row
/// scrolled away, or was dropped) is given up: no more redraws for it.
const LATE: Duration = Duration::from_millis(100);

/// CSS `cubic-bezier(x1, y1, x2, y2)` at time `x` (0..=1): the curve's `t` with
/// x(t) = x (x(t) only grows, as CSS requires x1, x2 in 0..=1), then y(t).
pub(crate) fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    if x.is_nan() || x <= 0.0 { return 0.0; }
    if x >= 1.0 { return 1.0; }
    // 3a·t(1-t)² + 3b·t²(1-t) + t³ with a, b the control points' coordinates.
    let curve = |a: f64, b: f64, t: f64| ((1.0 + 3.0 * a - 3.0 * b) * t + (3.0 * b - 6.0 * a)) * t * t + 3.0 * a * t;
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..48 {
        let mid = (lo + hi) / 2.0;
        if curve(x1, x2, mid) < x { lo = mid } else { hi = mid }
    }
    curve(y1, y2, (lo + hi) / 2.0)
}

/// CSS `ease-in-out`.
fn ease_in_out(x: f32) -> f32 { cubic_bezier(0.42, 0.0, 0.58, 1.0, f64::from(x)) as f32 }

/// One box's `filter: grayscale()` amount over time (1 = gray, 0 = colour), as
/// a CSS transition runs it: from `from` to `to` over `FADE` × `factor`, eased.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Fade { from: f32, to: f32, start: Instant, factor: f32 }

impl Fade {
    /// Not moving: at `at` already.
    fn rest(at: f32, now: Instant) -> Fade { Fade { from: at, to: at, start: now, factor: 0.0 } }
    fn length(&self) -> Duration {
        if self.factor > 0.0 { FADE.mul_f32(self.factor.min(1.0)) } else { Duration::ZERO }
    }
    fn end(&self) -> Instant { self.start + self.length() }
    /// The share of its time gone, 0..=1.
    fn progress(&self, now: Instant) -> f32 {
        let length = self.length().as_secs_f32();
        if length <= 0.0 { return 1.0; }
        (now.saturating_duration_since(self.start).as_secs_f32() / length).clamp(0.0, 1.0)
    }
    fn value(&self, now: Instant) -> f32 { self.from + (self.to - self.from) * ease_in_out(self.progress(now)) }
    fn running(&self, now: Instant) -> bool { self.progress(now) < 1.0 }
    /// The mouse went onto or off the box: head for `to` from where it is now.
    /// CSS Transitions 1 ("Faster reversing of interrupted transitions"): a
    /// running transition turned back takes its eased progress (times its own
    /// factor, plus what that factor left out) of the duration, so an
    /// interrupted fade comes back as fast as it went. Gray and colour are the
    /// only two ends, so any new target of a running fade is that reversal.
    fn toward(self, to: f32, now: Instant) -> Fade {
        if to == self.to { return self; }
        let factor = if self.running(now) {
            let factor = (ease_in_out(self.progress(now)) * self.factor + 1.0 - self.factor).abs();
            if factor.is_nan() { 1.0 } else { factor.clamp(0.0, 1.0) }
        } else { 1.0 };
        Fade { from: self.value(now), to, start: now, factor }
    }
}

/// A gray box's fade, by the box: the row and view it paints in and where.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key { row: u64, view: u64, rect: [u32; 4] }

impl Key {
    fn of(row: u64, view: u64, rect: [f32; 4]) -> Key { Key { row, view, rect: rect.map(f32::to_bits) } }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Track {
    fade: Fade,
    app: u64,
    /// The last paint of this box.
    seen: Instant,
    /// A paint has drawn the fade's end: no more redraws needed for it.
    settled: bool,
}

/// Every gray box painted lately, with its fade.
static FADES: Mutex<Option<HashMap<Key, Track>>> = Mutex::new(None);
/// Room for every gray box of the deleted messages on screen, many times over.
const TRACKS: usize = 4096;

/// A gray box paints: its grayness now (1 = gray, 0 = colour), and whether it
/// is still fading. A box seen for the first time starts where it should be
/// (gray, or in colour under the mouse), as an element CSS just put on the page.
#[cfg(test)]
fn grayness(tracks: &mut HashMap<Key, Track>, key: Key, app: u64, hovered: bool, now: Instant) -> (f32, bool) {
    grayness_of(tracks, key, app, hovered, false, now)
}

/// As `grayness`; `fresh`: the box's message has just turned gray (deleted, or
/// its highlight toggled back on), so a box seen for the first time fades from
/// colour to gray, as CSS runs the transition when the class goes on.
fn grayness_of(tracks: &mut HashMap<Key, Track>, key: Key, app: u64, hovered: bool, fresh: bool, now: Instant) -> (f32, bool) {
    let to = if hovered { 0.0 } else { 1.0 };
    if tracks.len() >= TRACKS && !tracks.contains_key(&key) { forget_oldest(tracks); }
    let first = if fresh && !hovered {
        Track { fade: Fade::rest(0.0, now).toward(1.0, now), app, seen: now, settled: false }
    } else {
        Track { fade: Fade::rest(to, now), app, seen: now, settled: true }
    };
    let t = tracks.entry(key).or_insert(first);
    t.fade = t.fade.toward(to, now);
    t.app = app;
    t.seen = now;
    let running = t.fade.running(now);
    // This paint draws the end value once the fade is over.
    t.settled = !running;
    (t.fade.value(now), running)
}

/// The half of the boxes painted longest ago go (a box still on screen that
/// comes back starts at its target, without a fade).
fn forget_oldest(tracks: &mut HashMap<Key, Track>) {
    let mut seen: Vec<Instant> = tracks.values().map(|t| t.seen).collect();
    let mid = seen.len() / 2;
    let (_, &mut cut, _) = seen.select_nth_unstable(mid);
    tracks.retain(|_, t| t.seen > cut);
}

/// The boxes whose rows must be drawn again for a fade: each fade whose end no
/// paint has drawn yet. One that is late (its row stopped painting, or the
/// timer was held up) gets this last frame and is given up, so the timer
/// stops even if it never paints again. (App, row, view), each once.
fn due(tracks: &mut HashMap<Key, Track>, now: Instant) -> Vec<(u64, u64, u64)> {
    let mut due: Vec<(u64, u64, u64)> = tracks.iter_mut()
        .filter(|(_, t)| !t.settled)
        .map(|(k, t)| {
            if now >= t.fade.end() + LATE { t.settled = true; }
            (t.app, k.row, k.view)
        })
        .collect();
    due.sort_unstable();
    due.dedup();
    due
}

/// The saturation that draws a grayness: CSS `grayscale(g)` is `saturate(1 - g)`.
/// Full colour stays just under 1 (see `HOVERED`).
fn saturation_of(gray: f32) -> f32 { (1.0 - gray).clamp(0.0, HOVERED) }

/// Messages that just turned gray (drawn deleted after not being), and when.
static TURNED: Mutex<Option<HashMap<u64, Instant>>> = Mutex::new(None);
/// How long after turning gray a box seen for the first time still fades in:
/// the row has to be drawn again first (one or two frames, more on a busy app).
const TURNING: Duration = Duration::from_millis(300);

/// `message_row::set`: a message is drawn deleted now and wasn't before.
pub(crate) fn turned_gray(message: u64) {
    let now = Instant::now();
    let mut turned = TURNED.lock().unwrap_or_else(|e| e.into_inner());
    let turned = turned.get_or_insert_with(HashMap::new);
    turned.retain(|_, at| now.saturating_duration_since(*at) < TURNING);
    turned.insert(message, now);
}

/// Whether any message turned gray lately (one lock, no row lookup, for every other paint).
fn any_turned() -> bool {
    let now = Instant::now();
    let mut turned = TURNED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(turned) = turned.as_mut() else { return false };
    if turned.is_empty() { return false; }
    turned.retain(|_, at| now.saturating_duration_since(*at) < TURNING);
    !turned.is_empty()
}

/// Whether `message` turned gray just now.
fn just_turned(message: u64, now: Instant) -> bool {
    let turned = TURNED.lock().unwrap_or_else(|e| e.into_inner());
    turned.as_ref().and_then(|t| t.get(&message)).is_some_and(|at| now.saturating_duration_since(*at) < TURNING)
}

/// A gray box paints: its grayness now, and a frame timer while it fades.
fn fade_at(key: Key, app: u64, hovered: bool) -> f32 {
    let now = Instant::now();
    let fresh = any_turned() && crate::message_row::row_message(key.row).is_some_and(|(m, _)| just_turned(m, now));
    let (gray, running) = {
        let mut tracks = FADES.lock().unwrap_or_else(|e| e.into_inner());
        grayness_of(tracks.get_or_insert_with(HashMap::new), key, app, hovered, fresh, now)
    };
    if running { tick_soon(); }
    gray
}

static TICKING: AtomicBool = AtomicBool::new(false);

/// One frame from now, the rows of running fades are drawn again (one timer
/// at a time; none while nothing fades).
fn tick_soon() {
    if TICKING.swap(true, Ordering::AcqRel) { return; }
    unsafe {
        let when = dispatch_time(0, FRAME.as_nanos() as i64);
        dispatch_after_f(when, &raw const _dispatch_main_q, std::ptr::null_mut(), tick);
    }
}

/// The frame timer (main thread): redraw what fades; again next frame while any does.
extern "C" fn tick(_: *mut u8) {
    let _ = std::panic::catch_unwind(|| {
        TICKING.store(false, Ordering::Release);
        let due = {
            let mut tracks = FADES.lock().unwrap_or_else(|e| e.into_inner());
            tracks.as_mut().map(|t| due(t, Instant::now())).unwrap_or_default()
        };
        if due.is_empty() { return; }
        let mut rows: Vec<(u64, u64)> = Vec::with_capacity(due.len() * 2);
        for &(app, row, view) in &due {
            rows.push((app, row));
            if view != row { rows.push((app, view)); }
        }
        rows.sort_unstable();
        rows.dedup();
        for (app, entity) in rows { crate::settings_page::notify_entity(app, entity); }
        tick_soon();
    });
}

/// What a box id names.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    /// An attachment (or an embed's media in the gallery): `media-` or `non-visual-`.
    Attachment(u64, u64),
    /// An embed's own media: gray with a deleted message.
    Embed(u64, u64),
    /// A sticker: Discord's sticker accessory names its box `media-{message}-{3000 + i}`.
    Sticker(u64),
}

/// Stickers' places start here in `media-{message}-{place}` (the sticker accessory adds
/// `0xbb8` to the sticker's index, `+0x6568f50`); attachments' places are 0 to 9.
const STICKER_PLACES: u64 = 3000;

/// `prefix<digits>-<digits>` exactly.
fn two_numbers(id: &[u8], prefix: &[u8]) -> Option<(u64, u64)> {
    let rest = id.strip_prefix(prefix)?;
    let dash = rest.iter().position(|&b| b == b'-')?;
    let num = |s: &[u8]| -> Option<u64> {
        if s.is_empty() || s.len() > 20 || !s.iter().all(u8::is_ascii_digit) { return None; }
        std::str::from_utf8(s).ok()?.parse().ok()
    };
    Some((num(&rest[..dash])?, num(&rest[dash + 1..])?))
}

fn parse(id: &[u8]) -> Option<Item> {
    if let Some((a, b)) = two_numbers(id, b"media-") {
        return Some(if b >= STICKER_PLACES { Item::Sticker(a) } else { Item::Attachment(a, b) });
    }
    if let Some((a, b)) = two_numbers(id, b"non-visual-") { return Some(Item::Attachment(a, b)); }
    [&b"embed-image-"[..], b"embed-audio-", b"embed-placeholder-media-"].iter()
        .find_map(|p| two_numbers(id, p)).map(|(a, b)| Item::Embed(a, b))
}

/// Whether an item is drawn gray: an attachment marked deleted (every one of
/// a kept delete, the ones an edit took away; stays with the highlight
/// toggled off), or any media of a message drawn deleted.
fn gray(item: Item, look: impl Fn(u64) -> Option<crate::message_row::Look>) -> bool {
    let deleted = |m: u64| look(m).is_some_and(|l| l.drawn_deleted());
    match item {
        // The message, then the attachment's place in its list.
        Item::Attachment(m, at) => deleted(m) || look(m).is_some_and(|l| u32::try_from(at).is_ok_and(|at| l.gone_at.contains(&at))),
        Item::Embed(a, b) => deleted(a) || deleted(b),
        // Vencord: `.messagelogger-deleted [data-type="sticker"]`, so only while drawn deleted.
        Item::Sticker(m) => deleted(m),
    }
}

/// Leyline's saturation 0 on a box (Discord's own steps); the handle back.
unsafe fn set_gray(handle: u64) -> u64 {
    let base = BASE.load(Ordering::Relaxed);
    let make_mut: unsafe extern "C-unwind" fn(*mut u64) -> u64 = std::mem::transmute((base + MAKE_MUT.0) as usize);
    let new_rare: unsafe extern "C-unwind" fn() -> u64 = std::mem::transmute((base + NEW_RARE.0) as usize);
    let rare_mut: unsafe extern "C-unwind" fn(*mut u64) -> u64 = std::mem::transmute((base + RARE_MUT.0) as usize);
    let mut slot = handle;
    let el = make_mut(&mut slot);
    let rare_slot = (el + EL_RARE) as *mut u64;
    if *rare_slot == 0 { *rare_slot = new_rare(); }
    let rare = rare_mut(rare_slot);
    *((rare + RARE_SATURATION) as *mut u8) = NO_SATURATION;
    slot
}

/// The spoiler ids Discord's non-visual list (`+0x65bff7c`) gives a file card,
/// an audio player and a text preview, each set just before that item's
/// `non-visual-{message}-{place}` box (a voice message has none).
const COLOUR_KINDS: [&[u8]; 3] = [b"file-spoiler-", b"audio-spoiler-", b"text-preview-spoiler-"];

/// The message of a file card's, audio player's or text preview's spoiler id.
fn colour_kind(id: &[u8]) -> Option<u64> {
    let rest = COLOUR_KINDS.iter().find_map(|p| id.strip_prefix(*p))?;
    let digits = &rest[..rest.iter().position(|&b| b == b'-')?];
    if digits.is_empty() || digits.len() > 20 || !digits.iter().all(u8::is_ascii_digit) { return None; }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// Ids in the order Discord sets them on one thread: `last` holds the message
/// of the item just named by a spoiler id that stays in colour. Vencord grays
/// a deleted image, video or voice message but leaves a file card in colour
/// (seen on screen in the owner's Vencord client); audio and text previews go
/// with the file card (Discord web draws them as file attachments too).
fn gray_id(id: &[u8], last: &std::cell::Cell<Option<u64>>, look: impl Fn(u64) -> Option<crate::message_row::Look>) -> bool {
    if let Some(m) = colour_kind(id) { last.set(Some(m)); return false; }
    let item = parse(id);
    if id.starts_with(b"non-visual-") {
        let kept = last.take();
        if let Some(Item::Attachment(m, _)) = item { if kept == Some(m) { return false; } }
    }
    item.is_some_and(|item| gray(item, look))
}

thread_local! {
    static LAST_COLOUR_KIND: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Whether the id in `string` (`{cap, ptr, len}`) names a gray item.
unsafe fn should_gray(string: *const u64) -> bool {
    let (ptr, len) = (*string.add(1), *string.add(2));
    // The shortest id is `media-1-1`; a cheap first test for every box.
    if !(9..=80).contains(&len) { return false; }
    let Some(first) = safe_read(ptr, 1) else { return false };
    if !matches!(first[0], b'm' | b'n' | b'e' | b'f' | b'a' | b't') { return false; }
    let Some(bytes) = safe_read(ptr, len as usize) else { return false };
    LAST_COLOUR_KIND.with(|last| gray_id(&bytes, last, crate::message_row::look))
}

/// Discord's box id setter, replaced.
unsafe extern "C-unwind" fn set_id(handle: u64, id: *mut u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, *mut u64) -> u64 = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    // The id is freed inside the setter: read it first.
    let gray = std::panic::catch_unwind(|| should_gray(id)).unwrap_or(false);
    let handle = original(handle, id);
    if !gray { return handle; }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log("MessageLogger: a deleted attachment is drawn gray"));
    set_gray(handle)
}

pub(crate) fn word(at: u64) -> Option<u64> {
    Some(u64::from_le_bytes(safe_read(at, 8)?.try_into().ok()?))
}

/// The innermost row on the window's entity stack: (App, row entity,
/// innermost entity).
pub(crate) fn painting_row(window: u64) -> Option<(u64, u64, u64)> {
    let (ptr, len) = (word(window + ENTITY_STACK)?, word(window + ENTITY_STACK + 8)?);
    if ptr == 0 || len == 0 || len > 256 { return None; }
    let b = safe_read(ptr, (len * 8) as usize)?;
    let ids: Vec<u64> = b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
    let top = *ids.last()?;
    let (at, app, row) = ids.iter().enumerate().rev()
        .find_map(|(i, &e)| crate::message_row::row_message(e).map(|(_, app)| (i, app, e)))?;
    in_row_paint(at).then_some((app, row, top))
}

/// Whether a row found at `at` on the entity stack is painting its own content.
/// A row at the bottom is a deferred draw it started (gpui's `paint_deferred_draws`
/// starts the stack at the draw's own view): a tooltip or popover, which Discord
/// web puts in a layer outside the message (Vencord keeps them in colour). Seen
/// live 2026-12-20: a reaction's tooltip paints with (row, tooltip view), a length
/// of 2, while the row's own pictures have the window's views under the row.
fn in_row_paint(at: usize) -> bool { at > 0 }

/// A gray box as last painted: where, and what to redraw when the mouse goes
/// onto or off it.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Spot { rect: [f32; 4], app: u64, row: u64, view: u64, at: Instant }

/// Gray boxes painted lately.
static SPOTS: Mutex<Vec<Spot>> = Mutex::new(Vec::new());
static WINDOW: AtomicU64 = AtomicU64::new(0);

pub(crate) fn inside(r: [f32; 4], p: (f32, f32)) -> bool {
    p.0 >= r[0] && p.0 < r[0] + r[2] && p.1 >= r[1] && p.1 < r[1] + r[3]
}

pub(crate) fn mouse(window: u64) -> Option<(f32, f32)> {
    let b = safe_read(window + MOUSE, 8)?;
    let x = f32::from_le_bytes(b[0..4].try_into().ok()?);
    let y = f32::from_le_bytes(b[4..8].try_into().ok()?);
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

/// A view paints all its boxes in one go: spots of that row and view from an
/// earlier paint are where they used to be, and go. Keyed by the view too: an
/// animated emoji's own view paints every frame inside a row that doesn't, and
/// must not take the row's other spots (attachments, still emoji) with it.
fn remember(spot: Spot) {
    let mut spots = SPOTS.lock().unwrap_or_else(|e| e.into_inner());
    spots.retain(|s| !((s.row, s.view) == (spot.row, spot.view) && spot.at.duration_since(s.at) > Duration::from_millis(30)) && s.rect != spot.rect);
    spots.push(spot);
    // Room for every emoji of a few deleted messages on screen besides their attachments.
    if spots.len() > 1024 { spots.remove(0); }
}

/// The effect's paint: a gray box fades to colour while the mouse is on it.
extern "C" fn effect(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| unsafe {
        let (window, bounds, effect) = ((*regs)[0], (*regs)[1], (*regs)[2]);
        let saturation = (effect + SATURATION) as *mut f32;
        if *saturation != 0.0 { return; }
        // Only boxes in a message row (Discord's own saturation setting at 0%
        // would bring others here too).
        let Some((app, row, view)) = painting_row(window) else { return };
        let Some(rect) = read_rect(bounds) else { return };
        WINDOW.store(window, Ordering::Relaxed);
        remember(Spot { rect, app, row, view, at: Instant::now() });
        let hovered = mouse(window).is_some_and(|p| inside(rect, p));
        let s = saturation_of(fade_at(Key::of(row, view, rect), app, hovered));
        if s != 0.0 { *saturation = s; }
    });
}

/// A box (x, y, width, height; logical window pixels) that has a size.
pub(crate) fn read_rect(at: u64) -> Option<[f32; 4]> {
    let b = safe_read(at, 16)?;
    let f = |i: usize| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
    let rect = [f(0), f(1), f(2), f(3)];
    (rect.iter().all(|v| v.is_finite()) && rect[2] > 0.0 && rect[3] > 0.0).then_some(rect)
}

thread_local! {
    /// The gray box the mouse was over at the last check.
    static OVER: Cell<Option<Spot>> = const { Cell::new(None) };
}

#[link(name = "System")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
    fn dispatch_time(when: u64, delta: i64) -> u64;
    fn dispatch_after_f(when: u64, queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
}

/// The same box of the same view.
fn same_spot(a: &Spot, b: &Spot) -> bool {
    (a.row, a.view, a.rect.map(f32::to_bits)) == (b.row, b.view, b.rect.map(f32::to_bits))
}

/// After a mouse event: did the mouse go onto or off a gray box? Then its row
/// (and the view it sits in) are drawn again.
extern "C" fn after_event(_: *mut u8) {
    let _ = std::panic::catch_unwind(|| {
        let window = WINDOW.load(Ordering::Relaxed);
        if window == 0 { return; }
        let Some(p) = mouse(window) else { return };
        let now = SPOTS.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|s| inside(s.rect, p)).copied();
        let was = OVER.with(|o| o.get());
        if match (&was, &now) { (Some(a), Some(b)) => same_spot(a, b), (None, None) => true, _ => false } { return; }
        OVER.with(|o| o.set(now));
        let redraw = |s: &Spot| {
            crate::settings_page::notify_entity(s.app, s.row);
            if s.view != s.row { crate::settings_page::notify_entity(s.app, s.view); }
        };
        if let Some(s) = now { redraw(&s); }
        if let Some(s) = was { redraw(&s); }
    });
}

/// The innermost row on `window`'s entity stack, if its message is drawn deleted.
fn deleted_row(window: u64) -> Option<(u64, u64, u64)> {
    let (app, row, view) = painting_row(window)?;
    let (message, _) = crate::message_row::row_message(row)?;
    crate::message_row::look(message).is_some_and(|l| l.drawn_deleted()).then_some((app, row, view))
}

/// Discord's bundled Twemoji picture of a unicode emoji: `emoji/` + its code
/// points in hex joined by `-` + `.svg`, the path `+0x7edc638` writes and
/// `+0x7eefa30` reads back.
fn unicode_emoji_path(path: &[u8]) -> bool {
    let Some(points) = path.strip_prefix(b"emoji/").and_then(|p| p.strip_suffix(b".svg")) else { return false };
    !points.is_empty() && points.split(|&b| b == b'-').all(|p| (1..=6).contains(&p.len()) && p.iter().all(u8::is_ascii_hexdigit))
}

/// Where a 24-byte small string (mana's URL; as `+0xab87f04` reads it) keeps
/// its text: inline (tag = length), or behind a pointer (tag 0x18: static,
/// 0x19: an `Arc<str>`, text after its two counts).
#[derive(Debug, PartialEq)]
enum Text<'a> { Inline(&'a [u8]), At(u64, u64) }

fn small_string(s: &[u8; 24]) -> Option<Text<'_>> {
    let word = |i: usize| u64::from_le_bytes(s[i..i + 8].try_into().unwrap());
    match s[0] {
        n @ 0..=0x17 => Some(Text::Inline(&s[1..1 + n as usize])),
        0x18 => Some(Text::At(word(8), word(16))),
        0x19 => Some(Text::At(word(8).checked_add(0x10)?, word(16))),
        _ => None,
    }
}

/// A custom emoji's picture on Discord's CDN: `http(s)://{host}/emojis/{id}.{ext}`,
/// with or without a query (`?size=…`). Attachments, avatars and proxied
/// pictures have other first path segments.
fn custom_emoji_url(url: &[u8]) -> bool {
    let Some(rest) = url.strip_prefix(b"https://").or_else(|| url.strip_prefix(b"http://")) else { return false };
    let Some(slash) = rest.iter().position(|&b| b == b'/') else { return false };
    let Some(file) = rest[slash..].strip_prefix(b"/emojis/") else { return false };
    let file = file.split(|&b| b == b'?').next().unwrap_or_default();
    let Some(dot) = file.iter().position(|&b| b == b'.') else { return false };
    let (id, ext) = (&file[..dot], &file[dot + 1..]);
    (1..=20).contains(&id.len()) && id.iter().all(u8::is_ascii_digit) && (1..=5).contains(&ext.len()) && ext.iter().all(u8::is_ascii_alphanumeric)
}

/// A picture's path or URL names an emoji, unicode or custom.
fn emoji_text(text: &[u8]) -> bool { unicode_emoji_path(text) || custom_emoji_url(text) }

/// A small string's text: inline ones from the copy, others read safely.
fn text_of(s: &[u8; 24]) -> Option<Vec<u8>> {
    match small_string(s)? {
        Text::Inline(t) => Some(t.to_vec()),
        // Emoji paths and CDN URLs are short; anything longer is no emoji.
        Text::At(at, len) if (1..256).contains(&len) => safe_read(at, len as usize),
        _ => None,
    }
}

/// An `Img`'s source is an emoji (custom, or unicode). Read from the source
/// Discord is about to paint, so the Img and its Arc are alive: their words
/// are loaded directly, out-of-line text with `safe_read`.
unsafe fn is_emoji(img: u64) -> bool {
    let source = (img + IMG_SOURCE) as *const u64;
    let small = |at: *const u64| -> [u8; 24] { std::ptr::read_unaligned(at as *const [u8; 24]) };
    match *source {
        SOURCE_PATH => text_of(&small(source.add(1))).is_some_and(|t| emoji_text(&t)),
        SOURCE_CUSTOM => {
            let (arc, vtable) = (*source.add(1), *source.add(2));
            let base = BASE.load(Ordering::Relaxed);
            if vtable == base + EMOJI_LOADER.0 { return true; }
            if vtable != base + URL_LOADER.0 || arc < 0x1000 { return false; }
            text_of(&small((arc + URL_AT) as *const u64)).is_some_and(|t| emoji_text(&t))
        }
        _ => false,
    }
}

/// An emoji's grayscale: gray in a row drawn deleted, in colour with the mouse
/// in its box; anywhere else as Discord draws emoji (never gray).
fn emoji_gray(in_deleted_row: bool, over: bool) -> bool { in_deleted_row && !over }

/// The image fill is about to paint an `Img`: an emoji is gray in a deleted
/// message's row. Every other picture returns after three loads. Mid-fade, the
/// saturation and the box to paint the emoji in a saturation group with.
unsafe fn picture(c: u64, window: u64) -> Option<(f32, u64)> {
    let img = *((c + C_IMG) as *const u64);
    if img == 0 || !matches!(*((img + IMG_SOURCE) as *const u64), SOURCE_PATH | SOURCE_CUSTOM) { return None; }
    let gray = *((c + C_GRAY) as *const u64);
    if gray != img + IMG_GRAYSCALE { return None; }
    let gray = gray as *mut u8;
    // Nothing drawn deleted and nothing Vinny grayed: Discord's own paint.
    if *gray == 0 && !crate::message_row::any_deleted() { return None; }
    if !is_emoji(img) { return None; }
    let (want, group) = match deleted_row(window) {
        Some((app, row, view)) => {
            let bounds = *((c + C_BOUNDS) as *const u64);
            let rect = read_rect(bounds)?;
            WINDOW.store(window, Ordering::Relaxed);
            remember(Spot { rect, app, row, view, at: Instant::now() });
            let hovered = mouse(window).is_some_and(|p| inside(rect, p));
            if EFFECT_CALL.load(Ordering::Relaxed) == 0 {
                // No saturation group to fade with: gray or colour at once.
                (emoji_gray(true, hovered), None)
            } else {
                let g = fade_at(Key::of(row, view, rect), app, hovered);
                match emoji_paint(g) {
                    EmojiPaint::Sprite(want) => (want, None),
                    EmojiPaint::Group(s) => (false, Some((s, bounds))),
                }
            }
        }
        None => (emoji_gray(false, false), None),
    };
    if want {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log("MessageLogger: a deleted message's emoji is drawn gray"));
    }
    if *gray != u8::from(want) { *gray = u8::from(want); }
    group
}

/// How an emoji at a grayness paints: at rest with the sprite's own grayscale
/// (the shader's on/off), mid-fade in colour inside a saturation group.
#[derive(Clone, Copy, PartialEq, Debug)]
enum EmojiPaint { Sprite(bool), Group(f32) }

fn emoji_paint(gray: f32) -> EmojiPaint {
    if gray >= 1.0 { EmojiPaint::Sprite(true) }
    else if gray <= 0.0 || gray.is_nan() { EmojiPaint::Sprite(false) }
    // 0 < saturation: never taken for a gray box by `effect`, which skips any
    // saturation but 0.
    else { EmojiPaint::Group(saturation_of(gray)) }
}

static FILL_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// The effect paint an emoji's fade calls (its hook's original once `EFFECT` is
/// probed), or 0: no fade for emoji (its guards didn't match).
static EFFECT_CALL: AtomicU64 = AtomicU64::new(0);

/// gpui's image fill, replaced: Discord's own fill, inside a saturation
/// group while an emoji fades.
unsafe extern "C-unwind" fn fill(c: u64, window: u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, u64) -> u64 = std::mem::transmute(FILL_ORIGINAL.load(Ordering::Relaxed) as usize);
    match std::panic::catch_unwind(|| picture(c, window)).ok().flatten() {
        Some((saturation, bounds)) => paint_faded(c, window, saturation, bounds),
        // Discord's paints run outside `catch_unwind`: their panics are another runtime's.
        None => original(c, window),
    }
}

/// The effect `EFFECT` reads (x2): no mask (`[+0]` = -1, so `+4..+0x60` are
/// unread), corner radii `+0x60` (read only with `+0x80` > 0), opacity 1, blur 0,
/// the saturation, the other colour factor 1, `+0x80` 0, flag byte `+0x84` 0.
fn effect_for(saturation: f32) -> [u8; 0x90] {
    let mut e = [0u8; 0x90];
    e[0..4].copy_from_slice(&(-1i32).to_le_bytes());
    for (at, v) in [(0x70, 1.0f32), (0x74, 0.0), (0x78, saturation), (0x7c, 1.0), (0x80, 0.0)] {
        e[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    e
}

/// What the children paint (`CHILD_PAINT`) reads: the arena's live flag
/// (`+0x10` set), and the vtable's paint at `+0x30`.
static ARENA_LIVE: [u8; 0x18] = { let mut a = [0u8; 0x18]; a[0x10] = 1; a };
#[repr(C)]
struct ChildVtable { _unused: [usize; 6], paint: unsafe extern "C-unwind" fn(u64, u64, u64) -> u64 }
static CHILD_VTABLE: ChildVtable = ChildVtable { _unused: [0; 6], paint: paint_child };
/// The closure's first word points at this: 0, no content mask of its own.
static NO_MASK: u8 = 0;

/// The effect paints its one child: Discord's fill, as it would have run.
unsafe extern "C-unwind" fn paint_child(c: u64, window: u64, _app: u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, u64) -> u64 = std::mem::transmute(FILL_ORIGINAL.load(Ordering::Relaxed) as usize);
    original(c, window)
}

/// The emoji's fill, in colour, inside Discord's effect paint with `saturation`
/// (0 < it < 1): one desaturated group the size of the emoji's box. The
/// effect's closure (x3): `[+0]` = &0 (no mask of its own: `+8`, `+0x10` are
/// unread), `[+0x18]` = the App (only handed on to the child), `[+0x20]` =
/// the child. With that flag 0 and the `+0x84` flag 0, every way through
/// `EFFECT` paints the child exactly once.
unsafe fn paint_faded(c: u64, window: u64, saturation: f32, bounds: u64) -> u64 {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log("MessageLogger: a deleted message's emoji fades in a saturation group"));
    #[repr(C, align(16))]
    struct Effect([u8; 0x90]);
    let effect = Effect(effect_for(saturation));
    let child: [u64; 3] = [ARENA_LIVE.as_ptr() as u64, c, &raw const CHILD_VTABLE as u64];
    // The App word is only handed on to `paint_child`, which doesn't use it.
    let closure: [u64; 5] = [&raw const NO_MASK as u64, 0, 0, 0, child.as_ptr() as u64];
    let paint: unsafe extern "C-unwind" fn(u64, u64, *const u8, *const u64) -> u64 = std::mem::transmute(EFFECT_CALL.load(Ordering::Relaxed) as usize);
    paint(window, bounds, effect.0.as_ptr(), closure.as_ptr())
}

static PENDING: AtomicBool = AtomicBool::new(false);

extern "C" fn dispatch(_: u64, _: *const [u64; 9]) {
    if SPOTS.lock().unwrap_or_else(|e| e.into_inner()).is_empty() { return; }
    if PENDING.swap(true, Ordering::AcqRel) { return; }
    extern "C" fn run(c: *mut u8) { PENDING.store(false, Ordering::Release); after_event(c); }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), run) };
}

fn check(m: &vinny_hook::macho::MachO, ranges: &[Range], hooked: &[Range]) -> Result<(), String> {
    for &r in ranges.iter().chain(hooked) {
        if crate::settings_menu::section_hash(m, r) != Some(r.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
        }
    }
    for r in hooked { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    Ok(())
}

/// Three parts, each checked on its own: the hover redraw both others need,
/// then the emoji (a mismatch there leaves the attachments gray), then the
/// attachments and stickers (their result is what this returns).
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m, &[], &[DISPATCH])?;
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    unsafe { std::mem::forget(vinny_hook::inline::probe(at(DISPATCH), 0, dispatch)?) };
    match install_emoji(m, slide, at) {
        Ok(Ok(())) => crate::log("hooked the image fill: MessageLogger draws a deleted message's emoji gray, fading to colour while hovered"),
        Ok(Err(e)) => crate::log(&format!("hooked the image fill: MessageLogger draws a deleted message's emoji gray, in colour while hovered, without the fade: {e}")),
        Err(e) =>crate::log(&format!("MessageLogger: a deleted message's emoji stay in colour: {e}")),
    }
    check(m, &[MAKE_MUT, NEW_RARE, RARE_MUT].iter().copied().chain(RELIED.iter().copied()).collect::<Vec<_>>(), &[SET_ID, EFFECT])?;
    unsafe {
        let hook = vinny_hook::inline::install(at(SET_ID), set_id as *const () as usize)?;
        ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
        let probe = vinny_hook::inline::probe(at(EFFECT), 0, effect)?;
        // Emoji fades call the effect paint past this probe (their saturation
        // is never 0, so the probe would pass them by anyway).
        if EFFECT_CALL.load(Ordering::Relaxed) != 0 { EFFECT_CALL.store(probe.original as u64, Ordering::Relaxed); }
        std::mem::forget(probe);
    }
    Ok(())
}

/// A loader's vtable as Vinny knows it: its closure's size and its call.
/// `word(i)` reads the vtable's i-th word (in memory, or in the file).
fn loader_is(loader: (u64, u64, u64), word: impl Fn(u64) -> Option<u64>, base: u64) -> bool {
    word(1) == Some(loader.1) && word(3) == Some(base + loader.2)
}

/// Code an emoji's fade relies on without hooking it: the effect paint it
/// calls (effect and closure layout, every way through it paints the child
/// once), the children paint that calls the child, the effects check that
/// picks the way, and begin- and end-effect (a pair kept within one paint: op
/// 0x11 and 0x12 on the frame's list, the nesting count `+0x848` up and down, a
/// skipped group `+0x840` or the group stack `+0x5e0` pushed and popped).
const FADE_RELIED: &[Range] = &[
    EFFECT,
    CHILD_PAINT,
    (0xa9dd81c, 0xa9dd85c, 0x5474f364629848e4),
    (0xab40790, 0xab41084, 0xe4118ebb6d7827d7),
    (0xab3fc40, 0xab40790, 0xf9a2106766a5e0e2),
];

/// The emoji part: its code, and both loaders' vtables as they are in memory;
/// then the emoji fade, checked on its own (a mismatch there leaves emoji
/// switching between gray and colour at once). `Ok(Err(why))`: emoji without fade.
fn install_emoji(m: &vinny_hook::macho::MachO, slide: u64, at: impl Fn(Range) -> usize) -> Result<Result<(), String>, String> {
    check(m, EMOJI_RELIED, &[FILL])?;
    let base = m.text_base + slide;
    for loader in [EMOJI_LOADER, URL_LOADER] {
        if !loader_is(loader, |i| word(base + loader.0 + i * 8), base) {
            return Err(format!("the image loader at +{:#x} isn't what Vinny knows", loader.0));
        }
    }
    let fades = check(m, FADE_RELIED, &[]);
    if fades.is_ok() { EFFECT_CALL.store(base + EFFECT.0, Ordering::Relaxed); }
    unsafe {
        let hook = vinny_hook::inline::install(at(FILL), fill as *const () as usize)?;
        FILL_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(fades)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message_row::Look;

    #[test]
    fn ids_are_read_exactly() {
        assert_eq!(parse(b"media-12-34"), Some(Item::Attachment(12, 34)));
        assert_eq!(parse(b"non-visual-5-6"), Some(Item::Attachment(5, 6)));
        assert_eq!(parse(b"embed-image-7-8"), Some(Item::Embed(7, 8)));
        assert_eq!(parse(b"embed-placeholder-media-7-8"), Some(Item::Embed(7, 8)));
        // A sticker's box: its index plus 3000.
        assert_eq!(parse(b"media-12-3000"), Some(Item::Sticker(12)));
        assert_eq!(parse(b"media-12-3002"), Some(Item::Sticker(12)));
        assert_eq!(parse(b"media-12-9"), Some(Item::Attachment(12, 9)));
        for no in [&b"media-container-1-2"[..], b"media-caption-1-2", b"media-1-2-box", b"media-1", b"media--2", b"file-card-1-2", b"media-1-2x"] {
            assert_eq!(parse(no), None, "{}", String::from_utf8_lossy(no));
        }
    }

    fn look(deleted: bool, plain: bool, gone_at: Vec<u32>) -> Look { Look { deleted, plain, edits: vec![], gone: vec![], gone_at } }

    #[test]
    fn gray_goes_by_the_attachment() {
        // An edit took the attachment in place 2 away from message 1: only that one is gray.
        let l = |m: u64| (m == 1).then(|| look(false, false, vec![2]));
        assert!(gray(Item::Attachment(1, 2), l));
        assert!(!gray(Item::Attachment(1, 3), l));
        assert!(!gray(Item::Embed(1, 3), l));
        // A deleted message with its highlight toggled off: its attachments stay gray, embeds don't.
        let l = |m: u64| (m == 1).then(|| look(true, true, vec![2]));
        assert!(gray(Item::Attachment(1, 2), l));
        assert!(!gray(Item::Embed(1, 9), l));
        // Drawn deleted: everything of it, embeds too.
        let l = |m: u64| (m == 1).then(|| look(true, false, vec![2]));
        assert!(gray(Item::Embed(1, 9), l));
        assert!(gray(Item::Attachment(1, 9), l));
        // Nobody's look: nothing. An attachment id is not a place.
        assert!(!gray(Item::Attachment(1, 2), |_| None));
        let l = |m: u64| (m == 1).then(|| look(false, false, vec![0]));
        assert!(!gray(Item::Attachment(1, 1 << 40), l));
    }

    #[test]
    fn a_file_card_audio_and_text_preview_stay_in_colour_a_voice_message_goes_gray() {
        let deleted = |_: u64| Some(look(true, false, vec![]));
        let last = std::cell::Cell::new(None);
        // File card: its spoiler id, then its box.
        assert!(!gray_id(b"file-spoiler-5-77", &last, deleted));
        assert!(!gray_id(b"non-visual-5-0", &last, deleted));
        // Voice message: no spoiler id before its box.
        assert!(gray_id(b"non-visual-5-1", &last, deleted));
        assert!(!gray_id(b"audio-spoiler-5-123", &last, deleted));
        assert!(!gray_id(b"non-visual-5-2", &last, deleted));
        assert!(!gray_id(b"text-preview-spoiler-5-9", &last, deleted));
        assert!(!gray_id(b"non-visual-5-3", &last, deleted));
        // An edit-removed file card stays in colour too.
        let gone = |_: u64| Some(look(false, false, vec![0, 1]));
        assert!(!gray_id(b"file-spoiler-5-77", &last, gone));
        assert!(!gray_id(b"non-visual-5-0", &last, gone));
        assert!(gray_id(b"non-visual-5-1", &last, gone));
        // A kind kept for another message doesn't spare this one's box.
        assert!(!gray_id(b"file-spoiler-6-1", &last, deleted));
        assert!(gray_id(b"non-visual-5-4", &last, deleted));
        assert_eq!(last.get(), None);
        // Images are untouched by it.
        assert!(gray_id(b"media-5-0", &last, deleted));
        assert_eq!(colour_kind(b"file-spoiler-x-1"), None);
        assert_eq!(colour_kind(b"file-spoiler-12"), None);
    }

    #[test]
    fn a_deferred_draw_of_a_row_is_not_the_row() {
        // (row, tooltip view): the row at the bottom.
        assert!(!in_row_paint(0));
        // (window views…, list, row[, inner view]).
        assert!(in_row_paint(5));
    }

    #[test]
    fn a_message_that_just_turned_gray_fades_in() {
        let t = Instant::now();
        let mut tracks = HashMap::new();
        // First seen right after the delete: from colour toward gray.
        assert_eq!(grayness_of(&mut tracks, key(0.0), 1, false, true, t), (0.0, true));
        let (mid, running) = grayness_of(&mut tracks, key(0.0), 1, false, true, t + ms(75));
        assert!(running && (mid - 0.5).abs() < 1e-3);
        assert_eq!(grayness_of(&mut tracks, key(0.0), 1, false, true, t + ms(160)), (1.0, false));
        // Already known boxes don't start over.
        assert_eq!(grayness_of(&mut tracks, key(0.0), 1, false, true, t + ms(200)), (1.0, false));
        // Under the mouse it starts in colour, as before.
        assert_eq!(grayness_of(&mut tracks, key(40.0), 1, true, true, t), (0.0, false));
    }

    #[test]
    fn a_sticker_is_gray_only_while_its_message_is_drawn_deleted() {
        // Vencord: `.messagelogger-deleted [data-type="sticker"]`.
        let l = |m: u64| (m == 1).then(|| look(true, false, vec![]));
        assert!(gray(Item::Sticker(1), l));
        // The highlight toggled off: in colour again (attachments stay gray).
        let l = |m: u64| (m == 1).then(|| look(true, true, vec![0]));
        assert!(!gray(Item::Sticker(1), l));
        // Edited, not deleted: an attachment place marked gone is no sticker.
        let l = |m: u64| (m == 1).then(|| look(false, false, vec![0, 1]));
        assert!(!gray(Item::Sticker(1), l));
        assert!(!gray(Item::Sticker(1), |_| None));
    }

    #[test]
    fn only_discords_twemoji_paths_are_unicode_emoji() {
        for yes in [&b"emoji/1f600.svg"[..], b"emoji/1f1fa-1f1f8.svg", b"emoji/1f468-200d-1f469-200d-1f467.svg", b"emoji/a9.svg", b"emoji/10ffff.svg"] {
            assert!(unicode_emoji_path(yes), "{}", String::from_utf8_lossy(yes));
        }
        for no in [&b"emoji/.svg"[..], b"emoji/1f600.png", b"emoji/1f600", b"emojis/1f600.svg", b"/emoji/1f600.svg", b"emoji/1f600-.svg",
                   b"emoji/-1f600.svg", b"emoji/1f6000000.svg", b"emoji/xyz.svg", b"emoji/1f600.svg?size=4", b"avatars/1/2.png", b""] {
            assert!(!unicode_emoji_path(no), "{}", String::from_utf8_lossy(no));
        }
    }

    #[test]
    fn only_cdn_emoji_urls_are_custom_emoji() {
        for yes in [&b"https://cdn.discordapp.com/emojis/123456789012345678.webp?size=44&quality=lossless"[..],
                    b"https://cdn.discordapp.com/emojis/1.png", b"https://media.discordapp.net/emojis/12.gif?size=96", b"http://cdn.example/emojis/5.avif"] {
            assert!(custom_emoji_url(yes), "{}", String::from_utf8_lossy(yes));
            assert!(emoji_text(yes));
        }
        for no in [&b"https://cdn.discordapp.com/avatars/1/abc.webp"[..], b"https://cdn.discordapp.com/role-icons/1/abc.png",
                   b"https://cdn.discordapp.com/clan-badges/1/abc.png", b"https://cdn.discordapp.com/attachments/1/2/emojis.png",
                   b"https://images-ext-1.discordapp.net/external/x/https/site/emojis/1.png", b"https://cdn.discordapp.com/emojis/abc.png",
                   b"https://cdn.discordapp.com/emojis/1", b"https://cdn.discordapp.com/emojis/.png", b"cdn.discordapp.com/emojis/1.png",
                   b"https://cdn.discordapp.com/emojis/1.png/x", b"https://host", b""] {
            assert!(!custom_emoji_url(no), "{}", String::from_utf8_lossy(no));
            assert!(!emoji_text(no), "{}", String::from_utf8_lossy(no));
        }
    }

    #[test]
    fn small_strings_are_read_as_mana_reads_them() {
        let mut s = [0u8; 24];
        s[0] = 15;
        s[1..16].copy_from_slice(b"emoji/1f600.svg");
        assert_eq!(small_string(&s), Some(Text::Inline(b"emoji/1f600.svg")));
        let at = |tag: u8| { let mut s = [0u8; 24]; s[0] = tag; s[8..16].copy_from_slice(&0x1000u64.to_le_bytes()); s[16..24].copy_from_slice(&40u64.to_le_bytes()); s };
        // Static text: the pointer itself; an `Arc<str>`: past its two counts.
        assert_eq!(small_string(&at(0x18)), Some(Text::At(0x1000, 40)));
        assert_eq!(small_string(&at(0x19)), Some(Text::At(0x1010, 40)));
        // None (0xff) and anything else: no text.
        assert_eq!(small_string(&at(0xff)), None);
        assert_eq!(small_string(&at(0x1a)), None);
        assert_eq!(small_string(&[0u8; 24]), Some(Text::Inline(b"")));
    }

    #[test]
    fn an_emoji_is_gray_in_a_deleted_row_until_the_mouse_is_on_it() {
        assert!(emoji_gray(true, false));
        assert!(!emoji_gray(true, true));
        // Not in a row drawn deleted (a live message, the picker, MessageLogger off): never gray.
        assert!(!emoji_gray(false, false));
        assert!(!emoji_gray(false, true));
    }

    #[test]
    fn a_loader_is_known_by_its_size_and_call() {
        let words = |w: [u64; 4]| move |i: u64| w.get(i as usize).copied();
        assert!(loader_is(EMOJI_LOADER, words([1, 0xd8, 8, 0x1000 + 0x9498390]), 0x1000));
        assert!(!loader_is(EMOJI_LOADER, words([1, 0xd8, 8, 0x9498390]), 0x1000));
        assert!(!loader_is(EMOJI_LOADER, words([1, 0x90, 8, 0x1000 + 0x9498390]), 0x1000));
        assert!(!loader_is(URL_LOADER, |_| None, 0));
    }

    #[test]
    fn the_same_spot_is_the_same_box_of_the_same_view() {
        let t = Instant::now();
        let s = |row, view, x| Spot { rect: [x, 0.0, 10.0, 10.0], app: 1, row, view, at: t };
        assert!(same_spot(&s(1, 2, 0.0), &Spot { at: t + Duration::from_secs(1), ..s(1, 2, 0.0) }));
        assert!(!same_spot(&s(1, 2, 0.0), &s(1, 1, 0.0)));
        assert!(!same_spot(&s(1, 2, 0.0), &s(1, 2, 5.0)));
    }

    #[test]
    fn an_inner_view_painting_again_keeps_its_rows_other_spots() {
        // Row 81 painted an attachment and a still emoji; its animated emoji's own view
        // (82) paints every frame after that: the row's spots stay.
        let t = Instant::now();
        let s = |view, x, at| Spot { rect: [x, 500.0, 10.0, 10.0], app: 1, row: 81, view, at };
        remember(s(81, 1000.0, t)); remember(s(81, 1020.0, t)); remember(s(82, 1040.0, t));
        let later = t + Duration::from_millis(100);
        remember(s(82, 1060.0, later));
        let spots = SPOTS.lock().unwrap().clone();
        let mine: Vec<f32> = spots.iter().filter(|x| x.row == 81).map(|x| x.rect[0]).collect();
        assert!(mine.contains(&1000.0) && mine.contains(&1020.0), "{mine:?}");
        // The view's own spot from its earlier frame is where it used to be.
        assert!(!mine.contains(&1040.0) && mine.contains(&1060.0), "{mine:?}");
    }

    /// `cargo test -p vinny-loader -- --ignored`: every guard and hook point
    /// against the frozen copy of stable 2.0.102170, both loaders' vtables, and
    /// the fill's closure fields.
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m, &[], &[DISPATCH]), Ok(()));
        assert_eq!(check(&m, EMOJI_RELIED, &[FILL]), Ok(()));
        let rest: Vec<Range> = [MAKE_MUT, NEW_RARE, RARE_MUT].iter().copied().chain(RELIED.iter().copied()).collect();
        assert_eq!(check(&m, &rest, &[SET_ID, EFFECT]), Ok(()));
        let text = m.section("__TEXT", "__text").unwrap();
        let word = |off: u64| {
            let at = (text.offset + m.text_base + off - text.addr) as usize;
            u32::from_le_bytes(file[at..at + 4].try_into().unwrap())
        };
        // The two loaders: the vtable each constructor stores (`adrp` + `add`), and
        // its size and call in the file (pointers are chained fixups there: the low
        // 36 bits are the target's offset).
        let adrp_add = |at: u64| {
            let (a, b) = (word(at), word(at + 4));
            assert_eq!(a & 0x9f00_0000, 0x9000_0000, "+{at:#x} adrp");
            assert_eq!(b & 0xffc0_0000, 0x9100_0000, "+{at:#x} add");
            let imm = ((((a >> 29) & 3) | (((a >> 5) & 0x7ffff) << 2)) as i64) << 43 >> 43;
            let page = ((m.text_base + at) & !0xfff).wrapping_add_signed(imm << 12);
            page + ((b >> 10) & 0xfff) as u64 - m.text_base
        };
        assert_eq!(adrp_add(0x947d6b8), EMOJI_LOADER.0);
        assert_eq!(adrp_add(0xa595d44), URL_LOADER.0);
        let data = |off: u64| {
            let s = m.sections.iter().find(|s| s.addr <= m.text_base + off && m.text_base + off < s.addr + s.size).unwrap();
            let at = (s.offset + m.text_base + off - s.addr) as usize;
            u64::from_le_bytes(file[at..at + 8].try_into().unwrap())
        };
        for loader in [EMOJI_LOADER, URL_LOADER] {
            assert!(loader_is(loader, |i| Some(data(loader.0 + i * 8) & 0xf_ffff_ffff), 0), "+{:#x}", loader.0);
        }
        // The fill's closure: `[x0]` is the Img (`ldr x19, [x0]`), `[+0x38]` the
        // byte that becomes paint_image's w6 (`ldp x25, x8, [x22, #0x30]`, then
        // `ldrb w6, [x8]`), `[+0x50]` the box (`ldp x24, x28, [x22, #0x50]`).
        assert_eq!(word(0xa994e14), 0xf940_0013);
        assert_eq!(word(0xa9951d8), 0xa943_22d9);
        assert_eq!(word(0xa9951e8), 0xa945_72d8);
        assert_eq!(word(0xa9953f0), 0x3940_0106);
        let mut other = file.clone();
        let at = (text.offset + m.text_base + FILL.0 + 8 - text.addr) as usize;
        other[at] ^= 1;
        assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap(), EMOJI_RELIED, &[FILL]).is_err(), "one changed bit is refused");

        // The emoji fade: its guards, and what it relies on in them.
        assert_eq!(check(&m, FADE_RELIED, &[]), Ok(()));
        // Each of the fill's four calls: `add x0, sp, #0x10; mov x1, x19; bl FILL`, and
        // nothing after it reads x0 (a byte store, a branch, a load from x19).
        let bl = |at: u64, to: u64| 0x9400_0000 | (((to as i64 - at as i64) >> 2) as u32 & 0x03ff_ffff);
        for (call, next) in [(0xa94d4a0, 0x5280_0068), (0xa94d518, 0x1400_0053), (0xa94d5cc, 0x5280_0068), (0xa94d644, 0xf957_3a68)] {
            assert_eq!((word(call - 8), word(call - 4), word(call), word(call + 4)), (0x9100_43e0, 0xaa13_03e1, bl(call, FILL.0), next), "+{call:#x}");
        }
        // The children paint: `ldr x8, [x0]; ldrb w8, [x8, #0x10]; tbz w8, #0, panic;
        // ldp x8, x9, [x0, #8]; ldr x3, [x9, #0x30]; mov x0, x8; br x3`.
        let child: Vec<u32> = (0..7).map(|i| word(CHILD_PAINT.0 + i * 4)).collect();
        assert_eq!(child, [0xf940_0008, 0x3940_4108, 0x3600_00a8, 0xa940_a408, 0xf940_1923, 0xaa08_03e0, 0xd61f_0060]);
        // The effect paint reads from x2: `ldr s14, [x2, #0x70]` (opacity), `ldr s13,
        // [x23, #0x74]!` (x23 = x2, blur), `ldp s12, s11, [x2, #0x78]` (saturation, the
        // other factor), `ldr w27, [x2]` (mask tag), `ldr s1, [x24, #0x80]!` (x24 = x2).
        for (at, code) in [(0x9daf9ac, 0xbd40_704e), (0x9daf9b4, 0xbc47_4eed), (0x9daf9b8, 0x2d4f_2c4c), (0x9daf9bc, 0xb940_005b), (0x9daf9c4, 0xbc48_0f01)] {
            assert_eq!(word(at), code, "+{at:#x}");
        }
        // Discord's saturation setter stores 1 + the percentage (`add w8, w8, #1; strb w8,
        // [x0, #0x2d6]`), and its story asks for 0 (`movi.2d v0, #0; bl`).
        assert_eq!([word(0x7d5b608), word(0x7d5b60c)], [0x1100_0508, 0x390b_5808]);
        assert_eq!([word(0x7d57030), word(0x7d57034)], [0x6f00_e400, bl(0x7d57034, 0x7d5b5a4)]);
        // A sticker's place: `add x8, x19, #0xbb8`.
        assert_eq!(word(0x6568f50), 0x912e_e268);
        // Its closure's flag (`ldr x8, [x20]; ldrb w8, [x8]; tbz`) on every way
        // through, and the child paints from `[x20 + 0x20]` (`ldp x21, x0, [x20, #0x18]`
        // or `ldr x0, [x20, #0x20]`), each followed by `bl CHILD_PAINT`.
        for at in [0x9dafcd0, 0x9daff14, 0x9daffb4, 0x9db0048, 0x9db00e8] {
            assert_eq!(word(at), bl(at, CHILD_PAINT.0), "+{at:#x}");
        }
        let paints = (EFFECT.0..EFFECT.1).step_by(4).filter(|&at| word(at) == bl(at, CHILD_PAINT.0)).count();
        assert_eq!(paints, 5, "no other way paints the child");
    }

    #[test]
    fn ease_in_out_is_css() {
        // CSS `ease-in-out` = `cubic-bezier(0.42, 0, 0.58, 1)`; values from a
        // separate bisection of the same curve.
        for (x, y) in [(0.0, 0.0), (0.1, 0.019722), (0.25, 0.129162), (1.0 / 3.0, 0.231775), (0.5, 0.5), (0.75, 0.870838), (0.9, 0.980278), (1.0, 1.0)] {
            assert!((ease_in_out(x) - y).abs() < 1e-5, "{x}: {} vs {y}", ease_in_out(x));
        }
        // Out of range and NaN stay at the ends.
        assert_eq!(ease_in_out(-1.0), 0.0);
        assert_eq!(ease_in_out(2.0), 1.0);
        assert_eq!(ease_in_out(f32::NAN), 0.0);
        // Symmetric and only rising.
        let mut last = 0.0;
        for i in 0..=100 {
            let x = i as f32 / 100.0;
            assert!((ease_in_out(x) + ease_in_out(1.0 - x) - 1.0).abs() < 1e-5);
            assert!(ease_in_out(x) >= last);
            last = ease_in_out(x);
        }
    }

    fn ms(n: u64) -> Duration { Duration::from_millis(n) }

    #[test]
    fn a_fade_takes_150_ms_eased() {
        let t = Instant::now();
        let rest = Fade::rest(1.0, t);
        assert!(!rest.running(t));
        assert_eq!(rest.value(t), 1.0);
        // The mouse goes onto the box: gray to colour.
        let f = rest.toward(0.0, t);
        assert_eq!((f.from, f.to, f.factor), (1.0, 0.0, 1.0));
        assert_eq!(f.value(t), 1.0);
        assert!((f.value(t + ms(75)) - 0.5).abs() < 1e-3);
        assert!((f.value(t + ms(37)) - (1.0 - ease_in_out(37.0 / 150.0))).abs() < 1e-3);
        assert!(f.running(t + ms(149)));
        assert!(!f.running(t + ms(150)));
        assert_eq!(f.value(t + ms(150)), 0.0);
        assert_eq!(f.value(t + ms(1000)), 0.0);
        assert_eq!(f.end(), t + ms(150));
        // The same target again changes nothing.
        assert_eq!(f.toward(0.0, t + ms(50)), f);
        // A finished fade turned around takes the whole 150 ms.
        let back = f.toward(1.0, t + ms(500));
        assert_eq!((back.from, back.to, back.factor, back.start), (0.0, 1.0, 1.0, t + ms(500)));
    }

    #[test]
    fn leaving_mid_fade_turns_back_from_where_it_is_and_shortened() {
        // CSS Transitions 1, "Faster reversing of interrupted transitions".
        let t = Instant::now();
        let f = Fade::rest(1.0, t).toward(0.0, t);
        // Left at 50 ms: from the value there, back to gray in eased-progress × 150 ms.
        let left = t + ms(50);
        let p = ease_in_out(50.0 / 150.0);
        let back = f.toward(1.0, left);
        assert!((back.from - (1.0 - p)).abs() < 1e-6);
        assert_eq!(back.to, 1.0);
        assert!((back.factor - p).abs() < 1e-6);
        assert!((back.length().as_secs_f32() - 0.150 * p).abs() < 1e-4);
        // No jump: the value goes on from where it was.
        assert!((back.value(left) - f.value(left)).abs() < 1e-6);
        assert!(back.running(left + ms(30)));
        assert!(!back.running(left + ms(35)));
        assert_eq!(back.value(left + ms(35)), 1.0);
        // Turned again half-way through that: factor = its progress × its factor + 1 - its factor.
        let again_at = left + back.length() / 2;
        let q = ease_in_out(back.progress(again_at));
        let again = back.toward(0.0, again_at);
        assert!((again.factor - (q * back.factor + 1.0 - back.factor)).abs() < 1e-5);
        assert!((again.value(again_at) - back.value(again_at)).abs() < 1e-6);
        assert!(again.factor <= 1.0 && again.factor > 0.0);
        assert_eq!(again.value(again_at + FADE), 0.0);
        // Turned back the very moment it starts: no time at all, already there.
        let none = f.toward(1.0, t);
        assert_eq!(none.factor, 0.0);
        assert!(!none.running(t));
        assert_eq!(none.value(t), 1.0);
    }

    fn key(x: f32) -> Key { Key::of(81, 82, [x, 0.0, 20.0, 20.0]) }

    #[test]
    fn a_box_fades_only_when_the_mouse_crosses_it() {
        let t = Instant::now();
        let mut tracks = HashMap::new();
        // First seen: where it should be, no fade, nothing to redraw (also under the mouse).
        assert_eq!(grayness(&mut tracks, key(0.0), 1, false, t), (1.0, false));
        assert_eq!(grayness(&mut tracks, key(40.0), 1, true, t), (0.0, false));
        assert!(due(&mut tracks, t).is_empty());
        // Painted again as it was: still nothing.
        assert_eq!(grayness(&mut tracks, key(0.0), 1, false, t + ms(500)), (1.0, false));
        // The mouse goes onto it: the fade starts at gray, and its row and view want frames.
        let on = t + ms(1000);
        assert_eq!(grayness(&mut tracks, key(0.0), 1, true, on), (1.0, true));
        assert_eq!(due(&mut tracks, on + ms(8)), vec![(1, 81, 82)]);
        let (mid, running) = grayness(&mut tracks, key(0.0), 1, true, on + ms(75));
        assert!(running && (mid - 0.5).abs() < 1e-3);
        // Past the end, before a paint drew the end: one more frame is due.
        assert_eq!(due(&mut tracks, on + ms(160)), vec![(1, 81, 82)]);
        assert_eq!(grayness(&mut tracks, key(0.0), 1, true, on + ms(160)), (0.0, false));
        assert!(due(&mut tracks, on + ms(170)).is_empty());
        // Off again mid-way back: it reverses from the value it had.
        let off = on + ms(400);
        assert_eq!(grayness(&mut tracks, key(0.0), 1, false, off), (0.0, true));
        let (g, _) = grayness(&mut tracks, key(0.0), 1, false, off + ms(40));
        let (back, running) = grayness(&mut tracks, key(0.0), 1, true, off + ms(40));
        assert!(running && (back - g).abs() < 1e-6);
    }

    #[test]
    fn a_fade_that_never_paints_again_stops_asking_for_frames() {
        // Its row scrolled away mid-fade: frames until a little after its end,
        // one last one then, and none after it.
        let t = Instant::now();
        let mut tracks = HashMap::new();
        grayness(&mut tracks, key(0.0), 1, false, t);
        grayness(&mut tracks, key(0.0), 1, true, t);
        assert_eq!(due(&mut tracks, t + FADE).len(), 1);
        assert_eq!(due(&mut tracks, t + FADE + LATE - ms(1)).len(), 1);
        assert_eq!(due(&mut tracks, t + FADE + LATE).len(), 1);
        assert!(due(&mut tracks, t + FADE + LATE + ms(8)).is_empty());
    }

    #[test]
    fn a_held_up_timer_still_draws_the_last_frame() {
        // The first tick runs only well after the fade's end (the main thread
        // was busy): the box still gets its frame at the end value, once.
        let t = Instant::now();
        let mut tracks = HashMap::new();
        grayness(&mut tracks, key(0.0), 1, false, t);
        grayness(&mut tracks, key(0.0), 1, true, t);
        assert_eq!(due(&mut tracks, t + ms(2000)), vec![(1, 81, 82)]);
        assert!(due(&mut tracks, t + ms(2008)).is_empty());
        // That frame paints the end value.
        assert_eq!(grayness(&mut tracks, key(0.0), 1, true, t + ms(2010)), (0.0, false));
    }

    #[test]
    fn due_rows_are_listed_once() {
        let t = Instant::now();
        let mut tracks = HashMap::new();
        for x in [0.0, 30.0] {
            grayness(&mut tracks, key(x), 1, false, t);
            grayness(&mut tracks, key(x), 1, true, t);
        }
        grayness(&mut tracks, Key::of(90, 90, [0.0; 4]), 1, false, t);
        assert_eq!(due(&mut tracks, t + ms(8)), vec![(1, 81, 82)]);
    }

    #[test]
    fn the_oldest_half_of_the_boxes_go_when_there_are_too_many() {
        let t = Instant::now();
        let mut tracks = HashMap::new();
        for i in 0..TRACKS {
            grayness(&mut tracks, key(i as f32), 1, false, t + Duration::from_micros(i as u64));
        }
        assert_eq!(tracks.len(), TRACKS);
        grayness(&mut tracks, key(-1.0), 1, false, t + ms(10));
        assert!(tracks.len() <= TRACKS / 2 + 1, "{}", tracks.len());
        assert!(tracks.contains_key(&key(-1.0)) && tracks.contains_key(&key((TRACKS - 1) as f32)));
        assert!(!tracks.contains_key(&key(0.0)));
    }

    #[test]
    fn saturation_is_one_minus_grayness_under_full_colour() {
        assert_eq!(saturation_of(1.0), 0.0);
        assert_eq!(saturation_of(0.0), HOVERED);
        assert!((saturation_of(0.25) - 0.75).abs() < 1e-6);
        assert_eq!(saturation_of(1.5), 0.0);
        assert_eq!(saturation_of(-0.5), HOVERED);
    }

    #[test]
    fn an_emoji_fades_in_a_group_only_mid_fade() {
        assert_eq!(emoji_paint(1.0), EmojiPaint::Sprite(true));
        assert_eq!(emoji_paint(0.0), EmojiPaint::Sprite(false));
        assert_eq!(emoji_paint(f32::NAN), EmojiPaint::Sprite(false));
        assert_eq!(emoji_paint(0.25), EmojiPaint::Group(0.75));
        // Never 0 (what `effect` takes for a gray box), never 1 or more.
        for g in [1.0 - f32::EPSILON, 0.999_999, 1e-7, 0.5] {
            let EmojiPaint::Group(s) = emoji_paint(g) else { panic!("{g}") };
            assert!(s > 0.0 && s < 1.0, "{g}: {s}");
        }
    }

    #[test]
    fn the_effect_an_emoji_fades_in_is_laid_out_as_the_effect_paint_reads_it() {
        let e = effect_for(0.4);
        let f = |at: usize| f32::from_le_bytes(e[at..at + 4].try_into().unwrap());
        assert_eq!(i32::from_le_bytes(e[0..4].try_into().unwrap()), -1);
        assert_eq!((f(0x70), f(0x74), f(0x78), f(0x7c), f(0x80)), (1.0, 0.0, 0.4, 1.0, 0.0));
        assert_eq!(e[0x84], 0);
        assert!(e[4..0x70].iter().all(|&b| b == 0));
        assert_eq!(ARENA_LIVE[0x10], 1);
        assert_eq!(std::mem::offset_of!(ChildVtable, paint), 0x30);
    }

    #[test]
    fn a_point_is_inside_a_rect_up_to_its_far_edges() {
        let r = [10.0, 20.0, 100.0, 50.0];
        assert!(inside(r, (10.0, 20.0)));
        assert!(inside(r, (109.9, 69.9)));
        assert!(!inside(r, (110.0, 30.0)));
        assert!(!inside(r, (50.0, 70.0)));
        assert!(!inside(r, (9.9, 30.0)));
    }

    #[test]
    fn a_rows_old_spots_go_when_it_paints_again() {
        let t = Instant::now();
        let s = |row, x, at| Spot { rect: [x, 0.0, 10.0, 10.0], app: 1, row, view: row, at };
        remember(s(91, 0.0, t)); remember(s(91, 20.0, t)); remember(s(92, 0.0, t));
        let later = t + Duration::from_millis(100);
        remember(s(91, 40.0, later));
        let spots = SPOTS.lock().unwrap().clone();
        let mine: Vec<_> = spots.iter().filter(|x| x.row == 91).collect();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].rect[0], 40.0);
        assert_eq!(spots.iter().filter(|x| x.row == 92).count(), 1);
    }
}
