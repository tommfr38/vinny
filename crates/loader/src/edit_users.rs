//! EditUsers: how a user looks on this computer only: name, name colour, avatar, banner, message
//! tag. The rules are `crates/vinny/src/plugins/edit_users.rs`, the dialog is `edit_users_dialog.rs`.
//!
//! Research: `vault/Research/EditUsers.md`.
//!
//! Stable 2.0.102170 [V]. Discord asks a few small functions for these things, and Vinny answers
//! for the users that are changed:
//!
//! - **Names.** Three functions give a user's display name ([`HOOKS`] 0 to 2). A server's nickname is
//!   read from the member; [`MEMBER`] looks one up for all of Discord, so only the places that were
//!   read and only show the nickname ([`NICKNAMES`]) get a copy with another one. What Discord's
//!   cache holds is never changed.
//!   Two more functions say "no nickname", and Discord goes on with the display name.
//! - **Pronouns.** The full profile shows a copy of the profile, made by [`PROFILE_COPY`]. The popout
//!   and the profile beside a DM keep their copy for as long as they are there, so theirs stays
//!   Discord's; [`PRONOUNS_OF`] says what their card ([`CARD`]) shows.
//! - **Pictures.** One function makes the address of an account's avatar, one that of a server's,
//!   and one that of a banner. A banner's hash comes from the profile's view and the popout, which
//!   `profile_themes.rs` hooks: a word of Vinny's in its place leads to the address.
//!   Each window keeps the avatar addresses it made, by the user and Discord's own hash, so a new
//!   picture of Vinny's wouldn't be asked for: [`KEPT`] gets another key after each change.
//! - **What was made before.** A row of the DM list keeps its name, and a chat the words in its
//!   message box. After each change, and when the plugin goes off, Discord is told that these users
//!   changed (`forget.rs`), as after an event of its own, and its chats are notified (`composer.rs`).
//! - **Colour** goes with IrcColors (`irc_colors.rs`), the **tag** with the chat's name line (`name_line.rs`).
//!
//! A picture from a file is kept in Vinny's folder and served to Discord on this computer only
//! (`preview_message.rs`). Nothing is sent to Discord. No name, id or address is logged (D15).
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::{Cell, UnsafeCell};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use vinny::plugins::edit_users::{self as plugin, flags, Nick, Override, Picture, Pictures, Tag, Users};

use crate::irc_colors::Colour;
use crate::message_row::{self as row, f, Node, Range};
use crate::name_facts;

/// `(user, streamer mode's flag) -> Arc<str>`: a user's display name.
const NAME: Range = (0xe874a9c, 0xe874c34, 0xb6dfd1292306089d);
/// `(user) -> &str`: the same.
const NAME_SEEN: Range = (0xe874c34, 0xe874c9c, 0x3525a83808b94411);
/// `(user) -> Arc<str>`: the same.
const NAME_SHARED: Range = (0xe8750f4, 0xe875138, 0x8095c07877d518ff);
/// `(member or 0, &a nickname or 0, user or 0, user's id, streamer flag) -> Arc<str>`: the first there is.
const NAME_OF: Range = (0xe232af0, 0xe232c7c, 0x0a373176daf440aa);
/// `(a server's members, &user) -> &member or 0`.
const MEMBER: Range = (0xdf6386c, 0xdf63988, 0x4295c4ba0341a7b4);
/// `(cache, user) -> &the nickname you gave a friend, or 0`.
const FRIEND: Range = name_facts::FRIEND;
/// `(cdn, user, hash or 0, its length, discriminator, its length, &size) -> String`: an avatar; without a hash the default one.
const AVATAR: Range = (0xd32daa4, 0xd32dbf8, 0xf82b0b4207a373aa);
/// `(cdn, user, discriminator, its length) -> String`: the default avatar.
const DEFAULT_AVATAR: Range = (0xd32e5f0, 0xd32e714, 0x26210f13011ed023);
/// `(cdn, server, user, hash, its length, &size) -> String`: the avatar somebody has in a server.
const SERVER_AVATAR: Range = (0xd330cd8, 0xd330db4, 0xe2c5d394922834b8);
/// `(cdn, user, hash, its length, &size) -> String`: an account's banner.
const BANNER: Range = (0xd32dbf8, 0xd32dd30, 0x8958979f59cd64be);
/// `(cache, whether there is a server, server, whether there is a channel, channel, user) -> &nickname or 0`.
const NICK: Range = (0xe15fb54, 0xe15ff34, 0x741a533ae0d33b67);
/// `(cache, whether there is a server, server, user) -> Arc<str>`, 0 without a nickname.
const NICK_SHARED: Range = (0xe16052c, 0xe160780, 0xb433eb2fba7093b1);
/// `(&profile) -> profile`: a copy, which is what the popout and the full profile show.
const PROFILE_COPY: Range = (0x73f4470, 0x73f4e74, 0x9b18c990612c9442);
/// `(window, its version, app, &(what makes the address, key)) -> SharedString`: an avatar's address
/// from the up to 1024 that a window keeps.
const KEPT: Range = (0x9481b80, 0x9481d24, 0x3e7783fedf1c862a);
/// Relied on: makes that key; and what looks it up and compares it.
const KEPT_KEY: [Range; 3] = [(0x94b83cc, 0x94b8744, 0x4c4fcc67c05087a9), (0x94926c8, 0x949298c, 0x9d93d13708ef700b), (0x94d9f50, 0x94da078, 0xc7f6386b1fe77f9b)];
/// `(edited, its length, the account's own, length, the server's, length, server?) -> &str`: the
/// pronouns a card shows. [`CARD`] is all that asks.
const PRONOUNS_OF: Range = (0xe22d518, 0xe22d588, 0x4d450c7f6ca3b40e);
const HOOKS: [Range; 15] = [NAME, NAME_SEEN, NAME_SHARED, NAME_OF, MEMBER, FRIEND, AVATAR, DEFAULT_AVATAR, SERVER_AVATAR, BANNER, NICK, NICK_SHARED, PROFILE_COPY, KEPT, PRONOUNS_OF];
/// `(profile's view, _, cx)`: what the card of a popout and of the profile beside a DM shows.
const CARD: Range = (0xcf953c, 0xcfe9b8, 0xc20f73b919a7bb70);
/// The user in that view.
const CARD_USER: u64 = 0x2630;
/// `(&profile or null) -> profile`: goes on to [`PROFILE_COPY`]. And that view's functions that
/// keep what it gives, with where they get it.
const PROFILE_OR_NONE: Range = (0x739901c, 0x7399030, 0xc38aea1e9433d715);
const KEEPERS: [Range; 5] = [
    (0xc4b770, 0xc4c028, 0x6edc03fa640c9743),
    (0xc4c2a8, 0xc4c62c, 0x4c5be76634741960),
    (0xccd960, 0xcce0bc, 0xc850fa112f7b25f8),
    (0xcd4d80, 0xcd6144, 0x19aef194732ffb22),
    (0xd11b28, 0xd127a0, 0xcf77b76b10117876),
];
const KEPT_BY: [u64; 5] = [0xc4bdd4, 0xc4c3f8, 0xccda00, 0xcd5360, 0xd11c0c];
/// `(&mut profile)` and `(&(account's own part))`: free them.
const PROFILE_GONE: Range = (0x7318ec0, 0x7319124, 0xf71c563bffec87fe);
const OWN_GONE: Range = (0xe69d5c8, 0xe69d660, 0x29d940c8188736d2);
const ALLOC: Range = crate::show_name::ALLOC;

/// The name of a message's author: what asks for a friend's nickname counts there only.
const CHAT_NAME: Range = (0xc645308, 0xc645564, 0x4b2bd4ef164b2a1a);
/// The functions of [`NICKNAMES`].
const READERS: [Range; 8] = [
    (0xa907bf4, 0xa908658, 0x46e8630acf41be55),
    (0xc41cb14, 0xc41e1a0, 0x540f3bb930c787e2),
    (0xc41f22c, 0xc41f92c, 0x277d7974634a1870),
    (0xc637364, 0xc638a2c, 0x97a6eda045302152),
    CHAT_NAME,
    (0xc71fcd0, 0xc72013c, 0x3b214e227456bcbe),
    (0xc73f524, 0xc73fd2c, 0xd601d978379a1a15),
    (0xc751eb0, 0xc751fc8, 0x4df7a8b378b6f0ec),
];
/// Where a call of [`MEMBER`] comes back to that reads the nickname, only to show it, and keeps
/// nothing of the member.
const NICKNAMES: [u64; 8] = [0xa908110, 0xc41dbec, 0xc41f570, 0xc6378b8, 0xc645478, 0xc71fd60, 0xc73f820, 0xc751f94];

/// `(verified, which, &part of the theme) -> box`: the tag behind a name in the chat.
const TAG: Range = (0x666e2d4, 0x666e368, 0xf136da7a103cdd0a);
/// `(box) -> box`: as the normal layout has it on its line.
const ON_LINE: Range = (0x3ae7004, 0x3ae704c, 0xba5930e5c80de827);
/// Relied on: which tag is which.
const TAG_LOOKS: Range = (0x96221c0, 0x9622848, 0x33e8e05ca7259ca2);
const TAG_NAMES: Range = (0xc674110, 0xc6741d4, 0x26acc7e19ceba053);
/// The theme's part [`TAG`] takes, in the theme a name is drawn with.
const TAG_THEME: u64 = 0x268;

/// In a user: the id.
const USER_ID: u64 = 0x28;
/// In a member, which is this large: the nickname.
const MEMBER_NICK: usize = name_facts::SERVER_NICK as usize;
const MEMBER_WORDS: usize = 0xf0 / 8;
/// In what [`KEPT`] is given: a hash of the settings the address is made with, and the user.
const KEY_HASH: u64 = 0x38;
const KEY_USER: u64 = 0x40;
/// In a list's row: the name, a `SharedString`.
pub(crate) const ROW_NAME: u64 = 0x240;

/// What stands where a banner's hash would.
static MARK: &str = "vinny-edit-user";
const NONE: u64 = u64::MAX;
/// In the profile's view: whose server's banner it is (0: the account's own), the hash (an
/// `Option<String>`), the accent colour (an `Option<u32>`) and the theme's colours.
const VIEW_SERVER: u64 = 0x20;
const VIEW_BANNER: u64 = 0x378;
const VIEW_ACCENT: u64 = 0x3c0;
const VIEW_COLOURS: u64 = 0x3c8;
/// In a profile: the pointer to the account's own part, and in that the banner's hash.
const OWN_PART: u64 = 0x480;
const OWN_BANNER: u64 = 0x98;
/// In a profile: the server's part (first word 2: none). Both parts are the same type, this large,
/// with the pronouns, an `Option<String>`.
const SERVER_PART: usize = 0x290 / 8;
const PART: usize = 0xf8 / 8;
const PRONOUNS: usize = 0x70 / 8;
const PROFILE: usize = 0x4a8 / 8;
/// In the popout: the account's hash `(address, length)`, 0 for none; the server's part (first word
/// 2: none) and its hash, an `Option<String>`.
const POPOUT_OWN: u64 = 0x920;
const POPOUT_PART: u64 = 0xb60;
const POPOUT_SERVERS: u64 = 0xbe8;

const FRESH: Duration = Duration::from_secs(30);

/// A `String` or a text that isn't there (first word [`NONE`]), returned through x8.
#[repr(C)]
#[derive(Clone, Copy)]
struct Words([u64; 3]);
/// An `Arc<str>`, or a `&str`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Text { at: u64, len: u64 }

// ------------------------------------------------------------------ who is changed

/// One user, ready to be drawn. The texts live as long as Discord.
struct Shown { is: Override, name: Option<Text>, avatar: Option<&'static str>, banner: Option<&'static str>, colour: Option<&'static str> }

/// Everybody who is changed, while the plugin runs. Discord's threads read it without a lock, so an
/// older one is never freed: there is one for each "Save".
static SHOWN: AtomicPtr<HashMap<u64, Shown>> = AtomicPtr::new(std::ptr::null_mut());

fn shown(user: u64) -> Option<&'static Shown> {
    // SAFETY: null or leaked by `show`.
    unsafe { SHOWN.load(Ordering::Acquire).as_ref() }?.get(&user)
}

#[derive(Default)]
struct State {
    on: bool,
    loaded: bool,
    users: Users,
    /// The addresses of files, until another takes the place.
    files: HashMap<(u64, Picture), &'static str>,
    /// And of the plain colours.
    colours: HashMap<u32, &'static str>,
    names: HashMap<String, Text>,
    known: HashMap<u64, Known>,
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
fn state<R>(with: impl FnOnce(&mut State) -> R) -> R {
    let mut state: MutexGuard<Option<State>> = STATE.lock().unwrap_or_else(|e| e.into_inner());
    with(state.get_or_insert_with(State::default))
}

/// What Discord has for a user that is changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Known { pub username: String, pub display: String, pub avatar: Option<String> }

fn folder() -> Option<PathBuf> { if cfg!(test) { None } else { Some(crate::data_dir()?.join("plugin-data")) } }
fn file() -> Option<PathBuf> { Some(folder()?.join("EditUsers.json")) }
fn pictures() -> Option<PathBuf> { Some(folder()?.join("EditUsers")) }
fn picture_file(user: u64, which: Picture) -> Option<PathBuf> { Some(pictures()?.join(format!("{user}-{}", which.key()))) }

/// Only you can read it: it says who is changed.
fn write_private(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(dir) = to.parent() { std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?; }
    let new = to.with_extension("new");
    let _ = std::fs::remove_file(&new);
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?, bytes)?;
    std::fs::rename(&new, to)
}

impl State {
    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) { return; }
        let Some(path) = file() else { return };
        self.users = match std::fs::read_to_string(&path) {
            Ok(text) => plugin::read(&text).unwrap_or_else(|| {
                // Not overwritten by the next "Save".
                let _ = std::fs::rename(&path, path.with_extension("unreadable"));
                crate::log("EditUsers: the saved changes can't be read; they are set aside");
                Users::new()
            }),
            Err(_) => Users::new(),
        };
    }

    fn picture(&mut self, user: u64, which: Picture) -> Option<&'static str> {
        if let Some(a) = self.files.get(&(user, which)) { return Some(a); }
        let path = picture_file(user, which).filter(|p| p.is_file())?;
        let address: &'static str = Box::leak(crate::preview_message::serve_file(path)?.into_boxed_str());
        self.files.insert((user, which), address);
        Some(address)
    }

    fn plain(&mut self, colour: u32) -> Option<&'static str> {
        if cfg!(test) { return None; }
        if let Some(a) = self.colours.get(&colour) { return Some(a); }
        let address: &'static str = Box::leak(crate::preview_message::serve_bytes(plugin::plain(colour))?.into_boxed_str());
        self.colours.insert(colour, address);
        Some(address)
    }

    fn name(&mut self, name: &str) -> Text { *self.names.entry(name.into()).or_insert_with(|| lasting(name)) }

    /// Everybody with a change, or with a picture.
    fn who(&self) -> Vec<u64> {
        let mut all: Vec<u64> = self.users.keys().copied().collect();
        let files = pictures().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
        all.extend(files.filter_map(|f| f.file_name().to_str()?.rsplit_once('-').filter(|n| matches!(n.1, "avatar" | "banner"))?.0.parse::<u64>().ok()));
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Puts what is saved where Discord's threads find it. Returns who is or was changed.
    fn show(&mut self) -> Vec<u64> {
        let mut all = HashMap::new();
        if self.on {
            for user in self.who() {
                let is = self.users.get(&user).cloned().unwrap_or_default();
                let address = |a: &str| (!a.is_empty()).then(|| -> &'static str { Box::leak(a.to_string().into_boxed_str()) });
                all.insert(user, Shown {
                    name: (!is.username.is_empty()).then(|| self.name(&is.username)),
                    avatar: self.picture(user, Picture::Avatar).or_else(|| address(&is.avatar_url)),
                    banner: self.picture(user, Picture::Banner).or_else(|| address(&is.banner_url)),
                    colour: is.banner_colour.and_then(|c| self.plain(c)),
                    is,
                });
            }
        }
        let flag = |to: &AtomicBool, is: bool| to.store(is, Ordering::Relaxed);
        flag(&COLOURED, all.values().any(|s| s.is.name_colour.is_some()));
        flag(&TAGGED, all.values().any(|s| s.is.tag != Tag::Default));
        let mut who: Vec<u64> = all.keys().copied().collect();
        // SAFETY: null or leaked here.
        who.extend(unsafe { SHOWN.load(Ordering::Acquire).as_ref() }.into_iter().flat_map(|was| was.keys()));
        who.sort_unstable();
        who.dedup();
        SHOWN.store(if all.is_empty() { std::ptr::null_mut() } else { Box::into_raw(Box::new(all)) }, Ordering::Release);
        REVISION.fetch_add(1, Ordering::Release);
        who
    }
}
/// Goes up when an avatar's address may have changed.
static REVISION: AtomicU64 = AtomicU64::new(0);
static COLOURED: AtomicBool = AtomicBool::new(false);
static TAGGED: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);
/// Everything is hooked.
static READY: AtomicBool = AtomicBool::new(false);

/// A text as Discord shares them: two counts, then the bytes. The first count is Vinny's and stays,
/// so Discord never frees it.
fn lasting(text: &str) -> Text {
    let mut words = vec![0u64; 2 + text.len().div_ceil(8)];
    (words[0], words[1]) = (1, 1);
    // SAFETY: the room is there.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), (words.as_mut_ptr() as *mut u8).add(16), text.len()); }
    Text { at: Box::leak(words.into_boxed_slice()).as_ptr() as u64, len: text.len() as u64 }
}

/// The plugin starts or stops. What is on screen follows at once.
pub fn set(on: bool) {
    // At a start the plugin is switched on before the hooks are in: then `install` does the rest.
    if ON.swap(on, Ordering::SeqCst) != on && READY.load(Ordering::SeqCst) { switched(on); }
}
fn switched(on: bool) {
    let who = state(|s| { s.on = on; s.load(); s.show() });
    if !on { name_facts::forget(); }
    changed(who);
}
pub(crate) fn on() -> bool { ON.load(Ordering::Relaxed) && READY.load(Ordering::Relaxed) }

/// `who`: everybody who is or was changed.
fn changed(who: Vec<u64>) {
    crate::mention_avatars::edited();
    let Some(app) = row::any_app() else { return };
    crate::window_refresh::rows_soon(app);
    if who.is_empty() || cfg!(test) { return; }
    // Discord's cache isn't to be asked in a draw.
    let _ = std::thread::Builder::new().name("vinny-edit-users".into()).spawn(move || {
        make_anew(&who);
        if !on() { return; }
        // Discord's own names and avatars, for the rules that need them.
        let mut news = false;
        for &user in &who { if let Some(k) = look_up(user) { news |= learned(user, k); } }
        if news { crate::window_refresh::rows_soon(app); make_anew(&who); }
    });
}

/// What Discord made from these users and keeps is made again. On a thread of Vinny's.
fn make_anew(who: &[u64]) {
    crate::forget::users_changed(who);
    crate::composer::panes_changed();
}

/// What Discord's cache has about a user. Not in a draw.
pub(crate) fn look_up(user: u64) -> Option<Known> {
    let json = crate::raw_data::read(&crate::raw_data::Of::User(user), crate::gateway::screen_account())?.pretty();
    let v: serde_json::Value = serde_json::from_str(&json).ok()?;
    let text = |key: &str| v[key].as_str().filter(|t| !t.is_empty()).map(str::to_owned);
    let username = text("username")?;
    Some(Known { display: text("global_name").unwrap_or_else(|| username.clone()), avatar: text("avatar"), username })
}

fn learned(user: u64, new: Known) -> bool {
    let news = state(|s| s.known.insert(user, new.clone()) != Some(new));
    if news { REVISION.fetch_add(1, Ordering::Release); }
    news
}

// ------------------------------------------------------------------ the dialog's side

/// What becomes of a picture from a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum File { #[default] Same, Gone, New(Vec<u8>) }

/// What is saved for a user, and the addresses of their pictures from files.
pub(crate) fn saved(user: u64) -> (Override, [Option<&'static str>; 2]) {
    state(|s| { s.load(); (s.users.get(&user).cloned().unwrap_or_default(), [s.picture(user, Picture::Avatar), s.picture(user, Picture::Banner)]) })
}

/// "Save". An override without anything in it goes.
pub(crate) fn save(user: u64, is: Override, files: [File; 2]) -> bool {
    let who = state(|s| {
        s.load();
        for (which, file) in [Picture::Avatar, Picture::Banner].into_iter().zip(files) { if !put(s, user, which, file) { return None; } }
        let mut users = s.users.clone();
        if is.is_empty() { users.remove(&user); } else { users.insert(user, is); }
        if let Some(path) = file() && write_private(&path, plugin::write(&users).as_bytes()).is_err() { return None; }
        s.users = users;
        Some(s.show())
    });
    let done = who.is_some();
    if let Some(who) = who { changed(who); } else { crate::log("EditUsers: a change couldn't be saved"); }
    done
}

fn put(s: &mut State, user: u64, which: Picture, new: File) -> bool {
    let Some(path) = picture_file(user, which) else { return true };
    let done = match new {
        File::Same => return true,
        File::Gone => !path.exists() || std::fs::remove_file(&path).is_ok(),
        File::New(bytes) => write_private(&path, &bytes).is_ok(),
    };
    // A new picture has a new address, or Discord would show the one it kept.
    if done { s.files.remove(&(user, which)); }
    done
}

/// "Export Images": the backup's text.
pub(crate) fn backup() -> String {
    let all: Pictures = state(|s| s.who()).into_iter().flat_map(|user| [Picture::Avatar, Picture::Banner].map(|p| (user, p)))
        .filter_map(|(user, p)| Some((user, p, std::fs::read(picture_file(user, p)?).ok()?))).collect();
    plugin::write_backup(&all)
}

/// "Import Images": for how many users.
pub(crate) fn restore(pictures: Pictures) -> Option<usize> {
    let mut users: Vec<u64> = pictures.iter().map(|p| p.0).collect();
    users.dedup();
    let (done, who) = state(|s| {
        s.load();
        let done = pictures.into_iter().fold(true, |ok, (user, which, bytes)| put(s, user, which, File::New(bytes)) && ok);
        (done, s.show())
    });
    changed(who);
    done.then_some(users.len())
}

// ------------------------------------------------------------------ names

static ORIGINALS: [AtomicU64; HOOKS.len()] = [const { AtomicU64::new(0) }; HOOKS.len()];
static BASE: AtomicU64 = AtomicU64::new(0);
unsafe fn theirs<F: Copy>(n: usize) -> F {
    const { assert!(size_of::<F>() == 8) };
    std::mem::transmute_copy(&ORIGINALS[n].load(Ordering::Relaxed))
}

/// The name in place of this user's display name.
unsafe fn renamed(user: u64) -> Option<Text> {
    if SHOWN.load(Ordering::Relaxed).is_null() || user == 0 { return None; }
    shown(*((user + USER_ID) as *const u64))?.name
}
/// With a count for whoever gets it.
unsafe fn counted(text: Text) -> Text { (*(text.at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed); text }

unsafe extern "C-unwind" fn name(user: u64, streamer: u64) -> Text {
    match renamed(user) { Some(new) => counted(new), None => theirs::<unsafe extern "C-unwind" fn(u64, u64) -> Text>(0)(user, streamer) }
}
unsafe extern "C-unwind" fn name_seen(user: u64) -> Text {
    match renamed(user) { Some(new) => Text { at: new.at + 16, len: new.len }, None => theirs::<unsafe extern "C-unwind" fn(u64) -> Text>(1)(user) }
}
unsafe extern "C-unwind" fn name_shared(user: u64) -> Text {
    match renamed(user) { Some(new) => counted(new), None => theirs::<unsafe extern "C-unwind" fn(u64) -> Text>(2)(user) }
}
unsafe extern "C-unwind" fn name_of(member: u64, nickname: u64, user: u64, id: u64, streamer: u64) -> Text {
    let original: unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> Text = theirs(3);
    // The second is a friend's nickname, or one in a group.
    let nicked = nickname != 0 || (member != 0 && *((member + MEMBER_NICK as u64) as *const u64) != 0);
    if nicked && !SHOWN.load(Ordering::Relaxed).is_null() && let Some(s) = shown(if user != 0 { *((user + USER_ID) as *const u64) } else { id }) {
        match (s.is.nick(), s.name) {
            (Nick::New, Some(new)) => return counted(new),
            // Without either it is the display name.
            (Nick::Gone, _) if user != 0 => return original(0, 0, user, id, streamer),
            _ => {}
        }
    }
    original(member, nickname, user, id, streamer)
}

/// In place of [`MEMBER`]; hands on where the call comes back to.
#[unsafe(naked)]
unsafe extern "C-unwind" fn member() { std::arch::naked_asm!("mov x2, x30", "b {}", sym member_for) }
/// In place of [`FRIEND`], the same.
#[unsafe(naked)]
unsafe extern "C-unwind" fn friend() { std::arch::naked_asm!("mov x2, x30", "b {}", sym friend_for) }

/// How many members with another nickname there are at once. Each reader is done with its own long
/// before a thread has looked up this many more.
const COPIES: usize = 16;
thread_local! {
    static MEMBERS: (Cell<usize>, UnsafeCell<[[u64; MEMBER_WORDS]; COPIES]>) = const { (Cell::new(0), UnsafeCell::new([[0; MEMBER_WORDS]; COPIES])) };
}

unsafe extern "C-unwind" fn member_for(members: u64, user: *const u64, from: u64) -> u64 {
    let id = *user;
    let found = theirs::<unsafe extern "C-unwind" fn(u64, *const u64) -> u64>(4)(members, user);
    if found == 0 || SHOWN.load(Ordering::Relaxed).is_null() || !NICKNAMES.contains(&from.wrapping_sub(BASE.load(Ordering::Relaxed))) { return found; }
    let Some(s) = shown(id) else { return found };
    let nicked = *((found as usize + MEMBER_NICK) as *const u64) != 0;
    let new = match (s.is.nick(), s.name) {
        _ if !nicked => return found,
        (Nick::New, Some(new)) => [new.at, new.len],
        (Nick::Gone, _) => [0, 0],
        _ => return found,
    };
    MEMBERS.try_with(|(next, copies)| {
        let i = next.get();
        next.set((i + 1) % COPIES);
        let copy = (*copies.get()).as_mut_ptr().add(i) as *mut u64;
        std::ptr::copy_nonoverlapping(found as *const u64, copy, MEMBER_WORDS);
        (copy.byte_add(MEMBER_NICK) as *mut [u64; 2]).write(new);
        copy as u64
    }).unwrap_or(found)
}

/// In a DM the author of a message has the nickname you gave them, before their own name.
unsafe extern "C-unwind" fn friend_for(cache: u64, user: u64, from: u64) -> u64 {
    if !SHOWN.load(Ordering::Relaxed).is_null() {
        let from = from.wrapping_sub(BASE.load(Ordering::Relaxed));
        if (CHAT_NAME.0..CHAT_NAME.1).contains(&from) && shown(user).is_some_and(|s| s.is.nick() != Nick::Keep) { return 0; }
    }
    theirs::<unsafe extern "C-unwind" fn(u64, u64) -> u64>(5)(cache, user)
}

/// Whether a nickname isn't to be found: whoever asked goes on with the display name.
fn no_nick(user: u64) -> bool { shown(user).is_some_and(|s| s.is.nick() != Nick::Keep) }
unsafe extern "C-unwind" fn nick(cache: u64, in_server: u64, server: u64, in_channel: u64, channel: u64, user: u64) -> u64 {
    if no_nick(user) { return 0; }
    theirs::<unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64) -> u64>(10)(cache, in_server, server, in_channel, channel, user)
}
unsafe extern "C-unwind" fn nick_shared(cache: u64, in_server: u64, server: u64, user: u64) -> Text {
    if no_nick(user) { return Text { at: 0, len: 0 }; }
    theirs::<unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Text>(11)(cache, in_server, server, user)
}

/// The name for a row of a member list that Discord made as `drawn`.
fn row_name(user: u64, drawn: &str) -> Option<String> {
    let s = shown(user)?;
    let new = || Some(s.is.username.clone()).filter(|n| !n.is_empty() && n != drawn);
    let known = || state(|st| st.known.get(&user).map(|k| k.display.clone()));
    match s.is.nick() {
        Nick::New => new(),
        Nick::Gone => known().filter(|n| n != drawn),
        // Only a nickname is kept.
        Nick::Keep => new().filter(|_| known().is_some_and(|k| k == drawn)),
    }
}

/// The picture in place of this user's, for what of Vinny's makes addresses itself.
pub(crate) fn avatar_of(user: u64, servers: bool) -> Option<String> {
    let s = shown(user)?;
    if servers && s.is.keeps_server_avatar(s.avatar.is_some()) { return None; }
    if s.is.has(flags::USE_DEFAULT_AVATAR) { return Some(format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6)); }
    s.avatar.map(str::to_owned)
}

/// Changes the name in the facts of a member list's row, which are the row's to use up.
///
/// # Safety
/// `facts` is what a function that makes a row was given, and hasn't used yet.
pub(crate) unsafe fn in_row(facts: u64, user: u64) {
    if SHOWN.load(Ordering::Relaxed).is_null() || shown(user).is_none() { return; }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let at = (facts + ROW_NAME) as *mut [u64; 3];
        let Some(new) = crate::menus::shared_string(at as u64).and_then(|drawn| row_name(user, &drawn)) else { return };
        let [kind, text, _] = at.replace(crate::translation_row::string(&new));
        // 25: a counted text. The others own nothing.
        if kind as u8 == 25 { name_facts::let_go(text, TEXT_GONE); }
    }));
}
const TEXT_GONE: Range = crate::show_name::TEXT_GONE;

/// The colour for a user's name, before IrcColors'. `has_role_colour`: Discord has one for it.
pub(crate) fn colour(user: u64, has_role_colour: bool) -> Option<Colour> {
    if !coloured() { return None; }
    let c = crate::colours::Hsla::from_rgba(shown(user)?.is.colour(has_role_colour)? << 8 | 0xff);
    Some(Colour { tag: 1, hsla: [c.h, c.s, c.l, c.a] })
}
pub(crate) fn coloured() -> bool { COLOURED.load(Ordering::Relaxed) }

// ------------------------------------------------------------------ the message tag

thread_local! {
    /// The message whose name was made last, and its theme. Its line is put together right after.
    static THEME: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}
pub(crate) fn name_made(message: u64, theme: u64) { THEME.set((message, theme)); }
pub(crate) fn tagged() -> bool { TAGGED.load(Ordering::Relaxed) && HAS_TAGS.load(Ordering::Relaxed) }

/// Discord's number for a tag.
fn number(tag: Tag) -> Option<u64> { match tag { Tag::Official => Some(0), Tag::Server => Some(1), Tag::App => Some(2), Tag::OriginalPoster => Some(3), Tag::Default | Tag::None => None } }

/// Puts another tag behind the name of `message`'s author. `slot`: Discord's box, 0 for none.
///
/// # Safety
/// While the line of `message` is put together; the box in `slot` is Vinny's to change.
pub(crate) unsafe fn tag(message: u64, compact: bool, slot: &mut u64) {
    let Some(tag) = catch_unwind(|| Some(shown(name_facts::about(message, 0, FRESH)?.id)?.is.tag)).ok().flatten().filter(|t| *t != Tag::Default) else { return };
    let theme = Some(THEME.take()).filter(|t| t.0 == message).map_or(0, |t| t.1);
    let new = match number(tag) {
        Some(_) if theme == 0 => return,
        Some(n) => {
            let made = f::<unsafe extern "C-unwind" fn(u64, u64, u64) -> u64>(TAG)(0, n, theme + TAG_THEME);
            if compact { made } else { Node(made).with(ON_LINE).0 }
        }
        None => 0,
    };
    let old = std::mem::replace(slot, new);
    if old != 0 { f::<unsafe extern "C-unwind" fn(*const u64)>(crate::show_name::DROP_NODE)(&old); }
}
static HAS_TAGS: AtomicBool = AtomicBool::new(false);

// ------------------------------------------------------------------ avatars

fn text(address: &str) -> Option<Words> { Some(Words([address.len() as u64, crate::gateway::malloc_copy(address.as_bytes())?, address.len() as u64])) }

type AvatarFn = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64) -> Words;

unsafe extern "C-unwind" fn avatar(cdn: u64, user: u64, mut hash: u64, mut len: u64, discriminator: u64, its_len: u64, size: u64) -> Words {
    if let Some(s) = shown(user) {
        // Discord makes the default one when there is no hash.
        if s.is.has(flags::USE_DEFAULT_AVATAR) { (hash, len) = (0, 0); }
        else if let Some(new) = s.avatar.and_then(text) { return new; }
    }
    theirs::<AvatarFn>(6)(cdn, user, hash, len, discriminator, its_len, size)
}

unsafe extern "C-unwind" fn default_avatar(cdn: u64, user: u64, discriminator: u64, its_len: u64) -> Words {
    if let Some(s) = shown(user) && !s.is.has(flags::USE_DEFAULT_AVATAR) && let Some(new) = s.avatar.and_then(text) { return new; }
    theirs::<unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Words>(7)(cdn, user, discriminator, its_len)
}

unsafe extern "C-unwind" fn server_avatar(cdn: u64, server: u64, user: u64, hash: u64, len: u64, size: u64) -> Words {
    if let Some(s) = shown(user) && !s.is.keeps_server_avatar(s.avatar.is_some()) {
        if s.avatar.is_some() || s.is.has(flags::USE_DEFAULT_AVATAR) { return avatar(cdn, user, 0, 0, 0, 0, size); }
        // The account's own, once it is known; until then the server's.
        if let Some(known) = state(|st| st.known.get(&user).cloned()) {
            let (at, len) = known.avatar.as_ref().map_or((0, 0), |h| (h.as_ptr() as u64, h.len() as u64));
            return avatar(cdn, user, at, len, 0, 0, size);
        }
    }
    theirs::<unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64) -> Words>(8)(cdn, server, user, hash, len, size)
}

/// Others keep Discord's key, so what is kept for them, and from before a change, stays right.
unsafe extern "C-unwind" fn kept(window: u32, version: u32, app: u64, asked: u64) -> Words {
    let revision = REVISION.load(Ordering::Acquire);
    if shown(*((asked + KEY_USER) as *const u64)).is_some() {
        let hash = (asked + KEY_HASH) as *mut u64;
        hash.write(hash.read() ^ revision.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    }
    theirs::<unsafe extern "C-unwind" fn(u32, u32, u64, u64) -> Words>(13)(window, version, app, asked)
}

// ------------------------------------------------------------------ banners

unsafe extern "C-unwind" fn banner(cdn: u64, user: u64, hash: u64, len: u64, size: u64) -> Words {
    if len == MARK.len() as u64 && hash != 0 && std::slice::from_raw_parts(hash as *const u8, MARK.len()) == MARK.as_bytes()
        && let Some(new) = shown(user).and_then(|s| s.banner.or(s.colour)).and_then(text) { return new; }
    theirs::<unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64) -> Words>(9)(cdn, user, hash, len, size)
}

// ------------------------------------------------------------------ pronouns

/// The pronouns you gave a user. Not to be shown for yourself: your own profile's copy also fills
/// Discord's editor, which could send what is in it.
pub(crate) fn pronouns(user: u64) -> Option<&'static str> { shown(user).map(|s| s.is.pronouns.as_str()).filter(|p| !p.is_empty()) }

#[repr(C)]
#[derive(Clone, Copy)]
struct Profile([u64; PROFILE]);
type CopyFn = unsafe extern "C-unwind" fn(*const Profile) -> Profile;

fn others_pronouns(user: u64) -> Option<&'static str> { pronouns(user).filter(|_| crate::gateway::screen_account().is_some_and(|me| me != user)) }

/// With where it was called from, as [`member`].
#[unsafe(naked)]
unsafe extern "C-unwind" fn profile_copy() { std::arch::naked_asm!("mov x1, x30", "b {}", sym profile_copy_for) }
unsafe extern "C-unwind" fn profile_copy_for(from: *const Profile, back: u64) -> Profile {
    let original: CopyFn = theirs(12);
    let mut copy = original(from);
    let user = copy.0[USER_ID as usize / 8];
    if KEPT_BY.contains(&back.wrapping_sub(BASE.load(Ordering::Relaxed))) { return copy; }
    if let Some(new) = others_pronouns(user) { with_pronouns(&mut copy, from, new, original); }
    copy
}

thread_local! {
    /// The user of the card this thread is making (0: none).
    static CARD_OF: Cell<u64> = const { Cell::new(0) };
}
extern "C" fn card_before(_: u64, args: *const [u64; 9]) { CARD_OF.set(unsafe { *(((*args)[0] + CARD_USER) as *const u64) }); }
extern "C" fn card_after(_: u64, _: *const [u64; 9]) { CARD_OF.set(0); }

unsafe extern "C-unwind" fn pronouns_of(edited: u64, edited_len: u64, own: u64, own_len: u64, servers: u64, servers_len: u64, server: u64) -> Text {
    if edited == 0 && let Some(new) = others_pronouns(CARD_OF.get()) { return Text { at: new.as_ptr() as u64, len: new.len() as u64 }; }
    theirs::<unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64) -> Text>(14)(edited, edited_len, own, own_len, servers, servers_len, server)
}

/// Puts pronouns in a copy. The account's own part is shared with Discord's cache, so the copy gets one of its own.
unsafe fn with_pronouns(copy: &mut Profile, from: *const Profile, new: &str, original: CopyFn) {
    let own = copy.0[OWN_PART as usize / 8];
    if own == 0 { return; }
    let Some(new) = text(new) else { return };
    let room = f::<unsafe extern "C-unwind" fn(usize, usize) -> u64>(ALLOC)(16 + PART * 8, 8);
    if room == 0 { return crate::gateway::free_block(new.0[1]); }
    // Discord copies a server's part with a profile: the own part is copied in its place.
    let mut twin = *from;
    twin.0[SERVER_PART..][..PART].copy_from_slice(&*((own + 16) as *const [u64; PART]));
    let mut twin = original(&twin);
    (room as *mut [u64; 2]).write([1, 1]);
    let part = &mut *((room + 16) as *mut [u64; PART]);
    part.copy_from_slice(&twin.0[SERVER_PART..][..PART]);
    twin.0[SERVER_PART] = 2;
    f::<unsafe extern "C-unwind" fn(*mut Profile)>(PROFILE_GONE)(&mut twin);
    replace_string(&mut part[PRONOUNS..], new);
    // A server's own come first.
    if copy.0[SERVER_PART] != 2 { replace_string(&mut copy.0[SERVER_PART + PRONOUNS..], Words([NONE, 0, 0])); }
    copy.0[OWN_PART as usize / 8] = room;
    name_facts::let_go(own, OWN_GONE);
}
unsafe fn replace_string(at: &mut [u64], new: Words) {
    let (room, was) = (at[0], at[1]);
    at[..3].copy_from_slice(&new.0);
    if room != NONE && room != 0 { crate::gateway::free_block(was); }
}

/// What becomes of the banner Discord has.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Becomes { Same, Yours, Accounts }

fn becomes(s: &Shown, there: bool, servers: bool) -> Becomes {
    if there && servers && s.is.keeps_server_banner(s.banner.is_some()) { return Becomes::Same; }
    if s.banner.is_some() || (!there && s.colour.is_some()) { return Becomes::Yours; }
    if there && servers { Becomes::Accounts } else { Becomes::Same }
}

thread_local! {
    /// While the profile's view is made: where it goes, whose it is, and their account's own banner if it may be needed.
    static VIEW: Cell<Option<(u64, u64, Option<Words>)>> = const { Cell::new(None) };
    /// The popout whose record is changed, and what was there: own address, own length, server's first word.
    static CHANGED: Cell<Option<(u64, [u64; 3])>> = const { Cell::new(None) };
}

/// The profile view of `user` is about to be made. `profile` gives Discord's record of it, or 0.
///
/// # Safety
/// From `profile_themes`'s hook; [`view_after`] follows on the same thread.
pub(crate) unsafe fn view_before(out: u64, user: u64, profile: impl FnOnce() -> u64) {
    if !HAS_BANNERS.load(Ordering::Relaxed) { return; }
    let Some(s) = shown(user) else { return };
    let own = if s.is.has(flags::DISABLE_SERVER_BANNERS) && s.banner.is_none() {
        let record = profile();
        let part = if record == 0 || *(record as *const u64) == 2 { 0 } else { *((record + OWN_PART) as *const u64) };
        (part != 0).then(|| Words(*((part + OWN_BANNER) as *const [u64; 3]))).filter(|w| w.0[0] != NONE && w.0[1] != 0)
            .and_then(|w| Some(Words([w.0[2], crate::gateway::malloc_copy(std::slice::from_raw_parts(w.0[1] as *const u8, w.0[2] as usize))?, w.0[2]])))
    } else { None };
    VIEW.set(Some((out, user, own)));
}

/// # Safety
/// As for [`view_before`].
pub(crate) unsafe fn view_after() {
    let Some((out, user, own)) = VIEW.take() else { return };
    let mut own = own;
    if *(out as *const u64) != 2 && let Some(s) = shown(user) {
        let at = (out + VIEW_BANNER) as *mut [u64; 3];
        let there = (*at)[0] != NONE;
        let new = match becomes(s, there, *((out + VIEW_SERVER) as *const u64) != 0) {
            Becomes::Same => None,
            Becomes::Yours => text(MARK),
            Becomes::Accounts => Some(own.take().unwrap_or(Words([NONE, 0, 0]))),
        };
        if let Some(new) = new {
            let [room, was, _] = at.replace(new.0);
            ((out + VIEW_SERVER) as *mut u64).write(0);
            if room != NONE && room != 0 { crate::gateway::free_block(was); }
        }
        if let Some(c) = s.is.banner_colour {
            ((out + VIEW_ACCENT) as *mut [u32; 2]).write([1, c]);
            let theme = (out + VIEW_COLOURS) as *mut [u32; 2];
            if (*theme)[0] == 1 { (*theme)[1] = c; }
        }
    }
    if let Some(Words([_, unused, _])) = own { crate::gateway::free_block(unused); }
}

/// The popout's banner is about to be drawn.
///
/// # Safety
/// `popout` is what its banner's function was given; [`popout_after`] follows on the same thread.
pub(crate) unsafe fn popout_before(popout: u64, user: u64) {
    if !HAS_BANNERS.load(Ordering::Relaxed) { return; }
    let Some(s) = shown(user) else { return };
    let word = |at: u64| (popout + at) as *mut u64;
    let part = *word(POPOUT_PART) != 2;
    let was = [*word(POPOUT_OWN), *word(POPOUT_OWN + 8), if part { *word(POPOUT_SERVERS) } else { NONE }];
    // Seen live: the own hash is 0 or (address, 32), the part 1 or 2. Without a part or a hash the
    // words behind it are left over from something else.
    let hash = |len: u64| len <= 64;
    if *word(POPOUT_PART) > 2 || (was[0] != 0 && !hash(was[1])) || (was[2] != NONE && !hash(was[2])) { return; }
    let what = becomes(s, was[0] != 0 || was[2] != NONE, was[2] != NONE);
    if what == Becomes::Same { return; }
    // Discord copies the text while it draws, and gets its own back right after.
    if what == Becomes::Yours {
        word(POPOUT_OWN).write(MARK.as_ptr() as u64);
        word(POPOUT_OWN + 8).write(MARK.len() as u64);
    }
    if part { word(POPOUT_SERVERS).write(NONE); }
    CHANGED.set(Some((popout, was)));
}

/// # Safety
/// As for [`popout_before`].
pub(crate) unsafe fn popout_after() {
    let Some((popout, was)) = CHANGED.take() else { return };
    let word = |at: u64| (popout + at) as *mut u64;
    word(POPOUT_OWN).write(was[0]);
    word(POPOUT_OWN + 8).write(was[1]);
    if *word(POPOUT_PART) != 2 { word(POPOUT_SERVERS).write(was[2]); }
}
static HAS_BANNERS: AtomicBool = AtomicBool::new(false);

// ------------------------------------------------------------------ hooking

/// Hooks what makes names and addresses, if this is the build Vinny knows. After `show_name`,
/// `name_facts`, `name_line` and `profile_themes`.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &HOOKS)?;
    row::prepare(m, slide, &READERS)?;
    row::prepare(m, slide, &KEPT_KEY)?;
    row::prepare(m, slide, &KEEPERS)?;
    row::prepare(m, slide, &[CARD, PROFILE_OR_NONE])?;
    row::prepare(m, slide, &[crate::translation_row::STRING, TEXT_GONE, PROFILE_GONE, OWN_GONE, ALLOC])?;
    for range in HOOKS.into_iter().chain([CARD]) { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let new: [usize; HOOKS.len()] = [
        name as *const () as usize, name_seen as *const () as usize, name_shared as *const () as usize, name_of as *const () as usize,
        member as *const () as usize, friend as *const () as usize,
        avatar as *const () as usize, default_avatar as *const () as usize, server_avatar as *const () as usize, banner as *const () as usize,
        nick as *const () as usize, nick_shared as *const () as usize, profile_copy as *const () as usize, kept as *const () as usize, pronouns_of as *const () as usize,
    ];
    for (i, range) in HOOKS.iter().enumerate() {
        // SAFETY: checked above: starts of functions of at least 16 bytes, with these arguments.
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, new[i])? };
        ORIGINALS[i].store(hook.original as u64, Ordering::Release);
        std::mem::forget(hook);
    }
    // SAFETY: as above; three arguments, none on the stack.
    std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + CARD.0) as usize, 0, card_before, card_after)? });
    HAS_BANNERS.store(true, Ordering::Relaxed);
    READY.store(true, Ordering::SeqCst);
    if ON.load(Ordering::SeqCst) { switched(true); }
    if row::prepare(m, slide, &[TAG, ON_LINE, TAG_LOOKS, TAG_NAMES, crate::show_name::DROP_NODE]).is_ok() { HAS_TAGS.store(true, Ordering::Relaxed); }
    else { crate::log("EditUsers: message tags stay Discord's: they aren't what Vinny knows"); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests share who is changed.
    static ALONE: Mutex<()> = Mutex::new(());
    fn shows(users: Vec<(u64, Override, Option<&'static str>)>) {
        let all = users.into_iter().map(|(id, is, banner)| (id, Shown { name: (!is.username.is_empty()).then(|| lasting(&is.username)), avatar: None, banner, colour: is.banner_colour.map(|_| "http://c"), is })).collect::<HashMap<_, _>>();
        COLOURED.store(all.values().any(|s| s.is.name_colour.is_some()), Ordering::Relaxed);
        SHOWN.store(if all.is_empty() { std::ptr::null_mut() } else { Box::into_raw(Box::new(all)) }, Ordering::Release);
    }
    fn named(name: &str, flags: u32) -> Override { Override { username: name.into(), flags, ..Default::default() } }

    unsafe extern "C-unwind" fn found(members: u64, _: *const u64) -> u64 { members }
    unsafe extern "C-unwind" fn nothing(_: u64, _: u64) -> u64 { 77 }

    #[test]
    fn a_nickname_changes_in_a_copy_and_only_where_it_is_shown() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        ORIGINALS[4].store(found as *const () as u64, Ordering::Relaxed);
        ORIGINALS[5].store(nothing as *const () as u64, Ordering::Relaxed);
        shows(vec![(5, named("New", 0), None), (6, named("", flags::DISABLE_NICKS), None), (7, named("New", flags::PREFER_SERVER_NICKS), None)]);
        let mut member = [9u64; MEMBER_WORDS];
        let at = member.as_mut_ptr() as u64;
        let nick = |user: u64, from: u64| unsafe { let m = member_for(at, &user, from); (m == at, *((m + MEMBER_NICK as u64) as *const [u64; 2]), *(m as *const u64)) };
        let (same, [text, len], first) = nick(5, NICKNAMES[0]);
        assert_eq!((same, len, first), (false, 3, 9));
        assert_eq!(unsafe { std::slice::from_raw_parts((text + 16) as *const u8, 3) }, b"New");
        assert_eq!(nick(5, 1), (true, [9, 9], 9), "another caller gets Discord's");
        assert_eq!(nick(6, NICKNAMES[0]).1, [0, 0]);
        assert!(nick(7, NICKNAMES[0]).0 && nick(8, NICKNAMES[0]).0);
        unsafe {
            assert_eq!((friend_for(0, 5, CHAT_NAME.0 + 8), friend_for(0, 5, 1), friend_for(0, 7, CHAT_NAME.0 + 8)), (0, 77, 77));
            // The user's own name.
            let user = [5u64; 8];
            let got = name(user.as_ptr() as u64, 0);
            assert_eq!((got.len, *(got.at as *const u64)), (3, 2), "one count more");
        }
        unsafe { ((at + MEMBER_NICK as u64) as *mut u64).write(0) };
        assert!(nick(5, NICKNAMES[0]).0, "no nickname: the display name is asked for");
        shows(vec![]);
        assert_eq!(colour(5, false), None);
    }

    #[test]
    fn who_is_no_longer_changed_is_told_too() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        shows(vec![]);
        let mut s = State { on: true, loaded: true, users: Users::from([(5, named("New", 0)), (6, named("Other", 0))]), ..Default::default() };
        assert_eq!(s.show(), [5, 6]);
        s.users.remove(&5);
        assert_eq!(s.show(), [5, 6], "Reset All");
        assert_eq!(s.show(), [6]);
        s.on = false;
        assert_eq!((s.show(), s.show()), (vec![6], vec![]), "off");
    }

    /// The key's hash as Discord would see it.
    unsafe extern "C-unwind" fn key(_: u32, _: u32, _: u64, asked: u64) -> Words { Words([*((asked + KEY_HASH) as *const u64), 1, 2]) }

    #[test]
    fn a_kept_address_is_asked_for_anew_after_a_change_and_only_for_who_is_changed() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        ORIGINALS[13].store(key as *const () as u64, Ordering::Relaxed);
        shows(vec![(5, named("New", 0), None)]);
        REVISION.fetch_add(1, Ordering::Relaxed);
        let get = |user: u64| { let mut asked = [0u64; 16]; (asked[7], asked[8]) = (99, user); unsafe { kept(1, 1, 0, asked.as_mut_ptr() as u64).0[0] } };
        let first = get(5);
        assert!(first != 99 && first == get(5));
        REVISION.fetch_add(1, Ordering::Relaxed);
        assert!(get(5) != first && get(5) != 99);
        assert_eq!(get(6), 99);
        shows(vec![]);
        assert_eq!(get(5), 99);
    }

    unsafe extern "C-unwind" fn given(member: u64, nickname: u64, user: u64, _: u64, _: u64) -> Text { Text { at: member | nickname, len: user } }

    #[test]
    fn a_friends_nickname_goes_like_a_servers() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        for n in [3, 10, 11] { ORIGINALS[n].store(given as *const () as u64, Ordering::Relaxed); }
        shows(vec![(5, named("New", 0), None), (6, named("", flags::DISABLE_NICKS), None), (7, named("New", flags::PREFER_SERVER_NICKS), None)]);
        let mut user = [0u64; 8];
        let mut get = |id: u64, nickname: u64| unsafe { user[5] = id; let at = user.as_ptr() as u64; let t = name_of(0, nickname, at, id, 0); (t.at, t.len == at) };
        assert_eq!((get(5, 0), get(6, 40), get(7, 40), get(8, 40)), ((0, true), (0, true), (40, true), (40, true)));
        let new = get(5, 40);
        assert!(new.0 != 40 && !new.1);
        unsafe {
            assert_eq!((nick(1, 0, 0, 0, 0, 5), nick(1, 0, 0, 0, 0, 7), nick(1, 0, 0, 0, 0, 8)), (0, 1, 1));
            assert_eq!((nick_shared(1, 0, 0, 6).at, nick_shared(1, 0, 0, 8).at), (0, 1));
        }
        shows(vec![]);
    }

    #[test]
    fn a_rows_name_is_kept_only_if_it_is_a_nickname() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        shows(vec![(5, named("New", 0), None), (6, named("", flags::DISABLE_NICKS), None), (7, named("New", flags::PREFER_SERVER_NICKS), None)]);
        for user in [6, 7] { learned(user, Known { username: "u".into(), display: "Display".into(), avatar: None }); }
        assert_eq!(row_name(5, "Nick").as_deref(), Some("New"));
        assert_eq!(row_name(5, "New"), None);
        assert_eq!(row_name(6, "Nick").as_deref(), Some("Display"));
        assert_eq!((row_name(7, "Nick"), row_name(7, "Display").as_deref()), (None, Some("New")));
        assert_eq!(row_name(8, "Nick"), None);
        shows(vec![]);
    }

    #[test]
    fn a_banner_is_replaced_and_the_popout_gets_its_own_back() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        HAS_BANNERS.store(true, Ordering::Relaxed);
        shows(vec![(5, Override { banner_colour: Some(3), ..Default::default() }, Some("http://a")), (6, named("", flags::DISABLE_SERVER_BANNERS), None)]);
        let view = |user: u64, server: u64, hash: u64| unsafe {
            let mut v = vec![1u64; 0x3e8 / 8];
            v[VIEW_SERVER as usize / 8] = server;
            v[VIEW_BANNER as usize / 8..][..3].copy_from_slice(&[hash, 0, 0]);
            view_before(v.as_mut_ptr() as u64, user, || 0);
            view_after();
            (v[VIEW_SERVER as usize / 8], v[VIEW_BANNER as usize / 8], v[VIEW_ACCENT as usize / 8])
        };
        assert_eq!(view(5, 9, NONE), (0, MARK.len() as u64, 1 | 3 << 32));
        assert_eq!(view(6, 9, 0), (0, NONE, 1), "no banner of their own is known");
        assert_eq!(view(6, 0, 0), (0, 0, 1));
        assert_eq!(view(7, 9, 0), (9, 0, 1));

        let mut popout = vec![2u64; 0xc00 / 8];
        popout[POPOUT_PART as usize / 8] = 1;
        let before = popout.clone();
        unsafe {
            popout_before(popout.as_mut_ptr() as u64, 5);
            assert_eq!((popout[POPOUT_OWN as usize / 8 + 1], popout[POPOUT_SERVERS as usize / 8]), (MARK.len() as u64, NONE));
            popout_after();
            assert_eq!(popout, before);
            popout_before(popout.as_mut_ptr() as u64, 7);
            assert_eq!(popout, before);
        }
        HAS_BANNERS.store(false, Ordering::Relaxed);
        shows(vec![]);
    }

    /// `cargo test -p vinny-loader -- --ignored edit_users::`: the guards against the frozen copy.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKS.into_iter().chain(READERS).chain(KEPT_KEY).chain(KEEPERS).chain([CARD, PROFILE_OR_NONE, TAG, ON_LINE, TAG_LOOKS, TAG_NAMES, TEXT_GONE, crate::show_name::DROP_NODE, crate::translation_row::STRING, PROFILE_GONE, OWN_GONE, ALLOC]) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        for range in HOOKS.into_iter().chain([CARD]) { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        let text = m.section("__TEXT", "__text").unwrap();
        let code = |at: u64| u32::from_le_bytes(file[(text.offset as u64 + at + m.text_base - text.addr) as usize..][..4].try_into().unwrap());
        // Each reader calls the lookup right before the place it comes back to.
        for back in NICKNAMES {
            let call = back - 4;
            assert!(READERS.iter().any(|r| (r.0..r.1).contains(&call)), "+{call:#x}");
            let by = ((MEMBER.0 as i64 - call as i64) >> 2) as u32 & 0x03ff_ffff;
            assert_eq!(code(call), 0x9400_0000 | by, "+{call:#x}");
        }
        // As does each keeper, and that goes on to the copy by a jump: the copy sees where the keeper is.
        for (back, keeper) in KEPT_BY.into_iter().zip(KEEPERS) {
            assert!((keeper.0..keeper.1).contains(&back));
            assert_eq!(code(back - 4), 0x9400_0000 | ((PROFILE_OR_NONE.0 - back + 4) >> 2) as u32, "+{back:#x}");
        }
        assert_eq!(code(PROFILE_OR_NONE.0 + 4), 0x1400_0000 | ((PROFILE_COPY.0 as i64 - PROFILE_OR_NONE.0 as i64 - 4) >> 2) as u32 & 0x03ff_ffff);
        assert_eq!(code(0xcfd9bc) >> 26, 0b100101, "the card asks for the pronouns");
    }
}
