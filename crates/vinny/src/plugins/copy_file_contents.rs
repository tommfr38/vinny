//! CopyFileContents (port of Vencord's, by Obsidian and Nuckyz): a copy button on
//! text file previews. The loader does it (`copy_file_contents.rs`).

use crate::core::{Category, Ctx, Plugin};

pub struct CopyFileContents;

impl Plugin for CopyFileContents {
    fn name(&self) -> &'static str { "CopyFileContents" }
    fn description(&self) -> &'static str { "Adds a button to text file attachments to copy their contents" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("copyFileContents") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("copy-file-contents") }
}
