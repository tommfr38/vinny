//! Unindent (port of Vencord's `unindent` plugin, message part): trims the common
//! leading indentation from code blocks you send, and from the text of an edit.
//!
//! Vencord also unindents code blocks as they are drawn (two patches on Discord's
//! markdown renderer); Vinny has no such hook, so that half isn't ported.
//!
//! Every function below follows Vencord's JavaScript one for one, including its
//! quirks (they are listed on the tests), so that the same text gives the same result.

use crate::core::{Category, Clock, Config, Ctx, Level, Plugin, Verdict};

/// JavaScript's `\s`: what `RegExp` and `String.prototype.trim` call white space.
/// (Not Rust's: U+0085 is not white space in JavaScript, U+FEFF is.)
pub fn is_js_space(c: char) -> bool {
    matches!(c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}'
        | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// The four characters that end a line for a JavaScript `^`/`$` in `m` mode.
fn is_js_line_end(c: char) -> bool { matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') }

/// The text split after each line end, like the line starts of `/^…/gm`.
fn js_lines(s: &str) -> impl Iterator<Item = &str> {
    let mut rest = s;
    std::iter::from_fn(move || {
        if rest.is_empty() { return None; }
        let end = rest.find(is_js_line_end).map_or(rest.len(), |i| i + rest[i..].chars().next().map_or(1, char::len_utf8));
        let (line, tail) = rest.split_at(end);
        rest = tail;
        Some(line)
    })
}

/// Vencord's `unindent(str)`: tabs become 4 spaces, then the smallest indent of the lines
/// with something on them goes from every line that has at least that many spaces.
pub fn unindent(code: &str) -> String {
    let code = code.replace('\t', "    ");
    // `str.match(/^ *(?=\S)/gm)`: a line counts when its spaces are followed by a character
    // that isn't JS white space. A line of only white space, or of spaces and then (say)
    // a no-break space, doesn't count.
    let min = js_lines(&code)
        .filter_map(|line| {
            let spaces = line.len() - line.trim_start_matches(' ').len();
            line[spaces..].chars().next().filter(|c| !is_js_space(*c)).map(|_| spaces)
        })
        .min()
        .unwrap_or(0);
    if min == 0 { return code; }
    // `str.replace(/^ {min}/gm, "")`: exactly `min` spaces or nothing (a line of 2 spaces stays).
    let mut out = String::with_capacity(code.len());
    for line in js_lines(&code) {
        let strip = line.len() >= min && line.as_bytes()[..min].iter().all(|b| *b == b' ');
        out.push_str(if strip { &line[min..] } else { line });
    }
    out
}

/// What `/```(.|\n)*?```/g` makes of a match: the first line, the unindented rest, a newline
/// and the closing fence if it stands alone on its line. Vencord's `unindentMsg` callback.
fn block(m: &str) -> String {
    let mut lines: Vec<&str> = m.split('\n').collect();
    if lines.len() < 2 { return m.to_string(); } // inline code is left alone
    let suffix = if lines.last() == Some(&"```") { lines.pop().unwrap_or("") } else { "" };
    format!("{}\n{}\n{suffix}", lines[0], unindent(&lines[1..].join("\n")))
}

/// Where the first closing fence of a block opened by the fence before `from` starts, if any.
/// `.` doesn't match CR, LS and PS, so a block can't reach across one.
fn closing_fence(text: &str, from: usize) -> Option<usize> {
    let reach = text[from..].find(|c| matches!(c, '\r' | '\u{2028}' | '\u{2029}')).map_or(text.len(), |i| from + i);
    text[from..reach].find("```").map(|i| from + i)
}

/// Vencord's `unindentMsg`: every ```…``` span with a line break in it, lazily and left to right.
pub fn unindent_message(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0; // text[..done] is in `out`
    let mut from = 0; // where to look for the next opening fence
    while let Some(rel) = text[from..].find("```") {
        let open = from + rel;
        match closing_fence(text, open + 3) {
            Some(close) => {
                out.push_str(&text[done..open]);
                out.push_str(&block(&text[open..close + 3]));
                done = close + 3;
                from = done;
            }
            // No block from here: the regex tries again one character on.
            None => from = open + 1,
        }
    }
    out.push_str(&text[done..]);
    out
}

pub struct Unindent;

impl Unindent {
    fn run(text: &str) -> Verdict {
        if !text.contains("```") { return Verdict::Keep; }
        let out = unindent_message(text);
        if out == text { Verdict::Keep } else { Verdict::Replace(out) }
    }
}

impl Plugin for Unindent {
    fn name(&self) -> &'static str { "Unindent" }
    fn description(&self) -> &'static str { "Trims leading indentation from codeblocks" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("unindent") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.hook_send(0)?;
        // Vencord also unindents the text of an edit. A host that can't see edits still gets sends.
        if let Err(e) = ctx.hook_edit(1) { ctx.log(Level::Warn, &format!("edits are not unindented: {e}")); }
        Ok(())
    }
    fn on_send(&self, _: u16, text: &str, _: &Config) -> Verdict { Self::run(text) }
    fn on_edit_at(&self, _: u16, text: &str, _: &Clock, _: &Config) -> Verdict { Self::run(text) }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The expectations below were produced by running Vencord's `unindent`/`unindentMsg`
    // (src/plugins/unindent/index.ts) in node.

    #[test]
    fn unindents_blocks() {
        let msg = "see:\n```rs\n    fn a() {\n        b();\n    }\n```\ndone";
        assert_eq!(unindent_message(msg), "see:\n```rs\nfn a() {\n    b();\n}\n```\ndone");
        assert_eq!(unindent_message("```js\n  a\n  b\n```"), "```js\na\nb\n```");
    }

    #[test]
    fn tabs_and_blank_lines() {
        assert_eq!(unindent("\tx\n\n\t\ty"), "x\n\n    y");
        assert_eq!(unindent("\ta"), "a");
        // Tabs become spaces even when nothing is trimmed.
        assert_eq!(unindent("a\n\tb"), "a\n    b");
    }

    #[test]
    fn only_whole_indents_are_removed() {
        // A line with fewer spaces than the minimum stays as it is (Vinny used to cut it).
        assert_eq!(unindent("    a\n  \n    b"), "a\n  \nb");
        assert_eq!(unindent("    a\n      \n    b"), "a\n  \nb");
    }

    #[test]
    fn the_minimum_counts_only_lines_with_something_on_them() {
        // Spaces then a no-break space is not "something": the line doesn't count (but is cut).
        assert_eq!(unindent("  \u{a0}x\n    y"), "  \u{a0}x\ny");
        // U+FEFF is white space for JavaScript, U+0085 is not.
        assert_eq!(unindent("    \u{feff}\n  x"), "  \u{feff}\nx");
        assert_eq!(unindent("    \u{85}\n  x"), "  \u{85}\nx");
        // Lone CR, LS and PS start lines too.
        assert_eq!(unindent("  a\r  b"), "a\rb");
        assert_eq!(unindent("  a\u{2028}    b"), "a\u{2028}  b");
    }

    #[test]
    fn unicode_whitespace_lines_dont_panic() {
        assert_eq!(unindent("    a\n\u{3000}\u{3000}\n    b"), "a\n\u{3000}\u{3000}\nb");
        assert_eq!(unindent("  é\n    x"), "é\n  x");
        assert_eq!(unindent_message("```\n  😀\n    é\n```"), "```\n😀\n  é\n```");
    }

    #[test]
    fn trailing_newlines_and_the_closing_fence() {
        // A blank line before the closing fence is kept.
        assert_eq!(unindent_message("```\n  a\n\n```"), "```\na\n\n```");
        // An empty block gets an empty line.
        assert_eq!(unindent_message("```js\n```"), "```js\n\n```");
        // The closing fence at the end of a line of code isn't a suffix: Vencord adds a newline after it.
        assert_eq!(unindent_message("```js\n  a\n  b```"), "```js\na\nb```\n");
        assert_eq!(unindent_message("x ```a\nb``` y"), "x ```a\nb```\n y");
        // An indented closing fence isn't alone on its line either.
        assert_eq!(unindent_message("```\n  a\n  ```"), "```\na\n```\n");
    }

    #[test]
    fn text_after_the_opening_fence_stays_on_its_line() {
        assert_eq!(unindent_message("```rs  hello\n  a\n  b\n```"), "```rs  hello\na\nb\n```");
    }

    #[test]
    fn leaves_inline_and_unclosed_blocks() {
        assert_eq!(unindent_message("```  x```"), "```  x```");
        assert_eq!(unindent_message("``````"), "``````");
        assert_eq!(unindent_message("```\n  open"), "```\n  open");
        assert_eq!(unindent_message("no fences\n  here"), "no fences\n  here");
    }

    #[test]
    fn dot_does_not_cross_cr_ls_or_ps() {
        // `.` stops at \r, so the first fence has no partner and the regex starts again after it.
        assert_eq!(unindent_message("```a\r\n  b\n```"), "```a\r\n  b\n```");
        assert_eq!(unindent_message("```a\u{2028}```\n  x\n  y\n```"), "```a\u{2028}```\nx\ny\n```");
        assert_eq!(unindent_message("```x\n  y\n```\r\n```p\n  q\n```"), "```x\ny\n```\r\n```p\nq\n```");
    }

    #[test]
    fn several_blocks_and_four_backticks() {
        assert_eq!(unindent_message("```\n  a\n```\nmid\n```\n    b\n```"), "```\na\n```\nmid\n```\nb\n```");
        // Four backticks: the block runs from the first three to the next three, the fourth is text.
        assert_eq!(unindent_message("````\n  a\n````"), "````\na\n````");
    }
}
