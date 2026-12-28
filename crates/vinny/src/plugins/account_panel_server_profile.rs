//! AccountPanelServerProfile (port of Vencord's). `vault/Research/AccountPanelServerProfile.md`.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct AccountPanelServerProfile;

impl Plugin for AccountPanelServerProfile {
    fn name(&self) -> &'static str { "AccountPanelServerProfile" }
    fn description(&self) -> &'static str { "Right click your account panel in the bottom left to view your profile in the current server" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("accountPanelServerProfile") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "prioritizeServerProfile", title: "Prioritize Server Profile when left clicking your account panel", description: "", kind: OptKind::Bool(false) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.tweak(if ctx.config.bool("prioritizeServerProfile") { "account-panel-server-first" } else { "account-panel-server" })
    }
}
