//! LoadingQuotes (port of Vencord's, by Ven, KraXen72 and UlyssesZhan): other quotes on
//! Discord's loading screen. The host picks one each time that screen opens.

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

const PRESETS: &str = include_str!("loading_quotes.txt");

const OWN_PRESETS: &str = "enablePluginPresetQuotes";
const DISCORDS: &str = "enableDiscordPresetQuotes";
const MORE: &str = "additionalQuotes";
const DELIMITER: &str = "additionalQuotesDelimiter";

/// What the host picks from ([`crate::core::Host::loading_quotes`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quotes {
    /// Discord's own quotes can be picked too.
    pub discord: bool,
    pub own: Vec<String>,
}

/// The preset quotes: every line but the empty ones and those that start with "#".
fn presets() -> impl Iterator<Item = &'static str> {
    PRESETS.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
}

fn quotes(config: &Config) -> Quotes {
    let mut own = Vec::new();
    if config.bool(OWN_PRESETS) { own.extend(presets().map(String::from)); }
    own.extend(config.str(MORE).split(config.str(DELIMITER)).filter(|q| !q.is_empty()).map(String::from));
    Quotes { discord: config.bool(DISCORDS), own }
}

pub struct LoadingQuotes;

impl Plugin for LoadingQuotes {
    fn name(&self) -> &'static str { "LoadingQuotes" }
    fn description(&self) -> &'static str { "Replace Discords loading quotes" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("loadingQuotes") }
    fn options(&self) -> Vec<Opt> {
        vec![
            // Vencord's "replaceEvents" is left out: this Discord has no quotes for events.
            Opt { key: OWN_PRESETS, title: "Enable Plugin Preset Quotes", description: "Enable the quotes preset by this plugin", kind: OptKind::Bool(true) },
            Opt { key: DISCORDS, title: "Enable Discord Preset Quotes", description: "Enable Discord's preset quotes (including event quotes, during events)", kind: OptKind::Bool(false) },
            Opt { key: MORE, title: "Additional Quotes", description: "Additional custom quotes to possibly appear, separated by the below delimiter", kind: OptKind::Multiline("") },
            Opt { key: DELIMITER, title: "Additional Quotes Delimiter", description: "Delimiter for additional quotes", kind: OptKind::Text("|") },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let quotes = quotes(ctx.config);
        ctx.loading_quotes(quotes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(set: &[(&str, serde_json::Value)]) -> Quotes {
        let mut c = Config::new(&LoadingQuotes.options(), None);
        for (key, value) in set { c.set(key, value.clone()); }
        quotes(&c)
    }

    #[test]
    fn the_presets_are_vencords_lines() {
        let all = with(&[]);
        assert!(!all.discord);
        assert_eq!(all.own.len(), PRESETS.lines().count() - 2, "all but the comment and the empty line");
        assert_eq!((all.own[0].as_str(), all.own.last().unwrap().as_str()), ("Explode", "Welcome to nginx!"));
        assert!(all.own.iter().any(|q| q == "h"));
    }

    #[test]
    fn custom_quotes_are_split_by_the_delimiter() {
        let none = (OWN_PRESETS, false.into());
        assert_eq!(with(&[none.clone(), (MORE, "a|| b |c".into())]).own, ["a", " b ", "c"]);
        assert_eq!(with(&[none.clone(), (MORE, "a|b, c".into()), (DELIMITER, ", ".into())]).own, ["a|b", "c"]);
        assert_eq!(with(&[none.clone(), (MORE, "ab".into()), (DELIMITER, "".into())]).own, ["a", "b"], "no delimiter: each letter, as in JavaScript");
        assert_eq!(with(&[none, (DISCORDS, true.into())]), Quotes { discord: true, own: vec![] });
        assert_eq!(with(&[(MORE, "mine".into())]).own.last().unwrap(), "mine", "after the presets");
    }
}
