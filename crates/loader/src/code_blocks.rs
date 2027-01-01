//! ShikiCodeblocks: code blocks get a VS Code theme's colours, a language title and line numbers.
//!
//! Research: `vault/Research/Code Plugins - Shiki.md`.
//!
//! Stable 2.0.102170 [V]: `+0x7af0244` highlights every code block Discord draws: (language,
//! its length, code, its length, flag) and, in x8, where to put
//! `Option<(String, Vec<(Range<usize>, Style)>)>`. The `String` is what the block shows (the
//! `ansi` language takes its escapes out of it); the copy button keeps the message's own code.
//! `Style` is either a token class or (tag 1) four flags and two colours, which
//! `+0xa1a45d4` turns into gpui's highlight. So the block is Discord's, and Vinny gives it the
//! text and the colours.
//!
//! Stable 2.0.102170 [V]: `+0x7a97148` builds a message's code block: (code, its length,
//! that `Option` or null, two words, a word, the drawing context, a flag) and gives the box.
//! The context holds the block's colours as `0xRRGGBBAA` words. For its own blocks Vinny puts
//! the theme's there for the call; an untagged block, which the highlighter is never asked
//! about, gets Vinny's numbered text here. A message keeps its parsed tree, with the result in
//! it, so for messages the highlighter's hook only notes the tag (also while the plugin is off:
//! the builder isn't told it) and the builder's puts Vinny's block in at every draw. `+0x7a8ae84` builds the Copy button, which Vinny
//! moves to Vencord's corner.
//!
//! Stable 2.0.102170 [V]: `+0x654f1d4` gives a text file's preview its highlighted text, kept per
//! file: (what is kept, language, its length, text, its length, flag) and x8 as above. Vinny
//! answers it, and fills the card around the text in the theme's background.
//!
//! The highlighter's third caller (`+0x619dfb8`) is the message box, which keeps Discord's.
//!
//! The hook never waits: the first time a block is seen it shows as Discord's, a worker thread
//! fetches what it needs and colours it, and the rows are made anew. Downloads are untrusted:
//! https only, sizes capped, parsed by `vinny::textmate`, which bounds its own work.
//! No code and no language tag is ever logged (D15).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use vinny::plugins::shiki_codeblocks::{self as shiki, Block, Discords, Language, Settings};
use vinny::textmate::{Registry, Theme};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// The highlighter. Replaced.
const HIGHLIGHT: Range = (0x7af0244, 0x7af051c, 0x492ae9e269379b0b);
/// Its caller for messages (its return address is relied on), and for files' previews. The
/// second is replaced,
const MARKUP: Range = (0x7ae7dd0, 0x7ae8a14, 0xef3cda0d4970eb18);
const PREVIEW: Range = (0x654f1d4, 0x654f518, 0x3b7f85772cd1447c);
/// what reads the result (its layout), and makes a style's colours,
const CODE_BLOCK: Range = (0x7a97148, 0x7a97984, 0x4b5b0508a1809c09);
const STYLE: Range = (0xa1a45d4, 0xa1a46c0, 0x19c3fa31033ed5c4);
const COLOUR: Range = (0xa0f9868, 0xa0f99d0, 0xfd5df01d6bf3209c);
/// and what fills a result (tags and offsets): `ansi`, and the token classes.
const ANSI: Range = (0x7aeff50, 0x7af0240, 0xca0557d342ac797f);
const CLASSES: Range = (0x7ad963c, 0x7ad9978, 0xb3463735248b39c3);
/// The Copy button, and a box's style. Replaced and called.
const COPY_BUTTON: Range = (0x7a8ae84, 0x7a8b310, 0x5785579efde1c8d8);
const BOX_STYLE: Range = (0x7f6a9a0, 0x7f6aa3c, 0x14f47e3678dac158);
/// (box, what it takes its colours from) -> the box: the last thing done to the box around a
/// preview's text. Replaced. And what builds the card: it asks for the text first.
const CARD_LOOK: Range = (0x66a1608, 0x66a167c, 0x878c87ef7568032f);
const CARD: Range = (0x655df04, 0x655fecc, 0x677e64fc19a6a294);
const GUARDS: [Range; 12] = [CARD_LOOK, CARD, HIGHLIGHT, MARKUP, PREVIEW, CODE_BLOCK, STYLE, COLOUR, ANSI, CLASSES, COPY_BUTTON, BOX_STYLE];

/// The drawing context's colours of a code block [V]: fill, edge, text without its own.
const FILL: usize = 0x2dc;
const EDGE: usize = 0x414;
const TEXT: usize = 0xcc0;
/// A box's edges (`Style::top` and its siblings).
const TOP: usize = 0x1c8;
const BOTTOM: usize = 0x1d8;

/// The return address of the messages' call.
const FROM_MARKUP: u64 = 0x7ae8878;

const SPAN: usize = 0x28;
/// `Option::None` in the `String`'s capacity.
const NONE: u64 = u64::MAX;

const LARGEST_LIST: u64 = 1 << 20;
const LARGEST_THEME: u64 = 1 << 20;
const LARGEST_GRAMMAR: u64 = 4 << 20;
/// Longer blocks keep Discord's look.
const LARGEST_CODE: usize = 50_000;
const MOST_LINES: usize = 2_000;
/// Blocks kept, and the bytes of their text; past either, all are made again as they're drawn.
const KEPT: usize = 300;
const KEPT_BYTES: usize = 4 << 20;
const BUDGET: Duration = Duration::from_secs(5);
/// A download that failed is left alone this long.
const AGAIN: Duration = Duration::from_secs(120);

/// `Option<(String, Vec<Span>)>`: capacity, pointer, length of each.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Out([u64; 6]);

static ON: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BASE: AtomicU64 = AtomicU64::new(0);
static BUILDER: AtomicU64 = AtomicU64::new(0);
static BUTTON: AtomicU64 = AtomicU64::new(0);
static PREVIEWS: AtomicU64 = AtomicU64::new(0);
static CARD_LOOKS: AtomicU64 = AtomicU64::new(0);
/// The language tag of the code blocks Discord parsed, by their code's hash.
/// shortcut: two blocks with the same code and other tags share the last one's.
static TAGS: Mutex<Option<HashMap<u64, String>>> = Mutex::new(None);
const MOST_TAGS: usize = 5_000;
thread_local! {
    /// Set while Discord builds one of Vinny's blocks.
    static OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The fill for the box of the preview Vinny just gave the text of, `0xRRGGBBAA`.
    static PREVIEW_FILL: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}
static STATE: Mutex<Option<State>> = Mutex::new(None);

struct State {
    settings: Settings,
    /// Changes with the settings, so late work is dropped.
    generation: u64,
    /// `None`: being made. `Some(None)`: Discord's look.
    blocks: HashMap<u64, Option<Option<Arc<Block>>>>,
    bytes: usize,
    jobs: Sender<Job>,
}

struct Job { key: u64, generation: u64, lang: String, code: String, discords_knows: bool, settings: Settings }

fn state() -> MutexGuard<'static, Option<State>> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }

/// The plugin was switched on (with its settings) or off. Any thread.
pub fn set(settings: Option<Settings>) {
    let mut state = state();
    let was_on = ON.swap(settings.is_some(), Ordering::Relaxed);
    match settings {
        Some(settings) => match state.as_mut() {
            // Switched on again: what is on screen was drawn without it, so it is drawn afresh.
            Some(s) if s.settings == settings => if was_on { return },
            Some(s) => {
                s.settings = settings;
                s.generation += 1;
                s.blocks.clear();
                s.bytes = 0;
            }
            None => {
                let (jobs, queue) = std::sync::mpsc::channel();
                if std::thread::Builder::new().name("shiki".into()).spawn(move || work(queue)).is_err() {
                    ON.store(false, Ordering::Relaxed);
                    return;
                }
                *state = Some(State { settings, generation: 0, blocks: HashMap::new(), bytes: 0, jobs });
            }
        },
        None => if let Some(s) = state.as_mut() {
            s.generation += 1;
            s.blocks.clear();
            s.bytes = 0;
        },
    }
    drop(state);
    redraw();
}

fn redraw() { crate::window_refresh::rows_soon(crate::message_row::any_app().unwrap_or(0)); }

// ------------------------------------------------------------------ the hook

/// Passes the return address on, in the free sixth argument. x8 stays.
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C" fn entry() {
    std::arch::naked_asm!("mov x5, x30", "b {highlight}", highlight = sym highlight)
}

type Highlight = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> Out;

unsafe extern "C-unwind" fn highlight(lang: u64, lang_len: u64, code: u64, code_len: u64, flag: u64, from: u64) -> Out {
    let original: Highlight = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    if from == BASE.load(Ordering::Relaxed) + FROM_MARKUP && (1..=64).contains(&lang_len) && (1..=LARGEST_CODE as u64).contains(&code_len) {
        let _ = std::panic::catch_unwind(|| note_tag(unsafe { words(lang, lang_len) }?, unsafe { words(code, code_len) }?));
    }
    unsafe { original(lang, lang_len, code, code_len, flag) }
}

/// A `&str` Discord is about to read itself.
unsafe fn words<'a>(at: u64, len: u64) -> Option<&'a str> {
    if len == 0 { return Some(""); }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) }).ok()
}

type Preview = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64) -> Out;

unsafe extern "C-unwind" fn preview(kept: u64, lang: u64, lang_len: u64, code: u64, code_len: u64, flag: u64) -> Out {
    let original: Preview = unsafe { std::mem::transmute(PREVIEWS.load(Ordering::Relaxed) as usize) };
    let theirs = || unsafe { original(kept, lang, lang_len, code, code_len, flag) };
    PREVIEW_FILL.set(None);
    if !ON.load(Ordering::Relaxed) || lang_len > 64 || code_len > LARGEST_CODE as u64 { return theirs(); }
    let ours = std::panic::catch_unwind(|| {
        let (lang, code) = unsafe { (words(lang, lang_len)?, words(code, code_len)?) };
        // Whether Discord has the language isn't known before it is asked: it has most.
        let block = wanted(lang, code, !lang.is_empty())?;
        Some((out(&block)?, rgba(block.background, block.alpha)))
    });
    match ours {
        Ok(Some((out, fill))) => { PREVIEW_FILL.set(Some(fill)); out }
        _ => theirs(),
    }
}

type CardLook = unsafe extern "C-unwind" fn(u64, u64) -> u64;

unsafe extern "C-unwind" fn card_look(element: u64, colours: u64) -> u64 {
    let original: CardLook = unsafe { std::mem::transmute(CARD_LOOKS.load(Ordering::Relaxed) as usize) };
    let mut element = unsafe { original(element, colours) };
    if let Some(fill) = PREVIEW_FILL.take() {
        unsafe { crate::ui::Style::at(box_style(&mut element)).background(crate::message_row::colour_of(fill, 1.0)) };
    }
    element
}

/// The `StyleRefinement` of a box of Discord's.
unsafe fn box_style(element: &mut u64) -> *mut u8 {
    let get: unsafe extern "C-unwind" fn(*mut u64) -> *mut u8 = unsafe { std::mem::transmute((BASE.load(Ordering::Relaxed) + BOX_STYLE.0) as usize) };
    unsafe { get(element) }
}

fn key(lang: &str, code: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (lang, code).hash(&mut hasher);
    hasher.finish()
}

fn tags() -> MutexGuard<'static, Option<HashMap<u64, String>>> { TAGS.lock().unwrap_or_else(|e| e.into_inner()) }

fn note_tag(lang: &str, code: &str) -> Option<()> {
    let mut tags = tags();
    let tags = tags.get_or_insert_default();
    if tags.len() >= MOST_TAGS { tags.clear(); }
    tags.insert(key("", code.strip_suffix('\n').unwrap_or(code)), lang.into());
    Some(())
}

type Builder = unsafe extern "C-unwind" fn(u64, u64, *const Out, u64, u64, u64, *mut u8, u64) -> u64;
type Button = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64;

/// The context's colours, put back when dropped.
struct Colours(*mut u8, [u32; 3]);

impl Colours {
    /// # Safety
    /// `context` is the builder's live drawing context.
    unsafe fn set(context: *mut u8, fill: u32, text: u32) -> Colours {
        let at = |o: usize| unsafe { context.add(o) as *mut u32 };
        let was = unsafe { [at(FILL).read(), at(EDGE).read(), at(TEXT).read()] };
        unsafe {
            at(FILL).write(fill);
            at(EDGE).write(0);
            at(TEXT).write(text);
        }
        Colours(context, was)
    }
}

impl Drop for Colours {
    fn drop(&mut self) {
        for (o, c) in [FILL, EDGE, TEXT].into_iter().zip(self.1) {
            unsafe { (self.0.add(o) as *mut u32).write(c) };
        }
    }
}

fn rgba(c: [u8; 3], alpha: u8) -> u32 { u32::from_be_bytes([c[0], c[1], c[2], alpha]) }

/// What the builder is to draw instead. `discords`: Discord's highlighter coloured it.
fn for_builder(code: &str, discords: bool) -> Option<Arc<Block>> {
    let untagged = key("", code.strip_suffix('\n').unwrap_or(code));
    let lang = tags().as_ref().and_then(|t| t.get(&untagged).cloned()).unwrap_or_default();
    // The tag was forgotten.
    if lang.is_empty() && discords { return None; }
    wanted(&lang, code, discords)
}

/// Vinny's block of `code`, once it is made; until then, or if there is none, Discord's stays.
/// `discords`: Discord's highlighter has the language.
fn wanted(lang: &str, code: &str, discords: bool) -> Option<Arc<Block>> {
    let code = code.strip_suffix('\n').unwrap_or(code);
    if code.is_empty() || code.len() > LARGEST_CODE || code.split('\n').take(MOST_LINES + 1).count() > MOST_LINES { return None; }
    let mut state = state();
    let s = state.as_mut()?;
    match s.settings.discords {
        Discords::Always => return None,
        // Vencord numbers an untagged block unless Discord's highlighter is preferred.
        Discords::Primary if lang.is_empty() => return None,
        _ => {}
    }
    let key = key(lang, code);
    if let Some(made) = s.blocks.get(&key) { return made.clone().flatten(); }
    s.blocks.insert(key, None);
    let _ = s.jobs.send(Job { key, generation: s.generation, lang: lang.into(), code: code.into(), discords_knows: discords, settings: s.settings.clone() });
    None
}

unsafe extern "C-unwind" fn build_block(code: u64, code_len: u64, highlighted: *const Out, a: u64, b: u64, c: u64, context: *mut u8, d: u64) -> u64 {
    let original: Builder = unsafe { std::mem::transmute(BUILDER.load(Ordering::Relaxed) as usize) };
    let theirs = || unsafe { original(code, code_len, highlighted, a, b, c, context, d) };
    if !ON.load(Ordering::Relaxed) || context.is_null() { return theirs(); }
    let found = std::panic::catch_unwind(|| {
        // `&str`s Discord is about to read itself.
        let bytes = |at: u64, len: u64| unsafe { std::slice::from_raw_parts(at as *const u8, len as usize) };
        let discords = unsafe { highlighted.as_ref() }.is_some_and(|o| o.0[0] != NONE);
        for_builder(std::str::from_utf8(bytes(code, code_len)).ok()?, discords)
    });
    let Ok(Some(block)) = found else { return theirs() };
    // Lent to the builder, which copies what it draws. The box is filled, so no text is: a
    // see-through fill stays even.
    let list: Vec<u8> = block.runs.iter().flat_map(|&(start, end, style)| span(start, end, style)).collect();
    let lent = Out([block.text.len() as u64, block.text.as_ptr() as u64, block.text.len() as u64, block.runs.len() as u64, list.as_ptr() as u64, block.runs.len() as u64]);
    let _colours = unsafe { Colours::set(context, rgba(block.background, block.alpha), rgba(block.foreground, 255)) };
    let outer = OURS.replace(true);
    let element = unsafe { original(code, code_len, &lent, a, b, c, context, d) };
    OURS.set(outer);
    element
}

/// Vencord's corner: bottom right, flush. Discord's button is at the top right.
///
/// # Safety
/// `style` is a `StyleRefinement` of this build.
unsafe fn to_the_corner(style: *mut u8) {
    unsafe {
        let unset = (style.add(BOTTOM) as *const u64).read_unaligned();
        (style.add(TOP) as *mut u64).write_unaligned(unset);
        let style = crate::ui::Style::at(style);
        style.bottom(0.0).right(0.0);
    }
}

unsafe extern "C-unwind" fn copy_button(a: u64, code: u64, code_len: u64, context: u64) -> u64 {
    let original: Button = unsafe { std::mem::transmute(BUTTON.load(Ordering::Relaxed) as usize) };
    let mut element = unsafe { original(a, code, code_len, context) };
    if OURS.get() {
        unsafe { to_the_corner(box_style(&mut element)) };
    }
    element
}

/// A span as Discord keeps it: the range, the tag of its own colours, bold, italic, underline,
/// struck through, then each colour as a tag (1: these bytes; 2: none) and red, green, blue.
fn span(start: usize, end: usize, style: vinny::textmate::Style) -> [u8; SPAN] {
    let mut s = [0; SPAN];
    s[..8].copy_from_slice(&(start as u64).to_le_bytes());
    s[8..16].copy_from_slice(&(end as u64).to_le_bytes());
    s[0x10..0x15].copy_from_slice(&[1, style.bold as u8, style.italic as u8, style.underline as u8, style.strike as u8]);
    s[0x15] = 1;
    s[0x16..0x19].copy_from_slice(&style.color);
    s[0x19] = 2;
    s
}

/// The block's text and runs without the spaces that make its lines one width: a preview is
/// narrow, and they would wrap.
fn unpadded(block: &Block) -> (String, Vec<(usize, usize, vinny::textmate::Style)>) {
    let (mut text, mut runs, mut at) = (String::new(), Vec::new(), 0);
    let mut left = block.runs.iter().peekable();
    for line in block.text.split_inclusive('\n') {
        let (start, end) = (text.len(), at + line.trim_end().len());
        text.push_str(line.trim_end());
        // No run goes over a line's end.
        while let Some(&&(a, b, style)) = left.peek() && a < at + line.len() {
            if a < end { runs.push((a - at + start, b.min(end) - at + start, style)); }
            left.next();
        }
        if line.ends_with('\n') { text.push('\n'); }
        at += line.len();
    }
    (text, runs)
}

/// The block as a result of Discord's own: both buffers are its to free.
fn out(block: &Block) -> Option<Out> {
    let (text, runs) = unpadded(block);
    let (len, spans) = (text.len(), runs.len());
    if len == 0 || spans == 0 { return None; }
    let list: Vec<u8> = runs.iter().flat_map(|&(start, end, style)| span(start, end, style)).collect();
    // Out of memory for the second leaks the first, once.
    let (text, list) = (crate::gateway::malloc_copy(text.as_bytes())?, crate::gateway::malloc_copy(&list)?);
    Some(Out([len as u64, text, len as u64, spans as u64, list, spans as u64]))
}

/// Runs before Discord's main, like the other hooks.
#[cfg(target_arch = "aarch64")]
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    let hooks = [(HIGHLIGHT, entry as *const () as usize, &ORIGINAL), (CODE_BLOCK, build_block as *const () as usize, &BUILDER), (COPY_BUTTON, copy_button as *const () as usize, &BUTTON),
        (PREVIEW, preview as *const () as usize, &PREVIEWS), (CARD_LOOK, card_look as *const () as usize, &CARD_LOOKS)];
    for (range, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    // All do nothing until the plugin is on, so a later failure leaves Discord as it was.
    for (range, with, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, with)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(not(target_arch = "aarch64"))]
pub fn install(_: &vinny_hook::macho::MachO, _: u64) -> Result<(), String> { Err("needs Apple silicon".into()) }

// ------------------------------------------------------------------ the worker

#[derive(Default)]
struct Worker {
    registry: Registry,
    languages: Option<Vec<Language>>,
    themes: HashMap<String, Arc<Theme>>,
    failed: HashMap<String, Instant>,
}

fn work(queue: Receiver<Job>) {
    let mut worker = Worker::default();
    let mut changed = false;
    loop {
        let job = match queue.try_recv() {
            Ok(job) => job,
            Err(_) => {
                // One redraw for all that was waiting.
                if std::mem::take(&mut changed) { redraw(); }
                match queue.recv() { Ok(job) => job, Err(_) => return }
            }
        };
        if state().as_ref().is_none_or(|s| s.generation != job.generation) { continue; }
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.make(&job, &fetch))).unwrap_or(Some(None));
        changed |= store(job.generation, job.key, made);
    }
}

/// `None`: something couldn't be fetched, so it is asked for again. True: there is a new block.
fn store(generation: u64, key: u64, made: Option<Option<Block>>) -> bool {
    let mut state = state();
    let Some(s) = state.as_mut().filter(|s| s.generation == generation) else { return false };
    let Some(made) = made else {
        s.blocks.remove(&key);
        return false;
    };
    let size = made.as_ref().map_or(0, |b| b.text.len() + b.runs.len() * SPAN);
    if s.blocks.len() > KEPT || s.bytes + size > KEPT_BYTES {
        s.blocks.clear();
        s.bytes = 0;
    }
    s.bytes += size;
    let new = made.is_some();
    s.blocks.insert(key, Some(made.map(Arc::new)));
    new
}

/// (address, largest size, whether what came is what was asked for).
type Fetch = dyn Fn(&str, u64, &mut dyn FnMut(&str) -> bool) -> bool;

impl Worker {
    fn get(&mut self, fetch: &Fetch, url: &str, largest: u64, take: &mut dyn FnMut(&str) -> bool) -> bool {
        if self.failed.get(url).is_some_and(|at| at.elapsed() < AGAIN) { return false; }
        let got = fetch(url, largest, take);
        if !got {
            if self.failed.insert(url.to_string(), Instant::now()).is_none() {
                crate::log("ShikiCodeblocks: a download failed or wasn't usable; the block stays as Discord's");
            }
        }
        got
    }

    /// The block to show: `Some(None)` for Discord's, `None` if a download failed.
    fn make(&mut self, job: &Job, fetch: &Fetch) -> Option<Option<Block>> {
        if job.settings.discords == Discords::Primary && job.discords_knows { return Some(None); }
        // Its colours are its escape codes, which only Discord reads.
        if job.lang.eq_ignore_ascii_case("ansi") && job.discords_knows { return Some(None); }
        if self.languages.is_none() {
            let mut list = None;
            if !self.get(fetch, shiki::LANGUAGES, LARGEST_LIST, &mut |text| { list = shiki::languages(text); list.is_some() }) { return None; }
            self.languages = list;
        }
        let language = shiki::resolve(self.languages.as_deref()?, &job.lang).cloned();
        if language.is_none() && job.settings.discords != Discords::Never && job.discords_knows { return Some(None); }
        let url = &job.settings.theme;
        let theme = match self.themes.get(url) {
            Some(t) => t.clone(),
            None => {
                let mut theme = None;
                if !self.get(fetch, url, LARGEST_THEME, &mut |text| { theme = Theme::parse(text); theme.is_some() }) { return None; }
                let theme = Arc::new(theme?);
                if self.themes.len() >= 8 { self.themes.clear(); }
                self.themes.insert(url.clone(), theme.clone());
                theme
            }
        };
        let mut spans = None;
        if let Some(language) = &language {
            if !self.registry.has(&language.scope) {
                let mut registry = std::mem::take(&mut self.registry);
                let got = self.get(fetch, &language.grammar_url(), LARGEST_GRAMMAR, &mut |text| registry.add(&language.scope, text));
                self.registry = registry;
                if !got { return None; }
            }
            // Out of time: Discord's look.
            match self.registry.highlight(&language.scope, &theme, &job.code, BUDGET) {
                Some(s) => spans = Some(s),
                None => return Some(None),
            }
        }
        Some(Some(shiki::block(language.as_ref().map(|l| l.name.as_str()), &job.code, spans.as_deref(), &theme, job.settings.opacity)))
    }
}

/// From the cache on disk, or over https into it. Only what `take` accepts is kept.
fn fetch(url: &str, largest: u64, take: &mut dyn FnMut(&str) -> bool) -> bool {
    let file = crate::data_dir().map(|d| d.join("shiki").join(Sha256::digest(url.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()));
    if let Some(file) = &file && let Some(text) = std::fs::File::open(file).ok().and_then(|f| read_capped(f, largest)) && take(&text) { return true; }
    let agent = ureq::AgentBuilder::new().https_only(true).redirects(3).timeout(Duration::from_secs(20)).build();
    let Ok(response) = agent.get(url).call() else { return false };
    if response.status() != 200 { return false; }
    let Some(text) = read_capped(response.into_reader(), largest) else { return false };
    if !take(&text) { return false; }
    if let Some(file) = file && let Some(dir) = file.parent() {
        let part = file.with_extension("part");
        if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&part, &text).is_ok() { let _ = std::fs::rename(part, file); }
    }
    true
}

/// All of it as text, unless it is longer than `largest`.
fn read_capped(from: impl Read, largest: u64) -> Option<String> {
    let mut text = String::new();
    from.take(largest + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= largest).then_some(text)
}

#[cfg(all(test, target_arch = "aarch64"))]
mod tests {
    use super::*;

    fn settings(discords: Discords) -> Settings { Settings { discords, opacity: 50, theme: "https://t/theme.json".into() } }

    fn served(url: &str, _: u64, take: &mut dyn FnMut(&str) -> bool) -> bool {
        match url {
            shiki::LANGUAGES => take(r#"[{"name":"t","displayName":"Tee","scopeName":"source.t"},{"name":"gone","scopeName":"source.gone"}]"#),
            "https://t/theme.json" => take(r##"{"tokenColors":[{"scope":"k","settings":{"foreground":"#ff0000"}}],"colors":{"editor.background":"#010203"}}"##),
            u if u.ends_with("/t.json") => take(r#"{"patterns":[{"match":"if","name":"k"}]}"#),
            _ => false,
        }
    }

    #[test]
    fn discords_highlighter_and_downloads_decide_what_is_shown() {
        let mut worker = Worker::default();
        let mut make = |lang: &str, discords, discords_knows| {
            worker.make(&Job { key: 0, generation: 0, lang: lang.into(), code: "if x".into(), discords_knows, settings: settings(discords) }, &served)
                .map(|b| b.map(|b| b.text))
        };
        let titled = Some(Some(" Tee     \n 1  if x ".to_string()));
        assert_eq!(make("t", Discords::Secondary, true), titled);
        assert_eq!(make("t", Discords::Primary, true), Some(None));
        assert_eq!(make("t", Discords::Primary, false), titled);
        assert_eq!(make("cobol", Discords::Secondary, true), Some(None));
        assert_eq!(make("cobol", Discords::Never, true), Some(Some(" 1  if x ".to_string())));
        assert_eq!(make("gone", Discords::Secondary, false), None, "its grammar didn't come");
        assert!(read_capped(&b"abc"[..], 3).is_some() && read_capped(&b"abcd"[..], 3).is_none());
    }

    /// The hooks as Discord calls them, with a stand-in for its highlighter.
    #[test]
    fn a_block_is_discords_until_vinnys_is_ready_and_again_when_off() {
        unsafe extern "C-unwind" fn discords(_: u64, _: u64, _: u64, _: u64, _: u64) -> Out { Out([NONE, 0, 0, 0, 0, 0]) }
        unsafe extern "C-unwind" fn discords_preview(_: u64, _: u64, _: u64, _: u64, _: u64, _: u64) -> Out { Out([NONE, 0, 0, 0, 0, 0]) }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        PREVIEWS.store(discords_preview as *const () as u64, Ordering::Relaxed);
        BASE.store(0x1000, Ordering::Relaxed);
        let (t, code) = (b"t".as_ptr() as u64, b"if x\n".as_ptr() as u64);
        let file = || unsafe { preview(0, t, 1, code, 5, 0).0 };
        let (jobs, queue) = std::sync::mpsc::channel();
        *state() = Some(State { settings: settings(Discords::Secondary), generation: 0, blocks: HashMap::new(), bytes: 0, jobs });
        ON.store(true, Ordering::Relaxed);
        assert_eq!(unsafe { highlight(t, 1, code, 5, 0, 0x1000 + FROM_MARKUP).0 }[0], NONE, "a message's tree keeps Discord's");
        assert!(for_builder("if x\n", true).is_none() && for_builder("if x", true).is_none(), "not ready");
        assert_eq!(file()[0], NONE);
        let job = queue.try_recv().unwrap();
        assert!(queue.try_recv().is_err(), "asked for once");
        assert_eq!((job.lang.as_str(), job.code.as_str(), job.discords_knows), ("t", "if x", true));
        assert!(for_builder("a block Vinny has no tag of", true).is_none());
        assert!(store(0, job.key, Worker::default().make(&job, &served)));
        assert_eq!(for_builder("if x", true).expect("ready").text, " Tee     \n 1  if x ");
        let got = file();
        assert_eq!(PREVIEW_FILL.take(), Some(0x0102037f));
        unsafe {
            assert_eq!(std::slice::from_raw_parts(got[1] as *const u8, got[2] as usize), b" Tee\n 1  if x");
            let spans = std::slice::from_raw_parts(got[4] as *const u8, got[5] as usize * SPAN);
            let red = spans.chunks_exact(SPAN).find(|s| s[0x15..0x19] == [1, 255, 0, 0]).expect("the keyword");
            assert_eq!((u64::from_le_bytes(red[..8].try_into().unwrap()), u64::from_le_bytes(red[8..16].try_into().unwrap()), red[0x10]), (9, 11, 1));
            assert_eq!(red[0x19], 2);
            unsafe extern "C" { fn free(at: *mut std::ffi::c_void); }
            free(got[1] as *mut _);
            free(got[4] as *mut _);
        }
        ON.store(false, Ordering::Relaxed);
        assert_eq!((file()[0], PREVIEW_FILL.take()), (NONE, None));
        *state() = None;
    }

    /// The builder hook's parts that don't need Discord: an untagged block, the colours, the button.
    #[test]
    fn an_untagged_block_is_numbered_and_colours_and_button_are_set() {
        let block = Worker::default().make(&Job { key: 0, generation: 0, lang: String::new(), code: "a".into(), discords_knows: false, settings: settings(Discords::Secondary) }, &served);
        let block = block.flatten().expect("a block");
        assert_eq!((block.text.as_str(), block.alpha), (" 1  a ", 127));
        let mut context = vec![7u32; 0x400];
        let at = context.as_mut_ptr() as *mut u8;
        {
            let _colours = unsafe { Colours::set(at, rgba([1, 2, 3], 4), 5) };
            assert_eq!((context[FILL / 4], context[EDGE / 4], context[TEXT / 4]), (0x01020304, 0, 5));
        }
        assert!(context.iter().all(|&c| c == 7), "all put back");
        let mut style = [0u64; 0x280 / 8];
        (style[TOP / 8], style[BOTTOM / 8]) = (123, 9);
        unsafe { to_the_corner(style.as_mut_ptr() as *mut u8) };
        assert_eq!((style[TOP / 8], style[BOTTOM / 8], style[0x1d0 / 8]), (9, 0, 0));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [HIGHLIGHT, CODE_BLOCK, COPY_BUTTON, PREVIEW, CARD_LOOK] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
        // The return address follows a call of the highlighter.
        for from in [FROM_MARKUP] {
            let at = from as usize - 4;
            let word = u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
            let offset = ((word << 6) as i32 >> 6) as i64 * 4;
            assert_eq!((word >> 26, (at as i64 + offset) as u64), (0x25, HIGHLIGHT.0), "+{at:#x}");
        }
    }
}
