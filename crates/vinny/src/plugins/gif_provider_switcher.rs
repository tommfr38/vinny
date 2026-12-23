//! GifProviderSwitcher (port of Vencord's): search GIFs with Tenor or Giphy instead
//! of Discord's Klipy. Vinny swaps the GIF picker's `/gifs/*` responses for the
//! chosen provider's results, converted to Discord's shape; a switcher sits in the
//! GIF picker.

use std::rc::Rc;

use serde_json::{json, Value};

use super::reverse_image_search::encode;
use crate::core::{Category, Config, Ctx, Effect, Opt, OptKind, Plugin, Route, Swap, Widget};

// Public keys from the providers' own websites (the same ones Vencord uses).
const GIPHY_KEY: &str = "Gc7131jiJuvI7IdN0HZ1D7nh0ow5BU6g";
const TENOR_KEY: &str = "3Z0688EVWYKH";
const LIMIT: u32 = 50;
const PROVIDERS: &[(&str, &str)] = &[("tenor", "Tenor"), ("giphy", "Giphy"), ("klipy", "Klipy")];

fn q<'a>(query: &'a [(String, String)], key: &str) -> Option<&'a str> {
    query.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn num(v: Option<&Value>) -> u64 { v.and_then(|x| x.as_u64().or_else(|| x.as_str()?.parse().ok())).unwrap_or(0) }

/// A Giphy result as a Discord GIF.
pub fn giphy_gif(item: &Value, format: &str) -> Option<Value> {
    let images = item.get("images")?;
    let fixed = images.get("fixed_height")?;
    let original = images.get("original")?.get("url")?.as_str()?;
    let src = fixed.get(format).or_else(|| fixed.get("url"))?.as_str()?;
    let preview = images.get("fixed_height_still").and_then(|s| s.get("url")).and_then(Value::as_str).unwrap_or(original);
    Some(json!({
        "id": item.get("id")?, "title": item.get("title").cloned().unwrap_or_default(), "url": item.get("url")?,
        "gif_src": original, "src": src, "width": num(fixed.get("width")), "height": num(fixed.get("height")), "preview": preview,
    }))
}

/// A Tenor result as a Discord GIF.
pub fn tenor_gif(item: &Value, format: &str) -> Option<Value> {
    let media = item.get("media")?.get(0)?;
    let gif = media.get("gif")?;
    let m = media.get(format).or_else(|| media.get("mp4"))?;
    let dims = m.get("dims")?;
    Some(json!({
        "id": item.get("id")?, "title": item.get("title").or_else(|| item.get("h1_title")).cloned().unwrap_or_default(),
        "url": item.get("itemurl")?, "gif_src": gif.get("url")?, "src": m.get("url")?,
        "width": num(dims.get(0)), "height": num(dims.get(1)), "preview": m.get("preview").cloned().unwrap_or_default(),
    }))
}

fn gifs(list: Option<&Value>, f: fn(&Value, &str) -> Option<Value>, format: &str) -> Vec<Value> {
    list.and_then(Value::as_array).into_iter().flatten().filter_map(|i| f(i, format)).collect()
}

/// Builds the swap for one picker request.
pub fn swap(provider: &str, path: &str, query: &[(String, String)]) -> Option<Swap> {
    let format = match q(query, "media_format") { Some(f) if f.contains("webp") => "webp", _ => "mp4" }.to_string();
    let text = encode(q(query, "q").unwrap_or(""));
    let (url, map): (String, Rc<dyn Fn(&str) -> Option<Value>>) = match (provider, path) {
        ("giphy", "/gifs/search") => (format!("https://api.giphy.com/v1/gifs/search?api_key={GIPHY_KEY}&q={text}&limit={LIMIT}"),
            Rc::new(move |b| Some(Value::Array(gifs(serde_json::from_str::<Value>(b).ok()?.get("data"), giphy_gif, &format))))),
        ("giphy", "/gifs/trending-gifs") => (format!("https://api.giphy.com/v1/gifs/trending?api_key={GIPHY_KEY}&limit={LIMIT}"),
            Rc::new(move |b| Some(Value::Array(gifs(serde_json::from_str::<Value>(b).ok()?.get("data"), giphy_gif, &format))))),
        ("giphy", "/gifs/suggest") => (format!("https://api.giphy.com/v1/gifs/search/tags?api_key={GIPHY_KEY}&q={text}&limit=5"),
            Rc::new(|b| Some(Value::Array(serde_json::from_str::<Value>(b).ok()?.get("data")?.as_array()?.iter().filter_map(|t| t.get("name").cloned()).collect())))),
        ("giphy", "/gifs/trending") => (format!("https://api.giphy.com/v1/gifs/categories?api_key={GIPHY_KEY}"),
            Rc::new(|b| {
                let cats: Vec<Value> = serde_json::from_str::<Value>(b).ok()?.get("data")?.as_array()?.iter().filter_map(|c| {
                    let src = c.get("gif")?.get("images")?.get("fixed_height")?.get("url")?;
                    Some(json!({"name": c.get("name")?, "src": src}))
                }).collect();
                let first = cats.first()?.get("src")?.clone();
                Some(json!({"categories": cats, "gifs": [{"src": first}]}))
            })),
        ("tenor", "/gifs/search") => (format!("https://api.tenor.com/v1/search?key={TENOR_KEY}&q={text}&limit={LIMIT}"),
            Rc::new(move |b| Some(Value::Array(gifs(serde_json::from_str::<Value>(b).ok()?.get("results"), tenor_gif, &format))))),
        ("tenor", "/gifs/trending-gifs") => (format!("https://api.tenor.com/v1/trending?key={TENOR_KEY}&limit={LIMIT}"),
            Rc::new(move |b| Some(Value::Array(gifs(serde_json::from_str::<Value>(b).ok()?.get("results"), tenor_gif, &format))))),
        ("tenor", "/gifs/suggest") => (format!("https://api.tenor.com/v1/search_suggestions?key={TENOR_KEY}&q={text}&limit=5"),
            Rc::new(|b| serde_json::from_str::<Value>(b).ok()?.get("results").cloned())),
        ("tenor", "/gifs/trending") => (format!("https://api.tenor.com/v1/categories?key={TENOR_KEY}"),
            Rc::new(|b| {
                let cats: Vec<Value> = serde_json::from_str::<Value>(b).ok()?.get("tags")?.as_array()?.iter()
                    .filter_map(|t| Some(json!({"name": t.get("searchterm")?, "src": t.get("image")?}))).collect();
                let first = cats.first()?.get("src")?.clone();
                Some(json!({"categories": cats, "gifs": [{"src": first}]}))
            })),
        _ => return None,
    };
    Some(Swap { url, map })
}

pub struct GifProviderSwitcher;

impl Plugin for GifProviderSwitcher {
    fn name(&self) -> &'static str { "GifProviderSwitcher" }
    fn description(&self) -> &'static str { "Search GIFs with Tenor or Giphy instead of Klipy" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("gifProviderSwitcher") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "provider", title: "GIF provider", description: "You can also switch it in the GIF picker", kind: OptKind::Select { options: PROVIDERS, default: "tenor" } }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.intercept_responses(1, Route::Gifs)?;
        ctx.mount(0, "gif-picker")
    }
    fn swap_response(&self, _: u16, _: Route, path: &str, query: &[(String, String)], cfg: &Config) -> Option<Swap> {
        swap(cfg.str("provider"), path, query)
    }
    fn widget(&self, _: u16, cfg: &Config) -> Option<Widget> {
        let now = cfg.str("provider");
        Some(Widget::Row(PROVIDERS.iter().enumerate().map(|(i, (id, label))| Widget::Button { tag: i as u32 + 1, label: (*label).into(), active: *id == now }).collect()))
    }
    fn on_widget(&self, tag: u16, _: &Config) -> Vec<Effect> {
        let Some((id, _)) = PROVIDERS.get(usize::from(tag).wrapping_sub(1)) else { return vec![] };
        vec![Effect::SetOwnOption { by: "", key: "provider", value: Value::String((*id).into()) }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(pairs: &[(&str, &str)]) -> Vec<(String, String)> { pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }

    #[test]
    fn giphy_search() {
        let s = swap("giphy", "/gifs/search", &query(&[("q", "cat dance"), ("media_format", "mp4")])).unwrap();
        assert!(s.url.starts_with("https://api.giphy.com/v1/gifs/search?") && s.url.contains("q=cat%20dance"), "{}", s.url);
        let body = r#"{"data":[{"id":"a","title":"Cat","url":"https://giphy.com/a","images":{"original":{"url":"https://o.gif"},"fixed_height":{"url":"https://f.gif","mp4":"https://f.mp4","width":"200","height":"100"},"fixed_height_still":{"url":"https://s.gif"}}},{"id":"broken"}]}"#;
        assert_eq!((s.map)(body).unwrap(), json!([{"id":"a","title":"Cat","url":"https://giphy.com/a","gif_src":"https://o.gif","src":"https://f.mp4","width":200,"height":100,"preview":"https://s.gif"}]));
    }

    #[test]
    fn tenor_trending_and_suggest() {
        let s = swap("tenor", "/gifs/trending-gifs", &[]).unwrap();
        let body = r#"{"results":[{"id":"t","h1_title":"Hi","itemurl":"https://tenor.com/t","media":[{"gif":{"url":"https://g.gif"},"mp4":{"url":"https://m.mp4","dims":[320,240],"preview":"https://p.png"}}]}]}"#;
        assert_eq!((s.map)(body).unwrap()[0]["src"], "https://m.mp4");
        let s = swap("tenor", "/gifs/suggest", &query(&[("q", "ca")])).unwrap();
        assert_eq!((s.map)(r#"{"results":["cat","car"]}"#).unwrap(), json!(["cat", "car"]));
        let s = swap("tenor", "/gifs/trending", &[]).unwrap();
        assert_eq!((s.map)(r#"{"tags":[{"searchterm":"happy","image":"https://h.gif"}]}"#).unwrap(), json!({"categories":[{"name":"happy","src":"https://h.gif"}],"gifs":[{"src":"https://h.gif"}]}));
        assert!(swap("klipy", "/gifs/search", &[]).is_none(), "Klipy is Discord's own");
    }

    #[test]
    fn switcher() {
        let p = GifProviderSwitcher;
        let cfg = Config::new(&p.options(), None);
        let Some(Widget::Row(b)) = p.widget(0, &cfg) else { panic!() };
        assert_eq!(b[0], Widget::Button { tag: 1, label: "Tenor".into(), active: true });
        assert_eq!(p.on_widget(2, &cfg), vec![Effect::SetOwnOption { by: "", key: "provider", value: "giphy".into() }]);
    }
}
