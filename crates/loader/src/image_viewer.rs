//! Opens Discord's own media viewer on a picture's address, as Vencord's `openImageModal` does.
//! Stable 2.0.102170; `vault/Research/Menu Plugins - Icons.md`.
//!
//! [`OPEN`] is what Discord calls for a profile's media: `(&mut Vec<Item>, index, source, its
//! length, window, app) -> bool`, no argument on the stack. It takes the Vec over. An item has one
//! address, which Discord copies into six fields of the picture it shows: the picture, zoomed in,
//! its thumbnail, then what is shared, copied or opened in the browser, and saved. Vencord gives
//! the last three a larger picture, so while [`open`] runs, a hook on the function that makes those
//! fields ([`MODELS`]) puts the other address there. Discord's own openings are left alone.
//!
//! A profile's media has no buttons but zoom and close, and no menu: [`SHOW`] says so in the
//! viewer's options, and a picture isn't marked as one that can be saved. For Vinny's openings
//! both are as for an attachment.
//!
//! D15: addresses hold ids; none is logged.

use std::cell::RefCell;
use std::panic::catch_unwind;
use std::sync::OnceLock;

type Range = (u64, u64, u64);

const OPEN: Range = (0x922a378, 0x922a42c, 0xf2d58c2a9f00ccfd);
/// `(&mut Vec<Model>, items)`: a [`MODEL`] for each item.
const MODELS: Range = (0xd1c1d40, 0xd1c2270, 0x4272a53ea5409718);
/// `(items, count, clicked, look) -> options` (x8), which calls [`MODELS`].
const SHOW: Range = (0xd358e74, 0xd358f8c, 0xb48ea3b6deb73831);
/// `(size, align) -> memory` and `(memory, size, align)`, Discord's.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const FREE: Range = (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3);
/// Not called: the way from [`OPEN`] to [`MODELS`], which all runs before `OPEN` returns, and what
/// tells a picture by its type.
const RELIED: [Range; 9] = [
    (0x49d9d18, 0x49d9dd4, 0xb3db75c9ff5db15e),
    (0x49da968, 0x49dae04, 0x11b3f4d3d933c553),
    (0x922b744, 0x922c20c, 0x2ce33c6f64a32320),
    (0xd269e54, 0xd269ef8, 0x73d08e9b78182e9f),
    (0xd378ea4, 0xd378f6c, 0xe97d6250f1c450fc),
    PILLS,
    MENU,
    CHOICE,
    LINKS,
];

/// The viewer's buttons, and its right-click menu's picture: both read the options at 0x210 in the
/// viewer; `(picture, no buttons, ..)`: none without buttons.
const PILLS: Range = (0x4a2fdbc, 0x4a328f8, 0xbd76ba0565152924);
const MENU: Range = (0x4a32ad8, 0x4a32bbc, 0x8f73c1e470e50c19);
const CHOICE: Range = (0xd35cdb4, 0xd35cddc, 0xd0a4f47b5b794e42);

/// Makes the items of that menu; those of the link copy the address they are given.
const LINKS: Range = (0x49a5e60, 0x49a6408, 0x39cbe8427c20bbb9);

/// In the options: whether there are no buttons.
const NO_BUTTONS: u64 = 0x21;
/// In a model: whether it can be saved.
const SAVED: u64 = 0x2ed;
/// In a model: what is shared; what "Copy Media Link" and "Open in Browser" use; what is saved.
const MODEL: u64 = 0x2f8;
const ORIGINALS: [u64; 3] = [0x88, COPIED, 0xb8];
const COPIED: u64 = 0xa0;
/// Where the viewer was opened from, for Discord's log. It keeps the pointer.
const SOURCE: &str = "GameProfileMedia";

/// A `String` in Discord's memory.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Text { cap: u64, ptr: u64, len: u64 }
const NO_TEXT: Text = Text { cap: u64::MAX, ptr: 0, len: 0 };

#[repr(C)]
struct Item {
    /// No id.
    id: [u64; 2],
    url: Text,
    file: Text,
    kind: Text,
    description: Text,
    /// Each after whether it is known; Discord uses them only together.
    width: [u32; 2],
    height: [u32; 2],
}

type Alloc = unsafe extern "C-unwind" fn(usize, usize) -> *mut u8;
type Free = unsafe extern "C-unwind" fn(*mut u8, usize, usize);
type Open = unsafe extern "C-unwind" fn(*mut [u64; 3], u64, *const u8, usize, u64, u64) -> bool;
#[derive(Clone, Copy)]
struct Discord { open: Open, alloc: Alloc, free: Free }
static DISCORD: OnceLock<Discord> = OnceLock::new();

thread_local! {
    /// While [`open`] runs: the address of the larger picture, the Vec of models being filled, and
    /// where the options go.
    static ORIGINAL: RefCell<Option<(String, u64, u64)>> = const { RefCell::new(None) };
    /// The larger picture's address of the last opening, by which [`link`] knows it.
    static LAST: RefCell<String> = const { RefCell::new(String::new()) };
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [OPEN, MODELS, SHOW, ALLOC, FREE].into_iter().chain(RELIED) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    for r in [MODELS, SHOW] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    std::mem::forget(unsafe { vinny_hook::inline::around(at(MODELS), 0, before, after)? });
    std::mem::forget(unsafe { vinny_hook::inline::around(at(SHOW), 0, before_show, after_show)? });
    let _ = DISCORD.set(unsafe { Discord { open: std::mem::transmute::<usize, Open>(at(OPEN)), alloc: std::mem::transmute::<usize, Alloc>(at(ALLOC)), free: std::mem::transmute::<usize, Free>(at(FREE)) } });
    Ok(())
}

/// Whether [`open`] can open anything in this Discord.
pub(crate) fn ready() -> bool { DISCORD.get().is_some() }

/// `size` bytes in Discord's memory, for what Discord frees; null without [`ready`].
pub(crate) unsafe fn alloc(size: usize, align: usize) -> *mut u8 { DISCORD.get().map_or(std::ptr::null_mut(), |d| unsafe { (d.alloc)(size, align) }) }

extern "C" fn before(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| ORIGINAL.with(|o| if let Some(o) = o.borrow_mut().as_mut() { o.1 = unsafe { (*regs)[0] } }));
}

extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let _ = catch_unwind(|| {
        let Some((url, models, _)) = ORIGINAL.with(|o| o.borrow().clone()) else { return };
        let Some(d) = DISCORD.get().filter(|_| models != 0) else { return };
        unsafe { originals(d, &*(models as *const [u64; 3]), &url) };
    });
}

extern "C" fn before_show(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| ORIGINAL.with(|o| if let Some(o) = o.borrow_mut().as_mut() { o.2 = unsafe { (*regs)[8] } }));
}

extern "C" fn after_show(_: u64, _: *const [u64; 9]) {
    let _ = catch_unwind(|| ORIGINAL.with(|o| if let Some((_, _, options @ 1..)) = *o.borrow() { unsafe { ((options + NO_BUTTONS) as *mut u8).write(0) } }));
}

/// Puts `url` in the last model's [`ORIGINALS`], and lets it be saved.
unsafe fn originals(d: &Discord, models: &[u64; 3], url: &str) { unsafe {
    let Some(last) = models[2].checked_sub(1) else { return };
    ((models[1] + last * MODEL + SAVED) as *mut u8).write(1);
    for at in ORIGINALS {
        let field = (models[1] + last * MODEL + at) as *mut Text;
        let Some(new) = text(d, url) else { return };
        let old = field.replace(new);
        if old.cap != 0 && old.cap != u64::MAX { (d.free)(old.ptr as *mut u8, old.cap as usize, 1); }
    }
}}

/// The viewer's menu copies and opens the address at `shown`, the picture on screen. For a picture
/// Vinny opened, `media`, that becomes the larger one's.
///
/// # Safety
/// `shown` is a `String` of Discord's that nothing else holds.
pub(crate) unsafe fn link(media: u64, shown: u64) { unsafe {
    let Some(d) = DISCORD.get() else { return };
    larger(d, media, shown)
}}

unsafe fn larger(d: &Discord, media: u64, shown: u64) { unsafe {
    let Some(url) = crate::view_icons::string(media + COPIED).filter(|url| LAST.with(|l| *l.borrow() == *url)) else { return };
    let Some(new) = text(d, &url) else { return };
    let old = (shown as *mut Text).replace(new);
    if old.cap != 0 && old.cap != u64::MAX { (d.free)(old.ptr as *mut u8, old.cap as usize, 1); }
}}

/// Moved to Discord's memory; `text` is never empty.
unsafe fn text(d: &Discord, text: &str) -> Option<Text> { unsafe {
    let to = (d.alloc)(text.len(), 1);
    if to.is_null() { return None; }
    to.copy_from_nonoverlapping(text.as_ptr(), text.len());
    Some(Text { cap: text.len() as u64, ptr: to as u64, len: text.len() as u64 })
}}

/// A picture's file name and type, from its address.
fn file(url: &str) -> (&str, &'static str) {
    let name = if url.starts_with("data:image/jpeg") { "image.jpg" } else if url.starts_with("data:") { "icon.png" } else { url.split('?').next().and_then(|u| u.rsplit('/').next()).filter(|n| !n.is_empty()).unwrap_or("image.png") };
    (name, match name.rsplit('.').next() { Some("webp") => "image/webp", Some("jpg" | "jpeg") => "image/jpeg", Some("gif") => "image/gif", _ => "image/png" })
}

/// Opens Discord's viewer on the picture at `url`, `width` by `height` points; `original` is what
/// its buttons copy, open and save. Without a height it takes the room there is. False if
/// nothing opened.
///
/// # Safety
/// On Discord's UI thread, outside any draw, with gpui's window and app.
pub(crate) unsafe fn open(window: u64, app: u64, url: &str, original: &str, width: u32, height: Option<u32>) -> bool { unsafe {
    let Some(d) = DISCORD.get() else { return false };
    if url.is_empty() || original.is_empty() { return false; }
    let (name, kind) = file(url);
    let (Some(url), Some(name), Some(kind)) = (text(d, url), text(d, name), text(d, kind)) else { return false };
    let item = Item { id: [0; 2], url, file: name, kind, description: NO_TEXT, width: [1, width], height: height.map_or([0, 0], |h| [1, h]) };
    let at = (d.alloc)(size_of::<Item>(), align_of::<Item>()) as *mut Item;
    if at.is_null() { return false; }
    at.write(item);
    LAST.set(original.to_string());
    ORIGINAL.with(|o| *o.borrow_mut() = Some((original.to_string(), 0, 0)));
    // Put back on a panic of Discord's own too, which passes through here.
    struct Done;
    impl Drop for Done { fn drop(&mut self) { ORIGINAL.with(|o| *o.borrow_mut() = None); } }
    let _done = Done;
    (d.open)(&mut [1, at as u64, 1], 0, SOURCE.as_ptr(), SOURCE.len(), window, app)
}}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C-unwind" fn alloc(size: usize, align: usize) -> *mut u8 { unsafe { std::alloc::alloc(std::alloc::Layout::from_size_align(size, align).unwrap()) } }
    unsafe extern "C-unwind" fn free(at: *mut u8, size: usize, align: usize) { unsafe { std::alloc::dealloc(at, std::alloc::Layout::from_size_align(size, align).unwrap()) } }
    unsafe extern "C-unwind" fn never(_: *mut [u64; 3], _: u64, _: *const u8, _: usize, _: u64, _: u64) -> bool { false }

    #[test]
    fn an_item_is_laid_out_as_discords() {
        use std::mem::offset_of;
        assert_eq!((size_of::<Item>(), align_of::<Item>()), (0x80, 8));
        assert_eq!((offset_of!(Item, url), offset_of!(Item, file), offset_of!(Item, kind), offset_of!(Item, description), offset_of!(Item, width), offset_of!(Item, height)), (0x10, 0x28, 0x40, 0x58, 0x70, 0x78));
    }

    #[test]
    fn names_and_types_from_the_address() {
        assert_eq!(file("https://cdn.discordapp.com/icons/1/abc.webp?size=1024&animated=true"), ("abc.webp", "image/webp"));
        assert_eq!(file("https://cdn.discordapp.com/icons/1/abc.jpg?size=1024"), ("abc.jpg", "image/jpeg"));
        assert_eq!(file("data:image/png;base64,iVBO/w"), ("icon.png", "image/png"));
        assert_eq!(file("data:image/jpeg;base64,/9j/"), ("image.jpg", "image/jpeg"));
    }

    #[test]
    fn only_the_last_models_three_fields_change() {
        let d = Discord { open: never, alloc, free };
        let mut models = vec![0u64; 2 * MODEL as usize / 8];
        unsafe {
            for m in 0..2 { for f in [0x40u64, 0x58, 0x70, 0x88, 0xa0, 0xb8] { (models.as_mut_ptr().byte_add((m * MODEL + f) as usize) as *mut Text).write(text(&d, "small").unwrap()); } }
            originals(&d, &[2, models.as_ptr() as u64, 2], "the large one");
            assert_eq!([0, 1].map(|m| (models.as_ptr() as *const u8).add((m * MODEL + SAVED) as usize).read()), [0, 1]);
            for m in 0..2 { for f in [0x40u64, 0x58, 0x70, 0x88, 0xa0, 0xb8] {
                let t = (models.as_ptr().byte_add((m * MODEL + f) as usize) as *const Text).read();
                let s = std::slice::from_raw_parts(t.ptr as *const u8, t.len as usize);
                assert_eq!(s, if m == 1 && ORIGINALS.contains(&f) { &b"the large one"[..] } else { b"small" });
                free(t.ptr as *mut u8, t.cap as usize, 1);
            } }
            originals(&d, &[0, 8, 0], "x");
        }
        assert!(!ready() && !unsafe { open(0, 0, "a", "b", 1, None) }, "not without Discord's functions");
    }

    #[test]
    fn only_vinnys_openings_give_the_larger_link() {
        let d = Discord { open: never, alloc, free };
        let mut media = vec![0u64; MODEL as usize / 8];
        LAST.set("the large one".into());
        for (copied, link) in [("the large one", "the large one"), ("another", "small")] { unsafe {
            let its = (media.as_mut_ptr().byte_add(COPIED as usize)) as *mut Text;
            its.write(text(&d, copied).unwrap());
            let mut shown = text(&d, "small").unwrap();
            larger(&d, media.as_ptr() as u64, &raw mut shown as u64);
            assert_eq!(std::slice::from_raw_parts(shown.ptr as *const u8, shown.len as usize), link.as_bytes());
            for t in [its.read(), shown] { free(t.ptr as *mut u8, t.cap as usize, 1); }
        } }
    }

    #[test]
    fn only_vinnys_openings_get_buttons() {
        let mut options = [1u8; 0x28];
        let mut regs = [0u64; 9];
        regs[8] = options.as_mut_ptr() as u64;
        before_show(0, &regs);
        after_show(0, &regs);
        assert_eq!(options, [1; 0x28]);
        ORIGINAL.with(|o| *o.borrow_mut() = Some(("x".into(), 0, 0)));
        before_show(0, &regs);
        after_show(0, &regs);
        ORIGINAL.take();
        assert_eq!((options[0x20], options[0x21], options[0x22]), (1, 0, 1));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards, and what the code there shows.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in [OPEN, MODELS, SHOW, ALLOC, FREE].into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for r in [MODELS, SHOW] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
        let words = |r: Range| -> Vec<u32> { data[r.0 as usize..r.1 as usize].chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect() };
        let calls = |r: Range, to: u64| words(r).iter().zip(0i64..).any(|(w, i)| w >> 26 & 0x1f == 0b00101 && r.0 as i64 + i * 4 + (((w << 6) as i32) >> 6) as i64 * 4 == to as i64);
        // The way down, each step a plain call.
        assert!(calls(RELIED[0], RELIED[1].0) && calls(RELIED[1], RELIED[2].0) && calls(RELIED[2], SHOW.0) && calls(RELIED[3], MODELS.0));
        let models = words(MODELS);
        assert!(models.contains(&(0x5280_0009 | (MODEL as u32) << 5)), "mov w9, a model's size");
        // No buttons: `mov w8, #1`, `sturh w8, [x19, #0x21]`; read as `ldrb w8, [x23, #0x231]` for
        // the buttons and `ldrb w22, [x20, #0x231]` for the menu. Not to be saved, with three bytes
        // more: `str wzr, [x19, #0x2ec]`.
        assert!(words(SHOW).windows(2).any(|w| w == [0x5280_0028, 0x7802_1268]));
        assert!(words(PILLS).contains(&0x3948_c6e8) && words(MENU).contains(&0x3948_c696) && models.contains(&0xb902_ee7f));
        // The link's items: `ldp x25, x21, [x21, #0x20]`, then x21, the address, is copied.
        assert!(words(LINKS).contains(&0xa942_56b9) && words(LINKS).windows(2).any(|w| w[0] == 0xaa15_03e0 && w[1] >> 26 == 0b100101));
        // stur/str q0, [x19, field]
        assert!(models.contains(&0x3c88_8260) && models.contains(&0x3d80_2a60) && models.contains(&0x3c8b_8260));
    }
}
