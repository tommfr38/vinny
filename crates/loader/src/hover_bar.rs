//! The message hover toolbar (Vencord's message popover): plugins' buttons in
//! it, and none of Discord's own on a message MessageLogger draws as deleted.
//!
//! Research and hook recipe: `vault/Research/Hover Toolbar.md`.
//!
//! Stable 2.0.101989 (`vault/Research/Port 989 Rows.md`, section 4; first measured
//! on 687742, where [L] was seen live; everything below was read again in the new code):
//! - Discord builds the bar in `+0x661f244 (&props, theme, scale byte)`,
//!   reached only from the row renderer `+0x674fd74` (through the scale scope
//!   `+0x6622288`) while the row is hovered, inside the row draw [L].
//!   `props+0x58` is the message id. It returns the "hover-bar" wrapper box,
//!   which the caller always makes a child of the row, so a replacement must
//!   return a box.
//! - Inside, the pill gets: the extras (props Vec at +0x18/+0x20/+0x28), the
//!   quick reactions and their divider (+0x31), then one adder per button,
//!   each skipped when its byte is 0: react +0x64, edit +0x65, reply +0x66,
//!   forward +0x69, thread +0x32, view thread +0x33, official +0x81, publish
//!   +0x89 (2 = none), delete +0x34, "..." +0x35. +0x6c set: a different bar
//!   (+0x661efe0) is built instead.
//! - Every button is Discord's `+0x66b969c (env, id, id_len, icon, &spec, kind,
//!   danger, enabled)`: the look, hover, tooltip and keyboard come with it. It
//!   carries two of Discord's `MessagesMsg`: variant 62 `{id, kind}`, sent once
//!   per click or Enter/Space [L]; and a factory that sends variant 71
//!   `{id, bounds, kind}` on every layout while the bar shows [L]. No other
//!   message carries a button's kind (the bar's hover message, variant 72,
//!   carries the id and a bool).
//! - Discord tests for that type in one place, `+0x685904c`, called only by
//!   `+0x65e0f10` (which aborts on any other type), and that only by three
//!   handlers: the chat crate's, the quests crate's copy of it, and the flagged
//!   message view's. So no message reaches Discord's code around those three.
//!
//! What Vinny does:
//! - Replaces the bar builder. Not deleted and no plugin buttons: Discord's
//!   bar, untouched. Drawn deleted: Discord gets a bitwise copy of the props
//!   (0x90 bytes; it only borrows them) with the bytes above set to "none",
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
//!   the two messages [V]. Variant 62 is the click; variant 71 is dropped.
//!
//! With a plugin that wants the message's text (Translate), the buttons are asked
//! with it; it is read off this thread and kept per message (`message_text.rs`).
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
    /// Called. It is also where variant 62 is laid out.
    button: Range,
    /// Variant 71's factory: its layout.
    factory: Range,
    /// Variant 62 into an `Rc`: its layout.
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
    /// Not called, but relied on: the caller that lays the props out (0x90
    /// bytes, the id at +0x58) and what it does with the box it gets back; the
    /// parts that leave themselves out when their byte says none (extras, quick
    /// reactions, every other button); the button's factory (variant 71) and the
    /// bar's hover message (variant 72, no kind); and the only ways to the
    /// downcast.
    relied: &'static [Range],
}

/// Stable 2.0.101989.
static BUILD: Build = Build {
    bar: (0x661f244, 0x661f5b0, 0xa397a957b18f34a7),
    react: (0x6694d20, 0x6694e18, 0x09135d26d08d6151),
    button: (0x66b969c, 0x66b9c74, 0xde0d869dfdd565cc),
    factory: (0x66b19f4, 0x66b1acc, 0x37cdeba33505e28e),
    attach: (0x67280e0, 0x6728238, 0xaa090eb624d0045f),
    deliver: (0x3d23270, 0x3d2330c, 0xb82ceb829486027b),
    deliver_quests: (0x9e94dc, 0x9e9578, 0x83063db681c07768),
    deliver_flagged: (0x66bb570, 0x66bb5dc, 0x554806fe1fe08f79),
    child: (0x916c898, 0x916c918, 0x3e7600f0ccb98ca6),
    new: (0x9cec8a0, 0x9cec99c, 0xb0cca9e0a494e036),
    style: (0x928800c, 0x92880a8, 0x4de8205615f7fa30),
    downcast: (0x685904c, 0x68590c8, 0x8348ea0aa6c785e0),
    relied: &[
        (0x674fd74, 0x6753124, 0x8b7c3ddf4a822b7c), // the row renderer: the last of the props
        (0x679fde0, 0x679ff90, 0xd6374367dd8555cc), // the rest of them, copied
        (0x6622288, 0x66222f8, 0x4ef985c8cab6cb1f), // from it to the bar builder, inside a scale scope
        (0x66fc56c, 0x66fc5c0, 0x5695112838baf084), // what it sets on the box it gets back
        (0x65c44d8, 0x65c4918, 0x7f91a10d1b2b1c8e), // extras
        (0x65c0cec, 0x65c1718, 0x3742b4968f462e92), // quick reactions
        (0x7f052f4, 0x7f05384, 0xc0b6b44d1a6365c6), // the divider: no box, no child
        (0x6694e18, 0x6694f10, 0x323c5fda735be854), // edit
        (0x6694f10, 0x6695018, 0x75ebe7544a84cc03), // reply
        (0x6695018, 0x6695120, 0x7e16740db2f2b844), // forward
        (0x6695120, 0x6695218, 0xb53789ddc68b4fdf), // thread
        (0x6695218, 0x6695310, 0x6c7df24ca8a0574f), // view thread
        (0x6695310, 0x669546c, 0x9f7e7c299f70ae5f), // official
        (0x669e384, 0x669e4e4, 0xa98c2272781d9850), // publish (2 = none)
        (0x669546c, 0x6695564, 0xf18d3438b9537f54), // delete
        (0x6695564, 0x669566c, 0x5cd18dd42eac7c0a), // "..."
        (0x65be8f0, 0x65be9f0, 0x19865f07dd118834), // a button's factory
        (0x65c74e8, 0x65c75e0, 0x869738aeee15838c), // the bar's hover message
        (0x66b299c, 0x66b2a68, 0x03c89720759dc267), // its variant 72: id and a bool
        (0x65e0f10, 0x65e0f48, 0x3c63a1a97485ee42), // the downcast's only caller
        (0x3d253dc, 0x3d253f8, 0x709ecc04686d88e1), // the chat's handler: calls its deliver
        (0x3d23708, 0x3d237a4, 0x542e784285e5f463), // the chat's deliver, its other half
        (0xa1dde8, 0xa1de04, 0x63cf66cd97b9b4f7), // the quests crate's handler: calls its deliver
        (0x9ec2d0, 0x9ec36c, 0x9b69f2edd829b8ca), // the quests crate's deliver, its other half
    ],
};

/// The props, as `+0x661f244` reads them.
mod props {
    /// Their size: the caller's last field is the byte at +0x8b.
    pub const SIZE: usize = 0x90;
    /// The message's id (u64).
    pub const MESSAGE_ID: usize = 0x58;
    /// The extras' length (a Vec of one-byte kinds at +0x18 cap, +0x20 ptr).
    pub const EXTRAS_LEN: usize = 0x28;
    /// Bytes that leave their part out at 0: quick reactions and divider,
    /// thread, view thread, delete, "...", react, edit, reply, forward, the
    /// other bar, official.
    pub const OFF_AT_ZERO: [usize; 11] = [0x31, 0x32, 0x33, 0x34, 0x35, 0x64, 0x65, 0x66, 0x69, 0x6c, 0x81];
    /// Publish: 2 leaves it out (0 and 1 are "Publish" and "Published").
    pub const PUBLISH: usize = 0x89;
    pub const PUBLISH_NONE: u8 = 2;
}

/// A `MessagesMsg` as delivered (its `Rc` data): word 0 is 171 for the bar's
/// messages, word 1 the variant, word 2 the message id; the kind byte is at
/// +0x18 in variant 62 and +0x28 in variant 71 (after the 16-byte bounds).
mod message {
    pub const BAR: u64 = 171;
    pub const CLICK: u64 = 0x8000_0000_0000_003e;
    pub const BOUNDS: u64 = 0x8000_0000_0000_0047;
    /// The mouse on the bar or off it: a bool where a click has its kind.
    pub const HOVER: u64 = 0x8000_0000_0000_0048;
    pub const KIND_IN_CLICK: usize = 0x18;
    pub const KIND_IN_BOUNDS: usize = 0x28;
}

/// Vinny's kinds: `FIRST + slot`, one slot per plugin button tag. The last two
/// are [`FACE_KIND`] and a translation's "Dismiss" (`translation_row::DISMISS_KIND`).
const FIRST: u8 = 0xc0;
const SLOTS: usize = 0x3d;
/// The kind in a click on a picture in a reaction (`who_reacted.rs`), whose "message id" names the person.
pub const FACE_KIND: u8 = 0xfd;
const _: () = assert!(FIRST as usize + SLOTS == FACE_KIND as usize && FACE_KIND + 1 == crate::translation_row::DISMISS_KIND);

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
        // The "文A" of Discord's own Translate menu item.
        HoverIcon::Translate => crate::menus::TRANSLATE,
        HoverIcon::Raw => crate::menus::icons::BRACKETS,
    }
}

/// ViewRaw's kinds, as bits from [`FIRST`]: its clicks and places go to `raw_dialog.rs`, which knows right clicks too.
static RAW: AtomicU64 = AtomicU64::new(0);
const _: () = assert!(SLOTS <= 64);
fn is_raw(kind: u8) -> bool { kind >= FIRST && kind < FIRST + SLOTS as u8 && RAW.load(Ordering::Relaxed) >> (kind - FIRST) & 1 != 0 }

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
    // Without its data ViewRaw's button could only fail.
    let buttons = buttons.iter().filter(|b| b.icon != HoverIcon::Raw || crate::raw_data::ready()).filter_map(|b| {
        let Some((kind, id)) = slot(b.tag) else {
            static FULL: std::sync::Once = std::sync::Once::new();
            FULL.call_once(|| crate::log("hover toolbar: too many plugin buttons; the rest aren't shown"));
            return None;
        };
        if b.icon == HoverIcon::Raw { RAW.fetch_or(1 << (kind - FIRST), Ordering::Relaxed); }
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
        let mut s = subject(message);
        // Not read yet: none, so the buttons that don't need it are there at once.
        // The row is drawn again when the text is.
        s.text = crate::message_text::for_hover(&s);
        let buttons = crate::native::hover_buttons(s);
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
    // Unused if Discord built its other bar (+0x6c), which has no Add Reaction.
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
    /// A translation's "Dismiss", under this message.
    Dismiss(u64),
    /// A picture in a reaction, by what `who_reacted.rs` calls the person.
    Face(u64),
    /// ViewRaw's button under this message: its place, or a click on it.
    RawAt(u64, [f32; 4]),
    Raw(u64),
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
            message::HOVER => {
                crate::raw_dialog::hovered(data.add(2).read(), (data as *const u8).add(message::KIND_IN_CLICK).read() != 0);
                return Ours::No;
            }
            _ => return Ours::No,
        }
    };
    let kind = unsafe { (data as *const u8).add(kind_at).read() };
    // Discord's kinds are under 0x10 and 0xff is none: anything from FIRST up
    // is Vinny's, and Discord must never see it.
    if kind < FIRST || kind == 0xff { return Ours::No; }
    if is_raw(kind) { return unsafe { let id = data.add(2).read(); if click { Ours::Raw(id) } else { Ours::RawAt(id, (data.add(3) as *const [f32; 4]).read()) } }; }
    if !click { return Ours::Bounds; }
    if kind == crate::translation_row::DISMISS_KIND { return Ours::Dismiss(unsafe { data.add(2).read() }); }
    if kind == FACE_KIND { return Ours::Face(unsafe { data.add(2).read() }); }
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
unsafe fn caught(message: *const u64, window: u64, app: u64) -> bool {
    let caught = std::panic::catch_unwind(|| match unsafe { ours(message) } {
        Ours::Click(id, tag) => {
            crate::log("hover toolbar: a plugin button was clicked");
            crate::message_text::click(subject(id), move |s| crate::native::hover_click(tag, s));
            true
        }
        Ours::Face(token) => { crate::who_reacted::clicked(token, app); true }
        Ours::Dismiss(id) => { crate::translation_row::dismissed(id); true }
        Ours::Raw(id) => { crate::raw_dialog::pressed(id, false, window, app); true }
        Ours::RawAt(id, at) => { crate::raw_dialog::placed(id, at, window, app); true }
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
    if unsafe { caught(message, window, app) } { return; }
    let original: Deliver = unsafe { std::mem::transmute(DELIVER.load(Ordering::Relaxed) as usize) };
    unsafe { original(window, app, handler, message) }
}

/// The quests crate's copy of the same.
unsafe extern "C-unwind" fn deliver_quests(window: u64, app: u64, handler: u64, message: *const u64) {
    if unsafe { caught(message, window, app) } { return; }
    let original: Deliver = unsafe { std::mem::transmute(DELIVER_QUESTS.load(Ordering::Relaxed) as usize) };
    unsafe { original(window, app, handler, message) }
}

/// The flagged message view's: the message comes second.
unsafe extern "C-unwind" fn deliver_flagged(closure: u64, message: *const u64, window: u64, app: u64) {
    if unsafe { caught(message, window, app) } { return; }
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
            assert_eq!(c.add(0x8a).read(), 1, "the rest is copied as it was");
        }
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let b = &BUILD;
        let all = [b.bar, b.react, b.button, b.factory, b.attach, b.deliver, b.deliver_quests, b.deliver_flagged, b.child, b.new, b.style, b.downcast]
            .into_iter().chain(b.relied.iter().copied());
        for range in all { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [b.bar, b.react, b.deliver, b.deliver_quests, b.deliver_flagged] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
