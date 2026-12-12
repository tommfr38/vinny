//! ReverseImageSearch (port of Vencord's): "Search Image" on messages with an image,
//! with a submenu of search engines.

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, MessageInfo, Plugin};

pub const ENGINES: [(&str, &str); 7] = [
    ("Google Lens", "https://lens.google.com/uploadbyurl?url="),
    ("Yandex", "https://yandex.ru/images/search?rpt=imageview&url="),
    ("SauceNAO", "https://saucenao.com/search.php?url="),
    ("IQDB", "https://iqdb.org/?url="),
    ("Bing", "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:"),
    ("TinEye", "https://www.tineye.com/search?url="),
    ("ImgOps", "https://imgops.com/start?url="),
];

fn is_image_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp"].iter().any(|e| n.ends_with(e))
}

/// The first image in a message: an image attachment, else an embed's image or thumbnail.
pub fn first_image(msg: &Value) -> Option<String> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    for a in msg.get("attachments").and_then(Value::as_array).into_iter().flatten() {
        let image = s(a, "content_type").is_some_and(|t| t.starts_with("image/")) || s(a, "filename").is_some_and(|f| is_image_name(&f));
        if image { if let Some(u) = s(a, "url") { return Some(u); } }
    }
    for e in msg.get("embeds").and_then(Value::as_array).into_iter().flatten() {
        for k in ["image", "thumbnail"] {
            if let Some(u) = e.get(k).and_then(|i| s(i, "url")) { return Some(u); }
        }
    }
    None
}

/// Percent-encodes everything but unreserved characters.
pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

pub struct ReverseImageSearch;

impl Plugin for ReverseImageSearch {
    fn name(&self) -> &'static str { "ReverseImageSearch" }
    fn description(&self) -> &'static str { "Adds \"Search Image\" to messages with images" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("reverseImageSearch") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let mut names: Vec<&str> = ENGINES.iter().map(|e| e.0).collect();
        names.push("All");
        ctx.message_action(0, "Search Image", &names)
    }
    fn on_message_action(&self, _: u16, child: Option<u32>, msg: &MessageInfo, _: &Config) -> Vec<Effect> {
        let json: Value = msg.json.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
        let Some(url) = first_image(&json) else { return vec![Effect::Toast("No image in this message".into())] };
        let url = encode(&url);
        match child.map(|c| c as usize) {
            Some(i) if i < ENGINES.len() => vec![Effect::OpenUrl(format!("{}{url}", ENGINES[i].1))],
            // "All", or no submenu choice: open every engine, like Vencord's "All".
            _ => ENGINES.iter().map(|e| Effect::OpenUrl(format!("{}{url}", e.1))).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn info(j: Value) -> MessageInfo {
        MessageInfo { id: Some(1), channel: Some(2), guild: None, author: None, content: None, json: Some(j.to_string()) }
    }

    #[test]
    fn finds_images() {
        assert_eq!(first_image(&json!({"attachments":[{"filename":"a.txt","url":"x"},{"filename":"b.PNG","url":"https://c/b.PNG"}]})), Some("https://c/b.PNG".into()));
        assert_eq!(first_image(&json!({"attachments":[{"content_type":"image/webp","url":"u"}]})), Some("u".into()));
        assert_eq!(first_image(&json!({"embeds":[{"thumbnail":{"url":"t"}}]})), Some("t".into()));
        assert_eq!(first_image(&json!({"content":"hi"})), None);
    }

    #[test]
    fn opens_engines() {
        let m = info(json!({"attachments":[{"filename":"a.png","url":"https://cdn/a.png?x=1&y=2"}]}));
        let fx = ReverseImageSearch.on_message_action(0, Some(2), &m, &Config::default());
        assert_eq!(fx, vec![Effect::OpenUrl("https://saucenao.com/search.php?url=https%3A%2F%2Fcdn%2Fa.png%3Fx%3D1%26y%3D2".into())]);
        assert_eq!(ReverseImageSearch.on_message_action(0, Some(7), &m, &Config::default()).len(), 7);
        assert!(matches!(&ReverseImageSearch.on_message_action(0, Some(0), &info(json!({})), &Config::default())[0], Effect::Toast(_)));
    }
}
