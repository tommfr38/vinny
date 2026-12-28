//! ExpressionManager: what was clicked, the menus' lines for it, and which of your servers have it
//! or have room for it. The dialog is `expression_dialog.rs`, the requests `expression_requests.rs`;
//! what can be decided without Discord is the plugin's (`crates/vinny/src/plugins/expression_manager.rs`).
//!
//! Stable 2.0.102170; evidence, guesses and every difference from Vencord:
//! `vault/Research/ExpressionManager.md`.
//!
//! - **Messages**: the message menu's props say which emoji or sticker was clicked ([`CLICKED`]).
//! - **Pickers**: `emoji_menu.rs` has the hooks and asks here for rows.
//! - **Servers**: their emoji and stickers are read from Discord's cache, under its lock, always on
//!   a thread of Vinny's own; your permissions follow from the server's roles and yours.
//!
//! D15: names, ids and addresses are never logged.

use std::panic::catch_unwind;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use vinny::core::{Effect, MenuSubject};
use vinny::plugins::expression_manager::{self as plugin, sticker_link, Kind, Slots};
use vinny_hook::inline::safe_read;

use crate::cached_messages::cache_of;
use crate::emoji_facts::{servers, shared_text, Location, Locked, LOCK, UNLOCK};
use crate::emoji_menu::Row;
use crate::expression_dialog::{self as dialog, What};
use crate::menus::{icons, Act, Line, Place, Rich};
use crate::message_row::f;
use crate::overlay::word;
use crate::raw_data::{self, Json, Of};

type Range = (u64, u64, u64);

/// Relied on, not called. The address of a clicked expression's picture, which reads the [`CLICKED`]
/// enum; "Copy Emoji ID" and its neighbours, which read it too; the message menu making these of its
/// props; and Discord's lookup of a sticker, which walks the servers' stickers as Vinny does.
const RELIED: [Range; 4] = [
    (0x90c4138, 0x90c4234, 0xc2d20a90d5c3cdda),
    (0x654ada0, 0x654b3a8, 0x0c4076db08a5c504),
    (0x3c3e64c, 0x3c40e1c, 0x33158fd6414d70b5),
    (0xe43030c, 0xe430530, 0x71ee9a3a9992c606),
];

/// In the message menu's props: the expression that was clicked. An emoji: [`EMOJI`], its id. A
/// default emoji: [`EMOJI`] + 1. Nothing: [`NOTHING`]. Else a sticker: its picture's address (an
/// `Option<String>`), its id.
const CLICKED: u64 = 0x60;
const EMOJI: u64 = 1 << 63;
const NOTHING: u64 = -2i64 as u64;

/// A server's emoji (pointer, length), back from its entry's end; one is 0x50 bytes: there (1) or
/// not, id, .., name (a shared text), animated, managed.
const SERVER_EMOJI: u64 = 0xf0;
const EMOJI_SIZE: usize = 0x50;
const MOST_EMOJI: u64 = 1 << 14;
/// In the cache: the servers' stickers, a hash table (control bytes, mask, room left, count) whose
/// entries lie before the control bytes: the server, a Vec of records.
const STICKERS: u64 = 0xaec8 + 0xe0;
const STICKER_ENTRY: u64 = 0x20;
/// In a sticker's record: server, name, description (an `Option<String>`), tags, id, format.
const STICKER_SIZE: usize = 0x120;
const STICKER_SERVER: usize = 0x18;
const STICKER_NAME: usize = 0xc0;
const STICKER_DESCRIPTION: usize = 0xd8;
const STICKER_TAGS: usize = 0xf0;
const STICKER_ID: usize = 0x110;
const STICKER_FORMAT: usize = 0x11a;
const MOST_STICKERS: u64 = 1 << 12;
const LONGEST: u64 = 1 << 10;
const LOTTIE: u8 = 3;
const GIF: u8 = 4;

const ADMINISTRATOR: u64 = 1 << 3;
const MANAGE: u64 = 1 << 30;
const CREATE: u64 = 1 << 43;
/// How long a menu may wait for Discord's cache.
const PATIENCE: Duration = Duration::from_millis(100);

static HERE: Location = Location::of(b"vinny/expression_manager.rs\0");
static READY: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); if !on { dialog::close_all(); } }
pub(crate) fn on() -> bool { ON.load(Ordering::Relaxed) && READY.load(Ordering::Relaxed) }
fn setting(key: &str) -> bool { crate::native::named_setting(plugin::NAME, key).unwrap_or(true) }
pub(crate) fn toast(words: String) { crate::native::effects(vec![Effect::Toast(words)]); }
pub(crate) fn say(line: &str) { crate::log(&format!("ExpressionManager: {line}")); }

/// After `raw_data.rs`, `member_permissions.rs` and `category_dialog.rs`, whose parts it uses.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !raw_data::ready() { return Err("Discord's servers can't be read".into()); }
    if !crate::category_dialog::ready() { return Err("Vinny can't draw a dialog with text boxes".into()); }
    crate::message_row::prepare(m, slide, &[&RELIED[..], &[LOCK, UNLOCK]].concat())?;
    crate::expression_requests::install(m, slide)?;
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

// ------------------------------------------------------------------ what Discord has

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sticker { pub id: u64, pub server: u64, pub name: String, pub description: String, pub tags: String, pub format: u8 }
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Emoji { pub id: u64, pub server: u64, pub name: String, pub animated: bool, pub managed: bool }
#[derive(Default)]
pub(crate) struct All { pub servers: Vec<u64>, pub emoji: Vec<Emoji>, pub stickers: Vec<Sticker> }

fn at(b: &[u8], i: usize) -> u64 { u64::from_le_bytes(b[i..i + 8].try_into().expect("8 bytes")) }
fn string(b: &[u8], i: usize) -> Option<String> {
    let (cap, ptr, len) = (at(b, i), at(b, i + 8), at(b, i + 16));
    if cap == u64::MAX || len == 0 { return Some(String::new()); }
    if len > cap || len > LONGEST { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

fn sticker(b: &[u8]) -> Option<Sticker> {
    Some(Sticker { id: at(b, STICKER_ID), server: at(b, STICKER_SERVER), name: string(b, STICKER_NAME)?, description: string(b, STICKER_DESCRIPTION)?, tags: string(b, STICKER_TAGS)?, format: b[STICKER_FORMAT] })
}

/// The stickers of the servers you are in, from their table.
fn stickers(table: u64) -> Option<Vec<Sticker>> {
    let t = safe_read(table, 0x20)?;
    let (control, slots, count) = (at(&t, 0), at(&t, 8).checked_add(1)?, at(&t, 24));
    if count == 0 { return Some(vec![]); }
    if !slots.is_power_of_two() || slots > 1 << 16 || count > slots { return None; }
    let mut out = vec![];
    for (slot, b) in (0u64..).zip(safe_read(control, slots as usize)?) {
        // The top bit of a control byte is set where there is no entry.
        if b & 0x80 != 0 { continue; }
        let entry = safe_read(control.checked_sub((slot + 1) * STICKER_ENTRY)?, STICKER_ENTRY as usize)?;
        let (server, records, len) = (at(&entry, 0), at(&entry, 16), at(&entry, 24));
        if len == 0 { continue; }
        if len > MOST_STICKERS { return None; }
        for r in safe_read(records, len as usize * STICKER_SIZE)?.chunks_exact(STICKER_SIZE) {
            if at(r, STICKER_SERVER) != server { return None; }
            out.push(sticker(r)?);
        }
    }
    Some(out)
}

fn emoji(server: u64, end: u64) -> Option<Vec<Emoji>> {
    let list = safe_read(end - SERVER_EMOJI, 16)?;
    let (records, len) = (at(&list, 0), at(&list, 8));
    if len == 0 { return Some(vec![]); }
    if len > MOST_EMOJI { return None; }
    Some(safe_read(records, len as usize * EMOJI_SIZE)?.chunks_exact(EMOJI_SIZE).filter(|r| at(r, 0) == 1).map(|r| Emoji {
        id: at(r, 8), server, name: shared_text(at(r, 0x38), at(r, 0x40), LONGEST).unwrap_or_default(), animated: r[0x48] != 0, managed: r[0x49] != 0,
    }).collect())
}

/// Every server's emoji and stickers. On a thread that doesn't hold the cache's lock.
pub(crate) fn all(me: u64) -> Option<All> {
    crate::forget::with_client(me, 0, |client| {
        let cache = cache_of(client as u64)?;
        // SAFETY: Discord's functions, checked by `install`; the client is alive while this runs.
        let locked = unsafe { Locked::new(f(LOCK), f(UNLOCK), cache, &HERE) };
        let cache = locked.cache();
        let mut all = All { stickers: stickers(cache + STICKERS)?, ..All::default() };
        for s in servers(cache).ok()? {
            all.servers.push(s.id);
            all.emoji.extend(emoji(s.id, s.end)?);
        }
        Some(all)
    })?
}

/// One of your servers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Server { pub id: u64, pub name: String, pub icon: Option<String>, pub create: bool, pub manage: bool, pub slots: Slots }

fn value(j: &Json, key: &str) -> Option<String> { match j.get(key)? { Json::Text(t) | Json::Plain(t) if !t.is_empty() && t != "null" => Some(t.clone()), _ => None } }

/// What you may do there: everything as its owner, else what your roles give.
fn permissions(owner: bool, roles: &[(u64, u64)], everyone: u64, mine: &[u64]) -> u64 {
    if owner { return u64::MAX; }
    let bits = roles.iter().filter(|(id, _)| *id == everyone || mine.contains(id)).fold(0, |all, (_, p)| all | p);
    if bits & ADMINISTRATOR != 0 { u64::MAX } else { bits }
}

/// The server as Discord has it, without how full it is. As [`all`].
pub(crate) fn server(id: u64, me: u64) -> Option<Server> {
    let json = raw_data::read(&Of::Guild(id), Some(me))?;
    let (name, owner, roles) = crate::member_permissions::server(&json)?;
    let mine = crate::member_permissions::member(id, me, Some(me)).map(|m| m.roles).unwrap_or_default();
    let roles: Vec<(u64, u64)> = roles.iter().map(|r| (r.id, r.permissions)).collect();
    let bits = permissions(owner == me, &roles, id, &mine);
    let p = json.get("properties").unwrap_or(&json);
    let feature = |name: &str| matches!(p.get("features").or_else(|| json.get("features")), Some(Json::List(l)) if l.iter().any(|f| matches!(f, Json::Text(t) if t == name)));
    Some(Server {
        id, name, icon: value(p, "icon"), create: bits & CREATE != 0, manage: bits & MANAGE != 0,
        slots: Slots { tier: value(p, "premium_tier").and_then(|t| t.parse().ok()).unwrap_or(0), more_emoji: feature("MORE_EMOJI"), more_stickers: feature("MORE_STICKERS"), ..Slots::default() },
    })
}

/// The servers you may add to that have room, by name.
pub(crate) fn candidates(kind: Kind, animated: bool, me: u64) -> Option<Vec<Server>> {
    let all = all(me)?;
    let mut out: Vec<Server> = all.servers.iter().filter_map(|&id| {
        let mut s = server(id, me).filter(|s| s.create)?;
        // Those a bot or another service manages take no slot.
        let count = |animated| all.emoji.iter().filter(|e| e.server == id && !e.managed && e.animated == animated).count();
        (s.slots.emoji, s.slots.animated_emoji) = (count(false), count(true));
        s.slots.stickers = all.stickers.iter().filter(|s| s.server == id).count();
        s.slots.fits(kind, animated).then_some(s)
    }).collect();
    out.sort_by_cached_key(|s| s.name.to_lowercase());
    Some(out)
}

// ------------------------------------------------------------------ the menus

/// `ask` on a thread of its own: a menu is made while this one may hold the cache's lock.
fn quick<T: Send + 'static>(ask: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || { let _ = tx.send(catch_unwind(std::panic::AssertUnwindSafe(ask)).ok().flatten()); });
    rx.recv_timeout(PATIENCE).ok().flatten()
}

fn me() -> Option<u64> { crate::gateway::screen_account() }

/// Opens the dialog in the window the menu is in.
fn open(at: Option<(u64, u64)>, picker: bool, me: u64, what: What) {
    // shortcut: a picker whose menu doesn't say its window: the first one, right with one window open.
    let at = at.filter(|&(window, app)| crate::question::knows(window, app)).or_else(|| crate::question::windows().first().copied());
    match at { Some((window, app)) => dialog::open(window, app, picker, me, what), None => say("no window is known; nothing opens") }
}

/// Given gpui's window and app if the menu says them, and whether a picker is open behind it.
type Do = Rc<dyn Fn(Option<(u64, u64)>, bool)>;
/// A line of any of these menus.
struct Entry { id: &'static str, label: &'static str, icon: u16, act: Do }

fn opens(id: &'static str, label: &'static str, icon: u16, me: u64, what: What) -> Entry { Entry { id, label, icon, act: Rc::new(move |at, picker| open(at, picker, me, what.clone())) } }

fn clone(kind: Kind, me: u64, what: What) -> Entry {
    opens("vc-em-clone", match kind { Kind::Emoji => "Clone Emoji", Kind::Sticker => "Clone Sticker" }, icons::PLUS, me, what)
}

fn links(id: u64, gif: bool) -> Vec<Entry> {
    if !setting(plugin::LINKS) { return vec![]; }
    let does = |id, label, icon, fx: Vec<Effect>| Entry { id, label, icon, act: Rc::new(move |_, _| crate::native::effects(fx.clone())) };
    let link = sticker_link(id, gif, 512);
    vec![
        does("vc-copy-sticker-link", "Copy Sticker Link", icons::LINK, vec![Effect::Copy(link.clone()), Effect::Toast("Link copied!".into())]),
        does("vc-open-sticker-link", "Open Sticker Link", icons::OPEN_EXTERNAL, vec![Effect::OpenUrl(link)]),
    ]
}

/// "Edit" and "Delete", for one of a server you manage.
fn manage(edit: What, delete: What, kind: Kind, me: u64) -> Vec<Entry> {
    let (e, d) = match kind { Kind::Emoji => ("Edit Emoji", "Delete Emoji"), Kind::Sticker => ("Edit Sticker", "Delete Sticker") };
    vec![opens("vc-em-edit", e, icons::PENCIL, me, edit), opens("vc-em-delete", d, icons::TRASH, me, delete)]
}

fn rows(entries: Vec<Entry>) -> Vec<Row> { entries.into_iter().map(|e| Row { id: e.id, label: e.label, icon: e.icon, act: Rc::new(move |at| (e.act)(at, true)) }).collect() }

/// The rows for a custom emoji in a picker.
pub(crate) fn emoji_rows(id: u64, name: &str) -> Vec<Row> {
    let Some(me) = me() else { return vec![] };
    let mut out = vec![clone(Kind::Emoji, me, What::CloneEmoji { id, name: Some(plugin::plain(name).into()), message: None })];
    if setting(plugin::EDIT_AND_DELETE) && let Some(e) = quick(move || {
        let e = all(me)?.emoji.into_iter().find(|e| e.id == id)?;
        server(e.server, me)?.manage.then_some(e)
    }) {
        let name = plugin::plain(&e.name).to_string();
        out.extend(manage(What::EditEmoji { id, server: e.server, name: name.clone() }, What::Delete { kind: Kind::Emoji, id, gif: false, server: e.server, name }, Kind::Emoji, me));
    }
    rows(out)
}

/// The rows for a sticker in a picker. None for Discord's animated ones, as in Vencord.
pub(crate) fn sticker_rows(id: u64) -> Vec<Row> {
    let Some(me) = me() else { return vec![] };
    let known = quick(move || {
        let s = all(me)?.stickers.into_iter().find(|s| s.id == id)?;
        let manage = server(s.server, me).is_some_and(|s| s.manage);
        Some((s, manage))
    });
    // Not of a server you are in: one of Discord's own packs, whose stickers are nearly all Lottie.
    let Some((s, may)) = known.filter(|(s, _)| s.format != LOTTIE) else { return vec![] };
    let mut out = links(id, s.format == GIF);
    out.push(clone(Kind::Sticker, me, What::CloneSticker { id, gif: s.format == GIF }));
    if may && setting(plugin::EDIT_AND_DELETE) {
        let delete = What::Delete { kind: Kind::Sticker, id, gif: s.format == GIF, server: s.server, name: s.name.clone() };
        out.extend(manage(What::EditSticker(s), delete, Kind::Sticker, me));
    }
    rows(out)
}

/// What was right-clicked in a message.
#[derive(Clone, Debug, PartialEq)]
pub enum Clicked { Emoji(u64), Sticker { id: u64, gif: bool }, Image(String) }

/// From the message menu's props, before its builder uses them up.
pub fn clicked(props: u64) -> Option<Clicked> {
    if !on() { return None; }
    expression(props).or_else(|| crate::picture_menu::any(props).filter(|a| plugin::is_attachment(a)).map(Clicked::Image))
}

fn expression(props: u64) -> Option<Clicked> {
    let c = props.checked_add(CLICKED)?;
    match word(c)? {
        NOTHING => None,
        EMOJI => Some(Clicked::Emoji(word(c + 8).filter(|id| *id != 0)?)),
        w if w == EMOJI + 1 => None,
        cap => {
            let address = if cap == u64::MAX { String::new() } else { String::from_utf8(safe_read(word(c + 8)?, word(c + 16).filter(|n| *n < LONGEST)? as usize)?).ok()? };
            let file = address.split('?').next().unwrap_or("");
            // Discord's animated ones can't be cloned.
            if file.ends_with(".json") { return None; }
            Some(Clicked::Sticker { id: word(c + 24).filter(|id| *id != 0)?, gif: file.ends_with(".gif") })
        }
    }
}

/// The message menu's lines.
pub(crate) fn lines(s: &MenuSubject, c: Clicked) -> Vec<(Place, Vec<Line>)> {
    let Some(me) = s.me else { return vec![] };
    let message = s.message_id.map(|m| (s.channel_id, m));
    let of = |entries: Vec<Entry>| entries.into_iter().map(|e| {
        let act: Act = Rc::new(move |window, app| (e.act)(Some((window, app)), false));
        Line::Rich(Rich { id: e.id, label: e.label.into(), icon: Some(e.icon), act })
    }).collect();
    match c {
        Clicked::Emoji(id) => vec![(Place::BeforeLast, of(vec![clone(Kind::Emoji, me, What::CloneEmoji { id, name: None, message })]))],
        Clicked::Sticker { id, gif } => {
            let mut all = vec![clone(Kind::Sticker, me, What::CloneSticker { id, gif })];
            all.extend(links(id, gif));
            vec![(Place::BeforeLast, of(all))]
        }
        Clicked::Image(address) => vec![(Place::GroupOrBeforeLast("save-image"), of(vec![opens("vc-em-upload-as-emoji", "Upload as Emoji", icons::PLUS, me, What::Upload(address))]))],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_clicked_is_read_from_the_props() {
        let ask = |c: [u64; 4]| { let mut p = [0u64; 32]; p[12..16].copy_from_slice(&c); expression(p.as_ptr() as u64) };
        assert_eq!(ask([NOTHING, 0, 0, 0]), None);
        assert_eq!(ask([EMOJI, 22, 1, 0]), Some(Clicked::Emoji(22)));
        assert_eq!(ask([EMOJI + 1, 0, 0, 0]), None);
        let link = |t: &str| ask([t.len() as u64, t.as_ptr() as u64, t.len() as u64, 7]);
        assert_eq!(link("https://media.discordapp.net/stickers/7.gif?size=160"), Some(Clicked::Sticker { id: 7, gif: true }));
        assert_eq!(link("https://media.discordapp.net/stickers/7.png"), Some(Clicked::Sticker { id: 7, gif: false }));
        assert_eq!(link("https://media.discordapp.net/stickers/7.json"), None);
        assert_eq!(ask([u64::MAX, 0, 0, 7]), Some(Clicked::Sticker { id: 7, gif: false }));
        assert_eq!(clicked(0), None, "off");
    }

    #[test]
    fn permissions_come_from_the_roles() {
        let roles = [(1, 0), (2, CREATE), (3, ADMINISTRATOR), (4, MANAGE)];
        assert_eq!(permissions(false, &roles, 1, &[2]), CREATE);
        assert_eq!(permissions(false, &roles, 1, &[]), 0);
        assert_eq!(permissions(false, &roles, 4, &[2]), CREATE | MANAGE);
        assert_eq!(permissions(false, &roles, 1, &[3]), u64::MAX);
        assert_eq!(permissions(true, &roles, 1, &[]), u64::MAX);
    }

    #[test]
    fn stickers_are_read_from_their_table() {
        let text = |t: &'static str| [t.len() as u64, t.as_ptr() as u64, t.len() as u64];
        let mut r = [0u64; STICKER_SIZE / 8];
        r[STICKER_SERVER / 8] = 5;
        r[STICKER_NAME / 8..][..3].copy_from_slice(&text("cat"));
        r[STICKER_DESCRIPTION / 8] = u64::MAX;
        r[STICKER_TAGS / 8..][..3].copy_from_slice(&text("smile"));
        r[STICKER_ID / 8] = 7;
        r[STICKER_FORMAT / 8] = (GIF as u64) << (STICKER_FORMAT % 8 * 8);
        // One entry in the first of eight slots, before the control bytes.
        #[repr(C)] struct Table { entry: [u64; 4], control: [u8; 8] }
        let t = Table { entry: [5, 1, r.as_ptr() as u64, 1], control: [0x11, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff] };
        let head = [t.control.as_ptr() as u64, 7, 6, 1];
        assert_eq!(stickers(head.as_ptr() as u64), Some(vec![Sticker { id: 7, server: 5, name: "cat".into(), description: String::new(), tags: "smile".into(), format: GIF }]));
        assert_eq!(stickers([0u64; 4].as_ptr() as u64), Some(vec![]));
        assert_eq!(stickers([8u64, 7, 0, 1].as_ptr() as u64), None);
    }

    #[test]
    #[ignore = "needs the frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let file = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in RELIED { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        let code = |at: u64| u32::from_le_bytes(file[at as usize..at as usize + 4].try_into().unwrap());
        // The message menu: ldr x8, [x27, #CLICKED]!; cmn x8, #2 (nothing). The picture's address: ldr x1, [x20, #8] (an emoji's id).
        assert_eq!([code(0x3c3ea90), code(0x3c3ea94), code(0x90c4198)], [0xf840_0f68 | (CLICKED as u32) << 12, 0xb100_091f, 0xf940_0681]);
        // Discord's sticker lookup: ldr x14, [x0, #0xe0] (the servers' table); ldr x5, [x0, #id].
        assert_eq!([code(0xe430330), code(0xe4303a8)], [0xf940_700e, 0xf940_0005 | (STICKER_ID as u32 / 8) << 10]);
    }
}
