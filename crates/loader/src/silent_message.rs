//! SilentMessageToggle's state: whether what you send goes silently. The bell in the message bar
//! (`composer.rs`) switches it, `send_hook.rs` and `sticker_send.rs` ask it.
//!
//! As in Vencord the bell is only in the main chat's bar, but while it is on every message sent
//! from a box of Discord's is silent, a thread's beside the chat too (its listener is for all).
//! Another channel in the main chat switches it off, unless its "Persist State" is on.
//! `vault/Research/Message Plugins - Sending.md`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

const NAME: &str = "SilentMessageToggle";

/// Whether the plugin runs.
static RUNS: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);
/// The channel whose bar was drawn last in the main chat.
static CHANNEL: AtomicU64 = AtomicU64::new(0);

/// The plugin starts or stops. Switched off, it forgets its state.
pub fn set(runs: bool) {
    RUNS.store(runs, Relaxed);
    if !runs { ON.store(false, Relaxed); }
}

/// Whether there is a bell: the plugin runs and this Discord's `@silent` is the one Vinny knows.
pub fn enabled() -> bool { RUNS.load(Relaxed) && crate::send_hook::can_silence() }

/// Whether what is sent now goes silently.
pub fn on() -> bool { ON.load(Relaxed) && enabled() }

/// The main chat's bar is drawn for `channel`: whether its bell is on.
pub fn drawn(channel: u64) -> bool { moved_to(channel, || crate::native::named_setting(NAME, "persistState") == Some(true)) }

fn moved_to(channel: u64, persist: impl Fn() -> bool) -> bool {
    if CHANNEL.swap(channel, Relaxed) != channel && ON.load(Relaxed) && !persist() { ON.store(false, Relaxed); }
    ON.load(Relaxed)
}

/// The bell was clicked. Its new state.
pub fn toggle() -> bool { !ON.fetch_xor(true, Relaxed) }

/// A silent message went on to Discord's send.
pub fn sent() {
    if crate::native::named_setting(NAME, "autoDisable") == Some(false) { return; }
    ON.store(false, Relaxed);
    crate::overlay::redraw_bars_soon();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_channel_switches_it_off_unless_it_persists() {
        assert!(!moved_to(1, || false));
        assert!(toggle());
        assert!(moved_to(1, || false), "the same channel drawn again");
        assert!(moved_to(2, || true));
        assert!(!moved_to(1, || false));
        assert!(!moved_to(2, || false), "and it stays off");
        assert!(toggle() && !toggle());
        assert!(toggle());
        sent();
        assert!(!moved_to(2, || true), "one message, unless Auto Disable is off");
        set(true);
        assert!(toggle());
        set(false);
        assert!(!moved_to(2, || true), "switched off, it forgets");
    }
}
