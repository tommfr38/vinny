//! How Vinny and a plugin talk: a list of names with values, as text. A name one
//! side doesn't know is passed over, so old plugins work in a new Vinny.

use crate::About;

/// The version of this. Only changes if old plugins can't work any more.
pub const API: u32 = 1;

pub type Pairs = Vec<(String, String)>;

pub fn get<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a str> { pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()) }

/// Each name and each value: its length (four bytes, the smallest first), then its text.
pub fn write(pairs: &Pairs) -> Vec<u8> {
    let mut out = Vec::new();
    for text in pairs.iter().flat_map(|(k, v)| [k, v]) {
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(text.as_bytes());
    }
    out
}

/// None: it isn't in this form.
pub fn read(mut bytes: &[u8]) -> Option<Pairs> {
    let mut next = || -> Option<String> {
        let (len, rest) = bytes.split_first_chunk::<4>()?;
        let (text, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        bytes = rest;
        String::from_utf8(text.into()).ok()
    };
    let mut pairs = Pairs::new();
    while let Some(key) = next() { pairs.push((key, next()?)); }
    bytes.is_empty().then_some(pairs)
}

pub fn about(a: &About) -> Pairs {
    let mut out: Pairs = [("name", &a.name), ("description", &a.description), ("by", &a.by), ("version", &a.version)].map(|(k, v)| (k.to_string(), v.clone())).into();
    if a.changes_sent_messages { out.push(("can".into(), "change-sent".into())); }
    if a.reads_new_messages { out.push(("can".into(), "read-new".into())); }
    out.extend(a.commands.iter().map(|(name, what)| ("command".into(), format!("{name}\n{what}"))));
    out.extend(a.message_buttons.iter().map(|label| ("button".into(), label.clone())));
    out
}

pub fn read_about(pairs: &Pairs) -> About {
    let text = |key| get(pairs, key).unwrap_or_default().to_string();
    let all = |key| pairs.iter().filter(move |(k, _)| k == key).map(|(_, v)| v);
    About {
        name: text("name"), description: text("description"), by: text("by"), version: text("version"),
        changes_sent_messages: all("can").any(|v| v == "change-sent"),
        reads_new_messages: all("can").any(|v| v == "read-new"),
        commands: all("command").map(|v| v.split_once('\n').unwrap_or((v, ""))).map(|(n, d)| (n.into(), d.into())).collect(),
        message_buttons: all("button").cloned().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_and_nonsense_is_not() {
        let p: Pairs = vec![("a".into(), "ü\n".into()), (String::new(), String::new())];
        let bytes = write(&p);
        assert_eq!(read(&bytes), Some(p));
        assert_eq!(read(&[]), Some(vec![]));
        for cut in 1..bytes.len() { assert!(read(&bytes[..cut]).is_none_or(|p| p.len() < 2), "{cut}"); }
        assert_eq!(read(&[255, 255, 255, 255, 1]), None);
        assert_eq!(read(&[1, 0, 0, 0, 0xff, 0, 0, 0, 0]), None, "not UTF-8");
    }
}
