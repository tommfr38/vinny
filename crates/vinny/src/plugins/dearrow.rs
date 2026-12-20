//! Dearrow (port of Vencord's): replaces clickbait YouTube titles and thumbnails
//! in embeds with community ones from DeArrow (dearrow.ajay.app).
//! Applies to messages that arrive while Discord is open.

use std::cell::RefCell;
use std::collections::HashSet;

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin, Rewrite, ThenFx};

/// The video id in a YouTube link.
pub fn video_id(url: &str) -> Option<String> {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    let id = match host {
        "youtu.be" => path.split(['?', '&', '/', '#']).next(),
        "youtube.com" | "music.youtube.com" => {
            if let Some(q) = path.strip_prefix("watch?").or_else(|| path.split_once("watch?").map(|x| x.1)) {
                q.split('&').find_map(|kv| kv.strip_prefix("v="))
            } else {
                path.strip_prefix("shorts/").or_else(|| path.strip_prefix("embed/")).or_else(|| path.strip_prefix("live/")).and_then(|p| p.split(['?', '/', '#']).next())
            }
        }
        _ => None,
    }?;
    let id = id.split('#').next()?;
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then(|| id.to_string())
}

fn trusted(v: &Value) -> bool {
    v.get("original").and_then(Value::as_bool) != Some(true)
        && (v.get("votes").and_then(Value::as_i64).unwrap_or(-1) >= 0 || v.get("locked").and_then(Value::as_bool) == Some(true))
}

/// DeArrow's answer → (new title, new thumbnail url).
pub fn branding(id: &str, body: &str) -> (Option<String>, Option<String>) {
    let Ok(v) = serde_json::from_str::<Value>(body) else { return (None, None) };
    let title = v.get("titles").and_then(|t| t.get(0)).filter(|t| trusted(t)).and_then(|t| t.get("title")?.as_str())
        // DeArrow marks "don't auto-format this word" with a leading '>'.
        .map(|t| t.split(' ').map(|w| w.strip_prefix('>').filter(|r| !r.is_empty()).unwrap_or(w)).collect::<Vec<_>>().join(" "));
    let thumb = v.get("thumbnails").and_then(|t| t.get(0)).filter(|t| trusted(t)).and_then(|t| t.get("timestamp")?.as_f64())
        .map(|ts| format!("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID={id}&time={ts}"));
    (title, thumb)
}

/// The embeds with DeArrow's title/thumbnail applied to embed `index`.
pub fn apply(embeds: &[Value], index: usize, title: Option<String>, thumb: Option<String>) -> Option<Vec<Value>> {
    if title.is_none() && thumb.is_none() { return None; }
    let mut out = embeds.to_vec();
    let e = out.get_mut(index)?;
    if let Some(t) = title { e["title"] = Value::String(t); }
    if let Some(u) = thumb {
        let mut t = serde_json::Map::new();
        t.insert("url".into(), Value::String(u));
        e["thumbnail"] = Value::Object(t);
    }
    Some(out)
}

#[derive(Default)]
pub struct Dearrow { done: RefCell<HashSet<String>> }

impl Plugin for Dearrow {
    fn name(&self) -> &'static str { "Dearrow" }
    fn description(&self) -> &'static str { "Replaces clickbait YouTube titles and thumbnails with DeArrow's" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("dearrow") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "titles", title: "Replace titles", description: "", kind: OptKind::Bool(true) },
            Opt { key: "thumbnails", title: "Replace thumbnails", description: "", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.require_events()?;
        ctx.rewrite(0, "MESSAGE_CREATE")?;
        ctx.rewrite(1, "MESSAGE_UPDATE")
    }
    fn stop(&mut self) { self.done.borrow_mut().clear(); }
    fn on_rewrite(&self, _: u16, _: &str, d: &Value, me: Option<u64>, cfg: &Config) -> Rewrite {
        let (Some(id), Some(channel)) = (d.get("id").and_then(Value::as_str), d.get("channel_id").and_then(Value::as_str)) else { return Rewrite::keep() };
        let Some(embeds) = d.get("embeds").and_then(Value::as_array) else { return Rewrite::keep() };
        let Some((index, video)) = embeds.iter().enumerate().find_map(|(i, e)| Some((i, video_id(e.get("url")?.as_str()?)?))) else { return Rewrite::keep() };
        // One lookup per message; our own update comes back through here too.
        if !self.done.borrow_mut().insert(id.to_string()) { return Rewrite::keep() }
        let url = format!("https://sponsor.ajay.app/api/branding?videoID={video}");
        let (titles, thumbs) = (cfg.bool("titles"), cfg.bool("thumbnails"));
        let (id, channel, embeds) = (id.to_string(), channel.to_string(), embeds.clone());
        let then = ThenFx::new(move |status, body| {
            if status != 200 { return vec![]; }
            let (title, thumb) = branding(&video, body);
            let Some(new) = apply(&embeds, index, title.filter(|_| titles), thumb.filter(|_| thumbs)) else { return vec![] };
            vec![Effect::Enqueue { account: me, event: "MESSAGE_UPDATE".into(), data: serde_json::json!({ "id": id, "channel_id": channel, "embeds": new }) }]
        });
        Rewrite { later: vec![Effect::Fetch { url, then }], ..Rewrite::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn video_ids() {
        for u in ["https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1", "https://youtu.be/dQw4w9WgXcQ?si=x", "https://youtube.com/shorts/dQw4w9WgXcQ", "https://m.youtube.com/watch?feature=x&v=dQw4w9WgXcQ"] {
            assert_eq!(video_id(u).as_deref(), Some("dQw4w9WgXcQ"), "{u}");
        }
        assert_eq!(video_id("https://example.com/watch?v=dQw4w9WgXcQ"), None);
        assert_eq!(video_id("https://youtu.be/short"), None);
    }

    #[test]
    fn branding_and_apply() {
        let body = r#"{"titles":[{"title":"A >NASA talk","original":false,"votes":2,"locked":false}],"thumbnails":[{"timestamp":12.5,"original":false,"votes":0}]}"#;
        let (t, th) = branding("dQw4w9WgXcQ", body);
        assert_eq!(t.as_deref(), Some("A NASA talk"));
        assert_eq!(th.as_deref(), Some("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=dQw4w9WgXcQ&time=12.5"));
        assert_eq!(branding("x", r#"{"titles":[{"title":"bad","original":false,"votes":-1}]}"#), (None, None), "downvoted");
        let embeds = vec![json!({"url": "u", "title": "YOU WON'T BELIEVE"})];
        assert_eq!(apply(&embeds, 0, t, None).unwrap()[0]["title"], "A NASA talk");
    }

    #[test]
    fn schedules_one_lookup_per_message() {
        let owned = Dearrow::default();
        let p: &dyn Plugin = &owned;
        let cfg = Config::new(&p.options(), None);
        let msg = json!({"id": "1", "channel_id": "2", "embeds": [{"url": "https://youtu.be/dQw4w9WgXcQ", "title": "CLICKBAIT"}]});
        let r = p.on_rewrite(0, "MESSAGE_UPDATE", &msg, None, &cfg);
        let [Effect::Fetch { url, then }] = &r.later[..] else { panic!("{r:?}") };
        assert_eq!(url, "https://sponsor.ajay.app/api/branding?videoID=dQw4w9WgXcQ");
        let fx = (then.0)(200, r#"{"titles":[{"title":"Honest title","original":false,"votes":0}],"thumbnails":[]}"#);
        assert_eq!(fx, vec![Effect::Enqueue { account: None, event: "MESSAGE_UPDATE".into(), data: json!({"id": "1", "channel_id": "2", "embeds": [{"url": "https://youtu.be/dQw4w9WgXcQ", "title": "Honest title"}]}) }]);
        assert!(p.on_rewrite(0, "MESSAGE_UPDATE", &msg, None, &cfg).later.is_empty(), "not again");
        assert!(p.on_rewrite(0, "MESSAGE_CREATE", &json!({"id": "3", "channel_id": "2", "embeds": [{"url": "https://e.com"}]}), None, &cfg).later.is_empty());
    }
}
