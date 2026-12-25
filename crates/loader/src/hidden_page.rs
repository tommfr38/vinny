//! ShowHiddenChannels' page: what stands in place of a channel the user can't open.
//!
//! Research: `vault/Research/Show Hidden Channels - Page.md`.
//!
//! Stable 2.0.102170 [V]. Discord checks nothing when a channel is clicked: it opens it, asks for
//! its messages, joins it if it is a voice channel, and leaves it at the server's next event.
//! - [`TAKEN`]: before Discord opens any channel it asks whether something else takes it (its own
//!   use is a warning page). Vinny takes a closed channel: it becomes the place on screen as
//!   Discord does it for channels behind a paid role, and nothing is selected, asked for or joined.
//!   It goes into the history as Discord puts any channel there.
//! - [`WALK`]: back, forward and the place kept over a restart. Discord asks [`TAKEN`] first there
//!   and gives up on a yes, so that question gets a no; it asks again when it opens the channel.
//! - [`LOST`]: whether the open channel is lost, asked at events. A closed one isn't.
//! - [`UNAVAILABLE`]: whether the place on screen can't be used, as in a server's outage. Discord
//!   then leaves out the chat, the member list, the search and the header's buttons by itself.
//! - [`REGION`] draws a part of the window. For a closed channel Vinny draws the page and header.
//!
//! No name, topic or id is logged (D15).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use vinny::plugins::show_hidden_channels::{closed, connected, is_voice, Channel, Closed, Detail, Parent, NOBODY, OBFUSCATED};
use vinny_hook::inline::safe_read;

use crate::composer::themed;
use crate::emoji_facts::{word, shared_text, ChannelOf, Location, Lock, Locked, PermissionsIn, Unlock, CHANNEL, CHANNELS, LOCK, PERMISSIONS, UNLOCK};
use crate::message_row::{self as row, f, Range};
use crate::translation_row::{string, STRING};
use crate::settings_page::Element;
use crate::ui::{self, Color};
use crate::who_reacted::{open_profile, picture, NAME_END, PICTURE, PROFILE, SESSION_ACCOUNT, SESSION_CLIENT, USER};

/// `(workspace, channel, cx) -> bool`. Replaced.
const TAKEN: Range = (0x35d9164, 0x35d9200, 0xe9521688133b3f0b);
/// `(workspace, server, cx) -> bool`. Replaced.
const LOST: Range = (0x6fb265c, 0x6fb2880, 0x78de70f9111ca7f0);
/// `(workspace, cx) -> Option<server>`. Replaced.
const UNAVAILABLE: Range = (0x7252530, 0x7252578, 0x09db23c50bd179ee);
/// `(workspace, part, data, window, cx) -> Option<element>`; the data is moved in. Replaced.
const REGION: Range = (0x7227c7c, 0x7228744, 0xfb9280561c396be0);

/// `(workspace, app) -> Option<id>`: the channel and the server of the place on screen.
const ROUTE_CHANNEL: Range = (0x6f96b48, 0x6f96bec, 0xa93c261e5d484825);
const ROUTE_SERVER: Range = (0x6f96aa4, 0x6f96b48, 0x2f53baca41c4a223);
/// `(workspace, app) -> bool`: no other page covers the channel.
const UNCOVERED: Range = (0x7252480, 0x72524c8, 0xf4d4a34a36c7092f);
/// `(workspace, channel, cx)`: makes the channel's server the one on screen; then the channel,
/// without selecting it in the client.
const TO_SERVER: Range = (0x6ffc7a4, 0x6ffc934, 0xecdf177fd1ed4d94);
const TO_CHANNEL: Range = (0x6ffc508, 0x6ffc5a0, 0x508a9cb9707d4894);
/// `(workspace, channel, no message, _, cx)`: selects the channel on screen in the client.
const SELECT: Range = (0x6fb2ea0, 0x6fb3054, 0x86ce25b47ab8f498);
/// `(cx) -> session`, `(session) -> &client`.
const SESSION: Range = (0x7069110, 0x706919c, 0xfdfbb45cb9c32cd7);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// `(&client, channel) -> bool`: the user is in this voice channel; the channel is behind a paid
/// role (Discord has a page of its own for it).
const CONNECTED: Range = (0xbd9eb74, 0xbd9ed04, 0x882a73b3b38968b4);
const GATED: Range = (0xa7a1074, 0xa7a10a0, 0xac6e051349c86c5d);

/// `(cache, server, user) -> &member or 0`.
const MEMBER: Range = (0xca4d360, 0xca4d454, 0x93d8ffd42b3660a7);

/// `(workspace, entry, bool, ask first?, window, cx) -> bool`. Around.
const WALK: Range = (0x6fa7110, 0x6fa7f08, 0xfb76e0fd2ae03d35);
/// `(workspace, app, &channel, &0u8)`: a channel into the history.
const REMEMBER: Range = (0x6e6acc8, 0x6e6ad5c, 0xe49b1045599b3c06);

const HOOKS: [Range; 4] = [TAKEN, LOST, UNAVAILABLE, REGION];
const CALLED: [Range; 22] = [WALK, REMEMBER, ROUTE_CHANNEL, ROUTE_SERVER, UNCOVERED, TO_SERVER, TO_CHANNEL, SELECT, SESSION, CLIENT_REF, CONNECTED, GATED, LOCK, UNLOCK, CHANNEL, PERMISSIONS,
    MEMBER, USER, PICTURE, PROFILE, NAME_END, STRING];

/// The parts [`REGION`] draws.
const NOTHING: u64 = 0;
const HEADER: u8 = 2;
const PAGE: u8 = 3;

const CLIENT_CACHE: u64 = 0x7d8;
const USERS: u64 = 0x3a90;
/// In a channel's record: its server, its category, name, flags and type.
const SERVER: usize = 0x0;
const PARENT: usize = 0x10;
const NAME: usize = 0x60;
const FLAGS: usize = 0x88;
const KIND: usize = 0xbc;
const SLOWMODE: usize = 0x54;
const NSFW: usize = 0xbe;
const RECORD: usize = 0xc0;
/// And what it points to, 0 if there is nothing: a voice channel's settings, and those for threads
/// and posts. In these, a byte that says a setting is there comes before it.
/// Found by comparing all of a cache's records with the settings Discord keeps on disk.
const VOICE: usize = 0xa8;
const REGION_NAME: usize = 0x0;
const BITRATE: usize = 0x34;
const USER_LIMIT: usize = 0x3c;
const VIDEO_QUALITY: usize = 0x48;
const THREADS: usize = 0xa0;
const POST_SLOWMODE: usize = 0x40;
const ARCHIVE_AFTER: usize = 0x48;
const SORT_ORDER: usize = 0x68;
const LAYOUT: usize = 0x6a;
const MORE: usize = 0x70;
/// Someone's names, each a pointer and a length: in a server; everywhere; their username.
const NICK: u64 = 0x50;
const DISPLAY_NAME: u64 = 0x30;
const USERNAME: u64 = 0x18;
/// In a voice state: whose it is.
const STATE_USER: u64 = 0x48;
/// The most people the page lists.
const MOST: usize = 200;
const LONGEST_NAME: u64 = 1 << 10;

static HERE: Location = Location::of(b"vinny/hidden_page.rs\0");
static ORIGINALS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The channel the page was last put up for, and whether the client doesn't have it selected.
static UP: AtomicU64 = AtomicU64::new(0);

type Ask = unsafe extern "C-unwind" fn(u64, u64, u64) -> u64;
type Region = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> Element;

/// gpui's `Option<u64>` as two registers.
#[repr(C)]
#[derive(Clone, Copy)]
struct Maybe { some: u64, value: u64 }
impl Maybe { fn get(self) -> Option<u64> { (self.some & 1 != 0).then_some(self.value) } }

unsafe fn original<T: Copy>(of: usize) -> T {
    const { assert!(std::mem::size_of::<T>() == 8) };
    let at = ORIGINALS[of].load(Ordering::Relaxed);
    unsafe { std::mem::transmute_copy(&at) }
}

/// Someone in a voice channel. `picture`: its address; none if Discord doesn't know them.
#[derive(Clone, PartialEq)]
struct Person { id: u64, name: String, picture: Option<String> }

/// The presses on people the page has: this and which person.
const PRESSED: u64 = 0x7368_6300_0000_0000;

/// What a press on the page's people needs: the session's name, the server, and who they are.
/// `count`: all of them, also those past [`MOST`].
struct Drawn { session: [u64; 2], server: u64, people: Vec<Person>, count: usize }
thread_local! {
    static DRAWN: RefCell<Option<Drawn>> = const { RefCell::new(None) };
    /// The next question whether a channel is taken is [`WALK`]'s own.
    static WALK_ASKS: Cell<bool> = const { Cell::new(false) };
}

/// A channel the user can't open, and why.
struct Shut { why: Closed, server: u64, channel: Channel }

/// The session, `&client` and cache of what `cx` belongs to.
unsafe fn client(cx: u64) -> Option<(u64, u64, u64)> { unsafe {
    let session = f::<unsafe extern "C-unwind" fn(u64) -> u64>(SESSION)(cx);
    let client = f::<unsafe extern "C-unwind" fn(u64) -> u64>(CLIENT_REF)(session);
    Some((session, client, read(read(client)? + CLIENT_CACHE)?))
} }

/// Who is in a voice channel, by name.
unsafe fn people(shut: &Shut, cx: u64) -> Option<Drawn> { unsafe {
    let (session, client, cache) = client(cx)?;
    let (count, named): (usize, Vec<(u64, Option<String>)>) = {
        let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
        let cache = locked.cache();
        let name = |at: u64| safe_read(at, 0x10).and_then(|b| shared_text(word(&b, 0)?, word(&b, 8)?, LONGEST_NAME));
        crate::hidden_channels::voice_states(cache, shut.channel.id, |states| (states.len(), states.iter().take(MOST).filter_map(|state| {
            let id = read(state + STATE_USER)?;
            let member = f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(MEMBER)(cache, shut.server, id);
            let user = f::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(USER)(cache + USERS, &id);
            let nick = if member != 0 { name(member + NICK) } else { None };
            Some((id, if user == 0 { None } else { nick.or_else(|| name(user + DISPLAY_NAME)).or_else(|| name(user + USERNAME)) }))
        }).collect()))
    };
    let mut people: Vec<Person> = named.into_iter().map(|(id, name)| match name {
        Some(name) => Person { id, name, picture: picture(client, Some(shut.server), id) },
        None => Person { id, name: "Unknown user".into(), picture: None },
    }).collect();
    // As under the channel's row.
    people.sort_by_cached_key(|p| p.name.to_lowercase());
    let name = [read(session + SESSION_ACCOUNT)?, f::<unsafe extern "C-unwind" fn(u64) -> u64>(NAME_END)(session + SESSION_CLIENT)];
    Some(Drawn { session: name, server: shut.server, people, count })
} }

pub fn owns(action: u64) -> bool { action & !0xffff == PRESSED }

/// Someone on the page was clicked.
pub fn clicked(action: u64, app: u64) {
    let who = DRAWN.with_borrow(|d| d.as_ref().and_then(|d| Some((d.session, d.server, d.people.get((action & 0xffff) as usize)?.id))));
    let Some((session, server, user)) = who else { return };
    let open = unsafe { open_profile(session, app, Some(server), user) };
    crate::log(if open { "ShowHiddenChannels: opened a profile" } else { "ShowHiddenChannels: Discord has no window for that profile" });
}

/// Whether `channel` is closed to the user, from Discord's own functions. Not from inside its
/// cache's lock.
unsafe fn shut(channel: u64, cx: u64) -> Option<Shut> { unsafe {
    let (_, client, _) = client(cx)?;
    let found = closed_channel(channel, cx)?;
    (f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(CONNECTED)(client, channel) & 1 == 0).then_some(found)
} }

/// The same, also while the user is connected to it: Discord then shows the call.
unsafe fn closed_channel(channel: u64, cx: u64) -> Option<Shut> { unsafe {
    let (_, client, cache) = client(cx)?;
    let found = {
        let locked = Locked::new(f::<Lock>(LOCK), f::<Unlock>(UNLOCK), cache, &HERE);
        let channel_of = f::<ChannelOf>(CHANNEL);
        let bits = |id| f::<PermissionsIn>(PERMISSIONS)(locked.cache(), id);
        let record = |id: u64| {
            let at = channel_of(locked.cache() + CHANNELS, &id);
            if at == 0 { None } else { safe_read(at, RECORD) }
        };
        let r = record(channel)?;
        if word(&r, SERVER) != Some(1) { return None; }
        let kind = u16::from_le_bytes([r[KIND], r[KIND + 1]]) as u8;
        // Only the user's own call can change the answer from here.
        let why = closed(kind, bits(channel), false)?;
        let parent = match (word(&r, PARENT), word(&r, PARENT + 8)) {
            (Some(1), Some(id)) => match record(id) {
                Some(p) if word(&p, FLAGS)? & OBFUSCATED == 0 => name(&p).map_or(Parent::Hidden, Parent::Named),
                _ => Parent::Hidden,
            },
            _ => Parent::None,
        };
        let more = |at| word(&r, at).filter(|p| *p != 0).and_then(|p| safe_read(p, MORE));
        let (voice, threads) = (more(VOICE), more(THREADS));
        Shut { why, server: word(&r, SERVER + 8)?, channel: Channel {
            id: channel, kind, flags: word(&r, FLAGS)?, name: name(&r).unwrap_or_default(), topic: String::new(), parent,
            nsfw: r[NSFW] == 1, slowmode: half(&r, SLOWMODE),
            bitrate: voice.as_ref().and_then(|v| half(v, BITRATE)), user_limit: voice.as_ref().and_then(|v| half(v, USER_LIMIT)),
            video_quality: voice.as_ref().and_then(|v| small(v, VIDEO_QUALITY)), region: voice.as_ref().and_then(|v| owned(v, REGION_NAME)),
            post_slowmode: threads.as_ref().and_then(|t| if t[POST_SLOWMODE] == 1 { half(t, POST_SLOWMODE + 4) } else { None }),
            archive_after: threads.as_ref().and_then(|t| if t[ARCHIVE_AFTER] == 1 { half(t, ARCHIVE_AFTER + 4) } else { None }),
            layout: threads.as_ref().and_then(|t| small(t, LAYOUT)), sort_order: threads.as_ref().and_then(|t| small(t, SORT_ORDER)),
        } }
    };
    (f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(GATED)(client, channel) & 1 == 0).then_some(found)
} }

fn read(at: u64) -> Option<u64> { safe_read(at, 8).and_then(|b| word(&b, 0)).filter(|v| *v != 0) }
fn half(b: &[u8], at: usize) -> Option<u64> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as u64) }
/// A one-byte setting after the byte that says it is there.
fn small(b: &[u8], at: usize) -> Option<u64> { (b[at] == 1).then(|| b[at + 1] as u64) }
/// A `String` that may be missing: room (then impossibly much), pointer, length.
fn owned(b: &[u8], at: usize) -> Option<String> {
    let [room, text, len] = [word(b, at)?, word(b, at + 8)?, word(b, at + 16)?];
    if room > LONGEST_NAME || len == 0 || len > room { return None; }
    String::from_utf8(safe_read(text, len as usize)?).ok()
}
fn name(record: &[u8]) -> Option<String> { crate::emoji_facts::shared_text(word(record, NAME)?, word(record, NAME + 8)?, LONGEST_NAME) }

unsafe fn app_of(cx: u64) -> u64 { unsafe { (cx as *const u64).read() } }
unsafe fn route(workspace: u64, cx: u64) -> Option<u64> { unsafe { f::<unsafe extern "C-unwind" fn(u64, u64) -> Maybe>(ROUTE_CHANNEL)(workspace, app_of(cx)).get() } }

/// The closed channel on screen, if nothing covers it.
unsafe fn on_screen(workspace: u64, cx: u64) -> Option<Shut> { unsafe {
    let channel = route(workspace, cx)?;
    // Once the plugin stops, Discord leaves the page at the server's next event. Until then the
    // page stays: without it an empty chat would show.
    if crate::hidden_channels::wanted().is_none() && UP.load(Ordering::Relaxed) != channel { return None; }
    if f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(UNCOVERED)(workspace, app_of(cx)) & 1 == 0 { return None; }
    shut(channel, cx)
} }

unsafe extern "C-unwind" fn taken(workspace: u64, channel: u64, cx: u64) -> u64 { unsafe {
    let walk_asks = WALK_ASKS.take();
    if crate::hidden_channels::wanted().is_none() || shut(channel, cx).is_none() {
        // Discord selects it now.
        if !walk_asks && UP.load(Ordering::Relaxed) == channel { UP.store(0, Ordering::Relaxed); }
        return original::<Ask>(0)(workspace, channel, cx);
    }
    if walk_asks { return 0; }
    UP.store(channel, Ordering::Relaxed);
    f::<unsafe extern "C-unwind" fn(u64, u64, *const u64, *const u8)>(REMEMBER)(workspace, app_of(cx), &channel, &0);
    f::<Ask>(TO_SERVER)(workspace, channel, cx);
    f::<Ask>(TO_CHANNEL)(workspace, channel, cx);
    crate::log("ShowHiddenChannels: showed the page of a closed channel");
    1
} }

extern "C" fn walk_starts(_: u64, regs: *const [u64; 9]) { WALK_ASKS.set(unsafe { (*regs)[3] } & 1 != 0); }
extern "C" fn walk_ends(_: u64, _: *const [u64; 9]) { WALK_ASKS.set(false); }

unsafe extern "C-unwind" fn lost(workspace: u64, server: u64, cx: u64) -> u64 { unsafe {
    let here = route(workspace, cx);
    if let Some(shut) = crate::hidden_channels::wanted().and(here).and_then(|c| closed_channel(c, cx)) {
        // Someone came or left: Discord redraws nothing here for that.
        if shut.server == server && is_voice(shut.channel.kind) && let Some(now) = people(&shut, cx) && DRAWN.with_borrow(|d| d.as_ref().is_some_and(|d| d.people != now.people || d.count != now.count)) {
            crate::hidden_channels::redraw();
        }
        return 0;
    }
    let lost = original::<Ask>(1)(workspace, server, cx);
    // The page's channel opened to the user while they were on it: the client has yet to select
    // it, as Discord does after its own page.
    let up = UP.load(Ordering::Relaxed);
    if up != 0 && here == Some(up) {
        UP.store(0, Ordering::Relaxed);
        if lost & 1 == 0 { f::<unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> u64>(SELECT)(workspace, up, 0, 0, cx); }
    }
    lost
} }

unsafe extern "C-unwind" fn unavailable(workspace: u64, cx: u64) -> Maybe { unsafe {
    let theirs = original::<unsafe extern "C-unwind" fn(u64, u64) -> Maybe>(2)(workspace, cx);
    if theirs.get().is_some() || on_screen(workspace, cx).is_none() { return theirs; }
    f::<unsafe extern "C-unwind" fn(u64, u64) -> Maybe>(ROUTE_SERVER)(workspace, app_of(cx))
} }

unsafe extern "C-unwind" fn region(workspace: u64, part: u64, data: u64, window: u64, cx: u64) -> Element { unsafe {
    let theirs = original::<Region>(3);
    if !matches!(part as u8, HEADER | PAGE) || !ui::enabled() { return theirs(workspace, part, data, window, cx); }
    let Some(shut) = on_screen(workspace, cx) else { return theirs(workspace, part, data, window, cx) };
    // Discord lets go of what the part is drawn with.
    theirs(workspace, NOTHING, data, window, cx);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| if part as u8 == PAGE { page(&shut, cx) } else { header(&shut) }))
        .unwrap_or(Element([0; 4]))
} }

// ------------------------------------------------------------------ drawing

const WHITE: Color = Color(0.0, 0.0, 1.0, 1.0);
const GREY: Color = Color(0.0, 0.0, 0.65, 1.0);
const LINE: Color = Color(0.0, 0.0, 1.0, 0.1);
const BOX: Color = Color(0.0, 0.0, 1.0, 0.04);

/// Vencord's layout, in pixels: 35rem wide with 1rem at each side, 1rem apart, 3rem above.
const WIDE: f32 = 528.0;
const GAP: f32 = 16.0;

unsafe fn say(parent: &mut ui::Div, text: &str) { unsafe { ui::add_string(parent, string(text)) } }

/// A line of text of its own.
unsafe fn line(text: &str, size: f32, color: Color, set: impl FnOnce(&ui::Style)) -> ui::Div { unsafe {
    let mut line = ui::div();
    let style = ui::style(&mut line);
    style.text_size(size).text_color(color);
    set(&style);
    say(&mut line, text);
    line
} }

unsafe fn header(shut: &Shut) -> Element { unsafe {
    let mut bar = ui::div();
    ui::style(&mut bar).flex_row().center().gap(8.0).width_fraction(1.0).height_fraction(1.0).padding_sides(0.0, 16.0);
    ui::add_icon(&mut bar, "icons/Lock.svg", 20.0, themed("channel-icon", GREY));
    ui::add_div(&mut bar, line(&shut.channel.title(shut.why), 16.0, themed("text-strong", WHITE), |s| { s.medium(); }));
    let mut under = ui::div();
    ui::style(&mut under).absolute().left(0.0).right(0.0).bottom(0.0).height(1.0).background(themed("border-subtle", LINE));
    ui::add_div(&mut bar, under);
    ui::finish(bar)
} }

/// One of the page's boxes.
unsafe fn section() -> ui::Div { unsafe {
    let mut section = ui::column(8.0);
    ui::style(&mut section).width_fraction(1.0).padding(GAP).radius(8.0)
        .border(1.0, themed("border-subtle", LINE)).background(themed("background-mod-subtle", BOX));
    section
} }

unsafe fn heading(text: &str) -> ui::Div { unsafe { line(text, 16.0, themed("text-strong", WHITE), |s| { s.bold(); }) } }

unsafe fn page(shut: &Shut, cx: u64) -> Element { unsafe {
    let c = &shut.channel;
    let (strong, muted) = (themed("text-strong", WHITE), themed("text-muted", GREY));
    let mut column = ui::column(GAP);
    ui::style(&mut column).width(WIDE);

    let mut top = ui::column(8.0);
    ui::style(&mut top).width_fraction(1.0).center();
    let mut logo = ui::div();
    ui::style(&mut logo).padding_bottom(8.0);
    ui::add_icon(&mut logo, "icons/Lock.svg", 120.0, themed("channel-icon", GREY));
    ui::add_div(&mut top, logo);
    ui::add_div(&mut top, line(&c.title(shut.why), 24.0, strong, |s| { s.bold(); }));
    if let Some(topic) = c.shown_topic() { ui::add_div(&mut top, line(topic, 16.0, themed("text-default", WHITE), |_| {})); }
    ui::add_div(&mut top, line(&c.description(shut.why), 16.0, muted, |_| {}));
    let tags = c.tags();
    if !tags.is_empty() {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().flex_wrap().justify_center().gap(8.0);
        for tag in tags {
            let mut pill = ui::div();
            ui::style(&mut pill).padding_sides(4.0, 8.0).radius(12.0).background(themed("background-mod-subtle", BOX)).text_size(12.0).text_color(muted).bold();
            ui::add_text(&mut pill, tag);
            ui::add_div(&mut row, pill);
        }
        ui::add_div(&mut top, row);
    }
    ui::add_div(&mut column, top);

    if is_voice(c.kind) && let Some(drawn) = people(shut, cx) {
        let mut section = section();
        ui::add_div(&mut section, heading(&connected(drawn.count)));
        if drawn.people.is_empty() { ui::add_div(&mut section, line(NOBODY, 14.0, muted, |_| {})); }
        for (i, person) in drawn.people.iter().enumerate() { ui::add_div(&mut section, someone(i, person, app_of(cx))); }
        ui::add_div(&mut column, section);
        DRAWN.set(Some(drawn));
    }

    let mut details = section();
    ui::add_div(&mut details, heading("Details"));
    let mut grid = ui::div();
    ui::style(&mut grid).flex_row().flex_wrap().gap(GAP).width_fraction(1.0);
    for detail in c.details() {
        let mut cell = ui::column(4.0);
        // Two in a row, as Vencord's grid has them at this width.
        ui::style(&mut cell).width((WIDE - 2.0 * GAP - 2.0 - GAP) / 2.0);
        let (label, value, tip) = match detail {
            Detail::Text(label, value) => (label, value, None),
            Detail::Date(label, ms) => { let [long, full] = dates(ms); (label, long.to_string(), Some(full)) }
        };
        ui::add_div(&mut cell, line(label, 12.0, muted, |s| { s.medium(); }));
        let mut row = ui::div();
        ui::style(&mut row).flex_row();
        let mut value = line(&value, 14.0, strong, |s| { s.medium(); });
        if let Some(tip) = tip {
            const NAME: &str = "vinny-hidden-created";
            if ui::group(&mut value, NAME) { crate::composer::add_tip(&mut value, NAME, tip, false); }
        }
        ui::add_div(&mut row, value);
        ui::add_div(&mut cell, row);
        ui::add_div(&mut grid, cell);
    }
    ui::add_div(&mut details, grid);
    ui::add_div(&mut column, details);

    let mut middle = ui::div();
    ui::style(&mut middle).flex_row().justify_center().width_fraction(1.0).padding_sides(48.0, 16.0);
    ui::add_div(&mut middle, column);
    let mut whole = ui::div();
    // In the middle while it fits, as Vencord's.
    ui::style(&mut whole).flex_column().justify_center().width_fraction(1.0).height_fraction(1.0);
    ui::add_div(&mut whole, if ui::can_scroll() { ui::scrolling("vinny-hidden-page", middle, 0.0) } else { middle });
    ui::finish(whole)
} }

/// A person: their picture and name; a click opens their profile.
unsafe fn someone(which: usize, person: &Person, app: u64) -> ui::Div { unsafe {
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().gap(8.0).padding_sides(4.0, 0.0).radius(4.0).width_fraction(1.0);
    if let Some(address) = &person.picture {
        let mut face = ui::div();
        ui::style(&mut face).keep_size().size(32.0, 32.0);
        ui::add_round_picture(&mut face, string(address), 32.0, 0.0, app);
        ui::add_div(&mut row, face);
    }
    ui::add_div(&mut row, line(&person.name, 16.0, themed("text-default", WHITE), |s| { s.medium(); }));
    if let Some(over) = ui::hover_style(&mut row) { over.background(themed("background-mod-normal", LINE)); }
    ui::on_press(&mut row, PRESSED | which as u64);
    row
} }

/// A time in the Mac's own way: the long date, and all of it. Each is kept, as the tooltip's text
/// must last.
fn dates(ms: u64) -> [&'static str; 2] {
    thread_local! { static KEPT: RefCell<HashMap<u64, [&'static str; 2]>> = RefCell::new(HashMap::new()); }
    KEPT.with_borrow_mut(|k| *k.entry(ms).or_insert_with(|| written(ms).map(|s| &*s.leak())))
}

/// `[long date, full date and time]`.
fn written(ms: u64) -> [String; 2] {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    // NSDateFormatterStyle: 0 none, 1 short, 3 long, 4 full.
    [(3usize, 0usize), (4, 1)].map(|(day, time)| unsafe {
        let date: Option<Retained<AnyObject>> = msg_send![class!(NSDate), dateWithTimeIntervalSince1970: ms as f64 / 1000.0];
        let text: Option<Retained<NSString>> = date.and_then(|d| msg_send![class!(NSDateFormatter), localizedStringFromDate: &*d, dateStyle: day, timeStyle: time]);
        text.map_or(String::new(), |t| t.to_string())
    })
}

/// Hooks the opening of a channel and the parts of the window, if this is the build Vinny knows.
/// Hooks nothing if anything is different.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &[&HOOKS[..], &CALLED[..]].concat())?;
    for range in HOOKS.into_iter().chain([WALK]) { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let new = [taken as *const () as usize, lost as *const () as usize, unavailable as *const () as usize, region as *const () as usize];
    for ((range, new), original) in HOOKS.into_iter().zip(new).zip(&ORIGINALS) {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, new)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + WALK.0) as usize, 0, walk_starts, walk_ends)? });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_written_long_and_in_full() {
        let [long, full] = dates(1_420_070_400_000 + 43_200_000);
        assert!(long.contains("2015") && full.contains("2015") && full.len() > long.len());
        assert!(std::ptr::eq(dates(1_420_070_400_000 + 43_200_000)[0], long), "written once");
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKS.into_iter().chain(CALLED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKS.into_iter().chain([WALK]) { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
