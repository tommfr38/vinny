//! FakeNitro (port of Vencord's emoji part): an emoji you can't use (one from another server
//! without Nitro or without "Use External Emoji", an animated one without Nitro, an unavailable
//! one) is sent as a link to its picture, which Discord shows as the emoji. This runs on new
//! messages and on edits, as in Vencord.
//!
//! Not ported, and why: stickers and the stream quality (they need the send request's sticker ids,
//! uploads and Discord's stream settings, which the send hook doesn't give), and "transform
//! emojis" (drawing a link as an emoji when others read it: a rendering patch). The popup that asks
//! before sending a link you can't embed isn't there either: with no way to ask, such a message is
//! not sent (see [`Outcome`]) unless "Disable embed permission check" is on.
//!
//! Who has the emoji, whether you have Nitro and what you may do in the channel is Discord's own
//! knowledge at that moment ([`Clock::emoji`], see `Research/Message Send`). What Discord doesn't
//! know stays as it is: a text without facts, an emoji without one.

use serde_json::Value;

use crate::core::{Category, Clock, Config, Ctx, EmojiFact, EmojiFacts, Level, Opt, OptKind, Plugin, Verdict};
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

/// What the plugin makes of a text.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Keep,
    Replace(String),
    /// Vencord asks first ("Hold on!": no permission to embed links): there is no way to ask, so the text isn't sent.
    NoEmbedPermission,
}

// ------------------------------------------------------------------ the plugin

pub struct FakeNitro;

impl FakeNitro {
    /// Vencord's pre-send listener, emoji part. An emoji Discord doesn't have isn't touched (it isn't
    /// in Vencord's `validNonShortcutEmojis`).
    fn on_send(&self, text: &str, facts: Option<&EmojiFacts>, cfg: &Config) -> Outcome {
        let Some(facts) = facts.filter(|_| cfg.bool("enableEmojiBypass")) else { return Outcome::Keep };
        let size = emoji_size(cfg);
        let mut content = text.to_string();
        let mut bypass = false;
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
        Self::finish(text, content, bypass, facts, cfg)
    }

    /// Vencord's pre-edit listener: every emoji token at once, looking at the text as it was.
    fn on_edit(&self, text: &str, facts: Option<&EmojiFacts>, cfg: &Config) -> Outcome {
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
        Self::finish(text, out, bypass, facts, cfg)
    }

    fn finish(text: &str, content: String, bypass: bool, facts: &EmojiFacts, cfg: &Config) -> Outcome {
        if bypass && !cfg.bool("disableEmbedPermissionCheck") && !facts.embed { return Outcome::NoEmbedPermission; }
        if content == text { Outcome::Keep } else { Outcome::Replace(content) }
    }

    fn verdict(o: Outcome) -> Verdict {
        match o { Outcome::Keep => Verdict::Keep, Outcome::Replace(s) => Verdict::Replace(s), Outcome::NoEmbedPermission => Verdict::Drop }
    }
}

const SEND_TAG: u16 = 100;
const EDIT_TAG: u16 = 101;

impl Plugin for FakeNitro {
    fn name(&self) -> &'static str { "FakeNitro" }
    fn description(&self) -> &'static str { "Allows you to send fake emojis (also bypasses missing permission to use custom emojis)" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("fakeNitro") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "enableEmojiBypass", title: "Enable emoji bypass", description: "Allows sending fake emojis (also bypasses missing permission to use custom emojis)", kind: OptKind::Bool(true) },
            Opt { key: "emojiSize", title: "Emoji size", description: "Size of the emojis when sending", kind: OptKind::Select { options: SIZES, default: "48" } },
            Opt { key: "useHyperLinks", title: "Use hyperlinks", description: "Whether to use hyperlinks when sending fake emojis and stickers", kind: OptKind::Bool(true) },
            Opt { key: "hyperLinkText", title: "Hyperlink text", description: "What text the hyperlink should use. {{NAME}} will be replaced with the emoji/sticker name.", kind: OptKind::Text("{{NAME}}") },
            Opt { key: "disableEmbedPermissionCheck", title: "Disable embed permission check", description: "Whether to disable the embed permission check when sending fake emojis and stickers", kind: OptKind::Bool(false) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        // Vencord: with the emoji bypass off, no listener at all.
        if !ctx.config.bool("enableEmojiBypass") { return Ok(()); }
        ctx.emoji_facts()?;
        ctx.hook_send(SEND_TAG)?;
        // Vencord also changes the text of an edit. A host that can't see edits still gets sends.
        if let Err(e) = ctx.hook_edit(EDIT_TAG) { ctx.log(Level::Warn, &format!("edits are not changed: {e}")); }
        Ok(())
    }
    fn on_send_at(&self, _: u16, text: &str, clock: &Clock, cfg: &Config) -> Verdict { Self::verdict(self.on_send(text, clock.emoji, cfg)) }
    fn on_edit_at(&self, _: u16, text: &str, clock: &Clock, cfg: &Config) -> Verdict { Self::verdict(self.on_edit(text, clock.emoji, cfg)) }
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
            assert_eq!(p.on_send(text, None, &cfg), Outcome::Keep, "no facts");
            assert_eq!(p.on_edit(text, None, &cfg), Outcome::Keep);
        }
        // An emoji Discord has no record of (a server you aren't in) is not touched; neither is an
        // escaped one. Not even where links get no preview: there is nothing to ask about.
        let f = facts(false, Some(1), false);
        for f in [f.clone(), EmojiFacts { embed: false, ..f.clone() }] {
            assert_eq!(p.on_send("<:zzz:999> \\<:there:200>", Some(&f), &cfg), Outcome::Keep);
            assert_eq!(p.on_edit("<:zzz:999> \\<:there:200>", Some(&f), &cfg), Outcome::Keep);
        }
        let mut off = cfg.clone();
        off.set("enableEmojiBypass", Value::Bool(false));
        assert_eq!(p.on_send("<:there:200>", Some(&f), &off), Outcome::Keep);
        assert_eq!(p.on_edit("<:there:200>", Some(&f), &off), Outcome::Keep);
    }

    #[test]
    fn without_nitro_only_this_servers_still_emoji_work() {
        let (p, cfg) = plugin();
        // "Use External Emoji" is no help without Nitro.
        for external in [false, true] {
            let here = facts(false, Some(1), external);
            let send = |t| p.on_send(t, Some(&here), &cfg);
            assert_eq!(send("yo <:here:100>"), Outcome::Keep, "this server's emoji");
            // Another server's: a link, [name](url), with a space where it touches other text.
            assert_eq!(send("yo<:there:200>!"), Outcome::Replace(format!("yo [there]({URL_THERE}) !")));
            assert_eq!(send("<:there:200>"), Outcome::Replace(format!("[there]({URL_THERE})")));
            // Animated needs Nitro even here.
            assert_eq!(send("<a:dance:101>"), Outcome::Replace(link("101.gif", "dance")));
        }
        // In a DM there is no "this server".
        assert_eq!(p.on_send("<:here:100>", Some(&facts(false, None, true)), &cfg), Outcome::Replace(link("100.webp", "here")));
    }

    #[test]
    fn with_nitro_emoji_work_everywhere_you_may_use_external_emoji() {
        let (p, cfg) = plugin();
        let text = "<:there:200> <a:dance:101>";
        assert_eq!(p.on_send(text, Some(&facts(true, Some(2), false)), &cfg), Outcome::Replace(format!("<:there:200> {}", link("101.gif", "dance"))), "server 2: no 'use external emoji'");
        assert_eq!(p.on_send(text, Some(&facts(true, Some(1), true)), &cfg), Outcome::Keep);
        assert_eq!(p.on_send(text, Some(&facts(true, None, true)), &cfg), Outcome::Keep, "a DM");
        // An emoji that isn't available is a link for everyone, Nitro or not, its own server or not.
        assert_eq!(p.on_send("<:gone:201>", Some(&facts(true, Some(2), true)), &cfg), Outcome::Replace(link("201.webp", "gone")));
    }

    #[test]
    fn subscriptions_have_their_own_rules() {
        let (p, cfg) = plugin();
        let with = |nitro, server, external, change: &dyn Fn(&mut EmojiFact)| {
            let mut f = facts(nitro, Some(server), external);
            change(&mut f.emojis[4]);
            p.on_send(if f.emojis[4].animated { "<a:sub:202>" } else { "<:sub:202>" }, Some(&f), &cfg)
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
        let send = |cfg: &Config| p.on_send("<:there:200>", Some(&f), cfg);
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
        assert_eq!(p.on_send("<:there:200><:there:200>", here, &cfg), Outcome::Replace(format!("{l} {l}")));
        assert_eq!(p.on_edit("<:there:200><:there:200>", here, &cfg), Outcome::Replace(format!("{l}  {l}")));
        // Send replaces one occurrence per emoji in the list, edit every match.
        assert_eq!(p.on_edit("a <:there:200> b <:there:200> c", here, &cfg), Outcome::Replace(format!("a {l} b {l} c")));
        // The token's own name is kept for finding it; the link uses the name Discord has.
        assert_eq!(p.on_send("<:Old_Name:200>", here, &cfg), Outcome::Replace(l.to_string()));
        assert_eq!(p.on_edit("<:Old_Name:200>", here, &cfg), Outcome::Replace(l.to_string()));
    }

    #[test]
    fn the_embed_permission() {
        let (p, mut cfg) = plugin();
        let mut f = facts(false, Some(2), false);
        assert!(matches!(p.on_send("<:here:100>", Some(&f), &cfg), Outcome::Replace(_)), "links get a preview here");
        f.embed = false;
        assert_eq!(p.on_send("<:here:100>", Some(&f), &cfg), Outcome::NoEmbedPermission);
        assert_eq!(p.on_edit("<:here:100>", Some(&f), &cfg), Outcome::NoEmbedPermission);
        assert_eq!(p.on_send("no emoji, no question", Some(&f), &cfg), Outcome::Keep);
        assert_eq!(p.on_send("<:there:200>", Some(&f), &cfg), Outcome::Keep, "nothing to link: nothing to ask");
        cfg.set("disableEmbedPermissionCheck", json!(true));
        assert!(matches!(p.on_send("<:here:100>", Some(&f), &cfg), Outcome::Replace(_)));
    }
}
