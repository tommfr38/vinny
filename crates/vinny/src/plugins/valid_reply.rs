//! ValidReply (port of Vencord's): a reply whose original "could not be loaded" is fetched when you
//! hover the message. The plugin only switches the loader's part on (`valid_reply.rs` there).

use crate::core::{Category, Ctx, Plugin};

pub struct ValidReply;

impl Plugin for ValidReply {
    fn name(&self) -> &'static str { "ValidReply" }
    fn description(&self) -> &'static str { "Fixes \"Message could not be loaded\" upon hovering over the reply" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("validReply") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("fetch-replied-message") }
}
