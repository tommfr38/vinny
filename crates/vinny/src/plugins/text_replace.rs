//! TextReplace (port of Vencord's): rewrites text in messages you send.
//! Rules are one per line: `find => replace`, or `/regex/ => replace` (with $1 groups).
//! Lines starting with # are comments.

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, Verdict};
use regex_lite::Regex;

pub enum Rule { Plain(String, String), Regex(Regex, String) }

/// Parses the rules text. Bad regexes are reported, the rest still apply.
pub fn parse_rules(text: &str) -> (Vec<Rule>, Vec<String>) {
    let (mut rules, mut errors) = (Vec::new(), Vec::new());
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let Some((find, replace)) = line.split_once(" => ") else {
            errors.push(format!("line {}: expected `find => replace`", n + 1));
            continue;
        };
        let (find, replace) = (find.trim(), replace.trim().to_string());
        if find.len() > 2 && find.starts_with('/') && find.ends_with('/') {
            match Regex::new(&find[1..find.len() - 1]) {
                Ok(re) => rules.push(Rule::Regex(re, replace)),
                Err(e) => errors.push(format!("line {}: {e}", n + 1)),
            }
        } else if !find.is_empty() {
            rules.push(Rule::Plain(find.into(), replace));
        }
    }
    (rules, errors)
}

pub fn apply(rules: &[Rule], text: &str) -> String {
    rules.iter().fold(text.to_string(), |acc, rule| match rule {
        Rule::Plain(find, replace) => acc.replace(find.as_str(), replace),
        Rule::Regex(re, replace) => re.replace_all(&acc, replace.as_str()).into_owned(),
    })
}

#[derive(Default)]
pub struct TextReplace { rules: Vec<Rule> }

impl Plugin for TextReplace {
    fn name(&self) -> &'static str { "TextReplace" }
    fn description(&self) -> &'static str { "Replace text in your messages before they're sent, with plain or regex rules" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("textReplace") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt {
            key: "rules",
            title: "Rules",
            description: "One per line: `find => replace` or `/regex/ => replace`. # starts a comment.",
            kind: OptKind::Multiline("# :shrug: => ¯\\_(ツ)_/¯\n"),
        }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let (rules, errors) = parse_rules(ctx.config.str("rules"));
        for e in &errors { ctx.log(crate::core::Level::Warn, e); }
        self.rules = rules;
        ctx.hook_send(0)
    }
    fn stop(&mut self) { self.rules.clear(); }
    fn on_send(&self, _: u16, text: &str, _: &Config) -> Verdict {
        if self.rules.is_empty() { return Verdict::Keep; }
        let out = apply(&self.rules, text);
        if out == text { Verdict::Keep } else { Verdict::Replace(out) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_regex_rules() {
        let (rules, errors) = parse_rules("# comment\nteh => the\n/(\\d+)c/ => $1°C\n");
        assert!(errors.is_empty());
        assert_eq!(apply(&rules, "teh room is 20c"), "the room is 20°C");
    }

    #[test]
    fn bad_lines_are_reported_and_skipped() {
        let (rules, errors) = parse_rules("no arrow\n/(/ => x\nok => fine");
        assert_eq!(errors.len(), 2);
        assert_eq!(apply(&rules, "ok"), "fine");
    }

    #[test]
    fn default_rules_do_nothing() {
        let (rules, _) = parse_rules("# :shrug: => ¯\\_(ツ)_/¯\n");
        assert!(rules.is_empty());
    }
}
