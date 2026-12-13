//! SilentTyping (port of Vencord's): don't tell others you're typing.

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, RequestInfo, RequestVerdict, Route};

pub struct SilentTyping;

impl Plugin for SilentTyping {
    fn name(&self) -> &'static str { "SilentTyping" }
    fn description(&self) -> &'static str { "Hide that you are typing" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("silentTyping") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "isEnabled", title: "Is enabled", description: "Hide your typing now. The keyboard button in the message bar switches this too", kind: OptKind::Bool(true) },
            Opt { key: "showIcon", title: "Show the keyboard button", description: "A button in the message bar that switches Is enabled", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.intercept(0, Route::Typing) }
    fn on_request(&self, _: u16, route: Route, _: &RequestInfo, cfg: &Config) -> RequestVerdict {
        if route == Route::Typing && cfg.bool("isEnabled") { RequestVerdict::Drop } else { RequestVerdict::Keep }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_typing_only_while_is_enabled() {
        let mut cfg = Config::new(&SilentTyping.options(), None);
        assert_eq!(SilentTyping.on_request(0, Route::Typing, &RequestInfo::default(), &cfg), RequestVerdict::Drop, "on by default");
        assert_eq!(SilentTyping.on_request(0, Route::SendMessage, &RequestInfo::default(), &cfg), RequestVerdict::Keep);
        cfg.set("isEnabled", false.into());
        assert_eq!(SilentTyping.on_request(0, Route::Typing, &RequestInfo::default(), &cfg), RequestVerdict::Keep, "the quick switch off");
    }
}
