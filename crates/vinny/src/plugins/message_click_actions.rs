//! MessageClickActions (port of Vencord's): double-tap to edit your own message, or reply to others.
//! Vencord's "hold Backspace and click to delete" needs raw key state, which Phoenix doesn't give plugins.

use crate::core::{Category, Config, Ctx, Gesture, MessageInfo, Modifier, Opt, OptKind, Plugin};

pub struct MessageClickActions;

impl Plugin for MessageClickActions {
    fn name(&self) -> &'static str { "MessageClickActions" }
    fn description(&self) -> &'static str { "Double click a message to edit it (yours) or reply to it (others)" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("messageClickActions") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "edit", title: "Double click to edit", description: "On your own messages", kind: OptKind::Bool(true) },
            Opt { key: "reply", title: "Double click to reply", description: "On other people's messages", kind: OptKind::Bool(true) },
            Opt {
                key: "modifier",
                title: "Only with a key held",
                description: "Only act when this key is held while double clicking",
                kind: OptKind::Select { options: &[("none", "No key"), ("ctrl", "Ctrl"), ("shift", "Shift")], default: "none" },
            },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let modifier = match ctx.config.str("modifier") { "ctrl" => Some(Modifier::Ctrl), "shift" => Some(Modifier::Shift), _ => None };
        ctx.double_tap(0, modifier)
    }
    fn on_double_tap(&self, _: u16, msg: &MessageInfo, me: Option<u64>, cfg: &Config) -> Option<Gesture> {
        let mine = me.is_some() && msg.author == me;
        if mine { cfg.bool("edit").then_some(Gesture::Edit) } else { cfg.bool("reply").then_some(Gesture::Reply) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_mine_reply_others() {
        let mut cfg = Config::default();
        cfg.set("edit", true.into());
        cfg.set("reply", true.into());
        let mine = MessageInfo { author: Some(1), ..Default::default() };
        let theirs = MessageInfo { author: Some(2), ..Default::default() };
        assert_eq!(MessageClickActions.on_double_tap(0, &mine, Some(1), &cfg), Some(Gesture::Edit));
        assert_eq!(MessageClickActions.on_double_tap(0, &theirs, Some(1), &cfg), Some(Gesture::Reply));
        assert_eq!(MessageClickActions.on_double_tap(0, &mine, None, &cfg), Some(Gesture::Reply), "unknown self: never edit");
        cfg.set("reply", false.into());
        assert_eq!(MessageClickActions.on_double_tap(0, &theirs, Some(1), &cfg), None);
    }
}
