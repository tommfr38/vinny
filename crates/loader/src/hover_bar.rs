//! The message hover toolbar (Vencord's message popover): plugins' buttons in
//! it, and none of Discord's own on a message MessageLogger draws as deleted.
//!
//! Research and hook recipe: `vault/Research/Hover Toolbar.md`.
//!
//! Stable 2.0.101652 (`vault/Research/Port Rows.md`, section 3; first measured on
//! 687742, where [L] was seen live; everything below was read again in the new code):
//! - Discord builds the bar in `+0x6ac6928 (&props, theme, scale byte)`,
//!   reached only from the desktop row renderer `+0x51a9ee4` (through
//!   `+0x6ac7070`) while the row is hovered, inside the row draw [L].
//!   `props+0x38` is the message id [L]. It returns the "hover-bar" wrapper box,
//!   which the caller always makes a child of the row, so a replacement must
//!   return a box.
//! - Inside, the pill gets: the extras (props Vec at +0x18/+0x20/+0x28), the
//!   quick reactions and their divider (+0x31), then one adder per button,
//!   each skipped when its byte is 0: react +0x44, edit +0x45, reply +0x46,
//!   forward +0x49, thread +0x32, view thread +0x33, official +0x61, publish
//!   +0x69 (2 = none), delete +0x34, "..." +0x35. +0x4c set: a different bar
//!   (+0x6ac6684) is built instead.
//! - Every button is Discord's `+0x6b04a9c (env, id, id_len, icon, &spec, kind,
//!   danger, enabled)`: the look, hover, tooltip and keyboard come with it. It
//!   carries two of Discord's `MessagesMsg`: variant 50 `{id, kind}`, sent once
//!   per click or Enter/Space [L]; and a factory that sends variant 57
//!   `{id, bounds, kind}` on every layout while the bar shows [L]. No other
//!   message carries a button's kind (the bar's hover message, variant 58,
//!   carries the id and a bool).
//! - Discord tests for that type in one place, `+0x6d2dd30`, called only by
//!   `+0x6aa4cdc` (which aborts on any other type), and that only by three
//!   handlers: the chat crate's, the quests crate's copy of it, and the flagged
//!   message view's. So no message reaches Discord's code around those three.
//!
//! What Vinny does:
//! - Replaces the bar builder. Not deleted and no plugin buttons: Discord's
//!   bar, untouched. Drawn deleted: Discord gets a bitwise copy of the props
//!   (0x70 bytes; it only borrows them) with the bytes above set to "none",
//!   so it builds none of its buttons, the divider or the quick reactions.
//!   Nothing of Discord's is made, so nothing needs freeing, and the copy is
//!   never dropped (Discord's own props are dropped by its caller as usual).
//!   Drawn deleted with no plugin buttons: no bar at all (an empty,
//!   absolutely placed box, which takes no room).
//! - Replaces the react adder (single caller) to put the plugins' buttons
//!   first in its place: after the quick reactions and divider, before Add
//!   Reaction, where Vencord puts them.
//! - Each plugin button is built by Discord's own button function with a
//!   kind byte Vinny keeps for itself (0xC0 and up; Discord's own are under
//!   0x10 and 0xff means none). Its two messages are caught in replacements of
//!   all three handlers (tested with Discord's own downcast, then variant and
//!   kind), so Discord's code never sees that kind: in the builder it is only
//!   compared with 8 and with the env's open-button byte, and copied into
//!   the two messages [V]. Variant 50 is the click; variant 57 is dropped.
//!
//! Nothing is hooked unless every function still has the code measured here.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vinny::core::{HoverButton, HoverIcon, MenuKind, MenuSubject};

use crate::ui;

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);

struct Build {
    /// (&props, theme, scale byte) -> the bar's wrapper box. Replaced.
    bar: Range,
    /// (pill, &flag, &env) -> pill: the Add Reaction adder. Replaced.
    react: Range,
    /// (env, id, id_len, icon, &spec, kind, danger, enabled) -> a button box.
    /// Called. It is also where variant 50 is laid out.
    button: Range,
    /// Variant 57's factory: its layout.
    factory: Range,
    /// Variant 50 into an `Rc`: its layout.
    attach: Range,
    /// (window, app, &handler, &Rc<dyn Any> message): the chat's deliver, and
    /// the quests crate's own copy of it. Both replaced.
    deliver: Range,
    deliver_quests: Range,
    /// (closure, &Rc<dyn Any> message, window, app): the flagged message
    /// view's deliver. Replaced.
    deliver_flagged: Range,
    /// (box, child box) -> box.
    child: Range,
    /// () -> an empty box.
    new: Range,
    /// (&mut box) -> &mut its style.
    style: Range,
    /// (&Rc<dyn Any>) -> its data if it is a `MessagesMsg`, else null:
    /// Discord's own downcast, by TypeId. (A vtable address is no test: the
    /// type has more than one vtable [L].)
    downcast: Range,
    /// Not called, but relied on: the caller that lays the props out (0x70
    /// bytes, the id at +0x38) and what it does with the box it gets back; the
    /// parts that leave themselves out when their byte says none (extras, quick
    /// reactions, every other button); the button's factory (variant 57) and the
    /// bar's hover message (variant 58, no kind); and the only ways to the
    /// downcast.
    relied: &'static [Range],
}

/// Stable 2.0.101652.
static BUILD: Build = Build {
    bar: (0x6ac6928, 0x6ac6cf4, 0x881bcd1109a3d76f),
    react: (0x6af60f8, 0x6af61fc, 0x42d30ff7c9c47635),
    button: (0x6b04a9c, 0x6b05080, 0x58f1a8135bbf5c5b),
    factory: (0x6b00fb8, 0x6b01090, 0xb84e618ec5ac326a),
    attach: (0x6b2b764, 0x6b2b8bc, 0xcf079144d940a2cb),
    deliver: (0x562a830, 0x562a8cc, 0x3fee9fcbf8e96cb1),
    deliver_quests: (0x92db78, 0x92dc14, 0xe19f80c47cc7f0c0),
    deliver_flagged: (0x6b05fb8, 0x6b06024, 0xd77a1935d4176f6a),
    child: (0x85c44e8, 0x85c457c, 0xe4c14e58c23bb088),
    new: (0x8ea9cec, 0x8ea9e0c, 0x744c015659291be0),
    style: (0x8688f00, 0x8688f9c, 0x78848ca6cfa7f0dd),
    downcast: (0x6d2dd30, 0x6d2ddac, 0xd97eea9de6331c69),
    relied: &[
        (0x51a9ee4, 0x51ab42c, 0xfa605306f35a9feb), // the row renderer: the props
        (0x6ac7070, 0x6ac70ac, 0xf8253e41f0e979b3), // from it to the bar builder
        (0x6b99150, 0x6b991c0, 0x75252cc6c93b83fe), // the same, inside a scale scope
        (0x6b19638, 0x6b196a0, 0x5baf4ec324f0b786), // what it sets on the box it gets back
        (0x6a9a744, 0x6a9ab98, 0x8ed97edceb0208cf), // extras
        (0x6a9909c, 0x6a99bc0, 0x591fdc4e44bfa820), // quick reactions
        (0x73b84bc, 0x73b8578, 0x551c7d02077c9564), // the divider: no box, no child
        (0x6af61fc, 0x6af6304, 0xe9d5e7145715fa56), // edit
        (0x6af6304, 0x6af641c, 0x47b33c850054193a), // reply
        (0x6af641c, 0x6af6524, 0xc4de5840709daacf), // forward
        (0x6af6524, 0x6af662c, 0x0d45b66c9d945252), // thread
        (0x6af662c, 0x6af6734, 0x0bc6afae36bc325b), // view thread
        (0x6af6734, 0x6af68b0, 0x0c69b90ce225445f), // official
        (0x6af98e8, 0x6af9a68, 0x8fdcfc5d3fe70031), // publish (2 = none)
        (0x6af68b0, 0x6af69b8, 0x717b6229faca7199), // delete
        (0x6af69b8, 0x6af6ad0, 0x53dd4f36cc00e5df), // "..."
        (0x6a97bb0, 0x6a97cc4, 0x3a51d11c48c55d4d), // a button's factory
        (0x6a9c6c4, 0x6a9c7d0, 0x2533c9eaaa7ea569), // the bar's hover message
        (0x6b015f0, 0x6b016bc, 0xf145bf678edc3340), // its variant 58: id and a bool
        (0x6aa4cdc, 0x6aa4d14, 0xaee6f3e871547024), // the downcast's only caller
        (0x5632840, 0x563285c, 0xdcf3d6e890e0f510), // the chat's handler: calls its deliver
        (0x562c130, 0x562c1cc, 0xae5183112849f32d), // the chat's deliver, its other half
        (0x966e80, 0x966e9c, 0xe737b4ff1dae2692), // the quests crate's handler: calls its deliver
        (0x9329c4, 0x932a60, 0x0df75289d3725c40), // the quests crate's deliver, its other half
    ],
};

/// The props, as `+0x6ac6928` reads them.
mod props {
    /// Their size: the caller's last field is the byte at +0x6a.
    pub const SIZE: usize = 0x70;
    /// The message's id (u64).
    pub const MESSAGE_ID: usize = 0x38;
    /// The extras' length (a Vec of one-byte kinds at +0x18 cap, +0x20 ptr).
    pub const EXTRAS_LEN: usize = 0x28;
    /// Bytes that leave their part out at 0: quick reactions and divider,
    /// thread, view thread, delete, "...", react, edit, reply, forward, the
    /// other bar, official.
    pub const OFF_AT_ZERO: [usize; 11] = [0x31, 0x32, 0x33, 0x34, 0x35, 0x44, 0x45, 0x46, 0x49, 0x4c, 0x61];
    /// Publish: 2 leaves it out (0 and 1 are "Publish" and "Published").
    pub const PUBLISH: usize = 0x69;
    pub const PUBLISH_NONE: u8 = 2;
}

/// A `MessagesMsg` as delivered (its `Rc` data): word 0 is 159 for the bar's
/// messages, word 1 the variant, word 2 the message id; the kind byte is at
/// +0x18 in variant 50 and +0x28 in variant 57 (after the 16-byte bounds).
mod message {
    pub const BAR: u64 = 159;
    pub const CLICK: u64 = 0x8000_0000_0000_0032;
    pub const BOUNDS: u64 = 0x8000_0000_0000_0039;
    pub const KIND_IN_CLICK: usize = 0x18;
    pub const KIND_IN_BOUNDS: usize = 0x28;
}

/// Vinny's kinds: `FIRST + slot`, one slot per plugin button tag.
const FIRST: u8 = 0xc0;
const SLOTS: usize = 0x3f;

/// Where `+0` of Discord's executable is loaded.
static BASE: AtomicU64 = AtomicU64::new(0);
static BAR: AtomicU64 = AtomicU64::new(0);
static REACT: AtomicU64 = AtomicU64::new(0);
static DELIVER: AtomicU64 = AtomicU64::new(0);
static DELIVER_QUESTS: AtomicU64 = AtomicU64::new(0);
static DELIVER_FLAGGED: AtomicU64 = AtomicU64::new(0);
pub static HOOKED: AtomicBool = AtomicBool::new(false);

unsafe fn f<F: Copy>(at: Range) -> F {
    let at = (BASE.load(Ordering::Relaxed) + at.0) as usize;
    unsafe { std::mem::transmute_copy(&at) }
}

/// The plugin button tags given a kind so far, with each one's element id
/// (made once and kept: Discord may keep the pointer).
static SLOT: Mutex<Vec<(u32, &'static str)>> = Mutex::new(Vec::new());

/// The kind and element id for a plugin button tag; `None` once all slots are given.
fn slot(tag: u32) -> Option<(u8, &'static str)> {
    let mut slots = SLOT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = slots.iter().position(|&(t, _)| t == tag) { return Some((FIRST + i as u8, slots[i].1)); }
    if slots.len() >= SLOTS { return None; }
    let id: &'static str = Box::leak(format!("vinny-hover-{tag:08x}").into_boxed_str());
    slots.push((tag, id));
    Some((FIRST + (slots.len() - 1) as u8, id))
}

/// The plugin button tag a kind stands for.
fn tag_of(kind: u8) -> Option<u32> {
    let i = kind.checked_sub(FIRST)? as usize;
    SLOT.lock().unwrap_or_else(|e| e.into_inner()).get(i).map(|&(t, _)| t)
}

fn icon(icon: HoverIcon) -> u16 {
    match icon {
        // Discord's clock (Clock in the menus, which number icons as the bar does).
        HoverIcon::History => 0x88,
    }
}

/// One plugin button, ready to build.
struct Planned { kind: u8, id: &'static str, label: &'static str, icon: u16 }

/// The plugin buttons for the bar being built now, for the react adder.
struct Plan { message: u64, buttons: Vec<Planned> }

thread_local! {
    static PLAN: Cell<Option<Plan>> = const { Cell::new(None) };
}

fn subject(message: u64) -> MenuSubject {
    MenuSubject { kind: MenuKind::Message, message_id: Some(message), me: crate::gateway::screen_account(), ..Default::default() }
}

fn plan(message: u64, buttons: &[HoverButton]) -> Plan {
    let buttons = buttons.iter().filter_map(|b| {
        let Some((kind, id)) = slot(b.tag) else {
            static FULL: std::sync::Once = std::sync::Once::new();
            FULL.call_once(|| crate::log("hover toolbar: too many plugin buttons; the rest aren't shown"));
            return None;
        };
        Some(Planned { kind, id, label: b.label, icon: icon(b.icon) })
    }).collect();
    Plan { message, buttons }
}

/// A bitwise copy of the props with every part of Discord's bar set to
/// "none", for Discord to borrow. Never dropped: it owns nothing (the Vecs'
/// pointers in it are Discord's, freed when Discord drops its own props).
unsafe fn stripped(props: *const u8) -> [u64; props::SIZE / 8] {
    let mut copy = [0u64; props::SIZE / 8];
    unsafe {
        std::ptr::copy_nonoverlapping(props, copy.as_mut_ptr() as *mut u8, props::SIZE);
        let bytes = copy.as_mut_ptr() as *mut u8;
        for at in props::OFF_AT_ZERO { bytes.add(at).write(0); }
        bytes.add(props::PUBLISH).write(props::PUBLISH_NONE);
        (bytes.add(props::EXTRAS_LEN) as *mut u64).write_unaligned(0);
    }
    copy
}

/// No bar: an empty box placed absolutely, so it takes no room in the row.
unsafe fn nothing() -> u64 {
    unsafe {
        let new: unsafe extern "C-unwind" fn() -> u64 = f(BUILD.new);
        let style: unsafe extern "C-unwind" fn(*mut u64) -> *mut u8 = f(BUILD.style);
        let mut node = new();
        ui::Style::at(style(&mut node)).absolute();
        node
    }
}

/// Discord's bar builder, replaced.
unsafe extern "C-unwind" fn bar(props: *mut u8, theme: u64, scale: u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(*mut u8, u64, u64) -> u64 = unsafe { std::mem::transmute(BAR.load(Ordering::Relaxed) as usize) };
    let message = unsafe { (props.add(props::MESSAGE_ID) as *const u64).read_unaligned() };
    // Vinny's part runs inside Discord's draw: a panic in it must not unwind
    // into Discord's frames. If it fails, Discord's bar as it was.
    let decided = std::panic::catch_unwind(|| {
        let hide = crate::message_row::drawn_deleted(message);
        let buttons = crate::native::hover_buttons(subject(message));
        (hide, if !hide && buttons.is_empty() { None } else { Some(plan(message, &buttons)) })
    });
    let (hide, plan) = match decided {
        Ok((_, None)) => return unsafe { original(props, theme, scale) },
        Ok((hide, Some(plan))) => (hide, plan),
        Err(_) => {
            static PANICKED: std::sync::Once = std::sync::Once::new();
            PANICKED.call_once(|| crate::log("hover toolbar: Vinny's part failed; Discord's bar is drawn as it was"));
            return unsafe { original(props, theme, scale) };
        }
    };
    if hide && plan.buttons.is_empty() { return unsafe { nothing() }; }
    // Once per shape per process: two bars can be up at once (one hovered, one
    // keyboard-focused), and a log on every change would then grow each frame.
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let shape = 1u64 << ((hide as u32) * 32 + plan.buttons.len().min(31) as u32);
    if SEEN.fetch_or(shape, Ordering::Relaxed) & shape == 0 {
        crate::log(&format!("hover toolbar: {} plugin button(s), Discord's {}", plan.buttons.len(), if hide { "taken out" } else { "kept" }));
    }
    PLAN.set(Some(plan));
    let built = if hide {
        let mut copy = unsafe { stripped(props) };
        unsafe { original(copy.as_mut_ptr() as *mut u8, theme, scale) }
    } else {
        unsafe { original(props, theme, scale) }
    };
    // Unused if Discord built its other bar (+0x4c), which has no Add Reaction.
    PLAN.set(None);
    built
}

/// Discord's Add Reaction adder, replaced: the plugins' buttons go first.
/// `ctx` points at the env: (&props, theme, &message id, &open button's kind) [L].
unsafe extern "C-unwind" fn react(mut pill: u64, flag: *const u8, ctx: *const *const u64) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, *const u8, *const *const u64) -> u64 = unsafe { std::mem::transmute(REACT.load(Ordering::Relaxed) as usize) };
    if let Some(plan) = PLAN.take() {
        let message = unsafe { (*(*ctx).add(2) as *const u64).read() };
        if message == plan.message {
            for b in &plan.buttons { pill = unsafe { add(pill, ctx, b) }; }
        }
    }
    unsafe { original(pill, flag, ctx) }
}

/// What Discord's adders hand the button function: the label it takes over, then
/// the same id, icon, danger, kind and enabled it also gets as arguments.
#[repr(C)]
struct Spec { label: [u64; 3], id: *const u8, id_len: usize, icon: u16, danger: u8, kind: u8, enabled: u8 }
const _: () = assert!(size_of::<Spec>() == 0x30 && std::mem::offset_of!(Spec, icon) == 0x28 && std::mem::offset_of!(Spec, enabled) == 0x2c);

/// One plugin button, built by Discord's own button function, into the pill.
unsafe fn add(pill: u64, ctx: *const *const u64, b: &Planned) -> u64 {
    unsafe {
        let button: unsafe extern "C-unwind" fn(*const u64, *const u8, usize, u32, *const Spec, u32, u32, u32) -> u64 = f(BUILD.button);
        let child: unsafe extern "C-unwind" fn(u64, u64) -> u64 = f(BUILD.child);
        // A static SharedString: moved in, and nothing to free when Discord drops it.
        let label: [u64; 3] = std::mem::transmute(crate::settings_page::static_string(b.label));
        let spec = Spec { label, id: b.id.as_ptr(), id_len: b.id.len(), icon: b.icon, danger: 0, kind: b.kind, enabled: 1 };
        let made = button(*ctx, spec.id, spec.id_len, b.icon as u32, &spec, b.kind as u32, 0, 1);
        child(pill, made)
    }
}

/// What a delivered message is to Vinny.
enum Ours {
    /// Not a plugin button's: Discord's, passed on.
    No,
    /// A plugin button's bounds report: dropped.
    Bounds,
    /// A plugin button's click: (message id, tag).
    Click(u64, u32),
}

/// Whether a delivered `&Rc<dyn Any>` is one of a plugin button's messages.
unsafe fn ours(message: *const u64) -> Ours {
    if message.is_null() { return Ours::No; }
    let downcast: unsafe extern "C-unwind" fn(*const u64) -> *const u64 = unsafe { f(BUILD.downcast) };
    let data = unsafe { downcast(message) };
    if data.is_null() { return Ours::No; }
    let (kind_at, click) = unsafe {
        if data.read() != message::BAR { return Ours::No; }
        match data.add(1).read() {
            message::CLICK => (message::KIND_IN_CLICK, true),
            message::BOUNDS => (message::KIND_IN_BOUNDS, false),
            _ => return Ours::No,
        }
    };
    let kind = unsafe { (data as *const u8).add(kind_at).read() };
    // Discord's kinds are under 0x10 and 0xff is none: anything from FIRST up
    // is Vinny's, and Discord must never see it.
    if kind < FIRST || kind == 0xff { return Ours::No; }
    if !click { return Ours::Bounds; }
    match tag_of(kind) {
        Some(tag) => Ours::Click(unsafe { data.add(2).read() }, tag),
        None => Ours::Bounds,
    }
}

/// Whether a message stops here: it is a plugin button's, and Discord's handler
/// must never see it. A click is passed to its plugin.
///
/// A panic in Vinny's part stops the message too: it may carry a kind Discord
/// must never see, and losing one click is harmless.
unsafe fn caught(message: *const u64) -> bool {
    let caught = std::panic::catch_unwind(|| match unsafe { ours(message) } {
        Ours::Click(id, tag) => {
            crate::log("hover toolbar: a plugin button was clicked");
            crate::native::hover_click(tag, subject(id));
            true
        }
        Ours::Bounds => true,
        Ours::No => false,
    });
    caught.unwrap_or_else(|_| {
        crate::log("hover toolbar: Vinny's part failed on a message; it was dropped");
        true
    })
}

type Deliver = unsafe extern "C-unwind" fn(u64, u64, u64, *const u64);

/// The chat's deliver, replaced: a plugin button's messages stop here, before
/// Discord's handler; everything else goes on.
unsafe extern "C-unwind" fn deliver(window: u64, app: u64, handler: u64, message: *const u64) {
    if unsafe { caught(message) } { return; }
    let original: Deliver = unsafe { std::mem::transmute(DELIVER.load(Ordering::Relaxed) as usize) };
    unsafe { original(window, app, handler, message) }
}

/// The quests crate's copy of the same.
unsafe extern "C-unwind" fn deliver_quests(window: u64, app: u64, handler: u64, message: *const u64) {
    if unsafe { caught(message) } { return; }
    let original: Deliver = unsafe { std::mem::transmute(DELIVER_QUESTS.load(Ordering::Relaxed) as usize) };
    unsafe { original(window, app, handler, message) }
}

/// The flagged message view's: the message comes second.
unsafe extern "C-unwind" fn deliver_flagged(closure: u64, message: *const u64, window: u64, app: u64) {
    if unsafe { caught(message) } { return; }
    let original: unsafe extern "C-unwind" fn(u64, *const u64, u64, u64) = unsafe { std::mem::transmute(DELIVER_FLAGGED.load(Ordering::Relaxed) as usize) };
    unsafe { original(closure, message, window, app) }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let b = &BUILD;
    for range in [b.bar, b.react, b.button, b.factory, b.attach, b.deliver, b.deliver_quests, b.deliver_flagged, b.child, b.new, b.style, b.downcast]
        .into_iter().chain(b.relied.iter().copied()) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    for range in [b.bar, b.react, b.deliver, b.deliver_quests, b.deliver_flagged] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    // All three delivers before the bar: no plugin button may exist while one is
    // missing. Until then they pass everything on.
    for (range, replacement, original) in [
        (b.deliver, deliver as *const () as usize, &DELIVER),
        (b.deliver_quests, deliver_quests as *const () as usize, &DELIVER_QUESTS),
        (b.deliver_flagged, deliver_flagged as *const () as usize, &DELIVER_FLAGGED),
        (b.react, react as *const () as usize, &REACT),
        (b.bar, bar as *const () as usize, &BAR),
    ] {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tag_keeps_one_kind_and_id() {
        let (k1, id1) = slot(0xa11c_0004).unwrap();
        let (k2, _) = slot(0xa11c_0005).unwrap();
        assert!(k1 >= FIRST && k2 >= FIRST && k1 != k2 && k1 != 0xff && k2 != 0xff);
        assert_eq!(slot(0xa11c_0004), Some((k1, id1)), "asked again: the same kind and id");
        assert_eq!(tag_of(k1), Some(0xa11c_0004));
        assert_eq!(tag_of(8), None, "Discord's kinds are never Vinny's");
    }

    #[test]
    fn the_copy_leaves_out_every_part_and_the_props_stay() {
        let mut props = [0u64; props::SIZE / 8];
        let bytes = props.as_mut_ptr() as *mut u8;
        unsafe {
            for at in 0..props::SIZE { bytes.add(at).write(1); }
            bytes.add(props::PUBLISH).write(0);
            (bytes.add(props::EXTRAS_LEN) as *mut u64).write_unaligned(5);
            (bytes.add(props::MESSAGE_ID) as *mut u64).write_unaligned(0x15f7_4688_fd82_008e);
        }
        let before = props;
        let copy = unsafe { stripped(bytes) };
        assert_eq!(props, before, "Discord's own props are untouched");
        let c = copy.as_ptr() as *const u8;
        unsafe {
            for at in props::OFF_AT_ZERO { assert_eq!(c.add(at).read(), 0, "+{at:#x}"); }
            assert_eq!(c.add(props::PUBLISH).read(), props::PUBLISH_NONE);
            assert_eq!((c.add(props::EXTRAS_LEN) as *const u64).read_unaligned(), 0);
            assert_eq!((c.add(props::MESSAGE_ID) as *const u64).read_unaligned(), 0x15f7_4688_fd82_008e);
            assert_eq!(c.add(0x6a).read(), 1, "the rest is copied as it was");
        }
    }
}
