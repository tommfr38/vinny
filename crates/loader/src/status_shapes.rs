//! Every status as a plain disc in its colour (Vencord's ColorSighted).
//!
//! Research and hook recipe: `vault/Research/Easy Ports - Look.md`.
//!
//! Discord picks a status's colour and its shape separately, and the shape in
//! three places (stable 2.0.102170) [V]:
//! - `+0xa1199e4(status, on a phone, size)` draws it: disc, moon, bar, ring, the
//!   streaming triangle, or a phone for somebody online on one;
//! - `+0xa0cae5c(out, size, status, on a phone, typing)` gives the numbers for
//!   the change from one shape to another;
//! - lists, menus and the newer avatars paint `mana/status-….svg`, which all
//!   goes through gpui's `Window::paint_svg`.
//!
//! While the plugin is on, the first two are asked for "online" and the third
//! paints the online picture. The phone stays for whoever is online on one, and
//! nobody else gets one, as in Vencord. The colour is never touched.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering, fence};

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);

const SHAPE: Range = (0xa1199e4, 0xa119c48, 0x21c69bc83fb7b3f1);
const MORPH: Range = (0xa0cae5c, 0xa0cb324, 0x03d0a1a6e0300e9e);
const PAINT_SVG: Range = (0xaa07998, 0xaa07e18, 0xab99ed910c18ceee);
/// Called: frees a `SharedString`'s text when nobody else has it.
const FREE_TEXT: Range = (0x4995a90, 0x4995ac0, 0xae0d7c14bea5834d);
/// Relied on: who calls the first two (the shape by kind, and the status that
/// changes), and with what.
const BY_KIND: Range = (0xa118fec, 0xa119168, 0xd8b7f1c264afba3f);
const GUARDS: [Range; 5] = [SHAPE, MORPH, PAINT_SVG, FREE_TEXT, BY_KIND];

static ON: AtomicBool = AtomicBool::new(false);
static SHAPE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static MORPH_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static PAINT_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static FREE: AtomicU64 = AtomicU64::new(0);
/// Discord's App, from the last picture painted.
static APP: AtomicU64 = AtomicU64::new(0);

const ONLINE: &str = "mana/status-online.svg";
const OTHERS: [&str; 4] = ["mana/status-idle.svg", "mana/status-dnd.svg", "mana/status-offline.svg", "mana/status-streaming.svg"];

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}

/// Two registers.
#[repr(C)]
#[derive(Debug, PartialEq)]
struct Asked { status: u64, phone: u64 }

/// The status and phone flag Discord's functions are asked with: 0 is online,
/// 1 to 4 idle, do not disturb, offline and streaming. Only somebody online has
/// a phone; without its status changed Discord wouldn't have drawn one.
extern "C" fn asked(status: u64, phone: u64) -> Asked {
    // PlatformIndicators: whoever is on a phone has one (`mobile_status.rs`).
    if phone & 1 != 0 && matches!(status as u8, 1 | 2 | 4) && crate::mobile_status::on() { return Asked { status: 0, phone }; }
    if ON.load(Ordering::Relaxed) && matches!(status as u8, 1..=4) { Asked { status: 0, phone: 0 } } else { Asked { status, phone } }
}

/// In place of [`SHAPE`] (status, phone, size in s0, result through x8). By
/// hand, so whatever else Discord has in registers stays.
#[unsafe(naked)]
unsafe extern "C-unwind" fn shape() {
    std::arch::naked_asm!(
        "stp x29, x30, [sp, #-0x20]!",
        "mov x29, sp",
        "str x8, [sp, #0x10]",
        "str d0, [sp, #0x18]",
        "bl {asked}",
        "ldr x8, [sp, #0x10]",
        "ldr d0, [sp, #0x18]",
        "ldp x29, x30, [sp], #0x20",
        "adrp x16, {original}@PAGE",
        "ldr x16, [x16, {original}@PAGEOFF]",
        "br x16",
        asked = sym asked,
        original = sym SHAPE_ORIGINAL,
    )
}

/// In place of [`MORPH`] (result, size, status, phone, typing).
unsafe extern "C-unwind" fn morph(out: u64, size: u64, status: u64, phone: u64, typing: u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(MORPH_ORIGINAL.load(Ordering::Relaxed) as usize) };
    let now = asked(status, phone);
    unsafe { original(out, size, now.status, now.phone, typing) }
}

/// gpui's `SharedString`: the first byte is the length of a text kept inside (up
/// to 0x17), 0x18 for one that is never freed (address, length), 0x19 for a
/// counted one (address of the count with the text 0x10 after it, length).
type Text = [u64; 3];
const FIXED: u8 = 0x18;
const COUNTED: u8 = 0x19;

/// Whether `text` is the picture of a status other than online.
///
/// # Safety
/// `text` must be a live `SharedString`.
unsafe fn another_status(text: *const Text) -> bool {
    let words = unsafe { &*text };
    let (at, len) = match words[0] as u8 {
        FIXED => (words[1], words[2]),
        COUNTED => (words[1] + 0x10, words[2]),
        len if len < FIXED => (text as u64 + 1, len as u64),
        _ => return false,
    };
    // Nearly every other picture ends here: this runs for each one painted.
    if !(19..=25).contains(&len) { return false; }
    let text = unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) };
    OTHERS.iter().any(|o| o.as_bytes() == text)
}

/// Before a picture is painted. Discord's function takes the name over and
/// frees it, so the one it no longer gets is freed here.
extern "C" fn painting(name: *mut Text, data: u64, app: u64) {
    APP.store(app, Ordering::Relaxed);
    if !ON.load(Ordering::Relaxed) || data != 0 || name.is_null() || !unsafe { another_status(name) } { return; }
    unsafe {
        let old = name.read();
        name.write(std::mem::transmute::<crate::settings_page::Name, Text>(crate::settings_page::static_string(ONLINE)));
        if old[0] as u8 == COUNTED && (*(old[1] as *const AtomicU64)).fetch_sub(1, Ordering::Release) == 1 {
            fence(Ordering::Acquire);
            let free: unsafe extern "C-unwind" fn(*const u64) = std::mem::transmute(FREE.load(Ordering::Relaxed) as usize);
            free(&old[1]);
        }
    }
}

/// In place of [`PAINT_SVG`] (window, bounds, name, data, its length, transform
/// and more, the App on the stack). By hand, for the stack.
#[unsafe(naked)]
unsafe extern "C-unwind" fn paint_svg() {
    std::arch::naked_asm!(
        "stp x29, x30, [sp, #-0x60]!",
        "mov x29, sp",
        "stp x0, x1, [sp, #0x10]",
        "stp x2, x3, [sp, #0x20]",
        "stp x4, x5, [sp, #0x30]",
        "stp x6, x7, [sp, #0x40]",
        "str x8, [sp, #0x50]",
        "mov x0, x2",
        "mov x1, x3",
        "ldr x2, [sp, #0x60]",
        "bl {painting}",
        "ldp x0, x1, [sp, #0x10]",
        "ldp x2, x3, [sp, #0x20]",
        "ldp x4, x5, [sp, #0x30]",
        "ldp x6, x7, [sp, #0x40]",
        "ldr x8, [sp, #0x50]",
        "ldp x29, x30, [sp], #0x60",
        "adrp x16, {original}@PAGE",
        "ldr x16, [x16, {original}@PAGEOFF]",
        "br x16",
        painting = sym painting,
        original = sym PAINT_ORIGINAL,
    )
}

/// Whether the shapes are hooked.
pub fn hooked() -> bool { SHAPE_ORIGINAL.load(Ordering::Relaxed) != 0 && MORPH_ORIGINAL.load(Ordering::Relaxed) != 0 }

/// Hooks the three places, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    let hooks = [(SHAPE, shape as *const () as usize, &SHAPE_ORIGINAL), (MORPH, morph as *const () as usize, &MORPH_ORIGINAL), (PAINT_SVG, paint_svg as *const () as usize, &PAINT_ORIGINAL)];
    for (range, ..) in &hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    FREE.store(m.text_base + slide + FREE_TEXT.0, Ordering::Relaxed);
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The switch and the originals are shared by the tests.
    static ONE: Mutex<()> = Mutex::new(());
    static FREED: AtomicU64 = AtomicU64::new(0);

    fn inside(text: &str) -> Text {
        let mut b = [0u8; 24];
        b[0] = text.len() as u8;
        b[1..1 + text.len()].copy_from_slice(text.as_bytes());
        unsafe { std::mem::transmute(b) }
    }

    fn read(t: &Text) -> String {
        assert_eq!(t[0] as u8, FIXED);
        String::from_utf8(unsafe { std::slice::from_raw_parts(t[1] as *const u8, t[2] as usize) }.to_vec()).unwrap()
    }

    #[test]
    fn every_status_is_drawn_as_online_and_only_online_has_a_phone() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        set(false);
        for s in 0..5 { assert_eq!(asked(s, 1), Asked { status: s, phone: 1 }, "off: as asked"); }
        set(true);
        for s in 1..5 { assert_eq!(asked(s, 1), Asked { status: 0, phone: 0 }); }
        assert_eq!(asked(0, 1), Asked { status: 0, phone: 1 });
        assert_eq!(asked(0, 0), Asked { status: 0, phone: 0 });
        assert_eq!(asked(0xff, 0), Asked { status: 0xff, phone: 0 }, "no status stays none");
        set(false);
    }

    #[test]
    fn the_shape_hook_keeps_the_size_and_where_the_result_goes() {
        #[repr(C)]
        struct Out([u64; 4]);
        extern "C" fn original(status: u64, phone: u64, size: f32) -> Out { Out([status, phone, size.to_bits() as u64, 7]) }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        SHAPE_ORIGINAL.store(original as *const () as u64, Ordering::Relaxed);
        let hooked: extern "C" fn(u64, u64, f32) -> Out = unsafe { std::mem::transmute(shape as *const ()) };
        set(true);
        assert_eq!(hooked(2, 1, 12.5).0, [0, 0, 12.5f32.to_bits() as u64, 7]);
        set(false);
        assert_eq!(hooked(2, 1, 12.5).0, [2, 1, 12.5f32.to_bits() as u64, 7]);
    }

    #[test]
    fn a_status_picture_becomes_the_online_one_and_the_rest_passes_through() {
        extern "C" fn original(a: u64, b: u64, name: *const Text, d: u64, e: u64, f: u64, g: u64, h: u64, app: u64) -> u64 {
            assert_eq!((a, b, d, e, f, g, h, app), (1, 2, 0, 5, 6, 7, 8, 9));
            name as u64
        }
        extern "C" fn free(field: *const u64) { FREED.store(unsafe { *field }, Ordering::Relaxed); }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        PAINT_ORIGINAL.store(original as *const () as u64, Ordering::Relaxed);
        FREE.store(free as *const () as u64, Ordering::Relaxed);
        let hooked: extern "C" fn(u64, u64, *mut Text, u64, u64, u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(paint_svg as *const ()) };
        let paint = |t: &mut Text| assert_eq!(hooked(1, 2, t, 0, 5, 6, 7, 8, 9), t as *mut Text as u64);

        for name in &OTHERS[..3] {
            let mut text = inside(name);
            set(false);
            paint(&mut text);
            assert_eq!(text, inside(name), "off: untouched");
            set(true);
            paint(&mut text);
            assert_eq!(read(&text), ONLINE);
        }
        for name in [ONLINE, "mana/status-mobile.svg", "mana/check-mark.svg", ""] {
            let mut text = inside(name);
            paint(&mut text);
            assert_eq!(text, inside(name), "{name}");
        }
        // A counted name: this use of it ends, and the last one frees it.
        let mut arc = vec![2u64, 0];
        arc.extend(OTHERS[3].as_bytes().chunks(8).map(|c| { let mut w = [0; 8]; w[..c.len()].copy_from_slice(c); u64::from_le_bytes(w) }));
        for (left, freed) in [(1, 0), (0, arc.as_ptr() as u64)] {
            let mut text = [COUNTED as u64, arc.as_ptr() as u64, OTHERS[3].len() as u64];
            paint(&mut text);
            assert_eq!(read(&text), ONLINE);
            assert_eq!(unsafe { arc.as_ptr().read_volatile() }, left);
            assert_eq!(FREED.load(Ordering::Relaxed), freed);
        }
        set(false);
        assert_eq!(APP.load(Ordering::Relaxed), 9);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [SHAPE, MORPH, PAINT_SVG] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
