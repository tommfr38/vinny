//! Plugins' items in Discord's context menus, stable 2.0.101989: MessageLogger's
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
//! PinDMs has lines of its own: a "Pin DMs" submenu in the DM menus, and a menu Vinny opens on
//! a category's header (`Research/Pin DMs - Menus.md`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use vinny::core::{MenuIcon, MenuItem, MenuKind, MenuPlan, MenuStyle, MenuSubject, QUICK_REACTIONS};
use vinny_hook::inline::safe_read;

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
    Builder { name: "server", kind: MenuKind::Guild, range: (0x2cbf074, 0x2cbf1c4, 0x5ec17a331335ab87) },
    Builder { name: "channel", kind: MenuKind::Channel, range: (0x2cc7f7c, 0x2ccad34, 0xcdd33ade7ece2044) },
    Builder { name: "DM", kind: MenuKind::User, range: (0xf26454, 0xf283dc, 0x1c9fc6fcbf42f757) },
    Builder { name: "group DM", kind: MenuKind::GroupDm, range: (0x1f65aec, 0x1f66630, 0x9de997b731455aee) },
    Builder { name: "message", kind: MenuKind::Message, range: (0x3c3e64c, 0x3c40e1c, 0x34e0b505c9f4c2d1) },
];
/// `Entry::new(&label, checkable, checked) -> Entry` (it writes the defaults
/// above), `Vec<MenuItem>::push(&mut vec, &item)` (the channel list's copy; the
/// message menu's own does the same: one element type, one allocator), and
/// Discord's allocator `alloc(size, align)` (null when it can't), for the
/// handler's `Rc`. The size comes first: 687742's took the alignment first.
const ENTRY_NEW: (u64, u64, u64) = (0x921bcb4, 0x921bd5c, 0x0e6158c518b82ae8);
const PUSH: (u64, u64, u64) = (0x2cbea20, 0x2cbea98, 0xaee8e98549b45dcf);
const ALLOC: (u64, u64, u64) = (0x5063058, 0x50630c8, 0xd33211794d888c6c);
/// What frees the handler: an item's handler drop (strong count at the
/// pointer, `drop_slow` at zero), `drop_slow` (closure at +0x10, then the vtable's
/// drop), the free of the allocation it ends in, and the dealloc that calls
/// (`ALLOC`'s counterpart). Checked, not called: they make the handler an `Rc`.
const RC_WITNESSES: [(u64, u64, u64); 4] = [
    (0x324ec4, 0x324f00, 0x40c35acd8592dda8),
    (0x720092c, 0x7200998, 0x64c43e0bcc5d9be1),
    (0x1c6634, 0x1c6684, 0x1e181e40197ce31a),
    (0x50630c8, 0x5063114, 0xecded33f6dbd295c),
];
/// What shows the layout above: Discord's constructor of an action item (its
/// words and where the entry goes) and its setters of an item's id, icon and
/// colour (each with the item's size and the entry's place). Checked, not called.
const LAYOUT_WITNESSES: [(u64, u64, u64); 4] = [
    (0x3857cd0, 0x3857d60, 0x8ad15af161115e3a),
    (0x7097afc, 0x7097bf8, 0x51e681206b6dfcf4),
    (0x71ff8b4, 0x71ff8f8, 0xbbc4801c040d661c),
    (0x71ff8f8, 0x71ff93c, 0xd1b31de706aaaa8b),
];

/// Not called, but read for the message menu: Discord's "Search with Google"
/// address, which the builder makes of the selected text; whether the quick
/// reactions show; and the first step of the builder that takes the cache's lock,
/// which shows that nobody holds it when the builder starts.
const MESSAGE_WITNESSES: [(u64, u64, u64); 5] = [
    (0xa8fc5f0, 0xa8fc684, 0xd861849350684f37),
    (0x3c3df10, 0x3c3df9c, 0x6e4caa59d5d31171),
    (0x3a30934, 0x3a309b0, 0xacd4f698b69a985e),
    (0x7c1a734, 0x7c1a738, 0xacfa9e92632a736b),
    (0xbc73ac4, 0xbc73ad4, 0xe4fc3e516754011e),
];
/// Whether [`MESSAGE_WITNESSES`] are as known. Without them menus have no text.
static TEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The message menu's quick-reaction row: `row(&message, _, _, cx) -> Vec<MenuItem>`
/// (x8), the message's channel and id at +0x90 and +0x98 of x0, as in the
/// builder's props. Its callers append the menu's items to the row's Vec (0x220 a piece).
const QUICK_ROW: (u64, u64, u64) = (0x3c3d1f8, 0x3c3d2d8, 0x64f4e23520ee271f);
/// `CALLS` entries for the row (past the builders).
const ROW: u64 = BUILDERS.len() as u64;

/// Discord's drop for one menu item (`drop_in_place`, x0 = the item): by kind, the
/// entry and the `Rc` handler (2), the entry and submenu (0, 1, 3), nothing for a
/// separator (4). Discord's slice drops call a copy of it every 0x220 bytes.
/// Without it, nothing is taken out.
const DROP_ITEM: (u64, u64, u64) = (0x70e7904, 0x70e7a2c, 0x88ae8387508aeb2d);

/// "Mark As Read"'s click handler (its `call`) where the item has no element id:
/// the channel menu's (channel_menu.rs:1058; threads too) and the group DM
/// menu's (group_dm.rs:40), both the first item, in a group of their own.
/// (A category's is another, but MessageLogger has nothing to clear there.)
const MARK_READ_HANDLERS: [(u64, u64, u64); 2] = [
    (0x2cacdc4, 0x2caced0, 0x2403db78a682aa72),
    (0x1e58f7c, 0x1e59078, 0x3d58ca36532bd74f),
];

#[repr(C)] struct Item([u64; ITEM / 8]);
#[repr(C)] struct Entry([u64; ENTRY / 8]);
type EntryNew = unsafe extern "C-unwind" fn(*const [u64; 3], u32, u32) -> Entry;
type Push = unsafe extern "C-unwind" fn(*mut [u64; 3], *const Item);
/// Size, then alignment.
type Alloc = unsafe extern "C-unwind" fn(usize, usize) -> *mut u8;
type DropItem = unsafe extern "C-unwind" fn(*mut Item);

struct Fns { entry_new: u64, push: u64, alloc: u64, drop_item: Option<u64>, mark_read: Vec<u64>, own: Option<Own> }
/// For lines of Vinny's own ([`Line`]): text to an owned `SharedString`, "Leave Group"'s click
/// handler, and what opens a menu.
struct Own { string: u64, leave_group: u64, open: u64, position: u64, update: u64 }
static FNS: OnceLock<Fns> = OnceLock::new();

thread_local! {
    /// Builder calls under way on this thread: (which, out Vec, target,
    /// whether its text is a selection), innermost last.
    static CALLS: RefCell<Vec<(u64, u64, Option<MenuSubject>, bool)>> = const { RefCell::new(Vec::new()) };
}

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

/// The text selected in the message a menu opens on, from the menu's props.
fn selected(props: u64) -> Option<String> {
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
        let mut s = BUILDERS.get(which as usize).and_then(|b| subject(b.kind, regs));
        // A failure here must not lose the call below: the menu would go without its items.
        let selected = s.as_mut().is_some_and(|s| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| with_text(s, regs[0]))).unwrap_or(false));
        CALLS.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() > 32 { c.remove(0); }
            c.push((which, regs[8], s, selected));
        });
    });
}

extern "C" fn row_before(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let regs = unsafe { &*regs };
        let s = subject(MenuKind::Message, regs);
        CALLS.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() > 32 { c.remove(0); }
            c.push((ROW, regs[8], s, false));
        });
    });
}

/// The quick-reaction row is built: empty it if a plugin hides it.
extern "C" fn row_after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let Some((ROW, out, Some(s), _)) = CALLS.with(|c| c.borrow_mut().pop()) else { return };
        let Some(drop) = FNS.get().and_then(|f| f.drop_item) else { return };
        if !vec_at(out).is_some_and(|(_, len)| len > 0) { return; }
        if !crate::native::menu_plan(s).hide.contains(&QUICK_REACTIONS) { return; }
        let taken = unsafe { take_items(std::mem::transmute::<usize, DropItem>(drop as usize), out, |_| true) };
        if taken > 0 && first_open(ROW as usize) { crate::log(&format!("menu: took the quick-reaction row out ({taken} items) for the first time")); }
    });
}

extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let Some((which, out, s, selected)) = CALLS.with(|c| c.borrow_mut().pop()) else { return };
        let Some(f) = FNS.get() else { return };
        let first = first_open(which as usize);
        let built = if first { shape(out, &f.mark_read) } else { String::new() };
        // An empty menu: the builder had nothing to show (no such channel...).
        let plan = match &s {
            Some(s) if vec_at(out).is_some_and(|(_, len)| len > 0) => crate::native::menu_plan(s.clone()),
            _ => MenuPlan::default(),
        };
        let hidden = match f.drop_item {
            Some(d) if !plan.hide.is_empty() => unsafe { hide_items(std::mem::transmute::<usize, DropItem>(d as usize), out, &plan.hide) },
            _ => 0,
        };
        let mut added = match &s { Some(s) => unsafe { add_items(f, out, s, selected, &plan.items) }, None => 0 };
        if let Some(s) = &s { added += unsafe { add_pins(f, out, s) }; }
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

/// Logs a menu's first opening: whether its target was read (no ids), its shape, what changed.
fn log_first(which: usize, s: &Option<MenuSubject>, built: &str, added: usize, hidden: usize) {
    let Some(b) = BUILDERS.get(which) else { return };
    let read = match s {
        None => "not read".to_string(),
        Some(s) => [("channel", s.channel_id), ("message", s.message_id), ("server", s.guild_id), ("user", s.user_id)]
            .iter().filter(|(_, v)| v.is_some()).map(|(n, _)| *n).collect::<Vec<_>>().join(" + "),
    };
    crate::log(&format!("menu: first {} menu: target {read}; {built}; {added} added, {hidden} taken out", b.name));
}

/// The `{cap, ptr, len}` of the Vec at `out`.
fn vec_at(out: u64) -> Option<(u64, usize)> {
    let v = safe_read(out, 24)?;
    let (ptr, len) = (word(&v, 1), word(&v, 2) as usize);
    (len <= 1024).then_some((ptr, len))
}

/// A `SharedString`'s text: first byte a length up to 23 (text inline), 24
/// (static: address, length) or 25 (`Arc<str>`: address of the counts, length).
fn shared_string(at: u64) -> Option<String> {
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

/// Discord's icon numbers: the place in its alphabetical list of icon names.
/// Clock and Trash are also what its own items use (Reminder, Delete Message).
fn icon(i: MenuIcon) -> u16 {
    match i { MenuIcon::Clock => 0x88, MenuIcon::Trash => 0x288, MenuIcon::Eye => 0x11f, MenuIcon::Translate => TRANSLATE }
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
const STRING: (u64, u64, u64) = (0xab8832c, 0xab883bc, 0x95beb5fc2ea55859);
/// "Leave Group"'s click handler: the item has no element id.
const LEAVE_GROUP: (u64, u64, u64) = (0x1e590a4, 0x1e590f8, 0x2f62a47c38e184a9);
/// Opens a menu of a Vec of items: `(&mut Workspace, x, y, key, length, &items (moved), &options
/// (moved), &mut Context<Workspace>)`; and where the mouse was at an event, `(&event, window)`
/// through x8.
const OPEN: (u64, u64, u64) = (0x713756c, 0x7137670, 0x14e138adc191b998);
const POSITION: (u64, u64, u64) = (0x9f37104, 0x9f371b0, 0xc81accd63ab844ad);
/// gpui's update of an entity (as `question.rs` uses it).
const UPDATE: (u64, u64, u64) = (0xa9e7b14, 0xa9e7d28, 0x3c638c83832d8309);
/// Relied on: the opener and its body (the options' layout), the tidying of the items, and
/// Discord's "Add to Group" (the submenu's layout).
const OWN_WITNESSES: [(u64, u64, u64); 4] = [
    (0x7258794, 0x72587fc, 0xc8d37cd355baa1e8),
    (0x725760c, 0x7257d98, 0x2b3028d9460fc9bc),
    (0x7238eb0, 0x7238f7c, 0x02edd21eed48e920),
    (0x1e25a78, 0x1e25b28, 0xb14c607fe7e2b59a),
];
/// A submenu, its content made when it is needed; its entry's place; no click on the item itself.
const SUBMENU: u64 = 1;
const SUBMENU_ENTRY: usize = 0x30;
const NO_CLICK: u64 = 2;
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
pub(crate) enum Line { Separator, Item(String, Colour, Act) }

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
static LINES: VTable = VTable([
    drop_lines as *const (), std::mem::size_of::<Vec<Line>>() as *const (), std::mem::align_of::<Vec<Line>>() as *const (),
    content as *const (), content as *const (), content as *const (),
]);

unsafe fn line(f: &Fns, l: &Line) -> Option<Item> { unsafe {
    let mut item = Item([0; ITEM / 8]);
    let Line::Item(label, colour, act) = l else {
        item.0[0] = SEPARATOR;
        return Some(item);
    };
    let entry_new: EntryNew = std::mem::transmute(f.entry_new as usize);
    let alloc: Alloc = std::mem::transmute(f.alloc as usize);
    let string: unsafe extern "C-unwind" fn(*const u8, usize) -> [u64; 3] = std::mem::transmute(f.own.as_ref()?.string as usize);
    let rc = alloc(std::mem::size_of::<RcAct>(), std::mem::align_of::<RcAct>()) as *mut RcAct;
    if rc.is_null() { return None; }
    rc.write(RcAct { strong: 1, weak: 1, act: act.clone() });
    // The entry takes the label over.
    let entry = entry_new(&string(label.as_ptr(), label.len()), 0, 0);
    item.0[..4].copy_from_slice(&[ACTION, 0, rc as u64, &ACT as *const VTable as u64]);
    item.0[4..4 + ENTRY / 8].copy_from_slice(&entry.0);
    (item.0.as_mut_ptr() as *mut u8).add(0x20 + ENTRY_COLOUR).write(*colour as u8);
    Some(item)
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
unsafe fn submenu(f: &Fns, id: &'static str, label: &'static str, lines: Vec<Line>) -> Option<Item> { unsafe {
    let entry_new: EntryNew = std::mem::transmute(f.entry_new as usize);
    let alloc: Alloc = std::mem::transmute(f.alloc as usize);
    let rc = alloc(std::mem::size_of::<RcLines>(), std::mem::align_of::<RcLines>()) as *mut RcLines;
    if rc.is_null() { return None; }
    rc.write(RcLines { strong: 1, weak: 1, lines });
    let label = crate::settings_page::static_string(label);
    let mut entry = entry_new(&label as *const _ as *const [u64; 3], 0, 0);
    std::mem::forget(label);
    style_entry(&mut entry.0, id, MenuStyle::default());
    let mut item = Item([0; ITEM / 8]);
    item.0[..4].copy_from_slice(&[SUBMENU, rc as u64, &LINES as *const VTable as u64, NO_CLICK]);
    item.0[SUBMENU_ENTRY / 8..(SUBMENU_ENTRY + ENTRY) / 8].copy_from_slice(&entry.0);
    Some(item)
}}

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
    let Some(item) = submenu(f, "vinny-pin-dm", "Pin DMs", lines) else { return 0 };
    let push: Push = std::mem::transmute(f.push as usize);
    push(out as *mut [u64; 3], &item); // moved into the Vec
    last_to(out, place, 1, len + 1);
    1
}}

/// What gpui's update hands [`opened`]'s closure.
#[repr(C)] struct Opening { workspace: u64, cx: [u64; 5], at: [f32; 2], key: &'static str, lines: *const [Line], done: bool }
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
        o.done = true;
        let items = items(f, &*o.lines);
        open(workspace, o.key.as_ptr(), o.key.len(), &items, &options, &mut o.cx, o.at[0], o.at[1]);
    }
}
static OPENED: VTable = VTable([
    keep as *const (), std::mem::size_of::<Opening>() as *const (), 8 as *const (),
    opened as *const (), opened as *const (), opened as *const (),
]);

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
    let mut o = Opening { workspace, cx, at: [f32::from_bits(at as u32), f32::from_bits((at >> 32) as u32)], key, lines, done: false };
    type Update = unsafe extern "C-unwind" fn(u64, *const u64, *const u8, usize, *mut Opening, *const VTable);
    let update: Update = std::mem::transmute(own.update as usize);
    const TYPE: &str = "Workspace";
    let entity = [cx[1], cx[2], cx[3], cx[4]];
    update(cx[0], entity.as_ptr(), TYPE.as_ptr(), TYPE.len(), &mut o, &OPENED);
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
    let _ = FNS.set(Fns { own, entry_new: at(ENTRY_NEW.0), push: at(PUSH.0), alloc: at(ALLOC.0), drop_item, mark_read });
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
        assert_eq!(user(&without).channel_id, None);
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
            if *s != "|" && *s != "-" {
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
        let f = Fns { entry_new: test_entry as *const () as u64, push: test_push as *const () as u64, alloc: test_alloc as *const () as u64, drop_item: None, mark_read: vec![], own: None };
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
        let f = Fns { entry_new: test_entry as *const () as u64, push: test_push as *const () as u64, alloc: test_alloc as *const () as u64, drop_item: None, mark_read: vec![],
            own: Some(Own { string: string as *const () as u64, leave_group: 0, open: 0, position: 0, update: 0 }) };
        let clicks = std::rc::Rc::new(std::cell::Cell::new((0, 0)));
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

            let sub = submenu(&f, "vinny-pin-dm", "Pin DMs", vec![l, Line::Separator]).unwrap();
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

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let builders = BUILDERS.iter().map(|b| b.range);
        let all = [ENTRY_NEW, PUSH, ALLOC, QUICK_ROW, DROP_ITEM].into_iter()
            .chain([STRING, LEAVE_GROUP, OPEN, POSITION, UPDATE]).chain(OWN_WITNESSES)
            .chain(RC_WITNESSES).chain(LAYOUT_WITNESSES).chain(MARK_READ_HANDLERS).chain(MESSAGE_WITNESSES).chain(builders.clone());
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
        assert_eq!((at(0x10cc8212, 9), at(0x10cc0d6e + 6, 1), at(0x10cc0d6e + 7, 1)), (&b"copy-text"[..], &[((0x3bdb440 - 0x3bdb2fc) / 4) as u8][..], &[((0x3bdb3c8 - 0x3bdb2fc) / 4) as u8][..]));
        assert_eq!(at(0x3bdb588, 4), (0x5280_0000u32 | (TRANSLATE as u32) << 5).to_le_bytes());
        // ldp x24, x8, [x0, #ids]: the quick row reads the channel and the message.
        assert!(words(QUICK_ROW).contains(&(0xa940_0000 | (MESSAGE_PROPS_IDS as u32 / 8) << 15 | 8 << 10 | 24)), "the ids in the message props");
    }
}
