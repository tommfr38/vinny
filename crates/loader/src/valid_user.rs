//! ValidUser's side on Discord: while a message is hovered (its hover toolbar is drawn,
//! `hover_bar.rs`), has Discord fetch the users it mentions, so "@unknown-user" turns into
//! their name. Vencord does it on hovering the mention itself (`vault/Research/ValidUser.md`).
//!
//! Unlike Vencord it also asks for them as members of the message's server (`server_info::need`),
//! because Discord now refuses to send most users by id alone.
//!
//! The fetch is Discord's own (`server_info::fetch`): it skips users it has or is fetching,
//! stores the answer, keeps to a 429's wait and doesn't ask again for a user that isn't there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use vinny::plugins::valid_user::mentioned;

/// A pause in the toolbar's draws this long is a new hover.
const NEW_HOVER: Duration = Duration::from_secs(1);
/// Vencord's wait between two lookups.
const BETWEEN: Duration = Duration::from_millis(300);
/// The most users one hover asks for: a message can mention a hundred.
const MOST: usize = 10;

static ON: AtomicBool = AtomicBool::new(false);
/// The message whose toolbar was drawn last, and when.
static LAST: Mutex<Option<(u64, Instant)>> = Mutex::new(None);

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

pub(crate) fn new_hover(last: &mut Option<(u64, Instant)>, message: u64, now: Instant) -> bool {
    let same = last.is_some_and(|(id, at)| id == message && now.duration_since(at) < NEW_HOVER);
    *last = Some((message, now));
    !same
}

/// The hover toolbar of `message` is being drawn. On Discord's UI thread.
pub fn hovered(message: u64, account: Option<u64>) {
    if !ON.load(Ordering::Relaxed) || !new_hover(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), message, Instant::now()) { return; }
    // Off the draw: reading the message takes Discord's cache lock, and no lock may be held for the fetch.
    let started = std::thread::Builder::new().name("vinny-valid-user".into()).spawn(move || {
        // The whole message, so that mentions in embeds and forwards count too.
        let Some(json) = crate::message_text::json(account, None, message) else { return };
        let (me, ids) = (account.unwrap_or(0), mentioned(&json).into_iter().take(MOST).collect::<Vec<_>>());
        // Discord refuses the fetch (403) for most people, also those who share a server with you.
        // Members of the message's server it does send, over the gateway.
        let channel = serde_json::from_str::<serde_json::Value>(&json).ok().and_then(|m| m.get("channel_id")?.as_str()?.parse().ok());
        if let Some(server) = channel.and_then(|c| crate::server_info::server_of(me, c)) {
            let ids = ids.clone();
            // SAFETY: on the UI thread, outside a draw, as `need` asks.
            crate::send_wait::on_main(Box::new(move || unsafe { crate::server_info::need(0, me, server, &ids); }));
        }
        for (n, id) in ids.into_iter().enumerate() {
            if n > 0 { std::thread::sleep(BETWEEN); }
            if !ON.load(Ordering::Relaxed) { return; }
            // SAFETY: on the UI thread, outside a draw, as `fetch` asks.
            crate::send_wait::on_main(Box::new(move || unsafe { crate::server_info::fetch(me, id) }));
        }
    });
    if started.is_err() { crate::log("ValidUser: no thread; nothing is looked up"); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hover_asks_once() {
        let (mut last, t) = (None, Instant::now());
        assert!(new_hover(&mut last, 1, t));
        assert!(!new_hover(&mut last, 1, t + Duration::from_millis(900)));
        assert!(!new_hover(&mut last, 1, t + Duration::from_millis(1800)), "still drawn");
        assert!(new_hover(&mut last, 2, t + Duration::from_millis(1801)), "another message");
        assert!(new_hover(&mut last, 2, t + Duration::from_secs(5)), "hovered again");
    }
}
