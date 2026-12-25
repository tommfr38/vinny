//! "Edit your last message" (Up in an empty message bar, and `s/old/new`), for
//! MessageLogger: a deleted message it kept is passed over, as Vencord's patch
//! on Discord web's `getLastEditableMessage` does (`.find(m => !m.deleted && …)`).
//!
//! Stable 2.0.102170 (`vault/Research/Port 989 Rows.md`; how it was first found,
//! on 687742: `vault/Research/Edit Last Message.md`): Up runs the chat pane's
//! EditLastMessage handler (pane_edit.rs:455, `+0x3ca2ed4`). Under Discord's
//! cache read lock it walks the channel's loaded messages, newest first
//! (`+0xc6da7b0`), and asks `+0xc6d86d4(message, you)` of each: "may you edit
//! this one?". The first yes is opened for editing; a no moves on to the next
//! older message. The `s/old/new` edit asks the same function (its own walk,
//! `+0xc6d3914`).
//!
//! Vinny stands in for that function: Discord's own answer, turned into a no
//! for a delete MessageLogger kept. So Up lands on your next older editable
//! message, or does nothing when there is none, as if the delete had gone.
//! Nothing in Discord's memory is written. With MessageLogger off nothing is
//! kept, and every answer is Discord's.

use std::sync::atomic::{AtomicU64, Ordering};

/// "May you edit this message?": `(message data, your user id) -> x0`, 0 = no.
/// The one function replaced.
const CAN_EDIT: (u64, u64, u64) = (0xc6d86d4, 0xc6d8794, 0x9ce1924141bc4308);
/// Up's walk: calls `CAN_EDIT` once per message, newest first, and goes on to
/// the next older message on a no. Checked, not patched.
const LAST_EDITABLE: (u64, u64, u64) = (0xc6da7b0, 0xc6daa18, 0x86f7cbf5e67a4a86);
/// `s/old/new`'s walk: newest first too, passes the same message data to
/// `CAN_EDIT`. Checked, not patched.
const SED_WALK: (u64, u64, u64) = (0xc6d3914, 0xc6d39f0, 0x3b1728b0f5d1128f);

/// The message id in the message data `CAN_EDIT` gets (the `Arc`'s data;
/// `+0x1f8` from the `Arc` itself). Seen live: the kept delete's id.
const MESSAGE_ID: u64 = 0x1e8;

/// Discord's `CAN_EDIT`, as moved by the hook.
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Kept deletes passed over so far (logged once, as a count).
static PASSED: AtomicU64 = AtomicU64::new(0);

/// The answer to give: Discord's, except that a yes for a kept delete becomes
/// a no. The id is only read for a yes (most messages walked aren't yours).
fn answer(discord: u64, id: impl FnOnce() -> Option<u64>, kept: impl FnOnce(u64) -> bool) -> u64 {
    if discord == 0 { return 0; }
    match id() {
        Some(id) if kept(id) => 0,
        _ => discord,
    }
}

/// The id in message data Discord just read (it holds the message under its
/// read lock for the whole call).
///
/// # Safety
/// `message` must be the message data pointer `CAN_EDIT` was given.
unsafe fn message_id(message: u64) -> Option<u64> {
    if message == 0 { return None; }
    Some(unsafe { ((message + MESSAGE_ID) as *const u64).read_unaligned() })
}

extern "C" fn can_edit(message: u64, me: u64) -> u64 {
    let original: extern "C" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    let discord = original(message, me);
    // Only Vinny's own lookup is guarded: a panic there keeps Discord's answer.
    let kept = |id: u64| std::panic::catch_unwind(|| crate::message_row::kept_delete(id)).unwrap_or(false);
    let given = answer(discord, || unsafe { message_id(message) }, kept);
    if given != discord && PASSED.fetch_add(1, Ordering::Relaxed) == 0 {
        crate::log("edit_last: passed over a kept delete (Up / s///): Discord moves on to your next older message");
    }
    given
}

/// Hooks Discord's "may you edit this message?" if this is the build Vinny
/// knows. Runs before Discord's main (no other threads yet), like the other
/// hooks: the function is never running while it is patched.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [CAN_EDIT, LAST_EDITABLE, SED_WALK] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + CAN_EDIT.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + CAN_EDIT.0) as usize, can_edit as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_yes_for_a_kept_delete_turns_into_a_no() {
        let kept = |id: u64| id == 7;
        assert_eq!(answer(1, || Some(7), kept), 0, "a kept delete: no, the walk goes on");
        assert_eq!(answer(1, || Some(8), kept), 1, "any other message: Discord's yes");
        assert_eq!(answer(0x101, || Some(8), kept), 0x101, "Discord's yes is passed on as it was");
        assert_eq!(answer(1, || None, kept), 1, "no id: Discord's answer");
        assert_eq!(answer(0, || panic!("a no needs no id"), |_| panic!("nor a lookup")), 0, "Discord's no stays a no");
    }

    #[test]
    fn the_id_is_read_where_discord_keeps_it() {
        let mut data = [0u64; 0x200 / 8];
        data[(MESSAGE_ID / 8) as usize] = 0x15f7_4688_fd82_008e;
        assert_eq!(unsafe { message_id(data.as_ptr() as u64) }, Some(0x15f7_4688_fd82_008e));
        assert_eq!(unsafe { message_id(0) }, None);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        let all = [CAN_EDIT, LAST_EDITABLE, SED_WALK];
        for range in all { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [CAN_EDIT] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
