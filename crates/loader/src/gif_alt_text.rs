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
/// Relied on: whether a picture is a GIF; its GIF record, made with the picture; how a tile's
/// picture is drawn (still, moving) with the label and the alt text, and by what.
const RELIED: [Range; 6] = [
    (0xd24a8dc, 0xd24a90c, 0x84beebc66a07b713),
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

/// # Safety
/// `state` is a tile's state with `texts` in it, `picture` a picture of Discord's, both alive and
/// this thread's.
unsafe fn name(state: *mut u8, picture: *const u8, [alt, label]: [usize; 2]) { unsafe {
    if state.add(label).read() == NONE { return; }
    let [cap, at, len] = picture.add(ADDRESS).cast::<[u64; 3]>().read_unaligned();
    if cap == u64::MAX || at == 0 || len == 0 || len > LONGEST { return; }
    let Some(text) = std::str::from_utf8(std::slice::from_raw_parts(at as *const u8, len as usize)).ok().and_then(text) else { return };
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

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for range in [STILL, MOVING, KEEP_STILL, KEEP_MOVING].into_iter().chain(RELIED) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    for r in [STILL, KEEP_STILL, KEEP_MOVING] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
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

    /// `cargo test -p vinny-loader -- --ignored gif_alt_text`.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        let wrong: Vec<String> = [STILL, MOVING, KEEP_STILL, KEEP_MOVING].into_iter().chain(RELIED)
            .filter_map(|r| crate::settings_menu::section_hash(&m, r).filter(|h| *h != r.2).map(|h| format!("({:#x}, {:#x}, {h:#x})", r.0, r.1))).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        check(&m).unwrap();
        let calls = |r: Range, to: u64| (r.0..r.1).step_by(4).filter(|a| {
            let w = u32::from_le_bytes(data[*a as usize..*a as usize + 4].try_into().unwrap());
            w >> 26 == 0b100101 && (*a as i64 + (((w << 6) as i32) >> 6) as i64 * 4) as u64 == to
        }).count();
        // The still one asks once whether it is a GIF, and each puts its state away in one place.
        assert_eq!([calls(STILL, RELIED[0].0), calls(STILL, KEEP_STILL.0), calls(MOVING, KEEP_MOVING.0)], [1, 1, 1]);
    }
}
