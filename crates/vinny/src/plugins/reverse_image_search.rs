//! ReverseImageSearch (port of Vencord's, by Ven and Nuckyz): "Search Image" with a submenu of
//! search engines, in the menu of an image. The host draws it (`picture_menu.rs`).

use crate::core::{Category, Ctx, Plugin};

/// Name, the item's id, and the address that the image's goes behind. In Vencord's order.
pub const ENGINES: [(&str, &str, &str); 7] = [
    ("Google", "search-image-Google", "https://lens.google.com/uploadbyurl?url="),
    ("Yandex", "search-image-Yandex", "https://yandex.com/images/search?rpt=imageview&url="),
    ("SauceNAO", "search-image-SauceNAO", "https://saucenao.com/search.php?url="),
    ("IQDB", "search-image-IQDB", "https://iqdb.org/?url="),
    ("Bing", "search-image-Bing", "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:"),
    ("TinEye", "search-image-TinEye", "https://www.tineye.com/search?url="),
    ("ImgOps", "search-image-ImgOps", "https://imgops.com/start?url="),
];

/// Where each engine searches for the image at `src`, in the order of [`ENGINES`].
pub fn searches(src: &str) -> [String; ENGINES.len()] {
    let src = encode(src);
    ENGINES.map(|(_, _, engine)| format!("{engine}{src}"))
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
    fn description(&self) -> &'static str { "Adds ImageSearch to image context menus" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("reverseImageSearch") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("reverse-image-search") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_gets_the_whole_address() {
        let all = searches("https://cdn/a.png?x=1&y=2");
        assert_eq!(all[2], "https://saucenao.com/search.php?url=https%3A%2F%2Fcdn%2Fa.png%3Fx%3D1%26y%3D2");
        assert_eq!(all[4], "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:https%3A%2F%2Fcdn%2Fa.png%3Fx%3D1%26y%3D2");
        for ((name, id, engine), url) in ENGINES.iter().zip(&all) {
            assert_eq!(*id, format!("search-image-{name}"));
            assert!(url.starts_with(engine));
        }
    }
}
