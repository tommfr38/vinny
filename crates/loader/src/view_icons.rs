//! ViewIcons: which pictures the account on screen's cache has of a person, a server or a group,
//! and the items that open them (`image_viewer.rs`). `vault/Research/Menu Plugins - Icons.md`;
//! the addresses and names are the plugin's (`crates/vinny/src/plugins/view_icons.rs`).
//!
//! D15: ids, hashes and addresses are never logged.

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use vinny::core::{MenuKind, MenuSubject};
use vinny::plugins::view_icons::{default_avatar, Picture};
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{servers, shared_text, Location, Lock, Locked, Unlock, CHANNEL, CHANNELS, LOCK, UNLOCK};
use crate::menus::{icons, Act, Line, Place, Rich};
use crate::who_reacted::{PICTURE, USER};

type Range = (u64, u64, u64);

/// `(cache, server, user) -> (text, length)`: their avatar in that server, 0 without one.
const SERVER_AVATAR: Range = (0xe136d04, 0xe136d34, 0x7c24aacddec57a30);
/// Not called; the layouts below come from them. [`PICTURE`]: a user, your own record, an avatar.
const RELIED: [Range; 6] = [
    PICTURE,
    (0xe875138, 0xe8751c8, 0xf75322285c1717a6), // a user's discriminator
    (0xa85d62c, 0xa85d848, 0xfc10ffced6ca5435), // a server's banner, else its icon
    (0x94c79f4, 0x94c7be4, 0xf3c35e5195a12fc5), // a group's icon
    (0x51a0a34, 0x51a0be4, 0x3812c9a69af44713), // the picture of a group without one
    (0xd32e5f0, 0xd32e714, 0x26210f13011ed023), // the number of a default avatar
];

/// In the client, its cache; in the cache, the users, and the record of who is signed in (2: none).
const CLIENT_CACHE: u64 = 0x7d8;
const USERS: u64 = 0x3a90;
const ME: u64 = 0x3870;
/// In a user: the id, the avatar (a shared text), the box with the decoration, the discriminator
/// (its length, 0xff for none, then the text).
const USER_ID: u64 = 0x28;
const USER_AVATAR: u64 = 0x40;
const USER_DECORATION: u64 = 0x60;
const USER_DISCRIMINATOR: u64 = 0x86;
/// In that box: the decoration's picture, a `String`.
const DECORATION_ASSET: u64 = 0x20;
/// A server's icon and banner, `String`s, back from its entry's end.
const SERVER_ICON: u64 = 0x300;
const SERVER_BANNER: u64 = 0x2e8;
/// In a channel: a box, and in that its icon (a shared text).
const CHANNEL_BOX: u64 = 0x90;
const BOX_ICON: u64 = 0x40;
/// Discord's eight pictures for groups: 0x68 bytes each, the PNG (pointer, length) in it.
const GROUP_ICONS: u64 = 0x1a0a7630;
const GROUP_ICON: u64 = 0x68;
const GROUP_ICON_PNG: u64 = 0x58;
const LONGEST: u64 = 1 << 8;
const LARGEST_PNG: u64 = 1 << 16;

struct Discord {
    lock: Lock,
    unlock: Unlock,
    user: unsafe extern "C-unwind" fn(u64, *const u64) -> u64,
    channel: unsafe extern "C-unwind" fn(u64, *const u64) -> u64,
    server_avatar: unsafe extern "C-unwind" fn(u64, u64, u64) -> Str,
    group_icons: u64,
}
#[repr(C)] struct Str { ptr: u64, len: u64 }
static DISCORD: OnceLock<Discord> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);
static HERE: Location = Location::of(b"vinny/view_icons.rs\0");

/// What is on screen follows at once: pictures get or lose their click when they are drawn.
pub fn set(on: bool) { if ON.swap(on, Ordering::Relaxed) != on { crate::window_refresh::soon(crate::message_row::any_app().unwrap_or(0)); } }
pub(crate) fn on() -> bool { ON.load(Ordering::Relaxed) && crate::image_viewer::ready() }

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [LOCK, UNLOCK, USER, CHANNEL, SERVER_AVATAR].into_iter().chain(RELIED) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    let _ = DISCORD.set(unsafe { Discord {
        lock: std::mem::transmute::<usize, Lock>(at(LOCK)),
        unlock: std::mem::transmute::<usize, Unlock>(at(UNLOCK)),
        user: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(at(USER)),
        channel: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(at(CHANNEL)),
        server_avatar: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64) -> Str>(at(SERVER_AVATAR)),
        group_icons: m.text_base + slide + GROUP_ICONS,
    } });
    Ok(())
}

fn word(at: u64) -> Option<u64> { safe_read(at, 8).map(|b| u64::from_le_bytes(b[..8].try_into().unwrap())) }

/// A shared text (pointer, length) at `at`; `None` if there is none.
fn shared(at: u64) -> Option<String> { shared_text(word(at)?, word(at + 8)?, LONGEST) }

/// An `Option<String>` at `at`.
pub(crate) fn string(at: u64) -> Option<String> {
    let (cap, ptr, len) = (word(at)?, word(at + 8)?, word(at + 16)?);
    if cap == u64::MAX || len == 0 || len > cap.min(LONGEST) { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

/// Runs `f` with the cache of the account on screen, locked.
fn with_cache<R>(f: impl FnOnce(&Discord, u64) -> Option<R>) -> Option<R> {
    let d = DISCORD.get()?;
    crate::forget::with_client(crate::gateway::screen_account().unwrap_or(0), 0, |client| unsafe {
        let cache = word(word(client as u64).filter(|p| *p != 0)? + CLIENT_CACHE).filter(|p| *p != 0)?;
        let locked = Locked::new(d.lock, d.unlock, cache, &HERE);
        f(d, locked.cache())
    })?
}

/// What a person's record says: their avatar and decoration.
fn of_user(record: u64, id: u64) -> (Picture, Option<Picture>) {
    let avatar = match shared(record + USER_AVATAR) {
        Some(hash) => Picture::Avatar { user: id, hash },
        None => {
            let d = safe_read(record + USER_DISCRIMINATOR, 5).unwrap_or(vec![0xff; 5]);
            Picture::DefaultAvatar(default_avatar(id, d.get(1..1 + d[0] as usize).and_then(|d| std::str::from_utf8(d).ok()).unwrap_or("")))
        }
    };
    (avatar, word(record + USER_DECORATION).filter(|b| *b != 0).and_then(|b| string(b + DECORATION_ASSET)).map(Picture::Decoration))
}

/// A person's avatar, their avatar in `server`, and their decoration.
pub(crate) struct Person { pub avatar: Picture, pub in_server: Option<Picture>, pub decoration: Option<Picture> }

pub(crate) fn person(id: u64, server: Option<u64>) -> Option<Person> {
    with_cache(|d, cache| {
        let record = match unsafe { (d.user)(cache + USERS, &id) } {
            0 if word(cache + ME)? != 2 && word(cache + ME + USER_ID)? == id => cache + ME,
            0 => return None,
            record => record,
        };
        let (avatar, decoration) = of_user(record, id);
        let in_server = server.and_then(|server| {
            let s = unsafe { (d.server_avatar)(cache, server, id) };
            if s.ptr == 0 || s.len == 0 || s.len > LONGEST { return None; }
            Some(Picture::ServerAvatar { server, user: id, hash: String::from_utf8(safe_read(s.ptr, s.len as usize)?).ok()? })
        });
        Some(Person { avatar, in_server, decoration })
    })
}

/// A server's icon and banner.
fn server(id: u64) -> Option<(Option<Picture>, Option<Picture>)> {
    with_cache(|_, cache| {
        let end = servers(cache).ok()?.iter().find(|s| s.id == id)?.end;
        Some((string(end - SERVER_ICON).map(|hash| Picture::ServerIcon { server: id, hash }), string(end - SERVER_BANNER).map(|hash| Picture::ServerBanner { server: id, hash })))
    })
}

/// A group's icon: its own, or the number of Discord's for it.
fn group(id: u64) -> Option<Result<Picture, u64>> {
    with_cache(|d, cache| {
        let record = Some(unsafe { (d.channel)(cache + CHANNELS, &id) }).filter(|r| *r != 0)?;
        let icon = word(record + CHANNEL_BOX).filter(|b| *b != 0).and_then(|b| shared(b + BOX_ICON));
        Some(icon.map(|hash| Picture::GroupIcon { channel: id, hash }).ok_or(id >> 22 & 7))
    })
}

/// Opens a picture in Discord's viewer, with the settings as they are now.
pub(crate) unsafe fn open(picture: &Picture, window: u64, app: u64) {
    let set = |key| crate::native::text_setting("ViewIcons", key);
    let (url, original) = picture.urls(&set("format"), &set("imgSize"));
    let (width, height) = picture.size();
    if !unsafe { crate::image_viewer::open(window, app, &url, &original, width, height) } { crate::log("view icons: Discord's media viewer didn't open"); }
}

/// Opens Discord's picture number `n` of a group without an icon. It is only in the app, not on
/// the web, so its address holds the picture itself.
pub(crate) unsafe fn open_group_default(n: u64, window: u64, app: u64) {
    let Some(d) = DISCORD.get() else { return };
    let at = d.group_icons + n * GROUP_ICON + GROUP_ICON_PNG;
    let png = word(at).zip(word(at + 8)).filter(|(_, len)| (1..=LARGEST_PNG).contains(len)).and_then(|(ptr, len)| safe_read(ptr, len as usize));
    let Some(png) = png.filter(|p| p.starts_with(b"\x89PNG")) else { return crate::log("view icons: Discord's picture for groups isn't where Vinny expects it") };
    let url = format!("data:image/png;base64,{}", vinny::util::base64(&png));
    if !unsafe { crate::image_viewer::open(window, app, &url, &url, 512, Some(512)) } { crate::log("view icons: Discord's media viewer didn't open"); }
}

pub(crate) unsafe fn open_group(id: u64, window: u64, app: u64) {
    match std::panic::catch_unwind(|| group(id)).ok().flatten() {
        Some(Ok(picture)) => unsafe { open(&picture, window, app) },
        Some(Err(n)) => unsafe { open_group_default(n, window, app) },
        None => crate::log("view icons: Discord's cache doesn't have this group"),
    }
}

fn item(id: &'static str, label: &str, act: Act) -> Line { Line::Rich(Rich { id, label: label.into(), icon: Some(icons::IMAGE), act }) }
fn picture(id: &'static str, label: &str, picture: Picture) -> Line { item(id, label, Rc::new(move |window, app| unsafe { open(&picture, window, app) })) }

/// Vencord's names for a person's pictures, those they have, in its order.
pub(crate) fn of_person(p: Person) -> Vec<(&'static str, &'static str, Picture)> {
    [("view-avatar", "View Avatar", Some(p.avatar)), ("view-server-avatar", "View Server Avatar", p.in_server), ("view-avatar-decoration", "View Avatar Decoration", p.decoration)]
        .into_iter().filter_map(|(id, label, p)| Some((id, label, p?))).collect()
}

/// This plugin's group in a menu. Called right after the menu's builder, on Discord's UI thread:
/// the user, server and group builders each take the cache's lock and give it back themselves, so
/// this thread doesn't hold it then.
pub(crate) fn lines(s: &MenuSubject) -> Option<(Place, Vec<Line>)> {
    if !on() { return None; }
    let lines: Vec<Line> = match s.kind {
        MenuKind::User => of_person(person(s.user_id?, s.guild_id)?).into_iter().map(|(id, label, p)| picture(id, label, p)).collect(),
        MenuKind::Guild => {
            let (icon, banner) = server(s.guild_id?)?;
            [("view-icon", "View Icon", icon), ("view-banner", "View Banner", banner)].into_iter().filter_map(|(id, label, p)| Some(picture(id, label, p?))).collect()
        }
        MenuKind::GroupDm => { let id = s.channel_id?; vec![item("view-group-channel-icon", "View Icon", Rc::new(move |window, app| unsafe { open_group(id, window, app) }))] }
        _ => return None,
    };
    (!lines.is_empty()).then_some((Place::BeforeLast, lines))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_persons_items_in_vencords_order() {
        let p = |in_server, decoration| of_person(Person { avatar: Picture::DefaultAvatar(1), in_server, decoration }).into_iter().map(|(id, label, _)| (id, label)).collect::<Vec<_>>();
        assert_eq!(p(None, None), [("view-avatar", "View Avatar")]);
        assert_eq!(p(Some(Picture::DefaultAvatar(2)), Some(Picture::Decoration("a".into()))),
            [("view-avatar", "View Avatar"), ("view-server-avatar", "View Server Avatar"), ("view-avatar-decoration", "View Avatar Decoration")]);
    }

    #[test]
    fn a_users_record() {
        let hash = b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0a_abc";
        let asset = "a_deco".to_string();
        let mut boxed = [0u64; 8];
        (boxed[4], boxed[5], boxed[6]) = (asset.len() as u64, asset.as_ptr() as u64, asset.len() as u64);
        let mut record = [0u64; 0x14];
        (record[0x40 / 8], record[0x48 / 8], record[0x60 / 8]) = (hash.as_ptr() as u64, 5, boxed.as_ptr() as u64);
        let (avatar, decoration) = of_user(record.as_ptr() as u64, 7);
        assert!(matches!(avatar, Picture::Avatar { user: 7, hash } if hash == "a_abc"));
        assert!(matches!(decoration, Some(Picture::Decoration(a)) if a == "a_deco"));
        (record[0x40 / 8], record[0x60 / 8]) = (0, 0);
        unsafe { (record.as_mut_ptr() as *mut u8).add(USER_DISCRIMINATOR as usize).write(0xff) };
        let (avatar, decoration) = of_user(record.as_ptr() as u64, 7 << 22);
        assert!(matches!(avatar, Picture::DefaultAvatar(1)) && decoration.is_none());
    }

    #[test]
    fn nothing_while_off() { assert!(!on() && lines(&MenuSubject { kind: MenuKind::GroupDm, channel_id: Some(1), ..Default::default() }).is_none()); }

    /// `cargo test -p vinny-loader -- --ignored`: the guards, and Discord's pictures for groups.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in [LOCK, UNLOCK, USER, CHANNEL, SERVER_AVATAR].into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        // A pointer in the file has its place in the low 36 bits.
        let word = |at: u64| u64::from_le_bytes(data[at as usize..at as usize + 8].try_into().unwrap());
        for n in 0..8 {
            let at = GROUP_ICONS + n * GROUP_ICON + GROUP_ICON_PNG;
            let (png, len) = ((word(at) & 0xf_ffff_ffff) as usize, word(at + 8));
            assert!(len <= LARGEST_PNG && data[png..].starts_with(b"\x89PNG") && data[..png + len as usize].ends_with(b"IEND\xaeB`\x82"), "picture {n}");
        }
    }
}
