//! HideMedia (port of Vencord's, by Ven and c0nnorgg): hides one message's attachments, embeds,
//! stickers and components by a button in its hover toolbar. The loader does the rest
//! (`hide_media.rs`): which button shows, the list of hidden messages, and leaving the media out.

use crate::core::{Category, Ctx, HoverIcon, Plugin};

pub struct HideMedia;

impl Plugin for HideMedia {
    fn name(&self) -> &'static str { "HideMedia" }
    fn description(&self) -> &'static str { "Hide attachments and embeds for individual messages via hover button" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("hideAttachments") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak("hide-media")?;
        ctx.hover_button(0, "Hide Media", HoverIcon::HideMedia)?;
        ctx.hover_button(1, "Show Media", HoverIcon::ShowMedia)
    }
}
