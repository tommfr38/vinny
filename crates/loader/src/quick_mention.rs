//! QuickMention's button in the message hover bar (`hover_bar.rs`): it puts a mention of the
//! message's author into the chat's message box.
//!
//! Research: `vault/Research/Message Plugins - Hover Toolbar.md`.
//!
//! As in Vencord, the button is there unless the channel is in a server and you may not send
//! messages in it. Who wrote the message and whether you may send come from Discord's cache.
//! Its lock may not be taken by a thread that has it already (Discord ends itself), and nothing
//! shows that it is free while a row draws, so a thread of Vinny's own asks. The first draw
//! waits 5 ms for it at most; later the row is drawn again. Asked anew on each new hover, as
//! what you may do can change; not on every draw.
//!
//! Only on rows of a chat: elsewhere (pinned messages, search) there is no box to put it in.
//!
//! The click comes from Discord's mouse event, outside any draw. The row says which chat it is
//! in (`message_actions::pane_of`), and the text goes into that chat's box as from Discord's own
//! pickers (`timestamp_picker::in_box`), at the caret. Discord's functions are only called here;
//! nothing is hooked. No name, id or text is logged (D15).

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::emoji_facts::{where_to, ChannelOf, Location, Lock, Locked, PermissionsIn, Unlock, CHANNEL, LOCK, PERMISSIONS, UNLOCK};
use crate::message_actions::{self, Ctx};

const SEND_MESSAGES: u64 = 1 << 11;
/// A pause in the draws this long is a new hover: asked again.
const NEW_HOVER: Duration = Duration::from_secs(1);
const MOST: usize = 256;

static HERE: Location = Location::of(b"vinny/quick_mention.rs\0");

/// Discord's functions, where they are in this process.
struct Discord { lock: Lock, unlock: Unlock, channel: ChannelOf, permissions: PermissionsIn }
static DISCORD: OnceLock<Discord> = OnceLock::new();

/// A message's author, and whether the button is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Answer { author: u64, may: bool }

struct Known { answer: Option<Answer>, row: u64, drawn: Instant, waiting: bool }

#[derive(Default)]
struct Hovers(HashMap<u64, Known>);

impl Hovers {
    /// The bar of `message` is drawn in the row view `row`: whether to ask (again).
    fn drawn(&mut self, message: u64, row: u64, now: Instant) -> bool {
        if let Some(k) = self.0.get_mut(&message) {
            let ask = !k.waiting && now.duration_since(k.drawn) >= NEW_HOVER;
            (k.row, k.drawn, k.waiting) = (row, now, k.waiting || ask);
            return ask;
        }
        if self.0.len() >= MOST && let Some(old) = self.0.iter().min_by_key(|(_, k)| k.drawn).map(|(id, _)| *id) { self.0.remove(&old); }
        self.0.insert(message, Known { answer: None, row, drawn: now, waiting: true });
        true
    }

    /// True if the bar changes. No answer leaves what was known.
    fn answered(&mut self, message: u64, answer: Option<Answer>) -> bool {
        let Some(k) = self.0.get_mut(&message) else { return false };
        k.waiting = false;
        let before = k.answer.is_some_and(|a| a.may);
        if answer.is_some() { k.answer = answer; }
        k.answer.is_some_and(|a| a.may) != before
    }

    fn may(&self, message: u64) -> bool { self.0.get(&message).and_then(|k| k.answer).is_some_and(|a| a.may) }
}

static HOVERS: Mutex<Option<Hovers>> = Mutex::new(None);
/// The channel the last message was found in: most likely the next one's too.
static NEAR: AtomicU64 = AtomicU64::new(0);

fn hovers<R>(f: impl FnOnce(&mut Hovers) -> R) -> R {
    f(HOVERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Hovers::default))
}

fn ready() -> bool { DISCORD.get().is_some() && message_actions::ready() && crate::cached_messages::found() && crate::timestamp_picker::ready() && crate::question::can_ask() }

/// Whether the bar of `message`, being drawn now on Discord's UI thread, has the button.
pub fn shows(message: u64) -> bool {
    if !ready() { return false; }
    let Some(row) = crate::message_row::drawing_row().filter(|r| r.message == message) else { return false };
    if message_actions::origin(row.view, message).is_err() { return false; }
    let (first, ask) = hovers(|h| (!h.0.contains_key(&message), h.drawn(message, row.entity, Instant::now())));
    if ask {
        let me = crate::gateway::screen_account();
        let (tx, rx) = mpsc::sync_channel(1);
        let asked = std::thread::Builder::new().name("vinny-mention".into()).spawn(move || {
            let answer = catch_unwind(AssertUnwindSafe(|| look(message, me))).ok().flatten();
            let changed = hovers(|h| h.answered(message, answer));
            // Drawn without waiting for this: draw it again.
            if tx.try_send(()).is_err() && changed { crate::message_row::redraw_soon(message); }
        });
        match asked {
            // Only asked again: the bar isn't kept waiting.
            Ok(_) if !first => {}
            Ok(_) => { let _ = rx.recv_timeout(Duration::from_millis(5)); }
            Err(_) => { hovers(|h| h.answered(message, None)); }
        }
    }
    hovers(|h| h.may(message))
}

fn author(json: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let id = &v["author"]["id"];
    id.as_u64().or_else(|| id.as_str()?.parse().ok()).filter(|id| *id != 0)
}

/// Asks Discord's cache. On a thread of Vinny's own, which holds no lock of Discord's.
fn look(message: u64, me: Option<u64>) -> Option<Answer> {
    let d = DISCORD.get()?;
    let near = NEAR.load(Ordering::Relaxed);
    crate::forget::with_client(me.unwrap_or(0), near, |client| {
        let client = client as u64;
        let (channel, json) = crate::cached_messages::message(client, near, true, message)?;
        NEAR.store(channel, Ordering::Relaxed);
        let author = author(&json)?;
        let cache = crate::cached_messages::cache_of(client)?;
        // SAFETY: Discord's functions, checked by `install`; `client` is alive while this runs.
        let may = unsafe {
            let locked = Locked::new(d.lock, d.unlock, cache, &HERE);
            // Discord can't say: Vencord's `can` is no then.
            where_to(d.channel, d.permissions, locked.cache(), channel).is_ok_and(|at| at.may(SEND_MESSAGES))
        };
        Some(Answer { author, may })
    })?
}

fn mention(author: u64) -> String { format!("<@{author}> ") }

/// The button under `message` was clicked. On Discord's UI thread, from its mouse event.
pub fn pressed(message: u64, window: u64, app: u64) {
    let Some((row, answer)) = hovers(|h| h.0.get(&message).and_then(|k| Some((k.row, k.answer?)))) else { return };
    if !answer.may { return; }
    let (text, mut put) = (mention(answer.author), false);
    // SAFETY: the mouse event: no view is being updated, and window and app are Discord's.
    let ran = unsafe {
        message_actions::pane_of(&Ctx { message, row, row_view: 0, window, app })
            .and_then(|(pane, _)| crate::question::with_pane(app, &pane, &mut |pane, _| put = crate::timestamp_picker::in_box(pane, app, window, Some(&text))))
    };
    crate::log(&match ran {
        Ok(()) if put => "QuickMention: put a mention into the message box".into(),
        Ok(()) => "QuickMention: the message box didn't take the mention".into(),
        Err(why) => format!("QuickMention: {why}; nothing is done"),
    });
}

const CALLED: [(u64, u64, u64); 4] = [LOCK, UNLOCK, CHANNEL, PERMISSIONS];

/// Finds Discord's functions if this is the build Vinny knows. Patches nothing. The other
/// parts it needs say for themselves whether they are there ([`ready`]).
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if let Some(range) = CALLED.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    let at = |r: (u64, u64, u64)| (m.text_base + slide + r.0) as usize;
    // SAFETY: each is the function its type says, by the hashes above.
    let discord = unsafe {
        Discord {
            lock: std::mem::transmute::<usize, Lock>(at(LOCK)),
            unlock: std::mem::transmute::<usize, Unlock>(at(UNLOCK)),
            channel: std::mem::transmute::<usize, ChannelOf>(at(CHANNEL)),
            permissions: std::mem::transmute::<usize, PermissionsIn>(at(PERMISSIONS)),
        }
    };
    let _ = DISCORD.set(discord);
    if ready() { Ok(()) } else { Err("a part of Vinny it needs isn't there on this Discord".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_vencords_and_the_author_is_read_from_the_message() {
        assert_eq!(mention(12), "<@12> ");
        assert_eq!(author(r#"{"id":"1","author":{"id":"12"}}"#), Some(12));
        for none in [r#"{"author":{}}"#, r#"{"author":{"id":"0"}}"#, "[]", "x"] { assert_eq!(author(none), None); }
    }

    #[test]
    fn asked_once_per_hover_and_a_failed_read_changes_nothing() {
        let (mut h, t) = (Hovers::default(), Instant::now());
        let ms = Duration::from_millis;
        assert!(h.drawn(1, 9, t) && !h.may(1));
        assert!(!h.drawn(1, 9, t + ms(16)), "asked already");
        assert!(h.answered(1, Some(Answer { author: 5, may: true })) && h.may(1));
        for i in 2..200 { assert!(!h.drawn(1, 9, t + ms(16 * i))); }
        assert!(h.drawn(1, 10, t + ms(60_000)) && h.0[&1].row == 10, "a new hover, in another row view");
        assert!(!h.answered(1, None) && h.may(1));
        assert!(h.drawn(1, 10, t + ms(120_000)) && h.answered(1, Some(Answer { author: 5, may: false })) && !h.may(1), "you may not send any more");
        assert!(!h.answered(2, None));
        for i in 0..MOST as u64 + 5 { h.drawn(100 + i, 1, t + ms(200_000 + i)); }
        assert_eq!(h.0.len(), MOST);
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
    }
}
