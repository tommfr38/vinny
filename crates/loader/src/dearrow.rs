//! Dearrow: DeArrow's title and thumbnail in YouTube embeds, and the button that puts the
//! original back. `vault/Research/Media Plugins - Dearrow.md`.
//!
//! Stable 2.0.102170. An embed's card is made from a record at every draw by `+0x675a4c4
//! (message, &record, env) -> box`. Vinny gives that function a copy of the record with another
//! title and another picture address in it, then adds the button to the box. The message and
//! Discord's own record stay as they are, so switching the plugin off restores every embed.
//!
//! - The title is made by Discord's own two functions, as it makes an embed's title.
//! - The picture is fetched by Vinny and handed over as a `data:` address, which Discord's picture
//!   loader reads without the web (`+0xa565700`). DeArrow answers 204 while it has no picture yet:
//!   only one that is there takes the original's place, which keeps its size.
//! - DeArrow is asked once a run for each video, when an embed of it is first drawn.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use vinny::plugins::dearrow::{self as plugin, Branding};

use crate::message_row::{self as row, f, Node, Range};
use crate::name_extras::{self, Colour, Extra, Look, Picture, Table};
use crate::settings_page::Element;
use crate::ui;

/// Hooked: (message id, &record, env) -> the embed's card.
const CARD: Range = (0x675a4c4, 0x675bba8, 0x6ddc7161d042dfd5);
/// (text, length, &rules) -> its nodes (a Vec) through x8.
const PARSE: Range = (0xd741ae8, 0xd741bcc, 0xe8da0703450a6e86);
/// (nodes, count, &options, resolver, its vtable, 0) -> what is drawn, through x8.
const MAKE: Range = (0x7b13c6c, 0x7b13d4c, 0x8ea0d70fd2c78cfc);
/// (&Vec of nodes): drops them.
const DROP_NODES: Range = (0xd69f224, 0xd69f2c8, 0x85fb84ec682f96df);
const CALLED: [Range; 5] = [CARD, PARSE, MAKE, DROP_NODES, crate::translation_row::STYLE];
/// Not called; the layouts here come from them.
const RELIED: [Range; 15] = [
    (0x675bc24, 0x675c65c, 0x6fe224559f021c95), // the only caller of CARD
    (0x675c6f4, 0x675d28c, 0x31f33cb82b571f8b), // the card's texts: title, provider
    (0x6759e34, 0x675a08c, 0x34e4f1ee02ac380c), // its picture:
    (0x6755474, 0x6757444, 0x7d3998b98a498f4e), // a player that isn't playing shows a picture
    (0x6757a64, 0x6757bcc, 0xfa33ea5b635380c8), // from this address,
    (0x66d5c40, 0x66d60c8, 0xfbf65d9acdef5f9f), // as large as the record says
    (0xa565700, 0xa5663d8, 0x27d1f407a9c7fade), // the loader: a `data:` address
    (0xa597b70, 0xa597fd4, 0x874e370ab9187603), // is read here
    (0x6722a58, 0x67245e8, 0x840cb0fb27fc7dcd), // makes the record
    (0xd202d94, 0xd203644, 0x45d117a9dec70426), // and its picture's part
    (0xd249050, 0xd249484, 0x7638b73446e95ddf), // which player it is
    (0xd6e1194, 0xd6e1440, 0x737e185016ab9f62), // the rules an embed's title is read with
    (0x7ae480c, 0x7ae4ba4, 0x6e81df0a75c0f499), // the options it is made with
    (0x7ae8a14, 0x7aeb790, 0xcbd6ef0d3ddef2e9), // the nodes' kinds
    (0xaa0b31c, 0xaa0c0a8, 0xbda4fecc49bdab6d), // a press handed to its listeners: ends at PROPAGATE
];

// The record, in words. Its first part is the large picture.
const RECORD: usize = 0x990 / 8;
/// The picture's kind of record; 2: the embed has none.
const PICTURE: usize = 0;
const NO_PICTURE: u64 = 2;
/// Its address, a String (room, pointer, length).
const ADDRESS: usize = 0x20 / 8;
/// Addresses drawn instead of that one, if this isn't -1.
const INSTEAD: usize = 0x50 / 8;
/// Its lowest byte says what plays it: 1 and 2 are players of other sites.
const PLAYED_BY: usize = 0x250 / 8;
const PLAYER: usize = 0x2a0 / 8;
const TITLE: usize = 0x600 / 8;
const TITLE_WORDS: usize = 0x110 / 8;
/// The provider's name, an Arc<str>: its text is behind two counts.
const PROVIDER: usize = 0x928 / 8;
/// -2: no provider, and then no name either.
const PROVIDER_THERE: usize = 0x938 / 8;
const INDEX: usize = 0x958 / 8;
/// What a click on the title opens; 0: nothing.
const LINK: usize = 0x960 / 8;

/// Set to 0 in the App, a press goes no further: the title under the button doesn't get it.
pub(crate) const PROPAGATE: u64 = 0x5f0;

static READY: AtomicBool = AtomicBool::new(false);
static HAND: AtomicBool = AtomicBool::new(false);
static CARD_BEFORE: AtomicU64 = AtomicU64::new(0);

// ------------------------------------------------------------------ the options

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings { button: bool, titles: bool, thumbnails: bool, by_default: bool }

/// Bits 0 to 3 in [`Settings`]' order, bit 4: on.
static OPTIONS: AtomicU32 = AtomicU32::new(0);

impl Settings {
    fn bits(self) -> u32 { 16 | self.button as u32 | (self.titles as u32) << 1 | (self.thumbnails as u32) << 2 | (self.by_default as u32) << 3 }
    fn now() -> Option<Settings> {
        let b = OPTIONS.load(Ordering::Relaxed);
        (b & 16 != 0).then_some(Settings { button: b & 1 != 0, titles: b & 2 != 0, thumbnails: b & 4 != 0, by_default: b & 8 != 0 })
    }
}

/// The plugin's tweak.
pub fn settings(id: &str) -> Option<Settings> {
    let bits: Vec<bool> = id.strip_prefix("dearrow:")?.split(':').map(|b| match b { "0" => Some(false), "1" => Some(true), _ => None }).collect::<Option<_>>()?;
    let [button, titles, thumbnails, by_default] = bits[..] else { return None };
    Some(Settings { button, titles, thumbnails, by_default })
}

pub fn set(options: Option<Settings>) {
    let bits = options.map_or(0, Settings::bits);
    if OPTIONS.swap(bits, Ordering::Relaxed) == bits { return; }
    if options.is_none() { store().forget_jobs(); }
    crate::window_refresh::soon(row::any_app().unwrap_or(0));
}

// ------------------------------------------------------------------ what DeArrow says

/// Lookups at the same time.
const AT_ONCE: usize = 3;
/// Pictures kept, about 0.1 MB each; an older one is fetched again when it is drawn.
const KEPT: usize = 100;
/// The largest picture taken.
const LARGEST: u64 = 4 << 20;
/// When a video DeArrow didn't answer for is asked about again.
const AGAIN: Duration = Duration::from_secs(60);

type Video = [u8; 11];
fn name(video: &Video) -> &str { std::str::from_utf8(video).unwrap_or_default() }

#[derive(Debug)]
enum Answer { Asked, Failed(Instant), Nothing, Has(Branding, Thumbnail) }
#[derive(Clone, Debug)]
enum Thumbnail { Unasked, Asked, Failed(Instant), None, Here(Arc<str>) }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Job { Branding(Video), Thumbnail(Video) }

#[derive(Default)]
struct Store {
    videos: HashMap<Video, Answer>,
    /// The messages an answer changes, by video.
    waiting: HashMap<Video, HashSet<u64>>,
    jobs: VecDeque<Job>,
    workers: usize,
    /// The videos whose pictures are kept, oldest first.
    pictures: VecDeque<Video>,
    /// Embeds with a button (message, place in it) by their number, and which were pressed.
    embeds: Vec<(u64, u64)>,
    numbers: HashMap<(u64, u64), u32>,
    pressed: HashMap<(u64, u64), bool>,
}

fn store() -> MutexGuard<'static, Store> {
    static STORE: std::sync::LazyLock<Mutex<Store>> = std::sync::LazyLock::new(Default::default);
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

/// What an embed is drawn with.
#[derive(Debug, PartialEq)]
struct Plan { shown: bool, title: Option<String>, picture: Option<Arc<str>>, number: Option<u32> }

impl Store {
    /// For the embed at `place` in `message`; None: as Discord has it. Asks for what isn't known.
    fn plan(&mut self, options: Settings, video: Video, message: u64, place: u64, now: Instant) -> Option<Plan> {
        let ask = match self.videos.get(&video) {
            None => true,
            Some(Answer::Failed(at)) => now.duration_since(*at) >= AGAIN,
            _ => false,
        };
        if ask {
            self.videos.insert(video, Answer::Asked);
            self.jobs.push_back(Job::Branding(video));
        }
        let shown = self.pressed.get(&(message, place)).copied().unwrap_or(options.by_default);
        let mut wait = false;
        let plan = match self.videos.get_mut(&video)? {
            Answer::Asked => { wait = true; None }
            Answer::Failed(_) | Answer::Nothing => None,
            Answer::Has(branding, thumbnail) => {
                let mut picture = None;
                if shown && options.thumbnails && branding.thumbnail.is_some() {
                    if match thumbnail { Thumbnail::Unasked => true, Thumbnail::Failed(at) => now.duration_since(*at) >= AGAIN, _ => false } {
                        *thumbnail = Thumbnail::Asked;
                        self.jobs.push_back(Job::Thumbnail(video));
                    }
                    match thumbnail { Thumbnail::Asked => wait = true, Thumbnail::Here(p) => picture = Some(p.clone()), _ => {} }
                }
                Some(Plan { shown, title: branding.title.clone().filter(|_| shown && options.titles), picture, number: None })
            }
        };
        if wait { self.waiting.entry(video).or_default().insert(message); }
        plan.map(|plan| Plan { number: options.button.then(|| self.number((message, place))), ..plan })
    }

    fn number(&mut self, embed: (u64, u64)) -> u32 {
        *self.numbers.entry(embed).or_insert_with(|| { self.embeds.push(embed); self.embeds.len() as u32 - 1 })
    }

    /// Takes an answer in; the messages to draw again.
    fn answered(&mut self, video: Video, answer: Answer) -> Vec<u64> {
        self.videos.insert(video, answer);
        self.waiting.remove(&video).into_iter().flatten().collect()
    }

    fn picture(&mut self, video: Video, got: Thumbnail) -> Vec<u64> {
        if matches!(got, Thumbnail::Here(_)) {
            self.pictures.push_back(video);
            if self.pictures.len() > KEPT && let Some(old) = self.pictures.pop_front() && let Some(Answer::Has(_, t)) = self.videos.get_mut(&old) { *t = Thumbnail::Unasked; }
        }
        if let Some(Answer::Has(_, t)) = self.videos.get_mut(&video) { *t = got; }
        self.waiting.remove(&video).into_iter().flatten().collect()
    }

    /// Nothing more is asked; what was still to be is asked for when it is next drawn.
    fn forget_jobs(&mut self) {
        for job in std::mem::take(&mut self.jobs) {
            match job {
                Job::Branding(video) => { self.videos.remove(&video); }
                Job::Thumbnail(video) => if let Some(Answer::Has(_, t)) = self.videos.get_mut(&video) { *t = Thumbnail::Unasked; }
            }
        }
    }

    /// The other state for the embed with this number; its message.
    fn press(&mut self, number: u32, by_default: bool) -> Option<u64> {
        let embed = *self.embeds.get(number as usize)?;
        let shown = self.pressed.entry(embed).or_insert(by_default);
        *shown = !*shown;
        Some(embed.0)
    }
}

/// Starts as many threads as there is work for. They end when nothing is left.
fn work() {
    if cfg!(test) { return; }
    let mut s = store();
    while s.workers < AT_ONCE.min(s.jobs.len()) {
        let started = std::thread::Builder::new().name("vinny-dearrow".into()).spawn(|| loop {
            let job = {
                let mut s = store();
                match s.jobs.pop_front() { Some(job) => job, None => { s.workers -= 1; return } }
            };
            let messages = do_job(job);
            draw_again(messages);
        });
        // The jobs stay; the next draw tries again.
        if started.is_err() { return; }
        s.workers += 1;
    }
}

fn do_job(job: Job) -> Vec<u64> {
    match job {
        Job::Branding(video) => {
            let (status, body) = crate::native::fetch(&plugin::question(name(&video)), None);
            // Nothing known is a 404.
            let answer = match plugin::branding(name(&video), status, &body) {
                Some(b) => Answer::Has(b, Thumbnail::Unasked),
                None if status == 0 || status == 429 || status >= 500 => Answer::Failed(Instant::now()),
                None => Answer::Nothing,
            };
            store().answered(video, answer)
        }
        Job::Thumbnail(video) => {
            let address = match store().videos.get(&video) { Some(Answer::Has(b, _)) => b.thumbnail.clone(), _ => None };
            let got = address.map_or(Thumbnail::None, |a| catch_unwind(|| fetch_picture(&a)).unwrap_or(Thumbnail::None));
            store().picture(video, got)
        }
    }
}

/// The picture as a `data:` address. Never logged where it is from (D15).
fn fetch_picture(address: &str) -> Thumbnail {
    match ureq::get(address).timeout(Duration::from_secs(15)).call() {
        Ok(answer) => {
            let (status, kind) = (answer.status(), answer.content_type().to_string());
            let mut bytes = Vec::new();
            match std::io::Read::read_to_end(&mut std::io::Read::take(answer.into_reader(), LARGEST + 1), &mut bytes) {
                Ok(_) => as_address(status, &kind, &bytes).map_or(Thumbnail::None, |a| Thumbnail::Here(a.into())),
                Err(_) => Thumbnail::Failed(Instant::now()),
            }
        }
        Err(ureq::Error::Status(400..=428, _)) => Thumbnail::None,
        Err(_) => Thumbnail::Failed(Instant::now()),
    }
}

fn as_address(status: u16, kind: &str, bytes: &[u8]) -> Option<String> {
    let known = ["image/webp", "image/jpeg", "image/png"].contains(&kind);
    (status == 200 && known && !bytes.is_empty() && bytes.len() as u64 <= LARGEST).then(|| format!("data:{kind};base64,{}", vinny::util::base64(bytes)))
}

/// Any thread.
fn draw_again(messages: Vec<u64>) {
    if messages.is_empty() { return; }
    for message in messages { row::redraw_soon(message); }
    // For a message drawn elsewhere than in a chat.
    crate::window_refresh::soon(row::any_app().unwrap_or(0));
}

// ------------------------------------------------------------------ the card

type Record = [u64; RECORD];
type Card = unsafe extern "C-unwind" fn(u64, *const Record, u64) -> u64;

/// In place of [`CARD`].
unsafe extern "C-unwind" fn card(message: u64, record: *const Record, env: u64) -> u64 {
    let theirs: Card = std::mem::transmute(CARD_BEFORE.load(Ordering::Relaxed) as usize);
    let Some(options) = Settings::now().filter(|_| READY.load(Ordering::Relaxed)) else { return theirs(message, record, env) };
    let plan = catch_unwind(AssertUnwindSafe(|| {
        let video = video(&*record)?;
        let plan = store().plan(options, video, message, (*record)[INDEX], Instant::now());
        work();
        Some((video, plan?))
    })).ok().flatten();
    let Some((video, plan)) = plan else { return theirs(message, record, env) };
    let drawn = if plan.title.is_some() || plan.picture.is_some() {
        // Never dropped: what is in it stays Discord's, or Vinny's.
        let mut copy = std::mem::ManuallyDrop::new(*record);
        if let Some(text) = &plan.title && let Some(title) = catch_unwind(AssertUnwindSafe(|| title(video, text, copy[LINK] != 0))).ok().flatten() {
            copy[TITLE..TITLE + TITLE_WORDS].copy_from_slice(title);
        }
        if let Some(picture) = &plan.picture { put_picture(&mut copy, picture); }
        theirs(message, &*copy, env)
    } else { theirs(message, record, env) };
    let Some(number) = plan.number else { return drawn };
    let button = catch_unwind(AssertUnwindSafe(|| button(number, plan.shown))).ok().flatten();
    match button { Some(button) => Node(drawn).child(button).0, None => drawn }
}

/// The video of a YouTube embed.
unsafe fn video(record: &Record) -> Option<Video> {
    if record[PICTURE] == NO_PICTURE || !matches!(record[PLAYED_BY] as u8, 1 | 2) || record[PROVIDER_THERE] == -2i64 as u64 { return None; }
    if text(record[PROVIDER].checked_add(16)?, record[PROVIDER + 1])? != "YouTube" { return None; }
    plugin::video_id(text(record[PLAYER + 1], record[PLAYER + 2])?)?.as_bytes().try_into().ok()
}

/// A text of Discord's, alive as long as the record.
unsafe fn text<'a>(at: u64, len: u64) -> Option<&'a str> {
    if at < 0x1000 || len > 2048 { return None; }
    std::str::from_utf8(std::slice::from_raw_parts(at as *const u8, len as usize)).ok()
}

/// Another address for the picture; its size and its player stay.
fn put_picture(record: &mut Record, address: &str) {
    record[INSTEAD] = u64::MAX;
    record[ADDRESS..ADDRESS + 3].copy_from_slice(&[address.len() as u64, address.as_ptr() as u64, address.len() as u64]);
}

// ------------------------------------------------------------------ the title

type Title = [u64; TITLE_WORDS];
/// A node of a parsed text: its kind, then for a text a String, for one that holds others where they are.
type ParsedNode = [u64; 0x58 / 8];

thread_local! {
    /// shortcut: titles made are kept until Discord closes (some KB for each video seen), drop them if that ever shows.
    static TITLES: RefCell<HashMap<(Video, bool), &'static Title>> = RefCell::new(HashMap::new());
}

/// The title as Discord draws one. Main thread, in a draw.
unsafe fn title(video: Video, words: &str, link: bool) -> Option<&'static Title> {
    if let Some(made) = TITLES.with_borrow(|t| t.get(&(video, link)).copied()) { return Some(made); }
    let made: &'static Title = Box::leak(Box::new(make_title(words, link)));
    TITLES.with_borrow_mut(|t| t.insert((video, link), made));
    Some(made)
}

unsafe fn make_title(words: &str, link: bool) -> Title {
    let nodes = f::<unsafe extern "C-unwind" fn(*const u8, usize, *const [u8; 0x50]) -> [u64; 3]>(PARSE)(words.as_ptr(), words.len(), &rules(link));
    let parsed = std::slice::from_raw_parts(if nodes[2] == 0 { 8 as *const ParsedNode } else { nodes[1] as *const ParsedNode }, nodes[2] as usize);
    // A mention or the like needs what only the chat has: then the words as they are.
    let plain: [ParsedNode; 1] = [plain_node(words)];
    let made = make(if needs_nothing(parsed, 0) { parsed } else { &plain }, link);
    f::<unsafe extern "C-unwind" fn(*const [u64; 3])>(DROP_NODES)(&nodes);
    made
}

unsafe fn make(nodes: &[ParsedNode], link: bool) -> Title {
    // Asked about mentions, custom emoji and the like, which `needs_nothing` keeps out.
    unsafe extern "C-unwind" fn nobody() -> u64 { 0 }
    static RESOLVER: [unsafe extern "C-unwind" fn() -> u64; 64] = [nobody; 64];
    type Make = unsafe extern "C-unwind" fn(*const ParsedNode, usize, *const Options, *const u8, *const u8, u32) -> Title;
    let options = options(link);
    let resolver = RESOLVER.as_ptr() as *const u8;
    f::<Make>(MAKE)(nodes.as_ptr(), nodes.len(), &options, resolver, resolver, 0)
}

/// A text node that borrows its words: copied by [`MAKE`], never dropped.
fn plain_node(words: &str) -> ParsedNode {
    let mut node = [0; 0x58 / 8];
    node[1..4].copy_from_slice(&[words.len() as u64, words.as_ptr() as u64, words.len() as u64]);
    node
}

/// Whether these are only words, styles and emoji of the keyboard.
unsafe fn needs_nothing(nodes: &[ParsedNode], depth: usize) -> bool {
    depth < 32 && nodes.iter().all(|n| match n[0] as u8 {
        0 | 21 => true,
        1..=5 | 7 | 8 => n[3] == 0 || needs_nothing(std::slice::from_raw_parts(n[2] as *const ParsedNode, n[3] as usize), depth + 1),
        _ => false,
    })
}

/// The rules `+0xd6e1194` reads an embed's title with.
fn rules(link: bool) -> [u8; 0x50] {
    let mut r = [0; 0x50];
    (r[0x40], r[0x48]) = (2, if link { 4 } else { 3 });
    r
}

/// The options `+0x7ae480c` makes an embed's title with.
#[repr(C, align(8))]
struct Options([u8; 0x60]);
fn options(link: bool) -> Options {
    let mut o = [0; 0x60];
    o[0x28..0x2c].fill(0xff);
    (o[0x4a], o[0x4e], o[0x4f], o[0x59]) = (link as u8, !link as u8, 1, 0xff);
    Options(o)
}

// ------------------------------------------------------------------ the button

/// Vencord's: 24 px, 0.75rem from the card's top and right edge.
const SIZE: f32 = 24.0;
const EDGE: f32 = 12.0;
static TABLE: Table = Table::new(draw);

const TAG: u64 = 0x4441_5257_0000_0000;
pub fn owns(action: u64) -> bool { action >> 32 == TAG >> 32 }

/// DeArrow's logo (dearrow.ajay.app/logo.svg), as Vencord has it, with its colours and what CSS's `grayscale(1)` makes of them.
const LOGO: [(&str, u32, u32); 3] = [
    ("M36 18.302c0 4.981-2.46 9.198-5.655 12.462s-7.323 5.152-12.199 5.152s-9.764-1.112-12.959-4.376S0 23.283 0 18.302s2.574-9.38 5.769-12.644S13.271 0 18.146 0s9.394 2.178 12.589 5.442C33.931 8.706 36 13.322 36 18.302z", 0x1213bd, 0x1f1f1f),
    ("m 30.394282,18.410186 c 0,3.468849 -1.143025,6.865475 -3.416513,9.137917 -2.273489,2.272442 -5.670115,2.92874 -9.137918,2.92874 -3.467803,0 -6.373515,-1.147212 -8.6470033,-3.419654 -2.2734888,-2.272442 -3.5871299,-5.178154 -3.5871299,-8.647003 0,-3.46885 0.9420533,-6.746149 3.2144954,-9.0196379 2.2724418,-2.2734888 5.5507878,-3.9513905 9.0196378,-3.9513905 3.46885,0 6.492841,1.9322561 8.76633,4.204698 2.273489,2.2724424 3.788101,5.2974804 3.788101,8.7663304 z", 0x88c9f9, 0xbfbfbf),
    ("m 23.95823,17.818306 c 0,3.153748 -2.644888,5.808102 -5.798635,5.808102 -3.153748,0 -5.599825,-2.654354 -5.599825,-5.808102 0,-3.153747 2.446077,-5.721714 5.599825,-5.721714 3.153747,0 5.798635,2.567967 5.798635,5.721714 z", 0x0a62a5, 0x545454),
];

fn logo(on: bool, size: f32) -> Extra {
    let paths = LOGO.iter().map(|&(d, colour, grey)| (d, Colour::Rgb(if on { colour } else { grey }))).collect();
    Extra { look: Look::Icon { view_box: [0.0, 0.0, 36.0, 36.0], width: size, height: size, paths }, tooltip: None, gap_before: 0.0, gap_after: 0.0 }
}

unsafe fn button(number: u32, on: bool) -> Option<Node> {
    if !ui::enabled() { return None; }
    let (zoom, _) = row::scales()?;
    // The lowest bit says how it looks, so the picture's name changes with it.
    let what = TAG | (number as u64) << 1 | on as u64;
    let mut node = name_extras::own(what, SIZE * zoom, SIZE * zoom, &TABLE);
    if node == 0 { return None; }
    let style = f::<unsafe extern "C-unwind" fn(*mut u64) -> *mut u8>(crate::translation_row::STYLE)(&mut node);
    ui::Style::at(style).absolute().top(EDGE * zoom).right(EDGE * zoom);
    let tip = if on { "This embed has been dearrowed, click to restore" } else { "Click to dearrow" };
    Some(Node(name_extras::with_tip(node, &format!("vinny-dearrow-{number}"), tip)))
}

unsafe extern "C-unwind" fn draw(what: *const Picture, _window: u64, app: u64) -> Element {
    let what = *what;
    let mut button = ui::div();
    let style = ui::style(&mut button);
    style.size(what.width, what.height);
    if HAND.load(Ordering::Relaxed) { style.pointing_hand(); }
    // It doesn't block the mouse: Discord's box around it shows the tooltip while that is hovered.
    ui::on_press(&mut button, what.number());
    ui::add_div(&mut button, name_extras::build_div(&logo(what.number() & 1 != 0, what.width), app));
    ui::finish(button)
}

/// A press on a button.
pub fn clicked(action: u64, app: u64) {
    if !matches!(crate::overlay::pressed_with(), crate::overlay::Button::Left { .. }) { return; }
    // SAFETY: the App of the event being handed out.
    unsafe { ((app + PROPAGATE) as *mut u8).write(0) };
    let Some(options) = Settings::now() else { return };
    let message = store().press((action as u32) >> 1, options.by_default);
    draw_again(message.into_iter().collect());
}

// ------------------------------------------------------------------ installing

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &RELIED)?;
    name_extras::prepare(m, slide)?;
    vinny_hook::points::hookable(m, m.text_base + CARD.0)?;
    match row::prepare(m, slide, &crate::connections::CURSOR) {
        Ok(()) => HAND.store(true, Ordering::Relaxed),
        Err(e) => crate::log(&format!("Dearrow: no hand cursor over the button: {e}")),
    }
    // SAFETY: the code there is what the arguments were read from.
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + CARD.0) as usize, card as *const () as usize)? };
    CARD_BEFORE.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    READY.store(true, Ordering::Release);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: Video = *b"dQw4w9WgXcQ";
    const ALL: Settings = Settings { button: true, titles: true, thumbnails: true, by_default: true };

    fn has() -> Answer { Answer::Has(Branding { title: Some("New".into()), thumbnail: Some("https://a.b/c".into()) }, Thumbnail::Unasked) }
    fn video_of(n: usize) -> Video { format!("{n:011}").as_bytes().try_into().unwrap() }

    #[test]
    fn options_come_from_the_tweak() {
        assert_eq!(settings("dearrow:1:1:1:1"), Some(ALL));
        assert_eq!(settings("dearrow:0:1:0:0"), Some(Settings { button: false, titles: true, thumbnails: false, by_default: false }));
        for bad in ["dearrow:1:1:1", "dearrow:1:1:1:1:1", "dearrow:1:1:1:2", "dearrow", "x:1:1:1:1"] { assert_eq!(settings(bad), None, "{bad}"); }
        // One test changes it: `Settings::now` is read by nothing else here.
        assert_eq!(Settings::now(), None);
        for s in [ALL, Settings { titles: false, ..ALL }, Settings { button: false, by_default: false, ..ALL }] {
            OPTIONS.store(s.bits(), Ordering::Relaxed);
            assert_eq!(Settings::now(), Some(s));
        }
        OPTIONS.store(0, Ordering::Relaxed);
    }

    #[test]
    fn a_video_is_asked_about_once_and_its_messages_drawn_again() {
        let (mut s, now) = (Store::default(), Instant::now());
        for message in [1, 2, 1] { assert_eq!(s.plan(ALL, ID, message, 0, now), None, "Discord's until the answer is there"); }
        assert_eq!(s.jobs, [Job::Branding(ID)]);
        let mut again = s.answered(ID, has());
        again.sort();
        assert_eq!(again, [1, 2]);
        s.jobs.clear();
        let plan = s.plan(ALL, ID, 1, 0, now).unwrap();
        assert_eq!((plan.shown, plan.title.as_deref(), plan.picture, plan.number), (true, Some("New"), None, Some(0)), "the title doesn't wait for the picture");
        assert_eq!(s.plan(ALL, ID, 1, 1, now).unwrap().number, Some(1), "each embed has its button");
        assert_eq!(s.jobs, [Job::Thumbnail(ID)]);
        assert_eq!(s.picture(ID, Thumbnail::Here("data:x".into())), [1]);
        assert_eq!(s.plan(ALL, ID, 1, 0, now).unwrap().picture.as_deref(), Some("data:x"));
        assert_eq!(s.jobs.len(), 1);
    }

    #[test]
    fn a_press_turns_one_embed_around_and_back() {
        let (mut s, now) = (Store::default(), Instant::now());
        s.answered(ID, has());
        s.plan(ALL, ID, 1, 0, now);
        s.plan(ALL, ID, 2, 0, now);
        assert_eq!(s.press(0, true), Some(1));
        assert_eq!(s.plan(ALL, ID, 1, 0, now), Some(Plan { shown: false, title: None, picture: None, number: Some(0) }));
        assert!(s.plan(ALL, ID, 2, 0, now).unwrap().shown);
        s.press(0, true);
        assert!(s.plan(ALL, ID, 1, 0, now).unwrap().title.is_some());
        assert_eq!(s.press(9, true), None);
        let off = Settings { by_default: false, ..ALL };
        assert!(!s.plan(off, ID, 3, 0, now).unwrap().shown);
        assert_eq!(s.press(2, false), Some(3));
        assert!(s.plan(off, ID, 3, 0, now).unwrap().shown);
    }

    #[test]
    fn only_what_was_chosen_is_replaced_and_fetched() {
        let (mut s, now) = (Store::default(), Instant::now());
        s.answered(ID, has());
        let titles = Settings { thumbnails: false, button: false, ..ALL };
        assert_eq!(s.plan(titles, ID, 1, 0, now), Some(Plan { shown: true, title: Some("New".into()), picture: None, number: None }));
        s.plan(Settings { by_default: false, ..ALL }, ID, 1, 0, now);
        assert!(s.jobs.is_empty(), "no picture that isn't drawn");
        let thumbnails = Settings { titles: false, ..ALL };
        assert_eq!(s.plan(thumbnails, ID, 1, 0, now), Some(Plan { shown: true, title: None, picture: None, number: Some(0) }), "the button is there either way");
        assert_eq!(s.jobs, [Job::Thumbnail(ID)]);
        s.picture(ID, Thumbnail::None);
        s.plan(thumbnails, ID, 1, 0, now);
        assert_eq!(s.jobs.len(), 1, "DeArrow has none: not again");
    }

    #[test]
    fn no_answer_is_asked_for_again_later_and_nothing_never() {
        let (mut s, now) = (Store::default(), Instant::now());
        s.answered(ID, Answer::Failed(now));
        assert_eq!(s.plan(ALL, ID, 1, 0, now), None);
        assert!(s.jobs.is_empty());
        s.plan(ALL, ID, 1, 0, now + AGAIN);
        assert_eq!(s.jobs, [Job::Branding(ID)]);
        // Switched off before it was asked, then on.
        s.forget_jobs();
        s.plan(ALL, ID, 1, 0, now);
        assert_eq!(s.jobs, [Job::Branding(ID)]);
        s.jobs.clear();
        s.answered(ID, Answer::Nothing);
        assert_eq!(s.plan(ALL, ID, 1, 0, now + AGAIN * 9), None);
        assert!(s.jobs.is_empty());
    }

    #[test]
    fn old_pictures_make_room() {
        let mut s = Store::default();
        for n in 0..=KEPT {
            s.answered(video_of(n), has());
            s.picture(video_of(n), Thumbnail::Here("data:x".into()));
        }
        assert_eq!(s.pictures.len(), KEPT);
        assert!(matches!(s.videos[&video_of(0)], Answer::Has(_, Thumbnail::Unasked)));
        assert!(matches!(s.videos[&video_of(1)], Answer::Has(_, Thumbnail::Here(_))));
    }

    #[test]
    fn only_a_picture_that_is_there_is_taken() {
        assert_eq!(as_address(200, "image/webp", b"RIFF").as_deref(), Some("data:image/webp;base64,UklGRg=="));
        assert_eq!(as_address(204, "image/webp", b""), None);
        assert_eq!(as_address(200, "image/webp", b""), None);
        assert_eq!(as_address(200, "text/html", b"x"), None);
        assert_eq!(as_address(200, "image/svg+xml", b"x"), None);
    }

    #[test]
    fn a_youtube_embed_is_known_by_its_record() {
        let shared = |t: &str| { let mut b = vec![0u8; 16]; b.extend(t.as_bytes()); b };
        let (youtube, other) = (shared("YouTube"), shared("Vimeo"));
        let player = "https://www.youtube.com/embed/dQw4w9WgXcQ";
        let mut r = [0u64; RECORD];
        (r[PROVIDER], r[PROVIDER + 1], r[PLAYED_BY]) = (youtube.as_ptr() as u64, 7, 0xff00 | 1);
        (r[PLAYER + 1], r[PLAYER + 2]) = (player.as_ptr() as u64, player.len() as u64);
        unsafe {
            assert_eq!(video(&r), Some(ID));
            assert_eq!(video(&{ let mut r = r; r[PICTURE] = NO_PICTURE; r }), None);
            assert_eq!(video(&{ let mut r = r; r[PLAYED_BY] = 0; r }), None, "Discord's own player");
            assert_eq!(video(&{ let mut r = r; r[PROVIDER_THERE] = -2i64 as u64; r }), None);
            assert_eq!(video(&{ let mut r = r; (r[PROVIDER], r[PROVIDER + 1]) = (other.as_ptr() as u64, 5); r }), None);
        }
        let before = r;
        put_picture(&mut r, "data:x");
        let changed: Vec<usize> = (0..RECORD).filter(|&i| r[i] != before[i]).collect();
        assert_eq!(changed, [4, 5, 6, 10]);
    }

    #[test]
    fn a_title_that_needs_the_chat_is_drawn_as_words() {
        let words = plain_node("hi");
        let holding = |kind: u64, inside: &[ParsedNode]| { let mut n = [0; 11]; (n[0], n[2], n[3]) = (kind, inside.as_ptr() as u64, inside.len() as u64); n };
        let (inside, mention) = ([words], [holding(9, &[])]);
        unsafe {
            assert!(needs_nothing(&[words, holding(2, &inside), holding(3, &[])], 0));
            assert!(!needs_nothing(&mention, 0) && !needs_nothing(&[holding(2, &mention)], 0));
        }
        let (r, o) = (rules(true), options(true).0);
        assert_eq!((r[0x40], r[0x48], rules(false)[0x48]), (2, 4, 3));
        assert_eq!((o[0x28], o[0x4a], o[0x4e], o[0x4f], o[0x58], o[0x59]), (0xff, 1, 0, 1, 0, 0xff));
    }

    #[test]
    fn presses_on_the_button_are_nobody_elses() {
        let theirs = [crate::hidden_page::owns, crate::who_reacted::owns, crate::question::owns, crate::server_list::owns, crate::pin_dms::owns, crate::typing_list::owns,
            crate::translate_dialog::owns, crate::category_dialog::owns, crate::permissions_dialog::owns, crate::member_permissions::owns, crate::drive_upload::owns,
            crate::timestamp_picker::owns, crate::raw_dialog::owns, crate::server_info_dialog::owns, crate::review_dialog::owns, crate::review_card::owns, crate::connections::owns];
        assert!(theirs.iter().all(|owns| !owns(TAG) && !owns(TAG | 0xffff_ffff)));
        assert!(owns(TAG | 0xffff_ffff) && !owns(TAG + (1 << 32)));
    }

    /// `cargo test -p vinny-loader -- --ignored dearrow::`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain(RELIED).chain(crate::connections::CURSOR) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        vinny_hook::points::hookable(&m, m.text_base + CARD.0).unwrap();
    }

    /// `cargo test -p vinny-loader -- --ignored dearrow::`: asks DeArrow about a well-known video.
    #[test]
    #[ignore]
    fn dearrow_answers_as_expected() {
        let (status, body) = crate::native::fetch(&plugin::question(name(&ID)), None);
        let found = plugin::branding(name(&ID), status, &body).expect("a title or a thumbnail");
        if let Some(address) = found.thumbnail {
            assert!(matches!(fetch_picture(&address), Thumbnail::Here(a) if a.starts_with("data:image/")));
        }
        let none = fetch_picture("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=dQw4w9WgXcQ&time=101.123");
        assert!(matches!(none, Thumbnail::None), "{none:?}");
    }
}
