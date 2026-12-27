//! GifProviderSwitcher (port of Vencord's): the GIF picker searches Tenor or Giphy instead of
//! Klipy, which Discord uses. The loader (`gif_provider`) answers the picker's own requests with
//! what [`answer`] makes of the provider's results, in the JSON Discord expects.

use serde_json::{json, Value};

use super::reverse_image_search::encode;
use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

// Public keys, the same ones Vencord uses: from giphy.com and from the GBoard app.
const GIPHY_KEY: &str = "Gc7131jiJuvI7IdN0HZ1D7nh0ow5BU6g";
const TENOR_KEY: &str = "3Z0688EVWYKH";
/// The most either provider gives at once.
const PAGE: usize = 50;
pub const PROVIDERS: &[(&str, &str)] = &[("tenor", "Tenor"), ("giphy", "Giphy"), ("klipy", "Klipy")];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider { Tenor, Giphy }

impl Provider {
    /// Nothing for Klipy: Discord does that itself.
    pub fn named(id: &str) -> Option<Provider> { match id { "tenor" => Some(Provider::Tenor), "giphy" => Some(Provider::Giphy), _ => None } }
}

/// What the picker asks for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ask { Search(String), Suggest(String), Trending, Categories, Selected { id: String, query: String } }

type Get<'a> = &'a mut dyn FnMut(&str) -> Option<Value>;

fn giphy_lang(locale: &str) -> String {
    let locale = locale.to_lowercase();
    if locale.starts_with("zh") { return if locale.contains("tw") || locale.contains("hant") { "zh-TW" } else { "zh-CN" }.into(); }
    locale.split('-').next().unwrap_or("").into()
}

fn address(provider: Provider, path: &str, locale: &str, extra: &str) -> String {
    match provider {
        Provider::Tenor => format!("https://api.tenor.com/v1{path}?key={TENOR_KEY}&locale={}{extra}", encode(&locale.replacen('-', "_", 1).to_lowercase())),
        Provider::Giphy => format!("https://api.giphy.com/v1{path}?api_key={GIPHY_KEY}&lang={}{extra}", encode(&giphy_lang(locale))),
    }
}

fn number(v: Option<&Value>) -> u64 { v.and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)).or_else(|| x.as_str()?.parse().ok())).unwrap_or(0) }

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> { v.get(key)?.as_str().filter(|s| !s.is_empty()) }

/// A Giphy result as a Discord GIF. `webp`: Discord asked for pictures rather than videos.
fn giphy_gif(item: &Value, webp: bool) -> Option<Value> {
    let images = item.get("images")?;
    let fixed = images.get("fixed_height")?;
    let original = text(images.get("original")?, "url")?;
    let still = images.get("fixed_height_still").and_then(|s| text(s, "url")).unwrap_or(original);
    Some(json!({
        "id": text(item, "id")?, "title": text(item, "title").unwrap_or(""), "url": text(item, "url")?, "gif_src": original,
        "src": text(fixed, if webp { "webp" } else { "mp4" })?, "width": number(fixed.get("width")), "height": number(fixed.get("height")), "preview": still,
    }))
}

/// A Tenor result as a Discord GIF.
fn tenor_gif(item: &Value, webp: bool) -> Option<Value> {
    let media = item.get("media")?.get(0)?;
    let shown = media.get(if webp { "webp" } else { "tinywebm" })?;
    let size = shown.get("dims")?;
    Some(json!({
        "id": text(item, "id")?, "title": text(item, "title").or_else(|| text(item, "h1_title")).unwrap_or(""), "url": text(item, "itemurl")?,
        "gif_src": text(media.get("gif")?, "url")?, "src": text(shown, "url")?,
        "width": number(size.get(0)), "height": number(size.get(1)), "preview": text(shown, "preview").unwrap_or(""),
    }))
}

/// Up to `limit` results, page by page and each once.
fn results(provider: Provider, path: &str, locale: &str, extra: &str, limit: usize, get: Get) -> Option<Vec<Value>> {
    let (mut items, mut seen, mut pos) = (Vec::new(), std::collections::HashSet::new(), String::new());
    let mut offset = 0;
    while items.len() < limit && offset < limit {
        let page = match provider {
            Provider::Tenor if pos.is_empty() => format!("{extra}&limit={}", PAGE.min(limit - items.len())),
            Provider::Tenor => format!("{extra}&limit={}&pos={}", PAGE.min(limit - items.len()), encode(&pos)),
            Provider::Giphy => format!("{extra}&limit={}&offset={offset}", PAGE.min(limit - offset)),
        };
        let mut body = get(&address(provider, path, locale, &page))?;
        let before = items.len();
        if let Some(Value::Array(list)) = body.get_mut(if provider == Provider::Tenor { "results" } else { "data" }).map(Value::take) {
            for item in list {
                let Some(id) = text(&item, "id") else { continue };
                if items.len() < limit && seen.insert(id.to_string()) { items.push(item); }
            }
        }
        offset += PAGE;
        if provider == Provider::Tenor {
            let next = text(&body, "next").unwrap_or("");
            if items.len() == before || next.is_empty() || next == pos { break; }
            pos = next.into();
        }
    }
    Some(items)
}

/// What Discord's server would have said, had it asked this provider. `get` fetches an address
/// as JSON. Nothing when the provider didn't answer.
pub fn answer(provider: Provider, ask: &Ask, locale: &str, webp: bool, get: Get) -> Option<Value> {
    let gifs = |items: Vec<Value>| Value::Array(items.iter().filter_map(|i| match provider { Provider::Tenor => tenor_gif(i, webp), Provider::Giphy => giphy_gif(i, webp) }).collect());
    let tenor = provider == Provider::Tenor;
    match ask {
        Ask::Search(q) => results(provider, if tenor { "/search" } else { "/gifs/search" }, locale, &format!("&q={}", encode(q)), 100, get).map(gifs),
        Ask::Trending => results(provider, if tenor { "/trending" } else { "/gifs/trending" }, locale, "", 50, get).map(gifs),
        Ask::Suggest(q) => {
            let body = get(&address(provider, if tenor { "/search_suggestions" } else { "/gifs/search/tags" }, locale, &format!("&q={}&limit=5", encode(q))))?;
            let list = body.get(if tenor { "results" } else { "data" }).and_then(Value::as_array).cloned().unwrap_or_default();
            Some(Value::Array(list.iter().filter_map(|t| if tenor { Some(t) } else { t.get("name") }).filter(|t| t.is_string()).cloned().collect()))
        }
        Ask::Categories => {
            let body = get(&if tenor { address(provider, "/categories", locale, "&type=featured") } else { address(provider, "/gifs/categories", locale, "") })?;
            let categories: Vec<Value> = body.get(if tenor { "tags" } else { "data" })?.as_array()?.iter().filter_map(|c| {
                let (name, src) = if tenor { (text(c, "searchterm")?, text(c, "image")?) } else { (text(c, "name")?, text(c.get("gif")?.get("images")?.get("fixed_height")?, "url")?) };
                Some(json!({"name": name, "src": src}))
            }).collect();
            let first = categories.first()?.get("src")?.clone();
            Some(json!({"categories": categories, "gifs": [{"src": first}]}))
        }
        // Giphy has nothing to tell.
        Ask::Selected { id, query } if tenor => get(&address(provider, "/registershare", locale, &format!("&id={}&q={}", encode(id), encode(query)))),
        Ask::Selected { .. } => Some(Value::Null),
    }
}

pub struct GifProviderSwitcher;

impl Plugin for GifProviderSwitcher {
    fn name(&self) -> &'static str { "GifProviderSwitcher" }
    fn description(&self) -> &'static str { "Allows you to use Tenor or Giphy GIF search instead of Klipy" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("gifProviderSwitcher") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "provider", title: "Provider", description: "The provider to use. You can also change this directly in the GIF picker", kind: OptKind::Select { options: PROVIDERS, default: "tenor" } }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = format!("gif-provider-{}", ctx.config.str("provider"));
        ctx.tweak(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(provider: Provider, ask: Ask, webp: bool, pages: &[&str]) -> (Option<Value>, Vec<String>) {
        let mut asked = Vec::new();
        let got = answer(provider, &ask, "en-US", webp, &mut |url| { asked.push(url.to_string()); serde_json::from_str(pages.get(asked.len() - 1)?).ok() });
        (got, asked)
    }

    #[test]
    fn giphy_search_takes_two_pages_and_each_gif_once() {
        let cat = r#"{"id":"a","title":"Cat","url":"https://giphy.com/a","images":{"original":{"url":"https://o.gif"},"fixed_height":{"url":"https://f.gif","mp4":"https://f.mp4","webp":"https://f.webp","width":"200","height":"100"},"fixed_height_still":{"url":"https://s.gif"}}}"#;
        let page = format!(r#"{{"data":[{cat},{{"id":"broken"}}]}}"#);
        let (got, asked) = run(Provider::Giphy, Ask::Search("cat dance".into()), false, &[&page, &page]);
        assert_eq!(got.unwrap(), json!([{"id":"a","title":"Cat","url":"https://giphy.com/a","gif_src":"https://o.gif","src":"https://f.mp4","width":200,"height":100,"preview":"https://s.gif"}]));
        assert_eq!(asked.len(), 2);
        assert!(asked[0].contains("/gifs/search?") && asked[0].contains("&lang=en&q=cat%20dance&limit=50&offset=0") && asked[1].ends_with("&limit=50&offset=50"), "{asked:?}");
        assert_eq!(run(Provider::Giphy, Ask::Trending, true, &[&page]).0.unwrap()[0]["src"], "https://f.webp");
    }

    #[test]
    fn tenor_follows_its_pages_until_they_end() {
        let gif = |id: &str| format!(r#"{{"id":"{id}","title":"","h1_title":"Hi","itemurl":"https://tenor.com/t","media":[{{"gif":{{"url":"https://g.gif"}},"tinywebm":{{"url":"https://m.webm","dims":[320,240],"preview":"https://p.png"}}}}]}}"#);
        let (one, two) = (format!(r#"{{"next":"5","results":[{}]}}"#, gif("a")), format!(r#"{{"next":"5","results":[{},{}]}}"#, gif("a"), gif("b")));
        let (got, asked) = run(Provider::Tenor, Ask::Search("x".into()), false, &[&one, &two]);
        let got = got.unwrap();
        assert_eq!((got.as_array().unwrap().len(), &got[0]["src"], &got[0]["title"], &got[0]["width"]), (2, &json!("https://m.webm"), &json!("Hi"), &json!(320)));
        assert!(asked.len() == 2 && asked[0].contains("&locale=en_us&q=x&limit=50") && asked[1].ends_with("&limit=50&pos=5"), "{asked:?}");
        assert!(run(Provider::Tenor, Ask::Trending, false, &[]).0.is_none(), "no answer");
    }

    #[test]
    fn suggestions_categories_and_picks() {
        assert_eq!(run(Provider::Tenor, Ask::Suggest("ca".into()), false, &[r#"{"results":["cat","car"]}"#]).0.unwrap(), json!(["cat", "car"]));
        assert_eq!(run(Provider::Giphy, Ask::Suggest("ca".into()), false, &[r#"{"data":[{"name":"cat"},{}]}"#]).0.unwrap(), json!(["cat"]));
        let want = json!({"categories":[{"name":"happy","src":"https://h.gif"}],"gifs":[{"src":"https://h.gif"}]});
        let (got, asked) = run(Provider::Tenor, Ask::Categories, false, &[r#"{"tags":[{"searchterm":"happy","image":"https://h.gif"}]}"#]);
        assert_eq!(got.unwrap(), want);
        assert!(asked[0].ends_with("&type=featured"));
        assert_eq!(run(Provider::Giphy, Ask::Categories, false, &[r#"{"data":[{"name":"none"},{"name":"happy","gif":{"images":{"fixed_height":{"url":"https://h.gif"}}}}]}"#]).0.unwrap(), want);
        assert!(run(Provider::Giphy, Ask::Categories, false, &[r#"{"data":[]}"#]).0.is_none());
        let pick = Ask::Selected { id: "7".into(), query: "a b".into() };
        assert!(run(Provider::Tenor, pick.clone(), false, &["{}"]).1[0].contains("/registershare?") );
        assert!(run(Provider::Giphy, pick, false, &[]).1.is_empty(), "Giphy isn't told");
    }

    #[test]
    fn languages_and_providers() {
        assert_eq!(["en-US", "zh-TW", "zh-CN", "de"].map(giphy_lang), ["en", "zh-TW", "zh-CN", "de"]);
        assert_eq!(["tenor", "giphy", "klipy"].map(Provider::named), [Some(Provider::Tenor), Some(Provider::Giphy), None]);
    }
}
