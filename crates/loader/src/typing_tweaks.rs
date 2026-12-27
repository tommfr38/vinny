//! TypingTweaks: the people in the line under the chat box ("Amy and Bo are typing...") get
//! their picture and role colour, a press opens their profile, and more than three are named
//! too (Vencord's TypingTweaks).
//!
//! Research: `vault/Research/TypingTweaks.md`.
//!
//! Stable 2.0.102170 [V]: the line's view (`+0x394dea8`) makes the sentence as runs, in
//! Discord's language, each a name (bold) or what is between them. Two functions, for the plain
//! line and the one with somebody's own typing emoji, turn the runs into the text inside
//! Discord's box: `(&runs, how many, cx, whether it is the small one) -> node`. While the view is
//! drawn Vinny gives back a node of its own, which draws the same runs with gpui's boxes, so the
//! box, its size and its colour stay Discord's.
//!
//! Who types is `typing_list.rs`'; Discord's runs only have names. A role colour, and people in
//! direct messages, are read from Discord's cache on a thread of Vinny's: a draw may not take the
//! cache's lock. Nothing is asked of Discord's servers, and no name or id is logged (D15).

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vinny_hook::inline::safe_read;

use crate::emoji_facts::word;
use crate::hidden_channels::{own_child, ADD_CHILD, ASK_CHILD, DROP_STYLE, IN_NODE, NO_STYLE, NO_TELL, NO_WATCH};
use crate::message_row::{self as row, f, Range};
use crate::overlay::lock;
use crate::settings_page::Element;
use crate::translation_row::{string, STRING};
use crate::typing_list::{people, token, Typer};
use crate::ui;

/// `(view, window, cx) -> element`: the line. Vinny runs around it.
const VIEW: Range = (0x394dea8, 0x39520e8, 0x37e288f2992fb62b);
/// The runs as a text: the plain line's, and the one's with a typing emoji. Both replaced.
const TEXTS: [Range; 2] = [(0x384c738, 0x384c8cc, 0xb52be5d1f9d7fece), (0x384c5a4, 0x384c738, 0x93e358de026d4f55)];
/// Relied on: their callers, which put the text into its box.
const CALLERS: [Range; 2] = [(0x384c0dc, 0x384c3fc, 0x9bfa9c9df312b121), (0x384bdd4, 0x384c0dc, 0x19b4255c3c0573cd)];
/// `() -> an empty box`.
const NEW_NODE: Range = (0x9cec8a0, 0x9cec99c, 0x5f033a997332c4b7);
const CALLED: [Range; 9] = [NEW_NODE, IN_NODE, ADD_CHILD, ASK_CHILD, DROP_STYLE, NO_STYLE, NO_WATCH, NO_TELL, STRING];

/// In the view: the channel, whether it has a server (1; 2: there is no channel), the server.
const CHANNEL: u64 = 0x3e0;
const RUN: usize = 0x20;
const RUN_BOLD: usize = 0x18;
const MOST_RUNS: u64 = 64;
const LONGEST: u64 = 4096;

const PICTURE: f32 = 16.0;
/// Vencord's 0.25em after the picture, of a 14 px text.
const AFTER: f32 = 3.5;
/// What was read about somebody is read again after this.
const FRESH: Duration = Duration::from_secs(60);

/// What the plugin asks for: [`set`].
pub const ON: u8 = 1;
pub const AVATARS: u8 = 1 << 1;
pub const COLOURS: u8 = 1 << 2;
pub const SEVERAL: u8 = 1 << 3;
static WANTED: AtomicU8 = AtomicU8::new(0);
static ORIGINALS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The plugin was switched on or off, or one of its settings changed. Any thread.
pub fn set(what: u8, on: bool) {
    let before = if on { WANTED.fetch_or(what, Ordering::Relaxed) } else { WANTED.fetch_and(!what, Ordering::Relaxed) };
    if (before & what != 0) != on && !cfg!(test) && let Some(app) = row::any_app() { crate::window_refresh::soon(app); }
}
pub fn on() -> bool { WANTED.load(Ordering::Relaxed) & ON != 0 && ORIGINALS[1].load(Ordering::Relaxed) != 0 }

#[derive(Clone, Debug, PartialEq)]
struct Run { text: String, name: bool }

thread_local! {
    /// The channels of the lines being drawn now; 0: not known.
    static DRAWING: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    /// The child for each channel's line, made once, and the runs it draws.
    static CHILDREN: RefCell<HashMap<u64, [u64; 4]>> = RefCell::new(HashMap::new());
    static LINES: RefCell<HashMap<u64, Vec<Run>>> = RefCell::new(HashMap::new());
}

extern "C" fn starts(_: u64, regs: *const [u64; 9]) {
    let view = unsafe { (*regs)[0] };
    let channel = safe_read(view + CHANNEL, 0x10).filter(|b| word(b, 8) != Some(2)).and_then(|b| word(&b, 0)).unwrap_or(0);
    let _ = catch_unwind(|| DRAWING.with_borrow_mut(|d| d.push(channel)));
}
extern "C" fn ends(_: u64, _: *const [u64; 9]) { let _ = catch_unwind(|| DRAWING.with_borrow_mut(Vec::pop)); }

/// Discord's runs, copied. None if they aren't what Vinny knows.
fn runs(at: u64, count: u64) -> Option<Vec<Run>> {
    if count == 0 || count > MOST_RUNS { return None; }
    safe_read(at, count as usize * RUN)?.chunks_exact(RUN).map(|r| {
        let (text, len) = (word(r, 8)?, word(r, 0x10)?);
        if len > LONGEST || r[RUN_BOLD] > 1 { return None; }
        let text = if len == 0 { vec![] } else { safe_read(text, len as usize)?.to_vec() };
        Some(Run { text: String::from_utf8(text).ok()?, name: r[RUN_BOLD] == 1 })
    }).collect()
}

/// In place of each of [`TEXTS`].
unsafe extern "C-unwind" fn text<const N: usize>(at: u64, count: u64, cx: u64, small: u64) -> u64 { unsafe {
    if small & 1 == 0 && on() && ui::enabled() {
        let channel = DRAWING.with_borrow(|d| d.last().copied()).unwrap_or(0);
        if channel != 0 && let Some(runs) = catch_unwind(|| runs(at, count)).ok().flatten() {
            LINES.with_borrow_mut(|l| {
                if l.len() > 500 { l.clear(); }
                l.insert(channel, runs);
            });
            let child = CHILDREN.with_borrow_mut(|c| *c.entry(channel).or_insert_with(|| own_child(channel, drawn)));
            let node = f::<unsafe extern "C-unwind" fn() -> u64>(NEW_NODE)();
            let inside = f::<unsafe extern "C-unwind" fn(*const u64) -> u64>(IN_NODE)(&node);
            f::<unsafe extern "C-unwind" fn(u64, *const [u64; 4])>(ADD_CHILD)(inside, &child);
            return node;
        }
    }
    let original: unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64 = std::mem::transmute(ORIGINALS[N].load(Ordering::Relaxed) as usize);
    original(at, count, cx, small)
} }

// ------------------------------------------------------------------ whose names

/// A part of the line: a text, and whose name it is.
#[derive(Debug, PartialEq)]
struct Part<'a> { text: String, name: bool, who: Option<&'a Typer> }

/// The line's parts. Discord's names are matched by what they say; one left over on both sides
/// is the same person (a friend's nickname, say). Whoever isn't found stays a bold name: no
/// picture of somebody else is ever shown.
fn parts<'a>(runs: &[Run], typers: &'a [Typer], several: bool) -> Vec<Part<'a>> {
    // Discord's "Several people" is bold too [L], so bold alone doesn't make a name.
    let named = runs.iter().any(|r| r.name && typers.iter().any(|t| t.name == r.text));
    if several && !named && typers.len() > 3 && typers.iter().all(|t| !t.name.is_empty()) {
        // Vencord names all but two, and says that as many others type as it named: right for four only.
        let shown = typers.len() - 2;
        let mut all: Vec<Part> = typers[..shown].iter().flat_map(|t| [Part { text: t.name.clone(), name: true, who: Some(t) }, Part { text: ", ".into(), name: false, who: None }]).collect();
        all.push(Part { text: format!("and {} others are typing...", typers.len() - shown), name: false, who: None });
        return all;
    }
    let mut left: Vec<&Typer> = typers.iter().collect();
    let mut all: Vec<Part> = runs.iter().map(|r| {
        let who = left.iter().position(|t| r.name && t.name == r.text).map(|i| left.remove(i));
        Part { text: r.text.clone(), name: r.name, who }
    }).collect();
    let mut without = all.iter_mut().filter(|p| p.name && p.who.is_none());
    if let (Some(one), None, [who]) = (without.next(), without.next(), &left[..]) { one.who = Some(who); }
    all
}

/// What Discord's cache says about somebody: the rest comes with the event.
#[derive(Clone, Default)]
struct Person { name: String, picture: String, colour: Option<u32> }
struct Known { asked: Instant, person: Option<Person> }
/// By account, server (0: none) and user.
static PEOPLE: Mutex<Option<HashMap<(u64, u64, u64), Known>>> = Mutex::new(None);

/// Whoever isn't known, or not freshly, is asked about.
fn person(account: u64, server: u64, user: u64) -> Option<Person> {
    let (known, ask) = {
        let mut all = lock(&PEOPLE);
        let all = all.get_or_insert_default();
        if all.len() > 4000 { all.clear(); }
        let known = all.entry((account, server, user)).or_insert_with(|| Known { asked: Instant::now() - FRESH, person: None });
        let ask = known.asked.elapsed() >= FRESH;
        if ask { known.asked = Instant::now(); }
        (known.person.clone(), ask)
    };
    if ask && !cfg!(test) {
        let _ = std::thread::Builder::new().name("vinny-typing".into()).spawn(move || {
            let Some(person) = catch_unwind(AssertUnwindSafe(|| look(account, server, user))).ok().flatten() else { return };
            if let Some(k) = lock(&PEOPLE).get_or_insert_default().get_mut(&(account, server, user)) { k.person = Some(person); }
            if let Some(app) = row::any_app() { crate::window_refresh::soon(app); }
        });
    }
    known
}

fn look(account: u64, server: u64, user: u64) -> Option<Person> {
    use crate::raw_data::{read, Of};
    if server != 0 { return Some(Person { colour: crate::member_permissions::name_colour(server, user, Some(account)), ..Person::default() }); }
    let json = read(&Of::User(user), Some(account))?;
    let name = [json.text("global_name"), json.text("username")].into_iter().find(|n| !n.is_empty())?.to_string();
    Some(Person { name, picture: crate::member_permissions::person(&json, user)?.picture, colour: None })
}

// ------------------------------------------------------------------ drawing

unsafe extern "C-unwind" fn drawn(channel: *const u64, style: u64, app: u64) -> Element { unsafe {
    let channel = *channel;
    f::<unsafe extern "C-unwind" fn(u64)>(DROP_STYLE)(style);
    if !ui::enabled() { return Element([0; 4]); }
    catch_unwind(|| {
        let runs = LINES.with_borrow(|l| l.get(&channel).cloned()).unwrap_or_default();
        let bits = if on() { WANTED.load(Ordering::Relaxed) } else { 0 };
        ui::finish(line(channel, &runs, bits, app))
    }).unwrap_or(Element([0; 4]))
} }

unsafe fn line(channel: u64, runs: &[Run], bits: u8, app: u64) -> ui::Div { unsafe {
    let zoom = row::scales().map_or(1.0, |s| s.0);
    let account = crate::gateway::screen_account().unwrap_or(0);
    // Switched off with the line on screen: Discord's names, as they were.
    let mut typers = if bits & ON != 0 { people(channel) } else { vec![] };
    let mut colours = HashMap::new();
    for t in &mut typers {
        if t.server != 0 && bits & COLOURS == 0 { continue; }
        let Some(p) = person(account, t.server, t.user) else { continue };
        if t.server == 0 { (t.name, t.picture) = (p.name, p.picture); }
        if let Some(c) = p.colour { colours.insert(t.user, c); }
    }
    let mut all = ui::div();
    ui::style(&mut all).flex_row().center().can_shrink().cut_off_sides();
    for p in parts(runs, &typers, bits & SEVERAL != 0) {
        let mut part = ui::div();
        ui::style(&mut part).flex_row().center().keep_size().unbroken();
        if p.name { ui::style(&mut part).bold(); }
        if let Some(t) = p.who {
            if bits & COLOURS != 0 && let Some(c) = colours.get(&t.user) { ui::style(&mut part).text_color(row::colour_of(c << 8 | 0xff, 1.0)); }
            if bits & AVATARS != 0 && !t.picture.is_empty() {
                let mut picture = ui::div();
                ui::style(&mut picture).width_kept((PICTURE + AFTER) * zoom).height(PICTURE * zoom);
                ui::add_round_picture(&mut picture, string(&t.picture), PICTURE * zoom, 0.0, app);
                ui::add_div(&mut part, picture);
            }
            ui::style(&mut part).pointing_hand();
            ui::on_press(&mut part, token(t.server, t.user));
        }
        ui::add_string(&mut part, string(&p.text));
        ui::add_div(&mut all, part);
    }
    all
} }

/// Hooks the line, or nothing. After `typing_list::install`, which has what a press needs. Runs before Discord's main.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &CALLERS)?;
    row::prepare(m, slide, &TEXTS)?;
    row::prepare(m, slide, &[VIEW])?;
    crate::typing_list::prepare(m, slide)?;
    for range in TEXTS.into_iter().chain([VIEW]) { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |range: Range| (m.text_base + slide + range.0) as usize;
    std::mem::forget(unsafe { vinny_hook::inline::around(at(VIEW), 0, starts, ends)? });
    for (i, ours) in [text::<0> as *const () as usize, text::<1> as *const () as usize].into_iter().enumerate() {
        let hook = unsafe { vinny_hook::inline::install(at(TEXTS[i]), ours)? };
        ORIGINALS[i].store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typer(user: u64, name: &str) -> Typer { Typer { user, server: 7, name: name.into(), picture: String::new(), until: Instant::now() } }
    fn run(text: &str, name: bool) -> Run { Run { text: text.into(), name } }
    fn whose(parts: &[Part]) -> Vec<(String, Option<u64>)> { parts.iter().map(|p| (p.text.clone(), p.who.map(|t| t.user))).collect() }

    #[test]
    fn names_go_to_who_has_them_whatever_the_order() {
        let typers = [typer(1, "Amy"), typer(2, "Bo"), typer(3, "Cy")];
        let line = [run("Bo", true), run(" und ", false), run("Amy", true), run(" schreiben ...", false)];
        assert_eq!(whose(&parts(&line, &typers, true)), [("Bo".into(), Some(2)), (" und ".into(), None), ("Amy".into(), Some(1)), (" schreiben ...".into(), None)]);
        // A nickname only Discord knows: the one left over, but only if there is just one.
        let line = [run("Bestie", true), run(" and ", false), run("Bo", true)];
        assert_eq!(whose(&parts(&line, &typers[..2], true))[0].1, Some(1));
        assert_eq!(whose(&parts(&line, &typers, true))[0].1, None);
        assert_eq!(whose(&parts(&line, &[], true)).iter().filter(|p| p.1.is_some()).count(), 0);
    }

    #[test]
    fn more_than_three_are_named_if_asked() {
        let typers = [typer(1, "Amy"), typer(2, "Bo"), typer(3, "Cy"), typer(4, "Di"), typer(5, "Ed")];
        let line = [run("Several people", true), run(" are typing...", false)];
        let said = |t: &[Typer], on| parts(&line, t, on).iter().map(|p| p.text.as_str()).collect::<String>();
        assert_eq!(said(&typers, true), "Amy, Bo, Cy, and 2 others are typing...");
        assert_eq!(said(&typers[..4], true), "Amy, Bo, and 2 others are typing...");
        assert_eq!(said(&typers, false), "Several people are typing...");
        assert_eq!(said(&typers[..3], true), "Several people are typing...", "too narrow for three names");
        assert_eq!(said(&[typer(1, ""), typer(2, "Bo"), typer(3, "Cy"), typer(4, "Di")], true), "Several people are typing...", "not all known yet");
    }

    #[test]
    fn runs_are_read_as_discord_lays_them_out() {
        let texts = ["Amy", " is typing..."];
        let raw: Vec<[u64; 4]> = texts.iter().enumerate().map(|(i, t)| [t.len() as u64, t.as_ptr() as u64, t.len() as u64, 0xab00 | (i == 0) as u64]).collect();
        assert_eq!(runs(raw.as_ptr() as u64, 2), Some(vec![run("Amy", true), run(" is typing...", false)]));
        assert_eq!(runs(raw.as_ptr() as u64, 0), None);
        let odd = [[3, texts[0].as_ptr() as u64, 3, 7u64]];
        assert_eq!(runs(odd.as_ptr() as u64, 1), None, "not a bold mark");
    }

    #[test]
    fn off_the_text_is_discords() {
        unsafe extern "C-unwind" fn discords(a: u64, b: u64, c: u64, d: u64) -> u64 { a + 10 * b + 100 * c + 1000 * d }
        ORIGINALS[0].store(discords as *const () as u64, Ordering::Relaxed);
        assert_eq!(unsafe { text::<0>(1, 2, 3, 0) }, 321);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain(CALLERS).chain(TEXTS).chain([VIEW]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in TEXTS.into_iter().chain([VIEW]) { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
