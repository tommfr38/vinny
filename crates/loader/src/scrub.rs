//! Keeps personal data out of Vinny's log. Every line goes through `scrub`
//! before it is written anywhere, so no caller can leak by mistake.
//!
//! Removed: email addresses, phone numbers, long digit runs (Discord IDs,
//! card and phone numbers), token-like runs (long letters/digits, Discord
//! tokens, keys), URL queries and fragments, and your home folder's path
//! (which contains your macOS user name).

/// Characters that can be part of a token or an email's local part.
fn wordy(c: char) -> bool { c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '%' | '=') }

pub fn scrub(line: &str) -> String {
    let mut s = line.to_string();
    if let Some(home) = std::env::var_os("HOME").and_then(|h| h.into_string().ok()).filter(|h| h.len() > 1) {
        s = s.replace(&home, "~");
    }
    // /Users/<name> outside $HOME too.
    s = replace_after(&s, "/Users/", |c| c != '/' && !c.is_whitespace(), "<user>");
    s = strip_url_queries(&s);
    s = spaced_numbers(&s);
    let words: Vec<&str> = split_keep(&s);
    words.into_iter().map(|w| if w.chars().next().is_some_and(wordy) { clean_word(w) } else { w.to_string() }).collect()
}

/// Splits into runs of "wordy" chars and runs of everything else, keeping both.
fn split_keep(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut kind = None;
    for (i, c) in s.char_indices() {
        let k = wordy(c) || c == '@';
        if kind.is_some_and(|p| p != k) { out.push(&s[start..i]); start = i; }
        kind = Some(k);
    }
    if start < s.len() { out.push(&s[start..]); }
    out
}

fn clean_word(w: &str) -> String {
    // Code addresses (+0x79533dc) are Vinny's own, not personal.
    if w.trim_start_matches('+').starts_with("0x") { return w.to_string(); }
    let digits = w.chars().filter(|c| c.is_ascii_digit()).count();
    let letters = w.chars().filter(|c| c.is_ascii_alphabetic()).count();
    if w.contains('@') && w.find('@').is_some_and(|i| i > 0 && w[i + 1..].contains('.')) { return "<email>".into(); }
    // Phone numbers, Discord IDs, card numbers: many digits.
    if digits >= 7 && digits * 2 >= w.len() { return "<number>".into(); }
    // Tokens and keys: long, mixing letters and digits.
    if w.len() >= 20 && digits >= 3 && letters >= 3 { return "<token>".into(); }
    w.to_string()
}

/// Phone numbers written with spaces, brackets or dashes: "+1 (555) 123-4567".
fn spaced_numbers(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let part = |c: char| c.is_ascii_digit() || matches!(c, ' ' | '(' | ')' | '-' | '+' | '.');
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let starts = (chars[i].is_ascii_digit() || matches!(chars[i], '+' | '('))
            && (i == 0 || !(chars[i - 1].is_ascii_alphanumeric()));
        if starts {
            let mut j = i;
            while j < chars.len() && part(chars[j]) { j += 1; }
            // Don't swallow a word glued to the end ("123abc").
            let mut end = j;
            while end > i && !chars[end - 1].is_ascii_digit() { end -= 1; }
            let glued = j < chars.len() && chars[j].is_ascii_alphanumeric() && end == j;
            let digits = chars[i..end].iter().filter(|c| c.is_ascii_digit()).count();
            if digits >= 7 && !glued {
                out.push_str("<number>");
                out.extend(&chars[end..j]);
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn strip_url_queries(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_url = false;
    let mut skipping = false;
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with("http://") || rest.starts_with("https://") { in_url = true; skipping = false; }
        let c = rest.chars().next().unwrap();
        if c.is_whitespace() || c == '"' || c == '\'' { in_url = false; skipping = false; }
        if in_url && !skipping && (c == '?' || c == '#') { skipping = true; out.push_str("?<hidden>"); }
        if !skipping { out.push(c); }
        i += c.len_utf8();
    }
    out
}

fn replace_after(s: &str, prefix: &str, keep: impl Fn(char) -> bool, with: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find(prefix) {
        out.push_str(&rest[..i + prefix.len()]);
        let after = &rest[i + prefix.len()..];
        let n = after.char_indices().find(|&(_, c)| !keep(c)).map_or(after.len(), |(j, _)| j);
        if n > 0 { out.push_str(with); }
        rest = &after[n..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::scrub;

    #[test]
    fn personal_data_never_survives() {
        let line = "mail someone.name+tag@example.co.uk phone +1 (555) 123-4567 call +15551234567 id 123456789012345678 token MTIzNDU2Nzg5MDEyMzQ1Njc4.GaBcDe.abcdefghijklmnopqrstuvwxyz012345 path /Users/alice/Library/x url https://cdn.example.com/a.png?ex=1&hm=abc#frag done";
        let out = scrub(line);
        for bad in ["someone", "example.co.uk", "555", "4567", "15551234567", "123456789012345678", "MTIz", "alice", "ex=1", "hm=abc", "frag"] {
            assert!(!out.contains(bad), "{bad} leaked: {out}");
        }
        assert!(out.contains("https://cdn.example.com/a.png?<hidden>"), "{out}");
        assert!(out.contains("<email>") && out.contains("<token>") && out.contains("/Users/<user>/Library/x"), "{out}");
    }

    #[test]
    fn ordinary_lines_are_untouched() {
        for line in ["hooked gateway.apply at +0x79533dc", "hooked settings.heading at +0x412829c", "gateway: 33 events seen, 3 delivered to plugins (last 30 s)", "[Info] [Vinny:core] started BetterSessions", "Vinny 0.2.0 running natively on its own hooks: 2 of 57 plugins started"] {
            assert_eq!(scrub(line), line);
        }
    }
}
