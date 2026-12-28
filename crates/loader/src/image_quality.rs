//! FixImagesQuality (port of Vencord's): pictures in the chat at full resolution.
//! `vault/Research/FixImagesQuality.md`.
//!
//! One function of Discord's makes the address of every picture of a message, with the size and
//! format its picture server should convert it to. For an attachment that is a picture it now
//! answers with the plugin's address. Avatars, emoji, stickers and the media viewer's large
//! picture have functions of their own.
//!
//! D15: addresses are never logged.
#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use crate::message_row as row;
use crate::message_row::Range;
use vinny::plugins::fix_images_quality::address;
use vinny_hook::inline::safe_read;

/// `(x8 out String, address, its length, &size, &box, animated, &allowed sizes, mode, bool; s0
/// scale)`. No stack arguments [V]. `size` is whether it is known, width, height (three `u32`).
/// `animated` is 0 for a picture that can't move and for the still of one that can.
const SIZED: Range = (0xd34f714, 0xd34ff88, 0x462bb38df135ffab);
/// Discord's allocator: `(size, align)`.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);

const OFF: u8 = 0;
const FULL: u8 = 1;
const ORIGINAL: u8 = 2;
static MODE: AtomicU8 = AtomicU8::new(OFF);
static SIZED_WAS: AtomicU64 = AtomicU64::new(0);
static ALLOC_AT: AtomicU64 = AtomicU64::new(0);

const LONGEST: u64 = 1 << 14;

/// `None`: off. `Some(originalImagesInChat)`: on.
pub fn set(original: Option<bool>) { MODE.store(original.map_or(OFF, |original| if original { ORIGINAL } else { FULL }), Ordering::Relaxed); }

/// Discord's `String`.
#[repr(C)]
struct Text { cap: u64, ptr: u64, len: u64 }

type Sized = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, f32) -> Text;
type Alloc = unsafe extern "C-unwind" fn(usize, usize) -> *mut u8;

fn wanted(url: u64, len: u64, size: u64, animated: u64, mode: u8) -> Option<String> {
    if mode == OFF || len > LONGEST { return None; }
    let url = String::from_utf8(safe_read(url, len as usize)?).ok()?;
    let size = safe_read(size, 12)?;
    let number = |at: usize| u32::from_le_bytes(size[at..at + 4].try_into().expect("4 bytes"));
    address(&url, (number(0) & 1 == 1).then(|| (number(4), number(8))), animated & 1 == 0, mode == ORIGINAL)
}

unsafe extern "C-unwind" fn sized(url: u64, len: u64, size: u64, fit: u64, animated: u64, allowed: u64, format: u64, other: u64, scale: f32) -> Text {
    let ours = catch_unwind(AssertUnwindSafe(|| wanted(url, len, size, animated, MODE.load(Ordering::Relaxed)))).ok().flatten();
    if let Some(ours) = ours {
        let alloc: Alloc = std::mem::transmute(ALLOC_AT.load(Ordering::Relaxed) as usize);
        let ptr = alloc(ours.len(), 1);
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(ours.as_ptr(), ptr, ours.len());
            return Text { cap: ours.len() as u64, ptr: ptr as u64, len: ours.len() as u64 };
        }
    }
    let original: Sized = std::mem::transmute(SIZED_WAS.load(Ordering::Relaxed) as usize);
    original(url, len, size, fit, animated, allowed, format, other, scale)
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[SIZED])?;
    row::prepare(m, slide, &[ALLOC])?;
    vinny_hook::points::hookable(m, m.text_base + SIZED.0)?;
    ALLOC_AT.store(m.text_base + slide + ALLOC.0, Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + SIZED.0) as usize, sized as *const () as usize)? };
    SIZED_WAS.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C-unwind" fn alloc(size: usize, align: usize) -> *mut u8 { std::alloc::alloc(std::alloc::Layout::from_size_align(size, align).unwrap()) }
    unsafe extern "C-unwind" fn discords(_: u64, _: u64, _: u64, fit: u64, _: u64, _: u64, format: u64, _: u64, scale: f32) -> Text {
        Text { cap: fit, ptr: format, len: scale as u64 }
    }

    #[test]
    fn an_attachment_gets_our_address_and_the_rest_is_discords() {
        ALLOC_AT.store(alloc as *const () as u64, Ordering::Relaxed);
        SIZED_WAS.store(discords as *const () as u64, Ordering::Relaxed);
        let ask = |url: &str, size: [u32; 3]| unsafe {
            let text = sized(url.as_ptr() as u64, url.len() as u64, size.as_ptr() as u64, 77, 0, 0, 2, 0, 3.0);
            if text.cap == 77 { assert_eq!((text.ptr, text.len), (2, 3)); return None; }
            Some(String::from_raw_parts(text.ptr as *mut u8, text.len as usize, text.cap as usize))
        };
        let png = "https://media.discordapp.net/attachments/1/2/a.png?ex=1";
        assert_eq!(ask(png, [1, 9, 9]), None, "off");
        set(Some(false));
        assert_eq!(ask(png, [1, 9, 9]).as_deref(), Some("https://media.discordapp.net/attachments/1/2/a.png?ex=1&animated=false"));
        assert_eq!(ask(png, [0, 9, 9]), None, "its size isn't known");
        assert_eq!(ask("https://media.discordapp.net/attachments/1/2/a.mp4", [1, 9, 9]), None);
        set(Some(true));
        assert!(ask(png, [1, 9, 9]).unwrap().starts_with("https://cdn.discordapp.com/attachments/"));
        set(None);
        assert_eq!(ask(png, [1, 9, 9]), None);
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let data = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in [SIZED, ALLOC] { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + SIZED.0).unwrap();
    }
}
