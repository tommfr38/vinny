//! Theme settings: local theme files, QuickCSS, and online themes (by URL).
//! Applying them is the host's job (Sunbird's `appearance` interface); this is just state.

use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Themes {
    /// Theme files (from the themes folder) that are on.
    pub enabled: BTreeSet<String>,
    pub quick_css: String,
    pub quick_css_on: bool,
    /// Online theme URLs, in the order they apply.
    pub online: Vec<String>,
}

/// A theme file Sunbird found in the themes folder.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeFile { pub file: String, pub name: String, pub description: Option<String>, pub author: Option<String> }

impl Themes {
    pub fn load(saved: &Value) -> Self {
        let strings = |v: Option<&Value>| -> Vec<String> {
            v.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
        };
        Self {
            enabled: strings(saved.get("enabled")).into_iter().collect(),
            quick_css: saved.get("quickCss").and_then(Value::as_str).unwrap_or_default().into(),
            quick_css_on: saved.get("quickCssOn").and_then(Value::as_bool).unwrap_or(true),
            online: strings(saved.get("online")),
        }
    }

    pub fn save(&self) -> Value {
        json!({ "enabled": self.enabled, "quickCss": self.quick_css, "quickCssOn": self.quick_css_on, "online": self.online })
    }

    /// Adds an online theme. Only https links are allowed, and no duplicates.
    pub fn add_online(&mut self, url: &str) -> Result<(), &'static str> {
        let url = url.trim();
        if !url.starts_with("https://") { return Err("Theme links must start with https://"); }
        if url.chars().any(char::is_whitespace) { return Err("That doesn't look like a link"); }
        if self.online.iter().any(|u| u == url) { return Err("That theme is already added"); }
        self.online.push(url.into());
        Ok(())
    }

    /// GitHub file pages serve HTML; fetch the raw file instead.
    pub fn raw_url(url: &str) -> String {
        if let Some(rest) = url.strip_prefix("https://github.com/") {
            if let Some((repo, path)) = rest.split_once("/blob/") {
                return format!("https://raw.githubusercontent.com/{repo}/{path}");
            }
        }
        url.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut t = Themes { quick_css_on: true, ..Default::default() };
        t.enabled.insert("midnight.theme.css".into());
        t.quick_css = ":root { --accent: red; }".into();
        t.add_online("https://example.com/a.css").unwrap();
        assert_eq!(Themes::load(&t.save()), t);
    }

    #[test]
    fn validates_online_links() {
        let mut t = Themes::default();
        assert!(t.add_online("http://insecure.css").is_err());
        assert!(t.add_online("https://a b").is_err());
        assert!(t.add_online(" https://ok.css ").is_ok());
        assert!(t.add_online("https://ok.css").is_err(), "duplicate");
    }

    #[test]
    fn github_blob_links_become_raw() {
        assert_eq!(Themes::raw_url("https://github.com/a/b/blob/main/x.css"), "https://raw.githubusercontent.com/a/b/main/x.css");
        assert_eq!(Themes::raw_url("https://e.com/x.css"), "https://e.com/x.css");
    }

    #[test]
    fn load_tolerates_garbage() {
        assert_eq!(Themes::load(&json!(null)), Themes { quick_css_on: true, ..Default::default() });
    }
}
