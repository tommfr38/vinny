//! SilentMessageToggle (port of Vencord's): send messages without notifying anyone,
//! like @silent, either always or when a message starts with a prefix.
//! (Vencord's toggle button in the chat bar has no Phoenix equivalent yet; the
//! prefix and the "always" switch cover the same ground.)

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, RequestInfo, RequestVerdict, Route};

pub fn decide(content: Option<&str>, cfg: &Config) -> RequestVerdict {
    let prefix = cfg.str("prefix");
    if let Some(rest) = content.and_then(|c| (!prefix.is_empty()).then(|| c.strip_prefix(prefix)).flatten()) {
        // A message that's only the prefix would be empty: leave it alone.
        if !rest.trim().is_empty() { return RequestVerdict::Silent { content: Some(rest.to_string()) }; }
        return RequestVerdict::Keep;
    }
    if cfg.bool("always") { RequestVerdict::Silent { content: None } } else { RequestVerdict::Keep }
}

pub struct SilentMessageToggle;

impl Plugin for SilentMessageToggle {
    fn name(&self) -> &'static str { "SilentMessageToggle" }
    fn description(&self) -> &'static str { "Send messages without notifying anyone, always or when they start with a prefix" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("silentMessageToggle") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "always", title: "Send every message silently", description: "Nobody gets a notification or a sound, like @silent", kind: OptKind::Bool(false) },
            Opt { key: "prefix", title: "Silent prefix", description: "A message starting with this goes out silently, without the prefix. Empty turns it off", kind: OptKind::Text("!s ") },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.intercept(0, Route::SendMessage) }
    fn on_request(&self, _: u16, route: Route, req: &RequestInfo, cfg: &Config) -> RequestVerdict {
        if route != Route::SendMessage { return RequestVerdict::Keep; }
        decide(req.content.as_deref(), cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg(always: bool, prefix: &str) -> Config {
        let mut c = Config::new(&SilentMessageToggle.options(), None);
        c.set("always", json!(always));
        c.set("prefix", json!(prefix));
        c
    }

    #[test]
    fn prefix_and_always() {
        assert_eq!(decide(Some("!s hi"), &cfg(false, "!s ")), RequestVerdict::Silent { content: Some("hi".into()) });
        assert_eq!(decide(Some("hi"), &cfg(false, "!s ")), RequestVerdict::Keep);
        assert_eq!(decide(Some("hi"), &cfg(true, "!s ")), RequestVerdict::Silent { content: None });
        assert_eq!(decide(Some("!s  "), &cfg(false, "!s ")), RequestVerdict::Keep, "prefix only");
        assert_eq!(decide(Some("!s hi"), &cfg(false, "")), RequestVerdict::Keep, "empty prefix is off");
        assert_eq!(decide(None, &cfg(true, "")), RequestVerdict::Silent { content: None }, "uploads without text");
    }
}
