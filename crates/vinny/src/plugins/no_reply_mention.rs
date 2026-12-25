//! NoReplyMention (port of Vencord's): replies don't ping by default.
//!
//! The loader (`reply_ping.rs`) asks [`Rules::should_mention`] when a reply is started; what it
//! says is only where the reply bar's "@ ON" starts.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// The settings, as they are when a reply is started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub users: String,
    pub roles: String,
    /// The lists say who is pinged; else who isn't.
    pub ping_listed: bool,
    pub inverse_shift: bool,
}

impl Rules {
    /// Vencord's `shouldMention`. The lists are searched as text, as it does. `author` is `None`
    /// when it isn't known: then nobody is listed. `roles` are theirs in the message's server.
    pub fn should_mention(&self, author: Option<u64>, roles: &[u64], shift: bool) -> bool {
        let listed = author.is_some_and(|id| self.users.contains(&id.to_string())) || roles.iter().any(|r| self.roles.contains(&r.to_string()));
        let exempt = listed == self.ping_listed;
        if self.inverse_shift { shift != exempt } else { !shift && exempt }
    }
}

pub struct NoReplyMention;

impl Plugin for NoReplyMention {
    fn name(&self) -> &'static str { "NoReplyMention" }
    fn description(&self) -> &'static str { "Disables reply pings by default" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("noReplyMention") }
    fn options(&self) -> Vec<Opt> {
        const IDS: &str = "1234567890123445,1234567890123445";
        vec![
            Opt { key: "userList", title: "User List", description: "List of user ids to allow or exempt pings for (separated by commas or spaces)", kind: OptKind::Multiline(IDS) },
            Opt { key: "roleList", title: "Role List", description: "List of role ids to allow or exempt pings for (separated by commas or spaces)", kind: OptKind::Multiline(IDS) },
            Opt { key: "shouldPingListed", title: "Should Ping Listed", description: "Behaviour", kind: OptKind::Select {
                options: &[("false", "Do not ping the listed users / roles"), ("true", "Only ping the listed users / roles")], default: "true" } },
            Opt { key: "inverseShiftReply", title: "Inverse Shift Reply", description: "Invert Discord's shift replying behaviour (enable to make shift reply mention user)", kind: OptKind::Bool(false) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("reply-ping") }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: u64 = 123456789012345678;
    const OTHER: u64 = 223456789012345678;
    const ROLE: u64 = 323456789012345678;

    fn rules(ping_listed: bool, inverse_shift: bool) -> Rules {
        Rules { users: format!("1, {LISTED}"), roles: format!("{ROLE} 2"), ping_listed, inverse_shift }
    }

    #[test]
    fn as_vencord_decides() {
        // (only the listed are pinged, shift inverted) -> (listed, listed + shift, other, other + shift)
        for (ping_listed, inverse, want) in [
            (true, false, [true, false, false, false]),
            (false, false, [false, false, true, false]),
            (true, true, [true, false, false, true]),
            (false, true, [false, true, true, false]),
        ] {
            let r = rules(ping_listed, inverse);
            let got = [(LISTED, false), (LISTED, true), (OTHER, false), (OTHER, true)].map(|(who, shift)| r.should_mention(Some(who), &[], shift));
            assert_eq!(got, want, "{ping_listed} {inverse}");
        }
    }

    #[test]
    fn a_role_lists_its_members_and_the_defaults_ping_nobody() {
        assert!(rules(true, false).should_mention(Some(OTHER), &[5555555555555, ROLE], false));
        assert!(!rules(true, false).should_mention(None, &[], false), "an unknown author isn't listed");
        assert!(!Rules { ping_listed: true, ..Default::default() }.should_mention(Some(LISTED), &[ROLE], false));
    }
}
