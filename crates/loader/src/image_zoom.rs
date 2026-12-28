//! ImageZoom: a lens over the picture in Discord's media viewer while the left button is held on
//! it. `vault/Research/ImageZoom.md`.
//!
//! The function that makes the picture's box is hooked. Its result gets a transparent box over it
//! that notices presses: gpui itself says whether the picture is what was pressed, and where it is
//! in the window. From the press on, an AppKit monitor has the mouse and the wheel, and the lens is
//! a view of its own over Discord's: Discord draws nothing while the lens moves.
//!
//! The picture in the lens is loaded in its own size while the viewer is open. What moves (a GIF
//! file, or a GIF that is a video) comes from Discord instead: each frame as it is painted.
//!
//! D15: addresses are never logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::encode::{Encoding, RefEncode};
use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use vinny::plugins::image_zoom::{self as zoom, Settings};
use vinny_hook::inline::safe_read;

use crate::menus::{Line, Rich};
use crate::overlay::{lock, word};
use crate::settings_page::Element;
use crate::ui;

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `media_box(&Viewer, &[x, y, w, h], kind, &Option<Entity<VideoView>>, window, &mut Context,
/// opacity) -> AnyElement` (x8): the picture's box, put where the four numbers say. Hooked.
const MEDIA_BOX: Range = (0x4a2c910, 0x4a2dc48, 0x5a335f41720401d1);
/// `Window::paint_image(&mut Window, &bounds, &image bounds, &corners, Arc<RenderImage>, frame,
/// grayscale)`. Hooked.
const PAINT_IMAGE: Range = (0xaa007c0, 0xaa01480, 0xad6b0e49636d2f91);
/// `paint_surface(&mut Window, &bounds, &source)`: a video's frame. Hooked.
const PAINT_SURFACE: Range = (0xa9dc040, 0xa9dc814, 0x92b0007325dd618c);
/// `(&Viewer) -> &Media`: the one on screen. Read as [`current`] does.
const CURRENT: Range = (0x49cc608, 0x49cc650, 0xf728ec58f8033d17);
/// What the box multiplies its numbers with: Discord's zoom, by its thread-local's key.
const NUMBER: Range = (0xa73df64, 0xa73df94, 0x28914284f2fe2743);
const SCALE_KEY: u64 = 0x1a03e520;
/// What is at [`SCALE_KEY`]: the function that finds the number.
const SCALE_OF: u64 = 0x4a3f608;
/// Relied on: [`SCALE_OF`]; where [`CURRENT`] has its index from; which image is painted, and what paints it;
/// how gpui says where a box is and cuts one off (as `category_dialog.rs`).
const RELIED: [Range; 5] = [
    (SCALE_OF, 0x4a3f628, 0x83ccbbeb6c284039),
    (0x8b49004, 0x8b4900c, 0x5030cacd2cce266e),
    (0xa994de4, 0xa995678, 0x4b29687106133428),
    (0xa9eea78, 0xa9ef070, 0x977b897f6ec2f9c3),
    (0xa9d1998, 0xa9d1b18, 0x77f0474d74468d55),
];

/// In the viewer: its list of media (pointer, length), which one is shown, and how far Discord's
/// own zoom button has zoomed in (1: not).
const VIEWER_MEDIA: u64 = 0x218;
const VIEWER_INDEX: u64 = 0x4f8;
const VIEWER_ZOOM: u64 = 0x55c;
/// In a `Media` (`image_viewer.rs`): three addresses, and whether it is an image (0), a video (1)
/// or a GIF played as one (2).
const MEDIA: u64 = 0x2f8;
const MEDIA_SHOWN: u64 = 0x40;
const MEDIA_ZOOMED: u64 = 0x58;
const MEDIA_LINK: u64 = 0x88;
const MEDIA_FORM: u64 = 0x2f1;
const LONGEST: u64 = 1 << 16;

static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);
/// Whether [`install`] found everything it knows.
static KNOWN: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);

pub fn set(settings: Option<Settings>) { *lock(&SETTINGS) = settings; }

fn wanted() -> Option<Settings> { if KNOWN.load(Ordering::Relaxed) { *lock(&SETTINGS) } else { None } }

fn say(what: &str) { crate::log(&format!("ImageZoom: {what}")); }

fn floats<const N: usize>(at: u64) -> Option<[f32; N]> {
    let bytes = safe_read(at, N * 4)?;
    let all: [f32; N] = std::array::from_fn(|i| f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().expect("4 bytes")));
    all.iter().all(|n| n.is_finite()).then_some(all)
}

// ------------------------------------------------------------------ the viewer

/// The viewer's current media.
fn current(viewer: u64) -> Option<u64> {
    let (list, count, index) = (word(viewer + VIEWER_MEDIA)?, word(viewer + VIEWER_MEDIA + 8)?, word(viewer + VIEWER_INDEX)?);
    (index < count).then(|| list.checked_add(index.checked_mul(MEDIA)?)).flatten()
}

/// Whether the picture gets a lens: every image, and every GIF played as a video. Vencord has none
/// on a video. For an image, where it is loaded from: `None` if that isn't one of Discord's servers.
fn lens_on(media: u64) -> Option<Option<String>> {
    match safe_read(media + MEDIA_FORM, 1)?[0] { 0 => {} 2 => return Some(None), _ => return None }
    let text = |at: u64| {
        let (ptr, len) = (word(at + 8)?, word(at + 16)?);
        if len == 0 || len > LONGEST { return None; }
        String::from_utf8(safe_read(ptr, len as usize)?).ok()
    };
    let addresses: Vec<String> = [MEDIA_LINK, MEDIA_ZOOMED, MEDIA_SHOWN].into_iter().filter_map(|at| text(media + at)).collect();
    zoom::source(addresses.iter().map(String::as_str)).map(Some)
}

thread_local! {
    /// The box being made: where it goes, and where in its parent it is.
    static MAKING: Cell<Option<(u64, [f32; 4])>> = const { Cell::new(None) };
}

extern "C" fn before(_: u64, regs: *const [u64; 9]) {
    MAKING.set(None);
    let _ = catch_unwind(|| {
        let r = unsafe { &*regs };
        if wanted().is_none() || !ui::enabled() { return; }
        // Zoomed in with Discord's button: dragging moves the picture then.
        if floats::<1>(r[0] + VIEWER_ZOOM).is_none_or(|[z]| z > 1.001) { return; }
        let (Some(media), Some(place)) = (current(r[0]), floats::<4>(r[1])) else { return };
        match lens_on(media) {
            Some(Some(address)) => load(address, (word(r[5]).unwrap_or(0), word(r[5] + 8).unwrap_or(0))),
            // The last picture isn't this one's.
            Some(None) => *lock(&LOADED) = None,
            None => return,
        }
        MAKING.set(Some((r[8], place)));
    });
}

/// Puts the box that notices presses over the picture's, both in one over their parent.
extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let Some((out, place)) = MAKING.take() else { return };
    let _ = catch_unwind(|| unsafe {
        let number: unsafe extern "C-unwind" fn(u64) -> f32 = std::mem::transmute(BASE.load(Ordering::Relaxed) + NUMBER.0);
        let scale = number(BASE.load(Ordering::Relaxed) + SCALE_KEY);
        let [x, y, w, h] = place.map(|n| n * scale);
        let out = out as *mut Element;
        let mut cover = ui::div();
        ui::style(&mut cover).cover();
        let mut presses = ui::div();
        ui::style(&mut presses).absolute().left(x).top(y).width(w).height(h);
        ui::on_press(&mut presses, PRESS);
        ui::add_element(&mut cover, out.read());
        ui::add_div(&mut cover, presses);
        out.write(ui::finish(cover));
    });
}

const PRESS: u64 = 0x5a4f_4f4d_0000_0000;
pub fn owns(action: u64) -> bool { action == PRESS }

/// The picture was pressed: gpui's event starts with the mouse's place, and the hitbox has the
/// box's place and size after its id.
pub fn pressed(event: u64, hitbox: u64, window: u64, app: u64) {
    if !matches!(crate::overlay::pressed_with(), crate::overlay::Button::Left { .. }) { return; }
    let done = catch_unwind(|| unsafe {
        let (Some(settings), Some([x, y]), Some(shown)) = (wanted(), floats::<2>(event), floats::<4>(hitbox + 8)) else { return };
        if !inside((x, y), shown) { return say("a press wasn't where Vinny looks; there is no lens") }
        if !take_mouse() { return say("macOS gave no monitor; there is no lens") }
        let lens = Lens::new(settings, (x, y), shown);
        HELD.set(Some(lens));
        show_picture();
        FOLLOWING.store(true, Ordering::Relaxed);
        // For the frame that is on screen now.
        crate::overlay::redraw_soon(window, app);
    });
    if done.is_err() { say("a press failed; there is no lens"); }
}

fn inside(mouse: (f32, f32), [x, y, w, h]: [f32; 4]) -> bool { (x..=x + w).contains(&mouse.0) && (y..=y + h).contains(&mouse.1) }

// ------------------------------------------------------------------ the mouse

thread_local! {
    /// While the button is held: the lens, `None` inside once it is gone for good.
    static HELD: RefCell<Option<Option<Lens>>> = const { RefCell::new(None) };
    static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

const LEFT_DOWN: usize = 1;
const LEFT_UP: usize = 2;
const LEFT_DRAGGED: usize = 6;
const KEY_DOWN: usize = 10;
const SCROLL_WHEEL: usize = 22;

/// What becomes of an event.
#[derive(Debug, PartialEq)]
enum Then { Goes, Stops, GoesAway }

/// The mouse and wheel come here first, until [`release_mouse`].
fn take_mouse() -> bool {
    if MONITOR.with_borrow(|m| m.is_some()) { return true; }
    let handler = RcBlock::new(|event: *mut AnyObject| -> *mut AnyObject {
        match catch_unwind(AssertUnwindSafe(|| unsafe { happened(event) })) {
            Ok(Then::Stops) => std::ptr::null_mut(),
            // Discord zooms in when the picture is clicked. It hears that the button went up, but far from it.
            Ok(Then::GoesAway) => unsafe { far_away(event) }.map_or(event, Retained::autorelease_ptr),
            _ => event,
        }
    });
    let mask = [LEFT_DOWN, LEFT_UP, LEFT_DRAGGED, KEY_DOWN, SCROLL_WHEEL].iter().fold(0u64, |m, k| m | 1 << k);
    let monitor: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: mask, handler: &*handler] };
    let got = monitor.is_some();
    MONITOR.set(monitor);
    got
}

/// Not from inside the monitor itself: its block is still running.
fn release_mouse() {
    DispatchQueue::main().exec_async(|| {
        if HELD.with_borrow(|h| h.is_some()) { return; }
        if let Some(m) = MONITOR.take() { let _: () = unsafe { msg_send![class!(NSEvent), removeMonitor: &*m] }; }
    });
}

unsafe fn far_away(event: *mut AnyObject) -> Option<Retained<AnyObject>> {
    let (flags, time, window, number): (usize, f64, isize, isize) = (msg_send![event, modifierFlags], msg_send![event, timestamp], msg_send![event, windowNumber], msg_send![event, eventNumber]);
    msg_send![class!(NSEvent), mouseEventWithType: LEFT_UP, location: NSPoint::new(-1000.0, -1000.0), modifierFlags: flags, timestamp: time,
        windowNumber: window, context: std::ptr::null_mut::<AnyObject>(), eventNumber: number, clickCount: 1isize, pressure: 0f32]
}

unsafe fn happened(event: *mut AnyObject) -> Then {
    if event.is_null() || HELD.with_borrow(|h| h.is_none()) { return Then::Goes; }
    match msg_send![event, type] {
        LEFT_DRAGGED => {
            let at: NSPoint = msg_send![event, locationInWindow];
            with_lens(|l| l.follow(at));
            Then::Stops
        }
        SCROLL_WHEEL => {
            let (x, y, exact, flags): (f64, f64, bool, usize) = (msg_send![event, scrollingDeltaX], msg_send![event, scrollingDeltaY], msg_send![event, hasPreciseScrollingDeltas], msg_send![event, modifierFlags]);
            let at: NSPoint = msg_send![event, locationInWindow];
            let shift = flags & 1 << 17 != 0;
            with_lens(|l| { l.scroll(turned(x, y, exact, shift), shift); l.follow(at) });
            Then::Stops
        }
        LEFT_UP => { end(); Then::GoesAway }
        // The button never went up here: the press is a new one.
        LEFT_DOWN => { end(); Then::Goes }
        // Escape and the arrows take the picture away.
        _ => { let lens = HELD.with_borrow_mut(|h| h.as_mut().and_then(Option::take)); if let Some(l) = lens { l.gone() } Then::Goes }
    }
}

/// How far down the wheel turned, in the browser's pixels (40 to a notch's line on a Mac). With
/// shift macOS turns a mouse's wheel sideways.
fn turned(x: f64, y: f64, exact: bool, shift: bool) -> f32 {
    let by = if y == 0.0 && shift { x } else { y };
    -(by as f32) * if exact { 1.0 } else { 40.0 }
}

fn with_lens(f: impl FnOnce(&mut Lens)) { HELD.with(|h| if let Ok(mut h) = h.try_borrow_mut() { if let Some(Some(l)) = h.as_mut() { f(l) } }) }

fn end() {
    if let Some(Some(lens)) = HELD.take() { lens.gone(); }
    release_mouse();
}

// ------------------------------------------------------------------ the lens

/// CSS's `2px solid grey`, and room around it for its shadow.
const BORDER: f32 = 2.0;
const SHADOW: f32 = 2.0;
const ROOM: f32 = 8.0;

/// A `CGColorRef` as objc2 wants to know it.
#[repr(C)]
struct CGColor([u8; 0]);
unsafe impl RefEncode for CGColor { const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[])); }

struct Lens {
    settings: Settings,
    zoom: f32,
    size: f32,
    /// The picture in the window, and the mouse, from the top left.
    shown: [f32; 4],
    mouse: (f32, f32),
    /// Discord's content view, the lens's view over it, what cuts it round, and the picture's layer.
    parent: Retained<AnyObject>,
    view: Retained<AnyObject>,
    cut: Retained<AnyObject>,
    picture: Retained<AnyObject>,
    /// The frame of Discord's in the lens (0: none).
    frame: u64,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> NSRect { NSRect::new(NSPoint::new(x.into(), y.into()), NSSize::new(w.into(), h.into())) }

/// Changes layers at once: Core Animation would slide them there.
unsafe fn at_once(f: impl FnOnce()) {
    let _: () = msg_send![class!(CATransaction), begin];
    let _: () = msg_send![class!(CATransaction), setDisableActions: true];
    f();
    let _: () = msg_send![class!(CATransaction), commit];
}

impl Lens {
    /// Over the window whose press AppKit is handling.
    unsafe fn new(settings: Settings, mouse: (f32, f32), shown: [f32; 4]) -> Option<Lens> {
        let app: Option<Retained<AnyObject>> = msg_send![class!(NSApplication), sharedApplication];
        let event: Option<Retained<AnyObject>> = msg_send![&*app?, currentEvent];
        let window: Option<Retained<AnyObject>> = msg_send![&*event?, window];
        let parent: Option<Retained<AnyObject>> = msg_send![&*window?, contentView];
        let parent = parent?;
        let view: Option<Retained<AnyObject>> = msg_send![msg_send![class!(NSView), alloc], initWithFrame: rect(0.0, 0.0, 1.0, 1.0)];
        let layer = || -> Option<Retained<AnyObject>> { msg_send![class!(CALayer), layer] };
        let (view, root, cut, picture) = (view?, layer()?, layer()?, layer()?);
        let grey: Option<Retained<AnyObject>> = msg_send![class!(NSColor), colorWithSRGBRed: 0.5f64, green: 0.5f64, blue: 0.5f64, alpha: 1f64];
        let grey = grey?;
        let grey: *mut CGColor = msg_send![&*grey, CGColor];
        let filter = NSString::from_str(if settings.nearest { "nearest" } else { "linear" });
        at_once(|| {
            let _: () = msg_send![&*root, setShadowColor: grey];
            let _: () = msg_send![&*root, setShadowOpacity: 1f32];
            let _: () = msg_send![&*root, setShadowRadius: f64::from(SHADOW)];
            let _: () = msg_send![&*root, setShadowOffset: NSSize::new(0.0, 0.0)];
            let _: () = msg_send![&*cut, setBorderColor: grey];
            let _: () = msg_send![&*cut, setBorderWidth: f64::from(BORDER)];
            let _: () = msg_send![&*cut, setMasksToBounds: true];
            let _: () = msg_send![&*picture, setMagnificationFilter: &*filter];
            let _: () = msg_send![&*cut, addSublayer: &*picture];
            let _: () = msg_send![&*root, addSublayer: &*cut];
            // The layer first: then it is the view's to place, and what is in it Vinny's.
            let _: () = msg_send![&*view, setLayer: &*root];
            let _: () = msg_send![&*view, setWantsLayer: true];
        });
        let lens = Lens { zoom: settings.zoom, size: settings.size, settings, shown, mouse, parent, view, cut, picture, frame: 0 };
        lens.place();
        let _: () = msg_send![&*lens.parent, addSubview: &*lens.view];
        Some(lens)
    }

    unsafe fn place(&self) {
        let (s, outer) = (self.size, self.size + 2.0 * BORDER);
        let [x, y, w, h] = zoom::placed((self.mouse.0 - self.shown[0], self.mouse.1 - self.shown[1]), (self.shown[2], self.shown[3]), self.zoom, s);
        let bounds: NSRect = msg_send![&*self.parent, bounds];
        let flipped: bool = msg_send![&*self.parent, isFlipped];
        let whole = outer + 2.0 * ROOM;
        let top = self.mouse.1 - whole / 2.0;
        at_once(|| {
            let _: () = msg_send![&*self.view, setHidden: !inside(self.mouse, self.shown)];
            let _: () = msg_send![&*self.view, setFrame: rect(self.mouse.0 - whole / 2.0, if flipped { top } else { bounds.size.height as f32 - top - whole }, whole, whole)];
            let _: () = msg_send![&*self.cut, setFrame: rect(ROOM, ROOM, outer, outer)];
            let _: () = msg_send![&*self.cut, setCornerRadius: f64::from(if self.settings.square { 0.0 } else { outer / 2.0 })];
            // Layers count from the bottom.
            let _: () = msg_send![&*self.picture, setFrame: rect(BORDER + x, BORDER + s - y - h, w, h)];
        });
    }

    /// The mouse is at `at`, from the window's bottom left.
    fn follow(&mut self, at: NSPoint) {
        unsafe {
            let bounds: NSRect = msg_send![&*self.parent, bounds];
            self.mouse = (at.x as f32, (bounds.size.height - at.y) as f32);
            self.place();
        }
    }

    fn scroll(&mut self, down: f32, shift: bool) {
        // As in Vencord, only while the lens is seen.
        if inside(self.mouse, self.shown) { (self.zoom, self.size) = self.settings.scrolled(self.zoom, self.size, down, shift); }
    }

    fn show(&self, image: &Image) {
        unsafe { at_once(|| { let _: () = msg_send![&*self.picture, setContents: image.0 as *mut AnyObject]; }) }
    }

    /// Discord painted the frame called `frame` at `at`.
    fn turn_to(&mut self, at: [f32; 4], frame: u64, image: impl FnOnce() -> Option<Image>) {
        if self.frame == frame || !same_place(at, self.shown) { return; }
        if let Some(i) = image() { self.show(&i); self.frame = frame; }
    }

    fn gone(self) {
        FOLLOWING.store(false, Ordering::Relaxed);
        let _: () = unsafe { msg_send![&*self.view, removeFromSuperview] };
        if !self.settings.save { return; }
        // Known here at once: the next press may come before it is saved.
        if let Some(s) = lock(&SETTINGS).as_mut() { (s.zoom, s.size) = (self.zoom, self.size); }
        if self.zoom != self.settings.zoom { crate::native::set_text_setting(zoom::NAME, "zoom", zoom::written(self.zoom)); }
        if self.size != self.settings.size { crate::native::set_text_setting(zoom::NAME, "size", zoom::written(self.size)); }
    }
}

// ------------------------------------------------------------------ the picture

type Ref = *const c_void;
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: Ref, options: Ref) -> Ref;
    fn CGImageSourceCreateThumbnailAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
    static kCGImageSourceShouldCacheImmediately: Ref;
    static kCGImageSourceCreateThumbnailFromImageAlways: Ref;
    static kCGImageSourceCreateThumbnailWithTransform: Ref;
    static kCGImageSourceThumbnailMaxPixelSize: Ref;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(it: Ref);
    fn CFGetTypeID(it: Ref) -> usize;
    fn CFDataCreate(allocator: Ref, bytes: *const u8, length: isize) -> Ref;
    fn CFNumberCreate(allocator: Ref, kind: isize, value: *const i32) -> Ref;
    fn CFDictionaryCreate(allocator: Ref, keys: *const Ref, values: *const Ref, count: isize, key_calls: *const u8, value_calls: *const u8) -> Ref;
    static kCFBooleanTrue: Ref;
    static kCFTypeDictionaryKeyCallBacks: [usize; 6];
    static kCFTypeDictionaryValueCallBacks: [usize; 5];
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGDataProviderCreateWithCFData(data: Ref) -> Ref;
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    fn CGImageCreate(width: usize, height: usize, bits: usize, bits_per_pixel: usize, row: usize, space: Ref, info: u32, from: Ref, decode: Ref, smooth: bool, intent: i32) -> Ref;
    static kCGColorSpaceSRGB: Ref;
}
#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" { fn CVPixelBufferGetTypeID() -> usize; }
#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" { fn VTCreateCGImageFromCVPixelBuffer(buffer: Ref, options: Ref, image: *mut Ref) -> i32; }
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

/// Something of Core Foundation's that Vinny owns.
struct Owned(Ref);
impl Owned { fn new(at: Ref) -> Option<Owned> { (!at.is_null()).then(|| Owned(at)) } }
impl Drop for Owned { fn drop(&mut self) { unsafe { CFRelease(self.0) } } }
// SAFETY: these are made once and only read; Core Graphics allows that from any thread.
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}
type Image = Owned;

/// The largest side Core Animation shows.
static LARGEST: i32 = 16_384;

/// The picture in a file, turned as its camera says, as browsers do. Of a moving one, the first frame.
fn picture_in(file: &[u8]) -> Option<Image> {
    unsafe {
        let data = Owned::new(CFDataCreate(std::ptr::null(), file.as_ptr(), file.len() as isize))?;
        let source = Owned::new(CGImageSourceCreateWithData(data.0, std::ptr::null()))?;
        // 3: kCFNumberSInt32Type.
        let largest = Owned::new(CFNumberCreate(std::ptr::null(), 3, &LARGEST))?;
        let options = dictionary(&[(kCGImageSourceCreateThumbnailFromImageAlways, kCFBooleanTrue), (kCGImageSourceCreateThumbnailWithTransform, kCFBooleanTrue),
            (kCGImageSourceShouldCacheImmediately, kCFBooleanTrue), (kCGImageSourceThumbnailMaxPixelSize, largest.0)])?;
        Owned::new(CGImageSourceCreateThumbnailAtIndex(source.0, 0, options.0))
    }
}

/// `options` for ImageIO.
unsafe fn dictionary(of: &[(Ref, Ref)]) -> Option<Owned> {
    let (keys, values): (Vec<Ref>, Vec<Ref>) = of.iter().copied().unzip();
    Owned::new(CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), of.len() as isize,
        (&raw const kCFTypeDictionaryKeyCallBacks).cast(), (&raw const kCFTypeDictionaryValueCallBacks).cast()))
}

/// An image of gpui's pixels, copied: blue, green, red, alpha.
unsafe fn from_pixels(at: u64, len: usize, width: usize, height: usize) -> Option<Image> {
    if at == 0 || width == 0 || height == 0 || width.checked_mul(height)?.checked_mul(4)? != len || len as u64 > MOST_BYTES { return None; }
    let data = Owned::new(CFDataCreate(std::ptr::null(), at as *const u8, len as isize))?;
    let (from, space) = (Owned::new(CGDataProviderCreateWithCFData(data.0))?, Owned::new(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?);
    // kCGImageAlphaFirst, kCGBitmapByteOrder32Little.
    Owned::new(CGImageCreate(width, height, 8, 32, width * 4, space.0, 4 | 2 << 12, from.0, std::ptr::null(), true, 0))
}

/// The picture of the viewer that is open: only the one on screen.
struct Loaded {
    address: String,
    /// Discord's App and the viewer's entity in it.
    viewer: (u64, u64),
    drawn: Instant,
    /// `None` while it loads, and if it can't be had.
    picture: Option<Arc<Image>>,
}
static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

const MOST_BYTES: u64 = 256 << 20;

/// Loads the picture at `address` for the lens, unless it is there or on its way. Main thread.
fn load(address: String, viewer: (u64, u64)) {
    let mut loaded = lock(&LOADED);
    if let Some(l) = loaded.as_mut().filter(|l| l.address == address && (l.viewer == viewer || l.picture.is_some())) {
        (l.viewer, l.drawn) = (viewer, Instant::now());
        return;
    }
    *loaded = Some(Loaded { address: address.clone(), viewer, drawn: Instant::now(), picture: None });
    drop(loaded);
    forget_later();
    let job = move || {
        let _ = catch_unwind(|| {
            let picture = match fetch(&address).and_then(|b| picture_in(&b).ok_or("it isn't a picture macOS knows".into())) {
                Ok(p) => Arc::new(p),
                Err(e) => return say(&format!("a picture couldn't be loaded, its lens stays empty: {e}")),
            };
            match lock(&LOADED).as_mut().filter(|l| l.address == address) { Some(l) => l.picture = Some(picture), None => return }
            DispatchQueue::main().exec_async(|| { let _ = catch_unwind(show_picture); });
        });
    };
    if std::thread::Builder::new().name("vinny-image-zoom".into()).spawn(job).is_err() { say("no thread to load a picture with"); }
}

/// ureq's own error text has the address: it is never logged.
fn fetch(address: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let agent = ureq::AgentBuilder::new().https_only(true).redirects(0).timeout(Duration::from_secs(60)).build();
    let answer = agent.get(address).call().map_err(|e| match e { ureq::Error::Status(code, _) => format!("the server said {code}"), ureq::Error::Transport(t) => format!("{:?}", t.kind()) })?;
    if answer.status() != 200 { return Err(format!("the server said {}", answer.status())); }
    let mut bytes = Vec::new();
    answer.into_reader().take(MOST_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("{:?}", e.kind()))?;
    if bytes.len() as u64 > MOST_BYTES { return Err("it is too large".into()); }
    Ok(bytes)
}

/// Lets the picture go once its viewer is closed.
fn forget_later() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    const EVERY: Duration = Duration::from_secs(5);
    fn look() {
        WAITING.store(false, Ordering::Relaxed);
        let _ = catch_unwind(|| {
            let Some((viewer, drawn)) = lock(&LOADED).as_ref().map(|l| (l.viewer, l.drawn)) else { return };
            let open = drawn.elapsed() < EVERY || unsafe { crate::question::entity(viewer.0, viewer.1) }.is_some();
            if open { forget_later() } else { *lock(&LOADED) = None }
        });
    }
    if cfg!(test) || WAITING.swap(true, Ordering::Relaxed) { return; }
    let Ok(when) = DispatchTime::try_from(EVERY) else { return };
    let _ = DispatchQueue::main().after(when, look);
}

/// Puts the picture in the lens, if both are there. Main thread.
fn show_picture() {
    let Some(picture) = lock(&LOADED).as_ref().and_then(|l| l.picture.clone()) else { return };
    with_lens(|l| if l.frame == 0 { l.show(&picture) });
}

/// While a lens is on screen.
static FOLLOWING: AtomicBool = AtomicBool::new(false);

/// In a `RenderImage`: the stream it is a frame of (none for a still picture), its own number, and
/// its frames, a `SmallVec` with room for one: how many, then that one, or a pointer and how many.
const IMAGE_STREAM: u64 = 0x18;
const IMAGE_ID: u64 = 0x1a0;
const IMAGE_FRAMES: u64 = 0x1a8;
/// A frame: the pixels' pointer and length at +8, their width and height at +0x18.
const FRAME: u64 = 0x38;

/// Discord paints an image. A moving picture is a new image for each frame, all of one stream (or
/// one image with several frames). If it is the viewer's, the lens shows the same frame.
extern "C" fn painted(_: u64, regs: *const [u64; 9]) {
    if !FOLLOWING.load(Ordering::Relaxed) { return; }
    let _ = catch_unwind(|| {
        let r = unsafe { &*regs };
        let (Some(at), image, index) = (floats::<4>(r[2]), r[4], r[5]) else { return };
        if index == 0 && word(image + IMAGE_STREAM).is_none_or(|s| s == 0) { return; }
        let Some(id) = word(image + IMAGE_ID) else { return };
        with_lens(|l| l.turn_to(at, id << 16 | index << 1 | 1, || unsafe { frame_of(image, index) }));
    });
}

unsafe fn frame_of(image: u64, index: u64) -> Option<Image> {
    let inline = word(image + IMAGE_FRAMES)?;
    let (list, count) = if inline > 1 { (word(image + IMAGE_FRAMES + 8)?, word(image + IMAGE_FRAMES + 16)?) } else { (image + IMAGE_FRAMES + 8, inline) };
    if index >= count { return None; }
    let frame = list + index * FRAME;
    let size = word(frame + 0x18)?;
    from_pixels(word(frame + 8)?, word(frame + 0x10)? as usize, size as u32 as usize, (size >> 32) as usize)
}

/// In a surface's source: what it is, and that it is a `CVPixelBuffer`, whose pointer comes first.
const SOURCE_KIND: u64 = 0x1c;
const PIXEL_BUFFER: u32 = 10;

/// The same for a video's frame: a GIF that is played as one.
extern "C" fn surface(_: u64, regs: *const [u64; 9]) {
    if !FOLLOWING.load(Ordering::Relaxed) { return; }
    let _ = catch_unwind(|| {
        let r = unsafe { &*regs };
        let (Some(at), Some(buffer)) = (floats::<4>(r[1]), word(r[2])) else { return };
        if safe_read(r[2] + SOURCE_KIND, 4).is_none_or(|k| k != PIXEL_BUFFER.to_le_bytes()) { return; }
        with_lens(|l| l.turn_to(at, buffer, || unsafe { video_frame(buffer as Ref) }));
    });
}

unsafe fn video_frame(buffer: Ref) -> Option<Image> {
    if buffer.is_null() || safe_read(buffer as u64, 16).is_none() || CFGetTypeID(buffer) != CVPixelBufferGetTypeID() { return None; }
    let mut image = std::ptr::null();
    if VTCreateCGImageFromCVPixelBuffer(buffer, std::ptr::null(), &mut image) != 0 { return None; }
    Owned::new(image)
}

/// Whether an image painted at `a` fills the box `b`: they share a middle, and one side at least.
fn same_place(a: [f32; 4], b: [f32; 4]) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < 3.0;
    near(a[0] + a[2] / 2.0, b[0] + b[2] / 2.0) && near(a[1] + a[3] / 2.0, b[1] + b[3] / 2.0) && (near(a[2], b[2]) || near(a[3], b[3]))
}

// ------------------------------------------------------------------ the menu

/// Whether a media is an image or a GIF played as a video.
pub fn has_lens(media: u64) -> bool { safe_read(media + MEDIA_FORM, 1).is_some_and(|b| b[0] == 0 || b[0] == 2) }

/// Vencord's group in the picture's menu. `None` while the plugin is off.
pub fn menu() -> Option<Vec<Line>> {
    let s = wanted()?;
    let switch = |id, label: &str, key: &'static str, on| Line::ViewlessCheck(
        Rich { id, label: label.into(), icon: None, act: std::rc::Rc::new(move |_, _| { crate::native::toggle_named_setting(zoom::NAME, key); }) }, on);
    let marks = |id, label: &str, key: &'static str, unit: &str, now: f32, marks: &[f32]| Line::Sub {
        id, label: label.into(), icon: None,
        lines: marks.iter().map(|&n| Line::ViewlessCheck(Rich {
            id: "vc-image-zoom-mark", label: format!("{}{unit}", zoom::written(n)), icon: None,
            act: std::rc::Rc::new(move |_, _| crate::native::set_text_setting(zoom::NAME, key, zoom::written(n))),
        }, n == now)).collect(),
    };
    Some(vec![
        Line::Separator,
        switch("vc-square", "Square Lens", "square", s.square),
        switch("vc-nearest-neighbour", "Nearest Neighbour", "nearestNeighbour", s.nearest),
        marks("vc-zoom", "Zoom", "zoom", "x", s.zoom, &zoom::ZOOMS),
        marks("vc-size", "Lens Size", "size", "", s.size, &zoom::SIZES),
        marks("vc-zoom-speed", "Zoom Speed", "zoomSpeed", "x", s.speed, &zoom::SPEEDS),
    ])
}

fn ranges() -> impl Iterator<Item = Range> { [MEDIA_BOX, PAINT_IMAGE, PAINT_SURFACE, CURRENT, NUMBER].into_iter().chain(RELIED) }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for r in ranges() {
        if crate::settings_menu::section_hash(m, r) != Some(r.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)); }
    }
    for r in [MEDIA_BOX, PAINT_IMAGE, PAINT_SURFACE] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let base = m.text_base + slide;
    if word(base + SCALE_KEY) != Some(base + SCALE_OF) { return Err("Discord's zoom isn't where Vinny knows it".into()); }
    BASE.store(base, Ordering::Relaxed);
    unsafe {
        std::mem::forget(vinny_hook::inline::probe((base + PAINT_IMAGE.0) as usize, 0, painted)?);
        std::mem::forget(vinny_hook::inline::probe((base + PAINT_SURFACE.0) as usize, 0, surface)?);
        std::mem::forget(vinny_hook::inline::around((base + MEDIA_BOX.0) as usize, 0, before, after)?);
    }
    KNOWN.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Settings { zoom::settings("image-zoom:1100:2:100:0.5").unwrap() }

    /// A method macOS doesn't have throws, and that ends Discord.
    #[test]
    fn macos_has_the_methods_called_on_it() {
        use objc2::sel;
        for (class, methods) in [
            (class!(NSView), &[sel!(initWithFrame:), sel!(setLayer:), sel!(setWantsLayer:), sel!(setHidden:), sel!(setFrame:), sel!(bounds), sel!(isFlipped), sel!(addSubview:), sel!(removeFromSuperview)][..]),
            (class!(CALayer), &[sel!(setShadowColor:), sel!(setShadowOpacity:), sel!(setShadowRadius:), sel!(setShadowOffset:), sel!(setBorderColor:), sel!(setBorderWidth:), sel!(setMasksToBounds:),
                sel!(setMagnificationFilter:), sel!(addSublayer:), sel!(setFrame:), sel!(setCornerRadius:), sel!(setContents:)]),
            (class!(NSEvent), &[sel!(scrollingDeltaX), sel!(scrollingDeltaY), sel!(hasPreciseScrollingDeltas), sel!(eventNumber), sel!(locationInWindow), sel!(modifierFlags), sel!(timestamp), sel!(window)]),
        ] {
            for m in methods { assert!(class.instance_method(*m).is_some(), "{class} has no {m}"); }
        }
    }

    /// The lens's real views, in no window: every call has the types macOS wants (a debug build checks them).
    #[test]
    fn a_lens_is_put_together_and_placed() {
        unsafe {
            let new = |class: &objc2::runtime::AnyClass| -> Retained<AnyObject> { msg_send![class, new] };
            let parent: Retained<AnyObject> = msg_send![msg_send![class!(NSView), alloc], initWithFrame: rect(0.0, 0.0, 800.0, 600.0)];
            let (view, cut, picture) = (new(class!(NSView)), new(class!(CALayer)), new(class!(CALayer)));
            let mut lens = Lens { settings: some(), zoom: 2.0, size: 100.0, shown: [100.0, 100.0, 400.0, 200.0], mouse: (0.0, 0.0), parent, view, cut, picture, frame: 0 };
            // 150 from the left, 180 from the top.
            lens.follow(NSPoint::new(150.0, 420.0));
            let (view, picture): (NSRect, NSRect) = (msg_send![&*lens.view, frame], msg_send![&*lens.picture, frame]);
            assert_eq!(view, rect(90.0, 360.0, 120.0, 120.0));
            // The picture's (50, 80), twice as large, is in the lens's middle (52 from its corner), from the bottom.
            assert_eq!(picture, rect(-48.0, 52.0 + 160.0 - 400.0, 800.0, 400.0));
            assert!(!msg_send![&*lens.view, isHidden]);
            lens.scroll(-100.0, false);
            assert_eq!(lens.zoom, 2.5);
            lens.follow(NSPoint::new(50.0, 420.0));
            lens.scroll(-100.0, false);
            assert!(msg_send![&*lens.view, isHidden]);
            assert_eq!(lens.zoom, 2.5, "off the picture");
        }
    }

    #[test]
    fn a_release_reaches_discord_far_from_the_picture() {
        unsafe {
            let up: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), mouseEventWithType: LEFT_UP, location: NSPoint::new(12.0, 34.0), modifierFlags: 0usize, timestamp: 5f64,
                windowNumber: 0isize, context: std::ptr::null_mut::<AnyObject>(), eventNumber: 7isize, clickCount: 1isize, pressure: 1f32];
            let up = up.unwrap();
            let at = Retained::as_ptr(&up) as *mut AnyObject;
            assert_eq!(happened(at), Then::Goes, "no lens: Discord's own");
            HELD.set(Some(None));
            assert_eq!(happened(at), Then::GoesAway);
            assert!(HELD.with_borrow(|h| h.is_none()));
            let away = far_away(at).unwrap();
            let (kind, place): (usize, NSPoint) = (msg_send![&*away, type], msg_send![&*away, locationInWindow]);
            assert_eq!((kind, place), (LEFT_UP, NSPoint::new(-1000.0, -1000.0)));
        }
    }

    #[test]
    fn the_wheel_counts_as_a_browsers() {
        assert_eq!(turned(0.0, 1.0, false, false), -40.0);
        assert_eq!(turned(0.0, 3.0, true, false), -3.0);
        assert_eq!(turned(2.0, 0.0, false, true), -80.0, "sideways with shift");
        assert_eq!(turned(2.0, 0.0, true, false), 0.0);
    }

    #[test]
    fn frames_are_those_of_the_image_over_the_same_place() {
        let shown = [100.0, 50.0, 400.0, 300.0];
        assert!(same_place([100.4, 50.0, 399.0, 300.0], shown));
        assert!(same_place([100.0, 51.0, 400.0, 298.0], shown));
        assert!(!same_place([100.0, 50.0, 40.0, 30.0], shown));
        assert!(!same_place([280.0, 180.0, 40.0, 40.0], shown), "an icon in its middle");
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" { fn CGImageGetWidth(image: Ref) -> usize; fn CGImageGetHeight(image: Ref) -> usize; }
    fn size(i: &Image) -> (usize, usize) { unsafe { (CGImageGetWidth(i.0), CGImageGetHeight(i.0)) } }

    #[test]
    fn a_file_is_read_and_anything_else_refused() {
        let gif = [&b"GIF89a"[..], &[1, 0, 1, 0, 0x80, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff], &[0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0, 0x3b]].concat();
        assert_eq!(picture_in(&gif).as_ref().map(size), Some((1, 1)));
        assert!(picture_in(b"no picture").is_none() && picture_in(b"").is_none());
    }

    #[test]
    fn a_painted_frame_is_found_in_its_image() {
        let pixels = [7u8; 3 * 2 * 4];
        let one = [24u64, pixels.as_ptr() as u64, 24, 3 | 2 << 32, 0, 0, 0];
        let mut image = [0u64; 0x80];
        let first = IMAGE_FRAMES as usize / 8;
        image[first] = 1;
        image[first + 1..first + 8].copy_from_slice(&one);
        let frame = |image: &[u64; 0x80], n| unsafe { frame_of(image.as_ptr() as u64, n) };
        assert_eq!(frame(&image, 0).as_ref().map(size), Some((3, 2)));
        assert!(frame(&image, 1).is_none());
        image[first + 4] = 3 | 3 << 32;
        assert!(frame(&image, 0).is_none(), "its size and pixels don't agree");
        let two = [one, one].concat();
        image[first..first + 3].copy_from_slice(&[2, two.as_ptr() as u64, 2]);
        assert_eq!(frame(&image, 1).as_ref().map(size), Some((3, 2)));
    }

    #[test]
    fn a_video_frame_becomes_an_image() {
        #[link(name = "CoreVideo", kind = "framework")]
        unsafe extern "C" { fn CVPixelBufferCreate(allocator: Ref, width: usize, height: usize, format: u32, options: Ref, out: *mut Ref) -> i32; }
        for format in [*b"BGRA", *b"420v"] {
            let mut buffer = std::ptr::null();
            assert_eq!(unsafe { CVPixelBufferCreate(std::ptr::null(), 64, 32, u32::from_be_bytes(format), std::ptr::null(), &mut buffer) }, 0);
            let buffer = Owned::new(buffer).unwrap();
            assert_eq!(unsafe { video_frame(buffer.0) }.as_ref().map(size), Some((64, 32)));
        }
        let other = unsafe { Owned::new(CFDataCreate(std::ptr::null(), [0u8; 16].as_ptr(), 16)) }.unwrap();
        assert!(unsafe { video_frame(other.0) }.is_none() && unsafe { video_frame(std::ptr::null()) }.is_none());
    }

    /// `cargo test -p vinny-loader -- --ignored image_zoom`
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in ranges() { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        for r in [MEDIA_BOX, PAINT_IMAGE, PAINT_SURFACE] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
        let word = |at: u64| u32::from_le_bytes(file[at as usize..at as usize + 4].try_into().unwrap());
        // ldr s11, [x20, #zoom]: the viewer (x20) isn't zoomed in.
        assert_eq!(word(0x4a2c9c8), 0xbd40_028b | (VIEWER_ZOOM as u32 / 4) << 10);
        // The current media: ldr x1, [x19, #count]; ldr x8, [x19, #list]; mov w9, #size.
        assert_eq!([0x49cc620u64, 0x49cc62c, 0x49cc630].map(word), [0xf940_0261 | (VIEWER_MEDIA as u32 / 8 + 1) << 10, 0xf940_0268 | (VIEWER_MEDIA as u32 / 8) << 10, 0x5280_0009 | (MEDIA as u32) << 5]);
        // add x0, x0, #0x4f0, then ldr x0, [x0, #8]: the index.
        assert_eq!([word(0x49cc618), word(0x8b49004)], [0x9100_0000 | (VIEWER_INDEX as u32 - 8) << 10, 0xf940_0400]);
        // paint_image: ldr x26, [x25, #stream]! (x25 = the image); a stream's one frame, its size and number.
        assert_eq!([0xaa00b0cu64, 0xaa00dac, 0xaa00db8, 0xaa00e84, 0xaa00dc4].map(word), [0xf841_8f3a, 0xf940_030a | (IMAGE_FRAMES as u32 / 8 + 1) << 10, 0xa940_9504, 0x9100_610e, 0xf940_0309 | (IMAGE_ID as u32 / 8) << 10]);
        // ldr w8, [x2, #kind]; for 10 (3 past 7), ldr x5, [x2].
        assert_eq!([0xa9dc06cu64, 0xa9dc090, 0xa9dc098].map(word), [0xb940_0048 | (SOURCE_KIND as u32 / 4) << 10, 0x7100_0d1f, 0xf940_0045]);
        // What the number's key is, before the system relocates it.
        assert_eq!(word(SCALE_KEY) as u64, SCALE_OF);
    }
}
