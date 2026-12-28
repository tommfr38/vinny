//! MessageLogger: no "Remove" (trash) button on an attachment it marked
//! deleted, as Vencord's patch on the attachment renderer
//! (`canRemoveItem: arguments[0].canRemoveItem && !item?.originalItem?.deleted`).
//! Nor on the only one left of a message without text, where Discord has none either.
//! The Modify (pencil) and Download buttons stay as Discord shows them: Vencord
//! touches only `canRemoveItem`.
//!
//! Stable 2.0.102170 (`vault/Research/Port 989 Media.md`; how it was found:
//! `MessageLogger Media.md`, "Hiding Remove on a deleted attachment (agent 6)"):
//! - Discord's chat makes a media tile's hover-button props in `+0x3c5eb40`
//!   (a method of the chat's host, slot `+0x218` of the table `+0x19f555e0`;
//!   its caller wasn't found [G for the arguments' meaning];
//!   `x0` = the host, `x1` = `&[u8; 3]` "may" flags, `x2` = the attachment,
//!   `x3`, `x4`, `x5` passed on; 0xb8 bytes of props, or none (-1 at +0), through
//!   `x8`).
//! - `x1` is read once, by `+0xd23d7d8`, whose answer keeps byte 1 as it is;
//!   `+0xd20bdfc` pairs the answer's bytes with the button kinds (Modify 0,
//!   Remove 1, Download 2) and `+0xc66e1a0` keeps the kinds whose flag is set.
//!   `+0x95eccd8` builds one button per kind: kind 1 is "Remove Message
//!   Attachment" (`REMOVE_ATTACHMENT_TOOLTIP_TEXT`), its action the props'
//!   `+0x80`, set only by `+0x3a1126c`, only from here. No kinds: no props, so
//!   no hover bar at all, Discord's own way.
//! - So byte 1 of `x1` is Vencord's `canRemoveItem`. Vinny stands in for
//!   `+0x3c5eb40` and, when the attachment is marked deleted, gives Discord a
//!   copy of the three flags with byte 1 cleared. Discord's own flags are never
//!   written (their owner is unknown, and the next build must see them as they
//!   were).
//! - Which attachment: its id at `x2 + 0x1f0` (the same field Discord's remove
//!   request sends; Discord captures it beside the message for Remove's action).
//!   Which message: Discord's own getter `+0x7af426c(x0)`, which this function
//!   calls itself and keeps beside the attachment id in Remove's action [G that it
//!   is the message id; a wrong one never matches, so the button stays].
//!
//! Nothing deleted, or MessageLogger off: Discord gets its own arguments.
#![allow(unsafe_op_in_unsafe_fn)]

use std::mem::MaybeUninit;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};

use vinny_hook::inline::safe_read;

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);
/// The hover-button props for one media tile. Replaced.
const PROPS: Range = (0x3c5eb40, 0x3c5f0e4, 0x7004e28e74d0218b);
/// The host's message id (a two-step call through the host's `Rc<dyn _>`). Called.
const MESSAGE_OF: Range = (0x7af426c, 0x7af428c, 0x15ad938917db472d);
/// Not called, but relied on: the flags' byte 1 kept as is, the (flag, kind)
/// pairs, the collect that keeps the set ones, the buttons (kind 1 = Remove),
/// and the only place Remove's action is set.
const RELIED: &[Range] = &[
    (0xd23d7d8, 0xd23d844, 0xddb884d7242c7bb7),
    (0xd20bdfc, 0xd20be30, 0x83860a950ffe4ce9),
    (0xc66d3a4, 0xc66d3a8, 0x636185397205fd53),
    (0xc66e1a0, 0xc66e290, 0xd3c1e56b8b50db05),
    (0x95eccd8, 0x95eea4c, 0xef136ab253f0f110),
    (0x3a1126c, 0x3a11330, 0x0eb3f65e3a686e3d),
];

/// Discord's "may" flags: Modify, Remove, a third.
const FLAGS: usize = 3;
/// Remove's flag (bit 0 counts).
const MAY_REMOVE: usize = 1;
/// The attachment's id in the attachment `x2` points at.
const ATTACHMENT_ID: u64 = 0x1f0;

/// The props, 0xb8 bytes through x8 (none: -1 at +0). Vinny never reads them.
#[repr(C)]
struct Props { words: [MaybeUninit<u64>; 23] }
const _: () = assert!(size_of::<Props>() == 0xb8);

// "C-unwind": a panic in Discord's own function passes through as if Vinny weren't there.
type Original = unsafe extern "C-unwind" fn(host: u64, flags: *const u8, item: u64, x3: u64, x4: u64, x5: u64) -> Props;
type MessageOf = unsafe extern "C-unwind" fn(host: u64) -> u64;

static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static MESSAGE_FN: AtomicU64 = AtomicU64::new(0);

/// Discord's flags with Remove's cleared, when Remove is on and the attachment
/// is marked deleted; `None` leaves Discord's own. The message is asked for only
/// when Remove is on (your own message, or you may manage messages).
fn without_remove(flags: [u8; FLAGS], attachment: u64, message: impl FnOnce() -> u64, gone: impl FnOnce(u64, u64) -> bool) -> Option<[u8; FLAGS]> {
    if flags[MAY_REMOVE] & 1 == 0 || attachment == 0 { return None; }
    let message = message();
    if message == 0 || !gone(message, attachment) { return None; }
    let mut copy = flags;
    copy[MAY_REMOVE] = 0;
    Some(copy)
}

/// Whether MessageLogger marked `attachment` of `message` deleted (for the
/// account on screen). Every attachment of a kept delete is marked; of an edit,
/// the ones it took away.
fn gone(message: u64, attachment: u64) -> bool {
    let Some(look) = crate::message_row::look(message).filter(|l| !l.gone.is_empty()) else { return false };
    if look.gone.contains(&attachment) { return true; }
    // Asked for again at each draw: text added later makes it removable.
    LAST_ONE.old();
    LAST_ONE.get(message).flatten() == Some(attachment)
}

/// The attachment without which a message would be empty: Discord counts the
/// deleted ones Vinny keeps, so it offers Remove, and the server then refuses
/// ("Cannot send an empty message").
static LAST_ONE: crate::asked::Asked<u64, Option<u64>> = crate::asked::Asked::new(|account, message| {
    let gone = crate::message_row::look(message)?.gone;
    last_one(&crate::message_text::json(Some(account), None, message)?, &gone)
});

fn last_one(json: &str, gone: &[u64]) -> Option<u64> {
    let message: serde_json::Value = serde_json::from_str(json).ok()?;
    let filled = |key| message.get(key).is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()) || v.as_array().is_some_and(|a| !a.is_empty()) || v.is_object());
    if ["content", "sticker_items", "components", "poll"].into_iter().any(filled) { return None; }
    let mut left = message.get("attachments")?.as_array()?.iter()
        .filter_map(|a| a.get("id")?.as_str()?.parse().ok()).filter(|id| !gone.contains(id));
    left.next().filter(|_| left.next().is_none())
}

fn word(at: u64) -> Option<u64> {
    Some(u64::from_le_bytes(safe_read(at, 8)?.try_into().ok()?))
}

/// Runs Discord's `original`, with Remove's flag cleared for a deleted attachment.
///
/// Discord's getter runs outside `catch_unwind`: a panic in Discord's code is
/// another runtime's, which Vinny's can't catch.
unsafe fn stand_in(original: Original, message_of: impl FnOnce(u64) -> u64, gone: impl Fn(u64, u64) -> bool,
                   host: u64, flags: *const u8, item: u64, x3: u64, x4: u64, x5: u64) -> Props {
    // Discord's own flags, which it reads at once (3 bytes behind a reference).
    // Remove off (someone else's message, no Manage Messages): nothing to do.
    let own = (!flags.is_null()).then(|| [*flags, *flags.add(1), *flags.add(2)]).filter(|f| f[MAY_REMOVE] & 1 != 0);
    let Some(own) = own else { return original(host, flags, item, x3, x4, x5) };
    let attachment = catch_unwind(|| word(item.wrapping_add(ATTACHMENT_ID))).ok().flatten().unwrap_or(0);
    if attachment == 0 { return original(host, flags, item, x3, x4, x5); }
    let message = message_of(host);
    let copy = catch_unwind(AssertUnwindSafe(|| without_remove(own, attachment, || message, &gone))).ok().flatten();
    match copy {
        None => original(host, flags, item, x3, x4, x5),
        Some(copy) => {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| crate::log("MessageLogger: Remove is left off a deleted attachment's hover buttons"));
            // Lives until Discord returns; Discord only reads it, in the call.
            let copy = [copy[0], copy[1], copy[2], 0, 0, 0, 0, 0];
            original(host, copy.as_ptr(), item, x3, x4, x5)
        }
    }
}

/// Discord's props maker, replaced.
unsafe extern "C-unwind" fn props(host: u64, flags: *const u8, item: u64, x3: u64, x4: u64, x5: u64) -> Props {
    let original: Original = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    let message_of: MessageOf = std::mem::transmute(MESSAGE_FN.load(Ordering::Relaxed) as usize);
    stand_in(original, |h| message_of(h), gone, host, flags, item, x3, x4, x5)
}

/// Whether this is the Discord the addresses are for, and the props maker can be hooked.
fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    for &r in [PROPS, MESSAGE_OF].iter().chain(RELIED) {
        if crate::settings_menu::section_hash(m, r) != Some(r.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + PROPS.0)
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    MESSAGE_FN.store(at(MESSAGE_OF) as u64, Ordering::Relaxed);
    let hook = unsafe { vinny_hook::inline::install(at(PROPS), props as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hint::black_box;
    use std::sync::Mutex;

    const MESSAGE: u64 = 1_300_000_000_000_000_100;
    const A: u64 = 1_300_000_000_000_000_001;
    const B: u64 = 1_300_000_000_000_000_002;

    fn a_gone(m: u64, a: u64) -> bool { m == MESSAGE && a == A }

    #[test]
    fn only_removes_flag_goes_and_only_for_a_deleted_attachment() {
        assert_eq!(without_remove([1, 1, 1], A, || MESSAGE, a_gone), Some([1, 0, 1]));
        assert_eq!(without_remove([0, 1, 0], A, || MESSAGE, a_gone), Some([0, 0, 0]), "Remove alone: no buttons, Discord's own way");
        assert_eq!(without_remove([1, 1, 1], B, || MESSAGE, a_gone), None, "another attachment of it: as Discord");
        assert_eq!(without_remove([1, 1, 1], A, || MESSAGE + 1, a_gone), None, "another message: as Discord");
        assert_eq!(without_remove([1, 1, 1], A, || 0, a_gone), None);
        assert_eq!(without_remove([1, 1, 1], 0, || MESSAGE, |_, _| true), None, "no attachment id");
        assert_eq!(without_remove([1, 1, 1], A, || MESSAGE, |_, _| false), None, "nothing deleted: as Discord");
    }

    #[test]
    fn the_last_attachment_of_a_message_without_text() {
        let json = |text: &str, more: &str| format!(r#"{{"content":"{text}","sticker_items":[],"attachments":[{{"id":"1"}},{{"id":"2"}}{more}]}}"#);
        assert_eq!(last_one(&json("", ""), &[1]), Some(2));
        assert_eq!(last_one(&json("text", ""), &[1]), None, "the text is left");
        assert_eq!(last_one(&json("", r#",{"id":"3"}"#), &[1]), None, "another one is left");
        assert_eq!(last_one(&json("", ""), &[1, 2]), None);
        assert_eq!(last_one("{}", &[1]), None);
    }

    #[test]
    fn the_message_isnt_asked_for_without_remove() {
        assert_eq!(without_remove([1, 0, 1], A, || panic!("not asked"), |_, _| panic!("not asked")), None);
        assert_eq!(without_remove([1, 2, 1], A, || panic!("not asked"), |_, _| panic!("not asked")), None, "only bit 0 counts, as Discord's collect");
    }

    /// What Discord's props maker saw.
    static SEEN: Mutex<Vec<(u64, [u8; 3], u64, u64, u64, u64)>> = Mutex::new(Vec::new());
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// Like Discord's: reads the flags, answers 0xb8 bytes through x8 (none when no kind is set).
    #[inline(never)]
    unsafe extern "C-unwind" fn discord(host: u64, flags: *const u8, item: u64, x3: u64, x4: u64, x5: u64) -> Props {
        let f = unsafe { [*flags, *flags.add(1), *flags.add(2)] };
        SEEN.lock().unwrap().push((host, f, item, x3, x4, x5));
        let mut p = Props { words: [MaybeUninit::new(0x5a5a); 23] };
        p.words[0] = MaybeUninit::new(if f.iter().any(|b| b & 1 != 0) { f.iter().map(|&b| b as u64).sum() } else { u64::MAX });
        p.words[22] = MaybeUninit::new(host ^ item);
        black_box(p)
    }

    /// An attachment as Discord passes it: its id at +0x1f0.
    fn item(id: u64) -> Vec<u64> {
        let mut v = vec![0u64; 0x230 / 8];
        v[ATTACHMENT_ID as usize / 8] = id;
        v
    }

    #[test]
    fn discord_gets_its_own_arguments_unless_the_attachment_is_deleted() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        SEEN.lock().unwrap().clear();
        let (a, b) = (item(A), item(B));
        let flags = [1u8, 1, 1];
        let first = |p: &Props| unsafe { p.words[0].assume_init() };
        let p = unsafe { stand_in(discord, |_| MESSAGE, a_gone, 7, flags.as_ptr(), a.as_ptr() as u64, 3, 4, 5) };
        assert_eq!(first(&p), 2, "Modify and the third, no Remove");
        let p = unsafe { stand_in(discord, |_| MESSAGE, a_gone, 7, flags.as_ptr(), b.as_ptr() as u64, 3, 4, 5) };
        assert_eq!(first(&p), 3);
        let p = unsafe { stand_in(discord, |_| panic!("not asked"), |_, _| panic!("not asked"), 7, [1u8, 0, 1].as_ptr(), a.as_ptr() as u64, 3, 4, 5) };
        assert_eq!(first(&p), 2);
        let p = unsafe { stand_in(discord, |_| MESSAGE, a_gone, 7, [0u8, 1, 0].as_ptr(), a.as_ptr() as u64, 3, 4, 5) };
        assert_eq!(first(&p), u64::MAX, "Remove was the only one: no props, as Discord does");
        let p = unsafe { stand_in(discord, |_| MESSAGE, |_, _| panic!("a bug in Vinny"), 7, flags.as_ptr(), a.as_ptr() as u64, 3, 4, 5) };
        assert_eq!(first(&p), 3, "a panic in Vinny's part: Discord's own flags");
        assert_eq!(flags, [1, 1, 1], "Discord's own flags are never written");
        let seen = SEEN.lock().unwrap().clone();
        assert_eq!(seen.len(), 5);
        assert!(seen.iter().all(|s| s.0 == 7 && s.3 == 3 && s.4 == 4 && s.5 == 5));
        assert_eq!(seen[0].1, [1, 0, 1]);
        assert_eq!(seen[1].1, [1, 1, 1]);
    }

    /// The same through a real hook: six arguments in, 0xb8 bytes out through x8.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn the_props_survive_the_hook() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        SEEN.lock().unwrap().clear();
        static MOVED: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C-unwind" fn hooked(host: u64, flags: *const u8, item: u64, x3: u64, x4: u64, x5: u64) -> Props {
            let original: Original = unsafe { std::mem::transmute(MOVED.load(Ordering::Relaxed) as usize) };
            unsafe { stand_in(original, |_| MESSAGE, a_gone, host, flags, item, x3, x4, x5) }
        }
        let a = item(A);
        let f: Original = black_box(discord);
        let hook = unsafe { vinny_hook::inline::install(discord as *const () as usize, hooked as *const () as usize) }.expect("hook");
        MOVED.store(hook.original as u64, Ordering::Relaxed);
        let out = unsafe { f(11, [1u8, 1, 0].as_ptr(), a.as_ptr() as u64, 0x33, 0x44, 0x55) };
        unsafe { hook.remove() }.expect("remove");
        assert_eq!(unsafe { out.words[0].assume_init() }, 1);
        assert_eq!(unsafe { out.words[22].assume_init() }, 11 ^ a.as_ptr() as u64, "every word comes back");
        assert_eq!(SEEN.lock().unwrap().as_slice(), &[(11, [1, 0, 0], a.as_ptr() as u64, 0x33, 0x44, 0x55)]);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable
    /// 2.0.102170.
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        let text = m.section("__TEXT", "__text").unwrap();
        for r in [PROPS, MESSAGE_OF, RELIED[0], RELIED[4]] {
            let mut other = file.clone();
            let at = (text.offset + m.text_base + r.0 + 8 - text.addr) as usize;
            other[at] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit is refused");
        }
    }
}
