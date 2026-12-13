//! CustomRPC (port of Vencord's): a status of your own, like a game's or
//! Spotify's: a name, two lines, images, buttons and a timer.
//!
//! The host shows it through Discord's own Rich Presence (what games use), so
//! it needs an Application ID; the name shown after "Playing" is the one set
//! here, not the application's.

use serde_json::{json, Map, Value};

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

const TYPES: &[(&str, &str)] = &[("0", "Playing"), ("1", "Streaming"), ("2", "Listening"), ("3", "Watching"), ("5", "Competing")];
const TIMESTAMPS: &[(&str, &str)] = &[
    ("now", "Since Discord open"),
    ("time", "Same as your current time (not reset after 24h)"),
    ("custom", "Custom"),
    ("none", "None"),
];

#[derive(Default)]
pub struct CustomRpc {
    /// When the plugin first started in this Discord: "Since Discord open".
    opened_ms: Option<u64>,
}

impl Plugin for CustomRpc {
    fn name(&self) -> &'static str { "CustomRPC" }
    fn description(&self) -> &'static str { "Add a fully customisable Rich Presence (game status) to your Discord profile" }
    fn category(&self) -> Category { Category::Fun }
    fn vencord(&self) -> Option<&'static str> { Some("customRPC") }
    fn options(&self) -> Vec<Opt> {
        let text = |key, title, description| Opt { key, title, description, kind: OptKind::Text("") };
        vec![
            Opt { key: "enabled", title: "Enable Presence", description: "Whether to show the presence", kind: OptKind::Bool(true) },
            Opt { key: "type", title: "Activity Type", description: "", kind: OptKind::Select { options: TYPES, default: "0" } },
            text("appID", "Application ID", "From discord.com/developers/applications: Discord needs one to show a status"),
            text("appName", "Application Name", "Shown after Playing, Listening to and so on"),
            text("details", "Detail (line 1)", ""),
            text("detailsURL", "Detail URL", ""),
            text("state", "State (line 2)", ""),
            text("stateURL", "State URL", ""),
            text("streamLink", "Stream Link", "Twitch or YouTube, only if the activity type is Streaming"),
            text("partySize", "Party Size", ""),
            text("partyMaxSize", "Maximum Party Size", ""),
            text("imageBig", "Large Image URL/Key", ""),
            text("imageBigTooltip", "Large Image Text", ""),
            text("imageBigURL", "Large Image clickable URL", ""),
            text("imageSmall", "Small Image URL/Key", ""),
            text("imageSmallTooltip", "Small Image Text", ""),
            text("imageSmallURL", "Small Image clickable URL", ""),
            text("buttonOneText", "Button1 Text", ""),
            text("buttonOneURL", "Button1 URL", ""),
            text("buttonTwoText", "Button2 Text", ""),
            text("buttonTwoURL", "Button2 URL", ""),
            Opt { key: "timestampMode", title: "Timestamp Mode", description: "", kind: OptKind::Select { options: TIMESTAMPS, default: "now" } },
            text("startTime", "Start Timestamp (in milliseconds)", "Only for Custom"),
            text("endTime", "End Timestamp (in milliseconds)", "Only for Custom"),
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let now = ctx.now_ms();
        let opened = *self.opened_ms.get_or_insert(now);
        if !ctx.config.bool("enabled") { return Ok(()); }
        // Not filled in yet: no status, but the plugin is on, so its settings can be set.
        match activity(ctx.config, now, opened, ctx.local_offset_ms()) {
            Ok(a) => ctx.activity(&a),
            Err(why) => { ctx.log(crate::core::Level::Info, &format!("no status yet: {why}")); Ok(()) }
        }
    }
}

/// A web link as Discord takes it: http(s) only. A bare "site.com/page" gets
/// "https://" in front; anything else (another scheme, spaces) is left out.
fn web_link(s: &str) -> Option<String> {
    if s.starts_with("https://") || s.starts_with("http://") { return Some(s.to_string()); }
    let bare = !s.contains("://") && !s.contains(char::is_whitespace) && !s.starts_with('.')
        && s.split('/').next().is_some_and(|host| host.contains('.') && !host.ends_with('.'));
    bare.then(|| format!("https://{s}"))
}

/// The Rich Presence activity the settings describe, with "application_id".
/// `opened` is when Discord opened; `offset` is local time minus UTC.
pub fn activity(cfg: &Config, now: u64, opened: u64, offset: i64) -> Result<Value, String> {
    let get = |k: &str| cfg.str(k).trim().to_string();
    let app = get("appID");
    if app.is_empty() || !app.bytes().all(|b| b.is_ascii_digit()) { return Err("needs an Application ID (a number)".into()); }
    let name = get("appName");
    if name.is_empty() { return Err("needs an Application Name".into()); }
    let kind: u8 = cfg.str("type").parse().unwrap_or(0);
    let mut a = Map::new();
    a.insert("application_id".into(), app.into());
    a.insert("name".into(), name.into());
    a.insert("type".into(), kind.into());
    let mut put = |key: &str, from: &str, link: bool| {
        let v = get(from);
        let v = if link { web_link(&v) } else { Some(v) };
        if let Some(v) = v.filter(|v| !v.is_empty()) { a.insert(key.into(), v.into()); }
    };
    put("details", "details", false);
    put("details_url", "detailsURL", true);
    put("state", "state", false);
    put("state_url", "stateURL", true);
    if kind == 1 { put("url", "streamLink", true); }

    let mut assets = Map::new();
    for (key, from, link) in [
        ("large_image", "imageBig", false), ("large_text", "imageBigTooltip", false), ("large_url", "imageBigURL", true),
        ("small_image", "imageSmall", false), ("small_text", "imageSmallTooltip", false), ("small_url", "imageSmallURL", true),
    ] {
        let v = get(from);
        let v = if link { web_link(&v) } else { Some(v) };
        if let Some(v) = v.filter(|v| !v.is_empty()) { assets.insert(key.into(), v.into()); }
    }
    if !assets.is_empty() { a.insert("assets".into(), assets.into()); }

    let buttons: Vec<Value> = [("buttonOneText", "buttonOneURL"), ("buttonTwoText", "buttonTwoURL")].iter()
        .filter_map(|&(t, u)| {
            let (label, url) = (get(t), get(u));
            let url = web_link(&url).filter(|_| !label.is_empty())?;
            Some(json!({ "label": label, "url": url }))
        })
        .collect();
    if !buttons.is_empty() { a.insert("buttons".into(), buttons.into()); }

    let (size, max) = (get("partySize").parse::<u32>().ok(), get("partyMaxSize").parse::<u32>().ok());
    if let (Some(size), Some(max)) = (size, max) {
        if size > 0 && max >= size { a.insert("party".into(), json!({ "id": "vinny", "size": [size, max] })); }
    }

    const DAY: i64 = 86_400_000;
    let start = match cfg.str("timestampMode") {
        "now" => Some(opened),
        // Started at the last local midnight, so the timer shows the time of day.
        "time" => Some((now as i64 - (now as i64 + offset).rem_euclid(DAY)) as u64),
        "custom" => get("startTime").parse::<u64>().ok().filter(|&t| t > 0),
        _ => None,
    };
    let end = if cfg.str("timestampMode") == "custom" { get("endTime").parse::<u64>().ok().filter(|&t| t > 0) } else { None };
    let mut times = Map::new();
    if let Some(s) = start { times.insert("start".into(), s.into()); }
    if let Some(e) = end { times.insert("end".into(), e.into()); }
    if !times.is_empty() { a.insert("timestamps".into(), times.into()); }
    Ok(Value::Object(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pairs: &[(&str, &str)]) -> Config {
        let mut c = Config::new(&CustomRpc::default().options(), None);
        for (k, v) in pairs { c.set(k, (*v).into()); }
        c
    }

    #[test]
    fn needs_an_app_and_a_name() {
        assert!(activity(&cfg(&[]), 0, 0, 0).is_err());
        assert!(activity(&cfg(&[("appID", "123")]), 0, 0, 0).is_err());
        assert!(activity(&cfg(&[("appID", "12a"), ("appName", "x")]), 0, 0, 0).is_err());
    }

    #[test]
    fn builds_what_vencords_would() {
        let c = cfg(&[
            ("appID", "1365457587247779850"), ("appName", "Counter-Strike 2"), ("type", "2"),
            ("details", "Line one"), ("detailsURL", "not a link"), ("state", "Line two"),
            ("imageBig", "https://i.imgur.com/cjBUVFW.png"), ("imageBigTooltip", "CS2"),
            ("buttonOneText", "Get it on Steam"), ("buttonOneURL", "https://store.steampowered.com/app/730"),
            ("buttonTwoText", "No link"),
            ("partySize", "2"), ("partyMaxSize", "5"),
        ]);
        let a = activity(&c, 5_000, 1_000, 0).unwrap();
        assert_eq!(a["application_id"], "1365457587247779850");
        assert_eq!(a["name"], "Counter-Strike 2");
        assert_eq!(a["type"], 2);
        assert_eq!(a["details"], "Line one");
        assert!(a.get("details_url").is_none(), "only web links");
        assert_eq!(a["assets"]["large_image"], "https://i.imgur.com/cjBUVFW.png");
        assert_eq!(a["buttons"], json!([{ "label": "Get it on Steam", "url": "https://store.steampowered.com/app/730" }]));
        assert_eq!(a["party"]["size"], json!([2, 5]));
        assert_eq!(a["timestamps"], json!({ "start": 1_000 }), "since Discord opened, by default");
    }

    #[test]
    fn timestamp_modes() {
        let base = [("appID", "1"), ("appName", "x")];
        let with = |mode: &str, extra: &[(&str, &str)]| {
            let mut p = base.to_vec();
            p.push(("timestampMode", mode));
            p.extend_from_slice(extra);
            activity(&cfg(&p), 90_000_000, 1, 3_600_000).unwrap()
        };
        // 90,000,000 ms is 01:00 UTC on day 2; an hour ahead it's 02:00, so midnight was 7,200,000 ms ago.
        assert_eq!(with("time", &[])["timestamps"]["start"], 90_000_000 - 7_200_000);
        assert!(with("none", &[]).get("timestamps").is_none());
        assert_eq!(with("custom", &[("startTime", "10"), ("endTime", "20")])["timestamps"], json!({ "start": 10, "end": 20 }));
    }

    #[test]
    fn bare_links_get_https() {
        assert_eq!(web_link("github.com").as_deref(), Some("https://github.com"));
        assert_eq!(web_link("site.example.com/page?x=1").as_deref(), Some("https://site.example.com/page?x=1"));
        assert_eq!(web_link("http://a.com").as_deref(), Some("http://a.com"));
        assert_eq!(web_link("javascript://x.y"), None);
        assert_eq!(web_link("not a link"), None);
        assert_eq!(web_link("word"), None);
        assert_eq!(web_link(""), None);
    }
}
