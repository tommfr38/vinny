//! TextMate grammars and VS Code themes, for ShikiCodeblocks: coloured spans per line.
//!
//! The tokenizer follows `vscode-textmate` (what Shiki runs): earliest match wins, ties go to
//! the end pattern (unless `applyEndPatternLast`) and then to the order of the patterns, `\G`
//! matches only at the anchor, `\A` only on the first line. Grammars and themes are downloaded
//! files, so everything is bounded: regex backtracking, rules, stack depth, steps and time.
//! A pattern that doesn't compile never matches.
//!
//! Not read: grammar `injections`, and `-` exclusions in theme selectors.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use fancy_regex::{Regex, RegexBuilder, RegexInput};
use serde_json::Value;

const MAX_RULES: usize = 60_000;
const MAX_THEME_RULES: usize = 20_000;
const MAX_STACK: usize = 100;
/// A longer line is left in the plain colour.
const MAX_LINE: usize = 5_000;
const BACKTRACKS: usize = 100_000;
const MAX_PATTERN: usize = 64_000;
/// Patterns kept compiled; end patterns with back-references can differ per block.
const MAX_REGEXES: usize = 20_000;

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Style { pub color: Rgb, pub bold: bool, pub italic: bool, pub underline: bool, pub strike: bool }

/// Bytes `start..end` of its line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span { pub start: usize, pub end: usize, pub style: Style }

// ------------------------------------------------------------------ theme

#[derive(Debug)]
struct ThemeRule { parents: Vec<String>, last: String, color: Option<Rgb>, font: Option<String> }

#[derive(Debug)]
pub struct Theme { pub fg: Rgb, pub bg: Rgb, rules: Vec<ThemeRule> }

/// `#rgb`, `#rrggbb` or `#rrggbbaa`, the last blended onto `under`.
pub fn colour(text: &str, under: Rgb) -> Option<Rgb> {
    let hex = text.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    let at = |i: usize, n: usize| u8::from_str_radix(&hex[i..i + n], 16).ok();
    match hex.len() {
        3 | 4 => Some([at(0, 1)? * 17, at(1, 1)? * 17, at(2, 1)? * 17]),
        6 => Some([at(0, 2)?, at(2, 2)?, at(4, 2)?]),
        8 => {
            let a = at(6, 2)? as u32;
            let mix = |c: u8, u: u8| ((c as u32 * a + u as u32 * (255 - a)) / 255) as u8;
            Some([mix(at(0, 2)?, under[0]), mix(at(2, 2)?, under[1]), mix(at(4, 2)?, under[2])])
        }
        _ => None,
    }
}

impl Theme {
    /// A VS Code theme file.
    pub fn parse(json: &str) -> Option<Theme> {
        let v: Value = serde_json::from_str(json).ok()?;
        let list = v.get("tokenColors").or_else(|| v.get("settings")).and_then(Value::as_array)?;
        let light = v["type"].as_str() == Some("light");
        let colours = &v["colors"];
        // A rule without a scope gives the default colours.
        let global = list.iter().find(|r| r.get("scope").is_none()).map(|r| &r["settings"]);
        let pick = |key: &str, setting: &str| colours[key].as_str().or_else(|| global.and_then(|g| g[setting].as_str()));
        let bg = pick("editor.background", "background").and_then(|c| colour(c, [0; 3]))
            .unwrap_or(if light { [255; 3] } else { [30; 3] });
        let fg = pick("editor.foreground", "foreground").and_then(|c| colour(c, bg))
            .unwrap_or(if light { [51; 3] } else { [187; 3] });
        let mut rules = Vec::new();
        for rule in list {
            let selectors: Vec<&str> = match &rule["scope"] {
                Value::String(s) => s.split(',').collect(),
                Value::Array(a) => a.iter().filter_map(Value::as_str).flat_map(|s| s.split(',')).collect(),
                _ => continue,
            };
            let color = rule["settings"]["foreground"].as_str().and_then(|c| colour(c, bg));
            let font = rule["settings"]["fontStyle"].as_str().map(str::to_string);
            for selector in selectors {
                if rules.len() >= MAX_THEME_RULES { break; }
                let mut parts: Vec<String> = selector.split_whitespace().filter(|p| *p != ">").map(str::to_string).collect();
                if parts.iter().any(|p| p == "-" || p.starts_with('-')) || parts.len() > 16 { continue; }
                let Some(last) = parts.pop() else { continue };
                rules.push(ThemeRule { parents: parts, last, color, font: font.clone() });
            }
        }
        Some(Theme { fg, bg, rules })
    }

    /// The look of text inside `scopes`, outermost first: each depth's matching rules are
    /// applied from the least to the most specific, and what a deeper scope says wins.
    pub fn style(&self, scopes: &[Rc<str>]) -> Style {
        let mut style = Style { color: self.fg, ..Default::default() };
        for (depth, scope) in scopes.iter().enumerate() {
            let mut found: Vec<&ThemeRule> = self.rules.iter()
                .filter(|r| covers(&r.last, scope) && parents_match(&r.parents, &scopes[..depth]))
                .collect();
            found.sort_by_key(|r| (r.last.split('.').count(), r.parents.len(), r.parents.iter().map(String::len).sum::<usize>()));
            for rule in found {
                if let Some(c) = rule.color { style.color = c; }
                if let Some(font) = &rule.font {
                    let has = |w: &str| font.split_whitespace().any(|f| f == w);
                    (style.bold, style.italic, style.underline, style.strike) = (has("bold"), has("italic"), has("underline"), has("strikethrough"));
                }
            }
        }
        style
    }
}

fn covers(selector: &str, scope: &str) -> bool {
    scope.strip_prefix(selector).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn parents_match(parents: &[String], ancestors: &[Rc<str>]) -> bool {
    let mut left = ancestors.iter().rev();
    parents.iter().rev().all(|p| left.any(|a| covers(p, a)))
}

// ------------------------------------------------------------------ grammar

#[derive(Debug, Clone)]
enum Ref {
    Rule(usize),
    /// `$base`: the grammar the block is in.
    Base,
    /// Another grammar by scope name, and a rule of its repository.
    Other(String, Option<String>),
}

#[derive(Debug, Default)]
struct Capture { group: usize, name: Option<String>, content: Option<String>, rule: Option<usize> }

#[derive(Debug)]
enum Kind {
    Match { pattern: String, captures: Rc<[Capture]> },
    /// `end` or `while`, which may refer back to what `begin` captured.
    Begin { begin: String, begin_captures: Rc<[Capture]>, end: String, end_captures: Rc<[Capture]>, is_while: bool, end_last: bool },
    Group,
}

#[derive(Debug)]
struct Rule { kind: Kind, name: Option<String>, content: Option<String>, patterns: Vec<Ref> }

#[derive(Debug)]
struct Grammar { scope: String, root: usize, repository: HashMap<String, usize> }

/// The grammars loaded so far (an `include` of one that isn't loaded matches nothing, as in
/// Vencord, which loads only the language asked for) and their compiled patterns.
#[derive(Default)]
pub struct Registry {
    grammars: Vec<Grammar>,
    rules: Vec<Rule>,
    regexes: HashMap<String, Option<Rc<Regex>>>,
}

type Repo = Vec<HashMap<String, usize>>;

impl Registry {
    pub fn has(&self, scope: &str) -> bool { self.grammars.iter().any(|g| g.scope == scope) }

    /// Adds a `.tmLanguage.json` grammar under `scope`. False if it isn't one.
    pub fn add(&mut self, scope: &str, json: &str) -> bool {
        if self.has(scope) { return true; }
        let Ok(v) = serde_json::from_str::<Value>(json) else { return false };
        if !v["patterns"].is_array() { return false; }
        let start = self.rules.len();
        let Some(root) = self.reserve() else { return false };
        let mut repos: Repo = Vec::new();
        let repository = self.repository(&v["repository"], &mut repos, root);
        let patterns = self.patterns(&v["patterns"], &mut repos, root);
        self.rules[root].patterns = patterns;
        if self.rules.len() >= MAX_RULES {
            self.rules.truncate(start);
            return false;
        }
        self.grammars.push(Grammar { scope: scope.to_string(), root, repository });
        true
    }

    fn reserve(&mut self) -> Option<usize> {
        if self.rules.len() >= MAX_RULES { return None; }
        self.rules.push(Rule { kind: Kind::Group, name: None, content: None, patterns: Vec::new() });
        Some(self.rules.len() - 1)
    }

    /// Reserves every name first, so rules can include each other, and pushes the names.
    fn repository(&mut self, v: &Value, repos: &mut Repo, root: usize) -> HashMap<String, usize> {
        let Some(map) = v.as_object() else {
            repos.push(HashMap::new());
            return HashMap::new();
        };
        let ids: HashMap<String, usize> = map.keys().filter_map(|k| Some((k.clone(), self.reserve()?))).collect();
        repos.push(ids.clone());
        for (name, rule) in map {
            if let Some(&id) = ids.get(name) { self.fill(id, rule, repos, root); }
        }
        ids
    }

    fn patterns(&mut self, v: &Value, repos: &mut Repo, root: usize) -> Vec<Ref> {
        let Some(list) = v.as_array() else { return Vec::new() };
        list.iter().filter_map(|p| {
            if let Some(include) = p["include"].as_str() {
                return match include {
                    "$self" => Some(Ref::Rule(root)),
                    "$base" => Some(Ref::Base),
                    _ => match include.split_once('#') {
                        Some(("", name)) => repos.iter().rev().find_map(|r| r.get(name)).map(|&i| Ref::Rule(i)),
                        Some((scope, name)) => Some(Ref::Other(scope.into(), Some(name.into()))),
                        None => Some(Ref::Other(include.into(), None)),
                    },
                };
            }
            let id = self.reserve()?;
            self.fill(id, p, repos, root);
            Some(Ref::Rule(id))
        }).collect()
    }

    fn captures(&mut self, v: &Value, repos: &mut Repo, root: usize) -> Rc<[Capture]> {
        let Some(map) = v.as_object() else { return Rc::from([]) };
        let mut out: Vec<Capture> = map.iter().filter_map(|(k, c)| {
            let group = k.parse().ok()?;
            let rule = c["patterns"].is_array().then(|| {
                let id = self.reserve()?;
                let patterns = self.patterns(&c["patterns"], repos, root);
                self.rules[id].patterns = patterns;
                Some(id)
            }).flatten();
            Some(Capture { group, name: c["name"].as_str().map(str::to_string), content: c["contentName"].as_str().map(str::to_string), rule })
        }).collect();
        out.sort_by_key(|c| c.group);
        out.into()
    }

    fn fill(&mut self, id: usize, v: &Value, repos: &mut Repo, root: usize) {
        let text = |k: &str| v[k].as_str().map(str::to_string);
        let nested = v["repository"].is_object();
        if nested { self.repository(&v["repository"], repos, root); }
        let kind = if let Some(pattern) = text("match") {
            Kind::Match { pattern, captures: self.captures(&v["captures"], repos, root) }
        } else if let Some(begin) = text("begin") {
            let both = |r: &Value, own: &str| if r[own].is_object() { r[own].clone() } else { r["captures"].clone() };
            let begin_captures = self.captures(&both(v, "beginCaptures"), repos, root);
            match (text("end"), text("while")) {
                (_, Some(end)) => Kind::Begin { begin, begin_captures, end, end_captures: self.captures(&both(v, "whileCaptures"), repos, root), is_while: true, end_last: false },
                (Some(end), None) => {
                    let end_last = v["applyEndPatternLast"].as_bool() == Some(true) || v["applyEndPatternLast"].as_i64() == Some(1);
                    Kind::Begin { begin, begin_captures, end, end_captures: self.captures(&both(v, "endCaptures"), repos, root), is_while: false, end_last }
                }
                // A begin with neither is a match.
                (None, None) => Kind::Match { pattern: begin, captures: begin_captures },
            }
        } else {
            Kind::Group
        };
        let mut patterns = self.patterns(&v["patterns"], repos, root);
        // `{"include": …}` as a repository entry.
        if matches!(kind, Kind::Group) && v["include"].is_string() {
            patterns = self.patterns(&Value::Array(vec![serde_json::json!({ "include": v["include"] })]), repos, root);
        }
        if nested { repos.pop(); }
        self.rules[id] = Rule { kind, name: text("name"), content: text("contentName"), patterns };
    }

    /// The match and begin rules `rule`'s patterns stand for, in order.
    fn candidates(&self, rule: usize, base: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut seen = vec![rule];
        let mut left: Vec<&Ref> = self.rules[rule].patterns.iter().rev().collect();
        while let Some(r) = left.pop() {
            let id = match r {
                Ref::Rule(id) => Some(*id),
                Ref::Base => Some(self.grammars[base].root),
                Ref::Other(scope, name) => self.grammars.iter().find(|g| g.scope == *scope).and_then(|g| match name {
                    Some(n) => g.repository.get(n).copied(),
                    None => Some(g.root),
                }),
            };
            let Some(id) = id else { continue };
            if seen.contains(&id) { continue; }
            seen.push(id);
            match self.rules[id].kind {
                Kind::Group => left.extend(self.rules[id].patterns.iter().rev()),
                _ => out.push(id),
            }
        }
        out
    }

    fn regex(&mut self, pattern: &str) -> Option<Rc<Regex>> {
        if let Some(r) = self.regexes.get(pattern) { return r.clone(); }
        if self.regexes.len() >= MAX_REGEXES { self.regexes.clear(); }
        let made = (pattern.len() <= MAX_PATTERN).then(|| {
            // Oniguruma's `$` also matches before a newline, which every line here ends with.
            RegexBuilder::new(pattern).oniguruma_mode(true).multi_line(true).backtrack_limit(BACKTRACKS).delegate_size_limit(1 << 24).build().ok().map(Rc::new)
        }).flatten();
        self.regexes.insert(pattern.to_string(), made.clone());
        made
    }

    /// Coloured spans for every line of `code` (split at `\n`), which together cover the line.
    /// `None`: the grammar isn't loaded, or it took longer than `budget`.
    pub fn highlight(&mut self, scope: &str, theme: &Theme, code: &str, budget: Duration) -> Option<Vec<Vec<Span>>> {
        let base = self.grammars.iter().position(|g| g.scope == scope)?;
        let root = self.grammars[base].root;
        let scopes: Scopes = Rc::from([Rc::from(scope)]);
        let mut run = Run {
            reg: self, theme, base, deadline: Instant::now() + budget, out: Vec::new(), done: 0,
            candidates: HashMap::new(), styles: HashMap::new(),
        };
        let mut stack = vec![Frame { rule: root, end: None, name: scopes.clone(), content: scopes, enter: None, anchor: None, to_eol: false }];
        let mut lines = Vec::new();
        for (number, line) in code.split('\n').enumerate() {
            run.out = Vec::new();
            run.done = 0;
            if line.len() > MAX_LINE {
                let style = Style { color: theme.fg, ..Default::default() };
                lines.push(vec![Span { start: 0, end: line.len(), style }]);
                continue;
            }
            for frame in &mut stack { (frame.enter, frame.anchor) = (None, None); }
            let text = format!("{line}\n");
            run.line(&mut stack, &text, number == 0)?;
            // The added newline isn't part of the line.
            for span in &mut run.out { span.end = span.end.min(line.len()); }
            run.out.retain(|s| s.start < s.end);
            lines.push(std::mem::take(&mut run.out));
        }
        Some(lines)
    }
}

// ------------------------------------------------------------------ tokenizing

type Scopes = Rc<[Rc<str>]>;

#[derive(Clone)]
struct Frame {
    rule: usize,
    end: Option<Rc<str>>,
    /// The scopes of the begin and end matches, and of what is between them.
    name: Scopes,
    content: Scopes,
    /// Where in this line it was pushed, and where `\G` matches.
    enter: Option<usize>,
    anchor: Option<usize>,
    /// Its begin ran to the end of its line, so `\G` matches at the start of the next.
    to_eol: bool,
}

/// A match: each group's bytes.
type Groups = Vec<Option<(usize, usize)>>;

struct Run<'a> {
    reg: &'a mut Registry,
    theme: &'a Theme,
    base: usize,
    deadline: Instant,
    out: Vec<Span>,
    /// How far into the line spans have been made.
    done: usize,
    candidates: HashMap<usize, Rc<[usize]>>,
    styles: HashMap<Scopes, Style>,
}

fn join(scopes: &Scopes, name: Option<&str>, text: &str, groups: &Groups) -> Scopes {
    let Some(name) = name else { return scopes.clone() };
    let name = substitute(name, text, groups);
    scopes.iter().cloned().chain(name.split_whitespace().map(Rc::from)).collect()
}

/// `$1` and `${1:/downcase}` in a scope name.
fn substitute(name: &str, text: &str, groups: &Groups) -> String {
    if !name.contains('$') { return name.to_string(); }
    let group = |n: usize| groups.get(n).copied().flatten().map_or("", |(a, b)| &text[a..b]).trim_start_matches('.');
    let mut out = String::new();
    let mut rest = name;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let braced = rest.starts_with('{');
        let digits: String = rest[braced as usize..].chars().take_while(char::is_ascii_digit).collect();
        let Ok(n) = digits.parse::<usize>() else { out.push('$'); continue };
        let mut used = braced as usize + digits.len();
        let mut value = group(n).to_string();
        if braced && let Some(close) = rest.find('}') {
            match &rest[used..close] {
                ":/downcase" => value = value.to_lowercase(),
                ":/upcase" => value = value.to_uppercase(),
                _ => {}
            }
            used = close + 1;
        }
        // A scope name is one word, however much the group captured.
        out.extend(value.chars().take(100).filter(|c| !c.is_whitespace()));
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

/// `pattern` with its `\A`s matching nothing.
fn never_at_start(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c != '\\' { out.push(c); continue; }
        match chars.next() {
            Some('A') => out.push_str("(?!)"),
            Some(other) => { out.push('\\'); out.push(other); }
            None => out.push('\\'),
        }
    }
    out
}

/// `\1` in an end pattern is what the begin pattern's group 1 matched.
fn back_references(pattern: &str, text: &str, groups: &Groups) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' { out.push(c); continue; }
        match chars.next() {
            Some(d) if d.is_ascii_digit() => {
                let got = groups.get(d as usize - '0' as usize).copied().flatten().map_or("", |(a, b)| &text[a..b]);
                for g in got.chars() {
                    if "\\^$.|?*+()[]{}-".contains(g) { out.push('\\'); }
                    out.push(g);
                }
            }
            Some(other) => { out.push('\\'); out.push(other); }
            None => out.push('\\'),
        }
    }
    out
}

/// Searches already made in this line, by pattern: from where, and what was found.
type Found = HashMap<Rc<str>, (usize, Option<Rc<Groups>>)>;

impl Run<'_> {
    fn search(&mut self, pattern: &str, text: &str, pos: usize, first: bool, anchor: Option<usize>, found: &mut Found) -> Option<Rc<Groups>> {
        // What `\G` matches depends on the anchor, not only on where the search starts.
        let cached = !pattern.contains("\\G");
        if cached && let Some((from, hit)) = found.get(pattern) && *from <= pos && hit.as_ref().is_none_or(|g| g[0].is_some_and(|m| m.0 >= pos)) {
            return hit.clone();
        }
        // `\A` is the start of the block, not of this line.
        let regex = if first || !pattern.contains("\\A") { self.reg.regex(pattern)? } else { self.reg.regex(&never_at_start(pattern))? };
        let input = RegexInput::new(text).from_pos(pos).continue_from_previous_match_end(anchor == Some(pos));
        // Too much backtracking counts as no match.
        let hit = regex.captures_input(input).ok().flatten().map(|c| Rc::new((0..c.len()).map(|i| c.get(i).map(|m| (m.start(), m.end()))).collect::<Groups>()));
        if cached { found.insert(pattern.into(), (pos, hit.clone())); }
        hit
    }

    /// Spans up to `to`, in the look of `scopes`.
    fn produce(&mut self, scopes: &Scopes, to: usize) {
        if to <= self.done { return; }
        let style = match self.styles.get(scopes) {
            Some(s) => *s,
            None => {
                let s = self.theme.style(scopes);
                if self.styles.len() < 10_000 { self.styles.insert(scopes.clone(), s); }
                s
            }
        };
        match self.out.last_mut() {
            Some(last) if last.style == style && last.end == self.done => last.end = to,
            _ => self.out.push(Span { start: self.done, end: to, style }),
        }
        self.done = to;
    }

    /// Tokenizes one line (with its newline) on `stack`. `None`: out of time.
    fn line(&mut self, stack: &mut Vec<Frame>, text: &str, first: bool) -> Option<()> {
        let mut found = Found::new();
        let mut pos = 0;
        let mut anchor = stack.last().filter(|f| f.to_eol).map(|_| 0);
        // `while` rules hold only as long as their condition matches each new line.
        let mut at = 1;
        while at < stack.len() {
            let Kind::Begin { is_while: true, ref end_captures, .. } = self.reg.rules[stack[at].rule].kind else { at += 1; continue };
            let captures = end_captures.clone();
            let pattern = stack[at].end.clone()?;
            match self.search(&pattern, text, pos, first, anchor, &mut Found::new()).filter(|g| g[0].is_some_and(|m| m.0 == pos)) {
                Some(groups) => {
                    let scopes = stack[at].content.clone();
                    self.captures(&scopes, &captures, text, &groups, first, 0)?;
                    let end = groups[0]?.1;
                    self.produce(&scopes, end);
                    anchor = Some(end);
                    pos = pos.max(end);
                    at += 1;
                }
                None => stack.truncate(at),
            }
        }
        self.scan(stack, text, pos, first, anchor, &mut found, 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn scan(&mut self, stack: &mut Vec<Frame>, text: &str, mut pos: usize, first: bool, mut anchor: Option<usize>, found: &mut Found, depth: usize) -> Option<()> {
        // A bound whatever the grammar does: no line needs more steps than this.
        for _ in 0..text.len() * 4 + 100 {
            if Instant::now() > self.deadline { return None; }
            let top = stack.last()?.clone();
            let candidates = match self.candidates.get(&top.rule) {
                Some(c) => c.clone(),
                None => {
                    let c: Rc<[usize]> = self.reg.candidates(top.rule, self.base).into();
                    self.candidates.insert(top.rule, c.clone());
                    c
                }
            };
            // (start, rule; `None` for the end pattern, groups)
            let mut best: Option<(usize, Option<usize>, Rc<Groups>)> = None;
            let (end_first, end) = match self.reg.rules[top.rule].kind {
                Kind::Begin { is_while: false, end_last, .. } => (!end_last, top.end.clone()),
                _ => (true, None),
            };
            if end_first && let Some(end) = &end && let Some(g) = self.search(end, text, pos, first, anchor, found) {
                best = Some((g[0]?.0, None, g));
            }
            for &id in candidates.iter() {
                if best.as_ref().is_some_and(|b| b.0 == pos) { break; }
                let pattern = match &self.reg.rules[id].kind {
                    Kind::Match { pattern, .. } => pattern.clone(),
                    Kind::Begin { begin, .. } => begin.clone(),
                    Kind::Group => continue,
                };
                if let Some(g) = self.search(&pattern, text, pos, first, anchor, found) && best.as_ref().is_none_or(|b| g[0].is_some_and(|m| m.0 < b.0)) {
                    best = Some((g[0]?.0, Some(id), g));
                }
            }
            if !end_first && let Some(end) = &end && let Some(g) = self.search(end, text, pos, first, anchor, found) && best.as_ref().is_none_or(|b| g[0].is_some_and(|m| m.0 < b.0)) {
                best = Some((g[0]?.0, None, g));
            }
            let Some((start, rule, groups)) = best else { break };
            let matched_end = groups[0]?.1;
            self.produce(&top.content, start);
            match rule {
                None => {
                    let Kind::Begin { ref end_captures, .. } = self.reg.rules[top.rule].kind else { break };
                    let captures = end_captures.clone();
                    self.captures(&top.name, &captures, text, &groups, first, depth)?;
                    self.produce(&top.name, matched_end);
                    stack.pop();
                    anchor = top.anchor;
                    // Pushed and popped without moving on: it would go round forever.
                    if top.enter == Some(pos) && matched_end == pos {
                        stack.push(top);
                        break;
                    }
                }
                Some(id) => {
                    let r = &self.reg.rules[id];
                    let name = join(&top.content, r.name.as_deref(), text, &groups);
                    let content_name = r.content.clone();
                    match r.kind {
                        Kind::Match { ref captures, .. } => {
                            let captures = captures.clone();
                            self.captures(&name, &captures, text, &groups, first, depth)?;
                            self.produce(&name, matched_end);
                            if matched_end <= pos { break; }
                        }
                        Kind::Begin { ref begin_captures, ref end, .. } => {
                            let (captures, end) = (begin_captures.clone(), back_references(end, text, &groups));
                            if stack.len() >= MAX_STACK || (matched_end == pos && stack.iter().any(|f| f.rule == id && f.enter == Some(pos))) { break; }
                            self.captures(&name, &captures, text, &groups, first, depth)?;
                            self.produce(&name, matched_end);
                            let content = join(&name, content_name.as_deref(), text, &groups);
                            stack.push(Frame { rule: id, end: Some(end.into()), name, content, enter: Some(pos), anchor, to_eol: matched_end == text.len() });
                            anchor = Some(matched_end);
                        }
                        Kind::Group => break,
                    }
                }
            }
            pos = pos.max(matched_end);
        }
        let rest = stack.last()?.content.clone();
        self.produce(&rest, text.len());
        Some(())
    }

    /// The looks of a match's groups, inside `scopes`.
    fn captures(&mut self, scopes: &Scopes, captures: &[Capture], text: &str, groups: &Groups, first: bool, depth: usize) -> Option<()> {
        if captures.is_empty() { return Some(()); }
        let whole = groups[0]?;
        // Groups inside groups: (the scopes, where they end).
        let mut open: Vec<(Scopes, usize)> = Vec::new();
        for capture in captures {
            let Some((start, end)) = groups.get(capture.group).copied().flatten() else { continue };
            if start >= end { continue; }
            if start > whole.1 { break; }
            while let Some((inner, to)) = open.last().cloned() {
                if to > start { break; }
                self.produce(&inner, to);
                open.pop();
            }
            let outer = open.last().map_or_else(|| scopes.clone(), |o| o.0.clone());
            self.produce(&outer, start);
            let name = join(&outer, capture.name.as_deref(), text, groups);
            if let Some(rule) = capture.rule && depth < 4 {
                let content = join(&name, capture.content.as_deref(), text, groups);
                let mut inner = vec![Frame { rule, end: None, name, content, enter: None, anchor: None, to_eol: false }];
                // The group's text, on its own, with what came before it still visible behind.
                self.scan(&mut inner, &text[..end], start.max(self.done), first, None, &mut Found::new(), depth + 1)?;
                continue;
            }
            if capture.name.is_some() { open.push((name, end)); }
        }
        while let Some((inner, to)) = open.pop() { self.produce(&inner, to); }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEME: &str = r##"{"type":"dark","colors":{"editor.background":"#000000","editor.foreground":"#cccccc"},"tokenColors":[
        {"scope":"keyword","settings":{"foreground":"#ff0000"}},
        {"scope":["string","comment"],"settings":{"foreground":"#00ff00"}},
        {"scope":"string keyword","settings":{"foreground":"#0000ff","fontStyle":"italic bold"}},
        {"scope":"keyword.control","settings":{"foreground":"#aaaaaa"}},
        {"scope":"markup","settings":{"foreground":"#ff0000"}}]}"##;

    const GRAMMAR: &str = r##"{"scopeName":"source.t","patterns":[{"include":"#all"}],"repository":{
        "all":{"patterns":[
            {"match":"(?<![\\w$])(if|let)\\b","name":"keyword.control.t"},
            {"match":"\\b(fn)\\s+(\\w+)","captures":{"1":{"name":"keyword.other"},"2":{"name":"string.name"}}},
            {"begin":"(['\"])","end":"\\1","name":"string.quoted","patterns":[{"match":"\\$\\w+","name":"keyword.var"}]},
            {"begin":"/\\*","end":"\\*/","name":"comment.block"},
            {"begin":"^>","while":"^>","name":"comment.quote"},
            {"match":"(?=x)","name":"keyword"},
            {"match":"\\Gnever","name":"keyword"},
            {"match":"\\A#!.*","name":"comment.shebang"},
            {"include":"source.missing"}]}}}"##;

    fn run(code: &str) -> Vec<Vec<(String, Rgb)>> {
        let mut reg = Registry::default();
        assert!(reg.add("source.t", GRAMMAR));
        let theme = Theme::parse(THEME).unwrap();
        let lines = reg.highlight("source.t", &theme, code, Duration::from_secs(5)).unwrap();
        code.split('\n').zip(lines).map(|(line, spans)| {
            assert_eq!(spans.iter().map(|s| s.end - s.start).sum::<usize>(), line.len(), "the spans cover the line");
            spans.iter().map(|s| (line[s.start..s.end].to_string(), s.style.color)).collect()
        }).collect()
    }

    const PLAIN: Rgb = [204; 3];
    const RED: Rgb = [255, 0, 0];
    const GREEN: Rgb = [0, 255, 0];
    const BLUE: Rgb = [0, 0, 255];
    const GREY: Rgb = [170; 3];

    fn got(parts: &[(&str, Rgb)]) -> Vec<(String, Rgb)> { parts.iter().map(|(t, c)| (t.to_string(), *c)).collect() }

    #[test]
    fn matches_lookbehind_captures_and_the_theme() {
        assert_eq!(run("if $if fn go"), vec![got(&[("if", GREY), (" $if ", PLAIN), ("fn", RED), (" ", PLAIN), ("go", GREEN)])]);
    }

    #[test]
    fn a_dollar_matches_at_the_end_of_each_line() {
        let mut reg = Registry::default();
        assert!(reg.add("source.d", r#"{"patterns":[{"match":"(//).*$","name":"keyword"}]}"#));
        let lines = reg.highlight("source.d", &Theme::parse(THEME).unwrap(), "// a\nb // c", Duration::from_secs(5)).unwrap();
        assert!(lines.iter().all(|l| l.last().unwrap().style.color != PLAIN));
    }

    #[test]
    fn begin_end_with_a_back_reference_over_lines() {
        assert_eq!(run("'a \" $v\nb' let /* c\nif */ x"), vec![
            got(&[("'a \" ", GREEN), ("$v", BLUE)]),
            got(&[("b'", GREEN), (" ", PLAIN), ("let", GREY), (" ", PLAIN), ("/* c", GREEN)]),
            got(&[("if */", GREEN), (" x", PLAIN)]),
        ]);
    }

    #[test]
    fn while_rules_and_anchors() {
        assert_eq!(run("#!x\n> if\n> let\n#!x never"), vec![
            got(&[("#!x", GREEN)]),
            got(&[("> if", GREEN)]),
            got(&[("> let", GREEN)]),
            got(&[("#!x never", PLAIN)]),
        ]);
    }

    #[test]
    fn hostile_files_neither_panic_nor_hang() {
        let mut reg = Registry::default();
        let theme = Theme::parse(THEME).unwrap();
        assert!(!reg.add("a", "{"));
        assert!(!reg.add("a", "[]"));
        assert!(!reg.add("a", &"[".repeat(10_000)));
        for deep in ["(", "(?=", "["] {
            assert!(reg.regex(&deep.repeat(MAX_PATTERN / deep.len())).is_none(), "nested too deep");
        }
        assert!(reg.add("b", r##"{"patterns":[{"match":"("},{"include":"#loop"},{"begin":"(?=a)","end":"(?=a)","patterns":[{"include":"$self"}]},{"match":"(a+)+$\\1"},{"begin":"","end":""}],"repository":{"loop":{"include":"#loop"}}}"##));
        assert!(reg.highlight("b", &theme, &format!("{}b\naaaa", "a".repeat(60)), Duration::from_secs(5)).is_some());
        assert!(reg.highlight("b", &theme, "aaaa", Duration::ZERO).is_none(), "out of time");
        assert!(reg.highlight("none", &theme, "x", Duration::from_secs(1)).is_none());
        assert!(Theme::parse("{}").is_none() && Theme::parse("nonsense").is_none());
        assert_eq!(colour("#é0", [0; 3]), None);
        assert_eq!(colour("#ff000080", [0; 3]), Some([128, 0, 0]));
        assert_eq!(substitute("a.$1.${2:/upcase}.$", "x yz", &vec![None, Some((0, 1)), Some((2, 4))]), "a.x.YZ.$");
    }

    /// Real grammars, as installed by VS Code: every pattern compiles (or is counted).
    /// `cargo test -p vinny -- --ignored vscode`.
    #[test]
    #[ignore]
    fn vscode_grammars_work() {
        let root = "/Applications/Visual Studio Code.app/Contents/Resources/app/extensions";
        let theme = Theme::parse(THEME).unwrap();
        for (scope, path, code) in [
            ("source.cpp", "cpp/syntaxes/cpp.tmLanguage.json", "#include <x>\nint main() { return \"a\\n\"[0]; } // c"),
            ("source.ts", "typescript-basics/syntaxes/TypeScript.tmLanguage.json", "const a: number = `x ${1 + 2}`; // c\nfunction f<T>(x: T) { return /re+/g }"),
            ("source.python", "python/syntaxes/MagicPython.tmLanguage.json", "def f(a, b=1):\n    return f'{a}' # c"),
            ("source.rust", "rust/syntaxes/rust.tmLanguage.json", "fn main() { let x = r#\"y\"#; println!(\"{x}\"); }"),
            ("text.html.markdown", "markdown-basics/syntaxes/markdown.tmLanguage.json", "# h\n> q\n**b** `c`"),
        ] {
            let Ok(json) = std::fs::read_to_string(format!("{root}/{path}")) else { continue };
            let mut reg = Registry::default();
            assert!(reg.add(scope, &json), "{path}");
            let start = Instant::now();
            let lines = reg.highlight(scope, &theme, code, Duration::from_secs(20)).expect("in time");
            for p in reg.regexes.iter().filter(|(_, r)| r.is_none()).map(|(p, _)| p) {
                let why = RegexBuilder::new(p).oniguruma_mode(true).delegate_size_limit(1 << 24).build().err();
                eprintln!("    {}", why.map_or_else(String::new, |e| e.to_string()).chars().take(150).collect::<String>());
            }
            let bad = reg.regexes.iter().filter(|(_, r)| r.is_none()).map(|(p, _)| p.as_str()).collect::<Vec<_>>();
            eprintln!("{scope}: {:?}, {} of {} patterns don't compile", start.elapsed(), bad.len(), reg.regexes.len());
            assert!(lines.iter().flatten().any(|s| s.style.color != PLAIN), "{scope}: nothing coloured");
        }
    }
}
