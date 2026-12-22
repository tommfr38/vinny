//! FakeNitro (port of Vencord's emoji and sticker parts). An emoji you can't use (one from
//! another server without Nitro or without "Use External Emoji", an animated one without Nitro,
//! an unavailable one) is sent as a link to its picture, which Discord shows as the emoji. This
//! runs on new messages and on edits, as in Vencord. A server sticker you can't send goes the
//! same way: the picker offers every sticker, a picked one waits above the box, and on Enter
//! the message carries a link to the sticker's picture in its place (new messages only, as in
//! Vencord, which looks at the first sticker only).
//!
//! "Transform emojis/stickers" (a link to an emoji's or sticker's picture drawn as that emoji or
//! sticker) is [`crate::plugins::link_transform`]: Vencord's rules here, Discord's side in the
//! loader (`link_transform.rs` for the text and pictures, `link_stickers.rs` adds the stickers
//! to Discord's cached message, once; `vault/Research/FakeNitro Transform.md`).
//! Someone else's GIF sticker attachment (`getGifSticker`, `filterAttachments`) is drawn as its
//! sticker when Discord's sticker store knows it; one of yours stays a GIF (see `link_stickers.rs`).
//! Not ported: the stream quality (Discord's
//! stream settings, which no hook gives). Vencord's two "Hold on!" popups are asked as [`Verdict::Ask`]: before a
//! link you can't embed ([`EMBED_QUESTION`], unless "Disable embed permission check" is on), and
//! for an animated sticker you can't attach as a file ([`ATTACH_QUESTION`]).
//!
//! Who has the emoji or sticker, whether you have Nitro and what you may do in the channel is
//! Discord's own knowledge at that moment ([`Clock::emoji`], [`Clock::sticker`], see
//! `Research/Message Send` and `Research/FakeNitro Stickers Send`). What Discord doesn't know
//! stays as it is: a text without facts, an emoji or sticker without one.

use serde_json::Value;

use crate::core::{Category, Clock, Config, Ctx, EmojiFact, EmojiFacts, Level, Opt, OptKind, Plugin, Question, StickerFact, StickerFacts, StickerGif, Verdict};
use crate::plugins::link_transform::Transforms;
use crate::plugins::unindent::is_js_space;

const DEFAULT_EMOJI_SIZE: u64 = 48;
/// Vencord's `mediaSizes`.
const SIZES: &[(&str, &str)] = &[("16", "16px"), ("32", "32px"), ("48", "48px"), ("56", "56px"), ("64", "64px"), ("96", "96px"), ("128", "128px"), ("160", "160px"), ("256", "256px"), ("512", "512px"), ("1024", "1024px")];

/// Vencord's `canUseEmote(emoji, channelId)`.
fn can_use(e: &EmojiFact, facts: &EmojiFacts) -> bool {
    if !e.available || e.no_subscription { return false; }
    let this_server = facts.server == Some(e.server);
    let usable_twitch_sub = e.managed && e.my_role;
    if facts.nitro || usable_twitch_sub { this_server || facts.external } else { !e.animated && this_server }
}

// ------------------------------------------------------------------ text

/// A custom emoji in message text: `<:name:id>` or `<a:name:id>`.
#[derive(Debug, PartialEq, Eq)]
pub struct Emoji<'a> { pub animated: bool, pub name: &'a str, pub id: u64, pub start: usize, pub end: usize }

pub fn emojis(text: &str) -> Vec<Emoji<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find('<').map(|i| i + from) {
        from = i + 1;
        let rest = &text[i + 1..];
        let (animated, body) = match rest.strip_prefix("a:") { Some(b) => (true, b), None => match rest.strip_prefix(':') { Some(b) => (false, b), None => continue } };
        let Some(end) = body.find('>') else { continue };
        let Some((name, id)) = body[..end].split_once(':') else { continue };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { continue }
        let Ok(id) = id.parse() else { continue };
        let total = i + 1 + (rest.len() - body.len()) + end + 1;
        out.push(Emoji { animated, name, id, start: i, end: total });
        from = total;
    }
    out
}

/// Vencord's `/(?<!\\)<a?:(?:\w+):(\d+)>/ig`: (start, end, id) of each match, `a` in any case.
fn tokens(text: &str) -> Vec<(usize, usize, u64, &str)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' && !(i > 0 && b[i - 1] == b'\\') {
            let mut j = i + 1;
            if b.get(j).is_some_and(|c| c.eq_ignore_ascii_case(&b'a')) && b.get(j + 1) == Some(&b':') { j += 1; }
            if b.get(j) == Some(&b':') {
                let name_start = j + 1;
                let name_len = b[name_start..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
                let colon = name_start + name_len;
                if name_len > 0 && b.get(colon) == Some(&b':') {
                    let digits = b[colon + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
                    if digits > 0 && b.get(colon + 1 + digits) == Some(&b'>') {
                        let end = colon + 2 + digits;
                        // An id too long for a number isn't one Discord has.
                        if let Ok(emoji_id) = text[colon + 1..colon + 1 + digits].parse() { out.push((i, end, emoji_id, &text[name_start..colon])); }
                        i = end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// The custom emoji in `text`, each once: the ones to ask Discord about.
pub fn emoji_ids(text: &str) -> Vec<u64> {
    let mut ids: Vec<u64> = tokens(text).into_iter().map(|(_, _, id, _)| id).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// `getWordBoundary(origStr, offset)`, for the character before (`before`) or after: a space
/// when there is a character that isn't white space.
fn boundary(c: Option<char>) -> &'static str { if c.is_none_or(is_js_space) { "" } else { " " } }

/// `[text](url)` or the bare url, for an emoji you can't use.
fn link_for(e: &EmojiFact, size: u64, cfg: &Config) -> String {
    // `IconUtils.getEmojiURL`, then `size`, `name` and `lossless` set on it.
    let url = format!("https://cdn.discordapp.com/emojis/{}.{}?size={size}&quality=lossless&name={}&lossless=true", e.id, if e.animated { "gif" } else { "webp" }, e.name);
    if cfg.bool("useHyperLinks") { format!("[{}]({url})", cfg.str("hyperLinkText").replace("{{NAME}}", &e.name)) } else { url }
}

fn emoji_size(cfg: &Config) -> u64 {
    let n = match cfg.get("emojiSize") { Some(Value::String(s)) => s.parse().unwrap_or(f64::NAN), Some(v) => v.as_f64().unwrap_or(f64::NAN), None => f64::NAN };
    // An old Vinny kept a free number here; Vencord offers these sizes.
    if SIZES.iter().any(|(v, _)| v.parse::<f64>() == Ok(n)) { n as u64 } else { DEFAULT_EMOJI_SIZE }
}

// ------------------------------------------------------------------ stickers

const DEFAULT_STICKER_SIZE: u32 = 160;
/// Discord's sticker `format_type`s that Vencord tells apart.
pub const APNG: u8 = 2;
pub const GIF: u8 = 4;

/// Vencord's `canUseStickers && hasExternalStickerPerms(channelId)`, then its test for leaving a
/// sticker alone: available, and yours to use here (Nitro or Nitro Basic, `premiumType > 1`,
/// with "Use External Stickers") or from this server.
fn can_use_sticker(s: &StickerFact, facts: &StickerFacts) -> bool {
    let can_use_stickers = facts.premium > 1 && facts.external;
    s.available && (can_use_stickers || (s.server.is_some() && s.server == facts.server))
}

fn sticker_size(cfg: &Config) -> u32 {
    let n = match cfg.get("stickerSize") { Some(Value::String(s)) => s.parse().unwrap_or(f64::NAN), Some(v) => v.as_f64().unwrap_or(f64::NAN), None => f64::NAN };
    if SIZES.iter().any(|(v, _)| v.parse::<f64>() == Ok(n)) { n as u32 } else { DEFAULT_STICKER_SIZE }
}

/// `URLSearchParams`' serialisation of a value (application/x-www-form-urlencoded): space is `+`,
/// letters, digits and `*-._` stay, every other UTF-8 byte is `%XX`.
fn form_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        match b {
            b' ' => out.push('+'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// JavaScript's `text.replaceAll(pattern, replacement)` with a string replacement: `$$`, `$&`,
/// `` $` `` and `$'` in the replacement are expanded (a sticker name may hold them), anything
/// else after `$` stays as written.
fn js_replace_all(text: &str, pattern: &str, replacement: &str) -> String {
    if pattern.is_empty() { return text.to_string(); }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in text.match_indices(pattern) {
        out.push_str(&text[last..at]);
        let mut chars = replacement.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '$' { out.push(c); continue; }
            match chars.peek() {
                Some('$') => { chars.next(); out.push('$'); }
                Some('&') => { chars.next(); out.push_str(pattern); }
                Some('`') => { chars.next(); out.push_str(&text[..at]); }
                Some('\'') => { chars.next(); out.push_str(&text[at + pattern.len()..]); }
                _ => out.push('$'),
            }
        }
        last = at + pattern.len();
    }
    out.push_str(&text[last..]);
    out
}

/// `getStickerLink(sticker)` with `name` and `lossless` set on it: Discord's media proxy, `.gif`
/// for a GIF sticker and `.png` for every other kind.
fn sticker_url(s: &StickerFact, cfg: &Config) -> String {
    format!("https://media.discordapp.net/stickers/{}.{}?size={}&name={}&lossless=true", s.id, if s.format == GIF { "gif" } else { "png" }, sticker_size(cfg), form_encode(&s.name))
}

/// What becomes of the message's sticker (Vencord's listener, sticker part).
#[derive(Debug, PartialEq, Eq)]
pub enum StickerPlan {
    /// Sent as Discord has it.
    Keep,
    /// The sticker comes out of the message, and the text becomes this (a link added).
    Link(String),
    /// The sticker comes out of the message, and a GIF made from the animated sticker
    /// ([`StickerGif::url`]) goes with it as a file named `<id>.gif`. The text stays.
    Gif(StickerGif),
    /// Animated, and you may not attach files here: Vencord says so ("Hold on!", OK only) and
    /// nothing is sent.
    NoAttachPermission,
}

/// The sticker part of Vencord's pre-send listener for a message with `text` and the sticker in `facts`.
pub fn sticker_plan(text: &str, facts: &StickerFacts, cfg: &Config) -> StickerPlan {
    let s = &facts.sticker;
    // "Discord Stickers are now free yayyy!! :D"
    if !cfg.bool("enableStickerBypass") || s.standard || can_use_sticker(s, facts) { return StickerPlan::Keep; }
    if s.format == APNG {
        if !facts.attach { return StickerPlan::NoAttachPermission; }
        return StickerPlan::Gif(StickerGif { id: s.id, size: sticker_size(cfg) });
    }
    let url = sticker_url(s, cfg);
    let link = if cfg.bool("useHyperLinks") { format!("[{}]({url})", js_replace_all(cfg.str("hyperLinkText"), "{{NAME}}", &s.name)) } else { url };
    StickerPlan::Link(format!("{text}{}{link}", boundary(text.chars().next_back())))
}

/// What the plugin makes of a text.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Keep,
    Replace(String),
    /// The sticker comes out of the message, and the text becomes this.
    WithoutSticker(String),
    /// The sticker comes out of the message, the text becomes this, and the animated sticker
    /// goes as a GIF file.
    WithStickerGif(String, StickerGif),
    /// Vencord asks first ([`EMBED_QUESTION`]: no permission to embed links); "Send Anyway"
    /// sends it again without this check.
    NoEmbedPermission,
    /// Vencord says why ([`ATTACH_QUESTION`]: an animated sticker and no permission to attach
    /// files) and sends nothing, whatever is pressed.
    NoAttachPermission,
}

/// Vencord's `CannotEmbedNoticeModal`, for sends and edits alike.
pub const EMBED_QUESTION: Question = Question {
    title: "Hold on!",
    subtitle: Some("You are trying to send/edit a message that contains a FakeNitro emoji or sticker, however you do not have permissions to embed links in the current channel. Are you sure you want to send this message? Your FakeNitro items will appear as a link only."),
    body: None,
    confirm: "Send Anyway",
    cancel: "Cancel",
    critical: true,
    dont_show_again: Some("disableEmbedPermissionCheck"),
    resend: true,
    by: "",
};

/// Vencord's notice for an animated sticker in a channel where you can't attach files: its
/// `ConfirmModal` with `confirmText="OK"`, `variant="primary"` (so Cancel too, the default).
pub const ATTACH_QUESTION: Question = Question {
    title: "Hold on!",
    subtitle: None,
    body: Some("You cannot send this message because it contains an animated FakeNitro sticker, and you do not have permissions to attach files in the current channel. Please remove the sticker to proceed."),
    confirm: "OK",
    cancel: "Cancel",
    critical: false,
    dont_show_again: None,
    resend: false,
    by: "",
};

// ------------------------------------------------------------------ the plugin

pub struct FakeNitro;

impl FakeNitro {
    /// Vencord's pre-send listener: the sticker part first, then the emoji part on what the text
    /// has become, then one "Hold on!" check for both. An emoji Discord doesn't have isn't touched
    /// (it isn't in Vencord's `validNonShortcutEmojis`), nor is a sticker it doesn't have.
    /// `confirmed`: the user pressed "Send Anyway" on [`EMBED_QUESTION`] for this message.
    fn on_send(&self, text: &str, emoji: Option<&EmojiFacts>, sticker: Option<&StickerFacts>, confirmed: bool, cfg: &Config) -> Outcome {
        let mut content = text.to_string();
        let (mut bypass, mut unstick, mut gif) = (false, false, None);
        if let Some(facts) = sticker {
            match sticker_plan(text, facts, cfg) {
                StickerPlan::Keep => {}
                StickerPlan::Link(new) => (content, bypass, unstick) = (new, true, true),
                StickerPlan::NoAttachPermission => return Outcome::NoAttachPermission,
                // The text stays, and no "Hold on!" about embeds for it (`hasBypass` isn't set).
                StickerPlan::Gif(g) => gif = Some(g),
            }
        }
        if let Some(facts) = emoji.filter(|_| cfg.bool("enableEmojiBypass")) {
            let size = emoji_size(cfg);
            for (_, _, emoji_id, token_name) in tokens(text) {
                let Some(e) = facts.emoji(emoji_id) else { continue };
                if can_use(e, facts) { continue; }
                bypass = true;
                // The first occurrence of the emoji as Discord writes it, in what has become of the text so far.
                let emoji_string = format!("<{}:{token_name}:{emoji_id}>", if e.animated { "a" } else { "" });
                if let Some(at) = content.find(&emoji_string) {
                    let (before, after) = (content[..at].chars().next_back(), content[at + emoji_string.len()..].chars().next());
                    let link = format!("{}{}{}", boundary(before), link_for(e, size, cfg), boundary(after));
                    content.replace_range(at..at + emoji_string.len(), &link);
                }
            }
        }
        // Both facts read the same channel's permission; whichever the plugin was given.
        let embed = sticker.map(|f| f.embed).or(emoji.map(|f| f.embed)).unwrap_or(true);
        if bypass && !confirmed && !cfg.bool("disableEmbedPermissionCheck") && !embed { return Outcome::NoEmbedPermission; }
        if let Some(g) = gif { Outcome::WithStickerGif(content, g) } else if unstick { Outcome::WithoutSticker(content) } else if content == text { Outcome::Keep } else { Outcome::Replace(content) }
    }

    /// Vencord's pre-edit listener: every emoji token at once, looking at the text as it was.
    fn on_edit(&self, text: &str, facts: Option<&EmojiFacts>, confirmed: bool, cfg: &Config) -> Outcome {
        let Some(facts) = facts.filter(|_| cfg.bool("enableEmojiBypass")) else { return Outcome::Keep };
        let size = emoji_size(cfg);
        let mut out = String::with_capacity(text.len());
        let (mut last, mut bypass) = (0, false);
        for (start, end, emoji_id, _) in tokens(text) {
            let Some(e) = facts.emoji(emoji_id) else { continue };
            if can_use(e, facts) { continue; }
            bypass = true;
            out.push_str(&text[last..start]);
            out.push_str(boundary(text[..start].chars().next_back()));
            out.push_str(&link_for(e, size, cfg));
            out.push_str(boundary(text[end..].chars().next()));
            last = end;
        }
        out.push_str(&text[last..]);
        Self::finish(text, out, bypass, facts, confirmed, cfg)
    }

    fn finish(text: &str, content: String, bypass: bool, facts: &EmojiFacts, confirmed: bool, cfg: &Config) -> Outcome {
        if bypass && !confirmed && !cfg.bool("disableEmbedPermissionCheck") && !facts.embed { return Outcome::NoEmbedPermission; }
        if content == text { Outcome::Keep } else { Outcome::Replace(content) }
    }

    fn confirmed(clock: &Clock) -> bool { clock.confirmed == Some("FakeNitro") }

    fn verdict(o: Outcome) -> Verdict {
        match o {
            Outcome::Keep => Verdict::Keep,
            Outcome::Replace(s) => Verdict::Replace(s),
            Outcome::WithoutSticker(s) => Verdict::WithoutSticker(s),
            Outcome::WithStickerGif(s, g) => Verdict::WithStickerGif(s, g),
            Outcome::NoEmbedPermission => Verdict::Ask(EMBED_QUESTION),
            Outcome::NoAttachPermission => Verdict::Ask(ATTACH_QUESTION),
        }
    }
}

/// The "Connect my Drive" button's key in FakeNitro's settings.
pub const DRIVE_KEY: &str = "googleDrive";

const SEND_TAG: u16 = 100;
const EDIT_TAG: u16 = 101;

impl Plugin for FakeNitro {
    fn name(&self) -> &'static str { "FakeNitro" }
    fn description(&self) -> &'static str { "Allows you to send fake emojis and stickers (also bypasses missing permission to use custom emojis and stickers)" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("fakeNitro") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "enableEmojiBypass", title: "Enable emoji bypass", description: "Allows sending fake emojis (also bypasses missing permission to use custom emojis)", kind: OptKind::Bool(true) },
            Opt { key: "emojiSize", title: "Emoji size", description: "Size of the emojis when sending", kind: OptKind::Select { options: SIZES, default: "48" } },
            Opt { key: "transformEmojis", title: "Transform emojis", description: "Whether to transform fake emojis into real ones", kind: OptKind::Bool(true) },
            Opt { key: "enableStickerBypass", title: "Enable sticker bypass", description: "Allows sending fake stickers (also bypasses missing permission to use stickers)", kind: OptKind::Bool(true) },
            Opt { key: "stickerSize", title: "Sticker size", description: "Size of the stickers when sending", kind: OptKind::Select { options: SIZES, default: "160" } },
            Opt { key: "transformStickers", title: "Transform stickers", description: "Whether to transform fake stickers into real ones", kind: OptKind::Bool(true) },
            Opt { key: "transformCompoundSentence", title: "Transform compound sentence", description: "Whether to transform fake stickers and emojis in compound sentences (sentences with more content than just the fake emoji or sticker link)", kind: OptKind::Bool(false) },
            Opt { key: "useHyperLinks", title: "Use hyperlinks", description: "Whether to use hyperlinks when sending fake emojis and stickers", kind: OptKind::Bool(true) },
            Opt { key: "hyperLinkText", title: "Hyperlink text", description: "What text the hyperlink should use. {{NAME}} will be replaced with the emoji/sticker name.", kind: OptKind::Text("{{NAME}}") },
            Opt { key: "disableEmbedPermissionCheck", title: "Disable embed permission check", description: "Whether to disable the embed permission check when sending fake emojis and stickers", kind: OptKind::Bool(false) },
            // Vinny's own (Vencord has none): a button, drawn and run by the loader's `drive.rs`.
            // It needs none of the options above (D25).
            Opt { key: DRIVE_KEY, title: "Google Drive", description: "Send files over your upload limit through your own Google Drive. Uploads are shared as \"anyone with the link can view\".", kind: OptKind::Action },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let emoji = ctx.config.bool("enableEmojiBypass");
        // Vencord's patches on Discord's emoji checks: role-subscription emoji count as yours
        // whether the bypass is on or not; with it, emoji you can't use are offered in chat.
        // Sending works without.
        if let Err(e) = ctx.unlock_emoji(emoji) { ctx.log(Level::Warn, &format!("the emoji picker shows what Discord allows: {e}")); }
        // Vencord's two sticker patches, and the sticker part of its listener: one switch.
        let mut sticker = ctx.config.bool("enableStickerBypass");
        if sticker && let Err(e) = ctx.sticker_bypass(sticker_size(ctx.config)) {
            ctx.log(Level::Warn, &format!("stickers go as Discord sends them: {e}"));
            sticker = false;
        }
        // Vencord's drawing patches: whatever the bypasses say.
        let t = Transforms { emojis: ctx.config.bool("transformEmojis"), stickers: ctx.config.bool("transformStickers"), compound: ctx.config.bool("transformCompoundSentence") };
        if t.any() && let Err(e) = ctx.transform_links(t) { ctx.log(Level::Warn, &format!("emoji and sticker links are drawn as links: {e}")); }
        // Vencord: with both bypasses off, no listener at all.
        if !emoji && !sticker { return Ok(()); }
        if emoji { ctx.emoji_facts()?; }
        ctx.hook_send(SEND_TAG)?;
        // Vencord also changes the text of an edit (emoji only: an edit has no sticker). A host
        // that can't see edits still gets sends.
        if emoji && let Err(e) = ctx.hook_edit(EDIT_TAG) { ctx.log(Level::Warn, &format!("edits are not changed: {e}")); }
        Ok(())
    }
    // The "Don't show again" box of the embed question sets it while a message waits.
    fn live_option(&self, key: &str) -> bool { key == "disableEmbedPermissionCheck" }
    fn on_send_at(&self, _: u16, text: &str, clock: &Clock, cfg: &Config) -> Verdict { Self::verdict(self.on_send(text, clock.emoji, clock.sticker, Self::confirmed(clock), cfg)) }
    fn on_edit_at(&self, _: u16, text: &str, clock: &Clock, cfg: &Config) -> Verdict { Self::verdict(self.on_edit(text, clock.emoji, Self::confirmed(clock), cfg)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plugin() -> (FakeNitro, Config) {
        let cfg = Config::new(&Plugin::options(&FakeNitro), None);
        (FakeNitro, cfg)
    }
    fn emoji(server: u64, id: u64, name: &str) -> EmojiFact {
        EmojiFact { id, server, name: name.into(), animated: false, available: true, managed: false, my_role: false, no_subscription: false }
    }
    /// Server 1 has `here` (100) and the animated `dance` (101); server 2 has `there` (200),
    /// `gone` (201), which isn't available, and `sub` (202).
    fn facts(nitro: bool, server: Option<u64>, external: bool) -> EmojiFacts {
        EmojiFacts { nitro, server, external, embed: true, emojis: vec![
            emoji(1, 100, "here"), EmojiFact { animated: true, ..emoji(1, 101, "dance") },
            emoji(2, 200, "there"), EmojiFact { available: false, ..emoji(2, 201, "gone") }, emoji(2, 202, "sub"),
        ] }
    }
    fn link(file: &str, name: &str) -> String { format!("[{name}](https://cdn.discordapp.com/emojis/{file}?size=48&quality=lossless&name={name}&lossless=true)") }
    const URL_THERE: &str = "https://cdn.discordapp.com/emojis/200.webp?size=48&quality=lossless&name=there&lossless=true";

    // The send and edit expectations below follow Vencord's `fakeNitro` listeners
    // (src/plugins/fakeNitro/index.tsx), run in node on the same store.

    #[test]
    fn parses_emojis() {
        let t = "hi <:wave:123> and <a:dance:456>! <:bad name:1> <@5>";
        let e = emojis(t);
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].name, e[0].id, e[0].animated, &t[e[0].start..e[0].end]), ("wave", 123, false, "<:wave:123>"));
        assert_eq!((e[1].name, e[1].animated, &t[e[1].start..e[1].end]), ("dance", true, "<a:dance:456>"));
    }

    #[test]
    fn tokens_like_the_edit_regex() {
        let t = "<:a:1> <A:b:2> \\<:c:3> x<:d:4>y <:e f:5> <a:g:> <:h:99999999999999999999999> <:a:1>";
        let found: Vec<_> = tokens(t).into_iter().map(|(s, e, id, n)| (&t[s..e], id, n)).collect();
        assert_eq!(found, vec![("<:a:1>", 1, "a"), ("<A:b:2>", 2, "b"), ("<:d:4>", 4, "d"), ("<:a:1>", 1, "a")]);
        assert_eq!(emoji_ids(t), [1, 2, 4], "what Discord is asked about: the same ones, each once");
        assert!(emoji_ids("no emoji :here: <@5> <#6>").is_empty());
    }

    #[test]
    fn what_isnt_known_stays_as_it_is() {
        let (p, cfg) = plugin();
        for text in ["<a:x:1>", "<:there:200>"] {
            assert_eq!(p.on_send(text, None, None, false, &cfg), Outcome::Keep, "no facts");
            assert_eq!(p.on_edit(text, None, false, &cfg), Outcome::Keep);
        }
        // An emoji Discord has no record of (a server you aren't in) is not touched; neither is an
        // escaped one. Not even where links get no preview: there is nothing to ask about.
        let f = facts(false, Some(1), false);
        for f in [f.clone(), EmojiFacts { embed: false, ..f.clone() }] {
            assert_eq!(p.on_send("<:zzz:999> \\<:there:200>", Some(&f), None, false, &cfg), Outcome::Keep);
            assert_eq!(p.on_edit("<:zzz:999> \\<:there:200>", Some(&f), false, &cfg), Outcome::Keep);
        }
        let mut off = cfg.clone();
        off.set("enableEmojiBypass", Value::Bool(false));
        assert_eq!(p.on_send("<:there:200>", Some(&f), None, false, &off), Outcome::Keep);
        assert_eq!(p.on_edit("<:there:200>", Some(&f), false, &off), Outcome::Keep);
    }

    #[test]
    fn without_nitro_only_this_servers_still_emoji_work() {
        let (p, cfg) = plugin();
        // "Use External Emoji" is no help without Nitro.
        for external in [false, true] {
            let here = facts(false, Some(1), external);
            let send = |t| p.on_send(t, Some(&here), None, false, &cfg);
            assert_eq!(send("yo <:here:100>"), Outcome::Keep, "this server's emoji");
            // Another server's: a link, [name](url), with a space where it touches other text.
            assert_eq!(send("yo<:there:200>!"), Outcome::Replace(format!("yo [there]({URL_THERE}) !")));
            assert_eq!(send("<:there:200>"), Outcome::Replace(format!("[there]({URL_THERE})")));
            // Animated needs Nitro even here.
            assert_eq!(send("<a:dance:101>"), Outcome::Replace(link("101.gif", "dance")));
        }
        // In a DM there is no "this server".
        assert_eq!(p.on_send("<:here:100>", Some(&facts(false, None, true)), None, false, &cfg), Outcome::Replace(link("100.webp", "here")));
    }

    #[test]
    fn with_nitro_emoji_work_everywhere_you_may_use_external_emoji() {
        let (p, cfg) = plugin();
        let text = "<:there:200> <a:dance:101>";
        assert_eq!(p.on_send(text, Some(&facts(true, Some(2), false)), None, false, &cfg), Outcome::Replace(format!("<:there:200> {}", link("101.gif", "dance"))), "server 2: no 'use external emoji'");
        assert_eq!(p.on_send(text, Some(&facts(true, Some(1), true)), None, false, &cfg), Outcome::Keep);
        assert_eq!(p.on_send(text, Some(&facts(true, None, true)), None, false, &cfg), Outcome::Keep, "a DM");
        // An emoji that isn't available is a link for everyone, Nitro or not, its own server or not.
        assert_eq!(p.on_send("<:gone:201>", Some(&facts(true, Some(2), true)), None, false, &cfg), Outcome::Replace(link("201.webp", "gone")));
    }

    #[test]
    fn subscriptions_have_their_own_rules() {
        let (p, cfg) = plugin();
        let with = |nitro, server, external, change: &dyn Fn(&mut EmojiFact)| {
            let mut f = facts(nitro, Some(server), external);
            change(&mut f.emojis[4]);
            p.on_send(if f.emojis[4].animated { "<a:sub:202>" } else { "<:sub:202>" }, Some(&f), None, false, &cfg)
        };
        let as_link = Outcome::Replace(link("202.webp", "sub"));
        // A Twitch emoji whose role you have works as with Nitro, animated or not.
        assert_eq!(with(false, 1, true, &|e| (e.managed, e.my_role) = (true, true)), Outcome::Keep);
        assert_eq!(with(false, 1, true, &|e| (e.managed, e.my_role, e.animated) = (true, true, true)), Outcome::Keep);
        assert_eq!(with(false, 1, false, &|e| (e.managed, e.my_role) = (true, true)), as_link, "only where you may use external emoji");
        assert_eq!(with(false, 2, false, &|e| (e.managed, e.my_role) = (true, true)), Outcome::Keep, "or in its own server");
        assert_eq!(with(false, 1, true, &|e| e.managed = true), as_link, "a role you don't have");
        assert_eq!(with(false, 1, true, &|e| e.my_role = true), as_link, "a role alone isn't enough");
        // A role subscription you don't have: Nitro doesn't help.
        assert_eq!(with(true, 2, true, &|e| e.no_subscription = true), as_link);
    }

    #[test]
    fn options_change_the_link() {
        let (p, mut cfg) = plugin();
        let f = facts(false, Some(1), false);
        let send = |cfg: &Config| p.on_send("<:there:200>", Some(&f), None, false, cfg);
        cfg.set("emojiSize", json!("96"));
        cfg.set("hyperLinkText", json!(":{{NAME}}: {{NAME}}"));
        assert_eq!(send(&cfg), Outcome::Replace("[:there: there](https://cdn.discordapp.com/emojis/200.webp?size=96&quality=lossless&name=there&lossless=true)".into()));
        cfg.set("useHyperLinks", json!(false));
        assert_eq!(send(&cfg), Outcome::Replace("https://cdn.discordapp.com/emojis/200.webp?size=96&quality=lossless&name=there&lossless=true".into()));
        // An old Vinny saved a number; a size Vencord doesn't offer is the default.
        cfg.set("emojiSize", json!(32.0));
        assert!(matches!(send(&cfg), Outcome::Replace(s) if s.contains("size=32")));
        cfg.set("emojiSize", json!(33));
        assert!(matches!(send(&cfg), Outcome::Replace(s) if s.contains("size=48")));
    }

    #[test]
    fn send_and_edit_space_neighbours_differently() {
        let (p, mut cfg) = plugin();
        let here = facts(false, Some(1), false);
        let here = Some(&here);
        cfg.set("useHyperLinks", json!(false));
        let l = URL_THERE;
        // Send looks at the text as it has become, so the second link sees the space after the first; edit looks at the original.
        assert_eq!(p.on_send("<:there:200><:there:200>", here, None, false, &cfg), Outcome::Replace(format!("{l} {l}")));
        assert_eq!(p.on_edit("<:there:200><:there:200>", here, false, &cfg), Outcome::Replace(format!("{l}  {l}")));
        // Send replaces one occurrence per emoji in the list, edit every match.
        assert_eq!(p.on_edit("a <:there:200> b <:there:200> c", here, false, &cfg), Outcome::Replace(format!("a {l} b {l} c")));
        // The token's own name is kept for finding it; the link uses the name Discord has.
        assert_eq!(p.on_send("<:Old_Name:200>", here, None, false, &cfg), Outcome::Replace(l.to_string()));
        assert_eq!(p.on_edit("<:Old_Name:200>", here, false, &cfg), Outcome::Replace(l.to_string()));
    }

    #[test]
    fn the_embed_permission() {
        let (p, mut cfg) = plugin();
        let mut f = facts(false, Some(2), false);
        assert!(matches!(p.on_send("<:here:100>", Some(&f), None, false, &cfg), Outcome::Replace(_)), "links get a preview here");
        f.embed = false;
        assert_eq!(p.on_send("<:here:100>", Some(&f), None, false, &cfg), Outcome::NoEmbedPermission);
        assert_eq!(p.on_edit("<:here:100>", Some(&f), false, &cfg), Outcome::NoEmbedPermission);
        assert_eq!(p.on_send("no emoji, no question", Some(&f), None, false, &cfg), Outcome::Keep);
        assert_eq!(p.on_send("<:there:200>", Some(&f), None, false, &cfg), Outcome::Keep, "nothing to link: nothing to ask");
        cfg.set("disableEmbedPermissionCheck", json!(true));
        assert!(matches!(p.on_send("<:here:100>", Some(&f), None, false, &cfg), Outcome::Replace(_)));
    }

    fn sticker(format: u8, server: Option<u64>) -> StickerFacts {
        StickerFacts { premium: 0, server: Some(1), external: true, embed: true, attach: true,
            sticker: StickerFact { id: 300, name: "weird face".into(), format, available: true, standard: false, server } }
    }

    #[test]
    fn a_sticker_you_cant_use_becomes_a_link_as_in_vencord() {
        let (_, cfg) = plugin();
        let other = sticker(1, Some(2));
        let url = "https://media.discordapp.net/stickers/300.png?size=160&name=weird+face&lossless=true";
        assert_eq!(sticker_plan("", &other, &cfg), StickerPlan::Link(format!("[weird face]({url})")), "alone: just the link");
        assert_eq!(sticker_plan("hi", &other, &cfg), StickerPlan::Link(format!("hi [weird face]({url})")), "after the text, one space");
        assert_eq!(sticker_plan("hi\n", &other, &cfg), StickerPlan::Link(format!("hi\n[weird face]({url})")), "no space after white space");
        let gif = StickerFacts { sticker: StickerFact { format: GIF, ..other.sticker.clone() }, ..other.clone() };
        assert!(matches!(sticker_plan("", &gif, &cfg), StickerPlan::Link(l) if l.contains("/stickers/300.gif?size=160&")), "a GIF sticker is linked as .gif");
        let lottie = StickerFacts { sticker: StickerFact { format: 3, ..other.sticker.clone() }, ..other.clone() };
        assert!(matches!(sticker_plan("", &lottie, &cfg), StickerPlan::Link(l) if l.contains("/stickers/300.png?")), "Vencord links Lottie as .png too");
    }

    #[test]
    fn which_stickers_are_left_alone() {
        let (_, mut cfg) = plugin();
        let mine = sticker(1, Some(1));
        assert_eq!(sticker_plan("", &mine, &cfg), StickerPlan::Keep, "this server's sticker");
        let gone = StickerFacts { sticker: StickerFact { available: false, ..mine.sticker.clone() }, ..mine.clone() };
        assert!(matches!(sticker_plan("", &gone, &cfg), StickerPlan::Link(_)), "unless it isn't available");
        let standard = StickerFacts { sticker: StickerFact { standard: true, server: None, available: false, ..mine.sticker.clone() }, ..mine.clone() };
        assert_eq!(sticker_plan("", &standard, &cfg), StickerPlan::Keep, "Discord's own stickers are free");
        let other = sticker(1, Some(2));
        for (premium, external, keep) in [(0, true, false), (1, true, false), (2, true, true), (3, true, true), (2, false, false)] {
            let f = StickerFacts { premium, external, ..other.clone() };
            assert_eq!(sticker_plan("", &f, &cfg) == StickerPlan::Keep, keep, "premium {premium}, external {external}");
        }
        let dm = StickerFacts { server: None, ..other.clone() };
        assert!(matches!(sticker_plan("", &dm, &cfg), StickerPlan::Link(_)), "in a DM every server sticker is another server's");
        let no_server = StickerFacts { server: None, sticker: StickerFact { server: None, ..other.sticker.clone() }, ..other.clone() };
        assert!(matches!(sticker_plan("", &no_server, &cfg), StickerPlan::Link(_)), "no server on either side isn't the same server");
        cfg.set("enableStickerBypass", json!(false));
        assert_eq!(sticker_plan("", &other, &cfg), StickerPlan::Keep, "bypass off");
    }

    #[test]
    fn an_animated_sticker_becomes_a_gif_file_or_is_held() {
        let (_, mut cfg) = plugin();
        let apng = sticker(APNG, Some(2));
        let gif = |size| StickerPlan::Gif(StickerGif { id: 300, size });
        assert_eq!(sticker_plan("hi", &apng, &cfg), gif(160));
        assert_eq!(StickerGif { id: 300, size: 160 }.url(), "https://media.discordapp.net/stickers/300.png?size=160", "Vencord's getStickerLink");
        assert_eq!(StickerGif { id: 300, size: 160 }.file_name(), "300.gif");
        cfg.set("stickerSize", json!("512"));
        assert_eq!(sticker_plan("", &apng, &cfg), gif(512));
        assert_eq!(StickerGif { id: 300, size: 512 }.url(), "https://media.discordapp.net/stickers/300.png?size=512");
        cfg.set("stickerSize", json!(77));
        assert_eq!(sticker_plan("", &apng, &cfg), gif(160), "a size Vencord doesn't offer is the default");
        let no_files = StickerFacts { attach: false, ..apng };
        assert_eq!(sticker_plan("", &no_files, &cfg), StickerPlan::NoAttachPermission);
    }

    #[test]
    fn sticker_names_are_written_as_vencord_writes_them() {
        assert_eq!(form_encode("a b!*'()~é💀&=+%/\\#?.-_"), "a+b%21*%27%28%29%7E%C3%A9%F0%9F%92%80%26%3D%2B%25%2F%5C%23%3F.-_", "URLSearchParams, checked in node by the research");
        assert_eq!(js_replace_all("{{NAME}}-x", "{{NAME}}", "a$&b$$c$`d$'e$1"), "a{{NAME}}b$cd-xe$1-x", "JavaScript's replaceAll, checked in node by the research");
        assert_eq!(js_replace_all("[{{NAME}}|{{NAME}}]", "{{NAME}}", "n"), "[n|n]");
        assert_eq!(js_replace_all("plain", "{{NAME}}", "$&"), "plain");
        let (_, mut cfg) = plugin();
        cfg.set("hyperLinkText", json!("sticker: {{NAME}}"));
        let f = StickerFacts { sticker: StickerFact { name: "a$'".into(), ..sticker(1, Some(2)).sticker }, ..sticker(1, Some(2)) };
        assert!(matches!(sticker_plan("", &f, &cfg), StickerPlan::Link(l) if l.starts_with("[sticker: a](") && l.contains("&name=a%24%27&")));
        cfg.set("useHyperLinks", json!(false));
        assert_eq!(sticker_plan("x", &f, &cfg), StickerPlan::Link("x https://media.discordapp.net/stickers/300.png?size=160&name=a%24%27&lossless=true".into()));
    }

    #[test]
    fn the_listener_does_the_sticker_then_the_emoji_then_asks_once() {
        let (p, mut cfg) = plugin();
        let other = sticker(1, Some(2));
        let sl = "[weird face](https://media.discordapp.net/stickers/300.png?size=160&name=weird+face&lossless=true)";
        // Server 1 with 'use external emoji' and no Nitro: `there` (server 2) is a link too.
        let ef = facts(false, Some(1), true);
        assert_eq!(p.on_send("", None, Some(&other), false, &cfg), Outcome::WithoutSticker(sl.into()), "a sticker alone");
        assert_eq!(p.on_send("hi <:there:200>", Some(&ef), Some(&other), false, &cfg), Outcome::WithoutSticker(format!("hi {} {sl}", link("200.webp", "there"))), "the sticker's link first, then the emoji in what the text became");
        assert_eq!(p.on_send("hi <:there:200>", Some(&ef), Some(&sticker(1, Some(1))), false, &cfg), Outcome::Replace(format!("hi {}", link("200.webp", "there"))), "this server's sticker stays, the emoji goes");
        assert_eq!(p.on_send("hi", None, Some(&sticker(1, Some(1))), false, &cfg), Outcome::Keep);
        // One "Hold on!" for both: no 'embed links' stops the message.
        let no_embed = StickerFacts { embed: false, ..other.clone() };
        assert_eq!(p.on_send("hi", None, Some(&no_embed), false, &cfg), Outcome::NoEmbedPermission);
        assert_eq!(p.on_send("hi", None, Some(&StickerFacts { embed: false, ..sticker(1, Some(1)) }), false, &cfg), Outcome::Keep, "nothing linked, nothing to ask");
        // An animated sticker without 'attach files': Vencord's other "Hold on!".
        assert_eq!(p.on_send("hi <:there:200>", Some(&ef), Some(&StickerFacts { attach: false, ..sticker(APNG, Some(2)) }), false, &cfg), Outcome::NoAttachPermission);
        // With it: the GIF file, the text as typed, then the emoji part on it.
        let gif = StickerGif { id: 300, size: 160 };
        let apng = sticker(APNG, Some(2));
        assert_eq!(p.on_send("", None, Some(&apng), false, &cfg), Outcome::WithStickerGif(String::new(), gif), "a sticker alone: no text");
        assert_eq!(p.on_send("hi", None, Some(&apng), false, &cfg), Outcome::WithStickerGif("hi".into(), gif));
        assert_eq!(p.on_send("hi <:there:200>", Some(&ef), Some(&apng), false, &cfg), Outcome::WithStickerGif(format!("hi {}", link("200.webp", "there")), gif));
        // The GIF sets no `hasBypass`: no "Hold on!" about embeds for it, only for an emoji link.
        let apng_no_embed = StickerFacts { embed: false, ..apng.clone() };
        assert_eq!(p.on_send("hi", None, Some(&apng_no_embed), false, &cfg), Outcome::WithStickerGif("hi".into(), gif));
        assert_eq!(p.on_send("hi <:there:200>", Some(&ef), Some(&apng_no_embed), false, &cfg), Outcome::NoEmbedPermission);
        assert_eq!(FakeNitro::verdict(Outcome::WithStickerGif("hi".into(), gif)), Verdict::WithStickerGif("hi".into(), gif));
        // This server's animated sticker is Discord's to send.
        assert_eq!(p.on_send("hi", None, Some(&sticker(APNG, Some(1))), false, &cfg), Outcome::Keep);
        // Each bypass on its own.
        cfg.set("enableEmojiBypass", json!(false));
        assert_eq!(p.on_send("hi <:there:200>", Some(&ef), Some(&other), false, &cfg), Outcome::WithoutSticker(format!("hi <:there:200> {sl}")), "stickers without the emoji bypass");
        cfg.set("enableEmojiBypass", json!(true));
        cfg.set("enableStickerBypass", json!(false));
        assert_eq!(p.on_send("hi <:there:200>", Some(&ef), Some(&other), false, &cfg), Outcome::Replace(format!("hi {}", link("200.webp", "there"))), "emoji without the sticker bypass");
        cfg.set("disableEmbedPermissionCheck", json!(true));
        cfg.set("enableStickerBypass", json!(true));
        assert_eq!(p.on_send("", None, Some(&no_embed), false, &cfg), Outcome::WithoutSticker(sl.into()), "the check switched off");
        assert_eq!(FakeNitro::verdict(Outcome::WithoutSticker("x".into())), Verdict::WithoutSticker("x".into()));
        assert_eq!(FakeNitro::verdict(Outcome::NoAttachPermission), Verdict::Ask(ATTACH_QUESTION));
        assert_eq!(FakeNitro::verdict(Outcome::NoEmbedPermission), Verdict::Ask(EMBED_QUESTION));
    }

    #[test]
    fn send_anyway_skips_only_the_embed_question() {
        let p = FakeNitro;
        let cfg = Config::new(&p.options(), None);
        let f = EmojiFacts { embed: false, ..facts(false, Some(1), true) };
        assert_eq!(p.on_send("<:there:200>", Some(&f), None, false, &cfg), Outcome::NoEmbedPermission);
        assert_eq!(p.on_send("<:there:200>", Some(&f), None, true, &cfg), Outcome::Replace(link("200.webp", "there")), "sent as a link after Send Anyway");
        assert_eq!(p.on_edit("<:there:200>", Some(&f), true, &cfg), Outcome::Replace(link("200.webp", "there")));
        // The attach notice has no "anyway": the sticker can't go.
        let apng = StickerFacts { attach: false, ..sticker(APNG, Some(2)) };
        assert_eq!(p.on_send("hi", None, Some(&apng), true, &cfg), Outcome::NoAttachPermission);
    }

    #[test]
    fn the_questions_are_vencords() {
        // CannotEmbedNoticeModal: a ConfirmModal with Send Anyway (critical), Cancel and the box.
        let q = EMBED_QUESTION;
        assert_eq!((q.title, q.confirm, q.cancel, q.critical, q.resend), ("Hold on!", "Send Anyway", "Cancel", true, true));
        assert!(q.subtitle.is_some_and(|s| s.starts_with("You are trying to send/edit a message") && s.ends_with("Your FakeNitro items will appear as a link only.")));
        assert_eq!(q.dont_show_again, Some("disableEmbedPermissionCheck"));
        assert!(FakeNitro.live_option("disableEmbedPermissionCheck"), "ticked while a message waits: no restart");
        assert!(!FakeNitro.live_option("enableStickerBypass"), "the others rebuild hooks");
        // The attach notice: confirmText "OK", variant "primary", Cancel by default, nothing resent.
        let q = ATTACH_QUESTION;
        assert_eq!((q.title, q.confirm, q.cancel, q.critical, q.resend, q.dont_show_again), ("Hold on!", "OK", "Cancel", false, false, None));
        assert!(q.body.is_some_and(|b| b.starts_with("You cannot send this message") && b.ends_with("Please remove the sticker to proceed.")));
    }

    #[test]
    fn the_sticker_settings_follow_vencords_order() {
        let keys: Vec<&str> = FakeNitro.options().iter().map(|o| o.key).collect();
        assert_eq!(keys, ["enableEmojiBypass", "emojiSize", "transformEmojis", "enableStickerBypass", "stickerSize", "transformStickers", "transformCompoundSentence", "useHyperLinks", "hyperLinkText", "disableEmbedPermissionCheck", DRIVE_KEY]);
        // Vencord's ten, then Vinny's Drive button, which saves nothing.
        let drive = FakeNitro.options().into_iter().last().unwrap();
        assert_eq!((drive.default_value(), drive.kind), (Value::Null, OptKind::Action));
    }
}
