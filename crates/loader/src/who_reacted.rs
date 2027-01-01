//! Vencord's WhoReacted: the pictures of the people who reacted, in each reaction
//! under a message.
//!
//! Stable 2.0.102170 (`vault/Research/Who Reacted.md`). Three parts:
//!
//! **Drawing.** The row of reactions is `+0x23433e0 (ctx, &message, .., app)`:
//! Vinny notes the message there. Each reaction is `+0x676e99c (message id,
//! &props, &parts)`, whose emoji and count go into its box in `+0x66a2194 (box,
//! &content) -> box`, called from nowhere else. Vinny replaces that one:
//! Discord's runs, then the pictures go in, drawn by Discord's own pile of
//! avatars (`+0x9813c54`). Drawing only looks at what Vinny has ready.
//!
//! **A forum post's bar** draws the same row, on one line, and shows as many
//! reactions as fit by a rule of its own ([`FITS`]) that knows nothing of
//! pictures. So Vinny keeps to the room that rule leaves: [`allot`].
//!
//! **A card in a forum's list** draws its one reaction with other code: [`CARD`]
//! makes it, [`MADE`] gives it an id, and later [`PILL`] draws what has that id.
//! Vinny remembers which reaction each id is, and adds the pictures where the
//! count is added ([`COUNT`]), with gpui's own boxes (`ui.rs`).
//!
//! **Looking.** After a draw, on the main thread, [`look`] asks Discord's own list
//! of who reacted (the one behind its tooltip, which follows people adding and
//! removing reactions), who of them it knows, and their pictures' addresses.
//!
//! **Asking.** For a reaction Discord has no list of, [`next`] calls what
//! Discord's tooltip calls, one at a time, 250 ms apart and each once, as Vencord
//! does. `+0xc553588` stores the answer; Vinny looks again after it.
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

const ROW: Range = (0x23433e0, 0x2348158, 0xa3db9f55dc7fbe1f);
const ONE: Range = (0x676e99c, 0x676ecd4, 0xa64b9a680f5ec2a8);
/// A forum post's bar: (its reactions, 0x80 bytes each, how many, how many fit). The row comes right after, with the same list.
const FITS: Range = (0xc656284, 0xc656350, 0xf55ece3fa444116d);
/// (name, its length, &the row, ..) -> the box the bar has its row in. Its one caller is the bar.
const BAR_BOX: Range = (0x213c12c, 0x213c214, 0x907db183b541c39d);
const FILL: Range = (0x66a2194, 0x66a22d0, 0xea519c177adde1c7);
/// (get, channel, message, emoji, its length, super, how many people, ..).
const GET_PEOPLE: Range = (0xcfe5a4c, 0xcfe5a94, 0x56eee62bc5592f13);
/// (&answer): puts the people into the list.
const STORED: Range = (0xc553588, 0xc553bf4, 0x511a5946adf43872);

/// (&pile, colours) -> box.
const PILE: Range = (0x9813c54, 0x9813ee4, 0xfb62a01316dd61f4);
/// (box, &message moved in) -> box: a click on it sends the message.
const ON_CLICK: Range = (0x7f4424c, 0x7f443b0, 0xa29ec739822d3413);
/// (name, name, app) -> session or 0.
const NAMED: Range = (0x957ef20, 0x957ef7c, 0x7f0fd06663b674ba);
/// (view, version, app) -> session or 0.
const SESSION: Range = (0x9586634, 0x9586808, 0x7a8d07fce818cc2b);
/// (session) -> &client.
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// (list, &key) -> &ids or 0; (list, &key) -> whether asking failed.
const PEOPLE: Range = (0xc528dc4, 0xc528dcc, 0xdd9be71449c05c65);
/// The list's lock, when it is taken; and when someone waits for it.
const LOCK_SLOW: Range = (0xee990b0, 0xee995a4, 0xf6da2a31b6d97e42);
const UNLOCK_SLOW: Range = (0xee98e20, 0xee990b0, 0x97403a565f4609ef);
/// (users, &id) -> &user or 0, in the locked cache.
pub(crate) const USER: Range = (0xe0e88c0, 0xe0e89f8, 0x436cb334802c586b);
/// (user, in a server, server, &client, &options, x8 out) -> their picture's address.
pub(crate) const PICTURE: Range = (0x94c75d0, 0x94c77a8, 0xef57554e88983d09);
/// (pane, &reaction, &context): asks who reacted.
const ASK: Range = (0x235019c, 0x2350580, 0xc1ef934a737c5661);
/// (name, name, app, &who) -> whether it opens: a person's profile at the mouse.
pub(crate) const PROFILE: Range = (0x2855298, 0x28552f4, 0x633073bd52bfc412);

/// A card's reaction: (card, &reaction, context, window, app) -> boxes. The reaction is an entry of a bar's list.
const CARD: Range = (0x2188ac8, 0x21890d4, 0x0de5fcbe4eca2f16);
/// (&id, name, its length, count) -> what [`PILL`] draws, inside [`CARD`].
const MADE: Range = (0x20fd3ec, 0x20fd598, 0x22d3f65094cc9d4e);
/// (what [`MADE`] made, window, app) -> its box.
const PILL: Range = (0x829611c, 0x8297cc8, 0x216eaa1a3a875ce1);
/// (box, &what is needed for the count) -> box. Its one caller is [`PILL`].
const COUNT: Range = (0x800459c, 0x8004648, 0x2bb500d56128b008);
/// (window, app) -> the window's session. [`CARD`] calls it too.
const IN_WINDOW: Range = (0x95a0d48, 0x95a0e18, 0xccb03148d529fef4);
/// (session + 0x20) -> the second half of its name.
pub(crate) const NAME_END: Range = (0xbd1d470, 0xbd1d47c, 0x09c68c20ee1ce7d3);
const CARD_RELIED: [Range; 2] = [
    (0x2160a00, 0x2160e94, 0xf127cabb520ceac1), // calls `MADE`
    (0x218c35c, 0x218c710, 0xeaca2a4c199bd96e), // the view, for its tooltip
];
const CARD_HOOKED: [Range; 4] = [CARD, MADE, PILL, COUNT];
const CARD_USED: [Range; 2] = [IN_WINDOW, NAME_END];
/// A forum shown as a list draws its cards with the chat's boxes, in other functions.
/// One row: (forum, which, window, context) -> boxes. In the context: the app, then the view.
const LIST_ROW: Range = (0x20d2a58, 0x20d35e4, 0x9267b964491f4b78);
/// (post, &reaction, view's two words, app) -> box. Reached only from [`LIST_ROW`].
const LIST_ONE: Range = (0x212ef30, 0x212f938, 0xfbf4900c94fa68be);
/// (window, app, &handler, &Rc<dyn Any> message): all that is pressed in there comes through it.
const LIST_DELIVER: Range = (0x207bc20, 0x207bcbc, 0xd403f6b0ceed3f7a);
/// (box, &message moved in) -> box: [`ON_CLICK`] with the forum's messages (0x60 bytes).
const LIST_ON_CLICK: Range = (0x216e79c, 0x216e900, 0x724f8594c399f3d7);
const LIST_HOOKED: [Range; 3] = [LIST_ROW, LIST_ONE, LIST_DELIVER];
const LIST_RELIED: [Range; 9] = [
    LIST_ON_CLICK, SESSION,
    (0x2102a6c, 0x2102afc, 0x7eddbab5f07deb07), // the only test for the message's type; only LIST_DELIVER leads to it
    (0x211e608, 0x211e61c, 0xaa9436be5079ccae), // drops a message: nothing for a first word above 1
    (0x212fc14, 0x2130950, 0x9ebaaa07cb954bd9), // the card, then its reactions
    (0x212e720, 0x212ef30, 0x9b0cbc232466dd83),
    (0x20f9c14, 0x20f9d24, 0xbd660d54970143bd),
    (0x2149920, 0x2149a2c, 0x2eec08c945e08592), // the count, +0x88, none if +0x8d
    (0x21494c4, 0x21496f4, 0xa88b051cf513f412), // the emoji (as in a bar's entry) and +0x8e, super
];
/// The first word of Vinny's message in there; Discord's are small. The second is the person's token.
const LIST_CLICK: u64 = 0x5649_4e4e_5946_4143;

/// In a card: its post, whose first message has the same id. In the context: the view.
const CARD_POST: u64 = 0x318;
const CARD_VIEW: u64 = 0x38;
/// In a session: the first half of its name (a small number, seen 2026-12-24) and what [`NAME_END`] takes.
pub(crate) const SESSION_ACCOUNT: u64 = 0x30;
pub(crate) const SESSION_CLIENT: u64 = 0x20;
/// In what [`MADE`] makes: its id, 5 and then a number.
const PILL_ID: u64 = 0xa8;
const ID_NUMBER: u64 = 5;

/// Not called: their layouts, which Vinny reads or fills in, come from these.
const RELIED: [Range; 12] = [
    (0x218ec64, 0x21901b8, 0xf4fdd7e4f8ee05fd), // the bar: gives that box an 18-letter name
    (0xc656518, 0xc656548, 0xabff59ac204f39af), // how many fit in a bar: (width - 280) / 58, 3 before it was measured
    (0x6724d5c, 0x672552c, 0x8b6616fb96c1f84f), // the reaction's props
    (0x676ecd4, 0x676ee44, 0x830521b0aa39b124), // its box and its own click
    (0x39ccba8, 0x39ccbb4, 0xd25bb034c6bbd926), // the row's surroundings
    (0x9709aa0, 0x9709db8, 0x019ae0190665e4ff), // the pile
    (0x96b28dc, 0x96b29c8, 0x4025d2343d02f745), // frees it
    (0xbdbac28, 0xbdbaed0, 0x55606e24c6174316), // whether to ask: the list's place and lock
    (0x223dcd0, 0x223e66c, 0x24e7c379f412fa6a), // asking, on the way
    (0x21f3718, 0x21f3850, 0x41f80132efa33354),
    (0x2854a78, 0x2854afc, 0x68931a07d8a02fd7), // the profile
    (0x700282c, 0x7002870, 0x4db19c8a036de3c1),
];

/// Hooked, then called.
const HOOKED: [Range; 7] = [ROW, FITS, BAR_BOX, ONE, FILL, GET_PEOPLE, STORED];
const USED: [Range; 25] = [ROW, FITS, BAR_BOX, ONE, FILL, GET_PEOPLE, STORED, PILE, ON_CLICK, NAMED, SESSION, CLIENT_REF, PEOPLE, LOCK_SLOW, UNLOCK_SLOW, USER, PICTURE,
    ASK, PROFILE, STRING, STYLE, facts::LOCK, facts::UNLOCK, facts::CHANNEL, facts::PERMISSIONS];

/// In a message: its id, and how many different reactions it has.
const MESSAGE_ID: usize = 0x1e8;
const KINDS: usize = 0xe0;
const LIST_OF_KINDS: u64 = 0xd8;
/// On the row's context: the view that draws it (its id and version), by which
/// Discord finds the session, in a chat and in a forum post's bar (in a chat
/// +0x30 is one too); and the row's surroundings. In those, the
/// session's name and the channel.
const VIEW: u64 = 0x68;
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
const MOST: usize = 3;
/// How many people Discord is asked for: one spare, for when one of them is blocked or takes the reaction back.
const ASKED: usize = MOST + 1;
/// Discord asks for three people. This is what `GET_PEOPLE` sends instead.
static PEOPLE_ASKED: AtomicU64 = AtomicU64::new(3);

const PICTURE_SIZE: f32 = 16.0;
/// Between the count and the pictures, and between those and "+5".
const GAP: f32 = 4.0;
/// How far each of Discord's pictures of that size lies on the next.
const PILE_OVERLAP: f32 = 3.0;

/// In a forum post's bar, in points: what Discord's rule takes for a reaction and for
/// everything else, and what everything else really needs (Follow, the link, "+2", margins).
const BAR_REACTION: f32 = 58.0;
const BAR_REST: f32 = 280.0;
const BAR_REST_TRUE: f32 = 210.0;
/// A reaction without pictures there and the gap after it: with one digit, and each further one.
const BAR_PLAIN: f32 = 52.0;
const BAR_DIGIT: f32 = 11.0;
/// A character of "+208".
const MORE_CHAR: f32 = 7.5;

const APART: Duration = Duration::from_millis(250);
const TOO_LONG: Duration = Duration::from_secs(10);
const MANY: usize = 4000;

/// Names for the bar's box, as long as Discord's "post-reactions-bar". Under its own name
/// Discord keeps where each reaction stood, also when one got wider.
const BAR_NAMES: [&str; 4] = ["vinny-reactions-1x", "vinny-reactions-2x", "vinny-reactions-3x", "vinny-reactions-4x"];
/// The one in use; 0: Discord's own.
static BAR_NAME: AtomicU64 = AtomicU64::new(0);
/// A post's bar was drawn since Vinny started.
static BAR_DRAWN: AtomicBool = AtomicBool::new(false);

const SEND: u64 = 1 << 11;
const SEND_IN_THREADS: u64 = 1 << 38;

/// Where a reaction is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Place { kinds: usize, app: u64, view: u64, name: [u64; 2], channel: u64 }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Reaction { /** The first half of its session's name: not the account's id. */ session: u64, message: u64, custom: Option<u64>, emoji: String, burst: bool }

impl Reaction {
    /// The emoji as Discord's list has it: the character, or `name:id`.
    fn key(&self) -> String {
        match self.custom { Some(id) => format!("{}:{id}", self.emoji), None => self.emoji.clone() }
    }
}

/// A reaction in a forum post's bar: its custom emoji's id or its character, whether it's a super reaction.
type Kind = (Option<u64>, String, bool);

/// How much a reaction in a forum post's bar has room for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Room { pictures: usize, more: bool }
const FREE: Room = Room { pictures: MOST, more: true };

#[derive(Clone, Debug, PartialEq, Eq)]
struct Face { user: u64, picture: String }

/// What Vinny knows about a reaction.
#[derive(Clone, Debug, Default, PartialEq)]
struct Known { place: Place, count: u32, faces: Vec<Face>, server: Option<u64>, writable: bool, /** Listed, but blocked: neither shown nor counted. */ hidden: u32, /** Looked at a second time for this count. */ again: bool, /** Its turn to be asked about came while Discord couldn't be. */ missed: bool }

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
static LIST_ONE_BEFORE: AtomicU64 = AtomicU64::new(0);
static LIST_DELIVER_BEFORE: AtomicU64 = AtomicU64::new(0);
static BAR_BOX_BEFORE: AtomicU64 = AtomicU64::new(0);
static GET_BEFORE: AtomicU64 = AtomicU64::new(0);
static STORED_BEFORE: AtomicU64 = AtomicU64::new(0);
static CARD_BEFORE: AtomicU64 = AtomicU64::new(0);
static PILL_BEFORE: AtomicU64 = AtomicU64::new(0);
static COUNT_BEFORE: AtomicU64 = AtomicU64::new(0);
static APP: AtomicU64 = AtomicU64::new(0);
static LOOKING: AtomicBool = AtomicBool::new(false);
static HERE: Location = Location::of(b"vinny/who_reacted.rs\0");

/// A card's reaction, how many chose it, and where.
type Shown = (Reaction, u32, Place);

thread_local! {
    /// The bar being drawn: its list, and each reaction's room.
    static BAR: RefCell<Option<(u64, HashMap<Kind, Room>)>> = const { RefCell::new(None) };
    /// The messages drawn in a bar.
    static ROOMS: RefCell<HashMap<u64, HashMap<Kind, Room>>> = RefCell::new(HashMap::new());
    static MESSAGES: RefCell<HashMap<u64, Place>> = RefCell::new(HashMap::new());
    /// The card whose reaction is being made; the reactions made, by their id's number; and the one being drawn.
    static IN_CARD: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static CARDS: RefCell<HashMap<u64, Shown>> = RefCell::new(HashMap::new());
    static IN_PILL: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static STORE: RefCell<Store> = RefCell::new(Store::default());
    /// The message whose reaction is being built.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

fn wanted() -> Option<ReactionFaces> { *WANTED.lock().unwrap_or_else(|e| e.into_inner()) }

/// What to show; at once, on what is on screen too.
pub fn set(faces: Option<ReactionFaces>) {
    let mut now = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    if *now == faces { return; }
    let again = others(*now, faces);
    *now = faces;
    drop(now);
    if again { look_again(); }
    PEOPLE_ASKED.store(if faces.is_some() { ASKED as u64 } else { 3 }, Ordering::Relaxed);
    let app = APP.load(Ordering::Relaxed);
    // Nothing was drawn yet: there is nothing to draw again.
    if app != 0 { redraw(app); }
}

/// Whether other people may be shown now. A setting changes by a stop and a start, and while it
/// is off nobody follows who is blocked: so after every start too.
fn others(before: Option<ReactionFaces>, now: Option<ReactionFaces>) -> bool {
    now.is_some() && before.map(|f| f.without_blocked) != now.map(|f| f.without_blocked)
}

/// Someone was blocked or unblocked.
pub fn blocked_changed() { if wanted().is_some_and(|w| w.without_blocked) { look_again(); } }

/// Looks at everything known again.
fn look_again() {
    if wanted().is_none() || APP.load(Ordering::Relaxed) == 0 { return; }
    on_main(Box::new(|| {
        STORE.with_borrow_mut(|s| s.look = s.known.keys().cloned().collect());
        look();
    }));
}

/// Draws all again after Vinny's pictures changed, and has bars place their reactions afresh.
/// That takes a second draw: in the first, Discord still places them by the widths before.
fn redraw(app: u64) {
    static AGAIN: AtomicBool = AtomicBool::new(false);
    fn draw(app: u64) {
        static TURN: AtomicU64 = AtomicU64::new(0);
        let turn = TURN.fetch_add(1, Ordering::Relaxed) as usize % BAR_NAMES.len();
        BAR_NAME.store(BAR_NAMES[turn].as_ptr() as u64, Ordering::Relaxed);
        crate::window_refresh::soon(app);
    }
    draw(app);
    if BAR_DRAWN.load(Ordering::Relaxed) && !AGAIN.swap(true, Ordering::Relaxed) {
        on_main_after(APART, Box::new(move || { AGAIN.store(false, Ordering::Relaxed); draw(app); }));
    }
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

/// How many of the people who reacted there are to show and to count, without `hidden` ones.
fn counted(known: &Known) -> u32 { known.count.saturating_sub(known.hidden) }

/// Who of the people who reacted stays, and how many don't.
fn without(ids: &[u64], blocked: &HashSet<u64>) -> (Vec<u64>, u32) {
    let kept: Vec<u64> = ids.iter().copied().filter(|id| !blocked.contains(id)).collect();
    let hidden = (ids.len() - kept.len()) as u32;
    (kept, hidden)
}

/// Shares the free room of a bar in which `fits` reactions fit among those with these counts:
/// pictures first, from the first reaction on, then "+5". The bar may be a little wider than
/// this goes by: Discord draws it again only when another number of reactions fits.
fn allot(counts: &[u32], fits: i64, zoom: f32) -> Vec<Room> {
    let plain = |count: u32| (BAR_PLAIN + BAR_DIGIT * (count.max(1).ilog10() as f32)) * zoom;
    let mut left = BAR_REST + BAR_REACTION * fits.max(0) as f32 - BAR_REST_TRUE - counts.iter().map(|&c| plain(c)).sum::<f32>();
    let mut take = |width: f32| { let fits = width * zoom <= left; if fits { left -= width * zoom; } fits };
    let mut rooms: Vec<Room> = counts.iter().map(|&count| Room {
        pictures: (1..=MOST.min(count as usize)).rev().find(|&n| take(GAP + PICTURE_SIZE + (n - 1) as f32 * (PICTURE_SIZE - PILE_OVERLAP))).unwrap_or(0),
        more: false,
    }).collect();
    for (room, &count) in rooms.iter_mut().zip(counts) {
        room.more = beyond(count, room.pictures).is_some_and(|text| take(GAP + MORE_CHAR * text.len() as f32));
    }
    rooms
}

/// How long to wait before asking again.
fn wait(last: Option<Instant>, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |l| APART.saturating_sub(now.saturating_duration_since(l)))
}

// ------------------------------------------------------------------ drawing

fn word_at(at: u64) -> Option<u64> { safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }

/// The reactions of a bar's list as they are drawn, normal ones before super ones, with their counts.
unsafe fn listed(list: u64, many: usize) -> Option<Vec<(Kind, u32)>> {
    let mut all = vec![];
    for i in 0..many as u64 {
        let entry = safe_read(list + i * 0x80, 0x80)?;
        let word = |at: usize| u64::from_le_bytes(entry[at..at + 8].try_into().unwrap());
        let half = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap());
        let custom = (word(0) & 1 == 1).then(|| word(8));
        let name = match custom {
            Some(_) => String::new(),
            None => String::from_utf8(safe_read(word(0x38) + 0x10, (word(0x40) as usize).min(200))?).ok()?,
        };
        let split = half(0x70) | half(0x74) | half(0x78) != 0;
        let normal = if split { half(0x70) } else { half(0x68).saturating_sub(half(0x6c)) };
        for (count, burst) in [(normal, false), (half(0x74).max(half(0x6c)), true)] {
            if count > 0 { all.push(((custom, name.clone(), burst), count)); }
        }
    }
    Some(all)
}

extern "C" fn bar(_: u64, regs: *const [u64; 9]) {
    BAR_DRAWN.store(true, Ordering::Relaxed);
    if wanted().is_none() { return; }
    unsafe {
        let [list, many, fits, ..] = *regs;
        safely(|| {
            let (zoom, _) = row::scales()?;
            let (kinds, counts): (Vec<Kind>, Vec<u32>) = listed(list, (many as i64).min(fits as i64).clamp(0, 100) as usize)?.into_iter().unzip();
            let rooms = kinds.into_iter().zip(allot(&counts, fits as i64, zoom)).collect();
            BAR.replace(Some((list, rooms)));
            Some(())
        });
    }
}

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
            let list = word_at(message + LIST_OF_KINDS)?;
            ROOMS.with_borrow_mut(|r| match BAR.take() {
                Some((of, rooms)) if of == list => {
                    if r.len() > MANY { r.clear(); }
                    r.insert(id, rooms);
                }
                _ => { r.remove(&id); }
            });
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
unsafe fn read(props: *const u8, message: u64, session: u64) -> Option<(Reaction, u32)> {
    let word = |at: usize| (props.add(at) as *const u64).read();
    let (name, len) = (word(PROPS_NAME) as *const u8, word(PROPS_NAME + 8) as usize);
    if name.is_null() || len == 0 || len > 200 { return None; }
    let name = std::str::from_utf8(std::slice::from_raw_parts(name, len)).ok()?;
    let custom = (word(0) & 1 == 1).then(|| word(8));
    let emoji = if custom.is_some() { name.trim_matches(':') } else { name }.to_string();
    let count = (props.add(PROPS_COUNT) as *const u32).read();
    Some((Reaction { session, message, custom, emoji, burst: props.add(PROPS_BURST).read() == 1 }, count))
}

/// What is ready for a reaction; looks after this draw if that may have changed.
fn ready(reaction: Reaction, count: u32, place: Place) -> Known {
    let (known, look) = STORE.with_borrow_mut(|s| {
        if s.known.len() > MANY { s.known.clear(); s.people.clear(); s.asked.clear(); }
        let new = !s.known.contains_key(&reaction);
        let known = s.known.entry(reaction.clone()).or_insert_with(|| Known { writable: true, ..Known::default() });
        // A forum post is drawn in its card and in its bar, by two views.
        let look = new || std::mem::take(&mut known.missed) || known.count != count || Place { view: place.view, ..known.place } != place;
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

pub(crate) unsafe fn styled(mut node: Node, set: impl FnOnce(crate::ui::Style)) -> Node {
    let style = f::<unsafe extern "C-unwind" fn(*mut u64) -> *mut u8>(STYLE)(&mut node.0);
    set(crate::ui::Style::at(style));
    node
}

/// A box over a picture that sends what the place it is in knows as Vinny's click.
type Over = unsafe fn(u64) -> u64;
unsafe fn over_in_chat(token: u64) -> u64 { f::<unsafe extern "C-unwind" fn(u64, *const [u64; 17]) -> u64>(ON_CLICK)(Node::new().0, &click(token)) }
unsafe fn over_in_list(token: u64) -> u64 { f::<unsafe extern "C-unwind" fn(u64, *const [u64; 12]) -> u64>(LIST_ON_CLICK)(Node::new().0, &list_click(token)) }

fn list_click(token: u64) -> [u64; 12] {
    let mut m = [0; 12];
    (m[0], m[1]) = (LIST_CLICK, token);
    m
}

unsafe fn faces(pill: u64, reaction: &Reaction, known: &Known, over: Option<Over>, room: Room) -> Option<u64> {
    let (zoom, scale) = row::scales()?;
    let colours = crate::theme::colours()?;
    let pictures = &known.faces[..known.faces.len().min(room.pictures)];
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
    if let Some(over) = over {
        for (i, p) in pictures.iter().enumerate() {
            let person = Person { name: known.place.name, server: known.server, user: p.user };
            let token = token(&person);
            STORE.with_borrow_mut(|s| s.people.insert(token, person));
            let left = i as f32 * (PICTURE_SIZE - PILE_OVERLAP);
            // The last one is seen whole; of the others, what the next leaves of it.
            let width = if i + 1 == pictures.len() { PICTURE_SIZE } else { PICTURE_SIZE - PILE_OVERLAP };
            let over = Node(over(token));
            whole = whole.child(styled(over, |s| { s.absolute().top(0.0).bottom(0.0).left(left * zoom).width(width * zoom); }));
        }
    }
    let mut pill = Node(pill).child(whole);
    if let Some(more) = beyond(counted(known), pictures.len()).filter(|_| room.more) {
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
        Some((reaction, known)) => {
            let kind = (reaction.custom, if reaction.custom.is_some() { String::new() } else { reaction.emoji.clone() }, reaction.burst);
            let room = ROOMS.with_borrow(|r| match r.get(&reaction.message) {
                Some(bar) => bar.get(&kind).copied().unwrap_or(Room { pictures: 0, more: false }),
                None => FREE,
            });
            let over = (wanted.clickable && crate::hover_bar::HOOKED.load(Ordering::Relaxed)).then_some(over_in_chat as Over);
            faces(pill, &reaction, &known, over, room).unwrap_or(pill)
        }
        None => pill,
    }
}

/// The reaction of a card's entry as its tooltip names it, and its count.
unsafe fn card_reaction(entry: u64, post: u64, session: u64) -> Option<(Reaction, u32)> {
    let bytes = safe_read(entry, 0x80)?;
    let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    let half = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    // 2: the card has none.
    if word(0) > 1 || word(0x38) == 0 { return None; }
    let name = String::from_utf8(safe_read(word(0x38) + 0x10, (word(0x40) as usize).min(200))?).ok()?;
    let custom = (word(0) == 1).then(|| word(8));
    let burst = half(0x74).max(half(0x6c));
    let split = half(0x70) | half(0x74) | half(0x78) != 0;
    let normal = if split { half(0x70) } else { half(0x68).saturating_sub(half(0x6c)) };
    let emoji = if custom.is_some() { name.trim_matches(':').to_string() } else { name };
    (!emoji.is_empty()).then_some((Reaction { session, message: post, custom, emoji, burst: burst > 0 }, normal + burst))
}

/// What Discord returns through x8.
#[repr(C)]
struct Words<const N: usize>([u64; N]);

type Card = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> Words<3>;
unsafe extern "C-unwind" fn card(card: u64, entry: u64, context: u64, window: u64, app: u64) -> Words<3> {
    let original: Card = std::mem::transmute(CARD_BEFORE.load(Ordering::Relaxed));
    let shown = wanted().and_then(|_| safely(|| {
        let post = word_at(card + CARD_POST)?;
        // Discord calls it here too, and has to have one.
        if word_at(entry)? > 1 { return None; }
        let session = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(IN_WINDOW)(window, app);
        if session == 0 { return None; }
        let name = [word_at(session + SESSION_ACCOUNT)?, f::<unsafe extern "C-unwind" fn(u64) -> u64>(NAME_END)(session + SESSION_CLIENT)];
        let (reaction, count) = card_reaction(entry, post, name[0])?;
        // The card has only this one; how many there are is known once the post was open.
        let kinds = MESSAGES.with_borrow(|m| m.get(&post).map_or(1, |p| p.kinds));
        APP.store(app, Ordering::Relaxed);
        Some((reaction, count, Place { kinds, app, view: word_at(context + CARD_VIEW)?, name, channel: post }))
    })).flatten();
    let before = IN_CARD.replace(shown);
    let made = original(card, entry, context, window, app);
    IN_CARD.replace(before);
    made
}

extern "C" fn made(_: u64, regs: *const [u64; 9]) {
    unsafe {
        let [id, _, _, count, ..] = *regs;
        // A card without reactions has a default one that counts none.
        if count as u32 == 0 { return; }
        safely(|| {
            let shown = IN_CARD.with_borrow(|c| c.clone())?;
            if word_at(id)? as u8 as u64 != ID_NUMBER { return None; }
            let number = word_at(id + 8)?;
            CARDS.with_borrow_mut(|c| {
                if c.len() > MANY { c.clear(); }
                c.insert(number, shown);
            });
            Some(())
        });
    }
}

type Pill = unsafe extern "C-unwind" fn(u64, u64, u64) -> Words<4>;
unsafe extern "C-unwind" fn pill(what: u64, window: u64, app: u64) -> Words<4> {
    let original: Pill = std::mem::transmute(PILL_BEFORE.load(Ordering::Relaxed));
    let shown = wanted().and_then(|_| safely(|| {
        if word_at(what + PILL_ID)? as u8 as u64 != ID_NUMBER { return None; }
        CARDS.with_borrow(|c| c.get(&word_at(what + PILL_ID + 8)?).cloned())
    })).flatten();
    let before = IN_PILL.replace(shown);
    let drawn = original(what, window, app);
    IN_PILL.replace(before);
    drawn
}

type Count = unsafe extern "C-unwind" fn(u64, u64) -> crate::ui::Div;
unsafe extern "C-unwind" fn count(into: u64, needs: u64) -> crate::ui::Div {
    let original: Count = std::mem::transmute(COUNT_BEFORE.load(Ordering::Relaxed));
    let mut whole = original(into, needs);
    let Some(wanted) = wanted() else { return whole };
    safely(|| {
        let (reaction, count, place) = IN_PILL.take()?;
        if !shown(&wanted, place.kinds, count, true) { return None; }
        let known = ready(reaction, count, place);
        if shown(&wanted, place.kinds, count, known.writable) { card_faces(&mut whole, &known, wanted.clickable)?; }
        Some(())
    });
    whole
}

/// [`faces`] with gpui's boxes.
unsafe fn card_faces(whole: &mut crate::ui::Div, known: &Known, clickable: bool) -> Option<()> {
    use crate::ui;
    let (zoom, _) = row::scales()?;
    let pictures = &known.faces[..known.faces.len().min(MOST)];
    if pictures.is_empty() { return None; }
    // The pill puts 6 points between its parts itself.
    let left = |i: usize| i as f32 * (PICTURE_SIZE - PILE_OVERLAP) * zoom;
    let size = PICTURE_SIZE * zoom;
    let mut pile = ui::div();
    ui::style(&mut pile).width_kept(left(pictures.len() - 1) + size).height(size);
    for (i, p) in pictures.iter().enumerate() { ui::add_round_picture(&mut pile, string(&p.picture), size, left(i), known.place.app); }
    if clickable {
        for (i, p) in pictures.iter().enumerate() {
            let person = Person { name: known.place.name, server: known.server, user: p.user };
            let token = token(&person);
            STORE.with_borrow_mut(|s| s.people.insert(token, person));
            let width = if i + 1 == pictures.len() { size } else { left(1) - left(0) };
            let mut over = ui::div();
            ui::style(&mut over).absolute().top(0.0).left(left(i)).size(width, size);
            // Else the press also reacts, or opens the post.
            ui::block_presses(&mut over);
            ui::on_press(&mut over, token);
            ui::add_div(&mut pile, over);
        }
    }
    ui::add_div(whole, pile);
    if let Some(more) = beyond(counted(known), pictures.len()) {
        let mut text = ui::div();
        ui::style(&mut text).text_size(12.0 * zoom).bold();
        ui::add_string(&mut text, string(&more));
        ui::add_div(whole, text);
    }
    Some(())
}

thread_local! {
    /// The session's name, the view and the app of the list being drawn.
    static IN_LIST: Cell<Option<([u64; 2], u64, u64)>> = const { Cell::new(None) };
}

extern "C" fn list_row(_: u64, regs: *const [u64; 9]) {
    IN_LIST.set(None);
    if wanted().is_none() { return; }
    unsafe {
        let context = (*regs)[3];
        safely(|| {
            let (app, view) = (word_at(context)?, word_at(context + 8)?);
            let session = f::<unsafe extern "C-unwind" fn(u32, u32, u64) -> u64>(SESSION)(view as u32, (view >> 32) as u32, app);
            if session == 0 { return None; }
            APP.store(app, Ordering::Relaxed);
            IN_LIST.set(Some(([word_at(session + SESSION_ACCOUNT)?, f::<unsafe extern "C-unwind" fn(u64) -> u64>(NAME_END)(session + SESSION_CLIENT)], view, app)));
            Some(())
        });
    }
}

/// A reaction of a list's card, 0x98 bytes: starts as a bar's entry, with other counts.
unsafe fn list_reaction(entry: u64, post: u64, session: u64) -> Option<(Reaction, u32)> {
    let bytes = safe_read(entry, 0x98)?;
    let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    let count = u32::from_le_bytes(bytes[0x88..0x8c].try_into().unwrap());
    // +0x8d: the forum's default one, which nobody used.
    if word(0) > 1 || word(0x38) == 0 || bytes[0x8d] != 0 || count == 0 { return None; }
    let name = String::from_utf8(safe_read(word(0x38) + 0x10, (word(0x40) as usize).min(200))?).ok()?;
    let custom = (word(0) == 1).then(|| word(8));
    let emoji = if custom.is_some() { name.trim_matches(':').to_string() } else { name };
    (!emoji.is_empty()).then_some((Reaction { session, message: post, custom, emoji, burst: bytes[0x8e] != 0 }, count))
}

type ListOne = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> u64;
unsafe extern "C-unwind" fn list_one(post: u64, entry: u64, a: u64, b: u64, app: u64) -> u64 {
    let original: ListOne = std::mem::transmute(LIST_ONE_BEFORE.load(Ordering::Relaxed));
    let pill = original(post, entry, a, b, app);
    let Some(wanted) = wanted() else { return pill };
    safely(|| {
        let (name, view, app) = IN_LIST.get()?;
        let (reaction, count) = list_reaction(entry, post, name[0])?;
        let kinds = MESSAGES.with_borrow(|m| m.get(&post).map_or(1, |p| p.kinds));
        if !shown(&wanted, kinds, count, true) { return None; }
        let known = ready(reaction.clone(), count, Place { kinds, app, view, name, channel: post });
        if !shown(&wanted, kinds, count, known.writable) { return None; }
        faces(pill, &reaction, &known, wanted.clickable.then_some(over_in_list as Over), FREE)
    }).flatten().unwrap_or(pill)
}

/// The token of Vinny's click, if this message is one. `message`: an `Rc<dyn Any>`.
unsafe fn list_clicked(message: *const u64) -> Option<u64> {
    let data = safe_read(message.read(), 0x20)?;
    let word = |at: usize| u64::from_le_bytes(data[at..at + 8].try_into().unwrap());
    (word(0x10) == LIST_CLICK).then(|| word(0x18))
}

type Deliver = unsafe extern "C-unwind" fn(u64, u64, u64, *const u64);
unsafe extern "C-unwind" fn list_deliver(window: u64, app: u64, handler: u64, message: *const u64) {
    if let Some(token) = list_clicked(message) {
        safely(|| clicked(token, app));
        return;
    }
    let original: Deliver = std::mem::transmute(LIST_DELIVER_BEFORE.load(Ordering::Relaxed));
    original(window, app, handler, message)
}

/// Whether a press is on a picture in a card.
pub fn owns(token: u64) -> bool { STORE.with_borrow(|s| s.people.contains_key(&token)) }

/// Opens someone's profile at the mouse, in the session called `name`. False: Discord can't.
pub(crate) unsafe fn open_profile(name: [u64; 2], app: u64, server: Option<u64>, user: u64) -> bool {
    #[repr(C)]
    struct Who { in_server: u64, server: u64, user: u64, at: [u32; 6] }
    let who = Who { in_server: server.is_some() as u64, server: server.unwrap_or(0), user, at: [0; 6] };
    f::<unsafe extern "C-unwind" fn(u64, u64, u64, *const Who) -> u32>(PROFILE)(name[0], name[1], app, &who) & 1 == 1
}

/// A picture was clicked.
pub fn clicked(token: u64, app: u64) {
    let Some(p) = STORE.with_borrow(|s| s.people.get(&token).copied()) else { return };
    crate::log(if unsafe { open_profile(p.name, app, p.server, p.user) } { "WhoReacted: opened a profile" } else { "WhoReacted: Discord has no window for that profile" });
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
    let known = ids.iter().copied().filter(|id| user(cache + USERS, id) != 0).take(ASKED).collect();
    Some((server, writable, known))
}

pub(crate) unsafe fn picture(client: u64, server: Option<u64>, user: u64) -> Option<String> {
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

/// Whom the account of a client's slot has blocked; nobody while its account isn't known.
fn blocked_by(client: u64, account_of: impl Fn(u64) -> Option<u64>) -> HashSet<u64> {
    account_of(crate::gateway::client_key(client)).map(crate::friends::blocked).unwrap_or_default()
}

/// Looks at the reactions just drawn, on the main thread outside any draw.
fn look() {
    let Some(wanted) = wanted() else { return };
    let (mut changed, mut later) = (0, vec![]);
    for reaction in STORE.with_borrow_mut(|s| std::mem::take(&mut s.look)) {
        let Some(known) = STORE.with_borrow(|s| s.known.get(&reaction).cloned()) else { continue };
        let Some((_, client)) = (unsafe { client(&known.place) }) else { continue };
        let ids = unsafe { people(client, &reaction) };
        let blocked = if wanted.without_blocked { blocked_by(client, crate::gateway::account_of) } else { HashSet::new() };
        let (kept, hidden) = without(ids.as_deref().unwrap_or(&[]), &blocked);
        let Some((server, writable, there)) = (unsafe { cached(client, known.place.channel, &kept) }) else { continue };
        let faces: Vec<Face> = there.iter().filter_map(|&user| Some(Face { user, picture: unsafe { picture(client, server, user) }? })).collect();
        if ids.is_none() && shown(&wanted, known.place.kinds, known.count, writable) { ask(&reaction); }
        STORE.with_borrow_mut(|s| if let Some(k) = s.known.get_mut(&reaction) {
            if (&k.faces, k.writable, k.server, k.hidden) != (&faces, writable, server, hidden) { changed += 1; }
            // Discord may count a reaction a moment before it lists the person.
            if ids.is_some() && faces.len() + (hidden as usize) < MOST.min(k.count as usize) && !std::mem::replace(&mut k.again, true) { later.push(reaction.clone()); }
            (k.faces, k.writable, k.server, k.hidden) = (faces, writable, server, hidden);
        });
    }
    if !later.is_empty() {
        on_main_after(APART, Box::new(move || { STORE.with_borrow_mut(|s| s.look.extend(later)); look(); }));
    }
    if changed > 0 { redraw(APP.load(Ordering::Relaxed)); }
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
            if wanted().is_none() || !unsafe { send(&reaction, &place) } {
                // Its view is gone, or the plugin is off: asked about when it is drawn again.
                STORE.with_borrow_mut(|s| {
                    (s.asking, _) = (None, s.asked.remove(&reaction));
                    if let Some(k) = s.known.get_mut(&reaction) { k.missed = true; }
                });
            }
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

/// In place of [`BAR_BOX`]: the same under [`BAR_NAME`], once there is one.
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C-unwind" fn bar_box() {
    std::arch::naked_asm!(
        "adrp x16, {name}@PAGE",
        "ldr x16, [x16, {name}@PAGEOFF]",
        "cbz x16, 2f",
        "cmp x1, #18",
        "csel x0, x16, x0, eq",
        "2:",
        "adrp x16, {original}@PAGE",
        "ldr x16, [x16, {original}@PAGEOFF]",
        "br x16",
        name = sym BAR_NAME,
        original = sym BAR_BOX_BEFORE,
    )
}
#[cfg(not(target_arch = "aarch64"))]
unsafe extern "C-unwind" fn bar_box() {}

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
        (BAR_BOX, bar_box as *const () as usize, &BAR_BOX_BEFORE), (GET_PEOPLE, get_people as *const () as usize, &GET_BEFORE), (STORED, store as *const () as usize, &STORED_BEFORE)];
    for range in HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    unsafe {
        std::mem::forget(vinny_hook::inline::probe(at(ROW), 0, row)?);
        std::mem::forget(vinny_hook::inline::probe(at(FITS), 0, bar)?);
        for (range, ours, before) in hooks {
            let hook = vinny_hook::inline::install(at(range), ours)?;
            before.store(hook.original as u64, Ordering::Relaxed);
            std::mem::forget(hook);
        }
    }
    Ok(())
}

/// The cards in a forum's list. Apart from [`install`]: without this the messages still have pictures.
pub fn install_cards(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::ui::prepare(m, slide) { return Err("Discord's UI builders differ on this build".into()); }
    row::prepare(m, slide, &[&CARD_HOOKED[..], &CARD_USED[..], &CARD_RELIED[..]].concat())?;
    for range in CARD_HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    let hooks = [(COUNT, count as *const () as usize, &COUNT_BEFORE), (PILL, pill as *const () as usize, &PILL_BEFORE), (CARD, card as *const () as usize, &CARD_BEFORE)];
    unsafe {
        std::mem::forget(vinny_hook::inline::probe(at(MADE), 0, made)?);
        for (range, ours, before) in hooks {
            let hook = vinny_hook::inline::install(at(range), ours)?;
            before.store(hook.original as u64, Ordering::Relaxed);
            std::mem::forget(hook);
        }
    }
    Ok(())
}

/// The cards of forums shown as a list.
pub fn install_list(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[&LIST_HOOKED[..], &LIST_RELIED[..], &[NAME_END]].concat())?;
    for range in LIST_HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    // Catches the clicks before there can be any.
    let hooks = [(LIST_DELIVER, list_deliver as *const () as usize, &LIST_DELIVER_BEFORE), (LIST_ONE, list_one as *const () as usize, &LIST_ONE_BEFORE)];
    unsafe {
        for (range, ours, before) in hooks {
            let hook = vinny_hook::inline::install(at(range), ours)?;
            before.store(hook.original as u64, Ordering::Relaxed);
            std::mem::forget(hook);
        }
        std::mem::forget(vinny_hook::inline::probe(at(LIST_ROW), 0, list_row)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reaction(custom: Option<u64>, emoji: &str) -> Reaction { Reaction { session: 1, message: 2, custom, emoji: emoji.into(), burst: false } }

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
    fn a_forum_posts_bar_keeps_its_one_line() {
        let room = |pictures, more| Room { pictures, more };
        // Four fit: 302 points without the rest, 230 of them taken by the reactions.
        assert_eq!(allot(&[211, 2, 1, 1], 4, 1.0), [room(3, false), room(1, false), room(0, false), room(0, false)]);
        assert_eq!(allot(&[211, 2, 1, 1], 12, 1.0), [room(3, true), room(2, false), room(1, false), room(1, false)], "a wide one has room for all");
        assert_eq!(allot(&[3, 1], 2, 1.0), [room(3, false), room(1, false)], "a smaller one still gets what is left");
        assert_eq!(allot(&[5, 5, 5], -2, 1.0), [room(0, false); 3], "no room at all");
        assert_eq!(allot(&[], 3, 1.0), []);
        // Whatever the counts, the width and the zoom, it never takes more than there is.
        for fits in 0..20 { for count in [1, 9, 10, 212, 2122, 99999] { for zoom in [0.5, 1.0, 1.5, 2.0] {
            let counts = vec![count; fits as usize];
            let used: f32 = allot(&counts, fits, zoom).iter().map(|r| {
                let pictures = if r.pictures == 0 { 0.0 } else { GAP + PICTURE_SIZE + (r.pictures - 1) as f32 * (PICTURE_SIZE - PILE_OVERLAP) };
                (pictures + if r.more { GAP + MORE_CHAR * beyond(count, r.pictures).unwrap().len() as f32 } else { 0.0 }) * zoom
            }).sum();
            let plain = (BAR_PLAIN + BAR_DIGIT * count.ilog10() as f32) * zoom * fits as f32;
            assert!(used <= (BAR_REST - BAR_REST_TRUE + BAR_REACTION * fits as f32 - plain).max(0.0) + 0.01, "{fits} {count} {zoom}");
        } } }
    }

    #[test]
    fn a_bars_list_is_read_as_it_is_drawn() {
        let mut thumb = [0u64; 4];
        thumb[2] = u64::from_le_bytes(*b"\xf0\x9f\x91\x8d\0\0\0\0");
        let mut list = [[0u64; 16]; 3];
        // A character with 7 normal ones and 2 super ones; a custom one with only the total; a super one only.
        (list[0][7], list[0][8], list[0][13], list[0][14]) = (thumb.as_ptr() as u64, 4, 2 << 32 | 9, 2 << 32 | 7);
        (list[1][0], list[1][1], list[1][13]) = (1, 42, 3);
        (list[2][0], list[2][1], list[2][13], list[2][14]) = (1, 43, 1 << 32 | 1, 1 << 32);
        let got = unsafe { listed(list.as_ptr() as u64, 3) }.unwrap();
        assert_eq!(got, [((None, "👍".into(), false), 7), ((None, "👍".into(), true), 2), ((Some(42), "".into(), false), 3), ((Some(43), "".into(), true), 1)]);
    }

    #[test]
    fn a_cards_reaction_is_read_from_its_entry() {
        let mut name = [0u64; 3];
        name[2] = u64::from_le_bytes(*b"blob\0\0\0\0");
        let mut entry = [0u64; 16];
        (entry[0], entry[1], entry[7], entry[8], entry[13]) = (1, 42, name.as_ptr() as u64, 4, 92);
        let of = |e: &[u64; 16]| unsafe { card_reaction(e.as_ptr() as u64, 2, 1) };
        assert_eq!(of(&entry), Some((reaction(Some(42), "blob"), 92)));
        (entry[13], entry[14]) = (2 << 32 | 9, 2 << 32 | 7);
        assert_eq!(of(&entry), Some((Reaction { burst: true, ..reaction(Some(42), "blob") }, 9)), "with super ones it is a super one, and counts both");
        entry[0] = 2;
        assert_eq!(of(&entry), None, "a card without a reaction");
    }

    #[test]
    fn blocked_people_are_neither_shown_nor_counted() {
        assert_eq!(without(&[1, 2, 3], &HashSet::from([2, 9])), (vec![1, 3], 1));
        assert_eq!(without(&[1, 2], &HashSet::new()), (vec![1, 2], 0));
        let known = Known { count: 3, hidden: 1, ..Known::default() };
        assert_eq!(beyond(counted(&known), 2), None, "two pictures, and nothing that tells of the third");
        assert_eq!(beyond(counted(&Known { count: 9, ..known }), 3).as_deref(), Some("+5"));
    }

    #[test]
    fn blocked_people_are_those_of_the_sessions_account() {
        let (session, account, other) = (1, 9_200_001, 9_200_002);
        for (me, who) in [(account, 7), (other, 8)] {
            crate::friends::seen("READY", &format!(r#"{{"user":{{"id":"{me}"}},"relationships":[{{"id":"{who}","type":2}}]}}"#), None);
        }
        // A client's slot holds its `Arc`, by which the gateway knows the account.
        let slots = [0xa0u64, 0xb0, 0xc0];
        let known = |key| [(0xa0, account), (0xb0, other)].into_iter().find(|a| a.0 == key).map(|a| a.1);
        let of = |slot: &u64| blocked_by(slot as *const u64 as u64, known);
        assert_eq!(of(&slots[0]), HashSet::from([7]));
        assert_eq!(of(&slots[1]), HashSet::from([8]), "the other account has its own");
        assert!(of(&slots[2]).is_empty(), "its READY hasn't come yet");
        assert!(crate::friends::blocked(session).is_empty(), "a session's number is no account");
    }

    #[test]
    fn hide_blocked_people_works_both_ways_at_once() {
        let shown = Some(ReactionFaces::default());
        let hidden = Some(ReactionFaces { without_blocked: true, ..ReactionFaces::default() });
        assert!(others(shown, hidden) && others(hidden, shown));
        // As a setting really changes: off, then on with the new one.
        assert!(!others(hidden, None) && others(None, shown) && others(None, hidden));
        let clickable = Some(ReactionFaces { clickable: true, ..ReactionFaces::default() });
        assert!(!others(shown, clickable), "another setting shows the same people");
    }

    #[test]
    fn the_settings_decide_where_pictures_stand() {
        let w = ReactionFaces { clickable: true, reactions: 8, reactors: 0, writable_only: false, without_blocked: false };
        assert!(shown(&w, 8, 5000, false));
        assert!(!shown(&w, 9, 1, true), "too many different reactions");
        assert!(crosses(&w, 8, 9) && crosses(&w, 9, 8) && !crosses(&w, 7, 8) && !crosses(&w, 9, 10));
        let few = ReactionFaces { reactors: 5, ..w };
        assert!(shown(&few, 1, 5, true) && !shown(&few, 1, 6, true));
        let writable = ReactionFaces { writable_only: true, ..w };
        assert!(shown(&writable, 1, 1, true) && !shown(&writable, 1, 1, false));
    }

    #[test]
    fn a_lists_reaction_is_read() {
        let name = [[1u64, 1], [u64::from_le_bytes(*b":blob:\0\0"), 0]].concat();
        let mut entry = [0u64; 0x98 / 8];
        (entry[0], entry[1], entry[7], entry[8], entry[0x11]) = (1, 42, name.as_ptr() as u64, 6, 92);
        let read = |e: &[u64; 0x98 / 8]| unsafe { list_reaction(e.as_ptr() as u64, 2, 1) };
        assert_eq!(read(&entry), Some((reaction(Some(42), "blob"), 92)));
        entry[0x11] = 92 | 1 << 48;
        assert!(read(&entry).unwrap().0.burst);
        entry[0x11] = 92 | 1 << 40;
        assert_eq!(read(&entry), None, "the default one, not used yet");
        entry[0x11] = 0;
        assert_eq!(read(&entry), None);
        (entry[0], entry[0x11]) = (2, 92);
        assert_eq!(read(&entry), None, "no emoji");
    }

    #[test]
    fn only_vinnys_click_is_caught_in_a_list() {
        let mut rc = [1u64, 1, LIST_CLICK, 7, 0];
        let fat = |rc: &[u64; 5]| [rc.as_ptr() as u64, 0];
        assert_eq!(unsafe { list_clicked(fat(&rc).as_ptr()) }, Some(7));
        for discords in [0, 1, 2, 9] {
            rc[2] = discords;
            assert_eq!(unsafe { list_clicked(fat(&rc).as_ptr()) }, None);
        }
        assert_eq!(list_click(7)[..3], [LIST_CLICK, 7, 0]);
    }

    #[test]
    fn the_bars_names_are_as_long_as_discords() {
        for name in BAR_NAMES { assert_eq!(name.len(), "post-reactions-bar".len()); }
        assert_eq!("post-reactions-bar".len(), 18);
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
    fn a_reaction_whose_turn_was_missed_is_asked_about_when_drawn_again() {
        let r = reaction(None, "👍");
        ready(r.clone(), 1, Place::default());
        STORE.with_borrow_mut(|s| s.look.clear());
        ask(&r);
        // The plugin is off here, so nothing is sent.
        next();
        STORE.with_borrow(|s| assert!(s.queue.is_empty() && s.asked.is_empty() && s.asking.is_none()));
        ready(r.clone(), 1, Place::default());
        STORE.with_borrow(|s| assert_eq!(s.look, [r.clone()]));
        ready(r.clone(), 1, Place::default());
        STORE.with_borrow(|s| assert_eq!(s.look.len(), 1, "once"));
    }

    #[test]
    fn a_click_names_its_person() {
        let p = Person { name: [1, 2], server: Some(3), user: 4 };
        assert_eq!(token(&p), token(&p.clone()));
        assert_ne!(token(&p), token(&Person { server: None, ..p }));
        assert_eq!(click(9)[..4], [171, 0x8000_0000_0000_003e, 9, crate::hover_bar::FACE_KIND as u64]);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in USED.into_iter().chain(RELIED).chain(CARD_HOOKED).chain(CARD_USED).chain(CARD_RELIED).chain(LIST_HOOKED).chain(LIST_RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKED.into_iter().chain(CARD_HOOKED).chain(LIST_HOOKED) { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
