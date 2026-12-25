//! Vinny's plugin runtime. It doesn't depend on Sunbird: everything it needs from
//! the client goes through [`Host`], so `cargo test` runs it natively.
//!
//! Plugins register hooks through [`Ctx`] while starting. The runtime owns every
//! handle a plugin gets and releases them all when the plugin stops, so plugins
//! can't leak hooks, decorations or commands.

use std::collections::HashMap;
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level { Debug, Info, Warn, Error }

/// Where a decoration is drawn. Names come from Sunbird's own plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// The id a decoration draws for depends on the slot: a user (MemberName,
/// AuthorName), a channel (ChannelEnd), a server (ServerTooltip) or a message
/// (MessageHeader).
pub enum Slot { MemberName, AuthorName, ChannelEnd, ServerTooltip, MessageHeader }

impl Slot {
    pub fn as_str(self) -> &'static str {
        match self {
            Slot::MemberName => "member-name",
            Slot::AuthorName => "author-name",
            Slot::ChannelEnd => "channel-end",
            Slot::ServerTooltip => "server-tooltip",
            Slot::MessageHeader => "message-header",
        }
    }
}

/// Text drawn next to a name. Colors are 0xAARRGGBB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoration { pub text: String, pub color: Option<u32> }

/// Whose pictures stand in a reaction, and when ([`Host::reaction_faces`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReactionFaces {
    /// A click on a picture opens that person's profile (else it reacts, as beside it).
    pub clickable: bool,
    /// Only on messages with at most this many different reactions.
    pub reactions: usize,
    /// Only on reactions at most this many people chose (0: always).
    pub reactors: usize,
    /// Not in channels you can't write in.
    pub writable_only: bool,
    /// Without the people you've blocked, who aren't counted in "+5" either.
    pub without_blocked: bool,
}

/// What a plugin can have above the server list ([`Host::server_list`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServerListItem {
    /// "Read All": marks every server as read.
    ReadAll,
    /// "14 online" and "37 servers".
    Counts { friends: bool, servers: bool },
}

/// Outgoing requests a plugin can intercept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// POST /channels/{id}/typing
    Typing,
    /// POST /channels/{id}/messages
    SendMessage,
    /// GET /users/{id}/profile
    UserProfile,
    /// GET /channels/{id}/messages (history)
    ChannelMessages,
    /// GET /gifs/... (the GIF picker)
    Gifs,
}

/// Replaces a response with one built from another URL, for [`Plugin::swap_response`].
#[derive(Clone)]
pub struct Swap { pub url: String, pub map: std::rc::Rc<dyn Fn(&str) -> Option<Value>> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuTarget { User, Channel, Guild }

/// Where a context-menu item (see [`Ctx::menu_item`]) is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MenuKind { #[default] Message, Channel, User, GroupDm, Guild }

/// What was right-clicked, for [`Plugin::menu_item_visible`] and [`Plugin::on_menu_item`].
/// Only the ids the host knows are set. (The names `MenuTarget` and `on_menu`
/// already belong to the older user/channel/guild menu actions.)
#[derive(Clone, Default, PartialEq)]
pub struct MenuSubject {
    pub kind: MenuKind,
    pub message_id: Option<u64>,
    pub channel_id: Option<u64>,
    pub guild_id: Option<u64>,
    pub user_id: Option<u64>,
    /// The signed-in account whose window the menu is in (the account on
    /// screen), if the host knows it: with several accounts signed in, each
    /// sees the same message through its own client.
    pub me: Option<u64>,
    /// A message's own text as Discord has it now, for plugins that asked
    /// ([`Ctx::message_text`]); read again for a click. `None`: nobody asked,
    /// Discord hasn't the message loaded, or it has no text. Never logged (D15).
    pub text: Option<String>,
}

impl std::fmt::Debug for MenuSubject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "MenuSubject({:?}, text: {})", self.kind, self.text.is_some()) }
}

/// An icon for a context-menu item: Discord's own, or `Translate`, Vencord's
/// (drawn by Vinny if Discord has none like it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuIcon { Clock, Trash, Eye, Translate, OpenExternal }

/// An item at the end of every user's and every server's menus, a profile's menus and the
/// server header's dropdown too ([`Ctx::menu_opener`]). It opens something the host draws, so
/// its click never comes to the plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuOpener { Reviews }

impl MenuOpener {
    pub const ALL: [MenuOpener; 1] = [MenuOpener::Reviews];
    /// Its element id in Discord's menus.
    pub fn id(self) -> &'static str { match self { MenuOpener::Reviews => "vinny-view-reviews" } }
    pub fn label(self) -> &'static str { match self { MenuOpener::Reviews => "View Reviews" } }
    pub fn icon(self) -> MenuIcon { match self { MenuOpener::Reviews => MenuIcon::OpenExternal } }
}

/// How a context-menu item looks: `danger` is Discord's red (as its Delete Message).
/// `after`: the id of Discord's item it goes right after, in that item's group
/// (Vencord's `findGroupChildrenByChildId`); if that item isn't there, neither is
/// this one. `None`: the usual place for plugins' items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuStyle { pub danger: bool, pub icon: Option<MenuIcon>, pub after: Option<&'static str> }

/// A registered context-menu item, as the host lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem { pub plugin: &'static str, pub tag: u32, pub label: &'static str, pub style: MenuStyle }

/// What running plugins do to a context menu that is opening: the items they
/// add (visible ones, in plugin order) and the ids of Discord's own items they
/// take out (Discord's element ids, such as "delete" or "reply").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuPlan { pub items: Vec<MenuItem>, pub hide: Vec<&'static str> }

/// An icon for a message hover-toolbar button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverIcon { History, Translate, Raw }

/// A message hover-toolbar button a running plugin shows (Vencord's
/// `messagePopoverButton`): `label` is its tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverButton { pub plugin: &'static str, pub tag: u32, pub label: &'static str, pub icon: HoverIcon }

/// For [`MenuPlan::hide`]: the row of quick-reaction emoji at the top of the
/// message menu, which Discord builds apart from the items and gives no id.
pub const QUICK_REACTIONS: &str = "quick-reactions";

/// What to do with outgoing message text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Keep,
    Drop,
    Replace(String),
    /// Send this text, and not the sticker that waits above the box ([`Clock::sticker`]):
    /// Vencord's `extra.stickers.length = 0`. Only for a sent message: an edit has no sticker.
    WithoutSticker(String),
    /// Send this text, not the sticker above the box, and that sticker made into a GIF as one
    /// more file ([`StickerGif`]): Vencord's animated-sticker branch (its `CloudUpload` of
    /// `{id}.gif` in `attachmentsToUpload`, with `extra.stickers.length = 0`). Only for a sent
    /// message with a sticker.
    WithStickerGif(String, StickerGif),
    /// Nothing is sent now: Vencord's `ConfirmModal` asks this [`Question`] first, as a listener
    /// that awaits one. Its confirm button sends the message again (or saves the edit again) when
    /// [`Question::resend`] says so, and this plugin then sees [`Clock::confirmed`] with its name;
    /// any other way of closing it sends nothing, and the box keeps its text.
    Ask(Question),
    /// Nothing is sent yet: a listener that awaits the web ([`Wait`]). The box keeps its text
    /// meanwhile. Once the answer is there the loader sends the message again, and in that run
    /// ([`Clock::answer`]) the text from the answer stands where this plugin waited; if the
    /// message changed in between, it waits again. Only for a sent message: for an edit, and
    /// where a message can't wait (a new thread's first), the text goes on as it was.
    Wait(Wait),
}

/// What a request to the web sends. Its `Debug` says only which kind it is: the message's text and
/// the user's own keys are never logged (D15).
#[derive(Clone, PartialEq, Eq)]
pub enum Body {
    /// `a=b&c=d`, encoded.
    Form(String),
    /// JSON, with one header that says who asks (name, value): the user's key or session.
    Json { json: String, secret: (&'static str, String) },
}
impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self { Body::Form(_) => "Form(..)", Body::Json { .. } => "Json(..)" })
    }
}

/// What the web's answer to a [`Wait`] means. Its `Debug` leaves the text out (D15).
#[derive(Clone, PartialEq, Eq)]
pub enum Read {
    /// The new text.
    Text(String),
    /// What to tell the user: nothing is sent, and the box keeps its text.
    Failed(String),
    /// Ask [`Wait::instead`], after telling the user this (if anything). Without one: a failure.
    Instead(Option<String>),
}

impl std::fmt::Debug for Read {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self { Read::Text(_) => "Text(..)", Read::Failed(_) => "Failed(..)", Read::Instead(_) => "Instead(..)" })
    }
}

/// What a [`Verdict::Wait`] makes of the web's answer: what its (status, body) means. Status 0:
/// there was no answer, and the body says why.
#[derive(Clone, Copy)]
pub struct Reading(pub fn(u16, &str) -> Read);
impl PartialEq for Reading { fn eq(&self, _: &Self) -> bool { true } }
impl Eq for Reading {}
impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Reading(..)") }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Wait {
    pub url: String,
    /// What is POSTed there (GET without one). Has the message's text in it: never logged, and
    /// neither is the address (D15).
    pub body: Option<Body>,
    /// What the answer means.
    pub read: Reading,
    /// What is asked when `read` says [`Read::Instead`]. Its answer counts as this one's.
    pub instead: Option<Box<Wait>>,
    /// Told the user as the wait starts.
    pub tell: Option<String>,
    /// The plugin's own settings that change (key, value) once the message was sent again, or
    /// wasn't: not before, as the plugin is asked again for the very same wait then.
    pub after: Vec<(&'static str, Value)>,
    /// The plugin that waits: the runtime fills it in.
    pub by: &'static str,
}
impl std::fmt::Debug for Wait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Wait({})", self.by) }
}

/// The text a [`Wait`] ended with, for the message sent again: it counts for the same plugin
/// asking for the same `url` and `body`.
#[derive(Clone, PartialEq, Eq)]
pub struct Answer { pub by: &'static str, pub url: String, pub body: Option<Body>, pub text: String }
impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Answer({})", self.by) }
}

/// Vencord's `ConfirmModal` (Discord's `Modal` with two actions): a title, a line under it, a
/// body, Cancel and a confirm button, and Discord's "Don't show again" box when it is tied to one
/// of the asking plugin's on/off settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question {
    pub title: &'static str,
    /// Under the title (Discord's `Modal` subtitle).
    pub subtitle: Option<&'static str>,
    /// The body (the modal's children).
    pub body: Option<&'static str>,
    pub confirm: &'static str,
    pub cancel: &'static str,
    /// Discord's red "critical-primary" confirm button; otherwise its blue primary one.
    pub critical: bool,
    /// Discord's `ModalCheckbox` ("Don't show again"), ticked while this on/off setting of the
    /// asking plugin is on. Ticking it sets the setting at once, whatever button closes the
    /// dialog after; the plugin must read it at each use ([`Plugin::live_option`]).
    pub dont_show_again: Option<&'static str>,
    /// Whether the confirm button sends the message again ("Send Anyway"), or only closes ("OK").
    pub resend: bool,
    /// The plugin that asks: the runtime fills it in.
    pub by: &'static str,
}

/// An animated (APNG) sticker to send as a GIF file of `size`×`size` pixels, made from its
/// picture at `https://media.discordapp.net/stickers/{id}.png?size={size}`, as Vencord's
/// `makeAnimatedStickerFile` makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickerGif { pub id: u64, pub size: u32 }

impl StickerGif {
    /// Vencord's `getStickerLink` for an APNG sticker, which it fetches and converts.
    pub fn url(&self) -> String { format!("https://media.discordapp.net/stickers/{}.png?size={}", self.id, self.size) }
    /// The file's name, Vencord's `${stickerId}.gif`.
    pub fn file_name(&self) -> String { format!("{}.gif", self.id) }
}

/// Text on its way out: a new message (Vencord's pre-send listeners) or the
/// saved text of an edit (its pre-edit listeners). A plugin asks for each on
/// its own: Vencord's TextReplace, for one, leaves edits alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outgoing { Send, Edit }

/// What to do with an intercepted request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestVerdict {
    Keep,
    Drop,
    NoReplyPing,
    /// New names for the request's uploads, in order (`None` keeps a name).
    RenameUploads(Vec<Option<String>>),
    /// Send without notifying anyone; `content` replaces the text if set.
    Silent { content: Option<String> },
}

/// An intercepted request, as a plugin sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RequestInfo {
    pub upload_names: Vec<String>,
    pub now_ms: u64,
    /// The message text being sent (SendMessage only).
    pub content: Option<String>,
}

/// Where something happened. No server means a DM, or that Vinny doesn't know it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place { pub channel: Option<u64>, pub guild: Option<u64> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpMethod { Get, Post, Put, Patch, Delete }

/// The result of a slash command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    None,
    /// Shown only to you.
    Reply(String),
    /// Sent as a message.
    Send(String),
    /// Call Discord's API as you, then turn the response (status, body) into an outcome.
    Request { method: HttpMethod, path: String, body: Option<String>, then: Then },
}

/// What to do with a response: (status, body) → outcome. Compares equal to any
/// other `Then`, so outcomes compare by the request alone (fn pointers can't be compared reliably).
#[derive(Clone, Copy)]
pub struct Then(pub fn(u16, &str) -> Outcome);

impl PartialEq for Then { fn eq(&self, _: &Self) -> bool { true } }
impl Eq for Then {}
impl std::fmt::Debug for Then {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Then(..)") }
}

/// How server folders behave ([`Host::folders`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Folders {
    /// The servers of open folders stand in a second sidebar, not in the server list.
    pub sidebar: bool,
    /// That sidebar slides open and closed.
    pub animate: bool,
    /// Going to a server in no folder (or a DM) closes all folders.
    pub close_all: bool,
    /// So does a click on the home button.
    pub close_all_home: bool,
    /// Opening a folder closes the others.
    pub close_others: bool,
    /// Going to a server closes its folder.
    pub close_own: bool,
    /// Going to a server opens its folder.
    pub force_open: bool,
    /// With the sidebar: an open folder looks closed in the server list.
    pub keep_icons: bool,
    /// With the sidebar: whether a folder's icon stands above its servers there.
    pub icon: FolderIcon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderIcon { Never, Always, /** With more than one folder open. */ Several }

impl Folders {
    /// Another server is on screen (or none: a DM), in `folder`. Which folders to open or close,
    /// `open` being the open ones. Vencord's `CHANNEL_SELECT`.
    pub fn server_changed(&self, open: &[u64], folder: Option<u64>) -> Vec<u64> {
        match folder {
            Some(f) => if open.contains(&f) { self.close_own } else { self.force_open }.then_some(f).into_iter().collect(),
            None if self.close_all => open.to_vec(),
            None => vec![],
        }
    }

    /// `folder` was opened or closed, and `open` are the open ones now. Which to close.
    /// Vencord's `TOGGLE_GUILD_FOLDER_EXPAND`, which doesn't ask whether it was opened.
    pub fn toggled(&self, folder: u64, open: &[u64]) -> Vec<u64> {
        if !self.close_others || open.len() < 2 { return vec![]; }
        open.iter().copied().filter(|&f| f != folder).collect()
    }

    /// Whether the sidebar shows the icons of its folders, `open` of them.
    pub fn shows_icon(&self, open: usize) -> bool {
        match self.icon { FolderIcon::Never => false, FolderIcon::Always => true, FolderIcon::Several => open > 1 }
    }
}

/// How channels the user can't view are shown ([`Host::hidden_channels`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HiddenChannels {
    pub filter: HiddenFilter,
    /// Muted, with an eye at the right, instead of a lock in place of the channel's icon.
    pub muted_with_eye: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HiddenFilter { All, /** Voice and stage channels. */ Voice, /** Those with someone in them. */ VoiceWithUsers }

/// What clicks on messages do ([`Host::message_clicks`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessageClicks {
    /// A click while Backspace is held deletes.
    pub delete: bool,
    /// A double click on your own message edits it.
    pub edit: bool,
    /// A double click on someone else's replies to it.
    pub reply: bool,
    /// Double clicks only count with Ctrl or Shift held.
    pub modifier: bool,
}

/// The message a click was on. What the host couldn't find out is false, except where false would
/// allow more: then there is no `ClickedMessage` at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClickedMessage {
    pub id: u64,
    pub channel: u64,
    pub guild: Option<u64>,
    pub mine: bool,
    /// Made by an app you installed for yourself and used.
    pub my_app: bool,
    /// Discord has it: not on its way, not failed.
    pub sent: bool,
    /// Open for editing now.
    pub editing: bool,
    /// Deleted, and kept by MessageLogger.
    pub deleted: bool,
    /// Its type can be replied to, and it isn't one only you see.
    pub replyable: bool,
    /// You have Send Messages there.
    pub can_send: bool,
    /// You have Manage Messages there.
    pub can_manage: bool,
}

/// A click on a message, and what was held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessageClick {
    /// Clicks in a row on the same spot.
    pub count: u32,
    pub backspace: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub message: ClickedMessage,
}

/// What to do with a clicked message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickAction {
    Edit,
    Reply { mention: bool },
    /// Without asking first.
    Delete,
    /// A delete MessageLogger kept: gone for good, here only.
    Forget,
}

impl MessageClicks {
    /// Vencord's `onMessageClick`, step by step, but a double click deletes once.
    pub fn decide(&self, c: &MessageClick) -> Option<ClickAction> {
        let m = &c.message;
        if c.backspace {
            // One delete per click series: a double click's second click could land on the
            // message that moved up into the deleted one's place. Vencord deletes that too.
            if !self.delete || c.count > 1 || !(m.mine || m.can_manage || m.my_app) { return None; }
            return Some(if m.deleted { ClickAction::Forget } else { ClickAction::Delete });
        }
        if c.count < 2 || (self.modifier && !c.ctrl && !c.shift) { return None; }
        if (m.guild.is_some() && !m.can_send) || m.deleted { return None; }
        if m.mine { return (self.edit && !m.editing && m.sent).then_some(ClickAction::Edit); }
        (self.reply && m.replyable).then_some(ClickAction::Reply { mention: !c.shift || self.modifier })
    }
}

/// The time, and the user's UTC offset (in minutes) at any moment, for send hooks.
pub struct Clock<'a> {
    pub now_ms: u64,
    pub offset_min: &'a dyn Fn(u64) -> Option<i32>,
    /// Where the message is being sent.
    pub place: Place,
    /// What Discord knows about the custom emoji in the text, for plugins that
    /// asked ([`Ctx::emoji_facts`]). `None`: nothing is known, so change nothing.
    pub emoji: Option<&'a EmojiFacts>,
    /// What Discord knows about the sticker that waits above the box, sent with
    /// the text, for plugins that asked ([`Ctx::sticker_bypass`]). `None`: there
    /// is none, or nothing is known.
    pub sticker: Option<&'a StickerFacts>,
    /// The plugin whose [`Verdict::Ask`] the user confirmed: this is the message being sent (or
    /// the edit being saved) again because of it. `None` the first time.
    pub confirmed: Option<&'static str>,
    /// What a [`Verdict::Wait`] ended with, for the message sent again because of it. The
    /// runtime uses it; plugins needn't look.
    pub answer: Option<&'a Answer>,
    /// This text can't wait (a new thread's first message, or links Vinny itself sends): a
    /// [`Verdict::Wait`] is passed over, and the other plugins still change the text.
    pub cant_wait: bool,
}

/// What Discord itself knows about the custom emoji in outgoing text, and about
/// you in the channel it goes to, at that moment. Facts only: what they mean is
/// the plugin's to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiFacts {
    /// You have Nitro of any kind.
    pub nitro: bool,
    /// The server the text goes to. `None` is a DM or a group, and only that.
    pub server: Option<u64>,
    /// You may use other servers' emoji in this channel.
    pub external: bool,
    /// Links you send in this channel get a preview.
    pub embed: bool,
    /// The text's custom emoji, as far as Discord has them.
    pub emojis: Vec<EmojiFact>,
}

/// One custom emoji, as Discord has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmojiFact {
    pub id: u64,
    pub server: u64,
    pub name: String,
    pub animated: bool,
    pub available: bool,
    /// Managed by an integration (Twitch).
    pub managed: bool,
    /// You have one of the roles the emoji is limited to.
    pub my_role: bool,
    /// It comes with a role subscription you don't have.
    pub no_subscription: bool,
}

impl EmojiFacts {
    pub fn emoji(&self, id: u64) -> Option<&EmojiFact> { self.emojis.iter().find(|e| e.id == id) }
}

/// What Discord itself knows about the sticker an outgoing message carries, and about you in the
/// channel it goes to, at that moment. Facts only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StickerFacts {
    /// Discord's `premium_type`: 0 none, 1 Nitro Classic, 2 Nitro, 3 Nitro Basic.
    pub premium: u8,
    /// The server the message goes to. `None` is a DM or a group, and only that.
    pub server: Option<u64>,
    /// You may use other servers' stickers in this channel (always, in a DM or group).
    pub external: bool,
    /// Links you send in this channel get a preview (always, in a DM or group).
    pub embed: bool,
    /// You may attach files in this channel (always, in a DM or group).
    pub attach: bool,
    /// The message's (first) sticker.
    pub sticker: StickerFact,
}

/// One sticker, as Discord has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StickerFact {
    pub id: u64,
    pub name: String,
    /// Discord's `format_type`: 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
    pub format: u8,
    /// A server sticker the server can't offer now (it lost its boost level) is not.
    pub available: bool,
    /// One of Discord's own (a pack sticker, free for everyone).
    pub standard: bool,
    /// The server it belongs to, for a server sticker.
    pub server: Option<u64>,
}

impl Clock<'_> {
    /// A fixed clock: `now_ms` in a zone `offset_min` from UTC (for tests).
    pub fn fixed(now_ms: u64, offset_min: &'static (dyn Fn(u64) -> Option<i32> + 'static)) -> Clock<'static> { Clock { now_ms, offset_min, place: Place::default(), emoji: None, sticker: None, confirmed: None, answer: None, cant_wait: false } }
}

/// What a plugin does with an intercepted gateway event (before Discord sees it).
///
/// Vinny can change an event or turn it into one other event. It can't take an
/// event out of Discord's batch or put another one in:
/// - `Drop` with exactly one event in `enqueue`: that one takes its place.
/// - `Drop` with none, or with several: not possible. The event goes ahead as it
///   was; `enqueue` and `later` are skipped.
/// - `Keep` or `Replace` with anything in `enqueue`: those are skipped.
///
/// Each of these is logged. To hand Discord a MESSAGE_UPDATE of its own
/// afterwards, a plugin puts an [`Effect::Enqueue`] in `later`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rewrite {
    pub verdict: RewriteVerdict,
    /// With `Drop`: the one event that takes this one's place, (event name, data).
    pub enqueue: Vec<(String, Value)>,
    /// What to do once Discord's thread has its answer (looks, fetches, Enqueue...).
    /// If the answer came too late, the event went ahead unchanged: then what comes
    /// with `Drop` or `Replace` isn't done, what comes with `Keep` is.
    pub later: Vec<Effect>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum RewriteVerdict {
    #[default]
    Keep,
    /// Not this event but the one in [`Rewrite::enqueue`] (see there: Vinny can't
    /// leave an event out).
    Drop,
    /// Replace the event's data.
    Replace(Value),
}

impl Rewrite {
    pub fn keep() -> Self { Self::default() }
    pub fn drop() -> Self { Self { verdict: RewriteVerdict::Drop, ..Self::default() } }
    pub fn replace(v: Value) -> Self { Self { verdict: RewriteVerdict::Replace(v), ..Self::default() } }
}

/// What to do with a request's (status, body), for [`Effect::Request`].
#[derive(Clone)]
pub struct ThenFx(pub std::rc::Rc<dyn Fn(u16, &str) -> Vec<Effect>>);

impl ThenFx {
    pub fn new(f: impl Fn(u16, &str) -> Vec<Effect> + 'static) -> Self { Self(std::rc::Rc::new(f)) }
}

impl PartialEq for ThenFx { fn eq(&self, _: &Self) -> bool { true } }
impl Eq for ThenFx {}
impl std::fmt::Debug for ThenFx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("ThenFx(..)") }
}

/// What to do with SQL rows (each cell as JSON: null, number or string), for [`Effect::Sql`].
#[derive(Clone)]
pub struct RowsFx(pub std::rc::Rc<dyn Fn(Vec<Vec<Value>>) -> Vec<Effect>>);

impl RowsFx {
    pub fn new(f: impl Fn(Vec<Vec<Value>>) -> Vec<Effect> + 'static) -> Self { Self(std::rc::Rc::new(f)) }
}
impl PartialEq for RowsFx { fn eq(&self, _: &Self) -> bool { true } }
impl Eq for RowsFx {}
impl std::fmt::Debug for RowsFx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("RowsFx(..)") }
}

/// A small piece of UI a plugin mounts into one of Discord's slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Widget {
    Text(String),
    Muted(String),
    /// Pressing it calls [`Plugin::on_widget`] with `tag` (the plugin's local tag;
    /// Vinny makes it global before it reaches Sunbird).
    Button { tag: u32, label: String, active: bool },
    Image { url: String, width: u32, height: u32 },
    Row(Vec<Widget>),
    Column(Vec<Widget>),
}

impl Widget {
    /// Turns local button tags into global ones for the plugin whose tags start at `base`.
    pub fn globalize(self, base: u32) -> Widget {
        match self {
            Widget::Button { tag, label, active } => Widget::Button { tag: base | (tag & 0xffff), label, active },
            Widget::Row(c) => Widget::Row(c.into_iter().map(|w| w.globalize(base)).collect()),
            Widget::Column(c) => Widget::Column(c.into_iter().map(|w| w.globalize(base)).collect()),
            w => w,
        }
    }
}

/// The user panel (above your account controls), e.g. a call timer.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
    /// (tag, label, active): pressing calls [`Plugin::on_widget`].
    pub buttons: Vec<(u16, String, bool)>,
    /// Redraw every second while shown (timers).
    pub ticking: bool,
}

/// Pads a snowflake the way Discord's local cache keys it.
pub fn cache_key(id: u64) -> String { format!("{id:020}") }

/// Something a handler wants the client to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Copy(String),
    Toast(String),
    InsertComposer(String),
    OpenUrl(String),
    /// Display for the given duration, or until clicked or dismissed for `None`.
    /// `about`: the signed-in account it is about and that account's name; with
    /// another account on screen (or the one on screen not known yet), the
    /// title says which.
    Notify { title: String, body: Option<String>, timeout: Option<std::time::Duration>, about: Option<(u64, String)> },
    /// GETs an outside https URL (Sunbird asks the user for the http permission
    /// once), then applies `then(status, body)`.
    Fetch { url: String, then: ThenFx },
    /// The same with something POSTed, for text too long or too private for an address.
    /// `by` is the plugin that asks (the runtime sets it): once it stopped, nothing is made of
    /// the answer.
    Post { by: &'static str, url: String, body: Body, then: ThenFx },
    /// Queries Discord's local cache (read-only SQLite), then applies `then(rows)`.
    /// Rows are empty if the query fails.
    Sql { query: String, args: Vec<String>, then: RowsFx },
    /// Redraws every mounted widget and panel.
    Refresh,
    /// Changes one of the emitting plugin's own settings (from a widget button).
    /// `by`: that plugin (the runtime sets it).
    SetOwnOption { by: &'static str, key: &'static str, value: Value },
    /// Opens a page showing an image (e.g. a stream preview).
    ShowImage { title: String, url: String },
    /// Opens a page of syntax-highlighted code blocks: (language, code).
    ShowCode { title: String, blocks: Vec<(String, String)> },
    /// Runs `then` after `ms` milliseconds (e.g. to redraw when something expires).
    Delay { ms: u32, then: Vec<Effect> },
    /// Hands Discord a gateway event (e.g. a MESSAGE_UPDATE with new embeds), in
    /// `account`'s client (the one on screen, if none).
    Enqueue { account: Option<u64>, event: String, data: Value },
    /// Redraws decorations for one user, or for everyone.
    Redraw(Option<u64>),
    /// Calls Discord's API as the user, then applies `then(status, body)`.
    Request { method: HttpMethod, path: String, body: Option<String>, then: ThenFx },
    /// How a message is drawn (MessageLogger): `deleted` = kept after a delete
    /// (Vencord's `message.deleted`: Up arrow passes over it), `plain` = its red
    /// turned off by "Toggle Deleted Highlight" (Vencord's class taken off: red
    /// and hidden toolbar buttons go, it stays deleted), and its earlier texts,
    /// oldest first. Not deleted with no earlier texts: drawn as Discord would.
    /// `account`: the signed-in account it is drawn for (the `me` its event or
    /// menu came with); none if not known, drawn for any.
    /// `gone`: ids of its attachments marked deleted (Vencord's
    /// `attachment.deleted`): every attachment of a kept delete, and those an
    /// edit took away (`logDeletedAttachments`). They are drawn gray until
    /// hovered, with or without the highlight.
    /// `gone_at`: where those are in the message's attachment list as Discord has
    /// it (Discord names an attachment's tile by its place, not its id).
    MessageLook { account: Option<u64>, id: u64, deleted: bool, plain: bool, edits: Vec<String>, gone: Vec<u64>, gone_at: Vec<u32> },
    /// Makes Discord forget a message locally (a deleted one MessageLogger
    /// kept), in `account`'s client (any, if none).
    DropMessage { account: Option<u64>, channel_id: u64, message_id: u64 },
    /// Vencord's `TranslationAccessory`: what is drawn under the message `id`, or taken away
    /// (`None`). Gone when its plugin stops, and when its Dismiss is clicked.
    Translation { id: u64, shown: Option<Translated> },
    /// Saves the plugin's own data (one JSON value, Vencord's DataStore), on
    /// this computer only, for [`Ctx::remembered`] at its next start. `plugin`
    /// is the plugin's name; the runtime sets it to the emitting plugin's.
    Remember { plugin: &'static str, value: Value },
}

/// A translation, as it is drawn under its message: `text` (Discord's markdown), then
/// "(translated from {from} - Dismiss)". Never logged (D15).
#[derive(Clone, PartialEq, Eq)]
pub struct Translated { pub text: String, pub from: String }
impl std::fmt::Debug for Translated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Translated(..)") }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind { Text, Integer, Number, Boolean, User, Channel, Role }

#[derive(Clone, Debug)]
pub struct Param { pub name: &'static str, pub description: &'static str, pub kind: ParamKind, pub required: bool }

/// A message, as a message action sees it.
#[derive(Clone, Debug, Default)]
pub struct MessageInfo {
    pub id: Option<u64>,
    pub channel: Option<u64>,
    pub guild: Option<u64>,
    pub author: Option<u64>,
    pub content: Option<String>,
    pub json: Option<String>,
}

/// A host registration (hook, decoration, command...). Dropping it on the host side undoes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Handle(pub u32);

/// What Vinny needs from the client. The real one wraps Sunbird (`sunbird.rs`).
pub trait Host {
    /// What `plugin` last saved with [`Effect::Remember`], if anything.
    fn remembered(&self, _plugin: &str) -> Option<Value> { None }
    fn require_requests(&self) -> Result<(), String>;
    /// Whether plugins can hand Discord an event of their own ([`Effect::Enqueue`]).
    fn require_events(&self) -> Result<(), String>;
    fn log(&self, level: Level, text: &str);
    fn now_ms(&self) -> u64;
    fn decorate(&mut self, tag: u32, slot: Slot, priority: i32) -> Result<Handle, String>;
    fn hook_send(&mut self, tag: u32) -> Result<Handle, String>;
    /// Text of an edit being saved goes to the plugin ([`Plugin::on_edit_at`]).
    fn hook_edit(&mut self, _tag: u32) -> Result<Handle, String> { Err("can't change edits here".into()) }
    /// Menus and hover-toolbar buttons on a message come with its text ([`MenuSubject::text`]).
    fn message_text(&mut self, _tag: u32) -> Result<Handle, String> { Err("can't read Discord's messages here".into()) }
    /// Translations can be drawn under messages ([`Effect::Translation`]).
    fn translations(&mut self, _tag: u32) -> Result<Handle, String> { Err("can't draw under messages here".into()) }
    /// Outgoing text with custom emoji comes with what Discord knows about them ([`Clock::emoji`]).
    fn emoji_facts(&mut self, _tag: u32) -> Result<Handle, String> { Err("can't ask Discord about emoji here".into()) }
    /// Discord's emoji checks as Vencord's FakeNitro patches them: role-subscription emoji count as
    /// yours wherever they are used; with `in_chat`, Discord's picker, autocomplete and `:name:` also
    /// offer emoji you can't use in chat (its emoji bypass), and the plugin sends them as links.
    fn unlock_emoji(&mut self, _tag: u32, _in_chat: bool) -> Result<Handle, String> { Err("can't change Discord's emoji picker here".into()) }
    /// Vencord's FakeNitro sticker bypass on Discord's side: its sticker picker offers stickers you
    /// can't send as if you could, and picking one puts it above the box; the message sent with it
    /// comes with what Discord knows about it ([`Clock::sticker`]), and the plugin may send it
    /// without the sticker ([`Verdict::WithoutSticker`]), or with it as a GIF file
    /// ([`Verdict::WithStickerGif`]) of `gif_size` pixels, which Vinny starts making when the
    /// sticker is picked.
    fn sticker_bypass(&mut self, _tag: u32, _gif_size: u32) -> Result<Handle, String> { Err("can't change Discord's stickers here".into()) }
    /// Vencord's FakeNitro "transform emojis/stickers": a message that is a link to an emoji's
    /// or sticker's picture is drawn as that emoji or sticker
    /// ([`crate::plugins::link_transform`]). Only the drawing changes, never the text.
    fn transform_links(&mut self, _tag: u32, _t: crate::plugins::link_transform::Transforms) -> Result<Handle, String> { Err("can't change how messages are drawn here".into()) }
    /// Folders in the server list show a plain folder icon in place of the small server icons
    /// while the handle is held (Vencord's PlainFolderIcon).
    fn plain_folders(&mut self, _tag: u32) -> Result<Handle, String> { Err("can't change Discord's server folders here".into()) }
    /// `item` above the server list while the handle is held. The host draws it, counts and
    /// marks as read: Discord knows all of that itself.
    fn server_list(&mut self, _tag: u32, _item: ServerListItem) -> Result<Handle, String> { Err("can't add to Discord's server list here".into()) }
    /// The pictures of the people who reacted, in each reaction, while the handle is held. The
    /// host asks Discord who they are.
    fn reaction_faces(&mut self, _tag: u32, _faces: ReactionFaces) -> Result<Handle, String> { Err("can't add to Discord's reactions here".into()) }
    /// Clicks on messages edit, reply and delete while the handle is held. The host decides by
    /// [`MessageClicks::decide`] and has Discord do it.
    fn message_clicks(&mut self, _tag: u32, _clicks: MessageClicks) -> Result<Handle, String> { Err("can't follow clicks on messages here".into()) }
    /// Server folders behave as `folders` says while the handle is held (Vencord's BetterFolders).
    fn folders(&mut self, _tag: u32, _folders: Folders) -> Result<Handle, String> { Err("can't change Discord's server folders here".into()) }
    /// Channels the user can't view stand in the channel list while the handle is held, and a
    /// click on one opens a page that says so (Vencord's ShowHiddenChannels). The host never
    /// asks Discord for what is in them.
    fn hidden_channels(&mut self, _tag: u32, _show: HiddenChannels) -> Result<Handle, String> { Err("can't change Discord's channel list here".into()) }
    /// DMs stand in the user's categories at the top of the DM list while the handle is held, and
    /// the menus of DMs pin them (Vencord's PinDMs). The host changes the categories as the user
    /// clicks and saves them as the plugin's settings.
    fn pin_dms(&mut self, _tag: u32, _pinned: crate::plugins::pin_dms::Pinned) -> Result<Handle, String> { Err("can't change Discord's DM list here".into()) }
    /// Reviews of users and servers on profiles, in menus and in a popup of their own while the
    /// handle is held (Vencord's ReviewDB). The host asks ReviewDB and draws all of it.
    fn reviews(&mut self, _tag: u32, _shown: crate::plugins::review_db::Shown) -> Result<Handle, String> { Err("can't show reviews here".into()) }
    /// `opener` stands in the menus of users and servers while the handle is held.
    fn menu_opener(&mut self, _tag: u32, _opener: MenuOpener) -> Result<Handle, String> { Err("can't add to Discord's menus here".into()) }
    /// Picks the quote on Discord's loading screen from these, until released.
    fn loading_quotes(&mut self, _tag: u32, _quotes: crate::plugins::loading_quotes::Quotes) -> Result<Handle, String> { Err("can't change Discord's loading screen here".into()) }
    fn intercept(&mut self, tag: u32, route: Route) -> Result<Handle, String>;
    /// A UI slot (e.g. "account-actions") Vinny fills with [`Plugin::widget`].
    fn mount(&mut self, tag: u32, slot: &str) -> Result<Handle, String>;
    /// The user panel, filled with [`Plugin::panel`].
    fn user_panel(&mut self, tag: u32) -> Result<Handle, String>;
    /// A section on user profiles, drawn like a decoration (with the profile's user).
    fn profile_section(&mut self, tag: u32, title: &str, priority: i32) -> Result<Handle, String>;
    /// Responses on `route` go to the plugin, which may rewrite them.
    fn intercept_responses(&mut self, tag: u32, route: Route) -> Result<Handle, String>;
    fn command(&mut self, tag: u32, name: &str, description: &str, params: &[Param]) -> Result<Handle, String>;
    fn menu_action(&mut self, tag: u32, target: MenuTarget, label: &str, children: &[&str]) -> Result<Handle, String>;
    fn message_action(&mut self, tag: u32, label: &str, children: &[&str]) -> Result<Handle, String>;
    /// Turns on one of Sunbird's built-in client tweaks (e.g. "no-f1").
    fn tweak(&mut self, id: &str) -> Result<Handle, String>;
    /// Gateway events named `event` (e.g. "SESSIONS_REPLACE") go to the plugin.
    fn subscribe(&mut self, tag: u32, event: &str) -> Result<Handle, String>;
    /// Gateway events named `event` go to the plugin *before* Discord handles them.
    fn rewrite(&mut self, tag: u32, event: &str) -> Result<Handle, String>;
    fn release(&mut self, handle: Handle);
    /// Shows `activity` (a Rich Presence activity with "application_id") as the
    /// user's status until the handle is released.
    fn activity(&mut self, _tag: u32, _activity: &Value) -> Result<Handle, String> { Err("can't set a status here".into()) }
    /// Local time minus UTC, in milliseconds.
    fn local_offset_ms(&self) -> i64 { 0 }
}

// ---------------------------------------------------------------- options

#[derive(Clone, Debug, PartialEq)]
pub enum OptKind {
    Bool(bool),
    Text(&'static str),
    Multiline(&'static str),
    /// A list of rules kept as JSON text (empty: none, nothing saved yet), edited by the popup's
    /// rule editor; the plugin says what a rule is.
    Rules,
    Number(f64),
    Select { options: &'static [(&'static str, &'static str)], default: &'static str },
    /// A button, with nothing saved: the loader does what it does and labels it from the
    /// state it keeps (FakeNitro's "Connect my Drive" / "Disconnect").
    Action,
    /// Text that is saved but not shown among the plugin's settings (Vencord's `hidden: true`):
    /// changed elsewhere, as Translate's languages are in its own dialog.
    Hidden(&'static str),
}

/// A plugin setting, shown in the Vinny menu.
#[derive(Clone, Debug)]
pub struct Opt { pub key: &'static str, pub title: &'static str, pub description: &'static str, pub kind: OptKind }

impl Opt {
    pub fn default_value(&self) -> Value {
        match &self.kind {
            OptKind::Bool(b) => Value::Bool(*b),
            OptKind::Text(s) | OptKind::Multiline(s) | OptKind::Hidden(s) => Value::String((*s).into()),
            OptKind::Rules => Value::String(String::new()),
            OptKind::Number(n) => serde_json::Number::from_f64(*n).map(Value::Number).unwrap_or(Value::Null),
            OptKind::Select { default, .. } => Value::String((*default).into()),
            OptKind::Action => Value::Null,
        }
    }
}

/// A plugin's settings: what the user set, falling back to each option's default.
/// Its `Debug` shows nothing: it can hold the user's own keys (D15).
#[derive(Clone, Default)]
pub struct Config { values: Map<String, Value>, defaults: Map<String, Value> }
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Config(..)") }
}

impl Config {
    pub fn new(opts: &[Opt], saved: Option<&Value>) -> Self {
        let defaults = opts.iter().map(|o| (o.key.to_string(), o.default_value())).collect();
        let values = saved.and_then(Value::as_object).cloned().unwrap_or_default();
        Self { values, defaults }
    }
    pub fn get(&self, key: &str) -> Option<&Value> { self.values.get(key).or_else(|| self.defaults.get(key)) }
    pub fn bool(&self, key: &str) -> bool { self.get(key).and_then(Value::as_bool).unwrap_or(false) }
    pub fn str(&self, key: &str) -> &str { self.get(key).and_then(Value::as_str).unwrap_or("") }
    pub fn num(&self, key: &str) -> f64 { self.get(key).and_then(Value::as_f64).unwrap_or(0.0) }
    pub fn set(&mut self, key: &str, value: Value) { self.values.insert(key.into(), value); }
    /// Forgets a saved value (it falls back to its default, or to nothing for a key no option has).
    pub fn remove(&mut self, key: &str) { self.values.remove(key); }
    pub fn saved(&self) -> Value { Value::Object(self.values.clone()) }
}

// ---------------------------------------------------------------- plugins

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category { Chat, Privacy, Appearance, Utility, Fun }

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Chat => "Chat",
            Category::Privacy => "Privacy",
            Category::Appearance => "Appearance",
            Category::Utility => "Utility",
            Category::Fun => "Fun",
        }
    }
}

/// What a plugin is given while it starts.
pub struct Ctx<'a> {
    host: &'a mut dyn Host,
    plugin: usize,
    name: &'static str,
    owned: &'a mut Vec<Handle>,
    menu_items: &'a mut Vec<(MenuKind, u16, &'static str, MenuStyle)>,
    hover_buttons: &'a mut Vec<(u16, &'static str, HoverIcon)>,
    pub config: &'a Config,
}

impl Ctx<'_> {
    pub fn require_requests(&self) -> Result<(), String> { self.host.require_requests() }
    /// What this plugin last saved with [`Effect::Remember`] (on this computer), if anything.
    pub fn remembered(&self) -> Option<Value> { self.host.remembered(self.name) }
    /// For a plugin whose work ends in [`Effect::Enqueue`]: without it, it would run and do nothing.
    pub fn require_events(&self) -> Result<(), String> { self.host.require_events() }
    fn tag(&self, local: u16) -> u32 { encode_tag(self.plugin, local) }
    fn own(&mut self, r: Result<Handle, String>) -> Result<(), String> { r.map(|h| self.owned.push(h)) }

    pub fn log(&self, level: Level, text: &str) { self.host.log(level, &format!("[Vinny:{}] {text}", self.name)); }
    pub fn now_ms(&self) -> u64 { self.host.now_ms() }
    pub fn local_offset_ms(&self) -> i64 { self.host.local_offset_ms() }

    /// Shows `activity` as the user's status while the plugin runs.
    pub fn activity(&mut self, activity: &Value) -> Result<(), String> {
        let r = self.host.activity(self.tag(0), activity);
        self.own(r)
    }

    /// Draws decorations in `slot`; Vinny calls [`Plugin::render`] with `local_tag`.
    pub fn decorate(&mut self, local_tag: u16, slot: Slot, priority: i32) -> Result<(), String> {
        let r = self.host.decorate(self.tag(local_tag), slot, priority);
        self.own(r)
    }
    /// Sees outgoing message text; Vinny calls [`Plugin::on_send`].
    pub fn hook_send(&mut self, local_tag: u16) -> Result<(), String> {
        let r = self.host.hook_send(self.tag(local_tag));
        self.own(r)
    }
    /// Sees the text of an edit as it is saved; Vinny calls [`Plugin::on_edit_at`].
    pub fn hook_edit(&mut self, local_tag: u16) -> Result<(), String> {
        let r = self.host.hook_edit(self.tag(local_tag));
        self.own(r)
    }
    /// Has [`MenuSubject::text`] filled in for messages.
    pub fn message_text(&mut self) -> Result<(), String> {
        let r = self.host.message_text(self.tag(0));
        self.own(r)
    }
    /// For a plugin that draws under messages ([`Effect::Translation`]).
    pub fn translations(&mut self) -> Result<(), String> {
        let r = self.host.translations(self.tag(0));
        self.own(r)
    }
    /// Has [`Clock::emoji`] filled in for text with custom emoji.
    pub fn emoji_facts(&mut self) -> Result<(), String> {
        let r = self.host.emoji_facts(self.tag(0));
        self.own(r)
    }
    /// Has Discord take role-subscription emoji as yours and, with `in_chat`, offer emoji you can't
    /// use in chat as if you could ([`Host::unlock_emoji`]).
    pub fn unlock_emoji(&mut self, in_chat: bool) -> Result<(), String> {
        let r = self.host.unlock_emoji(self.tag(0), in_chat);
        self.own(r)
    }
    /// Has Discord offer and stage stickers you can't send, and [`Clock::sticker`] filled in when a
    /// message is sent with one; an animated one is made ready as a GIF of `gif_size` pixels
    /// ([`Host::sticker_bypass`]).
    pub fn sticker_bypass(&mut self, gif_size: u32) -> Result<(), String> {
        let r = self.host.sticker_bypass(self.tag(0), gif_size);
        self.own(r)
    }
    /// Has links to emoji and sticker pictures drawn as those ([`Host::transform_links`]).
    pub fn transform_links(&mut self, t: crate::plugins::link_transform::Transforms) -> Result<(), String> {
        let r = self.host.transform_links(self.tag(0), t);
        self.own(r)
    }
    /// Has folders in the server list drawn with a plain folder icon ([`Host::plain_folders`]).
    pub fn plain_folders(&mut self) -> Result<(), String> {
        let r = self.host.plain_folders(self.tag(0));
        self.own(r)
    }
    /// Puts `item` above the server list ([`Host::server_list`]).
    pub fn server_list(&mut self, item: ServerListItem) -> Result<(), String> {
        let r = self.host.server_list(self.tag(0), item);
        self.own(r)
    }
    /// Puts the pictures of who reacted into reactions ([`Host::reaction_faces`]).
    pub fn reaction_faces(&mut self, faces: ReactionFaces) -> Result<(), String> {
        let r = self.host.reaction_faces(self.tag(0), faces);
        self.own(r)
    }
    /// Has clicks on messages edit, reply and delete ([`Host::message_clicks`]).
    pub fn message_clicks(&mut self, clicks: MessageClicks) -> Result<(), String> {
        let r = self.host.message_clicks(self.tag(0), clicks);
        self.own(r)
    }
    /// Changes how server folders behave ([`Host::folders`]).
    pub fn folders(&mut self, folders: Folders) -> Result<(), String> {
        let r = self.host.folders(self.tag(0), folders);
        self.own(r)
    }
    /// Has channels the user can't view shown in the channel list ([`Host::hidden_channels`]).
    pub fn hidden_channels(&mut self, show: HiddenChannels) -> Result<(), String> {
        let r = self.host.hidden_channels(self.tag(0), show);
        self.own(r)
    }
    /// Shows reviews of users and servers ([`Host::reviews`]).
    pub fn reviews(&mut self, shown: crate::plugins::review_db::Shown) -> Result<(), String> {
        let r = self.host.reviews(self.tag(0), shown);
        self.own(r)
    }
    /// Has DMs pinned in the user's categories ([`Host::pin_dms`]).
    pub fn pin_dms(&mut self, pinned: crate::plugins::pin_dms::Pinned) -> Result<(), String> {
        let r = self.host.pin_dms(self.tag(0), pinned);
        self.own(r)
    }
    /// Has the loading screen show one of these quotes ([`Host::loading_quotes`]).
    pub fn loading_quotes(&mut self, quotes: crate::plugins::loading_quotes::Quotes) -> Result<(), String> {
        let r = self.host.loading_quotes(self.tag(0), quotes);
        self.own(r)
    }
    /// Sees outgoing requests on `route`; Vinny calls [`Plugin::on_request`].
    pub fn intercept(&mut self, local_tag: u16, route: Route) -> Result<(), String> {
        let r = self.host.intercept(self.tag(local_tag), route);
        self.own(r)
    }
    /// Mounts UI into a Discord slot; Vinny draws [`Plugin::widget`] there and
    /// redraws it on [`Effect::Refresh`].
    pub fn mount(&mut self, local_tag: u16, slot: &str) -> Result<(), String> {
        let r = self.host.mount(self.tag(local_tag), slot);
        self.own(r)
    }
    /// Takes the user panel; Vinny draws [`Plugin::panel`] there.
    pub fn user_panel(&mut self, local_tag: u16) -> Result<(), String> {
        let r = self.host.user_panel(self.tag(local_tag));
        self.own(r)
    }
    /// Adds a section to user profiles; Vinny calls [`Plugin::render_at`] for it.
    pub fn profile_section(&mut self, local_tag: u16, title: &str, priority: i32) -> Result<(), String> {
        let r = self.host.profile_section(self.tag(local_tag), title, priority);
        self.own(r)
    }
    /// Gets responses on `route`; Vinny calls [`Plugin::on_response`].
    pub fn intercept_responses(&mut self, local_tag: u16, route: Route) -> Result<(), String> {
        let r = self.host.intercept_responses(self.tag(local_tag), route);
        self.own(r)
    }
    /// Adds a slash command; Vinny calls [`Plugin::on_command`].
    pub fn command(&mut self, local_tag: u16, name: &str, description: &str, params: &[Param]) -> Result<(), String> {
        let r = self.host.command(self.tag(local_tag), name, description, params);
        self.own(r)
    }
    /// Adds a right-click menu entry; Vinny calls [`Plugin::on_menu`].
    pub fn menu_action(&mut self, local_tag: u16, target: MenuTarget, label: &str, children: &[&str]) -> Result<(), String> {
        let r = self.host.menu_action(self.tag(local_tag), target, label, children);
        self.own(r)
    }
    /// Adds a context-menu item of `kind`; Vinny asks [`Plugin::menu_item_visible`]
    /// when the menu opens and calls [`Plugin::on_menu_item`] on a click.
    pub fn menu_item(&mut self, local_tag: u16, kind: MenuKind, label: &'static str, style: MenuStyle) -> Result<(), String> {
        self.menu_items.push((kind, local_tag, label, style));
        Ok(())
    }
    /// Adds `opener` to every user's and server's menus ([`Host::menu_opener`]).
    pub fn menu_opener(&mut self, opener: MenuOpener) -> Result<(), String> {
        let r = self.host.menu_opener(self.tag(0), opener);
        self.own(r)
    }
    /// Adds a button to messages' hover toolbar (Vencord's `messagePopoverButton`);
    /// Vinny asks [`Plugin::hover_button_visible`] for each message and calls
    /// [`Plugin::on_hover_button`] on a click.
    pub fn hover_button(&mut self, local_tag: u16, label: &'static str, icon: HoverIcon) -> Result<(), String> {
        self.hover_buttons.push((local_tag, label, icon));
        Ok(())
    }
    /// Adds a message menu entry; Vinny calls [`Plugin::on_message_action`].
    pub fn message_action(&mut self, local_tag: u16, label: &str, children: &[&str]) -> Result<(), String> {
        let r = self.host.message_action(self.tag(local_tag), label, children);
        self.own(r)
    }
    pub fn tweak(&mut self, id: &str) -> Result<(), String> {
        let r = self.host.tweak(id);
        self.own(r)
    }
    /// Gets gateway events; Vinny calls [`Plugin::on_gateway`] with the event's JSON.
    pub fn subscribe(&mut self, local_tag: u16, event: &str) -> Result<(), String> {
        let r = self.host.subscribe(self.tag(local_tag), event);
        self.own(r)
    }
    /// Intercepts gateway events before Discord sees them; Vinny calls [`Plugin::on_rewrite`].
    pub fn rewrite(&mut self, local_tag: u16, event: &str) -> Result<(), String> {
        let r = self.host.rewrite(self.tag(local_tag), event);
        self.own(r)
    }
}

pub trait Plugin {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn category(&self) -> Category { Category::Utility }
    /// The Vencord plugin this ports, if any.
    fn vencord(&self) -> Option<&'static str> { None }
    fn enabled_by_default(&self) -> bool { false }
    fn options(&self) -> Vec<Opt> { Vec::new() }
    /// Called with the saved settings each time they are read (load or reload): turns what an
    /// older Vinny saved into today's options, in memory; it is saved with the next save.
    fn upgrade(&self, _config: &mut Config) {}
    /// Whether the plugin reads this setting each time it is used, so a change needs no restart
    /// (one a [`Question`] can set while a message waits on it).
    fn live_option(&self, _key: &str) -> bool { false }

    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String>;
    /// Extra cleanup. Hooks registered through `Ctx` are released for you.
    fn stop(&mut self) {}
    /// What puts Discord back as it was without the plugin, run just before
    /// [`Plugin::stop`] when it is switched off: a switched-off plugin leaves
    /// Discord as it was (D25).
    fn undo(&self) -> Vec<Effect> { Vec::new() }

    fn render(&self, _tag: u16, _user: u64, _now_ms: u64, _cfg: &Config) -> Option<Decoration> { None }
    /// Like [`Plugin::render`], with more context; defaults to `render`.
    fn render_at(&self, tag: u16, user: u64, ctx: &RenderCtx, cfg: &Config) -> Option<Decoration> { self.render(tag, user, ctx.now_ms, cfg) }
    /// Effects the plugin queued from a sync callback (e.g. redraws after it
    /// learned something). Vinny runs them soon after.
    fn take_later(&self) -> Vec<Effect> { Vec::new() }
    /// What to show in a slot mounted with [`Ctx::mount`] (`tag` is the mount's local tag).
    fn widget(&self, _tag: u16, _cfg: &Config) -> Option<Widget> { None }
    /// What to show in the user panel taken with [`Ctx::user_panel`].
    fn panel(&self, _tag: u16, _now_ms: u64, _cfg: &Config) -> Option<Panel> { None }
    /// A button in a widget or panel was pressed.
    fn on_widget(&self, _tag: u16, _cfg: &Config) -> Vec<Effect> { Vec::new() }
    fn on_send(&self, _tag: u16, _text: &str, _cfg: &Config) -> Verdict { Verdict::Keep }
    /// Like [`Plugin::on_send`], with the time; defaults to `on_send`.
    fn on_send_at(&self, tag: u16, text: &str, _clock: &Clock, cfg: &Config) -> Verdict { self.on_send(tag, text, cfg) }
    /// The text of an edit being saved (after [`Ctx::hook_edit`]).
    fn on_edit_at(&self, _tag: u16, _text: &str, _clock: &Clock, _cfg: &Config) -> Verdict { Verdict::Keep }
    fn on_request(&self, _tag: u16, _route: Route, _req: &RequestInfo, _cfg: &Config) -> RequestVerdict { RequestVerdict::Keep }
    fn on_command(&self, _tag: u16, _args: &Value, _place: Place, _cfg: &Config) -> Outcome { Outcome::None }
    fn on_gateway(&self, _tag: u16, _event: &str, _data: &Value, _me: Option<u64>, _cfg: &Config) -> Vec<Effect> { Vec::new() }
    /// A response on an intercepted route; return a new body to replace it.
    fn on_response(&self, _tag: u16, _route: Route, _status: u16, _body: &Value, _cfg: &Config) -> Option<Value> { None }
    /// An intercepted response (`path` without its query, plus `query`): return a
    /// URL to fetch instead and how to turn its body into Discord's.
    fn swap_response(&self, _tag: u16, _route: Route, _path: &str, _query: &[(String, String)], _cfg: &Config) -> Option<Swap> { None }
    /// An intercepted event; `me` is the current user. Runs synchronously on Discord's event path.
    fn on_rewrite(&self, _tag: u16, _event: &str, _data: &Value, _me: Option<u64>, _cfg: &Config) -> Rewrite { Rewrite::keep() }
    fn on_menu(&self, _tag: u16, _child: Option<u32>, _target: MenuTarget, _id: u64, _cfg: &Config) -> Vec<Effect> { Vec::new() }
    /// Whether the item registered with [`Ctx::menu_item`] shows for `target`.
    fn menu_item_visible(&self, _tag: u16, _target: &MenuSubject, _cfg: &Config) -> bool { true }
    /// A click on an item registered with [`Ctx::menu_item`].
    fn on_menu_item(&self, _tag: u16, _target: &MenuSubject, _cfg: &Config) -> Vec<Effect> { Vec::new() }
    /// Discord's own items (by element id, such as "delete") to take out of the
    /// menu opening on `target`. Asked of every running plugin, whatever it registered.
    fn menu_hidden(&self, _target: &MenuSubject, _cfg: &Config) -> Vec<&'static str> { Vec::new() }
    /// Whether the hover-toolbar button `tag` shows on the message `target`
    /// (kind Message, with its ids). Asked once per message as it is hovered.
    fn hover_button_visible(&self, _tag: u16, _target: &MenuSubject, _cfg: &Config) -> bool { true }
    /// The hover-toolbar button `tag` was clicked on the message `target`.
    fn on_hover_button(&self, _tag: u16, _target: &MenuSubject, _cfg: &Config) -> Vec<Effect> { Vec::new() }
    /// Settings that change with this one (Vencord's `onChange`): what they become once `key`
    /// was changed to `value`, wherever it was changed.
    fn option_follows(&self, _key: &str, _value: &Value) -> Vec<(&'static str, Value)> { Vec::new() }
    /// A setting that is only shown while another has one of these values (Vencord's `hidden()`).
    fn option_shown_when(&self, _key: &str) -> Option<(&'static str, &'static [&'static str])> { None }
    /// A setting that holds the user's own key: never printed.
    fn option_secret(&self, _key: &str) -> bool { false }
    fn on_message_action(&self, _tag: u16, _child: Option<u32>, _msg: &MessageInfo, _cfg: &Config) -> Vec<Effect> { Vec::new() }
}

/// Puts the plugin's name on the effects that carry it.
fn signed(fx: Vec<Effect>, name: &'static str) -> Vec<Effect> {
    fx.into_iter().map(|f| match f {
        Effect::Remember { value, .. } => Effect::Remember { plugin: name, value },
        Effect::Post { url, body, then, .. } => Effect::Post { by: name, url, body, then },
        Effect::SetOwnOption { key, value, .. } => Effect::SetOwnOption { by: name, key, value },
        f => f,
    }).collect()
}

// A host tag: plugin index in bits 16..31, the plugin's own tag in 0..15.
// Bit 31 is reserved for the Vinny menu (see `menu.rs`).
pub const MENU_TAG_BIT: u32 = 1 << 31;
pub fn encode_tag(plugin: usize, local: u16) -> u32 { ((plugin as u32) << 16) | local as u32 }
pub fn decode_tag(tag: u32) -> (usize, u16) { ((tag >> 16) as usize, tag as u16) }

struct Entry {
    plugin: Box<dyn Plugin>,
    enabled: bool,
    running: bool,
    handles: Vec<Handle>,
    menu_items: Vec<(MenuKind, u16, &'static str, MenuStyle)>,
    hover_buttons: Vec<(u16, &'static str, HoverIcon)>,
    config: Config,
}

/// What Discord's local cache knows about a user's names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserNames {
    pub username: String,
    pub global_name: Option<String>,
    /// Has a nickname in at least one server.
    pub nicknamed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum NameEntry { Loading, Known(UserNames), Missing }

/// A shared cache of user names. Lookups are async (Discord's SQLite cache), but
/// decorations render synchronously, so a miss queues the user and renders without
/// names; the host loads them and redraws that user.
#[derive(Default)]
pub struct Names {
    entries: std::cell::RefCell<HashMap<u64, NameEntry>>,
    queue: std::cell::RefCell<Vec<u64>>,
}

impl Names {
    /// The names, or `None` (queuing a lookup the first time).
    pub fn get(&self, user: u64) -> Option<UserNames> {
        let mut entries = self.entries.borrow_mut();
        match entries.get(&user) {
            Some(NameEntry::Known(n)) => Some(n.clone()),
            Some(_) => None,
            None => {
                if entries.len() >= 20_000 { entries.clear(); }
                entries.insert(user, NameEntry::Loading);
                self.queue.borrow_mut().push(user);
                None
            }
        }
    }
    /// Users waiting for a lookup.
    pub fn take_queue(&self) -> Vec<u64> { std::mem::take(&mut *self.queue.borrow_mut()) }
    pub fn loaded(&self, user: u64, names: Option<UserNames>) {
        self.entries.borrow_mut().insert(user, names.map_or(NameEntry::Missing, NameEntry::Known));
    }
    /// Forget a user (e.g. they changed their name), so the next render looks again.
    pub fn forget(&self, user: u64) { self.entries.borrow_mut().remove(&user); }
}

pub struct Runtime {
    entries: Vec<Entry>,
    pub names: Names,
    /// What switched-off plugins' [`Plugin::undo`] returned, for the host to run.
    undone: Vec<Effect>,
    /// Counts plugin starts and stops, so the host can tell its cached answers are old.
    generation: u64,
}

/// What a decoration knows when it draws.
pub struct RenderCtx<'a> {
    pub now_ms: u64,
    pub names: &'a Names,
    /// Where the user is looking (the server, for member lists).
    pub place: Place,
    /// The current user.
    pub me: Option<u64>,
}

/// A plugin as the menu sees it.
pub struct PluginInfo<'a> {
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub vencord: Option<&'static str>,
    pub enabled: bool,
    pub running: bool,
    pub options: Vec<Opt>,
    /// The settings it reads at each use ([`Plugin::live_option`]): changed without a restart.
    pub live: Vec<&'static str>,
    pub config: &'a Config,
}

impl Runtime {
    pub fn new(plugins: Vec<Box<dyn Plugin>>) -> Self {
        let entries = plugins
            .into_iter()
            .map(|plugin| {
                let config = Config::new(&plugin.options(), None);
                Entry { enabled: plugin.enabled_by_default(), plugin, running: false, handles: Vec::new(), menu_items: Vec::new(), hover_buttons: Vec::new(), config }
            })
            .collect();
        Self { entries, names: Names::default(), undone: Vec::new(), generation: 0 }
    }

    /// Restores enabled flags and settings saved by [`Runtime::save`].
    pub fn load(&mut self, saved: &Value) {
        for e in &mut self.entries {
            let name = e.plugin.name();
            if let Some(on) = saved.pointer(&format!("/enabled/{name}")).and_then(Value::as_bool) { e.enabled = on; }
            e.config = Config::new(&e.plugin.options(), saved.pointer(&format!("/options/{name}")));
            e.plugin.upgrade(&mut e.config);
        }
    }

    /// Apply a complete settings snapshot. Preserve state such as the READY
    /// cache when only another plugin changed. Restart at most once per edit.
    pub fn reload(&mut self, host: &mut dyn Host, saved: &Value) {
        for i in 0..self.entries.len() {
            let e = &self.entries[i];
            let name = e.plugin.name();
            let enabled = saved["enabled"][name].as_bool().unwrap_or_else(|| e.plugin.enabled_by_default());
            let opts = e.plugin.options();
            let mut config = Config::new(&opts, saved["options"].get(name));
            e.plugin.upgrade(&mut config);
            let changed = opts.iter().any(|o| config.get(o.key) != e.config.get(o.key));
            let restart = enabled && (changed || !e.enabled);
            // Off: stopped for good (its undo runs). Changed: restarted below.
            if changed || !enabled { self.stop_at(host, i, !enabled); }
            self.entries[i].enabled = enabled;
            self.entries[i].config = config;
            if restart { self.start_at(host, i); }
        }
    }

    pub fn save(&self) -> Value {
        let mut enabled = Map::new();
        let mut options = Map::new();
        for e in &self.entries {
            enabled.insert(e.plugin.name().into(), Value::Bool(e.enabled));
            let saved = e.config.saved();
            if saved.as_object().is_some_and(|m| !m.is_empty()) { options.insert(e.plugin.name().into(), saved); }
        }
        serde_json::json!({ "version": 1, "enabled": enabled, "options": options })
    }

    pub fn plugins(&self) -> impl Iterator<Item = PluginInfo<'_>> {
        self.entries.iter().map(|e| PluginInfo {
            name: e.plugin.name(),
            description: e.plugin.description(),
            category: e.plugin.category(),
            vencord: e.plugin.vencord(),
            enabled: e.enabled,
            running: e.running,
            live: e.plugin.options().iter().map(|o| o.key).filter(|k| e.plugin.live_option(k)).collect(),
            options: e.plugin.options(),
            config: &e.config,
        })
    }

    fn find(&self, name: &str) -> Option<usize> { self.entries.iter().position(|e| e.plugin.name() == name) }
    pub fn is_running(&self, name: &str) -> bool { self.find(name).is_some_and(|i| self.entries[i].running) }

    /// Starts every enabled plugin (at load).
    pub fn start_enabled(&mut self, host: &mut dyn Host) {
        for i in 0..self.entries.len() {
            if self.entries[i].enabled { self.start_at(host, i); }
        }
    }

    /// Turns a plugin on or off and remembers the choice.
    pub fn set_enabled(&mut self, host: &mut dyn Host, name: &str, on: bool) {
        let Some(i) = self.find(name) else { return };
        self.entries[i].enabled = on;
        if on { self.start_at(host, i) } else { self.stop_at(host, i, true) }
    }

    /// Changes a setting. A running plugin restarts so hooks that depend on it are rebuilt,
    /// unless it reads this one at each use ([`Plugin::live_option`]).
    pub fn set_option(&mut self, host: &mut dyn Host, name: &str, key: &str, value: Value) {
        let Some(i) = self.find(name) else { return };
        self.entries[i].config.set(key, value);
        if self.entries[i].running && !self.entries[i].plugin.live_option(key) {
            self.stop_at(host, i, false);
            self.start_at(host, i);
        }
    }

    fn start_at(&mut self, host: &mut dyn Host, i: usize) {
        let entry = &mut self.entries[i];
        if entry.running { return; }
        let pname = entry.plugin.name();
        let result = {
            let mut ctx = Ctx { host: &mut *host, plugin: i, name: pname, owned: &mut entry.handles, menu_items: &mut entry.menu_items, hover_buttons: &mut entry.hover_buttons, config: &entry.config };
            entry.plugin.start(&mut ctx)
        };
        match result {
            Ok(()) => {
                entry.running = true;
                self.generation += 1;
                host.log(Level::Info, &format!("[Vinny:core] started {pname}"));
            }
            Err(err) => {
                host.log(Level::Error, &format!("[Vinny:core] {pname} failed to start: {err}"));
                for h in entry.handles.drain(..) { host.release(h); }
                entry.menu_items.clear();
                entry.hover_buttons.clear();
                entry.plugin.stop();
            }
        }
    }

    /// Stops a running plugin; `off`: it is being switched off (not restarted),
    /// so what it changed in Discord is undone ([`Plugin::undo`]).
    fn stop_at(&mut self, host: &mut dyn Host, i: usize, off: bool) {
        let entry = &mut self.entries[i];
        if !entry.running { return; }
        if off { self.undone.extend(entry.plugin.undo()); }
        self.generation += 1;
        entry.running = false;
        for h in entry.handles.drain(..) { host.release(h); }
        entry.menu_items.clear();
        entry.hover_buttons.clear();
        entry.plugin.stop();
        host.log(Level::Info, &format!("[Vinny:core] stopped {}", entry.plugin.name()));
    }

    pub fn stop_all(&mut self, host: &mut dyn Host) {
        for i in 0..self.entries.len() { self.stop_at(host, i, true); }
    }

    fn running(&self, tag: u32) -> Option<(&Entry, u16)> {
        if tag & MENU_TAG_BIT != 0 { return None; }
        let (i, local) = decode_tag(tag);
        self.entries.get(i).filter(|e| e.running).map(|e| (e, local))
    }

    // Dispatch from host callbacks. A stopped plugin's late callbacks are ignored.

    pub fn widget(&self, tag: u32) -> Option<Widget> {
        let (e, local) = self.running(tag)?;
        Some(e.plugin.widget(local, &e.config)?.globalize(tag & !0xffff))
    }

    pub fn panel(&self, tag: u32, now_ms: u64) -> Option<Panel> {
        let (e, local) = self.running(tag)?;
        e.plugin.panel(local, now_ms, &e.config)
    }

    /// A widget button; own-setting changes are applied here, the rest returned.
    pub fn on_widget(&mut self, host: &mut dyn Host, tag: u32) -> Vec<Effect> {
        let Some((e, local)) = self.running(tag) else { return vec![] };
        let name = e.plugin.name();
        let (sets, rest): (Vec<_>, Vec<_>) = e.plugin.on_widget(local, &e.config).into_iter().partition(|f| matches!(f, Effect::SetOwnOption { .. }));
        for f in sets { if let Effect::SetOwnOption { key, value, .. } = f { self.set_option(host, name, key, value); } }
        rest
    }

    pub fn swap_response(&self, tag: u32, route: Route, path: &str, query: &[(String, String)]) -> Option<Swap> {
        self.running(tag).and_then(|(e, local)| e.plugin.swap_response(local, route, path, query, &e.config))
    }

    /// Changes each time a plugin starts or stops (restarts included).
    pub fn generation(&self) -> u64 { self.generation }

    /// What switched-off plugins left to undo (see [`Plugin::undo`]), once.
    pub fn take_undone(&mut self) -> Vec<Effect> { std::mem::take(&mut self.undone) }

    /// Everything running plugins queued with [`Plugin::take_later`].
    pub fn take_later(&self) -> Vec<Effect> {
        self.entries.iter().filter(|e| e.running).flat_map(|e| e.plugin.take_later()).collect()
    }

    pub fn render(&self, tag: u32, user: u64, now_ms: u64, place: Place, me: Option<u64>) -> Option<Decoration> {
        let (e, local) = self.running(tag)?;
        e.plugin.render_at(local, user, &RenderCtx { now_ms, names: &self.names, place, me }, &e.config)
    }

    pub fn on_send(&self, tag: u32, text: &str, clock: &Clock) -> Verdict {
        self.running(tag).map_or(Verdict::Keep, |(e, local)| e.plugin.on_send_at(local, text, clock, &e.config))
    }

    /// Runs outgoing text through the plugins behind `tags`, in that order, each
    /// seeing what the one before made of it (Vencord's `_handlePreSend` and
    /// `_handlePreEdit` loops). A `Drop` stops there: nothing is sent. So does an
    /// `Ask`, which carries the asking plugin's name. A plugin that panics is
    /// passed over, as Vencord passes over a listener that throws; but not Translate
    /// while it translates what you send, which stops the message.
    pub fn outgoing(&self, kind: Outgoing, tags: &[u32], text: &str, clock: &Clock) -> Verdict {
        let mut now: Option<String> = None;
        // A plugin took the sticker off (only a sent message with one has it to take),
        // and maybe asked for it as a GIF.
        let mut unstuck = false;
        let mut gif = None;
        for &tag in tags {
            let Some((e, local)) = self.running(tag) else { continue };
            let seen = now.as_deref().unwrap_or(text);
            let asked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match kind {
                Outgoing::Send => e.plugin.on_send_at(local, seen, clock, &e.config),
                Outgoing::Edit => e.plugin.on_edit_at(local, seen, clock, &e.config),
            }));
            match asked {
                Ok(Verdict::Replace(new)) => now = Some(new),
                Ok(Verdict::WithoutSticker(new)) => {
                    unstuck |= kind == Outgoing::Send && clock.sticker.is_some();
                    now = Some(new);
                }
                Ok(Verdict::WithStickerGif(new, g)) => {
                    if kind == Outgoing::Send && clock.sticker.is_some() { (unstuck, gif) = (true, Some(g)); }
                    now = Some(new);
                }
                Ok(Verdict::Drop) => return Verdict::Drop,
                Ok(Verdict::Ask(question)) => return Verdict::Ask(Question { by: e.plugin.name(), ..question }),
                Ok(Verdict::Wait(w)) if kind == Outgoing::Send => {
                    let by = e.plugin.name();
                    match clock.answer.filter(|a| a.by == by && a.url == w.url && a.body == w.body) {
                        Some(a) => now = Some(a.text.clone()),
                        None if clock.cant_wait => {}
                        None => return Verdict::Wait(Wait { by, ..w }),
                    }
                }
                // Translate's Auto Translate: as typed is what the user asked not to send.
                Err(_) if kind == Outgoing::Send && !clock.cant_wait && e.plugin.name() == "Translate" && e.config.bool("autoTranslate") => return Verdict::Drop,
                Ok(Verdict::Keep | Verdict::Wait(_)) | Err(_) => {}
            }
        }
        match (now, gif) {
            (now, Some(gif)) => Verdict::WithStickerGif(now.unwrap_or_else(|| text.to_string()), gif),
            (now, None) if unstuck => Verdict::WithoutSticker(now.unwrap_or_else(|| text.to_string())),
            (Some(new), None) if new != text => Verdict::Replace(new),
            _ => Verdict::Keep,
        }
    }

    pub fn on_request(&self, tag: u32, route: Route, req: &RequestInfo) -> RequestVerdict {
        self.running(tag).map_or(RequestVerdict::Keep, |(e, local)| e.plugin.on_request(local, route, req, &e.config))
    }

    pub fn on_command(&self, tag: u32, args: &str, place: Place) -> Outcome {
        let args: Value = serde_json::from_str(args).unwrap_or(Value::Null);
        self.running(tag).map_or(Outcome::None, |(e, local)| e.plugin.on_command(local, &args, place, &e.config))
    }

    pub fn on_rewrite(&self, tag: u32, event: &str, data: &Value, me: Option<u64>) -> Rewrite {
        self.running(tag).map_or_else(Rewrite::keep, |(e, local)| e.plugin.on_rewrite(local, event, data, me, &e.config))
    }

    pub fn on_response(&self, tag: u32, route: Route, status: u16, body: &Value) -> Option<Value> {
        self.running(tag).and_then(|(e, local)| e.plugin.on_response(local, route, status, body, &e.config))
    }

    pub fn on_gateway(&self, tag: u32, event: &str, data: &Value, me: Option<u64>) -> Vec<Effect> {
        let Some((e, local)) = self.running(tag) else { return vec![] };
        let name = e.plugin.name();
        signed(e.plugin.on_gateway(local, event, data, me, &e.config), name)
    }

    pub fn on_menu(&self, tag: u32, child: Option<u32>, target: MenuTarget, id: u64) -> Vec<Effect> {
        self.running(tag).map_or_else(Vec::new, |(e, local)| e.plugin.on_menu(local, child, target, id, &e.config))
    }

    /// The context-menu items running plugins registered for `kind`, in plugin order.
    pub fn menu_items_for(&self, kind: MenuKind) -> Vec<MenuItem> {
        let mut items = Vec::new();
        for (i, e) in self.entries.iter().enumerate().filter(|(_, e)| e.running) {
            for &(k, local, label, style) in &e.menu_items {
                if k == kind { items.push(MenuItem { plugin: e.plugin.name(), tag: encode_tag(i, local), label, style }); }
            }
        }
        items
    }

    pub fn menu_item_visible(&self, tag: u32, target: &MenuSubject) -> bool {
        self.running(tag).is_some_and(|(e, local)| e.plugin.menu_item_visible(local, target, &e.config))
    }

    pub fn on_menu_item(&self, tag: u32, target: &MenuSubject) -> Vec<Effect> {
        self.running(tag).map_or_else(Vec::new, |(e, local)| signed(e.plugin.on_menu_item(local, target, &e.config), e.plugin.name()))
    }

    /// Everything running plugins do to the menu opening on `target`: their
    /// visible items for its kind and Discord's items they take out (each once).
    pub fn menu_plan(&self, target: &MenuSubject) -> MenuPlan {
        let items = self.menu_items_for(target.kind).into_iter().filter(|i| self.menu_item_visible(i.tag, target)).collect();
        let mut hide: Vec<&'static str> = Vec::new();
        for e in self.entries.iter().filter(|e| e.running) {
            for id in e.plugin.menu_hidden(target, &e.config) {
                if !hide.contains(&id) { hide.push(id); }
            }
        }
        MenuPlan { items, hide }
    }

    /// The hover-toolbar buttons running plugins show on the message `target`, in plugin order.
    pub fn hover_buttons(&self, target: &MenuSubject) -> Vec<HoverButton> {
        let mut out = Vec::new();
        for (i, e) in self.entries.iter().enumerate().filter(|(_, e)| e.running) {
            for &(local, label, icon) in &e.hover_buttons {
                if e.plugin.hover_button_visible(local, target, &e.config) {
                    out.push(HoverButton { plugin: e.plugin.name(), tag: encode_tag(i, local), label, icon });
                }
            }
        }
        out
    }

    /// Every hover-toolbar button running plugins registered (visible or not), in plugin order.
    pub fn hover_button_tags(&self) -> Vec<u32> {
        self.entries.iter().enumerate().filter(|(_, e)| e.running)
            .flat_map(|(i, e)| e.hover_buttons.iter().map(move |&(local, _, _)| encode_tag(i, local)))
            .collect()
    }

    pub fn on_hover_button(&self, tag: u32, target: &MenuSubject) -> Vec<Effect> {
        self.running(tag).map_or_else(Vec::new, |(e, local)| signed(e.plugin.on_hover_button(local, target, &e.config), e.plugin.name()))
    }

    pub fn on_message_action(&self, tag: u32, child: Option<u32>, msg: &MessageInfo) -> Vec<Effect> {
        self.running(tag).map_or_else(Vec::new, |(e, local)| e.plugin.on_message_action(local, child, msg, &e.config))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::HashSet;
    use std::rc::Rc;

    /// A host that records registrations, for tests.
    #[derive(Default)]
    pub struct FakeHost {
        pub live: HashSet<Handle>,
        pub tags: Vec<u32>,
        pub tweaks: Vec<String>,
        /// Handles that have folders drawn plain ([`Host::plain_folders`]).
        pub plain_folders: HashSet<Handle>,
        /// What is above the server list ([`Host::server_list`]).
        pub server_list: HashMap<Handle, ServerListItem>,
        /// Whose pictures stand in reactions ([`Host::reaction_faces`]).
        pub reaction_faces: HashMap<Handle, ReactionFaces>,
        /// What clicks on messages do ([`Host::message_clicks`]).
        pub message_clicks: HashMap<Handle, MessageClicks>,
        /// How folders behave ([`Host::folders`]).
        pub folders: HashMap<Handle, Folders>,
        /// How hidden channels are shown ([`Host::hidden_channels`]).
        pub hidden_channels: HashMap<Handle, HiddenChannels>,
        pub refuse: bool,
        /// What a plugin saved last time ([`Host::remembered`]).
        pub remembered: Option<Value>,
        next: u32,
    }

    impl FakeHost {
        fn grant(&mut self, tag: u32) -> Result<Handle, String> {
            if self.refuse { return Err("not-found-in-this-build".into()); }
            self.next += 1;
            self.live.insert(Handle(self.next));
            self.tags.push(tag);
            Ok(Handle(self.next))
        }
    }

    impl Host for FakeHost {
        fn remembered(&self, _: &str) -> Option<Value> { self.remembered.clone() }
        fn require_requests(&self) -> Result<(), String> { Ok(()) }
        fn require_events(&self) -> Result<(), String> { Ok(()) }
        fn log(&self, _: Level, _: &str) {}
        fn now_ms(&self) -> u64 { 0 }
        fn decorate(&mut self, tag: u32, _: Slot, _: i32) -> Result<Handle, String> { self.grant(tag) }
        fn hook_send(&mut self, tag: u32) -> Result<Handle, String> { self.grant(tag) }
        fn hook_edit(&mut self, tag: u32) -> Result<Handle, String> { self.grant(tag) }
        fn emoji_facts(&mut self, tag: u32) -> Result<Handle, String> { self.grant(tag) }
        fn unlock_emoji(&mut self, tag: u32, _: bool) -> Result<Handle, String> { self.grant(tag) }
        fn sticker_bypass(&mut self, tag: u32, _: u32) -> Result<Handle, String> { self.grant(tag) }
        fn transform_links(&mut self, tag: u32, _: crate::plugins::link_transform::Transforms) -> Result<Handle, String> { self.grant(tag) }
        fn plain_folders(&mut self, tag: u32) -> Result<Handle, String> {
            let h = self.grant(tag)?;
            self.plain_folders.insert(h);
            Ok(h)
        }
        fn server_list(&mut self, tag: u32, item: ServerListItem) -> Result<Handle, String> {
            let h = self.grant(tag)?;
            self.server_list.insert(h, item);
            Ok(h)
        }
        fn reaction_faces(&mut self, tag: u32, faces: ReactionFaces) -> Result<Handle, String> {
            let h = self.grant(tag)?;
            self.reaction_faces.insert(h, faces);
            Ok(h)
        }
        fn message_clicks(&mut self, tag: u32, clicks: MessageClicks) -> Result<Handle, String> {
            let h = self.grant(tag)?;
            self.message_clicks.insert(h, clicks);
            Ok(h)
        }
        fn folders(&mut self, tag: u32, folders: Folders) -> Result<Handle, String> {
            let h = self.grant(tag)?;
            self.folders.insert(h, folders);
            Ok(h)
        }
        fn pin_dms(&mut self, tag: u32, _: crate::plugins::pin_dms::Pinned) -> Result<Handle, String> { self.grant(tag) }
        fn reviews(&mut self, tag: u32, _: crate::plugins::review_db::Shown) -> Result<Handle, String> { self.grant(tag) }
        fn menu_opener(&mut self, tag: u32, _: MenuOpener) -> Result<Handle, String> { self.grant(tag) }
        fn loading_quotes(&mut self, tag: u32, _: crate::plugins::loading_quotes::Quotes) -> Result<Handle, String> { self.grant(tag) }
        fn hidden_channels(&mut self, tag: u32, show: HiddenChannels) -> Result<Handle, String> {
            let h = self.grant(tag)?;
            self.hidden_channels.insert(h, show);
            Ok(h)
        }
        fn intercept(&mut self, tag: u32, _: Route) -> Result<Handle, String> { self.grant(tag) }
        fn intercept_responses(&mut self, tag: u32, _: Route) -> Result<Handle, String> { self.grant(tag) }
        fn mount(&mut self, tag: u32, _: &str) -> Result<Handle, String> { self.grant(tag) }
        fn user_panel(&mut self, tag: u32) -> Result<Handle, String> { self.grant(tag) }
        fn profile_section(&mut self, tag: u32, _: &str, _: i32) -> Result<Handle, String> { self.grant(tag) }
        fn command(&mut self, tag: u32, _: &str, _: &str, _: &[Param]) -> Result<Handle, String> { self.grant(tag) }
        fn menu_action(&mut self, tag: u32, _: MenuTarget, _: &str, _: &[&str]) -> Result<Handle, String> { self.grant(tag) }
        fn message_action(&mut self, tag: u32, _: &str, _: &[&str]) -> Result<Handle, String> { self.grant(tag) }
        fn tweak(&mut self, id: &str) -> Result<Handle, String> { self.tweaks.push(id.into()); self.grant(0) }
        fn subscribe(&mut self, tag: u32, _: &str) -> Result<Handle, String> { self.grant(tag) }
        fn rewrite(&mut self, tag: u32, _: &str) -> Result<Handle, String> { self.grant(tag) }
        fn release(&mut self, h: Handle) {
            assert!(self.live.remove(&h), "released twice");
            self.plain_folders.remove(&h);
            self.server_list.remove(&h);
            self.reaction_faces.remove(&h);
            self.message_clicks.remove(&h);
            self.folders.remove(&h);
            self.hidden_channels.remove(&h);
        }
    }

    struct Probe { fail: bool, stops: Rc<Cell<u32>> }
    impl Plugin for Probe {
        fn name(&self) -> &'static str { if self.fail { "Bad" } else { "Good" } }
        fn description(&self) -> &'static str { "" }
        fn options(&self) -> Vec<Opt> { vec![Opt { key: "suffix", title: "", description: "", kind: OptKind::Text("!") }] }
        fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
            ctx.decorate(1, Slot::MemberName, 0)?;
            ctx.hook_send(2)?;
            if self.fail { Err("boom".into()) } else { Ok(()) }
        }
        fn stop(&mut self) { self.stops.set(self.stops.get() + 1); }
        fn render(&self, tag: u16, user: u64, _: u64, _: &Config) -> Option<Decoration> {
            Some(Decoration { text: format!("{tag}:{user}"), color: None })
        }
        fn on_send(&self, _: u16, text: &str, cfg: &Config) -> Verdict { Verdict::Replace(format!("{text}{}", cfg.str("suffix"))) }
    }

    fn rt(fail: bool) -> (Runtime, Rc<Cell<u32>>) {
        let stops = Rc::new(Cell::new(0));
        (Runtime::new(vec![Box::new(Probe { fail, stops: stops.clone() })]), stops)
    }

    #[test]
    fn enable_disable_releases_every_handle_once() {
        let (mut rt, stops) = rt(false);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "Good", true);
        rt.set_enabled(&mut host, "Good", true);
        assert_eq!(host.live.len(), 2);
        rt.set_enabled(&mut host, "Good", false);
        rt.set_enabled(&mut host, "Good", false);
        assert!(host.live.is_empty());
        assert_eq!(stops.get(), 1);
    }

    #[test]
    fn failed_start_is_torn_down() {
        let (mut rt, stops) = rt(true);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "Bad", true);
        assert!(!rt.is_running("Bad"));
        assert!(host.live.is_empty());
        assert_eq!(stops.get(), 1);
    }

    #[test]
    fn host_refusing_fails_start_cleanly() {
        let (mut rt, _) = rt(false);
        let mut host = FakeHost { refuse: true, ..Default::default() };
        rt.set_enabled(&mut host, "Good", true);
        assert!(!rt.is_running("Good"));
    }

    #[test]
    fn dispatch_routes_by_tag_and_only_while_running() {
        let (mut rt, _) = rt(false);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "Good", true);
        let (render_tag, send_tag) = (host.tags[0], host.tags[1]);
        assert_eq!(rt.render(render_tag, 42, 0, Place::default(), None).unwrap().text, "1:42");
        assert_eq!(rt.on_send(send_tag, "hi", &Clock::fixed(0, &|_| Some(0))), Verdict::Replace("hi!".into()));
        assert!(rt.render(encode_tag(7, 1), 42, 0, Place::default(), None).is_none(), "unknown plugin");
        assert!(rt.render(MENU_TAG_BIT | render_tag, 42, 0, Place::default(), None).is_none(), "menu tags never reach plugins");
        rt.set_enabled(&mut host, "Good", false);
        assert!(rt.render(render_tag, 42, 0, Place::default(), None).is_none());
        assert_eq!(rt.on_send(send_tag, "hi", &Clock::fixed(0, &|_| Some(0))), Verdict::Keep);
    }

    #[test]
    fn options_default_set_and_restart() {
        let (mut rt, stops) = rt(false);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "Good", true);
        rt.set_option(&mut host, "Good", "suffix", Value::String("?".into()));
        assert_eq!(stops.get(), 1, "a running plugin restarts on a settings change");
        assert_eq!(host.live.len(), 2);
        let send_tag = *host.tags.last().unwrap();
        assert_eq!(rt.on_send(send_tag, "hi", &Clock::fixed(0, &|_| Some(0))), Verdict::Replace("hi?".into()));
    }

    #[test]
    fn save_and_load_round_trip() {
        let (mut rt, _) = rt(false);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "Good", true);
        rt.set_option(&mut host, "Good", "suffix", Value::String("~".into()));
        let saved = rt.save();

        let (mut fresh, _) = self::rt(false);
        fresh.load(&saved);
        let info = fresh.plugins().next().unwrap();
        assert!(info.enabled);
        assert_eq!(info.config.str("suffix"), "~");
        fresh.start_enabled(&mut host);
        assert!(fresh.is_running("Good"));
    }

    #[test]
    fn load_ignores_garbage() {
        let (mut rt, _) = rt(false);
        rt.load(&serde_json::json!({ "enabled": { "Good": "yes" }, "options": [] }));
        let info = rt.plugins().next().unwrap();
        assert!(!info.enabled);
        assert_eq!(info.config.str("suffix"), "!");
    }

    #[test]
    fn tags_round_trip() {
        assert_eq!(decode_tag(encode_tag(3, 65535)), (3, 65535));
    }

    /// Adds its letter to what you send; to edits too if `edits`. 'x' cancels, 'p' panics.
    struct Letter(&'static str, &'static str, bool);
    impl Plugin for Letter {
        fn name(&self) -> &'static str { self.0 }
        fn description(&self) -> &'static str { "" }
        fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hook_send(1)?; if self.2 { ctx.hook_edit(2)?; } Ok(()) }
        fn on_send(&self, _: u16, text: &str, _: &Config) -> Verdict {
            match self.1 { "x" => Verdict::Drop, "p" => panic!("a plugin's bug"), l => Verdict::Replace(format!("{text}{l}")) }
        }
        fn on_edit_at(&self, _: u16, text: &str, _: &Clock, _: &Config) -> Verdict { Verdict::Replace(format!("{text}{}!", self.1)) }
    }

    #[test]
    fn a_bug_in_auto_translate_sends_nothing() {
        let mut rt = Runtime::new(vec![Box::new(Letter("A", "a", false)), Box::new(Letter("Translate", "p", false))]);
        let mut h = FakeHost::default();
        for p in ["A", "Translate"] { rt.set_enabled(&mut h, p, true); }
        let tags = [encode_tag(0, 1), encode_tag(1, 1)];
        let clock = Clock::fixed(0, &|_| Some(0));
        assert_eq!(rt.outgoing(Outgoing::Send, &tags, "hi", &clock), Verdict::Replace("hia".into()), "Auto Translate off: passed over");
        rt.set_option(&mut h, "Translate", "autoTranslate", Value::Bool(true));
        assert_eq!(rt.outgoing(Outgoing::Send, &tags, "hi", &clock), Verdict::Drop);
        assert_ne!(rt.outgoing(Outgoing::Edit, &tags, "hi", &clock), Verdict::Drop, "an edit is never translated");
        assert_eq!(rt.outgoing(Outgoing::Send, &tags, "hi", &Clock { cant_wait: true, ..clock }), Verdict::Replace("hia".into()));
    }

    /// Waits for the web, asking for the text it was given.
    struct Waiter;
    impl Plugin for Waiter {
        fn name(&self) -> &'static str { "Waiter" }
        fn description(&self) -> &'static str { "" }
        fn enabled_by_default(&self) -> bool { true }
        fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hook_send(0) }
        fn on_send(&self, _: u16, text: &str, _: &Config) -> Verdict { Verdict::Wait(Wait { url: "https://x/".into(), body: Some(Body::Form(text.into())), read: Reading(|_, b| Read::Text(b.into())), instead: None, tell: None, after: vec![], by: "" }) }
        fn on_edit_at(&self, _: u16, text: &str, _: &Clock, c: &Config) -> Verdict { self.on_send(0, text, c) }
    }

    #[test]
    fn a_message_waits_for_the_web_and_goes_on_from_there() {
        let mut rt = Runtime::new(vec![Box::new(Letter("A", "a", true)), Box::new(Waiter), Box::new(Letter("C", "c", true))]);
        let mut h = FakeHost::default();
        for p in ["A", "C"] { rt.set_enabled(&mut h, p, true); }
        rt.start_enabled(&mut h);
        let tags = [encode_tag(0, 0), encode_tag(1, 0), encode_tag(2, 0)];
        let clock = Clock::fixed(0, &|_| Some(0));
        let Verdict::Wait(w) = rt.outgoing(Outgoing::Send, &tags, "hi", &clock) else { panic!("nothing is sent yet") };
        assert_eq!((w.by, &w.body), ("Waiter", &Some(Body::Form("hia".into()))), "it sees the plugins before it");
        let answer = Answer { by: "Waiter", url: w.url, body: w.body, text: "HI".into() };
        let again = Clock { answer: Some(&answer), ..Clock::fixed(0, &|_| Some(0)) };
        assert_eq!(rt.outgoing(Outgoing::Send, &tags, "hi", &again), Verdict::Replace("HIc".into()), "the plugins after it see the answer");
        assert!(matches!(rt.outgoing(Outgoing::Send, &tags, "yo", &again), Verdict::Wait(_)), "another text: asked again");
        assert!(matches!(rt.outgoing(Outgoing::Edit, &tags, "hi", &clock), Verdict::Replace(_)), "an edit never waits");
        let cant = Clock { cant_wait: true, ..Clock::fixed(0, &|_| Some(0)) };
        assert_eq!(rt.outgoing(Outgoing::Send, &tags, "hi", &cant), Verdict::Replace("hiac".into()), "where it can't wait, the others still count");
    }

    #[test]
    fn outgoing_text_goes_through_every_plugin_in_order() {
        let clock = Clock::fixed(0, &|_| Some(0));
        let run = |plugins: Vec<Box<dyn Plugin>>, kind, off: Option<&str>| {
            let mut rt = Runtime::new(plugins);
            let mut host = FakeHost::default();
            let names: Vec<&'static str> = rt.plugins().map(|p| p.name).collect();
            for n in &names { if Some(*n) != off { rt.set_enabled(&mut host, n, true); } }
            let local = if kind == Outgoing::Send { 1 } else { 2 };
            let tags: Vec<u32> = (0..names.len()).map(|i| encode_tag(i, local)).collect();
            rt.outgoing(kind, &tags, "hi", &clock)
        };
        let three = || -> Vec<Box<dyn Plugin>> { vec![Box::new(Letter("A", "a", true)), Box::new(Letter("B", "b", false)), Box::new(Letter("C", "c", true))] };
        assert_eq!(run(three(), Outgoing::Send, None), Verdict::Replace("hiabc".into()), "each sees the one before");
        assert_eq!(run(three(), Outgoing::Send, Some("B")), Verdict::Replace("hiac".into()), "a switched-off plugin is passed over");
        let stop: Vec<Box<dyn Plugin>> = vec![Box::new(Letter("A", "a", false)), Box::new(Letter("X", "x", false)), Box::new(Letter("C", "c", false))];
        assert_eq!(run(stop, Outgoing::Send, None), Verdict::Drop, "a cancel stops the message");
        let bug: Vec<Box<dyn Plugin>> = vec![Box::new(Letter("P", "p", false)), Box::new(Letter("C", "c", false))];
        assert_eq!(run(bug, Outgoing::Send, None), Verdict::Replace("hic".into()), "a plugin that panics is passed over");
        assert_eq!(run(vec![Box::new(Letter("N", "", false))], Outgoing::Send, None), Verdict::Keep, "unchanged text is kept");
        assert_eq!(run(three(), Outgoing::Edit, None), Verdict::Replace("hia!b!c!".into()), "edits have their own answer");
    }

    /// Asks before it adds "!", unless the user confirmed its question for this message.
    struct Asker;
    impl Plugin for Asker {
        fn name(&self) -> &'static str { "Asker" }
        fn description(&self) -> &'static str { "" }
        fn options(&self) -> Vec<Opt> { vec![Opt { key: "quiet", title: "", description: "", kind: OptKind::Bool(false) }, Opt { key: "loud", title: "", description: "", kind: OptKind::Bool(false) }] }
        fn live_option(&self, key: &str) -> bool { key == "quiet" }
        fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hook_send(1) }
        fn on_send_at(&self, _: u16, text: &str, clock: &Clock, _: &Config) -> Verdict {
            if clock.confirmed == Some("Asker") { return Verdict::Replace(format!("{text}!")); }
            Verdict::Ask(Question { title: "Sure?", subtitle: None, body: None, confirm: "Yes", cancel: "No", critical: true, dont_show_again: Some("quiet"), resend: true, by: "" })
        }
    }

    #[test]
    fn a_question_stops_the_message_and_names_who_asked() {
        let mut rt = Runtime::new(vec![Box::new(Letter("A", "a", false)), Box::new(Asker), Box::new(Letter("C", "c", false))]);
        let mut host = FakeHost::default();
        for n in ["A", "Asker", "C"] { rt.set_enabled(&mut host, n, true); }
        let tags: Vec<u32> = (0..3).map(|i| encode_tag(i, 1)).collect();
        let clock = Clock::fixed(0, &|_| Some(0));
        match rt.outgoing(Outgoing::Send, &tags, "hi", &clock) {
            Verdict::Ask(q) => assert_eq!((q.by, q.title), ("Asker", "Sure?"), "the runtime names the plugin; nothing after it runs"),
            v => panic!("expected a question, got {v:?}"),
        }
        let yes = Clock { confirmed: Some("Asker"), ..Clock::fixed(0, &|_| Some(0)) };
        assert_eq!(rt.outgoing(Outgoing::Send, &tags, "hi", &yes), Verdict::Replace("hia!c".into()), "sent again: every plugin runs, the asker goes on");
        let other = Clock { confirmed: Some("A"), ..Clock::fixed(0, &|_| Some(0)) };
        assert!(matches!(rt.outgoing(Outgoing::Send, &tags, "hi", &other), Verdict::Ask(_)), "someone else's yes isn't this plugin's");
    }

    #[test]
    fn a_setting_read_at_each_use_changes_without_a_restart() {
        let mut host = FakeHost::default();
        let mut rt = Runtime::new(vec![Box::new(Asker)]);
        rt.set_enabled(&mut host, "Asker", true);
        let started = host.live.clone();
        rt.set_option(&mut host, "Asker", "quiet", Value::Bool(true));
        assert_eq!(host.live, started, "no restart: its hooks stay the ones it had");
        assert_eq!(rt.plugins().next().map(|p| (p.config.bool("quiet"), p.live.clone())), Some((true, vec!["quiet"])));
        rt.set_option(&mut host, "Asker", "loud", Value::Bool(true));
        assert_ne!(host.live, started, "any other setting restarts it, with new hooks");
    }

    /// Takes the sticker off and adds a link (FakeNitro's sticker bypass).
    struct Unstick;
    impl Plugin for Unstick {
        fn name(&self) -> &'static str { "Unstick" }
        fn description(&self) -> &'static str { "" }
        fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hook_send(1) }
        fn on_send_at(&self, _: u16, text: &str, _: &Clock, _: &Config) -> Verdict { Verdict::WithoutSticker(format!("{text} link")) }
    }

    /// Asks for the sticker as a GIF, leaving the text as it is.
    struct Gif;
    impl Plugin for Gif {
        fn name(&self) -> &'static str { "Gif" }
        fn description(&self) -> &'static str { "" }
        fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hook_send(1) }
        fn on_send_at(&self, _: u16, text: &str, _: &Clock, _: &Config) -> Verdict { Verdict::WithStickerGif(text.to_string(), StickerGif { id: 7, size: 160 }) }
    }

    #[test]
    fn a_plugin_can_send_the_sticker_as_a_gif() {
        let facts = StickerFacts {
            premium: 0, server: None, external: true, embed: true, attach: true,
            sticker: StickerFact { id: 7, name: "s".into(), format: 2, available: true, standard: false, server: Some(5) },
        };
        let run = |plugins: Vec<Box<dyn Plugin>>, sticker: Option<&StickerFacts>, kind: Outgoing| {
            let mut rt = Runtime::new(plugins);
            let mut host = FakeHost::default();
            let names: Vec<&'static str> = rt.plugins().map(|p| p.name).collect();
            for n in &names { rt.set_enabled(&mut host, n, true); }
            let tags: Vec<u32> = (0..names.len()).map(|i| encode_tag(i, 1)).collect();
            let clock = Clock { sticker, ..Clock::fixed(0, &|_| Some(0)) };
            rt.outgoing(kind, &tags, "hi", &clock)
        };
        let gif = StickerGif { id: 7, size: 160 };
        assert_eq!(run(vec![Box::new(Gif)], Some(&facts), Outgoing::Send), Verdict::WithStickerGif("hi".into(), gif), "the text unchanged");
        let after: Vec<Box<dyn Plugin>> = vec![Box::new(Gif), Box::new(Letter("A", "a", false))];
        assert_eq!(run(after, Some(&facts), Outgoing::Send), Verdict::WithStickerGif("hia".into(), gif), "later plugins still change the text");
        let before: Vec<Box<dyn Plugin>> = vec![Box::new(Unstick), Box::new(Gif)];
        assert_eq!(run(before, Some(&facts), Outgoing::Send), Verdict::WithStickerGif("hi link".into(), gif), "the GIF wins over a plain take-off");
        let stop: Vec<Box<dyn Plugin>> = vec![Box::new(Gif), Box::new(Letter("X", "x", false))];
        assert_eq!(run(stop, Some(&facts), Outgoing::Send), Verdict::Drop, "a later cancel keeps the sticker, and no GIF is added");
        assert_eq!(run(vec![Box::new(Gif)], None, Outgoing::Send), Verdict::Keep, "no sticker, no GIF");
        assert_eq!(run(vec![Box::new(Gif)], Some(&facts), Outgoing::Edit), Verdict::Keep, "an edit has no sticker");
    }

    #[test]
    fn a_plugin_can_send_the_text_without_its_sticker() {
        let facts = StickerFacts {
            premium: 0, server: None, external: true, embed: true, attach: true,
            sticker: StickerFact { id: 7, name: "s".into(), format: 1, available: true, standard: false, server: Some(5) },
        };
        let run = |plugins: Vec<Box<dyn Plugin>>, sticker: Option<&StickerFacts>| {
            let mut rt = Runtime::new(plugins);
            let mut host = FakeHost::default();
            let names: Vec<&'static str> = rt.plugins().map(|p| p.name).collect();
            for n in &names { rt.set_enabled(&mut host, n, true); }
            let tags: Vec<u32> = (0..names.len()).map(|i| encode_tag(i, 1)).collect();
            let clock = Clock { sticker, ..Clock::fixed(0, &|_| Some(0)) };
            rt.outgoing(Outgoing::Send, &tags, "", &clock)
        };
        let with_after = || -> Vec<Box<dyn Plugin>> { vec![Box::new(Unstick), Box::new(Letter("A", "a", false))] };
        assert_eq!(run(with_after(), Some(&facts)), Verdict::WithoutSticker(" linka".into()), "later plugins see the text with the link");
        let stop: Vec<Box<dyn Plugin>> = vec![Box::new(Unstick), Box::new(Letter("X", "x", false))];
        assert_eq!(run(stop, Some(&facts)), Verdict::Drop, "a later cancel keeps the sticker where it is");
        assert_eq!(run(with_after(), None), Verdict::Replace(" linka".into()), "with no sticker there is none to take off");
    }

    /// A plugin with a hover-toolbar button on even message ids, which undoes one effect when switched off.
    struct Hovering;
    impl Plugin for Hovering {
        fn name(&self) -> &'static str { "Hovering" }
        fn description(&self) -> &'static str { "" }
        fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.hover_button(4, "Clear history", HoverIcon::History) }
        fn hover_button_visible(&self, _: u16, t: &MenuSubject, _: &Config) -> bool { t.message_id.is_some_and(|m| m % 2 == 0) }
        fn on_hover_button(&self, tag: u16, t: &MenuSubject, _: &Config) -> Vec<Effect> {
            vec![Effect::Toast(format!("{tag} on {:?}", t.message_id))]
        }
        fn undo(&self) -> Vec<Effect> { vec![Effect::Toast("undone".into())] }
    }

    #[test]
    fn hover_buttons_follow_their_plugin() {
        let mut rt = Runtime::new(vec![Box::new(Hovering)]);
        let mut host = FakeHost::default();
        let on = |m| MenuSubject { kind: MenuKind::Message, message_id: Some(m), ..MenuSubject::default() };
        assert!(rt.hover_buttons(&on(2)).is_empty() && rt.hover_button_tags().is_empty(), "not running: none");
        rt.set_enabled(&mut host, "Hovering", true);
        let tag = encode_tag(0, 4);
        assert_eq!(rt.hover_buttons(&on(2)), vec![HoverButton { plugin: "Hovering", tag, label: "Clear history", icon: HoverIcon::History }]);
        assert!(rt.hover_buttons(&on(3)).is_empty(), "the plugin says where it shows");
        assert_eq!(rt.hover_button_tags(), vec![tag], "registered, visible or not");
        assert_eq!(rt.on_hover_button(tag, &on(2)), vec![Effect::Toast("4 on Some(2)".into())]);
        assert!(rt.take_undone().is_empty(), "nothing to undo while it runs");
        let g = rt.generation();
        rt.reload(&mut host, &serde_json::json!({ "enabled": { "Hovering": true }, "options": {} }));
        assert!(rt.take_undone().is_empty(), "left running: nothing undone");
        rt.set_enabled(&mut host, "Hovering", false);
        assert!(rt.generation() > g, "a stop is a new generation");
        assert!(rt.hover_buttons(&on(2)).is_empty() && rt.hover_button_tags().is_empty(), "switched off: gone");
        assert!(rt.on_hover_button(tag, &on(2)).is_empty(), "a late click is ignored");
        assert_eq!(rt.take_undone(), vec![Effect::Toast("undone".into())], "switched off: undone (D25)");
        assert!(rt.take_undone().is_empty(), "once");
    }
}
