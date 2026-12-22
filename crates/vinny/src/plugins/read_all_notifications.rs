//! ReadAllNotificationsButton (port of Vencord's, by kemo): "Read All" above the
//! server list marks every server as read. The host draws the button and has
//! Discord do the marking ([`crate::core::ServerListItem::ReadAll`]); there are no
//! settings, as in Vencord.

use crate::core::{Category, Ctx, Plugin, ServerListItem};

pub struct ReadAllNotifications;

impl Plugin for ReadAllNotifications {
    fn name(&self) -> &'static str { "ReadAllNotificationsButton" }
    fn description(&self) -> &'static str { "Read all server notifications with a single button click!" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("readAllNotificationsButton") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.server_list(ServerListItem::ReadAll) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};

    #[test]
    fn the_button_is_there_only_while_it_is_on() {
        // The only plugin there is: it needs no other.
        let mut rt = Runtime::new(vec![Box::new(ReadAllNotifications)]);
        let mut host = FakeHost::default();
        rt.start_enabled(&mut host);
        assert!(host.live.is_empty(), "off until you switch it on");
        for _ in 0..3 {
            rt.set_enabled(&mut host, "ReadAllNotificationsButton", true);
            assert_eq!(host.server_list.values().collect::<Vec<_>>(), [&ServerListItem::ReadAll]);
            assert_eq!(host.live.len(), 1, "it asks for nothing else");
            rt.set_enabled(&mut host, "ReadAllNotificationsButton", false);
            assert!(host.server_list.is_empty() && host.live.is_empty(), "off leaves nothing behind");
        }
    }

    #[test]
    fn it_does_not_run_where_the_list_cannot_be_changed() {
        let mut rt = Runtime::new(vec![Box::new(ReadAllNotifications)]);
        let mut host = FakeHost::default();
        host.refuse = true;
        rt.set_enabled(&mut host, "ReadAllNotificationsButton", true);
        assert!(!rt.is_running("ReadAllNotificationsButton") && host.live.is_empty());
    }
}
