//! AddAttachments (port of Vencord's, by Lumap): adds files to a message of yours that is already
//! sent, from its hover toolbar, from the edit box, or by pasting them while you edit. The loader
//! does the rest (`crates/loader/src/add_attachments.rs`). `vault/Research/AddAttachments.md`.

use crate::core::{Category, Ctx, HoverIcon, Plugin};

pub struct AddAttachments;

impl Plugin for AddAttachments {
    fn name(&self) -> &'static str { "AddAttachments" }
    fn description(&self) -> &'static str { "Allows you to add new attachments while editing messages" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("addAttachments") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak("add-attachments")?;
        ctx.hover_button(0, "Add Attachments", HoverIcon::Attach)
    }
}
