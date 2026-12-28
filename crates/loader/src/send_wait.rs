//! A message that waits for the web and is then sent: a plugin's [`Verdict::Wait`] (Translate's
//! Auto Translate), as Vencord's awaited pre-send listener.
//!
//! Research and the decisions: `vault/Research/Translate Send.md`. Stable 2.0.102170.
//!
//! 1. **Enter.** `send_hook.rs` asks the plugins; one waits. Nothing is sent: Discord's message is
//!    freed, and the box keeps its text, reply, files and sticker (all of them are taken further
//!    down). Here the message becomes a [`Ticket`]: the pane, the channel, the account, what the
//!    box shows ([`Shown`]) and what was asked. The web is asked on a thread of its own.
//! 2. **The answer** comes back on the main queue. A failure is told (a toast) and nothing is
//!    sent. Otherwise Vinny presses Enter again: Discord's own submit, in an update of the same
//!    pane, if it still shows that channel, with the same things in its box, for the same account.
//! 3. **The plugins again**, from the typed text, with the answer in the waiting plugin's place
//!    ([`ask`]). First they are asked without it: the plugin must still wait for the very same
//!    request, else (switched off, another language) nothing goes.
//!
//! Discord's web client lets nothing in while a send is awaited (`submitting`), sends the text it
//! had at Enter, and then empties the box, whatever was typed meanwhile. Vinny can't send one text
//! and keep another, so where the box changed nothing is sent and it says so: no text is lost and
//! nothing goes that wasn't asked for. The same with another chat, account or a closed window. An
//! answer that couldn't be used is kept: the next Enter with the same text goes at once if the plugin
//! still asks the same thing. (After a DeepL without a key it doesn't: the languages were put back
//! with the service, so the text is translated anew, as in Vencord.)
//!
//! The submit is run with flag 0, as Discord's own "send the files anyway" runs it, and its "this
//! pings everyone?" check ([`PINGS`]) is answered "no" while it runs: the user said yes to both
//! before the message got here, and Vencord's listeners come after them too.
//!
//! **A second request.** Where the plugin says so ([`Read::Instead`]: DeepL's quota is used up), the
//! same thread asks [`Wait::instead`] and its answer counts. The ticket stays the first question's.
//!
//! **The plugin's own settings** that change with a wait ([`Wait::after`]: back to Google) change
//! once it is over, however it ended ([`Over`]), and once no other message of that plugin waits:
//! changed earlier, the plugin would ask something else for those, and they wouldn't go. One it
//! changes for another reason (a clicked translation) waits as well ([`own_setting`]).
//!
//! With no message waiting this is a lock nobody else wants and one atomic load per send. Texts, forms and addresses are never
//! logged (D15).

use std::cell::{Cell, RefCell};
use std::mem::MaybeUninit;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use vinny::core::{Answer, Body, Outgoing, Read, Verdict, Wait};
use vinny::drive_queue as dq;

use crate::native::Again;
use crate::question::Waiting;

type Range = (u64, u64, u64);

/// The chat pane's submit, what Enter does: `(pane, flag, window, cx)`. Flag 0: the files were
/// confirmed already (how the confirm of that dialog calls it, `+0x38e361c` and `+0x3922554`).
const SUBMIT: Range = (0x3c6ff0c, 0x3c70734, 0x96658ed45f81edaf);
/// Whether the text pings enough people to ask first: `(&client, channel, ptr, len; x8 = answer)`,
/// the answer's first byte 2 for "no" (nothing else of it is read then). `SUBMIT` is its only
/// caller. Wrapped.
const PINGS: Range = (0xb74a8e4, 0xb74a918, 0xbac9e11d9ddcb77e);
/// The reply a pane's next message goes with: `(pane, cx; x8 = Reply)`. Discord's own send asks it,
/// through the chat's table of functions (`+0x19f4fc30`, entry `+0x58`). It is kept per channel;
/// picking, closing and the ping switch all write what this reads.
const REPLY: Range = (0x3c7c0a4, 0x3c7c268, 0xb30c53b350b4f843);
/// When the pane's next message is to be sent, if later: `(pane, cx) -> (is it, when)`. The
/// submit and the send both ask it.
const LATER: Range = (0x3be9b74, 0x3be9bb4, 0x1f9b95688015f2f2);

type Submit = unsafe extern "C-unwind" fn(u64, u64, u64, *const [u64; 5]);
type ReadReply = unsafe extern "C-unwind" fn(u64, *const [u64; 5]) -> Reply;
type ReadLater = unsafe extern "C-unwind" fn(u64, *const [u64; 5]) -> Later;

/// `REPLY`'s answer. Only `tag` is written when there is none.
#[repr(C)]
struct Reply {
    /// -1: no reply. 2: without a preview of its own, and `preview` isn't written.
    tag: i64,
    preview: [MaybeUninit<u64>; 3],
    message: MaybeUninit<u64>,
    author: MaybeUninit<u64>,
    /// Whether it pings (the bar's switch), and one more flag Discord compares.
    flags: [MaybeUninit<u8>; 2],
    _rest: [MaybeUninit<u8>; 6],
}

/// `LATER`'s answer; `when` is only written if `is`.
#[repr(C)]
struct Later { is: u64, when: MaybeUninit<u64> }

/// A reply as Discord compares two (its setter `+0x3c77ea0`).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ReplyTo { message: u64, author: u64, flags: [u8; 2], preview: Option<[u64; 3]> }

impl Reply {
    /// # Safety
    /// As `REPLY` wrote it.
    unsafe fn read(&self) -> Option<ReplyTo> {
        if self.tag == -1 { return None; }
        let word = |w: &MaybeUninit<u64>| unsafe { w.assume_init() };
        let preview = match self.tag {
            2 => None,
            // Its first word isn't used then.
            0 => Some([0, word(&self.preview[1]), word(&self.preview[2])]),
            _ => Some([word(&self.preview[0]), word(&self.preview[1]), word(&self.preview[2])]),
        };
        Some(ReplyTo { message: word(&self.message), author: word(&self.author), flags: unsafe { [self.flags[0].assume_init(), self.flags[1].assume_init()] }, preview })
    }
}

impl Later {
    /// # Safety
    /// As `LATER` returned it.
    unsafe fn read(&self) -> Option<u64> { (self.is & 1 == 1).then(|| unsafe { self.when.assume_init() }) }
}

static SUBMIT_AT: AtomicU64 = AtomicU64::new(0);
static REPLY_AT: AtomicU64 = AtomicU64::new(0);
static LATER_AT: AtomicU64 = AtomicU64::new(0);
static PINGS_ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// A chat pane, its window and gpui's App, for doing something there later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place { pub waiting: Waiting, pub window: u64, pub app: u64 }

/// What the box of a message shows: the message is only sent again while this is the same.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub text: String,
    pub sticker: Option<u64>,
    /// The files' ids in Discord's tray.
    pub files: Vec<u64>,
    /// FakeNitro's Drive files waiting for this message.
    pub drive: usize,
    /// The reply above the box, with its ping switch.
    pub reply: Option<ReplyTo>,
    /// Send Later: when.
    pub later: Option<u64>,
}

/// What was asked of the web. Two are the same question when all of it is.
#[derive(Clone, PartialEq, Eq)]
struct Asked { by: &'static str, url: String, body: Option<Body> }

impl Asked {
    fn of(w: &Wait) -> Asked { Asked { by: w.by, url: w.url.clone(), body: w.body.clone() } }
}

/// One message that waits, or whose answer is kept for the next Enter.
#[derive(Clone)]
struct Ticket {
    id: u64,
    place: Place,
    account: Option<u64>,
    shown: Shown,
    /// The text the plugins were given.
    typed: String,
    asked: Asked,
    /// The plugin whose question was confirmed for this message, if one was.
    confirmed: Option<&'static str>,
    /// A sticker sent at once from the picker: it was never in the box, so it leaves it again
    /// when nothing is sent (`question.rs` does the same).
    at_once: bool,
    /// The answer, once it is there.
    answer: Option<String>,
    /// What changes once it is over.
    after: Vec<After>,
    /// Until it was sent again, or it is sure that it won't be by itself.
    under_way: bool,
}

/// One of [`Wait::after`]'s settings. The value may be the user's own: never logged.
#[derive(Clone, PartialEq)]
struct After {
    by: &'static str,
    key: &'static str,
    value: serde_json::Value,
    /// What it was when the message began to wait: what the user chose since stays.
    was: Option<serde_json::Value>,
}

impl Ticket {
    fn is_for(&self, pane: &Waiting) -> bool { self.place.waiting.entity[0] == pane.entity[0] && self.place.waiting.pane == pane.pane && self.place.waiting.channel == pane.channel }
    fn answer(&self) -> Option<Answer> {
        Some(Answer { by: self.asked.by, url: self.asked.url.clone(), body: self.asked.body.clone(), text: self.answer.clone()? })
    }
}

/// The messages that wait, one for each pane and channel.
#[derive(Default)]
struct Tickets {
    all: Vec<Ticket>,
    last: u64,
    /// Settings to change as soon as they may ([`Tickets::due`]).
    left: Vec<After>,
    /// The plugins are being asked about a message now, or one that is to wait has no ticket yet.
    asking: bool,
}

/// What a new wait means for what waits already.
#[derive(Debug, PartialEq, Eq)]
enum New {
    /// The web is asked, for the ticket of this number.
    Ask(u64),
    /// The same question is being answered already: Enter pressed twice.
    Already,
}

/// More messages than this never wait at once; the oldest is forgotten (its text stays in its box).
const MOST: usize = 16;

impl Tickets {
    /// A message waits. One already waiting in the same pane and channel gives way: its answer
    /// will find no ticket. The same question isn't asked twice; what the box shows now counts.
    fn wait(&mut self, mut new: Ticket) -> New {
        // The sticker sent at once stays one while it is the one above the box: whatever the next
        // Enter was, it wasn't in the box before.
        new.at_once |= self.all.iter().any(|t| t.is_for(&new.place.waiting) && t.at_once && t.shown.sticker == new.shown.sticker);
        if let Some(t) = self.all.iter_mut().find(|t| t.is_for(&new.place.waiting)) {
            if t.answer.is_none() && t.asked == new.asked && t.account == new.account {
                (t.shown, t.typed, t.confirmed, t.place, t.at_once) = (new.shown, new.typed, new.confirmed, new.place, new.at_once);
                return New::Already;
            }
        }
        self.forget(|t| t.is_for(&new.place.waiting));
        if self.all.len() >= MOST { let oldest = self.all.remove(0); self.left.extend(oldest.after); }
        self.last += 1;
        self.all.push(Ticket { id: self.last, under_way: true, ..new });
        New::Ask(self.last)
    }

    fn get(&self, id: u64) -> Option<&Ticket> { self.all.iter().find(|t| t.id == id) }

    fn take(&mut self, id: u64) -> Option<Ticket> {
        let i = self.all.iter().position(|t| t.id == id)?;
        let mut t = self.all.remove(i);
        self.left.append(&mut t.after);
        Some(t)
    }

    /// Forgets the tickets `which` says.
    fn forget(&mut self, which: impl Fn(&Ticket) -> bool) {
        let left = &mut self.left;
        self.all.retain_mut(|t| {
            let goes = which(t);
            if goes { left.append(&mut t.after); }
            !goes
        });
    }

    /// The message was sent again, or won't be by itself. Its answer stays for the next Enter.
    fn over(&mut self, id: u64) {
        let Some(t) = self.all.iter_mut().find(|t| t.id == id) else { return };
        t.under_way = false;
        self.left.append(&mut t.after);
    }

    /// The settings to change now, each given out once: those of plugins that no message still
    /// under way waits for (it is only sent if its plugin asks the very same thing again). None
    /// while a message may be about to wait.
    fn due(&mut self) -> Vec<After> {
        if self.asking { return vec![]; }
        let (later, now) = std::mem::take(&mut self.left).into_iter().partition(|a| self.all.iter().any(|t| t.under_way && t.asked.by == a.by));
        self.left = later;
        now
    }

    /// The answer kept for a message in this pane.
    fn kept(&self, pane: &Waiting) -> Option<Answer> { self.all.iter().find(|t| t.is_for(pane))?.answer() }
}

static TICKETS: Mutex<Tickets> = Mutex::new(Tickets { all: Vec::new(), last: 0, left: Vec::new(), asking: false });
/// Some ticket is there (the send hook's one load while none is).
static ANY: AtomicBool = AtomicBool::new(false);

/// Runs `f` on the tickets, then changes the settings that waited for what `f` ended. Nothing of
/// Discord's may be called in it.
///
/// Still locked while they change (this lock comes before all of `native.rs`'s): a message asked
/// about from then on is asked with the new ones.
fn tickets<T>(f: impl FnOnce(&mut Tickets) -> T) -> T {
    let mut t: MutexGuard<Tickets> = TICKETS.lock().unwrap_or_else(|e| e.into_inner());
    let out = f(&mut t);
    ANY.store(!t.all.is_empty(), Ordering::Relaxed);
    let due = t.due();
    if !due.is_empty() { let _ = catch_unwind(AssertUnwindSafe(|| settings_change(due))); }
    out
}

/// Changes plugins' own settings, each plugin's in one go.
fn settings_change(mut due: Vec<After>) {
    while let Some(by) = due.first().map(|a| a.by) {
        let (its, rest) = due.into_iter().partition::<Vec<_>, _>(|a| a.by == by);
        due = rest;
        say(|| format!("{by}'s own settings change ({} of them)", its.len()));
        crate::native::change_own(by, its.into_iter().map(|a| (a.key, a.value, a.was)).collect());
    }
}

/// A plugin changes a setting of its own (`Effect::SetOwnOption`): at once, or, while a message of
/// that plugin waits, once that is over. What the user chooses until then stays.
pub(crate) fn own_setting(by: &'static str, key: &'static str, value: serde_json::Value) {
    let was = crate::native::shown_value(by, key);
    tickets(|t| t.left.push(After { by, key, value, was }));
}

/// From before the plugins are asked about a message until it has its ticket, or needs none. Only
/// Discord's UI thread has one, so one that a bug left behind ends with the next message.
struct Asking;
impl Asking {
    fn start() -> Asking { tickets(|t| t.asking = true); Asking }
}
impl Drop for Asking {
    fn drop(&mut self) { tickets(|t| t.asking = false); }
}

/// Held from the moment the web is asked for a ticket until it is over: goes along from thread to
/// thread, so wherever that ends (a thread that can't start and a bug as well) the ticket is over.
struct Over(u64);
impl Drop for Over {
    fn drop(&mut self) { tickets(|t| t.over(self.0)); }
}

fn say(line: impl FnOnce() -> String) { let _ = catch_unwind(AssertUnwindSafe(|| crate::log(&format!("send wait: {}", line())))); }

/// As `Effect::Toast` shows one.
fn toast(text: String) { crate::notifications::plugin("Vinny".into(), Some(text), Some(Duration::from_secs(5))); }

// ------------------------------------------------------------------ sending again

/// How Vinny's own Enter went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Went {
    /// Discord stopped it before the plugins saw it (slowmode...): it says why itself.
    NotReached,
    /// The plugins said what to send, and something after them stopped it (too long...).
    Stopped,
    /// A plugin asks a question first: its own buttons go on from here.
    Asks,
    Held(Why),
    Sent,
}

/// Why a message that waited isn't sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// The box shows something else now.
    Changed,
    /// The plugin doesn't wait for this any more: switched off, or another language.
    Settings,
    /// The plugins didn't answer in time.
    NoAnswer,
    /// Another plugin waits as well.
    Two,
    /// The chat, its window or the account isn't there any more.
    Gone,
}

fn told(why: Why, by: &str) -> String {
    match why {
        Why::Changed => format!("Your message changed while {by} was working on it, so it wasn't sent. Press Enter to send it."),
        Why::Settings => format!("{by}'s settings changed while your message waited, so it wasn't sent. Press Enter to send it."),
        Why::NoAnswer | Why::Two => format!("{by} couldn't finish your message, so it wasn't sent. Press Enter to try again."),
        Why::Gone => format!("You left the chat while {by} was working on your message, so it wasn't sent. Press Enter there to send it."),
    }
}

thread_local! {
    /// The message Vinny is sending again, while Discord's submit runs.
    static AGAIN: RefCell<Option<Ticket>> = const { RefCell::new(None) };
    static WENT: Cell<Went> = const { Cell::new(Went::NotReached) };
}

fn went(w: Went) { let _ = WENT.try_with(|c| c.set(w)); }

/// Whether Vinny is sending a message again on this thread now.
pub(crate) fn sending() -> bool { AGAIN.try_with(|a| a.try_borrow().is_ok_and(|a| a.is_some())).unwrap_or(false) }

/// While [`AGAIN`] is set; cleared also if Discord's submit unwinds.
struct Sending;
impl Sending {
    fn start(t: Ticket) -> Sending {
        went(Went::NotReached);
        let _ = AGAIN.try_with(|a| *a.borrow_mut() = Some(t));
        Sending
    }
}
impl Drop for Sending {
    fn drop(&mut self) { let _ = AGAIN.try_with(|a| a.borrow_mut().take()); }
}

/// Asks the plugins about a message (`outgoing`), for the send hook: with the answer kept for it,
/// if one is. For a message sent again by itself, only if it is still what the user sent and the
/// plugin still waits for the very same thing; else nothing goes ([`Verdict::Drop`]).
///
/// `links`: the text is Vinny's own (FakeNitro's Drive links alone), not to be waited for.
pub(crate) fn ask(pane: Option<Waiting>, typed: &str, links: bool, confirmed: Option<&'static str>, outgoing: impl Fn(Again) -> Verdict) -> Verdict {
    let Some(t) = AGAIN.try_with(|a| a.borrow().clone()).ok().flatten() else {
        let asking = Asking::start();
        let answer = pane.filter(|_| ANY.load(Ordering::Relaxed)).and_then(|p| tickets(|t| t.kept(&p)));
        let said = outgoing(Again { confirmed, answer, cant_wait: links });
        // It goes on until `hold` has made the ticket.
        if matches!(said, Verdict::Wait(_)) { std::mem::forget(asking); }
        return said;
    };
    let held = |why| { went(Went::Held(why)); Verdict::Drop };
    if typed != t.typed { return held(Why::Changed); }
    let confirmed = confirmed.or(t.confirmed);
    match outgoing(Again { confirmed, ..Again::default() }) {
        Verdict::Wait(w) if Asked::of(&w) == t.asked => {}
        // No plugin stops a message by itself: they were too late, or one has a bug.
        Verdict::Drop => return held(Why::NoAnswer),
        _ => return held(Why::Settings),
    }
    let Some(answer) = t.answer() else { return held(Why::NoAnswer) };
    let new = answer.text.clone();
    match outgoing(Again { confirmed, answer: Some(answer), cant_wait: false }) {
        // The vinny thread was too late: as typed, which isn't what was asked for.
        Verdict::Keep if new != typed => held(Why::NoAnswer),
        Verdict::Drop => held(Why::NoAnswer),
        Verdict::Wait(_) => held(Why::Two),
        v => {
            went(if matches!(v, Verdict::Ask(_)) { Went::Asks } else { Went::Stopped });
            v
        }
    }
}

/// Whether the message now going to Discord's send may: one sent again must have been through
/// [`ask`] (nothing goes untranslated because it couldn't be read).
pub(crate) fn may_go() -> bool { !sending() || WENT.try_with(|w| w.get()).ok() == Some(Went::Stopped) }

/// Whether a message in `channel` that the plugins couldn't be asked about must stay in its box:
/// it is one sent again, or Translate's Auto Translate is on (but not for Vinny's own links).
pub(crate) fn must_change(channel: u64) -> bool {
    sending() || (!crate::drive_upload::links_alone(channel) && catch_unwind(crate::native::must_translate).unwrap_or(false))
}

/// Says that such a message wasn't sent: here, or in [`again`] for one sent again.
pub(crate) fn refused() {
    if sending() { went(Went::Held(Why::NoAnswer)) } else { let _ = catch_unwind(crate::native::not_translated); }
}

/// A message goes to Discord's send from this pane: nothing waits there any more, so an answer
/// still on its way sends nothing.
///
/// # Safety
/// `cx` as the send hook was given it.
pub(crate) unsafe fn gone(pane: u64, channel: u64, cx: u64) {
    if sending() { went(Went::Sent); }
    if !ANY.load(Ordering::Relaxed) { return; }
    let Some(p) = (unsafe { Waiting::of(Outgoing::Send, pane, channel, cx) }) else { return };
    tickets(|t| t.forget(|t| t.is_for(&p)));
}

/// Tells something about the message Vinny is sending again (what a user who pressed Enter
/// themselves would only miss).
pub(crate) fn tell(text: &str) { if sending() { toast(text.into()); } }

/// The message the pane's next message replies to.
///
/// # Safety
/// As [`shown`].
pub(crate) unsafe fn replying_to(pane: u64, cx: &[u64; 5]) -> Option<u64> {
    let at = REPLY_AT.load(Ordering::Relaxed) as usize;
    if at == 0 { return None; }
    unsafe { std::mem::transmute::<usize, ReadReply>(at)(pane, cx).read() }.map(|r| r.message)
}

/// The same, and whether it pings its author.
///
/// # Safety
/// As [`shown`].
pub(crate) unsafe fn reply_of(pane: u64, cx: &[u64; 5]) -> Option<(u64, bool)> {
    let at = REPLY_AT.load(Ordering::Relaxed) as usize;
    if at == 0 { return None; }
    unsafe { std::mem::transmute::<usize, ReadReply>(at)(pane, cx).read() }.map(|r| (r.message, r.flags[0] != 0))
}

// ------------------------------------------------------------------ 1. a message waits

/// What the box shows. `None`: it can't be read here.
///
/// # Safety
/// On Discord's UI thread, with the pane's Context and no lock of Discord's held.
unsafe fn shown(pane: u64, channel: u64, cx: &[u64; 5]) -> Option<Shown> {
    let text = unsafe { crate::drive_upload::box_text(pane, cx[0]) }?;
    let (client, files) = unsafe { crate::drive_upload::tray(cx, channel) }?;
    let sticker = unsafe { crate::thread_send::chat_sticker(client, channel) }?;
    let [reply, later] = [&REPLY_AT, &LATER_AT].map(|a| a.load(Ordering::Relaxed) as usize);
    if reply == 0 || later == 0 { return None; }
    // Discord's own readers, as its send calls them: with the pane and its Context.
    let reply = unsafe { std::mem::transmute::<usize, ReadReply>(reply)(pane, cx).read() };
    let later = unsafe { std::mem::transmute::<usize, ReadLater>(later)(pane, cx).read() };
    Some(Shown { text, sticker, files, drive: crate::drive_upload::files_for(channel), reply, later })
}

/// Holds the message the plugins were just asked about: the web is asked, and it is sent once
/// the answer is there. False: it can't wait here (nothing is sent either).
///
/// # Safety
/// From the send hook, with its arguments, on Discord's UI thread.
pub(crate) unsafe fn hold(wait: Wait, typed: &str, waiting: Option<Waiting>, window: u64, cx: u64) -> bool {
    // Since `ask`; it ends with this.
    let _asking = Asking;
    let asked = Asked::of(&wait);
    let place = vinny_hook::inline::safe_read(cx, 40).and_then(|words| {
        let mut c = [0u64; 5];
        for (to, w) in c.iter_mut().zip(words.chunks_exact(8)) { *to = u64::from_le_bytes(w.try_into().ok()?); }
        Some((waiting?, c))
    }).filter(|_| SUBMIT_AT.load(Ordering::Relaxed) != 0 && window != 0);
    let found = match place {
        Some((w, c)) => unsafe { shown(w.pane, w.channel, &c) }.map(|s| (w, c[0], s)),
        None => None,
    };
    let Some((waiting, app, shown)) = found else {
        toast(format!("{} can't work on your message here, so it wasn't sent.", asked.by));
        return false;
    };
    let after = wait.after.iter().map(|(key, value)| After { by: wait.by, key, value: value.clone(), was: crate::native::shown_value(wait.by, key) }).collect();
    let new = Ticket {
        id: 0, place: Place { waiting, window, app }, account: crate::gateway::screen_account(), shown, typed: typed.into(), asked,
        confirmed: crate::question::confirmed(Outgoing::Send, waiting.channel), at_once: crate::question::sending_at_once(), answer: None, after, under_way: false,
    };
    match tickets(|t| t.wait(new)) {
        New::Already => say(|| format!("Enter again while {} still works on this message: it goes once, when the answer is there", wait.by)),
        New::Ask(id) => {
            // Vencord shows it as the wait starts, whatever comes of it.
            if wait.by == "Translate" { crate::translate_dialog::auto_translated(); }
            if let Some(text) = &wait.tell { toast(text.clone()); }
            ask_web(id, wait);
        }
    }
    true
}

/// Asks the web on a thread of its own, and goes on on Discord's UI thread.
fn ask_web(id: u64, wait: Wait) {
    let (by, over) = (wait.by, Over(id));
    let asked = std::thread::Builder::new().name("vinny-send-wait".into()).spawn(move || {
        let get = |w: &Wait| match research() {
            Some(Research::Fail) => (0, crate::native::NO_ANSWER.into()),
            r => {
                let got = crate::native::fetch(&w.url, w.body.as_ref());
                if let Some(Research::Delay(ms)) = r { std::thread::sleep(Duration::from_millis(ms)); }
                got
            }
        };
        let read = catch_unwind(AssertUnwindSafe(|| settle(&wait, &get, &toast))).unwrap_or_else(|_| Err(failed(by)));
        on_main(Box::new(move || unsafe { answered(id, read, over) }));
    });
    // `over` went with the thread that didn't start.
    if asked.is_err() { on_main(Box::new(move || unsafe { answered(id, Err(failed(by)), Over(id)) })); }
}

fn failed(by: &str) -> String { format!("{by} couldn't finish your message, so it wasn't sent.") }

/// What a wait ends with: the new text, or what to tell the user. `get` asks the web, once, and
/// once more for [`Wait::instead`] where the plugin's reading says so (`tell` says why). A bug in
/// that reading, or no text at all, is a failure. Of `instead` only the question and the reading
/// count.
fn settle(wait: &Wait, get: &dyn Fn(&Wait) -> (u16, String), tell: &dyn Fn(String)) -> Result<String, String> {
    let ask = |w: &Wait| {
        let (status, body) = get(w);
        catch_unwind(AssertUnwindSafe(|| (w.read.0)(status, &body))).unwrap_or_else(|_| Read::Failed(failed(wait.by)))
    };
    let mut read = ask(wait);
    if let (Read::Instead(_), Some(next)) = (&read, &wait.instead) {
        if let Read::Instead(Some(text)) = read { tell(text); }
        read = ask(next);
    }
    match read {
        Read::Text(text) if !dq::blank(&text) => Ok(text),
        Read::Failed(why) => Err(why),
        Read::Text(_) | Read::Instead(_) => Err(failed(wait.by)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Research { Fail, Delay(u64) }

fn research_of(value: &str) -> Option<Research> {
    match value.trim() {
        "fail" => Some(Research::Fail),
        ms => ms.parse().ok().filter(|&ms| ms <= 60_000).map(Research::Delay),
    }
}

/// Research only: `VINNY_RESEARCH_WAIT=<ms>` holds every answer back that long (a minute at most),
/// `VINNY_RESEARCH_WAIT=fail` makes every one a failure without asking the web, those of a
/// clicked translation too. Unset in a plain launch: nothing changes.
pub(crate) fn research_fails() -> bool { research() == Some(Research::Fail) }
fn research() -> Option<Research> {
    static HOW: OnceLock<Option<Research>> = OnceLock::new();
    *HOW.get_or_init(|| {
        let how = research_of(&std::env::var("VINNY_RESEARCH_WAIT").ok()?);
        if let Some(how) = how { crate::log(&format!("research: VINNY_RESEARCH_WAIT: every message that waits: {how:?}")); }
        how
    })
}

// ------------------------------------------------------------------ 2. the answer

/// # Safety
/// On the main queue: Discord's UI thread, outside any update.
unsafe fn answered(id: u64, read: Result<String, String>, over: Over) {
    match read {
        Err(why) => {
            let Some(t) = tickets(|t| t.take(id)) else { return say(|| "an answer nobody waits for any more".into()) };
            say(|| format!("{} failed; nothing was sent and the box keeps everything", t.asked.by));
            toast(why);
            unsafe { take_back(&t) };
        }
        Ok(text) => {
            let found = tickets(|t| {
                let t = t.all.iter_mut().find(|t| t.id == id)?;
                let lengths = (crate::send_hook::length(&t.typed), crate::send_hook::length(&text));
                t.answer = Some(text);
                Some((t.place, t.asked.by, lengths))
            });
            let Some((place, by, (was, now))) = found else { return say(|| "an answer nobody waits for any more".into()) };
            say(|| format!("{by} answered ({was} to {now} characters); sending the message again"));
            unsafe { when_ready(place, 0, Box::new(move |ready| again(id, ready, over))) };
        }
    }
}

/// Sends the message again, if it is still what the user sent.
///
/// # Safety
/// As [`answered`].
unsafe fn again(id: u64, ready: Result<(), &'static str>, over: Over) {
    // Gone meanwhile: the user pressed Enter again, and it went with the answer.
    let Some(t) = tickets(|x| x.get(id).cloned()) else { return };
    let submit = SUBMIT_AT.load(Ordering::Relaxed);
    let ready = ready.and(if crate::gateway::screen_account() == t.account { Ok(()) } else { Err("another account is on screen now") });
    let mut out = Went::Held(Why::Changed);
    let done = ready.and_then(|()| {
        let mut run = |pane: u64, cx: &[u64; 5]| {
            if unsafe { shown(pane, t.place.waiting.channel, cx) }.as_ref() != Some(&t.shown) { return; }
            let submit: Submit = unsafe { std::mem::transmute(submit as usize) };
            let _sending = Sending::start(t.clone());
            let press = || unsafe { submit(pane, 0, t.place.window, cx) };
            if t.at_once { crate::question::at_once(press) } else { press() }
            out = WENT.try_with(|w| w.get()).unwrap_or(Went::Stopped);
        };
        unsafe { crate::question::with_pane(t.place.app, &t.place.waiting, &mut run) }
    });
    if done.is_err() { out = Went::Held(Why::Gone); }
    match out {
        Went::Sent => say(|| format!("the message went as {} made it", t.asked.by)),
        Went::Asks => say(|| "a plugin asks first; its own button sends it".into()),
        Went::NotReached | Went::Stopped => say(|| "Discord or a plugin kept the message (it says why); the box keeps it and Vinny the answer, for an Enter that asks the same thing".into()),
        Went::Held(why) => {
            say(|| format!("nothing was sent: {}; the box keeps everything", done.err().unwrap_or(match why {
                Why::Changed => "the box changed while it waited",
                Why::Settings => "the plugin doesn't wait for this any more",
                Why::NoAnswer => "the plugins didn't answer in time",
                Why::Two => "a second plugin waits too, and Vinny carries one answer",
                Why::Gone => "its chat is gone",
            })));
            toast(told(why, t.asked.by));
        }
    }
    match out {
        Went::Sent => {}
        Went::Asks => over_when_answered(over, t.place.window, 1200),
        _ => unsafe { take_back(&t) },
    }
}

/// A plugin's question holds the message now, and its button sends it with the same answer: it is
/// over once the question is closed (looked at twice a second, `left` times at most).
fn over_when_answered(over: Over, window: u64, left: u32) {
    on_main_after(Duration::from_millis(500), Box::new(move || {
        let waits = left > 0 && crate::question::is_open_in(window) && tickets(|t| t.get(over.0).is_some());
        if waits { over_when_answered(over, window, left - 1) }
    }));
}

/// A sticker sent at once that didn't go leaves the box again, if it is still the one.
///
/// # Safety
/// As [`answered`].
unsafe fn take_back(t: &Ticket) {
    if !t.at_once { return; }
    let _ = tickets(|x| x.take(t.id));
    let mut run = |pane: u64, cx: &[u64; 5]| {
        let channel = t.place.waiting.channel;
        if unsafe { shown(pane, channel, cx) }.is_some_and(|s| s.sticker == t.shown.sticker) {
            let off = unsafe { crate::sticker_send::unstage(cx.as_ptr() as u64, channel) };
            say(|| format!("the sticker sent at once was taken off the box again{}", if off { "" } else { " (no, none was there)" }));
        }
    };
    if unsafe { crate::question::with_pane(t.place.app, &t.place.waiting, &mut run) }.is_ok() {
        unsafe { crate::question::redraw(t.place.window, t.place.app) };
    }
}

// ------------------------------------------------------------------ shared with drive_upload.rs

/// Runs `go` once the place's window is free for an update, a frame at a time and ten at most:
/// with why not if the window, the pane or its channel isn't there any more
/// ([`dq::may_resend`]). Then nothing may be sent there.
///
/// # Safety
/// On the main queue: Discord's UI thread, outside any update.
pub(crate) unsafe fn when_ready(place: Place, tries: u32, go: Box<dyn FnOnce(Result<(), &'static str>) + Send>) {
    let live = crate::window_refresh::is_idle(place.app, place.window);
    if !live && tries < 10 {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(16));
            on_main(Box::new(move || unsafe { when_ready(place, tries + 1, go) }));
        });
        return;
    }
    let found = unsafe { crate::question::entity(place.app, place.waiting.entity[0]) }.is_some_and(|(d, _)| d == place.waiting.pane);
    // The pane's memory is only read while it is there.
    let shows = if found { crate::question::pane_channel(place.waiting.pane) } else { None };
    go(dq::may_resend(found, shows, place.waiting.channel, live));
}

#[link(name = "System")]
unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
    fn dispatch_time(when: u64, delta: i64) -> u64;
    fn dispatch_after_f(when: u64, queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
}

/// Runs `work` on Discord's main queue (its UI thread, outside any update).
pub(crate) fn on_main(work: Box<dyn FnOnce() + Send>) {
    if cfg!(test) { return; }
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, Box::into_raw(Box::new(work)) as *mut u8, run_boxed) };
}

/// The same, `after` this long.
pub(crate) fn on_main_after(after: std::time::Duration, work: Box<dyn FnOnce() + Send>) {
    if cfg!(test) { return; }
    unsafe { dispatch_after_f(dispatch_time(0, after.as_nanos() as i64), &raw const _dispatch_main_q, Box::into_raw(Box::new(work)) as *mut u8, run_boxed) };
}

extern "C" fn run_boxed(ctx: *mut u8) {
    let work = unsafe { Box::from_raw(ctx as *mut Box<dyn FnOnce() + Send>) };
    let _ = catch_unwind(AssertUnwindSafe(work));
}

// ------------------------------------------------------------------ install

/// Whether the pings check is answered "no": [`pings`] asks. While Vinny sends a message again, by
/// itself or for a question's "Send Anyway": plugins are asked after this check, so the user
/// answered it for the same message already. Asked again, its "Send Now" would go on without
/// the submit and so without the yes to the question, which would then be asked again, endlessly.
extern "C" fn confirmed_already() -> u32 { (sending() || crate::question::sending_confirmed()) as u32 }

/// In place of [`PINGS`]: "no" when [`confirmed_already`] says so, else Discord's own. By hand,
/// because its answer goes where x8 points and only its first byte may be written.
#[unsafe(naked)]
unsafe extern "C-unwind" fn pings() {
    std::arch::naked_asm!(
        "stp x29, x30, [sp, #-0x40]!",
        "mov x29, sp",
        "stp x0, x1, [sp, #0x10]",
        "stp x2, x3, [sp, #0x20]",
        "str x8, [sp, #0x30]",
        "bl {already}",
        "mov w9, w0",
        "ldp x0, x1, [sp, #0x10]",
        "ldp x2, x3, [sp, #0x20]",
        "ldr x8, [sp, #0x30]",
        "ldp x29, x30, [sp], #0x40",
        "cbnz w9, 2f",
        "adrp x16, {original}@PAGE",
        "ldr x16, [x16, {original}@PAGEOFF]",
        "br x16",
        "2:",
        "mov w9, #2",
        "strb w9, [x8]",
        "ret",
        already = sym confirmed_already,
        original = sym PINGS_ORIGINAL,
    )
}

/// Research only (`VINNY_RESEARCH_PINGS=1`): in place of Discord's own check, its other yes ("this
/// looks like an API token", first byte 1), which opens the same "Hold Up!" card and goes the same
/// way as a mass ping: to see both questions in a row without pinging anybody.
#[unsafe(naked)]
unsafe extern "C-unwind" fn looks_like_a_token() {
    std::arch::naked_asm!("mov w9, #1", "strb w9, [x8]", "ret")
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match [SUBMIT, PINGS, REPLY, LATER].into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(r) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0)),
        None => Ok(()),
    }
}

/// Finds the submit and wraps the pings check, if this is the build Vinny knows. Runs before
/// Discord's main, after the send hook, the questions and `drive_upload.rs` (whose readers of the
/// box it uses). Without it a message a plugin wants to wait for isn't sent, and a toast says so.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::send_hook::hooked() || !crate::question::can_ask() { return Err("the send hook or the pane updates aren't in".into()); }
    check(m)?;
    vinny_hook::points::hookable(m, m.text_base + PINGS.0)?;
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    let hook = unsafe { vinny_hook::inline::install(at(PINGS), pings as *const () as usize)? };
    let asks = if std::env::var_os("VINNY_RESEARCH_PINGS").is_some() {
        crate::log("research: VINNY_RESEARCH_PINGS: Discord asks \"Hold Up!\" for every message");
        looks_like_a_token as *const () as usize
    } else { hook.original as usize };
    PINGS_ORIGINAL.store(asks as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    REPLY_AT.store(at(REPLY) as u64, Ordering::Relaxed);
    LATER_AT.store(at(LATER) as u64, Ordering::Relaxed);
    SUBMIT_AT.store(at(SUBMIT) as u64, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vinny::core::{Question, Reading};

    fn pane(n: u64, channel: u64) -> Waiting { Waiting { kind: Outgoing::Send, pane: n * 0x100, entity: [n, 0, 0, 0], channel } }
    fn wait(form: &str) -> Wait { Wait { url: "https://x/".into(), body: Some(Body::Form(form.into())), read: Reading(|s, b| if s == 200 { Read::Text(b.into()) } else { Read::Failed("no".into()) }), instead: None, tell: None, after: vec![], by: "Translate" } }
    fn ticket(p: Waiting, typed: &str) -> Ticket {
        Ticket {
            id: 0, place: Place { waiting: p, window: 1, app: 2 }, account: Some(9),
            shown: Shown { text: typed.into(), sticker: None, files: vec![], drive: 0, reply: None, later: None }, typed: typed.into(),
            asked: Asked::of(&wait(typed)), confirmed: None, at_once: false, answer: None, after: vec![], under_way: false,
        }
    }

    #[test]
    fn enter_twice_asks_once_and_a_new_text_takes_its_place() {
        let mut t = Tickets::default();
        let p = pane(1, 10);
        assert_eq!(t.wait(ticket(p, "hi")), New::Ask(1));
        // A file added, Enter again: the same question, and what the box shows now goes.
        let mut with_file = ticket(p, "hi");
        with_file.shown.files = vec![7];
        assert_eq!(t.wait(with_file), New::Already);
        assert_eq!((t.all.len(), t.get(1).unwrap().shown.files.clone()), (1, vec![7]));
        // Another text: the first answer finds nothing to send.
        assert_eq!(t.wait(ticket(p, "hi there")), New::Ask(2));
        assert!(t.get(1).is_none() && t.get(2).is_some());
        // Another chat in the same pane, and the same chat in another window, wait on their own.
        assert_eq!(t.wait(ticket(pane(1, 11), "hi there")), New::Ask(3));
        assert_eq!(t.wait(ticket(pane(2, 10), "hi there")), New::Ask(4));
        // Another account: not the same message.
        assert_eq!(t.wait(Ticket { account: Some(8), ..ticket(p, "hi there") }), New::Ask(5));
        for n in 20..60 { t.wait(ticket(pane(n, 1), "x")); }
        assert_eq!(t.all.len(), MOST);
    }

    #[test]
    fn a_sticker_sent_at_once_stays_one_while_it_is_there() {
        let p = pane(1, 10);
        let with = |typed: &str, sticker, at_once| { let mut t = ticket(p, typed); (t.shown.sticker, t.at_once) = (Some(sticker), at_once); t };
        // Enter, then "Send Anyway" or a sticker picked, on the same text.
        let mut t = Tickets::default();
        t.wait(with("hi", 5, false));
        assert_eq!((t.wait(with("hi", 6, true)), t.all[0].at_once), (New::Already, true));
        // Enter again, and Enter with another text: it still wasn't in the box before.
        assert_eq!((t.wait(with("hi", 6, false)), t.all[0].at_once), (New::Already, true));
        t.wait(with("hi there", 6, false));
        assert!(t.all[0].at_once);
        // Another sticker, staged by hand.
        t.wait(with("hi there", 7, false));
        assert!(!t.all[0].at_once);
    }

    #[test]
    fn the_reply_as_discord_compares_it() {
        const JUNK: u64 = 0xdead;
        let reply = |tag: i64, preview: [u64; 3], message: u64, ping: u8| Reply {
            tag, preview: preview.map(MaybeUninit::new), message: MaybeUninit::new(message), author: MaybeUninit::new(3),
            flags: [MaybeUninit::new(ping), MaybeUninit::new(0)], _rest: [MaybeUninit::uninit(); 6],
        };
        let read = |r: Reply| unsafe { r.read() };
        assert_eq!((std::mem::size_of::<Reply>(), std::mem::offset_of!(Reply, message), std::mem::offset_of!(Reply, flags)), (0x38, 0x20, 0x30));
        assert!(read(reply(-1, [JUNK; 3], JUNK, 9)).is_none());
        let plain = read(reply(2, [JUNK; 3], 7, 1));
        assert!(plain == read(reply(2, [1, 2, 3], 7, 1)), "what isn't written doesn't count");
        assert!(plain != read(reply(2, [JUNK; 3], 8, 1)), "another message");
        assert!(plain != read(reply(2, [JUNK; 3], 7, 0)), "the ping switch");
        assert!(plain.is_some(), "closing it is a change");
        assert!(read(reply(0, [JUNK, 2, 3], 7, 1)) == read(reply(0, [1, 2, 3], 7, 1)));
        assert!(read(reply(1, [4, 2, 3], 7, 1)) != read(reply(1, [1, 2, 3], 7, 1)));
        let later = |is, when| unsafe { Later { is, when: MaybeUninit::new(when) }.read() };
        assert_eq!((later(0, JUNK), later(1, 5)), (None, Some(5)));
    }

    #[test]
    fn an_answer_is_kept_for_its_own_pane_only() {
        let mut t = Tickets::default();
        t.wait(ticket(pane(1, 10), "hi"));
        assert_eq!(t.kept(&pane(1, 10)), None, "not there yet");
        t.all[0].answer = Some("hallo".into());
        assert_eq!(t.kept(&pane(1, 10)).map(|a| (a.by, a.body, a.text)), Some(("Translate", Some(Body::Form("hi".into())), "hallo".into())));
        assert_eq!((t.kept(&pane(1, 11)), t.kept(&pane(2, 10))), (None, None));
    }

    /// The plugins, with a Translate that waits for the typed text.
    fn plugins(typed: &'static str) -> impl Fn(Again) -> Verdict {
        move |a| match a.answer {
            Some(x) if x.body == Some(Body::Form(typed.into())) => Verdict::Replace(x.text),
            _ if a.cant_wait => Verdict::Keep,
            _ => Verdict::Wait(wait(typed)),
        }
    }
    fn resending(t: Ticket, f: impl FnOnce() -> Verdict) -> (Verdict, Went, bool) {
        let _s = Sending::start(t);
        let v = f();
        (v, WENT.get(), may_go())
    }

    #[test]
    fn a_message_sent_again_goes_only_as_it_was_sent() {
        let t = Ticket { answer: Some("hallo".into()), ..ticket(pane(1, 10), "hi") };
        let ask = |typed: &str, out: &dyn Fn(Again) -> Verdict| ask(None, typed, false, None, out);
        let (v, w, go) = resending(t.clone(), || ask("hi", &plugins("hi")));
        assert_eq!((v, w, go), (Verdict::Replace("hallo".into()), Went::Stopped, true), "stopped until Discord's send has it");
        // Another text in the box.
        let held = |why| (Verdict::Drop, Went::Held(why), false);
        assert_eq!(resending(t.clone(), || ask("hi you", &plugins("hi you"))), held(Why::Changed));
        // The plugin switched off, or another language chosen: never as typed.
        assert_eq!(resending(t.clone(), || ask("hi", &|_| Verdict::Keep)), held(Why::Settings));
        assert_eq!(resending(t.clone(), || ask("hi", &|_| Verdict::Replace("hi!".into()))), held(Why::Settings));
        assert_eq!(resending(t.clone(), || ask("hi", &|_| Verdict::Wait(wait("hi, in French")))), held(Why::Settings));
        // The plugins too late the second time: as typed, so not.
        assert_eq!(resending(t.clone(), || ask("hi", &|a| if a.answer.is_some() { Verdict::Keep } else { Verdict::Wait(wait("hi")) })), held(Why::NoAnswer));
        // Refused for being late (or for a bug): the same words, whichever time.
        assert_eq!(resending(t.clone(), || ask("hi", &|_| Verdict::Drop)), held(Why::NoAnswer));
        assert_eq!(resending(t.clone(), || ask("hi", &|a| if a.answer.is_some() { Verdict::Drop } else { Verdict::Wait(wait("hi")) })), held(Why::NoAnswer));
        // The text couldn't be read.
        assert_eq!(resending(t.clone(), || { assert!(must_change(10)); refused(); Verdict::Drop }), held(Why::NoAnswer));
        // A translation that says the same is one.
        let same = Ticket { answer: Some("hi".into()), ..t.clone() };
        assert_eq!(resending(same, || ask("hi", &|a| if a.answer.is_some() { Verdict::Keep } else { Verdict::Wait(wait("hi")) })), (Verdict::Keep, Went::Stopped, true));
        // A second plugin that waits.
        assert_eq!(resending(t.clone(), || ask("hi", &|a| if a.answer.is_some() { Verdict::Wait(Wait { by: "Other", ..wait("x") }) } else { Verdict::Wait(wait("hi")) })), held(Why::Two));
        // Never asked (the text couldn't be read): it may not go.
        assert_eq!(resending(t, || Verdict::Keep), (Verdict::Keep, Went::NotReached, false));
        assert!(may_go() && !sending(), "the user's own messages aren't touched");
    }

    #[test]
    fn a_question_before_or_after_the_wait_keeps_both() {
        let q = Question { title: "Hold on!", subtitle: None, body: None, confirm: "OK", cancel: "Cancel", critical: false, dont_show_again: None, resend: true, by: "FakeNitro" };
        // Confirmed before it waited: the resend says so too.
        let t = Ticket { answer: Some("hallo".into()), confirmed: Some("FakeNitro"), ..ticket(pane(1, 10), "hi") };
        let before = |a: Again| if a.confirmed == Some("FakeNitro") { plugins("hi")(a) } else { Verdict::Ask(q) };
        assert_eq!(resending(t, || ask(None, "hi", false, None, before)).0, Verdict::Replace("hallo".into()));
        // Asked after it waited: the question holds the message; its button brings the kept answer.
        let t = Ticket { answer: Some("hallo".into()), ..ticket(pane(1, 77), "hi") };
        let after = |a: Again| match plugins("hi")(a.clone()) { Verdict::Replace(_) if a.confirmed.is_none() => Verdict::Ask(q), v => v };
        let (v, w, _) = resending(t.clone(), || ask(None, "hi", false, None, after));
        assert_eq!((v, w), (Verdict::Ask(q), Went::Asks));
        tickets(|x| { x.wait(t.clone()); let i = x.all.iter().position(|y| y.is_for(&pane(1, 77))).unwrap(); x.all[i].answer = t.answer.clone(); });
        assert_eq!(ask(Some(pane(1, 77)), "hi", false, Some("FakeNitro"), after), Verdict::Replace("hallo".into()), "no second wait");
        tickets(|x| x.all.retain(|y| !y.is_for(&pane(1, 77))));
    }

    #[test]
    fn vinnys_own_links_dont_wait() {
        assert_eq!(ask(None, "https://a", true, None, plugins("https://a")), Verdict::Keep);
        assert!(matches!(ask(None, "https://a", false, None, plugins("https://a")), Verdict::Wait(_)));
    }

    #[test]
    fn what_the_web_said() {
        let w = wait("hi");
        let read = |w: &Wait, status: u16, body: &str| settle(w, &|_| (status, body.to_string()), &|_| panic!("nothing to tell"));
        assert_eq!(read(&w, 200, "hallo"), Ok("hallo".into()));
        assert_eq!(read(&w, 500, ""), Err("no".into()), "the plugin's own words");
        assert_eq!(read(&w, 200, " \n"), Err(failed("Translate")), "nothing to send");
        assert_eq!(read(&Wait { read: Reading(|_, _| panic!("a bug")), ..w.clone() }, 200, "x"), Err(failed("Translate")));
        // Something else to ask, and nothing that says what.
        assert_eq!(read(&Wait { read: Reading(|_, _| Read::Instead(Some("falling back".into()))), ..w }, 456, ""), Err(failed("Translate")), "not told of a fallback there isn't");
        assert_eq!((research_of("fail"), research_of("3000"), research_of("x"), research_of("999999")), (Some(Research::Fail), Some(Research::Delay(3000)), None, None));
    }

    #[test]
    fn a_second_question_is_asked_once_and_read_by_its_own_reading() {
        // As the runtime gives it: only the first knows whose it is.
        let google = Wait { by: "", read: Reading(|s, b| match s { 200 => Read::Text(format!("google: {b}")), 456 => Read::Instead(Some("again".into())), 1 => panic!("a bug"), _ => Read::Failed("google failed".into()) }), ..wait("google") };
        let deepl = Wait { read: Reading(|s, b| match s { 456 => Read::Instead(if b.is_empty() { None } else { Some(b.into()) }), _ => Read::Text(b.into()) }), instead: Some(Box::new(google)), ..wait("deepl") };
        let run = |first: (u16, &str), second: (u16, &str)| {
            let (asked, told) = (RefCell::new(vec![]), RefCell::new(vec![]));
            let get = |w: &Wait| {
                let Some(Body::Form(f)) = &w.body else { panic!() };
                asked.borrow_mut().push(f.clone());
                let (s, b) = if f == "deepl" { first } else { second };
                (s, b.to_string())
            };
            let out = settle(&deepl, &get, &|t| told.borrow_mut().push(t));
            (out, asked.into_inner().join(" "), told.into_inner().join(" "))
        };
        let both = |out, told: &str| (out, "deepl google".to_string(), told.to_string());
        assert_eq!(run((200, "hallo"), (200, "x")), (Ok("hallo".into()), "deepl".into(), String::new()), "no need of it");
        assert_eq!(run((456, "quota"), (200, "hallo")), both(Ok("google: hallo".into()), "quota"));
        assert_eq!(run((456, ""), (200, "hallo")), both(Ok("google: hallo".into()), ""), "nothing to tell");
        assert_eq!(run((456, "quota"), (0, "")), both(Err("google failed".into()), "quota"));
        assert_eq!(run((456, "quota"), (456, "")), both(Err(failed("Translate")), "quota"), "never a third time, nor told of one");
        assert_eq!(run((456, "quota"), (1, "")), both(Err(failed("Translate")), "quota"));
    }

    fn after(key: &'static str) -> After { After { by: "Translate", key, value: "google".into(), was: Some("deepl".into()) } }
    fn with_after(p: Waiting, typed: &str, key: &'static str) -> Ticket { Ticket { after: vec![after(key)], ..ticket(p, typed) } }
    fn keys(due: Vec<After>) -> Vec<&'static str> { due.iter().map(|a| a.key).collect() }

    #[test]
    fn a_waits_settings_change_once_when_it_is_over() {
        const NONE: [&str; 0] = [];
        let p = pane(1, 10);
        // Each way one ends.
        type End = fn(&mut Tickets, u64);
        let ends: [(&str, End); 3] = [
            ("held or stopped: its answer stays", |t, id| t.over(id)),
            ("failed", |t, id| { t.take(id); }),
            ("sent, by Vinny or by the user", |t, _| t.forget(|t| t.is_for(&pane(1, 10)))),
        ];
        for (how, end) in ends {
            let mut t = Tickets::default();
            assert_eq!(t.wait(with_after(p, "hi", "a")), New::Ask(1));
            t.all[0].answer = Some("hallo".into());
            assert_eq!(keys(t.due()), NONE, "not while it is sent again: {how}");
            end(&mut t, 1);
            assert_eq!(keys(t.due()), ["a"], "{how}");
            // The guard goes last, whatever happened before.
            t.over(1);
            t.take(1);
            assert_eq!(keys(t.due()), NONE, "once: {how}");
        }
        // Enter twice is one wait.
        let mut t = Tickets::default();
        t.wait(with_after(p, "hi", "a"));
        assert_eq!(t.wait(with_after(p, "hi", "a")), New::Already);
        assert_eq!(keys(t.due()), NONE);
        t.over(1);
        assert_eq!(keys(t.due()), ["a"]);
    }

    #[test]
    fn settings_stay_while_another_message_of_the_plugin_waits() {
        const NONE: [&str; 0] = [];
        let mut t = Tickets::default();
        // Another text in the same box takes its place: that one was asked with the same settings.
        t.wait(with_after(pane(1, 10), "hi", "a"));
        t.wait(with_after(pane(1, 10), "hi there", "b"));
        assert_eq!(keys(t.due()), NONE, "it would be held: its plugin would ask something else");
        // One in another chat, and another plugin's.
        t.wait(with_after(pane(2, 20), "yo", "c"));
        let mut other = ticket(pane(3, 30), "x");
        other.asked.by = "Other";
        t.wait(other);
        t.over(2);
        assert_eq!(keys(t.due()), NONE);
        t.take(3);
        assert_eq!(keys(t.due()), ["a", "b", "c"], "the other plugin's doesn't hold them up, nor does a kept answer");
        // Pushed out by too many.
        let mut t = Tickets::default();
        t.wait(with_after(pane(1, 10), "hi", "a"));
        for n in 2..2 + MOST as u64 { t.wait(ticket(pane(n, 1), "x")); }
        assert!(t.get(1).is_none());
        for t in &mut t.all { t.under_way = false; }
        assert_eq!(keys(t.due()), ["a"]);
    }

    #[test]
    fn a_plugins_own_change_waits_for_its_message_too() {
        const NONE: [&str; 0] = [];
        let own = |t: &mut Tickets, key| { t.left.push(after(key)); keys(t.due()) };
        let mut t = Tickets::default();
        assert_eq!(own(&mut t, "a"), ["a"], "nothing waits: at once");
        // The plugins are asked about a message: this one may be about to wait.
        t.asking = true;
        assert_eq!(own(&mut t, "b"), NONE);
        t.asking = false;
        assert_eq!(keys(t.due()), ["b"], "it didn't");
        // It did, and a click comes before its ticket, and one after.
        t.asking = true;
        assert_eq!(own(&mut t, "c"), NONE);
        t.wait(with_after(pane(1, 10), "hi", "a"));
        t.asking = false;
        assert_eq!(own(&mut t, "d"), NONE);
        t.over(1);
        assert_eq!(keys(t.due()), ["c", "d", "a"]);
        assert_eq!(own(&mut t, "e"), ["e"], "a kept answer holds nothing up");
    }

    #[test]
    fn a_ticket_is_over_wherever_its_guard_ends() {
        let p = pane(1, 78);
        let under_way = |id| tickets(|x| x.get(id).map(|t| t.under_way));
        let start = || { let New::Ask(id) = tickets(|x| x.wait(ticket(p, "hi"))) else { panic!() }; id };
        let id = start();
        let over = Over(id);
        assert_eq!(under_way(id), Some(true));
        // Work that never ran, and a bug in it.
        drop(Box::new(move || { let _over = over; }) as Box<dyn FnOnce()>);
        assert_eq!(under_way(id), Some(false));
        tickets(|x| x.take(id));
        let id = start();
        let _ = catch_unwind(AssertUnwindSafe(|| { let _over = Over(id); panic!("a bug") }));
        assert_eq!(under_way(id), Some(false));
        tickets(|x| x.take(id));
    }

    /// Stands in for Discord's check: answers 7 where x8 points, from its four arguments.
    #[unsafe(naked)]
    unsafe extern "C-unwind" fn discords_check() {
        std::arch::naked_asm!("add x9, x0, x1", "add x9, x9, x2", "add x9, x9, x3", "str x9, [x8]", "ret")
    }
    /// Calls `pings` as Discord does; the 32 bytes x8 points to.
    fn call_pings() -> [u8; 32] {
        let mut out = [0xaau8; 32];
        unsafe {
            std::arch::asm!("blr {f}", f = in(reg) pings as *const () as usize, in("x0") 1u64, in("x1") 2u64, in("x2") 3u64, in("x3") 1u64, in("x8") out.as_mut_ptr(), clobber_abi("C"));
        }
        out
    }

    #[test]
    fn the_pings_question_isnt_asked_twice() {
        PINGS_ORIGINAL.store(looks_like_a_token as *const () as usize as u64, Ordering::Relaxed);
        let out = call_pings();
        assert_eq!((out[0], &out[1..]), (1, &[0xaa; 31][..]), "the research switch: yes, and nothing else written");
        PINGS_ORIGINAL.store(discords_check as *const () as usize as u64, Ordering::Relaxed);
        let out = call_pings();
        assert_eq!((u64::from_le_bytes(out[..8].try_into().unwrap()), &out[8..]), (7, &[0xaa; 24][..]), "Discord's own answer, with its own arguments");
        let again = Sending::start(ticket(pane(1, 10), "hi"));
        let out = call_pings();
        assert_eq!((out[0], &out[1..]), (2, &[0xaa; 31][..]), "no, and nothing else written");
        drop(again);
        assert_eq!(call_pings()[0], 7);
        // A question's "Send Anyway", and not an edit's.
        crate::question::confirming(Outgoing::Send, || assert_eq!(call_pings()[0], 2));
        crate::question::confirming(Outgoing::Edit, || assert_eq!(call_pings()[0], 7));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen build.
    #[test]
    #[ignore]
    fn this_is_the_discord_it_is_for() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(check(&m), Ok(()));
        vinny_hook::points::hookable(&m, m.text_base + PINGS.0).unwrap();
        // Discord's own send reads the reply through the table it registers: entry +0x58, a jump to `REPLY`.
        let data = m.section("__DATA_CONST", "__const").unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        let entry = (data.offset + m.text_base + 0x19f4fc30 + 0x58 - data.addr) as usize;
        let thunk = u32::from_le_bytes(file[entry..entry + 4].try_into().unwrap()) as u64;
        let at = (text.offset + m.text_base + thunk - text.addr) as usize;
        let jump = u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        assert_eq!((jump >> 26, thunk + 4 * (jump & 0x3ff_ffff) as u64), (5, REPLY.0));
        for range in [SUBMIT, PINGS, REPLY, LATER] {
            let mut other = file.clone();
            other[(text.offset + m.text_base + range.0 + 4 - text.addr) as usize] ^= 1;
            assert!(check(&vinny_hook::macho::MachO::parse(&other).unwrap()).is_err(), "one changed bit at +{:#x} is refused", range.0);
        }
    }
}
