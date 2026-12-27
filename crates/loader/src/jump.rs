//! Discord's "jump to a message" (stable 2.0.102170), for QuickReply and JumpToTop.
//!
//! `+0x6fc20c4(workspace, channel id, message id, cx)` is what a search result's click and
//! the keyboard's jumps call [V]: it shows the channel and scrolls to the message. Vinny calls it
//! on the window's root view, which is the Workspace, inside an update of it.
//! Discord marks the message it jumped to for a moment.

use std::sync::atomic::{AtomicU64, Ordering};

type Range = (u64, u64, u64);

const JUMP: Range = (0x6fc20c4, 0x6fc22d0, 0x4595a8c999b87bc4);

static AT: AtomicU64 = AtomicU64::new(0);

/// Shows `message` of `channel` in `window`, scrolled to.
///
/// # Safety
/// On Discord's UI thread, outside any update (a block on the main queue), with a window Vinny
/// has seen draw and its App.
pub(crate) unsafe fn to_message(window: u64, app: u64, channel: u64, message: u64) -> Result<(), &'static str> {
    let at = AT.load(Ordering::Relaxed) as usize;
    if at == 0 { return Err("Vinny can't jump to messages on this Discord"); }
    if channel == 0 || message == 0 { return Err("no message to jump to"); }
    // SAFETY: the function checked by `install`, with the Workspace leased and its Context.
    unsafe {
        let jump: unsafe extern "C-unwind" fn(u64, u64, u64, *const [u64; 5]) = std::mem::transmute(at);
        crate::question::with_root(window, app, &mut |workspace, cx| jump(workspace, channel, message, cx))
    }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if crate::settings_menu::section_hash(m, JUMP) != Some(JUMP.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", JUMP.0)); }
    AT.store(m.text_base + slide + JUMP.0, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(crate::settings_menu::section_hash(&m, super::JUMP), Some(super::JUMP.2));
    }
}
