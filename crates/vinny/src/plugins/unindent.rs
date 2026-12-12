//! Unindent (port of Vencord's): trims common leading indentation from code blocks you send.

use crate::core::{Category, Config, Ctx, Plugin, Verdict};

/// Tabs become 4 spaces, then the smallest indent of non-blank lines is removed.
pub fn unindent(code: &str) -> String {
    let code = code.replace('\t', "    ");
    let min = code
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    if min == 0 { return code; }
    // Strip up to `min` leading spaces per line, char by char (never slice inside a character).
    code.lines()
        .map(|l| {
            let spaces = l.bytes().take(min).take_while(|b| *b == b' ').count();
            &l[spaces..]
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Unindents every multi-line ``` block, like Vencord's `unindentMsg`.
pub fn unindent_message(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("```") {
        let after = &rest[open + 3..];
        let Some(close) = after.find("```") else { break };
        out.push_str(&rest[..open]);
        let block = &after[..close];
        match block.split_once('\n') {
            Some((lang, body)) => {
                let body = body.strip_suffix('\n').unwrap_or(body);
                out.push_str(&format!("```{lang}\n{}\n```", unindent(body)));
            }
            None => out.push_str(&format!("```{block}```")), // inline: leave alone
        }
        rest = &after[close + 3..];
    }
    out.push_str(rest);
    out
}

pub struct Unindent;

impl Plugin for Unindent {
    fn name(&self) -> &'static str { "Unindent" }
    fn description(&self) -> &'static str { "Trims leading indentation from codeblocks" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("unindent") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hook_send(0) }
    fn on_send(&self, _: u16, text: &str, _: &Config) -> Verdict {
        if !text.contains("```") { return Verdict::Keep; }
        let out = unindent_message(text);
        if out == text { Verdict::Keep } else { Verdict::Replace(out) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unindents_blocks() {
        let msg = "see:\n```rs\n    fn a() {\n        b();\n    }\n```\ndone";
        assert_eq!(unindent_message(msg), "see:\n```rs\nfn a() {\n    b();\n}\n```\ndone");
    }

    #[test]
    fn tabs_and_blank_lines() {
        assert_eq!(unindent("\tx\n\n\t\ty"), "x\n\n    y");
    }

    #[test]
    fn unicode_whitespace_lines_dont_panic() {
        // A blank line of U+3000 (3 bytes each) used to be sliced mid-character.
        assert_eq!(unindent("    a\n\u{3000}\u{3000}\n    b"), "a\n\u{3000}\u{3000}\nb");
        assert_eq!(unindent("  é\n    x"), "é\n  x");
    }

    #[test]
    fn leaves_inline_and_unclosed_blocks() {
        assert_eq!(unindent_message("```  x```"), "```  x```");
        assert_eq!(unindent_message("```\n  open"), "```\n  open");
    }
}
