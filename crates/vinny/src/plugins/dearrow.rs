//! Dearrow (port of Vencord's): YouTube embeds get the title and thumbnail people chose on
//! DeArrow (dearrow.ajay.app). What DeArrow's answer means is decided here; asking for it and
//! drawing it is the loader's (`dearrow.rs`). The message itself is never changed.

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

/// The options as one tweak: `dearrow:<button>:<titles>:<thumbnails>:<by default>`, each 0 or 1.
fn tweak(cfg: &Config) -> String {
    let what = cfg.str("replaceElements");
    let bits = [!cfg.bool("hideButton"), what != "thumbnails", what != "titles", cfg.bool("dearrowByDefault")];
    format!("dearrow:{}", bits.map(|b| if b { "1" } else { "0" }).join(":"))
}

/// The video in the address of an embed's player, as Vencord finds it:
/// `/https:\/\/www\.youtube\.com\/embed\/([a-zA-Z0-9_-]{11})/`.
pub fn video_id(player: &str) -> Option<&str> {
    const PLAYER: &str = "https://www.youtube.com/embed/";
    player.match_indices(PLAYER).find_map(|(at, _)| {
        let id = player.get(at + PLAYER.len()..at + PLAYER.len() + 11)?;
        id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_').then_some(id)
    })
}

/// Where DeArrow is asked about a video. Only its id is told.
pub fn question(video: &str) -> String { format!("https://sponsor.ajay.app/api/branding?videoID={video}") }

/// What DeArrow has for a video: at least one of the two.
#[derive(Clone, Debug, PartialEq)]
pub struct Branding {
    pub title: Option<String>,
    /// The picture's address.
    pub thumbnail: Option<String>,
}

/// DeArrow's answer, by Vencord's rules: the first title if it isn't voted down, the first
/// thumbnail if it isn't voted down and isn't YouTube's own. A title may be the original one:
/// Vencord takes that too.
pub fn branding(video: &str, status: u16, body: &str) -> Option<Branding> {
    if !(200..300).contains(&status) { return None; }
    let answer: Value = serde_json::from_str(body).ok()?;
    let first = |list: &str| answer.get(list)?.get(0).filter(|f| f["votes"].as_f64().is_some_and(|v| v >= 0.0));
    let title = first("titles").and_then(|t| t["title"].as_str()).map(shown_title);
    let thumbnail = first("thumbnails").filter(|t| t["original"].as_bool() != Some(true))
        .map(|t| format!("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID={video}&time={}", t["timestamp"]));
    (title.is_some() || thumbnail.is_some()).then_some(Branding { title, thumbnail })
}

/// DeArrow marks a word that must keep its capitals with a `>`: `/(^|\s)>(\S)/g` becomes `$1$2`.
fn shown_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut chars = title.chars().peekable();
    let mut fresh = true;
    while let Some(c) = chars.next() {
        let kept = match chars.peek() {
            // The one after it is taken with it, even another `>`.
            Some(next) if fresh && c == '>' && !next.is_whitespace() => chars.next().unwrap_or(c),
            _ => c,
        };
        out.push(kept);
        fresh = kept.is_whitespace();
    }
    out
}

pub struct Dearrow;

impl Plugin for Dearrow {
    fn name(&self) -> &'static str { "Dearrow" }
    fn description(&self) -> &'static str { "Makes YouTube embed titles and thumbnails less sensationalist, powered by Dearrow" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("dearrow") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "hideButton", title: "Hide Button", description: "Hides the Dearrow button from YouTube embeds", kind: OptKind::Bool(false) },
            Opt { key: "replaceElements", title: "Replace Elements", description: "Choose which elements of the embed will be replaced", kind: OptKind::Select {
                options: &[("everything", "Everything (Titles & Thumbnails)"), ("titles", "Titles"), ("thumbnails", "Thumbnails")], default: "everything",
            } },
            Opt { key: "dearrowByDefault", title: "Dearrow By Default", description: "Dearrow videos automatically", kind: OptKind::Bool(true) },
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
    use serde_json::json;

    const ID: &str = "dQw4w9WgXcQ";

    #[test]
    fn only_the_players_address_names_a_video() {
        assert_eq!(video_id("https://www.youtube.com/embed/dQw4w9WgXcQ"), Some(ID));
        assert_eq!(video_id("https://www.youtube.com/embed/dQw4w9WgXcQ?start=5"), Some(ID));
        for no in ["https://www.youtube.com/watch?v=dQw4w9WgXcQ", "https://youtu.be/dQw4w9WgXcQ", "https://www.youtube.com/embed/short",
            "https://www.youtube.com/embed/dQw4w9WgXc!", "https://www.youtube.com/embed/dQw4w9WgX\u{e9}", "http://www.youtube.com/embed/dQw4w9WgXcQ", ""] {
            assert_eq!(video_id(no), None, "{no}");
        }
    }

    #[test]
    fn trusts_what_vencord_trusts() {
        let of = |title: Value, thumbnail: Value| branding(ID, 200, &json!({"titles": [title], "thumbnails": [thumbnail]}).to_string());
        let title = |votes: i64, original: bool| json!({"title": "A >NASA talk", "votes": votes, "original": original, "locked": false});
        let thumb = |votes: i64, original: bool| json!({"timestamp": 12.5, "votes": votes, "original": original});
        let picture = Some("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=dQw4w9WgXcQ&time=12.5".to_string());
        assert_eq!(of(title(0, false), thumb(0, false)), Some(Branding { title: Some("A NASA talk".into()), thumbnail: picture.clone() }));
        assert_eq!(of(title(-1, false), thumb(3, false)), Some(Branding { title: None, thumbnail: picture }));
        assert_eq!(of(title(2, true), thumb(2, true)), Some(Branding { title: Some("A NASA talk".into()), thumbnail: None }), "an original title counts");
        assert_eq!(of(title(-1, false), thumb(-1, false)), None);
        assert_eq!(of(json!({"title": "x", "votes": -1, "locked": true}), json!(null)), None, "locked says nothing");
    }

    #[test]
    fn no_answer_changes_nothing() {
        let good = r#"{"titles":[{"title":"x","votes":0}],"thumbnails":[]}"#;
        assert!(branding(ID, 200, good).is_some() && branding(ID, 404, good).is_none() && branding(ID, 0, good).is_none());
        assert_eq!(branding(ID, 200, r#"{"titles":[],"thumbnails":[]}"#), None);
        assert_eq!(branding(ID, 200, "<html>"), None);
    }

    #[test]
    fn the_mark_goes_as_vencords_pattern_takes_it() {
        for (from, to) in [(">NASA talks", "NASA talks"), ("a >b\t>c", "a b\tc"), ("5 > 3", "5 > 3"), ("a>b", "a>b"), (">>x", ">x"), ("end >", "end >"), ("> x", "> x"), ("", "")] {
            assert_eq!(shown_title(from), to, "{from}");
        }
    }

    #[test]
    fn options_go_into_the_tweak() {
        let of = |saved: Value| tweak(&Config::new(&Dearrow.options(), Some(&saved)));
        assert_eq!(of(json!({})), "dearrow:1:1:1:1", "Vencord's defaults");
        assert_eq!(of(json!({"hideButton": true, "replaceElements": "titles", "dearrowByDefault": false})), "dearrow:0:1:0:0");
        assert_eq!(of(json!({"replaceElements": "thumbnails"})), "dearrow:1:0:1:1");
    }
}
