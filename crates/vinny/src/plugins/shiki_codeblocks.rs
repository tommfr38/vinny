//! ShikiCodeblocks (port of Vencord's): code blocks in a VS Code theme's colours, with a
//! language title and line numbers.
//!
//! What a block looks like is decided here; fetching grammars and themes and handing the
//! result to Discord's own code block is the loader's (`code_blocks.rs`). Discord draws the
//! text and the colours it is given, so the title and the numbers are part of that text.
//! What isn't Vencord's is listed in `vault/Research/Code Plugins - Shiki.md`.

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};
use crate::textmate::{Rgb, Span, Style, Theme};

/// Vencord's themes: (name, label).
pub const THEMES: &[(&str, &str)] = &[
    ("dark-plus", "Dark Plus"),
    ("material-candy", "Material Candy"),
    ("andromeeda", "Andromeeda"),
    ("aurora-x", "Aurora X"),
    ("ayu-dark", "Ayu Dark"),
    ("catppuccin-latte", "Catppuccin Latte"),
    ("catppuccin-frappe", "Catppuccin Frappe"),
    ("catppuccin-macchiato", "Catppuccin Macchiato"),
    ("catppuccin-mocha", "Catppuccin Mocha"),
    ("dracula-soft", "Dracula Soft"),
    ("dracula", "Dracula"),
    ("everforest-dark", "Everforest Dark"),
    ("everforest-light", "Everforest Light"),
    ("github-dark-default", "Github Dark Default"),
    ("github-dark-dimmed", "Github Dark Dimmed"),
    ("github-dark-high-contrast", "Github Dark High Contrast"),
    ("github-dark", "Github Dark"),
    ("github-light-default", "Github Light Default"),
    ("github-light-high-contrast", "Github Light High Contrast"),
    ("github-light", "Github Light"),
    ("gruvbox-dark-hard", "Gruv Box Dark Hard"),
    ("gruvbox-dark-medium", "Gruv Box Dark Medium"),
    ("gruvbox-dark-soft", "Gruv Box Dark Soft"),
    ("gruvbox-light-hard", "Gruv Box Light Hard"),
    ("gruvbox-light-medium", "Gruv Box Light Medium"),
    ("gruvbox-light-soft", "Gruv Box Light Soft"),
    ("houston", "Houston"),
    ("kanagawa-dragon", "Kanagawa Dragon"),
    ("kanagawa-lotus", "Kanagawa Lotus"),
    ("kanagawa-wave", "Kanagawa Wave"),
    ("laserwave", "Laser Wave"),
    ("light-plus", "Light Plus"),
    ("material-theme-darker", "Material Darker"),
    ("material-theme", "Material Default"),
    ("material-theme-lighter", "Material Lighter"),
    ("material-theme-ocean", "Material Ocean"),
    ("material-theme-palenight", "Material Palenight"),
    ("min-dark", "Min Dark"),
    ("min-light", "Min Light"),
    ("monokai", "Monokai"),
    ("night-owl", "Night Owl"),
    ("nord", "Nord"),
    ("one-dark-pro", "One Dark Pro"),
    ("one-light", "One Light"),
    ("plastic", "Plastic"),
    ("poimandres", "Poimandres"),
    ("red", "Red"),
    ("rose-pine-dawn", "Rose Pine Dawn"),
    ("rose-pine-moon", "Rose Pine Moon"),
    ("rose-pine", "Rose Pine"),
    ("slack-dark", "Slack Dark"),
    ("slack-ochin", "Slack Ochin"),
    ("snazzy-light", "Snazzy Light"),
    ("solarized-dark", "Solarized Dark"),
    ("solarized-light", "Solarized Light"),
    ("synthwave-84", "Synthwave 84"),
    ("tokyo-night", "Tokyo Night"),
    ("vesper", "Vesper"),
    ("vitesse-black", "Vitesse Black"),
    ("vitesse-dark", "Vitesse Dark"),
    ("vitesse-light", "Vitesse Light"),
];

const REPO: &str = "https://cdn.jsdelivr.net/gh/shikijs/textmate-grammars-themes@bc5436518111d87ea58eb56d97b3f9bec30e6b83/packages";
/// The list of languages.
pub const LANGUAGES: &str = "https://cdn.jsdelivr.net/gh/Vencord/ShikiPluginAssets@75d69df9fdf596a31eef8b7f6f891231a6feab44/grammars.json";
const MATERIAL_CANDY: &str = "https://raw.githubusercontent.com/millsp/material-candy/master/material-candy.json";
const MAX_LANGUAGES: usize = 1_000;
/// Lines are filled with spaces to the longest one, at most this wide, so the theme's
/// background reads as one panel.
const WIDEST: usize = 80;

/// Vencord's `tryDiscordHighlighter`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Discords { Never, Secondary, Primary, Always }

#[derive(Clone, Debug, PartialEq)]
pub struct Settings { pub discords: Discords, pub opacity: u8, pub theme: String }

/// The options as one tweak: `shiki:<tryDiscordHighlighter>:<bgOpacity>:<theme's address>`.
fn tweak(cfg: &Config) -> String {
    let custom = cfg.str("customTheme").trim();
    let theme = if custom_is_usable(custom) { custom.to_string() } else { theme_url(cfg.str("theme")) };
    let opacity = cfg.get("bgOpacity").and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())).filter(|a| a.is_finite()).unwrap_or(100.0).clamp(0.0, 100.0).round() as u8;
    format!("shiki:{}:{opacity}:{theme}", cfg.str("tryDiscordHighlighter"))
}

pub fn settings(id: &str) -> Option<Settings> {
    let (mode, rest) = id.strip_prefix("shiki:")?.split_once(':')?;
    let (opacity, theme) = rest.split_once(':')?;
    let opacity = opacity.parse::<u8>().ok()?.min(100);
    let discords = match mode { "NEVER" => Discords::Never, "PRIMARY" => Discords::Primary, "ALWAYS" => Discords::Always, _ => Discords::Secondary };
    Some(Settings { discords, opacity, theme: theme.to_string() })
}

/// Vencord takes a link to a `.json` file; Vinny only over https.
fn custom_is_usable(url: &str) -> bool {
    url.len() <= 2_000 && url.starts_with("https://") && url.split(['?', '#']).next().is_some_and(|path| path.ends_with(".json"))
}

pub fn theme_url(name: &str) -> String {
    let name = THEMES.iter().find(|t| t.0 == name).map_or("dark-plus", |t| t.0);
    if name == "material-candy" { MATERIAL_CANDY.to_string() } else { format!("{REPO}/tm-themes/themes/{name}.json") }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Language { pub id: String, pub name: String, pub scope: String, pub aliases: Vec<String> }

impl Language {
    pub fn grammar_url(&self) -> String { format!("{REPO}/tm-grammars/grammars/{}.json", self.id) }
}

/// `grammars.json`. An entry whose name wouldn't be a file name is left out.
pub fn languages(json: &str) -> Option<Vec<Language>> {
    let list: Value = serde_json::from_str(json).ok()?;
    Some(list.as_array()?.iter().take(MAX_LANGUAGES).filter_map(|l| {
        let id = l["name"].as_str()?;
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_+#".contains(c);
        if id.is_empty() || id.len() > 64 || !id.chars().all(plain) { return None; }
        Some(Language {
            id: id.to_string(),
            name: l["displayName"].as_str().unwrap_or(id).chars().take(64).collect(),
            scope: l["scopeName"].as_str()?.to_string(),
            aliases: l["aliases"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default(),
        })
    }).collect())
}

/// What a block's language tag means, as Vencord resolves it (lowercased; name, then alias).
pub fn resolve<'a>(languages: &'a [Language], tag: &str) -> Option<&'a Language> {
    let tag = tag.to_lowercase();
    languages.iter().find(|l| l.id == tag).or_else(|| languages.iter().find(|l| l.aliases.contains(&tag)))
}

/// The text Discord is to show in a block, and the look of each part of it.
#[derive(Debug, PartialEq)]
pub struct Block { pub text: String, pub runs: Vec<(usize, usize, Style)>, pub background: Rgb, pub alpha: u8, pub foreground: Rgb }

/// The title (the language's name, if Shiki knows it), then each line behind its number.
/// `spans`: per line, `None` for a language there is no grammar for.
pub fn block(title: Option<&str>, code: &str, spans: Option<&[Vec<Span>]>, theme: &Theme, opacity: u8) -> Block {
    let lines: Vec<&str> = code.split('\n').collect();
    let digits = lines.len().to_string().len();
    let columns = |s: &str| s.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>();
    let prefix = digits + 3;
    let width = lines.iter().map(|l| prefix + columns(l)).chain(title.map(|t| 1 + columns(t))).max().unwrap_or(0).min(WIDEST) + 1;
    let plain = Style { color: theme.fg, ..Default::default() };
    let mut out = Block { text: String::new(), runs: Vec::new(), background: theme.bg, alpha: (u16::from(opacity.min(100)) * 255 / 100) as u8, foreground: theme.fg };
    let put = |out: &mut Block, text: &str, style: Style| {
        if text.is_empty() { return; }
        let start = out.text.len();
        out.text.push_str(text);
        match out.runs.last_mut() {
            Some(last) if last.1 == start && last.2 == style => last.1 = out.text.len(),
            _ => out.runs.push((start, out.text.len(), style)),
        }
    };
    let pad = |used: usize| " ".repeat(width.saturating_sub(used));
    if let Some(title) = title {
        put(&mut out, &format!(" {title}{}", pad(1 + columns(title))), Style { bold: true, ..plain });
        out.text.push('\n');
    }
    for (number, line) in lines.iter().enumerate() {
        if number > 0 { out.text.push('\n'); }
        put(&mut out, &format!(" {:>digits$}  ", number + 1), plain);
        match spans.and_then(|s| s.get(number)) {
            Some(spans) => for span in spans {
                if let Some(part) = line.get(span.start..span.end) { put(&mut out, part, span.style); }
            },
            None => put(&mut out, line, plain),
        }
        put(&mut out, &pad(prefix + columns(line)), plain);
    }
    out
}

pub struct ShikiCodeblocks;

impl Plugin for ShikiCodeblocks {
    fn name(&self) -> &'static str { "ShikiCodeblocks" }
    fn description(&self) -> &'static str { "Brings vscode-style codeblocks into Discord, powered by Shiki" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("shikiCodeblocks") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "theme", title: "Theme", description: "Default themes", kind: OptKind::Select { options: THEMES, default: "dark-plus" } },
            Opt { key: "customTheme", title: "Custom theme", description: "A link to a custom vscode theme", kind: OptKind::Text("") },
            Opt { key: "tryDiscordHighlighter", title: "Try Discord's highlighter", description: "Use the more lightweight default Discord highlighter and theme.", kind: OptKind::Select {
                options: &[("NEVER", "Never"), ("SECONDARY", "Prefer Shiki instead of Discord's highlighter"), ("PRIMARY", "Prefer Discord's highlighter instead of Shiki"), ("ALWAYS", "Always")],
                default: "SECONDARY",
            } },
            // Text: the settings page can't edit an `OptKind::Number`.
            Opt { key: "bgOpacity", title: "Background opacity", description: "Background opacity, 0 to 100", kind: OptKind::Text("100") },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = tweak(&ctx.config);
        ctx.tweak(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_become_the_tweak() {
        let saved = |v: Value| Config::new(&ShikiCodeblocks.options(), Some(&v));
        let got = settings(&tweak(&saved(serde_json::json!({})))).unwrap();
        assert_eq!((got.discords, got.opacity, got.theme), (Discords::Secondary, 100, theme_url("dark-plus")));
        let got = settings(&tweak(&saved(serde_json::json!({"theme": "nord", "customTheme": " https://a.b/t.json ", "tryDiscordHighlighter": "ALWAYS"})))).unwrap();
        assert_eq!((got.discords, got.theme.as_str()), (Discords::Always, "https://a.b/t.json"));
        for (saved_as, is) in [(serde_json::json!(" 50 "), 50), (serde_json::json!(30), 30), (serde_json::json!("much"), 100), (serde_json::json!("-4"), 0)] {
            assert_eq!(settings(&tweak(&saved(serde_json::json!({"bgOpacity": saved_as})))).unwrap().opacity, is);
        }
        for bad in ["http://a.b/t.json", "https://a.b/t.txt", "file:///etc/x.json"] {
            assert_eq!(settings(&tweak(&saved(serde_json::json!({"theme": "nord", "customTheme": bad})))).unwrap().theme, theme_url("nord"), "{bad}");
        }
        assert_eq!(settings("no-f1"), None);
        assert_eq!(THEMES.len(), 61);
    }

    #[test]
    fn languages_by_name_and_alias() {
        let list = languages(r#"[{"name":"rust","displayName":"Rust","scopeName":"source.rust","aliases":["rs"]},{"name":"../x","scopeName":"s"},{"name":"y"}]"#).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(resolve(&list, "RS").map(|l| l.name.as_str()), Some("Rust"));
        assert_eq!(resolve(&list, "zig"), None);
        assert!(languages("{}").is_none());
    }

    #[test]
    fn a_block_has_a_title_numbers_and_one_width() {
        let theme = Theme::parse(r##"{"tokenColors":[],"colors":{"editor.background":"#000000","editor.foreground":"#cccccc"}}"##).unwrap();
        let red = Style { color: [255, 0, 0], ..Default::default() };
        let spans = vec![vec![Span { start: 0, end: 2, style: red }], vec![]];
        let got = block(Some("Rust"), "fn\n", Some(&spans), &theme, 100);
        assert_eq!(got.text, " Rust  \n 1  fn \n 2     ");
        assert!(got.runs.iter().any(|r| r.2 == red && &got.text[r.0..r.1] == "fn"));
        assert!(got.runs.iter().all(|r| r.0 < r.1 && got.text.get(r.0..r.1).is_some_and(|t| !t.contains('\n'))));
        let plain = block(None, "é x", None, &theme, 100);
        assert_eq!(plain.text, " 1  é x ");
    }
}
