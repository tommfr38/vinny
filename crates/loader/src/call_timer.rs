//! How long you have been in a call, in the voice panel, and how long others have, on the card
//! their row in a voice channel shows (Vencord's CallTimer).
//!
//! Research: `vault/Research/Call Plugins - Timer.md`.
//!
//! Stable 2.0.102170 [V]:
//! - A voice state in Discord's cache keeps the server's `connected_at`, so the time is right for a
//!   call that began before the plugin did.
//! - [`PROPS`] gathers what the voice panel shows, right before [`PANEL`] draws it. Vinny works out
//!   the time in the first, where the session, the window and the app are at hand, and adds a line
//!   in the second, under the channel's.
//! - [`FACTS`] and [`CARD`] are the same pair for the card; both run inside [`HOST`].
//! - [`WHAT`] answers what someone does in a voice channel. Nothing means no card, so while the
//!   card's option is on "nothing" becomes an empty answer for people whose start is known.
//! - [`ELAPSED`] is Discord's own clock of whole seconds. It draws the view that asked again when
//!   the second changes, and stops when that view no longer asks. Vinny has no timer of its own.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use vinny::plugins::call_timer::format_duration;
use vinny_hook::inline::safe_read;

use crate::composer::themed;
use crate::emoji_facts::{word, Location, Lock, Locked, Unlock, LOCK, UNLOCK};
use crate::hidden_channels::voice_states;
use crate::message_row::{self as row, f, Range};
use crate::translation_row::{string, STRING};
use crate::ui;

/// `(_, session, channel, .., window, app)`, the last two on the stack. Probed.
const PROPS: Range = (0x40b76b4, 0x40b8088, 0x9e0e8ba7c60ab648);
/// Draws the voice panel. Probed at [`PANEL_AT`], where x0 is the box with the status and the channel.
const PANEL: Range = (0x7a612d0, 0x7a62aa0, 0x9c82d6ff4a8e4af3);
const PANEL_AT: u64 = 0x7a61e70;
/// `(window, app)`: the layer the card is in. Probed.
const HOST: Range = (0x3f4ba98, 0x3f4da44, 0x07b3423a25356cc5);
/// `(&[user, server, channel], session, app)`: what the card shows. Probed.
const FACTS: Range = (0x7944778, 0x794536c, 0x862e59a94034de3b);
/// Draws the card. Probed at [`CARD_AT`], where x0 is the card, still empty.
const CARD: Range = (0x796684c, 0x7969180, 0x8fe1c4b76879beda);
const CARD_AT: u64 = 0x7967e50;
/// `(cache, server, channel, user, streams, _, _) -> `[`Doing`]. Replaced.
const WHAT: Range = (0xa9121c0, 0xa912580, 0xb78e142465b72409);
/// Relied on: calls [`WHAT`] with the cache locked, for every place that asks whether there is a card.
const ASKS: Range = (0x7966594, 0x796684c, 0xaccdc0ec5c7fdbfe);
/// `(session, &element id, start in ms, paused, window, app) -> (has, seconds)`.
const ELAPSED: Range = (0x7e7621c, 0x7e76348, 0xb9169e3442ffb7c3);
/// `(session) -> &client`.
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// Relied on through [`voice_states`].
const VOICE_USERS: Range = (0xe164e58, 0xe1651b0, 0x5168f280ebc7bc75);

/// Boxes. Each takes one and gives it back; [`NEW`] makes one.
const NEW: Range = (0x9cec8a0, 0x9cec99c, 0x5f033a997332c4b7);
const CHILD: Range = (0x79abc4c, 0x79abccc, 0x9b820361b6fdb49b);
/// `(box, &shared string moved in)`.
const TEXT: Range = (0x79abe30, 0x79abed8, 0x501c16ad339b20d4);
/// `(box, one of Discord's text styles, 1)`.
const TEXT_STYLE: Range = (0x7a75644, 0x7a7582c, 0x12972979e2cfa48d);
const COLOUR: Range = (0x79fa3d0, 0x79fa42c, 0x7f088057d7c4d456);
/// Digits of one width.
const TABULAR: Range = (0x7a76484, 0x7a765b4, 0xc9d0f444277de08c);
const HIDDEN: Range = (0x7a75aa8, 0x7a75b04, 0x0aad7c297b01d0aa);
const ONE_LINE: Range = (0x7a75300, 0x7a75350, 0x35a69640a74974ea);
const ELLIPSIS: Range = (0x7a7592c, 0x7a759bc, 0xd3dd7a9eb67c6276);
/// `(box, px)`.
const HEIGHT: Range = (0x79fb55c, 0x79fb5bc, 0x009b563ab882f207);
const PADDING_TOP: Range = (0x79fa6d8, 0x79fa738, 0xeb06af7bfa4ec6f5);
const PADDING_SIDES: Range = (0x79fa738, 0x79fa79c, 0xacee0dd8e69ca44a);
/// `(key) -> zoom` and `(key) -> density`, with the keys the panel and the card use.
const ZOOM: Range = (0xa73df64, 0xa73df94, 0x28914284f2fe2743);
const DENSITY: Range = (0x9c68880, 0x9c688b0, 0x537fd2368741fd33);
const PANEL_ZOOM: u64 = 0x1a21ef48;
const CARD_ZOOM: u64 = 0x1a214ad0;
const CARD_DENSITY: u64 = 0x1a219e48;

const GUARDS: [Range; 26] = [PROPS, PANEL, HOST, FACTS, CARD, WHAT, ASKS, ELAPSED, CLIENT_REF, VOICE_USERS, LOCK, UNLOCK, STRING,
    NEW, CHILD, TEXT, TEXT_STYLE, COLOUR, TABULAR, HIDDEN, ONE_LINE, ELLIPSIS, HEIGHT, PADDING_TOP, PADDING_SIDES, ZOOM];

/// In the locked cache: who is signed in (2: nobody), and their id.
const ME: u64 = 0x3870;
const MY_ID: u64 = 0x3898;
/// In a voice state: whether `connected_at` is there, that in seconds, and whose state it is.
const SINCE_IS: usize = 0x20;
const SINCE: usize = 0x28;
const STATE_USER: usize = 0x48;
/// From a probe's registers to the stack as the probed function got it.
const STACK: u64 = 0xd0;

/// The text style of the channel's line (12/16, medium), the height of its box, and the card's 16/20.
const LINE_STYLE: u32 = 0xd;
const LINE_HEIGHT: f32 = 18.0;
const CARD_STYLE: u32 = 0x12;
/// The padding of the card's header by density.
const TOP: [f32; 3] = [10.0, 12.0, 16.0];
const SIDES: [f32; 3] = [12.0, 16.0, 20.0];

pub static ON: AtomicBool = AtomicBool::new(false);
pub static HUMAN: AtomicBool = AtomicBool::new(false);
pub static CARD_ON: AtomicBool = AtomicBool::new(false);
static WHAT_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Discord's App, from the last panel or card.
static APP: AtomicU64 = AtomicU64::new(0);
static HERE: Location = Location::of(b"vinny/call_timer.rs\0");

thread_local! {
    /// The line the panel, and the card, being drawn gets.
    static PANEL_LINE: RefCell<Option<String>> = const { RefCell::new(None) };
    static CARD_LINE: RefCell<Option<String>> = const { RefCell::new(None) };
    static WINDOW: Cell<u64> = const { Cell::new(0) };
    /// A call of yours the server gave no start for: you, the channel, and when Vinny first saw it.
    static FIRST_SEEN: Cell<(u64, u64, u64)> = const { Cell::new((0, 0, 0)) };
}

/// The plugin or one of its options was switched. Any thread.
pub fn set(setting: &AtomicBool, on: bool) {
    if setting.swap(on, Ordering::Relaxed) != on { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}
fn on(setting: &AtomicBool) -> bool { setting.load(Ordering::Relaxed) }
fn cards() -> bool { on(&ON) && on(&CARD_ON) }

/// Vinny's part of a hook: a panic is logged once and leaves Discord's part as it was.
fn careful<T>(part: impl FnOnce() -> Option<T>) -> Option<T> {
    catch_unwind(AssertUnwindSafe(part)).unwrap_or_else(|_| {
        static PANICKED: std::sync::Once = std::sync::Once::new();
        PANICKED.call_once(|| crate::log("CallTimer: failed on a time; it isn't shown"));
        None
    })
}

fn read(at: u64) -> Option<u64> { word(&safe_read(at, 8)?, 0) }

/// Whose voice state this is, and since when they are connected, in ms.
fn state_of(state: &[u8]) -> Option<(u64, Option<u64>)> {
    let since = if word(state, SINCE_IS)? == 1 { word(state, SINCE)? } else { 0 };
    // Vencord takes 0 for none too. Below 0 or absurd: none.
    Some((word(state, STATE_USER)?, since.checked_mul(1000).filter(|ms| *ms != 0 && *ms < 1 << 53)))
}

/// Since when `user` is connected to `channel`, in ms. `cache` is locked.
unsafe fn since(cache: u64, channel: u64, user: u64) -> Option<u64> {
    voice_states(cache, channel, |states| states.iter().filter_map(|at| state_of(&safe_read(*at, STATE_USER + 8)?)).find(|s| s.0 == user)?.1)
}

/// `look` with the locked cache of a session. The lock is given back before this returns.
unsafe fn in_cache<T>(session: u64, look: impl FnOnce(u64) -> Option<T>) -> Option<T> {
    let client = f::<unsafe extern "C-unwind" fn(u64) -> u64>(CLIENT_REF)(session);
    let cache = crate::cached_messages::cache_of(client)?;
    let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
    look(locked.cache())
}

/// The start of your own call: the server's, else when Vinny first saw it, as Vencord does.
/// shortcut: leaving and joining the same channel keeps the first time if the server never sends one; follow VOICE_STATE_UPDATE if that turns out to happen.
fn own_start(server: Option<u64>, me: u64, channel: u64, now: u64) -> u64 {
    FIRST_SEEN.with(|first| match (server, first.get()) {
        (Some(ms), _) => { first.set((0, 0, 0)); ms }
        (None, (m, c, at)) if (m, c) == (me, channel) && at != 0 => at,
        (None, _) => { first.set((me, channel, now)); now }
    })
}

/// gpui's `ElementId::NamedInteger`: a name that lives as long as the program, and a number.
#[repr(C)]
struct ElementId { kind: u64, number: u64, name_kind: u64, name: *const u8, len: usize }
const NAMED_INTEGER: u64 = 5;
const STATIC: u64 = 0x18;

/// An optional number in x0 and x1.
#[repr(C)]
struct Seconds { some: u64, value: u64 }

/// The time since `start`, as text; the view being drawn is drawn again when it changes.
unsafe fn elapsed(session: u64, name: &'static str, number: u64, start: u64, window: u64, app: u64) -> String {
    type Elapsed = unsafe extern "C-unwind" fn(u64, *const ElementId, u64, u32, u64, u64) -> Seconds;
    let id = ElementId { kind: NAMED_INTEGER, number, name_kind: STATIC, name: name.as_ptr(), len: name.len() };
    let s = f::<Elapsed>(ELAPSED)(session, &id, start, 0, window, app);
    // A start ahead of this computer's clock counts as now.
    format_duration(if s.some & 1 != 0 && s.value < 1 << 40 { s.value } else { 0 }, on(&HUMAN))
}

type Regs = *const [u64; 9];

/// The panel is about to be drawn.
extern "C" fn props(_: u64, regs: Regs) {
    let line = careful(|| unsafe {
        let [_, session, channel, ..] = *regs;
        let (window, app) = (read(regs as u64 + STACK)?, read(regs as u64 + STACK + 8)?);
        APP.store(app, Ordering::Relaxed);
        if !on(&ON) { return None; }
        let (me, server) = in_cache(session, |cache| {
            if read(cache + ME)? == 2 { return None; }
            let me = read(cache + MY_ID)?;
            Some((me, since(cache, channel, me)))
        })?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
        Some(elapsed(session, "vinny-call-timer", channel, own_start(server, me, channel, now), window, app))
    });
    PANEL_LINE.set(line);
}

/// What the card shows is being gathered.
extern "C" fn facts(_: u64, regs: Regs) {
    let line = careful(|| unsafe {
        let [who, session, app, ..] = *regs;
        APP.store(app, Ordering::Relaxed);
        let window = WINDOW.get();
        if !cards() || window == 0 { return None; }
        let who = safe_read(who, 0x18)?;
        let (user, channel) = (word(&who, 0)?, word(&who, 0x10)?);
        let start = in_cache(session, |cache| since(cache, channel, user))?;
        Some(format!("In voice for {}", elapsed(session, "vinny-call-timer-card", user, start, window, app)))
    });
    CARD_LINE.set(line);
}

extern "C" fn host(_: u64, regs: Regs) { WINDOW.set(unsafe { (*regs)[0] }); }

type Step = unsafe extern "C-unwind" fn(u64) -> u64;
type Sized = unsafe extern "C-unwind" fn(u64, f32) -> u64;

/// A box with `text`, in the colour and digits of the timer.
unsafe fn line(node: u64, style: u32, text: &str) -> u64 {
    let node = f::<unsafe extern "C-unwind" fn(u64, u32, u32) -> u64>(TEXT_STYLE)(node, style, 1);
    let c = themed("text-voice-connected", ui::Color(0.39, 0.5, 0.45, 1.0));
    let node = f::<unsafe extern "C-unwind" fn(u64, *const [f32; 4]) -> u64>(COLOUR)(node, &[c.0, c.1, c.2, c.3]);
    let node = f::<Step>(TABULAR)(node);
    f::<unsafe extern "C-unwind" fn(u64, *const [u64; 3]) -> u64>(TEXT)(node, &string(text))
}

unsafe fn zoom(key: u64) -> f32 { f::<unsafe extern "C-unwind" fn(u64) -> f32>(ZOOM)(at(key)) }
fn at(offset: u64) -> u64 { unsafe { f::<u64>((offset, 0, 0)) } }

/// Puts what `make` makes into the box in x0, and gives the probed code that box.
unsafe fn add(regs: Regs, make: impl FnOnce() -> u64) {
    careful(|| {
        let child = make();
        let node = regs.cast_mut().cast::<u64>();
        node.write(f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(CHILD)(node.read(), child));
        Some(())
    });
}

extern "C" fn panel(_: u64, regs: Regs) {
    let Some(text) = PANEL_LINE.take() else { return };
    unsafe { add(regs, || {
        let mut node = f::<Sized>(HEIGHT)(f::<unsafe extern "C-unwind" fn() -> u64>(NEW)(), LINE_HEIGHT * zoom(PANEL_ZOOM));
        for step in [HIDDEN, ONE_LINE, ELLIPSIS] { node = f::<Step>(step)(node); }
        line(node, LINE_STYLE, &text)
    }) }
}

extern "C" fn card(_: u64, regs: Regs) {
    let Some(text) = CARD_LINE.take() else { return };
    unsafe { add(regs, || {
        let zoom = zoom(CARD_ZOOM);
        let density = (f::<unsafe extern "C-unwind" fn(u64) -> u32>(DENSITY)(at(CARD_DENSITY)) & 0xff).min(2) as usize;
        let node = f::<Sized>(PADDING_TOP)(f::<unsafe extern "C-unwind" fn() -> u64>(NEW)(), TOP[density] * zoom);
        line(f::<Sized>(PADDING_SIDES)(node, SIDES[density] * zoom), CARD_STYLE, &text)
    }) }
}

/// What someone does in a voice channel: two lists, who and where, and three flags. The first
/// word is [`NOTHING`] if there is nothing to show.
#[repr(C)]
struct Doing { lists: [[u64; 3]; 2], user: u64, server: u64, channel: u64, flags: [u8; 8] }
const NOTHING: u64 = u64::MAX;

/// Someone who does nothing, as Discord has it before it says so: two empty lists.
fn idle(server: u64, channel: u64, user: u64, streams: u64, last: u64) -> Doing {
    Doing { lists: [[0, 8, 0], [0, 16, 0]], user, server, channel, flags: [streams as u8 & 1, 0xff, last as u8, 0, 0, 0, 0, 0] }
}

type What = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64) -> Doing;
unsafe extern "C-unwind" fn what(cache: u64, server: u64, channel: u64, user: u64, streams: u64, a5: u64, a6: u64) -> Doing {
    let original: What = std::mem::transmute(WHAT_ORIGINAL.load(Ordering::Relaxed) as usize);
    let doing = original(cache, server, channel, user, streams, a5, a6);
    if doing.lists[0][0] != NOTHING || !cards() || careful(|| since(cache, channel, user)).is_none() { return doing; }
    idle(server, channel, user, streams, a6)
}

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &GUARDS)?;
    row::prepare(m, slide, &[DENSITY])?;
    let probes: [(u64, extern "C" fn(u64, Regs)); 5] = [(PROPS.0, props), (PANEL_AT, panel), (HOST.0, host), (FACTS.0, facts), (CARD_AT, card)];
    for at in probes.iter().map(|p| p.0).chain([WHAT.0]) { vinny_hook::points::hookable(m, m.text_base + at)?; }
    let address = |at: u64| (m.text_base + slide + at) as usize;
    unsafe {
        let hook = vinny_hook::inline::install(address(WHAT.0), what as *const () as usize)?;
        WHAT_ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
        for (at, seen) in probes { std::mem::forget(vinny_hook::inline::probe(address(at), 0, seen)?); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_says_whose_it_is_and_since_when() {
        let state = |is: u64, since: u64| {
            let mut b = vec![0u8; 0x50];
            for (at, v) in [(SINCE_IS, is), (SINCE, since), (STATE_USER, 7)] { b[at..at + 8].copy_from_slice(&v.to_le_bytes()); }
            state_of(&b)
        };
        assert_eq!(state(1, 1_700_000_000), Some((7, Some(1_700_000_000_000))));
        assert_eq!([state(0, 5), state(1, 0), state(1, u64::MAX)], [Some((7, None)); 3]);
        assert_eq!(state_of(&[0; 8]), None);
    }

    #[test]
    fn your_call_counts_from_the_server_or_from_when_it_was_first_seen() {
        assert_eq!(own_start(None, 1, 2, 100), 100);
        assert_eq!(own_start(None, 1, 2, 900), 100);
        assert_eq!(own_start(None, 1, 3, 950), 950, "another channel");
        assert_eq!(own_start(Some(40), 1, 3, 999), 40);
        assert_eq!(own_start(None, 1, 3, 1000), 1000, "the server's start ended the old count");
    }

    #[test]
    fn what_discord_reads_is_laid_out_as_it_wants_it() {
        assert_eq!((size_of::<Doing>(), std::mem::offset_of!(Doing, user), std::mem::offset_of!(Doing, flags)), (0x50, 0x30, 0x48));
        assert_eq!((size_of::<ElementId>(), std::mem::offset_of!(ElementId, name)), (0x28, 0x18));
        let d = idle(1, 2, 3, 1, 1);
        assert_eq!((d.user, d.server, d.channel, &d.flags[..3]), (3, 1, 2, &[1, 0xff, 1][..]));
        assert_ne!(d.lists[0][0], NOTHING);
    }

    /// `cargo test -p vinny-loader -- --ignored call_timer`: against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS.into_iter().chain([DENSITY]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for at in [PROPS.0, PANEL_AT, HOST.0, FACTS.0, CARD_AT, WHAT.0] { vinny_hook::points::hookable(&m, m.text_base + at).unwrap_or_else(|e| panic!("+{at:#x}: {e}")); }

        let text = m.section("__TEXT", "__text").unwrap();
        let word = |at: u64| {
            let off = (text.offset as u64 + at + m.text_base - text.addr) as usize;
            u32::from_le_bytes(m.data[off..off + 4].try_into().unwrap())
        };
        let bl = |at: u64, to: u64| 0x9400_0000 | ((to.wrapping_sub(at) / 4) as u32 & 0x3ff_ffff);
        // The channel's line goes in, then `mov x1, x0`: x0 is the box with both lines.
        assert_eq!([word(PANEL_AT - 4), word(PANEL_AT), word(PANEL_AT + 8)], [bl(PANEL_AT - 4, CHILD.0), 0xaa00_03e1, bl(PANEL_AT + 8, CHILD.0)]);
        // `mov x23, x0`: the card.
        assert_eq!(word(CARD_AT), 0xaa00_03f7);
        // No branch lands inside the 16 bytes that are replaced.
        for (range, probed) in [(PANEL, PANEL_AT), (CARD, CARD_AT)] {
            for at in (range.0..range.1).step_by(4) {
                let i = word(at);
                let signed = |v: u32, bits: u32| (((v << (32 - bits)) as i32) >> (32 - bits)) as i64 * 4;
                let to = if i & 0x7c00_0000 == 0x1400_0000 { signed(i & 0x3ff_ffff, 26) }
                    else if i & 0xff00_0000 == 0x5400_0000 || i & 0x7e00_0000 == 0x3400_0000 { signed(i >> 5 & 0x7_ffff, 19) }
                    else if i & 0x7e00_0000 == 0x3600_0000 { signed(i >> 5 & 0x3fff, 14) }
                    else { continue };
                let to = at.wrapping_add_signed(to);
                assert!(!(probed + 4..probed + 16).contains(&to), "+{at:#x} jumps to +{to:#x}");
            }
        }
    }
}
