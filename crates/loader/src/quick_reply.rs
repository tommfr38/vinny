//! QuickReply: Cmd+Up/Down moves the reply through the chat's messages, with Shift the edit
//! through your own.
//!
//! No Discord code is patched. While the plugin runs, a macOS key monitor takes these four key
//! presses; off, there is no monitor. The chat is the one that drew a message row last, its
//! messages come from Discord's cache, and the reply or editor is started by the action the
//! message menu uses, after Discord's own jump to the message (`jump.rs`). Going past the newest
//! or oldest message drops the reply or closes the editor as Discord's own buttons do.
//!
//! shortcut: Vencord jumps only to a message that is off screen; which are on screen isn't
//! known here, so Discord's jump runs every time.
//! shortcut: with several windows the first one Vinny drew gets the action.

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use serde_json::Value;

use crate::message_actions::{self, Ctx, InPane};

const NAME: &str = "QuickReply";
const UP: u16 = 126;
const DOWN: u16 = 125;

type Range = (u64, u64, u64);

/// `(pane, &Reply, cx)`: sets the reply the next message goes with, as the reply bar's buttons
/// and a picked reply do; tag -1 is none [V].
const SET_REPLY: Range = (0x3c77ea0, 0x3c78140, 0x0d04bb7b19adb560);
/// `(pane, cx)`: closes the message editor without saving, and gives the message bar the
/// keyboard back [V: it is the only one of the pane's edit calls that only clears the editor].
const CANCEL_EDIT: Range = (0x3ca4438, 0x3ca4554, 0xab00ed04ea7f1ce0);
static SET_REPLY_AT: AtomicU64 = AtomicU64::new(0);
static CANCEL_EDIT_AT: AtomicU64 = AtomicU64::new(0);

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for (range, to) in [(SET_REPLY, &SET_REPLY_AT), (CANCEL_EDIT, &CANCEL_EDIT_AT)] {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
        to.store(m.text_base + slide + range.0, Ordering::Relaxed);
    }
    Ok(())
}
const SHIFT: u64 = 1 << 17;
const CONTROL: u64 = 1 << 18;
const OPTION: u64 = 1 << 19;
const COMMAND: u64 = 1 << 20;

/// The plugin starts or stops. Any thread.
pub fn set(on: bool) {
    if cfg!(test) { return; }
    dispatch2::DispatchQueue::main().exec_async(move || {
        MONITOR.with(|m| {
            let mut m = m.borrow_mut();
            match (on, m.is_some()) {
                (true, false) => *m = watch(),
                (false, true) => if let Some(old) = m.take() { unsafe { let _: () = msg_send![class!(NSEvent), removeMonitor: &*old]; } },
                _ => {}
            }
        });
    });
}

thread_local! { static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) }; }

/// `(up, edit)` if the key is one of the four.
fn asked(code: u16, flags: u64) -> Option<(bool, bool)> {
    let wanted = (code == UP || code == DOWN) && flags & COMMAND != 0 && flags & (CONTROL | OPTION) == 0;
    wanted.then_some((code == UP, flags & SHIFT != 0))
}

/// Main thread.
fn watch() -> Option<Retained<AnyObject>> {
    const KEY_DOWN: u64 = 1 << 10;
    let keys = RcBlock::new(|event: *mut AnyObject| -> *mut AnyObject {
        let ours = catch_unwind(AssertUnwindSafe(|| {
            if event.is_null() { return false; }
            let (code, flags): (u16, usize) = unsafe { (msg_send![event, keyCode], msg_send![event, modifierFlags]) };
            let Some((up, edit)) = asked(code, flags as u64) else { return false };
            // Outside this event: Discord's views are updated.
            crate::send_wait::on_main(Box::new(move || { let _ = catch_unwind(|| step(up, edit)); }));
            true
        })).unwrap_or(false);
        if ours { std::ptr::null_mut() } else { event }
    });
    let monitor: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: KEY_DOWN, handler: &*keys] };
    if monitor.is_none() { crate::log("quick reply: macOS gave no key monitor"); }
    monitor
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step { Go(u64), End, Stay }

/// Vencord's `getNextMessage`, over `ids` (oldest first) of which `fits` count: from no message
/// (or one that isn't there) the newest; else the next older or newer, and past the end none.
fn next(ids: &[u64], current: Option<u64>, up: bool, mut fits: impl FnMut(u64) -> bool) -> Step {
    let at = current.and_then(|c| ids.iter().position(|i| *i == c));
    let found = match at {
        None => ids.iter().rev().copied().find(|i| fits(*i)),
        Some(at) if up => ids[..at].iter().rev().copied().find(|i| fits(*i)),
        Some(at) => ids[at + 1..].iter().copied().find(|i| fits(*i)),
    };
    match found {
        Some(id) => Step::Go(id),
        None if at.is_some() => Step::End,
        None => Step::Stay,
    }
}

fn id_of(v: &Value) -> Option<u64> { v.as_str()?.parse().ok() }

/// Whether the message `v` can be gone to. `shut_out`: its author is one you blocked or ignore,
/// as the settings count them.
fn fits(v: &Value, me: u64, edit: bool, shut_out: impl Fn(u64) -> bool) -> bool {
    const EPHEMERAL: u64 = 1 << 6;
    let Some(author) = id_of(&v["author"]["id"]) else { return false };
    v["type"].as_u64().is_some_and(message_actions::can_be_replied_to)
        && v["flags"].as_u64().is_none_or(|f| f & EPHEMERAL == 0)
        // A forward has no text of its own to edit.
        && (!edit || author == me && v["message_snapshots"].as_array().is_none_or(Vec::is_empty))
        && !shut_out(author)
}

/// The chat that drew a row last, and the window it is in.
fn chat() -> Option<(Ctx, InPane)> {
    let mut why = "no message has been drawn yet";
    for (message, app, row) in crate::message_row::last_drawn() {
        let Some((window, _)) = crate::question::windows().into_iter().find(|w| w.1 == app) else { continue };
        let ctx = Ctx { message, row, row_view: 0, window, app };
        // SAFETY: the main queue, outside any update.
        match unsafe { message_actions::in_pane(&ctx) } {
            Ok(found) => return Some((ctx, found)),
            Err(e) => why = e,
        }
    }
    crate::log(&format!("quick reply: no chat: {why}"));
    None
}

/// One key press, on the main queue.
fn step(up: bool, edit: bool) {
    let Some((ctx, found)) = chat() else { return };
    if !found.may_send { return; }
    let ignore = crate::native::named_setting(NAME, "ignoreBlockedAndIgnored") != Some(false);
    let mention = crate::native::text_setting(NAME, "shouldMention");
    let pane = found.pane;
    // Two updates of the pane: the jump between them is the workspace's.
    let chosen = Cell::new((Step::Stay, None));
    let mut choose = |at: u64, cx: &[u64; 5]| {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: inside the pane's update, with its Context, holding no lock.
            let current = if edit { found.editing } else { unsafe { crate::send_wait::replying_to(at, cx) } };
            let Some(ids) = crate::cached_messages::loaded(found.client, pane.channel) else {
                crate::log("quick reply: the chat's messages can't be read");
                return;
            };
            let to = next(&ids, current, up, |id| {
                if crate::message_row::kept_delete(id) { return false; }
                let Some((_, json)) = crate::cached_messages::message(found.client, pane.channel, false, id) else { return false };
                let Ok(v) = serde_json::from_str::<Value>(&json) else { return false };
                fits(&v, found.me, edit, |author| {
                    let (blocked, ignored) = crate::friends::shut_out(found.me, author);
                    ignore && (blocked || ignored) || crate::no_blocked::hides(blocked, ignored)
                })
            });
            chosen.set((to, current));
        }));
    };
    // SAFETY: the main queue, outside any update.
    if let Err(why) = unsafe { crate::question::with_pane(ctx.app, &pane, &mut choose) } { return crate::log(&format!("quick reply: {why}")); }
    let (to, current) = chosen.get();
    if let Step::Go(id) = to {
        // SAFETY: as above.
        if let Err(why) = unsafe { crate::jump::to_message(ctx.window, ctx.app, pane.channel, id) } { crate::log(&format!("quick reply: {why}")); }
    }
    let mut act = |at: u64, cx: &[u64; 5]| {
        let _ = catch_unwind(AssertUnwindSafe(|| match to {
            Step::Go(id) => {
                // SAFETY: inside the pane's update, with its Context.
                let go = || unsafe { message_actions::start(at, ctx.window, cx, edit, id, mention != "false") };
                // "follow": NoReplyMention, if it runs, says whether this reply pings.
                if mention == "true" || mention == "false" { crate::reply_ping::as_asked(go) } else { go() }
            }
            // SAFETY: as above.
            Step::End if current.is_some() => unsafe { end(at, cx, edit) },
            _ => {}
        }));
    };
    // SAFETY: the main queue, outside any update.
    if let Err(why) = unsafe { crate::question::with_pane(ctx.app, &pane, &mut act) } { crate::log(&format!("quick reply: {why}")); }
    if matches!(to, Step::Go(_)) { keep_focus(ctx.window, ctx.app); }
}

/// Discord carries the jump out when it draws next, and gives the message list the keyboard then:
/// what has it now (the message box, or the editor) gets it back.
fn keep_focus(window: u64, app: u64) {
    extern "C" fn back(kept: *mut u8) {
        // SAFETY: the box made below, once.
        let (id, window, app) = *unsafe { Box::from_raw(kept as *mut (u64, u64, u64)) };
        // SAFETY: the main queue, with a window Discord still has.
        let _ = catch_unwind(|| if crate::question::knows(window, app) { unsafe { crate::category_dialog::focus(id, window, app) } });
    }
    unsafe extern "C" {
        static _dispatch_main_q: u8;
        fn dispatch_time(when: u64, delta: i64) -> u64;
        fn dispatch_after_f(when: u64, queue: *const u8, ctx: *mut u8, work: extern "C" fn(*mut u8));
    }
    let Some(id) = crate::category_dialog::focused_in(window) else { return };
    // SAFETY: libdispatch, with a context `back` frees.
    unsafe { dispatch_after_f(dispatch_time(0, 100_000_000), &raw const _dispatch_main_q, Box::into_raw(Box::new((id, window, app))) as *mut u8, back) }
}

/// Drops the pending reply.
///
/// # Safety
/// As [`end`].
pub(crate) unsafe fn drop_reply(pane: u64, cx: &[u64; 5]) { unsafe { end(pane, cx, false) } }

/// Drops the pending reply, or closes the editor.
///
/// # Safety
/// Inside an update of the pane `pane` with its `cx`.
unsafe fn end(pane: u64, cx: &[u64; 5], edit: bool) {
    let at = if edit { &CANCEL_EDIT_AT } else { &SET_REPLY_AT }.load(Ordering::Relaxed) as usize;
    if at == 0 { return; }
    // SAFETY: the functions `install` checked, with the arguments Discord gives them. A reply of
    // tag -1 has no other word that is read as more than a number.
    unsafe {
        if edit {
            std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *const [u64; 5])>(at)(pane, cx);
        } else {
            let none: [u64; 7] = [u64::MAX, 0, 0, 0, 0, 0, 0];
            std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *const [u64; 7], *const [u64; 5])>(at)(pane, &none, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for r in [SET_REPLY, CANCEL_EDIT] { assert_eq!(crate::settings_menu::section_hash(&m, r), Some(r.2), "+{:#x}", r.0); }
    }

    #[test]
    fn only_command_with_an_arrow() {
        assert_eq!(asked(UP, COMMAND), Some((true, false)));
        assert_eq!(asked(DOWN, COMMAND | SHIFT), Some((false, true)));
        assert_eq!(asked(UP, 0), None);
        assert_eq!(asked(UP, COMMAND | OPTION), None);
        assert_eq!(asked(36, COMMAND), None);
    }

    #[test]
    fn the_arrows_walk_the_messages_that_fit() {
        let ids = [1, 2, 3, 4];
        let odd = |i: u64| i % 2 == 1;
        assert_eq!(next(&ids, None, true, odd), Step::Go(3), "the newest");
        assert_eq!(next(&ids, None, false, odd), Step::Go(3));
        assert_eq!(next(&ids, Some(3), true, odd), Step::Go(1));
        assert_eq!(next(&ids, Some(1), true, odd), Step::End, "past the oldest");
        assert_eq!(next(&ids, Some(3), false, odd), Step::End, "past the newest");
        assert_eq!(next(&ids, Some(9), true, odd), Step::Go(3), "not loaded");
        assert_eq!(next(&[], None, true, odd), Step::Stay);
    }

    #[test]
    fn what_can_be_gone_to() {
        let v: Value = serde_json::from_str(r#"{"type":0,"author":{"id":"7"}}"#).unwrap();
        assert!(fits(&v, 7, true, |_| false));
        assert!(fits(&v, 1, false, |_| false));
        assert!(!fits(&v, 1, true, |_| false), "not yours to edit");
        assert!(!fits(&v, 1, false, |a| a == 7), "blocked");
        for odd in [r#"{"type":6,"author":{"id":"7"}}"#, r#"{"type":0,"flags":64,"author":{"id":"7"}}"#] {
            assert!(!fits(&serde_json::from_str(odd).unwrap(), 7, false, |_| false));
        }
    }
}
