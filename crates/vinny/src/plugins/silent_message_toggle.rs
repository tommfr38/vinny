//! SilentMessageToggle (port of Vencord's): a bell in the message bar that makes what you send
//! silent, as Discord's own `@silent` does.
//!
//! The button is the loader's (`composer.rs`), and so are its state and the sending
//! (`silent_message.rs`, `send_hook.rs`): they read these settings as they are now.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct SilentMessageToggle;

impl Plugin for SilentMessageToggle {
    fn name(&self) -> &'static str { "SilentMessageToggle" }
    fn description(&self) -> &'static str { "Adds a button to the chat bar to toggle sending a silent message." }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("silentMessageToggle") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "persistState", title: "Persist State", description: "Whether to persist the state of the silent message toggle when changing channels", kind: OptKind::Bool(false) },
            Opt { key: "autoDisable", title: "Auto Disable", description: "Automatically disable the silent message toggle again after sending one", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("silent-messages") }
}
