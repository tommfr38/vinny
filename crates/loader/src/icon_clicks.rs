//! ViewIcons: a click on an avatar, a banner or a group's icon opens it in Discord's viewer.
//! Stable 2.0.102170; `vault/Research/Menu Plugins - Icons.md`.
//!
//! A box's click message goes to the handler of the surface the box is in, by many ways (mouse,
//! keyboard, accessibility), and that handler panics on a message of another type than its own.
//! So Vinny never makes a message of its own type. A profile's surface takes `()`: it gets that,
//! and a handler of Vinny's ([`handler`]). Elsewhere the message is of the surface's type, with a
//! first word Discord never uses ([`TOKEN`]) and then a number from [`number`]; all messages of
//! that type end in one handler ([`HANDLERS`]), which Vinny looks at first. The top of a group is
//! simplest: its messages are any `Rc<dyn Fn>`, so Vinny's handler is the message.
//!
//! Where: the banner of a profile's popup, side panel and large card; the avatar of the side panel
//! (a popup's still opens the profile, as with Vencord) and, through Discord's own "View Profile
//! Picture", of the large card; the small and large icon at the top of a DM and a group DM.
//! Not in the profile editor's preview, where Vencord's can be clicked.
//!
//! D15: addresses and ids are never logged.

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use vinny::plugins::view_icons::{shown, shown_size, Picture};

use crate::message_row::{self as row, Node};
use crate::overlay::word;
use crate::view_icons::{on, open_group, open_group_default, person, string};
use crate::who_reacted::styled;

type Range = (u64, u64, u64);

/// `(node) -> node`: the hand as the mouse pointer.
const CURSOR: Range = (0x9d9ffdc, 0x9da00ac, 0x0fc27ec1afa65ac2);
/// `(node) -> node`: a click on it sends `()`; `(node, &message) -> node`: one of the surface's
/// messages, for the start of a DM, the top of a DM, and the large card.
const PRESS: Range = (0x9c4f498, 0x9c4f594, 0x7bda87fb71fb74f9);
const DM_PRESS: Range = (0x6700da4, 0x6700ea8, 0xfad6dc611c5be3f4);
const TOP_PRESS: Range = (0x66fe828, 0x66fe968, 0x603e2d0c4c4f7a5d);
const CARD_PRESS: Range = (0x75255b4, 0x75256ec, 0xb538c13fe1231104);
/// The start of a group has none: its messages are one byte, 0 to 2. A box's data, made unique, has
/// the message's `Rc<dyn Any>` at [`MESSAGE_SLOT`]; this is the vtable.
const UNIQUE: Range = (0x9d01204, 0x9d012d0, 0x0a90b958e92e56d6);
const MESSAGE_SLOT: u64 = 0x90;
const GROUP_MESSAGE: u64 = 0x1a161f78;
const GROUP_TOKEN: u8 = 0xfd;
/// The first word of Vinny's messages. Discord's are 0 to 9; at the top of a DM they are up to
/// `1 << 63 | 0x1c`, and all below `1 << 63` is a text's size there, which is freed. What frees a
/// message does nothing for a word above those.
const TOKEN: u64 = 0xd649_4e4e_5949_434f;
/// `(handler, &message, window, app)`, what all messages of a type end in: the start of a DM, the
/// start of a group, the top of a DM.
const HANDLERS: [Range; 3] = [(0x17dc8d4, 0x17dcbd0, 0x65b0f4c63f2c53d8), (0x17dbcdc, 0x17dbe1c, 0x28cd81a22b56428c), (0x5173c0c, 0x5173f64, 0xc7df4707aadb0b34)];
/// In the group's handler: the group.
const HANDLER_GROUP: u64 = 0x20;
/// The large card's `(handler, &Rc<dyn Any> message, window, app)`, and its messages' vtable.
const CARD_HANDLER: Range = (0x7362e2c, 0x7362e98, 0xc744203d19767787);
const CARD_MESSAGE: u64 = 0x1a1e6b08;
/// `(&Rc<dyn ..>)`: frees it, after its last count is taken away.
const DROP_RC: Range = (0xab26afc, 0xab26ba8, 0xf0d6b29959b29fda);

/// `(view, profile, window, cx)`, the top of a profile's popup and side panel; `(id, node, handler
/// or 0, its vtable) -> element`, a surface; it takes the id and the node over.
const PROFILE_TOP: Range = (0xcb88fc, 0xcbc2ac, 0x7e4c6c845480cea2);
const SURFACE: Range = (0x74b6938, 0x74b696c, 0x864d2a0ee9687749);
/// In the view: the server's id after whether there is one, the user's, where it is shown (2: beside
/// a DM), and what is being edited (`u64::MAX`: nothing).
const VIEW_USER: u64 = 0x2630;
const VIEW_PLACE: u64 = 0x2c41;
const VIEW_EDITED: u64 = 0x1c58;
const BESIDE_DM: u8 = 2;
/// In the profile: the banner's addresses (`u64::MAX`: no banner), and in those the still ones.
const BANNER: u64 = 0x4d8;
const BANNER_ADDRESSES: [u64; 2] = [0x108, 0xa8];
/// The names of those two surfaces, and of the large card's banner.
const BANNER_HOST: (u64, &str) = (0x10a1ac3d, "profile-banner-host");
const AVATAR_HOST: (u64, &str) = (0x10a1adcb, "profile-avatar-host");
const CARD_BANNER: (u64, &str) = (0x13544e7e, "profile-card-banner");

/// `(props, ..)`, the top of the large card; `(node, name, length) -> node`.
const CARD: Range = (0x7499200, 0x749a090, 0xfbb66873b22b0a07);
const NAMED: Range = (0x742f088, 0x742f13c, 0x3a3a5d629edd4771);
const PROPS_BANNER: u64 = 0x150;
/// `(user, whether there is a server, server, window, app)`: "View Profile Picture".
const VIEW_PICTURE: Range = (0x922a790, 0x922a804, 0x68d38499e14f08a6);

/// `(node, args) -> node`: the picture beside a DM's name on top.
const TOP_ICON: Range = (0x6692194, 0x6692678, 0xb2f77f5c42cf7731);
/// In the args: where the picture's address is, which goes to the avatar as it is.
const TOP_ADDRESS: u64 = 0x18;
/// `(data, window, app) -> element` (x8), the top of a group, with the group's id; `(title, picture
/// or 0) -> title`, called in it; `(node, handler, its vtable) -> node`, a click there.
const GROUP_TOP: Range = (0x5202b0c, 0x5202fb0, 0x7729dcdd1251f0eb);
const GROUP_ID: u64 = 0x38;
const GROUP_PICTURE: Range = (0x511cca0, 0x511cd80, 0xe4230142bc9cb516);
const GROUP_PRESS: Range = (0x519cde4, 0x519cf14, 0x802dad09932d7a89);
/// `(data, prebuilt picture, ..) -> node` and `(data, ..) -> node`: the start of a DM and a group.
const DM_START: Range = (0x672a558, 0x672ab78, 0xeb693105d6e68244);
const DM_ADDRESS: u64 = 0x98;
const GROUP_START: Range = (0x655c198, 0x655cae4, 0x8896e0f2e33ad33e);
/// `(spec, env) -> node`: an avatar, and a pile of them; `(node, prebuilt) -> node`.
const AVATAR: Range = (0x98e6824, 0x98e6b24, 0xaf1145fa4a31c942);
const PILE: Range = (0x648a5c0, 0x648a7c8, 0x47eed6588f450bb4);
const PREBUILT: Range = (0x65b3e6c, 0x65b3f2c, 0xcc1fcc32a3eb7785);

/// Not called; what the layouts above come from.
const PROFILE_RELIED: [Range; 6] = [
    (0xa8a4e10, 0xa8a5640, 0x1104eec5da696709), // makes the banner's addresses
    (0xa8a1bec, 0xa8a1c58, 0xebd5aaf0bf719551), // reads them
    (0xbcf4d8, 0xbcf5a0, 0x1365a88ffd43be8f),   // the banner's node
    (0xbcf2c8, 0xbcf4d8, 0xef2046dceeb0b1ac),   // the avatar's, whose click is `()`
    (0x9bb94ec, 0x9bb9634, 0xa724ad6d05d8b67c), // checks for `()`, then calls the handler
    (0x9b3cf24, 0x9b3cfd4, 0x0c4798bbdfdbc30d), // puts that around the handler
];
const CHAT_RELIED: [Range; 9] = [
    (0x17e5208, 0x17e54e4, 0x87a263c1032b461c), // the start of a group, with its handler
    (0x17e6380, 0x17e7d98, 0xd28e511a680ae43a), // the start of a DM, with its handler
    (0x672aea8, 0x672bcd0, 0x3473029fa0dde5fa), // the start of a DM's data
    (0x6763f6c, 0x6764d44, 0x6652e34acd041c78), // the top of a DM
    (0x65e10d0, 0x65e114c, 0x0301bb2a16b8d473), // the only checks for the three types
    (0x65e1054, 0x65e10d0, 0xcb09b4972831394d),
    (0x65e0df0, 0x65e0e80, 0x9a04ceca35211552),
    (0x66407f8, 0x664083c, 0xbbbc007045eed2bf), // frees a message of the top
    (0x6692090, 0x66920c8, 0xb4932546d5f33636), // Discord's own click there
];
const GROUP_TOP_RELIED: [Range; 4] = [
    (0x510c2b0, 0x510c8c4, 0x8e527b8f87731cb3), // the title, whose own click is "Edit Group"
    (0x96eec28, 0x96eed7c, 0x37a3732bf6c21354), // the only checks for the type; both call the handler
    (0x9b39d90, 0x9b39ee8, 0x8f4a617b45785ede),
    (0x50e3118, 0x50e3134, 0x33da0d85c93611c8), // frees a message
];
const CARD_RELIED: [Range; 3] = [
    (0x744e118, 0x744e1a8, 0xe80f9fd99d105617), // the only check for the type
    (0x747b9b4, 0x747ba04, 0xbcdbda911a5c90e5), // frees a message
    (0x74292d8, 0x7429514, 0x7971376fb42c58a8), // Discord's own click there
];

/// What a click opens.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// The picture that is shown, by its address.
    Shown(String),
    Person { user: u64, server: Option<u64> },
    Group(u64),
}

/// Discord's own pictures, which are in the app: an avatar, or a group's icon.
#[derive(Debug, PartialEq)]
enum BuiltIn { Avatar(u64), Group(u64) }

fn built_in(address: &str) -> Option<BuiltIn> {
    let number = |after: &str| address.split_once(after)?.1.trim_end_matches(".png").parse().ok();
    number("rn_default_avatar_").filter(|n| *n < 6).map(BuiltIn::Avatar).or_else(|| number("group_dms/icon").filter(|n| *n < 8).map(BuiltIn::Group))
}

impl Target {
    /// `None` for an address that isn't a picture Vinny can open.
    fn at(address: String) -> Option<Target> { (built_in(&address).is_some() || shown(&address, "", "").is_some()).then_some(Target::Shown(address)) }
}

unsafe fn open(target: Target, window: u64, app: u64) { unsafe {
    match target {
        Target::Group(id) => open_group(id, window, app),
        // Vinny's own part only: a panic of Discord's can't be caught here.
        Target::Person { user, server } => match catch_unwind(|| person(user, server)).ok().flatten() {
            Some(p) => crate::view_icons::open(&p.in_server.unwrap_or(p.avatar), window, app),
            None => crate::log("view icons: Discord's cache doesn't have this person"),
        },
        Target::Shown(address) => match built_in(&address) {
            Some(BuiltIn::Avatar(n)) => crate::view_icons::open(&Picture::DefaultAvatar(n), window, app),
            Some(BuiltIn::Group(n)) => open_group_default(n, window, app),
            None => {
                let set = |key| crate::native::text_setting("ViewIcons", key);
                let Some((url, original)) = shown(&address, &set("format"), &set("imgSize")) else { return };
                let (width, height) = shown_size(&address);
                if !crate::image_viewer::open(window, app, &url, &original, width, height) { crate::log("view icons: Discord's media viewer didn't open"); }
            }
        },
    }
}}

// ------------------------------------------------------------------ the click

#[repr(C)]
struct Table<const N: usize>([*const (); N]);
unsafe impl<const N: usize> Sync for Table<N> {}

/// Every target a message was made for. A message can't own one: Discord frees it, and doesn't know
/// of it. shortcut: never emptied, one small entry for each picture seen; clear it if that gets large.
static TARGETS: Mutex<Vec<Target>> = Mutex::new(Vec::new());
fn number(target: Target) -> u64 {
    let mut all = TARGETS.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().position(|t| *t == target).unwrap_or_else(|| { all.push(target); all.len() - 1 }) as u64
}
unsafe fn open_number(n: u64, window: u64, app: u64) {
    // A copy, and the lock let go: opening draws.
    let target = TARGETS.lock().unwrap_or_else(|e| e.into_inner()).get(n as usize).cloned();
    if let Some(t) = target { unsafe { open(t, window, app) } }
}

/// The handler's vtable: drop, size, align, call_once, call_mut, call.
static HANDLER: Table<6> = Table([std::ptr::null(), 8 as *const (), 8 as *const (), handle as *const (), handle as *const (), handle as *const ()]);
unsafe extern "C-unwind" fn handle(data: *const u64, _: u64, window: u64, app: u64) { unsafe { open_number(*data, window, app) } }

/// An `Rc<dyn Fn(&_, window, app)>` that opens `target`; `None` if there is no memory.
unsafe fn handler(target: Target) -> Option<[u64; 2]> { unsafe {
    let rc = crate::image_viewer::alloc(0x18, 8) as *mut [u64; 3];
    if rc.is_null() { return None; }
    rc.write([1, 1, number(target)]);
    Some([rc as u64, &raw const HANDLER as u64])
}}

/// What a click on a cover sends.
#[derive(Clone, Copy)]
enum Press { Dm, Top, Group }

unsafe fn message(set: Range, node: Node, target: Target) -> Node { unsafe {
    // As large as the largest of the three.
    let message = [TOKEN, number(target), 0, 0, 0, 0, 0, 0];
    Node(row::f::<unsafe extern "C-unwind" fn(u64, *const [u64; 8]) -> u64>(set)(node.0, &message))
}}

unsafe fn cover() -> Node { unsafe { styled(Node::new().with(CURSOR), |s| { s.cover(); }) } }

/// `node` with a box over it that opens `target`.
unsafe fn over(node: u64, press: Press, target: Target) -> u64 { unsafe {
    let cover = match press {
        Press::Dm => message(DM_PRESS, cover(), target),
        Press::Top => message(TOP_PRESS, cover(), target),
        Press::Group => {
            let mut cover = cover();
            let rc = crate::image_viewer::alloc(0x18, 8) as *mut [u64; 3];
            if rc.is_null() { return Node(node).child(cover).0; }
            rc.write([1, 1, GROUP_TOKEN as u64]);
            // A new box, so the slot is empty.
            let data = row::f::<unsafe extern "C-unwind" fn(*mut u64) -> u64>(UNIQUE)(&mut cover.0);
            ((data + MESSAGE_SLOT) as *mut [u64; 2]).write([rc as u64, BASE.load(Ordering::Relaxed) + GROUP_MESSAGE]);
            cover
        }
    };
    Node(node).child(cover).0
}}

/// The number in a message of Vinny's.
unsafe fn ours(message: *const [u64; 2]) -> Option<u64> { let [token, n] = unsafe { message.read() }; (token == TOKEN).then_some(n) }

type Handle = unsafe extern "C-unwind" fn(u64, u64, u64, u64);
unsafe fn handled(which: usize, data: u64, message: u64, window: u64, app: u64) { unsafe {
    match ours(message as *const _) { Some(n) => open_number(n, window, app), None => HANDLERS_BEFORE[which].get::<Handle>()(data, message, window, app) }
}}
unsafe extern "C-unwind" fn dm_handler(data: u64, message: u64, window: u64, app: u64) { unsafe { handled(0, data, message, window, app) } }
unsafe extern "C-unwind" fn top_handler(data: u64, message: u64, window: u64, app: u64) { unsafe { handled(2, data, message, window, app) } }
unsafe extern "C-unwind" fn group_handler(data: u64, message: u64, window: u64, app: u64) { unsafe {
    if *(message as *const u8) != GROUP_TOKEN { return HANDLERS_BEFORE[1].get::<Handle>()(data, message, window, app); }
    open(Target::Group(*((data + HANDLER_GROUP) as *const u64)), window, app)
}}
unsafe extern "C-unwind" fn card_handler(data: u64, message: *const [u64; 2], window: u64, app: u64) { unsafe {
    let [rc, vtable] = *message;
    let n = if vtable == BASE.load(Ordering::Relaxed) + CARD_MESSAGE { ours((rc + 0x10) as *const _) } else { None };
    match n { Some(n) => open_number(n, window, app), None => CARD_HANDLER_BEFORE.get::<Handle>()(data, message as u64, window, app) }
}}

// ------------------------------------------------------------------ the places

/// The original of a replaced function.
struct Before(AtomicU64);
impl Before {
    const fn new() -> Before { Before(AtomicU64::new(0)) }
    unsafe fn get<F: Copy>(&self) -> F { unsafe { std::mem::transmute_copy(&self.0.load(Ordering::Relaxed)) } }
}
static HANDLERS_BEFORE: [Before; 3] = [Before::new(), Before::new(), Before::new()];
static CARD_HANDLER_BEFORE: Before = Before::new();
static SURFACE_BEFORE: Before = Before::new();
static NAMED_BEFORE: Before = Before::new();
static VIEW_PICTURE_BEFORE: Before = Before::new();
static TOP_ICON_BEFORE: Before = Before::new();
static GROUP_PICTURE_BEFORE: Before = Before::new();
static DM_START_BEFORE: Before = Before::new();
static GROUP_START_BEFORE: Before = Before::new();
static AVATAR_BEFORE: Before = Before::new();
static PILE_BEFORE: Before = Before::new();
static PREBUILT_BEFORE: Before = Before::new();
/// Where `+0` of Discord's executable is loaded.
static BASE: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The view and profile of the top being drawn, the large card's props, the group. Each is noted right before what reads it, on Discord's UI thread.
    static TOP: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    static PROPS: Cell<u64> = const { Cell::new(0) };
    static GROUP: Cell<Option<u64>> = const { Cell::new(None) };
    /// What the next picture drawn opens.
    static NEXT: RefCell<Option<(Press, Target)>> = const { RefCell::new(None) };
}

/// Vinny's own part of a hook: `None` when off or if it fails.
fn wanted(f: impl FnOnce() -> Option<Target>) -> Option<Target> {
    if !on() { return None; }
    catch_unwind(AssertUnwindSafe(f)).ok()?
}

fn byte(at: u64) -> Option<u8> { vinny_hook::inline::safe_read(at, 1).map(|b| b[0]) }
/// A `SharedString`'s text at `at`; `None` if there is none.
fn text(at: u64) -> Option<String> { crate::menus::shared_string(at).filter(|s| !s.is_empty()) }
fn is_name(ptr: u64, len: u64, name: (u64, &str)) -> bool { ptr == BASE.load(Ordering::Relaxed) + name.0 && len == name.1.len() as u64 }

extern "C" fn top(_: u64, regs: *const [u64; 9]) { let r = unsafe { &*regs }; let _ = TOP.try_with(|t| t.set((r[0], r[1]))); }
extern "C" fn card(_: u64, regs: *const [u64; 9]) { let r = unsafe { &*regs }; let _ = PROPS.try_with(|p| p.set(r[0])); }
extern "C" fn group_top(_: u64, regs: *const [u64; 9]) { let r = unsafe { &*regs }; let _ = GROUP.try_with(|g| g.set(word(r[0] + GROUP_ID))); }

/// What the surface with this id is over, in the profile being drawn.
fn on_surface(id: &[u64; 5]) -> Option<Target> {
    // The id is a name: its tag, then a static text.
    if id[0] as u8 != 2 || id[1] as u8 != 0x18 { return None; }
    let (view, profile) = TOP.get();
    if is_name(id[2], id[3], AVATAR_HOST) {
        if byte(view + VIEW_PLACE)? != BESIDE_DM { return None; }
        return Some(Target::Person { user: word(view + VIEW_USER)?, server: if word(view)? == 1 { word(view + 8) } else { None } });
    }
    if !is_name(id[2], id[3], BANNER_HOST) || word(view + VIEW_EDITED)? != u64::MAX || word(profile + BANNER)? == u64::MAX { return None; }
    BANNER_ADDRESSES.iter().find_map(|a| string(profile + BANNER + a)).and_then(Target::at)
}

/// Written through x8, as Discord's own is.
#[repr(C)]
struct Element([u64; 4]);

unsafe extern "C-unwind" fn surface(id: *const [u64; 5], node: u64, handler_rc: u64, handler_vtable: u64) -> Element { unsafe {
    let original: unsafe extern "C-unwind" fn(*const [u64; 5], u64, u64, u64) -> Element = SURFACE_BEFORE.get();
    let Some(target) = wanted(|| on_surface(&*id)) else { return original(id, node, handler_rc, handler_vtable) };
    let Some([rc, vtable]) = handler(target) else { return original(id, node, handler_rc, handler_vtable) };
    // With a handler there is a click on the picture already, which is `()` too.
    if handler_rc == 0 { return original(id, Node(node).child(cover().with(PRESS)).0, rc, vtable); }
    let strong = handler_rc as *mut u64;
    *strong -= 1;
    if *strong == 0 { row::f::<unsafe extern "C-unwind" fn(*const [u64; 2])>(DROP_RC)(&[handler_rc, handler_vtable]); }
    original(id, node, rc, vtable)
}}

unsafe extern "C-unwind" fn named(node: u64, name: u64, len: u64) -> u64 { unsafe {
    let node = NAMED_BEFORE.get::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>()(node, name, len);
    let target = wanted(|| if is_name(name, len, CARD_BANNER) { text(PROPS.get() + PROPS_BANNER).and_then(Target::at) } else { None });
    // On the banner itself: a cover would take the clicks of what is in it.
    match target { Some(t) => message(CARD_PRESS, Node(node).with(CURSOR), t).0, None => node }
}}

unsafe extern "C-unwind" fn view_picture(user: u64, has_server: u64, server: u64, window: u64, app: u64) { unsafe {
    let target = wanted(|| {
        let target = Target::Person { user, server: (has_server & 1 == 1).then_some(server) };
        person(user, None).map(|_| target)
    });
    match target {
        Some(t) => open(t, window, app),
        None => VIEW_PICTURE_BEFORE.get::<unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64)>()(user, has_server, server, window, app),
    }
}}

/// Runs `draw`, in which the first picture gets `target`.
unsafe fn with_next(press: Press, target: Option<Target>, draw: impl FnOnce() -> u64) -> u64 {
    struct Done;
    impl Drop for Done { fn drop(&mut self) { NEXT.take(); } }
    let Some(target) = target else { return draw() };
    let _done = Done;
    NEXT.set(Some((press, target)));
    draw()
}
/// A picture was drawn by `draw`.
unsafe fn drawn(draw: impl FnOnce() -> u64) -> u64 {
    // Taken first: a pile draws pictures of its own.
    let next = NEXT.take();
    let node = draw();
    match next { Some((press, t)) => unsafe { over(node, press, t) }, None => node }
}

type Draw = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64;

unsafe extern "C-unwind" fn top_icon(a: u64, args: u64, c: u64, d: u64) -> u64 { unsafe {
    let target = wanted(|| text(word(args + TOP_ADDRESS)?).and_then(Target::at));
    with_next(Press::Top, target, || TOP_ICON_BEFORE.get::<Draw>()(a, args, c, d))
}}
unsafe extern "C-unwind" fn group_picture(title: u64, mut picture: u64, c: u64, d: u64) -> u64 { unsafe {
    let target = wanted(|| if picture == 0 { None } else { GROUP.get().map(Target::Group) });
    if let Some([rc, vtable]) = target.and_then(|t| handler(t)) {
        let cover = Node(row::f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(GROUP_PRESS)(cover().0, rc, vtable));
        picture = Node(picture).child(cover).0;
    }
    GROUP_PICTURE_BEFORE.get::<Draw>()(title, picture, c, d)
}}
unsafe extern "C-unwind" fn dm_start(data: u64, b: u64, c: u64, d: u64) -> u64 { unsafe {
    with_next(Press::Dm, wanted(|| text(data + DM_ADDRESS).and_then(Target::at)), || DM_START_BEFORE.get::<Draw>()(data, b, c, d))
}}
unsafe extern "C-unwind" fn group_start(a: u64, b: u64, c: u64, d: u64) -> u64 { unsafe {
    with_next(Press::Group, wanted(|| Some(Target::Group(0))), || GROUP_START_BEFORE.get::<Draw>()(a, b, c, d))
}}
unsafe extern "C-unwind" fn avatar(a: u64, b: u64, c: u64, d: u64) -> u64 { unsafe { drawn(|| AVATAR_BEFORE.get::<Draw>()(a, b, c, d)) } }
unsafe extern "C-unwind" fn pile(a: u64, b: u64, c: u64, d: u64) -> u64 { unsafe { drawn(|| PILE_BEFORE.get::<Draw>()(a, b, c, d)) } }
unsafe extern "C-unwind" fn prebuilt(a: u64, b: u64, c: u64, d: u64) -> u64 { unsafe { drawn(|| PREBUILT_BEFORE.get::<Draw>()(a, b, c, d)) } }

// ------------------------------------------------------------------ the hooks

type Notes = &'static [(Range, extern "C" fn(u64, *const [u64; 9]))];
type Replaced = [(Range, usize, &'static Before)];

fn hook(m: &vinny_hook::macho::MachO, slide: u64, relied: &[Range], notes: Notes, replaced: &Replaced) -> Result<(), String> {
    let hooked: Vec<Range> = notes.iter().map(|n| n.0).chain(replaced.iter().map(|r| r.0)).collect();
    row::prepare(m, slide, &[&hooked[..], relied].concat())?;
    for r in &hooked { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    for (range, note) in notes { std::mem::forget(unsafe { vinny_hook::inline::probe(at(*range), 0, *note)? }); }
    for (range, new, before) in replaced {
        let hook = unsafe { vinny_hook::inline::install(at(*range), *new)? };
        before.0.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

const PROFILE_NOTES: Notes = &[(PROFILE_TOP, top)];
const CARD_NOTES: Notes = &[(CARD, card)];
const GROUP_NOTES: Notes = &[(GROUP_TOP, group_top)];
fn profiles() -> [(Range, usize, &'static Before); 1] { [(SURFACE, surface as *const () as usize, &SURFACE_BEFORE)] }
fn cards() -> [(Range, usize, &'static Before); 2] { [(CARD_HANDLER, card_handler as *const () as usize, &CARD_HANDLER_BEFORE), (NAMED, named as *const () as usize, &NAMED_BEFORE)] }
fn pictures() -> [(Range, usize, &'static Before); 1] { [(VIEW_PICTURE, view_picture as *const () as usize, &VIEW_PICTURE_BEFORE)] }
fn groups() -> [(Range, usize, &'static Before); 1] { [(GROUP_PICTURE, group_picture as *const () as usize, &GROUP_PICTURE_BEFORE)] }
/// The handlers first: no message of Vinny's before what knows it.
fn chats() -> [(Range, usize, &'static Before); 9] {
    [(HANDLERS[0], dm_handler as *const () as usize, &HANDLERS_BEFORE[0]), (HANDLERS[1], group_handler as *const () as usize, &HANDLERS_BEFORE[1]), (HANDLERS[2], top_handler as *const () as usize, &HANDLERS_BEFORE[2]),
        (TOP_ICON, top_icon as *const () as usize, &TOP_ICON_BEFORE), (DM_START, dm_start as *const () as usize, &DM_START_BEFORE), (GROUP_START, group_start as *const () as usize, &GROUP_START_BEFORE),
        (AVATAR, avatar as *const () as usize, &AVATAR_BEFORE), (PILE, pile as *const () as usize, &PILE_BEFORE), (PREBUILT, prebuilt as *const () as usize, &PREBUILT_BEFORE)]
}

/// After [`crate::image_viewer::install`]. Each place on its own: the log has a line for one that
/// this Discord doesn't have as Vinny knows it.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) {
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let said = |what: &str, r: Result<(), String>| { if let Err(e) = &r { crate::log(&format!("ViewIcons: {what} can't be clicked: {e}")); } r.is_ok() };
    said("the picture on a large profile", hook(m, slide, &[], &[], &pictures()));
    let made = [CURSOR, crate::translation_row::STYLE];
    said("the pictures of a profile", hook(m, slide, &[&made[..], &[PRESS, DROP_RC], &PROFILE_RELIED].concat(), PROFILE_NOTES, &profiles()));
    said("the banner of a large profile", hook(m, slide, &[&made[..], &[CARD_PRESS], &CARD_RELIED].concat(), CARD_NOTES, &cards()));
    said("the icon on top of a group", hook(m, slide, &[&made[..], &[GROUP_PRESS], &GROUP_TOP_RELIED].concat(), GROUP_NOTES, &groups()));
    said("the icons of a DM", hook(m, slide, &[&made[..], &[DM_PRESS, TOP_PRESS, UNIQUE], &CHAT_RELIED].concat(), &[], &chats()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_address_shows() {
        assert_eq!(built_in("res://rn_default_avatar_3"), Some(BuiltIn::Avatar(3)));
        assert_eq!(built_in("group_dms/icon7.png"), Some(BuiltIn::Group(7)));
        for not in ["group_dms/icon8.png", "res://rn_default_avatar_6", "res://rn_default_provisional_avatar_1", ""] { assert_eq!(built_in(not), None, "{not}"); }
        assert!(Target::at("https://cdn.discordapp.com/avatars/5/abc.webp?size=80".into()).is_some());
        assert_eq!(Target::at("local-source://1".into()), None);
    }

    #[test]
    fn a_picture_takes_the_target_once() {
        let of = |draw: &dyn Fn()| unsafe { with_next(Press::Top, Some(Target::Group(5)), || { draw(); 1 }) };
        of(&|| { assert_eq!(NEXT.take().map(|n| n.1), Some(Target::Group(5))); assert_eq!(unsafe { drawn(|| 7) }, 7, "the second is as Discord drew it"); });
        of(&|| ());
        assert!(NEXT.take().is_none(), "nothing is left for a picture elsewhere");
        assert_eq!(wanted(|| Some(Target::Group(1))), None, "off");
    }

    #[test]
    fn only_vinnys_message_is_handled() {
        static ASKED: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C-unwind" fn original(data: u64, _: u64, _: u64, _: u64) { ASKED.fetch_add(data, Ordering::Relaxed); }
        for b in HANDLERS_BEFORE.iter().chain([&CARD_HANDLER_BEFORE]) { b.0.store(original as *const () as u64, Ordering::Relaxed); }
        // No picture has this number, so nothing opens.
        let (mine, other) = ([TOKEN, u64::MAX], [2u64, 0]);
        let at = |m: &[u64; 2]| m.as_ptr() as u64;
        unsafe {
            for f in [dm_handler, top_handler] { f(1, at(&mine), 0, 0); f(1, at(&other), 0, 0); }
            assert_eq!(ASKED.swap(0, Ordering::Relaxed), 2);
            group_handler(1, at(&other), 0, 0);
            for (vtable, message) in [(CARD_MESSAGE, mine), (CARD_MESSAGE, other), (9, mine)] {
                let rc = [1, 1, message[0], message[1]];
                card_handler(1, &[rc.as_ptr() as u64, vtable], 0, 0);
            }
            assert_eq!(ASKED.load(Ordering::Relaxed), 3);
        }
    }

    #[test]
    fn the_top_of_a_dm_has_the_address_it_draws() {
        let address = "https://cdn.discordapp.com/avatars/5/abc.webp?size=80";
        let shared = [0x18, address.as_ptr() as u64, address.len() as u64];
        let args = [1, 0, 0, shared.as_ptr() as u64];
        let at = word(args.as_ptr() as u64 + TOP_ADDRESS).unwrap();
        assert_eq!(text(at).and_then(Target::at), Some(Target::Shown(address.into())));
        assert_eq!(text([0xffu64, 0, 0].as_ptr() as u64), None, "no picture");
    }

    #[test]
    fn a_target_keeps_its_number() {
        let (a, b) = (number(Target::Group(71)), number(Target::Group(72)));
        assert!(a != b && a == number(Target::Group(71)));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards, and what the code there shows.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        let replaced: Vec<Range> = profiles().iter().chain(&cards()).chain(&pictures()).chain(&groups()).chain(&chats()).map(|r| r.0).collect();
        let noted: Vec<Range> = [PROFILE_NOTES, CARD_NOTES, GROUP_NOTES].concat().iter().map(|n| n.0).collect();
        let hooked = [replaced, noted].concat();
        for range in [&hooked[..], &[CURSOR, PRESS, DROP_RC, CARD_PRESS, DM_PRESS, TOP_PRESS, GROUP_PRESS, UNIQUE], &PROFILE_RELIED, &GROUP_TOP_RELIED, &CARD_RELIED, &CHAT_RELIED].concat() { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for r in &hooked { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
        for (at, name) in [BANNER_HOST, AVATAR_HOST, CARD_BANNER] { assert_eq!(&data[at as usize..at as usize + name.len()], name.as_bytes()); }
        let word = |at: u64| u32::from_le_bytes(data[at as usize..at as usize + 4].try_into().unwrap());
        // What frees a message of the top: it adds this to the first word, and 0x11 and 0x13 (also
        // any word up to the threshold) have something to free.
        assert_eq!([0x66407fc, 0x6640800, 0x6640808].map(word), [0x9280_0109, 0xf2ef_ffe9, 0x9100_4529]);
        assert!(TOKEN > 1 << 63 | 8 && TOKEN.wrapping_add(0x7fff_ffff_ffff_fff7) > 0x13);
        // The hand: `strb w9, [x8, #0x28d]`.
        assert_eq!(word(0x9da0048), 0x390a_3509);
        // The vtables: a message's drop, size and align; a handler's `call`.
        let pointer = |at: u64| u64::from_le_bytes(data[at as usize..at as usize + 8].try_into().unwrap()) & 0xf_ffff_ffff;
        assert_eq!([0, 8, 16].map(|o| pointer(GROUP_MESSAGE + o)), [0, 1, 1]);
        assert_eq!([0, 8, 16].map(|o| pointer(CARD_MESSAGE + o)), [CARD_RELIED[1].0, 0x38, 8]);
        assert_eq!([0x1a163d90, 0x1a163d98].map(pointer), [0, 0x20], "nothing to free in a message of a DM's start");
        assert_eq!([0x1a157fe8, 0x1a157ff0].map(pointer), [CHAT_RELIED[7].0, 0x40]);
        assert_eq!([0x19da95f8 + 0x28, 0x19da93e8 + 0x28, 0x1a1def08 + 0x28].map(pointer), [HANDLERS[0].0, HANDLERS[1].0, CARD_HANDLER.0]);
        // The top of a DM: `ldp x21, x20, [x1, #0x10]` has the address second; `add x1, sp, #0x10`
        // gives a copy of it to what puts it in the avatar.
        assert_eq!([0x66921c8, 0x66922cc, 0x66922f4].map(word), [0xa941_5035, 0x3dc0_0280, 0x9100_43e1]);
        // The top of a group: `ldp x20, x24, [x0, #0x38]`, the id; `str x20, [sp, #0x1b0]`, for the
        // title's own click, whose vtable and message are as Vinny's.
        assert_eq!([0x5202b50, 0x5202ca4].map(word), [0xa943_e014, 0xf900_dbf4]);
        assert_eq!([0x1a092358 + 0x18, 0x1a092358 + 0x20, 0x1a092358 + 0x28].map(pointer), [0x5195780, 0x518aa60, 0x518aa60]);
        assert_eq!([0, 8, 16].map(|o| pointer(0x1a097188 + o)), [GROUP_TOP_RELIED[3].0, 0x10, 8]);
        // Each place calls what draws its picture.
        let calls = |r: Range, to: u64| (r.0..r.1).step_by(4).any(|at| { let w = word(at); w >> 26 == 0b100101 && at as i64 + (((w << 6) as i32) >> 6) as i64 * 4 == to as i64 });
        for (from, to) in [(PROFILE_TOP, SURFACE), (CARD, NAMED), (CARD, CARD_RELIED[2]), (TOP_ICON, AVATAR), (DM_START, AVATAR), (DM_START, PREBUILT), (GROUP_START, AVATAR), (GROUP_START, PILE), (CHAT_RELIED[0], GROUP_START), (CHAT_RELIED[1], DM_START), (CHAT_RELIED[3], TOP_ICON), (GROUP_TOP, GROUP_TOP_RELIED[0]), (GROUP_TOP_RELIED[0], GROUP_PICTURE), (GROUP_TOP_RELIED[0], GROUP_PRESS), (CARD_HANDLER, CARD_RELIED[0])] {
            assert!(calls(from, to.0), "+{:#x} calls +{:#x}", from.0, to.0);
        }
    }
}
