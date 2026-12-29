//! EditUsers (port of Vencord's `editUsers`): "Edit User" in a user's menu changes, on this
//! computer only, how that person looks: name, name colour, avatar, banner and message tag.
//!
//! This has what is kept for a user, Vencord's rules for which name and picture win, and the
//! backup of pictures. The loader (`edit_users.rs`, `edit_users_dialog.rs`) does the rest.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::core::{Category, Ctx, Plugin};

pub struct EditUsers;

impl Plugin for EditUsers {
    fn name(&self) -> &'static str { "EditUsers" }
    fn description(&self) -> &'static str { "Customize how users appear in your Discord client." }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("editUsers") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("edit-users") }
}

/// Vencord's `OverrideFlags`, with its numbers.
pub mod flags {
    pub const PREFER_SERVER_NICKS: u32 = 1;
    pub const DISABLE_NICKS: u32 = 2;
    pub const KEEP_SERVER_AVATAR: u32 = 4;
    pub const DISABLE_SERVER_AVATARS: u32 = 8;
    pub const KEEP_SERVER_BANNER: u32 = 16;
    pub const DISABLE_SERVER_BANNERS: u32 = 32;
    pub const OVERRIDE_ROLE_COLOR: u32 = 64;
    pub const USE_DEFAULT_AVATAR: u32 = 128;
}
use flags::*;

/// The message tag, with the words Vencord keeps and the ones it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tag { #[default] Default, App, Official, Server, OriginalPoster, None }

impl Tag {
    pub const ALL: [Tag; 6] = [Tag::Default, Tag::App, Tag::Official, Tag::Server, Tag::OriginalPoster, Tag::None];
    pub fn key(self) -> &'static str {
        match self { Tag::Default => "", Tag::App => "BOT", Tag::Official => "OFFICIAL", Tag::Server => "SERVER", Tag::OriginalPoster => "ORIGINAL_POSTER", Tag::None => "NONE" }
    }
    pub fn label(self) -> &'static str {
        match self { Tag::Default => "Default", Tag::App => "App", Tag::Official => "Official", Tag::Server => "Server", Tag::OriginalPoster => "Original Poster", Tag::None => "Hide tag" }
    }
}

/// What is changed about a user. Empty and 0: nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Override {
    pub username: String,
    /// 0xRRGGBB.
    pub name_colour: Option<u32>,
    pub avatar_url: String,
    pub banner_url: String,
    pub banner_colour: Option<u32>,
    pub pronouns: String,
    pub tag: Tag,
    pub flags: u32,
}

/// What a name with a nickname becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nick { Keep, Gone, New }

impl Override {
    pub fn has(&self, flag: u32) -> bool { self.flags & flag != 0 }

    pub fn is_empty(&self) -> bool { *self == Override::default() }

    /// Vencord's `getName` where a server has a nickname for them. Without one the display name
    /// is asked for, which is the new name if there is one.
    pub fn nick(&self) -> Nick {
        let named = !self.username.is_empty();
        if self.has(DISABLE_NICKS) { if named { Nick::New } else { Nick::Gone } }
        else if self.has(PREFER_SERVER_NICKS) || !named { Nick::Keep }
        else { Nick::New }
    }

    /// The colour for a name, which may have a role's.
    pub fn colour(&self, has_role_colour: bool) -> Option<u32> { self.name_colour.filter(|_| !has_role_colour || self.has(OVERRIDE_ROLE_COLOR)) }

    /// Whether the picture a server has for them stays. `other`: they have one of yours.
    pub fn keeps_server_avatar(&self, other: bool) -> bool {
        !self.has(DISABLE_SERVER_AVATARS) && !self.has(USE_DEFAULT_AVATAR) && (self.has(KEEP_SERVER_AVATAR) || !other)
    }
    pub fn keeps_server_banner(&self, other: bool) -> bool { !self.has(DISABLE_SERVER_BANNERS) && (self.has(KEEP_SERVER_BANNER) || !other) }

    fn json(&self) -> Value {
        let mut all = Map::new();
        for (key, text) in [("username", &self.username), ("avatarUrl", &self.avatar_url), ("bannerUrl", &self.banner_url), ("pronouns", &self.pronouns)] {
            if !text.is_empty() { all.insert(key.into(), json!(text)); }
        }
        for (key, colour) in [("usernameColor", self.name_colour), ("bannerColor", self.banner_colour)] {
            if let Some(c) = colour { all.insert(key.into(), json!(format!("{c:06x}"))); }
        }
        if self.tag != Tag::Default { all.insert("tag".into(), json!(self.tag.key())); }
        if self.flags != 0 { all.insert("flags".into(), json!(self.flags)); }
        Value::Object(all)
    }

    /// What isn't understood is as if it weren't there.
    fn from_json(v: &Value) -> Override {
        let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
        let address = |key: &str| Some(text(key)).filter(|a| is_address(a)).unwrap_or_default();
        let tag = text("tag");
        Override {
            username: text("username"),
            name_colour: hex(&text("usernameColor")),
            avatar_url: address("avatarUrl"),
            banner_url: address("bannerUrl"),
            banner_colour: hex(&text("bannerColor")),
            pronouns: text("pronouns"),
            tag: Tag::ALL.into_iter().find(|t| t.key() == tag).unwrap_or_default(),
            flags: v["flags"].as_u64().unwrap_or(0) as u32 & 0xff,
        }
    }
}

/// Six hexadecimal digits, with or without "#".
fn hex(text: &str) -> Option<u32> {
    let t = text.strip_prefix('#').unwrap_or(text);
    (t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(t, 16).ok()).flatten()
}

pub type Users = BTreeMap<u64, Override>;

/// The file with everybody who is changed.
pub fn write(users: &Users) -> String { Value::Object(users.iter().filter(|(_, o)| !o.is_empty()).map(|(id, o)| (id.to_string(), o.json())).collect()).to_string() }

/// None: this isn't such a file.
pub fn read(text: &str) -> Option<Users> {
    let all: Value = serde_json::from_str(text).ok()?;
    Some(all.as_object()?.iter().filter_map(|(id, o)| Some((id.parse().ok()?, Override::from_json(o)))).filter(|(_, o)| !o.is_empty()).collect())
}

/// An address a picture may have.
pub fn is_address(text: &str) -> bool {
    text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && text.len() <= 4096 && !text.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub const BAD_ADDRESS: &str = "Image URLs must start with http:// or https://.";
pub const BAD_KIND: &str = "Choose a PNG, JPEG, GIF, WebP, or AVIF image.";
pub const TOO_BIG: &str = "Images must be 10 MB or smaller.";
pub const LARGEST: usize = 10 << 20;

/// A picture's type, by how it starts.
pub fn kind_of(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") { return Some("image/png"); }
    if b.starts_with(b"\xff\xd8\xff") { return Some("image/jpeg"); }
    if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") { return Some("image/gif"); }
    if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") { return Some("image/webp"); }
    (b.get(4..8) == Some(b"ftyp") && matches!(b.get(8..12), Some(b"avif" | b"avis"))).then_some("image/avif")
}

/// Why a file can't be somebody's picture.
pub fn wrong(b: &[u8]) -> Option<&'static str> {
    if b.len() > LARGEST { Some(TOO_BIG) } else if kind_of(b).is_none() { Some(BAD_KIND) } else { None }
}

/// One point of a colour, as a GIF: where a banner has a colour but no picture.
pub fn plain(rgb: u32) -> Vec<u8> {
    let [_, r, g, b] = rgb.to_be_bytes();
    let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0".to_vec();
    gif.extend([r, g, b, 0, 0, 0]);
    gif.extend(b",\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;");
    gif
}

// ------------------------------------------------------------------ the backup

pub const BACKUP_NAME: &str = "edit-users-images.json";
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Picture { Avatar, Banner }
impl Picture { pub fn key(self) -> &'static str { match self { Picture::Avatar => "avatar", Picture::Banner => "banner" } } }
pub type Pictures = Vec<(u64, Picture, Vec<u8>)>;

pub fn write_backup(pictures: &Pictures) -> String {
    let mut all = Map::new();
    for (user, which, bytes) in pictures {
        let Some(kind) = kind_of(bytes) else { continue };
        let entry = all.entry(user.to_string()).or_insert_with(|| json!({}));
        entry[which.key()] = json!(format!("data:{kind};base64,{}", crate::util::base64(bytes)));
    }
    Value::Object(all).to_string()
}

/// Vencord's `importImages`, with its words for what is wrong. `file` is the file's name.
pub fn read_backup(file: &str, text: &str) -> Result<Pictures, &'static str> {
    let all: Value = serde_json::from_str(text).map_err(|_| "The backup must be a JSON object mapping user IDs to images.")?;
    let all = all.as_object().ok_or("The backup must be a JSON object mapping user IDs to images.")?;
    let mut out = vec![];
    for (id, entry) in all {
        let user = Some(id).filter(|i| (17..=20).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_digit())).and_then(|i| i.parse().ok()).ok_or("The backup contains an invalid user ID.")?;
        // Older backups have one kind of picture in a file.
        let older = if file.starts_with("edit-users-banners") { Picture::Banner } else { Picture::Avatar };
        let found: Vec<(Picture, &Value)> = match entry {
            Value::String(_) => vec![(older, entry)],
            Value::Object(o) => [Picture::Avatar, Picture::Banner].into_iter().filter_map(|p| Some((p, o.get(p.key())?))).collect(),
            _ => vec![],
        };
        if found.is_empty() { return Err("Each backup entry must contain an avatar or banner."); }
        for (which, address) in found {
            let bytes = address.as_str().and_then(from_data_address).ok_or("The backup contains an invalid image URL.")?;
            if let Some(why) = wrong(&bytes) { return Err(why); }
            out.push((user, which, bytes));
        }
    }
    Ok(out)
}

fn from_data_address(text: &str) -> Option<Vec<u8>> {
    let (kind, data) = text.strip_prefix("data:image/")?.split_once(";base64,")?;
    if !["png", "jpeg", "gif", "webp", "avif"].contains(&kind) { return None; }
    from_base64(data)
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let digits = text.trim_end_matches('=');
    if digits.is_empty() || !text.len().is_multiple_of(4) || text.len() - digits.len() > 2 { return None; }
    let mut out = Vec::with_capacity(digits.len() / 4 * 3 + 2);
    let (mut bits, mut n) = (0u32, 0);
    for b in digits.bytes() {
        let v = match b { b'A'..=b'Z' => b - b'A', b'a'..=b'z' => b - b'a' + 26, b'0'..=b'9' => b - b'0' + 52, b'+' => 62, b'/' => 63, _ => return None };
        (bits, n) = (bits << 6 | u32::from(v), n + 6);
        if n >= 8 { n -= 8; out.push((bits >> n) as u8); }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(flags: u32) -> Override { Override { username: "New".into(), flags, ..Default::default() } }

    #[test]
    fn names_follow_vencords_rules() {
        assert_eq!(named(0).nick(), Nick::New);
        assert_eq!(named(PREFER_SERVER_NICKS).nick(), Nick::Keep);
        assert_eq!(named(DISABLE_NICKS | PREFER_SERVER_NICKS).nick(), Nick::New, "hiding nicknames comes first");
        assert_eq!(Override { flags: DISABLE_NICKS, ..Default::default() }.nick(), Nick::Gone);
        assert_eq!(Override { flags: OVERRIDE_ROLE_COLOR, ..Default::default() }.nick(), Nick::Keep);
        let mut o = Override { name_colour: Some(0xff0000), ..Default::default() };
        assert_eq!((o.colour(false), o.colour(true)), (Some(0xff0000), None));
        o.flags = OVERRIDE_ROLE_COLOR;
        assert_eq!(o.colour(true), Some(0xff0000));
    }

    #[test]
    fn a_servers_picture_stays_only_as_vencord_has_it() {
        let o = |flags| Override { flags, ..Default::default() };
        assert!(o(0).keeps_server_avatar(false) && !o(0).keeps_server_avatar(true));
        assert!(o(KEEP_SERVER_AVATAR).keeps_server_avatar(true) && !o(KEEP_SERVER_AVATAR | DISABLE_SERVER_AVATARS).keeps_server_avatar(true));
        assert!(!o(USE_DEFAULT_AVATAR | KEEP_SERVER_AVATAR).keeps_server_avatar(false));
        assert!(o(KEEP_SERVER_BANNER).keeps_server_banner(true) && !o(0).keeps_server_banner(true) && !o(DISABLE_SERVER_BANNERS).keeps_server_banner(false));
    }

    #[test]
    fn the_file_is_read_as_it_is_written() {
        let full = Override { username: "A \"b\"".into(), name_colour: Some(0x00ff10), avatar_url: "https://a.b/c.png".into(), banner_url: String::new(), banner_colour: Some(0), pronouns: "a/b".into(), tag: Tag::OriginalPoster, flags: 0xff };
        let users: Users = [(5, full), (6, Override::default())].into();
        let back = read(&write(&users)).unwrap();
        assert_eq!((back.len(), &back[&5]), (1, &users[&5]), "an empty one goes");
        assert!(read("[]").is_none() && read("x").is_none());
        let odd = read(r##"{"7":{"username":"x","avatarUrl":"file:///a","usernameColor":"#zzzzzz","tag":"?","flags":4096},"y":{"username":"x"}}"##).unwrap();
        assert_eq!(odd, [(7, Override { username: "x".into(), ..Default::default() })].into());
    }

    #[test]
    fn addresses_and_files_are_checked() {
        assert!(is_address("https://a.b/c.png?d=1") && is_address("http://a/b"));
        for bad in ["", "https://", "https:///a", "ftp://a/b", "file:///a", "https://a/b c", "data:image/png;base64,"] { assert!(!is_address(bad), "{bad}"); }
        assert_eq!((wrong(&plain(0x123456)), wrong(b"%PDF"), wrong(&vec![0; LARGEST + 1])), (None, Some(BAD_KIND), Some(TOO_BIG)));
        assert_eq!(kind_of(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(kind_of(b"\0\0\0\x1cftypavif"), Some("image/avif"));
        assert_eq!(kind_of(b"\0\0\0\x1cftypisom"), None);
        assert_eq!(plain(0x0a0b0c)[13..16], [10, 11, 12]);
    }

    #[test]
    fn a_backup_comes_back_and_wrong_ones_are_refused() {
        const ID: u64 = 100_000_000_000_000_001;
        let pictures = vec![(ID, Picture::Avatar, plain(1)), (ID, Picture::Banner, b"\x89PNG\r\n\x1a\nxy".to_vec())];
        assert_eq!(read_backup("a.json", &write_backup(&pictures)), Ok(pictures));
        let one = |entry: &str| read_backup("edit-users-banners.json", &format!("{{\"{ID}\":{entry}}}"));
        let gif = format!("\"data:image/gif;base64,{}\"", crate::util::base64(&plain(2)));
        assert_eq!(one(&gif), Ok(vec![(ID, Picture::Banner, plain(2))]));
        assert_eq!(one("{}"), Err("Each backup entry must contain an avatar or banner."));
        assert_eq!(one("{\"avatar\":\"https://a/b\"}"), Err("The backup contains an invalid image URL."));
        assert_eq!(one("\"data:image/gif;base64,aGVsbG8=\""), Err(BAD_KIND));
        assert_eq!(read_backup("a", "{\"12\":{}}"), Err("The backup contains an invalid user ID."));
        assert_eq!(read_backup("a", "[]"), Err("The backup must be a JSON object mapping user IDs to images."));
        for n in 0..5 { let b: Vec<u8> = (0..n).collect(); assert_eq!(from_base64(&crate::util::base64(&b)).unwrap_or_default(), b); }
    }
}
