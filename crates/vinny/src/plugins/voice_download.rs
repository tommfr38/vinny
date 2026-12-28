//! VoiceDownload (port of Vencord's, by puv): a download icon on voice messages.
//! The loader does it (`voice_download.rs`).

use crate::core::{Category, Ctx, Plugin};

pub struct VoiceDownload;

impl Plugin for VoiceDownload {
    fn name(&self) -> &'static str { "VoiceDownload" }
    fn description(&self) -> &'static str { "Adds a download to voice messages. (Opens a new browser tab)" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("voiceDownload") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("voice-download") }
}
