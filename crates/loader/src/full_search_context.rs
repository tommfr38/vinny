//! FullSearchContext: a right-click on a message in the search results opens the full message
//! menu instead of the short one. Stable 2.0.102170; `vault/Research/FullSearchContext.md`.
//!
//! Discord makes the search results' menu with a builder of its own ([`SHORT`]), called from one
//! closure ([`OPENS`]). While the plugin runs, that builder is followed by the chat's ([`FULL`]),
//! given what the chat pane gives it for a right-click ([`Props`], as `+0x3c838e0` fills them),
//! and `menus.rs` makes one menu of the two. `FULL` is hooked there already, so the plugins' own
//! items come with it, once.
//!
//! The full menu's clicks act on the open chat: its channel, and mostly the messages it has
//! loaded. So:
//! * the result is loaded in the open chat: the full menu as it is;
//! * it isn't (another channel, or far up): what the short menu has too does what it does there
//!   ([`fate`]); Reply, Copy Text, Create Thread and Bookmark are carried out here with the
//!   result's own channel; the rest is left out, since it would do nothing or hit another channel.
//!
//! Nothing is requested but by a click. D15: no text, id or name is logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, RefCell};
use std::panic::catch_unwind;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use vinny::core::{Effect, Outgoing};
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{Location, Lock, Locked, Unlock, LOCK, UNLOCK};
use crate::menus::{Act, Fate, Merge};
use crate::question::{self, Waiting};

type Range = (u64, u64, u64);

/// `(&message, guild?, guild, &highlighted link, &selected text, cx) -> Vec<MenuItem>` (x8): the
/// menu of a search result. It takes the link and the text (moves them out). Wrapped.
const SHORT: Range = (0x78bea8, 0x78d3f8, 0x9f7fb2039a190eca);
/// `(&env, &mut Workspace, vtable, app)`: calls `SHORT` and opens its menu. Wrapped, for the
/// Workspace and the mouse's place.
const OPENS: Range = (0x7bf81c, 0x7bfb78, 0x1bbe9ddce1042715);
/// `(&props (moved), &owner (moved), session, &its count's place or 0, app, scale) -> Vec<MenuItem>`
/// (x8): the message menu in a chat (`menus.rs` hooks it).
const FULL: Range = (0x3c3e64c, 0x3c40e1c, 0x33158fd6414d70b5);
/// `(&props, &client) -> bool` and `(&props, &owner, &client, app) -> Vec<MenuItem>` (x8): whether
/// the quick reactions show, and their row. Both borrow.
const HAS_ROW: Range = (0x3c3df10, 0x3c3df9c, 0xe8c6fb10408e7b4b);
const ROW: Range = (0x3c3d1f8, 0x3c3d2d8, 0x0cff2780f20b8d63);
/// `(&Workspace) -> its panes`; `(panes, which) -> the chat pane's handle` (x8), the first word 0
/// without one; `(&handle)` drops it.
const PANES: Range = (0x3c31b2c, 0x3c31bc0, 0xdf0faaa3c1b4af65);
const PANE: Range = (0x3bdffa4, 0x3be0028, 0xa84133914aedd96a);
const HANDLE_GONE: Range = (0x3aafec4, 0x3aaff00, 0x49f0037a8ccfa3f3);
/// `(&pane, cx) -> the owner the menu's clicks go to` (x8): weak handles to the pane and its window.
const OWNER: Range = (0x3be6358, 0x3be63ec, 0xddc74a3f0dc8f6d9);
/// `(cx) -> the account's session`, and `(session) -> &Client`.
const STORE: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// `(&Client) -> now`, as the quick reactions and the reminder count it.
const NOW: Range = (0xba87b48, 0xba87c00, 0x12ff3fc1788eec58);
/// `(window) -> its scale for menus`.
const SCALE: Range = (0xa590474, 0xa5904a4, 0x108957c61aacb491);
/// `(&message) -> message` (x8), `(&message)` drops one; `(pane, id, app) -> the message in the
/// pane's list` (x8), the first word 2 without it.
const COPY: Range = (0x7c28618, 0x7c2861c, 0xf405f1659164fe00);
const MESSAGE_GONE: Range = (0x3a9e770, 0x3a9eb58, 0x536455bc5ff593a7);
const IN_LIST: Range = (0x3bea8ec, 0x3bea9e4, 0x906afa3a5d6e6bea);
/// Discord's allocator `(size, align)` and its counterpart `(ptr, size, align)`.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const FREE: Range = (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3);
/// `(&Client, channel, &reply)`: keeps the reply the next message in that channel goes with.
const KEEP_REPLY: Range = (0xbc61850, 0xbc61c28, 0xbde08277b5849d7e);
/// `(pane, &reply, cx)`: the same for the channel the pane shows, and the pane draws it.
const SET_REPLY: Range = (0x3c77ea0, 0x3c78140, 0x0d04bb7b19adb560);
/// What the message action (`message_actions.rs`) calls with its pane's channel, for Bookmark
/// `(&{pane, window, cx}, channel, message, already)`; for Create Thread `(…, channel, message,
/// from where, length)`, or `(…, thread)` if the message has one.
const BOOKMARK: Range = (0x3c8ef18, 0x3c8efa0, 0x9ad77e8074867e6a);
const NEW_THREAD: Range = (0x3c8ec38, 0x3c8ec9c, 0xb7eb8e175553652c);
const OPEN_THREAD: Range = (0x3c8eb10, 0x3c8eb80, 0x31c9372c581102ee);
/// `(saved, message) -> bool` and `(channels, &message) -> bool`: whether it is bookmarked, and
/// whether it has a thread. In the cache, under its lock.
const BOOKMARKED: Range = (0xe10ee9c, 0xe10efa4, 0x3ed3957a82323a3d);
const HAS_THREAD: Range = (0xe0e9008, 0xe0e9470, 0xb3eb415ec9c22c1d);
const SAVED: u64 = 0x10;
const CHANNELS: u64 = 0x3b00;

const CALLED: [Range; 26] = [
    FULL, HAS_ROW, ROW, PANES, PANE, HANDLE_GONE, OWNER, STORE, CLIENT_REF, NOW, SCALE, COPY, MESSAGE_GONE, IN_LIST, ALLOC, FREE,
    KEEP_REPLY, SET_REPLY, BOOKMARK, NEW_THREAD, OPEN_THREAD, BOOKMARKED, HAS_THREAD, LOCK, UNLOCK, SHORT,
];
/// Relied on, not called.
const RELIED_ON: [Range; 17] = [
    (0x3c838e0, 0x3c83f64, 0x8038cedf2efc0aa6), // the pane's own right-click: every field of the props
    (0x3cb3a58, 0x3cb3d98, 0x70c5815d8963f98e), // a copy of the props: which fields own what
    (0x3aa04c4, 0x3aa0610, 0x5cde2cc32b0fccf1), // their drop
    (0x3c68df0, 0x3c69338, 0x61f9b2718af76eff), // the workspace opens the full menu: the builder's other arguments
    (0x3c3e138, 0x3c3e64c, 0x1ff2cab693bb0df6), // the menu itself: who is given the client (row) and who the session (builder)
    (0x3c40f78, 0x3c41284, 0x1ba7bfeec3bd6649), // the scale, and that the menu's view is the workspace's
    (0x3af9fdc, 0x3afa4c0, 0x4915f9030a270236), // the message action: the channel is the pane's
    (0x3ca4a40, 0x3ca4bb4, 0xec566de1d4d6bf29), // its reply: what a `Reply` holds
    (0x3bdb2d0, 0x3bdb600, 0x42961e301a93dd17), // the items' element ids
    (0x3c271b4, 0x3c27380, 0x8adfa31977fc3c74), // Apps: keeps `Props::apps`
    (0x7747f0, 0x774880, 0x4f440e9240d17b97), // the short menu's items: Pin, with its handler
    (0x774d70, 0x774e18, 0xe81abbd38a0466bb), // Mark Unread
    (0x774880, 0x774910, 0x9e5642fb85a77b76), // Copy Message Link
    (0x774910, 0x774998, 0x4beaef3bb3ac3427), // Delete Message
    (0x774c68, 0x774cf0, 0x071315a88a94355c), // Copy Message ID
    (0x774cf0, 0x774d70, 0x0771a97636b2668c), // Copy Author ID
    (0x774ea8, 0x774f38, 0xaea3535d9f722de7), // Copy, of the selected text
];
/// Those items' handlers, by their vtables.
const PIN: u64 = 0x19cea0d0;
const UNREAD: u64 = 0x19cea2b0;
const LINK: u64 = 0x19cea100;
const DELETE: u64 = 0x19cea130;
const COPY_ID: u64 = 0x19cea250;
const COPY_AUTHOR: u64 = 0x19cea280;
const COPY_TEXT: u64 = 0x19cea310;

/// In a message: its id, then its channel. How big it is.
const MESSAGE_ID: u64 = 0x1e8;
const MESSAGE: usize = 0x2b0;
/// `IN_LIST`'s first word for none.
const NOT_THERE: u64 = 2;
/// The main chat pane, for `PANE`.
const MAIN: u8 = 0;
/// In the closure's environment: a pointer to the mouse's place.
const ENV_MOUSE: u64 = 0x18;
const NONE: u64 = u64::MAX;

#[repr(C)] struct Message([u64; MESSAGE / 8]);
#[repr(C)] #[derive(Clone, Copy)] struct Handle([u64; 4]);
#[repr(C)] struct Owner([u64; 8]);
#[repr(C)] struct Items([u64; 3]);
#[repr(C)] #[derive(Clone, Copy)] struct Session([u64; 6]);

/// What the builder is given about the click, as the chat pane fills it.
#[repr(C)]
#[derive(Clone, Copy)]
struct Props {
    /// The role mention clicked.
    role: [u64; 2],
    /// The selected text (Search with Google), its rich form (Copy).
    selected: [u64; 3],
    rich: [u64; 3],
    /// A clicked link, address or number, and which of them it is.
    link: [u64; 4],
    /// What else was clicked.
    target: [u64; 4],
    /// The message, boxed.
    message: u64,
    /// A new, empty `Rc` for the Apps submenu.
    apps: u64,
    channel: u64,
    id: u64,
    mouse: [f32; 2],
    /// The clicked picture, boxed.
    media: u64,
    now: u64,
    anchor: [u32; 5],
    speaking: u8,
    pane: u8,
}
const _: () = assert!(std::mem::size_of::<Props>() == 0xd0 && std::mem::offset_of!(Props, link) == 0x40 && std::mem::offset_of!(Props, message) == 0x80
    && std::mem::offset_of!(Props, media) == 0xa8 && std::mem::offset_of!(Props, anchor) == 0xb8 && std::mem::offset_of!(Props, pane) == 0xcd);

/// That `Rc`: its counts, then what the pane puts in a new one.
const APPS: [u64; 6] = [1, 1, 0, 0, 1, 0];

/// A pending reply to a message of the same channel.
#[repr(C)]
#[derive(Debug, PartialEq)]
struct Reply { kind: u64, unused: [u64; 3], message: u64, author: u64, mention: bool, can_mention: bool, other: bool }

/// As Discord starts one: with the ping, and its switch in the reply bar; neither for your own
/// message, and no switch in a private chat.
fn reply(message: u64, author: u64, me: u64, private: bool) -> Reply {
    let own = author == me;
    Reply { kind: 2, unused: [0; 3], message, author, mention: !own, can_mention: !own && !private, other: false }
}

struct Discord { at: [u64; CALLED.len()], base: u64 }
static DISCORD: OnceLock<Discord> = OnceLock::new();
impl Discord {
    /// # Safety
    /// `F` must be the type of the function at `r`, one of [`CALLED`].
    unsafe fn f<F: Copy>(&self, r: Range) -> F {
        const { assert!(std::mem::size_of::<F>() == 8) };
        let i = CALLED.iter().position(|c| c.0 == r.0).expect("one of CALLED");
        std::mem::transmute_copy(&self.at[i])
    }
}

static ON: AtomicBool = AtomicBool::new(false);
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if !on { *kept() = None; }
}

/// The message the last such menu opened on: its channel, its id, its JSON. Discord's cache
/// doesn't have a search result, and the plugins' items need its text.
static KEPT: Mutex<Option<(u64, u64, String)>> = Mutex::new(None);
fn kept() -> std::sync::MutexGuard<'static, Option<(u64, u64, String)>> { KEPT.lock().unwrap_or_else(|e| e.into_inner()) }

/// That message as JSON, for `message_text.rs`.
pub(crate) fn json(channel: Option<u64>, message: u64) -> Option<String> {
    kept().as_ref().filter(|k| k.1 == message && channel.is_none_or(|c| c == k.0)).map(|k| k.2.clone())
}

thread_local! {
    /// The Workspace and the mouse's place while `OPENS` runs.
    static OPENING: Cell<Option<(u64, [f32; 2])>> = const { Cell::new(None) };
    /// `SHORT`'s arguments while it runs.
    static ASKED: RefCell<Vec<Asked>> = const { RefCell::new(Vec::new()) };
}

struct Asked { regs: [u64; 9], link: Option<(Vec<u8>, u64)>, selected: Option<Vec<u8>> }

/// The `Option<String>` at `at`.
fn string(at: u64) -> Option<Vec<u8>> {
    let [cap, ptr, len] = words(at)?;
    if cap == NONE || len == 0 || len > cap { return None; }
    safe_read(ptr, len as usize)
}

fn words<const N: usize>(at: u64) -> Option<[u64; N]> {
    let b = safe_read(at, N * 8)?;
    Some(std::array::from_fn(|i| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap())))
}

extern "C" fn opening(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| {
        let regs = unsafe { &*regs };
        let mouse = words::<1>(regs[0]).and_then(|[env]| words::<1>(env.checked_add(ENV_MOUSE)?)).and_then(|[at]| words::<1>(at));
        OPENING.with(|o| o.set(mouse.map(|[at]| (regs[1], [f32::from_bits(at as u32), f32::from_bits((at >> 32) as u32)]))));
    });
}
extern "C" fn opened(_: u64, _: *const [u64; 9]) { let _ = catch_unwind(|| OPENING.with(|o| o.set(None))); }

extern "C" fn short_before(_: u64, regs: *const [u64; 9]) { 
    let _ = catch_unwind(|| {
        let regs = unsafe { *regs };
        let on = ON.load(Ordering::Relaxed);
        let link = on.then(|| Some((string(regs[3])?, words::<4>(regs[3])?[3]))).flatten();
        let selected = on.then(|| string(regs[4])).flatten();
        ASKED.with(|a| a.borrow_mut().push(Asked { regs, link, selected }));
    });
}
extern "C" fn short_after(_: u64, _: *const [u64; 9]) {
    let _ = catch_unwind(|| {
        let Some(asked) = ASKED.with(|a| a.borrow_mut().pop()) else { return };
        if !ON.load(Ordering::Relaxed) { return; }
        let Some(d) = DISCORD.get() else { return };
        // SAFETY: `SHORT` has just returned on Discord's UI thread; its arguments are still its caller's.
        if let Err(why) = unsafe { widen(d, &asked) } { once(why); }
    });
}

/// Each reason once: a menu can open any number of times.
fn once(why: &'static str) {
    static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&why) { said.push(why); crate::log(&format!("FullSearchContext: {why}; the short menu stays")); }
}

/// The result a menu is about.
#[derive(Clone, Copy)]
struct Result_ { channel: u64, id: u64, author: u64, me: u64, private: bool }

unsafe fn widen(d: &Discord, asked: &Asked) -> Result<(), &'static str> {
    let [message, in_server, _, _, _, cx, _, _, out] = asked.regs;
    let (workspace, mouse) = OPENING.with(|o| o.get()).ok_or("it isn't known where it opens")?;
    let [id, channel] = words(message + MESSAGE_ID).filter(|w| w.iter().all(|i| *i >> 22 != 0)).ok_or("the message can't be read")?;
    let [app, root] = words(cx).ok_or("Discord's app can't be read")?;
    let (window, _) = question::window_of_root(app, root).ok_or("the window hasn't been drawn yet")?;
    let me = crate::gateway::screen_account().ok_or("it isn't known whose window it is")?;
    let text = crate::cached_messages::json_at(message).ok_or("the message can't be read")?;
    let said: Value = serde_json::from_str(&text).map_err(|_| "the message can't be read")?;
    let author = said["author"]["id"].as_str().and_then(|a| a.parse().ok()).ok_or("the message has no author")?;
    let result = Result_ { channel, id, author, me, private: in_server & 1 == 0 };
    // Before the kept one: whether Discord has it itself.
    *kept() = None;
    let cached = crate::message_text::json(Some(me), Some(channel), id).is_some();
    *kept() = Some((channel, id, text));

    let handle = d.f::<unsafe extern "C-unwind" fn(u64, u8) -> Handle>(PANE)(d.f::<unsafe extern "C-unwind" fn(u64) -> u64>(PANES)(workspace), MAIN);
    if handle.0[0] as u32 == 0 { return Err("the window has no chat"); }
    let made = made(d, app, window, mouse, message, &result, &handle, asked);
    d.f::<unsafe extern "C-unwind" fn(*const Handle)>(HANDLE_GONE)(&handle);
    let Made { row, full, chat, loaded } = made?;

    let act = |f: Act| Fate::Click(f);
    let copy_text = said["content"].as_str().filter(|t| !t.is_empty()).map(str::to_string);
    let fates = |id: Option<&str>| match fate(id, loaded, chat.is_some(), cached) {
        What::Keep => Fate::Keep,
        What::Out => Fate::Out,
        What::As(vtable) => Fate::As(d.base + vtable),
        What::Reply => { let chat = chat.filter(|c| c.channel == channel); act(Rc::new(move |_, app| say("reply", unsafe { start_reply(app, &result, chat.as_ref()) }))) }
        What::CopyText => match &copy_text {
            Some(text) => { let text = text.clone(); act(Rc::new(move |_, _| crate::native::effects(vec![Effect::Copy(text.clone())]))) }
            None => Fate::Out,
        },
        What::InChat(which) => match chat {
            Some(chat) => act(Rc::new(move |window, app| say("click", unsafe { in_chat(window, app, &chat, &result, which) }))),
            None => Fate::Out,
        },
    };
    let how = Merge { free: d.f::<u64>(FREE), fate: &fates, author: d.base + COPY_AUTHOR, copy: d.base + COPY_TEXT };
    if !crate::menus::replace(out, row, full, &how) { return Err("Discord's full menu is empty"); }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log(&format!("FullSearchContext: the first full menu on a search result ({} in the open chat)", if loaded { "loaded" } else { "not loaded" })));
    Ok(())
}

fn say(what: &str, r: Result<(), &'static str>) { if let Err(why) = r { crate::log(&format!("FullSearchContext: {what}: {why}; nothing is done")); } }

struct Made { row: [u64; 3], full: [u64; 3], chat: Option<Waiting>, loaded: bool }

/// Discord's full menu for the message at `message`.
#[allow(clippy::too_many_arguments)]
unsafe fn made(d: &Discord, app: u64, window: u64, mouse: [f32; 2], message: u64, r: &Result_, handle: &Handle, asked: &Asked) -> Result<Made, &'static str> {
    // None too while it is being updated: Discord's update of it would panic.
    let (pane, _) = question::entity(app, handle.0[0]).ok_or("the window's chat is busy")?;
    let [shows, open] = words(pane).ok_or("the chat can't be read")?;
    let chat = (shows as u32 == 1 && open != 0).then_some(Waiting { kind: Outgoing::Edit, pane, entity: handle.0, channel: open });
    let loaded = open == r.channel && chat.is_some() && {
        let found = d.f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> Message>(IN_LIST)(pane, r.id, app);
        let there = found.0[0] != NOT_THERE;
        if there { d.f::<unsafe extern "C-unwind" fn(*const Message)>(MESSAGE_GONE)(&found); }
        there
    };
    let mut got = None;
    question::with_entity(app, handle.0, &mut |pane, cx| {
        // SAFETY: the pane and its Context, as Discord's own closure there has them (+0x3b4addc).
        got = Some(unsafe { (d.f::<unsafe extern "C-unwind" fn(u64, *const [u64; 5]) -> Owner>(OWNER)(pane, cx), d.f::<unsafe extern "C-unwind" fn(*const [u64; 5]) -> u64>(STORE)(cx)) });
    }).map_err(|_| "the window's chat is gone")?;
    let (owner, session) = got.ok_or("the window's chat is gone")?;
    // A copy without counting: the App keeps the session, but the place it is in may move.
    let session = (session as *const Session).read();
    let client = d.f::<unsafe extern "C-unwind" fn(*const Session) -> u64>(CLIENT_REF)(&session);
    let alloc = d.f::<unsafe extern "C-unwind" fn(usize, usize) -> *mut u8>(ALLOC);
    let (boxed, apps) = (alloc(MESSAGE, 8), alloc(std::mem::size_of_val(&APPS), 8));
    if boxed.is_null() || apps.is_null() { return Err("Discord has no memory left"); }
    (boxed as *mut Message).write(d.f::<unsafe extern "C-unwind" fn(u64) -> Message>(COPY)(message));
    (apps as *mut [u64; 6]).write(APPS);
    let props = Props {
        role: [0, 0],
        selected: asked.selected.as_deref().and_then(|s| given(alloc, s)).unwrap_or([NONE, 0, 0]),
        rich: [NONE, 0, 0],
        link: asked.link.as_ref().and_then(|(s, kind)| given(alloc, s).map(|[a, b, c]| [a, b, c, *kind])).unwrap_or([NONE, 0, 0, 0]),
        target: [NONE - 1, 0, 0, 0],
        message: boxed as u64,
        apps: apps as u64,
        channel: r.channel,
        id: r.id,
        mouse,
        media: 0,
        now: d.f::<unsafe extern "C-unwind" fn(u64) -> u64>(NOW)(client),
        anchor: [0; 5],
        speaking: 0,
        pane: MAIN,
    };
    // The quick reactions act on the open chat's messages.
    let row = if loaded && d.f::<unsafe extern "C-unwind" fn(*const Props, u64) -> bool>(HAS_ROW)(&props, client) {
        d.f::<unsafe extern "C-unwind" fn(*const Props, *const Owner, u64, u64) -> Items>(ROW)(&props, &owner, client, app).0
    } else { [0, 8, 0] };
    let scale = d.f::<unsafe extern "C-unwind" fn(u64) -> f32>(SCALE)(window);
    let full = d.f::<unsafe extern "C-unwind" fn(*const Props, *const Owner, *const Session, *const [u64; 3], u64, f32) -> Items>(FULL)(&props, &owner, &session, &[0; 3], app, scale).0;
    Ok(Made { row, full, chat, loaded })
}

/// `text` as a `String` in Discord's memory.
unsafe fn given(alloc: unsafe extern "C-unwind" fn(usize, usize) -> *mut u8, text: &[u8]) -> Option<[u64; 3]> {
    let to = alloc(text.len(), 1);
    if to.is_null() { return None; }
    std::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
    Some([text.len() as u64, to as u64, text.len() as u64])
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum InChat { Bookmark, Thread }
#[derive(Clone, Copy, Debug, PartialEq)]
enum What { Keep, Out, As(u64), Reply, CopyText, InChat(InChat) }

/// What becomes of the full menu's item with this element id. `loaded`: the open chat has the
/// message; `chat`: some channel is open; `cached`: Discord's cache has it.
fn fate(id: Option<&str>, loaded: bool, chat: bool, cached: bool) -> What {
    if loaded { return What::Keep; }
    match id {
        Some("pin") => What::As(PIN),
        Some("mark-unread") => What::As(UNREAD),
        Some("copy-link") => What::As(LINK),
        Some("delete") => What::As(DELETE),
        Some("copy-id") => What::As(COPY_ID),
        Some("reply") => What::Reply,
        Some("copy-text") => What::CopyText,
        Some("bookmark") if chat => What::InChat(InChat::Bookmark),
        Some("thread") if chat => What::InChat(InChat::Thread),
        // Names the channel and the message, and looks the message up in the cache.
        Some("report") if cached => What::Keep,
        // What was clicked or selected, not the message.
        Some("search-google" | "copy-native-link" | "open-native-link" | "copy-native-contact" | "native-send-sms") => What::Keep,
        None | Some("add-reaction" | "reactions" | "edit" | "forward" | "bookmark" | "thread" | "translate" | "revert-translation" | "guild-official-set"
            | "guild-official-unset" | "publish" | "reminder" | "apps" | "resend" | "configure" | "share-link" | "tts" | "end-poll-early" | "view-interaction-info"
            | "remove-emoji-reactions" | "remove-reactions" | "report" | "staff-test-message-report" | "report-to-mod" | "message-details" | "copy-project-id") => What::Out,
        // A plugin's: those name the message themselves.
        Some(_) => What::Keep,
    }
}

/// The next message in the result's channel is a reply to it, as Vencord's `replyToMessage`
/// leaves it. `chat`: the open chat, if it shows that channel.
///
/// # Safety
/// From a menu item's click, on Discord's UI thread, with gpui's app.
unsafe fn start_reply(app: u64, r: &Result_, chat: Option<&Waiting>) -> Result<(), &'static str> {
    let d = DISCORD.get().ok_or("Discord isn't known")?;
    if crate::gateway::screen_account() != Some(r.me) { return Err("the window shows another account now"); }
    let mut reply = reply(r.id, r.author, r.me, r.private);
    // NoReplyMention's say, as for a reply Discord starts.
    if reply.mention && let Some(pings) = crate::forget::with_client(r.me, r.channel, |client| unsafe { crate::reply_ping::pings(client as u64, r.channel, r.author) }).flatten() { reply.mention = pings; }
    if let Some(chat) = chat {
        return question::with_pane(app, chat, &mut |pane, cx| unsafe { d.f::<unsafe extern "C-unwind" fn(u64, *const Reply, *const [u64; 5])>(SET_REPLY)(pane, &reply, cx) });
    }
    crate::forget::with_client(r.me, r.channel, |client| unsafe { d.f::<unsafe extern "C-unwind" fn(*const u64, u64, *const Reply)>(KEEP_REPLY)(client, r.channel, &reply) }).ok_or("the account can't be read")
}

/// What the message action does for `which`, but for the result's own channel.
///
/// # Safety
/// As [`start_reply`], with gpui's window.
unsafe fn in_chat(window: u64, app: u64, chat: &Waiting, r: &Result_, which: InChat) -> Result<(), &'static str> {
    static HERE: Location = Location::of(b"vinny/full_search_context.rs\0");
    let d = DISCORD.get().ok_or("Discord isn't known")?;
    if crate::gateway::screen_account() != Some(r.me) { return Err("the window shows another account now"); }
    let already = crate::forget::with_client(r.me, r.channel, |client| {
        let cache = crate::cached_messages::cache_of(client as u64)?;
        // SAFETY: from a click, nobody has the lock; both only read.
        unsafe {
            let locked = Locked::new(d.f::<Lock>(LOCK), d.f::<Unlock>(UNLOCK), cache, &HERE);
            Some(match which {
                InChat::Bookmark => d.f::<unsafe extern "C-unwind" fn(u64, u64) -> bool>(BOOKMARKED)(locked.cache() + SAVED, r.id),
                InChat::Thread => d.f::<unsafe extern "C-unwind" fn(u64, *const u64) -> bool>(HAS_THREAD)(locked.cache() + CHANNELS, &r.id),
            })
        }
    }).flatten().ok_or("Discord's cache can't be read")?;
    question::with_pane(app, chat, &mut |pane, cx| {
        let place = [pane, window, cx.as_ptr() as u64];
        // SAFETY: the pane is leased and `cx` is its Context, as the message action has them.
        unsafe {
            match (which, already) {
                (InChat::Bookmark, already) => d.f::<unsafe extern "C-unwind" fn(*const [u64; 3], u64, u64, bool)>(BOOKMARK)(&place, r.channel, r.id, already),
                (InChat::Thread, true) => d.f::<unsafe extern "C-unwind" fn(*const [u64; 3], u64)>(OPEN_THREAD)(&place, r.id),
                (InChat::Thread, false) => d.f::<unsafe extern "C-unwind" fn(*const [u64; 3], u64, u64, *const u8, usize)>(NEW_THREAD)(&place, r.channel, r.id, b"Message".as_ptr(), 7),
            }
        }
    })
}

fn guards() -> impl Iterator<Item = Range> { [OPENS].into_iter().chain(CALLED).chain(RELIED_ON) }

/// Hooks the two if this is the build Vinny knows. After `menus::install`, `question::install` and
/// `cached_messages::install`.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(r) = guards().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)); }
    if !crate::cached_messages::found() { return Err("Discord's messages can't be read on this build".into()); }
    for r in [SHORT, OPENS] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let base = m.text_base + slide;
    let _ = DISCORD.set(Discord { at: CALLED.map(|r| base + r.0), base });
    // SAFETY: both are the functions their notes say, by the hashes.
    unsafe {
        std::mem::forget(vinny_hook::inline::around((base + OPENS.0) as usize, 0, opening, opened)?);
        std::mem::forget(vinny_hook::inline::around((base + SHORT.0) as usize, 0, short_before, short_after)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loaded_result_has_the_whole_menu_and_another_only_what_works() {
        for id in [None, Some("edit"), Some("apps"), Some("pin"), Some("vc-view-message-raw")] { assert_eq!(fate(id, true, true, true), What::Keep); }
        assert_eq!(fate(Some("pin"), false, true, false), What::As(PIN));
        assert_eq!(fate(Some("delete"), false, false, false), What::As(DELETE));
        for id in [None, Some("edit"), Some("forward"), Some("add-reaction"), Some("share-link")] { assert_eq!(fate(id, false, true, true), What::Out); }
        assert_eq!((fate(Some("thread"), false, true, false), fate(Some("thread"), false, false, false)), (What::InChat(InChat::Thread), What::Out));
        assert_eq!((fate(Some("report"), false, true, true), fate(Some("report"), false, true, false)), (What::Keep, What::Out));
        for id in ["vinny-menu-3", "vc-view-message-raw", "unsuppress-embeds", "search-google"] { assert_eq!(fate(Some(id), false, false, false), What::Keep); }
    }

    #[test]
    fn a_reply_pings_as_discords_own() {
        let r = reply(5, 6, 7, false);
        assert_eq!((r.kind, r.message, r.author, r.mention, r.can_mention), (2, 5, 6, true, true));
        assert_eq!((std::mem::offset_of!(Reply, message), std::mem::offset_of!(Reply, mention)), (0x20, 0x30));
        assert!(!reply(5, 7, 7, false).mention, "your own message");
        let private = reply(5, 6, 7, true);
        assert!(private.mention && !private.can_mention);
    }

    #[test]
    fn only_the_message_of_the_menu_is_kept_and_only_while_it_runs() {
        set(true);
        *kept() = Some((1, 2, "{}".into()));
        assert_eq!((json(Some(1), 2).as_deref(), json(None, 2).as_deref()), (Some("{}"), Some("{}")));
        assert!(json(Some(3), 2).is_none() && json(Some(1), 3).is_none());
        set(false);
        assert!(json(Some(1), 2).is_none());
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let wrong: Vec<_> = guards().filter(|r| crate::settings_menu::section_hash(&m, *r) != Some(r.2)).map(|r| format!("({:#x}, {:#x}, {:#018x})", r.0, r.1, crate::settings_menu::section_hash(&m, r).unwrap())).collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        for r in [SHORT, OPENS] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
    }
}
