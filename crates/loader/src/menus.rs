//! Plugins' items in Discord's context menus, stable 2.0.102170: MessageLogger's
//! "Clear Message History" on messages and "Clear Message Log" on servers,
//! channels, DMs and group DMs. Research: vault `Research/Context Menus and
//! Clearing.md` and `Research/Message Menu.md`; this build's addresses and
//! layouts, with their evidence: `Research/Port 989 Rows.md`
//! (section 5; 2.0.101652's are in `Research/Port Menus.md`).
//!
//! Each menu has one builder that returns its items as a `Vec<MenuItem>`
//! (0x220 bytes each) through x8 and gets its target's ids in its arguments.
//! An `around` hook on each builder notes the target and the Vec on the way in;
//! on the way out it asks the plugins which items show there and adds them,
//! built as Discord builds its own: `Entry::new` for the entry, the id, icon
//! and colour written where Discord's setters write them, the click handler an
//! `Rc<dyn Fn>` in Discord's allocator, pushed with Discord's `Vec::push`.
//! Where Vencord puts them: in the group holding "Mark As Read" on the sidebar
//! menus, in a group of their own at the end of the message menu, or right after
//! one of Discord's items if the plugin names it (`MenuStyle::after`).
//!
//! With a plugin that wants the message's text (Translate), a message menu's
//! subject has it: the text selected in the message if there is one (the menu's
//! props carry it, for Discord's own "Search with Google"), else the message's
//! (`message_text.rs`). `Research/Translate Menu.md`.
//!
//! A click sends the item and its target to the vinny thread; what the plugin
//! does then (dropping messages from Discord's cache) runs off the UI thread.
//!
//! Plugins can also take Discord's own items out (by element id), as Vencord's
//! MessageLogger does on a deleted message: each goes through Discord's drop
//! for menu items, and the separators left around them are tidied. The message
//! menu's quick-reaction row is built apart (`context_menu.rs:965`, by both the
//! right-click and the "..." button) into the Vec the items are appended to; a
//! hook on it empties it when a plugin hides [`QUICK_REACTIONS`].
//!
//! An opener ([`MenuOpener`]: ReviewDB's "View Reviews") stands in a group of its own at the end
//! of the menus of users and servers. More of Discord's builders are hooked for it alone
//! ([`PEOPLE`], [`HEADER`]); plugins' other items don't know those menus. Its click runs here,
//! on Discord's UI thread, with the window. `Research/ReviewDB - Menus.md`.
//!
//! PinDMs has lines of its own: a "Pin DMs" submenu in the DM menus, and a menu Vinny opens on
//! a category's header (`Research/Pin DMs - Menus.md`).
//!
//! Other plugins whose items need words made as the menu opens, submenus or Discord's window
//! (`menu_plugins.rs`) hand their [`Line`]s to [`add`], which puts them in Vencord's [`Place`].
//! `Research/Menu Plugins.md`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use vinny::core::{MenuIcon, MenuItem, MenuKind, MenuOpener, MenuPlan, MenuStyle, MenuSubject, QUICK_REACTIONS};
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{servers, shared_text, Location, Lock, Locked, Unlock, LOCK, UNLOCK};

const ITEM: usize = 0x220;
const ENTRY: usize = 0x1f0;
/// Item kinds (first word): an action (handler, entry at +0x20), a separator.
const ACTION: u64 = 2;
const SEPARATOR: u64 = 4;
/// In an `Entry`: its id (`Option<SharedString>`, first byte 0xff = none), its
/// icon (u16, 0xffff = none), its colour (u8: 0 normal, 2 danger, as Delete Message).
const ENTRY_ID: usize = 0xa8;
const ENTRY_ICON: usize = 0x1d8;
const ENTRY_COLOUR: usize = 0x1ee;
const DANGER: u8 = 2;

/// The channel and message ids in the message menu's props (also the quick row's).
const MESSAGE_PROPS_IDS: u64 = 0x90;
/// In the message menu's props: the text selected in the message, an
/// `Option<String>` (capacity -1: none, pointer, length). Discord makes "Search
/// with Google" of it, and leaves the quick reactions out if there is one.
const MESSAGE_PROPS_SELECTED: u64 = 0x10;
/// More than a message can have.
const LONGEST_SELECTED: u64 = 1 << 20;

struct Builder { name: &'static str, kind: MenuKind, range: (u64, u64, u64) }
const BUILDERS: [Builder; 5] = [
    Builder { name: "server", kind: MenuKind::Guild, range: (0x2cbf074, 0x2cbf1c4, 0x53ea580aedd42950) },
    Builder { name: "channel", kind: MenuKind::Channel, range: (0x2cc7f7c, 0x2ccad34, 0x8c3ed2cf89e5b318) },
    Builder { name: "DM", kind: MenuKind::User, range: (0xf26454, 0xf283dc, 0x63a00d57e2e2f73e) },
    Builder { name: "group DM", kind: MenuKind::GroupDm, range: (0x1f65aec, 0x1f66630, 0xc39eea33a95e8e01) },
    Builder { name: "message", kind: MenuKind::Message, range: (0x3c3e64c, 0x3c40e1c, 0x33158fd6414d70b5) },
];
/// `Entry::new(&label, checkable, checked) -> Entry` (it writes the defaults
/// above), `Vec<MenuItem>::push(&mut vec, &item)` (the channel list's copy; the
/// message menu's own does the same: one element type, one allocator), and
/// Discord's allocator `alloc(size, align)` (null when it can't), for the
/// handler's `Rc`. The size comes first: 687742's took the alignment first.
const ENTRY_NEW: (u64, u64, u64) = (0x921bcb4, 0x921bd5c, 0x0e6158c518b82ae8);
const PUSH: (u64, u64, u64) = (0x2cbea20, 0x2cbea98, 0xdc8ef0969bace13c);
const ALLOC: (u64, u64, u64) = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
/// What frees the handler: an item's handler drop (strong count at the
/// pointer, `drop_slow` at zero), `drop_slow` (closure at +0x10, then the vtable's
/// drop), the free of the allocation it ends in, and the dealloc that calls
/// (`ALLOC`'s counterpart). Checked, not called: they make the handler an `Rc`.
const RC_WITNESSES: [(u64, u64, u64); 4] = [
    (0x324ec4, 0x324f00, 0x40c35acd8592dda8),
    (0x720092c, 0x7200998, 0x4b9365d1cda963b4),
    (0x1c6634, 0x1c6684, 0x1e181e40197ce31a),
    (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3),
];
/// What shows the layout above: Discord's constructor of an action item (its
/// words and where the entry goes) and its setters of an item's id, icon and
/// colour (each with the item's size and the entry's place). Checked, not called.
const LAYOUT_WITNESSES: [(u64, u64, u64); 4] = [
    (0x3857cd0, 0x3857d60, 0x6d8a8efa5de5560d),
    (0x7097afc, 0x7097bf8, 0x5d788f1ec1431e5b),
    (0x71ff8b4, 0x71ff8f8, 0xb6ba548b44f068a6),
    (0x71ff8f8, 0x71ff93c, 0x1f93faaef4445dcd),
];

/// Not called, but read for the message menu: Discord's "Search with Google"
/// address, which the builder makes of the selected text; whether the quick
/// reactions show; and the first step of the builder that takes the cache's lock,
/// which shows that nobody holds it when the builder starts.
const MESSAGE_WITNESSES: [(u64, u64, u64); 5] = [
    (0xa8fc5f0, 0xa8fc684, 0xda2b3c79c1bb490c),
    (0x3c3df10, 0x3c3df9c, 0xe8c6fb10408e7b4b),
    (0x3a30934, 0x3a309b0, 0xe6fafa33d131ec32),
    (0x7c1a734, 0x7c1a738, 0x2cc15d8b4a71e18b),
    (0xbc73944, 0xbc73954, 0x3501121df55a4eb1),
];
/// Whether [`MESSAGE_WITNESSES`] are as known. Without them menus have no text.
static TEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The message menu's quick-reaction row: `row(&message, _, _, cx) -> Vec<MenuItem>`
/// (x8), the message's channel and id at +0x90 and +0x98 of x0, as in the
/// builder's props. Its callers append the menu's items to the row's Vec (0x220 a piece).
const QUICK_ROW: (u64, u64, u64) = (0x3c3d1f8, 0x3c3d2d8, 0x0cff2780f20b8d63);
/// `CALLS` entries for the row (past the builders).
const ROW: u64 = BUILDERS.len() as u64;

/// Discord's drop for one menu item (`drop_in_place`, x0 = the item): by kind, the
/// entry and the `Rc` handler (2), the entry and submenu (0, 1, 3), nothing for a
/// separator (4). Discord's slice drops call a copy of it every 0x220 bytes.
/// Without it, nothing is taken out.
const DROP_ITEM: (u64, u64, u64) = (0x70e7904, 0x70e7a2c, 0x0173781549728f35);

/// "Mark As Read"'s click handler (its `call`) where the item has no element id:
/// the channel menu's (channel_menu.rs:1058; threads too) and the group DM
/// menu's (group_dm.rs:40), both the first item, in a group of their own.
/// (A category's is another, but MessageLogger has nothing to clear there.)
const MARK_READ_HANDLERS: [(u64, u64, u64); 2] = [
    (0x2cacdc4, 0x2caced0, 0xbc993d11688ed9c7),
    (0x1e58f7c, 0x1e59078, 0x1e7f71cd9dd47ed4),
];
/// The channel menu's Mute, which has no element id either: what fills its submenu, and the click
/// that unmutes. Both items are made by `+0x2c7a5d0`, a category's too.
const MUTE_HANDLERS: [(u64, u64, u64); 2] = [
    (0x2c9f9a0, 0x2c9f9d4, 0x9590488709382853),
    (0x2c9f82c, 0x2c9f908, 0x6c669c4635f7b6d1),
];

#[repr(C)] struct Item([u64; ITEM / 8]);
#[repr(C)] struct Entry([u64; ENTRY / 8]);
type EntryNew = unsafe extern "C-unwind" fn(*const [u64; 3], u32, u32) -> Entry;
type Push = unsafe extern "C-unwind" fn(*mut [u64; 3], *const Item);
/// Size, then alignment.
type Alloc = unsafe extern "C-unwind" fn(usize, usize) -> *mut u8;
type DropItem = unsafe extern "C-unwind" fn(*mut Item);

struct Fns { entry_new: u64, push: u64, alloc: u64, drop_item: Option<u64>, mark_read: Vec<u64>, mute: Vec<u64>, own: Option<Own> }
/// For lines of Vinny's own ([`Line`]): text to an owned `SharedString`, "Leave Group"'s click
/// handler, and what opens a menu.
struct Own { string: u64, leave_group: u64, open: u64, position: u64, update: u64 }
static FNS: OnceLock<Fns> = OnceLock::new();

thread_local! {
    /// Builder calls under way on this thread, innermost last.
    static CALLS: RefCell<Vec<Call>> = const { RefCell::new(Vec::new()) };
}

/// A builder call: which, its out Vec, its target, whether the target's text is a selection,
/// and what the message menu's props say that `menu_plugins.rs` wants.
#[derive(Default)]
struct Call { which: u64, out: u64, subject: Option<MenuSubject>, selected: bool, props: crate::menu_plugins::Props }

fn begin(call: Call) {
    CALLS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 32 { c.remove(0); }
        c.push(call);
    });
}
fn end() -> Option<Call> { CALLS.with(|c| c.borrow_mut().pop()) }

fn word(b: &[u8], i: usize) -> u64 { u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()) }

/// A Discord id (snowflake), not a small number or a pointer-sized accident.
fn id(v: u64) -> Option<u64> { (v >> 22 != 0 && v >> 63 == 0).then_some(v) }

/// What the menu a builder makes is about, from its arguments.
fn subject(kind: MenuKind, r: &[u64; 9]) -> Option<MenuSubject> {
    let mut s = MenuSubject { kind, me: crate::gateway::screen_account(), ..MenuSubject::default() };
    match kind {
        MenuKind::Guild => s.guild_id = Some(id(r[0])?),
        MenuKind::Channel | MenuKind::GroupDm => s.channel_id = Some(id(r[0])?),
        MenuKind::User => {
            s.user_id = id(r[0]);
            // x3 = the menu's context: an Option<channel id> first, the DM it was opened from.
            let ctx = safe_read(r[3], 16)?;
            if word(&ctx, 0) & 1 == 1 { s.channel_id = id(word(&ctx, 1)); }
            // x1 = whether it was opened in a server, x2 = that server.
            if r[1] & 1 == 1 { s.guild_id = id(r[2]); }
        }
        MenuKind::Message => {
            // x0 = the menu's props (the builder drops them before returning): channel at +0x90, message at +0x98.
            let p = safe_read(r[0] + MESSAGE_PROPS_IDS, 16)?;
            s.channel_id = Some(id(word(&p, 0))?);
            s.message_id = Some(id(word(&p, 1))?);
        }
    }
    Some(s)
}

/// The channel and message a message menu is about, from its props; only where the cache's lock
/// is known to be free before the builder runs ([`MESSAGE_WITNESSES`]).
pub(crate) fn message_ids(props: u64) -> Option<(u64, u64)> {
    if !TEXT.load(std::sync::atomic::Ordering::Relaxed) { return None; }
    let p = safe_read(props.checked_add(MESSAGE_PROPS_IDS)?, 16)?;
    Some((id(word(&p, 0))?, id(word(&p, 1))?))
}

/// The text selected in the message a menu opens on, from the menu's props.
pub(crate) fn selected(props: u64) -> Option<String> {
    if !TEXT.load(std::sync::atomic::Ordering::Relaxed) { return None; }
    let s = safe_read(props.checked_add(MESSAGE_PROPS_SELECTED)?, 24)?;
    let (cap, ptr, len) = (word(&s, 0), word(&s, 1), word(&s, 2));
    if cap == u64::MAX || len == 0 || len > cap || len > LONGEST_SELECTED { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

/// Puts the text in a message menu's subject, if a plugin wants it: the selected
/// text (then true), else the message's. Before the builder runs: it takes the
/// cache's lock itself, so this thread doesn't hold it yet.
fn with_text(s: &mut MenuSubject, props: u64) -> bool {
    if s.kind != MenuKind::Message || !TEXT.load(std::sync::atomic::Ordering::Relaxed) || !crate::native::message_text_wanted() { return false; }
    s.text = selected(props);
    if s.text.is_some() { return true; }
    s.text = crate::message_text::for_menu(s);
    false
}

extern "C" fn before(which: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let regs = unsafe { &*regs };
        let kind = BUILDERS.get(which as usize).map_or(MenuKind::User, |b| b.kind);
        let mut s = if which < ROW { subject(kind, regs) } else { person(which, regs) };
        // A failure here must not lose the call below: the menu would go without its items.
        let selected = s.as_mut().is_some_and(|s| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| with_text(s, regs[0]))).unwrap_or(false));
        let props = if s.is_some() && kind == MenuKind::Message { std::panic::catch_unwind(|| crate::menu_plugins::props(regs[0])).unwrap_or_default() } else { Default::default() };
        begin(Call { which, out: regs[8], subject: s, selected, props });
    });
}

/// Whom a menu of [`PEOPLE`] is about.
fn person(which: u64, r: &[u64; 9]) -> Option<MenuSubject> {
    let guild_id = (which == THREE_DOTS && r[1] as u32 & 1 == 1).then_some(r[2]);
    Some(MenuSubject { kind: MenuKind::User, user_id: Some(id(r[0])?), guild_id, me: crate::gateway::screen_account(), ..MenuSubject::default() })
}

extern "C" fn row_before(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let regs = unsafe { &*regs };
        let s = subject(MenuKind::Message, regs);
        begin(Call { which: ROW, out: regs[8], subject: s, ..Call::default() });
    });
}

/// The quick-reaction row is built: empty it if a plugin hides it.
extern "C" fn row_after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let Some(Call { which: ROW, out, subject: Some(s), .. }) = end() else { return };
        let Some(drop) = FNS.get().and_then(|f| f.drop_item) else { return };
        if !vec_at(out).is_some_and(|(_, len)| len > 0) { return; }
        if !crate::native::menu_plan(s).hide.contains(&QUICK_REACTIONS) { return; }
        let taken = unsafe { take_items(std::mem::transmute::<usize, DropItem>(drop as usize), out, |_| true) };
        if taken > 0 && first_open(ROW as usize) { crate::log(&format!("menu: took the quick-reaction row out ({taken} items) for the first time")); }
    });
}

extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let Some(Call { which, out, subject: s, selected, props }) = end() else { return };
        let Some(f) = FNS.get() else { return };
        let first = first_open(which as usize);
        let built = if first { shape(out, &f.mark_read) } else { String::new() };
        // An empty menu: the builder had nothing to show (no such channel...). Plugins don't know [`PEOPLE`]'s.
        let plan = match &s {
            Some(s) if which < ROW && vec_at(out).is_some_and(|(_, len)| len > 0) => crate::native::menu_plan(s.clone()),
            _ => MenuPlan::default(),
        };
        let hidden = match f.drop_item {
            Some(d) if !plan.hide.is_empty() => unsafe { hide_items(std::mem::transmute::<usize, DropItem>(d as usize), out, &plan.hide) },
            _ => 0,
        };
        let mut added = match &s { Some(s) => unsafe { add_items(f, out, s, selected, &plan.items) }, None => 0 };
        if let Some(s) = &s { added += unsafe { add_pins(f, out, s) }; }
        // In the order of the plugins' names, as Vencord asks them.
        let more = if which < ROW { s.as_ref().map(|s| crate::menu_plugins::lines(s, props)).unwrap_or_default() }
            else if let (THREE_DOTS, Some(user)) = (which, s.as_ref().and_then(|s| s.user_id)) { crate::menu_plugins::on_profile(user, s.as_ref().and_then(|s| s.guild_id)) }
            else { Default::default() };
        for (place, lines) in more.early { added += unsafe { add_with(f, out, place, &lines) }; }
        if let Some((id, server)) = s.as_ref().and_then(about) { added += unsafe { add_openers(f, out, id, server) }; }
        for (place, lines) in more.late { added += unsafe { add_with(f, out, place, &lines) }; }
        let first_hidden = hidden > 0 && first_hide();
        if first { log_first(which as usize, &s, &built, added, hidden); }
        else if first_hidden { crate::log(&format!("menu: took {hidden} of Discord's items out of a menu for the first time")); }
    });
}

/// Whether items are taken out for the first time this run (for the log).
fn first_hide() -> bool {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    !DONE.swap(true, std::sync::atomic::Ordering::Relaxed)
}

/// Whether this is the first time this menu opens (once per run).
fn first_open(which: usize) -> bool {
    static SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    which < 32 && SEEN.fetch_or(1 << which, std::sync::atomic::Ordering::Relaxed) & (1 << which) == 0
}

/// A menu as Discord built it, for the log: how many items and separators, and
/// how "Mark As Read" was found. Counts only: element ids can hold names (a DM's
/// mute row is "row-mute--" and the user's name).
fn shape(out: u64, handlers: &[u64]) -> String {
    let Some((ptr, len)) = vec_at(out) else { return "unreadable".into() };
    let at = |i: usize| ptr + (i * ITEM) as u64;
    let seps = (0..len).filter(|&i| kind_of(at(i)) == Some(SEPARATOR)).count();
    let by_id = |i: usize| item_id(at(i)).is_some_and(|id| mark_read_id(&id));
    let mark = (0..len).find(|&i| is_mark_read(at(i), handlers)).map_or("Mark As Read not found".to_string(), |i| {
        format!("Mark As Read item {i}, by its {}", if by_id(i) { "id" } else { "handler" })
    });
    format!("{len} items, {seps} of them separators; {mark}")
}

/// An action item's click handler: the address of its `call` (vtable slot 5).
fn handler_call(item: u64) -> Option<u64> {
    let w = safe_read(item, 32)?;
    if word(&w, 0) != ACTION || word(&w, 1) != 0 { return None; }
    safe_read(word(&w, 3) + 5 * 8, 8).map(|b| word(&b, 0))
}

/// Whether an item is the channel menu's Mute: a click, or a submenu's content (after the kind, its `Rc` and vtable).
fn is_mute(item: u64, handlers: &[u64]) -> bool {
    let fills = || {
        let w = safe_read(item, 32)?;
        if word(&w, 0) != 0 { return None; }
        safe_read(word(&w, 2).checked_add(5 * 8)?, 8).map(|b| word(&b, 0))
    };
    handler_call(item).or_else(fills).is_some_and(|f| handlers.contains(&f))
}

/// Logs a menu's first opening: whether its target was read (no ids), its shape, what changed.
fn log_first(which: usize, s: &Option<MenuSubject>, built: &str, added: usize, hidden: usize) {
    let Some(name) = BUILDERS.get(which).map(|b| b.name).or_else(|| PEOPLE.get(which.checked_sub(FIRST_PERSON as usize)?).map(|b| b.0)) else { return };
    let read = match s {
        None => "not read".to_string(),
        Some(s) => [("channel", s.channel_id), ("message", s.message_id), ("server", s.guild_id), ("user", s.user_id)]
            .iter().filter(|(_, v)| v.is_some()).map(|(n, _)| *n).collect::<Vec<_>>().join(" + "),
    };
    crate::log(&format!("menu: first {name} menu: target {read}; {built}; {added} added, {hidden} taken out"));
}

/// The `{cap, ptr, len}` of the Vec at `out`.
fn vec_at(out: u64) -> Option<(u64, usize)> {
    let v = safe_read(out, 24)?;
    let (ptr, len) = (word(&v, 1), word(&v, 2) as usize);
    (len <= 1024).then_some((ptr, len))
}

/// A `SharedString`'s text: first byte a length up to 23 (text inline), 24
/// (static: address, length) or 25 (`Arc<str>`: address of the counts, length).
pub(crate) fn shared_string(at: u64) -> Option<String> {
    let w = safe_read(at, 24)?;
    let bytes = match w[0] {
        n @ 0..=23 => w[1..1 + n as usize].to_vec(),
        24 => safe_read(word(&w, 1), word(&w, 2) as usize)?,
        25 => safe_read(word(&w, 1) + 16, word(&w, 2) as usize)?,
        _ => return None,
    };
    String::from_utf8(bytes).ok()
}

fn kind_of(item: u64) -> Option<u64> { safe_read(item, 8).map(|b| word(&b, 0)) }

/// An item's element id. Discord's accessor: the entry is at +0x20 for an
/// action, +0x30 for kinds 0, 1 and 3, absent otherwise.
fn item_id(item: u64) -> Option<String> {
    let entry = match kind_of(item)? { ACTION => 0x20, 0 | 1 | 3 => 0x30, _ => return None };
    let at = item + entry + ENTRY_ID as u64;
    if safe_read(at, 1)?[0] == 0xff { return None; }
    shared_string(at)
}

/// The icon on every "Copy ... ID" (`Id`).
const COPY_ID: u16 = 0x162;
fn item_icon(item: u64) -> Option<u16> {
    let entry = match kind_of(item)? { ACTION => 0x20, 0 | 1 | 3 => 0x30, _ => return None };
    safe_read(item + entry + ENTRY_ICON as u64, 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

/// Whether the menu in `out` has a "Copy ... ID": Discord shows those in Developer Mode only.
pub(crate) fn has_copy_id(out: u64) -> bool {
    vec_at(out).is_some_and(|(ptr, len)| (0..len).any(|i| item_icon(ptr + (i * ITEM) as u64) == Some(COPY_ID)))
}

/// Whether an element id is "Mark As Read"'s (`mark-channel-read` on DMs,
/// `mark-guild-read` on servers) or that of the "Mark Unread" Discord puts in its
/// place where there's nothing unread (channels, DMs and group DMs).
fn mark_read_id(id: &str) -> bool {
    (id.starts_with("mark-") && id.ends_with("-read")) || id == "mark-channel-unread"
}

/// Whether an item is "Mark As Read" (or "Mark Unread" in its place): by its
/// element id, or, where it has none, by its click handler.
fn is_mark_read(item: u64, handlers: &[u64]) -> bool {
    item_id(item).is_some_and(|id| mark_read_id(&id))
        || handler_call(item).is_some_and(|f| handlers.contains(&f))
}

/// Where Vencord puts the sidebar menus' item: at the end of the group holding
/// "Mark As Read". The index to insert at, if the menu has one.
fn end_of_mark_read_group(ptr: u64, len: usize, handlers: &[u64]) -> Option<usize> {
    let at = |i: usize| ptr + (i * ITEM) as u64;
    let mark = (0..len).find(|&i| is_mark_read(at(i), handlers))?;
    Some((mark + 1..len).find(|&i| kind_of(at(i)) == Some(SEPARATOR)).unwrap_or(len))
}

/// Takes the items with an id in `hide` out of the menu in `out`, with the
/// separators that leaves at the start, at the end or doubled; how many went.
/// The Vec is put right (kept items moved down, length lowered) before anything
/// is dropped, so a failing drop can only leak.
unsafe fn hide_items(drop: DropItem, out: u64, hide: &[&str]) -> usize { unsafe {
    take_items(drop, out, |item| item_id(item).is_some_and(|id| hide.contains(&id.as_str())))
}}

/// Takes the items `pick` chooses (by address) out of the menu in `out`, as `hide_items`.
unsafe fn take_items(drop: DropItem, out: u64, pick: impl Fn(u64) -> bool) -> usize { unsafe {
    let Some((ptr, len)) = vec_at(out) else { return 0 };
    let at = |i: usize| ptr + (i * ITEM) as u64;
    let is_sep = |i: usize| kind_of(at(i)) == Some(SEPARATOR);
    let gone: Vec<bool> = (0..len).map(|i| pick(at(i))).collect();
    if !gone.contains(&true) { return 0; }
    let mut keep: Vec<usize> = Vec::with_capacity(len);
    for i in (0..len).filter(|&i| !gone[i]) {
        if is_sep(i) && keep.last().is_none_or(|&k| is_sep(k)) { continue; }
        keep.push(i);
    }
    while keep.last().is_some_and(|&k| is_sep(k)) { keep.pop(); }
    let taken: Vec<Item> = (0..len).filter(|i| !keep.contains(i)).map(|i| (at(i) as *const Item).read()).collect();
    for (n, &i) in keep.iter().enumerate() {
        if n != i { std::ptr::copy(at(i) as *const Item, at(n) as *mut Item, 1); }
    }
    (out as *mut u64).add(2).write(keep.len() as u64);
    let count = taken.len();
    for mut item in taken {
        drop(&mut item);
        std::mem::forget(item); // dropped by Discord
    }
    count
}}

/// Adds `items` (for `s`, whose text is a selection or not) to the menu in
/// `out`; how many items went in.
unsafe fn add_items(f: &Fns, out: u64, s: &MenuSubject, selected: bool, items: &[MenuItem]) -> usize { unsafe {
    let Some((ptr, len)) = vec_at(out) else { return 0 };
    if len == 0 || items.is_empty() { return 0; }
    let (placed, usual): (Vec<&MenuItem>, Vec<&MenuItem>) = items.iter().partition(|i| i.style.after.is_some());
    let push: Push = std::mem::transmute(f.push as usize);
    let place = if s.kind == MenuKind::Message { None } else { end_of_mark_read_group(ptr, len, &f.mark_read) };
    let mut added = 0;
    if place.is_none() && !usual.is_empty() {
        // A group of their own at the end.
        let mut sep = Item([0; ITEM / 8]);
        sep.0[0] = SEPARATOR;
        push(out as *mut [u64; 3], &sep);
        added += 1;
    }
    for i in usual {
        let Some(item) = action(f, i, s, selected) else { continue };
        push(out as *mut [u64; 3], &item);
        std::mem::forget(item); // moved into the Vec
        added += 1;
    }
    // Into the "Mark As Read" group: what was added moves from the end to there.
    if let Some(at) = place && added > 0 { last_to(out, at, added, len + added); }
    // Right after one of Discord's items, each as Vencord's `splice` puts it: the
    // last one is nearest. Without Discord's item, none.
    for i in placed {
        let Some((ptr, len)) = vec_at(out) else { break };
        let Some(at) = i.style.after.and_then(|after| (0..len).find(|&n| item_id(ptr + (n * ITEM) as u64).as_deref() == Some(after))) else { continue };
        let Some(item) = action(f, i, s, selected) else { continue };
        push(out as *mut [u64; 3], &item);
        std::mem::forget(item); // moved into the Vec
        last_to(out, at + 1, 1, len + 1);
        added += 1;
    }
    added
}}

/// Moves the last `n` items of the menu in `out` to the place `at`, if it has `len` items.
unsafe fn last_to(out: u64, at: usize, n: usize, len: usize) { unsafe {
    if let Some((ptr, now)) = vec_at(out) && now == len && at + n < len {
        let all = std::slice::from_raw_parts_mut(ptr as *mut u8, now * ITEM);
        all[at * ITEM..].rotate_right(n * ITEM);
    }
}}

/// Element ids of the items, one per tag, kept for good (Discord's entries hold them as static strings).
static IDS: Mutex<Option<HashMap<u32, &'static str>>> = Mutex::new(None);

fn element_id(tag: u32) -> &'static str {
    let mut ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
    ids.get_or_insert_with(HashMap::new).entry(tag).or_insert_with(|| Box::leak(format!("vinny-menu-{tag}").into_boxed_str()))
}

/// `icons/Language.svg`, the "文A" of Discord's own Translate item.
pub const TRANSLATE: u16 = 0x178;

/// `icons/LinkExternalMedium.svg`, the box with an arrow out of it (Vencord's `OpenExternalIcon`).
const OPEN_EXTERNAL: u16 = 0x17f;

/// Discord's icon numbers: the place in its alphabetical list of icon names.
/// Clock and Trash are also what its own items use (Reminder, Delete Message).
fn icon(i: MenuIcon) -> u16 {
    match i { MenuIcon::Clock => 0x88, MenuIcon::Trash => 0x288, MenuIcon::Eye => 0x11f, MenuIcon::Translate => TRANSLATE, MenuIcon::OpenExternal => OPEN_EXTERNAL }
}

/// Sets an entry's id, icon and colour where Discord's setters put them.
fn style_entry(entry: &mut [u64; ENTRY / 8], id: &'static str, style: MenuStyle) {
    let b = unsafe { std::slice::from_raw_parts_mut(entry.as_mut_ptr() as *mut u8, ENTRY) };
    // The id: a static SharedString over the none `Entry::new` leaves (nothing to drop).
    b[ENTRY_ID..ENTRY_ID + 8].copy_from_slice(&0x18u64.to_le_bytes());
    b[ENTRY_ID + 8..ENTRY_ID + 16].copy_from_slice(&(id.as_ptr() as u64).to_le_bytes());
    b[ENTRY_ID + 16..ENTRY_ID + 24].copy_from_slice(&(id.len() as u64).to_le_bytes());
    if let Some(i) = style.icon { b[ENTRY_ICON..ENTRY_ICON + 2].copy_from_slice(&icon(i).to_le_bytes()); }
    if style.danger { b[ENTRY_COLOUR] = DANGER; }
}

/// What a Vinny item's click handler holds: its plugin item and the menu's target.
#[repr(C)]
struct Click {
    tag: u64, kind: u64, message: u64, channel: u64, guild: u64, user: u64,
    /// The text the menu opened with, and whether it is a selection. Vinny's own
    /// memory, freed by [`drop_click`] when Discord drops the handler.
    text: Option<Box<str>>, selected: bool,
}
/// An `Rc<dyn Fn>`'s allocation: the counts, then the closure.
#[repr(C)]
struct RcBox { strong: u64, weak: u64, click: Click }

const KINDS: [MenuKind; 5] = [MenuKind::Message, MenuKind::Channel, MenuKind::User, MenuKind::GroupDm, MenuKind::Guild];

/// One action item: Discord's entry with the label and style, Vinny's click handler.
unsafe fn action(f: &Fns, i: &MenuItem, s: &MenuSubject, selected: bool) -> Option<Item> { unsafe {
    let entry_new: EntryNew = std::mem::transmute(f.entry_new as usize);
    let alloc: Alloc = std::mem::transmute(f.alloc as usize);
    // Discord frees it (Rc drop → its dealloc with the vtable's size and align), so it allocates it.
    let rc = alloc(std::mem::size_of::<RcBox>(), std::mem::align_of::<RcBox>()) as *mut RcBox;
    if rc.is_null() { return None; }
    rc.write(RcBox {
        strong: 1,
        weak: 1,
        click: Click {
            tag: i.tag as u64,
            kind: KINDS.iter().position(|k| *k == s.kind).unwrap_or(0) as u64,
            message: s.message_id.unwrap_or(0),
            channel: s.channel_id.unwrap_or(0),
            guild: s.guild_id.unwrap_or(0),
            user: s.user_id.unwrap_or(0),
            text: s.text.as_deref().map(Into::into),
            selected,
        },
    });
    let label = crate::settings_page::static_string(i.label);
    // `Entry::new` takes the label (a static one owns nothing).
    let mut entry = entry_new(&label as *const _ as *const [u64; 3], 0, 0);
    std::mem::forget(label);
    style_entry(&mut entry.0, element_id(i.tag), i.style);
    let mut item = Item([0; ITEM / 8]);
    item.0[0] = ACTION;
    item.0[1] = 0; // a plain handler
    item.0[2] = rc as u64;
    item.0[3] = &CLICK as *const VTable as u64;
    item.0[4..4 + ENTRY / 8].copy_from_slice(&entry.0);
    std::mem::forget(entry); // moved into the item
    Some(item)
}}

// ------------------------------------------------------------------ lines of Vinny's own

/// The text to a `SharedString` that owns it: `(address, length) -> SharedString` through x8.
const STRING: (u64, u64, u64) = (0xab8832c, 0xab883bc, 0xb770313be5f4926e);
/// "Leave Group"'s click handler: the item has no element id.
const LEAVE_GROUP: (u64, u64, u64) = (0x1e590a4, 0x1e590f8, 0x2f62a47c38e184a9);
/// Opens a menu of a Vec of items: `(&mut Workspace, x, y, key, length, &items (moved), &options
/// (moved), &mut Context<Workspace>)`; and where the mouse was at an event, `(&event, window)`
/// through x8.
const OPEN: (u64, u64, u64) = (0x713756c, 0x7137670, 0xdb761e37761a9580);
const POSITION: (u64, u64, u64) = (0x9f37104, 0x9f371b0, 0xc81accd63ab844ad);
/// gpui's update of an entity (as `question.rs` uses it).
const UPDATE: (u64, u64, u64) = (0xa9e7b14, 0xa9e7d28, 0xa50d849f73b4cf23);
/// Relied on: the opener and its body (the options' layout), the tidying of the items, and
/// Discord's "Add to Group" (the submenu's layout).
const OWN_WITNESSES: [(u64, u64, u64); 4] = [
    (0x7258794, 0x72587fc, 0xc8d37cd355baa1e8),
    (0x725760c, 0x7257d98, 0x3114fa70efa594d6),
    (0x7238eb0, 0x7238f7c, 0x91d17b2421ab2870),
    (0x1e25a78, 0x1e25b28, 0x36916422252da58c),
];
/// A submenu, its content made when it is needed; its entry's place; no click on the item itself.
const SUBMENU: u64 = 1;
const SUBMENU_ENTRY: usize = 0x30;
const NO_CLICK: u64 = 2;
/// An item that draws itself: after the kind, an `Rc<dyn Fn>` ([`DROP_ITEM`] drops it as one).
const DRAWN: u64 = 6;
/// Which click handler an item has (its second word): 0 asks for the menu's view, this one doesn't.
const VIEWLESS: u64 = 1;
/// Set to 0 in the App, an event goes no further.
const PROPAGATE: u64 = 0x5f0;

/// What a line does when it is clicked, with gpui's window and app. UI thread.
pub(crate) type Act = std::rc::Rc<dyn Fn(u64, u64)>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Colour { Normal = 0, Brand = 1, Danger = DANGER }
/// A line of a menu that Vinny fills itself, on Discord's UI thread. The label is the user's
/// words: never logged.
#[derive(Clone)]
pub(crate) enum Line {
    Separator,
    Item(String, Colour, Act),
    /// An item with a checkbox, ticked or not.
    Check(String, bool, Act),
    Rich(Rich),
    /// The same for a menu that has no view behind it, such as the media viewer's: it leaves out
    /// a click handler that asks for one.
    Viewless(Rich),
    /// One with a checkbox, ticked or not.
    ViewlessCheck(Rich, bool),
    /// The same in red.
    Red(Rich),
    /// An item that opens `lines` beside it.
    Sub { id: &'static str, label: String, icon: Option<u16>, lines: Vec<Line> },
    /// An item that draws itself: the `Rc` and vtable of its content's function, made when the
    /// menu is.
    Drawn(std::rc::Rc<dyn Fn() -> Option<[u64; 2]>>),
}
/// An item with an element id, and one of Discord's icons (by number).
#[derive(Clone)]
pub(crate) struct Rich { pub id: &'static str, pub label: String, pub icon: Option<u16>, pub act: Act }

/// Where lines go in a menu, as Vencord's plugins say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// `children.push(item)`: after everything, with a separator, but none between two of these. One that brings its own separator always has it.
    End,
    /// `children.splice(-1, 0, group)`: a group of their own before the last one.
    BeforeLast,
    /// `findGroupChildrenByChildId(id).push(item)`: last in the group that has this item. Nowhere without it.
    GroupOf(&'static str),
    /// The same, but without that item [`Place::BeforeLast`].
    GroupOrBeforeLast(&'static str),
    /// Last in the group with the channel menu's Mute. Nowhere without it.
    MuteGroup,
    /// In the place of this item. Nowhere without it.
    InsteadOf(&'static str),
    /// `group.splice(-1, 0, item)` with Copy ID's group: before that group's last item; without one, [`Place::BeforeLast`].
    BeforeLastItem,
    /// `group.splice(i - 1, 0, item)`, `i` being where this item is in its group: before the one above it. The first of its group: before the group's last. Nowhere without it.
    OneBefore(&'static str),
    /// Before this many of the menu's items (past the end: after them), with no separator.
    At(usize),
}

/// Discord's icons these items use: `Link`, `Image`, `Copy`, `MagnifyingGlass`, `AngleBrackets`, the box with an arrow, `PrivacyAndSafety`, `CircleInformation` and `ScreenArrow`.
pub(crate) mod icons {
    pub const LINK: u16 = 0x17e;
    pub const IMAGE: u16 = 0x164;
    pub const PENCIL: u16 = 0x1ec;
    pub const COPY: u16 = 0x99;
    pub const SEARCH: u16 = 0x18b;
    pub const BRACKETS: u16 = 0x7;
    pub const OPEN_EXTERNAL: u16 = super::OPEN_EXTERNAL;
    pub const SAFETY: u16 = 0x200;
    pub const INFO: u16 = 0x7b;
    pub const SETTINGS: u16 = 0x22a;
    pub const SCREEN: u16 = 0x221;
    /// `PlusMedium` and `Trash`.
    pub const PLUS: u16 = 0x1fc;
    pub const TRASH: u16 = 0x288;
}

/// The two closures behind the `Rc`s Discord holds: a line's click, a submenu's content.
#[repr(C)] struct RcAct { strong: u64, weak: u64, act: Act }
#[repr(C)] struct RcLines { strong: u64, weak: u64, lines: Vec<Line> }

unsafe extern "C" fn drop_act(at: *mut Act) { let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { std::ptr::drop_in_place(at) })); }
unsafe extern "C" fn drop_lines(at: *mut Vec<Line>) { let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { std::ptr::drop_in_place(at) })); }
/// A menu item's click handler: (closure, &mut Workspace, window, &mut Context), as "Leave Group"'s
/// takes them: the Context starts with the App.
unsafe extern "C-unwind" fn acted(act: *const Act, _: u64, window: u64, cx: *const u64) -> bool {
    // The menu, and this closure with it, can go while it runs.
    let (act, app) = unsafe { ((*act).clone(), *cx) };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(window, app))).is_ok()
}
/// The same for an item without a view: (closure, window, app).
unsafe extern "C-unwind" fn acted_viewless(act: *const Act, window: u64, app: u64) {
    let act = unsafe { (*act).clone() };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(window, app)));
}
/// A submenu's content: new items at each call, in a Vec through x8.
unsafe extern "C-unwind" fn content(lines: *const Vec<Line>, _workspace: u64, _cx: u64) -> Words {
    Words(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { FNS.get().map(|f| items(f, &*lines)) })).ok().flatten().unwrap_or(NO_ITEMS))
}
/// Three words returned through x8.
#[repr(C)] pub(crate) struct Words(pub [u64; 3]);
const NO_ITEMS: [u64; 3] = [0, 8, 0];
static ACT: VTable = VTable([
    drop_act as *const (), std::mem::size_of::<Act>() as *const (), std::mem::align_of::<Act>() as *const (),
    acted as *const (), acted as *const (), acted as *const (),
]);
static ACT_VIEWLESS: VTable = VTable([
    drop_act as *const (), std::mem::size_of::<Act>() as *const (), std::mem::align_of::<Act>() as *const (),
    acted_viewless as *const (), acted_viewless as *const (), acted_viewless as *const (),
]);
static LINES: VTable = VTable([
    drop_lines as *const (), std::mem::size_of::<Vec<Line>>() as *const (), std::mem::align_of::<Vec<Line>>() as *const (),
    content as *const (), content as *const (), content as *const (),
]);

/// An action item that does `act`; the entry takes the label (a `SharedString`) over.
unsafe fn act_item(f: &Fns, label: impl FnOnce() -> [u64; 3], act: Act) -> Option<Item> { unsafe {
    let entry_new: EntryNew = std::mem::transmute(f.entry_new as usize);
    let alloc: Alloc = std::mem::transmute(f.alloc as usize);
    let rc = alloc(std::mem::size_of::<RcAct>(), std::mem::align_of::<RcAct>()) as *mut RcAct;
    if rc.is_null() { return None; }
    rc.write(RcAct { strong: 1, weak: 1, act });
    let entry = entry_new(&label(), 0, 0);
    let mut item = Item([0; ITEM / 8]);
    item.0[..4].copy_from_slice(&[ACTION, 0, rc as u64, &ACT as *const VTable as u64]);
    item.0[4..4 + ENTRY / 8].copy_from_slice(&entry.0);
    Some(item)
}}

unsafe fn line(f: &Fns, l: &Line) -> Option<Item> { unsafe {
    let string: unsafe extern "C-unwind" fn(*const u8, usize) -> [u64; 3] = std::mem::transmute(f.own.as_ref()?.string as usize);
    match l {
        Line::Separator => Some(separator()),
        Line::Item(label, colour, act) => {
            let mut item = act_item(f, || string(label.as_ptr(), label.len()), act.clone())?;
            (item.0.as_mut_ptr() as *mut u8).add(0x20 + ENTRY_COLOUR).write(*colour as u8);
            Some(item)
        }
        Line::Check(label, on, act) => {
            let mut item = act_item(f, || static_label(""), act.clone())?;
            // The entry anew, as one that has a box. The one it replaces is never dropped,
            // so its label owns nothing.
            let entry_new: EntryNew = std::mem::transmute(f.entry_new as usize);
            let entry = entry_new(&string(label.as_ptr(), label.len()), 1, u32::from(*on));
            item.0[4..4 + ENTRY / 8].copy_from_slice(&entry.0);
            Some(item)
        }
        Line::ViewlessCheck(r, on) => {
            let mut item = line(f, &Line::Check(r.label.clone(), *on, r.act.clone()))?;
            (item.0[1], item.0[3]) = (VIEWLESS, &ACT_VIEWLESS as *const VTable as u64);
            name_entry(&mut item, 0x20, r.id, r.icon);
            Some(item)
        }
        Line::Rich(r) | Line::Viewless(r) | Line::Red(r) => {
            let mut item = act_item(f, || string(r.label.as_ptr(), r.label.len()), r.act.clone())?;
            if matches!(l, Line::Viewless(_)) { (item.0[1], item.0[3]) = (VIEWLESS, &ACT_VIEWLESS as *const VTable as u64); }
            name_entry(&mut item, 0x20, r.id, r.icon);
            if matches!(l, Line::Red(_)) { (item.0.as_mut_ptr() as *mut u8).add(0x20 + ENTRY_COLOUR).write(DANGER); }
            Some(item)
        }
        Line::Sub { id, label, icon, lines } => {
            let mut item = submenu(f, id, string(label.as_ptr(), label.len()), lines.clone())?;
            name_entry(&mut item, SUBMENU_ENTRY, id, *icon);
            Some(item)
        }
        Line::Drawn(make) => {
            let mut item = Item([0; ITEM / 8]);
            item.0[0] = DRAWN;
            item.0[1..3].copy_from_slice(&make()?);
            Some(item)
        }
    }
}}

fn separator() -> Item {
    let mut item = Item([0; ITEM / 8]);
    item.0[0] = SEPARATOR;
    item
}

/// What becomes of an item of Discord's full message menu in [`replace`].
pub(crate) enum Fate {
    Keep,
    Out,
    /// It does what the short menu's item with this handler (a vtable) does. Without that item: out.
    As(u64),
    Click(Act),
}

/// How [`replace`] makes one menu of two.
pub(crate) struct Merge<'a> {
    /// Discord's dealloc `(ptr, size, align)`.
    pub free: u64,
    /// By element id.
    pub fate: &'a dyn Fn(Option<&str>) -> Fate,
    /// The short menu's item with this handler (a vtable) goes last in the group with Copy Message ID.
    pub author: u64,
    /// And its item with this one goes first: Copy, of the selected text.
    pub copy: u64,
}

/// Puts the full message menu `full` (moved) after the items `row` (moved) in the place of the
/// menu in `out`. False, and `out` as it was, if `full` or `out` is empty or can't be read.
///
/// # Safety
/// On Discord's UI thread; all three are `Vec<MenuItem>`s of Discord's.
pub(crate) unsafe fn replace(out: u64, row: [u64; 3], full: [u64; 3], how: &Merge) -> bool { unsafe {
    let Some((f, drop)) = FNS.get().and_then(|f| Some((f, f.drop_item?))) else { return false };
    replace_with(f, std::mem::transmute::<usize, DropItem>(drop as usize), out, row, full, how)
}}

unsafe fn replace_with(f: &Fns, drop: DropItem, out: u64, row: [u64; 3], full: [u64; 3], how: &Merge) -> bool { unsafe {
    let push: Push = std::mem::transmute(f.push as usize);
    let free: unsafe extern "C-unwind" fn(u64, usize, usize) = std::mem::transmute(how.free as usize);
    let (Some((short, count)), Some((ptr, len))) = (vec_at(out), vec_at(&full as *const _ as u64)) else { return false };
    if count == 0 || len == 0 { return false; }
    let at = |ptr: u64, i: usize| (ptr + (i * ITEM) as u64) as *const Item;
    let mut old: Vec<Option<Item>> = (0..count).map(|i| Some(at(short, i).read())).collect();
    let with = |old: &mut Vec<Option<Item>>, handler: u64| {
        let i = old.iter().position(|i| i.as_ref().is_some_and(|i| i.0[0] == ACTION && i.0[3] == handler))?;
        old[i].take()
    };
    let (mut kept, mut gone): (Vec<Item>, Vec<Item>) = Default::default();
    if let Some(copy) = with(&mut old, how.copy) { kept.extend([copy, separator()]); }
    let mut ids_group = false;
    let mut author = with(&mut old, how.author);
    for i in 0..len {
        let mut item = at(ptr, i).read();
        if item.0[0] == SEPARATOR {
            if std::mem::take(&mut ids_group) { kept.extend(author.take()); }
            if kept.last().is_some_and(|k| k.0[0] != SEPARATOR) { kept.push(item); }
            continue;
        }
        let id = item_id(at(ptr, i) as u64);
        let other = match (how.fate)(id.as_deref()) {
            Fate::Keep => None,
            Fate::Out => { gone.push(item); continue; }
            Fate::As(handler) => Some(with(&mut old, handler)),
            Fate::Click(act) => Some(act_item(f, || static_label(""), act)),
        };
        match other {
            None => {}
            // The label, icon and id stay; the two swap what a click does (the kind, the `Rc`, its vtable).
            Some(Some(mut other)) if item.0[0] == ACTION => {
                for w in 1..4 { std::mem::swap(&mut item.0[w], &mut other.0[w]); }
                gone.push(other);
            }
            Some(other) => { gone.extend(other); gone.push(item); continue; }
        }
        ids_group |= id.as_deref() == Some("copy-id");
        kept.push(item);
    }
    if ids_group { kept.extend(author.take()); }
    while kept.last().is_some_and(|k| k.0[0] == SEPARATOR) { kept.pop(); }
    gone.extend(author);
    gone.extend(old.into_iter().flatten());
    let mut new = row;
    for item in &kept { push(&mut new, item); } // moved into the Vec: an Item here has no drop
    let was = (out as *mut [u64; 3]).replace(new);
    // Only now: a failing drop can but leak.
    for v in [was, full] { if v[0] != 0 { free(v[1], v[0] as usize * ITEM, 8); } }
    for item in &mut gone { drop(item); }
    true
}}

/// Gives the entry at `at` in an item its id and icon.
fn name_entry(item: &mut Item, at: usize, id: &'static str, icon: Option<u16>) {
    let entry: &mut [u64; ENTRY / 8] = (&mut item.0[at / 8..(at + ENTRY) / 8]).try_into().expect("an entry's size");
    style_entry(entry, id, MenuStyle::default());
    if let Some(icon) = icon { entry[ENTRY_ICON / 8] = entry[ENTRY_ICON / 8] & !0xffff | icon as u64; }
}

/// Whether an item was pushed after the menu's groups by a plugin ([`Place::End`]): such items
/// are each a child of the menu, not a group.
fn pushed(item: u64) -> bool { item_id(item).is_some_and(|id| id.starts_with("vc-") || id == crate::stream_preview::ID || MenuOpener::ALL.iter().any(|o| o.id() == id)) }

/// Puts `lines` into the `Vec<MenuItem>` a builder returned at `out`; how many items went in.
///
/// # Safety
/// On Discord's UI thread, right after the builder.
#[allow(dead_code)] // for menus hooked elsewhere
pub(crate) unsafe fn add(out: u64, place: Place, lines: &[Line]) -> usize { unsafe { FNS.get().map_or(0, |f| add_with(f, out, place, lines)) } }

unsafe fn add_with(f: &Fns, out: u64, place: Place, lines: &[Line]) -> usize { unsafe {
    let Some((ptr, len)) = vec_at(out) else { return 0 };
    if len == 0 || lines.is_empty() { return 0; }
    let at = |i: usize| ptr + (i * ITEM) as u64;
    let is_sep = |i: usize| kind_of(at(i)) == Some(SEPARATOR);
    let find = |id: &str| (0..len).find(|&i| item_id(at(i)).as_deref() == Some(id));
    let group_end = |i: usize| (i..len).find(|&n| is_sep(n)).unwrap_or(len);
    // Only a message's has an id: the others are known by their icon.
    let copy_id = || find("copy-id").or_else(|| (0..len).rev().find(|&i| item_icon(at(i)) == Some(COPY_ID)));
    // Where the last child of the menu starts.
    let last = || if pushed(at(len - 1)) { len - 1 } else { (0..len).rev().find(|&i| is_sep(i) || pushed(at(i))).map_or(0, |i| i + 1) };
    // The index, and whether separators go before and after.
    let (to, before, after) = match place {
        Place::End => (len, !pushed(at(len - 1)) && !matches!(lines[0], Line::Separator), false),
        Place::BeforeLastItem if copy_id().is_some() => (group_end(copy_id().unwrap_or(0)) - 1, false, false),
        Place::GroupOrBeforeLast(id) if let Some(i) = find(id) => (group_end(i), false, false),
        Place::BeforeLast | Place::BeforeLastItem | Place::GroupOrBeforeLast(_) => { let i = last(); (i, i > 0 && !is_sep(i - 1), true) }
        Place::GroupOf(id) => { let Some(i) = find(id) else { return 0 }; (group_end(i), false, false) }
        Place::MuteGroup => { let Some(i) = (0..len).find(|&i| is_mute(at(i), &f.mute)) else { return 0 }; (group_end(i), false, false) }
        Place::OneBefore(id) => {
            let Some(i) = find(id) else { return 0 };
            let start = (0..i).rev().find(|&n| is_sep(n)).map_or(0, |n| n + 1);
            (if i > start { i - 1 } else { group_end(i) - 1 }, false, false)
        }
        Place::At(i) => (i.min(len), false, false),
        Place::InsteadOf(id) => { let (Some(i), Some(_)) = (find(id), f.drop_item) else { return 0 }; (i, false, false) }
    };
    let mut new: Vec<Item> = lines.iter().filter_map(|l| line(f, l)).collect();
    if new.is_empty() { return 0; }
    if before { new.insert(0, separator()); }
    if after { new.push(separator()); }
    let push: Push = std::mem::transmute(f.push as usize);
    let n = new.len();
    for item in &new { push(out as *mut [u64; 3], item); } // moved into the Vec: an Item here has no drop
    last_to(out, to, n, len + n);
    if let (Place::InsteadOf(_), Some(drop)) = (place, f.drop_item) { take_one(std::mem::transmute::<usize, DropItem>(drop as usize), out, to + n); }
    n
}}

/// Takes the item `i` out of the menu in `out`, and only that.
unsafe fn take_one(drop: DropItem, out: u64, i: usize) { unsafe {
    let Some((ptr, len)) = vec_at(out) else { return };
    if i >= len { return; }
    let at = |i: usize| (ptr + (i * ITEM) as u64) as *mut Item;
    let mut gone = at(i).read();
    std::ptr::copy(at(i + 1), at(i), len - i - 1);
    (out as *mut u64).add(2).write(len as u64 - 1);
    drop(&mut gone);
}}

/// Discord's Vec of the items for `lines`.
unsafe fn items(f: &Fns, lines: &[Line]) -> [u64; 3] { unsafe {
    let push: Push = std::mem::transmute(f.push as usize);
    let mut out = NO_ITEMS;
    for item in lines.iter().filter_map(|l| line(f, l)) {
        push(&mut out, &item); // moved into the Vec
    }
    out
}}

/// An item that opens `lines` beside it.
unsafe fn submenu(f: &Fns, id: &'static str, label: [u64; 3], lines: Vec<Line>) -> Option<Item> { unsafe {
    let entry_new: EntryNew = std::mem::transmute(f.entry_new as usize);
    let alloc: Alloc = std::mem::transmute(f.alloc as usize);
    let rc = alloc(std::mem::size_of::<RcLines>(), std::mem::align_of::<RcLines>()) as *mut RcLines;
    if rc.is_null() { return None; }
    rc.write(RcLines { strong: 1, weak: 1, lines });
    let mut entry = entry_new(&label, 0, 0); // takes the label over
    style_entry(&mut entry.0, id, MenuStyle::default());
    let mut item = Item([0; ITEM / 8]);
    item.0[..4].copy_from_slice(&[SUBMENU, rc as u64, &LINES as *const VTable as u64, NO_CLICK]);
    item.0[SUBMENU_ENTRY / 8..(SUBMENU_ENTRY + ENTRY) / 8].copy_from_slice(&entry.0);
    Some(item)
}}

/// A `SharedString` of text that is never freed.
fn static_label(text: &'static str) -> [u64; 3] { [0x18, text.as_ptr() as u64, text.len() as u64] }

/// Where Vencord puts "Pin DMs": right before "Close DM", or first in the group that has
/// "Leave Group".
fn pins_place(kind: MenuKind, ptr: u64, len: usize, leave_group: u64) -> Option<usize> {
    let at = |i: usize| ptr + (i * ITEM) as u64;
    match kind {
        MenuKind::User => (0..len).find(|&i| item_id(at(i)).as_deref() == Some("close-dm")),
        MenuKind::GroupDm => {
            let leave = (0..len).find(|&i| handler_call(at(i)) == Some(leave_group))?;
            Some((0..leave).rev().find(|&i| kind_of(at(i)) == Some(SEPARATOR)).map_or(0, |i| i + 1))
        }
        _ => None,
    }
}

/// PinDMs' submenu in the menu of a DM or group DM; how many items went in.
unsafe fn add_pins(f: &Fns, out: u64, s: &MenuSubject) -> usize { unsafe {
    let (Some(own), Some(channel), Some(me)) = (&f.own, s.channel_id, s.me) else { return 0 };
    if !matches!(s.kind, MenuKind::User | MenuKind::GroupDm) { return 0; }
    let Some((ptr, len)) = vec_at(out) else { return 0 };
    let Some(place) = pins_place(s.kind, ptr, len, own.leave_group) else { return 0 };
    let Some(lines) = crate::pin_dms::channel_menu(me, channel) else { return 0 };
    let Some(item) = submenu(f, "vinny-pin-dm", static_label("Pin DMs"), lines) else { return 0 };
    let push: Push = std::mem::transmute(f.push as usize);
    push(out as *mut [u64; 3], &item); // moved into the Vec
    last_to(out, place, 1, len + 1);
    1
}}

// ------------------------------------------------------------------ openers

/// Menus of a user that only openers go in, each from its builder: the user's id in x0, the Vec
/// through x8, no arguments on the stack. None of them calls another or one of [`BUILDERS`].
/// The three dots' own builder (`+0xf15ce4`) does take one on the stack: this is its only way in
/// but for the actions', which calls it itself.
const PEOPLE: [(&str, (u64, u64, u64)); 5] = [
    ("profile actions", (0xf16e9c, 0xf17248, 0x4317f198edc85bc5)),
    ("profile's three dots", (0x725b314, 0x725b394, 0x7c17cf93568d1c9c)),
    ("server settings member", (0xf15a04, 0xf15ce4, 0xc2b6a490e4cc632d)),
    ("audit log user", (0xf2871c, 0xf28b44, 0xcdbadf00ceb66502)),
    ("banned user", (0xf13f68, 0xf143b0, 0xa5565f810daaf5b2)),
];
/// `CALLS` entries for [`PEOPLE`] and the server header (past the row).
const FIRST_PERSON: u64 = ROW + 1;
const THREE_DOTS: u64 = FIRST_PERSON + 1;
const HEADER: u64 = FIRST_PERSON + PEOPLE.len() as u64;
/// Relied on: the builder behind the three dots and what calls it; what makes these menus'
/// handlers ones that are called as [`acted`] is; and the handler of Discord's own items there,
/// which takes the cache's lock: nobody holds it when an item is clicked.
const PEOPLE_WITNESSES: [(u64, u64, u64); 5] = [
    (0xf15ce4, 0xf16e9c, 0xa765e2c7c301ac38),
    (0x7137c88, 0x7137da0, 0x0f25cf446f9f15da),
    (0x7133fb4, 0x71342b8, 0xb6d764f0cb52a440),
    (0x71c51e0, 0x71c5294, 0x2ac888a249ecc19b),
    (0xe6ff80, 0xe7062c, 0x7ee68bd4529ce03b),
];

/// Who has an opener in the menus, by the handle that has it there.
static OPENERS: Mutex<Vec<(u32, MenuOpener)>> = Mutex::new(Vec::new());

/// Puts `opener` in the menus for `handle`, or takes it out.
pub fn set_opener(handle: u32, opener: Option<MenuOpener>) {
    let mut all = OPENERS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(h, _)| *h != handle);
    all.extend(opener.map(|o| (handle, o)));
}
fn openers() -> Vec<MenuOpener> { OPENERS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, o)| *o).collect() }

/// What an opener's click was about. The name (a username, or a server's) is only drawn, never
/// logged (D15); `None` if Discord's cache has none.
pub struct MenuAbout { pub id: u64, pub name: Option<String>, pub server: bool }

/// The user or server (then true) an opener in this menu is about.
fn about(s: &MenuSubject) -> Option<(u64, bool)> {
    match s.kind {
        MenuKind::User => s.user_id.map(|id| (id, false)),
        MenuKind::Guild => s.guild_id.map(|id| (id, true)),
        _ => None,
    }
}

fn open_it(o: MenuOpener, about: MenuAbout, window: u64, app: u64) {
    crate::log(&format!("menu: {o:?} clicked in a {} menu{}", if about.server { "server" } else { "user" }, if about.name.is_none() { "; its name can't be read" } else { "" }));
    crate::native::menu_opened(o, window, app, about);
}

/// The openers in a group of their own at the end of the menu in `out`, as Vencord pushes its
/// own; how many items went in. A menu that has one already gets no second.
unsafe fn add_openers(f: &Fns, out: u64, id: u64, server: bool) -> usize { unsafe {
    let push: Push = std::mem::transmute(f.push as usize);
    let mut added = 0;
    for o in openers() {
        let Some((ptr, len)) = vec_at(out) else { break };
        if len == 0 || (0..len).any(|i| item_id(ptr + (i * ITEM) as u64).as_deref() == Some(o.id())) { continue; }
        // This thread mustn't hold the cache's lock while a name is read. It doesn't right after
        // the server menu's builder, which takes that lock; nor at a click in a user's menu.
        let open_name = if server { name_of(id, true) } else { None };
        let act: Act = std::rc::Rc::new(move |window, app| {
            let name = if server { open_name.clone() } else { name_of(id, false) };
            open_it(o, MenuAbout { id, name, server }, window, app)
        });
        let Some(mut item) = act_item(f, || static_label(o.label()), act) else { continue };
        let entry: &mut [u64; ENTRY / 8] = (&mut item.0[4..4 + ENTRY / 8]).try_into().expect("an entry's size");
        style_entry(entry, o.id(), MenuStyle { icon: Some(o.icon()), ..MenuStyle::default() });
        if !pushed(ptr + ((len - 1) * ITEM) as u64) {
            push(out as *mut [u64; 3], &separator());
            added += 1;
        }
        push(out as *mut [u64; 3], &item); // moved into the Vec
        added += 1;
    }
    added
}}

/// The client's cache; its users; a user's username and a server's name, each a pointer and a
/// length: the username from the user's start, the server's name back from its entry's end.
const CLIENT_CACHE: u64 = 0x7d8;
const USERS: u64 = 0x3a90;
const USERNAME: u64 = 0x18;
const SERVER_NAME: u64 = 0x228;
const LONGEST_NAME: u64 = 1 << 10;
/// Relied on: Discord's menu of a friend, which reads the username; its "name of this server";
/// and what the server menu's builder makes its items with, whose first step takes the cache's lock.
const NAME_WITNESSES: [(u64, u64, u64); 4] = [
    (0xf15728, 0xf15a04, 0x945ec16804640eea),
    (0xe1603f4, 0xe16052c, 0x623b4760dd7ceac5),
    (0x5705bdc, 0x5707014, 0xdce85246ec910377),
    (0x55d0864, 0x55d08cc, 0xbb423d31aa621296),
];
struct Names { lock: u64, unlock: u64, user: u64 }
static NAMES: OnceLock<Names> = OnceLock::new();
static HERE: Location = Location::of(b"vinny/menus.rs\0");

/// The username or the server's name, from the cache of the account on screen. The calling
/// thread must not hold the cache's lock.
fn name_of(id: u64, server: bool) -> Option<String> {
    let names = NAMES.get()?;
    crate::forget::with_client(crate::gateway::screen_account().unwrap_or(0), 0, |client| unsafe {
        let at = |p: u64| safe_read(p, 8).map(|b| word(&b, 0)).filter(|p| *p != 0);
        let cache = at(at(client as u64)? + CLIENT_CACHE)?;
        let locked = Locked::new(std::mem::transmute::<usize, Lock>(names.lock as usize), std::mem::transmute::<usize, Unlock>(names.unlock as usize), cache, &HERE);
        let name = if server {
            servers(locked.cache()).ok()?.iter().find(|s| s.id == id)?.end - SERVER_NAME
        } else {
            let user: unsafe extern "C-unwind" fn(u64, *const u64) -> u64 = std::mem::transmute(names.user as usize);
            Some(user(locked.cache() + USERS, &id)).filter(|u| *u != 0)? + USERNAME
        };
        let text = safe_read(name, 16)?;
        shared_text(word(&text, 0), word(&text, 1), LONGEST_NAME)
    })?
}

// The server header's dropdown isn't a Vec of menu items but of rows, each of a kind Discord
// knows; a row's id, label and icon come from its kind. Vinny's row is a "copy" row (a text and
// which copy it is) whose text is the opener's id. The three functions that say what a row is
// know it by that text, and its click is taken before Discord looks the row up.

/// `(&client, server, icons) -> Vec<Option<Row>>` through x8.
const ROWS: (u64, u64, u64) = (0x5709e20, 0x570ae68, 0x147e45a8809eabf9);
/// `(&row) -> &str`: its id; `(&row) -> u16`: its icon; `(&row) -> SharedString` through x8: its label.
const ROW_ID: (u64, u64, u64) = (0x56f9e24, 0x56f9fbc, 0x7e8bb832b7e4e6c2);
const ROW_ICON: (u64, u64, u64) = (0x56f9fbc, 0x56fa0b8, 0x2fdb23fad09e4a2e);
const ROW_LABEL: (u64, u64, u64) = (0x56fa0b8, 0x56fa6a4, 0xd8da8542e8a505c2);
/// `(&{workspace handle (two words), server}, &id, app)`: a click on a row.
const ROW_CLICK: (u64, u64, u64) = (0x2c08cc0, 0x2c08f20, 0xeb02cb54857e2f45);
/// What a click calls once it has its row: `(handle, app) -> bool`: there is such a workspace;
/// `(app) -> fn or 0`: Discord's "run this in the workspace's window", `(handle, app, boxed closure)`.
const HAS_WORKSPACE: (u64, u64, u64) = (0x90f5820, 0x90f5878, 0x4300827af4ce244b);
const IN_WINDOW: (u64, u64, u64) = (0x2c84734, 0x2c84760, 0xa5666130c6c1e88b);
/// `RawVec<Row>::grow_one(&mut vec)`.
const GROW: (u64, u64, u64) = (0x265e0c, 0x265e3c, 0xa98bb459960ecadd);
/// Relied on: the click's lookup (it takes the cache's lock itself, so nobody holds it there), the
/// boxing of its closure and that closure (its arguments); the draw of a row and of the list; a
/// server's own copy rows and the separator before them; a row's clone, comparison and drop.
const HEADER_WITNESSES: [(u64, u64, u64); 11] = [
    (0x5709c4c, 0x5709e20, 0x654146047198d384),
    (0x570b044, 0x570b294, 0x672ed6102bef3ca1),
    (0x2be77a8, 0x2be7894, 0x25dbe3235d08be85),
    (0x2c128a8, 0x2c128f4, 0x48260241cbff0f20),
    (0x570b294, 0x570b718, 0x95094ed2dfbce5a5),
    (0x56a68d8, 0x56a69c4, 0xf87501d3bed824e8),
    (0x570ae68, 0x570af80, 0x071ae0feabc4f3a6),
    (0x5727a80, 0x5727e58, 0xa5f916514acf166f),
    (0x571f598, 0x571f77c, 0x0ab1fae2b7807d8c),
    (0x56c58ec, 0x56c595c, 0x4e5690211f026215),
    (0x56b8f24, 0x56b8f60, 0x48b61f9a17a3ef8b),
];
/// A row's first word: "copy", with the text's capacity, pointer and length after it and which
/// copy it is at +0x20 (1: the icon's link); or a separator (`None`).
type Row = [u64; 7];
const COPY_ROW: u64 = 0x8000_0000_0000_0019;
const COPY_LINK: u64 = 1;
const NO_ROW: u64 = u64::MAX;

struct Header { has_workspace: u64, in_window: u64, grow: u64 }
static HEADER_FNS: OnceLock<Header> = OnceLock::new();
/// Discord's [`ROW_ID`], [`ROW_ICON`], [`ROW_LABEL`] and [`ROW_CLICK`].
static ORIGINALS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// The text of a "copy" row.
unsafe fn copy_text<'a>(row: *const Row) -> Option<&'a [u8]> {
    let row = unsafe { &*row };
    (row[0] == COPY_ROW).then(|| unsafe { std::slice::from_raw_parts(row[2] as *const u8, row[3] as usize) })
}
/// Vinny's opener, if this is its row.
unsafe fn opener_row(row: *const Row) -> Option<MenuOpener> {
    let text = unsafe { copy_text(row) }?;
    MenuOpener::ALL.into_iter().find(|o| o.id().as_bytes() == text)
}

/// A plugin's line in the menu under a server's name, last in the group that has Discord's Privacy
/// Settings. `act` gets the server, and gpui's window and app. The id starts with "vc-". `ready` is
/// asked as the menu opens: plugins are switched on before their parts are found.
#[derive(Clone, Copy)]
pub(crate) struct HeaderLine { pub id: &'static str, pub label: &'static str, pub icon: u16, pub act: fn(u64, u64, u64), pub ready: fn() -> bool }
/// Each with whether it is on. Kept when switched off: a menu that is open still has the row.
static HEADER_LINES: Mutex<Vec<(HeaderLine, bool)>> = Mutex::new(Vec::new());
fn header_lines() -> Vec<HeaderLine> { HEADER_LINES.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|l| l.1).map(|l| l.0).filter(|l| (l.ready)()).collect() }
/// Adds a line there, or takes it away. In the order of their ids. From any thread.
pub(crate) fn set_header_line(line: HeaderLine, on: bool) {
    let mut all = HEADER_LINES.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|l| l.0.id != line.id);
    all.push((line, on));
    all.sort_by_key(|l| l.0.id);
}
/// The plugin's line, if this is its row.
unsafe fn line_row(row: *const Row) -> Option<HeaderLine> {
    let text = unsafe { copy_text(row) }?;
    if !text.starts_with(b"vc-") { return None; }
    HEADER_LINES.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|l| l.0).find(|l| l.id.as_bytes() == text)
}
/// Discord's id of the row that Vencord's plugins look for.
const PRIVACY: &[u8] = b"privacy";

/// The plugins' rows at the end of the group with Privacy Settings. `id_of` is Discord's own [`ROW_ID`].
unsafe fn add_header_lines(alloc: Alloc, grow: unsafe extern "C-unwind" fn(*mut [u64; 3]), out: *mut [u64; 3], lines: &[HeaderLine], id_of: impl Fn(*const Row) -> Text) -> usize { unsafe {
    if lines.is_empty() { return 0; }
    let len = (*out)[2] as usize;
    let row = |i: usize| ((*out)[1] as *const Row).add(i);
    let real = |i: usize| (*row(i))[0] != NO_ROW;
    let Some(privacy) = (0..len).find(|&i| real(i) && { let id = id_of(row(i)); std::slice::from_raw_parts(id.at, id.len) == PRIVACY }) else { return 0 };
    let end = (privacy..len).find(|&i| !real(i)).unwrap_or(len);
    let mut added = 0;
    for l in lines {
        let text = alloc(l.id.len(), 1);
        if text.is_null() { break; }
        text.copy_from_nonoverlapping(l.id.as_ptr(), l.id.len());
        if (*out)[2] == (*out)[0] { grow(out); }
        ((*out)[1] as *mut Row).add((*out)[2] as usize).write([COPY_ROW, l.id.len() as u64, text as u64, l.id.len() as u64, COPY_LINK, 0, 0]);
        (*out)[2] += 1;
        added += 1;
    }
    std::slice::from_raw_parts_mut((*out)[1] as *mut Row, len + added)[end..].rotate_right(added);
    added
}}

/// The openers' rows after a separator at the end of the rows in `out`.
unsafe fn add_rows(alloc: Alloc, grow: unsafe extern "C-unwind" fn(*mut [u64; 3]), out: *mut [u64; 3], openers: &[MenuOpener]) -> usize { unsafe {
    let push = |row: Row| {
        if (*out)[2] == (*out)[0] { grow(out); }
        (((*out)[1] as *mut Row).add((*out)[2] as usize)).write(row);
        (*out)[2] += 1;
    };
    let mut added = 0;
    for o in openers {
        if (*out)[2] == 0 { break; }
        // Discord frees the text with the row, so it allocates it.
        let (id, text) = (o.id(), alloc(o.id().len(), 1));
        if text.is_null() { break; }
        text.copy_from_nonoverlapping(id.as_ptr(), id.len());
        if added == 0 {
            push([NO_ROW, 0, 0, 0, 0, 0, 0]);
            added += 1;
        }
        push([COPY_ROW, id.len() as u64, text as u64, id.len() as u64, COPY_LINK, 0, 0]);
        added += 1;
    }
    added
}}

extern "C" fn rows_before(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let out = unsafe { (*regs)[8] };
        begin(Call { which: HEADER, out, ..Call::default() });
    });
}
extern "C" fn rows_after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let Some(Call { which: HEADER, out, .. }) = end() else { return };
        let (Some(f), Some(h)) = (FNS.get(), HEADER_FNS.get()) else { return };
        let (alloc, id_of) = unsafe { (std::mem::transmute::<usize, Alloc>(f.alloc as usize), std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const Row) -> Text>(original(0))) };
        let lines = unsafe { add_header_lines(alloc, std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut [u64; 3])>(h.grow as usize), out as *mut [u64; 3], &header_lines(), |row| id_of(row)) };
        let added = lines + unsafe { add_rows(alloc, std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*mut [u64; 3])>(h.grow as usize), out as *mut [u64; 3], &openers()) };
        if added > 0 && first_open(HEADER as usize) { crate::log(&format!("menu: first server header dropdown: {added} rows added")); }
    });
}

fn original(of: usize) -> usize { ORIGINALS[of].load(std::sync::atomic::Ordering::Relaxed) as usize }

/// A `&str` in two registers.
#[repr(C)] struct Text { at: *const u8, len: usize }
unsafe extern "C-unwind" fn row_id(row: *const Row) -> Text { unsafe {
    match opener_row(row) {
        Some(o) => Text { at: o.id().as_ptr(), len: o.id().len() },
        None if let Some(l) = line_row(row) => Text { at: l.id.as_ptr(), len: l.id.len() },
        None => std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const Row) -> Text>(original(0))(row),
    }
}}
unsafe extern "C-unwind" fn row_icon(row: *const Row) -> u64 { unsafe {
    match opener_row(row) {
        Some(o) => icon(o.icon()) as u64,
        None if let Some(l) = line_row(row) => l.icon as u64,
        None => std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const Row) -> u64>(original(1))(row),
    }
}}
unsafe extern "C-unwind" fn row_label(row: *const Row) -> Words { unsafe {
    match opener_row(row) {
        Some(o) => Words([0x18, o.label().as_ptr() as u64, o.label().len() as u64]),
        None if let Some(l) = line_row(row) => Words([0x18, l.label.as_ptr() as u64, l.label.len() as u64]),
        None => std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const Row) -> Words>(original(2))(row),
    }
}}
/// A click on a row: Vinny's opens in the workspace's window, the way Discord's own rows do.
unsafe extern "C-unwind" fn row_clicked(of: *const [u64; 3], id: u64, app: u64) { unsafe {
    enum Ours { Opener(MenuOpener), Line(HeaderLine) }
    let ours = std::panic::catch_unwind(|| {
        let id = shared_string(id)?;
        MenuOpener::ALL.into_iter().find(|o| o.id() == id).map(Ours::Opener)
            .or_else(|| HEADER_LINES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|l| l.0.id == id).map(|l| Ours::Line(l.0)))
    }).ok().flatten();
    let Some(ours) = ours else { return std::mem::transmute::<usize, unsafe extern "C-unwind" fn(*const [u64; 3], u64, u64)>(original(3))(of, id, app) };
    let (Some(f), Some(h)) = (FNS.get(), HEADER_FNS.get()) else { return };
    let [a, b, server] = *of;
    let name = matches!(ours, Ours::Opener(_)).then(|| std::panic::catch_unwind(|| name_of(server, true)).ok().flatten()).flatten();
    if std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(h.has_workspace as usize)(a, b, app) & 1 == 0 { return crate::log("menu: the server header's window is gone; nothing opened"); }
    let run = std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64) -> u64>(h.in_window as usize)(app);
    if run == 0 { return crate::log("menu: Discord has no way to the server header's window; nothing opened"); }
    let act: Act = match ours {
        Ours::Opener(o) => {
            // Moved out of the act by its one call; the act itself is a `Fn`.
            let about = std::cell::Cell::new(Some(MenuAbout { id: server, name, server: true }));
            std::rc::Rc::new(move |window, app| if let Some(about) = about.take() { open_it(o, about, window, app) })
        }
        Ours::Line(l) => std::rc::Rc::new(move |window, app| (l.act)(server, window, app)),
    };
    let boxed = std::mem::transmute::<usize, Alloc>(f.alloc as usize)(std::mem::size_of::<Act>(), std::mem::align_of::<Act>()) as *mut Act;
    if boxed.is_null() { return; }
    boxed.write(act);
    std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64, *mut Act, *const VTable)>(run as usize)(a, b, app, boxed, &ONCE);
}}
/// A boxed closure's one call: (closure, &mut Workspace, window, &mut Context). Discord frees the box.
unsafe extern "C-unwind" fn act_once(act: *mut Act, _: u64, window: u64, cx: *const u64) {
    let (act, app) = unsafe { (act.read(), *cx) };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(window, app)));
}
/// drop, size, align, call_once; no more is read of a `Box<dyn FnOnce>`'s.
static ONCE: VTable = VTable([
    drop_act as *const (), std::mem::size_of::<Act>() as *const (), std::mem::align_of::<Act>() as *const (),
    act_once as *const (), act_once as *const (), act_once as *const (),
]);

/// Hooks what only openers need; the names of what went in. Each part that is refused stays as
/// Discord has it, with a line in the log.
fn install_openers(m: &vinny_hook::macho::MachO, slide: u64) -> Vec<&'static str> {
    let at = |r: (u64, u64, u64)| m.text_base + slide + r.0;
    let known = |ranges: &[(u64, u64, u64)]| match ranges.iter().find(|r| crate::settings_menu::section_hash(m, **r) != Some(r.2)) {
        Some(r) => Err(format!("code at +{:#x} isn't what Vinny knows", r.0)),
        None => Ok(()),
    };
    let names = [LOCK, UNLOCK, crate::who_reacted::USER];
    match known(&names).and_then(|()| known(&NAME_WITNESSES)) {
        Ok(()) => { let _ = NAMES.set(Names { lock: at(LOCK), unlock: at(UNLOCK), user: at(crate::who_reacted::USER) }); }
        Err(e) => crate::log(&format!("menus: users' and servers' names can't be read: {e}")),
    }
    let mut hooked = vec![];
    for (i, (name, range)) in PEOPLE.into_iter().enumerate() {
        let r = known(&PEOPLE_WITNESSES).and_then(|()| known(&[range])).and_then(|()| {
            vinny_hook::points::hookable(m, m.text_base + range.0)?;
            std::mem::forget(unsafe { vinny_hook::inline::around(at(range) as usize, FIRST_PERSON + i as u64, before, after)? });
            Ok(())
        });
        match r {
            Ok(()) => hooked.push(name),
            Err(e) => crate::log(&format!("menus: the {name} menu is off: {e}")),
        }
    }
    let header = (|| {
        let replaced = [ROW_ID, ROW_ICON, ROW_LABEL, ROW_CLICK];
        known(&replaced)?;
        known(&[ROWS, HAS_WORKSPACE, IN_WINDOW, GROW])?;
        known(&HEADER_WITNESSES)?;
        for r in replaced.iter().chain([&ROWS]) { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
        let _ = HEADER_FNS.set(Header { has_workspace: at(HAS_WORKSPACE), in_window: at(IN_WINDOW), grow: at(GROW) });
        let new = [row_id as *const () as usize, row_icon as *const () as usize, row_label as *const () as usize, row_clicked as *const () as usize];
        for ((range, new), original) in replaced.into_iter().zip(new).zip(&ORIGINALS) {
            let hook = unsafe { vinny_hook::inline::install(at(range) as usize, new)? };
            original.store(hook.original as u64, std::sync::atomic::Ordering::Relaxed);
            std::mem::forget(hook);
        }
        // Last: with no row of Vinny's in the list, the four above only pass on.
        std::mem::forget(unsafe { vinny_hook::inline::around(at(ROWS) as usize, HEADER, rows_before, rows_after)? });
        Ok::<(), String>(())
    })();
    match header {
        Ok(()) => hooked.push("server header"),
        Err(e) => crate::log(&format!("menus: the server header's dropdown is off: {e}")),
    }
    hooked
}

/// What gpui's update hands [`opened`]'s closure.
#[repr(C)] struct Opening { workspace: u64, cx: [u64; 5], at: [f32; 2], key: &'static str, lines: *const [Line], user: Option<[u64; 2]>, done: bool }
unsafe extern "C" fn keep(_: *mut Opening) {}
/// The closure's `call_mut`: (closure, &mut Workspace, its vtable, app).
unsafe extern "C-unwind" fn opened(o: *mut Opening, workspace: u64, _: u64, _app: u64) {
    let (o, Some((f, own))) = (unsafe { &mut *o }, FNS.get().and_then(|f| Some((f, f.own.as_ref()?)))) else { return };
    if workspace != o.workspace { return; }
    type OpenMenu = unsafe extern "C-unwind" fn(u64, *const u8, usize, *const [u64; 3], *const [u64; 9], *mut [u64; 5], f32, f32);
    // No width, height or place of its own, no title.
    let mut options = [0u64; 9];
    let bytes = options.as_mut_ptr() as *mut u8;
    unsafe {
        bytes.add(0x25).write(0xff);
        bytes.add(0x28).write(0xff);
        let open: OpenMenu = std::mem::transmute(own.open as usize);
        let items = match o.user {
            Some([user, server]) => users_items(user, server, workspace, &o.cx),
            None => items(f, &*o.lines),
        };
        if o.user.is_some() && items[2] == 0 { return; }
        o.done = true;
        open(workspace, o.key.as_ptr(), o.key.len(), &items, &options, &mut o.cx, o.at[0], o.at[1]);
    }
}
static OPENED: VTable = VTable([
    keep as *const (), std::mem::size_of::<Opening>() as *const (), 8 as *const (),
    opened as *const (), opened as *const (), opened as *const (),
]);

/// Discord's own menu of a user: `(user, has a server, server, has a channel, channel, &mut Workspace,
/// &mut Context<Workspace>) -> Vec<item>` through x8, only inside an update of the Workspace, as all
/// of Discord's callers do. And, relied on: what it calls to look up the builder and tidy its items;
/// one of those callers; and the reader of the Workspace's place, which the opener ([`OPEN`]'s body)
/// calls with its Workspace and the builder with what it gets here.
pub(crate) const USER_MENU: [(u64, u64, u64); 6] = [(0x725b600, 0x725b68c, 0x2a26fbc91c7bb0a3), (0x713771c, 0x713780c, 0x554c30aa4ab03eb7), (0x7133fb4, 0x71342b8, 0xb6d764f0cb52a440),
    (0x1c047cc, 0x1c0481c, 0x3bc90e5ab8d44dcc), (0x72556b0, 0x7255744, 0x8199d8e77661e94c), (0x6fa8190, 0x6fa8418, 0xf7bf061cd973b6ad)];
static USER_ITEMS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// # Safety
/// Inside an update of `workspace`, with its Context; [`USER_ITEMS`] is known.
unsafe fn users_items(user: u64, server: u64, workspace: u64, cx: &[u64; 5]) -> [u64; 3] { unsafe {
    type Make = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, *const [u64; 5]) -> [u64; 3];
    let make: Make = std::mem::transmute(USER_ITEMS.load(std::sync::atomic::Ordering::Relaxed) as usize);
    make(user, 1, server, 0, 0, workspace, cx)
}}

/// Opens Discord's own menu of `user` in `server` where the mouse was at `event`. False: it can't.
///
/// # Safety
/// From a press, on Discord's UI thread, with its event, window and app.
pub(crate) unsafe fn open_user(user: u64, server: u64, event: u64, window: u64, app: u64) -> bool { unsafe {
    let (Some(own), Some(cx)) = (FNS.get().and_then(|f| f.own.as_ref()), crate::question::root_context(window, app)) else { return false };
    if USER_ITEMS.load(std::sync::atomic::Ordering::Relaxed) == 0 || cx[3..] != crate::pin_dms::WORKSPACE { return false; }
    let Some((workspace, _)) = crate::question::entity(app, cx[1]) else { return false };
    let position: unsafe extern "C-unwind" fn(u64, u64) -> [u64; 3] = std::mem::transmute(own.position as usize);
    let at = position(event, window)[0];
    let none: &[Line] = &[];
    let mut o = Opening { workspace, cx, at: [f32::from_bits(at as u32), f32::from_bits((at >> 32) as u32)], key: "vinny-user-menu", lines: none, user: Some([user, server]), done: false };
    run_opening(own, &mut o);
    if o.done { ((app + PROPAGATE) as *mut u8).write(0); }
    o.done
}}

/// Opens a menu with `lines` at `at` in `window`.
///
/// # Safety
/// From a press, on Discord's UI thread, outside any update, with its window and app.
pub(crate) unsafe fn open_at(window: u64, app: u64, at: [f32; 2], key: &'static str, lines: &[Line]) -> bool { unsafe {
    let (Some(own), Some(cx)) = (FNS.get().and_then(|f| f.own.as_ref()), crate::question::root_context(window, app)) else { return false };
    if cx[3..] != crate::pin_dms::WORKSPACE { return false; }
    let Some((workspace, _)) = crate::question::entity(app, cx[1]) else { return false };
    let mut o = Opening { workspace, cx, at, key, lines, user: None, done: false };
    run_opening(own, &mut o);
    if o.done { ((app + PROPAGATE) as *mut u8).write(0); }
    o.done
}}

/// Opens a menu with `lines` where the mouse was at `event`. `cx` is the Context of the window's
/// `workspace`: gpui's app, then the Workspace's weak handle.
///
/// # Safety
/// From a press, on Discord's UI thread, with its event and window.
pub(crate) unsafe fn open(workspace: u64, cx: [u64; 5], event: u64, window: u64, key: &'static str, lines: &[Line]) { unsafe {
    let Some(own) = FNS.get().and_then(|f| f.own.as_ref()) else { return };
    let position: unsafe extern "C-unwind" fn(u64, u64) -> [u64; 3] = std::mem::transmute(own.position as usize);
    let at = position(event, window)[0];
    // As Discord's own right clicks: nothing under the menu takes this press too.
    ((cx[0] + PROPAGATE) as *mut u8).write(0);
    let mut o = Opening { workspace, cx, at: [f32::from_bits(at as u32), f32::from_bits((at >> 32) as u32)], key, lines, user: None, done: false };
    run_opening(own, &mut o);
}}

unsafe fn run_opening(own: &Own, o: &mut Opening) { unsafe {
    let cx = o.cx;
    type Update = unsafe extern "C-unwind" fn(u64, *const u64, *const u8, usize, *mut Opening, *const VTable);
    let update: Update = std::mem::transmute(own.update as usize);
    const TYPE: &str = "Workspace";
    let entity = [cx[1], cx[2], cx[3], cx[4]];
    update(cx[0], entity.as_ptr(), TYPE.as_ptr(), TYPE.len(), o, &OPENED);
    if !o.done { crate::log("menu: Vinny's own menu couldn't open; the window changed"); }
}}

#[repr(C)] struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}
unsafe extern "C" fn drop_click(click: *mut Click) {
    let _ = std::panic::catch_unwind(|| unsafe { std::ptr::drop_in_place(click) });
}
/// A click on a Vinny item; after the closure come gpui's arguments (x3 = `&mut App`).
/// 687742's handlers answered true when they handled it; this build's leave no answer.
unsafe extern "C-unwind" fn clicked(data: *const Click, _: u64, _: u64, _: u64) -> bool {
    std::panic::catch_unwind(|| {
        let c = unsafe { &*data };
        let some = |v: u64| (v != 0).then_some(v);
        let s = MenuSubject { kind: KINDS[c.kind as usize % KINDS.len()], message_id: some(c.message), channel_id: some(c.channel), guild_id: some(c.guild), user_id: some(c.user), me: crate::gateway::screen_account(), text: c.text.as_deref().map(str::to_string) };
        crate::log(&format!("menu: a Vinny item was clicked ({:?} menu)", s.kind));
        let tag = c.tag as u32;
        let pass = move |s| crate::native::send(crate::native::Work::MenuClick(tag, s));
        // The message's own text is read again (it may have been edited since); a selection is what it was.
        if s.text.is_some() && !c.selected { crate::message_text::click(s, pass) } else { pass(s) }
    }).is_ok()
}
/// drop, size, align (of the closure), call_once, call_mut, call.
static CLICK: VTable = VTable([
    drop_click as *const (), std::mem::size_of::<Click>() as *const (), std::mem::align_of::<Click>() as *const (),
    clicked as *const (), clicked as *const (), clicked as *const (),
]);

/// Hooks the menu builders this Discord build has the code Vinny knows for.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<Vec<&'static str>, String> {
    for range in [ENTRY_NEW, PUSH, ALLOC].into_iter().chain(RC_WITNESSES).chain(LAYOUT_WITNESSES) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    let at = |o: u64| m.text_base + slide + o;
    // Without these, "Clear Message Log" goes in a group of its own on the channel and group DM menus.
    let mark_read = MARK_READ_HANDLERS.iter().filter(|r| {
        let ok = crate::settings_menu::section_hash(m, **r) == Some(r.2);
        if !ok { crate::log(&format!("menus: Mark As Read's handler at +{:#x} isn't what Vinny knows", r.0)); }
        ok
    }).map(|r| at(r.0)).collect();
    let mute = MUTE_HANDLERS.iter().filter(|r| {
        let ok = crate::settings_menu::section_hash(m, **r) == Some(r.2);
        if !ok { crate::log(&format!("menus: Mute's code at +{:#x} isn't what Vinny knows; PermissionsViewer may be missing in channel menus", r.0)); }
        ok
    }).map(|r| at(r.0)).collect();
    let drop_item = if crate::settings_menu::section_hash(m, DROP_ITEM) == Some(DROP_ITEM.2) { Some(at(DROP_ITEM.0)) } else {
        crate::log(&format!("menus: Discord's menu item drop at +{:#x} isn't what Vinny knows; plugins can't take items out", DROP_ITEM.0));
        None
    };
    let text = MESSAGE_WITNESSES.iter().find(|r| crate::settings_menu::section_hash(m, **r) != Some(r.2));
    if let Some(r) = text { crate::log(&format!("menus: code at +{:#x} isn't what Vinny knows; plugins don't get a message's text (no Translate in its menu)", r.0)); }
    TEXT.store(text.is_none(), std::sync::atomic::Ordering::Relaxed);
    let own = match [STRING, LEAVE_GROUP, OPEN, POSITION, UPDATE].iter().chain(&OWN_WITNESSES).find(|r| crate::settings_menu::section_hash(m, **r) != Some(r.2)) {
        None => Some(Own { string: at(STRING.0), leave_group: at(LEAVE_GROUP.0), open: at(OPEN.0), position: at(POSITION.0), update: at(UPDATE.0) }),
        Some(r) => { crate::log(&format!("menus: code at +{:#x} isn't what Vinny knows; no menus of PinDMs", r.0)); None }
    };
    if USER_MENU.iter().all(|r| crate::settings_menu::section_hash(m, *r) == Some(r.2)) { USER_ITEMS.store(at(USER_MENU[0].0), std::sync::atomic::Ordering::Relaxed); }
    let _ = FNS.set(Fns { own, entry_new: at(ENTRY_NEW.0), push: at(PUSH.0), alloc: at(ALLOC.0), drop_item, mark_read, mute });
    let mut hooked = vec![];
    for (i, b) in BUILDERS.iter().enumerate() {
        let r = (|| {
            if crate::settings_menu::section_hash(m, b.range) != Some(b.range.2) { return Err(format!("code at +{:#x} isn't what Vinny knows", b.range.0)); }
            vinny_hook::points::hookable(m, m.text_base + b.range.0)?;
            let hook = unsafe { vinny_hook::inline::around(at(b.range.0) as usize, i as u64, before, after)? };
            std::mem::forget(hook);
            Ok(())
        })();
        match r {
            Ok(()) => hooked.push(b.name),
            Err(e) => crate::log(&format!("menus: the {} menu is off: {e}", b.name)),
        }
    }
    // The quick-reaction row: only to take it out, so only with the item drop.
    let row = (|| {
        if drop_item.is_none() { return Err("no item drop".to_string()); }
        if crate::settings_menu::section_hash(m, QUICK_ROW) != Some(QUICK_ROW.2) { return Err(format!("code at +{:#x} isn't what Vinny knows", QUICK_ROW.0)); }
        vinny_hook::points::hookable(m, m.text_base + QUICK_ROW.0)?;
        let hook = unsafe { vinny_hook::inline::around(at(QUICK_ROW.0) as usize, ROW, row_before, row_after)? };
        std::mem::forget(hook);
        Ok(())
    })();
    match row {
        Ok(()) => hooked.push("quick reactions"),
        Err(e) => crate::log(&format!("menus: the quick-reaction row stays on deleted messages: {e}")),
    }
    hooked.extend(install_openers(m, slide));
    Ok(hooked)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CH: u64 = 1_234_567_890_123_456_789;

    #[test]
    fn subjects_from_the_builders_arguments() {
        let r = [CH, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(subject(MenuKind::Channel, &r).unwrap().channel_id, Some(CH));
        assert_eq!(subject(MenuKind::Guild, &r).unwrap().guild_id, Some(CH));
        assert!(subject(MenuKind::Channel, &[5, 0, 0, 0, 0, 0, 0, 0, 0]).is_none(), "not an id");
        // The user menu: a DM channel only when the context has one.
        let with_dm = [1u64, CH + 1];
        let without = [0u64, 0];
        let user = |ctx: &[u64; 2]| subject(MenuKind::User, &[CH, 0, 0, ctx.as_ptr() as u64, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!((user(&with_dm).user_id, user(&with_dm).channel_id), (Some(CH), Some(CH + 1)));
        assert_eq!((user(&without).channel_id, user(&without).guild_id), (None, None));
        assert_eq!(subject(MenuKind::User, &[CH, 1, CH + 2, without.as_ptr() as u64, 0, 0, 0, 0, 0]).unwrap().guild_id, Some(CH + 2));
        // The message menu: the props hold the channel at +0x90, the message at +0x98.
        let mut props = [0u64; 0xa8 / 8];
        props[0x90 / 8] = CH;
        props[0x98 / 8] = CH + 7;
        let m = subject(MenuKind::Message, &[props.as_ptr() as u64, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!((m.channel_id, m.message_id, m.guild_id), (Some(CH), Some(CH + 7), None));
    }

    /// A handler vtable whose `call` is `f`.
    fn vtable(f: u64) -> &'static [u64; 6] { Box::leak(Box::new([0, 0, 8, f, f, f])) }

    /// Items with no id, `id` at `with`, and separators at `seps`.
    fn menu(n: usize, with: usize, id: &'static str, seps: &[usize]) -> Vec<u64> {
        let mut items = vec![0u64; n * ITEM / 8];
        let other = vtable(0x1234) as *const _ as u64;
        for i in 0..n {
            items[i * ITEM / 8] = if seps.contains(&i) { SEPARATOR } else { ACTION };
            items[i * ITEM / 8 + 3] = other;
            items[i * ITEM / 8 + (0x20 + ENTRY_ID) / 8] = 0xff; // no id
        }
        let at = with * ITEM / 8 + (0x20 + ENTRY_ID) / 8;
        items[at] = 24;
        items[at + 1] = id.as_ptr() as u64;
        items[at + 2] = id.len() as u64;
        items
    }

    #[test]
    fn one_menu_of_two_loses_no_item_and_drops_each_once() {
        use std::cell::RefCell;
        thread_local! { static DROPPED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) }; }
        unsafe extern "C-unwind" fn push(v: *mut [u64; 3], item: *const Item) { unsafe {
            let [_, ptr, len] = *v;
            ((ptr as usize + len as usize * ITEM) as *mut Item).write(item.read());
            (*v)[2] += 1;
        }}
        unsafe extern "C-unwind" fn drop(item: *mut Item) { DROPPED.with(|d| d.borrow_mut().push(unsafe { (*item).0[2] })); }
        unsafe extern "C-unwind" fn free(_: u64, _: usize, _: usize) {}
        const PIN: u64 = 0x100; const AUTHOR: u64 = 0x200; const COPY: u64 = 0x300; const OTHER: u64 = 0x400;
        // An item with word 2 (its handler's data) to tell them apart.
        let make = |items: &[(u64, u64, &'static str)]| -> Vec<Item> {
            items.iter().map(|&(data, vtable, id)| {
                let mut item = if vtable == 0 { separator() } else { Item([0; ITEM / 8]) };
                if vtable == 0 { return item; }
                item.0[..4].copy_from_slice(&[ACTION, 0, data, vtable]);
                let at = (0x20 + ENTRY_ID) / 8;
                item.0[at] = 0xff;
                if !id.is_empty() { item.0[at..at + 3].copy_from_slice(&static_label(id)); }
                item
            }).collect()
        };
        let short = make(&[(1, COPY, ""), (0, 0, ""), (2, PIN, ""), (3, OTHER, ""), (4, AUTHOR, "")]);
        let full = make(&[(10, OTHER, "edit"), (0, 0, ""), (11, OTHER, "pin"), (12, OTHER, "delete"), (0, 0, ""), (13, OTHER, "copy-id"), (14, OTHER, "vinny-menu-1")]);
        let mut row = vec![0u64; 32 * ITEM / 8];
        let mut out = [0, short.as_ptr() as u64, short.len() as u64];
        let f = Fns { entry_new: 0, push: push as *const () as u64, alloc: 0, drop_item: None, mark_read: vec![], mute: vec![], own: None };
        let fate = |id: Option<&str>| match id { Some("edit") => Fate::Out, Some("pin") => Fate::As(PIN), Some("delete") => Fate::As(0x999), _ => Fate::Keep };
        let how = Merge { free: free as *const () as u64, fate: &fate, author: AUTHOR, copy: COPY };
        assert!(unsafe { replace_with(&f, drop, &mut out as *mut _ as u64, [0, row.as_mut_ptr() as u64, 0], [0, full.as_ptr() as u64, full.len() as u64], &how) });
        let now: Vec<(u64, u64)> = (0..out[2] as usize).map(|i| (row[i * ITEM / 8], row[i * ITEM / 8 + 2])).collect();
        // Copy, ---, pin (with the short one's handler), ---, copy-id, the plugin's, the author's id.
        assert_eq!(now, [(ACTION, 1), (SEPARATOR, 0), (ACTION, 2), (SEPARATOR, 0), (ACTION, 13), (ACTION, 14), (ACTION, 4)]);
        let mut dropped = DROPPED.with(|d| d.borrow().iter().copied().filter(|d| *d != 0).collect::<Vec<_>>());
        dropped.sort_unstable();
        assert_eq!(dropped, [3, 10, 11, 12]);
        // Nothing in the full menu: the short one stays.
        assert!(!unsafe { replace_with(&f, drop, &mut out as *mut _ as u64, [0, 8, 0], [0, 8, 0], &how) } && out[2] == 7);
    }

    #[test]
    fn goes_at_the_end_of_the_mark_as_read_group() {
        // [a, mark-channel-read, b, ---, c]: after b.
        let items = menu(5, 1, "mark-channel-read", &[3]);
        assert_eq!(end_of_mark_read_group(items.as_ptr() as u64, 5, &[]), Some(3));
        assert_eq!(item_id(items.as_ptr() as u64 + ITEM as u64).as_deref(), Some("mark-channel-read"));
        assert_eq!(item_id(items.as_ptr() as u64), None);
        // The group runs to the end of the menu.
        let items = menu(3, 2, "mark-guild-read", &[]);
        assert_eq!(end_of_mark_read_group(items.as_ptr() as u64, 3, &[]), Some(3));
        // Nothing unread: Discord puts "Mark Unread" in its place.
        let items = menu(4, 0, "mark-channel-unread", &[1]);
        assert_eq!(end_of_mark_read_group(items.as_ptr() as u64, 4, &[]), Some(1));
        // The message menu's "Mark Unread" isn't it.
        let items = menu(3, 1, "mark-unread", &[]);
        assert_eq!(end_of_mark_read_group(items.as_ptr() as u64, 3, &[]), None);
    }

    #[test]
    fn mark_as_read_without_an_id_is_known_by_its_handler() {
        // [Mark As Read, ---, a, b]: no ids; the first item's handler is Mark As Read's.
        let mut items = menu(4, 3, "copy-id", &[1]);
        items[3] = vtable(0x5150) as *const _ as u64;
        let p = items.as_ptr() as u64;
        assert_eq!(end_of_mark_read_group(p, 4, &[0x5150]), Some(1), "after it, before the separator");
        assert_eq!(end_of_mark_read_group(p, 4, &[0x9999]), None, "another handler: not it");
        assert_eq!(handler_call(p), Some(0x5150));
        assert_eq!(handler_call(p + ITEM as u64), None, "a separator has no handler");
    }

    /// A menu from a spec: "|" a separator, "-" an action with no id, else an
    /// action with that id. Each item's word 1 holds its place in the spec, so a
    /// test can tell which ones were dropped and where the kept ones went.
    fn build(spec: &[&'static str]) -> (Vec<u64>, [u64; 3]) {
        let mut items = vec![0u64; spec.len() * ITEM / 8];
        for (i, s) in spec.iter().enumerate() {
            let w = i * ITEM / 8;
            items[w] = if *s == "|" { SEPARATOR } else { ACTION };
            items[w + 1] = i as u64;
            items[w + (0x20 + ENTRY_ID) / 8] = 0xff;
            if *s == "#" { items[w + (0x20 + ENTRY_ICON) / 8] = COPY_ID as u64; } // known by its icon only
            if !matches!(*s, "|" | "-" | "#") {
                items[w + (0x20 + ENTRY_ID) / 8] = 24;
                items[w + (0x20 + ENTRY_ID) / 8 + 1] = s.as_ptr() as u64;
                items[w + (0x20 + ENTRY_ID) / 8 + 2] = s.len() as u64;
            }
        }
        let vec = [spec.len() as u64, items.as_ptr() as u64, spec.len() as u64];
        (items, vec)
    }

    thread_local! { static DROPPED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) }; }
    unsafe extern "C-unwind" fn record_drop(item: *mut Item) { DROPPED.with(|d| d.borrow_mut().push(unsafe { (*item).0[1] })); }

    /// Hides `hide` in `spec`: the places (in the spec) of the items left, and of those dropped.
    fn hiding(spec: &[&'static str], hide: &[&str]) -> (Vec<u64>, Vec<u64>) {
        DROPPED.with(|d| d.borrow_mut().clear());
        let (items, mut vec) = build(spec);
        let taken = unsafe { hide_items(record_drop, vec.as_mut_ptr() as u64, hide) };
        let left: Vec<u64> = (0..vec[2] as usize).map(|i| items[i * ITEM / 8 + 1]).collect();
        let dropped = DROPPED.with(|d| d.borrow().clone());
        assert_eq!(taken, dropped.len());
        assert_eq!(left.len() + dropped.len(), spec.len(), "every item kept or dropped, once");
        (left, dropped)
    }

    #[test]
    fn hidden_items_go_with_the_separators_they_leave() {
        // The message menu as Phoenix builds it, with Vencord's list for a deleted message.
        let spec = ["add-reaction", "|", "edit", "reply", "forward", "thread", "|", "copy-text", "pin", "bookmark",
            "reminder", "apps", "mark-unread", "copy-link", "share-link", "tts", "|", "delete", "|", "copy-id"];
        let hide = ["add-reaction", "edit", "reply", "forward", "thread", "pin", "delete", "mark-unread", "apps", "bookmark", "reminder"];
        let (left, dropped) = hiding(&spec, &hide);
        let names: Vec<&str> = left.iter().map(|&i| spec[i as usize]).collect();
        assert_eq!(names, ["copy-text", "copy-link", "share-link", "tts", "|", "copy-id"]);
        assert_eq!(dropped, [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 17, 18], "in menu order; of two separators in a row, the second");
    }

    #[test]
    fn nothing_to_hide_leaves_the_menu_alone() {
        let spec = ["|", "a", "|", "|", "b", "|"];
        let (left, dropped) = hiding(&spec, &["delete"]);
        assert_eq!(left, [0, 1, 2, 3, 4, 5], "Discord's own separators stay when nothing went");
        assert!(dropped.is_empty());
        // Unnamed items are never taken.
        let (left, _) = hiding(&["-", "x", "-"], &["x"]);
        assert_eq!(left, [0, 2]);
        // Everything hidden: an empty menu.
        let (left, dropped) = hiding(&["x", "|", "y"], &["x", "y"]);
        assert!(left.is_empty());
        assert_eq!(dropped, [0, 1, 2]);
    }

    #[test]
    fn the_quick_reaction_row_goes_whole() {
        DROPPED.with(|d| d.borrow_mut().clear());
        let (_items, mut vec) = build(&["-", "-", "-", "-", "|"]);
        let taken = unsafe { take_items(record_drop, vec.as_mut_ptr() as u64, |_| true) };
        assert_eq!((taken, vec[2]), (5, 0));
        assert_eq!(DROPPED.with(|d| d.borrow().clone()), [0, 1, 2, 3, 4], "each dropped once, by Discord's drop");
    }

    #[test]
    fn entries_styled_where_discord_reads_them() {
        let mut e = [0u64; ENTRY / 8];
        e[ENTRY_ID / 8] = 0xff;
        e[ENTRY_ICON / 8] = 0xffff;
        style_entry(&mut e, "vinny-menu-1", MenuStyle { danger: true, icon: Some(MenuIcon::Clock), after: None });
        assert_eq!(shared_string(e.as_ptr() as u64 + ENTRY_ID as u64).as_deref(), Some("vinny-menu-1"));
        let b = unsafe { std::slice::from_raw_parts(e.as_ptr() as *const u8, ENTRY) };
        assert_eq!(u16::from_le_bytes([b[ENTRY_ICON], b[ENTRY_ICON + 1]]), 0x88);
        assert_eq!(b[ENTRY_COLOUR], DANGER);
        // Plain: icon and colour as `Entry::new` left them.
        let mut e = [0u64; ENTRY / 8];
        e[ENTRY_ICON / 8] = 0xffff;
        style_entry(&mut e, "x", MenuStyle::default());
        let b = unsafe { std::slice::from_raw_parts(e.as_ptr() as *const u8, ENTRY) };
        assert_eq!((u16::from_le_bytes([b[ENTRY_ICON], b[ENTRY_ICON + 1]]), b[ENTRY_COLOUR]), (0xffff, 0));
    }

    #[test]
    fn the_handler_is_shaped_as_discord_frees_it() {
        // drop_slow: closure at rc + ((align - 1) & !0xf) + 0x10; the free: round_up(size + 16, align).
        let (size, align) = (std::mem::size_of::<Click>(), std::mem::align_of::<Click>());
        assert_eq!(std::mem::offset_of!(RcBox, click), ((align - 1) & !0xf) + 0x10);
        assert_eq!((size + align.max(8) + 0xf) & !(align.max(8) - 1), std::mem::size_of::<RcBox>());
    }

    #[test]
    fn the_selected_text_is_read_from_the_menus_props() {
        TEXT.store(true, std::sync::atomic::Ordering::Relaxed);
        let text = "part of a message";
        let mut props = [0u64; 0xd0 / 8];
        let at = props.as_ptr() as u64;
        props[2..5].copy_from_slice(&[64, text.as_ptr() as u64, text.len() as u64]);
        assert_eq!(selected(at).as_deref(), Some(text));
        for none in [[u64::MAX, 0, 0], [0, 1, 0], [4, text.as_ptr() as u64, 5], [u64::MAX, text.as_ptr() as u64, 4], [64, 8, 4], [1 << 40, text.as_ptr() as u64, 1 << 30]] {
            props[2..5].copy_from_slice(&none);
            assert_eq!(selected(at), None, "{none:?}");
        }
    }

    unsafe extern "C-unwind" fn test_entry(label: *const [u64; 3], _: u32, _: u32) -> Entry {
        let mut e = Entry([0; ENTRY / 8]);
        e.0[0x90 / 8..0x90 / 8 + 3].copy_from_slice(unsafe { &*label });
        e.0[ENTRY_ID / 8] = 0xff;
        e
    }
    unsafe extern "C-unwind" fn test_push(vec: *mut [u64; 3], item: *const Item) { unsafe {
        let v = &mut *vec;
        assert!(v[2] < v[0], "room for it");
        ((v[1] + v[2] * ITEM as u64) as *mut Item).write(item.read());
        v[2] += 1;
    }}
    unsafe extern "C-unwind" fn test_alloc(size: usize, align: usize) -> *mut u8 { unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(size, align).unwrap()) } }

    /// The menu `spec` with `items` added: "|", Discord's ids, and the added items' tags as "+1".
    fn adding(kind: MenuKind, spec: &[&'static str], items: &[(u32, Option<&'static str>)]) -> (Vec<String>, usize) {
        let f = Fns { entry_new: test_entry as *const () as u64, push: test_push as *const () as u64, alloc: test_alloc as *const () as u64, drop_item: None, mark_read: vec![], mute: vec![], own: None };
        let (mut menu, mut vec) = build(spec);
        menu.resize((spec.len() + 8) * ITEM / 8, 0);
        (vec[0], vec[1]) = (spec.len() as u64 + 8, menu.as_ptr() as u64);
        let items: Vec<MenuItem> = items.iter().map(|&(tag, after)| MenuItem { plugin: "Test", tag, label: "Test", style: MenuStyle { after, ..Default::default() } }).collect();
        let s = MenuSubject { kind, message_id: Some(CH), text: Some("text".into()), ..Default::default() };
        let added = unsafe { add_items(&f, vec.as_mut_ptr() as u64, &s, false, &items) };
        let names = (0..vec[2] as usize).map(|i| {
            let at = vec[1] + (i * ITEM) as u64;
            if kind_of(at) == Some(SEPARATOR) { return "|".into(); }
            let id = item_id(at).unwrap_or("-".into());
            id.strip_prefix("vinny-menu-").map_or(id.clone(), |tag| format!("+{tag}"))
        }).collect();
        (names, added)
    }

    #[test]
    fn an_item_goes_right_after_the_one_it_names() {
        const COPY: Option<&str> = Some("copy-text");
        let message = ["add-reaction", "|", "reply", "|", "copy-text", "pin", "|", "delete"];
        let add = |items: &[(u32, Option<&'static str>)]| adding(MenuKind::Message, &message, items);
        assert_eq!(add(&[(1, COPY)]), (vec!["add-reaction", "|", "reply", "|", "copy-text", "+1", "pin", "|", "delete"].into_iter().map(String::from).collect(), 1), "alone: no separator, no group");
        assert_eq!(add(&[(2, None), (3, None)]).0[8..], ["|", "+2", "+3"], "the others as ever");
        // Both kinds, whichever plugin comes first.
        for items in [[(1, COPY), (2, None), (3, None)], [(2, None), (3, None), (1, COPY)]] {
            let (names, added) = add(&items);
            assert_eq!(names, ["add-reaction", "|", "reply", "|", "copy-text", "+1", "pin", "|", "delete", "|", "+2", "+3"]);
            assert_eq!(added, 4);
        }
        // Two after the same one: Vencord's second splice pushes the first down.
        assert_eq!(add(&[(1, COPY), (4, COPY)]).0[4..8], ["copy-text", "+4", "+1", "pin"]);
        // No Copy Text: not there, and nothing else changes.
        assert_eq!(adding(MenuKind::Message, &["reply", "|", "copy-id"], &[(1, COPY)]), (vec!["reply".into(), "|".into(), "copy-id".into()], 0));
        assert_eq!(adding(MenuKind::Message, &["reply"], &[(1, COPY), (2, None)]).0, ["reply", "|", "+2"]);
        // The last item, and the only one.
        assert_eq!(adding(MenuKind::Message, &["reply", "copy-text"], &[(1, COPY)]).0, ["reply", "copy-text", "+1"]);
        // On a kept delete, what MessageLogger leaves.
        assert_eq!(adding(MenuKind::Message, &["copy-text", "copy-link", "|", "copy-id"], &[(2, None), (1, COPY)]).0, ["copy-text", "+1", "copy-link", "|", "copy-id", "|", "+2"]);
        // A sidebar menu keeps its place for the others too.
        assert_eq!(adding(MenuKind::Channel, &["mark-channel-read", "|", "copy-id"], &[(2, None), (1, Some("copy-id"))]).0, ["mark-channel-read", "+2", "|", "copy-id", "+1"]);
    }

    #[test]
    fn pins_go_where_vencord_puts_them() {
        let (items, _) = build(&["-", "|", "x", "close-dm", "|", "-"]);
        assert_eq!(pins_place(MenuKind::User, items.as_ptr() as u64, 6, 0x5150), Some(3), "before Close DM");
        let (items, _) = build(&["-", "|", "x"]);
        assert_eq!(pins_place(MenuKind::User, items.as_ptr() as u64, 3, 0x5150), None, "a user's menu without a DM");
        // [a, ---, b, Leave Group]: at the start of its group.
        let mut items = menu(4, 0, "a", &[1]);
        items[3 * ITEM / 8 + 3] = vtable(0x5150) as *const _ as u64;
        assert_eq!(pins_place(MenuKind::GroupDm, items.as_ptr() as u64, 4, 0x5150), Some(2));
        assert_eq!(pins_place(MenuKind::GroupDm, items.as_ptr() as u64, 4, 0x9999), None);
        assert_eq!(pins_place(MenuKind::Channel, items.as_ptr() as u64, 4, 0x5150), None);
    }

    #[test]
    fn lines_are_made_as_discord_reads_and_frees_them() {
        unsafe extern "C-unwind" fn string(at: *const u8, len: usize) -> Words { Words([24, at as u64, len as u64]) }
        let f = Fns { entry_new: test_entry as *const () as u64, push: test_push as *const () as u64, alloc: test_alloc as *const () as u64, drop_item: None, mark_read: vec![], mute: vec![],
            own: Some(Own { string: string as *const () as u64, leave_group: 0, open: 0, position: 0, update: 0 }) };
        let clicks = std::rc::Rc::new(std::cell::Cell::new((0u64, 0u64)));
        let seen = clicks.clone();
        let l = Line::Item("Unpin DM".into(), Colour::Danger, std::rc::Rc::new(move |w, a| seen.set((w, a))));
        unsafe {
            let item = line(&f, &l).unwrap();
            let bytes = std::slice::from_raw_parts(item.0.as_ptr() as *const u8, ITEM);
            assert_eq!((item.0[0], item.0[1], bytes[0x20 + ENTRY_COLOUR]), (ACTION, 0, DANGER));
            assert_eq!(handler_call(item.0.as_ptr() as u64), Some(acted as *const () as u64));
            assert_eq!(item_id(item.0.as_ptr() as u64), None, "a name is nobody's id");
            let act = (item.0[2] + 16) as *mut Act;
            assert!(acted(act, 1, 7, &9));
            assert_eq!(clicks.get(), (7, 9));
            assert_eq!(line(&f, &Line::Separator).unwrap().0[0], SEPARATOR);

            let sub = submenu(&f, "vinny-pin-dm", static_label("Pin DMs"), vec![l, Line::Separator]).unwrap();
            assert_eq!((sub.0[0], sub.0[3]), (SUBMENU, NO_CLICK));
            assert_eq!(item_id(sub.0.as_ptr() as u64).as_deref(), Some("vinny-pin-dm"));
            assert_eq!(std::rc::Rc::strong_count(&clicks), 2);
            drop_lines((sub.0[1] + 16) as *mut Vec<Line>);
            drop_act(act);
            assert_eq!(std::rc::Rc::strong_count(&clicks), 1, "both freed");
        }
        assert_eq!((std::mem::offset_of!(RcAct, act), std::mem::offset_of!(RcLines, lines)), (16, 16));
    }

    #[test]
    fn lines_go_where_vencord_puts_them() {
        unsafe extern "C-unwind" fn string(at: *const u8, len: usize) -> Words { Words([24, at as u64, len as u64]) }
        let f = Fns { drop_item: Some(record_drop as *const () as u64), own: Some(Own { string: string as *const () as u64, leave_group: 0, open: 0, position: 0, update: 0 }), ..test_fns() };
        let rich = |id| Line::Rich(Rich { id, label: "x".into(), icon: Some(icons::LINK), act: std::rc::Rc::new(|_, _| ()) });
        let put = |spec: &[&'static str], steps: &[(Place, &[&'static str])]| -> (String, usize) {
            DROPPED.with(|d| d.borrow_mut().clear());
            let (mut menu, mut vec) = build(spec);
            menu.resize((spec.len() + 12) * ITEM / 8, 0);
            (vec[0], vec[1]) = (spec.len() as u64 + 12, menu.as_ptr() as u64);
            let mut added = 0;
            for (place, ids) in steps {
                let lines: Vec<Line> = ids.iter().map(|id| rich(id)).collect();
                added += unsafe { add_with(&f, vec.as_mut_ptr() as u64, *place, &lines) };
            }
            let at = |i: usize| vec[1] + (i * ITEM) as u64;
            ((0..vec[2] as usize).map(|i| if kind_of(at(i)) == Some(SEPARATOR) { "|".into() } else { item_id(at(i)).unwrap_or("-".into()) }).collect::<Vec<_>>().join(" "), added)
        };
        let user = ["profile", "|", "block", "|", "copy-id"];
        assert_eq!(put(&user, &[(Place::End, &["vc-a"])]), ("profile | block | copy-id | vc-a".into(), 2));
        assert_eq!(put(&user, &[(Place::End, &["vc-a"]), (Place::End, &["vc-b"])]).0, "profile | block | copy-id | vc-a vc-b", "no separator between two pushed ones");
        assert_eq!(put(&user, &[(Place::BeforeLast, &["i", "j"])]), ("profile | block | i j | copy-id".into(), 3));
        assert_eq!(put(&user, &[(Place::End, &["vc-a"]), (Place::BeforeLast, &["i"])]).0, "profile | block | copy-id | i | vc-a", "a pushed one is the last child");
        assert_eq!(put(&user, &[(Place::End, &["vc-a"]), (Place::End, &["vc-b"]), (Place::BeforeLast, &["i"])]).0, "profile | block | copy-id | vc-a | i | vc-b");
        assert_eq!(put(&["a", "b"], &[(Place::BeforeLast, &["i"])]).0, "i | a b", "one group only");
        assert_eq!(put(&user, &[(Place::BeforeLastItem, &["raw"])]).0, "profile | block | raw copy-id");
        assert_eq!(put(&user, &[(Place::End, &["vc-a"]), (Place::BeforeLastItem, &["raw"])]).0, "profile | block | raw copy-id | vc-a");
        assert_eq!(put(&["a", "|", "b"], &[(Place::BeforeLastItem, &["raw"])]).0, "a | raw | b", "no Copy ID");
        assert_eq!(put(&["a", "|", "b", "#", "|", "c"], &[(Place::BeforeLastItem, &["raw"])]).0, "a | b raw - | c", "Copy ID by its icon");
        let message = ["reply", "|", "copy-link", "tts", "|", "search-google", "|", "copy-id"];
        assert_eq!(put(&message, &[(Place::GroupOf("copy-link"), &["s"])]).0, "reply | copy-link tts s | search-google | copy-id");
        assert_eq!(put(&message, &[(Place::GroupOf("nothing"), &["s"])]), (message.join(" "), 0));
        assert!(DROPPED.with(|d| d.borrow().is_empty()));
        assert_eq!(put(&message, &[(Place::InsteadOf("search-google"), &["s"])]).0, "reply | copy-link tts | s | copy-id");
        assert_eq!(DROPPED.with(|d| d.borrow().clone()), [5], "Discord's own is dropped, once");
        assert_eq!(put(&message, &[(Place::InsteadOf("nothing"), &["s"])]), (message.join(" "), 0));
        let delete = |spec: &[&'static str]| put(spec, &[(Place::OneBefore("delete"), &["s"])]).0;
        assert_eq!(delete(&["a", "|", "b", "report", "delete", "|", "copy-id"]), "a | b s report delete | copy-id");
        assert_eq!(delete(&["a", "|", "report", "delete"]), "a | s report delete");
        assert_eq!(delete(&["a", "|", "delete", "|", "b"]), "a | s delete | b", "alone: splice(-1)");
        assert_eq!(delete(&["delete", "b", "c"]), "delete b s c", "first: splice(-1)");
        assert_eq!(delete(&["a", "|", "b"]), "a | b", "no Delete, no item");
        assert_eq!(put(&[], &[(Place::End, &["vc-a"])]).1, 0, "an empty menu stays empty");

        let sub = Line::Sub { id: "vc-sub", label: "Search Text".into(), icon: Some(icons::SEARCH), lines: vec![rich("a"), rich("b")] };
        let item = unsafe { line(&f, &sub) }.unwrap();
        let bytes = unsafe { std::slice::from_raw_parts(item.0.as_ptr() as *const u8, ITEM) };
        assert_eq!((item.0[0], item_id(item.0.as_ptr() as u64).as_deref()), (SUBMENU, Some("vc-sub")));
        assert_eq!(u16::from_le_bytes([bytes[SUBMENU_ENTRY + ENTRY_ICON], bytes[SUBMENU_ENTRY + ENTRY_ICON + 1]]), icons::SEARCH);
        unsafe { drop_lines((item.0[1] + 16) as *mut Vec<Line>) };
        let red = unsafe { line(&f, &Line::Red(Rich { id: "r", label: "x".into(), icon: None, act: std::rc::Rc::new(|_, _| ()) })) }.unwrap();
        assert_eq!((unsafe { *(red.0.as_ptr() as *const u8).add(0x20 + ENTRY_COLOUR) }, item_id(red.0.as_ptr() as u64).as_deref()), (DANGER, Some("r")));
        unsafe { drop_act((red.0[2] + 16) as *mut Act) };
        // The media viewer calls an item's click with (closure, window, app), and only if it asks for no view.
        let seen = std::rc::Rc::new(std::cell::Cell::new((0, 0)));
        let to = seen.clone();
        let item = unsafe { line(&f, &Line::Viewless(Rich { id: "a", label: "x".into(), icon: None, act: std::rc::Rc::new(move |w, a| to.set((w, a))) })) }.unwrap();
        assert_eq!(item.0[..2], [ACTION, VIEWLESS]);
        let click: unsafe extern "C-unwind" fn(u64, u64, u64) = unsafe { std::mem::transmute(safe_read(item.0[3] + 0x28, 8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).unwrap()) };
        unsafe { click(item.0[2] + 16, 5, 6) };
        assert_eq!(seen.get(), (5, 6));
        unsafe { drop_act((item.0[2] + 16) as *mut Act) };
    }

    #[test]
    fn a_dropped_handler_frees_its_text() {
        let mut click = std::mem::ManuallyDrop::new(Click { tag: 1, kind: 0, message: CH, channel: CH, guild: 0, user: 0, text: Some("text".into()), selected: true });
        assert!(CLICK.0[0] as usize == drop_click as *const () as usize && CLICK.0[1] as usize == std::mem::size_of::<Click>());
        unsafe { drop_click(&mut *click) }; // once, as Discord does; leaks or a second free show under the allocator's checks
    }

    #[test]
    fn short_ids_are_inline() {
        let mut s = [0u8; 24];
        s[0] = 4;
        s[1..5].copy_from_slice(b"copy");
        assert_eq!(shared_string(s.as_ptr() as u64).as_deref(), Some("copy"));
    }

    fn test_fns() -> Fns {
        Fns { entry_new: test_entry as *const () as u64, push: test_push as *const () as u64, alloc: test_alloc as *const () as u64, drop_item: None, mark_read: vec![], mute: vec![], own: None }
    }

    #[test]
    fn openers_stand_in_the_menus_of_users_and_servers_once() {
        let s = |kind| MenuSubject { kind, user_id: Some(CH), guild_id: Some(CH + 1), channel_id: Some(CH + 2), ..Default::default() };
        assert_eq!([MenuKind::User, MenuKind::Guild, MenuKind::Channel, MenuKind::GroupDm, MenuKind::Message].map(|k| about(&s(k))),
            [Some((CH, false)), Some((CH + 1, true)), None, None, None]);
        assert_eq!(about(&MenuSubject { user_id: None, ..s(MenuKind::User) }), None);
        assert_eq!(person(FIRST_PERSON, &[CH, 0, 0, 0, 0, 0, 0, 0, 0]).map(|s| (s.kind, s.user_id, s.channel_id)), Some((MenuKind::User, Some(CH), None)));
        assert_eq!([(FIRST_PERSON, 1), (THREE_DOTS, 1), (THREE_DOTS, 0)].map(|(which, has)| person(which, &[CH, has, CH + 1, 0, 0, 0, 0, 0, 0]).and_then(|s| s.guild_id)), [None, Some(CH + 1), None], "only the three dots say in which server");
        assert!(person(FIRST_PERSON, &[7, 0, 0, 0, 0, 0, 0, 0, 0]).is_none());

        let f = test_fns();
        let ids = |vec: &[u64; 3]| -> Vec<String> { (0..vec[2] as usize).map(|i| vec[1] + (i * ITEM) as u64).map(|at| if kind_of(at) == Some(SEPARATOR) { "|".into() } else { item_id(at).unwrap_or("-".into()) }).collect() };
        let (mut menu, mut vec) = build(&["profile", "|", "copy-id"]);
        menu.resize(8 * ITEM / 8, 0);
        (vec[0], vec[1]) = (8, menu.as_ptr() as u64);
        let out = vec.as_mut_ptr() as u64;
        unsafe {
            assert_eq!(add_openers(&f, out, CH, false), 0, "nobody asks: untouched");
            assert_eq!(ids(&vec), ["profile", "|", "copy-id"]);
            set_opener(1, Some(MenuOpener::Reviews));
            set_opener(1, Some(MenuOpener::Reviews));
            assert_eq!(openers(), [MenuOpener::Reviews]);
            assert_eq!(add_openers(&f, out, CH, false), 2);
            assert_eq!(ids(&vec), ["profile", "|", "copy-id", "|", "vinny-view-reviews"], "at the end, in a group of its own");
            assert_eq!(add_openers(&f, out, CH, false), 0, "never twice");
            let item = vec[1] + 4 * ITEM as u64;
            assert_eq!(handler_call(item), Some(acted as *const () as u64));
            assert_eq!(safe_read(item + 0x20 + ENTRY_ICON as u64, 2).unwrap(), OPEN_EXTERNAL.to_le_bytes());
            assert_eq!(shared_string(item + 0x20 + 0x90).as_deref(), Some("View Reviews"));
            // A builder with nothing to show leaves it at that.
            vec[2] = 0;
            assert_eq!((add_openers(&f, out, CH, false), vec[2]), (0, 0));
        }
        set_opener(1, None);
        assert!(openers().is_empty());
    }

    unsafe extern "C-unwind" fn test_grow(vec: *mut [u64; 3]) { unsafe {
        let v = &mut *vec;
        let new = std::alloc::alloc_zeroed(std::alloc::Layout::array::<Row>(v[0] as usize * 2).unwrap()) as *mut Row;
        new.copy_from_nonoverlapping(v[1] as *const Row, v[2] as usize);
        (v[0], v[1]) = (v[0] * 2, new as u64);
    }}

    #[test]
    fn the_server_header_gets_a_row_that_only_vinny_knows() {
        let theirs: [Row; 2] = [[0x8000_0000_0000_0015, 0, 0, 0, 0, 0, 0], [COPY_ROW, 4, b"1234".as_ptr() as u64, 4, 0, 0, 0]];
        let mut vec = [2, theirs.as_ptr() as u64, 2];
        unsafe {
            assert_eq!(add_rows(test_alloc, test_grow, &mut vec, &[]), 0);
            assert_eq!(vec, [2, theirs.as_ptr() as u64, 2], "nobody asks: untouched");
            assert_eq!(add_rows(test_alloc, test_grow, &mut vec, &[MenuOpener::Reviews]), 2);
            let rows = std::slice::from_raw_parts(vec[1] as *const Row, vec[2] as usize);
            assert_eq!((rows.len(), &rows[..2], rows[2][0]), (4, &theirs[..], NO_ROW));
            assert_eq!(rows.iter().map(|r| opener_row(r)).collect::<Vec<_>>(), [None, None, None, Some(MenuOpener::Reviews)]);
            // What Discord frees is what was allocated.
            assert_eq!((rows[3][0], rows[3][1], rows[3][4]), (COPY_ROW, rows[3][3], COPY_LINK));
            let id = row_id(&rows[3]);
            assert_eq!(std::slice::from_raw_parts(id.at, id.len), b"vinny-view-reviews");
            assert_eq!(row_icon(&rows[3]), OPEN_EXTERNAL as u64);
            assert_eq!(shared_string(row_label(&rows[3]).0.as_ptr() as u64).as_deref(), Some("View Reviews"));
            // No rows at all: no server.
            let mut none = [1, theirs.as_ptr() as u64, 0];
            assert_eq!(add_rows(test_alloc, test_grow, &mut none, &[MenuOpener::Reviews]), 0);
        }
    }

    #[test]
    fn a_plugins_header_row_ends_the_group_with_privacy() {
        const LINE: HeaderLine = HeaderLine { id: "vc-test-line", label: "Test", icon: icons::SAFETY, act: |_, _, _| {}, ready: || true };
        unsafe extern "C-unwind" fn id_of(row: *const Row) -> Text { let id: &str = if unsafe { (*row)[0] } == 7 { "privacy" } else { "other" }; Text { at: id.as_ptr(), len: id.len() } }
        let (other, none) = ([1u64, 0, 0, 0, 0, 0, 0], [NO_ROW, 0, 0, 0, 0, 0, 0]);
        let theirs: [Row; 5] = [other, none, [7, 0, 0, 0, 0, 0, 0], other, none];
        let mut vec = [5, theirs.as_ptr() as u64, 5];
        unsafe {
            let add = |vec: &mut [u64; 3], lines: &[HeaderLine]| add_header_lines(test_alloc, test_grow, vec, lines, |r| id_of(r));
            assert_eq!((add(&mut vec, &[]), vec), (0, [5, theirs.as_ptr() as u64, 5]), "off: untouched");
            assert_eq!(add(&mut vec, &[LINE]), 1);
            set_header_line(LINE, true);
            let rows = std::slice::from_raw_parts(vec[1] as *const Row, vec[2] as usize);
            assert_eq!(rows.iter().map(|r| line_row(r).map(|l| l.id)).collect::<Vec<_>>(), [None, None, None, None, Some("vc-test-line"), None]);
            assert_eq!((rows[4][0], rows[4][1], rows[4][4], row_icon(&rows[4])), (COPY_ROW, rows[4][3], COPY_LINK, icons::SAFETY as u64));
            assert_eq!(shared_string(row_label(&rows[4]).0.as_ptr() as u64).as_deref(), Some("Test"));
            set_header_line(LINE, false);
            assert!(header_lines().is_empty() && line_row(&rows[4]).is_some(), "a menu that is open keeps its words");
            let mut none = [2, theirs.as_ptr() as u64, 2];
            assert_eq!(add(&mut none, &[LINE]), 0, "no Privacy Settings: no row");
        }
    }

    #[test]
    fn mute_is_known_by_its_click_or_its_submenu() {
        let fills = vtable(0x700);
        let item = |words: [u64; 4]| words;
        let menu = item([0, 1, fills.as_ptr() as u64, 0]);
        let click = item([ACTION, 0, 1, fills.as_ptr() as u64]);
        let other = item([SEPARATOR, 0, fills.as_ptr() as u64, fills.as_ptr() as u64]);
        assert_eq!([menu, click, other].map(|i| is_mute(i.as_ptr() as u64, &[0x700])), [true, true, false]);
        assert!(!is_mute(menu.as_ptr() as u64, &[0x701]));
    }

    #[test]
    fn a_boxed_click_runs_once_and_is_dropped_by_its_call() {
        let seen = std::rc::Rc::new(std::cell::Cell::new((0u64, 0u64)));
        let s = seen.clone();
        let mut boxed = std::mem::ManuallyDrop::new(std::rc::Rc::new(move |w, a| s.set((w, a))) as Act);
        unsafe { act_once(&mut *boxed, 1, 7, &9) };
        assert_eq!((seen.get(), std::rc::Rc::strong_count(&seen)), ((7, 9), 1));
        assert_eq!((ONCE.0[1] as usize, ONCE.0[2] as usize), (16, 8));
    }

    /// The openers' guards against the frozen build, and what the code there shows.
    #[test]
    #[ignore]
    fn opener_guards_match_the_frozen_menu_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let people = PEOPLE.map(|(_, r)| r);
        let hooked = [&people[..], &[ROWS, ROW_ID, ROW_ICON, ROW_LABEL, ROW_CLICK]].concat();
        let all = [&hooked[..], &[HAS_WORKSPACE, IN_WINDOW, GROW, LOCK, UNLOCK, crate::who_reacted::USER], &PEOPLE_WITNESSES, &NAME_WITNESSES, &HEADER_WITNESSES].concat();
        for range in &all { assert_eq!(crate::settings_menu::section_hash(&m, *range), Some(range.2), "+{:#x}", range.0); }
        for range in &hooked { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        let text = m.section("__TEXT", "__text").unwrap();
        let words = |r: (u64, u64, u64)| -> Vec<u32> {
            let i = (text.offset as u64 + r.0 + m.text_base - text.addr) as usize;
            file[i..i + (r.1 - r.0) as usize].chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect()
        };
        let calls = |r: (u64, u64, u64)| -> Vec<u64> {
            words(r).iter().zip(0u64..).filter(|(w, _)| **w >> 26 & 0x1f == 0b00101).map(|(w, i)| (r.0 as i64 + i as i64 * 4 + (((w << 6) as i32) >> 6) as i64 * 4) as u64).collect()
        };
        // No menu's builder calls another that is hooked: no menu gets an opener twice.
        let menus: Vec<_> = people.into_iter().chain(BUILDERS.iter().map(|b| b.range)).collect();
        for m in &menus { assert!(!calls(*m).iter().any(|c| *c != m.0 && menus.iter().any(|o| o.0 == *c)), "+{:#x} calls a hooked builder", m.0); }
        // The item handler of Discord's takes the cache's lock; so does the header click's lookup, through its rows.
        const TAKES_LOCK: [u64; 2] = [0x7c1a734, 0xbc73944];
        assert!(calls(PEOPLE_WITNESSES[4]).iter().any(|c| TAKES_LOCK.contains(c)));
        assert!(calls(BUILDERS[0].range).contains(&NAME_WITNESSES[2].0) && calls(NAME_WITNESSES[2])[0] == NAME_WITNESSES[3].0
            && calls(NAME_WITNESSES[3]).iter().any(|c| TAKES_LOCK.contains(c)));
        assert!(calls(ROW_CLICK).contains(&HEADER_WITNESSES[0].0) && calls(HEADER_WITNESSES[0]).contains(&ROWS.0) && calls(ROWS).iter().any(|c| TAKES_LOCK.contains(c)));
        // ldr x8, [x0, #0x18]; ldr x9, [x0, #0x20]: a username.
        let username = words(NAME_WITNESSES[0]);
        for (at, to) in [(USERNAME, 8), (USERNAME + 8, 9)] { assert!(username.contains(&(0xf940_0000 | (at as u32 / 8) << 10 | to))); }
        assert!(words(GROW).contains(&(0x5280_0004 | (std::mem::size_of::<Row>() as u32) << 5)), "a row's size");
        // Discord's list of icons, 0x50 bytes a piece from the first: name, then length.
        let icon_name = |n: u16| {
            let at = 0x1a43_a870 + n as usize * 0x50 - icon(MenuIcon::Clock) as usize * 0x50;
            let word = |at: usize| u64::from_le_bytes(file[at..at + 8].try_into().unwrap());
            let (name, len) = ((word(at) & 0xf_ffff_ffff) as usize, word(at + 8) as usize);
            std::str::from_utf8(&file[name..name + len]).unwrap()
        };
        assert_eq!([MenuIcon::Clock, MenuIcon::Trash, MenuIcon::Eye, MenuIcon::Translate, MenuIcon::OpenExternal].map(|i| icon_name(icon(i))),
            ["Clock", "Trash", "Eye", "Language", "LinkExternalMedium"]);
        assert_eq!([icons::LINK, icons::IMAGE, icons::COPY, icons::SEARCH, icons::BRACKETS, icons::SAFETY, icons::INFO].map(icon_name), ["Link", "Image", "Copy", "MagnifyingGlass", "AngleBrackets", "PrivacyAndSafety", "CircleInformation"]);
        // The id ReplaceGoogleSearch looks for.
        assert_eq!(&file[0x10cc_a8d6..][..13], b"search-google");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let builders = BUILDERS.iter().map(|b| b.range);
        let all = [ENTRY_NEW, PUSH, ALLOC, QUICK_ROW, DROP_ITEM].into_iter()
            .chain([STRING, LEAVE_GROUP, OPEN, POSITION, UPDATE]).chain(OWN_WITNESSES)
            .chain(RC_WITNESSES).chain(LAYOUT_WITNESSES).chain(MARK_READ_HANDLERS).chain(MUTE_HANDLERS).chain(MESSAGE_WITNESSES).chain(builders.clone());
        for range in all { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in builders.chain([QUICK_ROW]) { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        // The sizes and places the witnesses show, decoded.
        let text = m.section("__TEXT", "__text").unwrap();
        let words = |r: (u64, u64, u64)| -> Vec<u32> {
            let i = (text.offset as u64 + r.0 + m.text_base - text.addr) as usize;
            file[i..i + (r.1 - r.0) as usize].chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect()
        };
        let mov_w2 = |n: usize| 0x5280_0002 | (n as u32) << 5;
        assert!(words(LAYOUT_WITNESSES[0]).contains(&mov_w2(ENTRY)), "the constructor copies an entry");
        for w in &LAYOUT_WITNESSES[1..] { assert!(words(*w).contains(&mov_w2(ITEM)), "the setters copy an item"); }
        assert!(words(PUSH).contains(&mov_w2(ITEM)), "push copies an item");
        assert!(words(LAYOUT_WITNESSES[2]).contains(&(0x7900_0101 | (ENTRY_ICON as u32 / 2) << 10)), "strh w1, [x8, icon]");
        assert!(words(LAYOUT_WITNESSES[3]).contains(&(0x3900_0101 | (ENTRY_COLOUR as u32) << 10)), "strb w1, [x8, colour]");
        // The builder: `ldr x8, [x19, #0x10]`, then `ldp x0, x1, [x19, #0x18]` (pointer, length)
        // into the "Search with Google" address; its first cache lock, before any branch around it.
        let builder = words(BUILDERS[4].range);
        let word_at = |at: u64| builder[((at - BUILDERS[4].range.0) / 4) as usize];
        let calls = |at: u64, to: u64| word_at(at) >> 26 == 0b100101 && (at as i64 + (((word_at(at) << 6) as i32) >> 6) as i64 * 4) as u64 == to;
        assert_eq!([word_at(0x3c3e90c), word_at(0x3c3e918)], [0xf940_0000 | (MESSAGE_PROPS_SELECTED as u32 / 8) << 10 | 19 << 5 | 8, 0xa940_0000 | (MESSAGE_PROPS_SELECTED as u32 / 8 + 1) << 15 | 1 << 10 | 19 << 5]);
        assert!(calls(0x3c3e920, MESSAGE_WITNESSES[0].0) && calls(0x3c3e71c, MESSAGE_WITNESSES[2].0));
        // Discord's own names: "copy-text", and its Translate item's icon.
        let at = |off: u64, len: usize| &file[off as usize..off as usize + len];
        assert_eq!((at(0x10cc8e22, 9), at(0x10cc197e + 6, 1), at(0x10cc197e + 7, 1)), (&b"copy-text"[..], &[((0x3bdb440 - 0x3bdb2fc) / 4) as u8][..], &[((0x3bdb3c8 - 0x3bdb2fc) / 4) as u8][..]));
        assert_eq!(at(0x3bdb588, 4), (0x5280_0000u32 | (TRANSLATE as u32) << 5).to_le_bytes());
        // ldp x24, x8, [x0, #ids]: the quick row reads the channel and the message.
        assert!(words(QUICK_ROW).contains(&(0xa940_0000 | (MESSAGE_PROPS_IDS as u32 / 8) << 15 | 8 << 10 | 24)), "the ids in the message props");
    }
}
