//! "You're typing", on Discord's own task (`ops.typing`, found by its strings).
//!
//! The task (measured on stable 687742) is a future whose state byte is at
//! +0x20; before its first poll (state 0) it holds a boxed inner future
//! `(data, vtable)` at +0x00. When that inner future is ready with nothing,
//! the task drops and frees it the normal way and ends without sending.
//!
//! So to keep the request from going out, Vinny hands the box a copy of its
//! vtable whose `poll` is ready with nothing at once. Discord's own code then
//! does all the cleanup. Anything that doesn't look right leaves it alone.

use std::collections::HashMap;
use std::sync::Mutex;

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

/// Whether this build's task has the layout above: `ldrb w8, [x0, #0x20]`
/// right after the prologue. Checked once, when the hook goes in.
static LAYOUT_OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn check(function: u64) -> bool {
    let ok = safe_read(function + 0x28, 4).is_some_and(|b| b == 0x39408008u32.to_le_bytes());
    LAYOUT_OK.store(ok, std::sync::atomic::Ordering::Relaxed);
    ok
}

/// Called at the start of Discord's typing task, with its arguments.
pub fn on_task(regs: &[u64; 9]) {
    if !LAYOUT_OK.load(std::sync::atomic::Ordering::Relaxed) || !crate::native::TYPING_WATCHED.load(std::sync::atomic::Ordering::Relaxed) { return; }
    let task = regs[0];
    // Only before the first poll: state 0, with the inner future in place.
    let Some(head) = safe_read(task, 0x21) else { return };
    if head[0x20] != 0 { return; }
    let (data, vtable) = (word(&head, 0), word(&head, 1));
    if data == 0 || vtable == 0 { return; }
    if crate::native::verdict(vinny::core::Route::Typing) != vinny::core::RequestVerdict::Drop { return; }
    let Some(copy) = copy_of(vtable) else { return };
    unsafe { std::ptr::write_volatile((task + 8) as *mut u64, copy) };
    static HIDDEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = HIDDEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n.is_power_of_two() { crate::log(&format!("typing: hidden {n} time(s)")); }
}
