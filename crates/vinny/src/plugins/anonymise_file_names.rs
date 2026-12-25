//! AnonymiseFileNames (port of Vencord's): renames your uploads when they're sent. The loader's
//! `file_names` does the renaming and draws the button on a waiting file; what the names become
//! is decided here.

use std::hash::{BuildHasher, Hasher};
use std::sync::Mutex;

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

const CHARS: &[u8] = b"0123456789bdfhjkmnpqrstvwxz";

/// The button's tooltips, as in Vencord.
pub const ANONYMOUS: &str = "Using anonymous file name";
pub const NORMAL: &str = "Using normal file name";

#[derive(Clone, Debug, PartialEq)]
pub enum Method { Random(usize), Consistent(String), Timestamp }

/// What the plugin was started with (a changed setting starts it again).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings { pub by_default: bool, pub method: Method }

static SETTINGS: Mutex<Option<Settings>> = Mutex::new(None);

pub fn apply(settings: Settings) { *SETTINGS.lock().unwrap_or_else(|e| e.into_inner()) = Some(settings); }

/// The settings in use; nothing before the plugin's first start.
pub fn settings() -> Option<Settings> { SETTINGS.lock().unwrap_or_else(|e| e.into_inner()).clone() }

/// The ending Vencord keeps: `/\.tar\.\w+$/`, else everything from the last dot.
pub fn extension(name: &str) -> &str {
    if let Some(i) = name.rfind(".tar.") {
        let last = &name[i + 5..];
        if !last.is_empty() && last.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { return &name[i..]; }
    }
    name.rfind('.').map_or("", |i| &name[i..])
}

fn random_chars(len: usize) -> String {
    // The standard library's hasher keys come from the system's random numbers.
    (0..len).map(|_| CHARS[(std::hash::RandomState::new().build_hasher().finish() % CHARS.len() as u64) as usize] as char).collect()
}

impl Settings {
    fn read(cfg: &Config) -> Self {
        let method = match cfg.str("method") {
            "consistent" => Method::Consistent(cfg.str("consistent").into()),
            "timestamp" => Method::Timestamp,
            // Vencord has no upper end; a file name longer than this is refused by most systems.
            // Saved as text: the settings page has no box for numbers. Anything else counts as the default.
            _ => {
                let length = cfg.get("randomisedLength").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).filter(|n: &f64| n.is_finite());
                Method::Random(length.unwrap_or(7.0).clamp(1.0, 200.0) as usize)
            }
        };
        Self { by_default: cfg.bool("anonymiseByDefault"), method }
    }

    pub fn anonymise(&self, name: &str, now_ms: u64) -> String {
        let ext = extension(name);
        match &self.method {
            Method::Random(len) => random_chars(*len) + ext,
            Method::Consistent(name) => format!("{name}{ext}"),
            Method::Timestamp => format!("{now_ms}{ext}"),
        }
    }
}

pub struct AnonymiseFileNames;

impl Plugin for AnonymiseFileNames {
    fn name(&self) -> &'static str { "AnonymiseFileNames" }
    fn description(&self) -> &'static str { "Anonymise uploaded file names" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("anonymiseFileNames") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "anonymiseByDefault", title: "Whether to anonymise file names by default", description: "", kind: OptKind::Bool(true) },
            Opt {
                key: "method",
                title: "Anonymising method",
                description: "",
                kind: OptKind::Select { options: &[("random", "Random Characters"), ("consistent", "Consistent"), ("timestamp", "Timestamp")], default: "random" },
            },
            Opt { key: "randomisedLength", title: "Random characters length", description: "", kind: OptKind::Text("7") },
            Opt { key: "consistent", title: "Consistent filename", description: "", kind: OptKind::Text("image") },
        ]
    }
    fn option_shown_when(&self, key: &str) -> Option<(&'static str, &'static [&'static str])> {
        match key {
            "randomisedLength" => Some(("method", &["random"])),
            "consistent" => Some(("method", &["consistent"])),
            _ => None,
        }
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        apply(Settings::read(ctx.config));
        ctx.tweak("anonymous-file-names")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_endings_vencord_keeps() {
        for (name, ext) in [("a.png", ".png"), ("backup.tar.gz", ".tar.gz"), ("a.tar.tar.gz", ".tar.gz"), ("a.TAR.gz", ".gz"), ("a.tar.g-z", ".g-z"), ("a.tar.", "."), ("noext", ""), (".bashrc", ".bashrc"), ("é.ü", ".ü")] {
            assert_eq!(extension(name), ext, "{name}");
        }
    }

    #[test]
    fn the_settings_and_their_names() {
        let mut cfg = Config::new(&AnonymiseFileNames.options(), None);
        let s = Settings::read(&cfg);
        assert_eq!(s, Settings { by_default: true, method: Method::Random(7) });
        let r = s.anonymise("me.jpg", 5);
        assert!(r.len() == 11 && r.ends_with(".jpg") && r[..7].bytes().all(|b| CHARS.contains(&b)));
        assert_ne!(r, s.anonymise("me.jpg", 5));
        cfg.set("randomisedLength", (-3).into());
        assert_eq!(Settings::read(&cfg).method, Method::Random(1));
        for (typed, len) in [(" 12 ", 12), ("999", 200), ("", 7), ("x", 7), ("nan", 7)] {
            cfg.set("randomisedLength", typed.into());
            assert_eq!(Settings::read(&cfg).method, Method::Random(len), "{typed:?}");
        }
        cfg.set("method", "consistent".into());
        assert_eq!(Settings::read(&cfg).anonymise("me.jpg", 5), "image.jpg");
        cfg.set("method", "timestamp".into());
        assert_eq!(Settings::read(&cfg).anonymise("me.jpg", 5), "5.jpg");
    }
}
