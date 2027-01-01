//! FakeNitro's "transform emojis" and "transform stickers" (Vencord's `transformAst`,
//! `transformLink`, `getStickerContentItems`, `shouldIgnoreEmbed`): a message that is a link
//! to an emoji's or a sticker's picture is drawn as that emoji or sticker. Only how it is
//! drawn changes: the message's text stays what was sent.
//!
//! Vencord changes the parsed message. Vinny hands Discord's own parser a rewritten text
//! instead ([`transform_text`]): an emoji link becomes `<:name:id>` (`<a:name:id>` when
//! animated), so Discord builds its own emoji from it, big when it is alone, as for a real
//! one. A sticker link is taken out of the text only when the sticker is drawn instead.
//!
//! Vencord's rules, kept here:
//! - Without "transform compound sentence", only a message that is nothing but the link (a
//!   bare link, `<link>`, or `[text](link)`); with it, every link, wherever it is.
//! - An emoji link: `/emojis/{id}.png|webp|gif` anywhere in it. Animated: `.gif`, or
//!   `animated=true`. Its name: `name=` in the link, else "FakeNitroEmoji".
//! - A sticker link: `/stickers/{id}.` anywhere in it.
//! - The image embed of a transformed link isn't drawn ([`hides_embed`]).

/// Which transforms are on (FakeNitro's `transformEmojis`, `transformStickers`,
/// `transformCompoundSentence`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transforms { pub emojis: bool, pub stickers: bool, pub compound: bool }

impl Transforms {
    pub fn any(self) -> bool { self.emojis || self.stickers }
    /// As one byte, for a hook: 1 emojis, 2 stickers, 4 compound.
    pub fn bits(self) -> u8 { self.emojis as u8 | (self.stickers as u8) << 1 | (self.compound as u8) << 2 }
    pub fn from_bits(b: u8) -> Self { Self { emojis: b & 1 != 0, stickers: b & 2 != 0, compound: b & 4 != 0 } }
}

/// A link in a message's text: where it is (bytes), and its target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link<'a> { pub start: usize, pub end: usize, pub url: &'a str }

/// The emoji a link shows: (id, name, animated). Vencord's `fakeNitroEmojiRegex`
/// (`/\/emojis\/(\d+?)\.(png|webp|gif)/`) and `transformLink`.
pub fn emoji_link(url: &str) -> Option<(u64, String, bool)> {
    let mut from = 0;
    while let Some(at) = url[from..].find("/emojis/") {
        let rest = &url[from + at + 8..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && let Some(ext) = rest[digits..].strip_prefix('.') {
            let ext = ["png", "webp", "gif"].into_iter().find(|e| ext.starts_with(e));
            if let (Some(ext), Ok(id)) = (ext, rest[..digits].parse::<u64>()) {
                let name = param(url, "name").filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
                let animated = ext == "gif" || param(url, "animated").as_deref() == Some("true");
                return Some((id, name.unwrap_or_else(|| "FakeNitroEmoji".into()), animated));
            }
        }
        from += at + 8;
    }
    None
}

/// The sticker a link shows. Vencord's `fakeNitroStickerRegex` (`/\/stickers\/(\d+?)\./`).
pub fn sticker_link(url: &str) -> Option<u64> {
    let mut from = 0;
    while let Some(at) = url[from..].find("/stickers/") {
        let rest = &url[from + at + 10..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && rest[digits..].starts_with('.') { return rest[..digits].parse().ok(); }
        from += at + 10;
    }
    None
}

/// A query parameter of a link, decoded as a browser's `URLSearchParams` does.
fn param(url: &str, key: &str) -> Option<String> {
    let query = url.split_once('?')?.1.split('#').next()?;
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (decode(k) == key).then(|| decode(v))
    })
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if let Some(h) = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) => {
                out.push(h);
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The links in a text, outside code (`` `code` `` and ``` blocks ```): `[text](link)`,
/// `<link>` and bare links. Discord's markdown in short: what its parser makes a link node.
pub fn links(text: &str) -> Vec<Link<'_>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        // Code: a run of backticks up to the same run again.
        if b[i] == b'`' {
            let run = b[i..].iter().take_while(|&&c| c == b'`').count();
            let fence = &text[i..i + run];
            match text[i + run..].find(fence) {
                Some(close) => { i += run + close + run; continue; }
                None => { i += run; continue; }
            }
        }
        if b[i] == b'\\' { i += 1 + text[i + 1..].chars().next().map_or(0, char::len_utf8); continue; }
        // [text](link)
        if b[i] == b'[' && let Some(close) = text[i + 1..].find("](") {
            let label_end = i + 1 + close;
            let target = label_end + 2;
            if close > 0 && !text[i + 1..label_end].contains('\n') && starts_with_http(&text[target..]) {
                if let Some(paren) = text[target..].find(')') {
                    let url = &text[target..target + paren];
                    if !url.contains(char::is_whitespace) {
                        out.push(Link { start: i, end: target + paren + 1, url });
                        i = target + paren + 1;
                        continue;
                    }
                }
            }
        }
        // <link>
        if b[i] == b'<' && starts_with_http(&text[i + 1..]) && let Some(close) = text[i + 1..].find('>') {
            let url = &text[i + 1..i + 1 + close];
            if !url.contains(char::is_whitespace) {
                out.push(Link { start: i, end: i + 2 + close, url });
                i += 2 + close;
                continue;
            }
        }
        // A bare link, at a word's start.
        if starts_with_http(&text[i..]) && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let len = text[i..].find(|c: char| c.is_whitespace() || c == '<').unwrap_or(text.len() - i);
            out.push(Link { start: i, end: i + len, url: &text[i..i + len] });
            i += len;
            continue;
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

fn starts_with_http(s: &str) -> bool { s.starts_with("https://") || s.starts_with("http://") }

/// The links Vencord would transform: every link with "compound sentence" on; otherwise
/// only a message that is nothing but one link.
pub fn transformable(text: &str, t: Transforms) -> Vec<Link<'_>> {
    let all = links(text);
    if t.compound { return all; }
    let trimmed = (text.len() - text.trim_start().len(), text.trim_end().len());
    match all.as_slice() {
        [one] if one.start == trimmed.0 && one.end == trimmed.1 => all,
        _ => vec![],
    }
}

/// The text Discord's parser gets instead, if anything changes: each emoji link Vencord
/// would transform becomes `<:name:id>`, and each sticker link (or link to a GIF a sticker was
/// sent as) whose sticker is in `drawn` (stickers drawn instead, [`sticker_items`]) is taken out
/// (Vencord's `transformLink` with `getStickerId`).
pub fn transform_text(text: &str, t: Transforms, drawn: &[u64]) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut changed = false;
    for l in transformable(text, t) {
        let with = if t.stickers && sticker_link(l.url).or_else(|| gif_sticker_id(l.url)).is_some_and(|id| drawn.contains(&id)) {
            Some(String::new())
        } else if t.emojis && let Some((id, name, animated)) = emoji_link(l.url) {
            Some(format!("<{}:{name}:{id}>", if animated { "a" } else { "" }))
        } else { None };
        if let Some(with) = with {
            out.push_str(&text[last..l.start]);
            out.push_str(&with);
            last = l.end;
            changed = true;
        }
    }
    if !changed { return None; }
    out.push_str(&text[last..]);
    Some(out)
}

/// The sticker id in a link to a GIF a sticker was sent as (Vencord's
/// `fakeNitroGifStickerRegex`, `/\/attachments\/\d+?\/\d+?\/(\d+?)\.gif/`). Vencord counts it
/// only when Discord knows that sticker.
pub fn gif_sticker_id(url: &str) -> Option<u64> {
    let mut from = 0;
    while let Some(at) = url[from..].find("/attachments/") {
        let rest = &url[from + at + 13..];
        let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
        let a = digits(rest);
        if a > 0 && let Some(rest) = rest[a..].strip_prefix('/') {
            let b = digits(rest);
            if b > 0 && let Some(rest) = rest[b..].strip_prefix('/') {
                let c = digits(rest);
                if c > 0 && rest[c..].starts_with(".gif") { return rest[..c].parse().ok(); }
            }
        }
        from += at + 13;
    }
    None
}

/// The link in the first `[text](link)` of `s`, as Vencord's `hyperLinkRegex`
/// (`/\[.+?\]\((https?:\/\/.+?)\)/`) finds it: neither part crosses a line.
fn hyperlink_in(s: &str) -> Option<&str> {
    for (i, _) in s.match_indices('[') {
        for (j, _) in s[i + 1..].match_indices("](").map(|(j, m)| (i + 1 + j, m)) {
            if j == i + 1 { continue; }
            if s[i + 1..j].contains(is_line_end) { break; }
            let target = j + 2;
            let scheme = ["https://", "http://"].into_iter().find(|p| s[target..].starts_with(p));
            let Some(scheme) = scheme else { continue };
            let after = target + scheme.len();
            // At least one character, then the first `)`, with no line end before it.
            let Some(first) = s[after..].chars().next() else { continue };
            if is_line_end(first) { continue; }
            if let Some(close) = s[after + first.len_utf8()..].find(')') {
                let end = after + first.len_utf8() + close;
                if !s[after..end].contains(is_line_end) { return Some(&s[target..end]); }
            }
        }
    }
    None
}

/// The whole text is one `[text](link)` (Vencord's `hyperLinkOnlyRegex`).
fn hyperlink_only(s: &str) -> bool {
    let (Some(inner), true) = (s.strip_prefix('['), s.ends_with(')')) else { return false };
    let inner = &inner[..inner.len() - 1];
    inner.match_indices("](").any(|(j, _)| {
        let (label, target) = (&inner[..j], &inner[j + 2..]);
        let scheme = ["https://", "http://"].into_iter().find(|p| target.starts_with(p));
        !label.is_empty() && !label.contains(is_line_end)
            && scheme.is_some_and(|p| target.len() > p.len() && !target.contains(is_line_end))
    })
}

/// JavaScript's `.` doesn't match these.
fn is_line_end(c: char) -> bool { matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') }

/// An embed Discord would draw under the message isn't drawn: Vencord's `shouldIgnoreEmbed`.
/// `kind` and `url` are the embed's, `content` the message's text; `known_sticker` says
/// whether Discord knows a sticker (for a GIF a sticker was sent as).
pub fn hides_embed(content: &str, kind: &str, url: &str, t: Transforms, known_sticker: impl Fn(u64) -> bool) -> bool {
    // JavaScript's `content.split(/\s/)`: every whitespace character splits.
    let items: Vec<&str> = content.split(char::is_whitespace).collect();
    let only = hyperlink_only(content);
    if items.len() > 1 && !t.compound && !only { return false; }
    if kind != "image" || url.is_empty() { return false; }
    if !t.compound && !only && !items.iter().any(|i| *i == url || hyperlink_in(i) == Some(url)) { return false; }
    if t.emojis && emoji_link(url).is_some() { return true; }
    t.stickers && (sticker_link(url).is_some() || gif_sticker_id(url).is_some_and(known_sticker))
}

/// A sticker a message's link shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSticker {
    pub id: u64,
    /// The link's `name=` (a sticker link's; Vencord's fallback when the store has no name).
    pub name: Option<String>,
    /// A link to a GIF a sticker was sent as: drawn with the store's name and format.
    pub gif: bool,
}

/// The stickers a message's links show, in order, one per link as Vencord pushes them (its
/// `getStickerContentItems` + `getFakeSticker`, for links): a sticker link, or a link to a GIF a
/// sticker was sent as whose sticker Discord knows (`known_gif`, Vencord's `getGifSticker`).
pub fn sticker_items(text: &str, t: Transforms, known_gif: impl Fn(u64) -> bool) -> Vec<LinkSticker> {
    if !t.stickers { return vec![]; }
    let mut out: Vec<LinkSticker> = Vec::new();
    for l in transformable(text, t) {
        // A link in <> has its embed suppressed: Vencord keeps it a link.
        if text[l.start..].starts_with('<') { continue; }
        if let Some(id) = sticker_link(l.url) {
            out.push(LinkSticker { id, name: param(l.url, "name"), gif: false });
        } else if let Some(id) = gif_sticker_id(l.url).filter(|id| known_gif(*id)) {
            out.push(LinkSticker { id, name: None, gif: true });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Transforms = Transforms { emojis: true, stickers: true, compound: false };
    const ALL: Transforms = Transforms { emojis: true, stickers: true, compound: true };
    const EMOJI: &str = "https://cdn.discordapp.com/emojis/200.webp?size=48&quality=lossless&name=there&lossless=true";
    const GIF: &str = "https://cdn.discordapp.com/emojis/201.gif?size=48&name=dance";
    const STICKER: &str = "https://media.discordapp.net/stickers/300.png?size=160&name=weird+face&lossless=true";

    #[test]
    fn a_backslash_skips_one_whole_character() {
        for c in ["é", "😀", "مر", "a"] {
            let text = format!("\\{c} {EMOJI}");
            assert_eq!(links(&text).iter().map(|l| l.url).collect::<Vec<_>>(), [EMOJI], "{c}");
        }
        assert!(links("\\").is_empty());
    }

    #[test]
    fn an_emoji_link_alone_is_drawn_as_the_emoji() {
        assert_eq!(transform_text(EMOJI, ON, &[]).as_deref(), Some("<:there:200>"));
        assert_eq!(transform_text(&format!("[there]({EMOJI})"), ON, &[]).as_deref(), Some("<:there:200>"), "FakeNitro's hyperlink");
        assert_eq!(transform_text(&format!("[:there: there]({EMOJI})"), ON, &[]).as_deref(), Some("<:there:200>"), "any hyperlink text");
        assert_eq!(transform_text(&format!("  {EMOJI}\n"), ON, &[]).as_deref(), Some("  <:there:200>\n"));
        assert_eq!(transform_text(&format!("<{EMOJI}>"), ON, &[]).as_deref(), Some("<:there:200>"), "a link in <> is a link too");
        assert_eq!(transform_text(GIF, ON, &[]).as_deref(), Some("<a:dance:201>"), ".gif is animated");
        assert_eq!(transform_text("https://cdn.discordapp.com/emojis/202.webp?animated=true&name=spin", ON, &[]).as_deref(), Some("<a:spin:202>"));
        assert_eq!(transform_text("https://cdn.discordapp.com/emojis/203.png", ON, &[]).as_deref(), Some("<:FakeNitroEmoji:203>"), "no name");
        assert_eq!(transform_text("https://cdn.discordapp.com/emojis/203.png?name=a%20b", ON, &[]).as_deref(), Some("<:FakeNitroEmoji:203>"), "a name Discord's parser can't take");
        assert_eq!(transform_text("https://example.com/x/emojis/204.webp", ON, &[]).as_deref(), Some("<:FakeNitroEmoji:204>"), "Vencord's regex doesn't look at the host");
    }

    #[test]
    fn without_compound_sentences_only_a_lone_link() {
        assert_eq!(transform_text(&format!("look {EMOJI}"), ON, &[]), None);
        assert_eq!(transform_text(&format!("{EMOJI} {GIF}"), ON, &[]), None, "two links are two items");
        assert_eq!(transform_text(&format!("look [there]({EMOJI}) here"), ON, &[]), None);
        assert_eq!(transform_text(&format!("look [there]({EMOJI}) and {GIF}"), ALL, &[]).as_deref(), Some("look <:there:200> and <a:dance:201>"));
        assert_eq!(transform_text(&format!("`{EMOJI}` {GIF}"), ALL, &[]).as_deref(), Some(&*format!("`{EMOJI}` <a:dance:201>")), "never in code");
        assert_eq!(transform_text(&format!("```\n{EMOJI}\n```"), ALL, &[]), None);
    }

    #[test]
    fn other_links_and_switches() {
        assert_eq!(transform_text("https://example.com/a.png", ON, &[]), None);
        assert_eq!(transform_text("https://cdn.discordapp.com/emojis/abc.webp", ON, &[]), None);
        assert_eq!(transform_text("https://cdn.discordapp.com/emojis/205.jpg", ON, &[]), None, "only png, webp, gif");
        assert_eq!(transform_text(EMOJI, Transforms { emojis: false, ..ON }, &[]), None);
        assert_eq!(transform_text("plain text", ALL, &[]), None);
    }

    #[test]
    fn a_sticker_link_goes_only_when_the_sticker_is_drawn() {
        assert_eq!(transform_text(STICKER, ON, &[]), None, "not drawn: the link stays, or the message would be blank");
        assert_eq!(transform_text(STICKER, ON, &[300]).as_deref(), Some(""));
        assert_eq!(transform_text(&format!("[weird face]({STICKER})"), ON, &[300]).as_deref(), Some(""));
        assert_eq!(transform_text(STICKER, Transforms { stickers: false, ..ON }, &[300]), None);
        let weird = LinkSticker { id: 300, name: Some("weird face".into()), gif: false };
        let none = |_| false;
        assert_eq!(sticker_items(STICKER, ON, none), [weird.clone()]);
        assert_eq!(sticker_items(&format!("<{STICKER}>"), ON, none), [], "a link in <> stays a link");
        assert_eq!(sticker_items(&format!("hi {STICKER}"), ON, none), [], "a sentence, without compound");
        assert_eq!(sticker_items(&format!("hi {STICKER} {STICKER}"), ALL, none), [weird.clone(), weird.clone()], "one per link, as Vencord");
        assert_eq!(sticker_items(STICKER, Transforms { stickers: false, ..ON }, none), []);
    }

    #[test]
    fn the_embed_of_a_transformed_link_isnt_drawn() {
        let none = |_| false;
        assert!(hides_embed(EMOJI, "image", EMOJI, ON, none));
        assert!(hides_embed(&format!("[there]({EMOJI})"), "image", EMOJI, ON, none), "FakeNitro's hyperlink");
        assert!(!hides_embed(EMOJI, "rich", EMOJI, ON, none), "only image embeds");
        assert!(!hides_embed(EMOJI, "image", EMOJI, Transforms { emojis: false, ..ON }, none));
        assert!(!hides_embed(EMOJI, "image", "https://example.com/a.png", ON, none), "another picture");
        assert!(!hides_embed(&format!("look {EMOJI}"), "image", EMOJI, ON, none), "a sentence, without compound");
        assert!(hides_embed(&format!("look {EMOJI}"), "image", EMOJI, ALL, none));
        assert!(!hides_embed(&format!("{EMOJI} "), "image", EMOJI, ON, none), "Vencord splits on each space: two items");
        assert!(!hides_embed(&format!("<{EMOJI}>"), "image", EMOJI, ON, none), "Vencord compares the item itself");
        assert!(hides_embed(&format!("[a b c]({EMOJI})"), "image", EMOJI, ON, none), "one hyperlink with spaces in its text");
        assert!(!hides_embed(&format!("[a b]({EMOJI}) x"), "image", EMOJI, ON, none));
        assert!(!hides_embed("", "image", "", ON, none));
        // Stickers: links, and a GIF a sticker was sent as when Discord knows the sticker.
        assert!(hides_embed(STICKER, "image", STICKER, ON, none));
        assert!(!hides_embed(STICKER, "image", STICKER, Transforms { stickers: false, ..ON }, none));
        let gif = "https://cdn.discordapp.com/attachments/1/2/300.gif";
        assert_eq!(gif_sticker_id(gif), Some(300));
        assert_eq!(gif_sticker_id("https://cdn.discordapp.com/attachments/1/2/x.gif"), None);
        assert!(!hides_embed(gif, "image", gif, ON, none), "an unknown sticker");
        assert!(hides_embed(gif, "image", gif, ON, |id| id == 300));
    }

    #[test]
    fn a_link_to_a_gif_sticker_is_drawn_as_its_sticker_when_discord_knows_it() {
        let gif = "https://cdn.discordapp.com/attachments/1/2/300.gif?ex=1&is=2";
        let known = |id| id == 300;
        assert_eq!(sticker_items(gif, ON, known), [LinkSticker { id: 300, name: None, gif: true }]);
        assert_eq!(sticker_items(gif, ON, |_| false), [], "Vencord's getGifSticker: only a sticker the store knows");
        assert_eq!(sticker_items(&format!("<{gif}>"), ON, known), [], "a link in <> stays a link");
        assert_eq!(sticker_items("https://cdn.discordapp.com/attachments/1/2/cat.gif", ON, |_| true), [], "not a sticker's file name");
        assert_eq!(transform_text(gif, ON, &[300]).as_deref(), Some(""), "the link goes once its sticker is drawn");
        assert_eq!(transform_text(gif, ON, &[]), None, "else it stays");
    }

    #[test]
    fn hyperlinks_as_vencords_regexes_match_them() {
        assert_eq!(hyperlink_in("[a](https://b.c)"), Some("https://b.c"));
        assert_eq!(hyperlink_in("x[a](https://b.c))y"), Some("https://b.c"), "the first )");
        assert_eq!(hyperlink_in("[a](ftp://b.c)"), None);
        assert_eq!(hyperlink_in("[](https://b.c)"), None, "the text can't be empty");
        assert_eq!(hyperlink_in("[a](https://)"), None, "nor the rest of the link");
        assert_eq!(hyperlink_in("[a]](https://b.c)"), Some("https://b.c"), "] in the text");
        assert!(hyperlink_only("[a b](https://b.c)"));
        assert!(hyperlink_only("[a](https://b.c(d))"), "anchored at the end, the link may hold )");
        assert!(!hyperlink_only("[a](https://b.c) "));
        assert!(!hyperlink_only("[a\nb](https://b.c)"));
    }

    #[test]
    fn links_are_found_as_discord_marks_them() {
        let t = "a [x](https://a.b/c) <https://d.e> https://f.g/h\\ i`https://no.pe`";
        let urls: Vec<&str> = links(t).iter().map(|l| l.url).collect();
        assert_eq!(urls, ["https://a.b/c", "https://d.e", "https://f.g/h\\"]);
        assert_eq!(links("[](https://a.b)").len(), 1, "an empty label isn't a hyperlink; the link in it is bare");
        assert!(links("xhttps://a.b").is_empty(), "not at a word's start");
        assert_eq!(links("é https://a.b ü").len(), 1, "multibyte text around it");
        assert_eq!(Transforms::from_bits(ALL.bits()), ALL);
        assert_eq!(Transforms::from_bits(ON.bits()), ON);
    }
}
