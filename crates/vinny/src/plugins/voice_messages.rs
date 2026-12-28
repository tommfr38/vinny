//! VoiceMessages: records or takes a sound file and sends it as a voice message.
//! `vault/Research/VoiceMessages.md`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct VoiceMessages;

impl Plugin for VoiceMessages {
    fn name(&self) -> &'static str { "VoiceMessages" }
    fn description(&self) -> &'static str { "Allows you to send voice messages like on mobile. To do so, right click the upload button and click Send Voice Message" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("voiceMessages") }
    // Vencord has a switch for each. macOS takes out both or neither. The host reads it at each recording.
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "noiseSuppression", title: "Noise Suppression and Echo Cancellation", description: "", kind: OptKind::Bool(true) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("voice-messages") }
}
