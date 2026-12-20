//! MessageLogger: a deleted attachment is drawn gray, and in colour while the
//! mouse is over it, as Vencord's `messageLogger.css` (`filter: grayscale(1)`
//! on `.messagelogger-deleted-attachment` and on a deleted message's
//! `imageContainer`, `:hover` back to 0).
//!
//! Stable 2.0.101652 (`vinny/Research/MessageLogger Media.md`, "Build-time
//! gray"):
//! - Build: Discord names each attachment's box with the box id setter
//!   `+0x85c4324` (x0 = box handle, x1 = `&mut String` id, freed inside; the
//!   handle comes back). An image, GIF or video item is `media-{message}-
//!   {place}` (its place in the message's attachment list, seen live: the
//!   second number is not the attachment's id); a file, audio file or voice
//!   message sits in `non-visual-{message}-{place}`;
//!   an embed's own media in `embed-image-`, `embed-audio-` and
//!   `embed-placeholder-media-{}-{}`. Vinny stands in for the setter and,
//!   when that attachment is deleted, sets leyline's grayscale flag on the box
//!   the way Discord's own devtools story does (`+0x8d968fc`): make the box's
//!   element unique (`+0x8eea2f8`), give it its rare part if it has none
//!   (`+0x8fb9efc`), make that unique (`+0x8e7fbcc`) and set byte `+0x2b3`.
//! - What that does: the lowering copies the flag to the element, and the div
//!   builder wraps the box in mana's effect element with saturation 0. Its
//!   paint (`+0x93fe2e0`: x0 = window, x1 = &the box's bounds in logical
//!   pixels, x2 = &effect, saturation at `+0x78`) paints everything inside the
//!   box (images, every GIF frame, video, a file card's or voice player's
//!   shapes and text) into one desaturated group.
//! - Hover: the flag isn't a style, so no hover style can undo it. At that
//!   paint, a gray box with the mouse inside it gets saturation 0.999 (full
//!   colour to the eye; it stays on the effect path the prepaint chose).
//!   Nothing repaints when the mouse merely moves, so after each mouse event
//!   (`dispatch_event` `+0xa107480`, mouse at window `+0x4048`) Vinny checks
//!   whether it went onto or off a gray box and has its row drawn again.
//! - Which row: while a row paints, its view's entity id is on the window's
//!   `rendered_entity_stack` (Vec at window `+0x2ca0`, length `+0x2ca8`), the
//!   same id the row's draw gets (seen with lldb).
//!
//! Stickers and emoji (Vencord: `.messagelogger-deleted :is(.emoji,
//! [data-type="sticker"])`, on the message's whole `li`, so only while the
//! message is drawn deleted, reactions and the reply preview included; research
//! note, "Emoji at paint time (agent 8)"):
//! - A sticker's box is `media-{message}-{3000 + i}` (the sticker accessory
//!   `+0x28591ac`), and its picture (image, APNG/GIF or Lottie) is a child of
//!   that box, so the box id setter above grays it.
//! - Emoji are pictures: gpui-pre `Img`s, each painted by the image fill
//!   `+0xa0ac858` (x0 = its closure: `[+0]` = &Img, `[+0x38]` = &the Img's
//!   `grayscale` byte `+0x531`, which it hands to `paint_image` as `w6`,
//!   `[+0x50]` = &the box in window pixels; x1 = window). The Img's source
//!   (`+0x4f0`) says what it shows: a custom emoji is Discord's custom emoji
//!   loader (`ImageSource::Custom`, closure vtable `+0x18c994e0`, made only by
//!   `+0x8a0bb7c` for the custom emoji request `+0x8a4cc5c`), or mana's URL
//!   loader (`+0x18d53bb8`, `+0x9ba7244`) on the CDN's `/emojis/{id}.{ext}`
//!   (rich text's custom emoji); a unicode emoji is `ImageSource` tag 0 with
//!   Discord's bundled Twemoji path `emoji/{code points}.svg` (rich text's icon
//!   node: `+0x9286574` → `+0x9ba5254`; Discord itself reads that path back
//!   with `+0x741c8e0`). Avatars, badges and decorations are other URLs, so
//!   they are never touched; a role icon that is a unicode emoji may be the
//!   same Twemoji path (not seen: research note).
//! - At the fill, an emoji inside a row whose message is drawn deleted gets
//!   `grayscale` 1, or 0 while the mouse is in its box (remembered as a spot,
//!   so the dispatch probe redraws its row and view when the mouse crosses
//!   it). Anywhere else an emoji Vinny grayed gets 0 back (Discord never sets
//!   it on emoji: its only setter `+0x64dd3b8` is gift_accept's and conjure's).
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);
/// The box id setter Vinny stands in for.
const SET_ID: Range = (0x85c4324, 0x85c441c, 0x52ffd8a481b0f528);
/// Make a box's element unique (`Rc::make_mut`; may write a new handle back).
const MAKE_MUT: Range = (0x8eea2f8, 0x8eea3c4, 0x4985d6b8128aa00d);
/// A default rare part (pooled or new).
const NEW_RARE: Range = (0x8fb9efc, 0x8fba080, 0x1530148e166d2ac4);
/// Make the rare part unique.
const RARE_MUT: Range = (0x8e7fbcc, 0x8e7fce0, 0xad4f892fc1d5c410);
/// Code Vinny relies on without calling: the devtools story that sets the
/// flag (proves `+0x2b3`), the recycled rare's reset, the lowering, the div
/// builder, the effect element, its paint and prepaint, and the two callers
/// of the setter whose ids are read (the tile, the list of files).
const RELIED: &[Range] = &[
    (0x8d968fc, 0x8d976e0, 0x6510e1c47c8bca2b),
    (0x8fbb3f8, 0x8fbb784, 0x7b325d0987726665),
    (0x927b4c0, 0x9280600, 0xbfea8c715e59484c),
    (0xe0091f4, 0xe011e00, 0x7e72abb3868c62d0),
    (0x94a9da4, 0x94a9e90, 0xcec07385cf36629d),
    (0x95b947c, 0x95b9988, 0x3b7955ad628b8725),
    (0x95b9988, 0x95b9c80, 0x2ed31f3ca2e61f4f),
    (0x5745c70, 0x5746130, 0x40bc4edbb1779676),
    (0x571f994, 0x57200f4, 0xadffac4f6e97e9a6),
    // Stickers: the accessory that names each sticker's box `media-{message}-{3000 + i}`
    // and adds the picture (image or Lottie) to it, the loop over a message's stickers,
    // the closure that runs it, and the registered builder that hands it the message id.
    (0x28591ac, 0x285a5f0, 0x6b8e5983a9602fcc),
    (0x28b7578, 0x28b766c, 0x9d673cb0de688944),
    (0x28a33a0, 0x28a3470, 0xa0c409f7b40b9210),
    (0x28ac510, 0x28ac5c8, 0x691b2368258ef35c),
];
/// The effect's paint.
const EFFECT: Range = (0x93fe2e0, 0x93fea3c, 0x1c81fc88606203b7);
/// `Window::dispatch_event`.
const DISPATCH: Range = (0xa107480, 0xa10aa34, 0x8537d1bd96b6a1b9);

/// gpui-pre's image fill: x0 = its closure, x1 = window.
const FILL: Range = (0xa0ac858, 0xa0ad0e8, 0x6b04d06a6eb0dd6f);
/// The closure: &Img, &its grayscale byte, &its box (logical window pixels).
const C_IMG: u64 = 0;
const C_GRAY: u64 = 0x38;
const C_BOUNDS: u64 = 0x50;
/// In an `Img`: its source (an `ImageSource`, 32 bytes), its grayscale byte.
const IMG_SOURCE: u64 = 0x4f0;
const IMG_GRAYSCALE: u64 = 0x531;
/// `ImageSource` tags: 0 = a path or URL as a 24-byte small string (at `+8`);
/// 4 = `Custom(Arc<dyn Fn>)`, the Arc and its vtable.
const SOURCE_PATH: u64 = 0;
const SOURCE_CUSTOM: u64 = 4;
/// Discord's custom emoji loader (vtable): size 0xd8, called through `+0x8a250b0`.
const EMOJI_LOADER: (u64, u64, u64) = (0x18c994e0, 0xd8, 0x8a250b0);
/// mana's URL loader (vtable): size 0x90, called through `+0x9b7d9cc`. Its URL
/// (a 24-byte small string) is at `+0x40` of the closure, after the Arc's two counts.
const URL_LOADER: (u64, u64, u64) = (0x18d53bb8, 0x90, 0x9b7d9cc);
const URL_AT: u64 = 0x10 + 0x40;
/// Code the emoji part relies on without calling: the fill's only caller
/// (builds the closure), the div paint that hands it the Img, the `Img`
/// constructor (source at `+0x4f0`, grayscale `+0x531` = 0), `paint_image`
/// (grayscale into the sprite), the custom emoji source and request, the URL
/// source, both loaders' calls, Discord's `emoji/…svg` reader and writer, the
/// rich text icon node and its path-to-source choice (a bare `.svg` path is
/// tag 0, `+0x9ba5254`; a URL goes to the URL loader, `+0x90af208`), the
/// small string reader, and the view paint that pushes each view on the stack.
const EMOJI_RELIED: &[Range] = &[
    (0xa03167c, 0xa031994, 0xfe247ac06ba3ab76),
    (0xa004ba4, 0xa004e08, 0x2a82592f0b687afe),
    (0xa0a0220, 0xa0a055c, 0x68c97cd1b1fc5b86),
    (0x9b1f4e4, 0x9b1f59c, 0xbc2705603249b4a4),
    (0xa105d68, 0xa1068f8, 0xdc346935b66ab0cf),
    (0x8a0bb7c, 0x8a0bcac, 0xb59d4cb1466a92d3),
    (0x8a4cc5c, 0x8a4cce0, 0x3e423558e810a008),
    (0x9ba7244, 0x9ba7358, 0x906c64c3a671b384),
    (0x8a250b0, 0x8a250ec, 0xbd89ff7135fe88ac),
    (0x9b7d9cc, 0x9b7da08, 0x6b885d699443bbf9),
    (0x741c8e0, 0x741c974, 0x82dad0e24720a410),
    (0x74074f4, 0x7407870, 0x1e6ff927532264c3),
    (0x8ed7380, 0x8ed8360, 0x26528516ba2847e6),
    (0x9286574, 0x9286a20, 0x1a59bf7b7b6b8526),
    (0x9ba5254, 0x9ba52c8, 0xf63b79c101510d1d),
    (0x9b9d2b0, 0x9b9d3b0, 0xf608054337173669),
    (0x90af208, 0x90af324, 0xd15cfb26ea7cc9fd),
    (0xa149884, 0xa1498c0, 0x3358b26630209de8),
    (0xa118e98, 0xa119c68, 0x622ccff771928ff7),
];

/// Rare part field of an element, the grayscale byte in the rare part.
const EL_RARE: u64 = 0xa8;
const RARE_GRAY: u64 = 0x2b3;
/// The effect's saturation.
const SATURATION: u64 = 0x78;
/// Window fields.
const ENTITY_STACK: u64 = 0x2ca0;
const MOUSE: u64 = 0x4048;
/// Saturation while hovered: full colour to the eye, still the effect path.
const HOVERED: f32 = 0.999;

static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BASE: AtomicU64 = AtomicU64::new(0);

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
/// `0xbb8` to the sticker's index, `+0x28595b0`); attachments' places are 0 to 9.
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

/// Leyline's grayscale on a box (Discord's own steps); the handle back.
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
    *((rare + RARE_GRAY) as *mut u8) = 1;
    slot
}

/// Whether the id in `string` (`{cap, ptr, len}`) names a gray item.
unsafe fn should_gray(string: *const u64) -> bool {
    let (ptr, len) = (*string.add(1), *string.add(2));
    // The shortest id is `media-1-1`; a cheap first test for every box.
    if !(9..=80).contains(&len) { return false; }
    let Some(first) = safe_read(ptr, 1) else { return false };
    if !matches!(first[0], b'm' | b'n' | b'e') { return false; }
    let Some(bytes) = safe_read(ptr, len as usize) else { return false };
    parse(&bytes).is_some_and(|item| gray(item, crate::message_row::look))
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

fn word(at: u64) -> Option<u64> {
    Some(u64::from_le_bytes(safe_read(at, 8)?.try_into().ok()?))
}

/// The innermost row on the window's entity stack: (App, row entity,
/// innermost entity).
fn painting_row(window: u64) -> Option<(u64, u64, u64)> {
    let (ptr, len) = (word(window + ENTITY_STACK)?, word(window + ENTITY_STACK + 8)?);
    if ptr == 0 || len == 0 || len > 256 { return None; }
    let b = safe_read(ptr, (len * 8) as usize)?;
    let ids: Vec<u64> = b.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
    let top = *ids.last()?;
    ids.iter().rev().find_map(|&e| crate::message_row::row_message(e).map(|(_, app)| (app, e, top)))
}

/// A gray box as last painted: where, and what to redraw when the mouse goes
/// onto or off it.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Spot { rect: [f32; 4], app: u64, row: u64, view: u64, at: Instant }

/// Gray boxes painted lately.
static SPOTS: Mutex<Vec<Spot>> = Mutex::new(Vec::new());
static WINDOW: AtomicU64 = AtomicU64::new(0);

fn inside(r: [f32; 4], p: (f32, f32)) -> bool {
    p.0 >= r[0] && p.0 < r[0] + r[2] && p.1 >= r[1] && p.1 < r[1] + r[3]
}

fn mouse(window: u64) -> Option<(f32, f32)> {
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

/// The effect's paint: a gray box under the mouse is painted in colour.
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
        if mouse(window).is_some_and(|p| inside(rect, p)) { *saturation = HOVERED; }
    });
}

/// A box (x, y, width, height; logical window pixels) that has a size.
fn read_rect(at: u64) -> Option<[f32; 4]> {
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
/// points in hex joined by `-` + `.svg`, the path `+0x74074f4` writes and
/// `+0x741c8e0` reads back.
fn unicode_emoji_path(path: &[u8]) -> bool {
    let Some(points) = path.strip_prefix(b"emoji/").and_then(|p| p.strip_suffix(b".svg")) else { return false };
    !points.is_empty() && points.split(|&b| b == b'-').all(|p| (1..=6).contains(&p.len()) && p.iter().all(u8::is_ascii_hexdigit))
}

/// Where a 24-byte small string (mana's URL; as `+0xa149884` reads it) keeps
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
/// message's row. Every other picture returns after three loads.
extern "C" fn picture(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| unsafe {
        let (c, window) = ((*regs)[0], (*regs)[1]);
        let img = *((c + C_IMG) as *const u64);
        if img == 0 || !matches!(*((img + IMG_SOURCE) as *const u64), SOURCE_PATH | SOURCE_CUSTOM) { return; }
        let gray = *((c + C_GRAY) as *const u64);
        if gray != img + IMG_GRAYSCALE { return; }
        let gray = gray as *mut u8;
        // Nothing drawn deleted and nothing Vinny grayed: Discord's own paint.
        if *gray == 0 && !crate::message_row::any_deleted() { return; }
        if !is_emoji(img) { return; }
        let want = match deleted_row(window) {
            Some((app, row, view)) => {
                let Some(rect) = read_rect(*((c + C_BOUNDS) as *const u64)) else { return };
                WINDOW.store(window, Ordering::Relaxed);
                remember(Spot { rect, app, row, view, at: Instant::now() });
                emoji_gray(true, mouse(window).is_some_and(|p| inside(rect, p)))
            }
            None => emoji_gray(false, false),
        };
        if want {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| crate::log("MessageLogger: a deleted message's emoji is drawn gray"));
        }
        if *gray != u8::from(want) { *gray = u8::from(want); }
    });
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
        Ok(()) => crate::log("hooked the image fill: MessageLogger draws a deleted message's emoji gray, in colour while hovered"),
        Err(e) => crate::log(&format!("MessageLogger: a deleted message's emoji stay in colour: {e}")),
    }
    check(m, &[MAKE_MUT, NEW_RARE, RARE_MUT].iter().copied().chain(RELIED.iter().copied()).collect::<Vec<_>>(), &[SET_ID, EFFECT])?;
    unsafe {
        let hook = vinny_hook::inline::install(at(SET_ID), set_id as *const () as usize)?;
        ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
        std::mem::forget(vinny_hook::inline::probe(at(EFFECT), 0, effect)?);
    }
    Ok(())
}

/// A loader's vtable as Vinny knows it: its closure's size and its call.
/// `word(i)` reads the vtable's i-th word (in memory, or in the file).
fn loader_is(loader: (u64, u64, u64), word: impl Fn(u64) -> Option<u64>, base: u64) -> bool {
    word(1) == Some(loader.1) && word(3) == Some(base + loader.2)
}

/// The emoji part: its code, and both loaders' vtables as they are in memory.
fn install_emoji(m: &vinny_hook::macho::MachO, slide: u64, at: impl Fn(Range) -> usize) -> Result<(), String> {
    check(m, EMOJI_RELIED, &[FILL])?;
    let base = m.text_base + slide;
    for loader in [EMOJI_LOADER, URL_LOADER] {
        if !loader_is(loader, |i| word(base + loader.0 + i * 8), base) {
            return Err(format!("the image loader at +{:#x} isn't what Vinny knows", loader.0));
        }
    }
    unsafe { std::mem::forget(vinny_hook::inline::probe(at(FILL), 0, picture)?) };
    Ok(())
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
        assert!(loader_is(EMOJI_LOADER, words([1, 0xd8, 8, 0x1000 + 0x8a250b0]), 0x1000));
        assert!(!loader_is(EMOJI_LOADER, words([1, 0xd8, 8, 0x8a250b0]), 0x1000));
        assert!(!loader_is(EMOJI_LOADER, words([1, 0x90, 8, 0x1000 + 0x8a250b0]), 0x1000));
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
    /// against the frozen copy of stable 2.0.101652, both loaders' vtables, and
    /// the fill's closure fields.
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101652/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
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
        assert_eq!(adrp_add(0x8a0bc58), EMOJI_LOADER.0);
        assert_eq!(adrp_add(0x9ba7308), URL_LOADER.0);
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
        assert_eq!(word(0xa0ac888), 0xf940_0013);
        assert_eq!(word(0xa0acc48), 0xa943_22d9);
        assert_eq!(word(0xa0acc58), 0xa945_72d8);
        assert_eq!(word(0xa0ace60), 0x3940_0106);
        let mut other = file.clone();
        let at = (text.offset + m.text_base + FILL.0 + 8 - text.addr) as usize;
        other[at] ^= 1;
        assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap(), EMOJI_RELIED, &[FILL]).is_err(), "one changed bit is refused");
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
