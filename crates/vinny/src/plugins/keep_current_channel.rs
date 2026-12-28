//! KeepCurrentChannel (port of Vencord's): back to the channel you were in, at start and after
//! an account switch. The loader remembers it and goes there (`keep_channel.rs`).

use crate::core::{Category, Ctx, Plugin};

pub struct KeepCurrentChannel;

impl Plugin for KeepCurrentChannel {
    fn name(&self) -> &'static str { "KeepCurrentChannel" }
    fn description(&self) -> &'static str { "Attempt to navigate to the channel you were in before switching accounts or loading Discord." }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("KeepCurrentChannel") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak("keep-current-channel")?;
        Ok(())
    }
}
