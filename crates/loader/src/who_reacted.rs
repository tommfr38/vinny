//! Vencord's WhoReacted: the pictures of the people who reacted, in each reaction
//! under a message.
//!
//! Stable 2.0.101989 (`vault/Research/Who Reacted.md`). Three parts:
//!
//! **Drawing.** The row of reactions is `+0x23433e0 (ctx, &message, .., app)`:
//! Vinny notes the message there. Each reaction is `+0x676e99c (message id,
//! &props, &parts)`, whose emoji and count go into its box in `+0x66a2194 (box,
//! &content) -> box`, called from nowhere else. Vinny replaces that one:
//! Discord's runs, then the pictures go in, drawn by Discord's own pile of
//! avatars (`+0x9813c54`). Drawing only looks at what Vinny has ready.
//!
//! **Looking.** After a draw, on the main thread, [`look`] asks Discord's own list
//! of who reacted (the one behind its tooltip, which follows people adding and
//! removing reactions), who of them it knows, and their pictures' addresses.
//!
//! **Asking.** For a reaction Discord has no list of, [`next`] calls what
//! Discord's tooltip calls, one at a time, 250 ms apart and each once, as Vencord
//! does. `+0xc433668` stores the answer; Vinny looks again after it.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vinny::core::ReactionFaces;
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{self as facts, Location, Locked};
use crate::message_row::{self as row, f, Node, Range, KIT};
use crate::send_wait::{on_main, on_main_after};
use crate::translation_row::{string, STRING, STYLE};

const ROW: Range = (0x23433e0, 0x2348158, 0xf4111bb9e69ef267);
const ONE: Range = (0x676e99c, 0x676ecd4, 0xcd38959b3ba42a99);
const FILL: Range = (0x66a2194, 0x66a22d0, 0x0ed81b87188eb882);
/// (get, channel, message, emoji, its length, super, how many people, ..).
const GET_PEOPLE: Range = (0xcfe500c, 0xcfe5054, 0x56eee62bc5592f13);
/// (&answer): puts the people into the list.
const STORED: Range = (0xc433668, 0xc433ccc, 0xbc644b2d125da408);

/// (&pile, colours) -> box.
const PILE: Range = (0x9813c54, 0x9813ee4, 0x18877dca584eb654);
/// (box, &message moved in) -> box: a click on it sends the message.
const ON_CLICK: Range = (0x7f44228, 0x7f4438c, 0x8b3dbf8284be85cb);
/// (name, name, app) -> session or 0.
const NAMED: Range = (0x957ef20, 0x957ef7c, 0xa9d39b19083be1da);
/// (view, version, app) -> session or 0.
const SESSION: Range = (0x9586634, 0x9586808, 0xeee89fb428e8ed2b);
/// (session) -> &client.
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// (list, &key) -> &ids or 0; (list, &key) -> whether asking failed.
const PEOPLE: Range = (0xc4097d0, 0xc4097d8, 0xc20e820207e142ef);
/// The list's lock, when it is taken; and when someone waits for it.
const LOCK_SLOW: Range = (0xee985f0, 0xee98ae4, 0x0d81755d38f2911b);
const UNLOCK_SLOW: Range = (0xee98360, 0xee985f0, 0x0d354fe1b97a8eb1);
/// (users, &id) -> &user or 0, in the locked cache.
const USER: Range = (0xe0e7e80, 0xe0e7fb8, 0xef70a7a08c8fb658);
/// (user, in a server, server, &client, &options, x8 out) -> their picture's address.
const PICTURE: Range = (0x94c75d0, 0x94c77a8, 0x0900081295b36547);
/// (pane, &reaction, &context): asks who reacted.
const ASK: Range = (0x235019c, 0x2350580, 0x2c53a15e277b5e99);
/// (name, name, app, &who) -> whether it opens: a person's profile at the mouse.
const PROFILE: Range = (0x2855298, 0x28552f4, 0x633073bd52bfc412);

/// Not called: their layouts, which Vinny reads or fills in, come from these.
const RELIED: [Range; 10] = [
    (0x6724d5c, 0x672552c, 0xe08b52e5b619c60a), // the reaction's props
    (0x676ecd4, 0x676ee44, 0x0a228da5b8927ffb), // its box and its own click
    (0x39ccba8, 0x39ccbb4, 0xd25bb034c6bbd926), // the row's surroundings
    (0x9709aa0, 0x9709db8, 0xc91f24496db5be34), // the pile
    (0x96b28dc, 0x96b29c8, 0x18074afb8cedab2c), // frees it
    (0xbdbae28, 0xbdbb0d0, 0x2671f7e02d43925a), // whether to ask: the list's place and lock
    (0x223dcd0, 0x223e66c, 0xd94f906e4e7256b5), // asking, on the way
    (0x21f3718, 0x21f3850, 0x4fa2afa2ae9179f4),
    (0x2854a78, 0x2854afc, 0x882bf874393e1694), // the profile
    (0x700282c, 0x7002870, 0x7cb68b226363ec0d),
];

/// Hooked, then called.
const HOOKED: [Range; 5] = [ROW, ONE, FILL, GET_PEOPLE, STORED];
const USED: [Range; 23] = [ROW, ONE, FILL, GET_PEOPLE, STORED, PILE, ON_CLICK, NAMED, SESSION, CLIENT_REF, PEOPLE, LOCK_SLOW, UNLOCK_SLOW, USER, PICTURE,
    ASK, PROFILE, STRING, STYLE, facts::LOCK, facts::UNLOCK, facts::CHANNEL, facts::PERMISSIONS];

/// In a message: its id, and how many different reactions it has.
const MESSAGE_ID: usize = 0x1e8;
const KINDS: usize = 0xe0;
/// On the row's context: the view that draws it (its id and version), by which
/// Discord finds the session; and the row's surroundings. In those, the
/// session's name and the channel.
const VIEW: u64 = 0x30;
const AROUND: u64 = 0x58;
const AROUND_NAME: u64 = 0x10 + 0x108;
const AROUND_CHANNEL: u64 = 0x10 + 0x118;
/// In what [`FILL`] gets: the reaction's props; and in those.
const CONTENT_PROPS: usize = 0x2d0;
const PROPS_NAME: usize = 0x30;
const PROPS_COUNT: usize = 0x110;
const PROPS_BURST: usize = 0x114;

/// In the client: the list's lock and the list; the cache's allocation.
const LIST_LOCK: u64 = 0x8e78;
const LIST: u64 = 0x8e80;
const CLIENT_CACHE: u64 = 0x7d8;
const USERS: u64 = 0x3a90;

/// At most this many pictures, then "+5".
const MOST: usize = 4;
/// Discord asks for three people. This is what `GET_PEOPLE` sends instead.
static PEOPLE_ASKED: AtomicU64 = AtomicU64::new(3);

const PICTURE_SIZE: f32 = 16.0;
/// Between the count and the pictures, and between those and "+5".
const GAP: f32 = 4.0;
/// How far each of Discord's pictures of that size lies on the next.
const PILE_OVERLAP: f32 = 3.0;

const APART: Duration = Duration::from_millis(250);
const TOO_LONG: Duration = Duration::from_secs(10);
const MANY: usize = 4000;

const SEND: u64 = 1 << 11;
const SEND_IN_THREADS: u64 = 1 << 38;

/// Where a reaction is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Place { kinds: usize, app: u64, view: u64, name: [u64; 2], channel: u64 }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Reaction { account: u64, message: u64, custom: Option<u64>, emoji: String, burst: bool }

impl Reaction {
    /// The emoji as Discord's list has it: the character, or `name:id`.
    fn key(&self) -> String {
        match self.custom { Some(id) => format!("{}:{id}", self.emoji), None => self.emoji.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Face { user: u64, picture: String }

/// What Vinny knows about a reaction.
#[derive(Clone, Debug, Default, PartialEq)]
struct Known { place: Place, count: u32, faces: Vec<Face>, server: Option<u64>, writable: bool, /** Looked at a second time for this count. */ again: bool }

/// Whom a click on a picture is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Person { name: [u64; 2], server: Option<u64>, user: u64 }

#[derive(Default)]
struct Store {
    known: HashMap<Reaction, Known>,
    /// To look at after this draw.
    look: Vec<Reaction>,
    asked: HashSet<Reaction>,
    /// To ask Discord's servers about, and the one being asked.
    queue: VecDeque<Reaction>,
    asking: Option<(u64, Instant)>,
    last: Option<Instant>,
    /// [`next`] is on its way.
    coming: bool,
    people: HashMap<u64, Person>,
}

static WANTED: Mutex<Option<ReactionFaces>> = Mutex::new(None);
static ONE_BEFORE: AtomicU64 = AtomicU64::new(0);
static FILL_BEFORE: AtomicU64 = AtomicU64::new(0);
static GET_BEFORE: AtomicU64 = AtomicU64::new(0);
static STORED_BEFORE: AtomicU64 = AtomicU64::new(0);
static APP: AtomicU64 = AtomicU64::new(0);
static LOOKING: AtomicBool = AtomicBool::new(false);
static HERE: Location = Location::of(b"vinny/who_reacted.rs\0");

thread_local! {
    static MESSAGES: RefCell<HashMap<u64, Place>> = RefCell::new(HashMap::new());
    static STORE: RefCell<Store> = RefCell::new(Store::default());
    /// The message whose reaction is being built.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

fn wanted() -> Option<ReactionFaces> { *WANTED.lock().unwrap_or_else(|e| e.into_inner()) }

/// What to show; at once, on what is on screen too.
pub fn set(faces: Option<ReactionFaces>) {
    let mut now = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    if *now == faces { return; }
    *now = faces;
    drop(now);
    PEOPLE_ASKED.store(if faces.is_some() { MOST as u64 } else { 3 }, Ordering::Relaxed);
    let app = APP.load(Ordering::Relaxed);
    // Nothing was drawn yet: there is nothing to draw again.
    if app != 0 { crate::window_refresh::soon(app); }
}

/// A panic of Vinny's must not go on into Discord's code.
fn safely<T>(what: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(what)).map_err(|_| {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log("WhoReacted: Vinny's part failed; a reaction stays without its pictures"));
    }).ok()
}

// ------------------------------------------------------------------ rules

/// Whether a reaction gets pictures at all, by the settings.
fn shown(w: &ReactionFaces, kinds: usize, count: u32, writable: bool) -> bool {
    kinds <= w.reactions && (w.reactors == 0 || count as usize <= w.reactors) && (writable || !w.writable_only)
}

/// Whether a message's other reactions get or lose their pictures when it has `now` instead of `before`.
fn crosses(w: &ReactionFaces, before: usize, now: usize) -> bool { (before <= w.reactions) != (now <= w.reactions) }

/// The people beyond the pictures.
fn beyond(count: u32, pictures: usize) -> Option<String> {
    let more = (count as usize).saturating_sub(pictures);
    (pictures > 0 && more > 0).then(|| format!("+{more}"))
}

/// How long to wait before asking again.
fn wait(last: Option<Instant>, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |l| APART.saturating_sub(now.saturating_duration_since(l)))
}

// ------------------------------------------------------------------ drawing

fn word_at(at: u64) -> Option<u64> { safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }

extern "C" fn row(_: u64, regs: *const [u64; 9]) {
    unsafe {
        let regs = *regs;
        let (ctx, message, app) = (regs[0], regs[1], regs[6]);
        APP.store(app, Ordering::Relaxed);
        let Some(wanted) = wanted() else { return };
        if message == 0 { return; }
        safely(|| {
            let around = word_at(ctx + AROUND)?;
            let place = Place {
                kinds: word_at(message + KINDS as u64)? as usize,
                app,
                view: word_at(ctx + VIEW)?,
                name: [word_at(around + AROUND_NAME)?, word_at(around + AROUND_NAME + 8)?],
                channel: word_at(around + AROUND_CHANNEL)?,
            };
            let id = word_at(message + MESSAGE_ID as u64)?;
            let before = MESSAGES.with_borrow_mut(|m| {
                if m.len() > MANY { m.clear(); }
                m.insert(id, place)
            });
            // Discord keeps the drawing of a reaction that didn't change itself.
            if before.is_some_and(|b| crosses(&wanted, b.kinds, place.kinds)) { crate::window_refresh::soon(app); }
            Some(())
        });
    }
}

type One = unsafe extern "C-unwind" fn(u64, *const u8, *const u8) -> u64;
unsafe extern "C-unwind" fn one(message: u64, props: *const u8, parts: *const u8) -> u64 {
    let original: One = std::mem::transmute(ONE_BEFORE.load(Ordering::Relaxed));
    let before = NOW.replace(message);
    let made = original(message, props, parts);
    NOW.set(before);
    made
}

/// The reaction `props` are of, and how many people chose it.
unsafe fn read(props: *const u8, message: u64, account: u64) -> Option<(Reaction, u32)> {
    let word = |at: usize| (props.add(at) as *const u64).read();
    let (name, len) = (word(PROPS_NAME) as *const u8, word(PROPS_NAME + 8) as usize);
    if name.is_null() || len == 0 || len > 200 { return None; }
    let name = std::str::from_utf8(std::slice::from_raw_parts(name, len)).ok()?;
    let custom = (word(0) & 1 == 1).then(|| word(8));
    let emoji = if custom.is_some() { name.trim_matches(':') } else { name }.to_string();
    let count = (props.add(PROPS_COUNT) as *const u32).read();
    Some((Reaction { account, message, custom, emoji, burst: props.add(PROPS_BURST).read() == 1 }, count))
}

/// What is ready for a reaction; looks after this draw if that may have changed.
fn ready(reaction: Reaction, count: u32, place: Place) -> Known {
    let (known, look) = STORE.with_borrow_mut(|s| {
        if s.known.len() > MANY { s.known.clear(); s.people.clear(); }
        let new = !s.known.contains_key(&reaction);
        let known = s.known.entry(reaction.clone()).or_insert_with(|| Known { writable: true, ..Known::default() });
        let look = new || known.count != count || known.place != place;
        if known.count != count { known.again = false; }
        (known.place, known.count) = (place, count);
        let known = known.clone();
        if look { s.look.push(reaction); }
        (known, look)
    });
    if look { look_soon(); }
    known
}

/// Discord's pile of avatars, 0x58 bytes, moved in.
#[repr(C)]
struct Pile { cap: u64, items: u64, len: u64, id: [u64; 3], tag: u8, _1: [u8; 23], _2: u64, most: u16, _3: [u8; 4], size: u8, _4: u8 }
const _: () = assert!(size_of::<Pile>() == 0x58 && std::mem::offset_of!(Pile, tag) == 0x30 && std::mem::offset_of!(Pile, _2) == 0x48
    && std::mem::offset_of!(Pile, most) == 0x50 && std::mem::offset_of!(Pile, size) == 0x56);

/// A click as Discord's messages carry it (0x88 bytes): what [`crate::hover_bar`] knows Vinny's by.
fn click(token: u64) -> [u64; 17] {
    let mut m = [0; 17];
    (m[0], m[1], m[2], m[3]) = (171, 0x8000_0000_0000_003e, token, crate::hover_bar::FACE_KIND as u64);
    m
}

unsafe fn styled(mut node: Node, set: impl FnOnce(crate::ui::Style)) -> Node {
    let style = f::<unsafe extern "C-unwind" fn(*mut u64) -> *mut u8>(STYLE)(&mut node.0);
    set(crate::ui::Style::at(style));
    node
}

unsafe fn faces(pill: u64, reaction: &Reaction, known: &Known, clickable: bool) -> Option<u64> {
    let (zoom, scale) = row::scales()?;
    let colours = crate::theme::colours()?;
    let pictures = &known.faces[..known.faces.len().min(MOST)];
    if pictures.is_empty() { return None; }

    let mut items = Vec::with_capacity(pictures.len());
    for p in pictures { items.push([string(""), string(&p.picture)]); }
    let bytes = std::slice::from_raw_parts(items.as_ptr() as *const u8, size_of_val(&items[..]));
    let id = format!("vinny-who-{}-{}-{}", reaction.message, reaction.key(), reaction.burst);
    let len = items.len() as u64;
    let pile = Pile {
        cap: len, items: crate::gateway::malloc_copy(bytes)?, len, id: string(&id),
        tag: 0xff, _1: [0; 23], _2: 0, most: 100, _3: [0; 4], size: 0, _4: 0,
    };
    let pile = Node(f::<unsafe extern "C-unwind" fn(*const Pile, u64) -> u64>(PILE)(&pile, colours));
    let mut whole = Node::new().with(KIT.flex).with(KIT.flex_none).px(KIT.margin_left, GAP * zoom).child(pile);
    if clickable && crate::hover_bar::HOOKED.load(Ordering::Relaxed) {
        for (i, p) in pictures.iter().enumerate() {
            let person = Person { name: known.place.name, server: known.server, user: p.user };
            let token = token(&person);
            STORE.with_borrow_mut(|s| s.people.insert(token, person));
            let left = i as f32 * (PICTURE_SIZE - PILE_OVERLAP);
            // The last one is seen whole; of the others, what the next leaves of it.
            let width = if i + 1 == pictures.len() { PICTURE_SIZE } else { PICTURE_SIZE - PILE_OVERLAP };
            let over = Node(f::<unsafe extern "C-unwind" fn(u64, *const [u64; 17]) -> u64>(ON_CLICK)(Node::new().0, &click(token)));
            whole = whole.child(styled(over, |s| { s.absolute().top(0.0).bottom(0.0).left(left * zoom).width(width * zoom); }));
        }
    }
    let mut pill = Node(pill).child(whole);
    if let Some(more) = beyond(known.count, pictures.len()) {
        let more = Node::new().with(KIT.flex_none).px(KIT.margin_left, GAP * zoom).px(KIT.text_size, 12.0 * scale).px(KIT.weight, 600.0).text(string(&more));
        pill = pill.child(more);
    }
    Some(pill.0)
}

/// Names a person in a click.
fn token(p: &Person) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    p.hash(&mut h);
    h.finish()
}

type Fill = unsafe extern "C-unwind" fn(u64, *const u8) -> u64;
unsafe extern "C-unwind" fn fill(pill: u64, content: *const u8) -> u64 {
    let original: Fill = std::mem::transmute(FILL_BEFORE.load(Ordering::Relaxed));
    let Some(wanted) = wanted() else { return original(pill, content) };
    // The original moves the content; the props stay the caller's.
    let props = (content.add(CONTENT_PROPS) as *const *const u8).read();
    let pill = original(pill, content);
    let found = safely(|| {
        let message = NOW.get();
        let place = MESSAGES.with_borrow(|m| m.get(&message).copied())?;
        let (reaction, count) = read(props, message, place.name[0])?;
        if !shown(&wanted, place.kinds, count, true) { return None; }
        let known = ready(reaction.clone(), count, place);
        shown(&wanted, place.kinds, count, known.writable).then_some((reaction, known))
    }).flatten();
    match found {
        Some((reaction, known)) => faces(pill, &reaction, &known, wanted.clickable).unwrap_or(pill),
        None => pill,
    }
}

/// A picture was clicked.
pub fn clicked(token: u64, app: u64) {
    let Some(p) = STORE.with_borrow(|s| s.people.get(&token).copied()) else { return };
    #[repr(C)]
    struct Who { in_server: u64, server: u64, user: u64, at: [u32; 6] }
    let who = Who { in_server: p.server.is_some() as u64, server: p.server.unwrap_or(0), user: p.user, at: [0; 6] };
    let open = unsafe { f::<unsafe extern "C-unwind" fn(u64, u64, u64, *const Who) -> u32>(PROFILE)(p.name[0], p.name[1], app, &who) };
    crate::log(if open & 1 == 1 { "WhoReacted: opened a profile" } else { "WhoReacted: Discord has no window for that profile" });
}

// ------------------------------------------------------------------ looking

fn look_soon() {
    if !LOOKING.swap(true, Ordering::Relaxed) {
        on_main(Box::new(|| { LOOKING.store(false, Ordering::Relaxed); look(); }));
    }
}

/// The session a place belongs to, and its client's slot.
unsafe fn client(place: &Place) -> Option<(u64, u64)> {
    let session = f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(NAMED)(place.name[0], place.name[1], place.app);
    if session == 0 { return None; }
    let client = f::<unsafe extern "C-unwind" fn(u64) -> u64>(CLIENT_REF)(session);
    (client != 0).then_some((session, client))
}

#[repr(C)]
struct Key { cap: u64, ptr: *const u8, len: usize, message: u64, burst: u8 }

/// Who reacted, as far as Discord knows; `None` when it never asked.
unsafe fn people(client: u64, reaction: &Reaction) -> Option<Vec<u64>> {
    let inner = word_at(client)?;
    let lock = &*((inner + LIST_LOCK) as *const std::sync::atomic::AtomicU8);
    if lock.compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed).is_err() {
        f::<unsafe extern "C-unwind" fn(u64, u64, i64)>(LOCK_SLOW)(inner + LIST_LOCK, 0, -1);
    }
    let emoji = reaction.key();
    let key = Key { cap: emoji.len() as u64, ptr: emoji.as_ptr(), len: emoji.len(), message: reaction.message, burst: reaction.burst as u8 };
    let at = f::<unsafe extern "C-unwind" fn(u64, *const Key) -> *const [u64; 3]>(PEOPLE)(inner + LIST, &key);
    let ids = (!at.is_null()).then(|| {
        let [_, ptr, len] = *at;
        if len == 0 { vec![] } else { std::slice::from_raw_parts(ptr as *const u64, (len as usize).min(100)).to_vec() }
    });
    if lock.compare_exchange(1, 0, Ordering::Release, Ordering::Relaxed).is_err() {
        f::<unsafe extern "C-unwind" fn(u64, u64)>(UNLOCK_SLOW)(inner + LIST_LOCK, 0);
    }
    ids
}

/// The channel's server, whether you can write there, and who of `ids` Discord knows.
unsafe fn cached(client: u64, channel: u64, ids: &[u64]) -> Option<(Option<u64>, bool, Vec<u64>)> {
    let cache = word_at(word_at(client)? + CLIENT_CACHE)?;
    let locked = Locked::new(f(facts::LOCK), f(facts::UNLOCK), cache, &HERE);
    let cache = locked.cache();
    let place = facts::where_to(f(facts::CHANNEL), f(facts::PERMISSIONS), cache, channel);
    let (server, writable) = match place {
        Ok(p) => (p.server, p.server.is_none() || p.bits & if p.thread { SEND_IN_THREADS } else { SEND } != 0),
        Err(_) => (None, true),
    };
    let user = f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER);
    let known = ids.iter().copied().filter(|id| user(cache + USERS, id) != 0).take(MOST).collect();
    Some((server, writable, known))
}

unsafe fn picture(client: u64, server: Option<u64>, user: u64) -> Option<String> {
    #[repr(C)]
    struct Options { size: u32, scale: f32, plain: u16 }
    let options = Options { size: 80, scale: 1.0, plain: 0 };
    let mut out = [u64::MAX, 0, 0];
    picture_into(user, server.is_some() as u64, server.unwrap_or(0), client, &options as *const _ as u64, &mut out, f::<u64>(PICTURE));
    let [cap, ptr, len] = out;
    if cap == u64::MAX { return None; }
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(ptr as *const u8, len as usize)).into_owned();
    if cap != 0 { crate::gateway::free_block(ptr); }
    Some(text)
}

/// Calls [`PICTURE`], whose answer goes where x8 points.
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C-unwind" fn picture_into(user: u64, in_server: u64, server: u64, client: u64, options: u64, out: *mut [u64; 3], call: u64) {
    std::arch::naked_asm!("mov x8, x5", "br x6")
}
#[cfg(not(target_arch = "aarch64"))]
unsafe extern "C-unwind" fn picture_into(_: u64, _: u64, _: u64, _: u64, _: u64, _: *mut [u64; 3], _: u64) {}

/// Looks at the reactions just drawn, on the main thread outside any draw.
fn look() {
    let Some(wanted) = wanted() else { return };
    let (mut changed, mut later) = (0, vec![]);
    for reaction in STORE.with_borrow_mut(|s| std::mem::take(&mut s.look)) {
        let Some(known) = STORE.with_borrow(|s| s.known.get(&reaction).cloned()) else { continue };
        let Some((_, client)) = (unsafe { client(&known.place) }) else { continue };
        let ids = unsafe { people(client, &reaction) };
        let Some((server, writable, there)) = (unsafe { cached(client, known.place.channel, ids.as_deref().unwrap_or(&[])) }) else { continue };
        let faces: Vec<Face> = there.iter().filter_map(|&user| Some(Face { user, picture: unsafe { picture(client, server, user) }? })).collect();
        if ids.is_none() && shown(&wanted, known.place.kinds, known.count, writable) { ask(&reaction); }
        STORE.with_borrow_mut(|s| if let Some(k) = s.known.get_mut(&reaction) {
            if (&k.faces, k.writable, k.server) != (&faces, writable, server) { changed += 1; }
            // Discord may count a reaction a moment before it lists the person.
            if ids.is_some() && faces.len() < MOST.min(k.count as usize) && !std::mem::replace(&mut k.again, true) { later.push(reaction.clone()); }
            (k.faces, k.writable, k.server) = (faces, writable, server);
        });
    }
    if !later.is_empty() {
        on_main_after(APART, Box::new(move || { STORE.with_borrow_mut(|s| s.look.extend(later)); look(); }));
    }
    if changed > 0 { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}

// ------------------------------------------------------------------ asking

/// Puts a reaction in the queue, once.
fn ask(reaction: &Reaction) {
    STORE.with_borrow_mut(|s| {
        if s.asked.len() > MANY { s.asked.clear(); }
        if s.asked.insert(reaction.clone()) { s.queue.push_back(reaction.clone()); }
    });
    next_soon(Duration::ZERO);
}

fn next_soon(after: Duration) {
    if STORE.with_borrow_mut(|s| std::mem::replace(&mut s.coming, true)) { return; }
    on_main_after(after, Box::new(|| { STORE.with_borrow_mut(|s| s.coming = false); next(); }));
}

/// Asks about the next reaction, if none is being asked about.
fn next() {
    let now = Instant::now();
    enum Then { Nothing, Wait(Duration), Ask(Reaction, Place) }
    let then = STORE.with_borrow_mut(|s| {
        if s.queue.is_empty() { return Then::Nothing; }
        if let Some((_, since)) = s.asking {
            let gone = now.saturating_duration_since(since);
            if gone < TOO_LONG { return Then::Wait(TOO_LONG - gone); }
            s.asking = None;
        }
        let wait = wait(s.last, now);
        if wait > Duration::ZERO { return Then::Wait(wait); }
        while let Some(r) = s.queue.pop_front() {
            let Some(place) = s.known.get(&r).map(|k| k.place) else { continue };
            (s.asking, s.last) = (Some((r.message, now)), Some(now));
            return Then::Ask(r, place);
        }
        Then::Nothing
    });
    match then {
        Then::Nothing => {}
        Then::Wait(d) => next_soon(d),
        Then::Ask(reaction, place) => {
            if wanted().is_none() || !unsafe { send(&reaction, &place) } { STORE.with_borrow_mut(|s| s.asking = None); }
            next_soon(APART);
        }
    }
}

/// Discord's own asking, as its tooltip does it.
unsafe fn send(reaction: &Reaction, place: &Place) -> bool {
    let Some((session, client)) = client(place) else { return false };
    // Someone may have hovered over it meanwhile.
    if people(client, reaction).is_some() { stored(reaction.message); return false; }
    // Discord's asking stops the app when there is no session for the view.
    if f::<unsafe extern "C-unwind" fn(u32, u32, u64) -> u64>(SESSION)(place.view as u32, (place.view >> 32) as u32, place.app) != session { return false; }

    // A shared string: two counters, then the text.
    let mut text = vec![0u64; 2 + reaction.emoji.len().div_ceil(8)];
    (text[0], text[1]) = (1, 1);
    std::ptr::copy_nonoverlapping(reaction.emoji.as_ptr(), text.as_mut_ptr().add(2) as *mut u8, reaction.emoji.len());
    let mut what = [0u64; 0x20];
    if let Some(id) = reaction.custom { (what[0], what[1]) = (1, id); }
    (what[7], what[8]) = (text.as_ptr() as u64, reaction.emoji.len() as u64);
    (what[0xd0 / 8], what[0xe0 / 8], what[0xe8 / 8], what[0xf8 / 8]) = (reaction.message, reaction.burst as u64, place.channel, 1);
    // Its pane: only which reaction it showed last is read, "none" here.
    let mut last = vec![0u64; 0xe0];
    last[0x6e0 / 8] = 2;
    let mut pane = vec![0u64; 0x1aa8 / 8];
    pane[0x1aa0 / 8] = last.as_ptr() as u64;
    // No view to draw again after it.
    let context = [place.app, place.view, u64::MAX, 0, 0];
    f::<unsafe extern "C-unwind" fn(*const u64, *const u64, *const u64)>(ASK)(pane.as_ptr(), what.as_ptr(), context.as_ptr());
    true
}

/// The people of a reaction on `message` came in: looks at its reactions again.
fn stored(message: u64) {
    let any = STORE.with_borrow_mut(|s| {
        if s.asking.is_some_and(|(m, _)| m == message) { s.asking = None; }
        let of: Vec<Reaction> = s.known.keys().filter(|r| r.message == message).cloned().collect();
        let any = !of.is_empty();
        s.look.extend(of);
        any
    });
    if any { look_soon(); }
    // The one waiting for the answer may come sooner now.
    on_main_after(APART, Box::new(next));
}

type Stored = unsafe extern "C-unwind" fn(*const Key);
unsafe extern "C-unwind" fn store(answer: *const Key) {
    let original: Stored = std::mem::transmute(STORED_BEFORE.load(Ordering::Relaxed));
    let message = (*answer).message;
    original(answer);
    if wanted().is_some() { on_main(Box::new(move || stored(message))); }
}

/// In place of [`GET_PEOPLE`]: three people become [`PEOPLE_ASKED`]; the list of everyone (100) stays.
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C-unwind" fn get_people() {
    std::arch::naked_asm!(
        "cmp w6, #3",
        "b.ne 2f",
        "adrp x16, {many}@PAGE",
        "ldr x6, [x16, {many}@PAGEOFF]",
        "2:",
        "adrp x16, {original}@PAGE",
        "ldr x16, [x16, {original}@PAGEOFF]",
        "br x16",
        many = sym PEOPLE_ASKED,
        original = sym GET_BEFORE,
    )
}
#[cfg(not(target_arch = "aarch64"))]
unsafe extern "C-unwind" fn get_people() {}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[&USED[..], &RELIED[..]].concat())?;
    let hooks = [(ONE, one as *const () as usize, &ONE_BEFORE), (FILL, fill as *const () as usize, &FILL_BEFORE),
        (GET_PEOPLE, get_people as *const () as usize, &GET_BEFORE), (STORED, store as *const () as usize, &STORED_BEFORE)];
    for range in HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    unsafe {
        std::mem::forget(vinny_hook::inline::probe(at(ROW), 0, row)?);
        for (range, ours, before) in hooks {
            let hook = vinny_hook::inline::install(at(range), ours)?;
            before.store(hook.original as u64, Ordering::Relaxed);
            std::mem::forget(hook);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reaction(custom: Option<u64>, emoji: &str) -> Reaction { Reaction { account: 1, message: 2, custom, emoji: emoji.into(), burst: false } }

    #[test]
    fn an_emoji_is_named_as_discords_list_names_it() {
        assert_eq!(reaction(None, "❤️").key(), "❤️");
        assert_eq!(reaction(Some(42), "blob").key(), "blob:42");
    }

    #[test]
    fn a_reaction_is_read_from_its_props() {
        let mut props = [0u64; 0x118 / 8];
        let name = ":blob:";
        (props[0], props[1], props[6], props[7]) = (1, 42, name.as_ptr() as u64, name.len() as u64);
        props[0x110 / 8] = 1 << 32 | 7;
        let got = unsafe { read(props.as_ptr() as *const u8, 2, 1) };
        assert_eq!(got, Some((Reaction { burst: true, ..reaction(Some(42), "blob") }, 7)));
        props[7] = 0;
        assert_eq!(unsafe { read(props.as_ptr() as *const u8, 2, 1) }, None, "no emoji");
    }

    #[test]
    fn four_pictures_at_most_and_the_rest_as_a_number() {
        assert_eq!(beyond(3, 3), None);
        assert_eq!(beyond(4, 4), None);
        assert_eq!(beyond(5, 4).as_deref(), Some("+1"));
        assert_eq!(beyond(200, 4).as_deref(), Some("+196"));
        assert_eq!(beyond(2, 0), None, "nothing known yet: the count says it already");
        assert_eq!(beyond(1, 2), None, "someone just left");
    }

    #[test]
    fn the_settings_decide_where_pictures_stand() {
        let w = ReactionFaces { clickable: true, reactions: 8, reactors: 0, writable_only: false };
        assert!(shown(&w, 8, 5000, false));
        assert!(!shown(&w, 9, 1, true), "too many different reactions");
        assert!(crosses(&w, 8, 9) && crosses(&w, 9, 8) && !crosses(&w, 7, 8) && !crosses(&w, 9, 10));
        let few = ReactionFaces { reactors: 5, ..w };
        assert!(shown(&few, 1, 5, true) && !shown(&few, 1, 6, true));
        let writable = ReactionFaces { writable_only: true, ..w };
        assert!(shown(&writable, 1, 1, true) && !shown(&writable, 1, 1, false));
    }

    #[test]
    fn asking_keeps_its_distance() {
        let now = Instant::now();
        assert_eq!(wait(None, now), Duration::ZERO);
        assert_eq!(wait(Some(now), now), APART);
        assert_eq!(wait(Some(now), now + Duration::from_millis(100)), Duration::from_millis(150));
        assert_eq!(wait(Some(now), now + Duration::from_secs(9)), Duration::ZERO);
    }

    #[test]
    fn a_reaction_is_asked_about_once() {
        let r = reaction(None, "👍");
        ask(&r);
        ask(&r);
        STORE.with_borrow(|s| assert_eq!((s.queue.len(), s.asked.len()), (1, 1)));
    }

    #[test]
    fn a_click_names_its_person() {
        let p = Person { name: [1, 2], server: Some(3), user: 4 };
        assert_eq!(token(&p), token(&p.clone()));
        assert_ne!(token(&p), token(&Person { server: None, ..p }));
        assert_eq!(click(9)[..4], [171, 0x8000_0000_0000_003e, 9, crate::hover_bar::FACE_KIND as u64]);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in USED.into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKED { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
