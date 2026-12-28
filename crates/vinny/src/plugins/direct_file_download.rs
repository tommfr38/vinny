//! DirectFileDownload (port of Vencord's, by imnotplayinginreallife): an attachment's Download saves
//! the file. The loader does it (`direct_download.rs`).

use crate::core::{Category, Ctx, Plugin};

pub struct DirectFileDownload;

impl Plugin for DirectFileDownload {
    fn name(&self) -> &'static str { "DirectFileDownload" }
    fn description(&self) -> &'static str { "Directly download files from Discord instead of opening them in the browser" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("directFileDownload.desktop") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("direct-download") }
}
