//! RoleColorEverywhere: the colour of somebody's top role on their mentions, in calls, among who
//! reacted and who voted, a role's own on its header in the member list, and a bit of the author's
//! in their messages (`vault/Research/RoleColorEverywhere.md`).
//!
//! Colours are read on Vinny's own thread ([`crate::asked`]) and set while Discord draws:
//! - mentions: in the pill's text box, from MentionAvatars' hook;
//! - calls: [`VOICE_NAME`] takes a colour, which Discord uses for who speaks;
//! - lists: while [`VOTER`], [`REACTOR`] or [`HEADER`] runs, the text it makes gets the colour;
//! - messages: the text's colour and the theme's are swapped while a message's text is made
//!   (`message_row.rs`).
//!
//! D15: no id or name is logged.

#![allow(improper_ctypes_definitions)]

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::asked::Asked;
use crate::colours::Hsla;
use crate::mention_avatars::{place_of, Who};
use crate::message_row::{self as row, colour_of, Node, Range};
use crate::raw_data::{Json, Of};

/// `(user, has server, server, name, muted, has colour, rgba, .., app on the stack)`: a name in a call.
const VOICE_NAME: Range = (0x3f86370, 0x3f86bcc, 0xe19a22cb3f85e0d5);
/// `(voter, has server, server, .., app) -> node`; the user's id is at `voter + 0x10`.
const VOTER: Range = (0x654a5c0, 0x654ac2c, 0x839dd60a95b88fcd);
/// `(list, index, ..)`: the list has its people at `[+0x10]` (pointer, count at `+0x18`) and its server at `+0x20`.
const REACTOR: Range = (0x22fa918, 0x22fb0d0, 0x95a92faf4ec66d5a);
/// `(style, colour, .., text, length, app) -> node`: the name in both lists.
const LIST_TEXT: Range = (0x665e094, 0x665e1d8, 0x426f05860f7d5b84);
/// `(group: str, .., four more on the stack) -> node`: a header in the member list. A role's group is its id.
const HEADER: Range = (0x681c994, 0x681d3ac, 0xd0aceaa712feac5e);
/// `(node, &string) -> node`: puts a text in. In a header: the title and the count.
const HEADER_TEXT: Range = (0x67df210, 0x67df2b8, 0xb8b234f467d8fdf2);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings { mentions: bool, headers: bool, voice: bool, reactors: bool, polls: bool, messages: bool, saturation: u8 }

/// `role-colors:<chatMentions>:<memberList>:<voiceUsers>:<reactorsList>:<pollResults>:<colorChatMessages>:<messageSaturation>`
pub fn settings(id: &str) -> Option<Settings> {
    let parts: Vec<&str> = id.strip_prefix("role-colors:")?.split(':').collect();
    let [a, b, c, d, e, g, n] = parts[..] else { return None };
    let on = |s: &str| s.parse::<bool>().ok();
    Some(Settings { mentions: on(a)?, headers: on(b)?, voice: on(c)?, reactors: on(d)?, polls: on(e)?, messages: on(g)?, saturation: n.parse().ok().filter(|n| *n <= 100)? })
}

static SET: Mutex<Option<Settings>> = Mutex::new(None);
fn now() -> Option<Settings> { *SET.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn set(settings: Option<Settings>) {
    *SET.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    if settings.is_none() { COLOURS.forget(); }
    crate::platform_status::redraw();
}

/// An event came. On the vinny thread.
pub fn seen(event: &str) {
    if now().is_none() { return; }
    match event {
        "GUILD_MEMBER_UPDATE" | "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" | "GUILD_ROLE_DELETE" => COLOURS.old(),
        // People Discord didn't know until now.
        "GUILD_MEMBERS_CHUNK" | "GUILD_MEMBER_LIST_UPDATE" => COLOURS.missing(|found| found.rgb.is_none()),
        _ => {}
    }
}

// ------------------------------------------------------------------ whose colour

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Whose { Member { server: u64, user: u64 }, Mentioned { message: u64, user: u64 }, Author(u64), Role(u64) }

/// Somebody's colour, with who they are and whether they're in a server, for IrcColors.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Found { user: u64, server: bool, rgb: Option<u32> }

static COLOURS: Asked<Whose, Found> = Asked::new(find);

fn find(account: u64, whose: Whose) -> Found {
    let member = |server: Option<u64>, user: u64| Found {
        user, server: server.is_some(),
        rgb: server.and_then(|s| crate::member_permissions::name_colour(s, user, Some(account))),
    };
    match whose {
        Whose::Member { server, user } => member(Some(server), user),
        Whose::Mentioned { message, user } => member(place_of(account, message).1, user),
        Whose::Author(message) => {
            let author = crate::message_text::json(Some(account), None, message)
                .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok()?["author"]["id"].as_str()?.parse().ok());
            author.map_or(Found::default(), |user| member(place_of(account, message).1, user))
        }
        Whose::Role(id) => {
            let Some(Json::Map(role)) = crate::raw_data::read(&Of::Role(id), Some(account)) else { return Found::default() };
            let rgb = role.into_iter().find(|(k, _)| k == "color").and_then(|(_, v)| match v { Json::Plain(n) => n.parse().ok(), _ => None });
            Found { rgb: rgb.filter(|c| *c != 0), ..Found::default() }
        }
    }
}

/// For draws: red, green, blue and alpha from the high byte down.
fn colour(whose: Whose) -> Option<u32> {
    let found = COLOURS.get(whose)?;
    let irc = match whose {
        Whose::Role(_) => None,
        // Vencord asks IrcColors in servers only, but for a message anywhere.
        Whose::Author(_) => crate::irc_colors::chat(found.user, !found.server, found.rgb.is_some()),
        _ if found.server => crate::irc_colors::chat(found.user, false, found.rgb.is_some()),
        _ => None,
    };
    irc.map(|c| { let [h, s, l, a] = c.hsla; Hsla { h, s, l, a }.to_rgba() }).or(found.rgb.map(|rgb| rgb << 8 | 0xff))
}

// ------------------------------------------------------------------ mentions

/// Discord's web app draws a coloured mention on a tenth of its colour.
const BEHIND: u32 = 0x1a;

/// A mention's text box, as `u32`s: the text's colour at `+0x8` (1, then hsla), what's behind at `+0x1c`.
pub(crate) unsafe fn pill(text: *mut u32, mentioned: impl FnOnce() -> Option<Who>) { unsafe {
    if !now().is_some_and(|s| s.mentions) { return; }
    let Some(Who::User(user)) = mentioned() else { return };
    let message = row::last_drawn().first().map_or(0, |r| r.0);
    let Some(rgba) = colour(Whose::Mentioned { message, user }) else { return };
    for (at, rgba) in [(2, rgba), (7, rgba & !0xff | BEHIND)] {
        let c = Hsla::from_rgba(rgba);
        text.add(at).write(1);
        for (i, part) in [c.h, c.s, c.l, c.a].into_iter().enumerate() { text.add(at + 1 + i).write(part.to_bits()); }
    }
} }

/// A person's chip in the message box: the text and what's behind (hsla), under the pointer and not.
pub(crate) unsafe fn chip(at: u64, server: Option<u64>, user: u64) { unsafe {
    if !now().is_some_and(|s| s.mentions) { return; }
    let Some(rgba) = server.and_then(|server| colour(Whose::Member { server, user })) else { return };
    for (to, rgba) in [(0x78, rgba), (0x88, rgba & !0xff | BEHIND), (0x98, rgba), (0xa8, rgba & !0xff | BEHIND)] {
        let c = Hsla::from_rgba(rgba);
        ((at + to) as *mut [f32; 4]).write_unaligned([c.h, c.s, c.l, c.a]);
    }
} }

// ------------------------------------------------------------------ calls

extern "C" fn voice_name(_: u64, regs: *const [u64; 9]) {
    if !now().is_some_and(|s| s.voice) { return; }
    // SAFETY: the stub's copy of the registers, read back after this.
    let regs = unsafe { &mut *regs.cast_mut() };
    if regs[1] & 1 == 0 { return; }
    if let Some(rgba) = colour(Whose::Member { server: regs[2], user: regs[0] }) { (regs[5], regs[6]) = (1, rgba.into()); }
}

// ------------------------------------------------------------------ lists

thread_local! {
    /// The colour for the texts of the row being made.
    static ROW: Cell<Option<u32>> = const { Cell::new(None) };
}

fn word(at: u64) -> Option<u64> { vinny_hook::inline::safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }

extern "C" fn voter(_: u64, regs: *const [u64; 9]) {
    let regs = unsafe { &*regs };
    let whose = || Some(Whose::Member { server: (regs[1] & 1 == 1).then_some(regs[2])?, user: word(regs[0] + 0x10)? });
    ROW.set(now().filter(|s| s.polls).and_then(|_| colour(whose()?)));
}

extern "C" fn reactor(_: u64, regs: *const [u64; 9]) {
    let regs = unsafe { &*regs };
    let whose = || {
        let (list, index) = (word(regs[0] + 0x10)?, regs[1]);
        if index >= word(list + 0x20)? { return None; }
        Some(Whose::Member { server: word(regs[0] + 0x20)?, user: word(word(list + 0x18)? + index * 0x28 + 0x10)? })
    };
    ROW.set(now().filter(|s| s.reactors).and_then(|_| colour(whose()?)));
}

extern "C" fn row_done(_: u64, _: *const [u64; 9]) { ROW.set(None) }

static LIST_TEXT_WAS: AtomicU64 = AtomicU64::new(0);
type ListText = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64) -> u64;
unsafe extern "C-unwind" fn list_text(a: u64, b: u64, c: u64, d: u64, e: u64, g: u64) -> u64 { unsafe {
    let was: ListText = std::mem::transmute(LIST_TEXT_WAS.load(Ordering::Acquire) as usize);
    coloured(was(a, b, c, d, e, g))
} }

unsafe fn coloured(node: u64) -> u64 { unsafe { ROW.get().map_or(node, |rgba| Node(node).colour(colour_of(rgba, 1.0)).0) } }

static HEADER_WAS: AtomicU64 = AtomicU64::new(0);
type Header = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64;
/// The last four are on the stack.
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn header(name: u64, len: u64, a: u64, b: u64, c: u64, d: u64, e: u64, g: u64, h: u64, i: u64, j: u64, k: u64) -> u64 { unsafe {
    struct Done;
    impl Drop for Done { fn drop(&mut self) { ROW.set(None); crate::better_role_context::in_header(None) } }
    let _done = Done;
    let role = role(name, len);
    crate::better_role_context::in_header(role);
    ROW.set(now().filter(|s| s.headers).and_then(|_| colour(Whose::Role(role?))));
    let was: Header = std::mem::transmute(HEADER_WAS.load(Ordering::Acquire) as usize);
    was(name, len, a, b, c, d, e, g, h, i, j, k)
} }

/// The role of a group: "online" and "offline" have none.
fn role(name: u64, len: u64) -> Option<u64> {
    if len > 20 { return None; }
    String::from_utf8(vinny_hook::inline::safe_read(name, len as usize)?).ok()?.parse().ok()
}

static HEADER_TEXT_WAS: AtomicU64 = AtomicU64::new(0);
unsafe extern "C-unwind" fn header_text(node: u64, text: u64) -> u64 { unsafe {
    let was: unsafe extern "C-unwind" fn(u64, u64) -> u64 = std::mem::transmute(HEADER_TEXT_WAS.load(Ordering::Acquire) as usize);
    crate::better_role_context::header_text(coloured(was(node, text)))
} }

// ------------------------------------------------------------------ messages

/// For the time a message's text is made: the colours Vencord sets on it, and `default`, the
/// text's own, mixed the same way.
pub(crate) fn message(default: u32) -> Option<(crate::theme::Swapped, u32)> {
    let part = now().filter(|s| s.messages && s.saturation != 0)?.saturation;
    let message = row::drawing_row()?.message;
    if row::drawn_deleted(message) { return None; }
    let rgba = colour(Whose::Author(message))?;
    let mixed = |with| mix(rgba, with, f32::from(part) / 100.0);
    let wanted: Vec<_> = ["text-default", "text-strong", "text-muted"].into_iter()
        .filter_map(|name| Some((name, mixed(crate::theme::colour(name)?)))).collect();
    Some((crate::theme::swap(&wanted), mixed(default)))
}

/// CSS's `color-mix(in oklab, a part, b)`, for opaque colours.
fn mix(a: u32, b: u32, part: f32) -> u32 {
    let (x, y) = (oklab(a), oklab(b));
    from_oklab(std::array::from_fn(|i| x[i] * part + y[i] * (1.0 - part)))
}

fn oklab(rgba: u32) -> [f32; 3] {
    let [r, g, b, _] = rgba.to_be_bytes().map(|v| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s]
}

fn from_oklab([l, a, b]: [f32; 3]) -> u32 {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let byte = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        ((if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
    };
    u32::from_be_bytes([byte(4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z), byte(-1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z),
        byte(-0.004_196_086 * x - 0.703_418_6 * y + 1.707_614_7 * z), 0xff])
}

// ------------------------------------------------------------------ installing

/// Each place by itself: one that isn't there leaves the others.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) {
    let at = |range: Range| (m.text_base + slide + range.0) as usize;
    let known = |ranges: &[Range]| {
        row::prepare(m, slide, ranges)?;
        ranges.iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0))
    };
    // SAFETY (all): the code there is what the arguments were read from; the callbacks don't unwind.
    let put = |range: Range, with: usize, was: &AtomicU64| unsafe {
        let hook = vinny_hook::inline::install(at(range), with)?;
        was.store(hook.original as u64, Ordering::Release);
        std::mem::forget(hook);
        Ok::<_, String>(())
    };
    let told = |what: &str, done: Result<(), String>| crate::log(&match done {
        Ok(()) => format!("RoleColorEverywhere: hooked {what}"),
        Err(e) => format!("RoleColorEverywhere: {what} stay as they are: {e}"),
    });
    told("the names in calls", known(&[VOICE_NAME]).and_then(|()| unsafe { vinny_hook::inline::probe(at(VOICE_NAME), 0, voice_name) }).map(std::mem::forget));
    told("who reacted and who voted", known(&[VOTER, REACTOR, LIST_TEXT]).and_then(|()| {
        put(LIST_TEXT, list_text as *const () as usize, &LIST_TEXT_WAS)?;
        unsafe {
            std::mem::forget(vinny_hook::inline::around(at(VOTER), 0, voter, row_done)?);
            std::mem::forget(vinny_hook::inline::around(at(REACTOR), 0, reactor, row_done)?);
        }
        Ok(())
    }));
    told("the member list's headers", known(&[HEADER, HEADER_TEXT]).and_then(|()| {
        put(HEADER_TEXT, header_text as *const () as usize, &HEADER_TEXT_WAS)?;
        put(HEADER, header as *const () as usize, &HEADER_WAS)
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_mix_as_in_css() {
        assert_eq!(mix(0xff00_00ff, 0x0000_ffff, 1.0), 0xff00_00ff);
        assert_eq!(mix(0xff00_00ff, 0x0000_ffff, 0.0), 0x0000_ffff);
        // CSS: oklab(0.5 0 0) between black and white.
        assert_eq!(mix(0xffff_ffff, 0x0000_00ff, 0.5), 0x6363_63ff);
    }

    #[test]
    fn settings_are_read_whole_or_not_at_all() {
        let s = settings("role-colors:true:false:true:true:true:false:30").unwrap();
        assert!(s.mentions && !s.headers && !s.messages && s.saturation == 30);
        assert_eq!(settings("role-colors:true:false:true:true:true:false:300"), None);
        assert_eq!(settings("role-colors:true:false"), None);
    }

    #[test]
    fn only_a_roles_group_has_a_role() {
        let of = |s: &str| role(s.as_ptr() as u64, s.len() as u64);
        assert_eq!((of("123456789012345678"), of("online"), of("")), (Some(123_456_789_012_345_678), None, None));
    }

    #[test]
    fn a_pill_without_the_plugin_is_left_alone() {
        let mut text = [7u32; 16];
        unsafe { pill(text.as_mut_ptr(), || panic!("not asked while off")) };
        assert_eq!(text, [7; 16]);
    }

    #[test]
    #[ignore = "reads the owner's frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [VOICE_NAME, VOTER, REACTOR, LIST_TEXT, HEADER, HEADER_TEXT] {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
            vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap();
        }
    }
}
