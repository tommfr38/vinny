//! USRBG (port of Vencord's): banners from the public USRBG list, for anyone in it. Showing them
//! is the loader's work (`usrbg.rs`); this file reads the list. Research: `vault/Research/USRBG.md`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// The one server this plugin asks. No account data goes with it.
pub const SERVER: &str = "https://usrbg.is-hardly.online";
pub const LIST: &str = "https://usrbg.is-hardly.online/users";
pub const GET_YOURS: &str = "https://github.com/AutumnVN/usrbg#how-to-request-your-own-usrbg-banner";

pub struct Usrbg;

impl Plugin for Usrbg {
    fn name(&self) -> &'static str { "USRBG" }
    fn description(&self) -> &'static str { "Displays user banners from USRBG, allowing anyone to get a banner without Nitro" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("usrbg") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt {
                key: "nitroFirst", title: "Nitro First", description: "Banner to use if both Nitro and USRBG banners are present",
                kind: OptKind::Select { options: &[("true", "Nitro banner"), ("false", "USRBG banner")], default: "true" },
            },
            Opt { key: "voiceBackground", title: "Voice Background", description: "Use USRBG banners as voice chat backgrounds", kind: OptKind::Bool(true) },
            Opt { key: "getYours", title: "Get your own USRBG banner", description: "", kind: OptKind::Action },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        if ctx.config.str("nitroFirst") == "false" { ctx.tweak("usrbg-first")?; }
        if ctx.config.bool("voiceBackground") { ctx.tweak("usrbg-voice")?; }
        ctx.tweak("usrbg")
    }
}

/// USRBG's list: who has a banner, and where.
pub struct Banners { base: String, users: std::collections::HashMap<u64, Box<str>> }

impl Banners {
    pub fn read(json: &str) -> Option<Banners> {
        let list: serde_json::Value = serde_json::from_str(json).ok()?;
        let part = |key| list[key].as_str().filter(|s| plain(s, "/:"));
        let (endpoint, bucket, prefix) = (part("endpoint")?, part("bucket")?, list["prefix"].as_str().filter(|s| s.is_empty() || plain(s, "/"))?);
        // Only the server the user knows of.
        if endpoint != SERVER { return None; }
        let users = list["users"].as_object()?.iter()
            .filter_map(|(id, tag)| Some((id.parse().ok()?, tag.as_str().filter(|t| plain(t, ""))?.into()))).collect();
        Some(Banners { base: format!("{endpoint}/{bucket}/{prefix}"), users })
    }
    pub fn len(&self) -> usize { self.users.len() }
    pub fn is_empty(&self) -> bool { self.users.is_empty() }
    pub fn has(&self, user: u64) -> bool { self.users.contains_key(&user) }
    pub fn address(&self, user: u64) -> Option<String> { self.users.get(&user).map(|tag| format!("{}{user}?{tag}", self.base)) }
}

/// Letters, digits, `.`, `-`, `_` and `also`.
fn plain(text: &str, also: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c) || also.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_says_where_a_banner_is() {
        let list = |endpoint: &str| format!(r#"{{"endpoint":"{endpoint}","bucket":"usrbg","prefix":"v2/","users":{{"1":"ab12","2":"a b","x":"cd"}}}}"#);
        let b = Banners::read(&list(SERVER)).unwrap();
        assert_eq!(b.address(1).as_deref(), Some("https://usrbg.is-hardly.online/usrbg/v2/1?ab12"));
        assert_eq!((b.len(), b.has(2), b.address(3)), (1, false, None));
        for bad in [list("https://example.com"), "{}".into(), "<html>".into()] { assert!(Banners::read(&bad).is_none()); }
    }
}
