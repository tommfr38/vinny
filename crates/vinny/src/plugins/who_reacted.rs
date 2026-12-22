//! WhoReacted (port of Vencord's, by Ven, KannaDev, newwares, paige and BioTomateDE):
//! the pictures of the people who reacted, inside each reaction. The host asks
//! Discord who they are and draws them ([`crate::core::Host::reaction_faces`]).

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin, ReactionFaces};

pub struct WhoReacted;

/// A number of the settings page: whole and never below `least`.
fn whole(config: &Config, key: &str, least: usize) -> usize {
    let n = config.num(key);
    if n.is_finite() { (n.round().max(0.0) as usize).max(least) } else { least }
}

impl Plugin for WhoReacted {
    fn name(&self) -> &'static str { "WhoReacted" }
    fn description(&self) -> &'static str { "Renders the avatars of users who reacted to a message" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("whoReacted") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "clickableAvatars", title: "Clickable Avatars", description: "While this is enabled, clicking a reacting user's avatar will open their profile instead of adding the reaction", kind: OptKind::Bool(true) },
            Opt { key: "reactionLimit", title: "Reaction Limit", description: "Only show for messages with at most this many reactions", kind: OptKind::Number(8.0) },
            Opt { key: "reactorLimit", title: "Reactor Limit", description: "Only show for reactions with at most this many users who reacted (0 to always show)", kind: OptKind::Number(0.0) },
            Opt { key: "disableReadOnlyChannels", title: "Disable Read Only Channels", description: "Disable showing for messages sent in channels that you cannot send messages, such as announcement channels", kind: OptKind::Bool(false) },
            // Vencord does this while its NoBlockedMessages is on. No plugin of Vinny's needs another.
            Opt { key: "hideBlockedPeople", title: "Hide Blocked People", description: "Leave out the avatars of people you've blocked", kind: OptKind::Bool(false) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let faces = ReactionFaces {
            clickable: ctx.config.bool("clickableAvatars"),
            // Vencord's slider goes from 1 to 10.
            reactions: whole(ctx.config, "reactionLimit", 1).min(10),
            reactors: whole(ctx.config, "reactorLimit", 0),
            writable_only: ctx.config.bool("disableReadOnlyChannels"),
            without_blocked: ctx.config.bool("hideBlockedPeople"),
        };
        ctx.reaction_faces(faces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};
    use serde_json::json;

    fn shown(h: &FakeHost) -> Vec<ReactionFaces> { h.reaction_faces.values().copied().collect() }

    #[test]
    fn it_asks_for_what_the_settings_say() {
        // The only plugin there is: it needs no other.
        let mut rt = Runtime::new(vec![Box::new(WhoReacted)]);
        let mut host = FakeHost::default();
        rt.start_enabled(&mut host);
        assert!(shown(&host).is_empty(), "off until you switch it on");
        rt.set_enabled(&mut host, "WhoReacted", true);
        let first = ReactionFaces { clickable: true, reactions: 8, reactors: 0, writable_only: false, without_blocked: false };
        assert_eq!(shown(&host), [first], "Vencord's defaults");
        for (key, value, now) in [
            ("clickableAvatars", json!(false), ReactionFaces { clickable: false, ..first }),
            ("reactionLimit", json!(3), ReactionFaces { clickable: false, reactions: 3, ..first }),
            ("reactionLimit", json!(0), ReactionFaces { clickable: false, reactions: 1, ..first }),
            ("reactionLimit", json!(50), ReactionFaces { clickable: false, reactions: 10, ..first }),
            ("reactorLimit", json!(5), ReactionFaces { clickable: false, reactions: 10, reactors: 5, ..first }),
            ("reactorLimit", json!(-5), ReactionFaces { clickable: false, reactions: 10, ..first }),
            ("disableReadOnlyChannels", json!(true), ReactionFaces { clickable: false, reactions: 10, writable_only: true, ..first }),
            ("hideBlockedPeople", json!(true), ReactionFaces { clickable: false, reactions: 10, writable_only: true, without_blocked: true, ..first }),
        ] {
            rt.set_option(&mut host, "WhoReacted", key, value);
            assert_eq!(shown(&host), [now], "{key}");
            assert_eq!(host.live.len(), 1);
        }
        rt.set_enabled(&mut host, "WhoReacted", false);
        assert!(shown(&host).is_empty() && host.live.is_empty(), "off leaves nothing behind");
    }

    #[test]
    fn it_does_not_run_where_reactions_cannot_be_changed() {
        let mut rt = Runtime::new(vec![Box::new(WhoReacted)]);
        let mut host = FakeHost::default();
        host.refuse = true;
        rt.set_enabled(&mut host, "WhoReacted", true);
        assert!(!rt.is_running("WhoReacted") && host.live.is_empty());
    }

    #[test]
    fn no_other_plugin_is_part_of_it() {
        let mut rt = Runtime::new(crate::plugins::all());
        let mut host = FakeHost::default();
        let names: Vec<&str> = rt.plugins().map(|p| p.name).collect();
        assert!(names.contains(&"WhoReacted"));
        for name in names.iter().filter(|n| **n != "WhoReacted") { rt.set_enabled(&mut host, name, true); }
        assert!(shown(&host).is_empty());
        rt.set_enabled(&mut host, "WhoReacted", true);
        for name in names.iter().filter(|n| **n != "WhoReacted") { rt.set_enabled(&mut host, name, false); }
        assert_eq!(shown(&host).len(), 1, "it stays on without them");
    }
}
