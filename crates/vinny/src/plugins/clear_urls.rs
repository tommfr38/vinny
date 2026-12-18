//! ClearURLs (port of Vencord's): removes tracking parameters from links you send, and from
//! the text of an edit you save.
//!
//! Vencord downloads the ClearURLs rule list (`data.min.json`: providers with a `urlPattern`,
//! `rules`, `rawRules` and `exceptions`) when it starts. Vinny's plugins have no network, so the
//! same file ships with Vinny ([`LIST`], `data/clearurls/`, LGPL-3.0) and all of it is used
//! ([`Rules::shipped`]). Everything else is Vencord's: [`Rules::clean`] is its `replacer`,
//! [`Rules::clean_message`] its `cleanMessage`, [`Rules::from_json`] its `createRules`.
//!
//! Vencord parses each link with the browser's `URL` class and writes it back with
//! `url.toString()`; [`weburl`] does the same for `http` and `https` links (see its notes for
//! the few forms it leaves alone).

use std::cell::RefCell;

use serde_json::Value;

use crate::core::{Category, Clock, Config, Ctx, Level, Opt, OptKind, Plugin, Verdict};
use crate::plugins::text_replace::JsRegex;
use crate::plugins::unindent::is_js_space;

/// The tests' small list (the shipped one is [`LIST`]): query parameters removed from every
/// link. Names ending in `*` are prefixes.
#[cfg(test)]
const GLOBAL: &[&str] = &[
    "utm_*", "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "mc_cid", "mc_eid", "_ga", "_gl",
    "yclid", "igshid", "igsh", "ref_src", "ref_url", "twclid", "ttclid", "mkt_tok", "oly_anon_id", "oly_enc_id",
    "_hsenc", "_hsmi", "vero_id", "wickedid", "rb_clickid", "s_cid", "__twitter_impression", "trk", "trkCampaign",
    "sc_campaign", "sc_channel", "sc_content", "sc_medium", "sc_outcome", "sc_geo", "sc_country", "ncid", "spm",
];

/// The tests' small list: parameters removed only on some sites (host suffix, params).
#[cfg(test)]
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

// ------------------------------------------------------------------ URLs

/// The WHATWG `URL` parser and serializer for `http` and `https` links, as far as links in a
/// chat message need it. Checked against node's `URL` on thousands of generated links.
///
/// Left alone, because Vinny can't write them exactly as the browser does: addresses in
/// `[…]` (IPv6), and host names with letters that Unicode mapping (UTS 46) changes beyond
/// lower-casing, such as full-width letters. For those [`parse`] says [`Fail::Unsupported`].
pub mod weburl {
    /// Why a link has no [`Url`].
    #[derive(Debug, PartialEq, Eq)]
    pub enum Fail {
        /// `new URL(...)` throws.
        Invalid,
        /// It would parse, but Vinny can't write it back the way the browser does.
        Unsupported,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Url {
        https: bool,
        username: String,
        password: String,
        host: String,
        port: Option<u16>,
        path: String,
        /// `Some("")` for a bare `?`.
        pub query: Option<String>,
        fragment: Option<String>,
    }

    fn c0(c: char) -> bool { (c as u32) < 0x20 || (c as u32) > 0x7e }
    fn fragment_set(c: char) -> bool { c0(c) || " \"<>`".contains(c) }
    fn query_set(c: char) -> bool { c0(c) || " \"#<>'".contains(c) }
    fn path_set(c: char) -> bool { c0(c) || " \"#<>?`{}^".contains(c) }
    fn userinfo_set(c: char) -> bool { path_set(c) || "/:;=@[\\]|".contains(c) }

    fn encode(s: &str, set: fn(char) -> bool) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if set(c) {
                let mut b = [0u8; 4];
                for byte in c.encode_utf8(&mut b).bytes() { out.push_str(&format!("%{byte:02X}")); }
            } else { out.push(c); }
        }
        out
    }

    /// Percent-decoding of bytes; a `%` not followed by two hex digits stays.
    pub fn percent_decode(s: &str) -> Vec<u8> {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            let hex = |x: u8| (x as char).to_digit(16);
            match (b[i], b.get(i + 1).and_then(|x| hex(*x)), b.get(i + 2).and_then(|x| hex(*x))) {
                (b'%', Some(h), Some(l)) => { out.push((h * 16 + l) as u8); i += 3; }
                (c, ..) => { out.push(c); i += 1; }
            }
        }
        out
    }

    // --- Punycode (RFC 3492), encoding only.
    fn punycode(input: &str) -> Option<String> {
        const BASE: u32 = 36;
        let adapt = |mut delta: u32, n: u32, first: bool| {
            delta = if first { delta / 700 } else { delta / 2 };
            delta += delta / n;
            let mut k = 0;
            while delta > ((BASE - 1) * 26) / 2 { delta /= BASE - 1; k += BASE; }
            k + (BASE * delta) / (delta + 38)
        };
        let digit = |d: u32| char::from_u32(if d < 26 { d + 97 } else { d + 22 }).unwrap_or('a');
        let chars: Vec<u32> = input.chars().map(|c| c as u32).collect();
        let mut out: String = input.chars().filter(char::is_ascii).collect();
        let b = out.len() as u32;
        let mut h = b;
        if b > 0 { out.push('-'); }
        let (mut n, mut delta, mut bias) = (128u32, 0u32, 72u32);
        while (h as usize) < chars.len() {
            let m = chars.iter().copied().filter(|c| *c >= n).min()?;
            delta = delta.checked_add((m - n).checked_mul(h + 1)?)?;
            n = m;
            for &c in &chars {
                if c < n { delta = delta.checked_add(1)?; }
                if c == n {
                    let mut q = delta;
                    let mut k = BASE;
                    loop {
                        let t = if k <= bias { 1 } else if k >= bias + 26 { 26 } else { k - bias };
                        if q < t { break; }
                        out.push(digit(t + (q - t) % (BASE - t)));
                        q = (q - t) / (BASE - t);
                        k += BASE;
                    }
                    out.push(digit(q));
                    bias = adapt(delta, h + 1, h == b);
                    delta = 0;
                    h += 1;
                }
            }
            delta += 1;
            n += 1;
        }
        Some(out)
    }

    /// The host as the browser writes it: lower case, Unicode labels as `xn--…`.
    fn domain_to_ascii(host: &str) -> Result<String, Fail> {
        let lower = host.to_lowercase();
        if lower.is_ascii() { return Ok(lower); }
        // Only letters that UTS 46 leaves as they are once lower-cased. Its table also folds
        // compatibility forms (full-width letters, ligatures like "ǆ", marks); those aren't listed here.
        let plain = |c: char| c.is_ascii() || matches!(c,
            '\u{df}'..='\u{ff}' | '\u{101}'..='\u{131}' | '\u{134}'..='\u{13e}' | '\u{141}'..='\u{148}' | '\u{14b}'..='\u{17e}'
            | '\u{3b1}'..='\u{3c9}' | '\u{430}'..='\u{45f}' | '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}'
            | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}')
            && c != '\u{f7}';
        if !lower.chars().all(plain) { return Err(Fail::Unsupported); }
        lower
            .split('.')
            .map(|label| if label.is_ascii() { Some(label.to_string()) } else { punycode(label).map(|p| format!("xn--{p}")) })
            .collect::<Option<Vec<_>>>()
            .map(|l| l.join("."))
            .ok_or(Fail::Unsupported)
    }

    fn ipv4_number(s: &str) -> Option<u64> {
        if s.is_empty() { return None; }
        let (digits, radix) = match s.get(..2) {
            Some("0x" | "0X") => (&s[2..], 16),
            _ if s.len() > 1 && s.starts_with('0') => (&s[1..], 8),
            _ => (s, 10),
        };
        if digits.is_empty() { return Some(0); }
        u64::from_str_radix(digits, radix).ok()
    }

    /// `host` already ASCII and lower case: the IPv4 address it spells, if it ends in a number.
    fn host_or_ipv4(host: &str) -> Result<String, Fail> {
        let mut parts: Vec<&str> = host.split('.').collect();
        if parts.last() == Some(&"") && parts.len() > 1 { parts.pop(); }
        let last = parts.last().copied().unwrap_or("");
        let numeric = !last.is_empty() && (last.bytes().all(|b| b.is_ascii_digit()) || last.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("0x")) && last[2..].bytes().all(|b| b.is_ascii_hexdigit()));
        if !numeric { return Ok(host.to_string()); }
        if parts.len() > 4 { return Err(Fail::Invalid); }
        let nums: Vec<u64> = parts.iter().map(|p| ipv4_number(p)).collect::<Option<_>>().ok_or(Fail::Invalid)?;
        let (&last, front) = nums.split_last().ok_or(Fail::Invalid)?;
        if front.iter().any(|n| *n > 255) || last >= 256u64.pow(5 - nums.len() as u32) { return Err(Fail::Invalid); }
        let mut addr = last;
        for (i, n) in front.iter().enumerate() { addr += n * 256u64.pow(3 - i as u32); }
        Ok(format!("{}.{}.{}.{}", addr >> 24, (addr >> 16) & 255, (addr >> 8) & 255, addr & 255))
    }

    /// `new URL(s)` for text that starts with `http://` or `https://`.
    pub fn parse(s: &str) -> Result<Url, Fail> {
        let (https, rest) = match (s.strip_prefix("https:"), s.strip_prefix("http:")) {
            (Some(r), _) => (true, r),
            (_, Some(r)) => (false, r),
            _ => return Err(Fail::Invalid),
        };
        // "special authority ignore slashes": any number of / and \ after the scheme.
        let rest = rest.trim_start_matches(['/', '\\']);
        let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        let (creds, hostport) = match authority.rfind('@') { Some(at) => (&authority[..at], &authority[at + 1..]), None => ("", authority) };
        if hostport.starts_with('[') { return Err(Fail::Unsupported); }
        let (host, port) = match hostport.find(':') { Some(i) => (&hostport[..i], Some(&hostport[i + 1..])), None => (hostport, None) };
        if host.is_empty() { return Err(Fail::Invalid); }
        let decoded = String::from_utf8_lossy(&percent_decode(host)).into_owned();
        let ascii = domain_to_ascii(&decoded)?;
        let forbidden = |c: char| (c as u32) <= 0x20 || c == '\u{7f}' || "#/:<>?@[\\]^|%".contains(c);
        if ascii.is_empty() || ascii.chars().any(forbidden) { return Err(Fail::Invalid); }
        let host = host_or_ipv4(&ascii)?;
        let port = match port {
            None | Some("") => None,
            Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => {
                let digits = p.trim_start_matches('0');
                let n: u32 = if digits.is_empty() { 0 } else { digits.parse().map_err(|_| Fail::Invalid)? };
                if n > 65535 { return Err(Fail::Invalid); }
                (n != if https { 443 } else { 80 }).then_some(n as u16)
            }
            Some(_) => return Err(Fail::Invalid),
        };
        let (username, password) = match creds.split_once(':') {
            Some((u, p)) => (encode(u, userinfo_set), encode(p, userinfo_set)),
            None => (encode(creds, userinfo_set), String::new()),
        };
        // Path, query and fragment.
        let (before_fragment, fragment) = match tail.split_once('#') { Some((a, f)) => (a, Some(encode(f, fragment_set))), None => (tail, None) };
        let (path_part, query) = match before_fragment.split_once('?') { Some((p, q)) => (p, Some(encode(q, query_set))), None => (before_fragment, None) };
        let mut segments: Vec<String> = Vec::new();
        if !path_part.is_empty() {
            let all: Vec<&str> = path_part[1..].split(['/', '\\']).collect();
            for (i, seg) in all.iter().enumerate() {
                let last = i + 1 == all.len();
                let enc = encode(seg, path_set);
                let lower = enc.to_ascii_lowercase();
                if matches!(lower.as_str(), ".." | ".%2e" | "%2e." | "%2e%2e") {
                    segments.pop();
                    if last { segments.push(String::new()); }
                } else if matches!(lower.as_str(), "." | "%2e") {
                    if last { segments.push(String::new()); }
                } else { segments.push(enc); }
            }
        }
        let path = if segments.is_empty() { "/".to_string() } else { segments.iter().map(|s| format!("/{s}")).collect() };
        Ok(Url { https, username, password, host, port, path, query, fragment })
    }

    impl Url {
        /// `url.href`
        pub fn href(&self) -> String {
            let mut s = String::from(if self.https { "https://" } else { "http://" });
            if !self.username.is_empty() || !self.password.is_empty() {
                s.push_str(&self.username);
                if !self.password.is_empty() { s.push(':'); s.push_str(&self.password); }
                s.push('@');
            }
            s.push_str(&self.host);
            if let Some(p) = self.port { s.push(':'); s.push_str(&p.to_string()); }
            s.push_str(&self.path);
            if let Some(q) = &self.query { s.push('?'); s.push_str(q); }
            if let Some(f) = &self.fragment { s.push('#'); s.push_str(f); }
            s
        }

        /// `[...url.searchParams]`: the query read as `application/x-www-form-urlencoded`.
        pub fn params(&self) -> Vec<(String, String)> {
            let decode = |s: &str| String::from_utf8_lossy(&percent_decode(&s.replace('+', " "))).into_owned();
            self.query.as_deref().unwrap_or("").split('&').filter(|p| !p.is_empty())
                .map(|p| match p.split_once('=') { Some((k, v)) => (decode(k), decode(v)), None => (decode(p), String::new()) })
                .collect()
        }

        /// What `url.searchParams.delete(...)` leaves in the query: the remaining pairs written
        /// as `application/x-www-form-urlencoded` (spaces as `+`, most symbols as `%XX`), or no
        /// query at all when none are left.
        pub fn set_params(&mut self, params: &[(String, String)]) {
            let ser = |s: &str| {
                let mut out = String::new();
                for b in s.bytes() {
                    match b {
                        b' ' => out.push('+'),
                        b'*' | b'-' | b'.' | b'_' => out.push(b as char),
                        b if b.is_ascii_alphanumeric() => out.push(b as char),
                        b => out.push_str(&format!("%{b:02X}")),
                    }
                }
                out
            };
            self.query = (!params.is_empty()).then(|| params.iter().map(|(k, v)| format!("{}={}", ser(k), ser(v))).collect::<Vec<_>>().join("&"));
        }
    }
}

// ------------------------------------------------------------------ rules

/// One provider of the ClearURLs list.
pub struct Provider {
    url_pattern: JsRegex,
    rules: Vec<JsRegex>,
    raw_rules: Vec<JsRegex>,
    exceptions: Vec<JsRegex>,
}

#[derive(Default)]
pub struct Rules { providers: Vec<Provider> }

/// The ClearURLs project's rule list, as Vencord downloads it (see `data/clearurls/README.md`).
const LIST: &str = include_str!("../../data/clearurls/data.min.json");

fn re(pattern: &str) -> Result<JsRegex, String> { JsRegex::new(pattern, "i") }

/// A name from the lists above as a pattern for the whole parameter name: `utm_*` is a prefix.
fn name_pattern(rule: &str) -> String {
    let esc = |s: &str| s.chars().flat_map(|c| if c.is_ascii_alphanumeric() || c == '_' { vec![c] } else { vec!['\\', c] }).collect::<String>();
    match rule.strip_suffix('*') { Some(prefix) => format!("^{}", esc(prefix)), None => format!("^{}$", esc(rule)) }
}

impl Rules {
    /// The tests' small list, plus `extra` parameters (every link).
    #[cfg(test)]
    pub fn builtin(extra: &[&str]) -> Rules {
        let any = "^https?://";
        let mut providers = vec![(any.to_string(), GLOBAL.to_vec())];
        // A site rule is its host and the hosts under it ("amazon." is amazon.<anything>), as before.
        let host = r"^https?://(?:[^/?#]*@)?(?:[^/?#@:.]+\.)*";
        for (site, params) in PER_SITE {
            let escaped = site.replace('.', r"\.");
            let end = if site.ends_with('.') { String::new() } else { r"(?::\d*)?(?:[/?#]|$)".to_string() };
            providers.push((format!("{host}{escaped}{end}"), params.to_vec()));
        }
        if !extra.is_empty() { providers.push((any.to_string(), extra.to_vec())); }
        Rules {
            providers: providers
                .into_iter()
                .filter_map(|(pattern, names)| Some(Provider {
                    url_pattern: re(&pattern).ok()?,
                    rules: names.iter().filter_map(|n| re(&name_pattern(n)).ok()).collect(),
                    raw_rules: Vec::new(),
                    exceptions: Vec::new(),
                }))
                .collect(),
        }
    }

    /// The shipped list ([`LIST`], all of it, as Vencord uses the list it downloads), plus the
    /// user's own `extra` parameters, removed from every link.
    pub fn shipped(extra: &[&str]) -> Rules {
        let mut rules = match Rules::from_json(LIST) {
            Ok((rules, _)) => rules, // every provider reads (`the_shipped_list_reads`)
            Err(_) => Rules::default(),
        };
        if !extra.is_empty() && let Ok(any) = re("^https?://") {
            rules.providers.push(Provider {
                url_pattern: any,
                rules: extra.iter().filter_map(|n| re(&name_pattern(n)).ok()).collect(),
                raw_rules: Vec::new(),
                exceptions: Vec::new(),
            });
        }
        rules
    }

    /// The real list (`data.min.json`). A pattern that can't be read is named in the second
    /// part (by provider) and its provider is left out, never half-used.
    pub fn from_json(json: &str) -> Result<(Rules, Vec<String>), String> {
        let data: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let providers = data.get("providers").and_then(Value::as_object).ok_or("no providers")?;
        let (mut out, mut problems) = (Vec::new(), Vec::new());
        for (name, p) in providers {
            let list = |key: &str| -> Result<Vec<JsRegex>, String> {
                p.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(re).collect()
            };
            let built = (|| Ok::<_, String>(Provider {
                url_pattern: re(p.get("urlPattern").and_then(Value::as_str).ok_or("no urlPattern")?)?,
                rules: list("rules")?,
                raw_rules: list("rawRules")?,
                exceptions: list("exceptions")?,
            }))();
            match built { Ok(b) => out.push(b), Err(e) => problems.push(format!("provider {name}: {e}")) }
        }
        Ok((Rules { providers: out }, problems))
    }

    /// Vencord's `replacer(match)`. `Err` is where Vencord's code throws (the cleaned text isn't a
    /// link any more): its listener fails and the message is sent as it was.
    pub fn clean(&self, link: &str) -> Result<String, ()> {
        // Parse the link without throwing: when it can't be, don't modify anything.
        let Ok(mut url) = weburl::parse(link) else { return Ok(link.to_string()) };
        // Cheap way to check if there are any search params.
        if url.params().is_empty() { return Ok(link.to_string()); }
        for p in &self.providers {
            let href = url.href();
            if !p.url_pattern.is_match(&href) || p.exceptions.iter().any(|ex| ex.is_match(&href)) { continue; }
            let params = url.params();
            let delete: Vec<&String> = params.iter().map(|(k, _)| k).filter(|k| p.rules.iter().any(|r| r.is_match(k))).collect();
            if !delete.is_empty() {
                let kept: Vec<(String, String)> = params.iter().filter(|(k, _)| !delete.contains(&k)).cloned().collect();
                url.set_params(&kept);
            }
            // Raw rules cut the first match out of the whole link.
            let mut cleaned = url.href();
            for raw in &p.raw_rules { cleaned = raw.replace(&cleaned, ""); }
            url = weburl::parse(&cleaned).map_err(|_| ())?;
        }
        Ok(url.href())
    }

    /// Vencord's `cleanMessage`: every `https?://…` link in the text, if there is one.
    pub fn clean_message(&self, text: &str) -> String {
        if !(text.contains("http://") || text.contains("https://")) { return text.to_string(); }
        let mut out = String::with_capacity(text.len());
        let (mut done, mut i) = (0, 0);
        while let Some(rel) = text[i..].find("http") {
            let start = i + rel;
            match link_at(text, start) {
                Some(end) => {
                    out.push_str(&text[done..start]);
                    match self.clean(&text[start..end]) { Ok(c) => out.push_str(&c), Err(()) => return text.to_string() }
                    done = end;
                    i = end;
                }
                None => i = start + 4,
            }
        }
        out.push_str(&text[done..]);
        out
    }
}

/// The link that starts at `start`, if one does: `/https?:\/\/[^\s<]+[^<.,:;"'>)|\]\s]/` (so
/// trailing punctuation stays outside the link). Returns where it ends.
fn link_at(text: &str, start: usize) -> Option<usize> {
    let rest = &text[start..];
    let scheme = if rest.starts_with("https://") { 8 } else if rest.starts_with("http://") { 7 } else { return None };
    let body = &rest[scheme..];
    let run = body.find(|c: char| is_js_space(c) || c == '<').unwrap_or(body.len());
    // The last character can't be punctuation, and one more must come before it.
    let mut end = run;
    while end > 0 {
        let last = body[..end].chars().next_back()?;
        if !"<.,:;\"'>)|]".contains(last) { break; }
        end -= last.len_utf8();
    }
    let chars = body[..end].chars().count();
    (chars >= 2).then_some(start + scheme + end)
}

// ------------------------------------------------------------------ the plugin

thread_local! {
    /// The rules in use, with the `extra` setting they were built from: building them costs more than a message.
    static RULES: RefCell<Option<(String, std::rc::Rc<Rules>)>> = const { RefCell::new(None) };
}

fn rules_for(extra: &str) -> std::rc::Rc<Rules> {
    RULES.with(|cell| {
        let mut cell = cell.borrow_mut();
        if let Some((key, rules)) = cell.as_ref() { if key == extra { return rules.clone(); } }
        let list: Vec<&str> = extra.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let rules = std::rc::Rc::new(Rules::shipped(&list));
        *cell = Some((extra.to_string(), rules.clone()));
        rules
    })
}

pub struct ClearUrls;

impl ClearUrls {
    fn run(text: &str, cfg: &Config) -> Verdict {
        // Cheap test first, as Vencord's `/http(s)?:\/\//`.
        if !(text.contains("http://") || text.contains("https://")) { return Verdict::Keep; }
        let cleaned = rules_for(cfg.str("extra")).clean_message(text);
        if cleaned == text { Verdict::Keep } else { Verdict::Replace(cleaned) }
    }
}

impl Plugin for ClearUrls {
    fn name(&self) -> &'static str { "ClearURLs" }
    fn description(&self) -> &'static str { "Automatically removes tracking elements from URLs you send" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("clearURLs") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "extra", title: "Extra parameters", description: "More query parameters to remove, separated by commas (end with * for a prefix). Not in Vencord.", kind: OptKind::Text("") }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        rules_for(ctx.config.str("extra")); // build them now, not on the first message
        ctx.hook_send(0)?;
        // Vencord cleans the text of an edit as well. A host that can't see edits still gets sends.
        if let Err(e) = ctx.hook_edit(1) { ctx.log(Level::Warn, &format!("edits are not cleaned: {e}")); }
        Ok(())
    }
    fn stop(&mut self) { RULES.with(|c| *c.borrow_mut() = None); }
    fn on_send(&self, _: u16, text: &str, cfg: &Config) -> Verdict { Self::run(text, cfg) }
    fn on_edit_at(&self, _: u16, text: &str, _: &Clock, cfg: &Config) -> Verdict { Self::run(text, cfg) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtin() -> Rules { Rules::builtin(&[]) }
    fn clean(url: &str) -> String { builtin().clean(url).unwrap_or_else(|()| "THROWS".into()) }
    fn msg(text: &str) -> String { builtin().clean_message(text) }

    // The expectations come from running Vencord's `replacer` and `cleanMessage`
    // (src/plugins/clearURLs/index.ts) in node, on the same rules.

    #[test]
    fn strips_trackers_keeps_the_rest() {
        assert_eq!(clean("https://example.com/a?utm_source=x&id=5&fbclid=y"), "https://example.com/a?id=5");
        assert_eq!(clean("https://example.com/a?utm_source=x"), "https://example.com/a");
        assert_eq!(clean("https://example.com/a?x=1#frag"), "https://example.com/a?x=1#frag");
        assert_eq!(clean("https://example.com/a?utm_medium=1#frag"), "https://example.com/a#frag");
    }

    #[test]
    fn per_site_rules_only_apply_on_that_site() {
        assert_eq!(clean("https://www.youtube.com/watch?v=abc&si=track"), "https://www.youtube.com/watch?v=abc");
        assert_eq!(clean("https://youtu.be/abc?si=track"), "https://youtu.be/abc");
        assert_eq!(clean("https://example.com/?si=keep"), "https://example.com/?si=keep");
        assert_eq!(clean("https://www.amazon.co.uk/dp/B0?ref_=x&th=1"), "https://www.amazon.co.uk/dp/B0?th=1");
        assert_eq!(clean("https://notyoutube.com/?si=keep"), "https://notyoutube.com/?si=keep");
    }

    #[test]
    fn case_and_ports() {
        assert_eq!(clean("https://e.com/?UTM_Source=x&a=1"), "https://e.com/?a=1");
        // The default port goes (the URL class writes it that way), other ports stay.
        assert_eq!(clean("https://www.youtube.com:443/watch?v=1&si=x"), "https://www.youtube.com/watch?v=1");
        assert_eq!(clean("https://www.youtube.com:8443/watch?v=1&si=x"), "https://www.youtube.com:8443/watch?v=1");
        assert_eq!(clean("https://user@youtu.be/x?si=1"), "https://user@youtu.be/x");
        assert_eq!(clean("https://é.com/?ü=1&utm_x=2"), "https://xn--9ca.com/?%C3%BC=1");
    }

    #[test]
    fn links_without_parameters_are_left_as_typed() {
        // No search params: Vencord returns the text it was given, not the URL class's version.
        for s in ["https://Example.COM", "https://example.com:443/a/../b", "https://e.com/?", "https://e.com/?&&", "https://e.com/#?a=b"] {
            assert_eq!(clean(s), s);
        }
    }

    #[test]
    fn links_with_parameters_are_written_the_way_the_url_class_writes_them() {
        // Even when nothing is removed: lower-case host, a path of "/", the default port dropped.
        assert_eq!(clean("https://Example.COM?a=1"), "https://example.com/?a=1");
        assert_eq!(clean("https://example.com:443/a/./b/../c?a=1"), "https://example.com/a/c?a=1");
        assert_eq!(clean("https://e.com/a b?q=a b#x y"), "https://e.com/a%20b?q=a%20b#x%20y");
        assert_eq!(clean("https://e.com/a\\b?a=1"), "https://e.com/a/b?a=1");
        // Removing a parameter rewrites the rest as a form: spaces become +, symbols %XX.
        assert_eq!(clean("https://e.com/?q=hello%20world&utm_x=1&t=~a*b"), "https://e.com/?q=hello+world&t=%7Ea*b");
        assert_eq!(clean("https://e.com/?utm_x=1&a=%zz"), "https://e.com/?a=%25zz");
        // Without a removal the query is as typed.
        assert_eq!(clean("https://e.com/?q=hello%20world&t=~a"), "https://e.com/?q=hello%20world&t=~a");
    }

    #[test]
    fn what_is_not_a_link_the_url_class_accepts_stays() {
        for s in ["https://exa mple.com/?utm_x=1", "https://e.com:99999/?utm_x=1", "https://a.1/?utm_x=1", "https://e.com:abc/?utm_x=1", "https://256.1.1.1/?utm_x=1"] {
            assert_eq!(clean(s), s);
        }
        // IPv6 and exotic host names are left as typed (Vencord would clean them: "https://[::1]/", "https://ab.com/").
        assert_eq!(clean("https://[::1]/?utm_x=1"), "https://[::1]/?utm_x=1");
        assert_eq!(clean("https://ＡＢ.com/?utm_x=1"), "https://ＡＢ.com/?utm_x=1");
    }

    #[test]
    fn cleans_links_inside_text_and_keeps_punctuation() {
        let m = "look (https://example.com/?utm_source=a), and https://x.com/u/status/1?s=20&t=abc.";
        assert_eq!(msg(m), "look (https://example.com/), and https://x.com/u/status/1.");
        assert_eq!(msg("no links here, httpfoo"), "no links here, httpfoo");
        assert_eq!(msg("<https://example.com/?gclid=1>"), "<https://example.com/>");
        // Two characters at least, after ://, the last not punctuation.
        assert_eq!(msg("https://a?utm_x=1"), "https://a/");
        assert_eq!(msg("https://a http://. https://?"), "https://a http://. https://?");
        // Upper case isn't a link to Vencord's regular expression.
        assert_eq!(msg("HTTPS://e.com/?utm_x=1"), "HTTPS://e.com/?utm_x=1");
        // Text around links is untouched, and several links are each cleaned.
        assert_eq!(msg("a https://e.com/?utm_x=1 b\nhttp://f.com/?fbclid=2\u{a0}c"), "a https://e.com/ b\nhttp://f.com/\u{a0}c");
    }

    #[test]
    fn extra_params_from_settings() {
        let r = Rules::builtin(&["mine", "ab_*"]);
        assert_eq!(r.clean("https://e.com/?mine=1&ok=2&ab_x=3"), Ok("https://e.com/?ok=2".into()));
    }

    #[test]
    fn providers_like_the_real_list() {
        // urlPattern is tested on the whole link, rules on each parameter name (not anchored,
        // case-insensitive), exceptions stop a provider, a raw rule cuts the first match from the link.
        let json = r#"{"providers":{
            "all":{"urlPattern":"^https?://","rules":["utm"],"rawRules":["\\?ref=[^&]*&?"]},
            "shop":{"urlPattern":"^https?://shop\\.","rules":["^tag$"],"exceptions":["/keep"]}}}"#;
        let (rules, problems) = Rules::from_json(json).unwrap_or_default();
        assert!(problems.is_empty());
        // "utm" is found anywhere in a name: "xutmx" goes too (as in Vencord).
        assert_eq!(rules.clean("https://e.com/?xutmx=1&a=2"), Ok("https://e.com/?a=2".into()));
        assert_eq!(rules.clean("https://shop.e.com/x?tag=1&a=2"), Ok("https://shop.e.com/x?a=2".into()));
        assert_eq!(rules.clean("https://shop.e.com/keep?tag=1&a=2"), Ok("https://shop.e.com/keep?tag=1&a=2".into()));
        // The raw rule cuts "?ref=x&" out of the link, what is left is a link again (a path now).
        assert_eq!(rules.clean("https://e.com/p?ref=x&a=2"), Ok("https://e.com/pa=2".into()));
        // A raw rule that leaves something that isn't a link: Vencord's code throws, the message goes as it was.
        let broken = Rules::from_json(r#"{"providers":{"x":{"urlPattern":"^","rawRules":["^https?://[^/]*"]}}}"#).unwrap_or_default().0;
        assert_eq!(broken.clean("https://e.com/?a=1"), Err(()));
        assert_eq!(broken.clean_message("see https://e.com/?a=1 now"), "see https://e.com/?a=1 now");
        // A pattern that can't be used leaves its provider out and says which.
        let (_, problems) = Rules::from_json(r#"{"providers":{"bad":{"urlPattern":"(?<=a)b"}}}"#).unwrap_or_default();
        assert_eq!(problems.len(), 1);
    }

    #[test]
    fn sends_and_edits_through_the_plugin() {
        let p = ClearUrls;
        let plugin: &dyn Plugin = &p;
        let cfg = Config::new(&plugin.options(), None);
        let clock = Clock::fixed(0, &|_| None);
        let dirty = "see https://e.com/a?utm_source=x ok";
        assert_eq!(plugin.on_send_at(0, dirty, &clock, &cfg), Verdict::Replace("see https://e.com/a ok".into()));
        assert_eq!(plugin.on_edit_at(1, dirty, &clock, &cfg), Verdict::Replace("see https://e.com/a ok".into()));
        assert_eq!(plugin.on_edit_at(1, "plain", &clock, &cfg), Verdict::Keep);
    }

    #[test]
    fn the_shipped_list_reads() {
        let (rules, problems) = Rules::from_json(LIST).unwrap();
        assert!(problems.is_empty(), "{problems:#?}");
        assert_eq!(rules.providers.len(), 206);
        assert_eq!(Rules::shipped(&["mine"]).providers.len(), 207, "extra parameters are one more provider");
    }

    #[test]
    fn same_results_as_vencord_on_the_shipped_list() {
        // (message, what Vencord's cleanMessage made of it), from node on the same list.
        let pairs: Vec<(String, String)> = serde_json::from_str(include_str!("../../data/clearurls/vencord_results.json")).unwrap();
        assert_eq!(pairs.len(), 30);
        let rules = Rules::shipped(&[]);
        for (text, want) in &pairs { assert_eq!(&rules.clean_message(text), want, "{text}"); }
    }

    #[test]
    #[ignore = "timing, run by hand"]
    fn timing_of_the_shipped_list() {
        let t = std::time::Instant::now();
        let rules = Rules::shipped(&[]);
        let built = t.elapsed();
        let text = "see https://www.amazon.com/dp/B08N5WRWNW/ref=sr_1_1?keywords=echo&qid=1&sr=8-1 and ".repeat(20);
        let t = std::time::Instant::now();
        let _ = rules.clean_message(&text);
        eprintln!("build {built:?}, clean of 20 links {:?}", t.elapsed());
    }

    #[test]
    fn odd_text_doesnt_panic() {
        for s in ["https://", "http://", "https://é", "https://😀😀?utm_x=1", "https://a.com/?utm_x=\u{fffd}&😀=1", "http\u{0}://", "https://a:/?x#"] {
            let _ = msg(s);
        }
    }
}
