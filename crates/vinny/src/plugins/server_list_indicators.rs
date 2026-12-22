//! ServerListIndicators (port of Vencord's, by Rini): how many friends are online
//! and how many servers you're in, above the server list. The host counts and draws
//! ([`crate::core::ServerListItem::Counts`]).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin, ServerListItem};

pub struct ServerListIndicators;

impl Plugin for ServerListIndicators {
    fn name(&self) -> &'static str { "ServerListIndicators" }
    fn description(&self) -> &'static str { "Add online friend count or server count in the server list" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("serverListIndicators") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "mode", title: "Mode", description: "", kind: OptKind::Select {
            options: &[("friends", "Only online friend count"), ("servers", "Only server count"), ("both", "Both server and online friend counts")], default: "friends" } }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let mode = ctx.config.str("mode").to_string();
        ctx.server_list(ServerListItem::Counts { friends: mode != "servers", servers: mode != "friends" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};
    use serde_json::json;

    #[test]
    fn it_counts_what_the_setting_says() {
        // The only plugin there is: it needs no other.
        let mut rt = Runtime::new(vec![Box::new(ServerListIndicators)]);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "ServerListIndicators", true);
        let shown = |h: &FakeHost| h.server_list.values().copied().collect::<Vec<_>>();
        assert_eq!(shown(&host), [ServerListItem::Counts { friends: true, servers: false }], "online friends only, until you change it");
        for (mode, friends, servers) in [("servers", false, true), ("both", true, true), ("friends", true, false)] {
            rt.set_option(&mut host, "ServerListIndicators", "mode", json!(mode));
            assert_eq!(shown(&host), [ServerListItem::Counts { friends, servers }], "{mode}");
            assert_eq!(host.live.len(), 1);
        }
        rt.set_enabled(&mut host, "ServerListIndicators", false);
        assert!(host.server_list.is_empty() && host.live.is_empty(), "off leaves nothing behind");
    }

    #[test]
    fn each_of_the_two_works_without_the_other() {
        let mut rt = Runtime::new(crate::plugins::all());
        let mut host = FakeHost::default();
        for (on, off) in [("ServerListIndicators", "ReadAllNotificationsButton"), ("ReadAllNotificationsButton", "ServerListIndicators")] {
            rt.set_enabled(&mut host, off, false);
            rt.set_enabled(&mut host, on, true);
            assert!(rt.is_running(on) && !rt.is_running(off));
            assert_eq!(host.server_list.len(), 1);
            rt.set_enabled(&mut host, off, true);
            assert_eq!(host.server_list.len(), 2);
        }
    }
}
