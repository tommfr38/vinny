//! ReplyTimestamp (port of Vencord's): when the message replied to was sent, in the preview
//! above a reply.
//!
//! All of it is the loader's (`reply_timestamp.rs`, drawn by `show_name.rs`'s preview hooks).

use crate::core::{Category, Ctx, Plugin};

pub struct ReplyTimestamp;

impl Plugin for ReplyTimestamp {
    fn name(&self) -> &'static str { "ReplyTimestamp" }
    fn description(&self) -> &'static str { "Shows a timestamp on replied-message previews" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("replyTimestamp") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("reply-timestamp") }
}
