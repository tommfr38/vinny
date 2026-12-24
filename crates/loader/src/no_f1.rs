//! F1 doesn't open Discord's help page (Vencord's NoF1).
//!
//! Research: `vault/Research/Easy Ports - App.md`.
//!
//! Stable 2.0.101989 [V]: Discord binds `mod+shift+h` and `f1` to one action (`nav::Help`) in
//! gpui's keymap. For every key pressed gpui asks `+0xaa4e018` which bindings fit the keys so
//! far; it only reads them. A plain F1 is shown to it as a key nothing is bound to, so F1 goes on
//! to whatever would get an unbound key, and the other shortcut still opens the page.
//! The keys of the table itself stay as they are, so switching needs nothing undone.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// (result in x8; keymap, keys, how many, contexts, how many) `Keymap::bindings_for_input`. Replaced.
const BINDINGS: Range = (0xaa4e018, 0xaa4e100, 0x267eaae579e76f24);
/// Relied on: what it asks, the reader of the keys.
const MATCH: Range = (0xaa4e100, 0xaa4ec00, 0xdac3838e875f25ee);
const GUARDS: [Range; 2] = [BINDINGS, MATCH];

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// gpui's `Keystroke`, as this build lays it out.
#[repr(C)]
#[derive(Clone, Copy)]
struct Key {
    capacity: u64,
    name: *const u8,
    len: usize,
    /// The typed character, if there is one: a string, or a capacity of -1.
    typed: [u64; 3],
    /// Five modifiers, a byte each, and padding.
    modifiers: [u8; 8],
}

const MODIFIERS: usize = 5;
const NO_STRING: u64 = u64::MAX;
/// A key no binding names.
const NO_KEY: &str = "vinny-no-f1";

/// The bindings that fit, and whether more keys could complete one (0xc0 bytes).
#[repr(C)]
struct Bindings([u64; 0xc0 / 8]);

type BindingsFor = unsafe extern "C-unwind" fn(u64, *const Key, usize, u64, u64) -> Bindings;

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

/// Whether this is F1 with nothing held, the only way Discord's binding fits.
unsafe fn is_f1(key: &Key) -> bool {
    key.len == 2 && key.modifiers[..MODIFIERS] == [0; MODIFIERS]
        && unsafe { std::slice::from_raw_parts(key.name, 2) } == b"f1"
}

unsafe extern "C-unwind" fn bindings(keymap: u64, keys: *const Key, len: usize, contexts: u64, contexts_len: u64) -> Bindings {
    let original: BindingsFor = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe {
        if ON.load(Ordering::Relaxed) && len == 1 && is_f1(&*keys) {
            // The copy is only read, and never dropped.
            let other = Key { name: NO_KEY.as_ptr(), len: NO_KEY.len(), typed: [NO_STRING, 0, 0], ..*keys };
            return original(keymap, &other, 1, contexts, contexts_len);
        }
        original(keymap, keys, len, contexts, contexts_len)
    }
}

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + BINDINGS.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + BINDINGS.0) as usize, bindings as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &'static str, held: Option<usize>) -> Key {
        let mut modifiers = [0; 8];
        if let Some(i) = held { modifiers[i] = 1; }
        Key { capacity: 0, name: name.as_ptr(), len: name.len(), typed: [NO_STRING, 0, 0], modifiers }
    }

    #[test]
    fn only_a_plain_f1_is_hidden_and_only_while_on() {
        /// Answers with the name's length, the number of keys and the other arguments.
        unsafe extern "C-unwind" fn discords(keymap: u64, keys: *const Key, len: usize, contexts: u64, contexts_len: u64) -> Bindings {
            let mut b = Bindings([0; 24]);
            b.0[..5].copy_from_slice(&[unsafe { (*keys).len as u64 }, len as u64, keymap, contexts, contexts_len]);
            b
        }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        let ask = |keys: &[Key]| unsafe { bindings(7, keys.as_ptr(), keys.len(), 8, 9).0[..5].to_vec() };
        let hidden = NO_KEY.len() as u64;
        assert_eq!(ask(&[key("f1", None)]), [2, 1, 7, 8, 9], "off");
        set(true);
        assert_eq!(ask(&[key("f1", None)]), [hidden, 1, 7, 8, 9]);
        assert_eq!(ask(&[key("f2", None)])[0], 2);
        assert_eq!(ask(&[key("f11", None)])[0], 3);
        assert_eq!(ask(&[key("h", Some(2))])[0], 1);
        for i in 0..MODIFIERS { assert_eq!(ask(&[key("f1", Some(i))])[0], 2, "a modifier is held"); }
        assert_eq!(ask(&[key("f1", None), key("a", None)])[..2], [2, 2], "part of a longer shortcut");
        set(false);
        assert_eq!(ask(&[key("f1", None)])[0], 2);
    }

    #[test]
    fn a_key_is_laid_out_as_discord_reads_it() {
        assert_eq!((std::mem::size_of::<Key>(), std::mem::offset_of!(Key, typed), std::mem::offset_of!(Key, modifiers)), (0x38, 0x18, 0x30));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + BINDINGS.0).unwrap();
    }
}
