//! Translate (port of Vencord's): messages translated from their menu or hover
//! toolbar, shown under them, and your own before they are sent (Auto Translate).
//! The languages are chosen in its own dialog (the loader's `translate_dialog.rs`).
//!
//! By Google, DeepL (Free or Pro, with the user's own API key) or Kagi (with their session).
//! Vencord asks Google at `translate-pa.googleapis.com` with a key built into it; this asks
//! Google's older address, which needs none, for the same thing. The text is always in what is
//! POSTed: long messages don't fit in an address, and addresses get logged. DeepL and Kagi are
//! asked as Vencord does. No message, key or session is ever logged or shown (D15).

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{json, Value};

use crate::core::{Body, Category, Clock, Config, Ctx, Effect, HoverIcon, MenuIcon, MenuKind, MenuStyle, MenuSubject, Opt, OptKind, Plugin, Read, Reading, ThenFx, Translated, Verdict, Wait};
use crate::plugins::reverse_image_search::encode;
pub use crate::plugins::translate_languages::{DEEPL_LANGUAGES, GOOGLE_LANGUAGES, KAGI_LANGUAGES};

const URL: &str = "https://translate.googleapis.com/translate_a/single";
const DEEPL_FREE_URL: &str = "https://api-free.deepl.com/v2/translate";
const DEEPL_PRO_URL: &str = "https://api.deepl.com/v2/translate";
const KAGI_URL: &str = "https://translate.kagi.com/api/translate";

/// Vencord's toasts. The "console" and "support server" of the first are Vinny's log here.
const FAILED: &str = "Something went wrong. If this issue persists, please check Vinny's log.";
const NO_KEY: &str = "DeepL API key is not set. Resetting to Google";
const BAD_KEY: &str = "Invalid DeepL API key or version";
const NO_DEEPL: &str = "Failed to connect to DeepL API: ";
const QUOTA: &str = "Deepl API quota exceeded. Falling back to Google Translate";
const BAD_SESSION: &str = "Invalid or expired Kagi session token";

/// Whether [`QUOTA`] was shown since Discord started: once is enough (Vencord's `onlyOnce`).
static QUOTA_TOLD: AtomicBool = AtomicBool::new(false);

const TAG: u16 = 0;
const MENU: MenuStyle = MenuStyle { danger: false, icon: Some(MenuIcon::Translate), after: Some("copy-text") };
const SERVICES: &[(&str, &str)] = &[
    ("google", "Google Translate"), ("deepl", "DeepL Free — API key required"),
    ("deepl-pro", "DeepL Pro — API key required"), ("kagi", "Kagi Translate — API key required"),
];

/// The languages a service knows (Vencord's `getLanguages`), "Detect language" first.
pub fn languages(service: &str) -> &'static [(&'static str, &'static str)] {
    match service { "google" => GOOGLE_LANGUAGES, "kagi" => KAGI_LANGUAGES, _ => DEEPL_LANGUAGES }
}

/// The languages a service starts with, from and to (Vencord's `resetLanguageDefaults`).
fn defaults(service: &str) -> (&'static str, &'static str) {
    match service { "google" | "kagi" => ("auto", "en"), _ => ("", "en-us") }
}

/// The saved language, or its default where nothing (or nothing the service knows) is saved.
/// Kagi's list has no "en", but that is its default all the same, as in Vencord.
fn chosen<'a>(cfg: &'a Config, key: &str, default: &'a str) -> &'a str {
    let saved = cfg.str(key);
    if languages(cfg.str("service")).iter().any(|(c, _)| *c == saved) { saved } else { default }
}

/// Vencord's `deeplLanguageToGoogleLanguage`.
fn google_language(deepl: &str) -> &str {
    match deepl {
        "" => "auto",
        "nb" => "no",
        "zh-hans" => "zh-CN",
        "zh-hant" => "zh-TW",
        "en-us" | "en-gb" => "en",
        "pt-br" | "pt-pt" => "pt",
        same => same,
    }
}

/// What a service's answer means. No `Debug`: it holds the message (D15).
enum Reply {
    /// The text, and the name of the language it was in.
    Text(String, String),
    /// What to tell the user.
    Failed(String),
    /// DeepL's quota is used up: Google is asked instead.
    Quota,
}

fn text_or_failed(read: Option<(String, String)>) -> Reply {
    match read {
        Some((text, from)) if !text.is_empty() => Reply::Text(text, from),
        _ => Reply::Failed(FAILED.into()),
    }
}

/// `[[["Hello","Hola",...],...],null,"es",...]` → the text, and the language it was in.
fn google_reply(status: u16, body: &str) -> Reply {
    let read = || {
        let v: Value = serde_json::from_str(body).ok()?;
        let text = v.get(0)?.as_array()?.iter().filter_map(|s| s.get(0)?.as_str()).collect();
        let code = v.get(2).and_then(Value::as_str).unwrap_or_default();
        // The code itself if Vencord's list hasn't it.
        Some((text, GOOGLE_LANGUAGES.iter().find(|(c, _)| *c == code).map_or(code, |l| l.1).to_string()))
    };
    text_or_failed(if status == 200 { read() } else { None })
}

/// `{"translations":[{"detected_source_language":"ES","text":"Hello"}]}`
fn deepl_reply(status: u16, body: &str) -> Reply {
    let read = || {
        let v: Value = serde_json::from_str(body).ok()?;
        let first = v.get("translations")?.get(0)?;
        let code = first.get("detected_source_language")?.as_str()?;
        // Unlike Vencord on purpose: DeepL answers "ES", which Vencord looks up as it is in a
        // list of lower-case codes, and so shows "ES". This shows "Spanish".
        let name = DEEPL_LANGUAGES.iter().find(|(c, _)| c.eq_ignore_ascii_case(code)).map_or(code, |l| l.1);
        Some((first.get("text")?.as_str()?.to_string(), name.to_string()))
    };
    match status {
        200 => text_or_failed(read()),
        0 => Reply::Failed(format!("{NO_DEEPL}{body}")),
        403 => Reply::Failed(BAD_KEY.into()),
        456 => Reply::Quota,
        _ => Reply::Failed(FAILED.into()),
    }
}

/// `{"translation":"Hello","detected_language":{"label":"Spanish"}}`
fn kagi_reply(status: u16, body: &str) -> Reply {
    let read = || {
        let v: Value = serde_json::from_str(body).ok()?;
        Some((v.get("translation")?.as_str()?.to_string(), v.get("detected_language")?.get("label")?.as_str()?.to_string()))
    };
    match status {
        200 => text_or_failed(read()),
        401 => Reply::Failed(BAD_SESSION.into()),
        _ => Reply::Failed(FAILED.into()),
    }
}

/// What to say about the quota: nothing once `told`.
fn quota_toast(told: &AtomicBool) -> Option<String> { (!told.swap(true, Ordering::Relaxed)).then(|| QUOTA.into()) }

/// What an answer means for your own message.
fn sent(reply: Reply, told: &AtomicBool) -> Read {
    match reply {
        Reply::Text(text, _) => Read::Text(text),
        Reply::Failed(why) => Read::Failed(why),
        Reply::Quota => Read::Instead(quota_toast(told)),
    }
}

/// One question to a service. No `Debug`: it holds the message and the key (D15).
#[derive(Clone)]
struct Ask { url: &'static str, body: Body, reply: fn(u16, &str) -> Reply, reading: Reading }

impl Ask {
    fn google(text: &str, from: &str, to: &str) -> Ask {
        let form = format!("client=gtx&dt=t&dj=0&sl={}&tl={}&q={}", encode(from), encode(to), encode(text));
        Ask { url: URL, body: Body::Form(form), reply: google_reply, reading: Reading(|s, b| sent(google_reply(s, b), &QUOTA_TOLD)) }
    }
    fn deepl(pro: bool, key: &str, text: &str, from: &str, to: &str) -> Ask {
        let from = from.split('-').next().unwrap_or_default();
        let json = json!({ "text": [text], "target_lang": to, "source_lang": from }).to_string();
        let body = Body::Json { json, secret: ("Authorization", format!("DeepL-Auth-Key {key}")) };
        Ask { url: if pro { DEEPL_PRO_URL } else { DEEPL_FREE_URL }, body, reply: deepl_reply, reading: Reading(|s, b| sent(deepl_reply(s, b), &QUOTA_TOLD)) }
    }
    fn kagi(session: &str, text: &str, from: &str, to: &str) -> Ask {
        let json = json!({ "text": text, "from": from, "to": to, "model": "standard" }).to_string();
        let body = Body::Json { json, secret: ("Cookie", format!("kagi_session={session}")) };
        Ask { url: KAGI_URL, body, reply: kagi_reply, reading: Reading(|s, b| sent(kagi_reply(s, b), &QUOTA_TOLD)) }
    }

    /// Asked for the message `id`, whose translation is drawn under it.
    fn post(self, id: u64, instead: Option<Ask>, told: &'static AtomicBool) -> Effect {
        let Ask { url, body, reply, .. } = self;
        let then = ThenFx::new(move |status, body| match reply(status, body) {
            Reply::Text(text, from) => vec![Effect::Translation { id, shown: Some(Translated { text, from }) }],
            Reply::Failed(why) => vec![Effect::Toast(why)],
            Reply::Quota => quota_toast(told).map(Effect::Toast).into_iter()
                .chain(instead.clone().map(|google| google.post(id, None, told))).collect(),
        });
        // Named here: the runtime doesn't sign what an answer asks for.
        Effect::Post { by: "Translate", url: url.into(), body, then }
    }

    /// Asked for your own message, which waits for it.
    fn wait(self) -> Wait {
        Wait { url: self.url.into(), body: Some(self.body), read: self.reading, instead: None, tell: None, after: vec![], by: "" }
    }
}

/// What is asked for a text: `ask`, then `instead` if DeepL's quota is used up. `reset`: DeepL
/// was chosen without a key, so Google is asked and becomes the service.
struct Plan { ask: Ask, instead: Option<Ask>, reset: bool }

fn plan(text: &str, cfg: &Config, input: &str, output: &str) -> Plan {
    let service = cfg.str("service");
    let (from, to) = defaults(service);
    let (from, to) = (chosen(cfg, input, from), chosen(cfg, output, to));
    let only = |ask| Plan { ask, instead: None, reset: false };
    match service {
        "google" => only(Ask::google(text, from, to)),
        // Without a session Kagi is asked all the same, and refuses, as in Vencord.
        "kagi" => only(Ask::kagi(cfg.str("kagiSession").trim(), text, from, to)),
        _ => {
            let google = Ask::google(text, google_language(from), google_language(to));
            // Trimmed: a paste can bring a line break, which no header can hold.
            match cfg.str("deeplApiKey").trim() {
                "" => Plan { ask: google, instead: None, reset: true },
                key => Plan { ask: Ask::deepl(service == "deepl-pro", key, text, from, to), instead: Some(google), reset: false },
            }
        }
    }
}

pub struct Translate;

impl Translate {
    fn received(&self, target: &MenuSubject, cfg: &Config) -> Vec<Effect> {
        let (Some(id), Some(text)) = (target.message_id, target.text.as_deref()) else { return Vec::new() };
        let Plan { ask, instead, reset } = plan(text, cfg, "receivedInput", "receivedOutput");
        let mut fx = Vec::new();
        // The languages go back with the service: `option_follows`.
        if reset { fx.extend([Effect::Toast(NO_KEY.into()), Effect::SetOwnOption { by: "", key: "service", value: "google".into() }]); }
        fx.push(ask.post(id, instead, &QUOTA_TOLD));
        fx
    }
}

impl Plugin for Translate {
    fn name(&self) -> &'static str { "Translate" }
    fn description(&self) -> &'static str { "Translate messages with Google Translate, DeepL or Kagi." }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("translate") }
    fn options(&self) -> Vec<Opt> {
        let hidden = |key, title, default| Opt { key, title, description: "", kind: OptKind::Hidden(default) };
        vec![
            hidden("receivedInput", "Language incoming messages are translated from", "auto"),
            hidden("receivedOutput", "Language incoming messages are translated to", "en"),
            hidden("sentInput", "Language your messages are translated from", "auto"),
            hidden("sentOutput", "Language your messages are translated to", "en"),
            Opt { key: "service", title: "Service", description: "Translation provider", kind: OptKind::Select { options: SERVICES, default: "google" } },
            Opt { key: "deeplApiKey", title: "DeepL API Key", description: "Your DeepL API key (from deepl.com/your-account)", kind: OptKind::Text("") },
            Opt { key: "kagiSession", title: "Kagi Session", description: "Your Kagi session token (from kagi.com/settings?p=user_details)", kind: OptKind::Text("") },
            Opt { key: "autoTranslate", title: "Auto Translate", description: "Automatically translate your messages before sending. You can also Shift+click or right-click the translate button to toggle this", kind: OptKind::Bool(false) },
            Opt { key: "showAutoTranslateTooltip", title: "Show Auto Translate Tooltip", description: "Show a tooltip on the chat bar button when a message is auto-translated", kind: OptKind::Bool(true) },
            Opt { key: "manageTranslateSettings", title: "Languages", description: "Customize translation languages & Auto-Translate", kind: OptKind::Action },
            hidden("dismissedAutoTranslateAlert", "Don't ask about Auto Translate again", ""),
        ]
    }
    fn option_follows(&self, key: &str, value: &Value) -> Vec<(&'static str, Value)> {
        if key != "service" { return Vec::new(); }
        let (from, to) = defaults(value.as_str().unwrap_or_default());
        vec![("receivedInput", from.into()), ("receivedOutput", to.into()), ("sentInput", from.into()), ("sentOutput", to.into())]
    }
    fn option_shown_when(&self, key: &str) -> Option<(&'static str, &'static [&'static str])> {
        match key {
            "deeplApiKey" => Some(("service", &["deepl", "deepl-pro"])),
            "kagiSession" => Some(("service", &["kagi"])),
            _ => None,
        }
    }
    fn option_secret(&self, key: &str) -> bool { matches!(key, "deeplApiKey" | "kagiSession") }
    /// Every setting is read at each use.
    fn live_option(&self, _: &str) -> bool { true }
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
        // Blank text (files alone) has nothing to translate; the services answer it with nothing.
        if !cfg.bool("autoTranslate") || text.trim().is_empty() { return Verdict::Keep; }
        let Plan { ask, instead, reset } = plan(text, cfg, "sentInput", "sentOutput");
        let mut wait = Wait { instead: instead.map(|google| Box::new(google.wait())), ..ask.wait() };
        // The service only changes after: the very same question is asked again as the message goes.
        if reset { wait = Wait { tell: Some(NO_KEY.into()), after: vec![("service", "google".into())], ..wait }; }
        Verdict::Wait(wait)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLA: &str = r#"[[["How ","¿Qué ",null],["are you?","tal?",null]],null,"es"]"#;
    const DEEPL_HOLA: &str = r#"{"translations":[{"detected_source_language":"ES","text":"How are you?"}]}"#;
    const KAGI_HOLA: &str = r#"{"translation":"How are you?","detected_language":{"iso":"es","label":"Spanish"}}"#;

    fn cfg(saved: Value) -> Config { Config::new(&Translate.options(), Some(&saved)) }
    fn on(text: Option<&str>) -> MenuSubject { MenuSubject { message_id: Some(1), channel_id: Some(2), text: text.map(Into::into), ..Default::default() } }
    fn asked(fx: &[Effect]) -> (&str, &ThenFx) {
        let [Effect::Post { url, body: Body::Form(form), then, .. }] = fx else { panic!("one question to Google") };
        assert!(url == URL && !url.contains("tal"), "the text is never in the address");
        (form, then)
    }
    fn received(text: &str, saved: Value) -> Vec<Effect> { Translate.on_menu_item(TAG, &on(Some(text)), &cfg(saved)) }
    fn send(text: &str, mut saved: Value) -> Verdict {
        if saved.get("autoTranslate").is_none() { saved["autoTranslate"] = true.into(); }
        Translate.on_send_at(TAG, text, &Clock::fixed(0, &|_| Some(0)), &cfg(saved))
    }
    fn waits(text: &str, saved: Value) -> Wait { let Verdict::Wait(w) = send(text, saved) else { panic!("waits") }; w }
    /// Where the one question goes, its JSON and its header, the same for both directions.
    fn json_asked(text: &str, saved: Value) -> (String, Value, &'static str, String) {
        let fx = received(text, saved.clone());
        let [Effect::Post { by: "Translate", url, body, .. }] = &fx[..] else { panic!("one question") };
        let w = waits(text, saved);
        assert_eq!((&w.url, w.body.as_ref()), (url, Some(body)));
        assert_eq!((w.tell, w.after), (None, vec![]));
        let Body::Json { json, secret } = body else { panic!("JSON") };
        (url.clone(), serde_json::from_str(json).unwrap(), secret.0, secret.1.clone())
    }
    fn parse(reply: Reply) -> Option<(String, String)> { if let Reply::Text(text, from) = reply { Some((text, from)) } else { None } }
    fn why(reply: Reply) -> String { if let Reply::Failed(why) = reply { why } else { panic!("a failure") } }
    fn form(text: &str, from: &str, to: &str) -> Body { Body::Form(format!("client=gtx&dt=t&dj=0&sl={from}&tl={to}&q={text}")) }
    fn shown() -> Vec<Effect> { vec![Effect::Translation { id: 1, shown: Some(Translated { text: "How are you?".into(), from: "Spanish".into() }) }] }

    #[test]
    fn reads_googles_answer() {
        assert_eq!(parse(google_reply(200, HOLA)), Some(("How are you?".into(), "Spanish".into())));
        assert_eq!(parse(google_reply(200, r#"[[["peace","x"]],null,"iw"]"#)).unwrap().1, "Hebrew");
        assert_eq!(parse(google_reply(200, r#"[[["x","x"]],null,"xx"]"#)).unwrap().1, "xx", "a language Vencord doesn't know: its code");
        for (status, body) in [(429, HOLA), (0, ""), (200, "<html>"), (200, "[null,null,\"en\"]"), (200, "[]")] { assert_eq!(why(google_reply(status, body)), FAILED); }
    }

    #[test]
    fn reads_deepls_answer() {
        assert_eq!(parse(deepl_reply(200, DEEPL_HOLA)), Some(("How are you?".into(), "Spanish".into())));
        let from = |code: &str| parse(deepl_reply(200, &DEEPL_HOLA.replace("ES", code))).unwrap().1;
        assert_eq!((from("NB").as_str(), from("zh-Hans").as_str(), from("EN").as_str()), ("Norwegian (Bokmål)", "Chinese (Simplified)", "EN"));
        assert_eq!(why(deepl_reply(403, "")), "Invalid DeepL API key or version");
        assert_eq!(why(deepl_reply(0, "timed out")), "Failed to connect to DeepL API: timed out");
        assert!(matches!(deepl_reply(456, "Quota exceeded"), Reply::Quota));
        for (status, body) in [(429, DEEPL_HOLA), (500, ""), (200, ""), (200, "<html>"), (200, "[]"), (200, "{}"), (200, r#"{"translations":[]}"#),
            (200, r#"{"translations":[{"detected_source_language":"ES","text":""}]}"#), (200, r#"{"translations":[{"detected_source_language":"ES","text":7}]}"#)] {
            assert_eq!(why(deepl_reply(status, body)), FAILED, "{status} {body}");
        }
    }

    #[test]
    fn reads_kagis_answer() {
        assert_eq!(parse(kagi_reply(200, KAGI_HOLA)), Some(("How are you?".into(), "Spanish".into())));
        assert_eq!(why(kagi_reply(401, "")), "Invalid or expired Kagi session token");
        for (status, body) in [(403, ""), (456, ""), (500, KAGI_HOLA), (0, "timed out"), (200, ""), (200, "<html>"), (200, "[]"), (200, "{}"),
            (200, r#"{"translation":"Hi"}"#), (200, r#"{"translation":"","detected_language":{"label":"Spanish"}}"#)] {
            assert_eq!(why(kagi_reply(status, body)), FAILED, "{status} {body}");
        }
    }

    #[test]
    fn a_message_is_translated_under_itself() {
        let fx = received("¿Qué tal? & más", json!({ "receivedOutput": "fr" }));
        let (form, then) = asked(&fx);
        assert_eq!(form, "client=gtx&dt=t&dj=0&sl=auto&tl=fr&q=%C2%BFQu%C3%A9%20tal%3F%20%26%20m%C3%A1s");
        assert_eq!((then.0)(200, HOLA), shown());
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
        assert_eq!(send("hola", json!({ "autoTranslate": false })), Verdict::Keep);
        assert_eq!(Translate.on_send_at(TAG, "hola", &Clock::fixed(0, &|_| Some(0)), &cfg(Value::Null)), Verdict::Keep, "off until switched on");
        for service in ["google", "deepl", "kagi"] { assert_eq!(send(" \n", json!({ "service": service })), Verdict::Keep); }
        let w = waits("hi", json!({ "sentOutput": "de", "sentInput": "nonsense" }));
        assert_eq!((w.url.as_str(), &w.body), (URL, &Some(form("hi", "auto", "de"))));
        assert_eq!((&w.instead, &w.tell, w.after.len()), (&None, &None, 0));
        assert_eq!((w.read.0)(200, HOLA), Read::Text("How are you?".into()));
        assert_eq!((w.read.0)(0, ""), Read::Failed(FAILED.into()));
    }

    #[test]
    fn deepl_is_asked_as_vencord_does() {
        let text = "\"hi\"\n\\ ¿tal? 😀";
        let saved = |service: &str| json!({ "service": service, "deeplApiKey": " k:fx\n", "kagiSession": "kagis-own",
            "receivedInput": "es-419", "sentInput": "es-419", "receivedOutput": "pt-br", "sentOutput": "pt-br" });
        for (service, address) in [("deepl", "https://api-free.deepl.com/v2/translate"), ("deepl-pro", "https://api.deepl.com/v2/translate")] {
            let (url, body, header, secret) = json_asked(text, saved(service));
            assert_eq!(url, address);
            assert_eq!(body, json!({ "text": [text], "target_lang": "pt-br", "source_lang": "es" }));
            assert_eq!((header, secret.as_str()), ("Authorization", "DeepL-Auth-Key k:fx"), "trimmed");
        }
        // The other languages of the message are the other direction's.
        let mut other = saved("deepl");
        other["sentOutput"] = "de".into();
        let Some(Body::Json { json, .. }) = waits("a", other).body else { panic!("JSON") };
        assert!(json.contains(r#""target_lang":"de""#));
        // What DeepL doesn't know (Google's languages, still saved) is its default.
        let (_, body, ..) = json_asked("a", json!({ "service": "deepl", "deeplApiKey": "k", "receivedInput": "auto", "receivedOutput": "en" }));
        assert_eq!(body, json!({ "text": ["a"], "target_lang": "en-us", "source_lang": "" }));

        let fx = received("a", saved("deepl"));
        let [Effect::Post { then, .. }] = &fx[..] else { panic!() };
        assert_eq!((then.0)(200, DEEPL_HOLA), shown());
        assert_eq!((then.0)(403, ""), vec![Effect::Toast(BAD_KEY.into())]);
        assert_eq!((then.0)(0, "no route"), vec![Effect::Toast("Failed to connect to DeepL API: no route".into())]);
        let w = waits("a", saved("deepl"));
        assert_eq!((w.read.0)(200, DEEPL_HOLA), Read::Text("How are you?".into()));
        assert_eq!((w.read.0)(403, ""), Read::Failed(BAD_KEY.into()));
        assert_eq!((w.read.0)(500, ""), Read::Failed(FAILED.into()));
    }

    #[test]
    fn kagi_is_asked_as_vencord_does() {
        let (url, body, header, secret) = json_asked("\"hi\"\n", json!({ "service": "kagi", "kagiSession": "\ts.x \n", "deeplApiKey": "deepls-own" }));
        assert_eq!(url, "https://translate.kagi.com/api/translate");
        assert_eq!(body, json!({ "text": "\"hi\"\n", "from": "auto", "to": "en", "model": "standard" }), "\"en\", which its list hasn't");
        assert_eq!((header, secret.as_str()), ("Cookie", "kagi_session=s.x"));
        let (_, body, ..) = json_asked("a", json!({ "service": "kagi", "receivedInput": "vro", "sentInput": "vro", "receivedOutput": "tw", "sentOutput": "tw" }));
        assert_eq!((&body["from"], &body["to"]), (&json!("vro"), &json!("tw")), "asked without a session too");

        let fx = received("a", json!({ "service": "kagi" }));
        let [Effect::Post { then, .. }] = &fx[..] else { panic!() };
        assert_eq!((then.0)(200, KAGI_HOLA), shown());
        assert_eq!((then.0)(401, "{}"), vec![Effect::Toast(BAD_SESSION.into())]);
        let w = waits("a", json!({ "service": "kagi" }));
        assert_eq!(w.instead, None);
        assert_eq!((w.read.0)(200, KAGI_HOLA), Read::Text("How are you?".into()));
        assert_eq!((w.read.0)(401, ""), Read::Failed(BAD_SESSION.into()));
    }

    #[test]
    fn deepl_without_a_key_goes_back_to_google() {
        for (service, key) in [("deepl", ""), ("deepl-pro", " \n")] {
            let saved = json!({ "service": service, "deeplApiKey": key, "receivedInput": "nb", "receivedOutput": "zh-hant", "sentOutput": "en-gb" });
            let fx = received("hi", saved.clone());
            let [Effect::Toast(told), Effect::SetOwnOption { key: "service", value, .. }, Effect::Post { url, body, then, .. }] = &fx[..] else { panic!("told, reset, asked") };
            assert_eq!((told.as_str(), value), ("DeepL API key is not set. Resetting to Google", &json!("google")));
            assert_eq!((url.as_str(), body), (URL, &form("hi", "no", "zh-TW")), "the languages it had");
            assert_eq!((then.0)(200, HOLA), shown());

            let w = waits("hi", saved.clone());
            assert_eq!((w.url.as_str(), &w.body), (URL, &Some(form("hi", "auto", "en"))));
            assert_eq!((w.tell.as_deref(), &w.after, &w.instead), (Some(NO_KEY), &vec![("service", json!("google"))], &None));
            assert_eq!((w.read.0)(200, HOLA), Read::Text("How are you?".into()));
        }
    }

    /// The only test that lets the run's own flag be set.
    #[test]
    fn deepls_quota_falls_back_to_google_and_says_so_once() {
        let saved = json!({ "service": "deepl", "deeplApiKey": "k", "receivedInput": "zh-hans", "receivedOutput": "pt-pt", "sentInput": "nb" });
        let fx = received("hi", saved.clone());
        let [Effect::Post { then, .. }] = &fx[..] else { panic!() };
        let first = (then.0)(456, "");
        let [Effect::Toast(told), google] = &first[..] else { panic!("told the first time") };
        assert_eq!(told, "Deepl API quota exceeded. Falling back to Google Translate");
        let again = (then.0)(456, "");
        assert_eq!(&again[..], std::slice::from_ref(google), "asked again, not told");
        let Effect::Post { by: "Translate", url, body, then } = google else { panic!("signed: the runtime doesn't") };
        assert_eq!((url.as_str(), body), (URL, &form("hi", "zh-CN", "pt")));
        assert_eq!((then.0)(200, HOLA), shown());
        assert_eq!((then.0)(456, ""), vec![Effect::Toast(FAILED.into())], "Google's own 456 is only a failure");

        let w = waits("hi", saved);
        assert_eq!((w.read.0)(456, ""), Read::Instead(None), "once for both directions");
        let google = w.instead.expect("Google");
        assert_eq!((google.url.as_str(), &google.body), (URL, &Some(form("hi", "no", "en"))));
        assert_eq!((google.read.0)(200, HOLA), Read::Text("How are you?".into()));

        let told = AtomicBool::new(false);
        assert_eq!(sent(Reply::Quota, &told), Read::Instead(Some(QUOTA.into())));
        assert_eq!(sent(Reply::Quota, &told), Read::Instead(None));
    }

    #[test]
    fn the_same_message_asks_the_same() {
        for saved in [json!({}), json!({ "service": "deepl" }), json!({ "service": "deepl-pro", "deeplApiKey": "k" }), json!({ "service": "kagi", "kagiSession": "s" })] {
            assert_eq!(waits("hi", saved.clone()), waits("hi", saved.clone()));
            assert!(waits("hi", saved.clone()).body != waits("ho", saved).body);
        }
    }

    #[test]
    fn nothing_private_is_printed_or_sent_elsewhere() {
        for service in ["google", "deepl", "deepl-pro", "kagi"] {
            let saved = json!({ "service": service, "deeplApiKey": "KEYDEEPL", "kagiSession": "KEYKAGI" });
            let (fx, w) = (received("SECRET", saved.clone()), waits("SECRET", saved));
            let mut printed = format!("{fx:?} {w:?} {:?} {:?}", w.body, w.instead);
            let [Effect::Post { url, body, then, .. }] = &fx[..] else { panic!() };
            // Not 456: that is the quota test's.
            for (status, answer) in [(200, HOLA), (200, DEEPL_HOLA), (200, KAGI_HOLA), (0, "refused"), (401, ""), (403, ""), (500, "")] { printed += &format!("{:?}", (then.0)(status, answer)); }
            for private in ["SECRET", "KEYDEEPL", "KEYKAGI", "How are you"] { assert!(!printed.contains(private), "D15: {service}"); }
            assert!(!url.contains("SECRET") && !url.contains("KEY"));
            let whole = match body { Body::Form(form) => form.clone(), Body::Json { json, secret } => { assert!(!json.contains("KEY")); format!("{json}{}", secret.1) } };
            assert_eq!((whole.contains("KEYDEEPL"), whole.contains("KEYKAGI")), (service.starts_with("deepl"), service == "kagi"));
            if let Some(google) = w.instead { assert!(matches!(google.body, Some(Body::Form(form)) if !form.contains("KEY"))); }
        }
    }

    #[test]
    fn the_settings_are_vencords() {
        let opts = Translate.options();
        assert_eq!(opts.iter().map(|o| o.key).collect::<Vec<_>>(), ["receivedInput", "receivedOutput", "sentInput", "sentOutput", "service", "deeplApiKey", "kagiSession",
            "autoTranslate", "showAutoTranslateTooltip", "manageTranslateSettings", "dismissedAutoTranslateAlert"]);
        assert_eq!(cfg(Value::Null).str("service"), "google");
        for o in &opts {
            let (secret, when) = match o.key {
                "deeplApiKey" => (true, Some(("service", &["deepl", "deepl-pro"][..]))),
                "kagiSession" => (true, Some(("service", &["kagi"][..]))),
                _ => (false, None),
            };
            assert_eq!((Translate.option_secret(o.key), Translate.option_shown_when(o.key)), (secret, when));
        }
    }

    #[test]
    fn a_service_brings_its_languages() {
        for (service, from, to) in [("google", "auto", "en"), ("kagi", "auto", "en"), ("deepl", "", "en-us"), ("deepl-pro", "", "en-us")] {
            let want: Vec<(&str, Value)> = vec![("receivedInput", from.into()), ("receivedOutput", to.into()), ("sentInput", from.into()), ("sentOutput", to.into())];
            assert_eq!(Translate.option_follows("service", &service.into()), want);
            assert_eq!(languages(service)[0], (from, "Detect language"));
        }
        assert!(Translate.option_follows("autoTranslate", &true.into()).is_empty());
    }

    #[test]
    fn language_lists() {
        assert_eq!([GOOGLE_LANGUAGES, DEEPL_LANGUAGES, KAGI_LANGUAGES].map(<[_]>::len), [134, 128, 275]);
        for (service, list) in [("google", GOOGLE_LANGUAGES), ("kagi", KAGI_LANGUAGES), ("deepl", DEEPL_LANGUAGES), ("deepl-pro", DEEPL_LANGUAGES)] { assert_eq!(languages(service), list); }
        assert!(!KAGI_LANGUAGES.iter().any(|(c, _)| *c == "en"), "Kagi's default isn't in its list, as in Vencord");
        for o in Translate.options() { if let OptKind::Hidden(d) = o.kind { assert!(d.is_empty() || GOOGLE_LANGUAGES.iter().any(|(c, _)| *c == d)); } }
        for (deepl, google) in [("", "auto"), ("nb", "no"), ("zh-hans", "zh-CN"), ("zh-hant", "zh-TW"), ("en-us", "en"), ("en-gb", "en"), ("pt-br", "pt"), ("pt-pt", "pt"), ("es-419", "es-419"), ("fr", "fr")] {
            assert_eq!(google_language(deepl), google);
        }
    }
}
