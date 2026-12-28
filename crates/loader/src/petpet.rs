//! petpet: fetches the pictures of a /petpet, has macOS draw them, and puts the GIF in the message
//! box (`vault/Research/Petpet.md`). The options and the GIF are in the plugin.
//!
//! D15: no address, name or id is logged.

use std::ffi::c_void;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vinny::core::Outgoing;
use vinny::plugins::petpet::{self as plugin, Ask, Drawing, From, FRAMES};

use crate::commands::clyde;
use crate::drive_upload::{Copied, Data};
use crate::send_wait::Place;
use crate::question::Waiting;

const HANDS: &str = "https://raw.githubusercontent.com/VenPlugs/petpet/main/frames/pet";
const NO_USER: &str = "Failed to fetch user. Check the console for more info.";
const MOST_BYTES: u64 = 64 << 20;

/// Runs a /petpet sent in `pane`. The GIF comes later.
///
/// # Safety
/// As the submit hook was called: on Discord's UI thread, in an update of `pane` with `cx`.
pub(crate) unsafe fn start(ask: Ask, me: u64, channel: u64, pane: u64, window: u64, cx: *const [u64; 5]) -> Result<(), &'static str> {
    let cx = unsafe { &*cx };
    let waiting = unsafe { Waiting::of(Outgoing::Send, pane, channel, cx as *const _ as u64) }.ok_or("the chat can't be read")?;
    let mut file: Option<Copied> = None;
    if ask.from == From::Attached {
        let (_, ids) = unsafe { crate::drive_upload::tray(cx, channel) }.ok_or("the waiting files can't be read")?;
        file = unsafe { crate::drive_upload::staged(cx, channel, &ids) }.ok_or("the waiting files can't be read")?.into_iter().next();
        if file.is_none() { clyde(me, channel, "No Image specified!"); return Ok(()); }
    }
    let place = Place { waiting, window, app: cx[0] };
    std::thread::Builder::new().name("vinny-petpet".into()).spawn(move || {
        let id = file.as_ref().map(|f| f.id);
        match make(&ask, file, me, channel) {
            Ok(gif) => crate::send_wait::on_main(Box::new(move || unsafe { crate::send_wait::when_ready(place, 0, Box::new(move |ready| {
                if let Err(why) = ready.and_then(|()| hand_over(place, &gif, id)) {
                    crate::log(&format!("petpet: not added: {why}"));
                    clyde(me, channel, "The GIF couldn't be added to this chat's message box.");
                }
            })) })),
            Err(why) => clyde(me, channel, &why),
        }
    }).map(|_| ()).map_err(|_| "no thread")
}

/// The GIF goes in the box; the picture it was made of leaves it.
fn hand_over(place: Place, gif: &[u8], used: Option<u64>) -> Result<(), &'static str> {
    let mut added = None;
    // SAFETY: on the main queue, outside any update (`when_ready`).
    unsafe {
        crate::question::with_pane(place.app, &place.waiting, &mut |pane, cx| {
            added = crate::sticker_file::add_named(pane, "petpet.gif", gif, cx as *const _ as u64);
            if added == Some(true) && let Some(id) = used { crate::drive_upload::take_off(pane, id, cx); }
        })?;
        crate::question::redraw(place.window, place.app);
    }
    if added != Some(true) { return Err("Discord didn't take the file"); }
    crate::log(&format!("petpet: added a GIF of {} bytes", gif.len()));
    Ok(())
}

fn make(ask: &Ask, file: Option<Copied>, me: u64, channel: u64) -> Result<Vec<u8>, String> {
    let bytes = match (&ask.from, file) {
        (From::Attached, Some(Copied { data: Data::Bytes(b), .. })) => b,
        (From::Attached, Some(Copied { data: Data::Path(p), size, .. })) if size <= MOST_BYTES => Arc::new(std::fs::read(p).map_err(|_| "The file can't be read.")?),
        (From::Attached, _) => return Err("The file can't be read.".into()),
        (From::Url(url), _) => Arc::new(fetch(url).ok_or("The image couldn't be loaded.")?),
        (From::User { id, server }, _) => {
            let server = if *server { crate::server_info::server_of(me, channel) } else { None };
            // SAFETY: not on a thread that holds the cache's lock; the function was checked by `install`.
            let address = if ready() { crate::forget::with_client(me, channel, |client| unsafe { crate::who_reacted::picture(client as u64, server, *id) }).flatten() } else { None };
            let address = address.ok_or(NO_USER)?;
            let plain = address.split('?').next().unwrap_or_default();
            Arc::new(fetch(&format!("{plain}?size=2048")).ok_or(NO_USER)?)
        }
    };
    let avatar = Picture::of(&bytes).ok_or(if ask.from == From::Attached { "Upload is not an image" } else { "The image couldn't be loaded." })?;
    let hands = hands()?;
    let hands: Vec<Picture> = hands.iter().map(|b| Picture::of(b)).collect::<Option<_>>().ok_or("The hand's pictures couldn't be read.")?;
    plugin::gif(ask, |d| draw(d, &avatar, hands.get(d.hand)?))
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    let answer = ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build().get(url).call().ok()?;
    let mut bytes = Vec::new();
    answer.into_reader().take(MOST_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MOST_BYTES).then_some(bytes)
}

/// The ten hands, loaded once, as Vencord does.
fn hands() -> Result<Arc<Vec<Vec<u8>>>, String> {
    static HAD: Mutex<Option<Arc<Vec<Vec<u8>>>>> = Mutex::new(None);
    let mut had = HAD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = &*had { return Ok(h.clone()); }
    let all = std::thread::scope(|s| {
        let asked: Vec<_> = (0..FRAMES).map(|i| s.spawn(move || fetch(&format!("{HANDS}{i}.gif")))).collect();
        asked.into_iter().map(|t| t.join().ok().flatten()).collect::<Option<Vec<_>>>()
    }).ok_or("The hand's pictures couldn't be loaded.")?;
    Ok(had.insert(Arc::new(all)).clone())
}

// ------------------------------------------------------------------ drawing

type Ref = *const c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: Ref;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFDataCreate(alloc: Ref, bytes: *const u8, len: isize) -> Ref;
    fn CFNumberCreate(alloc: Ref, kind: isize, value: *const i32) -> Ref;
    fn CFDictionaryCreate(alloc: Ref, keys: *const Ref, values: *const Ref, count: isize, k: *const u8, v: *const u8) -> Ref;
    fn CFRelease(what: Ref);
}
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: Ref;
    static kCGImageSourceCreateThumbnailWithTransform: Ref;
    static kCGImageSourceThumbnailMaxPixelSize: Ref;
    fn CGImageSourceCreateWithData(data: Ref, options: Ref) -> Ref;
    fn CGImageSourceCreateThumbnailAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
}
#[repr(C)]
struct CGRect([f64; 4]);
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: Ref;
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    fn CGBitmapContextCreate(data: *mut u8, w: usize, h: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
    fn CGContextSetInterpolationQuality(cx: Ref, quality: i32);
    fn CGContextDrawImage(cx: Ref, at: CGRect, image: Ref);
}

/// A `CGImage`, or another object of Core Foundation's, released with it.
struct Picture(Ref);
impl Drop for Picture { fn drop(&mut self) { unsafe { CFRelease(self.0) } } }

impl Picture {
    fn held(made: Ref) -> Option<Picture> { (!made.is_null()).then(|| Picture(made)) }

    /// The first picture in a file, turned the way its camera held it, 4096 pixels wide or high at most.
    fn of(file: &[u8]) -> Option<Picture> {
        const INT: isize = 9;
        // SAFETY: Core Foundation's create rule: each object made here is released by its `Picture`.
        unsafe {
            let data = Picture::held(CFDataCreate(std::ptr::null(), file.as_ptr(), file.len() as isize))?;
            let source = Picture::held(CGImageSourceCreateWithData(data.0, std::ptr::null()))?;
            let most = Picture::held(CFNumberCreate(std::ptr::null(), INT, &4096))?;
            let keys = [kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize];
            let values = [kCFBooleanTrue, kCFBooleanTrue, most.0];
            let options = Picture::held(CFDictionaryCreate(std::ptr::null(), keys.as_ptr(), values.as_ptr(), 3, &raw const kCFTypeDictionaryKeyCallBacks, &raw const kCFTypeDictionaryValueCallBacks))?;
            Picture::held(CGImageSourceCreateThumbnailAtIndex(source.0, 0, options.0))
        }
    }
}

/// The first picture of `file` as a PNG that fits in `most` by `most` pixels (ExpressionManager's emoji).
pub(crate) fn small_png(file: &[u8], most: u32) -> Option<Vec<u8>> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" { fn CGImageGetWidth(image: Ref) -> usize; fn CGImageGetHeight(image: Ref) -> usize; }
    let picture = Picture::of(file)?;
    // SAFETY: a `CGImage` that `picture` holds.
    let (w, h) = unsafe { (CGImageGetWidth(picture.0) as f64, CGImageGetHeight(picture.0) as f64) };
    let by = (f64::from(most) / w.max(h)).min(1.0);
    let (width, height) = ((w * by).round().max(1.0), (h * by).round().max(1.0));
    let nowhere = [0.0; 4];
    let pixels = draw(&Drawing { width: width as _, height: height as _, avatar: [0.0, 0.0, width, height], hand: 0, hand_at: nowhere }, &picture, &picture)?;
    vinny::plugins::expression_manager::png(width as u32, height as u32, &pixels)
}

/// A drawing's pixels: RGBA, not premultiplied, the top row first.
fn draw(d: &Drawing, avatar: &Picture, hand: &Picture) -> Option<Vec<u8>> {
    const PREMULTIPLIED_LAST: u32 = 1;
    const MEDIUM: i32 = 4;
    let (w, h) = (d.width as usize, d.height as usize);
    let mut pixels = vec![0u8; w * h * 4];
    // SAFETY: the context draws in `pixels`, which outlives it.
    unsafe {
        let space = Picture::held(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
        let cx = Picture::held(CGBitmapContextCreate(pixels.as_mut_ptr(), w, h, 8, w * 4, space.0, PREMULTIPLIED_LAST))?;
        CGContextSetInterpolationQuality(cx.0, MEDIUM);
        // Its origin is at the bottom left.
        for (picture, [x, y, wide, high]) in [(avatar, d.avatar), (hand, d.hand_at)] {
            CGContextDrawImage(cx.0, CGRect([x, h as f64 - y - high, wide, high]), picture.0);
        }
    }
    for p in pixels.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        if a != 0 && a != 255 { for c in &mut p[..3] { *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8; } }
    }
    Some(pixels)
}

// ------------------------------------------------------------------ installing

static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn ready() -> bool { READY.load(std::sync::atomic::Ordering::Relaxed) }

/// Finds what gives a user's picture. Without it /petpet still takes files and addresses.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    crate::message_row::prepare(m, slide, &[crate::who_reacted::PICTURE])?;
    READY.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2×1 GIF: red, blue.
    fn picture() -> Picture {
        let mut gif = vinny::plugins::sticker_gif::GifEncoder::new();
        gif.write_global(&[0, 1], 2, 1, &[[255, 0, 0], [0, 0, 255]], 20.0, 255).unwrap();
        Picture::of(&gif.finish()).unwrap()
    }

    #[test]
    fn pictures_are_drawn_from_the_top_left() {
        let p = picture();
        let d = Drawing { width: 8, height: 4, avatar: [0.0, 0.0, 4.0, 2.0], hand: 0, hand_at: [4.0, 2.0, 4.0, 2.0] };
        let px = draw(&d, &p, &p).unwrap();
        let at = |x: usize, y: usize| { let i = (y * 8 + x) * 4; [px[i], px[i + 1], px[i + 2], px[i + 3]] };
        assert!(at(0, 0)[0] > 200 && at(3, 1)[2] > 200, "{:?} {:?}", at(0, 0), at(3, 1));
        assert!(at(4, 2)[0] > 200 && at(7, 3)[2] > 200);
        assert_eq!((at(6, 0)[3], at(1, 3)[3]), (0, 0));
        assert!(Picture::of(b"text").is_none());
    }

    #[test]
    fn a_large_picture_is_made_small() {
        let big = vinny::plugins::expression_manager::png(300, 150, &[200u8; 300 * 150 * 4]).unwrap();
        let small = small_png(&big, 128).unwrap();
        // The header's width and height.
        assert_eq!((&small[16..20], &small[20..24]), (&128u32.to_be_bytes()[..], &64u32.to_be_bytes()[..]));
        assert!(small_png(b"text", 128).is_none());
    }

    #[test]
    fn a_whole_gif_is_made() {
        let ask = Ask { from: From::Attached, delay: 20, resolution: 32 };
        let p = picture();
        let gif = plugin::gif(&ask, |d| draw(d, &p, &p)).unwrap();
        assert!(Picture::of(&gif).is_some());
    }

    #[test]
    #[ignore = "reads the owner's frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let range = crate::who_reacted::PICTURE;
        assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2));
    }
}
