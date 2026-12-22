//! "You're typing", on Discord's own task (`ops.typing`, found by its strings).
//!
//! The task (measured on stable 687742) is a future whose state byte is at
//! +0x20; before its first poll (state 0) it holds a boxed inner future
//! `(data, vtable)` at +0x00. When that inner future is ready with nothing,
//! the task drops and frees it the normal way and ends without sending.
//!
//! That inner future waits 1.5 s and is ready with the client's store. The task
//! then sends only if the store's record of your typing still says "scheduled"
//! for its channel, and marks it sent. While it says "scheduled", Discord starts
//! no other task.
//!
//! So on a build whose code is known ([`CANCEL`]), Vinny hands the box a copy of
//! its vtable whose `poll` waits just the same, and then calls Discord's own
//! "typing stopped" (what sending a message calls). The task finds nothing
//! scheduled and ends without sending, and the next key press is free to start
//! another: switching the plugin off in the middle of a message works at once.
//!
//! On any other build the copy's `poll` is ready with nothing at once. The task
//! ends too, but the record stays "scheduled" until the message is sent, the
//! box emptied or the channel changed. Discord's own code does all the cleanup
//! either way. Anything that doesn't look right leaves it alone.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use vinny_hook::inline::safe_read;

#[repr(C)]
struct Poll { tag: u64, value: u64 }

/// Ready, with nothing: Discord's typing task then ends without sending.
extern "C" fn ready_with_nothing(_data: u64, _cx: u64) -> Poll { Poll { tag: 0, value: 0 } }

/// Original vtable → Vinny's copy of it, made once, kept forever.
static COPIES: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);

fn word(b: &[u8], i: usize) -> u64 { u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()) }

/// A copy of `vtable` (drop, size, align, poll) with `poll` replaced.
fn copy_of(vtable: u64) -> Option<u64> {
    let mut copies = COPIES.lock().unwrap_or_else(|e| e.into_inner());
    let copies = copies.get_or_insert_with(HashMap::new);
    if let Some(&c) = copies.get(&vtable) { return Some(c); }
    let w = safe_read(vtable, 32)?;
    let (size, align) = (word(&w, 1), word(&w, 2));
    if size > 1 << 20 || align == 0 || !align.is_power_of_two() || align > 4096 { return None; }
    let copy: &'static mut [u64; 4] = Box::leak(Box::new([word(&w, 0), size, align, ready_with_nothing as extern "C" fn(u64, u64) -> Poll as usize as u64]));
    let at = copy.as_ptr() as u64;
    copies.insert(vtable, at);
    Some(at)
}

/// A build whose code for this was read: offsets from Discord's `+0`.
struct Cancel {
    task: u64,
    /// The task's code after its first 16 bytes (Vinny's hook sits there), and
    /// "typing stopped", (&store, channel): start, end and FNV-1a of each.
    code: [(u64, u64, u64); 2],
    /// The inner future's vtable, and the `poll` in it. (2.0.101989 has three
    /// equal vtables with this `poll`; this is the one "start typing" gets.)
    inner: (u64, u64),
}

/// Stable 2.0.101989. In the task, the channel is at +0x10 and the inner future
/// is moved to +0x28 before it is polled.
static CANCEL: Cancel = Cancel {
    task: 0xbac5150,
    code: [(0xbac5160, 0xbac5a40, 0x2d5913a339d32733), (0xbd62b28, 0xbd62c28, 0x6c1d3bc464e9e378)],
    inner: (0x1a5a2bd8, 0xc3f8cec),
};

impl Cancel {
    /// Whether the code `read` (offset, length) gives is this build's.
    fn fits(&self, read: impl Fn(u64, usize) -> Option<Vec<u8>>) -> bool {
        self.code.iter().all(|&(a, b, hash)| read(a, (b - a) as usize).is_some_and(|c| crate::settings_menu::fnv(&c) == hash))
    }
}

/// Discord's "typing stopped" (0: not a known build), the inner future's own
/// vtable and `poll`, and Vinny's copy of that vtable.
static STOPPED: AtomicU64 = AtomicU64::new(0);
static INNER: AtomicU64 = AtomicU64::new(0);
static INNER_POLL: AtomicU64 = AtomicU64::new(0);
static INNER_COPY: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The typing task being polled on this thread: set as its poll starts,
    /// read by [`after_wait`], which that same poll calls.
    static TASK: Cell<u64> = const { Cell::new(0) };
}

/// Gets the cancelling way ready, if this is the build it is known for.
fn prepare(function: u64) -> bool {
    let Some(base) = function.checked_sub(CANCEL.task) else { return false };
    if !CANCEL.fits(|at, len| safe_read(base + at, len)) { return false; }
    let vtable = base + CANCEL.inner.0;
    let Some(w) = safe_read(vtable, 32) else { return false };
    if word(&w, 3) != base + CANCEL.inner.1 { return false; }
    let copy: &'static mut [u64; 4] = Box::leak(Box::new([word(&w, 0), word(&w, 1), word(&w, 2), after_wait as extern "C-unwind" fn(u64, u64) -> Poll as usize as u64]));
    INNER_COPY.store(copy.as_ptr() as u64, Ordering::Relaxed);
    INNER_POLL.store(word(&w, 3), Ordering::Relaxed);
    INNER.store(vtable, Ordering::Relaxed);
    STOPPED.store(base + CANCEL.code[1].0, Ordering::Release);
    true
}

/// The inner future's `poll`, then, once it is ready and typing is hidden,
/// Discord's own cancel. Its result goes back as it is.
extern "C-unwind" fn after_wait(data: u64, cx: u64) -> Poll {
    let poll: extern "C-unwind" fn(u64, u64) -> Poll = unsafe { std::mem::transmute(INNER_POLL.load(Ordering::Relaxed) as usize) };
    let result = poll(data, cx);
    // Still waiting, or the client is gone: the task ends by itself then.
    if result.tag == 1 || result.value == 0 { return result; }
    let task = TASK.get();
    if task == 0 { return result; }
    // The task's words 0..7: its channel is the third, the future it polls the
    // sixth and seventh.
    let words = unsafe { std::ptr::read(task as *const [u64; 7]) };
    let Some(channel) = channel_of(&words, data, INNER_COPY.load(Ordering::Relaxed)) else { return result };
    let hide = std::panic::catch_unwind(|| crate::native::verdict(vinny::core::Route::Typing) == vinny::core::RequestVerdict::Drop);
    if !hide.unwrap_or(false) { return result; }
    // Not inside `catch_unwind`: a panic of Discord's goes to Discord.
    let stopped: extern "C-unwind" fn(*const u64, u64) = unsafe { std::mem::transmute(STOPPED.load(Ordering::Acquire) as usize) };
    stopped(&result.value, channel);
    let _ = std::panic::catch_unwind(hidden);
    result
}

/// The channel of the task with these words, if it is the one polling `data`
/// through Vinny's `copy`.
fn channel_of(task: &[u64; 7], data: u64, copy: u64) -> Option<u64> {
    (task[5] == data && task[6] == copy && copy != 0).then_some(task[2])
}

/// Counts one hidden "you're typing" and logs the 1st, 2nd, 4th, 8th...
fn hidden() {
    static HIDDEN: AtomicU64 = AtomicU64::new(0);
    let n = HIDDEN.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() { crate::log(&format!("typing: hidden {n} time(s)")); }
}

/// Whether this build's task has the layout above: `ldrb w8, [x0, #0x20]`
/// right after the prologue. Checked once, when the hook goes in.
static LAYOUT_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn check(function: u64) -> bool {
    let ok = safe_read(function + 0x28, 4).is_some_and(|b| b == 0x39408008u32.to_le_bytes());
    LAYOUT_OK.store(ok, Ordering::Relaxed);
    if ok { crate::log(if prepare(function) { "typing: hidden through Discord's own cancel" } else { "typing: hidden by ending Discord's task early (not a known build)" }); }
    ok
}

/// Called at the start of Discord's typing task, with its arguments.
pub fn on_task(regs: &[u64; 9]) {
    if !LAYOUT_OK.load(Ordering::Relaxed) { return; }
    let task = regs[0];
    let cancels = STOPPED.load(Ordering::Acquire) != 0;
    // Also when nothing watches any more: a task may still hold Vinny's copy.
    if cancels { TASK.set(task); }
    if !crate::native::TYPING_WATCHED.load(Ordering::Relaxed) { return; }
    // Only before the first poll: state 0, with the inner future in place.
    let Some(head) = safe_read(task, 0x21) else { return };
    if head[0x20] != 0 { return; }
    let (data, vtable) = (word(&head, 0), word(&head, 1));
    if data == 0 || vtable == 0 { return; }
    if cancels && vtable == INNER.load(Ordering::Relaxed) {
        // The plugins are asked when the wait is over (`after_wait`).
        unsafe { std::ptr::write_volatile((task + 8) as *mut u64, INNER_COPY.load(Ordering::Relaxed)) };
        return;
    }
    if crate::native::verdict(vinny::core::Route::Typing) != vinny::core::RequestVerdict::Drop { return; }
    let Some(copy) = copy_of(vtable) else { return };
    unsafe { std::ptr::write_volatile((task + 8) as *mut u64, copy) };
    hidden();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_task_being_polled_gives_its_channel() {
        let task = [1, 2, 77, 4, 0, 0x5000, 0x6000];
        assert_eq!(channel_of(&task, 0x5000, 0x6000), Some(77));
        // Another task's future, Discord's own vtable, no copy made.
        assert_eq!(channel_of(&task, 0x5008, 0x6000), None);
        assert_eq!(channel_of(&task, 0x5000, 0x6008), None);
        assert_eq!(channel_of(&[1, 2, 77, 4, 0, 0x5000, 0], 0x5000, 0), None);
    }

    /// `cargo test -- --ignored the_frozen_build`, on a Mac with Vinny's kept
    /// copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn the_frozen_build_can_cancel() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let text = m.section("__TEXT", "__text").unwrap();
        let read = |at: u64, len: usize| {
            let off = (text.offset as u64 + at + m.text_base - text.addr) as usize;
            m.data.get(off..off + len).map(<[u8]>::to_vec)
        };
        assert!(CANCEL.fits(read));
        // `check`: ldrb w8, [x0, #0x20] right after the prologue.
        assert_eq!(read(CANCEL.task + 0x28, 4), Some(0x39408008u32.to_le_bytes().to_vec()));
        // One byte off anywhere, and it isn't used.
        assert!(!CANCEL.fits(|at, len| read(at, len).map(|mut c| { c[len - 1] ^= 1; c })));
    }
}
