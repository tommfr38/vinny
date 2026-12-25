//! UserMessagesPronouns (port of Vencord's, by Tyman, TheKodeToad, Ven and Elvyra): people's
//! pronouns behind the time of their messages. The host reads them from the profiles Discord has
//! loaded and draws them ([`Settings`] in the tweak's id).

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// The options, as the host gets them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings { pub lowercase: bool, pub show_self: bool }

impl Settings {
    /// The tweak that asks the host for these.
    pub fn tweak(&self) -> String { format!("message-pronouns:{}:{}", self.lowercase, self.show_self) }
    pub fn from_tweak(id: &str) -> Option<Settings> {
        let (lowercase, show_self) = id.strip_prefix("message-pronouns:")?.split_once(':')?;
        Some(Settings { lowercase: lowercase.parse().ok()?, show_self: show_self.parse().ok()? })
    }
    /// What is drawn for these pronouns; none if there is nothing in them.
    pub fn text(&self, pronouns: &str) -> Option<String> {
        let p = pronouns.trim().replace('\n', "");
        if p.is_empty() { return None; }
        Some(format!("• {}", if self.lowercase { p.to_lowercase() } else { p }))
    }
}

pub struct UserMessagesPronouns;

impl Plugin for UserMessagesPronouns {
    fn name(&self) -> &'static str { "UserMessagesPronouns" }
    fn description(&self) -> &'static str { "Adds pronouns to chat user messages" }
    fn category(&self) -> Category { Category::Chat }
    fn vencord(&self) -> Option<&'static str> { Some("userMessagesPronouns") }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "pronounsFormat", title: "Pronouns Format", description: "The format for pronouns to appear in chat", kind: OptKind::Select { options: &[("LOWERCASE", "Lowercase"), ("CAPITALIZED", "Capitalized")], default: "LOWERCASE" } },
            Opt { key: "showSelf", title: "Show Self", description: "Enable or disable showing pronouns for yourself", kind: OptKind::Bool(true) },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let settings = Settings { lowercase: ctx.config.str("pronounsFormat") != "CAPITALIZED", show_self: ctx.config.bool("showSelf") };
        ctx.tweak(&settings.tweak())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};
    use serde_json::json;

    #[test]
    fn the_text_is_vencords() {
        let (low, as_is) = (Settings { lowercase: true, show_self: true }, Settings { lowercase: false, show_self: true });
        assert_eq!(low.text(" They/Them\n\n ").as_deref(), Some("• they/them"));
        assert_eq!(as_is.text("She/\nHer").as_deref(), Some("• She/Her"));
        assert_eq!((low.text(""), as_is.text(" \n")), (None, None));
    }

    #[test]
    fn the_host_gets_the_options() {
        let mut rt = Runtime::new(vec![Box::new(UserMessagesPronouns)]);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "UserMessagesPronouns", true);
        rt.set_option(&mut host, "UserMessagesPronouns", "pronounsFormat", json!("CAPITALIZED"));
        rt.set_option(&mut host, "UserMessagesPronouns", "showSelf", json!(false));
        let got: Vec<_> = host.tweaks.iter().map(|t| Settings::from_tweak(t).unwrap()).collect();
        assert_eq!(got, [(true, true), (false, true), (false, false)].map(|(lowercase, show_self)| Settings { lowercase, show_self }));
        rt.set_enabled(&mut host, "UserMessagesPronouns", false);
        assert!(host.live.is_empty());
    }
}
