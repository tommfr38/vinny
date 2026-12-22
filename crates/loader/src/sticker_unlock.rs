//! FakeNitro's sticker bypass in Discord's own sticker picker, sticker suggestions and sticker
//! checks: Vencord's two sticker patches (`find: "canUseCustomStickersEverywhere:"` → `()=>true`,
//! and `find: '"SENDABLE"'`, `x.available?` → `true?`). With them a sticker from another server
//! is offered as if you could send it, and FakeNitro's sticker send turns it into a link or a GIF.
//!
//! Stable 2.0.101989 (`vault/Research/FakeNitro Stickers Picker.md`). Discord asks one function
//! whether a sticker can be sent, "sendability" `+0xde7a018(&ctx, &sticker) -> u8`, a
//! line-by-line port of the web client's `getStickerSendability`: 0 sendable, 1 with Nitro,
//! 2 not sendable, 3 needs the server's boosts back. Its `ctx` carries "stickers everywhere"
//! (+0x30), which comes from the premium feature check `+0xe130f40(cache, feature)` asked
//! for feature 2 (STICKERS_EVERYWHERE) while Discord builds your perks. Every user of
//! `canUseCustomStickersEverywhere` in the web client reads that byte in Phoenix.
//!
//! As Vencord, while FakeNitro runs with its sticker bypass ([`crate::native::STICKER_BYPASS`]):
//! - the feature check answers "yes" for feature 2 (patch 1, for every caller, as Vencord
//!   replaces the whole function);
//! - sendability answers as if the sticker were available where Discord would say 3, the only
//!   answer that comes from `available` (patch 2).
//!
//! Discord's own send check asks the same sendability, so with these hooks it would send the
//! real sticker, which the server refuses: they go in only together with FakeNitro's sticker
//! send (`sticker_send.rs`), which asks Discord's real answers through [`real_sendability`]
//! and has such a sticker wait above the box, where the send hook sees it.
//!
//! Called for every sticker drawn and every perks build: no lock, no log, no allocation.
//! With no plugin asking, Discord's own answers, untouched (D25).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::native::STICKER_BYPASS;

type Range = (u64, u64, u64);

/// The premium feature check `(cache, feature) -> 0/1`, hooked. Nothing PC-relative in its
/// first 16 bytes, and no branch inside lands in them.
const FEATURE: Range = (0xe130f40, 0xe1310b4, 0x9ca9e864adcad1e8);
/// Sendability `(&ctx, &sticker) -> answer`, hooked. Same.
const SENDABILITY: Range = (0xde7a018, 0xde7a2ac, 0x57fd7a862b757bad);
/// `(cache, channel) -> ctx` (through x8): sendability's ctx for a channel. Called by
/// [`real_sendability`].
const CTX: Range = (0xe079c80, 0xe079eac, 0xb53cf251c40c3adf);
/// Relied on for what the bytes mean, not called: Discord's send check (asks for the ctx, then sendability);
/// the perks chain that turns feature 2 into perks +0x44 (builder, its callee, the loop); the
/// lazy "Use External Stickers" fill of ctx +0x31; the picker's item maker; the feature
/// check's tail.
const MEANING: [Range; 7] = [
    (0xe079c0c, 0xe079c4c, 0x1d0f6231d3ce79cf),
    (0xe134140, 0xe1344ac, 0x575dc875dc7f49e5),
    (0xdcfa580, 0xdcfaa10, 0x532b61084b6b94a7),
    (0xdee57c8, 0xdee5970, 0xfc5c199bc87301e4),
    (0xee458d8, 0xee4595c, 0xe4babe66bf90daac),
    (0xc6b73b0, 0xc6b74d0, 0xc40b584a1232b5c5),
    (0xe807f64, 0xe8080f0, 0x052829c5f8fbbec0),
];

/// Discord's premium feature STICKERS_EVERYWHERE.
const STICKERS_EVERYWHERE: u64 = 2;
/// Sendability's answers.
pub const SENDABLE: u8 = 0;
const NEEDS_BOOSTS: u32 = 3;
/// The sticker record, as far as sendability's server path reads it: the server (tag, id),
/// `available`, the kind (1 pack, 2 server sticker).
const STICKER_READ: usize = 0x11a;
const SERVER: std::ops::Range<usize> = 0x10..0x20;
pub const AVAILABLE: usize = 0x118;
pub const KIND: usize = 0x119;
/// The ctx: 0x32 bytes of plain data (+0x30 stickers everywhere, +0x31 "Use External
/// Stickers", 2 = not asked yet); 0x38 with its alignment.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StickerCtx([u64; 7]);
const EVERYWHERE: usize = 0x30;
/// Research switch `VINNY_PREMIUM=0`: Discord's own answers are those for an account without
/// Nitro, so the picker can be tested on one that has it.
const NO_NITRO: u8 = 0x80;

type Feature = unsafe extern "C-unwind" fn(u64, u64) -> u32;
type Sendability = unsafe extern "C-unwind" fn(*const u8, *const u8) -> u32;
type MakeCtx = unsafe extern "C-unwind" fn(u64, u64) -> StickerCtx;

/// Discord's own functions: the hooks' trampolines once hooked; the plain address if the
/// function is the one Vinny knows but the hooks stayed out; 0 if not.
static FEATURE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SENDABILITY_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CTX_AT: AtomicUsize = AtomicUsize::new(0);
static NO_NITRO_ON: AtomicBool = AtomicBool::new(false);

/// Whether [`prepare`] found Discord's own answers ([`real_sendability`]).
pub fn prepared() -> bool { FEATURE_ORIGINAL.load(Ordering::Relaxed) != 0 && CTX_AT.load(Ordering::Relaxed) != 0 }

fn flags() -> u8 { crate::native::sticker_unlock() | if NO_NITRO_ON.load(Ordering::Relaxed) { NO_NITRO } else { 0 } }

/// What the feature check answers with `flags`, `original` being Discord's.
///
/// # Safety
/// `cache` as Discord passes it; `original` takes it as the feature check does.
unsafe fn feature(original: Feature, flags: u8, cache: u64, asked: u64) -> u32 {
    if flags == 0 || asked & 0xff != STICKERS_EVERYWHERE { return unsafe { original(cache, asked) }; }
    if flags & STICKER_BYPASS != 0 { return 1; }
    if flags & NO_NITRO != 0 { return 0; }
    unsafe { original(cache, asked) }
}

/// What sendability answers with `flags`: Discord's, but where it says 3 (the sticker's server
/// lost the boosts for it) it is asked again about a copy that is available.
///
/// # Safety
/// `ctx` and `sticker` as Discord passes them; `original` takes them as sendability does.
unsafe fn sendability(original: Sendability, flags: u8, ctx: *const u8, sticker: *const u8) -> u32 {
    let answer = unsafe { original(ctx, sticker) };
    if flags & STICKER_BYPASS == 0 || answer & 0xff != NEEDS_BOOSTS { return answer; }
    let mut s = [0u8; STICKER_READ];
    unsafe {
        std::ptr::copy_nonoverlapping(sticker.add(SERVER.start), s.as_mut_ptr().add(SERVER.start), SERVER.len());
        s[KIND] = *sticker.add(KIND);
    }
    s[AVAILABLE] = 1;
    unsafe { original(ctx, s.as_ptr()) }
}

/// # Safety
/// Called by Discord in place of the feature check, with its arguments.
unsafe extern "C-unwind" fn feature_hooked(cache: u64, asked: u64) -> u32 {
    let original = unsafe { std::mem::transmute::<usize, Feature>(FEATURE_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { feature(original, flags(), cache, asked) }
}

/// # Safety
/// Called by Discord in place of sendability, with its arguments.
unsafe extern "C-unwind" fn sendability_hooked(ctx: *const u8, sticker: *const u8) -> u32 {
    let original = unsafe { std::mem::transmute::<usize, Sendability>(SENDABILITY_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { sendability(original, flags(), ctx, sticker) }
}

/// Discord's own answer, without Vinny's hooks: may you send `sticker` in `channel`? Vencord's
/// send test asks the unpatched facts; with the hooks in, Discord's own ctx would say "stickers
/// everywhere", so the ctx is Discord's with that byte from Discord's own feature check.
/// `None` if Vinny doesn't know these functions in this build.
///
/// # Safety
/// The caller holds the cache's read lock (as Discord's send check does); `cache` is the
/// cache, `sticker` a sticker record from it.
pub unsafe fn real_sendability(cache: u64, channel: u64, sticker: *const u8) -> Option<u8> {
    let (f, s, c) = (FEATURE_ORIGINAL.load(Ordering::Relaxed), SENDABILITY_ORIGINAL.load(Ordering::Relaxed), CTX_AT.load(Ordering::Relaxed));
    if f == 0 || s == 0 || c == 0 { return None; }
    unsafe {
        let (feature, sendability, make) = (std::mem::transmute::<usize, Feature>(f), std::mem::transmute::<usize, Sendability>(s), std::mem::transmute::<usize, MakeCtx>(c));
        let mut ctx = make(cache, channel);
        let everywhere = if NO_NITRO_ON.load(Ordering::Relaxed) { 0 } else { (feature(cache, STICKERS_EVERYWHERE) & 1) as u8 };
        (ctx.0.as_mut_ptr() as *mut u8).add(EVERYWHERE).write(everywhere);
        Some(sendability(ctx.0.as_ptr() as *const u8, sticker) as u8)
    }
}

fn check<const N: usize>(m: &vinny_hook::macho::MachO, ranges: [Range; N]) -> Result<(), String> {
    match ranges.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Makes Discord's own functions known to [`real_sendability`], without hooking anything: what
/// the sticker send needs whether or not the picker is unlocked.
pub fn prepare(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m, [FEATURE, SENDABILITY, CTX])?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    FEATURE_ORIGINAL.store(at(FEATURE), Ordering::Relaxed);
    SENDABILITY_ORIGINAL.store(at(SENDABILITY), Ordering::Relaxed);
    CTX_AT.store(at(CTX), Ordering::Relaxed);
    NO_NITRO_ON.store(std::env::var("VINNY_PREMIUM").as_deref() == Ok("0"), Ordering::Relaxed);
    Ok(())
}

/// Hooks the two checks if this is the build Vinny knows: both, or neither. After [`prepare`],
/// and only once FakeNitro's sticker send is in.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !prepared() { return Err("Discord's sticker checks aren't known".into()); }
    if !crate::sticker_send::hooked() { return Err("a sticker picked couldn't be sent as anything else (the sticker send isn't in)".into()); }
    check(m, MEANING)?;
    vinny_hook::points::hookable(m, m.text_base + FEATURE.0)?;
    vinny_hook::points::hookable(m, m.text_base + SENDABILITY.0)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    // No other thread runs yet: nothing calls the hooks before their trampolines are stored.
    let a = unsafe { vinny_hook::inline::install(at(FEATURE), feature_hooked as *const () as usize)? };
    FEATURE_ORIGINAL.store(a.original, Ordering::Relaxed);
    let b = match unsafe { vinny_hook::inline::install(at(SENDABILITY), sendability_hooked as *const () as usize) } {
        Ok(b) => b,
        // Half of Vencord's picker is no picker of Vencord's: the first comes out again.
        Err(e) => {
            FEATURE_ORIGINAL.store(at(FEATURE), Ordering::Relaxed);
            return Err(match unsafe { a.remove() } {
                Ok(()) => e,
                // Still hooked, so the trampoline stays Discord's way in.
                Err(e2) => { FEATURE_ORIGINAL.store(a.original, Ordering::Relaxed); std::mem::forget(a); format!("{e}; the feature check stays hooked ({e2})") }
            });
        }
    };
    std::mem::forget(a);
    SENDABILITY_ORIGINAL.store(b.original, Ordering::Relaxed);
    std::mem::forget(b);
    if NO_NITRO_ON.load(Ordering::Relaxed) { crate::log("research: VINNY_PREMIUM=0, so Discord's sticker picker answers as for an account without Nitro"); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    thread_local! {
        static ASKED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
        static SEEN: RefCell<Vec<(usize, u8, u8, [u8; 16])>> = const { RefCell::new(Vec::new()) };
        static CTX_SEEN: Cell<u8> = const { Cell::new(0xee) };
    }

    /// Discord's feature check, for a cache where every feature is "no" except 0x18: records
    /// what it was asked and answers in all 32 bits.
    unsafe extern "C-unwind" fn discords_feature(_: u64, asked: u64) -> u32 {
        ASKED.with(|a| a.borrow_mut().push(asked));
        if asked & 0xff == 0x18 { 1 } else { 0 }
    }

    fn feature_of(flags: u8, asked: u64) -> (u32, usize) {
        ASKED.with(|a| a.borrow_mut().clear());
        let r = unsafe { feature(discords_feature, flags, 0x1000, asked) };
        (r, ASKED.with(|a| a.borrow().len()))
    }

    #[test]
    fn stickers_everywhere_is_yes_with_the_bypass_and_nothing_else_changes() {
        for asked in [0, 1, 2, 3, 0x18] {
            assert_eq!(feature_of(0, asked), (u32::from(asked == 0x18), 1), "off: Discord's answer for {asked}");
        }
        assert_eq!(feature_of(STICKER_BYPASS, 2), (1, 0), "patch 1: yes, without asking");
        assert_eq!(feature_of(STICKER_BYPASS, 0x1_0000_0002), (1, 0), "only the feature byte counts");
        for asked in [0, 1, 3, 0x18] {
            assert_eq!(feature_of(STICKER_BYPASS, asked), (u32::from(asked == 0x18), 1), "feature {asked} is Discord's");
        }
        assert_eq!(feature_of(NO_NITRO, 2), (0, 0), "research: no Nitro");
        assert_eq!(feature_of(NO_NITRO, 0x18), (1, 1), "research leaves other features alone");
        assert_eq!(feature_of(NO_NITRO | STICKER_BYPASS, 2), (1, 0), "the bypass wins, as Vencord's patch would");
    }

    /// Sendability's server path as Phoenix has it, for these tests: not available → 3, else
    /// ctx +0x30 says. Records what it saw.
    unsafe extern "C-unwind" fn discords_sendability(ctx: *const u8, sticker: *const u8) -> u32 {
        let (available, kind) = unsafe { (*sticker.add(AVAILABLE), *sticker.add(KIND)) };
        let mut server = [0u8; 16];
        unsafe { std::ptr::copy_nonoverlapping(sticker.add(SERVER.start), server.as_mut_ptr(), 16) };
        SEEN.with(|s| s.borrow_mut().push((ctx as usize, available, kind, server)));
        if kind == 1 { return 0; }
        if available == 0 { return 3; }
        if unsafe { *ctx.add(EVERYWHERE) } == 1 { 0 } else { 1 }
    }

    fn ask(flags: u8, available: u8, kind: u8, everywhere: u8) -> (u32, Vec<(usize, u8, u8, [u8; 16])>, usize) {
        SEEN.with(|s| s.borrow_mut().clear());
        let mut ctx = [0u8; 0x38];
        ctx[EVERYWHERE] = everywhere;
        let mut sticker = [0x55u8; 0x140];
        (sticker[AVAILABLE], sticker[KIND]) = (available, kind);
        sticker[0x10] = 1;
        sticker[0x18] = 9;
        let r = unsafe { sendability(discords_sendability, flags, ctx.as_ptr(), sticker.as_ptr()) };
        (r, SEEN.with(|s| s.borrow().clone()), ctx.as_ptr() as usize)
    }

    #[test]
    fn an_unavailable_sticker_is_asked_about_again_as_available() {
        let (r, seen, _) = ask(0, 0, 2, 0);
        assert_eq!((r, seen.len()), (3, 1), "off: Discord's 3, asked once");
        for (available, everywhere, want) in [(1, 0, 1), (1, 1, 0)] {
            let (r, seen, _) = ask(STICKER_BYPASS, available, 2, everywhere);
            assert_eq!((r, seen.len()), (want, 1), "0, 1 and 2 are Discord's");
        }
        let (r, seen, ctx) = ask(STICKER_BYPASS, 0, 2, 1);
        assert_eq!(r, 0, "patch 2: as if available");
        assert_eq!(seen.len(), 2);
        let mut server = [0x55u8; 16];
        (server[0], server[8]) = (1, 9);
        assert_eq!(seen[1], (ctx, 1, 2, server), "Discord's own ctx, the same kind and server, available");
        let (r, seen, _) = ask(STICKER_BYPASS, 0, 1, 0);
        assert_eq!((r, seen.len()), (0, 1), "a pack sticker isn't asked again");
        let (r, seen, _) = ask(NO_NITRO, 0, 2, 1);
        assert_eq!((r, seen.len()), (3, 1), "research alone changes nothing here");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of
    /// stable 2.0.101989.
    #[test]
    #[ignore]
    fn these_are_the_functions_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let all = |m: &vinny_hook::macho::MachO| [check(m, [FEATURE, SENDABILITY, CTX]), check(m, MEANING)];
        assert_eq!(all(&m), [Ok(()), Ok(())]);
        vinny_hook::points::hookable(&m, m.text_base + FEATURE.0).unwrap();
        vinny_hook::points::hookable(&m, m.text_base + SENDABILITY.0).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        for at in [FEATURE, SENDABILITY, CTX].into_iter().chain(MEANING).map(|r| r.0 + 8) {
            let mut other = file.clone();
            other[(text.offset + m.text_base + at - text.addr) as usize] ^= 1;
            let other = vinny_hook::macho::MachO::parse(&other).unwrap();
            assert_eq!(all(&other).iter().filter(|r| r.is_err()).count(), 1, "one changed bit at +{at:#x} is refused");
        }
    }
}
