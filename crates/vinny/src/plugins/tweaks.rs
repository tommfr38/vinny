//! Vencord plugins that map to one of Sunbird's built-in client tweaks.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct Tweak {
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub vencord: &'static str,
    pub id: &'static str,
}

impl Plugin for Tweak {
    fn name(&self) -> &'static str { self.name }
    fn description(&self) -> &'static str { self.description }
    fn category(&self) -> Category { self.category }
    fn vencord(&self) -> Option<&'static str> { Some(self.vencord) }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak(self.id) }
}

pub fn all() -> Vec<Tweak> {
    vec![
        Tweak { name: "NoF1", description: "Disables the F1 help shortcut", category: Category::Utility, vencord: "noF1", id: "no-f1" },
        Tweak { name: "AlwaysExpandRoles", description: "Always expands the role list in profile popouts", category: Category::Appearance, vencord: "alwaysExpandRoles", id: "expand-profile-roles" },
        Tweak { name: "GifPaste", description: "Picking a GIF inserts its link into the chat box instead of sending it", category: Category::Chat, vencord: "gifPaste", id: "gif-paste" },
        Tweak { name: "ViewIcons", description: "Save avatars and icons from their menus", category: Category::Utility, vencord: "viewIcons", id: "save-avatars" },
    ]
}

/// A plugin made of several tweaks, each behind its own switch.
pub struct TweakSet {
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub vencord: &'static str,
    /// (option key, title, tweak id)
    pub switches: &'static [(&'static str, &'static str, &'static str)],
}

impl Plugin for TweakSet {
    fn name(&self) -> &'static str { self.name }
    fn description(&self) -> &'static str { self.description }
    fn category(&self) -> Category { self.category }
    fn vencord(&self) -> Option<&'static str> { Some(self.vencord) }
    fn options(&self) -> Vec<Opt> {
        self.switches.iter().map(|(key, title, _)| Opt { key, title, description: "", kind: OptKind::Bool(true) }).collect()
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        for (key, _, id) in self.switches {
            if ctx.config.bool(key) { ctx.tweak(id)?; }
        }
        Ok(())
    }
}

/// A plugin that takes one numbered tweak: `{prefix}{value}`, value clamped to `range`.
pub struct TweakNumber {
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub vencord: &'static str,
    pub title: &'static str,
    pub help: &'static str,
    pub prefix: &'static str,
    pub range: (i64, i64),
    pub default: i64,
}

impl TweakNumber {
    pub fn id(&self, value: f64) -> String {
        let v = if value.is_finite() { value.round() as i64 } else { self.default };
        format!("{}{}", self.prefix, v.clamp(self.range.0, self.range.1))
    }
}

impl Plugin for TweakNumber {
    fn name(&self) -> &'static str { self.name }
    fn description(&self) -> &'static str { self.description }
    fn category(&self) -> Category { self.category }
    fn vencord(&self) -> Option<&'static str> { Some(self.vencord) }
    fn options(&self) -> Vec<Opt> {
        vec![Opt { key: "value", title: self.title, description: self.help, kind: OptKind::Number(self.default as f64) }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = self.id(ctx.config.num("value"));
        ctx.tweak(&id)
    }
}

pub fn sets() -> Vec<TweakSet> {
    vec![
        TweakSet {
            name: "DisableCallIdle", description: "Stops Discord from ending DM calls or moving you to the AFK channel when you're idle",
            category: Category::Utility, vencord: "disableCallIdle",
            switches: &[("dmCall", "Stay in DM calls", "keep-dm-calls"), ("guildAfk", "Don't get moved to the AFK channel", "no-afk-move")],
        },
        TweakSet {
            name: "NoPendingCount", description: "Hides the badge counts of incoming friend requests and message requests",
            category: Category::Appearance, vencord: "noPendingCount",
            switches: &[("friendRequests", "Hide the friend request count", "hide-friend-request-count"), ("messageRequests", "Hide the message request count", "hide-message-request-count")],
        },
    ]
}

pub fn numbers() -> Vec<TweakNumber> {
    vec![
        TweakNumber {
            name: "MoreQuickReactions", description: "Shows more quick reactions in the message hover bar", category: Category::Chat, vencord: "moreQuickReactions",
            title: "Quick reactions", help: "How many of your most used emojis the hover bar shows, from 1 to 20", prefix: "quick-reactions-", range: (1, 20), default: 6,
        },
        TweakNumber {
            name: "NotificationVolume", description: "Plays notification, call and other app sounds quieter", category: Category::Utility, vencord: "notificationVolume",
            title: "Volume", help: "How loud app sounds play, from 0 to 100 percent", prefix: "sound-volume-", range: (0, 100), default: 50,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_ids_are_clamped() {
        let v = &numbers()[1];
        assert_eq!(v.id(35.4), "sound-volume-35");
        assert_eq!(v.id(400.0), "sound-volume-100");
        assert_eq!(v.id(-3.0), "sound-volume-0");
        assert_eq!(v.id(f64::NAN), "sound-volume-50");
        assert_eq!(numbers()[0].id(0.0), "quick-reactions-1");
    }
}
