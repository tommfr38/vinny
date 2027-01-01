//! Reading a theme's CSS: what it asks for, and how much of that Vinny
//! understands.
//!
//! Phoenix has no web page, so only what means something without one can be
//! understood: values set for the whole app (Discord's colour variables, a
//! background picture). Everything else is an error in the report, to be taken
//! on one kind at a time. Understanding something doesn't draw it yet.

use std::collections::{BTreeMap, BTreeSet};

/// Red, green, blue and how solid (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour(pub u8, pub u8, pub u8, pub f32);

#[derive(Clone, Debug, PartialEq)]
pub enum Meaning {
    Colour(Colour),
    /// The picture behind the app, and how to fit it.
    Picture(String),
    PictureBlur(f32),
    PictureSize(String),
    PicturePosition(String),
}

/// Where something was written.
#[derive(Clone, Debug, PartialEq)]
pub struct At { pub file: String, pub line: u32 }

#[derive(Debug)]
pub struct Understood { pub at: At, pub name: String, pub meaning: Meaning, pub note: Option<&'static str> }

#[derive(Debug)]
pub struct Problem {
    pub at: At,
    /// The kind of thing that's missing, for counting.
    pub kind: &'static str,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct Theme {
    pub name: String,
    pub author: String,
    pub version: String,
    pub understood: Vec<Understood>,
    pub problems: Vec<Problem>,
}

/// Every colour Discord has, by name (read out of Phoenix).
const DISCORD: &str = include_str!("discord_colours.txt");

/// Names themes use that Discord has since replaced, and what they colour now.
/// Where two lead to the same colour, the later one wins.
const OLD: &[(&str, &[&str])] = &[
    ("header-primary", &["text-strong"]),
    ("header-secondary", &["text-subtle"]),
    ("header-muted", &["text-muted"]),
    ("text-normal", &["text-default"]),
    ("text-primary", &["text-strong"]),
    ("text-secondary", &["text-subtle"]),
    ("text-positive", &["text-feedback-positive"]),
    ("text-warning", &["text-feedback-warning"]),
    ("text-danger", &["text-feedback-critical"]),
    ("interactive-normal", &["interactive-text-default", "interactive-icon-default"]),
    ("interactive-hover", &["interactive-text-hover", "interactive-icon-hover"]),
    ("interactive-active", &["interactive-text-active", "interactive-icon-active"]),
    ("background-tertiary", &["background-base-lowest"]),
    ("background-secondary", &["background-base-lowest"]),
    ("background-primary", &["background-base-lower", "chat-background-default", "chat-background"]),
    ("background-floating", &["background-surface-high", "background-surface-higher"]),
    ("background-nested-floating", &["background-surface-higher"]),
    ("background-modifier-hover", &["interactive-background-hover", "background-mod-subtle"]),
    ("background-modifier-selected", &["interactive-background-selected", "background-mod-normal"]),
    ("background-modifier-active", &["interactive-background-active", "background-mod-strong"]),
    ("background-modifier-accent", &["border-subtle"]),
    ("background-mentioned", &["message-mentioned-background-default"]),
    ("background-mentioned-hover", &["message-mentioned-background-hover"]),
    ("background-message-hover", &["message-background-hover"]),
    ("channeltextarea-background", &["channeltextarea-background", "chat-input-background"]),
    ("activity-card-background", &["card-background-default"]),
    ("border-faint", &["border-muted"]),
    ("brand-experiment", &["background-brand", "text-brand"]),
    ("brand-500", &["background-brand", "text-brand"]),
];

/// Parts of Discord's web page, by the class name before its hash, and the
/// Phoenix colours that paint the same part: background, text, border.
const PARTS: &[(&str, &[&str], &[&str], &[&str])] = &[
    ("app", &["background-base-lowest", "app-frame-background"], &[], &[]),
    ("appMount", &["background-base-lowest", "app-frame-background"], &[], &[]),
    ("bg", &["background-base-lowest", "app-frame-background"], &[], &[]),
    ("baseLayer", &["background-base-lowest"], &[], &[]),
    ("layer", &["background-base-lowest"], &[], &[]),
    ("guilds", &["background-base-lowest"], &[], &[]),
    ("tree", &["background-base-lowest"], &[], &[]),
    ("sidebar", &["background-base-lower", "channel-background-default"], &["channels-default"], &[]),
    ("sidebarRegionScroller", &["background-base-lower"], &[], &[]),
    ("privateChannels", &["background-base-lower", "channel-background-default"], &["channels-default"], &[]),
    ("panels", &["panel-bg"], &[], &[]),
    ("chat", &["chat-background", "chat-background-default"], &[], &["chat-border"]),
    ("chatContent", &["chat-background", "chat-background-default"], &[], &[]),
    ("channelTextArea", &["chat-input-background", "channeltextarea-background"], &[], &[]),
    ("channelAttachmentArea", &["chat-input-background"], &[], &[]),
    ("members", &["background-base-lower"], &[], &[]),
    ("membersWrap", &["background-base-lower"], &[], &[]),
    ("mentioned", &["message-mentioned-background-default"], &[], &[]),
    ("embedFull", &["embed-background"], &[], &[]),
    ("embed", &["embed-background"], &[], &[]),
    ("modal", &["modal-background"], &[], &[]),
    ("modalRoot", &["modal-background"], &[], &[]),
    ("uploadModal", &["modal-background"], &[], &[]),
    ("footer", &["modal-footer-background"], &[], &[]),
    ("popout", &["background-surface-high"], &[], &[]),
    ("popoutContainer", &["background-surface-high"], &[], &[]),
    ("messagesPopoutWrap", &["background-surface-high"], &[], &[]),
    ("contextMenu", &["background-surface-high"], &[], &[]),
    ("menu", &["background-surface-high"], &[], &[]),
    ("autocompleteInner", &["background-surface-high"], &[], &[]),
    ("quickswitcher", &["background-surface-high"], &[], &[]),
    ("emojiPicker", &["background-surface-high"], &[], &[]),
    ("picker", &["background-surface-high"], &[], &[]),
    ("tooltip", &["background-surface-highest"], &[], &[]),
    ("tooltipPrimary", &["background-surface-highest"], &[], &[]),
    ("userPopoutOuter", &["user-profile-container-background"], &[], &["user-profile-border"]),
    ("userProfileModalOuter", &["user-profile-container-background"], &[], &["user-profile-border"]),
    ("userProfileInnerWithBanner", &["user-profile-overlay-background"], &[], &[]),
    ("input", &["input-background-default"], &["input-text-default"], &["input-border-default"]),
    ("inputDefault", &["input-background-default"], &["input-text-default"], &["input-border-default"]),
    ("searchBar", &["input-background-default"], &["input-text-default"], &["input-border-default"]),
    ("checkbox", &["checkbox-background-default"], &[], &["checkbox-border-default"]),
    ("lookFilled", &["control-primary-background-default"], &["control-primary-text-default"], &["control-primary-border-default"]),
    ("colorBrand", &["control-primary-background-default"], &["control-primary-text-default"], &[]),
    ("colorRed", &["control-critical-primary-background-default"], &["control-critical-primary-text-default"], &[]),
    ("actionRed", &["control-critical-primary-background-default"], &["control-critical-primary-text-default"], &[]),
    ("lookOutlined", &["control-secondary-background-default"], &["control-secondary-text-default"], &["control-secondary-border-default"]),
    ("lookInverted", &["control-overlay-primary-background-default"], &["control-overlay-primary-text-default"], &[]),
    ("reaction", &["reaction-background-default"], &["reaction-text-default"], &["reaction-border-default"]),
    ("reactionCount", &[], &["reaction-text-default"], &[]),
    ("card", &["card-background-default"], &[], &["card-border-default"]),
    ("itemCard", &["card-background-default"], &[], &["card-border-default"]),
    ("link", &[], &["text-link"], &[]),
    ("jumpToPresentBar", &["background-brand"], &[], &[]),
    ("newMessagesBar", &["background-brand"], &[], &[]),
    ("divider", &["border-subtle"], &[], &["border-subtle"]),
    ("scroller", &[], &[], &[]),
];

/// The Phoenix part a rule styles: the known class in its last compound
/// selector (`.a .b` styles `.b`). `Err` says why it can't be matched.
type Part = (&'static str, &'static [&'static str], &'static [&'static str], &'static [&'static str]);

/// Which state a rule is for: "" (default), "hover", "active" or "selected".
fn part(selector: &str) -> Result<(&'static Part, &'static str), String> {
    let last = selector.rsplit(|c: char| c.is_whitespace() || c == '>' || c == '+' || c == '~').find(|s| !s.is_empty()).unwrap_or("");
    if last.contains("::") || last.contains(":before") || last.contains(":after") {
        return Err("adds a drawing of its own (::before/::after)".into());
    }
    let classes: Vec<&str> = last.split(['.', '[', ':']).filter_map(|c| c.split(['_', '-']).next()).filter(|c| !c.is_empty()).collect();
    let state = if last.contains(":hover") { "hover" }
        else if last.contains(":active") { "active" }
        else if classes.iter().any(|c| c.starts_with("selected")) { "selected" }
        else if last.contains(":focus") { return Err("a focus state".into()) }
        else { "" };
    let found = classes.iter().rev().find_map(|c| PARTS.iter().find(|p| p.0 == *c));
    found.map(|p| (p, state)).ok_or_else(|| format!("no Phoenix part for `{}` yet", short(last)))
}

/// A part's colour for a state: `control-primary-background-default` becomes
/// `...-hover`; one with no state in its name gets it added. `None` if Phoenix
/// has no such colour.
fn in_state(name: &str, state: &str) -> Option<String> {
    if state.is_empty() { return Some(name.to_string()); }
    let named = match name.strip_suffix("-default") {
        Some(stem) => format!("{stem}-{state}"),
        None => format!("{name}-{state}"),
    };
    DISCORD.lines().any(|l| l == named).then_some(named)
}

/// The colour in a value that may hold more: `1px solid #fff`, or the first
/// colour of a gradient. The flag says whether it was a gradient.
fn colour_in(value: &str) -> Option<(Colour, bool)> {
    if let Some(c) = colour(value) { return Some((c, false)); }
    let gradient = value.contains("gradient(");
    let mut before = None;
    for (i, c) in value.char_indices() {
        let rest = &value[i..];
        for f in ["rgba(", "rgb(", "hsla(", "hsl("] {
            if rest.starts_with(f) && before.is_none_or(|b: char| !b.is_alphanumeric() && b != '-') {
                if let Some(end) = rest.find(')') { if let Some(c) = colour(&rest[..=end]) { return Some((c, gradient)); } }
            }
        }
        before = Some(c);
    }
    value.split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')')
        .find_map(|t| colour(t))
        .map(|c| (c, gradient))
}

fn is_colour(name: &str) -> bool {
    OLD.iter().any(|o| o.0 == name) || DISCORD.lines().any(|line| line == name)
}

/// The longest selector nested rules may add up to.
const SELECTOR: usize = 64 << 10;
const BAD_SYNTAX: &str = "broken CSS";
const IMPORT: &str = "an imported file couldn't be read";
const PART: &str = "rules for a part of Discord's web page Vinny can't match yet";
const PART_STYLE: &str = "styles on a matched part other than colours";
const LIGHT: &str = "settings for the light theme only";
const CONDITION: &str = "rules with conditions (@media, @supports)";
const ANIMATION: &str = "animations (@keyframes)";
const FONT: &str = "fonts (@font-face)";
const AT_RULE: &str = "other @ rules";
const OWN: &str = "the theme's own settings that nothing reads yet";
const PROPERTY: &str = "styles on the whole app other than a background picture";
const VALUE: &str = "values Vinny can't read";

/// The most imported files, and how deep they may import each other.
const IMPORTS: usize = 16;
const DEPTH: usize = 4;

enum Node {
    Statement { text: String, line: u32 },
    Block { prelude: String, line: u32, body: Vec<Node> },
}

/// Comments out, line breaks kept.
fn without_comments(css: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(css.len());
    let mut chars = css.chars().peekable();
    let mut quote = None;
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                out.push(c);
                if c == '\\' { out.extend(chars.next()); }
                // A string can't run past its line.
                else if c == q || c == '\n' { quote = None; }
            }
            None if c == '/' && chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if c == '\n' { out.push(c); }
                    if last == '*' && c == '/' { break; }
                    last = c;
                }
                out.push(' ');
            }
            None => {
                if c == '"' || c == '\'' { quote = Some(c); }
                out.push(c);
            }
        }
    }
    out
}

struct Reader<'a> { chars: &'a [char], at: usize, line: u32, broken: Vec<(u32, &'static str)> }

impl Reader<'_> {
    /// Statements and blocks up to the `}` closing this level.
    fn nodes(&mut self, depth: usize) -> Vec<Node> {
        let (mut nodes, mut text, mut line) = (Vec::new(), String::new(), 0);
        let (mut round, mut quote) = (0u32, None);
        while let Some(&c) = self.chars.get(self.at) {
            self.at += 1;
            if c == '\n' { self.line += 1; }
            if line == 0 && !c.is_whitespace() && c != '}' && c != ';' { line = self.line; }
            if let Some(q) = quote {
                text.push(c);
                if c == '\\' { if let Some(&next) = self.chars.get(self.at) { text.push(next); self.at += 1; } }
                else if c == q || c == '\n' { quote = None; }
                continue;
            }
            match c {
                '"' | '\'' => { quote = Some(c); text.push(c); }
                '(' => { round += 1; text.push(c); }
                ')' => { round = round.saturating_sub(1); text.push(c); }
                '{' if depth < 32 => {
                    let body = self.nodes(depth + 1);
                    nodes.push(Node::Block { prelude: text.trim().to_string(), line: line.max(1), body });
                    (text, line, round) = (String::new(), 0, 0);
                }
                ';' | '}' if round == 0 => {
                    if !text.trim().is_empty() { nodes.push(Node::Statement { text: text.trim().to_string(), line }); }
                    (text, line) = (String::new(), 0);
                    if c == '}' {
                        if depth > 0 { return nodes; }
                        self.broken.push((self.line, "a } with nothing to close"));
                    }
                }
                _ => text.push(c),
            }
        }
        if depth > 0 { self.broken.push((self.line, "a { that is never closed")); }
        if !text.trim().is_empty() { nodes.push(Node::Statement { text: text.trim().to_string(), line }); }
        nodes
    }
}

/// One `property: value`, and the selector it's written under.
struct Declaration { at: At, property: String, value: String }

struct Rule { at: At, selector: String, declarations: Vec<Declaration> }

struct Collected<'a> {
    fetch: &'a mut dyn FnMut(&str) -> Result<String, String>,
    fetched: BTreeSet<String>,
    rules: Vec<Rule>,
    problems: Vec<Problem>,
}

/// The address in `@import url("...")` or `@import "..."`.
fn imported(statement: &str) -> Option<&str> {
    let rest = statement.strip_prefix("@import")?.trim();
    let rest = rest.strip_prefix("url(").map_or(rest, |r| r.split(')').next().unwrap_or(r)).trim();
    let quoted = rest.strip_prefix('"').and_then(|r| r.split('"').next())
        .or_else(|| rest.strip_prefix('\'').and_then(|r| r.split('\'').next()));
    Some(quoted.unwrap_or(rest)).filter(|a| !a.is_empty())
}

impl Collected<'_> {
    fn file(&mut self, file: &str, css: &str, depth: usize) {
        let chars = without_comments(css);
        let mut reader = Reader { chars: &chars, at: 0, line: 1, broken: Vec::new() };
        let nodes = reader.nodes(0);
        for (line, what) in reader.broken {
            self.problem(file, line, BAD_SYNTAX, what.into());
        }
        self.walk(file, nodes, "", depth);
    }

    fn problem(&mut self, file: &str, line: u32, kind: &'static str, detail: String) {
        self.problems.push(Problem { at: At { file: file.into(), line }, kind, detail });
    }

    fn walk(&mut self, file: &str, nodes: Vec<Node>, selector: &str, depth: usize) {
        let mut own = Vec::new();
        let mut first = 0;
        for node in nodes {
            match node {
                Node::Statement { text, line } if text.starts_with("@import") => self.import(file, line, &text, depth),
                Node::Statement { text, line } if text.starts_with('@') => {
                    if !text.starts_with("@charset") { self.problem(file, line, AT_RULE, text); }
                }
                Node::Statement { text, line } => match text.split_once(':') {
                    Some((property, value)) if !selector.is_empty() => {
                        if own.is_empty() { first = line; }
                        let value = value.trim().trim_end_matches("!important").trim();
                        own.push(Declaration { at: At { file: file.into(), line }, property: property.trim().into(), value: value.into() });
                    }
                    _ => self.problem(file, line, BAD_SYNTAX, format!("`{}` is not a rule or a setting", short(&text))),
                },
                Node::Block { prelude, line, body } if prelude.starts_with('@') => {
                    let name = prelude.split(|c: char| c.is_whitespace() || c == '(').next().unwrap_or("");
                    let kind = match name {
                        "@media" | "@supports" | "@container" => CONDITION,
                        "@keyframes" | "@-webkit-keyframes" => ANIMATION,
                        "@font-face" => FONT,
                        _ => AT_RULE,
                    };
                    drop(body);
                    self.problem(file, line, kind, short(&prelude));
                }
                Node::Block { prelude, line, body } => {
                    // Each `&` takes in the whole selector around it: `&&` in `&&` doubles it every time.
                    if prelude.len() + prelude.matches('&').count().max(1) * selector.len() > SELECTOR {
                        self.problem(file, line, BAD_SYNTAX, "a selector that grows without end".into());
                        continue;
                    }
                    let inner = match (selector.is_empty(), prelude.contains('&')) {
                        (true, _) => prelude,
                        (false, true) => prelude.replace('&', selector),
                        (false, false) => format!("{selector} {prelude}"),
                    };
                    self.walk(file, body, &inner, depth);
                }
            }
        }
        if !own.is_empty() {
            self.rules.push(Rule { at: At { file: file.into(), line: first }, selector: selector.into(), declarations: own });
        }
    }

    fn import(&mut self, file: &str, line: u32, statement: &str, depth: usize) {
        let Some(address) = imported(statement) else { return self.problem(file, line, IMPORT, short(statement)) };
        let address = address.to_string();
        let refused = if !address.starts_with("https://") {
            Some("only https links are followed")
        } else if depth >= DEPTH || self.fetched.len() >= IMPORTS {
            Some("too many imports")
        } else {
            None
        };
        if let Some(why) = refused { return self.problem(file, line, IMPORT, format!("{address}: {why}")); }
        if !self.fetched.insert(address.clone()) { return; }
        match (self.fetch)(&address) {
            Ok(css) => {
                let name = address.rsplit('/').next().unwrap_or(&address).to_string();
                self.file(&name, &css, depth + 1);
            }
            Err(e) => self.problem(file, line, IMPORT, format!("{address}: {e}")),
        }
    }
}

fn short(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match one_line.char_indices().nth(90) {
        Some((end, _)) => format!("{}...", &one_line[..end]),
        None => one_line,
    }
}

/// Whether a selector means all of Discord (`Some(true)`), all of it only in
/// the light theme (`Some(false)`), or one part of it (`None`).
fn whole_app(selector: &str) -> Option<bool> {
    let mut light = false;
    for one in selector.split(',') {
        let names = one.split_whitespace().flat_map(|c| c.split('.')).filter(|n| !n.is_empty());
        let mut all = true;
        let mut this_light = false;
        for name in names {
            match name {
                ":root" | "html" | "body" | "*" | "#app-mount" | "theme-dark" | "theme-darker" | "theme-midnight" | "visual-refresh" => {}
                "theme-light" => this_light = true,
                _ => all = false,
            }
        }
        if all && !this_light { return Some(true); }
        light |= all;
    }
    light.then_some(false)
}

/// The value with every `var(--name, otherwise)` replaced, noting the names used.
fn resolve(value: &str, variables: &BTreeMap<String, (At, String)>, used: &mut BTreeSet<String>, depth: usize) -> Result<String, String> {
    let Some(start) = value.find("var(") else { return Ok(value.to_string()) };
    if depth > 16 { return Err("variables that refer to each other".into()); }
    let inside = &value[start + 4..];
    let (mut round, mut comma, mut end) = (0, None, None);
    for (at, c) in inside.char_indices() {
        match c {
            '(' => round += 1,
            ')' if round == 0 => { end = Some(at); break; }
            ')' => round -= 1,
            ',' if round == 0 && comma.is_none() => comma = Some(at),
            _ => {}
        }
    }
    let end = end.ok_or("an unfinished var()")?;
    let name = inside[..comma.unwrap_or(end)].trim();
    let found = match variables.get(name) {
        Some((_, v)) => { used.insert(name.to_string()); resolve(v, variables, used, depth + 1)? }
        None => match comma {
            Some(at) => resolve(inside[at + 1..end].trim(), variables, used, depth + 1)?,
            None => return Err(format!("uses {name}, which the theme never sets")),
        },
    };
    let rest = format!("{}{found}{}", &value[..start], &inside[end + 1..]);
    if rest.len() > 4096 { return Err("a value that grows without end".into()); }
    resolve(&rest, variables, used, depth + 1)
}

fn colour(value: &str) -> Option<Colour> {
    let value = value.trim().to_ascii_lowercase();
    match value.as_str() {
        "transparent" => return Some(Colour(0, 0, 0, 0.0)),
        "white" => return Some(Colour(255, 255, 255, 1.0)),
        "black" => return Some(Colour(0, 0, 0, 1.0)),
        "red" => return Some(Colour(255, 0, 0, 1.0)),
        "green" => return Some(Colour(0, 128, 0, 1.0)),
        "blue" => return Some(Colour(0, 0, 255, 1.0)),
        "yellow" => return Some(Colour(255, 255, 0, 1.0)),
        "orange" => return Some(Colour(255, 165, 0, 1.0)),
        "gray" | "grey" => return Some(Colour(128, 128, 128, 1.0)),
        "silver" => return Some(Colour(192, 192, 192, 1.0)),
        "purple" => return Some(Colour(128, 0, 128, 1.0)),
        _ => {}
    }
    if let Some(hex) = value.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) { return None; }
        let pairs: Vec<u8> = match hex.len() {
            3 | 4 => hex.chars().map(|c| c.to_digit(16).unwrap_or(0) as u8 * 17).collect(),
            6 | 8 => (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0)).collect(),
            _ => return None,
        };
        return Some(Colour(pairs[0], pairs[1], pairs[2], pairs.get(3).map_or(1.0, |&a| a as f32 / 255.0)));
    }
    let (kind, rest) = value.split_once('(')?;
    let parts: Vec<&str> = rest.strip_suffix(')')?.split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
    if !(3..=4).contains(&parts.len()) { return None; }
    let number = |p: &str, whole: f32| match p.strip_suffix('%') {
        Some(n) => n.parse::<f32>().ok().map(|n| n / 100.0 * whole),
        None => p.parse::<f32>().ok(),
    }.filter(|n| n.is_finite());
    let alpha = match parts.get(3) { Some(p) => number(p, 1.0)?.clamp(0.0, 1.0), None => 1.0 };
    let byte = |n: f32| n.round().clamp(0.0, 255.0) as u8;
    match kind {
        "rgb" | "rgba" => Some(Colour(byte(number(parts[0], 255.0)?), byte(number(parts[1], 255.0)?), byte(number(parts[2], 255.0)?), alpha)),
        "hsl" | "hsla" => {
            let h = number(parts[0].trim_end_matches("deg"), 360.0)?.rem_euclid(360.0);
            let s = number(parts[1], 1.0)?.clamp(0.0, 1.0);
            let l = number(parts[2], 1.0)?.clamp(0.0, 1.0);
            let a = s * l.min(1.0 - l);
            let channel = |n: f32| {
                let k = (n + h / 30.0) % 12.0;
                byte((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0)
            };
            Some(Colour(channel(0.0), channel(8.0), channel(4.0), alpha))
        }
        _ => None,
    }
}

/// The address in a lone `url(...)`.
fn address(value: &str) -> Option<String> {
    let inside = value.trim().strip_prefix("url(")?.strip_suffix(')')?.trim().trim_matches(['"', '\'']);
    (inside.starts_with("https://") && !inside.contains(')')).then(|| inside.to_string())
}

fn why_unreadable(value: &str) -> String {
    let what = if value.contains("gradient(") { "gradients aren't understood yet" }
        else if value.contains("calc(") { "calc() isn't understood yet" }
        else if value.contains("url(") { "a picture where a colour goes" }
        else { "not a colour Vinny can read" };
    format!("{what}: {}", short(value))
}

/// What one setting for the whole app means, if Vinny knows.
fn meaning(name: &str, value: &str) -> Option<Result<Meaning, String>> {
    let bare = name.strip_prefix("--").unwrap_or("");
    if is_colour(bare) {
        return Some(colour(value).map(Meaning::Colour).ok_or_else(|| why_unreadable(value)));
    }
    let unreadable = || format!("can't read `{}`", short(value));
    Some(match name {
        "--background-image" | "background-image" | "background" => match address(value) {
            Some(a) => Ok(Meaning::Picture(a)),
            None if name != "--background-image" => return None,
            None => Err(format!("the picture must be an https link: {}", short(value))),
        },
        "--background-image-blur" => value.strip_suffix("px").unwrap_or(value).parse().map(Meaning::PictureBlur).map_err(|_| unreadable()),
        "--background-image-size" if ["cover", "contain"].contains(&value) => Ok(Meaning::PictureSize(value.into())),
        "--background-image-position" if ["center", "top", "right", "bottom", "left"].contains(&value) => Ok(Meaning::PicturePosition(value.into())),
        "--background-image-size" | "--background-image-position" => Err(unreadable()),
        _ => return None,
    })
}

/// `@name`, `@author` and `@version` from the comment at the top.
pub fn header(css: &str, key: &str) -> String {
    let top = css.split("*/").next().unwrap_or("");
    top.lines().filter_map(|l| l.trim().trim_start_matches(['/', '*']).trim().strip_prefix(key))
        .find(|rest| rest.starts_with(char::is_whitespace)).map(|rest| rest.trim().to_string()).unwrap_or_default()
}

/// Reads the theme in `css`. `fetch` gets an imported file's text.
pub fn read(file: &str, css: &str, fetch: &mut dyn FnMut(&str) -> Result<String, String>) -> Theme {
    let mut all = Collected { fetch, fetched: BTreeSet::new(), rules: Vec::new(), problems: Vec::new() };
    all.file(file, css, 0);
    let Collected { rules, mut problems, .. } = all;
    let mut theme = Theme { name: header(css, "@name"), author: header(css, "@author"), version: header(css, "@version"), ..Theme::default() };

    // Settings for the whole app: as in CSS, the last one written wins.
    let mut variables: BTreeMap<String, (At, String)> = BTreeMap::new();
    let mut parts = Vec::new();
    let mut styles: Vec<Declaration> = Vec::new();
    for rule in rules {
        match whole_app(&rule.selector) {
            Some(true) => for d in rule.declarations {
                if d.property.starts_with("--") { variables.insert(d.property, (d.at, d.value)); } else { styles.push(d); }
            },
            Some(false) => problems.push(Problem { at: rule.at, kind: LIGHT, detail: short(&rule.selector) }),
            None => parts.push(rule),
        }
    }

    let mut used = BTreeSet::new();
    let styles = styles.into_iter().map(|d| (d.property, d.at, d.value));
    let set = variables.iter().map(|(name, (at, value))| (name.clone(), at.clone(), value.clone()));
    let mut unread = Vec::new();
    for (name, at, value) in set.chain(styles) {
        let mut used_here = BTreeSet::new();
        let resolved = resolve(&value, &variables, &mut used_here, 0);
        let found = match &resolved {
            Ok(v) => meaning(&name, v),
            // Only worth saying for something Vinny would otherwise understand.
            Err(e) => meaning(&name, "").map(|_| Err(e.clone())),
        };
        match found {
            Some(Ok(meaning)) => { used.extend(used_here); theme.understood.push(Understood { at, name, meaning, note: None }); }
            Some(Err(e)) => { used.extend(used_here); problems.push(Problem { at, kind: VALUE, detail: format!("{name}: {e}") }); }
            None if name.starts_with("--") => unread.push((name, at, value)),
            None => problems.push(Problem { at, kind: PROPERTY, detail: format!("{name}: {}", short(&value)) }),
        }
    }
    for rule in parts {
        let (target, state) = match part(&rule.selector) {
            Ok(found) => found,
            Err(why) => {
                let names: Vec<_> = rule.declarations.iter().map(|d| d.property.as_str()).collect();
                let detail = format!("{why}: `{}` ({})", short(&rule.selector), short(&names.join(", ")));
                problems.push(Problem { at: rule.at, kind: PART, detail });
                continue;
            }
        };
        let mut left = Vec::new();
        for d in rule.declarations {
            let names: &[&str] = match d.property.as_str() {
                "background" | "background-color" => target.1,
                "color" => target.2,
                "border-color" | "border" => target.3,
                _ => &[],
            };
            let names: Vec<String> = names.iter().filter_map(|n| in_state(n, state)).collect();
            if names.is_empty() {
                left.push(if state.is_empty() { d.property } else { format!("{} ({state})", d.property) });
                continue;
            }
            let mut used_here = BTreeSet::new();
            let found = resolve(&d.value, &variables, &mut used_here, 0).ok().and_then(|v| colour_in(&v));
            let Some((colour, gradient)) = found else {
                problems.push(Problem { at: d.at, kind: VALUE, detail: format!("{} on {}: {}", d.property, target.0, why_unreadable(&d.value)) });
                continue;
            };
            used.extend(used_here);
            for name in names {
                let note = gradient.then_some("a gradient, shown as its first colour");
                theme.understood.push(Understood { at: d.at.clone(), name, meaning: Meaning::Colour(colour), note });
            }
        }
        if !left.is_empty() {
            let detail = format!("{} on {}: not translated yet (`{}`)", left.join(", "), target.0, short(&rule.selector));
            problems.push(Problem { at: rule.at, kind: PART_STYLE, detail });
        }
    }
    for (name, at, value) in unread {
        if !used.contains(&name) { problems.push(Problem { at, kind: OWN, detail: format!("{name}: {}", short(&value)) }); }
    }
    problems.sort_by(|a, b| (&a.at.file, a.at.line).cmp(&(&b.at.file, b.at.line)));
    theme.understood.sort_by(|a, b| (&a.at.file, a.at.line).cmp(&(&b.at.file, b.at.line)));
    theme.problems = problems;
    theme
}

impl Theme {
    /// The counts, with the commonest kind of error first.
    pub fn summary(&self) -> String {
        let title = [self.name.as_str(), self.version.as_str()].join(" ");
        let by = if self.author.is_empty() { String::new() } else { format!(" by {}", self.author) };
        let mut out = format!("{}{by}\n", if title.trim().is_empty() { "A theme with no name" } else { title.trim() });
        out += &format!("understood: {}\nerrors: {}\n", self.understood.len(), self.problems.len());
        let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
        for p in &self.problems { *kinds.entry(p.kind).or_default() += 1; }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        for (kind, n) in kinds { out += &format!("  {n:5}  {kind}\n"); }
        out
    }

    /// The theme's colours under Discord's current names. A current name the
    /// theme sets itself wins over one translated from an old name.
    pub fn colours(&self) -> BTreeMap<&str, Colour> {
        let set: BTreeMap<&str, Colour> = self.understood.iter().filter(|u| u.name.starts_with("--"))
            .filter_map(|u| match u.meaning { Meaning::Colour(c) => Some((u.name.trim_start_matches('-'), c)), _ => None })
            .collect();
        let mut out = BTreeMap::new();
        for &(old, new) in OLD {
            if let Some(&colour) = set.get(old) {
                for &name in new { out.insert(name, colour); }
            }
        }
        for (&name, &colour) in &set {
            if DISCORD.lines().any(|line| line == name) && !OLD.iter().any(|o| o.0 == name) { out.insert(name, colour); }
        }
        // Parts come after: they are more specific than whole-app settings.
        for u in self.understood.iter().filter(|u| !u.name.starts_with("--")) {
            if let Meaning::Colour(c) = u.meaning { out.insert(u.name.as_str(), c); }
        }
        out
    }

    /// The summary, then every error, then everything understood.
    pub fn log(&self) -> String {
        let mut out = self.summary();
        out += "\nERRORS\n";
        for p in &self.problems { out += &format!("{}:{}  [{}] {}\n", p.at.file, p.at.line, p.kind, p.detail); }
        out += "\nUNDERSTOOD\n";
        for u in &self.understood {
            let meaning = match &u.meaning {
                Meaning::Colour(Colour(r, g, b, a)) => format!("colour #{r:02x}{g:02x}{b:02x}, {:.0}% solid", a * 100.0),
                Meaning::Picture(a) => format!("background picture {a}"),
                Meaning::PictureBlur(px) => format!("picture blurred by {px}px"),
                Meaning::PictureSize(s) => format!("picture size: {s}"),
                Meaning::PicturePosition(s) => format!("picture position: {s}"),
            };
            let note = u.note.map(|n| format!(" ({n})")).unwrap_or_default();
            out += &format!("{}:{}  {}: {meaning}{note}\n", u.at.file, u.at.line, u.name);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_with(css: &str, files: &[(&str, &str)]) -> Theme {
        read("test.theme.css", css, &mut |address| {
            files.iter().find(|f| f.0 == address).map(|f| f.1.to_string()).ok_or_else(|| "not found".into())
        })
    }

    fn colour_of(theme: &Theme, name: &str) -> Option<Colour> {
        theme.understood.iter().find(|u| u.name == name).and_then(|u| match u.meaning { Meaning::Colour(c) => Some(c), _ => None })
    }

    fn kinds(theme: &Theme) -> Vec<&'static str> {
        theme.problems.iter().map(|p| p.kind).collect()
    }

    #[test]
    fn a_theme_as_they_are_written() {
        let theme = read_with(
            "/**\n * @name Glass\n * @author Someone\n * @version 1.2\n */\n\
             @import url('https://x.test/main.css');\n\
             :root {\n  --tint: 0, 0, 0; /* a comment with } and { */\n  --background-image: url(\"https://x.test/a.jpg\");\n  --background-image-blur: 5px;\n}\n",
            &[("https://x.test/main.css",
               ".visual-refresh .theme-dark, .theme-dark {\n  --background-primary: transparent;\n  --background-secondary: rgb(var(--tint), 0.3) !important;\n}\n\
                .sidebar_abc { background: red; border-radius: 8px; }\n@keyframes spin { from { opacity: 0 } }\n")],
        );
        assert_eq!((theme.name.as_str(), theme.author.as_str(), theme.version.as_str()), ("Glass", "Someone", "1.2"));
        assert_eq!(colour_of(&theme, "--background-primary"), Some(Colour(0, 0, 0, 0.0)));
        assert_eq!(colour_of(&theme, "--background-secondary"), Some(Colour(0, 0, 0, 0.3)));
        assert!(theme.understood.iter().any(|u| u.meaning == Meaning::Picture("https://x.test/a.jpg".into())));
        assert!(theme.understood.iter().any(|u| u.meaning == Meaning::PictureBlur(5.0)));
        assert_eq!(kinds(&theme), [PART_STYLE, ANIMATION], "{}", theme.log());
        assert_eq!((theme.problems[0].at.file.as_str(), theme.problems[0].at.line), ("main.css", 5));
        assert!(theme.problems[0].detail.contains("sidebar") && theme.problems[0].detail.contains("border-radius"));
        assert_eq!(theme.colours().get("channel-background-default"), Some(&Colour(255, 0, 0, 1.0)), "red() isn't a colour; `red` is");
    }

    #[test]
    fn the_last_setting_wins() {
        let theme = read_with("@import 'https://x.test/a.css';\n:root { --text-normal: #fff; }",
            &[("https://x.test/a.css", ":root { --text-normal: #000; }")]);
        assert_eq!(colour_of(&theme, "--text-normal"), Some(Colour(255, 255, 255, 1.0)));
        assert_eq!(theme.understood.len(), 1);
    }

    #[test]
    fn colours_in_every_spelling() {
        for (written, meant) in [
            ("#f00", Colour(255, 0, 0, 1.0)), ("#2780E6", Colour(39, 128, 230, 1.0)), ("#ff000080", Colour(255, 0, 0, 128.0 / 255.0)),
            ("rgb(220, 221, 222)", Colour(220, 221, 222, 1.0)), ("rgba(0 0 0 / 50%)", Colour(0, 0, 0, 0.5)),
            ("hsl(0, 100%, 50%)", Colour(255, 0, 0, 1.0)), ("hsl(120deg 100% 25%)", Colour(0, 128, 0, 1.0)),
        ] {
            assert_eq!(colour(written), Some(meant), "{written}");
        }
        for nonsense in ["#12", "#ggg", "rgb(1,2)", "blurple", "rgb(a, b, c)"] {
            assert_eq!(colour(nonsense), None, "{nonsense}");
        }
    }

    #[test]
    fn what_it_cannot_do_is_an_error() {
        let theme = read_with(
            "@import url(http://x.test/plain.css);\n@import url(https://x.test/gone.css);\n\
             :root { --my-width: 4px; --background-primary: linear-gradient(red, blue); --text-muted: var(--nothing); font-family: serif }\n\
             .theme-light { --text-normal: #000 }\n@media (max-width: 5px) { a { color: red } }\n.never { color: red",
            &[],
        );
        let mut found = kinds(&theme);
        found.sort_unstable();
        let mut expected = vec![IMPORT, IMPORT, OWN, VALUE, VALUE, PROPERTY, LIGHT, CONDITION, BAD_SYNTAX, PART];
        expected.sort_unstable();
        assert_eq!(found, expected, "{}", theme.log());
        assert!(theme.understood.is_empty());
    }

    #[test]
    fn old_names_colour_what_replaced_them() {
        let theme = read_with(":root { --background-secondary: #111111; --background-tertiary: #222222; --text-normal: #fff; --text-default: #ddd; --background-mobile-primary: #000 }", &[]);
        let colours = theme.colours();
        assert_eq!(colours.get("background-base-lowest"), Some(&Colour(0x11, 0x11, 0x11, 1.0)), "secondary beats tertiary");
        assert_eq!(colours.get("text-default"), Some(&Colour(0xdd, 0xdd, 0xdd, 1.0)), "the current name wins");
        assert!(colours.keys().all(|k| DISCORD.lines().any(|line| line == *k)), "{colours:?}");
        for (old, new) in OLD {
            assert!(new.iter().all(|n| DISCORD.lines().any(|line| line == *n)), "{old} -> {new:?}");
        }
    }

    #[test]
    fn parts_are_translated() {
        let theme = read_with(":root { --g: linear-gradient(90deg, rgb(10, 20, 30), #fff) }\n\
            #app-mount .guilds_a1 { background: var(--g); padding: 4px }\n\
            .container_x .userPopoutOuter_y { border: 1px solid rgba(0, 0, 0, 0.5) }\n\
            .lookFilled_k:hover { background: blue }\n.item_z:hover { background: red }\n.chatContent_q::before { background: red }\n.wrapper_w { color: red }", &[]);
        let c = theme.colours();
        assert_eq!(c.get("background-base-lowest"), Some(&Colour(10, 20, 30, 1.0)));
        assert_eq!(c.get("user-profile-border"), Some(&Colour(0, 0, 0, 0.5)));
        assert!(theme.understood.iter().any(|u| u.note.is_some()), "the gradient is noted");
        assert_eq!(c.get("control-primary-background-hover"), Some(&Colour(0, 0, 255, 1.0)));
        assert_eq!(in_state("message-background-hover", "selected"), None);
        let mut found = kinds(&theme); found.sort_unstable();
        let mut expected = vec![PART_STYLE, PART, PART, PART]; expected.sort_unstable();
        assert_eq!(found, expected, "{}", theme.log());
        for (_, a, b, d) in PARTS { for n in a.iter().chain(*b).chain(*d) { assert!(DISCORD.lines().any(|l| l == *n), "{n}"); } }
    }

    #[test]
    fn hostile_files_end() {
        let loops = read_with(":root { --a: var(--b); --b: var(--a); --text-normal: var(--a) }", &[]);
        assert_eq!(kinds(&loops).iter().filter(|&&k| k == VALUE).count(), 1);
        let deep = "a{".repeat(100_000);
        assert!(!read_with(&deep, &[]).problems.is_empty());
        let doubling = format!("a{{{}", "&&{".repeat(60));
        assert!(read_with(&format!("{doubling}color:red{}", "}".repeat(61)), &[]).problems.iter().any(|p| p.detail.contains("grows without end")));
        // A picture inside the theme: looked through once, not once per letter.
        let start = std::time::Instant::now();
        assert_eq!(colour_in(&format!("url(data:image/png;base64,{}) rgb(255, 0, 0)", "A".repeat(300_000))), Some((Colour(255, 0, 0, 1.0), false)));
        assert!(start.elapsed().as_secs() < 2);
        let own = "@import 'https://x.test/me.css';";
        assert!(read_with(own, &[("https://x.test/me.css", own)]).problems.is_empty(), "read once");
    }
}
