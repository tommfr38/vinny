//! SilentTyping (port of Vencord's): don't tell others you're typing.

use crate::core::{Category, Config, Ctx, Plugin, RequestVerdict, Route};

pub struct SilentTyping;

impl Plugin for SilentTyping {
    fn name(&self) -> &'static str { "SilentTyping" }
    fn description(&self) -> &'static str { "Hide that you are typing" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("silentTyping") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.intercept(0, Route::Typing) }
    fn on_request(&self, _: u16, route: Route, _: &Config) -> RequestVerdict {
        if route == Route::Typing { RequestVerdict::Drop } else { RequestVerdict::Keep }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_typing_only() {
        let cfg = Config::default();
        assert_eq!(SilentTyping.on_request(0, Route::Typing, &cfg), RequestVerdict::Drop);
        assert_eq!(SilentTyping.on_request(0, Route::SendMessage, &cfg), RequestVerdict::Keep);
    }
}
