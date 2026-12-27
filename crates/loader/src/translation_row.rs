//! Vencord's `TranslationAccessory`: a translation drawn under its message.
//!
//! Stable 2.0.102170 (`vault/Research/Translate Row.md`). Discord's row renderer
//! builds a message as a column: name, text, then its accessories (attachments,
//! embeds, reactions, thread). The last thing it calls for that column is
//! `+0x669a98c (column, &args) -> column`, which adds "Only you can see this" to
//! an ephemeral message. Vinny replaces it: Discord's function runs, then the
//! translation goes in after everything, where Vencord's accessories go.
//!
//! The text is Discord's markdown, read by the parser of a profile's bio and
//! drawn by the function that draws a message's text. Discord's parsed form is
//! only made, used and dropped on the main thread.
//!
//! "Dismiss" is Discord's own link of that name. A click on it is a message of
//! the hover toolbar's kind, with a kind of Vinny's ([`DISMISS_KIND`]):
//! `hover_bar` catches it before Discord sees it.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use vinny::core::Translated;

use crate::message_row::{self as row, f, Node, Range, KIT};

/// How many translations stay on screen at once; the oldest goes first.
const KEEP: usize = 200;

/// A translation to draw. `turn` tells it from an earlier one of the same message.
#[derive(Clone)]
struct Shown { turn: u64, what: Arc<Translated> }

/// The translations by message, oldest first in `order`.
#[derive(Default)]
struct Store { by_id: HashMap<u64, Shown>, order: VecDeque<u64>, turns: u64 }

impl Store {
    /// Returns whether anything changed, and the message that had to make room.
    fn set(&mut self, id: u64, shown: Option<Translated>) -> (bool, Option<u64>) {
        let Some(what) = shown else {
            self.order.retain(|&i| i != id);
            return (self.by_id.remove(&id).is_some(), None);
        };
        if self.by_id.get(&id).is_some_and(|s| *s.what == what) { return (false, None); }
        self.turns += 1;
        self.order.retain(|&i| i != id);
        self.order.push_back(id);
        self.by_id.insert(id, Shown { turn: self.turns, what: Arc::new(what) });
        let gone = if self.order.len() > KEEP { self.order.pop_front() } else { None };
        if let Some(gone) = gone { self.by_id.remove(&gone); }
        (true, gone)
    }
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
/// Whether [`STORE`] holds anything: with nothing in it a message isn't even looked at.
static ANY: AtomicBool = AtomicBool::new(false);

fn with_store<R>(use_it: impl FnOnce(&mut Store) -> R) -> R {
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let store = store.get_or_insert_with(Store::default);
    let r = use_it(store);
    ANY.store(!store.by_id.is_empty(), Ordering::Relaxed);
    r
}

/// Draws `shown` under the message `id`, or takes it away. From any thread.
pub fn set(id: u64, shown: Option<Translated>) {
    let (changed, gone) = with_store(|s| s.set(id, shown));
    if !changed { return; }
    tidy_soon();
    for id in [Some(id), gone].into_iter().flatten() { row::redraw_soon(id); }
}

/// Whether a running plugin draws under messages; with none, everything drawn goes (D25).
pub fn follow(running: bool) {
    if running || !ANY.load(Ordering::Relaxed) { return; }
    let ids: Vec<u64> = with_store(|s| { s.order.clear(); s.by_id.drain().map(|(id, _)| id).collect() });
    tidy_soon();
    for id in ids { row::redraw_soon(id); }
}

/// The kind in a "Dismiss" click: the hover toolbar's last, which `hover_bar` must not give to a button.
pub const DISMISS_KIND: u8 = 0xfe;

/// "Dismiss" under the message `id` was clicked.
pub fn dismissed(id: u64) { set(id, None); }

// The parsed texts, on the main thread only.

/// Discord's parsed markdown.
type Tree = [u64; 4];

/// What the parser gives: the tree, the users it couldn't name, and a flag.
#[repr(C)]
struct Parsed { tree: Tree, users: [u64; 3], _flag: MaybeUninit<u64> }

/// A translation ready to draw. No tree: it is drawn as plain text.
struct Ready { turn: u64, what: Arc<Translated>, tree: Option<Box<Tree>> }

/// Gives a translation's parsed text back to Discord. Not a `Drop`: at quitting,
/// thread locals are dropped when Discord's allocator may already be gone.
fn free(ready: std::rc::Rc<Ready>) {
    let Some(tree) = std::rc::Rc::into_inner(ready).and_then(|r| r.tree) else { return };
    unsafe { f::<unsafe extern "C-unwind" fn(*const Tree)>(TREE_DROP)(&*tree) };
}

thread_local! {
    static READY: RefCell<HashMap<u64, std::rc::Rc<Ready>>> = RefCell::new(HashMap::new());
}

#[link(name = "System")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
}

/// Soon, on the main thread: parses the new translations and drops the parsed
/// texts of the ones that went. Asked for before the redraw, so it runs first.
fn tidy_soon() {
    if cfg!(test) || !HOOKED.load(Ordering::Relaxed) { return; }
    extern "C" fn on_main(_: *mut u8) {
        if std::panic::catch_unwind(tidy).is_err() { crate::log("Translate: Vinny's part failed on a translation"); }
    }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), on_main) };
}

fn tidy() {
    let wanted: Vec<(u64, Shown)> = with_store(|s| s.by_id.iter().map(|(&id, s)| (id, s.clone())).collect());
    let mut old = READY.with(|r| std::mem::take(&mut *r.borrow_mut()));
    let mut now = HashMap::new();
    for (id, shown) in wanted {
        let ready = match old.get(&id).filter(|r| r.turn == shown.turn).cloned() {
            Some(r) => { old.remove(&id); r }
            None => {
                let tree = unsafe { parse(&shown.what.text) };
                if tree.is_none() {
                    static ONCE: std::sync::Once = std::sync::Once::new();
                    ONCE.call_once(|| crate::log("Translate: no account to read markdown with; translations are drawn as plain text"));
                }
                std::rc::Rc::new(Ready { turn: shown.turn, what: shown.what, tree })
            }
        };
        now.insert(id, ready);
    }
    READY.with(|r| *r.borrow_mut() = now);
    for gone in old.into_values() { free(gone); }
}

/// Discord's markdown, read as in a profile's bio. It takes the cache's read
/// guard itself, so nothing of Discord's may be held here.
unsafe fn parse(text: &str) -> Option<Box<Tree>> {
    let account = crate::gateway::screen_account()?;
    crate::forget::with_client(account, 0, |client| {
        // (text, guild id or none, message id to ask Discord for unknown users with or none, no list, &client).
        type Parse = unsafe extern "C-unwind" fn(*const u8, usize, u64, u64, u64, u64, usize, usize, *const u64) -> Parsed;
        let parsed = f::<Parse>(PARSE)(text.as_ptr(), text.len(), 0, 0, 0, 0, 8, 0, client);
        f::<unsafe extern "C-unwind" fn(*const [u64; 3])>(USERS_DROP)(&parsed.users);
        Box::new(parsed.tree)
    })
}

// What Discord's code is, stable 2.0.102170. "How to find again" is in the note.

/// (column, &[`Args`]) -> column: the end of a message. Replaced.
const END: Range = (0x669a98c, 0x669aa40, 0xa2f60f5b88ced261);
/// Text -> [`Parsed`].
const PARSE: Range = (0x7aed5b8, 0x7aed90c, 0x083f30e3297627fa);
const TREE_DROP: Range = (0x64dc0bc, 0x64dc0f8, 0x683da7234b516b44);
const USERS_DROP: Range = (0x3813c50, 0x3813c8c, 0x20f8108fa407b206);
/// (&tree, message id, env, &[`TextStyle`], mark, leading, 0, hang) -> box.
const RICH_TEXT: Range = (0x69a2908, 0x69a2f7c, 0xeeeb566243e33edd);
/// (&SharedString moved in, &message moved in, env) -> box: Discord's "Dismiss" link.
const LINK: Range = (0x656a314, 0x656a498, 0x60a9b34ddae91c36);
/// (box) -> box: messages from inside it become the app's.
const MAP: Range = (0x68b7d74, 0x68b7d78, 0xd0b89d9b0486c9e1);
/// (box, &[`Icon`]) -> box.
const ICON: Range = (0x72b9974, 0x72b9a18, 0x41630e18e8e7d93d);
/// (box) -> box: italic.
pub(crate) const ITALIC: Range = (0x67d8be8, 0x67d8c38, 0xc304b1ada2083217);
/// (box, name) -> box: the name its insides are told apart by.
const NAME: Range = (0x66fd188, 0x66fd258, 0x4900a16e1e6b3829);
/// (text) -> a SharedString of its own.
pub(crate) const STRING: Range = (0xab8832c, 0xab883bc, 0xb770313be5f4926e);
/// (&mut box) -> its style.
pub(crate) const STYLE: Range = (0x928800c, 0x92880a8, 0x9654f00339c6e474);
/// Not called, but relied on.
const RELIED: &[Range] = &[
    (0x674fd74, 0x6753124, 0xc6e2322df17b85e4), // the row renderer: END's only caller, its args
    (0x6561944, 0x65620b8, 0x3df3c576e6f8fd0a), // a bio: how PARSE is called, and what is dropped
    (0x66944f8, 0x66946b8, 0x6ef0206e5c7cc258), // a forwarded text: how RICH_TEXT is called
    (0x69a20e8, 0x69a2294, 0xdaa9d97817a685eb), // RICH_TEXT's inside
    (0x64b84d4, 0x64b892c, 0xd92211ff9c079fca), // the ephemeral line, which uses LINK
    (0x666f134, 0x666f3d0, 0xe135cb70872f0aa5), // where it does
    (0x7f44618, 0x7f44768, 0x9f63ac8ac7d4b8fc), // LINK's click: the message moved into an Rc
    (0x68b7d10, 0x68b7d74, 0x30149abc6dedd902), // MAP: how the click becomes the toolbar's message
    (0x68e4f98, 0x68e5068, 0x3802b0ebe918eb28),
    (0x690b6b8, 0x690b6d8, 0xc0dc0c8ba10a55ce),
    (0x68f961c, 0x68f976c, 0x864c4b988a7c2245),
    (0x7a7e5f4, 0x7a7e670, 0x3edac4225d0ec281),
    (0x695bad4, 0x695c698, 0x650b1148f6033ece), // copies the message: the kind byte as it is
    (0x7f24cac, 0x7f24f68, 0x61ba759a4a757f6c), // drops it: nothing to free in this variant
    (0x7b143dc, 0x7b144a4, 0x5b4e309905edc2b1), // PARSE's two halves
    (0xd741ae8, 0xd741bcc, 0xe8da0703450a6e86),
    (0x7af73ec, 0x7af73f8, 0x012a72735a56d1ad), // the drops' insides
    (0x67a33c0, 0x67a33cc, 0x9ac266c4a04a0bca),
    (0x7af7678, 0x7af76f8, 0x24419d38be8878b1),
    (0x3cc41c8, 0x3cc41d4, 0x1c5f999a56cd5c07),
];
/// Where "icons/Language.svg" is said, and its number: what Discord's own translate action shows.
const ICON_PATH: (u64, &str) = (0x152c21e9, "icons/Language.svg");
const ICON_NUMBER: u16 = 0x178;

/// What [`END`] gets in x1.
#[repr(C)]
struct Args {
    /// Whether the message is ephemeral (a byte).
    _ephemeral: *const u8,
    /// The message: its id at +0x1f8.
    message: *const u8,
    /// The theme, locale and labels.
    env: *const u8,
}

/// How [`RICH_TEXT`] draws; sizes before the zoom and the font scale.
#[repr(C)]
struct TextStyle { colour: [f32; 4], size: f32, line_height: f32, code_size: f32, flags: u16, env_flag: u8, zero: u8 }
const _: () = assert!(size_of::<TextStyle>() == 0x20 && std::mem::offset_of!(TextStyle, env_flag) == 0x1e && size_of::<Parsed>() == 0x40);

#[repr(C)]
struct Icon { kind: u32, size: f32, offset: [u64; 2], icon: u16, one: u16 }

const ENV_TEXT_FLAG: usize = 0xe41;
/// A cell [`RICH_TEXT`] writes in; it stops Discord if someone holds it.
const ENV_CELL: usize = 0x1e8;
/// A click on something of a message's hover toolbar: this, the message's id, the kind.
const CLICK: u64 = 0x8000_0000_0000_003e;

// Vencord's styles.css: 0.5em above, 1.2rem lines, a 16 px icon with 0.25em after it.
const TEXT_SIZE: f32 = 16.0;
const LINE_HEIGHT: f32 = 19.2;
const ABOVE: f32 = 8.0;
const ICON_SIZE: f32 = 16.0;
const ICON_GAP: f32 = 4.0;

static HOOKED: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// The translation to draw under the message being drawn, if there is one.
unsafe fn found(args: *const Args) -> Option<(u64, std::rc::Rc<Ready>)> {
    if !ANY.load(Ordering::Relaxed) { return None; }
    let id = ((*args).message.add(row::ARGS_MESSAGE_ID) as *const u64).read_unaligned();
    let turn = with_store(|s| s.by_id.get(&id).map(|s| s.turn))?;
    let ready = READY.with(|r| r.borrow().get(&id).cloned())?;
    (ready.turn == turn).then_some((id, ready))
}

/// The end of a message, replaced.
unsafe extern "C-unwind" fn end(column: u64, args: *const Args) -> u64 {
    let original: unsafe extern "C-unwind" fn(u64, *const Args) -> u64 = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    let column = original(column, args);
    let column = std::panic::catch_unwind(|| {
        let message = (*args).message;
        let at = |offset: usize| (message.add(offset) as *const u64).read_unaligned();
        // +0x1e0: the text's length.
        crate::hide_media::note(column, at(row::ARGS_MESSAGE_ID), at(0x1e0) != 0)
    }).unwrap_or(column);
    // A panic of Vinny's must not unwind into Discord's frames.
    let found = std::panic::catch_unwind(|| found(args)).unwrap_or_else(|_| {
        static PANICKED: std::sync::Once = std::sync::Once::new();
        PANICKED.call_once(|| crate::log("Translate: Vinny's part failed on a message; it is drawn without its translation"));
        None
    });
    match found {
        Some((id, ready)) => under(column, id, (*args).env, &ready),
        None => column,
    }
}

/// A SharedString of its own, freed by whoever it is moved into.
pub(crate) unsafe fn string(text: &str) -> [u64; 3] {
    f::<unsafe extern "C-unwind" fn(*const u8, usize) -> [u64; 3]>(STRING)(text.as_ptr(), text.len())
}

/// `node` with room above its insides.
pub(crate) unsafe fn above(mut node: Node, room: f32) -> Node {
    let style = f::<unsafe extern "C-unwind" fn(*mut u64) -> *mut u8>(STYLE)(&mut node.0);
    crate::ui::Style::at(style).padding_top(room);
    node
}

/// The translation into the message's column.
unsafe fn under(column: u64, id: u64, env: *const u8, ready: &Ready) -> u64 {
    let Some((zoom, scale)) = row::scales() else { return column };
    let muted = crate::theme::colour("text-muted").map_or(crate::ui::Color(0.0, 0.0, 0.6, 1.0), |c| row::colour_of(c, 1.0));
    let weight = (env.add(row::ENV_WEIGHT) as *const f32).read_unaligned();
    let padded = |node: Node, room: f32| above(node, room * zoom);

    let mut text = Node::new().with(KIT.flex).with(KIT.column).with(KIT.can_shrink).px(KIT.margin_left, ICON_GAP * zoom);
    match ready.tree.as_deref().filter(|_| cell_is_free(env)) {
        Some(tree) => {
            let style = TextStyle {
                colour: [muted.0, muted.1, muted.2, muted.3], size: TEXT_SIZE, line_height: LINE_HEIGHT, code_size: 14.0,
                flags: 0x100, env_flag: env.add(ENV_TEXT_FLAG).read(), zero: 0,
            };
            type Rich = unsafe extern "C-unwind" fn(*const Tree, u64, *const u8, *const TextStyle, u64, u64, u32, f32) -> u64;
            text = text.child(Node(f::<Rich>(RICH_TEXT)(tree, id, env, &style, 0, 0, 0, 0.0)));
        }
        None => for line in row::lines(&ready.what.text) { text = text.child(Node::new().text(string(line))); },
    }
    let icon = Icon { kind: 6, size: ICON_SIZE * zoom, offset: [0; 2], icon: ICON_NUMBER, one: 1 };
    let icon = Node(f::<unsafe extern "C-unwind" fn(u64, *const Icon) -> u64>(ICON)(Node::new().with(KIT.flex_none).0, &icon));
    // Halfway down the first line, whatever the font scale.
    let icon = padded(icon, ((LINE_HEIGHT * scale / zoom - ICON_SIZE) / 2.0).max(0.0));
    let first = Node::new().with(KIT.flex).with(KIT.full_width).with(KIT.can_shrink).child(icon).child(text);

    let from = &ready.what.from;
    let mut last = Node::new().with(KIT.flex).with(KIT.wrap);
    // Without the toolbar's hook a click would reach Discord with a kind it doesn't know.
    if crate::hover_bar::HOOKED.load(Ordering::Relaxed) {
        // 0x68 bytes, moved in.
        let mut click = [0u64; 13];
        (click[0], click[1], click[2]) = (CLICK, id, DISMISS_KIND as u64);
        type Link = unsafe extern "C-unwind" fn(*const [u64; 3], *const [u64; 13], *const u8) -> u64;
        let link = Node(f::<Link>(LINK)(&string("Dismiss"), &click, env)).px(KIT.weight, weight);
        last = last.child(Node::new().text(string(&format!("(translated from {from} - ")))).child(link).child(Node::new().text(string(")")));
    } else {
        last = last.child(Node::new().text(string(&format!("(translated from {from})"))));
    }
    let last = last.with(MAP);

    let whole = Node::new().px(KIT.weight, weight).with(KIT.flex).with(KIT.column).with(KIT.full_width).with(KIT.can_shrink)
        .px(KIT.text_size, TEXT_SIZE * scale).px(KIT.line_height, LINE_HEIGHT * scale).colour(muted).with(ITALIC);
    // Its links and spoilers are told apart from the message's own by this name.
    const INSIDE: &str = "vinny-translation";
    let whole = Node(f::<unsafe extern "C-unwind" fn(u64, *const u8, usize) -> u64>(NAME)(whole.0, INSIDE.as_ptr(), INSIDE.len()));
    let whole = padded(whole, ABOVE).child(first).child(last);
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log("Translate: a translation was drawn under its message"));
    Node(column).child(whole).0
}

/// Whether [`RICH_TEXT`] may write in the env's cell now.
unsafe fn cell_is_free(env: *const u8) -> bool {
    let cell = (env.add(ENV_CELL) as *const u64).read_unaligned();
    cell != 0 && ((cell + 0x10) as *const u64).read() == 0
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[END, PARSE, TREE_DROP, USERS_DROP, RICH_TEXT, LINK, MAP, ICON, ITALIC, NAME, STRING, STYLE])?;
    row::prepare(m, slide, RELIED)?;
    if !names_the_icon(m) { return Err("Discord's icons changed".into()); }
    vinny_hook::points::hookable(m, m.text_base + END.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + END.0) as usize, end as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

/// Whether the file still says the icon's path where this build does.
fn names_the_icon(m: &vinny_hook::macho::MachO) -> bool {
    let at = ICON_PATH.0 as usize;
    m.data.get(at..at + ICON_PATH.1.len()) == Some(ICON_PATH.1.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Translated { Translated { text: text.into(), from: "Test".into() } }

    #[test]
    fn a_translation_stays_until_it_is_taken_away() {
        let mut s = Store::default();
        assert_eq!(s.set(1, Some(said("one"))), (true, None));
        let first = s.by_id[&1].turn;
        assert_eq!(s.set(1, Some(said("one"))), (false, None), "the same again: nothing to redraw");
        assert_eq!(s.set(1, Some(said("two"))), (true, None));
        assert_ne!(s.by_id[&1].turn, first, "it is parsed again");
        assert_eq!(s.order.len(), 1);
        assert_eq!(s.set(1, None), (true, None));
        assert_eq!(s.set(1, None), (false, None), "gone already");
        assert!(s.by_id.is_empty() && s.order.is_empty());
    }

    #[test]
    fn the_oldest_makes_room() {
        let mut s = Store::default();
        for id in 0..KEEP as u64 { assert_eq!(s.set(id, Some(said("a"))), (true, None)); }
        s.set(0, Some(said("b")));
        assert_eq!(s.set(9999, Some(said("a"))), (true, Some(1)), "0 was translated again since");
        assert_eq!((s.by_id.len(), s.order.len()), (KEEP, KEEP));
    }

    #[test]
    fn nothing_is_left_once_no_plugin_runs() {
        set(7, Some(said("a")));
        set(8, Some(said("b")));
        follow(true);
        assert!(ANY.load(Ordering::Relaxed));
        dismissed(8);
        assert!(with_store(|s| s.by_id.contains_key(&7) && !s.by_id.contains_key(&8)));
        follow(false);
        assert!(!ANY.load(Ordering::Relaxed) && with_store(|s| s.order.is_empty()));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [END, PARSE, TREE_DROP, USERS_DROP, RICH_TEXT, LINK, MAP, ICON, ITALIC, NAME, STRING, STYLE].into_iter().chain(RELIED.iter().copied()) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        assert!(names_the_icon(&m), "the icon's path");
        vinny_hook::points::hookable(&m, m.text_base + END.0).unwrap();
    }
}
