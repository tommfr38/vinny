//! ShowHiddenChannels (port of Vencord's, by BigDuck, AverageReactEnjoyer, D3SOX, Ven, Nuckyz,
//! Nickyux and Rini): channels you can't view stand in the channel list, and a click on one opens
//! a page that says so.
//!
//! Discord keeps the names of these channels to itself: it sends `___hidden___` and marks the
//! channel obfuscated, and only its id, type, position and category are real. So they are listed
//! as "No Access". Nothing here asks for what is in them.
//!
//! The host finds, draws and opens them; which are shown and what the page says is decided here
//! ([`HiddenChannels::shows`], [`Channel`]).

use crate::core::{Category, Ctx, HiddenChannels, HiddenFilter, Opt, OptKind, Plugin};

/// Discord's mark on a channel whose name and settings it keeps to itself.
pub const OBFUSCATED: u64 = 1 << 17;
const REQUIRE_TAG: u64 = 1 << 4;
const SPOILER: u64 = 1 << 21;
pub const VIEW: u64 = 1 << 10;
pub const CONNECT: u64 = 1 << 20;

/// Vencord's red card above the settings.
pub const LIMITED: (&str, &[&str]) = ("Limited Functionality", &[
    "Discord patched most of this plugin's functionality. Hidden channels now show up as \"No Access\" instead, and seeing things like the name, topic, or people with access is no longer possible.",
    "There is nothing we can do to fix this. However, you can still know that channels exist and see who's connected to private voice channels.",
]);
/// The tooltip of the eye.
pub const EYE_TIP: &str = "Hidden Channel";
/// Vencord's lock and eye, in a 24 × 24 box.
pub const LOCK: &str = "M17 11V7C17 4.243 14.756 2 12 2C9.242 2 7 4.243 7 7V11C5.897 11 5 11.896 5 13V20C5 21.103 5.897 22 7 22H17C18.103 22 19 21.103 19 20V13C19 11.896 18.103 11 17 11ZM12 18C11.172 18 10.5 17.328 10.5 16.5C10.5 15.672 11.172 15 12 15C12.828 15 13.5 15.672 13.5 16.5C13.5 17.328 12.828 18 12 18ZM15 11H9V7C9 5.346 10.346 4 12 4C13.654 4 15 5.346 15 7V11Z";
pub const EYE: &str = "m19.8 22.6-4.2-4.15q-.875.275-1.762.413Q12.95 19 12 19q-3.775 0-6.725-2.087Q2.325 14.825 1 11.5q.525-1.325 1.325-2.463Q3.125 7.9 4.15 7L1.4 4.2l1.4-1.4 18.4 18.4ZM12 16q.275 0 .512-.025.238-.025.513-.1l-5.4-5.4q-.075.275-.1.513-.025.237-.025.512 0 1.875 1.312 3.188Q10.125 16 12 16Zm7.3.45-3.175-3.15q.175-.425.275-.862.1-.438.1-.938 0-1.875-1.312-3.188Q13.875 7 12 7q-.5 0-.938.1-.437.1-.862.3L7.65 4.85q1.025-.425 2.1-.638Q10.825 4 12 4q3.775 0 6.725 2.087Q21.675 8.175 23 11.5q-.575 1.475-1.512 2.738Q20.55 15.5 19.3 16.45Zm-4.625-4.6-3-3q.7-.125 1.288.112.587.238 1.012.688.425.45.613 1.038.187.587.087 1.162Z";

/// Whether people can talk in a channel of this type (voice, stage).
pub fn is_voice(kind: u8) -> bool { matches!(kind, 2 | 13) }

/// Whether a server's channel of this type can be opened and hidden: not a category, DM, thread
/// or lobby.
pub fn can_hide(kind: u8) -> bool { matches!(kind, 0 | 2 | 5 | 6 | 13 | 14 | 15 | 16) }

/// Why the page is shown in place of a channel, if it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed { /** It can't be viewed. */ Hidden, /** A voice channel that can be viewed, not joined. */ Locked }

/// What `permissions` in a channel of this type say. `connected`: the user is in this voice
/// channel (someone moved them there), so the call is shown.
pub fn closed(kind: u8, permissions: u64, connected: bool) -> Option<Closed> {
    if connected || !can_hide(kind) { return None; }
    if permissions & VIEW == 0 { return Some(Closed::Hidden); }
    (is_voice(kind) && permissions & CONNECT == 0).then_some(Closed::Locked)
}

impl HiddenChannels {
    /// Whether a hidden channel of this type, with `users` in it, is listed. A category (4) with
    /// something listed in it always is; this is about one without.
    pub fn shows(&self, kind: u8, users: usize) -> bool {
        match self.filter {
            HiddenFilter::All => can_hide(kind) || kind == 4,
            HiddenFilter::Voice => is_voice(kind),
            HiddenFilter::VoiceWithUsers => is_voice(kind) && users > 0,
        }
    }
}

/// The category a channel is in, as far as Discord says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Parent { None, Hidden, Named(String) }

/// A channel as Discord has it. What is `None` isn't known and is left out of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub id: u64,
    pub kind: u8,
    pub flags: u64,
    pub name: String,
    pub topic: String,
    pub parent: Parent,
    pub nsfw: bool,
    pub slowmode: Option<u64>,
    pub bitrate: Option<u64>,
    pub user_limit: Option<u64>,
    /// Slowmode in a forum's posts, and after how many minutes threads or posts are hidden.
    pub post_slowmode: Option<u64>,
    pub archive_after: Option<u64>,
    pub layout: Option<u64>,
    pub sort_order: Option<u64>,
    pub video_quality: Option<u64>,
    /** `None`: Discord picks it. */ pub region: Option<String>,
}

/// One entry under "Details".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detail { Text(&'static str, String), /** Milliseconds since 1970; the host writes the date. */ Date(&'static str, u64) }

impl Channel {
    fn obfuscated(&self) -> bool { self.flags & OBFUSCATED != 0 }

    fn type_name(&self) -> &'static str {
        match self.kind { 0 => "text", 2 => "voice", 5 => "announcement", 13 => "stage", 15 => "forum", 16 => "media", _ => "unknown" }
    }

    pub fn title(&self, why: Closed) -> String {
        if !self.obfuscated() { return self.name.clone(); }
        format!("{} {} channel", if why == Closed::Hidden { "Hidden" } else { "Locked" }, self.type_name())
    }

    pub fn description(&self, why: Closed) -> String {
        match (self.obfuscated(), why) {
            (true, Closed::Hidden) => "You don't have access, so Discord hides its name and contents.".into(),
            (true, Closed::Locked) => "You don't have permission to connect to this channel.".into(),
            (false, Closed::Hidden) => format!("You don't have access to this {} channel.", self.type_name()),
            (false, Closed::Locked) => format!("You don't have permission to connect to this {} channel.", self.type_name()),
        }
    }

    /// The topic, if Discord sent a real one.
    pub fn shown_topic(&self) -> Option<&str> { (!self.obfuscated() && !self.topic.is_empty()).then_some(self.topic.as_str()) }

    pub fn tags(&self) -> Vec<&'static str> {
        if self.obfuscated() { return vec![]; }
        [(self.nsfw, "Age-restricted"), (self.flags & SPOILER != 0, "Spoiler"), (self.flags & REQUIRE_TAG != 0, "Posts require a tag")]
            .into_iter().filter_map(|(on, tag)| on.then_some(tag)).collect()
    }

    pub fn details(&self) -> Vec<Detail> {
        let mut all = vec![
            Detail::Text("Category", match &self.parent { Parent::None => "None".into(), Parent::Hidden => "Hidden Category Name".into(), Parent::Named(n) => n.clone() }),
            Detail::Date("Created", super::message_latency::snowflake_ms(self.id)),
        ];
        // The rest of an obfuscated channel may be made up.
        if self.obfuscated() { return all; }
        let forum = matches!(self.kind, 15 | 16);
        let slow = |s: u64| if s == 0 { "Off".into() } else { duration(s) };
        if self.kind != 5 && let Some(s) = self.slowmode {
            all.push(Detail::Text(if forum { "Post slowmode" } else { "Slowmode" }, slow(s)));
        }
        if forum { all.push(Detail::Text("Slowmode in posts", slow(self.post_slowmode.unwrap_or(0)))); }
        if forum || matches!(self.kind, 0 | 5) {
            // Discord's own fallback is three days.
            all.push(Detail::Text(if forum { "Hides inactive posts after" } else { "Hides inactive threads after" }, duration(self.archive_after.unwrap_or(4320) * 60)));
        }
        if self.kind == 15 { all.push(Detail::Text("Default layout", match self.layout { Some(1) => "List", Some(2) => "Gallery", _ => "Not set" }.into())); }
        if forum { all.push(Detail::Text("Default sort order", if self.sort_order == Some(1) { "Creation date" } else { "Latest activity" }.into())); }
        if is_voice(self.kind) {
            if let Some(b) = self.bitrate {
                // A stage never has more, whatever is stored.
                let b = if self.kind == 13 { b.min(64_000) } else { b };
                all.push(Detail::Text("Bitrate", format!("{} kbps", (b + 500) / 1000)));
            }
            if let Some(n) = self.user_limit { all.push(Detail::Text("User limit", if n > 0 { format!("{n} users") } else { "Unlimited".into() })); }
            all.push(Detail::Text("Video quality", if self.video_quality == Some(2) { "720p" } else { "Auto" }.into()));
            // Stages have no region setting.
            if self.kind == 2 { all.push(Detail::Text("Region", self.region.clone().unwrap_or_else(|| "Automatic".into()))); }
        }
        all
    }
}

/// "Connected - 3": the heading above the people in a voice channel.
pub fn connected(users: usize) -> String { if users == 0 { "Connected".into() } else { format!("Connected - {users}") } }
pub const NOBODY: &str = "Nobody is connected right now.";

/// Seconds in words, as Vencord writes them: "1 hour, 0 minutes and 10 seconds".
fn duration(seconds: u64) -> String {
    let all = [(seconds / 86_400, "day"), (seconds / 3600 % 24, "hour"), (seconds / 60 % 60, "minute"), (seconds % 60, "second")];
    let (Some(first), Some(last)) = (all.iter().position(|p| p.0 > 0), all.iter().rposition(|p| p.0 > 0)) else { return "0 seconds".into() };
    let parts: Vec<String> = all[first..=last].iter().map(|(n, unit)| format!("{n} {unit}{}", if *n == 1 { "" } else { "s" })).collect();
    match parts.split_last() {
        Some((last, first)) if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        _ => parts.concat(),
    }
}

pub struct ShowHiddenChannels;

impl Plugin for ShowHiddenChannels {
    fn name(&self) -> &'static str { "ShowHiddenChannels" }
    fn description(&self) -> &'static str { "Shows hidden channels. Discord heavily limited this functionality. More info in the plugin settings." }
    fn vencord(&self) -> Option<&'static str> { Some("showHiddenChannels") }
    fn category(&self) -> Category { Category::Utility }
    fn options(&self) -> Vec<Opt> {
        vec![
            Opt { key: "channelFilter", title: "Channel Filter", description: "Which hidden channels to show. Other hidden channels only show their name and topic if Discord didn't hide them, but in voice channels you can still see who's connected.", kind: OptKind::Select {
                options: &[("all", "All hidden channels"), ("voice", "Only voice and stage channels"), ("voiceUsers", "Only voice and stage channels with users connected")], default: "all" } },
            Opt { key: "showMode", title: "Show Mode", description: "The mode used to display hidden channels.", kind: OptKind::Select {
                options: &[("lock", "Plain style with Lock Icon instead"), ("eye", "Muted style with hidden eye icon on the right")], default: "lock" } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let show = HiddenChannels {
            filter: match ctx.config.str("channelFilter") { "voice" => HiddenFilter::Voice, "voiceUsers" => HiddenFilter::VoiceWithUsers, _ => HiddenFilter::All },
            muted_with_eye: ctx.config.str("showMode") == "eye",
        };
        ctx.hidden_channels(show)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};
    use serde_json::json;

    fn channel(kind: u8, flags: u64) -> Channel {
        Channel { id: 0, kind, flags, name: "name".into(), topic: "topic".into(), parent: Parent::None, nsfw: true, slowmode: Some(0), bitrate: Some(96_000), user_limit: Some(0),
            post_slowmode: None, archive_after: None, layout: Some(2), sort_order: Some(1), video_quality: Some(2), region: Some("rotterdam".into()) }
    }

    #[test]
    fn what_can_be_viewed_stays_discords() {
        assert_eq!(closed(0, VIEW, false), None);
        assert_eq!(closed(0, 0, false), Some(Closed::Hidden));
        assert_eq!(closed(2, VIEW, false), Some(Closed::Locked));
        assert_eq!(closed(2, VIEW | CONNECT, false), None);
        assert_eq!(closed(2, CONNECT, false), Some(Closed::Hidden));
        assert_eq!(closed(13, 0, true), None, "moved into it: the call shows");
        for dm_thread_or_category in [1, 3, 4, 10, 11, 12, 17] { assert_eq!(closed(dm_thread_or_category, 0, false), None); }
    }

    #[test]
    fn the_filter_decides_what_is_listed() {
        let shown = |filter| [(0, 0), (15, 0), (2, 0), (2, 1), (13, 2), (4, 0)].map(|(kind, users)| HiddenChannels { filter, muted_with_eye: false }.shows(kind, users));
        assert_eq!(shown(HiddenFilter::All), [true; 6]);
        assert_eq!(shown(HiddenFilter::Voice), [false, false, true, true, true, false]);
        assert_eq!(shown(HiddenFilter::VoiceWithUsers), [false, false, false, true, true, false]);
    }

    #[test]
    fn an_obfuscated_channel_says_only_what_is_real() {
        let c = channel(2, OBFUSCATED | SPOILER);
        assert_eq!(c.title(Closed::Hidden), "Hidden voice channel");
        assert_eq!(c.title(Closed::Locked), "Locked voice channel");
        assert_eq!((c.shown_topic(), c.tags()), (None, vec![]));
        assert_eq!(c.details(), [Detail::Text("Category", "None".into()), Detail::Date("Created", 1_420_070_400_000)]);
        assert_eq!(Channel { parent: Parent::Hidden, ..c }.details()[0], Detail::Text("Category", "Hidden Category Name".into()));
    }

    #[test]
    fn a_channel_with_a_name_shows_its_settings() {
        let c = channel(13, 0);
        assert_eq!((c.title(Closed::Locked), c.shown_topic(), c.tags()), ("name".into(), Some("topic"), vec!["Age-restricted"]));
        assert_eq!(c.description(Closed::Locked), "You don't have permission to connect to this stage channel.");
        let text = |c: &Channel| c.details().into_iter().skip(2).map(|d| match d { Detail::Text(k, v) => format!("{k}: {v}"), Detail::Date(..) => unreachable!() }).collect::<Vec<_>>();
        assert_eq!(text(&c), ["Slowmode: Off", "Bitrate: 64 kbps", "User limit: Unlimited", "Video quality: 720p"]);
        assert_eq!(text(&channel(2, 0))[1..], ["Bitrate: 96 kbps", "User limit: Unlimited", "Video quality: 720p", "Region: rotterdam"]);
        assert_eq!(text(&Channel { slowmode: Some(3910), ..channel(15, 0) }), ["Post slowmode: 1 hour, 5 minutes and 10 seconds", "Slowmode in posts: Off", "Hides inactive posts after: 3 days", "Default layout: Gallery", "Default sort order: Creation date"]);
        assert_eq!([0, 1, 300, 3610, 21_600].map(duration), ["0 seconds", "1 second", "5 minutes", "1 hour, 0 minutes and 10 seconds", "6 hours"]);
        assert_eq!(text(&Channel { archive_after: Some(60), ..channel(5, 0) }), ["Hides inactive threads after: 1 hour"], "announcement channels have no slowmode");
    }

    #[test]
    fn the_settings_reach_the_host_and_off_leaves_nothing() {
        // The only plugin there is: it needs no other.
        let mut rt = Runtime::new(vec![Box::new(ShowHiddenChannels)]);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "ShowHiddenChannels", true);
        let now = |h: &FakeHost| h.hidden_channels.values().copied().collect::<Vec<_>>();
        assert_eq!(now(&host), [HiddenChannels { filter: HiddenFilter::All, muted_with_eye: false }], "Vencord's defaults");
        for (key, value) in [("channelFilter", json!("voiceUsers")), ("showMode", json!("eye"))] { rt.set_option(&mut host, "ShowHiddenChannels", key, value); }
        assert_eq!(now(&host), [HiddenChannels { filter: HiddenFilter::VoiceWithUsers, muted_with_eye: true }]);
        rt.set_enabled(&mut host, "ShowHiddenChannels", false);
        assert!(host.hidden_channels.is_empty() && host.live.is_empty());
    }
}
