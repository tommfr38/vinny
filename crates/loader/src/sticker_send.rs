//! FakeNitro's sticker send in the chat box: a sticker you can't send waits
//! above the box when picked, and the message sent with it asks the plugins
//! first (`send_hook.rs`), so FakeNitro can send a link in its place.
//!
//! Stable 2.0.102170 (`vault/Research/FakeNitro Stickers Send.md`). Every
//! sticker picked in the chat box goes through one dispatch, `+0x3c850ec(pane,
//! &item, source, stage, has nonce, nonce, cx)`. With `stage` set it waits above
//! the box ("staged"); else it is sent at once, from Discord's own task, where
//! no plugin is asked. Discord stages when the box has text, files or a sticker
//! already; Vinny also stages a sticker Discord itself wouldn't send (its own
//! answer, without Vinny's picker hooks). A staged sticker is in the client's
//! store under the channel: the send hook peeks at it, and takes it off when
//! a plugin says so, before Discord's own send takes it.
//!
//! An animated sticker Discord wouldn't send goes as a GIF file instead
//! (Vencord's APNG branch): its GIF is started here, when it is picked, so it
//! is ready by the time Enter is pressed (`sticker_file.rs`). Not where you may
//! not attach files: there FakeNitro says why it can't go (Vencord's "Hold on!"),
//! before any GIF, so it is treated as a still one here.
//!
//! Sent at once, as Vencord does: when Discord would have sent the sticker
//! picked at once (an empty box), Vinny stages it and then does what Enter
//! does, through Discord's own submit, so the message passes the send hook like
//! any other. Only the picker's own handler `+0x3c84dd8` has the window submit
//! needs (measured: the window it gets is the one submit gets on Enter, and
//! both `cx` hold the same app and pane). An animated sticker goes at once only
//! if its GIF is made already (picked before); else it waits for Enter. If a
//! plugin asks about a sticker sent at once ([`crate::question`]), it is taken
//! off the box again unless the answer sends it: in Vencord it was never in the box.
//!
//! The dispatch hook is in only with the send hook, Discord's own sticker
//! answer, its file add, and the store's peek and remove all known. It changes nothing while
//! no plugin asks ([`crate::native::STICKER_BYPASS`]): Discord stages and sends
//! as it would without Vinny (D25).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;

use vinny::core::StickerGif;

use crate::native::STICKER_BYPASS;

type Range = (u64, u64, u64);

/// The dispatch, hooked. Nothing PC-relative in its first 16 bytes.
const DISPATCH: Range = (0x3c850ec, 0x3c8522c, 0x49528f14a9dd3324);
/// `(&client, channel; x8 = item or -1)`: a copy of the chat box's staged sticker.
const PEEK: Range = (0xb74766c, 0xb747780, 0x4d63d36c4f84d81e);
/// `(&item)`: frees a copy (it ends in the second, which frees the name).
const DROP_ITEM: Range = (0xb7440d4, 0xb744110, 0x2e8255eb4fa27f29);
const DROP_ITEM_BODY: Range = (0x498b0d0, 0x498b0dc, 0x23059ea3f68689f6);
/// `(&client, channel) -> removed`: takes the staged sticker off, as its ✕ does.
const REMOVE: Range = (0x60a4ba8, 0x60a4c7c, 0x8a1be23a05936810);
/// `(cx) -> &store`: the client in the store at `+0x20`.
const STORE: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);

/// Relied on for what they do, not called: staging (the store under the
/// channel); the take in the text send (what the send hook's peek sees); the
/// message classifier's peek and drop (how a copy is read and freed).
const MEANING: [Range; 3] = [
    (0x3c855e8, 0x3c857c4, 0x68ef22aa59e0d486),
    (0x60a4d88, 0x60a4e90, 0x5620f40da0156187),
    (0xb74a864, 0xb74a8e4, 0x0cd20e3e4b0ab1d3),
];

/// The picker's handler for a pick, hooked: `(pane, &item, source, x3, x4,
/// window, cx)`, from the pane's trait slot `+0x3a01018` (the one a click in
/// the picker takes). Nothing PC-relative in its first 16 bytes.
const PICK: Range = (0x3c84dd8, 0x3c84f34, 0xeb5b96d5c7cb64e5);
/// Discord's submit, what Enter does: `(pane, 1, window, cx)`.
const SUBMIT: Range = (0x3c6ff0c, 0x3c70734, 0x96658ed45f81edaf);
/// Relied on, not called: the trait slot that hands the picker's handler the
/// window (x5) and `cx` (x6); the Enter slot that calls submit with 1.
const PICK_MEANING: [Range; 2] = [
    (0x3a01018, 0x3a01060, 0x6be23d3b95c95611),
    (0x39fb464, 0x39fb474, 0xf94e59b2612c5ddc),
];

/// In the store: the client. In the client: the cache. In the pane: whether it
/// has a channel, and the channel.
const STORE_CLIENT: u64 = 0x20;
const CLIENT_CACHE: u64 = 0x7d8;
const PANE_CHANNEL: u64 = 0x8;
/// In a sticker item: the sticker's id.
const ITEM_ID: usize = 0x18;
/// A peek's "none".
const NONE: u64 = u64::MAX;

/// A copy of a staged sticker (its name `String`, id, a byte), or `NONE` first.
#[repr(C)]
struct Item([u64; 5]);

type Dispatch = unsafe extern "C-unwind" fn(u64, *const u8, u64, u32, u32, u64, u64);

#[derive(Clone, Copy)]
struct Discord {
    peek: unsafe extern "C-unwind" fn(u64, u64) -> Item,
    drop_item: unsafe extern "C-unwind" fn(*mut Item),
    remove: unsafe extern "C-unwind" fn(u64, u64) -> u8,
    store: unsafe extern "C-unwind" fn(u64) -> u64,
}

/// StickerPaste: every pick waits above the box.
static PASTE: AtomicBool = AtomicBool::new(false);

/// The plugin was switched on or off. Any thread.
pub fn set_paste(on: bool) { PASTE.store(on, Ordering::Relaxed); }

static DISCORD: OnceLock<Discord> = OnceLock::new();
/// Discord's dispatch, as moved by the hook.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

type Pick = unsafe extern "C-unwind" fn(u64, *const u8, u64, u64, u64, u64, u64);
type Submit = unsafe extern "C-unwind" fn(u64, u32, u64, u64);
/// Discord's picker handler, as moved by the hook, and its submit.
static PICK_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SUBMIT_AT: AtomicUsize = AtomicUsize::new(0);

/// What the dispatch did in Discord's place during one pick: a sticker Discord
/// would have sent at once, staged instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Forced {
    Nothing,
    Still,
    Animated(StickerGif),
}

thread_local! {
    /// Set while the picker handles a pick (Discord's UI thread); `None` outside one.
    static PICKING: Cell<Option<Forced>> = const { Cell::new(None) };
}

/// What to do once Discord's picker is done with a pick.
#[derive(Debug, PartialEq, Eq)]
enum After {
    /// Nothing Vinny did: Discord's own pick.
    Nothing,
    /// Do what Enter does, so it goes at once, as Discord would have sent it.
    Send,
    /// Its GIF isn't made yet: it waits above the box for Enter.
    WaitForGif,
}

/// Whether a sticker Discord wouldn't send goes as a GIF file: a server's animated (APNG) one,
/// where you may attach files. Without Attach Files FakeNitro says why it can't go (Vencord's
/// "Hold on!") before any GIF, so it is handled as a still one.
fn goes_as_gif(format: u8, standard: bool, attach: bool) -> bool {
    format == crate::sticker_facts::APNG && !standard && attach
}

fn after(forced: Option<Forced>, ready: impl Fn(StickerGif) -> bool) -> After {
    match forced {
        Some(Forced::Still) => After::Send,
        Some(Forced::Animated(gif)) if ready(gif) => After::Send,
        Some(Forced::Animated(_)) => After::WaitForGif,
        Some(Forced::Nothing) | None => After::Nothing,
    }
}

/// Where the client is kept (`&client`, as Discord's own callers pass it) and
/// the cache, from `cx`. `None` if either isn't there.
///
/// # Safety
/// `cx` as Discord passes it on its UI thread.
unsafe fn client_and_cache(discord: &Discord, cx: u64) -> Option<(u64, u64)> {
    let store = unsafe { (discord.store)(cx) };
    if store == 0 { return None; }
    let at = store + STORE_CLIENT;
    let client = unsafe { (at as *const u64).read() };
    if client == 0 { return None; }
    let cache = unsafe { ((client + CLIENT_CACHE) as *const u64).read() };
    (cache != 0).then_some((at, cache))
}

/// The id of the sticker waiting above the chat box in `channel`, if one does
/// and a plugin asks. Also the cache, for its facts.
///
/// # Safety
/// `cx` as the send hook was given it, on Discord's UI thread.
pub unsafe fn staged(cx: u64, channel: u64) -> Option<(u64, u64)> {
    if !crate::native::sticker_facts_wanted() || channel == 0 { return None; }
    let discord = DISCORD.get()?;
    let (client, cache) = unsafe { client_and_cache(discord, cx) }?;
    let mut item = unsafe { (discord.peek)(client, channel) };
    if item.0[0] == NONE { return None; }
    let id = item.0[ITEM_ID / 8];
    unsafe { (discord.drop_item)(&mut item) };
    (id != 0).then_some((id, cache))
}

/// Takes the sticker waiting above the chat box in `channel` off, as its ✕
/// does. `false` if there was none.
///
/// # Safety
/// As [`staged`].
pub unsafe fn unstage(cx: u64, channel: u64) -> bool {
    let Some(discord) = DISCORD.get() else { return false };
    let Some((client, _)) = (unsafe { client_and_cache(discord, cx) }) else { return false };
    unsafe { (discord.remove)(client, channel) & 1 == 1 }
}

/// The sticker picked (`item`) in `pane` if it is one Discord itself wouldn't
/// send: its id and format.
///
/// # Safety
/// The dispatch's own arguments, on Discord's UI thread.
unsafe fn wont_send(discord: &Discord, pane: u64, item: *const u8, cx: u64) -> Option<(u64, crate::sticker_facts::Picked)> {
    if pane == 0 || item.is_null() || unsafe { (pane as *const u64).read() } == 0 { return None; }
    let channel = unsafe { ((pane + PANE_CHANNEL) as *const u64).read() };
    let id = unsafe { (item.add(ITEM_ID) as *const u64).read() };
    let (_, cache) = unsafe { client_and_cache(discord, cx) }?;
    let picked = unsafe { crate::sticker_facts::picked(cache, channel, id) }?;
    (picked.answer != crate::sticker_unlock::SENDABLE).then_some((id, picked))
}

/// # Safety
/// Called by Discord in place of the dispatch, with its arguments.
unsafe extern "C-unwind" fn dispatch(pane: u64, item: *const u8, source: u64, stage: u32, has_nonce: u32, nonce: u64, cx: u64) {
    let original = unsafe { std::mem::transmute::<usize, Dispatch>(ORIGINAL.load(Ordering::Relaxed)) };
    // StickerPaste: staged from the start, so nothing below sends it at once.
    let mut stage = if PASTE.load(Ordering::Relaxed) { 1 } else { stage };
    if crate::native::sticker_unlock() & STICKER_BYPASS != 0
        && let Some(discord) = DISCORD.get()
        && let Some((id, picked)) = unsafe { wont_send(discord, pane, item, cx) }
    {
        let staged_here = stage & 1 == 0;
        stage = 1;
        // An animated one goes as a GIF: start it now (the network is never waited for on this thread).
        // Where you may not attach files it can't, and FakeNitro says so first (no GIF is made).
        let animated = picked.format == crate::sticker_facts::APNG && !picked.standard;
        let as_gif = goes_as_gif(picked.format, picked.standard, picked.attach);
        let gif = StickerGif { id, size: crate::native::sticker_gif_size() };
        if as_gif { crate::sticker_file::make(gif); }
        // Discord would have sent it at once: the picker's hook does what Enter does once the pick is done.
        let at_once = staged_here && PICKING.with(|p| {
            let picking = p.get().is_some();
            if picking { p.set(Some(if as_gif { Forced::Animated(gif) } else { Forced::Still })); }
            picking
        });
        let _ = std::panic::catch_unwind(|| crate::log(&format!(
            "sticker: Discord wouldn't send the sticker picked (kind {}, format {}); {}{}",
            if picked.standard { "pack" } else { "server" }, picked.format,
            match (staged_here, at_once) {
                (_, true) => "Vinny puts it above the box, to send it at once as Discord would have (FakeNitro changes it on the way)",
                (true, false) => "it waits above the box, and FakeNitro sends it when you press Enter",
                (false, _) => "it waits above the box (as Discord puts it there anyway), and FakeNitro sends it when you press Enter",
            },
            match (animated, as_gif) {
                (true, true) => "; it goes as a GIF, which Vinny is making now",
                (true, false) => "; it is animated and you may not attach files here, so it can't go as a GIF (FakeNitro says so)",
                _ => "",
            },
        )));
    }
    // Sent at once a sticker has no text, so nothing to carry SilentMessageToggle's "@silent":
    // through the box and Enter it passes the send hook.
    if stage & 1 == 0 && crate::silent_message::on() && PICKING.with(|p| {
        let picking = p.get().is_some();
        if picking { p.set(Some(Forced::Still)); }
        picking
    }) { stage = 1; }
    unsafe { original(pane, item, source, stage, has_nonce, nonce, cx) }
}

/// # Safety
/// Called by Discord in place of the picker's handler, with its arguments, on
/// its UI thread.
unsafe extern "C-unwind" fn pick(pane: u64, item: *const u8, source: u64, x3: u64, x4: u64, window: u64, cx: u64) {
    let original = unsafe { std::mem::transmute::<usize, Pick>(PICK_ORIGINAL.load(Ordering::Relaxed)) };
    let outer = PICKING.with(|p| p.replace(Some(Forced::Nothing)));
    unsafe { original(pane, item, source, x3, x4, window, cx) };
    let forced = PICKING.with(|p| p.replace(outer));
    match after(forced, crate::sticker_file::ready) {
        After::Nothing => {}
        After::WaitForGif => {
            let _ = std::panic::catch_unwind(|| crate::log("sticker: the animated sticker's GIF isn't made yet, so it waits above the box: press Enter to send it (Vencord waits for it and sends at once)"));
        }
        After::Send => {
            let submit = SUBMIT_AT.load(Ordering::Relaxed);
            if submit == 0 || window == 0 || cx == 0 { return; }
            let _ = std::panic::catch_unwind(|| crate::log("sticker: sending the sticker picked at once (Discord's own Enter)"));
            // The pick is done (the picker closed, the sticker staged): what Enter does, with the pick's own window and cx.
            crate::question::at_once(|| unsafe { std::mem::transmute::<usize, Submit>(submit)(pane, 1, window, cx) });
        }
    }
}

fn check<const N: usize>(m: &vinny_hook::macho::MachO, ranges: [Range; N]) -> Result<(), String> {
    match ranges.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Hooks the dispatch if this is the build Vinny knows, and finds the staged
/// sticker's peek and remove. Only once the send hook and the sticker facts
/// are in: without them a staged sticker couldn't be sent as anything else.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::send_hook::hooked() { return Err("the send hook isn't in".into()); }
    if !crate::sticker_facts::found() || !crate::sticker_unlock::prepared() { return Err("Vinny can't ask Discord about stickers".into()); }
    if !crate::sticker_file::found() { return Err("Vinny can't add an animated sticker's GIF to the files".into()); }
    check(m, [DISPATCH, PEEK, DROP_ITEM, DROP_ITEM_BODY, REMOVE, STORE])?;
    check(m, MEANING)?;
    vinny_hook::points::hookable(m, m.text_base + DISPATCH.0)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    let discord = unsafe {
        Discord {
            peek: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64) -> Item>(at(PEEK)),
            drop_item: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut Item)>(at(DROP_ITEM)),
            remove: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64) -> u8>(at(REMOVE)),
            store: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64) -> u64>(at(STORE)),
        }
    };
    DISCORD.set(discord).map_err(|_| "already hooked".to_string())?;
    hook_dispatch(m, slide)
}

fn hook_dispatch(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    // No other thread runs yet: nothing calls the hook before its trampoline is stored.
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + DISPATCH.0) as usize, dispatch as *const () as usize)? };
    ORIGINAL.store(hook.original, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

/// StickerPaste needs only the dispatch: hooks it where [`install`] couldn't.
pub fn install_paste(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if hooked() { return Ok(()); }
    check(m, [DISPATCH])?;
    vinny_hook::points::hookable(m, m.text_base + DISPATCH.0)?;
    hook_dispatch(m, slide)
}

/// Whether [`install`] hooked the dispatch.
pub fn hooked() -> bool { ORIGINAL.load(Ordering::Relaxed) != 0 }

/// Hooks the picker's handler, so a sticker Discord would have sent at once
/// still goes at once. Only with the dispatch hooked; without this a picked
/// sticker waits above the box for Enter.
pub fn install_at_once(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !hooked() { return Err("picking a sticker isn't hooked".into()); }
    check(m, [PICK, SUBMIT])?;
    check(m, PICK_MEANING)?;
    vinny_hook::points::hookable(m, m.text_base + PICK.0)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    SUBMIT_AT.store(at(SUBMIT), Ordering::Relaxed);
    // No other thread runs yet: nothing calls the hook before its trampoline is stored.
    let hook = unsafe { vinny_hook::inline::install(at(PICK), pick as *const () as usize)? };
    PICK_ORIGINAL.store(hook.original, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_server_animated_sticker_you_may_attach_goes_as_a_gif() {
        use crate::sticker_facts::APNG;
        assert!(goes_as_gif(APNG, false, true));
        assert!(!goes_as_gif(APNG, false, false), "no Attach Files: FakeNitro says why first, no GIF");
        assert!(!goes_as_gif(APNG, true, true), "a pack sticker is Discord's own");
        assert!(!goes_as_gif(1, false, true), "a still one goes as a link");
    }

    #[test]
    fn sticker_paste_stages_every_pick_and_only_while_on() {
        static STAGE: AtomicUsize = AtomicUsize::new(9);
        unsafe extern "C-unwind" fn discords(_: u64, _: *const u8, _: u64, stage: u32, _: u32, _: u64, _: u64) { STAGE.store(stage as usize, Ordering::Relaxed); }
        ORIGINAL.store(discords as *const () as usize, Ordering::Relaxed);
        let pick = |stage| { unsafe { dispatch(0, std::ptr::null(), 0, stage, 0, 0, 0) }; STAGE.load(Ordering::Relaxed) };
        assert_eq!((pick(0), pick(1)), (0, 1), "off");
        set_paste(true);
        assert_eq!((pick(0), pick(1)), (1, 1));
        set_paste(false);
        assert_eq!(pick(0), 0);
    }

    #[test]
    fn what_is_done_once_a_pick_is_done() {
        let gif = StickerGif { id: 7, size: 160 };
        assert_eq!(after(None, |_| true), After::Nothing, "not a pick through the picker");
        assert_eq!(after(Some(Forced::Nothing), |_| true), After::Nothing, "Discord's own pick");
        assert_eq!(after(Some(Forced::Still), |_| false), After::Send);
        assert_eq!(after(Some(Forced::Animated(gif)), |g| g == gif), After::Send, "its GIF is made");
        assert_eq!(after(Some(Forced::Animated(gif)), |_| false), After::WaitForGif);
    }

    /// The dispatch only marks a pick it staged in Discord's place, and only
    /// inside the picker's handler.
    #[test]
    fn a_pick_is_marked_only_inside_the_picker() {
        let mark = |forced: Forced| PICKING.with(|p| { let picking = p.get().is_some(); if picking { p.set(Some(forced)); } picking });
        assert!(!mark(Forced::Still), "outside a pick: nothing marked");
        assert_eq!(PICKING.with(Cell::get), None);
        let outer = PICKING.with(|p| p.replace(Some(Forced::Nothing)));
        assert!(mark(Forced::Still));
        assert_eq!(PICKING.with(|p| p.replace(outer)), Some(Forced::Still));
        assert_eq!(PICKING.with(Cell::get), None, "and cleared after");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen
    /// copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn these_are_the_functions_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let all = |m: &vinny_hook::macho::MachO| check(m, [DISPATCH, PEEK, DROP_ITEM, DROP_ITEM_BODY, REMOVE, STORE]).and(check(m, MEANING));
        assert_eq!(all(&m), Ok(()));
        vinny_hook::points::hookable(&m, m.text_base + DISPATCH.0).unwrap();
        let at_once = |m: &vinny_hook::macho::MachO| check(m, [PICK, SUBMIT]).and(check(m, PICK_MEANING));
        assert_eq!(at_once(&m), Ok(()));
        vinny_hook::points::hookable(&m, m.text_base + PICK.0).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        for r in [DISPATCH, PEEK, DROP_ITEM_BODY, REMOVE, STORE].into_iter().chain(MEANING) {
            let mut other = file.clone();
            other[(text.offset + m.text_base + r.0 + 8 - text.addr) as usize] ^= 1;
            assert!(all(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit at +{:#x} is refused", r.0);
        }
        let mut other = file.clone();
        other[(text.offset + m.text_base + DROP_ITEM.0 + 1 - text.addr) as usize] ^= 1;
        assert!(all(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "the four-byte branch too");
        for r in [PICK, SUBMIT].into_iter().chain(PICK_MEANING) {
            let mut other = file.clone();
            other[(text.offset + m.text_base + r.0 + 8 - text.addr) as usize] ^= 1;
            assert!(at_once(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit at +{:#x} is refused", r.0);
        }
    }
}
