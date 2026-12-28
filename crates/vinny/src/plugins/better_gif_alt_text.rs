//! BetterGifAltText (port of Vencord's): `crates/loader/src/gif_alt_text.rs`.

use crate::core::{Category, Ctx, Plugin};

pub struct BetterGifAltText;

impl Plugin for BetterGifAltText {
    fn name(&self) -> &'static str { "BetterGifAltText" }
    fn description(&self) -> &'static str { "Change GIF alt text from simply being 'GIF' to containing the gif tags / filename" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("betterGifAltText") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("better-gif-alt-text") }
}

/// Discord's "GIF" with the name in the GIF's address, as Vencord's `altify`.
pub fn alt(url: &str) -> String {
    let url = decode_uri(url).unwrap_or_else(|| url.to_string());
    let name: String = url.rsplit('/').next().unwrap_or("").chars().filter(|c| !c.is_ascii_digit()).collect();
    let find = |r: &str| regex_lite::Regex::new(r).unwrap();
    let name = find(".gif$").replace(&name, "").into_owned();
    let mut name = find(r"[,\-_ ]+").split(&name).take(20).collect::<Vec<_>>().join(" ");
    if let Some((cut, _)) = name.char_indices().nth(300) { name.replace_range(cut.., "..."); }
    if name.is_empty() { "GIF".into() } else { format!("GIF - {name}") }
}

/// JavaScript's `decodeURI`: leaves what separates parts of an address encoded; `None` where it throws.
fn decode_uri(url: &str) -> Option<String> {
    let mut out = Vec::with_capacity(url.len());
    let mut rest = url.as_bytes();
    while let [first, after @ ..] = rest {
        if *first != b'%' { out.push(*first); rest = after; continue; }
        let hex = std::str::from_utf8(after.get(..2)?).ok().filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let byte = u8::from_str_radix(hex, 16).ok()?;
        if b";/?:@&=+$,#".contains(&byte) { out.extend(&rest[..3]); } else { out.push(byte); }
        rest = &after[2..];
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_comes_from_the_address() {
        for (url, text) in [
            ("https://tenor.com/view/happy-dance-gif-12345678", "GIF - happy dance gif "),
            ("https://example.com/a/Funny_cat,,jumps2.gif", "GIF - Funny cat jumps"),
            ("https://example.com/a/caf%C3%A9%20au%2Flait.gif", "GIF - café au%Flait"),
            // Not an address JavaScript decodes: as it stands.
            ("https://example.com/a/50%-off.gif", "GIF - % off"),
            ("https://example.com/12345", "GIF"),
            ("https://example.com/", "GIF"),
            ("", "GIF"),
        ] { assert_eq!(alt(url), text, "{url}"); }
    }

    #[test]
    fn twenty_words_and_300_letters() {
        assert_eq!(alt(&vec!["w"; 30].join("-")), format!("GIF - {}", vec!["w"; 20].join(" ")));
        assert_eq!(alt(&"é".repeat(301)), format!("GIF - {}...", "é".repeat(300)));
        assert_eq!(alt(&"é".repeat(300)), format!("GIF - {}", "é".repeat(300)));
    }
}
