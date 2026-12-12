//! NoReplyMention (port of Vencord's): replies don't ping by default.

use crate::core::{Category, Config, Ctx, Plugin, RequestInfo, RequestVerdict, Route};

pub struct NoReplyMention;

impl Plugin for NoReplyMention {
    fn name(&self) -> &'static str { "NoReplyMention" }
    fn description(&self) -> &'static str { "Disables reply pings by default" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("noReplyMention") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.intercept(0, Route::SendMessage) }
    fn on_request(&self, _: u16, route: Route, _: &RequestInfo, _: &Config) -> RequestVerdict {
        if route == Route::SendMessage { RequestVerdict::NoReplyPing } else { RequestVerdict::Keep }
    }
}
