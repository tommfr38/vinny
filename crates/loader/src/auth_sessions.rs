//! Your account's real login list, for BetterSessions: Vencord's plugin reads
//! `GET /auth/sessions` (each login's `id_hash` and device), not the gateway's
//! live connections.
//!
//! Stable 2.0.102170. Discord asks for it itself when User Settings opens
//! (`desktop/discord-desktop-user-settings-view/src/account/mod.rs:144`
//! through `ops/account.rs:313`; the route is `crates/http/src/routes/
//! account.rs:208`, `+0xcf5608c`). Its reply is read by `+0xd03b284`, serde's
//! "read a list of logins from bytes", the only caller of the `user_sessions`
//! reader `+0xd06ca8c`. Its x0 is the reply: {pointer, length, …}, measured
//! 2026-12-18 (2874 bytes starting `{"user_sessions"`).
//!
//! A probe reads that reply as it goes by (Discord's call goes on untouched)
//! and hands plugins `VINNY_AUTH_SESSIONS` with each login's `id_hash` and
//! `client_info` (os, platform, location), for the account on screen: the
//! Settings window that asked is that account's. Only while a running plugin
//! asks for it. Nothing of it is logged but a count (D15).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{json, Value};
use vinny_hook::inline::safe_read;

type Range = (u64, u64, u64);

/// The Vinny event: `{"user_sessions": [{"id_hash", "client_info": {"os", "platform", "location"}}]}`.
pub const EVENT: &str = "VINNY_AUTH_SESSIONS";

/// serde's "read the login list from bytes" (whole function).
const READ_LIST: Range = (0xd03b284, 0xd03b344, 0xe28afef0aab6db6d);
/// The `user_sessions` reader it calls, the only thing it reads.
#[cfg(test)]
const READ_SESSIONS: u64 = 0xd06ca8c;
const PROBE: u64 = 213;
/// A reply far larger than any login list isn't one.
const LONGEST: u64 = 1 << 20;

static WANTED: AtomicBool = AtomicBool::new(false);

/// The native host says whether a running plugin asks for [`EVENT`].
pub fn set_wanted(on: bool) { WANTED.store(on, Ordering::Relaxed); }

/// The logins in a reply: their `id_hash` and device, nothing else.
pub fn logins(reply: &[u8]) -> Option<Value> {
    let v: Value = serde_json::from_slice(reply).ok()?;
    let list: Vec<Value> = v.get("user_sessions")?.as_array()?.iter().filter_map(|s| {
        let id = s.get("id_hash")?.as_str()?;
        let info = s.get("client_info");
        let text = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_str).unwrap_or("");
        Some(json!({ "id_hash": id, "client_info": { "os": text("os"), "platform": text("platform"), "location": text("location") } }))
    }).collect();
    Some(json!({ "user_sessions": list }))
}

extern "C" fn read(_: u64, regs: *const [u64; 9]) {
    if !WANTED.load(Ordering::Relaxed) || regs.is_null() { return; }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let input = unsafe { (*regs)[0] };
        let Some(words) = safe_read(input, 16) else { return };
        let (at, len) = (u64::from_le_bytes(words[..8].try_into().unwrap()), u64::from_le_bytes(words[8..16].try_into().unwrap()));
        if at == 0 || len == 0 || len > LONGEST { return; }
        let Some(reply) = safe_read(at, len as usize) else { return };
        let Some(list) = logins(&reply) else {
            crate::log("auth sessions: Discord's login list reply isn't what Vinny knows");
            return;
        };
        let me = crate::gateway::screen_account();
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 5 {
            let n = list["user_sessions"].as_array().map_or(0, Vec::len);
            crate::log(&format!("auth sessions: Discord read your login list ({n} logins), for the account on screen{}", if me.is_some() { "" } else { " (not known yet)" }));
        }
        crate::native::send(crate::native::Work::Gateway(vec![(EVENT.into(), list.to_string())], me));
    }));
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if crate::settings_menu::section_hash(m, READ_LIST) != Some(READ_LIST.2) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", READ_LIST.0));
    }
    vinny_hook::points::hookable(m, m.text_base + READ_LIST.0)?;
    std::mem::forget(unsafe { vinny_hook::inline::probe((m.text_base + slide + READ_LIST.0) as usize, PROBE, read)? });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_each_logins_id_and_device_are_kept() {
        let reply = br#"{"user_sessions":[
            {"id_hash":"abc","approx_last_used_time":"2026-12-18T10:00:00Z","client_info":{"os":"Android","platform":"Discord Android","location":"Budapest, Hungary","ip":"S3CRET"}},
            {"id_hash":"def","client_info":{"os":"Mac OS X"}},
            {"client_info":{"os":"no id"}}
        ]}"#;
        assert_eq!(logins(reply), Some(json!({"user_sessions": [
            {"id_hash": "abc", "client_info": {"os": "Android", "platform": "Discord Android", "location": "Budapest, Hungary"}},
            {"id_hash": "def", "client_info": {"os": "Mac OS X", "platform": "", "location": ""}},
        ]})));
        assert_eq!(logins(b"{}"), None);
        assert_eq!(logins(b"not json"), None);
    }

    /// Needs the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn the_reader_is_the_frozen_builds() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        assert_eq!(crate::settings_menu::section_hash(&m, READ_LIST), Some(READ_LIST.2));
        vinny_hook::points::hookable(&m, m.text_base + READ_LIST.0).unwrap();
        // It reads the login list only: its one call is the user_sessions reader.
        let text = m.section("__TEXT", "__text").unwrap();
        let calls: Vec<u64> = (READ_LIST.0..READ_LIST.1).step_by(4).filter_map(|off| {
            let at = (text.offset + m.text_base + off - text.addr) as usize;
            let w = u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
            (w >> 26 == 0b100101).then(|| (off as i64 + (((w & 0x03ff_ffff) << 6) as i32 >> 6) as i64 * 4) as u64)
        }).collect();
        assert_eq!(calls[0], READ_SESSIONS);
    }
}
