//! StreamerModeOnStream (port of Vencord's): streamer mode while you stream. The loader
//! follows the stream events (`streamer_on_stream.rs`).

use crate::core::{Category, Ctx, Plugin};

pub struct StreamerModeOnStream;

impl Plugin for StreamerModeOnStream {
    fn name(&self) -> &'static str { "StreamerModeOnStream" }
    fn description(&self) -> &'static str { "Automatically enables streamer mode when you start streaming in Discord" }
    fn category(&self) -> Category { Category::Privacy }
    fn vencord(&self) -> Option<&'static str> { Some("StreamerModeOnStream") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak("streamer-mode-on-stream")?;
        Ok(())
    }
}
