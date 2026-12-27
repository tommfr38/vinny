//! NoUnblockToJump: a jump to a blocked, ignored or likely spammer's message happens, without
//! the "unblock to jump" notice (Vencord's NoUnblockToJump).
//!
//! Research: `vault/Research/NoUnblockToJump.md`.
//!
//! Stable 2.0.102170 [V]: most ways to such a jump ask one generic function first,
//! `(x0, &notice, the callback, cx) -> may jump`, built six times. With no notice it drops the
//! callback and says yes, and its caller jumps; with one it puts up the notice (`+0x9245650`,
//! text from `+0xe0652bc`) and says no. Vinny hands five of them "no notice". The sixth
//! (`+0x3ae80a0`), a reply's preview in the chat, only shows: nobody reads its answer. There
//! `+0x3c7bedc` has chosen before, by [`NOTICE`]'s answer, so Vinny changes that one.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

const CHOOSERS: [Range; 5] = [
    (0x7b335c, 0x7b3590, 0x5f42f24595c9a8b0),
    (0x7b3590, 0x7b37b4, 0x41e1c7fa98a19cc2),
    (0x189bac4, 0x189bcd0, 0xaded50f6a0d44b0a),
    (0x3ae7cd0, 0x3ae7eb8, 0x0f340eec58d59c42),
    (0x3ae7eb8, 0x3ae80a0, 0xd163085f05d41fc7),
];
/// (the cache, channel, the reply, the message it answers) -> its notice, through x8.
const NOTICE: Range = (0xe1d9c84, 0xe1da078, 0x702266b1271b742c);
/// (&notice): frees its text.
const DROP: Range = (0x3aa1584, 0x3aa15b8, 0xa3075fd321fb0dd7);
/// Relied on: what the notice is, which gives the values below their meaning.
/// `+0x3c7bedc` jumps when there is none.
const MEANING: [Range; 4] = [DROP, (0x3c7bedc, 0x3c7c0a4, 0x577dfb71a632e48d), (0x9245650, 0x9245e94, 0x9fc3bc8bc3e94f92), (0xe0652bc, 0xe06567c, 0x0d2b1dc1b2c0e1db)];

/// The notice's first word: none, two kinds (blocked, ignored), and anything else is the
/// capacity of the likely spammer's text.
const NO_NOTICE: u64 = 1 << 63;
static NOTHING: u64 = NO_NOTICE;

static ON: AtomicBool = AtomicBool::new(false);
/// iLoveSpam: a likely spammer isn't flagged as one, so has no notice.
static SPAM: AtomicBool = AtomicBool::new(false);
static ORIGINALS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static NOTICE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static DROP_AT: AtomicU64 = AtomicU64::new(0);

type Chooser = unsafe extern "C-unwind" fn(u64, *const u64, u64, u64) -> u32;
type Notice = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> [u64; 4];

/// NoUnblockToJump was switched on or off. Any thread, as the next.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }
pub fn set_spam(on: bool) { SPAM.store(on, Ordering::Relaxed); }

fn left_out(notice: u64) -> bool {
    ON.load(Ordering::Relaxed) || SPAM.load(Ordering::Relaxed) && !(NO_NOTICE..=NO_NOTICE + 2).contains(&notice)
}

/// The notice is only borrowed, so another can be handed on in its place.
unsafe extern "C-unwind" fn chooser<const N: usize>(a: u64, notice: *const u64, callback: u64, cx: u64) -> u32 {
    let original: Chooser = unsafe { std::mem::transmute(ORIGINALS[N].load(Ordering::Relaxed) as usize) };
    let notice = if left_out(unsafe { *notice }) { &raw const NOTHING } else { notice };
    unsafe { original(a, notice, callback, cx) }
}

#[allow(improper_ctypes_definitions)]
unsafe extern "C-unwind" fn notice(cache: u64, channel: u64, reply: u64, message: u64) -> [u64; 4] { unsafe {
    let original: Notice = std::mem::transmute(NOTICE_ORIGINAL.load(Ordering::Relaxed) as usize);
    let mut notice = original(cache, channel, reply, message);
    if !left_out(notice[0]) { return notice; }
    let drop: unsafe extern "C-unwind" fn(*mut [u64; 4]) = std::mem::transmute(DROP_AT.load(Ordering::Relaxed) as usize);
    drop(&mut notice);
    [NO_NOTICE, 0, 0, 0]
} }

/// Hooks all six places, or none. Runs before Discord's main.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in CHOOSERS.into_iter().chain(MEANING).chain([NOTICE]) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in CHOOSERS.into_iter().chain([NOTICE]) { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    DROP_AT.store(m.text_base + slide + DROP.0, Ordering::Relaxed);
    let new: [Chooser; 5] = [chooser::<0>, chooser::<1>, chooser::<2>, chooser::<3>, chooser::<4>];
    let hooks = CHOOSERS.into_iter().zip(new.map(|f| f as usize)).zip(&ORIGINALS).map(|((range, new), original)| (range, new, original));
    for (range, new, original) in hooks.chain([(NOTICE, notice as *const () as usize, &NOTICE_ORIGINAL)]) {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, new)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_is_left_out_as_switched() {
        unsafe extern "C-unwind" fn discords(a: u64, notice: *const u64, b: u64, c: u64) -> u32 {
            assert_eq!((a, b, c), (1, 2, 3));
            (unsafe { *notice } == NO_NOTICE) as u32
        }
        ORIGINALS[0].store(discords as *const () as u64, Ordering::Relaxed);
        let (blocked, ignored, spammer) = (NO_NOTICE + 1, NO_NOTICE + 2, 8);
        let jumps = || [NO_NOTICE, blocked, ignored, spammer].map(|n| unsafe { chooser::<0>(1, &n, 2, 3) } == 1);
        assert_eq!(jumps(), [true, false, false, false], "off");
        // A reply's preview: what is asked before; the kind goes in as the message.
        static FREED: AtomicU64 = AtomicU64::new(0);
        #[allow(improper_ctypes_definitions)]
        unsafe extern "C-unwind" fn asked(a: u64, b: u64, c: u64, kind: u64) -> [u64; 4] { assert_eq!((a, b, c), (1, 2, 3)); [kind, 7, 8, 9] }
        unsafe extern "C-unwind" fn freed(n: *mut [u64; 4]) { FREED.store(unsafe { (*n)[0] }, Ordering::Relaxed); }
        NOTICE_ORIGINAL.store(asked as *const () as u64, Ordering::Relaxed);
        DROP_AT.store(freed as *const () as u64, Ordering::Relaxed);
        let previews = || [NO_NOTICE, blocked, ignored, spammer].map(|n| unsafe { notice(1, 2, 3, n) }[0] == NO_NOTICE);
        assert_eq!(previews(), [true, false, false, false], "off");
        assert_eq!(unsafe { notice(1, 2, 3, blocked) }, [blocked, 7, 8, 9]);
        set_spam(true);
        assert_eq!(jumps(), [true, false, false, true]);
        assert_eq!(previews(), [true, false, false, true]);
        assert_eq!(FREED.load(Ordering::Relaxed), spammer);
        set_spam(false);
        set(true);
        assert_eq!(jumps(), [true; 4]);
        assert_eq!(previews(), [true; 4]);
        set(false);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CHOOSERS.into_iter().chain(MEANING).chain([NOTICE]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in CHOOSERS.into_iter().chain([NOTICE]) { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
