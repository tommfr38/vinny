//! MessageLinkEmbeds (port of Vencord's): a message that links another one gets a preview of it.
//! Which links count and what a preview says is decided here; finding the linked message and
//! drawing the preview is the loader's (`message_link_embeds.rs`). The message is never changed.

use regex_lite::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

/// Vencord shows no more than this many under one message.
const MOST: usize = 5;

/// The (channel, message) of each message link in `content`, as Vencord takes them: none twice,
/// none that is written `<https://…>`.
pub fn links(content: &str) -> Vec<(u64, u64)> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://(?:\w+\.)?discord(?:app)?\.com/channels/(?:\d{17,20}|@me)/(\d{17,20})/(\d{17,20})").unwrap());
    let mut found: Vec<(u64, u64)> = vec![];
    for link in LINK.captures_iter(content) {
        if found.len() == MOST { break; }
        if content[..link.get(0).unwrap().start()].ends_with('<') { continue; }
        let (Ok(channel), Ok(message)) = (link[1].parse(), link[2].parse()) else { continue };
        if !found.iter().any(|f| f.1 == message) { found.push((channel, message)); }
    }
    found
}

/// `listMode` and `idList`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings { pub only_listed: bool, pub ids: Vec<u64> }

impl Settings {
    /// Whether a link to `channel` (in `server`) in a message of `author`'s gets a preview.
    pub fn wants(&self, server: Option<u64>, channel: u64, author: u64) -> bool {
        self.ids.iter().any(|id| Some(*id) == server || *id == channel || *id == author) == self.only_listed
    }
}

const PREFIX: &str = "message-link-embeds:";

/// The options as one tweak: `message-link-embeds:<1: whitelist>:<id>,<id>…`.
fn tweak(cfg: &Config) -> String {
    let ids: Vec<&str> = cfg.str("idList").split(|c: char| !c.is_ascii_digit()).filter(|id| !id.is_empty()).collect();
    format!("{PREFIX}{}:{}", (cfg.str("listMode") == "whitelist") as u8, ids.join(","))
}

/// The plugin's tweak.
pub fn settings(id: &str) -> Option<Settings> {
    let (mode, ids) = id.strip_prefix(PREFIX)?.split_once(':')?;
    Some(Settings { only_listed: mode == "1", ids: ids.split(',').filter_map(|id| id.parse().ok()).collect() })
}

/// Where the linked message is.
#[derive(Clone, Debug, PartialEq)]
pub enum Place { Server, Dm, Group }

/// What the top line says and shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Top { pub place: Place, pub name: String, /** A picture's address. */ pub icon: Option<String> }

/// Vencord's `noContent`.
fn no_content(attachments: usize, embeds: usize) -> String {
    let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    match (attachments, embeds) {
        (0, 0) => String::new(),
        (0, e) => format!("[no content, {}]", count(e, "embed")),
        (a, 0) => format!("[no content, {}]", count(a, "attachment")),
        (a, e) => format!("[no content, {} and {}]", count(a, "attachment"), count(e, "embed")),
    }
}

/// What Discord's scan for sensitive media found, in an attachment's flags and in an embed's.
const SENSITIVE: u64 = 0x10 | 0x40 | 0x80;
/// Newer than any scan Discord may ask for.
const SCANNED: i32 = i32::MAX;

/// The first picture of a message, as an embed's `image` (Vencord's `getImages`, without its GIF
/// links), and the attachment or embed it is from.
fn picture(message: &Value) -> Option<(Value, &Value)> {
    let list = |key: &str| message[key].as_array().into_iter().flatten();
    let attached = list("attachments").find(|a| a["content_type"].as_str().is_some_and(|t| t.starts_with("image/")));
    let (of, from) = attached.map(|a| (a, a)).or_else(|| list("embeds").find(|e| e["type"] == "image").map(|e| (if e["image"].is_object() { &e["image"] } else { &e["thumbnail"] }, e)))?;
    of["url"].as_str()?;
    let known = ["url", "proxy_url", "width", "height"].into_iter().filter(|k| !of[k].is_null());
    Some((Value::Object(known.map(|k| (k.to_string(), of[k].clone())).collect()), from))
}

fn avatar(author: &Value) -> Option<String> {
    let id: u64 = author["id"].as_str()?.parse().ok()?;
    Some(match author["avatar"].as_str().filter(|a| !a.is_empty()) {
        Some(hash) => format!("https://cdn.discordapp.com/avatars/{id}/{hash}.webp?size=64"),
        None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (id >> 22) % 6),
    })
}

/// The preview as an embed, in Discord's own JSON.
fn embed(message: &Value, link: &str, top: &Top) -> Value {
    let text = |v: &Value| v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
    let count = |key: &str| message[key].as_array().map_or(0, Vec::len);
    let description = text(&message["content"])
        .or_else(|| text(&message["message_snapshots"][0]["message"]["content"]))
        .unwrap_or_else(|| no_content(count("attachments"), count("embeds")));
    let (place, mark) = match top.place { Place::Server => ("Server", "#"), Place::Dm => ("Direct Message", "@"), Place::Group => ("Group DM", "") };
    let author = &message["author"];
    let mut embed = json!({
        "type": "rich",
        "author": { "name": format!("{place} - {mark}{}", top.name), "url": link },
        "footer": { "text": text(&author["global_name"]).or_else(|| text(&author["username"])).unwrap_or_default() },
        "timestamp": message["timestamp"],
    });
    let mut picture_of = |part: &str, icon: Option<String>| if let Some(icon) = icon {
        embed[part]["icon_url"] = icon.clone().into();
        embed[part]["proxy_icon_url"] = icon.into();
    };
    picture_of("author", top.icon.clone());
    picture_of("footer", avatar(author));
    if !description.is_empty() { embed["description"] = description.into(); }
    // An account with a sensitive content filter gets a grey box in place of an embed that isn't
    // marked as scanned. The mark is the picture's own; without a picture nothing is to be scanned.
    match picture(message) {
        Some((picture, from)) => {
            embed["image"] = picture;
            embed["flags"] = (from["flags"].as_u64().unwrap_or(0) & SENSITIVE).into();
            if !from["content_scan_version"].is_null() { embed["content_scan_version"] = from["content_scan_version"].clone(); }
        }
        None => embed["content_scan_version"] = SCANNED.into(),
    }
    embed
}

/// A message with nothing but the preview: Discord makes its own record of it, and Vinny takes the
/// embed out of that. `None`: `message` isn't a message.
pub fn carrier(message: &Value, channel: u64, id: u64, server: Option<u64>, top: &Top) -> Option<String> {
    let link = format!("https://discord.com/channels/{}/{channel}/{id}", server.map_or("@me".into(), |s| s.to_string()));
    message["author"].as_object()?;
    Some(json!({
        "id": id.to_string(), "channel_id": channel.to_string(), "type": 0, "content": "", "author": message["author"],
        "timestamp": message["timestamp"], "edited_timestamp": null, "tts": false, "mention_everyone": false, "pinned": false, "flags": 0,
        "mentions": [], "mention_roles": [], "attachments": [], "components": [], "embeds": [embed(message, &link, top)],
    }).to_string())
}

pub struct MessageLinkEmbeds;

impl Plugin for MessageLinkEmbeds {
    fn name(&self) -> &'static str { "MessageLinkEmbeds" }
    fn description(&self) -> &'static str { "Adds a preview to messages that link another message" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("messageLinkEmbeds") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "listMode", title: "List Mode", description: "Whether to use ID list as blacklist or whitelist", kind: OptKind::Select {
                options: &[("blacklist", "Blacklist"), ("whitelist", "Whitelist")], default: "blacklist",
            } },
            Opt { key: "idList", title: "ID List", description: "Guild/channel/user IDs to blacklist or whitelist (separate with comma)", kind: OptKind::Multiline("") },
            Opt { key: "clearMessageCache", title: "Clear Message Cache", description: "Clear the linked message cache", kind: OptKind::Action },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = tweak(ctx.config);
        ctx.tweak(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: u64 = 100000000000000001;
    const M: u64 = 200000000000000002;

    #[test]
    fn takes_the_links_vencord_takes() {
        let link = |host: &str, server: &str, m: u64| format!("https://{host}/channels/{server}/{C}/{m}");
        for host in ["discord.com", "ptb.discord.com", "canary.discordapp.com"] {
            assert_eq!(links(&format!("see {} there", link(host, "300000000000000003", M))), [(C, M)], "{host}");
        }
        assert_eq!(links(&link("discord.com", "@me", M)), [(C, M)]);
        for no in [format!("<{}>", link("discord.com", "@me", M)), link("discord.example", "@me", M), format!("https://discord.com/channels/@me/{C}"), "https://discord.com/channels/@me/1/2".into(), String::new()] {
            assert_eq!(links(&no), [], "{no}");
        }
        let many: Vec<String> = [0, 0, 1, 2, 3, 4, 5, 6].iter().map(|n| link("discord.com", "@me", M + n)).collect();
        assert_eq!(links(&many.join(" ")).iter().map(|l| l.1 - M).collect::<Vec<_>>(), [0, 1, 2, 3, 4], "none twice, five at most");
        assert_eq!(links(&format!("é<é{}", link("discord.com", "@me", M))), [(C, M)]);
    }

    #[test]
    fn the_list_names_servers_channels_and_writers() {
        let of = |id: &str| settings(id).unwrap();
        let (black, white) = (of("message-link-embeds:0:1,2"), of("message-link-embeds:1:1,2"));
        for (server, channel, author, listed) in [(Some(1), 8, 9, true), (Some(7), 2, 9, true), (None, 8, 1, true), (Some(7), 8, 9, false), (None, 8, 9, false)] {
            assert_eq!((black.wants(server, channel, author), white.wants(server, channel, author)), (!listed, listed));
        }
        assert!(of("message-link-embeds:0:").wants(None, 1, 2) && !of("message-link-embeds:1:").wants(None, 1, 2), "an empty list");
        assert_eq!((settings("message-link"), settings("message-link-embeds")), (None, None));
    }

    fn preview(message: Value, top: &Top) -> Value {
        let made: Value = serde_json::from_str(&carrier(&message, C, M, Some(3), top).unwrap()).unwrap();
        assert_eq!((made["id"].as_str(), made["content"].as_str(), made["embeds"].as_array().unwrap().len()), (Some("200000000000000002"), Some(""), 1));
        made["embeds"][0].clone()
    }

    #[test]
    fn a_preview_says_where_who_when_and_what() {
        let top = Top { place: Place::Server, name: "general".into(), icon: Some("https://x/i.webp".into()) };
        let author = json!({"id": "4194304", "username": "one", "global_name": "One", "avatar": null});
        let e = preview(json!({"author": author, "content": "hello", "timestamp": "2026-01-01T00:00:00+00:00", "embeds": [],
            "attachments": [{"content_type": "text/plain", "url": "t"}, {"content_type": "image/png", "url": "u", "proxy_url": "p", "width": 4, "height": 3, "size": 9}]}), &top);
        assert_eq!((e["author"]["name"].as_str(), e["author"]["icon_url"].as_str()), (Some("Server - #general"), Some("https://x/i.webp")));
        assert_eq!(e["author"]["url"], format!("https://discord.com/channels/3/{C}/{M}"));
        assert_eq!((e["footer"]["text"].as_str(), e["footer"]["icon_url"].as_str()), (Some("One"), Some("https://cdn.discordapp.com/embed/avatars/1.png")));
        assert_eq!((e["description"].as_str(), e["timestamp"].as_str()), (Some("hello"), Some("2026-01-01T00:00:00+00:00")));
        assert_eq!(e["image"], json!({"url": "u", "proxy_url": "p", "width": 4, "height": 3}));

        let dm = Top { place: Place::Dm, name: "two".into(), icon: None };
        let e = preview(json!({"author": {"id": "5", "username": "one", "avatar": "ab"}, "content": "", "attachments": [{"url": "t"}], "embeds": [{"type": "rich"}, {"type": "video"}]}), &dm);
        assert_eq!((e["author"]["name"].as_str(), e["author"]["icon_url"].as_str()), (Some("Direct Message - @two"), None));
        assert_eq!((e["footer"]["text"].as_str(), e["footer"]["icon_url"].as_str()), (Some("one"), Some("https://cdn.discordapp.com/avatars/5/ab.webp?size=64")));
        assert_eq!((e["description"].as_str(), e.get("image")), (Some("[no content, 1 attachment and 2 embeds]"), None));
        assert_eq!(carrier(&json!({"message": "Missing Access"}), C, M, None, &dm), None);
    }

    #[test]
    fn a_preview_is_marked_as_scanned_as_its_picture_is() {
        let top = Top { place: Place::Dm, name: "two".into(), icon: None };
        let of = |attachments: Value, embeds: Value| {
            let e = preview(json!({"author": {"id": "5", "username": "one"}, "content": "", "attachments": attachments, "embeds": embeds}), &top);
            (e["content_scan_version"].as_i64(), e["flags"].as_u64())
        };
        let file = |more: Value| { let mut a = json!({"content_type": "image/png", "url": "u", "flags": 0x71}); a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); json!([a]) };
        assert_eq!(of(file(json!({"content_scan_version": 4})), json!([])), (Some(4), Some(0x50)));
        assert_eq!(of(file(json!({})), json!([])), (None, Some(0x50)), "not scanned: Discord decides");
        assert_eq!(of(json!([]), json!([{"type": "image", "thumbnail": {"url": "u"}, "content_scan_version": 2}])), (Some(2), Some(0)));
        assert_eq!(of(json!([{"url": "t"}]), json!([])), (Some(i64::from(SCANNED)), None), "no picture");
    }

    #[test]
    fn says_what_a_message_without_text_has() {
        assert_eq!([no_content(0, 0), no_content(0, 1), no_content(2, 0), no_content(2, 1)],
            ["", "[no content, 1 embed]", "[no content, 2 attachments]", "[no content, 2 attachments and 1 embed]"]);
    }
}
