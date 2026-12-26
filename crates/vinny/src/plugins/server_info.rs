//! ServerInfo (port of Vencord's, by Ven and Nuckyz): "Server Info" in a server's menus. The host
//! puts it there, reads Discord's cache and shows the window (`server_info.rs`, `server_info_dialog.rs`).

use crate::core::{Category, Ctx, Plugin};

pub struct ServerInfo;

impl Plugin for ServerInfo {
    fn name(&self) -> &'static str { "ServerInfo" }
    fn description(&self) -> &'static str { "Allows you to view info about a server" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("serverInfo") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("server-info") }
}
