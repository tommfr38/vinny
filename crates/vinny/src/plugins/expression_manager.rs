//! ExpressionManager (port of Vencord's, by Ven, Nuckyz, scattagain and sadan): clone an emoji or a
//! sticker into one of your servers, and edit or delete those of servers you manage. What can be
//! decided without Discord is here; the menus, the dialog and the requests are the loader's
//! (`expression_manager.rs`, `expression_dialog.rs`, `expression_requests.rs`).
//! Research: `vault/Research/ExpressionManager.md`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub const NAME: &str = "ExpressionManager";
pub const EDIT_AND_DELETE: &str = "editAndDelete";
pub const LINKS: &str = "stickerCopyAndOpen";

pub struct ExpressionManager;

impl Plugin for ExpressionManager {
    fn name(&self) -> &'static str { NAME }
    fn description(&self) -> &'static str { "Clone Emotes & Stickers. Adds context menu options to quickly clone, edit, or delete them. Also adds Copy & Save options for stickers" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("expressionManager") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: EDIT_AND_DELETE, title: "Edit And Delete", description: "Add \"Edit\" and \"Delete\" options to the expression picker context menu", kind: OptKind::Bool(true) },
            Opt { key: LINKS, title: "Sticker Copy And Open", description: "Add \"Copy Sticker Link\" and \"Open Sticker Link\" options to the sticker context menu", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("expression-manager") }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Emoji, Sticker }

impl Kind {
    pub fn title(self) -> &'static str { match self { Kind::Emoji => "Emoji", Kind::Sticker => "Sticker" } }
    /// The most bytes Discord takes.
    pub fn most(self) -> usize { match self { Kind::Emoji => 256 * 1024, Kind::Sticker => 512 * 1024 } }
    /// Where it is loaded from, the largest first: Vencord takes the first that is small enough.
    pub fn addresses(self, id: u64, gif: bool) -> Vec<String> {
        match self {
            Kind::Emoji => [128, 96, 64, 48, 32].map(|size| format!("https://cdn.discordapp.com/emojis/{id}.webp?size={size}&lossless=true&animated=true")).into(),
            Kind::Sticker => (4..=12).rev().map(|n| sticker_link(id, gif, 1 << n)).collect(),
        }
    }
    /// What is wrong with a name, if anything is.
    pub fn name_error(self, name: &str) -> Option<&'static str> {
        let long = name.encode_utf16().count();
        match self {
            Kind::Emoji if !(2..=32).contains(&long) || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') => Some("Name must be between 2 and 32 characters and only contain letters, numbers and underscores"),
            Kind::Sticker if !(2..=30).contains(&long) => Some("Name must be between 2 and 30 characters and only contain alphanumeric characters"),
            _ => None,
        }
    }
}

pub fn sticker_link(id: u64, gif: bool, size: u32) -> String {
    format!("https://media.discordapp.net/stickers/{id}.{}?size={size}&lossless=true&animated=true", if gif { "gif" } else { "png" })
}

/// A server, as far as its slots go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slots { pub tier: u8, pub more_emoji: bool, pub more_stickers: bool, pub emoji: usize, pub animated_emoji: usize, pub stickers: usize }

impl Slots {
    /// Whether one more fits. Discord counts emoji that move apart from those that don't.
    pub fn fits(&self, kind: Kind, animated: bool) -> bool {
        let of = |by_tier: [usize; 4]| by_tier[usize::from(self.tier.min(3))];
        match kind {
            Kind::Sticker => self.stickers < if self.more_stickers && self.tier == 3 { 120 } else { of([5, 15, 30, 60]) },
            Kind::Emoji => {
                let most = if self.more_emoji && self.tier != 3 { 200 } else { of([50, 100, 150, 250]) };
                (if animated { self.animated_emoji } else { self.emoji }) < most
            }
        }
    }
}

/// A picture's type and whether it moves, from its first bytes. None: not one Discord takes.
pub fn picture(file: &[u8]) -> Option<(&'static str, bool)> {
    let has = |what: &[u8]| file.windows(what.len()).take(4096).any(|w| w == what);
    if file.starts_with(b"\x89PNG\r\n\x1a\n") { return Some(("image/png", has(b"acTL"))); }
    if file.starts_with(b"\xff\xd8\xff") { return Some(("image/jpeg", false)); }
    // One frame or many: a second picture has a control block of its own.
    if file.starts_with(b"GIF8") { return Some(("image/gif", file.windows(3).filter(|w| w == b"\x21\xf9\x04").count() > 1)); }
    // The extended header's flags; 2 is "animation".
    if file.len() > 20 && &file[..4] == b"RIFF" && &file[8..12] == b"WEBP" { return Some(("image/webp", &file[12..16] == b"VP8X" && file[20] & 2 != 0)); }
    None
}

/// An emoji's name without the "~1" Discord puts after one of several alike.
pub fn plain(name: &str) -> &str { name.trim_matches(':').split('~').next().unwrap_or("") }

/// A name for an emoji made of the picture at `address`: its file's, with what Discord takes.
pub fn name_of_file(address: &str) -> String {
    let file = address.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
    let stem = file.rsplit_once('.').map_or(file, |f| f.0);
    let name: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(32).collect();
    if name.len() < 2 { "emoji".into() } else { name }
}

/// The emoji's name in the message it was clicked in: as Vencord looks for it.
pub fn name_in(content: &str, id: u64) -> Option<String> {
    let end = format!(":{id}>");
    if let Some(at) = content.find(&end) {
        let start = content[..at].rfind("<:").map(|i| i + 2).max(content[..at].rfind("<a:").map(|i| i + 3))?;
        return Some(plain(&content[start..at]).to_string()).filter(|n| !n.is_empty());
    }
    let link = &content[content.find(&format!("https://cdn.discordapp.com/emojis/{id}."))?..];
    let link = link.split([' ', '\n', ')', '>']).next()?;
    let name = link.split(['?', '&']).find_map(|p| p.strip_prefix("name=")).map(plain).filter(|n| !n.is_empty());
    Some(name.unwrap_or("FakeNitroEmoji").to_string())
}

/// Whether an address is of a file in a message: only those are made into emoji.
pub fn is_attachment(address: &str) -> bool {
    ["https://cdn.discordapp.com/", "https://media.discordapp.net/"].iter().any(|host| address.strip_prefix(host).is_some_and(|p| p.starts_with("attachments/") || p.starts_with("ephemeral-attachments/")))
}

/// RGBA pixels as a PNG file.
pub fn png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(file)
}

/// The confirmation, as Vencord words it.
pub fn delete_question(kind: Kind) -> &'static str {
    match kind { Kind::Emoji => "Are you sure you want to delete this emoji?", Kind::Sticker => "Are you sure you want to delete this sticker?" }
}
pub fn deleted(kind: Kind, done: bool) -> String {
    if done { format!("{} deleted successfully.", kind.title()) } else { format!("Failed to delete {}", kind.title()) }
}
pub fn cloned(name: &str, server: &str) -> String { format!("Successfully cloned {name} to {server}!") }
/// `why`: Discord's words, if it had any.
pub fn not_cloned(why: &str) -> String { format!("Failed to clone: {}", if why.is_empty() { "Something went wrong" } else { why }) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_follow_the_boosts() {
        let s = |tier, more_emoji, more_stickers| Slots { tier, more_emoji, more_stickers, emoji: 100, animated_emoji: 3, stickers: 60 };
        assert!(!s(1, false, false).fits(Kind::Emoji, false) && s(2, false, false).fits(Kind::Emoji, false));
        assert!(s(1, false, false).fits(Kind::Emoji, true), "counted apart");
        assert!(s(0, true, false).fits(Kind::Emoji, false));
        assert!(!s(3, false, false).fits(Kind::Sticker, false) && s(3, false, true).fits(Kind::Sticker, false) && !s(2, false, true).fits(Kind::Sticker, false));
        assert!(Slots { stickers: 4, ..Slots::default() }.fits(Kind::Sticker, false) && !Slots { stickers: 5, ..Slots::default() }.fits(Kind::Sticker, false));
    }

    #[test]
    fn names() {
        assert!(Kind::Emoji.name_error("a").is_some() && Kind::Emoji.name_error("a b").is_some() && Kind::Emoji.name_error("a_b1").is_none());
        assert!(Kind::Sticker.name_error("a b!").is_none() && Kind::Sticker.name_error(&"a".repeat(31)).is_some());
        assert_eq!(plain(":cat~2:"), "cat");
        assert_eq!(name_of_file("https://cdn.discordapp.com/attachments/1/2/my cat.v2.png?ex=1"), "my_cat_v2");
        assert_eq!(name_of_file("https://cdn.discordapp.com/attachments/1/2/a.png"), "emoji");
        assert_eq!(name_in("hi <:dog:1> <a:cat~1:22>", 22).as_deref(), Some("cat"));
        assert_eq!(name_in("[x](https://cdn.discordapp.com/emojis/22.webp?size=48&name=cat)", 22).as_deref(), Some("cat"));
        assert_eq!(name_in("https://cdn.discordapp.com/emojis/22.webp?size=48 a", 22).as_deref(), Some("FakeNitroEmoji"));
        assert_eq!(name_in("nothing", 22), None);
    }

    #[test]
    fn pictures_and_their_addresses() {
        assert_eq!(picture(&png(1, 1, &[1, 2, 3, 4]).unwrap()), Some(("image/png", false)));
        assert_eq!(picture(b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x12\0\0\0"), Some(("image/webp", true)));
        assert_eq!(picture(b"RIFF\0\0\0\0WEBPVP8L\x0a\0\0\0\x12\0\0\0"), Some(("image/webp", false)));
        assert_eq!(picture(b"<html>"), None);
        let all = Kind::Sticker.addresses(7, true);
        assert_eq!((all.len(), all[0].as_str()), (9, "https://media.discordapp.net/stickers/7.gif?size=4096&lossless=true&animated=true"));
        assert!(all[8].contains("size=16&"));
        assert!(is_attachment("https://cdn.discordapp.com/attachments/1/2/a.png") && !is_attachment("https://example.com/attachments/a.png") && !is_attachment("https://cdn.discordapp.com.example.com/attachments/a"));
    }
}
