//! ShowHiddenThings (port of Vencord's, by Dolfies): moderator-only things, shown to
//! everyone. The loader does it (`show_hidden_things.rs`).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct ShowHiddenThings;

/// Option, its text, the loader's switch.
const OPTIONS: [(&str, &str, &str, &str); 3] = [
    ("showTimeouts", "Show Timeouts", "Show member timeout icons in chat.", "show-hidden-timeouts"),
    ("showInvitesPaused", "Show Invites Paused", "Show the invites paused tooltip in the server list.", "show-hidden-invites-paused"),
    ("showModView", "Show Mod View", "Show the member mod view context menu item in all servers.", "show-hidden-mod-view"),
];

impl Plugin for ShowHiddenThings {
    fn name(&self) -> &'static str { "ShowHiddenThings" }
    fn description(&self) -> &'static str { "Displays various hidden & moderator-only things regardless of permissions." }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("showHiddenThings") }
    fn options(&self) -> Vec<Opt> {
        OPTIONS.map(|(key, title, description, _)| Opt { key, title, description, kind: OptKind::Bool(true) }).into()
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (key, _, _, tweak) in OPTIONS {
            if ctx.config.bool(key) { ctx.tweak(tweak)?; }
        }
        Ok(())
    }
}
