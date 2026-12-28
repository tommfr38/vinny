//! FakeProfileThemes (port of Vencord's): profile colours hidden in the bio as invisible "3y3"
//! characters. Drawing them is the loader's work (`profile_themes.rs`); this file reads and
//! writes them. Research: `vault/Research/FakeProfileThemes.md`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub const NAME: &str = "FakeProfileThemes";
/// The two colours, 0xRRGGBB: primary and accent.
pub type Colours = [u32; 2];

pub struct FakeProfileThemes;

impl Plugin for FakeProfileThemes {
    fn name(&self) -> &'static str { NAME }
    fn description(&self) -> &'static str { "Allows profile theming by hiding the colors in your bio thanks to invisible 3y3 encoding" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("fakeProfileThemes") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt {
            key: "nitroFirst", title: "Nitro First", description: "Default color source if both are present",
            kind: OptKind::Select { options: &[("true", "Nitro colors"), ("false", "Fake colors")], default: "true" },
        }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak(if ctx.config.str("nitroFirst") == "false" { "fake-profile-themes-first" } else { "fake-profile-themes" })
    }
}

/// Where Unicode's invisible copies of ASCII begin.
const TAGS: u32 = 0xe0000;

/// The text to paste in a bio: a space, then `[#primary,#accent]` in invisible characters.
pub fn encode(colours: Colours) -> String {
    let shown = format!("[#{:06x},#{:06x}]", colours[0] & 0xff_ffff, colours[1] & 0xff_ffff);
    std::iter::once(' ').chain(shown.bytes().filter_map(|b| char::from_u32(TAGS + b as u32))).collect()
}

/// The colours hidden in a bio: the first `[#1-6 hex digits,#1-6 hex digits]` among its
/// invisible characters.
pub fn decode(bio: &str) -> Option<Colours> {
    // Every such character takes four bytes, the first of them this.
    if !bio.as_bytes().contains(&0xf3) { return None; }
    let hidden: String = bio.chars().filter_map(|c| (c as u32).checked_sub(TAGS).filter(|c| *c <= 0x7f).map(|c| c as u8 as char)).collect();
    let digits = |s: &str| (matches!(s.len(), 1..=6) && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(s, 16).ok()).flatten();
    hidden.match_indices("[#").find_map(|(i, _)| {
        let (primary, rest) = hidden[i + 2..].split_once(",#")?;
        Some([digits(primary)?, digits(rest.split_once(']')?.0)?])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_go_into_a_bio_and_back() {
        let text = encode([0x0012ab, 0xffffff]);
        assert_eq!(text.chars().count(), 18);
        assert!(text.starts_with(" \u{e005b}\u{e0023}\u{e0030}") && text.ends_with('\u{e005d}'));
        assert_eq!(decode(&format!("hi{text}there")), Some([0x0012ab, 0xffffff]));
    }

    #[test]
    fn only_a_whole_pair_counts() {
        let hidden = |s: &str| s.bytes().map(|b| char::from_u32(TAGS + b as u32).unwrap()).collect::<String>();
        assert_eq!(decode(&hidden("[#1,#Ff]")), Some([1, 0xff]), "short codes, either case");
        assert_eq!(decode(&hidden("[#x,#1][#2,#3]")), Some([2, 3]), "the first that is one");
        for bad in ["", "[#1234567,#1]", "[#,#1]", "[#1,#2", "[#1, #2]", "[#+1,#2]"] { assert_eq!(decode(&hidden(bad)), None, "{bad}"); }
        assert_eq!(decode("[#123456,#123456] in plain text"), None);
        assert_eq!(decode(" flag \u{1f3f4}\u{e0067}\u{e0062}\u{e007f}"), None);
    }
}
