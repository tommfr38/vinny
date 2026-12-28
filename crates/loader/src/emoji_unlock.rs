//! FakeNitro in Discord's own emoji picker, autocomplete and `:name:`: Vencord's two patches
//! on Discord's emoji checks (`find: ".GUILD_SUBSCRIPTION_UNAVAILABLE;"` and
//! `find: ".getUserIsAdmin("`). With them an emoji you can't use in chat is offered as if
//! you could, and FakeNitro's send hook turns it into a link.
//!
//! Stable 2.0.102170 (`vault/Research/FakeNitro Picker.md`; addresses and their proof:
//! `vault/Research/Port 989 Emoji.md`). Discord asks one function,
//! "may use" `+0xc6d4a54(&asking, emoji's server, your roles there, their number, &emoji)`,
//! a line-by-line port of the web client's `getEmojiUnavailableReason`. It answers a byte:
//! 0 external emoji not allowed here (or a role you lack), 1 unavailable, 2 needs Nitro,
//! 3 no custom emoji here, 4/5 role subscription, 0xff usable. Every custom emoji the picker,
//! the search, autocomplete, `:name:` and the click show or take goes by it
//! (`Research/FakeNitro Picker UI.md`).
//!
//! As Vencord:
//! - While FakeNitro runs ([`crate::native::UNLOCK_ROLE_SUBSCRIPTIONS`]), the role-subscription
//!   check says "usable" (Vencord's getUserIsAdmin patch has no setting): 4/5 become 0xff,
//!   whatever the emoji is for. Nothing else changes.
//! - With its emoji bypass on too ([`crate::native::UNLOCK_IN_CHAT`]), for chat (3) and
//!   sticker-related emoji (4) only: Discord decides as if you had "Use External Emoji",
//!   Nitro (both kinds) and the emoji were available. Asked once, with copies that say so.
//!   What Vencord keeps stays: a role you lack, another server's emoji for a sticker,
//!   reactions, status and every other "what for".
//!
//! - Phoenix's poll-answer picker never says what it is for, so Discord asks for it as for chat
//!   (the web client asks with POLLS, which Vencord leaves locked). With the bypass on, a hook on
//!   that picker's opener makes it ask with POLLS, the way Discord's own custom-status picker
//!   says STATUS: nothing is lifted there, as in Vencord ([`ask_as_poll`]).
//!
//! Called for every emoji on every frame a picker draws: no lock, no log, no allocation.
//! With no plugin asking, Discord's own answer, untouched (D25).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::native::{UNLOCK_IN_CHAT, UNLOCK_ROLE_SUBSCRIPTIONS};

type Range = (u64, u64, u64);

/// "may use", hooked. Its first 16 bytes have nothing PC-relative.
const MAY_USE: Range = (0xc6d4a54, 0xc6d4d38, 0xe375d864e63098d2);
/// Relied on for what the bytes mean, not called: the two makers of `asking` (+0x19..+0x1c);
/// the role-subscription check (0/1 only for a purchasable subscription emoji, so 4/5 → 0xff
/// is exact); the role check (doesn't read the "available" byte the copy changes); the Nitro
/// getter the makers ask.
const MEANING: [Range; 5] = [
    (0xc6bec68, 0xc6bed74, 0x739ee376d5cf549f),
    (0xc6bed74, 0xc6bee98, 0x7cb0713fd0f9d86e),
    (0xc6cb0cc, 0xc6cb1b4, 0x6e008192e447a70f),
    (0xd73149c, 0xd731504, 0x823d4ee7f593234c),
    (0xe131980, 0xe131af4, 0x9ca9e864adcad1e8),
];

/// `asking`: 0x20 bytes Discord made; "may use" reads +0x0..+0x1c and never passes it on.
const ASKING_SIZE: usize = 0x20;
const EXTERNAL: usize = 0x19;
const NITRO_EVERYWHERE: usize = 0x1a;
const NITRO_ANIMATED: usize = 0x1b;
const WHAT_FOR: usize = 0x1c;
/// An emoji's record: 0x50 bytes. "may use" reads only its roles (+0x28, +0x30) and
/// +0x48..+0x4a (animated, managed, available), so only those are copied.
const EMOJI_SIZE: usize = 0x50;
const READ: std::ops::Range<usize> = 0x28..0x4b;
const AVAILABLE: usize = 0x4a;

/// Discord's `EmojiIntention`s Vencord lifts: CHAT and GUILD_STICKER_RELATED_EMOJI.
const CHAT: u8 = 3;
const STICKER: u8 = 4;
/// Answers.
const USABLE: u32 = 0xff;
const SUBSCRIPTION_LOCKED: u8 = 4;
const SUBSCRIPTION_UNAVAILABLE: u8 = 5;
/// Research switch `VINNY_PREMIUM=0`, next to the plugin's two: Discord's own answers are
/// those for an account without Nitro, so the picker can be tested on one that has it.
const NO_NITRO: u8 = 0x80;

type MayUse = unsafe extern "C-unwind" fn(*const u8, u64, u64, u64, *const u8) -> u32;

/// The chat pane's poll-answer emoji picker opener `(pane, _, &target, _, _)`: opens the pane's
/// picker (kind 4) and leaves its "what for" unset, so Discord asks as for chat
/// (`Research/FakeNitro Picker UI.md`, "Poll picker"). Hooked; nothing PC-relative in its first 16 bytes.
const POLL_OPENER: Range = (0x3c6ad54, 0x3c6adf8, 0xce6b3c8ad514f43b);
/// `(pane, &pane's picker) -> (has a server, server)`: the server a picker whose "what for" is
/// unset asks about. Called by the hook.
const CONTEXT: Range = (0x3be4bc4, 0x3be4c34, 0xe749e5980c4aa913);
/// Relied on for the picker's fields, not called: the constructor (kind at +0xab0; on every
/// open +0x1090..+0x1095 cleared and "what for" at +0x1099 unset); the rule that reads them
/// (+0xa60/+0xa68 once "what for" is set); Discord's own setter, used for the custom-status
/// picker, whose server and "what for" writes the hook repeats.
const POLL_MEANING: [Range; 3] = [
    (0x3c8130c, 0x3c83204, 0x59cbc7819ba87395),
    (0x2282e98, 0x2282f34, 0x7d996ad2760d29fe),
    (0x3c87dc8, 0x3c87f2c, 0x7564033b6d58da2d),
];
/// The pane: its picker (+0xa38, 2 = none open), the picker's kind, "what for" and server.
const PICKER: usize = 0xa38;
const NO_PICKER: u64 = 2;
const KIND: usize = 0xab0;
const POLL_KIND: u64 = 4;
const PICKER_WHAT_FOR: usize = 0x1099;
const UNSET: u8 = 0xff;
const SERVER_TAG: usize = 0xa60;
const SERVER_ID: usize = 0xa68;
/// Discord's `EmojiIntention` POLLS.
const POLLS: u8 = 10;

/// Two registers, x0 and x1.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
struct Pair(u64, u64);
type PollOpener = unsafe extern "C-unwind" fn(*mut u8, u64, u64, u64, u64) -> Pair;
type Context = unsafe extern "C-unwind" fn(*mut u8, *mut u8) -> Pair;
static POLL_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CONTEXT_AT: AtomicUsize = AtomicUsize::new(0);

/// Discord's own "may use": the hook's trampoline once hooked; the plain address if "may use"
/// itself is the one Vinny knows but the hook stayed out (what it relies on changed, or patching
/// failed), so the send path keeps working as Vencord's does when a patch group fails; 0 if not.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static NO_NITRO_ON: AtomicBool = AtomicBool::new(false);

/// Discord's own "may use", for Vinny's own questions (`emoji_facts.rs`): never the hooked one.
pub fn original() -> Option<usize> {
    match ORIGINAL.load(Ordering::Relaxed) { 0 => None, f => Some(f) }
}

/// What "may use" answers with `flags`, `original` being Discord's.
///
/// # Safety
/// `asking` and `emoji` as Discord passes them; `original` takes them as "may use" does.
unsafe fn may_use(original: MayUse, flags: u8, asking: *const u8, server: u64, roles: u64, n: u64, emoji: *const u8) -> u32 {
    if flags == 0 { return unsafe { original(asking, server, roles, n, emoji) }; }
    let what_for = unsafe { *asking.add(WHAT_FOR) };
    let in_chat = flags & UNLOCK_IN_CHAT != 0 && matches!(what_for, CHAT | STICKER);
    let answer = if in_chat || flags & NO_NITRO != 0 {
        let mut a = [0u8; ASKING_SIZE];
        unsafe { std::ptr::copy_nonoverlapping(asking, a.as_mut_ptr(), ASKING_SIZE) };
        if flags & NO_NITRO != 0 { (a[NITRO_EVERYWHERE], a[NITRO_ANIMATED]) = (0, 0); }
        if in_chat {
            (a[EXTERNAL], a[NITRO_EVERYWHERE], a[NITRO_ANIMATED]) = (1, 1, 1);
            let mut e = [0u8; EMOJI_SIZE];
            unsafe { std::ptr::copy_nonoverlapping(emoji.add(READ.start), e.as_mut_ptr().add(READ.start), READ.len()) };
            e[AVAILABLE] = 1;
            unsafe { original(a.as_ptr(), server, roles, n, e.as_ptr()) }
        } else {
            unsafe { original(a.as_ptr(), server, roles, n, emoji) }
        }
    } else {
        unsafe { original(asking, server, roles, n, emoji) }
    };
    match answer as u8 {
        SUBSCRIPTION_LOCKED | SUBSCRIPTION_UNAVAILABLE if flags & UNLOCK_ROLE_SUBSCRIPTIONS != 0 => USABLE,
        _ => answer,
    }
}

/// # Safety
/// Called by Discord in place of "may use", with its arguments.
unsafe extern "C-unwind" fn hooked(asking: *const u8, server: u64, roles: u64, n: u64, emoji: *const u8) -> u32 {
    // NoServerEmojis: any answer but `USABLE` leaves the emoji out of what ":name" offers.
    let here = unsafe { (*(asking as *const u64) & 1 == 1).then(|| *(asking.add(8) as *const u64)) };
    if crate::emoji_search::refuses(here, server) { return 0; }
    let original = unsafe { std::mem::transmute::<usize, MayUse>(ORIGINAL.load(Ordering::Relaxed)) };
    let flags = crate::native::emoji_unlock() | if NO_NITRO_ON.load(Ordering::Relaxed) { NO_NITRO } else { 0 };
    unsafe { may_use(original, flags, asking, server, roles, n, emoji) }
}

/// With the bypass on, has the poll picker just opened in `pane` ask with POLLS, for the server
/// Discord would have used: what Discord's setter writes for the custom-status picker's STATUS.
/// Its other writes: +0x1093 (value == 0xb) is already 0 from the constructor; the channel
/// fields +0xa70/+0xa78 aren't touched (lldb on 2.0.101652: nothing reads them while the picker is open,
/// only its move out on close). Only for the poll picker (kind 4), only while nothing set its
/// "what for".
///
/// # Safety
/// `pane` as the poll opener got it, after it ran; `context` is Discord's [`CONTEXT`].
unsafe fn ask_as_poll(flags: u8, pane: *mut u8, context: Context) {
    if flags & UNLOCK_IN_CHAT == 0 { return; }
    unsafe {
        let picker = pane.add(PICKER);
        if *(picker as *const u64) == NO_PICKER || *(pane.add(KIND) as *const u64) != POLL_KIND || *pane.add(PICKER_WHAT_FOR) != UNSET { return; }
        let Pair(has, server) = context(pane, picker);
        // No server: the picker has nothing to ask about either way.
        if has & 1 == 0 { return; }
        *(pane.add(SERVER_TAG) as *mut u64) = 1;
        *(pane.add(SERVER_ID) as *mut u64) = server;
        *pane.add(PICKER_WHAT_FOR) = POLLS;
    }
}

/// # Safety
/// Called by Discord in place of the poll opener, with its arguments.
unsafe extern "C-unwind" fn poll_opener(pane: *mut u8, a1: u64, target: u64, a3: u64, a4: u64) -> Pair {
    let original = unsafe { std::mem::transmute::<usize, PollOpener>(POLL_ORIGINAL.load(Ordering::Relaxed)) };
    let r = unsafe { original(pane, a1, target, a3, a4) };
    let context = unsafe { std::mem::transmute::<usize, Context>(CONTEXT_AT.load(Ordering::Relaxed)) };
    unsafe { ask_as_poll(crate::native::emoji_unlock(), pane, context) };
    r
}

fn check<const N: usize>(m: &vinny_hook::macho::MachO, ranges: [Range; N]) -> Result<(), String> {
    match ranges.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Hooks "may use" if this is the build Vinny knows. Before `emoji_facts::install`, which
/// asks Discord's own "may use" through [`original`].
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m, [MAY_USE])?;
    let target = (m.text_base + slide + MAY_USE.0) as usize;
    ORIGINAL.store(target, Ordering::Relaxed);
    check(m, MEANING)?;
    // Without the poll picker's fix the bypass would unlock it: both go in, or neither.
    check(m, [POLL_OPENER, CONTEXT])?;
    check(m, POLL_MEANING)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    CONTEXT_AT.store(at(CONTEXT), Ordering::Relaxed);
    let poll = unsafe { vinny_hook::inline::install(at(POLL_OPENER), poll_opener as *const () as usize)? };
    POLL_ORIGINAL.store(poll.original, Ordering::Relaxed);
    std::mem::forget(poll);
    let no_nitro = std::env::var("VINNY_PREMIUM").as_deref() == Ok("0");
    NO_NITRO_ON.store(no_nitro, Ordering::Relaxed);
    // No other thread runs yet: nothing calls `hooked` before the trampoline is stored.
    let hook = unsafe { vinny_hook::inline::install(target, hooked as *const () as usize)? };
    ORIGINAL.store(hook.original, Ordering::Relaxed);
    std::mem::forget(hook);
    if no_nitro { crate::log("research: VINNY_PREMIUM=0, so Discord's emoji picker answers as for an account without Nitro"); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const BOTH: u8 = UNLOCK_ROLE_SUBSCRIPTIONS | UNLOCK_IN_CHAT;
    /// A fake emoji record's fields, inside the bytes the hook copies (the real one has its
    /// roles there): +0x28 a role you lack, +0x30 role subscription (0 none, 1 locked,
    /// 2 unavailable), +0x48 animated, +0x4a available.
    const ROLE_LACKED: usize = 0x28;
    const SUBSCRIPTION: usize = 0x30;
    const ANIMATED: usize = 0x48;

    /// "may use" as Phoenix has it (`Research/FakeNitro Picker.md`, Q1), for that record.
    /// `asking` +0x0: asked in a server, +0x8 which one, +0x18 the channel takes permissions.
    unsafe extern "C-unwind" fn discord(asking: *const u8, server: u64, _: u64, _: u64, emoji: *const u8) -> u32 {
        let a = unsafe { std::slice::from_raw_parts(asking, ASKING_SIZE) };
        let e = unsafe { std::slice::from_raw_parts(emoji, EMOJI_SIZE) };
        let same = a[0] == 1 && u64::from_le_bytes(a[8..16].try_into().unwrap()) == server;
        let (available, animated, subscription) = (e[AVAILABLE] == 1, e[ANIMATED] == 1, e[SUBSCRIPTION]);
        if subscription == 0 && e[ROLE_LACKED] == 1 { return 0; }
        let what_for = a[WHAT_FOR];
        if what_for == 12 || what_for == 14 { return 3; }
        if matches!(what_for, 4 | 5 | 6 | 8) {
            if !same { return 0; }
            if !available { return 1; }
        } else {
            let ok = a[0x18] == 0 || a[EXTERNAL] == 1 || same;
            if !available { return ok as u32; }
            if !ok { return 0; }
        }
        if !(same || a[NITRO_EVERYWHERE] == 1) { return 2; }
        if subscription != 0 { return (subscription - 1) as u32 | 4; }
        if animated && a[NITRO_ANIMATED] == 0 { return 2; }
        0xffff_ffff
    }

    type Asking = [u8; ASKING_SIZE];
    type Emoji = [u8; EMOJI_SIZE];

    /// Asks the hook, as Discord in a server channel of server 2 without "Use External
    /// Emoji" or Nitro, about an available emoji of server 1 (`set` changes that).
    fn ask(flags: u8, what_for: u8, set: impl Fn(&mut Asking, &mut Emoji, &mut u64)) -> u8 {
        let (mut a, mut e, mut server) = ([0u8; ASKING_SIZE], [0u8; EMOJI_SIZE], 1u64);
        a[0] = 1;
        a[8] = 2;
        a[0x18] = 1;
        a[WHAT_FOR] = what_for;
        e[AVAILABLE] = 1;
        set(&mut a, &mut e, &mut server);
        (unsafe { may_use(discord, flags, a.as_ptr(), server, 0, 0, e.as_ptr()) }) as u8
    }
    const HERE: fn(&mut Asking, &mut Emoji, &mut u64) = |_, _, s| *s = 2;

    #[test]
    fn with_the_bypass_vencords_four_checks_are_lifted_in_chat() {
        assert_eq!(ask(0, CHAT, |_, _, _| {}), 0, "no external permission: locked");
        assert_eq!(ask(BOTH, CHAT, |_, _, _| {}), 0xff);
        assert_eq!(ask(0, CHAT, |a, _, _| a[EXTERNAL] = 1), 2, "no Nitro");
        assert_eq!(ask(BOTH, CHAT, |a, _, _| a[EXTERNAL] = 1), 0xff);
        assert_eq!(ask(0, CHAT, |a, e, _| { a[EXTERNAL] = 1; e[AVAILABLE] = 0 }), 1, "unavailable");
        assert_eq!(ask(BOTH, CHAT, |a, e, _| { a[EXTERNAL] = 1; e[AVAILABLE] = 0 }), 0xff);
        let animated_here = |_: &mut Asking, e: &mut Emoji, s: &mut u64| { *s = 2; e[ANIMATED] = 1 };
        assert_eq!(ask(0, CHAT, animated_here), 2, "this server's animated emoji without Nitro");
        assert_eq!(ask(BOTH, CHAT, animated_here), 0xff);
        assert_eq!(ask(BOTH, STICKER, |_, e, s| { *s = 2; e[AVAILABLE] = 0 }), 0xff, "this server's unavailable one for a sticker");
        assert_eq!(ask(UNLOCK_ROLE_SUBSCRIPTIONS, CHAT, |a, _, _| a[EXTERNAL] = 1), 2, "without the bypass: Discord's answer");
    }

    #[test]
    fn role_subscriptions_count_as_usable_whatever_the_emoji_is_for() {
        let locked = |a: &mut Asking, e: &mut Emoji, s: &mut u64| { a[NITRO_EVERYWHERE] = 1; *s = 2; e[SUBSCRIPTION] = 1 };
        let unavailable = |a: &mut Asking, e: &mut Emoji, s: &mut u64| { a[NITRO_EVERYWHERE] = 1; *s = 2; e[SUBSCRIPTION] = 2 };
        for what_for in [0, 1, CHAT, 9, 15] {
            assert_eq!(ask(0, what_for, locked), 4);
            assert_eq!(ask(0, what_for, unavailable), 5);
            assert_eq!(ask(UNLOCK_ROLE_SUBSCRIPTIONS, what_for, locked), 0xff, "what for {what_for}, FakeNitro on without the bypass");
            assert_eq!(ask(UNLOCK_ROLE_SUBSCRIPTIONS, what_for, unavailable), 0xff);
        }
        assert_eq!(ask(BOTH, CHAT, |_, e, _| e[SUBSCRIPTION] = 1), 0xff, "another server's, without Nitro or permission");
    }

    #[test]
    fn what_vencord_keeps_stays() {
        assert_eq!(ask(BOTH, CHAT, |_, e, _| e[ROLE_LACKED] = 1), 0, "a role you lack");
        assert_eq!(ask(BOTH, STICKER, |_, _, _| {}), 0, "another server's emoji for a sticker");
        for other in [0, 1, 2, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15] {
            let discords = ask(0, other, |_, _, _| {});
            assert_eq!(ask(BOTH, other, |_, _, _| {}), discords, "what for {other} is as Discord says");
        }
        assert_eq!(ask(BOTH, 0, |a, _, _| a[EXTERNAL] = 1), 2, "a reaction still needs Nitro");
        assert_eq!(ask(BOTH, 0, HERE), 0xff, "this server's emoji in a reaction");
    }

    thread_local! {
        static SEEN: RefCell<Vec<(Asking, Emoji, bool)>> = const { RefCell::new(Vec::new()) };
        static ANSWER: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    static DISCORDS_EMOJI: [u8; EMOJI_SIZE] = { let mut e = [0x77u8; EMOJI_SIZE]; e[AVAILABLE] = 0; e };
    /// Records what it was given (and whether the record was Discord's own) and answers `ANSWER`.
    unsafe extern "C-unwind" fn recorder(asking: *const u8, _: u64, _: u64, _: u64, emoji: *const u8) -> u32 {
        let a: Asking = unsafe { *(asking as *const Asking) };
        let e: Emoji = unsafe { *(emoji as *const Emoji) };
        SEEN.with_borrow_mut(|s| s.push((a, e, std::ptr::eq(emoji, DISCORDS_EMOJI.as_ptr()))));
        ANSWER.get()
    }
    fn given(flags: u8, what_for: u8, answer: u32) -> (u32, (Asking, Emoji, bool)) {
        let mut a = [0x55u8; ASKING_SIZE];
        a[WHAT_FOR] = what_for;
        ANSWER.set(answer);
        SEEN.with_borrow_mut(|s| s.clear());
        let got = unsafe { may_use(recorder, flags, a.as_ptr(), 0, 0, 0, DISCORDS_EMOJI.as_ptr()) };
        let seen = SEEN.with_borrow_mut(std::mem::take);
        assert_eq!(seen.len(), 1, "Discord is asked once");
        (got, seen[0])
    }

    #[test]
    fn discord_is_asked_once_with_exactly_vencords_changes() {
        let mut theirs = [0x55u8; ASKING_SIZE];
        theirs[WHAT_FOR] = CHAT;
        // Off: Discord's own record and answer, also its 0xffffffff for "usable".
        assert_eq!(given(0, CHAT, 0xffff_ffff), (0xffff_ffff, (theirs, DISCORDS_EMOJI, true)));
        assert_eq!(given(0, CHAT, 4).0, 4);
        // The bypass, in chat: +0x19..+0x1b set, the record copied only where Discord reads it, available.
        let (_, (a, e, own)) = given(BOTH, CHAT, 0xff);
        let mut lifted = theirs;
        (lifted[EXTERNAL], lifted[NITRO_EVERYWHERE], lifted[NITRO_ANIMATED]) = (1, 1, 1);
        assert_eq!(a, lifted);
        assert!(!own);
        for (i, b) in e.iter().enumerate() {
            let want = if i == AVAILABLE { 1 } else if READ.contains(&i) { 0x77 } else { 0 };
            assert_eq!(*b, want, "record byte {i:#x}");
        }
        // Not for chat, or no bypass: Discord's own record and asking.
        for (flags, what_for) in [(BOTH, 0), (BOTH, 1), (BOTH, 9), (UNLOCK_ROLE_SUBSCRIPTIONS, CHAT)] {
            let (_, (a, _, own)) = given(flags, what_for, 2);
            assert!(own && a[EXTERNAL] == 0x55 && a[WHAT_FOR] == what_for, "flags {flags} what for {what_for}");
        }
        // Role subscriptions: 4/5 only, by the low byte.
        for (answer, want) in [(4, 0xff), (5, 0xff), (0x104, 0xff), (0, 0), (1, 1), (2, 2), (3, 3), (0xffff_ffff, 0xffff_ffff)] {
            assert_eq!(given(UNLOCK_ROLE_SUBSCRIPTIONS, 0, answer).0, want, "answer {answer:#x}");
        }
    }

    #[test]
    fn the_research_switch_takes_nitro_away_and_the_bypass_gives_it_back() {
        let (got, (a, _, own)) = given(NO_NITRO, 0, 2);
        assert_eq!((got, a[NITRO_EVERYWHERE], a[NITRO_ANIMATED], a[EXTERNAL], own), (2, 0, 0, 0x55, true));
        assert_eq!(given(NO_NITRO, 0, 4).0, 4, "FakeNitro off: a subscription emoji stays locked");
        let (_, (a, _, own)) = given(NO_NITRO | BOTH, CHAT, 2);
        assert_eq!((a[NITRO_EVERYWHERE], a[NITRO_ANIMATED], own), (1, 1, false));
        assert_eq!(ask(NO_NITRO, CHAT, |a, _, _| { a[EXTERNAL] = 1; a[NITRO_EVERYWHERE] = 1 }), 2, "as without Nitro");
    }

    /// A pane as Discord lays it out, as far as the hook reads it.
    fn pane(picker: u64, kind: u64, what_for: u8) -> Vec<u8> {
        let mut p = vec![0u8; 0x1100];
        p[PICKER..PICKER + 8].copy_from_slice(&picker.to_le_bytes());
        p[KIND..KIND + 8].copy_from_slice(&kind.to_le_bytes());
        p[PICKER_WHAT_FOR] = what_for;
        p
    }
    thread_local! { static ASKED_FOR: std::cell::Cell<Option<(usize, usize)>> = const { std::cell::Cell::new(None) }; }
    unsafe extern "C-unwind" fn context(pane: *mut u8, picker: *mut u8) -> Pair { ASKED_FOR.set(Some((pane as usize, picker as usize))); Pair(1, 777) }
    unsafe extern "C-unwind" fn no_context(_: *mut u8, _: *mut u8) -> Pair { Pair(0, 0) }
    fn read(p: &[u8]) -> (u8, u64, u64) {
        (p[PICKER_WHAT_FOR], u64::from_le_bytes(p[SERVER_TAG..SERVER_TAG + 8].try_into().unwrap()), u64::from_le_bytes(p[SERVER_ID..SERVER_ID + 8].try_into().unwrap()))
    }

    #[test]
    fn the_poll_picker_asks_as_for_polls_with_the_bypass() {
        let mut p = pane(0, POLL_KIND, UNSET);
        unsafe { ask_as_poll(BOTH, p.as_mut_ptr(), context) };
        assert_eq!(read(&p), (POLLS, 1, 777), "POLLS, for the server Discord would have asked about");
        let at = p.as_ptr() as usize;
        assert_eq!(ASKED_FOR.get(), Some((at, at + PICKER)), "asked as Discord asks: (pane, its picker)");
        // Nothing else: the bypass off, another picker, none open, already set, no server.
        for (flags, picker, kind, what_for, f) in [
            (UNLOCK_ROLE_SUBSCRIPTIONS, 0, POLL_KIND, UNSET, context as Context),
            (0, 0, POLL_KIND, UNSET, context),
            (BOTH, 0, 0, UNSET, context),
            (BOTH, 0, 1, UNSET, context),
            (BOTH, NO_PICKER, POLL_KIND, UNSET, context),
            (BOTH, 0, POLL_KIND, 1, context),
            (BOTH, 0, POLL_KIND, UNSET, no_context),
        ] {
            let mut p = pane(picker, kind, what_for);
            unsafe { ask_as_poll(flags, p.as_mut_ptr(), f) };
            assert_eq!(read(&p), (what_for, 0, 0), "flags {flags} picker {picker} kind {kind} what for {what_for}");
        }
    }

    #[test]
    fn polls_stay_locked_as_in_vencord() {
        // What "may use" answers once the poll picker asks with POLLS: Discord's own, like a reaction.
        assert_eq!(ask(BOTH, POLLS, |a, _, _| a[EXTERNAL] = 1), 2, "another server's emoji needs Nitro");
        assert_eq!(ask(BOTH, POLLS, HERE), 0xff, "this server's is usable");
        assert_eq!(ask(BOTH, POLLS, |_, _, _| {}), ask(0, CHAT, |_, _, _| {}), "as chat is without FakeNitro");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of
    /// stable 2.0.102170.
    #[test]
    #[ignore]
    fn these_are_the_functions_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let all = |m: &vinny_hook::macho::MachO| [check(m, [MAY_USE]), check(m, MEANING), check(m, [POLL_OPENER, CONTEXT]), check(m, POLL_MEANING)];
        assert_eq!(all(&m), [Ok(()), Ok(()), Ok(()), Ok(())]);
        let text = m.section("__TEXT", "__text").unwrap();
        for at in std::iter::once(MAY_USE).chain(MEANING).chain([POLL_OPENER, CONTEXT]).chain(POLL_MEANING).map(|r| r.0 + 8) {
            let mut other = file.clone();
            other[(text.offset + m.text_base + at - text.addr) as usize] ^= 1;
            let other = vinny_hook::macho::MachO::parse(&other).unwrap();
            assert_eq!(all(&other).iter().filter(|r| r.is_err()).count(), 1, "one changed bit at +{at:#x} is refused");
        }
    }
}
