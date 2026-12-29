//! What MessageClickActions needs of a clicked message, and what it has Discord
//! do with it: open its editor, reply to it, delete it without asking.
//!
//! Stable 2.0.102170 (`vault/Research/Message Click Actions - Actions.md`).
//! Discord has one function for everything its message toolbar, menus and rows
//! do, [`ACTION`] `(&{pane, window, cx}, what, message id, flag)`. Vinny calls
//! that, with the pane updated by gpui as for Discord's own clicks
//! (`question::with_pane`). Its flag is Shift's: a reply without the mention, a
//! delete without the question.
//!
//! The way from the clicked row to its chat pane: the row view holds what its
//! row is drawn with (`+0x120`, then `+0x28`), and that holds a weak handle to
//! the pane. It is believed only if its type is the chat pane's and the pane's
//! own state is the one the row has.
//!
//! The facts come from Discord's cache, by its own functions, with its lock
//! taken and given back here. Nothing is kept and nothing belongs to Vinny. What
//! can't be read is "no", and where "no" would allow more there are no facts at
//! all: the click then does nothing. No text, name or id is logged (D15).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use serde_json::Value;
use vinny::core::{ClickAction, ClickedMessage, MenuKind, MenuSubject, Outgoing};
use vinny_hook::inline::safe_read;

use crate::emoji_facts::{careful, where_to, word, ChannelOf, Location, Lock, Locked, PermissionsIn, Unlock, Where, CHANNEL, EMBED_LINKS, LOCK, PERMISSIONS, UNLOCK};
use crate::question::{self, Waiting};

type Range = (u64, u64, u64);

/// `(&{pane, window, cx}, what, message id, flag)`: a message action.
pub(crate) const ACTION: Range = (0x3af9fdc, 0x3afa4c0, 0x4915f9030a270236);
/// `(cx) -> what the pane's account has`, and `(that) -> &Client`.
const STORE: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const CLIENT_REF: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// `(cache, &message) -> 0 sent (or not loaded), 1 on its way, 2 failed`. Reads
/// only the message's id and its channel's.
const STATE: Range = (0xc6581c8, 0xc65831c, 0xd734bd383ab4290d);

const CALLED: [Range; 8] = [ACTION, STORE, CLIENT_REF, STATE, LOCK, UNLOCK, CHANNEL, PERMISSIONS];

/// Not called by Vinny itself. What `ACTION` goes through for a reply, an edit
/// and a delete (the three steps, the table's lookup, the table's three entries,
/// the pane's own three, the delete's task); then what shows that each layout
/// used below is still this one.
const RELIED_ON: [Range; 25] = [
    (0x3c8edd8, 0x3c8ee60, 0xb910a67a251294de),
    (0x3c8ed68, 0x3c8edd8, 0xb12ece111ceae62a),
    (0x3c8ee90, 0x3c8ef18, 0x7c8d5e978d4e0fa8),
    (0x3acf154, 0x3acf188, 0xbef4fbdc24aefbe2),
    (0x3a00bf8, 0x3a00bfc, 0x608b8a3e6cdf7748),
    (0x3a00bfc, 0x3a00c00, 0x1f5a9485ffcad3ba),
    (0x3a00c08, 0x3a00c0c, 0x5200bc583496f660),
    (0x3ca4a40, 0x3ca4bb4, 0xec566de1d4d6bf29),
    (0x3ca3b5c, 0x3ca4438, 0x7525c92c717325c8),
    (0x3ca2df4, 0x3ca2ed4, 0x84b07ae36981e138),
    (0x3b06c8c, 0x3b06dd0, 0xdd9dfc9cd8169f2d),
    (0x3bea8ec, 0x3bea9e4, 0x906afa3a5d6e6bea), // the message in the pane's list
    (0x39ccc2c, 0x39ccca8, 0x97036b2678b32e4e), // a row's own call of `ACTION`, with Shift; the pane's state
    (0x39491c4, 0x3949c1c, 0x8c390bdee95530ba), // the row view's draw
    (0x3bf45f8, 0x3bf5914, 0x2fb10ce74428fad1), // the pane's list makes what a row is drawn with
    (0x39dd840, 0x39ddc08, 0x08b0a49565e58474), // a copy of that
    (0x395adbc, 0x395ae34, 0xedfa65e07fd37bc0), // the end of that: the same for the list's and the row view's
    (0x3af7944, 0x3af7a58, 0xafcfe7ff06fc5e3d), // the use of its handle to the pane, and the pane's type
    (0x3941af8, 0x3941bec, 0xa3295ab4ed596e05), // the pane's state from a row
    (0x39dc4bc, 0x39dc5b8, 0x818e463cd88834ab), // "is this message being edited"
    (0xa8fbe7c, 0xa8fbf50, 0x8cc8c765ee083da6), // "may edit": you, the author, the types
    (0xe22b734, 0xe22ba38, 0x74a7b867334f23d3), // "may reply": the types, the flag, Send Messages (threads too)
    (0xa8fc5a0, 0xa8fc5f0, 0x2a999dc6bb91dd48), // "yours or your app's"
    (0x3a07120, 0x3a072b0, 0xe1df759c439310fa), // Discord's own update of the pane from a row
    (0x3a0e564, 0x3a0e614, 0x4fed229740470d03), // "may delete without asking", for a failed message
];

/// `ACTION`'s jump table: a byte per action, times 4, from the place after it.
const JUMPS: u64 = 0x10cc184f;
const JUMPS_FROM: u64 = 0x3afa048;
pub(crate) const REPLY: u8 = 0;
const EDIT: u8 = 1;
const DELETE: u8 = 12;
const PLACES: [(u8, u64); 3] = [(REPLY, 0x3afa048), (EDIT, 0x3afa23c), (DELETE, 0x3afa150)];
/// The pane's table of message actions: reply, edit and delete in it.
const TABLE: u64 = 0x19f50050;
const ENTRIES: [(u64, u64); 3] = [(0x0, 0x3a00bf8), (0x10, 0x3a00bfc), (0x28, 0x3a00c08)];

/// In the row view: its message, and (a shared cell) what it is drawn with.
const ROW_MESSAGE: u64 = 0x88;
const ROW_HOST: u64 = 0x120;
/// In that cell: the row's part from the pane's list, a counted pointer.
const HOST_PART: u64 = 0x28;
/// What a counted pointer points to comes after its two counters.
const COUNTED: u64 = 0x10;
/// In the row's part: a byte that says a pane's handle follows, the handle (id,
/// map, type), and the pane's state.
const PART_KIND: usize = 0x28;
const PART_PANE: usize = 0x30;
const PART_STATE: usize = 0xa8;
const FROM_A_PANE: u8 = 1;
/// The chat pane's type, as gpui numbers it.
const PANE_TYPE: [u64; 2] = [0x937a_9962_871a_7551, 0xc359_8759_dffd_884c];

/// In the chat pane: whether it shows a channel, that channel, its state.
const PANE_SHOWS: u64 = 0x0;
const PANE_CHANNEL: u64 = 0x8;
const PANE_STATE: u64 = 0x1aa0;
/// In the state: the message being edited, and its editor (0: none).
const EDITED: u64 = 0x1cb0;
const EDITOR: u64 = 0x1cb8;

/// The cache's allocation in the client.
const CLIENT_CACHE: u64 = 0x7d8;
/// In the cache: whether there is a signed-in user (2: no), and who.
const ME: u64 = 0x3870;
const NOBODY: u64 = 2;
const MY_ID: u64 = 0x3898;
/// In a message: its id and its channel, all that `STATE` reads.
const MESSAGE_ID: usize = 0x1e8;
const MESSAGE_CHANNEL: usize = 0x1f0;

const SEND_MESSAGES: u64 = 1 << 11;
const MANAGE_MESSAGES: u64 = 1 << 13;
const EPHEMERAL: u64 = 1 << 6;

static HERE: Location = Location::of(b"vinny/message_actions.rs\0");

/// Where a click on a message was. The numbers are Discord's addresses, good
/// only while its mouse event is handled.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    pub message: u64,
    /// The row view, by its gpui entity id.
    pub row: u64,
    /// Where it was when it last drew: only a hint, it isn't read.
    #[allow(dead_code)]
    pub row_view: u64,
    pub window: u64,
    pub app: u64,
}

pub(crate) type Action = unsafe extern "C-unwind" fn(*const [u64; 3], u8, u64, u32);
type Store = unsafe extern "C-unwind" fn(*const [u64; 5]) -> u64;
type ClientRef = unsafe extern "C-unwind" fn(u64) -> u64;
type StateOf = unsafe extern "C-unwind" fn(u64, *const Bare) -> u32;

/// Discord's functions, where they are in this process.
#[derive(Clone, Copy)]
struct Discord {
    action: Action,
    store: Store,
    client_ref: ClientRef,
    state: StateOf,
    lock: Lock,
    unlock: Unlock,
    channel: ChannelOf,
    permissions: PermissionsIn,
}

static DISCORD: OnceLock<Discord> = OnceLock::new();

/// Whether this is the build whose rows and panes Vinny knows.
pub(crate) fn ready() -> bool { DISCORD.get().is_some() }

/// A message with nothing but its id and channel, for `STATE`.
#[repr(C, align(8))]
struct Bare([u8; 0x300]);

impl Bare {
    fn new(channel: u64, id: u64) -> Bare {
        let mut b = Bare([0; 0x300]);
        b.0[MESSAGE_ID..MESSAGE_ID + 8].copy_from_slice(&id.to_le_bytes());
        b.0[MESSAGE_CHANNEL..MESSAGE_CHANNEL + 8].copy_from_slice(&channel.to_le_bytes());
        b
    }
}

fn read(at: u64) -> Option<u64> { safe_read(at, 8).and_then(|b| word(&b, 0)) }
fn pointer(at: u64) -> Option<u64> { read(at).filter(|p| *p > 0x1000 && p.is_multiple_of(8)) }

/// What a row says about its pane: the pane's gpui handle and its state.
#[derive(Debug, PartialEq)]
pub(crate) struct Origin { entity: [u64; 4], state: u64 }

/// The row view at `row` as its last draw left it, if it is `message`'s and
/// comes from a chat pane's list (a pinned message or a search result doesn't).
pub(crate) fn origin(row: u64, message: u64) -> Result<Origin, &'static str> {
    if read(row + ROW_MESSAGE) != Some(message) { return Err("the row shows another message now"); }
    let odd = "the row isn't what Vinny expects";
    let host = pointer(row + ROW_HOST).ok_or(odd)?;
    let part = pointer(host + HOST_PART).ok_or("the row has nothing from its chat")?;
    let b = safe_read(part + COUNTED, 0xb0).ok_or(odd)?;
    if b[PART_KIND] != FROM_A_PANE { return Err("the row isn't a chat's own"); }
    let w = |i: usize| word(&b, PART_PANE + i * 8).ok_or(odd);
    let entity = [w(0)?, w(1)?, w(2)?, w(3)?];
    if entity[2..] != PANE_TYPE { return Err("the row belongs to something else than a chat pane"); }
    if entity[0] as u32 == 0 || matches!(entity[1], 0 | u64::MAX) { return Err(odd); }
    let state = word(&b, PART_STATE).filter(|s| *s > 0x1000 && s.is_multiple_of(8)).ok_or(odd)?;
    Ok(Origin { entity, state })
}

/// The channel the pane at `pane` shows, if it is the pane whose state the row has.
fn channel_of_pane(pane: u64, state: u64) -> Result<u64, &'static str> {
    if read(pane + PANE_STATE) != Some(state) { return Err("the row's chat pane isn't what Vinny expects"); }
    if read(pane + PANE_SHOWS).is_none_or(|kind| kind as u32 != 1) { return Err("the chat pane shows no channel"); }
    read(pane + PANE_CHANNEL).filter(|c| *c != 0).ok_or("the chat pane shows no channel")
}

/// Whether the pane with this `state` has `message` open for editing.
fn editing(state: u64, message: u64) -> Result<bool, &'static str> {
    let odd = "the message being edited can't be read";
    let editor = safe_read(state + EDITOR, 4).ok_or(odd)?;
    Ok(editor != [0; 4] && read(state + EDITED).ok_or(odd)? == message)
}

/// A message open for editing: its chat pane (gpui id) with its state, and the editor (gpui id).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Open { pub message: u64, pub editor: u64, pane: u64, state: u64 }

/// The row view at `row`, if its message is being edited in it.
pub(crate) fn open_in_row(row: u64, message: u64) -> Option<Open> {
    let Origin { entity, state } = origin(row, message).ok()?;
    if !editing(state, message).ok()? { return None; }
    Some(Open { message, editor: read(state + EDITOR)?, pane: entity[0], state })
}

/// The message being edited in the chat pane at `pane`.
pub(crate) fn open_in_pane(pane: u64) -> Option<u64> {
    let state = pointer(pane + PANE_STATE)?;
    channel_of_pane(pane, state).ok()?;
    let message = read(state + EDITED)?;
    editing(state, message).ok()?.then_some(message)
}

impl Open {
    /// Whether its pane still shows a channel and still edits the message in the same editor.
    ///
    /// # Safety
    /// As [`pane_of`].
    pub(crate) unsafe fn still(&self, app: u64) -> bool {
        unsafe { question::entity(app, self.pane) }.is_some_and(|(pane, _)| channel_of_pane(pane, self.state).is_ok())
            && self.is_with(self.editor)
    }

    /// Whether the message is being edited now, and in the text box `editor`.
    pub(crate) fn is_with(&self, editor: u64) -> bool {
        editor == self.editor && editing(self.state, self.message) == Ok(true) && read(self.state + EDITOR) == Some(editor)
    }
}

/// The chat pane a click was in, and its state.
///
/// # Safety
/// On Discord's UI thread with its App, the row's and the pane's views not being updated.
pub(crate) unsafe fn pane_of(ctx: &Ctx) -> Result<(Waiting, u64), &'static str> {
    let (row, _) = unsafe { question::entity(ctx.app, ctx.row) }.ok_or("the clicked row is gone")?;
    let Origin { entity, state } = origin(row, ctx.message)?;
    let (pane, _) = unsafe { question::entity(ctx.app, entity[0]) }.ok_or("the clicked row's chat is gone")?;
    let channel = channel_of_pane(pane, state)?;
    Ok((Waiting { kind: Outgoing::Edit, pane, entity, channel }, state))
}

/// What Discord's cache says of a message, as its own JSON.
#[derive(Debug, Default, PartialEq)]
struct Said { mine: bool, my_app: bool, replyable: bool }

/// An id, which JSON has as text.
fn id(v: &Value) -> Option<u64> { v.as_u64().or_else(|| v.as_str()?.parse().ok()).filter(|i| *i != 0) }

/// The message types Discord lets you reply to (its "may reply", `+0xe22b734`).
pub(crate) fn can_be_replied_to(kind: u64) -> bool { matches!(kind, 0 | 7 | 19 | 20 | 23..=25 | 32..=42 | 45 | 46 | 69) }

fn said(json: &str, message: u64, me: u64) -> Option<Said> {
    let v: Value = serde_json::from_str(json).ok()?;
    if id(&v["id"]) != Some(message) { return None; }
    // Discord leaves no flags out as 0; anything but a number isn't known.
    let shown_to_all = match &v["flags"] { Value::Null => true, f => f.as_u64().is_some_and(|f| f & EPHEMERAL == 0) };
    Some(Said {
        mine: id(&v["author"]["id"]) == Some(me),
        // "1": the app is installed for a user, and that is who.
        my_app: id(&v["interaction_metadata"]["authorizing_integration_owners"]["1"]) == Some(me),
        replyable: v["type"].as_u64().is_some_and(can_be_replied_to) && shown_to_all,
    })
}

/// Whether MessageLogger kept the message after a delete, for the account `me`
/// whose chat it is. `None` if the looks Vinny has are for another account, or
/// it isn't known which.
fn deleted(kept: bool, any: bool, screen: Option<u64>, me: u64) -> Option<bool> {
    match screen {
        Some(s) if s == me => Some(kept),
        _ if !any => Some(false),
        _ => None,
    }
}

/// You, where the chat is, and whether the message is Discord's already.
///
/// # Safety
/// `cache` is the client's cache, on a thread that may take its lock now.
unsafe fn place(d: &Discord, cache: u64, channel: u64, message: u64) -> Result<(u64, Where, bool), &'static str> {
    let locked = unsafe { Locked::new(d.lock, d.unlock, cache, &HERE) };
    let cache = locked.cache();
    let me = careful(|| {
        let who = read(cache + ME).ok_or("your account can't be read")?;
        if who == NOBODY { return Err("Discord doesn't know your account yet"); }
        read(cache + MY_ID).filter(|i| *i != 0).ok_or("your account can't be read")
    })?;
    let at = unsafe { where_to(d.channel, d.permissions, cache, channel) }?;
    let sent = unsafe { (d.state)(cache, &Bare::new(channel, message)) } as u8 == 0;
    Ok((me, at, sent))
}

/// You, and whether you may embed links in `channel` (always in a private one), for `client` (a
/// `&Client`). Takes the cache's lock: never on a thread that has it.
pub(crate) fn may_embed(client: u64, channel: u64, message: u64) -> Option<(u64, bool)> {
    let d = DISCORD.get()?;
    let cache = crate::cached_messages::cache_of(client)?;
    // SAFETY: Discord's functions, checked by `install`; the lock is this thread's to take.
    let (me, at, _) = unsafe { place(d, cache, channel, message) }.ok()?;
    Some((me, at.may(EMBED_LINKS)))
}

/// What a key needs to start a reply or an edit in a chat pane, with no click.
pub(crate) struct InPane { pub pane: Waiting, pub client: u64, pub me: u64, pub may_send: bool, pub editing: Option<u64> }

/// The chat of the row `ctx` names, or why not. Where [`facts`] is called from, and on the main
/// queue.
///
/// # Safety
/// As [`pane_of`].
pub(crate) unsafe fn in_pane(ctx: &Ctx) -> Result<InPane, &'static str> {
    let d = DISCORD.get().ok_or("Discord's message actions aren't what Vinny knows")?;
    let (pane, state) = unsafe { pane_of(ctx) }?;
    let [e0, e1, e2, e3] = pane.entity;
    let client = unsafe { (d.client_ref)((d.store)(&[ctx.app, e0, e1, e2, e3])) };
    let cache = crate::cached_messages::cache_of(client).ok_or("Discord's cache isn't where Vinny expects it")?;
    let (me, at, _) = unsafe { place(d, cache, pane.channel, ctx.message) }?;
    let edited = read(state + EDITED).ok_or("the message being edited can't be read")?;
    let editing = editing(state, edited)?.then_some(edited);
    // In a private channel you may always send.
    let may_send = at.server.is_none() || at.may(SEND_MESSAGES);
    Ok(InPane { pane, client, me, may_send, editing })
}

/// Discord's reply (`mention`: with the ping) or, with `edit`, its editor, for `message`.
///
/// # Safety
/// Inside an update of the pane `pane` with its `cx` ([`question::with_pane`]).
pub(crate) unsafe fn start(pane: u64, window: u64, cx: &[u64; 5], edit: bool, message: u64, mention: bool) {
    let Some(d) = DISCORD.get() else { return };
    let place = [pane, window, cx.as_ptr() as u64];
    unsafe { (d.action)(&place, if edit { EDIT } else { REPLY }, message, u32::from(!edit && !mention)) }
}

/// The facts, put together. In a DM there is nothing to manage.
fn put_together(message: u64, channel: u64, at: &Where, said: &Said, sent: bool, editing: bool, deleted: bool) -> ClickedMessage {
    ClickedMessage {
        id: message,
        channel,
        guild: at.server,
        mine: said.mine,
        my_app: said.my_app,
        sent,
        editing,
        deleted,
        replyable: said.replyable,
        can_send: at.may(SEND_MESSAGES),
        can_manage: at.server.is_some() && at.bits & MANAGE_MESSAGES != 0,
    }
}

unsafe fn find_out(d: &Discord, ctx: &Ctx) -> Result<ClickedMessage, &'static str> {
    let (pane, state) = unsafe { pane_of(ctx) }?;
    let editing = editing(state, ctx.message)?;
    let [e0, e1, e2, e3] = pane.entity;
    // gpui's `Context` of the pane. Only read, for the account the pane belongs to.
    let client = unsafe { (d.client_ref)((d.store)(&[ctx.app, e0, e1, e2, e3])) };
    let cache = pointer(client).and_then(|inner| pointer(inner + CLIENT_CACHE)).ok_or("Discord's cache isn't where Vinny expects it")?;
    let (me, at, sent) = unsafe { place(d, cache, pane.channel, ctx.message) }?;
    let (_, json) = crate::cached_messages::message(client, pane.channel, false, ctx.message).ok_or("Discord hasn't this message loaded")?;
    let said = said(&json, ctx.message, me).ok_or("the message isn't what Vinny expects")?;
    let deleted = deleted(crate::message_row::kept_delete(ctx.message), crate::message_row::any_deleted(), crate::gateway::screen_account(), me)
        .ok_or("it isn't known whether the message was deleted")?;
    Ok(put_together(ctx.message, pane.channel, &at, &said, sent, editing, deleted))
}

/// Each reason once: a click can come any number of times.
fn once(why: &'static str) {
    static SAID: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&why) { return; }
    said.push(why);
    drop(said);
    crate::log(&format!("message clicks: {why}; nothing is done"));
}

/// What is known about the clicked message. `None`: too little, do nothing.
///
/// Call it from the mouse event, on Discord's UI thread: no view being updated,
/// and the cache's lock not held.
pub fn facts(ctx: &Ctx) -> Option<ClickedMessage> {
    let d = DISCORD.get()?;
    // SAFETY: Discord's functions, checked by `install`; the caller is the mouse event.
    match catch_unwind(AssertUnwindSafe(|| unsafe { find_out(d, ctx) })) {
        Ok(Ok(m)) => Some(m),
        Ok(Err(why)) => { once(why); None }
        Err(_) => { once("Vinny failed while reading the message"); None }
    }
}

/// `ACTION`'s action and flag.
fn asked(action: ClickAction) -> Option<(u8, u32)> {
    match action {
        ClickAction::Edit => Some((EDIT, 0)),
        ClickAction::Reply { mention } => Some((REPLY, u32::from(!mention))),
        ClickAction::Delete => Some((DELETE, 1)),
        ClickAction::Forget => None,
    }
}

/// Whether `m`'s facts allow `action`: a last look, whoever decided.
fn allowed(m: &ClickedMessage, action: ClickAction) -> bool {
    let deletable = m.mine || m.my_app || m.can_manage;
    match action {
        ClickAction::Edit => m.mine && !m.deleted,
        ClickAction::Reply { .. } => !m.deleted,
        ClickAction::Delete => deletable && !m.deleted,
        ClickAction::Forget => deletable && m.deleted,
    }
}

/// MessageLogger's own "Clear history" button on the message: it drops its
/// record, the look, and Discord's copy (`forget.rs`), on Vinny's thread.
fn forget(message: u64) -> Result<(), &'static str> {
    let subject = MenuSubject { kind: MenuKind::Message, message_id: Some(message), me: crate::gateway::screen_account(), ..Default::default() };
    let tag = crate::native::hover_buttons(subject.clone()).iter().find(|b| b.plugin == "MessageLogger").map(|b| b.tag);
    crate::native::hover_click(tag.ok_or("MessageLogger has nothing to clear on this message (or not yet)")?, subject);
    Ok(())
}

unsafe fn carry_out(d: &Discord, ctx: &Ctx, m: &ClickedMessage, action: ClickAction) -> Result<(), &'static str> {
    if m.id != ctx.message || !allowed(m, action) { return Err("the message doesn't allow that"); }
    let Some((what, flag)) = asked(action) else { return forget(m.id) };
    let (pane, _) = unsafe { pane_of(ctx) }?;
    if pane.channel != m.channel { return Err("the chat shows another channel now"); }
    // SAFETY: the pane is leased by gpui and `cx` is its Context, as `ACTION` gets them from
    // Discord. It takes no ownership: its first argument is borrowed, the rest are numbers.
    unsafe {
        question::with_pane(ctx.app, &pane, &mut |pane, cx| {
            let place = [pane, ctx.window, cx.as_ptr() as u64];
            (d.action)(&place, what, m.id, flag);
        })
    }
}

/// Has Discord do `action` with the message `m`, which [`facts`] gave for the
/// same click. Same place to call it from; Discord takes its cache's lock itself.
pub fn act(ctx: &Ctx, m: &ClickedMessage, action: ClickAction) {
    let Some(d) = DISCORD.get() else { return };
    // SAFETY: as in `facts`.
    match catch_unwind(AssertUnwindSafe(|| unsafe { carry_out(d, ctx, m, action) })) {
        Ok(Ok(())) => {}
        Ok(Err(why)) => once(why),
        Err(_) => once("Vinny failed while handing the click to Discord"),
    }
}

/// Where Discord's message action is, once [`install`] knows it. For `reply_ping.rs`.
pub(crate) fn action() -> Option<usize> { DISCORD.get().map(|d| d.action as usize) }

fn relied_on() -> impl Iterator<Item = Range> { CALLED.into_iter().chain(RELIED_ON) }

/// Finds Discord's functions if this is the build Vinny knows. Patches nothing.
/// `question` and `cached_messages` must have found theirs too: without them
/// there are no facts.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(range) = relied_on().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    let base = m.text_base + slide;
    // The two tables aren't code, so no hash covers them.
    let jumps = safe_read(base + JUMPS, 13).ok_or("Discord's list of message actions can't be read")?;
    if PLACES.iter().any(|(what, to)| JUMPS_FROM + u64::from(jumps[*what as usize]) * 4 != *to) {
        return Err("Discord's list of message actions isn't what Vinny knows".into());
    }
    if ENTRIES.iter().any(|(at, to)| read(base + TABLE + at) != Some(base + to)) {
        return Err("the chat pane's table of message actions isn't what Vinny knows".into());
    }
    let at = |r: Range| (base + r.0) as usize;
    // SAFETY: each is the function its type says, by the hashes above.
    let discord = unsafe {
        Discord {
            action: std::mem::transmute::<usize, Action>(at(ACTION)),
            store: std::mem::transmute::<usize, Store>(at(STORE)),
            client_ref: std::mem::transmute::<usize, ClientRef>(at(CLIENT_REF)),
            state: std::mem::transmute::<usize, StateOf>(at(STATE)),
            lock: std::mem::transmute::<usize, Lock>(at(LOCK)),
            unlock: std::mem::transmute::<usize, Unlock>(at(UNLOCK)),
            channel: std::mem::transmute::<usize, ChannelOf>(at(CHANNEL)),
            permissions: std::mem::transmute::<usize, PermissionsIn>(at(PERMISSIONS)),
        }
    };
    let _ = DISCORD.set(discord);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emoji_facts::{Guard, CACHE_LOCK};
    use std::cell::Cell;

    const ROW_AT: usize = 0x200;

    /// A row view, its cell, its part, a pane and its state, as Discord lays them out.
    struct World { row: Vec<u64>, host: Vec<u64>, part: Vec<u64>, pane: Vec<u64>, state: Vec<u64> }
    impl World {
        fn new() -> World {
            let mut w = World { row: vec![0; ROW_AT / 8], host: vec![0; 8], part: vec![0; 0x130 / 8], pane: vec![0; 0x1b00 / 8], state: vec![0; 0x20d8 / 8] };
            w.row[ROW_MESSAGE as usize / 8] = 77;
            w.row[ROW_HOST as usize / 8] = w.host.as_ptr() as u64;
            w.host[HOST_PART as usize / 8] = w.part.as_ptr() as u64;
            w.set(PART_KIND, 1);
            w.set(PART_PANE, 5 | 3 << 32);
            w.set(PART_PANE + 8, 0x5000);
            w.set(PART_PANE + 16, PANE_TYPE[0]);
            w.set(PART_PANE + 24, PANE_TYPE[1]);
            let state = w.state.as_ptr() as u64;
            w.set(PART_STATE, state);
            w.pane[0] = 1;
            w.pane[1] = 42;
            w.pane[PANE_STATE as usize / 8] = state;
            w
        }
        fn set(&mut self, at: usize, v: u64) { self.part[(COUNTED as usize + at) / 8] = v; }
        fn row(&self) -> u64 { self.row.as_ptr() as u64 }
        fn origin(&self) -> Result<Origin, &'static str> { origin(self.row(), 77) }
    }

    #[test]
    fn a_row_leads_to_its_chat_pane_only() {
        let w = World::new();
        let state = w.state.as_ptr() as u64;
        assert_eq!(w.origin(), Ok(Origin { entity: [5 | 3 << 32, 0x5000, PANE_TYPE[0], PANE_TYPE[1]], state }));
        assert_eq!(channel_of_pane(w.pane.as_ptr() as u64, state), Ok(42));
        assert!(origin(w.row(), 78).is_err(), "the row was reused for another message");
        assert!(origin(0x10, 77).is_err(), "nothing there");
        for (at, bad) in [(PART_KIND, 0), (PART_KIND, 0xff), (PART_PANE, 0), (PART_PANE + 8, u64::MAX), (PART_PANE + 16, 1), (PART_PANE + 24, 1), (PART_STATE, u64::MAX), (PART_STATE, 0)] {
            let mut w = World::new();
            w.set(at, bad);
            assert!(w.origin().is_err(), "{at:#x} = {bad:#x}");
        }
        let mut w = World::new();
        w.host[HOST_PART as usize / 8] = 0;
        assert!(w.origin().is_err());
    }

    #[test]
    fn a_pane_that_is_not_the_rows_is_refused() {
        let mut w = World::new();
        let (pane, state) = (w.pane.as_ptr() as u64, w.state.as_ptr() as u64);
        assert!(channel_of_pane(pane, state + 8).is_err(), "another pane's state");
        w.pane[0] = 0;
        assert!(channel_of_pane(pane, state).is_err(), "no channel on screen");
        assert!(channel_of_pane(0x10, state).is_err());
    }

    #[test]
    fn an_edit_box_is_known_by_its_editor() {
        let mut w = World::new();
        assert_eq!(open_in_row(w.row(), 77), None, "nothing is edited");
        (w.state[EDITED as usize / 8], w.state[EDITOR as usize / 8]) = (77, 9 << 32 | 5);
        let open = open_in_row(w.row(), 77).unwrap();
        assert!(open.is_with(9 << 32 | 5));
        assert!(!open.is_with(9 << 32 | 6) && !open.is_with(8 << 32 | 5) && !open.is_with(0), "another text box, as the message box");
        w.state[EDITOR as usize / 8] = 0;
        assert!(!open.is_with(9 << 32 | 5), "closed");
        (w.state[EDITED as usize / 8], w.state[EDITOR as usize / 8]) = (78, 9 << 32 | 5);
        assert!(!open.is_with(9 << 32 | 5) && open_in_row(w.row(), 77).is_none(), "another message is edited");
    }

    #[test]
    fn only_the_open_editor_counts_as_editing() {
        let mut w = World::new();
        let state = w.state.as_ptr() as u64;
        w.state[EDITED as usize / 8] = 77;
        assert_eq!(editing(state, 77), Ok(false), "closed: the id is an old one");
        w.state[EDITOR as usize / 8] = 9;
        assert_eq!(editing(state, 77), Ok(true));
        assert_eq!(editing(state, 78), Ok(false), "another message is");
        assert!(editing(0x10, 77).is_err(), "unreadable is not \"no\"");
    }

    #[test]
    fn what_the_message_says() {
        let of = |json: &str| said(json, 1, 9);
        assert_eq!(of(r#"{"id":"1","type":0,"flags":0,"author":{"id":"9"}}"#), Some(Said { mine: true, my_app: false, replyable: true }));
        assert_eq!(of(r#"{"id":"1","type":19,"author":{"id":"8"}}"#), Some(Said { replyable: true, ..Default::default() }));
        assert_eq!(of(r#"{"id":"1","type":20,"flags":64,"author":{"id":"8"}}"#), Some(Said::default()), "only you see it");
        assert_eq!(of(r#"{"id":"1","type":3,"author":{"id":"8"}}"#), Some(Said::default()), "a call");
        assert_eq!(of(r#"{"id":"1"}"#), Some(Said::default()), "nothing known, nothing allowed");
        assert_eq!(of(r#"{"id":"1","type":0,"flags":"x"}"#), Some(Said::default()));
        let app = |owners: &str| of(&format!(r#"{{"id":"1","type":20,"author":{{"id":"8"}},"interaction_metadata":{{"authorizing_integration_owners":{owners}}}}}"#)).unwrap().my_app;
        assert!(app(r#"{"1":"9"}"#) && app(r#"{"0":"5","1":"9"}"#));
        assert!(!app(r#"{"1":"7"}"#) && !app(r#"{"0":"9"}"#) && !app("{}"));
        assert_eq!(of(r#"{"id":"2","type":0,"author":{"id":"9"}}"#), None, "another message");
        assert_eq!(of("nonsense"), None);
    }

    /// Discord's own check, from its masks: `0x4000_00c0_0007_3001` from type 7 on, 0, and 32 to 42.
    #[test]
    fn the_types_are_those_of_discords_mask() {
        for kind in 0..256u64 {
            let masked = (7..=69).contains(&kind) && 0x4000_00c0_0007_3001u64 >> (kind - 7) & 1 == 1;
            assert_eq!(can_be_replied_to(kind), masked || kind == 0 || (32..43).contains(&kind), "{kind}");
        }
    }

    #[test]
    fn a_delete_of_another_account_is_not_guessed() {
        assert_eq!(deleted(true, true, Some(9), 9), Some(true));
        assert_eq!(deleted(false, true, Some(9), 9), Some(false));
        assert_eq!(deleted(false, true, Some(8), 9), None);
        assert_eq!(deleted(false, true, None, 9), None);
        assert_eq!(deleted(false, false, None, 9), Some(false), "MessageLogger kept nothing at all");
    }

    #[test]
    fn permissions_count_in_servers_only() {
        let of = |server, bits| put_together(1, 2, &Where { server, bits, thread: false }, &Said::default(), true, false, false);
        let m = of(Some(3), SEND_MESSAGES | MANAGE_MESSAGES);
        assert!(m.can_send && m.can_manage && m.guild == Some(3));
        let m = of(Some(3), 0);
        assert!(!m.can_send && !m.can_manage);
        let m = of(None, u64::MAX);
        assert!(m.can_send && !m.can_manage, "a DM: you can't delete the other's messages");
    }

    #[test]
    fn what_discord_is_asked() {
        assert_eq!(asked(ClickAction::Edit), Some((1, 0)));
        assert_eq!(asked(ClickAction::Reply { mention: true }), Some((0, 0)));
        assert_eq!(asked(ClickAction::Reply { mention: false }), Some((0, 1)));
        assert_eq!(asked(ClickAction::Delete), Some((12, 1)), "1: without the question");
        assert_eq!(asked(ClickAction::Forget), None, "not Discord's: MessageLogger's");
    }

    #[test]
    fn nothing_is_done_that_the_facts_do_not_allow() {
        use ClickAction::*;
        let none = ClickedMessage::default();
        assert!(!allowed(&none, Delete) && !allowed(&none, Forget) && !allowed(&none, Edit));
        for m in [ClickedMessage { mine: true, ..none }, ClickedMessage { my_app: true, ..none }, ClickedMessage { can_manage: true, ..none }] {
            assert!(allowed(&m, Delete) && !allowed(&m, Forget));
            let kept = ClickedMessage { deleted: true, ..m };
            assert!(allowed(&kept, Forget) && !allowed(&kept, Delete) && !allowed(&kept, Edit) && !allowed(&kept, Reply { mention: true }));
        }
        assert!(allowed(&none, Reply { mention: true }));
    }

    thread_local! { static HELD: Cell<(u32, u32)> = const { Cell::new((0, 0)) }; }
    static RECORD: [u64; 0x20] = { let mut r = [0; 0x20]; r[0] = 1; r[1] = 3; r };

    /// The lock is given back, also when the place isn't known, and `STATE` gets the ids.
    #[test]
    fn the_lock_is_always_given_back() {
        unsafe extern "C-unwind" fn action(_: *const [u64; 3], _: u8, _: u64, _: u32) {}
        unsafe extern "C-unwind" fn store(_: *const [u64; 5]) -> u64 { 0 }
        unsafe extern "C-unwind" fn client_ref(_: u64) -> u64 { 0 }
        unsafe extern "C-unwind" fn state(_: u64, m: *const Bare) -> u32 {
            let b = unsafe { &(*m).0 };
            assert_eq!((word(b, 0x1e8), word(b, 0x1f0)), (Some(77), Some(42)));
            // Only the low byte is the answer.
            0xab00
        }
        unsafe extern "C-unwind" fn lock(lock: u64, _: *const Location) -> Guard { HELD.with(|h| h.set((h.get().0 + 1, h.get().1))); Guard { lock, note: [0; 3] } }
        unsafe extern "C-unwind" fn unlock(_: *mut Guard) { HELD.with(|h| h.set((h.get().0, h.get().1 + 1))); }
        unsafe extern "C-unwind" fn channel(_: u64, id: *const u64) -> u64 { if unsafe { *id } == 42 { RECORD.as_ptr() as u64 } else { 0 } }
        unsafe extern "C-unwind" fn permissions(_: u64, _: u64) -> u64 { 1 << 10 | SEND_MESSAGES }
        let d = Discord { action, store, client_ref, state, lock, unlock, channel, permissions };
        let mut cache = vec![0u64; 0x3b00 / 8];
        let start = cache.as_ptr() as u64;
        let slot = |at: u64| ((CACHE_LOCK + 0x10 + at) / 8) as usize;
        cache[slot(ME)] = NOBODY;
        assert!(unsafe { place(&d, start, 42, 77) }.is_err(), "signed out");
        (cache[slot(ME)], cache[slot(MY_ID)]) = (1, 9);
        let (me, at, sent) = unsafe { place(&d, start, 42, 77) }.unwrap();
        assert_eq!((me, at.server, at.may(SEND_MESSAGES), sent), (9, Some(3), true, true));
        assert!(unsafe { place(&d, start, 43, 77) }.is_err(), "a channel Discord doesn't know");
        assert_eq!(HELD.with(Cell::get), (3, 3));
    }

    #[test]
    fn without_discords_functions_nothing_happens() {
        let ctx = Ctx { message: 1, row: 1, row_view: 0, window: 0, app: 0 };
        assert_eq!(facts(&ctx), None);
        act(&ctx, &ClickedMessage { id: 1, mine: true, ..Default::default() }, ClickAction::Delete);
    }

    /// The addresses are this build's, and what the calls rest on is there: on the frozen Discord.
    #[test]
    #[ignore = "needs the frozen Discord"]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in relied_on() { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
        let mut flipped = ACTION;
        flipped.2 ^= 1;
        assert_ne!(crate::settings_menu::section_hash(&m, flipped), Some(flipped.2));

        let text = m.section("__TEXT", "__text").unwrap();
        let place = |o: u64| (text.offset + o + m.text_base - text.addr) as usize;
        let at = |o: u64| u32::from_le_bytes(file[place(o)..place(o) + 4].try_into().unwrap());
        for (what, to) in PLACES { assert_eq!(JUMPS_FROM + u64::from(file[place(JUMPS) + what as usize]) * 4, to, "action {what}"); }
        assert_eq!(at(0x3afa3f0), 0x5200_0102, "eor w2, w8, #1 (the mention: neither the flag nor yourself)");
        assert_eq!(at(0x3ca2e20) & 0xfff8_001f, 0x3600_0003, "tbz w3, #0 (the delete's flag: no question)");
        assert_eq!(at(0x3bf5294), 0xf94d_5268, "ldr x8, [x19, #0x1aa0] (the pane's state, given to the row)");
        assert_eq!(at(0x39dc4fc), 0xb95c_b809, "ldr w9, [x0, #0x1cb8] (the editor)");
        assert_eq!(at(0x39dc504), 0xf94e_5a69, "ldr x9, [x19, #0x1cb0] (what it edits)");
        // Both ends of the row's part: the list drops it with the row view's function.
        let bl = |o: u64| { let w = at(o); assert_eq!(w >> 26, 0b100101, "+{o:#x}"); (o as i64 + ((w << 6) as i32 >> 4) as i64) as u64 };
        assert_eq!((bl(0x3bf5704), bl(0x39493dc)), (0x395adbc, 0x395adbc));
    }
}
