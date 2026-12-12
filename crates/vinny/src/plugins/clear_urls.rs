//! ClearURLs (port of Vencord's): removes tracking parameters from links you send.
//! Vencord downloads the ClearURLs rule list at start; Vinny ships the common rules
//! built in (no network), plus your own extra parameters.

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, Verdict};

/// Query parameters removed from every link. Names ending in `*` are prefixes.
const GLOBAL: &[&str] = &[
    "utm_*", "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "mc_cid", "mc_eid", "_ga", "_gl",
    "yclid", "igshid", "igsh", "ref_src", "ref_url", "twclid", "ttclid", "mkt_tok", "oly_anon_id", "oly_enc_id",
    "_hsenc", "_hsmi", "vero_id", "wickedid", "rb_clickid", "s_cid", "__twitter_impression", "trk", "trkCampaign",
    "sc_campaign", "sc_channel", "sc_content", "sc_medium", "sc_outcome", "sc_geo", "sc_country", "ncid", "spm",
];

/// Parameters removed only on some sites: (host suffix, params).
const PER_SITE: &[(&str, &[&str])] = &[
    ("youtube.com", &["si", "feature", "pp"]),
    ("youtu.be", &["si", "feature"]),
    ("open.spotify.com", &["si", "context", "nd"]),
    ("twitter.com", &["s", "t", "ref_src"]),
    ("x.com", &["s", "t"]),
    ("instagram.com", &["igsh", "img_index"]),
    ("tiktok.com", &["_r", "_t", "is_from_webapp", "sender_device", "sender_web_id", "is_copy_url"]),
    ("amazon.", &["ref", "ref_", "pd_rd_*", "pf_rd_*", "qid", "sr", "keywords", "crid", "sprefix", "dib", "dib_tag", "content-id", "psc"]),
    ("reddit.com", &["share_id", "utm_name", "rdt"]),
    ("facebook.com", &["mibextid", "__tn__", "__cft__*"]),
    ("linkedin.com", &["trackingId", "refId", "lipi"]),
    ("google.", &["ved", "ei", "sei", "gs_lcp", "gs_lp", "sclient", "oq", "uact", "sxsrf", "aqs", "sourceid", "biw", "bih"]),
];

fn matches(rule: &str, param: &str) -> bool {
    // Case-insensitive, like Vencord's /i rules.
    match rule.strip_suffix('*') {
        Some(prefix) => param.len() >= prefix.len() && param.is_char_boundary(prefix.len()) && param[..prefix.len()].eq_ignore_ascii_case(prefix),
        None => param.eq_ignore_ascii_case(rule),
    }
}

fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest[..end].rsplit('@').next().unwrap_or("");
    // Drop a port ("youtube.com:443"), but keep IPv6 literals ("[::1]:80") intact enough.
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.ends_with(']') && !host.contains(':') && port.bytes().all(|b| b.is_ascii_digit()) => host,
        Some((host, port)) if host.ends_with(']') && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => authority,
    }
}

/// "youtube.com" matches it and its subdomains; "amazon." matches any amazon.<tld>.
fn site_matches(rule: &str, host: &str) -> bool {
    if rule.ends_with('.') {
        host.starts_with(rule) || host.contains(&format!(".{rule}"))
    } else {
        host == rule || host.ends_with(&format!(".{rule}"))
    }
}

/// Cleans one URL. Leaves it alone if it has no query.
pub fn clean_url(url: &str, extra: &[&str]) -> String {
    let (before_hash, hash) = url.split_once('#').map_or((url, None), |(a, b)| (a, Some(b)));
    let Some((base, query)) = before_hash.split_once('?') else { return url.into() };
    let host = host_of(base).to_ascii_lowercase();
    let site: Vec<&str> = PER_SITE
        .iter()
        .filter(|(rule, _)| site_matches(rule, &host))
        .flat_map(|(_, p)| p.iter().copied())
        .collect();
    let kept: Vec<&str> = query
        .split('&')
        .filter(|kv| {
            let key = kv.split('=').next().unwrap_or("");
            !key.is_empty() && !GLOBAL.iter().chain(site.iter()).chain(extra.iter()).any(|r| matches(r, key))
        })
        .collect();
    let mut out = base.to_string();
    if !kept.is_empty() { out.push('?'); out.push_str(&kept.join("&")); }
    if let Some(h) = hash { out.push('#'); out.push_str(h); }
    out
}

/// Cleans every http(s) link in a message, like Vencord's regex
/// `https?://[^\s<]+[^<.,:;"'>)|\]\s]` (trailing punctuation stays outside the link).
pub fn clean_message(text: &str, extra: &[&str]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("http") {
        let candidate = &rest[start..];
        if !(candidate.starts_with("http://") || candidate.starts_with("https://")) {
            out.push_str(&rest[..start + 4]);
            rest = &rest[start + 4..];
            continue;
        }
        out.push_str(&rest[..start]);
        let mut end = candidate.find(|c: char| c.is_whitespace() || c == '<').unwrap_or(candidate.len());
        while end > 0 && candidate[..end].ends_with(['.', ',', ':', ';', '"', '\'', '>', ')', '|', ']']) { end -= 1; }
        out.push_str(&clean_url(&candidate[..end], extra));
        rest = &candidate[end..];
    }
    out.push_str(rest);
    out
}

pub struct ClearUrls;

impl Plugin for ClearUrls {
    fn name(&self) -> &'static str { "ClearURLs" }
    fn description(&self) -> &'static str { "Automatically removes tracking elements from URLs you send" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("clearURLs") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "extra", title: "Extra parameters", description: "More query parameters to remove, separated by commas (end with * for a prefix)", kind: OptKind::Text("") }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hook_send(0) }
    fn on_send(&self, _: u16, text: &str, cfg: &Config) -> Verdict {
        if !text.contains("http") { return Verdict::Keep; }
        let extra: Vec<&str> = cfg.str("extra").split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let cleaned = clean_message(text, &extra);
        if cleaned == text { Verdict::Keep } else { Verdict::Replace(cleaned) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_trackers_keeps_the_rest() {
        assert_eq!(clean_url("https://example.com/a?utm_source=x&id=5&fbclid=y", &[]), "https://example.com/a?id=5");
        assert_eq!(clean_url("https://example.com/a?utm_source=x", &[]), "https://example.com/a");
        assert_eq!(clean_url("https://example.com/a?x=1#frag", &[]), "https://example.com/a?x=1#frag");
        assert_eq!(clean_url("https://example.com/a?utm_medium=1#frag", &[]), "https://example.com/a#frag");
    }

    #[test]
    fn per_site_rules_only_apply_on_that_site() {
        assert_eq!(clean_url("https://www.youtube.com/watch?v=abc&si=track", &[]), "https://www.youtube.com/watch?v=abc");
        assert_eq!(clean_url("https://youtu.be/abc?si=track", &[]), "https://youtu.be/abc");
        assert_eq!(clean_url("https://example.com/?si=keep", &[]), "https://example.com/?si=keep");
        assert_eq!(clean_url("https://www.amazon.co.uk/dp/B0?ref_=x&th=1", &[]), "https://www.amazon.co.uk/dp/B0?th=1");
    }

    #[test]
    fn cleans_links_inside_text_and_keeps_punctuation() {
        let msg = "look (https://example.com/?utm_source=a), and https://x.com/u/status/1?s=20&t=abc.";
        assert_eq!(clean_message(msg, &[]), "look (https://example.com/), and https://x.com/u/status/1.");
        assert_eq!(clean_message("no links here, httpfoo", &[]), "no links here, httpfoo");
        assert_eq!(clean_message("<https://example.com/?gclid=1>", &[]), "<https://example.com/>");
    }

    #[test]
    fn case_and_ports() {
        assert_eq!(clean_url("https://e.com/?UTM_Source=x&a=1", &[]), "https://e.com/?a=1");
        assert_eq!(clean_url("https://www.youtube.com:443/watch?v=1&si=x", &[]), "https://www.youtube.com:443/watch?v=1");
        assert_eq!(clean_url("https://user@youtu.be/x?si=1", &[]), "https://user@youtu.be/x");
        assert_eq!(clean_url("https://é.com/?ü=1&utm_x=2", &[]), "https://é.com/?ü=1");
    }

    #[test]
    fn extra_params_from_settings() {
        assert_eq!(clean_url("https://e.com/?mine=1&ok=2", &["mine"]), "https://e.com/?ok=2");
        assert_eq!(clean_url("https://e.com/?ab_x=1&ok=2", &["ab_*"]), "https://e.com/?ok=2");
    }
}
