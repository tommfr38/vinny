//! Translate (port of Vencord's): "Translate" on messages. Phoenix has no inline
//! accessory under messages for plugins yet, so the translation shows as a
//! notification (and is copied, if that's turned on).

use serde_json::Value;

use crate::core::{Category, Config, Ctx, Effect, MessageInfo, Opt, OptKind, Plugin, ThenFx};
use crate::plugins::reverse_image_search::encode;

pub const LANGS: &[(&str, &str)] = &[
    ("en", "English"), ("es", "Spanish"), ("fr", "French"), ("de", "German"), ("it", "Italian"), ("pt", "Portuguese"),
    ("nl", "Dutch"), ("pl", "Polish"), ("hu", "Hungarian"), ("ru", "Russian"), ("uk", "Ukrainian"), ("tr", "Turkish"),
    ("ja", "Japanese"), ("ko", "Korean"), ("zh-CN", "Chinese (Simplified)"), ("ar", "Arabic"), ("hi", "Hindi"), ("sv", "Swedish"),
];

/// Google Translate's public endpoint (what Vencord's default uses).
pub fn url(text: &str, target: &str) -> String {
    format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&dj=0&q={}", encode(target), encode(text))
}

/// `[[["Hello","Hola",...],...],null,"es",...]` → ("Hello", "es").
pub fn parse(body: &str) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let text: String = v.get(0)?.as_array()?.iter().filter_map(|s| s.get(0)?.as_str()).collect();
    let from = v.get(2).and_then(Value::as_str).unwrap_or("auto").to_string();
    (!text.is_empty()).then_some((text, from))
}

fn lang_name(code: &str) -> &str { LANGS.iter().find(|(c, _)| c.eq_ignore_ascii_case(code)).map_or(code, |l| l.1) }

fn shown(status: u16, body: &str) -> Vec<Effect> {
    match (status, parse(body)) {
        (200, Some((text, from))) => vec![
            Effect::Copy(text.clone()),
            Effect::Notify { title: format!("Translated from {}", lang_name(&from)), body: Some(text), timeout: None, about: None },
        ],
        (429, _) => vec![Effect::Toast("Translate is rate limited, try again in a bit".into())],
        (s, _) => vec![Effect::Toast(format!("Couldn't translate ({s})"))],
    }
}

fn shown_no_copy(status: u16, body: &str) -> Vec<Effect> {
    shown(status, body).into_iter().filter(|e| !matches!(e, Effect::Copy(_))).collect()
}

pub struct Translate;

impl Plugin for Translate {
    fn name(&self) -> &'static str { "Translate" }
    fn description(&self) -> &'static str { "Translate messages with Google Translate" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("translate") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "target", title: "Translate to", description: "", kind: OptKind::Select { options: LANGS, default: "en" } },
            Opt { key: "copy", title: "Also copy the translation", description: "", kind: OptKind::Bool(false) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.message_action(0, "Translate", &[]) }
    fn on_message_action(&self, _: u16, _: Option<u32>, msg: &MessageInfo, cfg: &Config) -> Vec<Effect> {
        let Some(text) = msg.content.as_deref().filter(|t| !t.trim().is_empty()) else { return vec![Effect::Toast("Nothing to translate".into())] };
        let target = match cfg.str("target") { "" => "en", t => t };
        vec![Effect::Fetch { url: url(text, target), then: ThenFx::new(if cfg.bool("copy") { shown } else { shown_no_copy }) }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_parses() {
        assert_eq!(url("¿Qué tal?", "en"), "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=en&dt=t&dj=0&q=%C2%BFQu%C3%A9%20tal%3F");
        assert_eq!(parse(r#"[[["How ","¿Qué ",null],["are you?","tal?",null]],null,"es"]"#), Some(("How are you?".into(), "es".into())));
        assert_eq!(parse("<html>"), None);
    }

    #[test]
    fn shows_result() {
        let body = r#"[[["Hello","Hola",null]],null,"es"]"#;
        assert_eq!(shown_no_copy(200, body), vec![Effect::Notify { title: "Translated from Spanish".into(), body: Some("Hello".into()), timeout: None, about: None }]);
        assert_eq!(shown(200, body)[0], Effect::Copy("Hello".into()));
        assert!(matches!(&shown(500, "")[0], Effect::Toast(t) if t.contains("500")));
    }

    #[test]
    fn action() {
        let m = MessageInfo { id: Some(1), channel: Some(2), guild: None, author: None, content: Some("Hola".into()), json: None };
        assert!(matches!(&Translate.on_message_action(0, None, &m, &Config::new(&Translate.options(), None))[0], Effect::Fetch { url, .. } if url.ends_with("tl=en&dt=t&dj=0&q=Hola")));
    }
}
