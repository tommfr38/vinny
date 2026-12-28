//! PermissionsViewer: what Discord's cache says about permissions, the menu lines, and the shield
//! after the roles on a profile and the button for more of them. The window and the popout are `permissions_dialog.rs`; which
//! permissions are shown, and how, is the plugin's (`crates/vinny/src/plugins/permissions_viewer.rs`).
//!
//! Stable 2.0.102170; evidence, guesses and differences from Vencord:
//! `vault/Research/Server Plugins - Permissions.md`.
//!
//! The cache is only read on threads of Vinny's own: Discord ends itself if a thread takes its
//! lock twice. D15: no name, id or permission is logged.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use vinny::core::{Effect, MenuKind, MenuSubject};
use vinny::plugins::permissions_viewer::{of_channel, of_roles, roles_of, sort_roles, Entry, Overwrite, Role, Who};
use vinny::plugins::view_icons::default_avatar;
use vinny_hook::inline::safe_read;

use crate::composer::themed;
use crate::emoji_facts::{shared_text, word, Location, Locked, LOCK, UNLOCK};
use crate::menus::{icons, HeaderLine, Line, Place, Rich};
use crate::message_row::{self as row, f};
use crate::name_extras::{self, Picture, Table};
use crate::name_facts::MEMBER;
use crate::overlay::lock;
use crate::question::{outline, ink};
use crate::raw_data::{self, Json, Of};
use crate::settings_page::Element;
use crate::ui;

type Range = (u64, u64, u64);

/// `(args, theme) -> node`: the roles of a profile; `args` are used up. In the popout and side panel
/// it is called inside `review_card.rs`' hook, in the large card inside [`LARGE`], in a profile made
/// of tiles inside [`TILE`].
const LIST: Range = (0x73cc384, 0x73cc554, 0xfd44c6b69e9dc401);
/// `(client, profile, _, _, app) -> node or 0`: the roles of the large card.
const LARGE: Range = (0x73babc0, 0x73bae80, 0x77526e15afac6cdb);
/// `(view, data, window, cx) -> Option<element>`: the "Roles" tile of `UserProfileModalV2`, which is
/// the same kind of view as the popout.
const TILE: Range = (0xcd80e0, 0xcd8314, 0x3cf74188a77b034c);
/// `(how many are hidden, whether all are shown, how many there are, theme) -> node`: "+3" or
/// "Collapse Roles". `expand_roles.rs` replaces it, so it is called where it is.
const TOGGLE: Range = (0x73cb864, 0x73cbc18, 0x718503baf17aadce);
/// `(node, node or 0) -> node`: adds a child.
const CHILD: Range = (0x743528c, 0x743533c, 0x7ec604cce4766c04);
/// `(&client, server, &roles, how many, 1)`: Discord's "View Server As Role".
const VIEW_AS: Range = (0xbaf2a74, 0xbaf2aa8, 0x1d66b1cbc054ebef);
/// Not called. Discord's own use of [`VIEW_AS`]; the caller of [`LIST`] in the popout and in tiles;
/// and where a member's roles are read.
const RELIED: [Range; 4] = [
    (0x1af0a68, 0x1af0b00, 0x8279d66304d52afb),
    (0xbaf2cfc, 0xbaf3018, 0x9f4ed42469a9333b),
    (0xcc4280, 0xcc4bb0, 0xff45aab1974d03f9),
    (0xc6d4d38, 0xc6d4e54, 0x92bf05429972f4f9),
];

/// In [`LIST`]'s arguments, by words: how many are hidden; in a byte whether all are shown (2: no
/// such button); the "+" or 0; how many there are.
const HIDDEN: usize = 5;
const ALL_SHOWN: usize = 6;
const ADD: usize = 8;
const COUNT: usize = 9;
const ARGS: usize = 11;
const NO_TOGGLE: u8 = 2;
/// In [`LARGE`]'s profile: whether there is a server (1), the server, and the user.
const LARGE_SERVER: u64 = 8;
const LARGE_USER: u64 = 0x478;
/// In a profile's view: whether there is a server (1), the server, and the user.
const VIEW_SERVER: u64 = 8;
const VIEW_USER: u64 = 0x2630;

/// In a member: the nickname, and where the roles are and how many.
const NICK: usize = 0x50;
const ROLES: usize = 0x38;
const MEMBER_SIZE: usize = 0x60;
const MOST_ROLES: u64 = 1 << 12;

static HERE: Location = Location::of(b"vinny/member_permissions.rs\0");
static ON: AtomicBool = AtomicBool::new(false);
/// Whether a member can be read, and whether "View As Role" was found.
static READY: AtomicBool = AtomicBool::new(false);
static CAN_VIEW_AS: AtomicBool = AtomicBool::new(false);
pub fn on() -> bool { ON.load(Ordering::Relaxed) }
pub fn say(line: &str) { crate::log(&format!("permissions: {line}")); }

const LABEL: &str = "View Permissions";
const ID: &str = "vc-perm-viewer-permissions";

/// The plugin's switch. From any thread.
pub fn set(on: bool) {
    let was = ON.swap(on, Ordering::Relaxed);
    let act = |server, window, app| crate::permissions_dialog::open(About::Server(server), window, app);
    crate::menus::set_header_line(HeaderLine { id: ID, label: LABEL, icon: icons::SAFETY, act, ready: raw_data::ready }, on);
    if !on { crate::permissions_dialog::close_all(); }
    if was != on { redraw(); }
}
/// An event of Discord's gateway: members may have come that the window asked for.
pub fn seen(event: &str) { if on() && event == "GUILD_MEMBERS_CHUNK" { crate::permissions_dialog::members_came(); } }
/// Profiles on screen follow the switch.
fn redraw() { if !cfg!(test) && let Some(app) = row::any_app() { crate::window_refresh::soon(app); } }

// ------------------------------------------------------------------ reading

/// Whose permissions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum About { Member { server: u64, user: u64 }, Channel(u64), Server(u64) }

pub struct Person { pub name: String, pub picture: String }

/// All that the window or the popout shows.
pub struct View {
    pub server: u64,
    pub header: String,
    pub owner: bool,
    /// The server's roles, or the member's.
    pub roles: Vec<Role>,
    pub entries: Vec<Entry>,
    pub people: HashMap<u64, Person>,
    /// Those of a channel's list whom Discord doesn't have as members: the window asks for them.
    pub missing: Vec<u64>,
    pub view_as: bool,
}

fn number<T: std::str::FromStr>(v: Option<&Json>) -> Option<T> { match v? { Json::Text(t) | Json::Plain(t) => t.parse().ok(), _ => None } }
fn text(v: Option<&Json>) -> Option<String> { match v? { Json::Text(t) if !t.is_empty() => Some(t.clone()), _ => None } }
fn list(v: Option<&Json>) -> &[Json] { match v { Some(Json::List(l)) => l, _ => &[] } }

fn role(j: &Json) -> Option<Role> {
    Some(Role {
        id: number(j.get("id"))?, name: text(j.get("name")).unwrap_or_default(), permissions: number(j.get("permissions"))?,
        position: number(j.get("position")).unwrap_or(0), colour: number(j.get("color")).unwrap_or(0),
        icon: text(j.get("icon")), emoji: text(j.get("unicode_emoji")),
    })
}

fn overwrite(j: &Json) -> Option<Overwrite> {
    // 0 is a role, 1 a member; older ones say it in a word.
    let member = match j.get("type")? { Json::Plain(t) | Json::Text(t) => match t.as_str() { "1" | "member" => true, "0" | "role" => false, _ => return None }, _ => return None };
    Some(Overwrite { id: number(j.get("id"))?, member, allow: number(j.get("allow")).unwrap_or(0), deny: number(j.get("deny")).unwrap_or(0) })
}

/// A server's name, its owner, and its roles in Discord's order.
pub(crate) fn server(j: &Json) -> Option<(String, u64, Vec<Role>)> {
    let own = |key: &str| j.get(key).or_else(|| j.get("properties")?.get(key));
    let mut roles: Vec<Role> = list(j.get("roles")).iter().map(role).collect::<Option<_>>()?;
    if roles.is_empty() { return None; }
    sort_roles(&mut roles);
    Some((text(own("name")).unwrap_or_default(), number(own("owner_id")).unwrap_or(0), roles))
}

pub(crate) fn person(j: &Json, id: u64) -> Option<Person> {
    let name = text(j.get("username"))?;
    let discriminator = text(j.get("discriminator")).unwrap_or_else(|| "0".into());
    // Bots still have the four digits.
    let tagged = discriminator.parse::<u32>().is_ok_and(|d| d != 0);
    let picture = match text(j.get("avatar")) {
        Some(hash) => format!("https://cdn.discordapp.com/avatars/{id}/{hash}.webp?size=80"),
        None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", default_avatar(id, &discriminator)),
    };
    Some(Person { name: if tagged { format!("{name}#{discriminator}") } else { name }, picture })
}

pub(crate) struct Member { pub(crate) roles: Vec<u64>, nick: Option<String> }

/// Someone as Discord has them in a server, if it has. The thread must not hold the cache's lock.
pub(crate) fn member(server: u64, user: u64, me: Option<u64>) -> Option<Member> {
    if !READY.load(Ordering::Relaxed) { return None; }
    crate::forget::with_client(me.unwrap_or(0), 0, |client| {
        let cache = crate::cached_messages::cache_of(client as u64)?;
        // SAFETY: Discord's functions, checked by `install`; the client is alive while this runs.
        unsafe {
            let locked = Locked::new(f(LOCK), f(UNLOCK), cache, &HERE);
            let at = f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(MEMBER)(locked.cache(), server, user);
            if at == 0 { return None; }
            of_member(at)
        }
    })?
}

/// The colour of someone's name in a server: that of their highest role with one. On a thread of Vinny's own.
pub(crate) fn name_colour(server: u64, user: u64, me: Option<u64>) -> Option<u32> {
    let mut roles: Vec<Role> = member(server, user, me)?.roles.iter().filter_map(|id| role(&raw_data::read(&Of::Role(*id), me)?)).collect();
    sort_roles(&mut roles);
    roles.iter().map(|r| r.colour).find(|c| *c != 0)
}

/// A member's record.
fn of_member(at: u64) -> Option<Member> {
    let m = safe_read(at, MEMBER_SIZE)?;
    let (roles, count) = (word(&m, ROLES)?, word(&m, ROLES + 8)?);
    if count > MOST_ROLES { return None; }
    let roles = if count == 0 { vec![] } else { safe_read(roles, count as usize * 8)?.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect() };
    Some(Member { roles, nick: shared_text(word(&m, NICK)?, word(&m, NICK + 8)?, 512).filter(|t| !t.is_empty()) })
}

/// Vencord's `isMember`, asked on a thread. `false` too if Discord's cache is busy for longer than a menu may wait.
fn is_member(server: u64, user: u64, me: Option<u64>) -> bool {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || { let _ = tx.send(catch_unwind(|| member(server, user, me).is_some()).unwrap_or(false)); });
    rx.recv_timeout(Duration::from_millis(50)).unwrap_or(false)
}

/// Reads all of it. On a thread of Vinny's own.
pub fn read(about: About, me: Option<u64>) -> Option<View> {
    let channel = if let About::Channel(id) = about { Some(raw_data::read(&Of::Channel(id), me)?) } else { None };
    let id = match about { About::Member { server, .. } | About::Server(server) => server, About::Channel(_) => number(channel.as_ref()?.get("guild_id"))? };
    let (name, owner, roles) = server(&raw_data::read(&Of::Guild(id), me)?)?;
    let mut v = View { server: id, header: name, owner: false, roles, entries: vec![], people: HashMap::new(), missing: vec![], view_as: CAN_VIEW_AS.load(Ordering::Relaxed) && view_as_wanted() };
    match (about, channel) {
        (About::Member { server, user }, _) => {
            let m = member(server, user, me)?;
            v.owner = owner == user;
            v.roles = roles_of(&v.roles, server, &m.roles);
            v.entries = of_roles(&v.roles, v.owner);
            v.header = match m.nick { Some(nick) => nick, None => text(raw_data::read(&Of::User(user), me)?.get("username"))? };
        }
        (_, Some(channel)) => {
            v.header = text(channel.get("name")).unwrap_or_default();
            let all: Vec<Overwrite> = list(channel.get("permission_overwrites")).iter().map(overwrite).collect::<Option<_>>()?;
            v.entries = of_channel(&all, &v.roles);
            for e in &v.entries {
                let Who::Member(user) = e.who else { continue };
                if let Some(p) = raw_data::read(&Of::User(user), me).and_then(|j| person(&j, user)) { v.people.insert(user, p); }
                if member(id, user, me).is_none() { v.missing.push(user); }
            }
        }
        _ => v.entries = of_roles(&v.roles, false),
    }
    Some(v)
}

/// Vencord's setting that isn't on its page, for those who wrote it into the saved settings themselves.
fn view_as_wanted() -> bool {
    let saved = || crate::native::load_store(&crate::data_dir()?.join("storage.json")).ok().map(|s| s.1);
    saved().is_some_and(|s| s["options"]["PermissionsViewer"]["unsafeViewAsRole"] == true)
}

/// Discord's own "View Server As Role", only on this Mac's screen, as in the server's settings. On
/// Discord's UI thread, outside a draw.
pub unsafe fn view_as(server: u64, role: u64) {
    if !CAN_VIEW_AS.load(Ordering::Relaxed) { return; }
    let did = crate::forget::with_client(crate::gateway::screen_account().unwrap_or(0), 0, |client| {
        f::<unsafe extern "C-unwind" fn(*const u64, u64, *const u64, usize, u32)>(VIEW_AS)(client, server, &role, 1, 1);
    });
    if did.is_none() { say("View As Role: Discord's client wasn't found; nothing done"); }
}

pub fn toast(words: &str) { crate::native::effects(vec![Effect::Toast(words.into())]); }

// ------------------------------------------------------------------ the menus

/// The line for a menu about `s`, where Vencord has it.
pub(crate) fn lines(s: &MenuSubject) -> Vec<(Place, Vec<Line>)> {
    if !on() || !raw_data::ready() { return vec![]; }
    let line = |about: About| vec![Line::Rich(Rich { id: ID, label: LABEL.into(), icon: None, act: Rc::new(move |window, app| crate::permissions_dialog::open(about, window, app)) })];
    match s.kind {
        MenuKind::Guild => s.guild_id.map(|id| (Place::GroupOf("privacy"), line(About::Server(id)))).into_iter().collect(),
        MenuKind::Channel => s.channel_id.map(|id| (Place::MuteGroup, line(About::Channel(id)))).into_iter().collect(),
        MenuKind::User => match (s.guild_id, s.user_id) {
            (Some(server), Some(user)) if is_member(server, user, s.me) => vec![(Place::GroupOrBeforeLast("roles"), line(About::Member { server, user }))],
            _ => vec![],
        },
        _ => vec![],
    }
}

// ------------------------------------------------------------------ the shield on profiles

const TAG: u64 = 0x5045_5253_0000_0000;
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// Whose profiles had a shield, by its number.
static SHIELDS: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// More aren't given a shield in one run.
const MOST_SHIELDS: usize = 1 << 16;
fn shield_number(whose: (u64, u64)) -> Option<u64> {
    let mut all = lock(&SHIELDS);
    let at = all.iter().rposition(|w| *w == whose).or_else(|| (all.len() < MOST_SHIELDS).then(|| { all.push(whose); all.len() - 1 }))?;
    Some(at as u64)
}

pub fn clicked(action: u64, window: u64, app: u64) {
    if !on() || !matches!(crate::overlay::pressed_with(), crate::overlay::Button::Left { .. }) { return; }
    let whose = lock(&SHIELDS).get((action & 0xffff_ffff) as usize).copied();
    if let Some((server, user)) = whose { crate::permissions_dialog::open_popout(server, user, window, app); }
}

thread_local! {
    /// The profile whose blocks Discord is making: the server and the user.
    static PROFILE: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

/// Runs `draw`, which makes a profile's blocks. `server`: if it is a profile in one. Only while the plugin is on.
pub fn profile<R>(server: Option<u64>, user: u64, draw: impl FnOnce() -> R) -> R {
    struct Before(Option<(u64, u64)>);
    impl Drop for Before { fn drop(&mut self) { PROFILE.set(self.0) } }
    let _before = Before(PROFILE.replace(server.map(|s| (s, user))));
    draw()
}

/// [`profile`] for what draws a profile's `view`.
///
/// # Safety
/// `view` is one Discord is drawing.
pub unsafe fn in_view<R>(view: u64, draw: impl FnOnce() -> R) -> R {
    if !on() { return draw(); }
    let [some, server, user] = [0, VIEW_SERVER, VIEW_USER].map(|at| *((view + at) as *const u64));
    profile((some as u32 & 1 == 1).then_some(server), user, draw)
}

static LIST_BEFORE: AtomicU64 = AtomicU64::new(0);
static LARGE_BEFORE: AtomicU64 = AtomicU64::new(0);
static TILE_BEFORE: AtomicU64 = AtomicU64::new(0);

/// In place of [`TILE`].
unsafe extern "C-unwind" fn tile(view: u64, data: u64, window: u64, cx: u64) -> Element {
    let theirs: unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Element = std::mem::transmute(TILE_BEFORE.load(Ordering::Relaxed) as usize);
    in_view(view, || theirs(view, data, window, cx))
}

/// In place of [`LARGE`].
unsafe extern "C-unwind" fn large(client: u64, data: u64, a: u64, b: u64, app: u64) -> u64 {
    let theirs: unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> u64 = std::mem::transmute(LARGE_BEFORE.load(Ordering::Relaxed) as usize);
    if !on() { return theirs(client, data, a, b, app); }
    let word = |at: u64| *((data + at) as *const u64);
    profile((word(0) == 1).then(|| word(LARGE_SERVER)), word(LARGE_USER), || theirs(client, data, a, b, app))
}

type ListFn = unsafe extern "C-unwind" fn(*const [u64; ARGS], u64) -> u64;
/// In place of [`LIST`]: the shield goes after the roles and the button for more of them, before the "+".
unsafe extern "C-unwind" fn list_of_roles(args: *const [u64; ARGS], theme: u64) -> u64 {
    let theirs: ListFn = std::mem::transmute(LIST_BEFORE.load(Ordering::Relaxed) as usize);
    let shield = PROFILE.get().filter(|_| on() && ui::enabled()).and_then(|whose| catch_unwind(AssertUnwindSafe(|| shield(whose))).ok().flatten());
    let Some(shield) = shield else { return theirs(args, theme) };
    let (roles, toggle, add) = without_buttons(*args);
    let child = f::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(CHILD);
    let toggle = toggle.map_or(0, |(hidden, shown, count)| f::<unsafe extern "C-unwind" fn(u64, u32, u32, u64) -> u64>(TOGGLE)(hidden, shown, count, theme));
    child(child(child(theirs(&roles, theme), toggle), shield), add)
}

/// [`LIST`]'s arguments without its two buttons, what [`TOGGLE`] is called with, and the "+".
fn without_buttons(mut args: [u64; ARGS]) -> ([u64; ARGS], Option<(u64, u32, u32)>, u64) {
    let shown = args[ALL_SHOWN] as u8;
    let toggle = (shown != NO_TOGGLE).then_some((args[HIDDEN], shown as u32 & 1, args[COUNT] as u32));
    args[ALL_SHOWN] = args[ALL_SHOWN] & !0xff | NO_TOGGLE as u64;
    let add = std::mem::take(&mut args[ADD]);
    (args, toggle, add)
}

/// Vencord's button: a 16 px icon, 4 px around it and a border; 24 px high.
const SHIELD: (f32, f32) = (26.0, 24.0);
static SHIELD_TABLE: Table = Table::new(draw_shield);

unsafe fn shield(whose: (u64, u64)) -> Option<u64> {
    let (zoom, _) = row::scales()?;
    let number = shield_number(whose)?;
    let node = name_extras::own(number, SHIELD.0 * zoom, SHIELD.1 * zoom, &SHIELD_TABLE);
    (node != 0).then(|| name_extras::with_tip(node, &format!("vinny-shield-{number}"), LABEL))
}

unsafe extern "C-unwind" fn draw_shield(what: *const Picture, _window: u64, _app: u64) -> Element {
    let what = *what;
    let zoom = what.height / SHIELD.1;
    let mut button = ui::div();
    ui::style(&mut button).size(what.width, what.height).flex_row().center().justify_center().radius(8.0 * zoom).border(1.0, themed("user-profile-border", outline()));
    if let Some(over) = ui::hover_style(&mut button) { over.background(themed("user-profile-background-hover", outline())); }
    // It doesn't block the mouse: Discord's box around it shows the tooltip while that is hovered.
    ui::on_press(&mut button, TAG | what.number());
    ui::add_icon(&mut button, "icons/PrivacyAndSafety.svg", 16.0 * zoom, themed("interactive-icon-default", ink()));
    ui::finish(button)
}

// ------------------------------------------------------------------ installing

/// Finds what is needed; the names of the parts that work.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<Vec<&'static str>, String> {
    if !raw_data::ready() { return Err("Discord's servers and channels can't be read".into()); }
    row::prepare(m, slide, &[LOCK, UNLOCK, MEMBER, RELIED[3]])?;
    READY.store(true, Ordering::Relaxed);
    let mut works = vec!["the menus"];
    match row::prepare(m, slide, &[VIEW_AS, RELIED[0], RELIED[1]]) {
        Ok(()) => { CAN_VIEW_AS.store(true, Ordering::Relaxed); works.push("View As Role"); }
        Err(e) => say(&format!("no View As Role: {e}")),
    }
    match crate::permissions_dialog::install(m, slide) {
        Ok(()) => works.push("the window over Discord's popovers"),
        Err(e) => say(&format!("the window is under Discord's popovers: {e}")),
    }
    match install_shield(m, slide) {
        Ok(places) if places.is_empty() => say("no button on profiles: none of them is as Vinny knows it"),
        Ok(places) => works.extend(places),
        Err(e) => say(&format!("no button on profiles: {e}")),
    }
    // The switch came before this.
    if on() { set(true); }
    Ok(works)
}

/// After `review_card::install`. The kinds of profiles that have the button.
fn install_shield(m: &vinny_hook::macho::MachO, slide: u64) -> Result<Vec<&'static str>, String> {
    let hook = |range: Range, ours: usize, before: &AtomicU64| -> Result<(), String> {
        row::prepare(m, slide, &[range])?;
        vinny_hook::points::hookable(m, m.text_base + range.0)?;
        // SAFETY: the code there is what the arguments were read from.
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, ours)? };
        before.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
        Ok(())
    };
    row::prepare(m, slide, &[TOGGLE, CHILD])?;
    name_extras::prepare(m, slide)?;
    hook(LIST, list_of_roles as *const () as usize, &LIST_BEFORE)?;
    // Each kind of profile on its own guards.
    let small = row::prepare(m, slide, &[RELIED[2]]);
    let popout = small.clone().and_then(|()| if crate::review_card::body_hooked() { Ok(()) } else { Err("the profile isn't hooked".into()) });
    let kinds = [
        ("the button on small profiles", popout),
        ("the button on large profiles", hook(LARGE, large as *const () as usize, &LARGE_BEFORE)),
        ("the button on profiles made of tiles", small.and_then(|()| hook(TILE, tile as *const () as usize, &TILE_BEFORE))),
    ];
    Ok(kinds.into_iter().filter_map(|(name, done)| done.map_err(|e| say(&format!("not {name}: {e}"))).ok().map(|()| name)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(t: &str) -> Json { serde_json::from_str(t).unwrap() }

    #[test]
    fn a_server_as_discord_writes_it() {
        let s = json(r##"{"id":"9","properties":{"name":"S","owner_id":"5"},"roles":[
            {"id":"9","name":"@everyone","permissions":"1024","position":0,"color":0,"icon":null,"unicode_emoji":null},
            {"id":"7","name":"Mods","permissions":2,"position":3,"color":255,"icon":"abc","unicode_emoji":null}]}"##);
        let (name, owner, roles) = server(&s).unwrap();
        assert_eq!((name.as_str(), owner), ("S", 5));
        assert_eq!(roles[0], Role { id: 7, name: "Mods".into(), permissions: 2, position: 3, colour: 255, icon: Some("abc".into()), emoji: None });
        assert_eq!((roles[1].id, roles[1].permissions, roles.len()), (9, 1024, 2));
        assert!(server(&json(r#"{"roles":[{"id":"7","name":"x"}]}"#)).is_none(), "a role without permissions isn't one with none");
        assert!(server(&json("{}")).is_none());
    }

    #[test]
    fn overwrites_of_both_kinds() {
        let o = |t: &str| overwrite(&json(t));
        assert_eq!(o(r#"{"id":"1","type":0,"allow":"8","deny":"0"}"#), Some(Overwrite { id: 1, member: false, allow: 8, deny: 0 }));
        assert_eq!(o(r#"{"id":"1","type":"member","allow":"0","deny":"4"}"#), Some(Overwrite { id: 1, member: true, allow: 0, deny: 4 }));
        assert_eq!(o(r#"{"id":"1","type":7}"#), None);
    }

    #[test]
    fn people_as_vencord_names_them() {
        let p = person(&json(r#"{"username":"a","discriminator":"0","avatar":"h"}"#), 3).unwrap();
        assert_eq!((p.name.as_str(), p.picture.as_str()), ("a", "https://cdn.discordapp.com/avatars/3/h.webp?size=80"));
        let p = person(&json(r#"{"username":"bot","discriminator":"0007","avatar":null}"#), 3).unwrap();
        assert_eq!((p.name.as_str(), p.picture.as_str()), ("bot#0007", "https://cdn.discordapp.com/embed/avatars/2.png"));
    }

    #[test]
    fn a_members_roles_and_nickname() {
        // A shared text has its two counts before it.
        let (ids, nick) = ([4u64, 5], b"0123456789abcdefnick");
        let mut m = [0u64; MEMBER_SIZE / 8];
        (m[ROLES / 8], m[ROLES / 8 + 1]) = (ids.as_ptr() as u64, 2);
        (m[NICK / 8], m[NICK / 8 + 1]) = (nick.as_ptr() as u64, 4);
        let read = of_member(m.as_ptr() as u64).unwrap();
        assert_eq!((read.roles, read.nick.as_deref()), (vec![4, 5], Some("nick")));
        (m[ROLES / 8 + 1], m[NICK / 8], m[NICK / 8 + 1]) = (0, 0, 0);
        let read = of_member(m.as_ptr() as u64).unwrap();
        assert!(read.roles.is_empty() && read.nick.is_none());
        m[ROLES / 8 + 1] = u64::MAX;
        assert!(of_member(m.as_ptr() as u64).is_none());
    }

    #[test]
    fn the_roles_are_made_without_their_buttons_and_nothing_is_lost() {
        let mut args: [u64; ARGS] = std::array::from_fn(|i| 100 + i as u64);
        args[ALL_SHOWN] = 0xab01;
        let (roles, toggle, add) = without_buttons(args);
        assert_eq!((toggle, add), (Some((105, 1, 109)), 108));
        assert_eq!((roles[ALL_SHOWN], roles[ADD]), (0xab02, 0));
        for i in (0..ARGS).filter(|i| ![ALL_SHOWN, ADD].contains(i)) { assert_eq!(roles[i], args[i]); }
        args[ALL_SHOWN] = 2;
        assert_eq!(without_buttons(args).1, None);
    }

    #[test]
    fn a_shield_knows_whose_it_is() {
        let a = shield_number((1, 2)).unwrap();
        let b = shield_number((1, 3)).unwrap();
        assert!(a != b && shield_number((1, 2)) == Some(a));
        assert!(owns(TAG | b) && !owns(b));
    }

    #[test]
    fn a_profile_is_only_known_while_it_is_drawn() {
        profile(Some(1), 2, || {
            assert_eq!(PROFILE.get(), Some((1, 2)));
            profile(None, 3, || assert_eq!(PROFILE.get(), None));
            assert_eq!(PROFILE.get(), Some((1, 2)));
        });
        assert_eq!(PROFILE.get(), None);
    }

    /// `cargo test -p vinny-loader -- --ignored member_permissions::`: against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [LIST, LARGE, TILE, TOGGLE, CHILD, VIEW_AS, MEMBER].into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [LIST, LARGE, TILE] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        let at = |o: u64| u32::from_le_bytes(file[o as usize..o as usize + 4].try_into().unwrap());
        let has = |r: Range, word: u32| (r.0..r.1).step_by(4).any(|o| at(o) == word);
        let calls = |r: Range, to: u64| (r.0..r.1).step_by(4).filter(|&o| at(o) >> 26 == 0b100101 && (o as i64 + (((at(o) << 6) as i32 >> 6) as i64) * 4) as u64 == to).count();
        // ldr x, [x0, #n] and its kin: each argument where it is read.
        assert_eq!(at(0x73cc3b0), 0xa942_5408, "ldp x8, x21, [x0, #0x20]: how many are hidden is word 5");
        assert_eq!(at(0x73cc3dc), 0x3940_c017, "ldrb w23, [x0, #0x30]");
        assert_eq!(at(0x73cc3d4), 0xa943_cc08, "ldp x8, x19, [x0, #0x38]: the + is word 8");
        assert_eq!(at(0x73cc3c8), 0xb940_4808, "ldr w8, [x0, #0x48]");
        assert_eq!(at(0x73cc49c), 0x7100_0aff, "cmp w23, #2");
        assert_eq!((calls(LIST, CHILD.0), calls(LIST, TOGGLE.0)), (2, 1));
        assert_eq!((calls(LARGE, LIST.0), calls(RELIED[2], LIST.0)), (1, 1), "both kinds of profiles make their roles there");
        // The two kinds of small profiles make them there.
        assert!(calls((0xcc59e8, 0xccca0c, 0), RELIED[2].0) > 0 && calls(TILE, RELIED[2].0) == 1);
        assert_eq!(at(0xcfea1c), 0xf940_06f4, "ldr x20, [x23, #8]: a view's server, for the title of its tiles");
        assert_eq!(at(0xd2375c), 0xf953_1aa1, "ldr x1, [x21, #0x2630]: its user");
        // The large card: the server after its flag.
        assert_eq!((at(0x73babe0), at(0x73babec)), (0xf940_0028, 0xf940_043b), "ldr x8, [x1]; ldr x27, [x1, #8]");
        assert_eq!(at(0x73bc328), 0xf942_3ed6, "ldr x22, [x22, #0x478]: its user");
        // The names Discord writes a channel's server and permissions under.
        let name = |o: u64, text: &str| {
            let (page, add) = (at(o - 4), at(o));
            assert_eq!((page >> 24 & 0x9f, add >> 22), (0x90, 0b10_0100_0100), "adrp; add at +{o:#x}");
            let pages = (((page >> 5 & 0x7_ffff) << 2 | page >> 29 & 3) << 11) as i32 >> 11;
            let to = ((o - 4) & !0xfff) as i64 + pages as i64 * 0x1000 + (add >> 10 & 0xfff) as i64;
            assert!(file[to as usize..].starts_with(text.as_bytes()), "{text}");
        };
        for (o, text) in [(0xca62b24, "guild_id"), (0xca62b48, "name"), (0xca62bd8, "permission_overwrites"), (0xca8637c, "id"), (0xca863a8, "type"), (0xca863dc, "allow"), (0xca86400, "deny")] { name(o, text); }
        // A member's roles.
        assert!(has(RELIED[3], 0xf940_1c00) && has(RELIED[3], 0xf940_2101), "ldr x0, [x0, #0x38]; ldr x1, [x8, #0x40]");
        assert_eq!(calls(RELIED[1], 0xbaf2aa8), 1);
    }
}
