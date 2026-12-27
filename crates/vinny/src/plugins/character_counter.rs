//! CharacterCounter (port of Vencord's characterCounter): the message box says how long your
//! message is. The work is the loader's (`char_counter.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct CharacterCounter;

impl Plugin for CharacterCounter {
    fn name(&self) -> &'static str { "CharacterCounter" }
    fn description(&self) -> &'static str { "Adds a character counter to the chat input" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("characterCounter") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "colorEffects", title: "Color Effects", description: "Enable yellow/red colouring as you get closer to the character limit", kind: OptKind::Bool(true) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = format!("char-counter:{}", ctx.config.bool("colorEffects") as u8);
        ctx.tweak(&id)
    }
}
