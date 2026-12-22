//! Translate (port of Vencord's): messages translated from their menu or hover
//! toolbar, shown under them, and your own before they are sent (Auto Translate).
//! The languages are chosen in its own dialog (the loader's `translate_dialog.rs`).
//!
//! Google only. Vencord asks `translate-pa.googleapis.com` with a key built into it;
//! this asks Google's older address, which needs none, for the same thing. The text
//! goes as a form: long messages don't fit in an address, and addresses get logged.
//! Vencord's DeepL and Kagi, which need the user's own keys, aren't here yet.

use serde_json::Value;

use crate::core::{Category, Clock, Config, Ctx, Effect, HoverIcon, MenuIcon, MenuKind, MenuStyle, MenuSubject, Opt, OptKind, Plugin, Reading, ThenFx, Translated, Verdict, Wait};
use crate::plugins::reverse_image_search::encode;

/// Vencord's `GoogleLanguages` (languages.ts), in its order.
pub const GOOGLE_LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Detect language"), ("af", "Afrikaans"), ("sq", "Albanian"), ("am", "Amharic"), ("ar", "Arabic"),
    ("hy", "Armenian"), ("as", "Assamese"), ("ay", "Aymara"), ("az", "Azerbaijani"), ("bm", "Bambara"),
    ("eu", "Basque"), ("be", "Belarusian"), ("bn", "Bengali"), ("bho", "Bhojpuri"), ("bs", "Bosnian"),
    ("bg", "Bulgarian"), ("ca", "Catalan"), ("ceb", "Cebuano"), ("ny", "Chichewa"), ("zh-CN", "Chinese (Simplified)"),
    ("zh-TW", "Chinese (Traditional)"), ("co", "Corsican"), ("hr", "Croatian"), ("cs", "Czech"), ("da", "Danish"),
    ("dv", "Dhivehi"), ("doi", "Dogri"), ("nl", "Dutch"), ("en", "English"), ("eo", "Esperanto"), ("et", "Estonian"),
    ("ee", "Ewe"), ("tl", "Filipino"), ("fi", "Finnish"), ("fr", "French"), ("fy", "Frisian"), ("gl", "Galician"),
    ("ka", "Georgian"), ("de", "German"), ("el", "Greek"), ("gn", "Guarani"), ("gu", "Gujarati"),
    ("ht", "Haitian Creole"), ("ha", "Hausa"), ("haw", "Hawaiian"), ("iw", "Hebrew"), ("hi", "Hindi"),
    ("hmn", "Hmong"), ("hu", "Hungarian"), ("is", "Icelandic"), ("ig", "Igbo"), ("ilo", "Ilocano"),
    ("id", "Indonesian"), ("ga", "Irish"), ("it", "Italian"), ("ja", "Japanese"), ("jw", "Javanese"),
    ("kn", "Kannada"), ("kk", "Kazakh"), ("km", "Khmer"), ("rw", "Kinyarwanda"), ("gom", "Konkani"), ("ko", "Korean"),
    ("kri", "Krio"), ("ku", "Kurdish (Kurmanji)"), ("ckb", "Kurdish (Sorani)"), ("ky", "Kyrgyz"), ("lo", "Lao"),
    ("la", "Latin"), ("lv", "Latvian"), ("ln", "Lingala"), ("lt", "Lithuanian"), ("lg", "Luganda"),
    ("lb", "Luxembourgish"), ("mk", "Macedonian"), ("mai", "Maithili"), ("mg", "Malagasy"), ("ms", "Malay"),
    ("ml", "Malayalam"), ("mt", "Maltese"), ("mi", "Maori"), ("mr", "Marathi"), ("mni-Mtei", "Meiteilon (Manipuri)"),
    ("lus", "Mizo"), ("mn", "Mongolian"), ("my", "Myanmar (Burmese)"), ("ne", "Nepali"), ("no", "Norwegian"),
    ("or", "Odia (Oriya)"), ("om", "Oromo"), ("ps", "Pashto"), ("fa", "Persian"), ("pl", "Polish"),
    ("pt", "Portuguese"), ("pa", "Punjabi"), ("qu", "Quechua"), ("ro", "Romanian"), ("ru", "Russian"),
    ("sm", "Samoan"), ("sa", "Sanskrit"), ("gd", "Scots Gaelic"), ("nso", "Sepedi"), ("sr", "Serbian"),
    ("st", "Sesotho"), ("sn", "Shona"), ("sd", "Sindhi"), ("si", "Sinhala"), ("sk", "Slovak"), ("sl", "Slovenian"),
    ("so", "Somali"), ("es", "Spanish"), ("su", "Sundanese"), ("sw", "Swahili"), ("sv", "Swedish"), ("tg", "Tajik"),
    ("ta", "Tamil"), ("tt", "Tatar"), ("te", "Telugu"), ("th", "Thai"), ("ti", "Tigrinya"), ("ts", "Tsonga"),
    ("tr", "Turkish"), ("tk", "Turkmen"), ("ak", "Twi"), ("uk", "Ukrainian"), ("ur", "Urdu"), ("ug", "Uyghur"),
    ("uz", "Uzbek"), ("vi", "Vietnamese"), ("cy", "Welsh"), ("xh", "Xhosa"), ("yi", "Yiddish"), ("yo", "Yoruba"),
    ("zu", "Zulu"),
];

const URL: &str = "https://translate.googleapis.com/translate_a/single";
/// Vencord's toast; its "console" and "support server" are Vinny's log here.
const FAILED: &str = "Something went wrong. If this issue persists, please check Vinny's log.";

const TAG: u16 = 0;
const MENU: MenuStyle = MenuStyle { danger: false, icon: Some(MenuIcon::Translate), after: Some("copy-text") };

fn form(text: &str, from: &str, to: &str) -> String {
    format!("client=gtx&dt=t&dj=0&sl={}&tl={}&q={}", encode(from), encode(to), encode(text))
}

/// `[[["Hello","Hola",...],...],null,"es",...]` → the text, and the language it was in.
fn parse(status: u16, body: &str) -> Option<(String, String)> {
    let v: Value = if status == 200 { serde_json::from_str(body).ok()? } else { return None };
    let text: String = v.get(0)?.as_array()?.iter().filter_map(|s| s.get(0)?.as_str()).collect();
    let from = v.get(2).and_then(Value::as_str).unwrap_or_default();
    (!text.is_empty()).then(|| (text, language(from).to_string()))
}

/// Google's name for a language; the code itself if Vencord's list hasn't it.
fn language(code: &str) -> &str { GOOGLE_LANGUAGES.iter().find(|(c, _)| *c == code).map_or(code, |l| l.1) }

/// The saved language, or its default where nothing (or nothing known) is saved.
fn chosen<'a>(cfg: &'a Config, key: &str, default: &'a str) -> &'a str {
    let saved = cfg.str(key);
    if GOOGLE_LANGUAGES.iter().any(|(c, _)| *c == saved) { saved } else { default }
}

fn sent(status: u16, body: &str) -> Result<String, String> { parse(status, body).map(|t| t.0).ok_or_else(|| FAILED.into()) }

pub struct Translate;

impl Translate {
    fn received(&self, target: &MenuSubject, cfg: &Config) -> Vec<Effect> {
        let (Some(id), Some(text)) = (target.message_id, target.text.as_deref()) else { return Vec::new() };
        let form = form(text, chosen(cfg, "receivedInput", "auto"), chosen(cfg, "receivedOutput", "en"));
        let then = ThenFx::new(move |status, body| vec![match parse(status, body) {
            Some((text, from)) => Effect::Translation { id, shown: Some(Translated { text, from }) },
            None => Effect::Toast(FAILED.into()),
        }]);
        vec![Effect::Post { by: "", url: URL.into(), form, then }]
    }
}

impl Plugin for Translate {
    fn name(&self) -> &'static str { "Translate" }
    fn description(&self) -> &'static str { "Translate messages with Google Translate" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("translate") }
    fn options(&self) -> Vec<Opt> {
        let hidden = |key, title, default| Opt { key, title, description: "", kind: OptKind::Hidden(default) };
        vec![
            hidden("receivedInput", "Language incoming messages are translated from", "auto"),
            hidden("receivedOutput", "Language incoming messages are translated to", "en"),
            hidden("sentInput", "Language your messages are translated from", "auto"),
            hidden("sentOutput", "Language your messages are translated to", "en"),
            Opt { key: "autoTranslate", title: "Auto Translate", description: "Automatically translate your messages before sending. You can also Shift+click or right-click the translate button to toggle this", kind: OptKind::Bool(false) },
            Opt { key: "showAutoTranslateTooltip", title: "Show Auto Translate Tooltip", description: "Show a tooltip on the chat bar button when a message is auto-translated", kind: OptKind::Bool(true) },
            Opt { key: "manageTranslateSettings", title: "Languages", description: "Customize translation languages & Auto-Translate", kind: OptKind::Action },
            hidden("dismissedAutoTranslateAlert", "Don't ask about Auto Translate again", ""),
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.message_text()?;
        ctx.translations()?;
        ctx.menu_item(TAG, MenuKind::Message, "Translate", MENU)?;
        ctx.hover_button(TAG, "Translate", HoverIcon::Translate)?;
        ctx.hook_send(TAG)
    }
    fn menu_item_visible(&self, _: u16, target: &MenuSubject, _: &Config) -> bool { target.text.is_some() }
    fn on_menu_item(&self, _: u16, target: &MenuSubject, cfg: &Config) -> Vec<Effect> { self.received(target, cfg) }
    fn hover_button_visible(&self, _: u16, target: &MenuSubject, _: &Config) -> bool { target.text.is_some() }
    fn on_hover_button(&self, _: u16, target: &MenuSubject, cfg: &Config) -> Vec<Effect> { self.received(target, cfg) }
    fn on_send_at(&self, _: u16, text: &str, _: &Clock, cfg: &Config) -> Verdict {
        // Blank text (files alone) has nothing to translate; Google answers it with nothing.
        if !cfg.bool("autoTranslate") || text.trim().is_empty() { return Verdict::Keep; }
        let form = form(text, chosen(cfg, "sentInput", "auto"), chosen(cfg, "sentOutput", "en"));
        Verdict::Wait(Wait { url: URL.into(), form: Some(form), read: Reading(sent), by: "" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLA: &str = r#"[[["How ","¿Qué ",null],["are you?","tal?",null]],null,"es"]"#;

    fn cfg(saved: Value) -> Config { Config::new(&Translate.options(), Some(&saved)) }
    fn on(text: Option<&str>) -> MenuSubject { MenuSubject { message_id: Some(1), channel_id: Some(2), text: text.map(Into::into), ..Default::default() } }
    fn asked(fx: &[Effect]) -> (&str, &ThenFx) {
        let [Effect::Post { url, form, then, .. }] = fx else { panic!("one question to Google") };
        assert!(url == URL && !url.contains("tal"), "the text is never in the address");
        (form, then)
    }

    #[test]
    fn reads_googles_answer() {
        assert_eq!(parse(200, HOLA), Some(("How are you?".into(), "Spanish".into())));
        assert_eq!(parse(200, r#"[[["peace","x"]],null,"iw"]"#).unwrap().1, "Hebrew");
        assert_eq!(parse(200, r#"[[["x","x"]],null,"xx"]"#).unwrap().1, "xx", "a language Vencord doesn't know: its code");
        for (status, body) in [(429, HOLA), (0, ""), (200, "<html>"), (200, "[null,null,\"en\"]"), (200, "[]")] { assert_eq!(parse(status, body), None); }
    }

    #[test]
    fn a_message_is_translated_under_itself() {
        let fx = Translate.on_menu_item(TAG, &on(Some("¿Qué tal? & más")), &cfg(serde_json::json!({ "receivedOutput": "fr" })));
        let (form, then) = asked(&fx);
        assert_eq!(form, "client=gtx&dt=t&dj=0&sl=auto&tl=fr&q=%C2%BFQu%C3%A9%20tal%3F%20%26%20m%C3%A1s");
        assert_eq!((then.0)(200, HOLA), vec![Effect::Translation { id: 1, shown: Some(Translated { text: "How are you?".into(), from: "Spanish".into() }) }]);
        assert_eq!((then.0)(500, ""), vec![Effect::Toast(FAILED.into())]);
        assert_eq!(Translate.on_hover_button(TAG, &on(Some("a")), &cfg(Value::Null)).len(), 1);
        assert!(Translate.on_menu_item(TAG, &on(None), &cfg(Value::Null)).is_empty());
        for (text, shows) in [(Some("a"), true), (None, false)] {
            assert_eq!(Translate.menu_item_visible(TAG, &on(text), &cfg(Value::Null)), shows);
            assert_eq!(Translate.hover_button_visible(TAG, &on(text), &cfg(Value::Null)), shows);
        }
    }

    #[test]
    fn your_message_waits_only_with_auto_translate() {
        let send = |text: &str, saved| Translate.on_send_at(TAG, text, &Clock::fixed(0, &|_| Some(0)), &cfg(saved));
        assert_eq!(send("hola", Value::Null), Verdict::Keep, "off until switched on");
        assert_eq!(send(" \n", serde_json::json!({ "autoTranslate": true })), Verdict::Keep);
        let Verdict::Wait(w) = send("hi", serde_json::json!({ "autoTranslate": true, "sentOutput": "de", "sentInput": "nonsense" })) else { panic!("waits") };
        assert_eq!(w.form.as_deref(), Some("client=gtx&dt=t&dj=0&sl=auto&tl=de&q=hi"));
        assert_eq!((w.read.0)(200, HOLA), Ok("How are you?".into()));
        assert_eq!((w.read.0)(0, ""), Err(FAILED.into()));
        assert!(!format!("{w:?}").contains("hi"), "D15");
    }

    #[test]
    fn languages() {
        assert_eq!((GOOGLE_LANGUAGES.len(), GOOGLE_LANGUAGES[0]), (134, ("auto", "Detect language")));
        for o in Translate.options() { if let OptKind::Hidden(d) = o.kind { assert!(d.is_empty() || GOOGLE_LANGUAGES.iter().any(|(c, _)| *c == d)); } }
    }
}
