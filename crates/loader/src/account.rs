//! Who you are: your account's id, for plugins that tell your own messages
//! apart (MessageLogger's Ignore Self). Vinny learns it by itself; no plugin
//! has to be switched on for it: every plugin works on its own (Decisions D21).
//!
//! When Discord connects, its gateway session reads the head of READY
//! (`ReadyHead`: session_id, resume_gateway_url, auth_token, qos_token,
//! user) before the rest goes to its state. `user` is a `ReadyUser { id }`,
//! and one function builds it: the serde visitor `+0xce2e8c8` (the only one
//! with the "struct ReadyUser with 1 element" message; stable 2.0.101989). It
//! writes `Result<ReadyUser, Error>` through x8: the id as a String (cap, ptr,
//! len; stored at `+0xce2eb7c`), or -1 and the error (`+0xce2e900`; both its
//! callers compare the first word with -1). An `around` hook reads the id when it returns, on
//! every connect and reconnect, so a switch to another account is followed.
//!
//! The id itself is never logged (D15).

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};

use vinny_hook::inline::safe_read;

/// The READY user visitor, the whole function (stable 2.0.101989).
const READY_USER: (u64, u64, u64) = (0xce2e8c8, 0xce2ed00, 0x4f03884466e26b8a);
/// Error results start with this word.
const ERR: u64 = u64::MAX;

thread_local! {
    /// Where the visitor writes its result (x8), from entry to return.
    static OUT: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// The id last read, so a change is logged once (without the id).
static LAST: AtomicU64 = AtomicU64::new(0);

extern "C" fn before(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let out = unsafe { (*regs)[8] };
        OUT.with(|o| {
            let mut o = o.borrow_mut();
            if o.len() > 8 { o.remove(0); }
            o.push(out);
        });
    });
}

extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let Some(out) = OUT.with(|o| o.borrow_mut().pop()) else { return };
        match read_id(out) {
            Ok(Some(id)) => {
                crate::gateway::set_me(id);
                if LAST.swap(id, Ordering::Relaxed) != id { crate::log("account: Vinny knows your account (from READY)"); }
            }
            Ok(None) => {}
            Err(e) => crate::log(&format!("account: READY's user couldn't be read: {e}")),
        }
    });
}

/// The id in a `Result<ReadyUser, Error>` at `out`: `None` for an error
/// result (Discord deals with it), `Err` if it doesn't look like an id.
fn read_id(out: u64) -> Result<Option<u64>, &'static str> {
    let w = safe_read(out, 24).ok_or("result not readable")?;
    let word = |i: usize| u64::from_le_bytes(w[i * 8..i * 8 + 8].try_into().unwrap());
    let (cap, ptr, len) = (word(0), word(1), word(2));
    if cap == ERR { return Ok(None); }
    parse_id(cap, len, || safe_read(ptr, len as usize))
}

/// A snowflake: 1 to 20 ASCII digits, not 0, within the String's capacity.
fn parse_id(cap: u64, len: u64, text: impl FnOnce() -> Option<Vec<u8>>) -> Result<Option<u64>, &'static str> {
    if len == 0 || len > 20 || cap < len { return Err("not an id's length"); }
    let text = text().ok_or("text not readable")?;
    if !text.iter().all(u8::is_ascii_digit) { return Err("not digits"); }
    let id: u64 = std::str::from_utf8(&text).ok().and_then(|t| t.parse().ok()).ok_or("not a number")?;
    if id == 0 { return Err("zero"); }
    Ok(Some(id))
}

/// Hooks the READY user visitor if it is the code Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if crate::settings_menu::section_hash(m, READY_USER) != Some(READY_USER.2) {
        return Err(format!("code at +{:#x} isn't what Vinny knows", READY_USER.0));
    }
    let at = m.text_base + READY_USER.0;
    vinny_hook::points::hookable(m, at)?;
    let hook = unsafe { vinny_hook::inline::around((at + slide) as usize, 0, before, after)? };
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digits(s: &str) -> impl FnOnce() -> Option<Vec<u8>> + '_ { move || Some(s.as_bytes().to_vec()) }

    #[test]
    fn an_id_is_read_from_its_string() {
        assert_eq!(parse_id(18, 18, digits("123456789012345678")), Ok(Some(123_456_789_012_345_678)));
        assert_eq!(parse_id(32, 19, digits("1234567890123456789")), Ok(Some(1_234_567_890_123_456_789)));
    }

    #[test]
    fn anything_else_is_refused() {
        assert!(parse_id(5, 5, digits("12a45")).is_err(), "not digits");
        assert!(parse_id(0, 0, digits("")).is_err(), "empty");
        assert!(parse_id(30, 25, digits("1234567890123456789012345")).is_err(), "too long");
        assert!(parse_id(4, 18, digits("123456789012345678")).is_err(), "longer than its capacity");
        assert!(parse_id(1, 1, digits("0")).is_err(), "zero");
        assert!(parse_id(20, 20, digits("99999999999999999999")).is_err(), "past u64");
        assert!(parse_id(18, 18, || None).is_err(), "unreadable");
    }

    #[test]
    fn an_error_result_is_left_alone() {
        let mut r = [ERR, 0x1234, 0];
        assert_eq!(read_id(r.as_mut_ptr() as u64), Ok(None));
    }

    #[test]
    fn a_result_in_memory_gives_the_id() {
        let text = b"987654321098765432".to_vec();
        let r = [18, text.as_ptr() as u64, 18];
        assert_eq!(read_id(r.as_ptr() as u64), Ok(Some(987_654_321_098_765_432)));
    }
    /// Needs the frozen copy of stable 2.0.101989 (`--ignored`).
    #[test]
    #[ignore]
    fn the_guard_fits_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let mut file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let fits = |file: &[u8], r: (u64, u64, u64)| crate::settings_menu::section_hash(&vinny_hook::macho::MachO::parse(file).unwrap(), r) == Some(r.2);
        let (base, text) = { let m = vinny_hook::macho::MachO::parse(&file).unwrap(); let t = m.section("__TEXT", "__text").unwrap(); (m.text_base, m.data.as_ptr() as usize - file.as_ptr() as usize + t.offset as usize - (t.addr - m.text_base) as usize) };
        for r in [READY_USER] {
            assert!(fits(&file, r), "+{:#x}", r.0);
            file[text + r.0 as usize + 8] ^= 1;
            assert!(!fits(&file, r), "one changed bit is refused");
            file[text + r.0 as usize + 8] ^= 1;
        }
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        vinny_hook::points::hookable(&m, base + READY_USER.0).unwrap();
    }
}
