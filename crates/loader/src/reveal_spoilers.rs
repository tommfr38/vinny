//! RevealAllSpoilers: Cmd+click on a spoiler opens every text spoiler in its message,
//! Cmd+Shift+click every one in the chat (Vencord's RevealAllSpoilers).
//!
//! Research: `vault/Research/RevealAllSpoilers.md`.
//!
//! Stable 2.0.102170: a click on a spoiler in a message's text is a `MessagesMsg` delivered to the
//! chat (`hover_bar.rs`, `deliver`) [L]: word 1 the variant, word 2 the message's id, then a u16,
//! the spoiler's number in the message from 0 [L]. The chat puts (id, number) in a set of opened
//! ones, or takes it out if it is there, and has the message's row drawn again (`+0x3c7d8fc`) [L]:
//! a number no spoiler has changes nothing on screen, and a message without a row is passed over
//! [V]. So Vinny delivers Discord's own message again with the other numbers. It would close the
//! ones already open, so `+0x3c7d8fc` is replaced and leaves those alone while Vinny asks.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

/// `(chat, message, number, cx)`: opens or closes a spoiler. Hooked.
const FLIP: Range = (0x3c7d8fc, 0x3c7d9cc, 0xd05545266611c31c);
/// Relied on: the chat's handler (reads the id at +0x10 and the u16 at +0x18), its way to the set,
/// the set's insert and remove (its layout), and the redraw of the rows.
const GUARDS: [Range; 7] = [
    FLIP,
    (0x3d2a910, 0x3d2dabc, 0xca73d030dc9f85fe),
    (0x3a07674, 0x3a077d4, 0xb80b663f5cce7a39),
    (0x38e8bf4, 0x38e8d1c, 0x88175494d2bf7c69),
    (0x69cc99c, 0x69ccb5c, 0x04431034be77f09a),
    (0x37b58dc, 0x37b59d8, 0xb42409123f3a8ce4),
    (0x3c2144c, 0x3c21674, 0x30e01138f2d1eb4a),
];
/// The variant of a click on a spoiler.
pub const REVEAL: u64 = 0x8000_0000_0000_0002;
/// The longest message is 4000 characters and a spoiler takes 5.
const MOST: usize = 800;

/// The chat's state in the chat, and the set in it: a hashbrown table of 16-byte (u64, u16),
/// its control bytes' address and its bucket mask first.
const STATE: usize = 0x1aa0;
const OPENED: usize = 0x10c8;

/// What the replaced [`FLIP`] does on this thread.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    /// Discord's own.
    Discord,
    /// Changes nothing, only answers with [`Mode::Is`].
    Ask,
    Is { open: bool },
    /// Opens a closed one and leaves an open one.
    Open,
}
thread_local! { static MODE: Cell<Mode> = const { Cell::new(Mode::Discord) }; }

static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static KNOWN: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);
/// The channel the last message was found in.
static NEAR: AtomicU64 = AtomicU64::new(0);

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

/// At least as many as the message has spoilers: pairs of `||` in its JSON (its text, a forwarded
/// one's, its embeds'). Those in code count too, which does no harm.
fn at_most(json: &str) -> u16 { (json.matches("||").count() / 2).min(MOST) as u16 }

/// The messages to open spoilers in, each with [`at_most`]. Main thread, in a click: nobody holds
/// the cache's lock there (QuickReply reads it in a key press the same way).
fn wanted(message: u64, chat: bool) -> Option<Vec<(u64, u16)>> {
    let near = NEAR.load(Ordering::Relaxed);
    crate::forget::with_client(crate::gateway::screen_account().unwrap_or(0), near, |client| {
        let client = client as u64;
        let (channel, json) = crate::cached_messages::message(client, near, true, message)?;
        NEAR.store(channel, Ordering::Relaxed);
        if !chat { return Some(vec![(message, at_most(&json))]); }
        let count = |id| crate::cached_messages::message(client, channel, false, id).map(|(_, json)| (id, at_most(&json)));
        Some(crate::cached_messages::loaded(client, channel)?.into_iter().filter_map(count).filter(|m| m.1 > 0).collect())
    })?
}

/// Whether the set whose table is at `table` has this spoiler.
unsafe fn has(table: *const u64, message: u64, number: u16) -> bool { unsafe {
    let (control, mask) = (table.read() as *const u8, table.add(1).read() as usize);
    (0..=mask).any(|i| {
        let entry = control.sub(16 * (i + 1));
        control.add(i).read() < 0x80 && (entry as *const u64).read() == message && (entry.add(8) as *const u16).read() == number
    })
} }

type Flip = unsafe extern "C-unwind" fn(*const u8, u64, u64, u64);

unsafe extern "C-unwind" fn flip(chat: *const u8, message: u64, number: u64, cx: u64) {
    let mode = MODE.get();
    if mode != Mode::Discord {
        let open = unsafe { has((chat.add(STATE) as *const *const u8).read().add(OPENED) as *const u64, message, number as u16) };
        if mode != Mode::Open { return MODE.set(Mode::Is { open }); }
        if open { return; }
    }
    let original: Flip = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(chat, message, number, cx) }
}

/// Runs `f` with [`FLIP`] in `mode`; the mode it ended in.
fn during(mode: Mode, f: impl FnOnce()) -> Mode {
    struct Back;
    impl Drop for Back { fn drop(&mut self) { MODE.set(Mode::Discord); } }
    let _back = Back;
    MODE.set(mode);
    f();
    MODE.get()
}

/// Delivers `data` once per spoiler in `messages`, then leaves it as it was.
unsafe fn each(data: *mut u64, messages: &[(u64, u16)], send: impl Fn()) { unsafe {
    let (id, number) = (data.add(2), data.add(3) as *mut u16);
    let clicked = (id.read(), number.read());
    for &(message, count) in messages {
        for n in (0..count).filter(|&n| (message, n) != clicked) {
            id.write(message);
            number.write(n);
            send();
        }
    }
    id.write(clicked.0);
    number.write(clicked.1);
} }

/// The modifier keys of the click being handled (its release, as in a browser). Main thread.
fn held() -> usize {
    use objc2::{class, msg_send, runtime::AnyObject};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let event: *mut AnyObject = if app.is_null() { app } else { msg_send![&*app, currentEvent] };
        if event.is_null() { 0 } else { msg_send![&*event, modifierFlags] }
    }
}

/// The chat is about to get the `MessagesMsg` at `data`. If it is a click on a spoiler with Cmd
/// held, delivers the others first; `send` delivers what is at `data`. The clicked one is the
/// caller's. An open spoiler takes no click [L]; should one come, nothing more is opened.
/// Main thread.
pub unsafe fn clicked(data: *mut u64, send: impl Fn()) {
    if !ON.load(Ordering::Relaxed) || !KNOWN.load(Ordering::Relaxed) || unsafe { data.add(1).read() } != REVEAL { return; }
    let flags = held();
    if flags & 1 << 20 == 0 { return; }
    if during(Mode::Ask, &send) != (Mode::Is { open: false }) { return; }
    let id = unsafe { data.add(2).read() };
    match std::panic::catch_unwind(|| wanted(id, flags & 1 << 17 != 0)).ok().flatten() {
        Some(messages) => { during(Mode::Open, || unsafe { each(data, &messages, send) }); }
        None => crate::log("RevealAllSpoilers: Discord hasn't this message loaded; only the clicked spoiler opens"),
    }
}

/// Hooks [`FLIP`]; `hover_bar.rs` calls [`clicked`]. Runs before Discord's main, like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    if !crate::hover_bar::HOOKED.load(Ordering::Relaxed) { return Err("the chat's messages aren't hooked".into()); }
    if !crate::cached_messages::found() { return Err("Discord's loaded messages can't be read".into()); }
    vinny_hook::points::hookable(m, m.text_base + FLIP.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + FLIP.0) as usize, flip as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    KNOWN.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn every_pair_counts_and_a_lone_one_does_not() {
        assert_eq!(at_most(r#"{"content":"no | bars"}"#), 0);
        assert_eq!(at_most(r#"{"content":"||a|| b ||c|| ||"}"#), 2);
        assert_eq!(at_most(&"||a||".repeat(5000)), MOST as u16);
    }

    #[test]
    fn each_other_spoiler_is_sent_once_and_the_click_is_left_as_it_was() {
        // The u16 is the low half of a word whose rest is Discord's.
        let mut data = [171, REVEAL, 7, 0xabcd_0001];
        let at = data.as_mut_ptr();
        let sent = RefCell::new(vec![]);
        unsafe { each(at, &[(7, 3), (9, 1)], || sent.borrow_mut().push((at.add(2).read(), at.add(3).read()))) };
        assert_eq!(*sent.borrow(), [(7, 0xabcd_0000), (7, 0xabcd_0002), (9, 0xabcd_0000)]);
        assert_eq!(data, [171, REVEAL, 7, 0xabcd_0001]);
    }

    #[test]
    fn only_closed_ones_are_opened_and_discords_own_click_goes_through() {
        static FLIPPED: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C-unwind" fn discords(_: *const u8, message: u64, number: u64, _: u64) { FLIPPED.store(message * 10 + number, Ordering::Relaxed); }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        // Four buckets, last first, then the control bytes: (5, 2) in bucket 1, and a (5, 3) that was removed.
        let mut table = [0u64; 9];
        (table[4], table[5]) = (5, 0xffff_0002);
        (table[6], table[7]) = (5, 3);
        table[8] = u64::from_le_bytes([0x80, 0x11, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        let mut state = vec![0u64; OPENED / 8 + 2];
        (state[OPENED / 8], state[OPENED / 8 + 1]) = (&table[8] as *const u64 as u64, 3);
        let mut chat = vec![0u64; STATE / 8 + 1];
        chat[STATE / 8] = state.as_ptr() as u64;
        let click = |number| { FLIPPED.store(0, Ordering::Relaxed); unsafe { flip(chat.as_ptr() as *const u8, 5, number, 0) } };
        let flipped = || FLIPPED.load(Ordering::Relaxed);
        assert_eq!((during(Mode::Ask, || click(2)), flipped()), (Mode::Is { open: true }, 0));
        assert_eq!((during(Mode::Ask, || click(3)), flipped()), (Mode::Is { open: false }, 0));
        during(Mode::Open, || click(2));
        assert_eq!(flipped(), 0, "an open one stays open");
        during(Mode::Open, || click(3));
        assert_eq!(flipped(), 53);
        click(2);
        assert_eq!(flipped(), 52, "Discord's own click closes it");
    }

    #[test]
    fn off_or_another_message_sends_nothing() {
        let mut data = [171, REVEAL, 7, 0];
        unsafe { clicked(data.as_mut_ptr(), || panic!("off")) };
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + FLIP.0).unwrap();
    }
}
