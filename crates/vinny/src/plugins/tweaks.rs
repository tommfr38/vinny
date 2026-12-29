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
        Tweak { name: "BetterUploadButton", description: "Upload with a single click, open menu with right click", category: Category::Utility, vencord: "betterUploadButton", id: "better-upload-button" },
        Tweak { name: "NoMaskedUrlPaste", description: "Pasting a link while having text selected will not paste as masked URL", category: Category::Utility, vencord: "noMaskedUrlPaste", id: "no-masked-url-paste" },
        Tweak { name: "PreviewMessage", description: "Lets you preview your message before sending it.", category: Category::Chat, vencord: "previewMessage", id: "preview-message" },
        Tweak { name: "JumpToTop", description: "Adds a button to jump to the first message in a channel", category: Category::Chat, vencord: "jumpToTop", id: "jump-to-top" },
        Tweak { name: "NoF1", description: "Disables F1 help bind.", category: Category::Utility, vencord: "noF1", id: "no-f1" },
        Tweak { name: "AlwaysExpandRoles", description: "Always expands the role list in profile popouts", category: Category::Appearance, vencord: "alwaysExpandRoles", id: "expand-profile-roles" },
        Tweak { name: "ShowAllMessageButtons", description: "Always show all message buttons no matter if you are holding the shift key or not.", category: Category::Chat, vencord: "showAllMessageButtons", id: "all-message-buttons" },
        Tweak { name: "DontRoundMyTimestamps", description: "Always rounds relative timestamps down, so 7.6y becomes 7y instead of 8y", category: Category::Appearance, vencord: "dontRoundMyTimestamps", id: "relative-times-down" },
        Tweak { name: "ColorSighted", description: "Removes the colorblind-friendly icons from statuses, just like 2015-2017 Discord", category: Category::Appearance, vencord: "colorSighted", id: "plain-status-shapes" },
        Tweak { name: "NoTypingAnimation", description: "Disables the CPU-intensive typing dots animation", category: Category::Appearance, vencord: "noTypingAnimation", id: "still-typing-dots" },
        Tweak { name: "DisableCallIdle", description: "Disables automatically getting kicked from a DM voice call after 3 minutes and being moved to an AFK voice channel.", category: Category::Utility, vencord: "disableCallIdle", id: "stay-in-idle-calls" },
        Tweak { name: "NoOnboardingDelay", description: "Skips the slow and annoying onboarding delay", category: Category::Utility, vencord: "noOnboardingDelay", id: "no-onboarding-delay" },
        Tweak { name: "GifPaste", description: "Makes picking a gif in the gif picker insert a link into the chatbox instead of instantly sending it", category: Category::Chat, vencord: "gifPaste", id: "gif-paste" },
        Tweak { name: "ForceOwnerCrown", description: "Force the owner crown next to usernames even if the server is large.", category: Category::Appearance, vencord: "forceOwnerCrown", id: "owner-crown" },
        Tweak { name: "MutualGroupDMs", description: "Shows mutual group dms in profiles", category: Category::Utility, vencord: "mutualGroupDMs", id: "mutual-group-dms" },
        Tweak { name: "BiggerStreamPreview", description: "This plugin allows you to enlarge stream previews", category: Category::Utility, vencord: "biggerStreamPreview", id: "bigger-stream-preview" },
        Tweak { name: "StickerPaste", description: "Makes picking a sticker in the sticker picker insert it into the chatbox instead of instantly sending", category: Category::Chat, vencord: "stickerPaste", id: "sticker-paste" },
        Tweak { name: "VoiceChatDoubleClick", description: "Join voice chats via double click instead of single click", category: Category::Utility, vencord: "vcDoubleClick", id: "voice-double-click" },
        Tweak { name: "RevealAllSpoilers", description: "Reveal all spoilers in a message by Cmd-clicking a spoiler, or in the chat with Cmd+Shift-click", category: Category::Chat, vencord: "revealAllSpoilers", id: "reveal-all-spoilers" },
        Tweak { name: "NoUnblockToJump", description: "Allows you to jump to messages of blocked or ignored users and likely spammers without unblocking them", category: Category::Utility, vencord: "noUnblockToJump", id: "jump-without-unblock" },
        Tweak { name: "iLoveSpam", description: "Do not hide messages from 'likely spammers'", category: Category::Chat, vencord: "iLoveSpam", id: "show-spammer-messages" },
        Tweak { name: "BetterGifPicker", description: "Makes the gif picker open the favourite category by default", category: Category::Chat, vencord: "betterGifPicker", id: "gif-picker-favorites" },
        Tweak { name: "BetterSearch", description: "Allows you to use channel message search options that aren't normally available", category: Category::Utility, vencord: "betterSearch", id: "better-search" },
        Tweak { name: "FavoriteEmojiFirst", description: "Puts your favorite emoji first in the emoji autocomplete.", category: Category::Chat, vencord: "favEmojiFirst", id: "favorite-emoji-first" },
        Tweak { name: "Experiments", description: "Enable Access to Experiments & other dev-only features in Discord!", category: Category::Utility, vencord: "experiments", id: "experiments" },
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
/// `key` is Vencord's name for the setting where it has one.
pub struct TweakNumber {
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub vencord: &'static str,
    pub key: &'static str,
    pub title: &'static str,
    pub help: &'static str,
    pub kind: OptKind,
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
        vec![Opt { key: self.key, title: self.title, description: self.help, kind: self.kind.clone() }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        // Saved as a number, or as text where the settings page has a text box for it.
        let value = ctx.config.get(self.key).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let id = self.id(value.unwrap_or(f64::NAN));
        ctx.tweak(&id)
    }
}

pub fn sets() -> Vec<TweakSet> {
    vec![
        TweakSet {
            name: "AlwaysTrust", description: "Removes the annoying untrusted domain and suspicious file popup",
            category: Category::Utility, vencord: "alwaysTrust",
            switches: &[
                ("domain", "Remove the untrusted domain popup when opening links", "always-trust-domain"),
                ("file", "Remove the 'Potentially Dangerous Download' popup when opening links", "always-trust-file"),
            ],
        },
        TweakSet {
            name: "NoPendingCount", description: "Removes the ping count of incoming friend requests, message requests, and nitro offers.",
            category: Category::Appearance, vencord: "noPendingCount",
            switches: &[
                ("hideFriendRequestsCount", "Hide incoming friend requests count", "hide-friend-request-count"),
                ("hideMessageRequestsCount", "Hide message requests count", "hide-message-request-count"),
                ("hidePremiumOffersCount", "Hide nitro offers count", "hide-offer-count"),
            ],
        },
        TweakSet {
            name: "PlatformIndicators", description: "Adds platform indicators (Desktop, Mobile, Web...) to users",
            category: Category::Appearance, vencord: "platformIndicators",
            switches: &[
                ("list", "Show indicators in the member list", "platform-indicators-list"),
                ("badges", "Show indicators in user profiles, as badges", "platform-indicators-badges"),
                ("messages", "Show indicators inside messages", "platform-indicators-messages"),
                ("colorMobileIndicator", "Whether to make the mobile indicator match the color of the user status.", "platform-indicators-phone"),
            ],
        },
        TweakSet {
            name: "UserVoiceShow", description: "Shows an indicator when a user is in a Voice Channel",
            category: Category::Appearance, vencord: "userVoiceShow",
            switches: &[
                ("showInUserProfileModal", "Show a user's Voice Channel indicator in their profile next to the name", "user-voice-profile"),
                ("showInMemberList", "Show a user's Voice Channel indicator in the member and DMs list", "user-voice-list"),
                ("showInMessages", "Show a user's Voice Channel indicator in messages", "user-voice-messages"),
            ],
        },
    ]
}

pub fn numbers() -> Vec<TweakNumber> {
    vec![
        TweakNumber {
            name: "MoreQuickReactions", description: "Increases the number of reactions available in the Quick React hover menu", category: Category::Chat, vencord: "moreQuickReactions",
            // Text: the settings page can't edit an `OptKind::Number`.
            key: "reactionCount", title: "Reaction Count", help: "Number of reactions (0-42)", kind: OptKind::Text("5"), prefix: "quick-reactions-", range: (0, 42), default: 5,
        },
        TweakNumber {
            name: "NotificationVolume", description: "Save your ears and set a separate volume for notifications and in-app sounds", category: Category::Utility, vencord: "notificationVolume",
            key: "notificationVolume", title: "Notification Volume", help: "Notification volume (0-100)", kind: OptKind::Text("100"), prefix: "sound-volume-", range: (0, 100), default: 100,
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
        assert_eq!(v.id(f64::NAN), "sound-volume-100");
        let q = &numbers()[0];
        assert_eq!([0.0, 5.0, 99.0, f64::NAN].map(|n| q.id(n)), ["quick-reactions-0", "quick-reactions-5", "quick-reactions-42", "quick-reactions-5"]);
    }
}
