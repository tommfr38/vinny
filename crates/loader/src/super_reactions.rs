//! SuperReactionTweaks on stable 2.0.102170. `vault/Research/SuperReactionTweaks.md`.
//!
//! - The emoji picker's state is made by [`PICKER`] (x8 = the 0x15a8 bytes); it starts with
//!   the super reaction switch off. In a picker opened to react ([`COMPOSING`] 0), with Nitro,
//!   Vinny turns it on.
//! - A super reaction's effect plays only while fewer than 5 of its kind are playing: [`COUNT`]
//!   counts them for the one gate (`cmp x0, #4` in `+0x23337dc`). Vinny answers 0 or 5
//!   by the user's limit.

use std::collections::HashMap;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

type Range = (u64, u64, u64);
const PICKER: Range = (0x630cb80, 0x630d94c, 0x2b89bade3bcf530b);
const COUNT: Range = (0x22bd5d4, 0x22bd6a0, 0x60adc209458490c4);
/// Not called: what reads the two bytes (the search box's words), and the gate after the count.
const RELIED_ON: [Range; 2] = [(0x630ca94, 0x630cb80, 0x2bb8e80ddad13d8e), (0x23337dc, 0x23339cc, 0xb2cc8e71c414854a)];
/// In the picker's state: not 0 in the message box's picker.
const COMPOSING: usize = 0xd8;
/// In the picker's state: the super reaction switch.
const BURST: usize = 0x15a2;
const STATE: usize = 0x15a8;
/// Discord plays one more while fewer than this many are playing.
const DISCORDS: u32 = 5;

static BY_DEFAULT: AtomicBool = AtomicBool::new(false);
static LIMIT: AtomicU32 = AtomicU32::new(DISCORDS);
static PICKER_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static COUNT_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Each signed-in account's `premium_type`, from its READY.
static PREMIUM: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);

pub fn set_default(on: bool) { BY_DEFAULT.store(on, Ordering::Relaxed); }

/// `super-reaction-limit-{n}` or `-all`.
pub fn limit(id: &str) -> Option<u32> {
    match id.strip_prefix("super-reaction-limit-")? { "all" => Some(u32::MAX), n => n.parse().ok() }
}

pub fn set_limit(limit: Option<u32>) { LIMIT.store(limit.unwrap_or(DISCORDS), Ordering::Relaxed); }

/// A gateway event as Vinny reads it: READY says whether the account has Nitro.
pub fn seen(event: &str, json: &str, me: Option<u64>) {
    if event != "READY" { return; }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return };
    let d = if v.get("d").is_some() { &v["d"] } else { &v };
    let id = d["user"]["id"].as_str().and_then(|i| i.parse().ok()).or(me);
    let (Some(id), premium) = (id, d["user"]["premium_type"].as_u64().unwrap_or(0)) else { return };
    PREMIUM.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(id, premium);
}

fn has_nitro(account: Option<u64>) -> bool {
    let premium = PREMIUM.lock().unwrap_or_else(|e| e.into_inner());
    account.and_then(|a| premium.as_ref()?.get(&a).copied()).is_some_and(|p| p > 0)
}

#[repr(C)]
struct State(MaybeUninit<[u8; STATE]>);
type Picker = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> State;

unsafe extern "C-unwind" fn picker(a0: u64, a1: u64, a2: u64, a3: u64) -> State {
    let original: Picker = unsafe { std::mem::transmute(PICKER_ORIGINAL.load(Ordering::Relaxed)) };
    let mut state = unsafe { original(a0, a1, a2, a3) };
    if BY_DEFAULT.load(Ordering::Relaxed) && std::panic::catch_unwind(|| has_nitro(crate::gateway::screen_account())).unwrap_or(false) {
        unsafe { react_super(state.0.as_mut_ptr().cast()) };
    }
    state
}

/// # Safety
/// `state` is a picker state just made.
unsafe fn react_super(state: *mut u8) {
    unsafe { if state.add(COMPOSING).read() == 0 { state.add(BURST).write(1); } }
}

/// `(entries, how many left, counted so far, what to match) -> counted`.
type Count = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> u64;

unsafe extern "C-unwind" fn count(a0: u64, a1: u64, a2: u64, a3: u64) -> u64 {
    let original: Count = unsafe { std::mem::transmute(COUNT_ORIGINAL.load(Ordering::Relaxed)) };
    answer(unsafe { original(a0, a1, a2, a3) }, LIMIT.load(Ordering::Relaxed))
}

/// What the gate is told: it plays while this is below [`DISCORDS`].
fn answer(playing: u64, limit: u32) -> u64 {
    if limit == u32::MAX || playing < u64::from(limit) { 0 } else { u64::from(DISCORDS) }
}

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    if let Some(range) = [PICKER, COUNT].into_iter().chain(RELIED_ON).find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
    }
    [PICKER, COUNT].iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0).map(|_| ()))
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    let hooks: [(Range, usize, &AtomicU64); 2] = [(PICKER, picker as *const () as usize, &PICKER_ORIGINAL), (COUNT, count as *const () as usize, &COUNT_ORIGINAL)];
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
    fn the_gate_is_told_by_the_limit() {
        let plays = |playing, limit| answer(playing, limit) < u64::from(DISCORDS);
        assert!(plays(4, DISCORDS) && !plays(5, DISCORDS), "as Discord while off");
        assert!(plays(19, 20) && !plays(20, 20));
        assert!(!plays(0, 0));
        assert!(plays(1000, u32::MAX));
        assert_eq!((limit("super-reaction-limit-all"), limit("super-reaction-limit-20"), limit("other")), (Some(u32::MAX), Some(20), None));
    }

    #[test]
    fn only_a_picker_opened_to_react_starts_super_and_only_with_nitro() {
        let mut state = vec![0u8; STATE];
        unsafe { react_super(state.as_mut_ptr()) };
        assert_eq!(state[BURST], 1);
        (state[BURST], state[COMPOSING]) = (0, 1);
        unsafe { react_super(state.as_mut_ptr()) };
        assert_eq!(state[BURST], 0);
        seen("READY", r#"{"d":{"user":{"id":"7","premium_type":2}}}"#, None);
        seen("READY", r#"{"user":{"id":"8","premium_type":0}}"#, None);
        assert!(has_nitro(Some(7)) && !has_nitro(Some(8)) && !has_nitro(None));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
