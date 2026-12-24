//! MessageClickActions (port of Vencord's): hold Backspace and click a message to delete it, double
//! click your own to edit it, someone else's to reply to it (Shift held: without the mention).
//!
//! What a click does is decided by [`MessageClicks::decide`], where the click is (the loader's
//! `message_click.rs`); Discord does the rest itself.

use crate::core::{Category, Ctx, MessageClicks, Opt, OptKind, Plugin};

pub struct MessageClickActions;

impl Plugin for MessageClickActions {
    fn name(&self) -> &'static str { "MessageClickActions" }
    fn description(&self) -> &'static str { "Hold Backspace and click to delete, double click to edit/reply" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("messageClickActions") }
    fn options(&self) -> Vec<Opt> {
        let switch = |key, title, description, on| Opt { key, title, description, kind: OptKind::Bool(on) };
        vec![
            switch("enableDeleteOnClick", "Enable Delete On Click", "Enable delete on click while holding backspace", true),
            switch("enableDoubleClickToEdit", "Enable Double Click To Edit", "Enable double click to edit", true),
            switch("enableDoubleClickToReply", "Enable Double Click To Reply", "Enable double click to reply", true),
            switch("requireModifier", "Require Modifier", "Only do double click actions when shift/ctrl is held", false),
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let on = |key| ctx.config.bool(key);
        let clicks = MessageClicks {
            delete: on("enableDeleteOnClick"),
            edit: on("enableDoubleClickToEdit"),
            reply: on("enableDoubleClickToReply"),
            modifier: on("requireModifier"),
        };
        ctx.message_clicks(clicks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{ClickAction::*, ClickedMessage, MessageClick, Runtime, tests::FakeHost};

    const ALL: MessageClicks = MessageClicks { delete: true, edit: true, reply: true, modifier: false };
    /// Someone else's message in a server where you may only talk.
    const THEIRS: ClickedMessage = ClickedMessage { id: 1, channel: 2, guild: Some(3), mine: false, my_app: false, sent: true, editing: false, deleted: false, replyable: true, can_send: true, can_manage: false };
    const MINE: ClickedMessage = ClickedMessage { mine: true, ..THEIRS };
    fn double(message: ClickedMessage) -> MessageClick { MessageClick { count: 2, message, ..Default::default() } }
    fn held(message: ClickedMessage) -> MessageClick { MessageClick { count: 1, backspace: true, message, ..Default::default() } }

    #[test]
    fn a_double_click_edits_yours_and_replies_to_others() {
        assert_eq!(ALL.decide(&double(MINE)), Some(Edit));
        assert_eq!(ALL.decide(&double(THEIRS)), Some(Reply { mention: true }));
        assert_eq!(ALL.decide(&MessageClick { count: 3, ..double(MINE) }), Some(Edit), "a third click counts too");
        for m in [MINE, THEIRS] { assert_eq!(ALL.decide(&MessageClick { count: 1, ..double(m) }), None, "one click does nothing"); }
        assert_eq!(MessageClicks { edit: false, ..ALL }.decide(&double(MINE)), None, "never a reply to yourself instead");
        assert_eq!(MessageClicks { reply: false, ..ALL }.decide(&double(THEIRS)), None);
    }

    #[test]
    fn what_cant_be_edited_or_replied_to_stays() {
        for m in [ClickedMessage { sent: false, ..MINE }, ClickedMessage { editing: true, ..MINE }, ClickedMessage { deleted: true, ..MINE }, ClickedMessage { can_send: false, ..MINE },
            ClickedMessage { replyable: false, ..THEIRS }, ClickedMessage { deleted: true, ..THEIRS }, ClickedMessage { can_send: false, ..THEIRS }] {
            assert_eq!(ALL.decide(&double(m)), None, "{m:?}");
        }
        let dm = ClickedMessage { guild: None, can_send: false, ..THEIRS };
        assert_eq!(ALL.decide(&double(dm)), Some(Reply { mention: true }), "Send Messages is only asked about in servers");
    }

    #[test]
    fn shift_leaves_the_mention_out_unless_it_is_the_modifier() {
        let shift = MessageClick { shift: true, ..double(THEIRS) };
        let ctrl = MessageClick { ctrl: true, ..double(THEIRS) };
        assert_eq!(ALL.decide(&shift), Some(Reply { mention: false }));
        assert_eq!(ALL.decide(&ctrl), Some(Reply { mention: true }));
        let need = MessageClicks { modifier: true, ..ALL };
        assert_eq!(need.decide(&double(THEIRS)), None);
        assert_eq!(need.decide(&double(MINE)), None);
        for c in [shift, ctrl] { assert_eq!(need.decide(&c), Some(Reply { mention: true })); }
        assert_eq!(need.decide(&held(MINE)), Some(Delete), "deleting needs no modifier");
    }

    #[test]
    fn backspace_deletes_only_what_you_may_delete() {
        assert_eq!(ALL.decide(&held(MINE)), Some(Delete));
        assert_eq!(ALL.decide(&held(THEIRS)), None, "not yours, no permission");
        assert_eq!(ALL.decide(&MessageClick { count: 2, ..held(THEIRS) }), None, "nor a reply while Backspace is held");
        assert_eq!(ALL.decide(&held(ClickedMessage { can_manage: true, ..THEIRS })), Some(Delete));
        assert_eq!(ALL.decide(&held(ClickedMessage { my_app: true, ..THEIRS })), Some(Delete));
        assert_eq!(ALL.decide(&held(ClickedMessage { deleted: true, ..MINE })), Some(Forget), "a kept delete goes for good");
        assert_eq!(ALL.decide(&held(ClickedMessage { deleted: true, ..THEIRS })), None);
        assert_eq!(ALL.decide(&MessageClick { count: 2, ..held(MINE) }), None, "a double click deletes one message, not the next one too");
        assert_eq!(ALL.decide(&MessageClick { count: 2, ..held(ClickedMessage { deleted: true, ..MINE }) }), None, "nor what MessageLogger just kept");
        assert_eq!(MessageClicks { delete: false, ..ALL }.decide(&held(MINE)), None);
        assert_eq!(MessageClicks { delete: false, ..ALL }.decide(&MessageClick { count: 2, ..held(MINE) }), None, "Vencord does nothing then either");
    }

    #[test]
    fn it_hands_over_its_switches_while_it_is_on() {
        let mut host = FakeHost::default();
        let mut rt = Runtime::new(vec![Box::new(MessageClickActions)]);
        rt.load(&serde_json::json!({ "enabled": { "MessageClickActions": true }, "options": { "MessageClickActions": { "enableDoubleClickToEdit": false } } }));
        rt.start_enabled(&mut host);
        assert_eq!(host.message_clicks.values().copied().collect::<Vec<_>>(), [MessageClicks { edit: false, ..ALL }]);
        rt.reload(&mut host, &serde_json::json!({ "enabled": { "MessageClickActions": false } }));
        assert!(host.message_clicks.is_empty(), "off: Discord's own clicks");
    }
}
