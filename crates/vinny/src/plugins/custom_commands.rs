//! CustomCommands (port of Vencord's): your own slash commands ("tags").
//!
//! All of it is the loader's (`custom_commands.rs`): it lists the commands while the plugin runs
//! and keeps the tags.

use crate::core::{Category, Ctx, Plugin};

pub struct CustomCommands;

impl Plugin for CustomCommands {
    fn name(&self) -> &'static str { "CustomCommands" }
    fn description(&self) -> &'static str { "Allows you to create custom slash commands / tags" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("customCommands") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("custom-commands") }
}
