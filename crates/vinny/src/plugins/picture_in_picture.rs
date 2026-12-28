//! PictureInPicture (port of Vencord's, by Lumap): a chat video in a small window above
//! the others. The loader does it (`picture_in_picture.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct PictureInPicture;

impl Plugin for PictureInPicture {
    fn name(&self) -> &'static str { "PictureInPicture" }
    fn description(&self) -> &'static str { "Adds picture in picture to videos (next to the Download button)" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("pictureInPicture") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "loop", title: "Loop", description: "Whether to make the PiP video loop or not", kind: OptKind::Bool(true) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak(if ctx.config.bool("loop") { "picture-in-picture-loop" } else { "picture-in-picture" })
    }
}
