//! PermissionsViewer (port of Vencord's, by Nuckyz and Ven): the permissions of a user, a channel
//! or a server's roles. The host reads Discord's cache, and has the menu items, the window, and the
//! button and popout on profiles (`member_permissions.rs`, `permissions_dialog.rs`); what is shown
//! in them, and in which order, is decided here.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

/// A permission as Discord's role settings have it: Discord's keys for its name and description,
/// and its English words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Permission { pub bit: u8, pub key: &'static str, pub name: &'static str, pub about_key: &'static str, pub about: &'static str }

pub const SORT: &str = "permissionsSortOrder";
pub const HIGHEST: &str = "Highest Role";
pub const LOWEST: &str = "Lowest Role";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Role {
    pub id: u64,
    pub name: String,
    pub permissions: u64,
    pub position: i64,
    /// 0: none.
    pub colour: u32,
    pub icon: Option<String>,
    pub emoji: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overwrite { pub id: u64, pub member: bool, pub allow: u64, pub deny: u64 }

/// Whom a line at the window's left is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Who { Role(u64), Member(u64), Owner }

/// `all`: every other permission is denied; for an overwrite it is as it was, and not shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry { pub who: Who, pub allow: u64, pub deny: u64, pub all: bool }

impl Entry {
    fn role(r: &Role) -> Entry { Entry { who: Who::Role(r.id), allow: r.permissions, deny: 0, all: true } }
    /// The permissions shown for it, and whether each is allowed.
    pub fn shown(&self) -> Vec<(usize, bool)> {
        PERMISSIONS.iter().enumerate().filter_map(|(i, p)| {
            let has = |bits: u64| bits >> p.bit & 1 == 1;
            if has(self.allow) { Some((i, true)) } else { (self.all || has(self.deny)).then_some((i, false)) }
        }).collect()
    }
}

/// Discord's own order of a server's roles: the highest first, of two as high the older one.
pub fn sort_roles(roles: &mut [Role]) { roles.sort_by_key(|r| (std::cmp::Reverse(r.position), r.id)); }

/// The roles someone has in `server`, whose id is that of @everyone. `roles` in Discord's order.
pub fn roles_of(roles: &[Role], server: u64, has: &[u64]) -> Vec<Role> { roles.iter().filter(|r| r.id == server || has.contains(&r.id)).cloned().collect() }

/// The window's lines for a server's roles, or a member's.
pub fn of_roles(roles: &[Role], owner: bool) -> Vec<Entry> {
    let everything = PERMISSIONS.iter().fold(0, |all, p| all | 1 << p.bit);
    roles.iter().map(Entry::role).chain(owner.then_some(Entry { who: Who::Owner, allow: everything, deny: 0, all: true })).collect()
}

/// For a channel: its roles, the highest first, then its members.
pub fn of_channel(overwrites: &[Overwrite], roles: &[Role]) -> Vec<Entry> {
    let mut all: Vec<Entry> = overwrites.iter().map(|o| Entry { who: if o.member { Who::Member(o.id) } else { Who::Role(o.id) }, allow: o.allow, deny: o.deny, all: false }).collect();
    let place = |id: u64| roles.iter().find(|r| r.id == id).map_or(i64::MIN, |r| r.position);
    all.sort_by_key(|e| match e.who { Who::Role(id) => (0, std::cmp::Reverse(place(id))), _ => (1, std::cmp::Reverse(0)) });
    all
}

/// A permission on the popout and the role that gives it; `what` is `None` for "Server Owner".
#[derive(Clone, Debug, PartialEq)]
pub struct Granted { pub what: Option<usize>, pub by: String, pub colour: u32 }

/// What a member with `roles` (in Discord's order) may do. Each permission is of the first role that
/// has it, from the highest or from the lowest; the highest roles' come first either way.
pub fn granted(roles: &[Role], owner: bool, lowest: bool) -> Vec<Granted> {
    let mut asked: Vec<&Role> = roles.iter().collect();
    if lowest { asked.sort_by_key(|r| r.position) } else { asked.sort_by_key(|r| std::cmp::Reverse(r.position)) }
    let mut found: Vec<(usize, &Role)> = PERMISSIONS.iter().enumerate().filter_map(|(i, p)| asked.iter().find(|r| r.permissions >> p.bit & 1 == 1).map(|r| (i, *r))).collect();
    found.sort_by_key(|(_, r)| std::cmp::Reverse(r.position));
    let first = owner.then(|| Granted { what: None, by: "Owner".into(), colour: 0 });
    first.into_iter().chain(found.into_iter().map(|(i, r)| Granted { what: Some(i), by: r.name.clone(), colour: r.colour })).collect()
}

pub const PERMISSIONS: [Permission; 53] = [
    Permission { bit: 10, key: "ROLE_PERMISSIONS_VIEW_CHANNEL", name: "View Channels", about_key: "ROLE_PERMISSIONS_VIEW_CHANNEL_DESCRIPTION", about: "Allows members to view channels by default (excluding private channels)." },
    Permission { bit: 4, key: "MANAGE_CHANNELS", name: "Manage Channels", about_key: "ROLE_PERMISSIONS_MANAGE_CHANNELS_DESCRIPTION", about: "Allows members to create, edit, or delete channels." },
    Permission { bit: 28, key: "MANAGE_ROLES", name: "Manage Roles", about_key: "ROLE_PERMISSIONS_MANAGE_ROLES_DESCRIPTION", about: "Allows members to create new roles and edit or delete roles lower than their highest role. Also allows members to change permissions of individual channels that they have access to." },
    Permission { bit: 43, key: "CREATE_EXPRESSIONS", name: "Create Expressions", about_key: "ROLE_PERMISSIONS_CREATE_EXPRESSIONS_DESCRIPTION", about: "Allows members to add custom emoji, stickers, and sounds in this server." },
    Permission { bit: 30, key: "MANAGE_EXPRESSIONS", name: "Manage Expressions", about_key: "ROLE_PERMISSIONS_MANAGE_EXPRESSIONS_DESCRIPTION", about: "Allows members to edit or remove custom emoji, stickers, and sounds in this server." },
    Permission { bit: 7, key: "VIEW_AUDIT_LOG", name: "View Audit Log", about_key: "ROLE_PERMISSIONS_VIEW_AUDIT_LOG_DESCRIPTION", about: "Allows members to view a record of who made which changes in this server." },
    Permission { bit: 19, key: "VIEW_GUILD_ANALYTICS", name: "View Server Insights", about_key: "ROLE_PERMISSIONS_VIEW_GUILD_ANALYTICS_DESCRIPTION", about: "Allows members to view Server Insights, which shows data on community growth, engagement, and more. This will allow them to see certain data about channel activity, even for channels they cannot access." },
    Permission { bit: 41, key: "VIEW_CREATOR_MONETIZATION_ANALYTICS", name: "View Server Subscription Insights", about_key: "ROLE_PERMISSIONS_VIEW_CREATOR_MONETIZATION_ANALYTICS_DESCRIPTION", about: "Allows members to view Server Subscription Insights, which shows data on revenue, subscribers, and free trials." },
    Permission { bit: 29, key: "MANAGE_WEBHOOKS", name: "Manage Webhooks", about_key: "ROLE_PERMISSIONS_MANAGE_WEBHOOKS_DESCRIPTION", about: "Allows members to create, edit, or delete webhooks, which can post messages from other apps or sites into this server." },
    Permission { bit: 5, key: "MANAGE_SERVER", name: "Manage Server", about_key: "ROLE_PERMISSIONS_MANAGE_SERVER_DESCRIPTION", about: "Allow members to change this server's name, switch regions, view all invites, add apps to this server and create and update AutoMod rules." },
    Permission { bit: 0, key: "CREATE_INSTANT_INVITE", name: "Create Invite", about_key: "ROLE_PERMISSIONS_CREATE_INSTANT_INVITE_DESCRIPTION", about: "Allows members to invite new people to this server." },
    Permission { bit: 26, key: "CHANGE_NICKNAME", name: "Change Nickname", about_key: "ROLE_PERMISSIONS_CHANGE_NICKNAME_DESCRIPTION", about: "Allows members to change their own nickname, a custom name for just this server." },
    Permission { bit: 27, key: "MANAGE_NICKNAMES", name: "Manage Nicknames", about_key: "ROLE_PERMISSIONS_MANAGE_NICKNAMES_DESCRIPTION", about: "Allows members to change the nicknames of other members." },
    Permission { bit: 1, key: "KICK_MEMBERS_AND_REVIEW_APPLICATIONS", name: "Kick, Approve, and Reject Members", about_key: "ROLE_PERMISSIONS_KICK_MEMBERS_AND_REVIEW_APPLICATION_DESCRIPTION", about: "Kick will remove other members from this server. Kicked members will be able to rejoin if they have another invite. If the server enables Member Requirements, this permission enables the ability to approve or reject members who request to join." },
    Permission { bit: 2, key: "BAN_MEMBERS", name: "Ban Members", about_key: "ROLE_PERMISSIONS_BAN_MEMBERS_DESCRIPTION", about: "Allows members to permanently ban and delete the message history of other members from this server." },
    Permission { bit: 40, key: "MODERATE_MEMBER", name: "Timeout Members", about_key: "ROLE_PERMISSIONS_MODERATE_MEMBER_DESCRIPTION", about: "When you put a user in timeout they will not be able to send messages in chat, reply within threads, react to messages, or speak in voice or Stage channels." },
    Permission { bit: 11, key: "SEND_MESSAGES_AND_CREATE_FORUM_POSTS", name: "Send Messages and Create Posts", about_key: "ROLE_PERMISSIONS_SEND_MESSAGES_WITH_FORUMS_DESCRIPTION", about: "Allow members to send messages in text channels and create posts in forum channels." },
    Permission { bit: 38, key: "SEND_MESSAGES_IN_THREADS_AND_FORUM_POSTS", name: "Send Messages in Threads and Posts", about_key: "ROLE_PERMISSIONS_SEND_MESSAGES_IN_THREADS_AND_FORUM_POSTS_DESCRIPTION", about: "Allow members to send messages in threads and in posts on forum channels." },
    Permission { bit: 35, key: "CREATE_PUBLIC_THREADS", name: "Create Public Threads", about_key: "ROLE_PERMISSIONS_CREATE_PUBLIC_THREADS_DESCRIPTION", about: "Allow members to create threads that everyone in a channel can view." },
    Permission { bit: 36, key: "CREATE_PRIVATE_THREADS", name: "Create Private Threads", about_key: "ROLE_PERMISSIONS_CREATE_PRIVATE_THREADS_DESCRIPTION", about: "Allow members to create invite-only threads." },
    Permission { bit: 14, key: "EMBED_LINKS", name: "Embed Links", about_key: "ROLE_PERMISSIONS_EMBED_LINKS_DESCRIPTION", about: "Allows links that members share to show embedded content in text channels." },
    Permission { bit: 15, key: "ATTACH_FILES", name: "Attach Files", about_key: "ROLE_PERMISSIONS_ATTACH_FILES_DESCRIPTION", about: "Allows members to upload files or media in text channels." },
    Permission { bit: 6, key: "ADD_REACTIONS", name: "Add Reactions", about_key: "ROLE_PERMISSIONS_ADD_REACTIONS_DESCRIPTION", about: "Allows members to add new emoji reactions to a message. If this permission is disabled, members can still react using any existing reactions on a message." },
    Permission { bit: 18, key: "ROLE_PERMISSIONS_USE_EXTERNAL_EMOJIS", name: "Use External Emoji", about_key: "ROLE_PERMISSIONS_USE_EXTERNAL_EMOJIS_DESCRIPTION", about: "Allows members to use emoji from other servers, if they’re a Discord Nitro member." },
    Permission { bit: 37, key: "ROLE_PERMISSIONS_USE_EXTERNAL_STICKERS", name: "Use External Stickers", about_key: "ROLE_PERMISSIONS_USE_EXTERNAL_STICKERS_DESCRIPTION", about: "Allows members to use stickers from other servers, if they’re a Discord Nitro member." },
    Permission { bit: 45, key: "USE_EXTERNAL_SOUNDS", name: "Use External Sounds", about_key: "ROLE_PERMISSIONS_USE_EXTERNAL_SOUNDS_DESCRIPTION", about: "Allows members to use sounds from other servers, if they're a Discord Nitro member." },
    Permission { bit: 17, key: "MENTION_EVERYONE", name: "Mention @everyone, @here, and All Roles", about_key: "ROLE_PERMISSIONS_MENTION_EVERYONE_DESCRIPTION", about: "Allows members to use @everyone (everyone in the server) or @here (only online members in that channel). They can also @mention all roles, even if the role’s “Allow anyone to mention this role” permission is disabled." },
    Permission { bit: 13, key: "MANAGE_MESSAGES", name: "Manage Messages", about_key: "ROLE_PERMISSIONS_MANAGE_MESSAGES_DESCRIPTION", about: "Allows members to delete or remove embeds from messages by other members." },
    Permission { bit: 51, key: "PIN_MESSAGES", name: "Pin Messages", about_key: "ROLE_PERMISSIONS_PIN_MESSAGES_DESCRIPTION", about: "Allows members to pin or unpin any message." },
    Permission { bit: 53, key: "ROLE_PERMISSIONS_MANAGE_OFFICIAL_MESSAGES", name: "Manage Official Messages", about_key: "ROLE_PERMISSIONS_MANAGE_OFFICIAL_MESSAGES_DESCRIPTION", about: "Allows members to mark or unmark messages as official." },
    Permission { bit: 52, key: "BYPASS_SLOWMODE", name: "Bypass Slowmode", about_key: "ROLE_PERMISSIONS_BYPASS_SLOWMODE_DESCRIPTION", about: "Allows members to send messages without being affected by slowmode." },
    Permission { bit: 34, key: "MANAGE_THREADS_AND_FORUM_POSTS", name: "Manage Threads and Posts", about_key: "ROLE_PERMISSIONS_MANAGE_THREADS_AND_FORUMS_DESCRIPTION", about: "Allows members to rename, delete, close, and turn on slow mode for threads and posts. They can also view private threads." },
    Permission { bit: 16, key: "READ_MESSAGE_HISTORY", name: "Read Message History", about_key: "ROLE_PERMISSIONS_READ_MESSAGE_HISTORY_DESCRIPTION", about: "Allows members to read previous messages sent in channels. If this permission is disabled, members only see messages sent when they are online. This does not fully apply to threads and forum posts." },
    Permission { bit: 12, key: "ROLE_PERMISSIONS_SEND_TTS_MESSAGES", name: "Send Text-to-Speech Messages", about_key: "ROLE_PERMISSIONS_SEND_TTS_MESSAGES_DESCRIPTION", about: "Allows members to send text-to-speech messages by starting a message with /tts. These messages can be heard by anyone focused on the channel." },
    Permission { bit: 46, key: "ROLE_PERMISSIONS_SEND_VOICE_MESSAGE", name: "Send Voice Messages", about_key: "ROLE_PERMISSIONS_SEND_VOICE_MESSAGE_GUILD_DESCRIPTION", about: "Allows members to send voice messages." },
    Permission { bit: 49, key: "ROLE_PERMISSIONS_SEND_POLLS", name: "Create Polls", about_key: "ROLE_PERMISSIONS_SEND_POLLS_DESCRIPTION_GUILD", about: "Allows members to create polls." },
    Permission { bit: 20, key: "CONNECT", name: "Connect", about_key: "ROLE_PERMISSIONS_CONNECT_DESCRIPTION", about: "Allows members to join voice channels and hear others." },
    Permission { bit: 21, key: "SPEAK", name: "Speak", about_key: "ROLE_PERMISSIONS_SPEAK_DESCRIPTION", about: "Allows members to talk in voice channels. If this permission is disabled, members are default muted until somebody with the “Mute Members” permission un-mutes them." },
    Permission { bit: 9, key: "VIDEO", name: "Video", about_key: "ROLE_PERMISSIONS_STREAM_DESCRIPTION", about: "Allows members to share their video, screen share, or stream a game in this server." },
    Permission { bit: 42, key: "USE_SOUNDBOARD", name: "Use Soundboard", about_key: "ROLE_PERMISSIONS_USE_SOUNDBOARD_DESCRIPTION", about: "Allows members to send sounds from server soundboard." },
    Permission { bit: 25, key: "USE_VAD", name: "Use Voice Activity", about_key: "ROLE_PERMISSIONS_USE_VAD_DESCRIPTION", about: "Allows members to speak in voice channels by simply talking. If this permission is disabled, members are required to use Push-to-talk. Good for controlling background noise or noisy members." },
    Permission { bit: 8, key: "PRIORITY_SPEAKER", name: "Priority Speaker", about_key: "ROLE_PERMISSIONS_PRIORITY_SPEAKER_DESCRIPTION", about: "Allows members to be more easily heard in voice channels. When activated, the volume of others without this permission will be automatically lowered." },
    Permission { bit: 22, key: "MUTE_MEMBERS", name: "Mute Members", about_key: "ROLE_PERMISSIONS_MUTE_MEMBERS_DESCRIPTION", about: "Allows members to mute other members in voice channels for everyone." },
    Permission { bit: 23, key: "DEAFEN_MEMBERS", name: "Deafen Members", about_key: "ROLE_PERMISSIONS_DEAFEN_MEMBERS_DESCRIPTION", about: "Allows members to deafen other members in voice channels, which means they won’t be able to speak or hear others." },
    Permission { bit: 24, key: "MOVE_MEMBERS", name: "Move Members", about_key: "ROLE_PERMISSIONS_MOVE_MEMBERS_DESCRIPTION", about: "Allows members to disconnect or move other members between voice channels that the member with this permission has access to." },
    Permission { bit: 48, key: "VOICE_CHANNEL_STATUS_PERMISSION_TITLE", name: "Set Voice Channel Status", about_key: "VOICE_CHANNEL_STATUS_PERMISSION_DESCRIPTION", about: "Allows members to create and edit voice channel status." },
    Permission { bit: 31, key: "ROLE_PERMISSIONS_USE_APPLICATION_COMMANDS", name: "Use Application Commands", about_key: "ROLE_PERMISSIONS_USE_APPLICATION_COMMANDS_GUILD_DESCRIPTION", about: "Allows members to use commands from applications, including slash commands and context menu commands." },
    Permission { bit: 39, key: "USE_EMBEDDED_ACTIVITIES", name: "Use Activities", about_key: "ROLE_PERMISSIONS_USE_EMBEDDED_ACTIVITIES_DESCRIPTION", about: "Allows members to use Activities." },
    Permission { bit: 50, key: "ROLE_PERMISSIONS_USE_EXTERNAL_APPS", name: "Use External Apps", about_key: "ROLE_PERMISSIONS_USE_EXTERNAL_APPS_GUILD_DESCRIPTION", about: "Allows apps that members have added to their account to post messages. When disabled, the messages will be private." },
    Permission { bit: 32, key: "REQUEST_TO_SPEAK", name: "Request to Speak", about_key: "ROLE_PERMISSIONS_REQUEST_TO_SPEAK_DESCRIPTION", about: "Allow requests to speak in Stage channels. Stage moderators manually approve or deny each request." },
    Permission { bit: 44, key: "CREATE_EVENTS", name: "Create Events", about_key: "ROLE_PERMISSIONS_CREATE_EVENTS_DESCRIPTION", about: "Allows members to create events." },
    Permission { bit: 33, key: "MANAGE_EVENTS", name: "Manage Events", about_key: "ROLE_PERMISSIONS_MANAGE_EVENTS_DESCRIPTION", about: "Allows members to edit and cancel events." },
    Permission { bit: 3, key: "ADMINISTRATOR", name: "Administrator", about_key: "ROLE_PERMISSIONS_ADMINISTRATOR_DESCRIPTION", about: "Members with this permission will have every permission and will also bypass all channel specific permissions or restrictions (for example, these members would get access to all private channels). This is a dangerous permission to grant." },
];

pub struct PermissionsViewer;

impl Plugin for PermissionsViewer {
    fn name(&self) -> &'static str { "PermissionsViewer" }
    fn description(&self) -> &'static str { "View the permissions a user or channel has, and the roles of a server" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("permissionsViewer") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt {
            key: SORT, title: "Permissions Sort Order", description: "The sort method used for defining which role grants an user a certain permission",
            kind: OptKind::Select { options: &[(HIGHEST, HIGHEST), (LOWEST, LOWEST)], default: HIGHEST },
        }]
    }
    /// The popout's own button changes it: a restart would close the popout.
    fn live_option(&self, key: &str) -> bool { key == SORT }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.tweak("permissions-viewer") }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEE: u64 = 1 << 10;
    const KICK: u64 = 1 << 1;
    const BAN: u64 = 1 << 2;
    fn role(id: u64, position: i64, permissions: u64) -> Role { Role { id, name: format!("r{id}"), permissions, position, ..Role::default() } }
    fn name(i: usize) -> &'static str { PERMISSIONS[i].name }

    #[test]
    fn sorting_does_not_restart_it() { assert!(PermissionsViewer.options().iter().all(|o| PermissionsViewer.live_option(o.key))); }

    #[test]
    fn every_permission_once_with_its_words() {
        let mut bits: Vec<u8> = PERMISSIONS.iter().map(|p| p.bit).collect();
        bits.sort_unstable();
        bits.dedup();
        assert_eq!(bits.len(), PERMISSIONS.len());
        assert!(bits.iter().all(|b| *b < 64));
        assert!(PERMISSIONS.iter().all(|p| !p.name.is_empty() && !p.about.is_empty() && !p.key.is_empty() && !p.about_key.is_empty() && !p.about.contains("**")));
        assert_eq!(name(0), "View Channels");
    }

    #[test]
    fn roles_in_discords_order() {
        let mut all = vec![role(9, 0, 0), role(3, 2, 0), role(1, 5, 0), role(2, 2, 0)];
        sort_roles(&mut all);
        let ids = |r: &[Role]| r.iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(&all), [1, 2, 3, 9]);
        assert_eq!(ids(&roles_of(&all, 9, &[3])), [3, 9], "@everyone is the server's id");
    }

    #[test]
    fn a_role_is_allowed_or_denied_and_an_overwrite_can_be_neither() {
        let e = of_roles(&[role(1, 1, SEE)], true);
        assert_eq!(e.iter().map(|e| e.who).collect::<Vec<_>>(), [Who::Role(1), Who::Owner]);
        assert_eq!(e[0].shown().len(), PERMISSIONS.len());
        assert_eq!(e[0].shown().iter().filter(|s| s.1).map(|s| name(s.0)).collect::<Vec<_>>(), ["View Channels"]);
        assert!(e[1].shown().iter().all(|s| s.1));
        let o = of_channel(&[Overwrite { id: 1, member: false, allow: SEE, deny: BAN }], &[]);
        assert_eq!(o[0].shown().iter().map(|s| (name(s.0), s.1)).collect::<Vec<_>>(), [("View Channels", true), ("Ban Members", false)]);
        assert!(of_channel(&[], &[]).is_empty());
    }

    #[test]
    fn a_channels_roles_come_before_its_members() {
        let o = |id, member| Overwrite { id, member, allow: 0, deny: 0 };
        let e = of_channel(&[o(50, true), o(1, false), o(7, false), o(40, true), o(2, false)], &[role(1, 1, 0), role(2, 8, 0)]);
        assert_eq!(e.iter().map(|e| e.who).collect::<Vec<_>>(), [Who::Role(2), Who::Role(1), Who::Role(7), Who::Member(50), Who::Member(40)]);
    }

    #[test]
    fn the_setting_picks_the_role_that_gives_a_permission() {
        let roles = [role(1, 5, SEE | KICK), role(2, 3, KICK | BAN), role(9, 0, SEE)];
        let of = |lowest| granted(&roles, false, lowest).into_iter().map(|g| (name(g.what.unwrap()), g.by)).collect::<Vec<_>>();
        let kick = PERMISSIONS.iter().find(|p| p.bit == 1).unwrap().name;
        assert_eq!(of(false), [("View Channels", "r1".into()), (kick, "r1".into()), ("Ban Members", "r2".into())]);
        assert_eq!(of(true), [(kick, "r2".into()), ("Ban Members", "r2".into()), ("View Channels", "r9".into())]);
        assert_eq!(granted(&[], true, false), [Granted { what: None, by: "Owner".into(), colour: 0 }]);
    }

    #[test]
    fn vencords_setting() {
        let o = PermissionsViewer.options();
        assert_eq!((o.len(), o[0].key, o[0].default_value()), (1, "permissionsSortOrder", "Highest Role".into()));
    }
}
