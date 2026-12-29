//! ShowMeYourName (Vencord's `showMeYourName`): the name on a chat message as "username
//! (nickname)", the other way round, or one of them alone.
//!
//! Research: `vault/Research/Name Plugins - Names.md`.
//!
//! Discord makes the name of a chat row in one function, for the normal and the compact layout:
//! it gets the name as a shared text, what a click does and the role colour, and gives back a
//! box. Vinny hands it the first part instead. The second, in the muted colour, goes behind it when
//! the line is put together (`name_line.rs`), so a click on it does nothing. For a reply preview Discord has the text go through one of three functions; Vinny
//! changes it there, only while a preview is being made ([`REPLY`]).
//!
//! Only what is drawn changes. Discord's messages, users and members aren't touched, so copying,
//! mentions, search and other plugins see the names as they are. Everything is decided at each
//! draw: switching the plugin or an option draws the windows again.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use vinny_hook::inline::safe_read;

use crate::emoji_facts::word;
use crate::message_row::{self as row, f, Node, Range, KIT};
use crate::irc_colors;
use crate::name_facts::{self, Facts};

/// (message id, name's `Arc<str>`, its length, &colour, &click, a ready styled name or 0,
/// &hover text, alt text, its length, &theme) -> box. The name and the styled name are moved in.
const NAME: Range = (0x3ae4b88, 0x3ae5500, 0x23bb81511c53e279);
/// (box, &reply, message id, &theme, ...) -> box: the reply preview above a message.
const REPLY: Range = (0x6618b08, 0x661afdc, 0x3467cfa6306db291);
/// (box, &mut `String`) -> box: a text into a box. A preview's plain name.
const PLAIN: Range = (0x65ba808, 0x65baa08, 0xf05e77816b1b8cac);
/// (.., &mut shared text, ..) -> box or 0: a name with a display name style.
const STYLED: Range = (0x64ee664, 0x64eea1c, 0x0c6a05d4695caeb1);
/// (&mut `String`, ..) -> box: a name with a server tag.
const TAGGED: Range = (0x665a914, 0x665aa20, 0x3f42a7ef516d2c71);

/// (&box): gives a box back.
pub(crate) const DROP_NODE: Range = (0x9d405e8, 0x9d40600, 0x6d9d7b6b5c87bbcc);
/// (&(arc, length)): frees a shared text after its last count went.
pub(crate) const TEXT_GONE: Range = (0x4cdcf18, 0x4cdcf78, 0x49e17bb896636c6f);
pub(crate) const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const MARGIN_RIGHT: Range = crate::timeout_left::MARGIN_RIGHT;
const CALLED: [Range; 6] = [MARGIN_RIGHT, DROP_NODE, TEXT_GONE, ALLOC, crate::cached_messages::FREE, crate::translation_row::STRING];
/// Not called, but relied on.
const RELIED: [Range; 3] = [
    (0x3ae5898, 0x3ae630c, 0x643f25cb75df4a2e), // NAME's callers: the compact header
    (0x3ae6498, 0x3ae6e3c, 0x99fce65b12b6cb7b), // and the normal one
    (0x66b8fc0, 0x66b906c, 0x222a14ab4fbf0afc), // the box a preview's plain name goes into
];

/// A preview's model: whether the author's id is there, the id; the name; "@" before it.
const REPLY_AUTHOR: usize = 0;
const REPLY_NAME: usize = 0x78;
/// The author's server tag; -1: none.
const REPLY_TAG: usize = 0x90;
const REPLY_AT: u64 = 0x312;
/// The name's role colour, an `Option<Hsla>`.
const REPLY_COLOUR: usize = 0x2f8;
const LONGEST: u64 = 512;
/// How old a username or friend nickname may be.
const FRESH: Duration = Duration::from_secs(30);
/// Between the two parts: a space.
const GAP: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode { UserNick, NickUser, User, Nick }
#[derive(Clone, Copy, Debug, PartialEq)]
enum Friends { Dms, Always, Fallback }
/// The plugin's options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings { mode: Mode, friends: Friends, display: bool, replies: bool }

const MODES: [(&str, Mode); 4] = [("user-nick", Mode::UserNick), ("nick-user", Mode::NickUser), ("user", Mode::User), ("nick", Mode::Nick)];
const FRIENDS: [(&str, Friends); 3] = [("dms", Friends::Dms), ("always", Friends::Always), ("fallback", Friends::Fallback)];

/// The options in the plugin's tweak: `show-name:<mode>:<friendNicknames>:<displayNames>:<inReplies>`.
pub fn settings(id: &str) -> Option<Settings> {
    let parts: Vec<&str> = id.strip_prefix("show-name:")?.split(':').collect();
    let [mode, friends, display, replies] = parts[..] else { return None };
    Some(Settings {
        mode: MODES.iter().find(|m| m.0 == mode)?.1,
        friends: FRIENDS.iter().find(|m| m.0 == friends)?.1,
        display: display.parse().ok()?,
        replies: replies.parse().ok()?,
    })
}

/// The settings as one number; 0: off.
static SET: AtomicU32 = AtomicU32::new(0);

fn pack(s: Settings) -> u32 { 1 | (s.mode as u32) << 1 | (s.friends as u32) << 3 | (s.display as u32) << 5 | (s.replies as u32) << 6 }
fn unpack(n: u32) -> Option<Settings> {
    (n & 1 == 1).then(|| Settings { mode: MODES[(n >> 1 & 3) as usize].1, friends: FRIENDS[(n >> 3 & 3).min(2) as usize].1, display: n & 1 << 5 != 0, replies: n & 1 << 6 != 0 })
}

pub fn on() -> bool { SET.load(Ordering::Relaxed) != 0 }

/// The plugin was switched on with these options, or off. Any thread.
pub fn set(settings: Option<Settings>) {
    let new = settings.map_or(0, pack);
    if SET.swap(new, Ordering::Relaxed) == new { return; }
    if new == 0 { name_facts::forget(); }
    if let Some(app) = row::any_app() { crate::window_refresh::soon(app); }
}

/// How a name is drawn: the first part, and the second in brackets.
#[derive(Clone, Debug, PartialEq)]
struct Parts { first: String, second: Option<String> }

/// Vencord's `renderUsername`, without the "@". None: as Discord has it. `drawn` is the name
/// Discord draws (Vencord's `author.nick`).
fn parts(s: Settings, streamer: bool, drawn: &str, facts: &Facts) -> Option<Parts> {
    let mut username = if streamer { facts.username.chars().next()?.to_string() + "…" } else { facts.username.clone() };
    if s.display && let Some(display) = &facts.display { username.clone_from(display); }
    let friend = facts.friend.as_deref().filter(|_| match s.friends {
        Friends::Always => true,
        Friends::Dms => facts.private,
        // In Vencord `!author.nick`, which is never so as the display name is in it.
        Friends::Fallback => facts.nick.is_none(),
    });
    let nick = friend.unwrap_or(drawn).to_string();
    let parts = if s.mode != Mode::User && username.to_lowercase() == nick.to_lowercase() { Parts { first: nick, second: None } } else {
        match s.mode {
            Mode::UserNick => Parts { first: username, second: Some(nick) },
            Mode::NickUser => Parts { first: nick, second: Some(username) },
            Mode::User => Parts { first: username, second: None },
            Mode::Nick => Parts { first: nick, second: None },
        }
    };
    (parts.second.is_some() || parts.first != drawn).then_some(parts)
}

/// The parts of `drawn` for a message being drawn; `user` 0: its author.
fn wanted(s: Settings, message: u64, user: u64, drawn: &str) -> Option<Parts> {
    let facts = name_facts::about(message, user, FRESH)?;
    parts(s, name_facts::streamer()?, drawn, &facts)
}

/// Runs Vinny's own part: a panic in it must not go into Discord's frames.
fn careful<T>(part: impl FnOnce() -> Option<T>) -> Option<T> {
    catch_unwind(AssertUnwindSafe(part)).unwrap_or_else(|_| {
        static PANICKED: std::sync::Once = std::sync::Once::new();
        PANICKED.call_once(|| crate::log("ShowMeYourName: failed on a name; it is drawn as Discord has it"));
        None
    })
}

/// A new `Arc<str>` in Discord's heap. 0: no memory.
unsafe fn arc(text: &str) -> u64 {
    let at = f::<unsafe extern "C-unwind" fn(usize, usize) -> u64>(ALLOC)((0x10 + text.len() + 7) & !7, 8);
    if at != 0 {
        (at as *mut [u64; 2]).write([1, 1]);
        std::ptr::copy_nonoverlapping(text.as_ptr(), (at + 0x10) as *mut u8, text.len());
    }
    at
}

/// The same as a `String`. None: no memory, or nothing to write.
unsafe fn string(text: &str) -> Option<[u64; 3]> {
    if text.is_empty() { return None; }
    let at = f::<unsafe extern "C-unwind" fn(usize, usize) -> u64>(ALLOC)(text.len(), 1);
    if at == 0 { return None; }
    std::ptr::copy_nonoverlapping(text.as_ptr(), at as *mut u8, text.len());
    Some([text.len() as u64, at, text.len() as u64])
}

/// " (second)" in the muted colour, as Vencord's `.vc-smyn-suffix`. In a chat row's header it has
/// the name's looks set, as nothing around the two has them; a preview's box does.
unsafe fn suffix(second: &str, header: bool) -> Option<Node> {
    let (zoom, scale) = row::scales()?;
    let muted = crate::theme::colour("text-muted").map_or(crate::ui::Color(0.0, 0.0, 0.6, 1.0), |c| row::colour_of(c, 1.0));
    let mut node = Node::new().with(KIT.flex_none).px(if header { MARGIN_RIGHT } else { KIT.margin_left }, GAP * zoom).colour(muted);
    if header { node = node.px(KIT.text_size, 16.0 * scale).px(KIT.line_height, 22.0 * scale).px(KIT.weight, 500.0); }
    Some(node.text(crate::translation_row::string(&format!("({second})"))))
}

/// The second part of the name in the header being put together, for `name_line.rs`. It can't go
/// into the name's box: that flows like text, and a box in it lands under the name or over the badges.
pub unsafe fn second() -> Option<Node> { suffix(&SECOND.with(|s| s.borrow_mut().take())?, true) }

/// `name` and the second part side by side.
unsafe fn beside(name: u64, second: &str) -> u64 {
    match suffix(second, false) {
        Some(s) => Node::new().with(KIT.flex).with(KIT.can_shrink).child(Node(name)).child(s).0,
        None => name,
    }
}

thread_local! {
    /// The second part of the name NAME made last, until the line it is for is put together.
    static SECOND: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The reply preview being made: the name Discord has for it and what to draw.
    static PREVIEW: RefCell<Option<Preview>> = const { RefCell::new(None) };
    /// The preview being made has IrcColors' colour.
    static PREVIEW_IRC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `tag`: Discord draws the name with a server tag, not with the style it asks for first.
/// `time`: ReplyTimestamp's text, after the name.
struct Preview { drawn: String, parts: Parts, tag: bool, time: Option<String> }

static ORIGINALS: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];
unsafe fn original<F: Copy>(n: usize) -> F {
    const { assert!(size_of::<F>() == 8) };
    std::mem::transmute_copy(&ORIGINALS[n].load(Ordering::Relaxed))
}

type Name = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64;

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn name(message: u64, mut text: u64, mut len: u64, colour: u64, click: u64, mut styled: u64, hover: u64, alt: u64, alt_len: u64, theme: u64) -> u64 {
    let found = unpack(SET.load(Ordering::Relaxed)).and_then(|s| careful(|| {
        if text == 0 || len > LONGEST { return None; }
        let drawn = std::str::from_utf8(std::slice::from_raw_parts((text + 0x10) as *const u8, len as usize)).ok()?;
        let parts = wanted(s, message, 0, drawn)?;
        if parts.second.is_some() && !crate::name_line::hooked() { return None; }
        Some((parts.first != drawn, parts))
    }));
    let mut second = None;
    if let Some((other, parts)) = found {
        let new = if other { arc(&parts.first) } else { 0 };
        if new != 0 {
            let old = [text, len];
            if (*(text as *const AtomicU64)).fetch_sub(1, Ordering::Release) == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                f::<unsafe extern "C-unwind" fn(*const [u64; 2])>(TEXT_GONE)(&old);
            }
            (text, len) = (new, parts.first.len() as u64);
            // Discord's styled name has the old text in it; the new one is drawn plain, in the role colour.
            if styled != 0 { f::<unsafe extern "C-unwind" fn(*const u64)>(DROP_NODE)(&styled); }
            styled = 0;
        }
        if new != 0 || !other { second = parts.second; }
    }
    SECOND.with(|s| *s.borrow_mut() = second);
    let irc = careful(|| irc(message, 0, colour));
    let mut colour = colour;
    if let Some(irc) = &irc {
        colour = irc as *const irc_colors::Colour as u64;
        // A gradient or name style would draw over the colour.
        if styled != 0 { f::<unsafe extern "C-unwind" fn(*const u64)>(DROP_NODE)(&styled); }
        styled = 0;
    }
    crate::edit_users::name_made(message, theme);
    original::<Name>(0)(message, text, len, colour, click, styled, hover, alt, alt_len, theme)
}

/// IrcColors' colour in place of the one at `colour`; `user` 0: the message's author.
unsafe fn irc(message: u64, user: u64, colour: u64) -> Option<irc_colors::Colour> {
    if !irc_colors::on() { return None; }
    let has_colour = *(colour as *const u32) == 1;
    // A deleted message's name without a role colour stays MessageLogger's red.
    if !has_colour && row::drawn_deleted(message) { return None; }
    let facts = name_facts::about(message, user, FRESH)?;
    irc_colors::chat(facts.id, facts.private, has_colour)
}

/// The preview `model` is, if its name changes (`names`: ShowMeYourName's settings, for
/// previews) or it gets a time.
fn preview(names: Option<Settings>, model: u64, message: u64) -> Option<Preview> {
    let time = crate::reply_timestamp::text(message);
    if names.is_none() && time.is_none() { return None; }
    let b = safe_read(model, REPLY_TAG + 8)?;
    if word(&b, REPLY_AUTHOR)? & 1 == 0 { return None; }
    let (user, room, text, len) = (word(&b, REPLY_AUTHOR + 8)?, word(&b, REPLY_NAME)?, word(&b, REPLY_NAME + 8)?, word(&b, REPLY_NAME + 16)?);
    if user == 0 || room > i64::MAX as u64 || len == 0 || len > LONGEST { return None; }
    let name = String::from_utf8(safe_read(text, len as usize)?).ok()?;
    let new = names.and_then(|s| wanted(s, message, user, &name));
    if new.is_none() && time.is_none() { return None; }
    let at = safe_read(model + REPLY_AT, 1)?[0] & 1 == 1;
    let with_at = |mut name: String| { if at { name.insert(0, '@'); } name };
    let parts = match new {
        Some(p) => Parts { first: with_at(p.first), second: p.second },
        None => Parts { first: with_at(name.clone()), second: None },
    };
    Some(Preview { drawn: with_at(name), parts, tag: word(&b, REPLY_TAG)? != u64::MAX, time })
}

type Reply = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64;

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn reply(column: u64, model: u64, message: u64, theme: u64, a: u64, b: u64, c: u64, d: u64, e: u64) -> u64 {
    let names = unpack(SET.load(Ordering::Relaxed)).filter(|s| s.replies);
    let found = careful(|| preview(names, model, message));
    PREVIEW.with(|p| *p.borrow_mut() = found);
    // The preview's name colour is in the model: swapped for this draw only.
    let theirs = careful(|| {
        if !irc_colors::on() { return None; }
        let b = safe_read(model, REPLY_COLOUR + 20)?;
        let user = word(&b, REPLY_AUTHOR + 8).filter(|_| b[REPLY_AUTHOR] & 1 == 1)?;
        let at = (model + REPLY_COLOUR as u64) as *mut irc_colors::Colour;
        let new = irc(message, user, at as u64)?;
        let was = at.read();
        at.write(new);
        PREVIEW_IRC.set(true);
        Some((at, was))
    });
    let made = original::<Reply>(1)(column, model, message, theme, a, b, c, d, e);
    PREVIEW.with(|p| *p.borrow_mut() = None);
    PREVIEW_IRC.set(false);
    if let Some((at, was)) = theirs { at.write(was); }
    made
}

/// The parts and time for a text of the preview being made, if it is the name: once per preview.
fn preview_name(is: impl FnOnce(&str) -> bool) -> Option<(Parts, Option<String>)> {
    PREVIEW.with(|p| {
        let mut p = p.borrow_mut();
        if !is(&p.as_ref()?.drawn) { return None; }
        p.take().map(|p| (p.parts, p.time))
    })
}

/// ReplyTimestamp's text after `name`, muted, 0.5rem before the preview's text.
unsafe fn stamped(name: u64, time: Option<String>) -> u64 {
    let (Some(time), Some((zoom, _))) = (time, row::scales()) else { return name };
    let muted = crate::theme::colour("text-muted").map_or(crate::ui::Color(0.0, 0.0, 0.6, 1.0), |c| row::colour_of(c, 1.0));
    let stamp = Node::new().with(KIT.flex_none).px(KIT.margin_left, GAP * zoom).px(MARGIN_RIGHT, 2.0 * GAP * zoom).colour(muted).text(crate::translation_row::string(&time));
    Node::new().with(KIT.flex).with(KIT.can_shrink).child(Node(name)).child(stamp).0
}

/// `name` with the preview's second part and time.
unsafe fn finished(name: u64, second: Option<String>, time: Option<String>) -> u64 {
    stamped(match second { Some(second) => beside(name, &second), None => name }, time)
}

/// Whether the `String` at `text` is `name`.
unsafe fn is(text: *const [u64; 3], name: &str) -> bool {
    let [_, at, len] = *text;
    len == name.len() as u64 && std::slice::from_raw_parts(at as *const u8, name.len()) == name.as_bytes()
}

/// Puts `first` in the place of a `String` that is about to be moved. False: it is as it was.
unsafe fn swap(text: *mut [u64; 3], first: &str) -> bool {
    let Some(new) = string(first) else { return false };
    f::<unsafe extern "C-unwind" fn(*mut [u64; 3])>(crate::cached_messages::FREE)(text);
    *text = new;
    true
}

unsafe extern "C-unwind" fn plain(into: u64, text: *mut [u64; 3]) -> u64 {
    let original = original::<unsafe extern "C-unwind" fn(u64, *mut [u64; 3]) -> u64>(2);
    let Some((parts, time)) = careful(|| preview_name(|name| is(text, name))) else { return original(into, text) };
    let swapped = swap(text, &parts.first);
    let made = original(into, text);
    finished(made, parts.second.filter(|_| swapped), time)
}

type Styled = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, f32) -> u64;

unsafe extern "C-unwind" fn styled(a: u64, b: u64, text: u64, d: u64, e: u64, g: u64, size: f32) -> u64 {
    let (changes, tag) = careful(|| PREVIEW.with(|p| p.borrow().as_ref().map(|p| (p.parts.first != p.drawn, p.tag)))).unwrap_or((false, false));
    let made = original::<Styled>(3)(a, b, text, d, e, g, size);
    if made == 0 { return 0; }
    let changes = changes || PREVIEW_IRC.get();
    // The style has the old text in it. Without it Discord draws the name plain: PLAIN.
    if changes {
        f::<unsafe extern "C-unwind" fn(*const u64)>(DROP_NODE)(&made);
        return 0;
    }
    if tag { return made; }
    match careful(|| preview_name(|_| true)) { Some((parts, time)) => finished(made, parts.second, time), None => made }
}

type Tagged = unsafe extern "C-unwind" fn(*mut [u64; 3], u64, u64, u64, u64, u64, f32) -> u64;

unsafe extern "C-unwind" fn tagged(text: *mut [u64; 3], b: u64, c: u64, d: u64, e: u64, g: u64, size: f32) -> u64 {
    let original = original::<Tagged>(4);
    let Some((parts, time)) = careful(|| preview_name(|name| is(text, name))) else { return original(text, b, c, d, e, g, size) };
    let swapped = swap(text, &parts.first);
    let made = original(text, b, c, d, e, g, size);
    finished(made, parts.second.filter(|_| swapped), time)
}

const HOOKED: [Range; 5] = [NAME, REPLY, PLAIN, STYLED, TAGGED];

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    name_facts::install(m, slide)?;
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &RELIED)?;
    row::prepare(m, slide, &HOOKED)?;
    for range in HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let with = [name as *const () as usize, reply as *const () as usize, plain as *const () as usize, styled as *const () as usize, tagged as *const () as usize];
    for ((range, with), original) in HOOKED.into_iter().zip(with).zip(&ORIGINALS) {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, with)? };
        original.store(hook.original as usize, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(username: &str) -> Facts { Facts { username: username.into(), ..Facts::default() } }
    fn with(mode: Mode) -> Settings { Settings { mode, friends: Friends::Dms, display: false, replies: false } }
    fn drawn(s: Settings, streamer: bool, nick: &str, f: &Facts) -> String {
        match parts(s, streamer, nick, f) {
            None => nick.into(),
            Some(Parts { first, second: None }) => first,
            Some(Parts { first, second: Some(second) }) => format!("{first} ({second})"),
        }
    }

    #[test]
    fn the_four_modes() {
        let amy = facts("amy");
        assert_eq!([Mode::UserNick, Mode::NickUser, Mode::User, Mode::Nick].map(|m| drawn(with(m), false, "Pixel", &amy)), ["amy (Pixel)", "Pixel (amy)", "amy", "Pixel"]);
        assert_eq!(parts(with(Mode::Nick), false, "Pixel", &amy), None, "as Discord has it");
    }

    #[test]
    fn equal_names_are_drawn_once() {
        for mode in [Mode::UserNick, Mode::NickUser, Mode::Nick] { assert_eq!(parts(with(mode), false, "AMY", &facts("amy")), None); }
        assert_eq!(drawn(with(Mode::User), false, "AMY", &facts("amy")), "amy", "the username, as asked for");
        assert_eq!(parts(with(Mode::User), false, "amy", &facts("amy")), None);
    }

    #[test]
    fn display_names_and_streamer_mode() {
        let amy = Facts { display: Some("Amy D".into()), ..facts("amy") };
        let display = Settings { display: true, ..with(Mode::UserNick) };
        assert_eq!(drawn(display, false, "Pixel", &amy), "Amy D (Pixel)");
        assert_eq!(drawn(display, false, "Pixel", &facts("amy")), "amy (Pixel)", "no display name");
        assert_eq!(drawn(with(Mode::UserNick), true, "Pixel", &amy), "a… (Pixel)");
        assert_eq!(drawn(with(Mode::User), true, "Pixel", &facts("élan")), "é…");
        assert_eq!(drawn(display, true, "Pixel", &amy), "Amy D (Pixel)", "as in Vencord: only the username is shortened");
    }

    #[test]
    fn friend_nicknames() {
        let friend = |private, nick: Option<&str>| Facts { private, nick: nick.map(Into::into), friend: Some("Bestie".into()), ..facts("amy") };
        let named = |friends| Settings { friends, ..with(Mode::NickUser) };
        for (friends, server, server_nick, dm) in [
            (Friends::Dms, "Ann (amy)", "Pixel (amy)", "Bestie (amy)"),
            (Friends::Always, "Bestie (amy)", "Bestie (amy)", "Bestie (amy)"),
            (Friends::Fallback, "Bestie (amy)", "Pixel (amy)", "Bestie (amy)"),
        ] {
            assert_eq!(drawn(named(friends), false, "Ann", &friend(false, None)), server, "{friends:?}");
            assert_eq!(drawn(named(friends), false, "Pixel", &friend(false, Some("Pixel"))), server_nick, "{friends:?}");
            assert_eq!(drawn(named(friends), false, "Bestie", &friend(true, None)), dm, "{friends:?}");
        }
        assert_eq!(drawn(Settings { friends: Friends::Always, ..with(Mode::Nick) }, false, "Pixel", &friend(false, Some("Pixel"))), "Bestie");
    }

    #[test]
    fn the_tweak_holds_the_options() {
        for (mode, m) in MODES { for (friends, fr) in FRIENDS { for display in [false, true] { for replies in [false, true] {
            let s = settings(&format!("show-name:{mode}:{friends}:{display}:{replies}"));
            assert_eq!(s, Some(Settings { mode: m, friends: fr, display, replies }));
            assert_eq!(unpack(pack(s.unwrap())), s);
        } } } }
        assert_eq!(unpack(0), None);
        for bad in ["show-name:", "show-name:user:dms:true", "show-name:x:dms:true:true", "show-name:user:dms:1:true", "no-f1"] { assert_eq!(settings(bad), None, "{bad}"); }
    }

    #[test]
    fn a_previews_name_is_taken_once() {
        let set = || PREVIEW.with(|p| *p.borrow_mut() = Some(Preview { drawn: "@Pixel".into(), parts: Parts { first: "@amy".into(), second: None }, tag: false, time: None }));
        set();
        let text = |t: &str| [0u64, t.as_ptr() as u64, t.len() as u64];
        assert_eq!(preview_name(|n| unsafe { is(&text("Pixel"), n) }), None, "another text of the preview");
        assert_eq!(preview_name(|n| unsafe { is(&text("@Pixel"), n) }).unwrap().0.first, "@amy");
        assert_eq!(preview_name(|_| true), None);
    }

    #[test]
    fn a_reply_is_read_from_the_model() {
        let name = "Pixel";
        let mut model = vec![0u8; 0x320];
        let mut put = |at: usize, v: u64| model[at..at + 8].copy_from_slice(&v.to_le_bytes());
        put(0, 1); put(8, 7); put(REPLY_NAME, 5); put(REPLY_NAME + 8, name.as_ptr() as u64); put(REPLY_NAME + 16, 5);
        let at = model.as_ptr() as u64;
        assert!(preview(Some(Settings { replies: true, ..with(Mode::User) }), at, 1).is_none(), "nothing is known about them yet");
        assert!(preview(None, at, 1).is_none(), "previews are left alone");
        assert!(preview(Some(Settings { replies: true, ..with(Mode::User) }), 0x10, 1).is_none());
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain(RELIED).chain(HOOKED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKED { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
