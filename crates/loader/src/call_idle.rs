//! Being left alone in calls: Discord neither ends a DM call you are alone in after 3 minutes,
//! nor moves you to a server's AFK channel (Vencord's DisableCallIdle).
//!
//! Research: `vault/Research/Easy Ports - Quotes and Calls.md`.
//!
//! Stable 2.0.102170 [V]:
//! - `+0xbbff648` answers "are you alone in this private call?" (a DM or group, one person at
//!   most) with the call's channel, or none. On a voice change (`+0xbbff914`) and on joining a
//!   call (`+0xbd8b58c`) a channel starts the 180 s timer, none stops it. When the timer ends
//!   (`+0xba5d82c`) it is asked again, and only a channel ends the call and leaves the
//!   "bandwidth patrol" message. Those are its only callers.
//! - `+0xae8eef4` (`ops-voice/src/guild_afk_timeout.rs`) runs when you go idle, or change
//!   channel: it cancels its timers and, if you are idle in a server's voice channel, starts new
//!   ones: `+0xae63ad8` moves you to the AFK channel after the server's timeout, `+0xae63dc4`
//!   leaves the call after 5 hours. Both are the poll functions of tasks: 1 is "not yet".
//!
//! While the plugin is on, the first answers "none", and the two tasks answer "not yet" without
//! looking at their timer. That holds for timers that already run, too; Discord cancels the tasks
//! as it always does. Off, all three run as they were called.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// (client, whether a channel follows, the channel) -> the same, if you are alone there. Replaced.
const ALONE: Range = (0xbbff648, 0xbbff738, 0xa24e6d5c37e14afc);
/// (task, the async context it waits with) -> 0 when done, 1 when not yet. Both replaced.
const MOVE: Range = (0xae63ad8, 0xae63dc4, 0xdfe3fcae4ccbca25);
const LEAVE: Range = (0xae63dc4, 0xae64070, 0xb7b1842569029499);
/// Relied on: the callers of the first, and what starts and cancels the two tasks.
const CHANGED: Range = (0xbbff914, 0xbbff96c, 0x0d6952d77d0379ab);
const JOIN: Range = (0xbd8b58c, 0xbd8b9f8, 0x7a4ddfd7209f5d29);
const ENDED: Range = (0xba5d82c, 0xba5de7c, 0x40b3b619e21335d9);
const AFK: Range = (0xae8eef4, 0xae8f344, 0xae629faad9a090e0);
const GUARDS: [Range; 7] = [ALONE, MOVE, LEAVE, CHANGED, JOIN, ENDED, AFK];

const NOT_YET: u64 = 1;

static ON: AtomicBool = AtomicBool::new(false);
static ALONE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static MOVE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static LEAVE_ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// An optional channel, in x0 and x1.
#[repr(C)]
#[derive(Debug, PartialEq, Eq)]
struct Channel { some: u64, id: u64 }

type Alone = unsafe extern "C-unwind" fn(u64, u64, u64) -> Channel;
type Poll = unsafe extern "C-unwind" fn(u64, u64) -> u64;

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

fn on() -> bool { ON.load(Ordering::Relaxed) }

unsafe extern "C-unwind" fn alone(client: u64, some: u64, id: u64) -> Channel {
    if on() { return Channel { some: 0, id: 0 }; }
    let original: Alone = unsafe { std::mem::transmute(ALONE_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(client, some, id) }
}

unsafe fn poll(task: u64, context: u64, original: &AtomicU64) -> u64 {
    if on() { return NOT_YET; }
    let original: Poll = unsafe { std::mem::transmute(original.load(Ordering::Relaxed) as usize) };
    unsafe { original(task, context) }
}
unsafe extern "C-unwind" fn afk_move(task: u64, context: u64) -> u64 { unsafe { poll(task, context, &MOVE_ORIGINAL) } }
unsafe extern "C-unwind" fn afk_leave(task: u64, context: u64) -> u64 { unsafe { poll(task, context, &LEAVE_ORIGINAL) } }

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    let hooks: [(Range, usize, &AtomicU64); 3] = [
        (ALONE, alone as *const () as usize, &ALONE_ORIGINAL),
        (MOVE, afk_move as *const () as usize, &MOVE_ORIGINAL),
        (LEAVE, afk_leave as *const () as usize, &LEAVE_ORIGINAL),
    ];
    for (range, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_nobody_is_alone_and_no_timer_ends_and_off_discord_decides() {
        unsafe extern "C-unwind" fn discords(_: u64, some: u64, id: u64) -> Channel { Channel { some, id } }
        unsafe extern "C-unwind" fn done(task: u64, context: u64) -> u64 { task + context }
        ALONE_ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        for original in [&MOVE_ORIGINAL, &LEAVE_ORIGINAL] { original.store(done as *const () as u64, Ordering::Relaxed); }
        unsafe {
            assert_eq!(alone(9, 1, 7), Channel { some: 1, id: 7 });
            assert_eq!((afk_move(0, 0), afk_leave(0, 0)), (0, 0));
            assert_eq!((afk_move(0, 5), afk_leave(0, 6)), (5, 6), "the context is passed on: without it Discord crashes");
            set(true);
            assert_eq!(alone(9, 1, 7).some, 0);
            assert_eq!((afk_move(0, 0), afk_leave(0, 0)), (NOT_YET, NOT_YET));
            set(false);
            assert_eq!((alone(9, 1, 7).some, afk_move(0, 0)), (1, 0));
        }
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [ALONE, MOVE, LEAVE] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
