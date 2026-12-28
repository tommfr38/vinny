//! ImageFilename (port of Vencord's, by Ven): the file's name over a picture. The
//! loader does it (`image_filename.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct ImageFilename;

impl Plugin for ImageFilename {
    fn name(&self) -> &'static str { "ImageFilename" }
    fn description(&self) -> &'static str { "Display the file name of images & GIFs as a tooltip when hovering over them" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("imageFilename") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt {
            key: "showFullUrl",
            title: "Show Full URL",
            description: "Show the full URL of the image instead of just the file name. Always enabled for GIFs because they usually have no meaningful file name",
            kind: OptKind::Bool(false),
        }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = format!("image-filename:{}", ctx.config.bool("showFullUrl"));
        ctx.tweak(&id)
    }
}
