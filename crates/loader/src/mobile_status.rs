//! PlatformIndicators' "color mobile indicator": who is on a phone has the phone at their picture
//! whatever their status is, in that status's colour. Discord only draws it for somebody online.
//!
//! Research: `vault/Research/Name Plugins - Rows.md`.
//!
//! Stable 2.0.102170 [V]. Discord turns the phone off in three places:
//! - [`ON_PHONE`] says who is on one: their phone is online, and neither their computer nor their
//!   headset is. With the option on, any status of the phone's counts, as in Vencord;
//! - [`AVATAR`] picks the shape beside a picture, and drops the phone if the status isn't online:
//!   one instruction ([`DROPS`]), which is left out while the option is on;
//! - the two functions that draw the shape (`status_shapes.rs`, which hooks them already) only know
//!   the phone of somebody online. They are asked for that one.
//!
//! The colour is worked out elsewhere, from the real status, and isn't touched. The member list and
//! the DM list never draw a phone in this Discord, with the option or without it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::message_row::{f, Range};
use crate::platform_status::{NONE, ONLINE, RECORD, STATUSES};

/// `(cache, user) -> bool`, with the cache locked. Replaced.
const ON_PHONE: Range = (0xe1559a0, 0xe155ac4, 0xee94e2af0a50607b);
const AVATAR: Range = (0xa23d580, 0xa240ce4, 0x31bc21b9f3af7bcf);
/// In [`AVATAR`], after `cmp w11, #0` (the status): `csel w8, w8, wzr, eq`, and a `nop`.
const DROPS: (u64, u32, u32) = (0xa23dbd4, 0x1a9f_0108, 0xd503_201f);
/// In the cache: 2 where nobody is signed in yet, and who is.
const SIGNED_IN: u64 = 0x3870;
const ME: u64 = 0x3898;
const OFFLINE: u8 = 3;

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where [`DROPS`] is; 0 until everything was found.
static DROPS_AT: AtomicU64 = AtomicU64::new(0);
static PATCHED: Mutex<bool> = Mutex::new(false);

/// Whether a phone is drawn for every status (`status_shapes.rs` asks).
pub fn on() -> bool { ON.load(Ordering::Relaxed) }

/// The option was switched. Any thread.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) == on { return; }
    patch();
    crate::platform_status::redraw();
}

fn patch() {
    let mut patched = PATCHED.lock().unwrap_or_else(|e| e.into_inner());
    let (at, on) = (DROPS_AT.load(Ordering::Relaxed), on());
    if at == 0 || *patched == on { return; }
    let (from, to) = if on { (DROPS.1, DROPS.2) } else { (DROPS.2, DROPS.1) };
    match unsafe { vinny_hook::inline::patch_word(at as usize, from, to) } {
        Ok(()) => *patched = on,
        Err(e) => crate::log(&format!("mobile status: +{:#x} stays as it is: {e}", DROPS.0)),
    }
}

/// Vencord's `isMobileOnline`, from a record's statuses. A headset goes before the phone, as in Discord.
fn on_phone(statuses: [u8; 5]) -> bool {
    let [computer, phone, _, _, headset] = statuses;
    phone != NONE && phone != OFFLINE && computer != ONLINE && headset != ONLINE
}

/// In place of [`ON_PHONE`]. The caller holds the cache's lock.
unsafe extern "C-unwind" fn asked(cache: u64, user: u64) -> bool { unsafe {
    let original: unsafe extern "C-unwind" fn(u64, u64) -> bool = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    if original(cache, user) { return true; }
    // Discord never says it of yourself.
    if !on() || *((cache + SIGNED_IN) as *const u64) != 2 && *((cache + ME) as *const u64) == user { return false; }
    let record = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(RECORD)(cache, user);
    record != 0 && on_phone(*((record + STATUSES) as *const [u8; 5]))
} }

/// Hooks it, if this is the build Vinny knows and the shapes are hooked (`status_shapes.rs`).
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    crate::message_row::prepare(m, slide, &[ON_PHONE, AVATAR, RECORD])?;
    if !crate::status_shapes::hooked() { return Err("the shapes of a status aren't hooked".into()); }
    vinny_hook::points::hookable(m, m.text_base + ON_PHONE.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + ON_PHONE.0) as usize, asked as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    DROPS_AT.store(m.text_base + slide + DROPS.0, Ordering::Relaxed);
    patch();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_counts_whatever_its_status_unless_the_computer_is_online() {
        assert!(on_phone([NONE, 1, NONE, NONE, NONE]) && on_phone([1, 0, 0, NONE, NONE]) && on_phone([NONE, 2, NONE, NONE, 1]));
        assert!(!on_phone([0, 0, NONE, NONE, NONE]) && !on_phone([NONE, NONE, 0, NONE, NONE]) && !on_phone([NONE, 0, NONE, NONE, 0]) && !on_phone([NONE, OFFLINE, NONE, NONE, NONE]));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [ON_PHONE, AVATAR, RECORD] { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + ON_PHONE.0).unwrap();
        assert!((AVATAR.0..AVATAR.1).contains(&DROPS.0));
        let text = m.section("__TEXT", "__text").unwrap();
        let i = (text.offset + DROPS.0 + m.text_base - text.addr) as usize;
        let words: Vec<u32> = file[i - 4..i + 8].chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
        assert_eq!((words[0], words[1]), (0x7100_017f, DROPS.1), "cmp w11, #0; csel w8, w8, wzr, eq");
    }
}
