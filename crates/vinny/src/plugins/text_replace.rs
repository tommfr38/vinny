//! TextReplace (port of Vencord's): rewrites text in messages you send.
//!
//! Vencord keeps two lists of rules (name, find, replace, "only if includes"), edited in a
//! settings panel with a rule tester. Vinny keeps them the same way, each list as one option
//! holding Vencord's JSON, `[{"name","find","replace","onlyIfIncludes"}]`:
//!
//! * **Simple Replacements** (`stringRules`): `find` is plain text
//! * **Regex Replacements** (`regexRules`): `find` is `pattern` (all matches) or
//!   `/pattern/flags` (flags `gimsuyv`; with none, only the first match)
//! * `\n` in a replacement is a new line
//!
//! The settings popup draws the rule editor (a block per rule, a rule tester) over these two
//! options; `vinny set TextReplace stringRules '[...]'` writes them too.
//!
//! Older Vinny kept a rule per line in the options `rules` and `regexRules`
//! (`find => replace ?? only if`). Those are still read, once: [`Plugin::upgrade`] turns them
//! into the JSON form ([`legacy_to_data`]). A line of the oldest form, `/regex/ => replace` in
//! the simple box, becomes a regex rule (replacing every match, as it did).
//!
//! Vencord runs JavaScript regular expressions; Vinny has `regex_lite`. [`JsRegex`] translates
//! the pattern (white space, `.`, case-insensitivity for non-ASCII letters, escapes) so results
//! agree, and refuses what `regex_lite` can't do (look-around, back-references, `\p{…}`, the
//! `y` and `v` flags) with a message in the log instead of working differently.

use crate::core::{Category, Clock, Config, Ctx, Level, Opt, OptKind, Plugin, Verdict};
use crate::plugins::unindent::is_js_space;
use regex_lite::{Regex, RegexBuilder};

/// The channel Vencord's server shares rules in: rules aren't applied there ("applying rules here would be messy").
pub const TEXT_REPLACE_RULES_CHANNEL_ID: u64 = 1_102_784_112_584_040_479;

// ------------------------------------------------------------------ JavaScript regular expressions

/// What JavaScript's `\s` is, for the inside of a `[…]`.
const WS: &str = r"\t\n\x{b}\x{c}\r \x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}";

/// Everything else, for `\S` inside a `[…]`.
const NOT_WS: &str = r"\x{0}-\x{8}\x{e}-\x{1f}\x{21}-\x{9f}\x{a1}-\x{167f}\x{1681}-\x{1fff}\x{200b}-\x{2027}\x{202a}-\x{202e}\x{2030}-\x{205e}\x{2060}-\x{2fff}\x{3001}-\x{fefe}\x{ff00}-\x{10ffff}";

/// A JavaScript regular expression (non-sticky), run by `regex_lite`.
pub struct JsRegex {
    re: Regex,
    global: bool,
    names: Vec<Option<String>>,
    units: bool,
    /// What differs from JavaScript for this pattern, if anything; shown as a warning.
    pub caveat: Option<&'static str>,
}

fn hex(c: char) -> String { format!("\\x{{{:x}}}", c as u32) }

// JavaScript (without the u flag) sees a string as UTF-16 code units: one emoji is two "characters"
// and `.` matches half of it. To match that, such text is rewritten so that every UTF-16 unit is one
// `char` (surrogate halves become characters of plane 15, private use, which text doesn't have)
// and turned back afterwards. A half left alone in the result can't be sent: it becomes U+FFFD.
const HALF_BASE: u32 = 0xF_0000;
fn unit_char(u: u16) -> char { if (0xD800..0xE000).contains(&u) { char::from_u32(HALF_BASE + u32::from(u) - 0xD800).unwrap_or('\u{fffd}') } else { char::from_u32(u32::from(u)).unwrap_or('\u{fffd}') } }
fn to_units(s: &str) -> String { s.chars().flat_map(|c| { let mut b = [0u16; 2]; c.encode_utf16(&mut b).iter().map(|u| unit_char(*u)).collect::<Vec<_>>() }).collect() }
fn has_astral(s: &str) -> bool { s.chars().any(|c| c as u32 > 0xFFFF) }
fn has_half(s: &str) -> bool { s.chars().any(|c| (HALF_BASE..HALF_BASE + 0x800).contains(&(c as u32))) }
fn from_units(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut high: Option<u16> = None;
    let unit = |c: char| (HALF_BASE..HALF_BASE + 0x800).contains(&(c as u32)).then(|| (c as u32 - HALF_BASE + 0xD800) as u16);
    for c in s.chars() {
        match (unit(c), high) {
            (Some(u @ 0xDC00..=0xDFFF), Some(h)) => { out.extend(char::decode_utf16([h, u]).map(|r| r.unwrap_or('\u{fffd}'))); high = None; }
            (u, h) => {
                if h.is_some() { out.push('\u{fffd}'); high = None; }
                match u { Some(u @ 0xD800..=0xDBFF) => high = Some(u), Some(_) => out.push('\u{fffd}'), None => out.push(c) }
            }
        }
    }
    if high.is_some() { out.push('\u{fffd}'); }
    out
}

/// The characters JavaScript's case-insensitive match (non-Unicode mode) equates with `c`.
fn case_variants(c: char) -> Vec<char> {
    let mut up = c.to_uppercase();
    let upper = match (up.next(), up.next()) { (Some(u), None) => u, _ => c };
    let mut v = vec![c, upper];
    let mut lo = upper.to_lowercase();
    if let (Some(l), None) = (lo.next(), lo.next()) { v.push(l); }
    if matches!(c, 'σ' | 'ς' | 'Σ') { v.extend(['σ', 'ς', 'Σ']); }
    v.sort_unstable();
    v.dedup();
    v
}

struct Translator<'a> { src: &'a [char], i: usize, out: String, ci: bool, dotall: bool, unicode: bool, names: Vec<Option<String>>, anchors: bool }

impl Translator<'_> {
    fn peek(&self, n: usize) -> Option<char> { self.src.get(self.i + n).copied() }

    /// A character that stands for itself (matching case-insensitively if asked).
    fn literal(&mut self, c: char, in_class: bool) {
        if c as u32 > 0xFFFF && !self.unicode {
            // Two code units. Outside a class a quantifier after it repeats only the second, as in JavaScript.
            let mut b = [0u16; 2];
            for u in c.encode_utf16(&mut b) { self.out.push_str(&hex(unit_char(*u))); }
            return;
        }
        if self.ci && !c.is_ascii() && c.is_alphabetic() {
            let v = case_variants(c);
            if v.len() > 1 {
                if !in_class { self.out.push('['); }
                for x in v { self.out.push_str(&hex(x)); }
                if !in_class { self.out.push(']'); }
                return;
            }
        }
        match c {
            c if c.is_ascii_alphanumeric() => self.out.push(c),
            c if c.is_ascii() && !c.is_ascii_control() && !in_class && !"\\^$.|?*+()[]{}".contains(c) => self.out.push(c),
            c => self.out.push_str(&hex(c)),
        }
    }

    fn hex_digits(&self, from: usize, n: usize) -> Option<u32> {
        let s: String = self.src.get(self.i + from..self.i + from + n)?.iter().collect();
        if s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit()) { u32::from_str_radix(&s, 16).ok() } else { None }
    }

    /// After a `\`: the escape's meaning, pushed onto `out`. Returns whether a quantifier may follow.
    fn escape(&mut self, in_class: bool) -> Result<bool, String> {
        let Some(e) = self.peek(1) else { return Err("a pattern can't end in \\".into()) };
        self.i += 2;
        match e {
            'd' | 'D' | 'w' | 'W' => { self.out.push('\\'); self.out.push(e); return Ok(true); }
            's' => { if in_class { self.out.push_str(WS) } else { self.out.push_str(&format!("[{WS}]")) } return Ok(true); }
            'S' if in_class => { self.out.push_str(NOT_WS); return Ok(true); }
            'S' => { self.out.push_str(&format!("[^{WS}]")); return Ok(true); }
            'b' if in_class => self.out.push_str("\\x{8}"),
            'b' | 'B' if !in_class => { self.out.push('\\'); self.out.push(e); }
            'n' => self.out.push_str("\\n"),
            'r' => self.out.push_str("\\r"),
            't' => self.out.push_str("\\t"),
            'f' => self.out.push_str("\\x{c}"),
            'v' => self.out.push_str("\\x{b}"),
            '0' if !self.peek(0).is_some_and(|d| d.is_ascii_digit()) => self.out.push_str("\\x{0}"),
            '0'..='9' => return Err("back-references (\\1) aren't supported".into()),
            'k' if self.peek(0) == Some('<') => return Err("named back-references (\\k<name>) aren't supported".into()),
            'p' | 'P' if self.unicode => return Err("\\p{...} classes aren't supported".into()),
            'c' if self.peek(0).is_some_and(|l| l.is_ascii_alphabetic()) => {
                let l = self.peek(0).unwrap_or('A');
                self.i += 1;
                self.out.push_str(&format!("\\x{{{:x}}}", l as u32 % 32));
            }
            'x' if self.hex_digits(0, 2).is_some() => {
                let v = self.hex_digits(0, 2).unwrap_or(0);
                self.i += 2;
                self.out.push_str(&format!("\\x{{{v:x}}}"));
            }
            'u' if self.unicode && self.peek(0) == Some('{') => {
                let end = (self.i..self.src.len()).find(|j| self.src[*j] == '}').ok_or("unterminated \\u{...}")?;
                let digits: String = self.src[self.i + 1..end].iter().collect();
                let v = u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32).ok_or("bad \\u{...}")?;
                self.i = end + 1;
                self.out.push_str(&hex(v));
            }
            'u' if self.hex_digits(0, 4).is_some() => {
                let v = self.hex_digits(0, 4).unwrap_or(0);
                self.i += 4;
                // A surrogate half stands for itself (as its unit); without u the pattern is in code units.
                if (0xD800..0xE000).contains(&v) && !self.unicode { self.out.push_str(&hex(unit_char(v as u16))); }
                else { self.literal(char::from_u32(v).ok_or("not a character")?, in_class); }
            }
            // With the u flag only these may be escaped.
            c if self.unicode && !("^$\\.*+?()[]{}|/".contains(c) || in_class && c == '-') => return Err("invalid escape".into()),
            c => self.literal(c, in_class), // `\.`, `\/`, `\-`, and a letter with no meaning stands for itself
        }
        // `\b` and `\B` match a place, not a character: nothing to repeat.
        Ok(!(matches!(e, 'b' | 'B') && !in_class))
    }

    fn class(&mut self) -> Result<(), String> {
        // `[]` matches nothing and `[^]` anything, in JavaScript.
        if self.peek(1) == Some(']') { self.i += 2; self.out.push_str("[^\\x{0}-\\x{10ffff}]"); return Ok(()); }
        if self.peek(1) == Some('^') && self.peek(2) == Some(']') { self.i += 3; self.out.push_str("[\\x{0}-\\x{10ffff}]"); return Ok(()); }
        self.out.push('[');
        self.i += 1;
        if self.peek(0) == Some('^') { self.out.push('^'); self.i += 1; }
        loop {
            let Some(c) = self.peek(0) else { return Err("unterminated [...]".into()) };
            match c {
                ']' => { self.i += 1; self.out.push(']'); return Ok(()); }
                '\\' => { self.escape(true)?; }
                '-' => { self.i += 1; self.out.push('-'); }
                c => {
                    // A range of non-ASCII letters under /i would need every case of every letter in it.
                    let in_range = (!c.is_ascii() && c.is_alphabetic() && self.ci) && (self.peek(1) == Some('-') && self.peek(2) != Some(']') || self.i > 0 && self.src[self.i - 1] == '-');
                    if in_range { return Err("a range of non-ASCII letters isn't supported together with the i flag".into()); }
                    self.i += 1;
                    self.literal(c, true);
                }
            }
        }
    }

    fn run(&mut self) -> Result<(), String> {
        let mut atom = false; // something a quantifier may follow
        while let Some(c) = self.peek(0) {
            match c {
                '\\' => { atom = self.escape(false)?; }
                '[' => { self.class()?; atom = true; }
                '(' => {
                    atom = false;
                    if self.peek(1) == Some('?') {
                        match (self.peek(2), self.peek(3)) {
                            (Some(':'), _) => { self.i += 3; self.out.push_str("(?:"); }
                            (Some('='), _) | (Some('!'), _) => return Err("look-ahead ((?=…) (?!…)) isn't supported".into()),
                            (Some('<'), Some('=' | '!')) => return Err("look-behind ((?<=…) (?<!…)) isn't supported".into()),
                            (Some('<'), _) => {
                                let end = (self.i + 3..self.src.len()).find(|j| self.src[*j] == '>').ok_or("unterminated group name")?;
                                let name: String = self.src[self.i + 3..end].iter().collect();
                                if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { return Err("this group name isn't supported".into()); }
                                self.out.push_str(&format!("(?P<{name}>"));
                                self.names.push(Some(name));
                                self.i = end + 1;
                            }
                            _ => return Err("invalid group".into()),
                        }
                    } else { self.i += 1; self.out.push('('); self.names.push(None); }
                }
                ')' => { self.i += 1; self.out.push(')'); atom = true; }
                '|' => { self.i += 1; self.out.push('|'); atom = false; }
                '.' => {
                    self.i += 1;
                    self.out.push_str(if self.dotall { "[\\x{0}-\\x{10ffff}]" } else { "[^\\n\\r\\x{2028}\\x{2029}]" });
                    atom = true;
                }
                '^' | '$' => { self.i += 1; self.out.push(c); self.anchors = true; atom = false; }
                '*' | '+' | '?' => {
                    if !atom { return Err("nothing to repeat".into()); }
                    self.i += 1;
                    self.out.push(c);
                    if self.peek(0) == Some('?') { self.i += 1; self.out.push('?'); }
                    atom = false;
                }
                '{' => {
                    // `{n}`, `{n,}`, `{n,m}` repeat; anything else is a plain `{`.
                    let close = (self.i + 1..self.src.len()).find(|j| !matches!(self.src[*j], '0'..='9' | ','));
                    let body: String = close.map_or(&[][..], |e| &self.src[self.i + 1..e]).iter().collect();
                    let valid = close.is_some_and(|e| self.src[e] == '}')
                        && body.split(',').count() <= 2
                        && body.split(',').next().is_some_and(|n| !n.is_empty());
                    if valid {
                        if !atom { return Err("nothing to repeat".into()); }
                        let e = close.unwrap_or(self.i);
                        self.out.push('{');
                        self.out.push_str(&body);
                        self.out.push('}');
                        self.i = e + 1;
                        if self.peek(0) == Some('?') { self.i += 1; self.out.push('?'); }
                        atom = false;
                    } else if self.unicode { return Err("incomplete quantifier".into()); }
                    else { self.i += 1; self.out.push_str("\\{"); atom = true; }
                }
                '}' | ']' if self.unicode => return Err("lone quantifier bracket".into()),
                '}' | ']' => { self.i += 1; self.out.push('\\'); self.out.push(c); atom = true; }
                c => { self.i += 1; self.literal(c, false); atom = true; }
            }
        }
        Ok(())
    }
}

impl JsRegex {
    /// `new RegExp(source, flags)`. `flags` are letters of `gimsuyv` (each once).
    pub fn new(source: &str, flags: &str) -> Result<JsRegex, String> {
        if let Some(c) = flags.chars().find(|c| !"gimsuyv".contains(*c)) { return Err(format!("unknown flag {c}")); }
        if flags.contains('u') && flags.contains('v') { return Err("the flags u and v can't be used together".into()); }
        if flags.contains('y') { return Err("the sticky flag y isn't supported".into()); }
        if flags.contains('v') { return Err("the flag v isn't supported".into()); }
        let chars: Vec<char> = source.chars().collect();
        let (ci, ml) = (flags.contains('i'), flags.contains('m'));
        let mut t = Translator { src: &chars, i: 0, out: String::new(), ci, dotall: flags.contains('s'), unicode: flags.contains('u'), names: Vec::new(), anchors: false };
        t.run()?;
        let re = RegexBuilder::new(&t.out).case_insensitive(ci).multi_line(ml).build().map_err(|e| e.to_string())?;
        let mut names = vec![None];
        names.extend(t.names.iter().cloned());
        // regex_lite counts every group; ours are in the same order.
        if names.len() != re.captures_len() { return Err("a group the translation can't follow".into()); }
        // regex_lite's multi-line ^ and $ stop at line feeds only; JavaScript's also at CR, LS and PS.
        let caveat = (ml && t.anchors).then_some("with the m flag, ^ and $ here only see line feeds as line ends (JavaScript also counts lone CR, U+2028 and U+2029)");
        Ok(JsRegex { re, global: flags.contains('g'), names, units: !flags.contains('u'), caveat })
    }

    /// `regex.test(text)`: whether the pattern matches anywhere in `text` (not anchored).
    pub fn is_match(&self, text: &str) -> bool {
        if self.units && has_astral(text) && !has_half(text) { return self.re.is_match(&to_units(text)); }
        self.re.is_match(text)
    }

    /// `text.replace(regex, replacement)` with JavaScript's `$` patterns in `replacement`.
    pub fn replace(&self, text: &str, replacement: &str) -> String {
        if self.units && has_astral(text) && !has_half(text) {
            return from_units(&self.replace_chars(&to_units(text), &to_units(replacement)));
        }
        self.replace_chars(text, replacement)
    }

    fn replace_chars(&self, text: &str, replacement: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let (mut copied, mut at) = (0, 0);
        while at <= text.len() {
            let Some(caps) = self.re.captures_at(text, at) else { break };
            let Some(m) = caps.get(0) else { break };
            out.push_str(&text[copied..m.start()]);
            self.expand(replacement, text, &caps, &mut out);
            copied = m.end();
            if !self.global { break; }
            // An empty match moves on by one character (JavaScript's AdvanceStringIndex).
            at = if m.end() == m.start() { m.end() + text[m.end()..].chars().next().map_or(1, char::len_utf8) } else { m.end() };
        }
        out.push_str(&text[copied..]);
        out
    }

    /// JavaScript's GetSubstitution: `$$ $& $` $' $1 $01 $<name>`.
    fn expand(&self, template: &str, text: &str, caps: &regex_lite::Captures, out: &mut String) {
        let groups = caps.len() - 1;
        let whole = caps.get(0).map_or(0..0, |m| m.range());
        let b = template.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] != b'$' || i + 1 >= b.len() {
                let n = template[i..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&template[i..i + n]);
                i += n;
                continue;
            }
            match b[i + 1] {
                b'$' => { out.push('$'); i += 2; }
                b'&' => { out.push_str(&text[whole.clone()]); i += 2; }
                b'`' => { out.push_str(&text[..whole.start]); i += 2; }
                b'\'' => { out.push_str(&text[whole.end..]); i += 2; }
                d1 @ b'0'..=b'9' => {
                    let one = usize::from(d1 - b'0');
                    let two = b.get(i + 2).filter(|d| d.is_ascii_digit()).map(|d| one * 10 + usize::from(d - b'0'));
                    let (n, len) = match two {
                        Some(n) if (1..=groups).contains(&n) => (n, 3),
                        _ if (1..=groups).contains(&one) => (one, 2),
                        _ => { out.push('$'); i += 1; continue; }
                    };
                    out.push_str(caps.get(n).map_or("", |m| m.as_str()));
                    i += len;
                }
                b'<' if self.names.iter().any(Option::is_some) => match template[i + 2..].find('>') {
                    Some(end) => {
                        let name = &template[i + 2..i + 2 + end];
                        let idx = self.names.iter().position(|n| n.as_deref() == Some(name));
                        out.push_str(idx.and_then(|k| caps.get(k)).map_or("", |m| m.as_str()));
                        i += end + 3;
                    }
                    None => { out.push('$'); i += 1; }
                },
                _ => { out.push('$'); i += 1; }
            }
        }
    }
}

/// Vencord's `stringToRegex(str)`: `/pattern/flags`, or just `pattern`. The flags default to `g`
/// when there is no closing slash; with a closing slash they are what's written (none: first match only).
/// Returns (pattern, flags) as JavaScript's `new RegExp` gets them.
pub fn string_to_regex(s: &str) -> (String, String) {
    // /^(\/)?(.+?)(?:\/([gimsuyv]*))?$/ : the pattern is as short as the rest allows.
    let line_end = |c: char| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
    for start in if s.starts_with('/') { vec![1, 0] } else { vec![0] } {
        let mut end = start;
        for c in s[start..].chars() {
            if line_end(c) { break; }
            end += c.len_utf8();
            let rest = &s[end..];
            let flags = match rest.strip_prefix('/') {
                _ if rest.is_empty() => Some("g".to_string()),
                Some(f) if f.chars().all(|c| "gimsuyv".contains(c)) => {
                    let mut seen = String::new();
                    for c in f.chars() { if !seen.contains(c) { seen.push(c); } }
                    Some(seen)
                }
                _ => None,
            };
            if let Some(flags) = flags { return (s[start..end].to_string(), flags); }
        }
    }
    (s.to_string(), String::new())
}

// ------------------------------------------------------------------ rules

pub struct StringRule { find: String, replace: String, only_if: String }
pub struct RegexRule { re: JsRegex, replace: String, only_if: String }

#[derive(Default)]
pub struct Rules { strings: Vec<StringRule>, regexes: Vec<RegexRule> }

/// One non-empty, non-comment line: (find, replace, only if includes).
fn split_line(line: &str) -> Result<Option<(String, String, String)>, String> {
    let t = line.trim_start();
    if line.trim().is_empty() || t == "#" || t.starts_with("# ") { return Ok(None); }
    let (find, rest) = match line.find(" => ") {
        Some(i) => (&line[..i], &line[i + 4..]),
        None if line.ends_with(" =>") => (&line[..line.len() - 3], ""),
        None => return Err("expected `find => replace`".into()),
    };
    let (replace, only_if) = rest.rsplit_once(" ?? ").unwrap_or((rest, ""));
    if find.is_empty() { return Ok(None); } // Vencord skips rules without a find
    Ok(Some((find.to_string(), replace.to_string(), only_if.to_string())))
}

/// Reads both boxes. Lines that can't be used are named in the second part (line numbers and
/// reasons only, never the rule's text).
pub fn parse_rules(simple: &str, regex: &str) -> (Rules, Vec<String>) {
    let mut rules = Rules::default();
    let mut warnings = Vec::new();
    for (n, line) in simple.lines().enumerate() {
        let (find, replace, only_if) = match split_line(line) {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => { warnings.push(format!("Simple Replacements line {}: {e}", n + 1)); continue; }
        };
        if find.len() > 2 && find.starts_with('/') && find.ends_with('/') {
            // The old Vinny form. Vencord would read this as the plain text "/…/".
            match JsRegex::new(&find[1..find.len() - 1], "g") {
                Ok(re) => {
                    warnings.push(format!("Simple Replacements line {}: written like a regex, so it is one (Vencord would take it as plain text); move it to Regex Replacements", n + 1));
                    rules.regexes.push(RegexRule { re, replace, only_if });
                }
                Err(e) => warnings.push(format!("Simple Replacements line {}: {e}", n + 1)),
            }
        } else {
            rules.strings.push(StringRule { find, replace, only_if });
        }
    }
    for (n, line) in regex.lines().enumerate() {
        let (find, replace, only_if) = match split_line(line) {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => { warnings.push(format!("Regex Replacements line {}: {e}", n + 1)); continue; }
        };
        let (pattern, flags) = string_to_regex(&find);
        match JsRegex::new(&pattern, &flags) {
            Ok(re) => {
                if let Some(c) = re.caveat { warnings.push(format!("Regex Replacements line {}: {c}", n + 1)); }
                rules.regexes.push(RegexRule { re, replace, only_if });
            }
            Err(e) => warnings.push(format!("Regex Replacements line {}: {e}; the rule is off", n + 1)),
        }
    }
    (rules, warnings)
}

/// Vencord's `String.prototype.replaceAll(find, replace)` with a string `find`: `$$`, `$&`,
/// `` $` `` and `$'` mean something in `replace`; `$1` and `$<x>` stay as written.
fn replace_all_js(text: &str, find: &str, replace: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, m) in text.match_indices(find) {
        out.push_str(&text[last..at]);
        let b = replace.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'$' && i + 1 < b.len() && matches!(b[i + 1], b'$' | b'&' | b'`' | b'\'') {
                match b[i + 1] {
                    b'$' => out.push('$'),
                    b'&' => out.push_str(m),
                    b'`' => out.push_str(&text[..at]),
                    _ => out.push_str(&text[at + m.len()..]),
                }
                i += 2;
            } else {
                let n = replace[i..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&replace[i..i + n]);
                i += n;
            }
        }
        last = at + m.len();
    }
    out.push_str(&text[last..]);
    out
}

/// `.replace(/^\s|\s$/g, "")`: one white space character off each end.
fn trim_one(s: &str) -> &str {
    let s2 = s.strip_prefix(is_js_space).unwrap_or(s);
    let cut_start = s2.len() != s.len();
    // The end only matches if it isn't the character the start already took.
    if cut_start && s2.is_empty() { return s2; }
    s2.strip_suffix(is_js_space).unwrap_or(s2)
}

/// Vencord's `applyRules(content)`: every simple rule, then every regex rule, then a trim.
pub fn apply(rules: &Rules, content: &str) -> String {
    if content.is_empty() { return String::new(); }
    let mut content = content.to_string();
    for r in &rules.strings {
        if !r.only_if.is_empty() && !content.contains(&r.only_if) { continue; }
        // The padding lets a rule see the first and last words as whole words.
        let padded = format!(" {content} ");
        content = trim_one(&replace_all_js(&padded, &r.find, &r.replace.replace("\\n", "\n"))).to_string();
    }
    for r in &rules.regexes {
        if !r.only_if.is_empty() && !content.contains(&r.only_if) { continue; }
        content = r.re.replace(&content, &r.replace.replace("\\n", "\n"));
    }
    content.trim_matches(is_js_space).to_string()
}

// ------------------------------------------------------------------ rules as stored

/// One rule as Vencord stores it (`id` is left out: Vinny doesn't need one).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleData { pub name: String, pub find: String, pub replace: String, pub only_if: String }

impl RuleData {
    /// Nothing typed in any of its four boxes.
    pub fn is_blank(&self) -> bool { self.name.is_empty() && self.find.is_empty() && self.replace.is_empty() && self.only_if.is_empty() }
}

/// Reads a list of rules, `[{"name","find","replace","onlyIfIncludes"}]`. An empty string is no
/// rules. A missing or non-text field is empty; other keys (`id`) are ignored. The error says
/// where, never what the rule says.
pub fn data_from_json(json: &str) -> Result<Vec<RuleData>, String> {
    if json.trim().is_empty() { return Ok(Vec::new()); }
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("not valid JSON ({})", e.classify_name()))?;
    let list = value.as_array().ok_or("not a list of rules")?;
    let mut out = Vec::with_capacity(list.len());
    for (n, item) in list.iter().enumerate() {
        let object = item.as_object().ok_or_else(|| format!("rule {} isn't an object", n + 1))?;
        let text = |key: &str| object.get(key).and_then(serde_json::Value::as_str).unwrap_or("").to_string();
        out.push(RuleData { name: text("name"), find: text("find"), replace: text("replace"), only_if: text("onlyIfIncludes") });
    }
    Ok(out)
}

trait ClassifyName { fn classify_name(&self) -> &'static str; }
impl ClassifyName for serde_json::Error {
    fn classify_name(&self) -> &'static str {
        match self.classify() {
            serde_json::error::Category::Syntax => "syntax",
            serde_json::error::Category::Eof => "ends too early",
            serde_json::error::Category::Data => "data",
            serde_json::error::Category::Io => "read",
        }
    }
}

/// Whether `text` is a list in the JSON form (not the old one-rule-per-line text).
pub fn is_json_list(text: &str) -> bool {
    text.trim_start().starts_with('[') && serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_array())
}

/// The JSON form: Vencord's keys in Vencord's order. Rules with all four boxes empty are left
/// out (Vencord drops those too when they aren't last).
pub fn data_to_json(rules: &[RuleData]) -> String {
    let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
    let items: Vec<String> = rules.iter().filter(|r| !r.is_blank()).map(|r| {
        format!("{{\"name\":{},\"find\":{},\"replace\":{},\"onlyIfIncludes\":{}}}", q(&r.name), q(&r.find), q(&r.replace), q(&r.only_if))
    }).collect();
    format!("[{}]", items.join(","))
}

/// The old one-rule-per-line boxes as rules: (simple, regex). A `# name` line right before a
/// rule is its name; other comments and lines that can't be read are dropped. A simple rule
/// written `/pattern/` was a regex, so it goes to the regex list, ahead of the regex box's own;
/// it replaced every match, which the list writes as `/pattern/g`.
pub fn legacy_to_data(simple: &str, regex: &str) -> (Vec<RuleData>, Vec<RuleData>) {
    fn lines(text: &str) -> Vec<RuleData> {
        let mut out = Vec::new();
        let mut name: Option<String> = None;
        for line in text.lines() {
            let t = line.trim_start();
            if t == "#" || t.starts_with("# ") {
                name = Some(t[1..].trim().to_string());
                continue;
            }
            match split_line(line) {
                Ok(Some((find, replace, only_if))) => out.push(RuleData { name: name.take().unwrap_or_default(), find, replace, only_if }),
                _ => name = None,
            }
        }
        out
    }
    let (mut plain, mut regexes) = (Vec::new(), Vec::new());
    for mut rule in lines(simple) {
        if rule.find.len() > 2 && rule.find.starts_with('/') && rule.find.ends_with('/') {
            rule.find.push('g');
            regexes.push(rule);
        } else {
            plain.push(rule);
        }
    }
    regexes.extend(lines(regex));
    (plain, regexes)
}

/// Rules ready to run from the stored lists, with a note per rule that can't be used (its
/// number and why, never its text). A rule without a Find is skipped, as in Vencord.
fn rules_from_data(simple: &[RuleData], regex: &[RuleData]) -> (Rules, Vec<String>) {
    let mut rules = Rules::default();
    let mut warnings = Vec::new();
    for r in simple.iter().filter(|r| !r.find.is_empty()) {
        rules.strings.push(StringRule { find: r.find.clone(), replace: r.replace.clone(), only_if: r.only_if.clone() });
    }
    for (n, r) in regex.iter().enumerate().filter(|(_, r)| !r.find.is_empty()) {
        let (pattern, flags) = string_to_regex(&r.find);
        match JsRegex::new(&pattern, &flags) {
            Ok(re) => {
                if let Some(c) = re.caveat { warnings.push(format!("Regex Replacements rule {}: {c}", n + 1)); }
                rules.regexes.push(RegexRule { re, replace: r.replace.clone(), only_if: r.only_if.clone() });
            }
            Err(e) => warnings.push(format!("Regex Replacements rule {}: {e}; the rule is off", n + 1)),
        }
    }
    (rules, warnings)
}

/// What the settings popup writes under a Regex Replacements rule whose Find doesn't work:
/// what `new RegExp(...)` would complain about (or, for what Vinny can't run, what it can't).
pub fn find_error(find: &str) -> Option<String> {
    if find.is_empty() { return None; }
    let (pattern, flags) = string_to_regex(find);
    let e = JsRegex::new(&pattern, &flags).err()?;
    let mut shown: String = e.chars().take(160).collect();
    if shown.len() < e.len() { shown.push('…'); }
    Some(shown)
}

/// The popup's Rule Tester: `text` through the two stored lists (Vencord's `applyRules`).
/// Lists that can't be read count as empty.
pub fn test_rules(simple_json: &str, regex_json: &str, text: &str) -> String {
    let simple = data_from_json(simple_json).unwrap_or_default();
    let regex = data_from_json(regex_json).unwrap_or_default();
    apply(&rules_from_data(&simple, &regex).0, text)
}

// ------------------------------------------------------------------ the plugin

#[derive(Default)]
pub struct TextReplace { rules: Rules }

impl Plugin for TextReplace {
    fn name(&self) -> &'static str { "TextReplace" }
    fn description(&self) -> &'static str { "Replace text in your messages. You can find pre-made rules in the #textreplace-rules channel in Vencord's Server" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("textReplace") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt {
                key: "stringRules",
                title: "Simple Replacements",
                description: "Simple find and replace rules. For example, find 'brb' and replace it with 'be right back'",
                kind: OptKind::Rules,
            },
            Opt {
                key: "regexRules",
                title: "Regex Replacements",
                description: "More powerful replacements using Regular Expressions. This section is for advanced users. If you don't understand it, just ignore it",
                kind: OptKind::Rules,
            },
        ]
    }
    fn upgrade(&self, config: &mut Config) {
        // Rules kept in the old form (see the top of this file), read once.
        let simple_old = if config.str("stringRules").is_empty() { config.str("rules").to_string() } else { String::new() };
        let regex_raw = config.str("regexRules").to_string();
        let regex_old = !regex_raw.trim().is_empty() && !is_json_list(&regex_raw);
        if simple_old.trim().is_empty() && !regex_old { return; }
        let (simple, mut regex) = legacy_to_data(&simple_old, if regex_old { &regex_raw } else { "" });
        if !regex_old {
            // Already in the new form: the moved simple rules go ahead of it.
            regex.extend(data_from_json(&regex_raw).unwrap_or_default());
        }
        if !simple_old.trim().is_empty() { config.set("stringRules", data_to_json(&simple).into()); }
        if regex_old || !regex.is_empty() { config.set("regexRules", data_to_json(&regex).into()); }
        // Said once: saved in the new form, the old text goes with the next save.
        config.remove("rules");
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let read = |key: &str| match data_from_json(ctx.config.str(key)) {
            Ok(rules) => rules,
            Err(e) => { ctx.log(Level::Warn, &format!("{key}: {e}; no rules from it")); Vec::new() }
        };
        let (simple, regex) = (read("stringRules"), read("regexRules"));
        let (rules, warnings) = rules_from_data(&simple, &regex);
        for w in &warnings { ctx.log(Level::Warn, w); }
        self.rules = rules;
        // Vencord has no edit listener here: only new messages.
        ctx.hook_send(0)
    }
    fn stop(&mut self) { self.rules = Rules::default(); }
    fn on_send_at(&self, _: u16, text: &str, clock: &Clock, _: &Config) -> Verdict {
        // "Channel used for sharing rules, applying rules here would be messy"
        if clock.place.channel == Some(TEXT_REPLACE_RULES_CHANNEL_ID) { return Verdict::Keep; }
        let out = apply(&self.rules, text);
        if out == text { Verdict::Keep } else { Verdict::Replace(out) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `text` through the rules in the two boxes; the warnings must be none.
    fn run(simple: &str, regex: &str, text: &str) -> String {
        let (r, w) = parse_rules(simple, regex);
        assert!(w.is_empty(), "{w:?}");
        apply(&r, text)
    }

    // The expectations come from running Vencord's `applyRules` and `stringToRegex`
    // (src/plugins/textReplace/index.tsx) in node.

    #[test]
    fn simple_rules_pad_the_text_and_trim_one_space_off_each_end() {
        assert_eq!(run("teh => the", "", "teh room"), "the room");
        // Every occurrence, left to right, not looking at what it just made.
        assert_eq!(run("aa => a", "", "aaaa aaa"), "aa aa");
        // The padding spaces are there for a find to see: a find with spaces around it takes the
        // spaces of the text with it, and one at the very ends takes the padding.
        assert_eq!(run(" i  => I", "", "i think i can"), "IthinkIcan");
        assert_eq!(run("i => I", "", "i think i can"), "I thInk I can");
        assert_eq!(run("x => x ", "", "x  y"), "x   y");
        assert_eq!(run("x => y", "", "  x"), "y", "the text's own space goes with the padding's");
        assert_eq!(run("q => z", "", " "), "", "a message of one space is trimmed to nothing");
    }

    #[test]
    fn rules_run_in_order_simple_first_then_regex() {
        assert_eq!(run("a => b\nb => c", "", "ab"), "cc");
        assert_eq!(run("teh => the", "x+ =>", "tehx  teh"), "the  the");
    }

    #[test]
    fn new_lines_dollars_and_empty_text() {
        assert_eq!(run("brb => be\\nright back", "", "brb"), "be\nright back");
        // `$&`, `$$`, `` $` `` and `$'` mean something in a simple rule's replacement; `$1` and `$<n>` don't.
        assert_eq!(run("x => [$&][$$][$1][$<n>]", "", "axb"), "a[x][$][$1][$<n>]b");
        assert_eq!(run("x => <$`|$'>", "", "axb"), "a< a|b >b");
        assert_eq!(apply(&Rules::default(), ""), "");
        // The result is always trimmed (JavaScript's trim), rules or not.
        assert_eq!(apply(&Rules::default(), "  hi \n"), "hi");
        assert_eq!(apply(&Rules::default(), "\u{feff}\u{a0}hi\u{3000}"), "hi");
    }

    #[test]
    fn only_if_includes_looks_at_the_text_so_far() {
        assert_eq!(run("a => b ?? zzz\nb => c", "", "a"), "a");
        assert_eq!(run("a => b ?? zzz\nb => c", "", "a zzz"), "c zzz");
    }

    #[test]
    fn regex_rules_are_global_only_with_g_or_no_slashes() {
        assert_eq!(run("", "/X/ => -", "aXbXc"), "a-bXc", "/X/ without flags: the first match");
        assert_eq!(run("", "X => -", "aXbXc"), "a-b-c", "a bare pattern: every match");
        assert_eq!(run("", "/X/g => -", "aXbXc"), "a-b-c");
        assert_eq!(run("", "/x/gi => -", "aXbxc"), "a-b-c");
        assert_eq!(run("", "/(\\d+)c/g => $1°C", "20c and 5c"), "20°C and 5°C");
    }

    #[test]
    fn dollar_patterns_in_regex_replacements() {
        // `$1a` is group 1 then "a" (not a group called "1a"); `$01` is group 1; `$10` is group 1 and "0";
        // `$3` with two groups, `$<n>` without names, and `$<` stay as written.
        assert_eq!(run("", "(a)(b) => $1a-$3-$01-$10-$<", "ab"), "aa-$3-a-a0-$<");
        assert_eq!(run("", "(a) => $1a", "ab"), "aab");
        assert_eq!(run("", "(?<first>a)(b) => $<first>-$2-$3-$01-$10-$<nope>-$<", "ab"), "a-b-$3-a-a0--$<");
    }

    #[test]
    fn javascript_empty_matches_and_line_ends() {
        // JavaScript tries again at the end of a non-empty match: "abc".replace(/b*/g, "-") is "-a--c-".
        assert_eq!(run("", "b* => -", "abc"), "-a--c-");
        assert_eq!(apply(&parse_rules("", "/^/gm => >").0, "a\nb"), ">a\n>b");
        // `.` doesn't match CR, LS or PS; `\s` is all of JavaScript's white space, no-break space included.
        assert_eq!(run("", "a.b => X\n/./g => y", "a\rb\nc"), "y\ry\ny");
        assert_eq!(run("", "a\\sb => X", "a\u{a0}b"), "X");
        assert_eq!(run("", "\\S+ => w\n/[\\S]/g => v", "a\u{a0}b"), "v\u{a0}v");
    }

    #[test]
    fn case_insensitive_matching_knows_more_than_ascii() {
        assert_eq!(run("", "/é/i => e", "É"), "e");
        assert_eq!(run("", "/σ/gi => s", "ΣσΣς"), "ssss");
    }

    #[test]
    fn text_is_utf16_unless_the_u_flag() {
        // Without u, `.` matches half an emoji; with u, the whole emoji.
        assert_eq!(run("", "/./g => x", "😀"), "xx");
        assert_eq!(run("", "/./gu => x", "😀"), "x");
        assert_eq!(run("", "/😀+/g => _", "a😀b"), "a_b");
        // A half that is left alone can't be sent: it becomes U+FFFD (JavaScript would send a lone surrogate).
        assert_eq!(run("", "/[\\s\\S]$/ => ", "a😀"), "a\u{fffd}");
    }

    #[test]
    fn what_regex_lite_cannot_do_is_refused_with_a_reason() {
        for (pattern, reason) in [
            ("(?=a)", "look-ahead"), ("(?<!a)b", "look-behind"), ("(a)\\1", "back-references"), ("(?<n>a)\\k<n>", "back-references"),
            ("/\\p{L}/u", "\\p{"), ("/a/y", "sticky"), ("/a/v", "flag v"), ("/a/uv", "flags"), ("/[à-ÿ]/i", "i flag"),
        ] {
            let (rules, warnings) = parse_rules("", &format!("{pattern} => x"));
            assert!(rules.regexes.is_empty(), "{pattern}");
            assert!(warnings.len() == 1 && warnings[0].contains("the rule is off") && warnings[0].contains("line 1") && warnings[0].contains(reason), "{pattern}: {warnings:?}");
        }
        // Mistakes JavaScript refuses too.
        for pattern in ["(", "a**", "[a", "(?i)a", "a{2}{3}", "\\"] {
            assert!(!parse_rules("", &format!("{pattern} => x")).1.is_empty(), "{pattern}");
        }
        // A refused rule is off, the others still run.
        let (r, _) = parse_rules("", "(?=a)b => x\nc => d");
        assert_eq!(apply(&r, "abc"), "abd");
    }

    #[test]
    fn m_flag_with_anchors_is_flagged() {
        let (_, w) = parse_rules("", "/^a/gm => b");
        assert!(w.len() == 1 && w[0].contains("m flag"), "{w:?}");
        assert!(parse_rules("", "/a/gm => b").1.is_empty());
    }

    #[test]
    fn string_to_regex_like_vencord() {
        let t = |s: &str| string_to_regex(s);
        let p = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(t("foo"), p("foo", "g"));
        assert_eq!(t("/foo/"), p("foo", ""));
        assert_eq!(t("/foo/i"), p("foo", "i"));
        assert_eq!(t("/foo/gi"), p("foo", "gi"));
        assert_eq!(t("/a/b/g"), p("a/b", "g"));
        assert_eq!(t("a/b/g"), p("a/b", "g"));
        assert_eq!(t("/"), p("/", "g"));
        assert_eq!(t("//"), p("/", "g"));
        assert_eq!(t("/a"), p("a", "g"));
        assert_eq!(t("a/"), p("a", ""));
        assert_eq!(t("/a/gg"), p("a", "g"), "duplicate flags are dropped");
        assert_eq!(t("/a/ig"), p("a", "ig"));
        assert_eq!(t("a\nb"), p("a\nb", ""), "no match: the whole text, no flags");
        assert_eq!(t("/x/y"), p("x", "y"));
    }

    #[test]
    fn an_empty_replacement_deletes_the_match() {
        // "find =>", with or without the space after the arrow, in both boxes.
        for line in ["zzempty =>", "zzempty => "] {
            assert_eq!(run(line, "", "a zzempty b"), "a  b");
            assert_eq!(run("", &format!("/zz/g{}", &line[line.find(' ').unwrap_or(0)..]), "azzb"), "ab");
        }
        assert_eq!(run("", "/z+/ =>", "azzb"), "ab");
        assert_eq!(run("zzempty =>\nnext => x", "", "zzempty next"), "x");
    }

    #[test]
    fn lines_comments_and_the_old_form() {
        // Comments, empty lines, an empty replacement, `=>` inside a replacement, spaces kept as written.
        let (r, w) = parse_rules("# name of rule\n\n:a: => b => c\nbye =>\n  # still a comment\n#hash => tag", "");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(apply(&r, ":a: bye #hash"), "b => c  tag");
        // A line without an arrow is named by its number, never by its text.
        let (_, w) = parse_rules("fine => ok\nsecret words", "");
        assert_eq!(w, vec!["Simple Replacements line 2: expected `find => replace`".to_string()]);
        // The old Vinny form: /regex/ in the simple box is a regex, every match, with a note.
        let (r, w) = parse_rules("/(\\d+)c/ => $1°C\n/(/ => x", "");
        assert_eq!(apply(&r, "20c 5c"), "20°C 5°C");
        assert!(w.len() == 2 && w[0].contains("written like a regex") && w[1].contains("line 2"), "{w:?}");
    }

    #[test]
    fn only_sends_and_never_in_the_rules_channel() {
        let mut p = TextReplace::default();
        p.rules = parse_rules("teh => the", "").0;
        let plugin: &dyn Plugin = &p;
        let cfg = Config::new(&plugin.options(), None);
        let mut clock = Clock::fixed(0, &|_| None);
        assert_eq!(plugin.on_send_at(0, "teh x", &clock, &cfg), Verdict::Replace("the x".into()));
        assert_eq!(plugin.on_send_at(0, "the x", &clock, &cfg), Verdict::Keep);
        // No rules: Vencord still trims, so does Vinny.
        assert_eq!(TextReplace::default().on_send_at(0, "  hi ", &clock, &cfg), Verdict::Replace("hi".into()));
        clock.place.channel = Some(TEXT_REPLACE_RULES_CHANNEL_ID);
        assert_eq!(plugin.on_send_at(0, "teh x", &clock, &cfg), Verdict::Keep, "Vencord's rules channel");
        assert_eq!(plugin.on_edit_at(0, "teh x", &clock, &cfg), Verdict::Keep, "no edit listener in Vencord");
    }

    #[test]
    fn long_text_is_quick() {
        let text = "a".repeat(3000) + " teh ".repeat(500).as_str();
        let (r, _) = parse_rules("teh => the", "(a+)+b => x\n/\\s*\\w+\\s*$/ => y");
        let t = std::time::Instant::now();
        let _ = apply(&r, &text);
        assert!(t.elapsed().as_millis() < 200, "{:?}", t.elapsed());
    }

    fn data(find: &str, replace: &str) -> RuleData { RuleData { find: find.into(), replace: replace.into(), ..RuleData::default() } }

    #[test]
    fn rules_are_read_and_written_as_vencords_json() {
        let json = r#"[{"name":"Shrug","find":":shrug:","replace":"¯\\_(ツ)_/¯","onlyIfIncludes":"","id":"x"},{"find":"brb","replace":"be right back"}]"#;
        let rules = data_from_json(json).unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!((rules[0].name.as_str(), rules[0].replace.as_str()), ("Shrug", "¯\\_(ツ)_/¯"));
        assert_eq!(rules[1], data("brb", "be right back"), "a missing field is empty");
        // Written with Vencord's keys in Vencord's order, no id; rules with nothing in them are left out.
        let out = data_to_json(&[rules[0].clone(), RuleData::default(), rules[1].clone()]);
        assert_eq!(out, r#"[{"name":"Shrug","find":":shrug:","replace":"¯\\_(ツ)_/¯","onlyIfIncludes":""},{"name":"","find":"brb","replace":"be right back","onlyIfIncludes":""}]"#);
        assert_eq!(data_from_json(&out).unwrap().len(), 2, "reads what it writes");
        assert_eq!(data_to_json(&[]), "[]");
        assert_eq!(data_from_json("").unwrap(), vec![]);
        assert_eq!(data_from_json("  \n").unwrap(), vec![]);
        // Quotes, line breaks and odd characters survive.
        let odd = data("a\"b\\c\n\u{1F600}", "tab\t");
        assert_eq!(data_from_json(&data_to_json(&[odd.clone()])).unwrap(), vec![odd]);
        // Bad input is named without quoting it.
        for bad in ["{}", "[1]", "[{\"find\":\"secret\"", "nope secret"] {
            let e = data_from_json(bad).unwrap_err();
            assert!(!e.contains("secret"), "{e}");
        }
    }

    #[test]
    fn json_rules_apply_like_the_lines_did() {
        let simple = vec![
            RuleData { name: "n".into(), find: "teh".into(), replace: "the".into(), only_if: "".into() },
            RuleData { find: "x".into(), replace: "y".into(), only_if: "needle".into(), ..RuleData::default() },
            RuleData::default(),
            data("", "ignored without a find"),
        ];
        let regex = vec![data("/(\\d+)c/gi", "$1°C"), data("(", "broken"), data("one", "1")];
        let (r, w) = rules_from_data(&simple, &regex);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].starts_with("Regex Replacements rule 2:") && !w[0].contains("broken"), "{w:?}");
        assert_eq!(apply(&r, "teh 20C x one one"), "the 20°C x 1 1");
        assert_eq!(apply(&r, "needle x"), "needle y");
        assert_eq!(test_rules(&data_to_json(&simple), &data_to_json(&regex), "teh 5c"), "the 5°C");
        assert_eq!(test_rules("not json", "[", "teh"), "teh", "unreadable lists are no rules");
        assert_eq!(test_rules("", "", ""), "");
    }

    #[test]
    fn a_bad_regex_has_an_error_and_a_good_one_has_none() {
        assert_eq!(find_error(""), None);
        assert_eq!(find_error("a+"), None);
        assert_eq!(find_error("/(\\d+)c/gi"), None);
        assert!(find_error("(").is_some());
        assert!(find_error("/a/gg").is_none(), "duplicate flags are dropped, as Vencord does");
        assert!(find_error("/a/y").is_some(), "what Vinny can't run is said, not skipped");
        let long = find_error(&format!("({})", "x".repeat(10) + "[")).unwrap();
        assert!(long.chars().count() <= 161);
    }

    #[test]
    fn old_line_rules_become_json_once() {
        let simple = "# Greeting\nhi => hello ?? yo\n\n# not a name\n\nbye =>\n/(\\d+)c/ => $1°C\nbroken line";
        let regex = "/z+/g => Z\n(a|b) => [$1]";
        let (s, r) = legacy_to_data(simple, regex);
        assert_eq!(s, vec![
            RuleData { name: "Greeting".into(), find: "hi".into(), replace: "hello".into(), only_if: "yo".into() },
            data("bye", ""),
        ]);
        assert_eq!(r, vec![data("/(\\d+)c/g", "$1°C"), data("/z+/g", "Z"), data("(a|b)", "[$1]")]);
        assert_eq!(apply(&rules_from_data(&[], &r[..1]).0, "20c or 30c"), "20°C or 30°C", "every match, as before");
        // The plugin does it when it reads its settings.
        let plugin = TextReplace::default();
        let mut cfg = Config::new(&plugin.options(), Some(&serde_json::json!({ "rules": simple, "regexRules": regex })));
        plugin.upgrade(&mut cfg);
        assert_eq!(data_from_json(cfg.str("stringRules")).unwrap(), s);
        assert_eq!(data_from_json(cfg.str("regexRules")).unwrap(), r);
        // A second read of what was saved changes nothing.
        let saved = cfg.saved();
        let mut again = Config::new(&plugin.options(), Some(&saved));
        plugin.upgrade(&mut again);
        assert_eq!(again.saved(), saved);
        assert!(saved.get("rules").is_none());
        // New-form rules are never overwritten by an old `rules` left behind.
        let kept = r#"[{"name":"","find":"a","replace":"b","onlyIfIncludes":""}]"#;
        let mut cfg = Config::new(&plugin.options(), Some(&serde_json::json!({ "rules": simple, "stringRules": kept, "regexRules": kept })));
        plugin.upgrade(&mut cfg);
        assert_eq!((cfg.str("stringRules"), cfg.str("regexRules")), (kept, kept));
        // Nothing saved, or old text with nothing in it: nothing written.
        for saved in [serde_json::json!({}), serde_json::json!({ "rules": "# :shrug: => x\n", "regexRules": "  \n" })] {
            let mut cfg = Config::new(&plugin.options(), Some(&saved));
            plugin.upgrade(&mut cfg);
            assert_eq!(cfg.str("regexRules"), saved["regexRules"].as_str().unwrap_or(""));
        }
        // The old default, a disabled shrug rule, becomes an empty list rather than coming back.
        let mut cfg = Config::new(&plugin.options(), Some(&serde_json::json!({ "rules": "# :shrug: => ¯\\_(ツ)_/¯\n" })));
        plugin.upgrade(&mut cfg);
        assert_eq!(cfg.str("stringRules"), "[]");
    }

    #[test]
    fn a_running_plugin_reads_the_json_and_the_old_lines() {
        use crate::core::{encode_tag, tests::FakeHost, Runtime};
        let clock = Clock::fixed(0, &|_| None);
        let send = |saved: serde_json::Value, text: &str| {
            let mut rt = Runtime::new(vec![Box::new(TextReplace::default())]);
            rt.load(&saved);
            let mut host = FakeHost::default();
            rt.set_enabled(&mut host, "TextReplace", true);
            (rt.on_send(encode_tag(0, 0), text, &clock), rt.save())
        };
        // Nothing saved: no rules (Vencord's default), only the trim.
        assert_eq!(send(serde_json::json!({}), " teh ").0, Verdict::Replace("teh".into()));
        // Vencord's JSON.
        let json = r#"[{"name":"","find":"teh","replace":"the","onlyIfIncludes":""}]"#;
        assert_eq!(send(serde_json::json!({ "options": { "TextReplace": { "stringRules": json } } }), "teh x").0, Verdict::Replace("the x".into()));
        // The old lines work too, and are saved in the new form with the next save.
        let (verdict, saved) = send(serde_json::json!({ "options": { "TextReplace": { "rules": "teh => the", "regexRules": "/x+/ => y" } } }), "teh xx");
        assert_eq!(verdict, Verdict::Replace("the y".into()));
        let options = &saved["options"]["TextReplace"];
        assert_eq!(data_from_json(options["stringRules"].as_str().unwrap()).unwrap(), vec![data("teh", "the")]);
        assert_eq!(data_from_json(options["regexRules"].as_str().unwrap()).unwrap(), vec![data("/x+/", "y")]);
        assert!(options.get("rules").is_none(), "the old text goes with the save that writes the new form");
    }
}
