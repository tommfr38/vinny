//! ReviewDB's "User Reviews" card on a profile: Vencord's `renderProfileComponent`.
//!
//! Research: `vault/Research/ReviewDB - Card.md`.
//!
//! Stable 2.0.102170 [V]. Discord draws the user popout, the bot popout and the profile beside a
//! DM with one function, [`BODY`]. Between a profile's bio and its roles it draws a list of blocks,
//! which [`BLOCKS`] makes: the widgets, then what the user is doing, a bot's commands, the
//! wishlist. Vinny puts the card in right after the widgets.
//!
//! The card looks as Discord's own for a game its widgets show: a title, and small pictures of
//! which the last can say how many more there are.
//!
//! ShowConnections' row (`connections.rs`) goes in with the same hooks, right before the card, as
//! with both of Vencord's. Either works without the other.
//!
//! No name or id is logged (D15).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vinny::plugins::review_db::{Subject, Summary};
use vinny_hook::inline::safe_read;

use crate::composer::themed;
use crate::emoji_facts::{shared_text, word, Location, Lock, Locked, Unlock, LOCK, UNLOCK};
use crate::message_row::{self as row, f, Range};
use crate::settings_page::Element;
use crate::translation_row::{string, STRING};
use crate::ui::{self, Color, Div};
use crate::who_reacted::USER;

/// `(view, &profile, window, cx) -> Option<element>`: a profile's part under the names. Replaced.
const BODY: Range = (0xcc59e8, 0xccca0c, 0xcfa46d11f48bc09c);
/// `(parts) -> Vec<element>`: the blocks after the bio; the parts are moved in. Only [`BODY`]
/// calls it. Replaced.
const BLOCKS: Range = (0xf53958, 0xf53a70, 0xcfaa9b10729b2065);
/// What [`BLOCKS`] stands on: the order of the parts, and how many there are at least.
const ORDER: Range = (0xdaca28, 0xdacbe4, 0x57aac2b99683eb12);
const AT_LEAST: Range = (0xf7a1a0, 0xf7a32c, 0x55f809d2627077ca);
/// `(&Vec<element>, how many more)`: makes room.
const GROW: Range = (0x203ca3c, 0x203ca64, 0xc47b9dadf4b19a49);
/// `(colours, name, its length) -> &colour`.
const LOOKUP: Range = (0xa733698, 0xa73d55c, 0x88409c551c4789b0);
/// `(app) -> &theme`: the one in use.
const ACTIVE: Range = (0xa182034, 0xa1822f4, 0x4ebf64fd7eacc1a6);

const CALLED: [Range; 9] = [ORDER, AT_LEAST, GROW, LOOKUP, ACTIVE, LOCK, UNLOCK, USER, STRING];

/// In a profile's view: whose it is, the user it was opened with, the account's own panel it is a
/// part of (0: none), and where it is.
const VIEW_USER: u64 = 0x2630;
const VIEW_GIVEN: u64 = 0x8d0;
const VIEW_PANEL: u64 = 0x2bd0;
const VIEW_PLACE: u64 = 0x2c41;
const POPOUT: u8 = 0;
const SIDEBAR: u8 = 2;
/// In what [`BODY`] draws from: the profile's own colours, and `&client`.
const COLOURS: u64 = 0xc0;
const CLIENT: u64 = 0x7d8;
const CLIENT_CACHE: u64 = 0x7d8;
const USERS: u64 = 0x3a90;
/// In a user's record: 2 where there is none, and the username.
const NO_USER: u64 = 2;
const USERNAME: u64 = 0x18;
const LONGEST_NAME: u64 = 1 << 10;
/// In the parts: the block above the widgets (only beside a DM) and the widgets. Each is a state
/// (1: not used up), then the element (first word 0: none).
const NOTICE: usize = 0xa0;
const WIDGETS: usize = 0xc8;
/// The states of the chain's inner halves; 2: that half is gone, with all before it.
const HALVES: [usize; 4] = [0x28, 0x50, 0x78, 0xa0];
const PARTS: usize = 0xf0;
/// In a theme: 1 where Discord gives such cards a border.
const THEME_BORDER: u64 = 0xb8;

static HERE: Location = Location::of(b"vinny/review_card.rs\0");
static BODY_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BLOCKS_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// Discord's App once a card was drawn, for the redraw when its reviews come in.
static APP: AtomicU64 = AtomicU64::new(0);

/// A gpui `Vec<AnyElement>`.
#[repr(C)]
struct Elements { room: u64, at: *mut Element, len: usize }

type BodyFn = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Element;
type BlocksFn = unsafe extern "C-unwind" fn(*const u8) -> Elements;

/// The profile being drawn.
#[derive(Clone, Copy)]
pub(crate) struct Profile { pub view: u64, data: u64, pub app: u64, pub sidebar: bool }

thread_local! {
    static NOW: Cell<Option<Profile>> = const { Cell::new(None) };
    static DRAWN: RefCell<Drawn> = const { RefCell::new(Drawn { users: VecDeque::new(), gone: 0 }) };
}

/// The users whose cards were drawn last, for the click: an action only holds a small number.
struct Drawn { users: VecDeque<(u64, String)>, gone: u64 }
/// More than there can be profiles on screen.
const KEEP: usize = 16;

impl Drawn {
    /// The number of `user`'s card. `name` is only asked for a card that has none yet.
    fn number(&mut self, user: u64, name: impl FnOnce() -> String) -> u64 {
        if let Some(i) = self.users.iter().position(|(u, _)| *u == user) { return self.gone + i as u64; }
        if self.users.len() == KEEP { self.users.pop_front(); self.gone += 1; }
        self.users.push_back((user, name()));
        self.gone + self.users.len() as u64 - 1
    }
    fn of(&self, action: u64) -> Option<&(u64, String)> {
        // Numbers go round after 65536 cards.
        let i = (action as u16).wrapping_sub(self.gone as u16);
        self.users.get(i as usize)
    }
}

const PRESSED: u64 = 0x5244_4243_0000_0000;
pub fn owns(action: u64) -> bool { action & !0xffff == PRESSED }

/// The card was clicked: the popup with the user's reviews.
pub fn clicked(action: u64, window: u64, app: u64) {
    if !matches!(crate::overlay::pressed_with(), crate::overlay::Button::Left { .. }) { return; }
    let Some((id, name)) = DRAWN.with_borrow(|d| d.of(action).cloned()) else { return };
    if opted_out(&crate::review_api::summary(id)) { return; }
    crate::review_dialog::open(window, app, Subject { id, name, server: false });
}

/// Whether ReviewDB runs. Profiles on screen follow at once.
pub fn follow(running: bool) {
    if RUNNING.swap(running, Ordering::Relaxed) != running { redraw(); }
}

/// Draws the windows again, if a card was drawn since the last time.
fn redraw() { crate::window_refresh::soon(APP.swap(0, Ordering::Relaxed)); }

// ------------------------------------------------------------------ what it shows

/// One of the pictures. `more`: darkened, with this many further reviews.
#[derive(Debug, PartialEq)]
struct Face { address: String, more: Option<u64> }

/// The card's right side.
#[derive(Debug, PartialEq)]
enum Side { Words(&'static str), Faces(Vec<Face>) }

const FACES: usize = 4;

fn opted_out(summary: &Summary) -> bool { matches!(summary, Summary::Ready(page) if page.opted_out) }

/// As Vencord, which shows "No reviews yet" while it waits and when ReviewDB can't be reached.
fn side(summary: &Summary) -> Side {
    let Summary::Ready(page) = summary else { return Side::Words("No reviews yet") };
    if page.count == 0 { return Side::Words(if page.opted_out { "User opted out" } else { "No reviews yet" }); }
    // Id 0 is ReviewDB's own note, not a review.
    Side::Faces(page.reviews.iter().filter(|r| r.id != 0).take(FACES).enumerate().map(|(i, r)| Face {
        address: r.author.picture.clone().filter(|p| crate::review_dialog::is_link(p)).unwrap_or_else(|| default_picture(r.author.discord)),
        more: (i == FACES - 1 && page.count > FACES as u64).then(|| page.count - (FACES as u64 - 1)),
    }).collect())
}

fn default_picture(user: u64) -> String { format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6) }

/// Whether a profile gets the card, and if so whether it is the one beside a DM. The account's
/// own panel, the previews in the settings and the full profile get none.
fn place(place: u8, panel: u32) -> Option<bool> {
    match place { _ if panel != 0 => None, POPOUT => Some(false), SIDEBAR => Some(true), _ => None }
}

/// How many blocks come before the card.
fn before(parts: &[u8; PARTS]) -> usize {
    let word = |at: usize| u64::from_le_bytes(parts[at..at + 8].try_into().unwrap());
    if HALVES.iter().any(|&at| word(at) == 2) { return 0; }
    [NOTICE, WIDGETS].iter().filter(|&&at| word(at) == 1 && word(at + 8) != 0).count()
}

/// The table in Discord's reference to a theme's colours.
fn table(tag: u64, at: u64) -> Option<u64> {
    if at < 0x1000 { return None; }
    // Built in; counted, after a header; one of its own, after the counts.
    match tag { 0 => Some(at), 1 => Some(at + 0x70), 2 => Some(at + 0x10), _ => None }
}

// ------------------------------------------------------------------ Discord's side

fn original<T: Copy>(of: &AtomicU64) -> T {
    const { assert!(std::mem::size_of::<T>() == 8) };
    let at = of.load(Ordering::Relaxed);
    unsafe { std::mem::transmute_copy(&at) }
}

/// In place of [`BODY`].
unsafe extern "C-unwind" fn body(view: u64, data: u64, window: u64, cx: u64) -> Element { unsafe {
    let before: BodyFn = original(&BODY_ORIGINAL);
    // PermissionsViewer's button is in the roles this makes.
    let theirs = |view: u64, data, window, cx| crate::member_permissions::in_view(view, || before(view, data, window, cx));
    if !(RUNNING.load(Ordering::Relaxed) || crate::connections::on()) || !ui::enabled() { return theirs(view, data, window, cx); }
    struct Done;
    impl Drop for Done { fn drop(&mut self) { NOW.set(None) } }
    let _done = Done;
    NOW.set(place(*((view + VIEW_PLACE) as *const u8), *((view + VIEW_PANEL) as *const u32))
        .map(|sidebar| Profile { view, data, app: *(cx as *const u64), sidebar }));
    theirs(view, data, window, cx)
} }

/// In place of [`BLOCKS`].
unsafe extern "C-unwind" fn blocks(parts: *const u8) -> Elements { unsafe {
    let theirs: BlocksFn = original(&BLOCKS_ORIGINAL);
    let Some(profile) = NOW.take() else { return theirs(parts) };
    // Discord's function uses the parts up.
    let at = before(&*(parts as *const [u8; PARTS]));
    let mut list = theirs(parts);
    // Each at the same place, so the last one comes first.
    let ours: [(bool, unsafe fn(&Profile) -> Option<Element>); 2] =
        [(RUNNING.load(Ordering::Relaxed), card), (crate::connections::on(), crate::connections::icons)];
    for (_, draw) in ours.into_iter().filter(|(on, _)| *on) {
        match catch_unwind(AssertUnwindSafe(|| draw(&profile))) {
            Ok(Some(drawn)) => put(&mut list, at, drawn, f(GROW)),
            Ok(None) => {}
            Err(_) => {
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| crate::log("profiles: ReviewDB's or ShowConnections' part failed; it isn't drawn"));
            }
        }
    }
    list
} }

/// Puts `card` in as number `at`.
unsafe fn put(list: &mut Elements, at: usize, card: Element, grow: unsafe extern "C-unwind" fn(*mut Elements, usize)) { unsafe {
    grow(list, 1);
    let at = at.min(list.len);
    let place = list.at.add(at);
    std::ptr::copy(place, place.add(1), list.len - at);
    place.write(card);
    list.len += 1;
} }

fn read(at: u64) -> Option<u64> { safe_read(at, 8).and_then(|b| word(&b, 0)) }

/// The username in a user's record.
fn username(record: u64) -> Option<String> {
    let r = safe_read(record, 0x28)?;
    if word(&r, 0)? == NO_USER { return None; }
    shared_text(word(&r, USERNAME as usize)?, word(&r, USERNAME as usize + 8)?, LONGEST_NAME)
}

/// The name for the popup's title: what the client knows, else what the profile was opened with.
unsafe fn name(p: &Profile, user: u64) -> String { unsafe {
    let known = || {
        let cache = read(read(p.data + CLIENT)?.checked_add(CLIENT_CACHE)?).filter(|c| *c != 0)?;
        // Discord reads the cache in here the same way, also while it holds the lock for reading.
        let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
        let user = f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(locked.cache() + USERS, &user);
        if user == 0 { None } else { username(user) }
    };
    known().or_else(|| username(p.view + VIEW_GIVEN)).unwrap_or_else(|| "Unknown user".into())
} }

// ------------------------------------------------------------------ drawing

pub(crate) const WHITE: Color = Color(0.0, 0.0, 1.0, 1.0);
const BOX: Color = Color(0.0, 0.0, 1.0, 0.06);
const BOX_HOVER: Color = Color(0.0, 0.0, 1.0, 0.1);
const LINE: Color = Color(0.0, 0.0, 1.0, 0.12);
/// Over the last picture, and its "+N": the card Discord has for games.
const SHADE: Color = Color(0.0, 0.0, 0.0, 0.6);
const MORE: Color = Color(240.0 / 360.0, 0.05, 0.88, 1.0);

/// In pixels, of the same card.
const PADDING: f32 = 8.0;
const ROUND: f32 = 8.0;
const PICTURE: f32 = 24.0;
const GAP: f32 = 4.0;
/// Vencord's `text-xs` and, beside a DM, `text-sm`.
const SMALL: f32 = 12.0;
const LARGER: f32 = 14.0;
/// Vencord's `.vc-rdb-profile-popout-disabled`.
const DIMMED: f32 = 0.4;

/// `name` in the colours the profile is drawn with, which a Nitro profile theme changes.
pub(crate) unsafe fn colour(p: &Profile, name: &str, fallback: Color) -> Color { unsafe {
    let own = || {
        let table = table(read(p.data + COLOURS)?, read(p.data + COLOURS + 8)?)?;
        let at = f::<unsafe extern "C-unwind" fn(u64, *const u8, usize) -> u64>(LOOKUP)(table, name.as_ptr(), name.len());
        let c = crate::colours::Hsla::from_rgba(u32::from_ne_bytes(safe_read(at, 4)?.try_into().ok()?));
        Some(Color(c.h, c.s, c.l, c.a))
    };
    own().unwrap_or_else(|| themed(name, fallback))
} }

unsafe fn card(p: &Profile) -> Option<Element> { unsafe {
    let user = read(p.view + VIEW_USER)?;
    let (zoom, _) = row::scales()?;
    APP.store(p.app, Ordering::Relaxed);
    let summary = crate::review_api::summary(user);
    let size = if p.sidebar { LARGER } else { SMALL } * zoom;
    let text = colour(p, "text-default", WHITE);

    let mut line = ui::div();
    ui::style(&mut line).flex_row().center().space_between().height(PICTURE * zoom);
    let mut title = ui::div();
    ui::style(&mut title).text_size(size).text_color(text).medium();
    ui::add_text(&mut title, "User Reviews");
    ui::add_div(&mut line, title);
    match side(&summary) {
        Side::Words(words) => {
            let mut right = ui::div();
            ui::style(&mut right).text_size(size).text_color(text);
            ui::add_text(&mut right, words);
            ui::add_div(&mut line, right);
        }
        Side::Faces(faces) => {
            let mut right = ui::div();
            ui::style(&mut right).flex_row().center().gap(GAP * zoom);
            for one in &faces { ui::add_div(&mut right, face(one, zoom, p.app)); }
            ui::add_div(&mut line, right);
        }
    }

    let mut card = ui::div();
    let style = ui::style(&mut card);
    style.flex_column().width_fraction(1.0).padding(PADDING * zoom).radius(ROUND * zoom)
        .background(colour(p, "user-profile-overlay-background", BOX));
    let theme = f::<unsafe extern "C-unwind" fn(u64) -> u64>(ACTIVE)(p.app);
    if *((theme + THEME_BORDER) as *const u8) == 1 { style.border(1.0, colour(p, "border-muted", LINE)); }
    ui::add_div(&mut card, line);
    if opted_out(&summary) {
        ui::style(&mut card).opacity(DIMMED);
    } else {
        if let Some(over) = ui::hover_style(&mut card) { over.background(colour(p, "user-profile-overlay-background-hover", BOX_HOVER)); }
        let number = DRAWN.with_borrow_mut(|d| d.number(user, || name(p, user)));
        ui::on_press(&mut card, PRESSED | number & 0xffff);
    }
    Some(ui::finish(card))
} }

/// The corners of the pictures in Discord's own card of this kind (`+0x8261ca0`).
const CORNER: f32 = 4.0;

unsafe fn face(face: &Face, zoom: f32, app: u64) -> Div { unsafe {
    let size = PICTURE * zoom;
    let mut whole = ui::div();
    ui::style(&mut whole).keep_size().size(size, size);
    let mut picture = ui::div();
    let style = ui::style(&mut picture);
    style.size(size, size);
    if face.more.is_some() { style.opacity(0.5); }
    ui::add_picture(&mut picture, string(&face.address), size, 0.0, CORNER * zoom, app);
    ui::add_div(&mut whole, picture);
    if let Some(more) = face.more {
        let mut over = ui::div();
        ui::style(&mut over).absolute().top(0.0).left(0.0).size(size, size).radius(CORNER * zoom).background(SHADE)
            .flex_row().center().justify_center().text_size(SMALL * zoom).text_color(MORE).medium();
        ui::add_string(&mut over, string(&format!("+{more}")));
        ui::add_div(&mut whole, over);
    }
    whole
} }

/// Whether [`BODY`] is hooked, whatever became of the rest: PermissionsViewer needs no more.
pub(crate) fn body_hooked() -> bool { BODY_ORIGINAL.load(Ordering::Relaxed) != 0 }

/// Hooks the profile, if this is the build Vinny knows. An error: nothing can be added to its
/// blocks; [`body_hooked`] says whether the profile itself is hooked all the same.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    let hook = |range: Range, replacement: usize, original: &AtomicU64| -> Result<(), String> {
        row::prepare(m, slide, &[range])?;
        vinny_hook::points::hookable(m, m.text_base + range.0)?;
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
        Ok(())
    };
    hook(BODY, body as *const () as usize, &BODY_ORIGINAL)?;
    // Without the blocks' hook nothing is drawn with these.
    row::prepare(m, slide, &CALLED)?;
    hook(BLOCKS, blocks as *const () as usize, &BLOCKS_ORIGINAL)?;
    crate::review_api::on_change(redraw);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vinny::plugins::review_db::{Author, Kind, Page, Review};

    fn review(id: i64, picture: Option<&str>) -> Review {
        Review { id, comment: String::new(), score: 0, timestamp: 0, kind: Kind::User, vote: None,
            author: Author { discord: 7 << 22, username: String::new(), picture: picture.map(Into::into), badges: vec![] } }
    }
    fn page(ids: &[i64], count: u64, opted_out: bool) -> Summary {
        Summary::Ready(Page { reviews: ids.iter().map(|&id| review(id, Some("p"))).collect(), count, opted_out, ..Page::default() })
    }
    fn more(s: &Summary) -> Vec<Option<u64>> {
        match side(s) { Side::Faces(f) => f.iter().map(|f| f.more).collect(), Side::Words(w) => panic!("{w}") }
    }

    #[test]
    fn the_side_is_vencords() {
        for s in [Summary::Loading, Summary::Failed, page(&[], 0, false), page(&[0], 0, false)] { assert_eq!(side(&s), Side::Words("No reviews yet")); }
        assert_eq!(side(&page(&[], 0, true)), Side::Words("User opted out"));
        assert_eq!(more(&page(&[0, 1, 2], 2, false)), [None, None], "ReviewDB's note isn't a review");
        assert_eq!(more(&page(&[1, 2, 3, 4], 4, false)), [None; 4]);
        assert_eq!(more(&page(&[0, 1, 2, 3, 4, 5], 5, false)), [None, None, None, Some(2)]);
        assert_eq!(more(&page(&[1, 2, 3], 9, false)), [None; 3], "only the fourth says how many more");
        assert!(opted_out(&page(&[], 0, true)) && !opted_out(&page(&[], 0, false)) && !opted_out(&Summary::Loading));
    }

    #[test]
    fn a_missing_picture_is_discords_default() {
        for none in [None, Some("")] {
            let s = Summary::Ready(Page { reviews: vec![review(1, none)], count: 1, ..Page::default() });
            assert_eq!(side(&s), Side::Faces(vec![Face { address: "https://cdn.discordapp.com/embed/avatars/1.png".into(), more: None }]));
        }
    }

    #[test]
    fn only_popouts_and_the_sidebar_get_a_card() {
        assert_eq!([0, 1, 2, 3].map(|p| place(p, 0)), [Some(false), None, Some(true), None]);
        assert_eq!([0, 2].map(|p| place(p, 5)), [None; 2], "the account's own panel");
    }

    #[test]
    fn the_card_comes_after_the_widgets() {
        let parts = |set: &[(usize, u64)]| {
            let mut p = [0u8; PARTS];
            for &(at, v) in set { p[at..at + 8].copy_from_slice(&v.to_le_bytes()); }
            before(&p)
        };
        assert_eq!(parts(&[]), 0);
        assert_eq!(parts(&[(WIDGETS, 1), (0x78, 1), (0x80, 9)]), 0, "no widgets, only what the user does");
        assert_eq!(parts(&[(WIDGETS, 1), (WIDGETS + 8, 9)]), 1);
        assert_eq!(parts(&[(NOTICE, 1), (NOTICE + 8, 9), (WIDGETS, 1), (WIDGETS + 8, 9)]), 2);
        assert_eq!(parts(&[(NOTICE, 2), (WIDGETS, 1), (WIDGETS + 8, 9)]), 0, "used up");
    }

    #[test]
    fn the_card_goes_in_where_it_should() {
        unsafe extern "C-unwind" fn grow(list: *mut Elements, more: usize) { unsafe {
            let l = &mut *list;
            let mut v = Vec::from_raw_parts(l.at, l.len, l.room as usize);
            v.reserve(more);
            (l.at, l.room) = (v.as_mut_ptr(), v.capacity() as u64);
            std::mem::forget(v);
        } }
        for (had, at, want) in [(vec![], 0, vec![9]), (vec![1, 2], 0, vec![9, 1, 2]), (vec![1, 2], 1, vec![1, 9, 2]), (vec![1, 2], 2, vec![1, 2, 9]), (vec![1], 2, vec![1, 9])] {
            let mut v: Vec<Element> = had.iter().map(|&n| Element([n, 0, 0, 0])).collect();
            let mut list = Elements { room: v.capacity() as u64, at: v.as_mut_ptr(), len: v.len() };
            std::mem::forget(v);
            unsafe { put(&mut list, at, Element([9, 0, 0, 0]), grow) };
            let v = unsafe { Vec::from_raw_parts(list.at, list.len, list.room as usize) };
            assert_eq!(v.iter().map(|e| e.0[0]).collect::<Vec<_>>(), want);
        }
    }

    #[test]
    fn a_click_finds_its_user() {
        let mut d = Drawn { users: VecDeque::new(), gone: 0 };
        let action = |n: u64| PRESSED | n & 0xffff;
        let first = d.number(100, || "a".into());
        assert_eq!(d.number(100, || panic!("asked again")), first);
        for user in 101..100 + KEEP as u64 { d.number(user, || "b".into()); }
        assert_eq!(d.of(action(first)).unwrap().0, 100);
        let next = d.number(500, || "c".into());
        assert_eq!((d.of(action(next)).unwrap().0, d.of(action(first)).is_none(), d.users.len()), (500, true, KEEP));
        for user in 1000..70_000 { let n = d.number(user, String::new); assert_eq!(d.of(action(n)).unwrap().0, user); }
        assert!(owns(action(next)) && owns(PRESSED) && !owns(PRESSED + 0x1_0000) && !owns(0));
        let theirs = [crate::hidden_page::owns, crate::who_reacted::owns, crate::question::owns, crate::server_list::owns, crate::pin_dms::owns,
            crate::translate_dialog::owns, crate::category_dialog::owns, crate::drive_upload::owns, crate::timestamp_picker::owns];
        assert!(theirs.iter().all(|owns| !owns(PRESSED) && !owns(PRESSED | 0xffff)));
    }

    #[test]
    fn colours_are_found_through_each_kind_of_reference() {
        assert_eq!([0, 1, 2, 3].map(|tag| table(tag, 0x10000)), [Some(0x10000), Some(0x10070), Some(0x10010), None]);
        assert_eq!(table(0, 8), None);
    }

    /// The profile being drawn when Discord asked for its blocks.
    static SEEN: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn discords_function_gets_all_its_arguments() {
        extern "C-unwind" fn theirs(view: u64, data: u64, window: u64, cx: u64) -> Element {
            SEEN.store(NOW.get().map_or(0, |p| p.view + p.sidebar as u64), Ordering::Relaxed);
            Element([view, data, window, cx])
        }
        BODY_ORIGINAL.store(theirs as *const () as u64, Ordering::Relaxed);
        assert_eq!(unsafe { body(1, 2, 3, 4) }.0, [1, 2, 3, 4], "off: nothing is even looked at");
        assert_eq!(SEEN.load(Ordering::Relaxed), 0);
        assert!(NOW.get().is_none());
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn review_card_guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [BODY, BLOCKS].into_iter().chain(CALLED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [BODY, BLOCKS] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        let text = m.section("__TEXT", "__text").unwrap();
        let code = |at: u64| u32::from_le_bytes(file[(text.offset as u64 + at + m.text_base - text.addr) as usize..][..4].try_into().unwrap());
        // The only call of BLOCKS.
        assert_eq!(code(0xcc89d8), 0x9400_0000 | ((BLOCKS.0 - 0xcc89d8) / 4) as u32);
        // Where BODY reads what the card reads: the place, the panel, the user, the colours.
        assert_eq!(code(0xcc5a2c), 0x9140_0800 | 28, "add x28, x0, #0x2000");
        assert_eq!(code(0xcc5a38), 0x3940_0000 | (VIEW_PLACE as u32 - 0x2000) << 10 | 28 << 5 | 25, "ldrb w25, [x28, #0xc41]");
        assert_eq!(code(0xcc8c7c), 0xb940_0000 | (VIEW_PANEL as u32 / 4) << 10 | 8 << 5 | 8, "ldr w8, [x8, #0x2bd0]");
        assert_eq!(code(0xcc5afc), 0xf940_0000 | (VIEW_USER as u32 / 8) << 10 | 10 << 5, "ldr x0, [x10, #0x2630]");
        assert_eq!(code(0xcc5b2c), 0xf840_0c00 | (COLOURS as u32) << 12 | 8 << 5 | 10, "ldr x10, [x8, #0xc0]!");
        assert_eq!(code(0xcc5d14), 0x9100_0000 | (CLIENT as u32) << 10 | 27 << 5, "add x0, x27, #0x7d8");
    }
}
