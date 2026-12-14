//! GameActivityToggle (port of Vencord's): a controller button next to mute
//! and deafen that turns "Share my activity" on and off.
//!
//! The button lives in the loader (`panel`): it reads and writes Discord's own
//! setting through Discord's own code. "Is enabled" is that setting: the
//! loader keeps the two the same both ways.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct GameActivityToggle;

impl Plugin for GameActivityToggle {
    fn name(&self) -> &'static str { "GameActivityToggle" }
    fn description(&self) -> &'static str { "Adds a button to turn sharing your game activity on and off" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("gameActivityToggle") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "isEnabled", title: "Is enabled", description: "Share your game activity now. The controller button next to mute switches this too", kind: OptKind::Bool(true) },
            Opt { key: "showIcon", title: "Show the controller button", description: "A button next to mute that switches Is enabled", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.mount(0, "account-actions") }
}
