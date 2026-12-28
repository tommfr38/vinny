//! Streamer mode while you stream (Vencord's StreamerModeOnStream).
//!
//! Research: `vault/Research/StreamerModeOnStream.md`. `+0x84d9294(on, 0, cx)`
//! is what Discord's "toggle streamer mode" action calls [V], so the setting,
//! the screen and everything else follow as if you had switched it yourself.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde_json::Value;

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `(enabled, set by Discord itself, &mut App)`: the current account's streamer mode. Called.
const SET: Range = (0x84d9294, 0x84d937c, 0xe5abce0828742027);
/// What [`SET`] calls with an account.
const SET_FOR: Range = (0x84d9554, 0x84d97ec, 0x2d369bf31b3c4932);
const GUARDS: [Range; 2] = [SET, SET_FOR];

static ON: AtomicBool = AtomicBool::new(false);
static SET_AT: AtomicU64 = AtomicU64::new(0);

pub fn set(on: bool) { ON.store(on, Ordering::Relaxed) }

/// What streamer mode should now be, if this event is about your own stream.
fn wanted(name: &str, json: &str, me: u64) -> Option<bool> {
    let event: Value = serde_json::from_str(json).ok()?;
    let d = if event.get("op").is_some() && event.get("d").is_some() { &event["d"] } else { &event };
    // "guild:<server>:<channel>:<user>" or "call:<channel>:<user>".
    let owner = d["stream_key"].as_str()?.rsplit(':').next()?.parse::<u64>().ok()?;
    (owner == me).then_some(name == "STREAM_CREATE")
}

/// Every gateway event, on the thread about to apply it.
pub fn before(client: u64, name: &str, json: impl FnOnce() -> Option<String>) {
    if !ON.load(Ordering::Relaxed) || !matches!(name, "STREAM_CREATE" | "STREAM_DELETE") { return; }
    let Some(on) = crate::gateway::me_of(client).and_then(|me| wanted(name, &json()?, me)) else { return };
    crate::send_wait::on_main(Box::new(move || switch(on)));
}

fn switch(to: bool) {
    let at = SET_AT.load(Ordering::Relaxed) as usize;
    if at == 0 || !ON.load(Ordering::Relaxed) { return; }
    // SAFETY: the function checked by `install`, on the UI thread, with the App of an update.
    let set: unsafe extern "C-unwind" fn(u64, u64, u64) = unsafe { std::mem::transmute(at) };
    let done = crate::question::windows().into_iter().any(|(window, app)| unsafe {
        crate::question::with_root(window, app, &mut |_, cx| set(u64::from(to), 0, cx[0])).is_ok()
    });
    crate::log(if done { "StreamerModeOnStream: told Discord to switch streamer mode" } else { "StreamerModeOnStream: no window to switch streamer mode in" });
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    match GUARDS.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        Some(range) => Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)),
        None => Ok(()),
    }
}

/// Finds Discord's function. Patches nothing.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    SET_AT.store(m.text_base + slide + SET.0, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_your_own_stream_counts() {
        assert_eq!(wanted("STREAM_CREATE", r#"{"stream_key":"guild:1:2:7","region":"x"}"#, 7), Some(true));
        assert_eq!(wanted("STREAM_DELETE", r#"{"op":0,"d":{"stream_key":"call:2:7"}}"#, 7), Some(false));
        assert_eq!(wanted("STREAM_CREATE", r#"{"stream_key":"guild:1:2:17"}"#, 7), None);
        assert_eq!(wanted("STREAM_CREATE", "{}", 7), None);
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        check(&m).unwrap();
    }
}
