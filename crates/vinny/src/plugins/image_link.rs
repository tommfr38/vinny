//! ImageLink (port of Vencord's, by Kyuuhachi and Sqaaakoi): never hides an image
//! link. The loader does it (`image_link.rs`).

use crate::core::{Category, Ctx, Plugin};

pub struct ImageLink;

impl Plugin for ImageLink {
    fn name(&self) -> &'static str { "ImageLink" }
    fn description(&self) -> &'static str { "Never hide image links in messages, even if it's the only content" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("imageLink") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("image-link") }
}
