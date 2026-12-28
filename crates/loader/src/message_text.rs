//! A message's own text for plugins that asked for it (Translate): what its
//! menu and its hover toolbar are about ([`MenuSubject::text`]).
//!
//! Stable 2.0.102170 (`vault/Research/Translate Menu.md`). The text is Vencord's
//! `getMessageContent`: the content, else the first forwarded message's, else an
//! AutoMod embed's description. It comes from Discord's cache
//! (`cached_messages.rs`), whose lock may not be taken by a thread that has it
//! already (Discord ends itself). So, per place:
//! * a menu opening: read on the spot ([`for_menu`]). Discord's own message menu
//!   builder takes that lock as one of its first steps, so nobody holds it there;
//! * the hover toolbar: drawn inside a row's draw, where nothing shows that the
//!   lock is free. A thread of Vinny's own reads it; the draw waits 5 ms at most.
//!   Until it is read the toolbar has no text, so it shows the buttons that don't
//!   need any; then the row is drawn again. Kept per message, not read per draw;
//! * a click: the same thread reads the text again, then passes the click on.
//!
//! Only while a running plugin asks ([`crate::native::message_text_wanted`]).
//! Never logged (D15).

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use vinny::core::MenuSubject;

/// Vencord's `getMessageContent`, from a message's JSON. `rawDescription` is the
/// embed's description as the server sent it.
fn text_of(message: &Value) -> Option<String> {
    let text = |v: &Value| v.as_str().filter(|t| !t.is_empty()).map(str::to_string);
    text(&message["content"])
        .or_else(|| text(&message["message_snapshots"][0]["message"]["content"]))
        .or_else(|| {
            let embed = message["embeds"].as_array()?.iter().find(|e| e["type"] == "auto_moderation_message")?;
            text(&embed["description"])
        })
}

/// The channel the last message was found in: a hover toolbar only knows its
/// message, and the next one is most likely in the same channel.
static CHANNEL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Its text. The calling thread must not hold the cache's lock.
fn read(me: Option<u64>, channel: Option<u64>, message: u64) -> Option<String> {
    text_of(&serde_json::from_str(&json(me, channel, message)?).ok()?)
}

/// Reads it from Discord's cache, as JSON. The calling thread must not hold the cache's lock.
pub(crate) fn json(me: Option<u64>, channel: Option<u64>, message: u64) -> Option<String> {
    use std::sync::atomic::Ordering::Relaxed;
    if !crate::cached_messages::found() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| crate::log("message text: Discord's loaded messages can't be read on this build; plugins get no text"));
        return None;
    }
    let near = channel.unwrap_or_else(|| CHANNEL.load(Relaxed));
    let cached = crate::forget::with_client(me.unwrap_or(0), near, |client| {
        crate::cached_messages::message(client as u64, near, channel.is_none(), message)
    }).flatten();
    // A search result isn't loaded: the menu open on one keeps it.
    let Some((at, json)) = cached else { return crate::full_search_context::json(channel, message) };
    CHANNEL.store(at, Relaxed);
    Some(json)
}

/// The text for a message menu about to be built, on Discord's UI thread, before
/// the builder runs. `None` if no plugin asks.
pub fn for_menu(s: &MenuSubject) -> Option<String> {
    if !crate::native::message_text_wanted() { return None; }
    catch_unwind(|| read(s.me, Some(s.channel_id?), s.message_id?)).ok().flatten()
}

/// A hovered message's text as last read (none before that).
struct Known {
    text: Option<String>,
    /// When it was last asked and last drawn.
    asked: Instant,
    drawn: Instant,
    waiting: bool,
    /// When an edit of it came by, until a read well after that.
    edited: Option<Instant>,
}

#[derive(Debug, PartialEq)]
enum Ask { No, First, Again }

#[derive(Default)]
struct Hovers(HashMap<u64, Known>);

/// A pause in the draws this long is a new hover: read again.
const NEW_HOVER: Duration = Duration::from_secs(1);
/// An edit is passed on before Discord applies it, so draws read again this long after.
const SETTLES: Duration = Duration::from_secs(1);
const BETWEEN_READS: Duration = Duration::from_millis(100);
const MOST: usize = 256;

impl Hovers {
    /// The bar of `id` is drawn: what is known, and whether to read (again).
    fn drawn(&mut self, id: u64, now: Instant) -> (Option<String>, Ask) {
        let Some(k) = self.0.get_mut(&id) else {
            if self.0.len() >= MOST && let Some(old) = self.0.iter().min_by_key(|(_, k)| k.drawn).map(|(id, _)| *id) { self.0.remove(&old); }
            self.0.insert(id, Known { text: None, asked: now, drawn: now, waiting: true, edited: None });
            return (None, Ask::First);
        };
        let due = k.edited.is_some() || now.duration_since(k.drawn) >= NEW_HOVER;
        k.drawn = now;
        let ask = due && !k.waiting && now.duration_since(k.asked) >= BETWEEN_READS;
        if ask {
            (k.asked, k.waiting) = (now, true);
            if k.edited.is_some_and(|at| now.duration_since(at) >= SETTLES) { k.edited = None; }
        }
        (k.text.clone(), if ask { Ask::Again } else { Ask::No })
    }

    /// `id` was read. True if its buttons may change: it has text now and hadn't,
    /// or the other way round.
    fn answered(&mut self, id: u64, text: Option<String>) -> bool {
        let Some(k) = self.0.get_mut(&id) else { return false };
        let changed = k.text.is_some() != text.is_some();
        (k.text, k.waiting) = (text, false);
        changed
    }
}

static HOVERS: Mutex<Option<Hovers>> = Mutex::new(None);

fn hovers<R>(f: impl FnOnce(&mut Hovers) -> R) -> R {
    f(HOVERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Hovers::default))
}

/// The text of the message whose hover toolbar is being drawn, on Discord's UI
/// thread. `None`: it has none, nobody asks, or it isn't read yet (the row is
/// drawn again when it is). Takes none of Discord's locks and waits 5 ms at
/// most, once per message.
pub fn for_hover(s: &MenuSubject) -> Option<String> {
    let id = s.message_id?;
    if !crate::native::message_text_wanted() {
        // Nobody asks (any more): nothing is kept.
        HOVERS.lock().unwrap_or_else(|e| e.into_inner()).take();
        return None;
    }
    let (known, ask) = hovers(|h| h.drawn(id, Instant::now()));
    if ask == Ask::No { return known; }
    let (tx, rx) = mpsc::sync_channel(1);
    // Only read again: the bar isn't kept waiting for it.
    if !send(Work::Hover { id, me: s.me, drawn: tx }) || ask == Ask::Again { return known; }
    let _ = rx.recv_timeout(Duration::from_millis(5));
    hovers(|h| h.0.get(&id).and_then(|k| k.text.clone()))
}

/// An edit of `id` came by; Discord hasn't applied it yet.
pub fn edited(id: u64) {
    if let Some(k) = HOVERS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|h| h.0.get_mut(&id)) { k.edited = Some(Instant::now()); }
}

/// Passes a click on `s` to `pass`, with the message's text as it is now if a
/// plugin asks for it (`s.text` if it can't be read any more). From Discord's UI
/// thread; doesn't wait.
pub fn click(s: MenuSubject, pass: impl FnOnce(MenuSubject) + Send + 'static) {
    if !crate::native::message_text_wanted() || s.message_id.is_none() { return pass(s); }
    if let Err(Work::Click(s, pass)) = give(Work::Click(s, Box::new(pass))) { pass(s); }
}

enum Work {
    Hover { id: u64, me: Option<u64>, drawn: mpsc::SyncSender<()> },
    Click(MenuSubject, Box<dyn FnOnce(MenuSubject) + Send>),
}

fn send(work: Work) -> bool { give(work).is_ok() }

/// Gives the thread `work`, or back if there is no thread.
fn give(work: Work) -> Result<(), Work> {
    static WORK: OnceLock<Option<Mutex<mpsc::Sender<Work>>>> = OnceLock::new();
    let tx = WORK.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Work>();
        std::thread::Builder::new().name("vinny-text".into()).spawn(move || {
            while let Ok(work) = rx.recv() { if catch_unwind(AssertUnwindSafe(|| work_on(work))).is_err() { crate::log("message text: Vinny failed on one message"); } }
        }).ok().map(|_| Mutex::new(tx))
    });
    let Some(tx) = tx else { return Err(work) };
    tx.lock().unwrap_or_else(|e| e.into_inner()).send(work).map_err(|e| e.0)
}

/// On Vinny's own thread, which never holds a lock of Discord's.
fn work_on(work: Work) {
    match work {
        Work::Hover { id, me, drawn } => {
            let text = catch_unwind(|| read(me, None, id)).ok().flatten();
            let changed = hovers(|h| h.answered(id, text));
            // Drawn without waiting for this: draw it again (`native::hover_buttons`
            // keeps the answers with and without text apart).
            if drawn.try_send(()).is_err() && changed { crate::message_row::redraw_soon(id); }
        }
        Work::Click(mut s, pass) => {
            let now = catch_unwind(|| read(s.me, s.channel_id, s.message_id?)).ok().flatten();
            if now.is_some() { s.text = now; }
            pass(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_text_is_vencords() {
        let t = |v: Value| text_of(&v);
        let forward = json!([{"message": {"content": "forwarded"}}, {"message": {"content": "second"}}]);
        let automod = json!([{"type": "rich", "description": "no"}, {"type": "auto_moderation_message", "description": "flagged"}]);
        assert_eq!(t(json!({"content": "hi", "message_snapshots": forward, "embeds": automod})).as_deref(), Some("hi"));
        assert_eq!(t(json!({"content": "", "message_snapshots": forward, "embeds": automod})).as_deref(), Some("forwarded"));
        assert_eq!(t(json!({"content": "", "message_snapshots": [], "embeds": automod})).as_deref(), Some("flagged"));
        assert_eq!(t(json!({"content": "", "message_snapshots": [{"message": {"content": ""}}], "embeds": automod})).as_deref(), Some("flagged"));
        for none in [json!({"content": ""}), json!({"embeds": [{"type": "rich", "description": "x"}]}), json!({"embeds": [{"type": "auto_moderation_message"}]}), json!({"content": null, "embeds": null}), json!(null), json!([1])] {
            assert_eq!(t(none), None);
        }
        assert_eq!(t(json!({"content": " "})).as_deref(), Some(" "), "as JavaScript: only an empty text is none");
    }

    const MS: fn(u64) -> Duration = Duration::from_millis;
    fn text(t: &str) -> Option<String> { Some(t.into()) }

    #[test]
    fn a_hover_reads_once_not_on_every_draw() {
        let (mut h, t) = (Hovers::default(), Instant::now());
        assert_eq!(h.drawn(1, t), (None, Ask::First));
        assert_eq!(h.drawn(1, t + MS(16)), (None, Ask::No), "asked already; drawn without it meanwhile");
        assert!(h.answered(1, text("a")), "there it is: draw again");
        for i in 2..500 { assert_eq!(h.drawn(1, t + MS(16 * i)), (text("a"), Ask::No)); }
        // Hovered again later.
        assert_eq!(h.drawn(1, t + MS(20_000)), (text("a"), Ask::Again), "read again, meanwhile what was known");
        assert!(!h.answered(1, text("b")), "other text, same buttons");
        assert_eq!(h.drawn(1, t + MS(20_016)), (text("b"), Ask::No));
        // One without text needs no other draw.
        h.drawn(2, t);
        assert!(!h.answered(2, None) && !h.answered(3, None), "nor one no longer kept");
    }

    #[test]
    fn an_edit_is_read_after_discord_applied_it() {
        let (mut h, t) = (Hovers::default(), Instant::now());
        h.drawn(1, t);
        h.answered(1, None);
        assert_eq!(h.drawn(1, t + MS(500)), (None, Ask::No), "a message with no text");
        h.0.get_mut(&1).unwrap().edited = Some(t + MS(500));
        assert_eq!(h.drawn(1, t + MS(510)).1, Ask::Again);
        assert!(!h.answered(1, None), "read before Discord applied it");
        assert_eq!(h.drawn(1, t + MS(520)).1, Ask::No, "not on every draw");
        assert_eq!(h.drawn(1, t + MS(620)).1, Ask::Again);
        assert!(h.answered(1, text("new")), "text where there was none: the buttons change");
        assert_eq!(h.drawn(1, t + MS(1510)), (text("new"), Ask::Again), "a last time once it has settled");
        assert!(!h.answered(1, text("new")));
        assert_eq!(h.drawn(1, t + MS(1700)).1, Ask::No);
        h.0.get_mut(&1).unwrap().edited = Some(t + MS(1700));
        assert!(h.drawn(1, t + MS(1710)).1 == Ask::Again && h.answered(1, None), "and back");
    }

    #[test]
    fn only_so_many_are_kept() {
        let (mut h, t) = (Hovers::default(), Instant::now());
        for i in 0..MOST as u64 + 10 { h.drawn(i, t + MS(i)); }
        assert_eq!(h.0.len(), MOST);
        assert!(!h.0.contains_key(&0) && h.0.contains_key(&(MOST as u64)), "the ones hovered longest ago go");
    }

    #[test]
    fn with_no_plugin_asking_nothing_is_read_or_kept() {
        let s = MenuSubject { message_id: Some(1), channel_id: Some(2), ..Default::default() };
        assert_eq!((for_menu(&s), for_hover(&s)), (None, None));
        let (tx, rx) = mpsc::channel();
        click(s.clone(), move |s| tx.send((std::thread::current().id(), s)).unwrap());
        assert_eq!(rx.try_recv().unwrap(), (std::thread::current().id(), s), "passed on as it came, at once");
    }

    #[test]
    fn a_click_is_passed_on_even_if_nothing_can_be_read() {
        let s = MenuSubject { message_id: Some(1), channel_id: Some(2), text: Some("as opened".into()), ..Default::default() };
        let (tx, rx) = mpsc::channel();
        assert!(send(Work::Click(s.clone(), Box::new(move |s| tx.send(s).unwrap()))));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), s);
    }
}
