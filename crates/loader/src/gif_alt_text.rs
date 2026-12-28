//! BetterGifAltText (port of Vencord's): a GIF's alt text says what its address calls it.
//! `vault/Research/BetterGifAltText.md`.
//!
//! Stable 2.0.102170 [V]: two functions make a chat picture's tile, one for still pictures
//! ([`STILL`]) and one for moving ones ([`MOVING`]). A GIF without a description of its own gets the
//! label "GIF", which Discord shows only when the picture didn't load; its alt text, what a screen
//! reader gets, stays empty. Just before the tile's state is put away ([`KEEP_STILL`],
//! [`KEEP_MOVING`]) Vinny changes the label, and fills the alt text with it as on the web client.
//! The ALT button is decided earlier, so GIFs don't get one.
//!
//! What a screen reader gets for the whole tile, still or moving, is the name of the button over it,
//! "GIF" too: [`BUTTON`] is given it, and Vinny gives it another [L].
//!
//! D15: no address or text is logged.

use std::cell::Cell;
use std::collections::HashMap;
use std::panic::catch_unwind;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

/// `(.., &picture as x2, ..)`; the only caller of [`KEEP_STILL`]. Watched for the picture.
const STILL: Range = (0x6782a20, 0x6783760, 0x9d6d8f73161c6fca);
/// The only caller of [`KEEP_MOVING`], whose state starts with a copy of the picture.
const MOVING: Range = (0x677e368, 0x6782a20, 0x49b4e3558267a228);
/// `(&mut state) -> the state's place`: moves it there. Replaced.
const KEEP_STILL: Range = (0x670b064, 0x670b0f8, 0x47aff7d2fdd21686);
const KEEP_MOVING: Range = (0x670afd0, 0x670b064, 0x38b5a2c5686263d9);
/// `(&[words; 16], app) -> three words`: makes the button over a tile, still or moving, from places
/// of things: [`BUTTON_NAME`] its name, [`BUTTON_PICTURE`] the picture. Replaced.
const BUTTON: Range = (0x66da140, 0x66da488, 0xdcbeaed7ac0e36f7);
const BUTTON_NAME: usize = 1;
const BUTTON_PICTURE: usize = 2;
/// `(&picture) -> bool`: whether a picture is a GIF, as Discord asks before it says "GIF".
const IS_GIF: Range = (0xd24a8dc, 0xd24a90c, 0x84beebc66a07b713);
/// Relied on: that the button's name is what a screen reader gets; its GIF record, made with the picture; how a tile's
/// picture is drawn (still, moving) with the label and the alt text, and by what.
const RELIED: [Range; 7] = [
    IS_GIF,
    (0x6697d34, 0x6697fe4, 0x1beba5bcd29ec3e7),
    (0xd23d324, 0xd23d688, 0x165c9088807afc84),
    (0xd202d94, 0xd203644, 0x45d117a9dec70426),
    (0x66da8cc, 0x66db2c8, 0xd1fdef05de3eb5dd),
    (0x66d8f68, 0x66da07c, 0xa8edac99ed996425),
    (0xa10483c, 0xa108364, 0xea8d2803a823a9dc),
];

/// In a picture: the address the GIF was posted with, first in its GIF record.
const ADDRESS: usize = 0x1e8;
/// In a tile's state: the alt text, and the label if it has one.
const STILL_TEXTS: [usize; 2] = [0xf0, 0x108];
const MOVING_TEXTS: [usize; 2] = [0x368, 0x380];

/// Discord's shared string: a tag, then (for [`FIXED`]) the text's place and length.
const FIXED: u8 = 0x18;
const NONE: u8 = 0xff;
const LONGEST: u64 = 8192;
/// shortcut: a text Discord got is never freed, since a tile may still hold it. 4096 GIFs, then
/// new ones keep "GIF" until Discord restarts; count them out if anyone ever sees that many.
const MOST: usize = 4096;

static ON: AtomicBool = AtomicBool::new(false);
static KEEP_WAS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static BUTTON_WAS: AtomicU64 = AtomicU64::new(0);
static IS_GIF_AT: AtomicU64 = AtomicU64::new(0);
static TEXTS: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
thread_local! {
    /// The picture of the still tile being made.
    static PICTURE: Cell<usize> = const { Cell::new(0) };
}

pub fn set(on: bool) { if ON.swap(on, Ordering::Relaxed) != on { crate::platform_status::redraw(); } }

fn text(address: &str) -> Option<&'static str> {
    let mut texts = TEXTS.lock().unwrap_or_else(|e| e.into_inner());
    let texts = texts.get_or_insert_default();
    if let Some(text) = texts.get(address) { return Some(text); }
    if texts.len() >= MOST { return None; }
    let text: &'static str = vinny::plugins::better_gif_alt_text::alt(address).leak();
    texts.insert(address.to_string(), text);
    Some(text)
}

/// The name for a GIF, from its address; `None`: no address known, or too many GIFs.
///
/// # Safety
/// `picture` is a picture of Discord's, alive and this thread's.
unsafe fn named(picture: *const u8) -> Option<&'static str> { unsafe {
    let [cap, at, len] = picture.add(ADDRESS).cast::<[u64; 3]>().read_unaligned();
    if cap == u64::MAX || at == 0 || len == 0 || len > LONGEST { return None; }
    std::str::from_utf8(std::slice::from_raw_parts(at as *const u8, len as usize)).ok().and_then(text)
} }

/// # Safety
/// `state` is a tile's state with `texts` in it, `picture` a picture of Discord's, both alive and
/// this thread's.
unsafe fn name(state: *mut u8, picture: *const u8, [alt, label]: [usize; 2]) { unsafe {
    if state.add(label).read() == NONE { return; }
    let Some(text) = named(picture) else { return };
    let put = |field: usize| {
        // Discord's own "GIF" is a fixed or a short text, or one it shares and keeps: nothing to free.
        state.add(field).write(FIXED);
        state.add(field + 8).cast::<[u64; 2]>().write_unaligned([text.as_ptr() as u64, text.len() as u64]);
    };
    put(label);
    // Empty: a short text of no length, or a fixed one.
    let (tag, fixed) = (state.add(alt).read(), state.add(alt + 0x10).cast::<u64>().read_unaligned());
    if tag == 0 || tag == FIXED && fixed == 0 { put(alt); }
} }

extern "C" fn still(_: u64, regs: *const [u64; 9]) { let _ = catch_unwind(|| PICTURE.set(unsafe { (*regs)[2] } as usize)); }

unsafe extern "C-unwind" fn keep<const I: usize>(state: *mut u8) -> u64 {
    if ON.load(Ordering::Relaxed) {
        let _ = catch_unwind(|| unsafe {
            if I == 1 { return name(state, state, MOVING_TEXTS); }
            let picture = PICTURE.take();
            if picture != 0 { name(state, picture as *const u8, STILL_TEXTS) }
        });
    }
    // SAFETY: Discord's own function with its own argument.
    unsafe { std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut u8) -> u64>(KEEP_WAS[I].load(Ordering::Acquire) as usize)(state) }
}

type Given = [u64; 16];
/// Too large for registers, so the caller says where (x8).
#[repr(C)]
struct Button([u64; 3]);
type MakeButton = unsafe extern "C-unwind" fn(&Given, u64) -> Button;

/// Discord's string for `text`, laid out as it reads one; it copies it and never frees a fixed one.
fn fixed(text: &'static str) -> [u64; 3] { [FIXED as u64, text.as_ptr() as u64, text.len() as u64] }

unsafe extern "C-unwind" fn button(given: &Given, app: u64) -> Button {
    let text = ON.load(Ordering::Relaxed).then(|| catch_unwind(|| unsafe {
        let picture = given[BUTTON_PICTURE] as *const u8;
        let is_gif: unsafe extern "C-unwind" fn(*const u8) -> bool = std::mem::transmute(IS_GIF_AT.load(Ordering::Acquire) as usize);
        if picture.is_null() || !is_gif(picture) { return None; }
        named(picture)
    }).ok().flatten()).flatten();
    // SAFETY: Discord's own function; only the name's place differs, and that outlives the call.
    unsafe {
        let original: MakeButton = std::mem::transmute(BUTTON_WAS.load(Ordering::Acquire) as usize);
        let Some(text) = text else { return original(given, app) };
        let name = fixed(text);
        let mut ours = *given;
        ours[BUTTON_NAME] = name.as_ptr() as u64;
        original(&ours, app)
    }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for range in [STILL, MOVING, KEEP_STILL, KEEP_MOVING, BUTTON].into_iter().chain(RELIED) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    for r in [STILL, KEEP_STILL, KEEP_MOVING, BUTTON] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    Ok(())
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    std::mem::forget(unsafe { vinny_hook::inline::probe(at(STILL), 0, still)? });
    for (i, (r, to)) in [(KEEP_STILL, keep::<0> as *const () as usize), (KEEP_MOVING, keep::<1> as *const () as usize)].into_iter().enumerate() {
        let hook = unsafe { vinny_hook::inline::install(at(r), to)? };
        KEEP_WAS[i].store(hook.original as u64, Ordering::Release);
        std::mem::forget(hook);
    }
    IS_GIF_AT.store(at(IS_GIF) as u64, Ordering::Release);
    let hook = unsafe { vinny_hook::inline::install(at(BUTTON), button as *const () as usize)? };
    BUTTON_WAS.store(hook.original as u64, Ordering::Release);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(state: &[u8], field: usize) -> Option<&'static str> {
        let word = |at: usize| u64::from_le_bytes(state[at..at + 8].try_into().unwrap());
        (state[field] == FIXED).then(|| unsafe { std::str::from_utf8(std::slice::from_raw_parts(word(field + 8) as *const u8, word(field + 0x10) as usize)).unwrap() })
    }

    #[test]
    fn only_a_gif_without_a_description_is_named() {
        let address = "https://tenor.com/view/happy-dance-gif-1";
        let mut picture = vec![0u8; 0x2d8];
        let put = |of: &mut [u8], at: usize, words: [u64; 3]| for (i, w) in words.iter().enumerate() { of[at + i * 8..][..8].copy_from_slice(&w.to_le_bytes()); };
        put(&mut picture, ADDRESS, [40, address.as_ptr() as u64, address.len() as u64]);
        let [alt, label] = STILL_TEXTS;
        let named = |picture: &[u8], alt_tag: u8, label_tag: u8| {
            let mut state = vec![0u8; 0x168];
            (state[alt], state[label]) = (alt_tag, label_tag);
            unsafe { name(state.as_mut_ptr(), picture.as_ptr(), STILL_TEXTS) };
            (read(&state, alt).filter(|t| !t.is_empty()), read(&state, label))
        };
        let gif = Some("GIF - happy dance gif ");
        assert_eq!(named(&picture, 0, 3), (gif, gif));
        assert_eq!(named(&picture, FIXED, 3), (gif, gif), "an empty fixed text");
        assert_eq!(named(&picture, 5, 3), (None, gif), "has a description");
        assert_eq!(named(&picture, 0, NONE), (None, None), "not a GIF");
        put(&mut picture, ADDRESS, [u64::MAX, 0, 0]);
        assert_eq!(named(&picture, 0, 3), (None, None), "no address known");
    }

    /// What Discord's function would read: whether the app came through, and the button's name.
    unsafe extern "C-unwind" fn shown(given: &Given, app: u64) -> Button {
        let [tag, at, len] = unsafe { *(given[BUTTON_NAME] as *const [u64; 3]) };
        assert_eq!((app, given[0], given[15], tag as u8), (7, 100, 115, FIXED));
        Button([at, len, 0])
    }
    unsafe extern "C-unwind" fn first_byte(picture: *const u8) -> bool { unsafe { picture.read() == 1 } }

    #[test]
    fn a_gifs_button_is_named_only_while_on() {
        BUTTON_WAS.store(shown as *const () as u64, Ordering::Release);
        IS_GIF_AT.store(first_byte as *const () as u64, Ordering::Release);
        let address = "https://tenor.com/view/happy-dance-gif-1";
        let mut picture = vec![0u8; 0x2d8];
        for (i, w) in [40, address.as_ptr() as u64, address.len() as u64].into_iter().enumerate() { picture[ADDRESS + i * 8..][..8].copy_from_slice(&w.to_le_bytes()); }
        let theirs = fixed("GIF");
        let name = |picture: &[u8]| {
            let mut given: Given = std::array::from_fn(|i| 100 + i as u64);
            (given[BUTTON_NAME], given[BUTTON_PICTURE]) = (theirs.as_ptr() as u64, picture.as_ptr() as u64);
            let Button([at, len, _]) = unsafe { button(&given, 7) };
            unsafe { std::str::from_utf8(std::slice::from_raw_parts(at as *const u8, len as usize)).unwrap() }.to_string()
        };
        picture[0] = 1;
        assert_eq!(name(&picture), "GIF", "off");
        ON.store(true, Ordering::Relaxed);
        assert_eq!(name(&picture), "GIF - happy dance gif ");
        picture[0] = 0;
        assert_eq!(name(&picture), "GIF", "not a GIF: as Discord has it");
        ON.store(false, Ordering::Relaxed);
    }

    /// `cargo test -p vinny-loader -- --ignored gif_alt_text`.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        let wrong: Vec<String> = [STILL, MOVING, KEEP_STILL, KEEP_MOVING, BUTTON].into_iter().chain(RELIED)
            .filter_map(|r| crate::settings_menu::section_hash(&m, r).filter(|h| *h != r.2).map(|h| format!("({:#x}, {:#x}, {h:#x})", r.0, r.1))).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        check(&m).unwrap();
        let calls = |r: Range, to: u64| (r.0..r.1).step_by(4).filter(|a| {
            let w = u32::from_le_bytes(data[*a as usize..*a as usize + 4].try_into().unwrap());
            w >> 26 == 0b100101 && (*a as i64 + (((w << 6) as i32) >> 6) as i64 * 4) as u64 == to
        }).count();
        // The still one asks once whether it is a GIF, and each puts its state away in one place.
        assert_eq!([calls(STILL, IS_GIF.0), calls(STILL, KEEP_STILL.0), calls(MOVING, KEEP_MOVING.0)], [1, 1, 1]);
        // Each way a tile is drawn makes its button here.
        assert_eq!(calls(MOVING, BUTTON.0), 4);
    }
}
