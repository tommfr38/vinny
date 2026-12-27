//! The "N blocked messages" groups gone from the chat (Vencord's NoBlockedMessages).
//!
//! Research: `vault/Research/Message Plugins - Blocked.md` (stable 2.0.102170).
//!
//! Discord keeps every message in its list, and marks a row as from somebody the
//! list's own account has blocked or ignored. Neighbours with the same mark are a
//! group: `+0xa7b8344(rows, count, index)` answers `{first row, the first row's id,
//! length, kind}`. The row drawer (`+0x399ac8c`) asks the pane's set of opened
//! groups for that id. The first row draws the day or "New" divider and the "N
//! blocked messages" line (`+0x3c27414`), the other rows of a closed group an empty
//! box. While a page changes, a second drawer (`+0x3b7feb0`) shows the old rows.
//!
//! While the plugin is on, a hidden group's line is an empty box, and the drawers
//! and the keyboard's steps through the messages ask for a group id that is never
//! in the set, so it counts as closed. Nothing is taken out of Discord's store or
//! list: unblocking somebody or switching the plugin off brings it all back.
//!
//! `ignoreMessages`: a new message from such a person becomes, before Discord reads
//! it, an update that changes nothing (`instead`): an event can't be left out.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::settings_page::Element;

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);

const GROUP: Range = (0xa7b8344, 0xa7b84c8, 0xa2c11b41f5b197c9);
const ROW: Range = (0x399ac8c, 0x399c8e4, 0x9ec40cc0354ebb7a);
const LINE: Range = (0x3c27414, 0x3c288d0, 0x7f83e127bf7f16d4);
/// Relied on: who builds the row drawer's arguments and hands it over, who runs it,
const ROW_MAKER: Range = (0x3b8c548, 0x3b8d324, 0xb10c5b7a6a4423ed);
const ROW_VIEW: Range = (0x3954398, 0x3954eb0, 0x1ba36361ba9fd9f6);
/// who calls the line's drawer,
const LINE_CALLER: Range = (0x3a63a64, 0x3a63b7c, 0x404a2e434ef8de74);
/// the drawer of the old rows while a page changes,
const HELD: Range = (0x3b7feb0, 0x3b80538, 0xa96a9dfceed23576);
/// and who else asks whether a row's group is opened, with where the call to [`GROUP`]
/// returns: the keyboard's steps, then cards, shop embeds (two calls), the keyboard's steps
/// by what is on screen, and where the keyboard goes when its message is gone. The callers
/// left out must get Discord's answer: jumps would put the id in the opened set, and two
/// keep it and compare or read it later (`+0x3cb7bb0`, `+0x43b7754`).
const STEPS: [(Range, u64); 17] = [
    ((0x3a5b394, 0x3a5b590, 0x06d5c8ba5937192c), 0x3a5b510),
    ((0x3a5b590, 0x3a5b78c, 0x73c981d4983c4322), 0x3a5b70c),
    ((0x3a5b78c, 0x3a5b988, 0xa5018de73e9a55f8), 0x3a5b908),
    ((0x3a5b988, 0x3a5bb84, 0x921e944b8783e362), 0x3a5bb04),
    ((0x3b0858c, 0x3b0870c, 0x74d489e3cff0222e), 0x3b0862c),
    ((0x3b0870c, 0x3b0888c, 0xc43042c7e3afd730), 0x3b087ac),
    ((0x3b0888c, 0x3b08a0c, 0x2b672045a2956dd4), 0x3b0892c),
    ((0x3b08a0c, 0x3b08b8c, 0x6ffbca268bcf8dcf), 0x3b08aac),
    ((0x3b319c4, 0x3b31b3c, 0x02ee7d1ceb857d34), 0x3b31a9c),
    ((0x3b31b3c, 0x3b31cb4, 0xd70e8649ca0af54e), 0x3b31c14),
    ((0x3b31cb4, 0x3b31e24, 0xc25643a596571a63), 0x3b31d94),
    ((0x3b31e24, 0x3b31f9c, 0x359cb211e91cd5ef), 0x3b31efc),
    ((0x379c33c, 0x379c610, 0x67b83f1914fec2cc), 0x379c478),
    ((0x3992984, 0x399349c, 0x37b64ad1699581f5), 0x3992ad0),
    ((0x3992984, 0x399349c, 0x37b64ad1699581f5), 0x3992f90),
    ((0x3a2c2e4, 0x3a2c864, 0xeac92bf9aa8d47ca), 0x3a2c4fc),
    ((0x3beba20, 0x3bebff8, 0x466c742260230d92), 0x3bebe44),
];
const HELD_RETURN: u64 = 0x3b7ff64;
const GUARDS: [Range; 7] = [GROUP, ROW, LINE, ROW_MAKER, ROW_VIEW, LINE_CALLER, HELD];

/// A group's kind; the others are suspended accounts, likely spammers and players without an account.
const BLOCKED: u8 = 1;
const IGNORED: u8 = 2;
/// "Hidden from likely spammer", which iLoveSpam shows as normal rows; and "no group".
const SPAMMER: u8 = 3;
const NONE: u64 = 0xff;
/// Makes a group's id one that no message has.
const NOT_OPENED: u64 = 1 << 63;

static ON: AtomicBool = AtomicBool::new(false);
static IGNORED_TOO: AtomicBool = AtomicBool::new(false);
static KEEP_OUT: AtomicBool = AtomicBool::new(false);
/// iLoveSpam, which shares these hooks.
static SPAM: AtomicBool = AtomicBool::new(false);
/// All three functions are hooked.
static HOOKED: AtomicBool = AtomicBool::new(false);
/// Where Discord's code is loaded (`text_base + slide`).
static BASE: AtomicU64 = AtomicU64::new(0);
static GROUP_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static ROW_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static LINE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Discord's App, from the last row drawn.
static APP: AtomicU64 = AtomicU64::new(0);

fn switch(which: &AtomicBool, on: bool) {
    if which.swap(on, Ordering::Relaxed) != on { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}

/// The plugin was switched on or off. Any thread, as the next two.
pub fn set(on: bool) { switch(&ON, on); }
/// iLoveSpam was switched on or off.
pub fn set_spam(on: bool) { switch(&SPAM, on); }
/// `applyToIgnoredUsers`.
pub fn set_ignored(on: bool) { switch(&IGNORED_TOO, on); }
/// `ignoreMessages`.
pub fn set_keep_out(on: bool) { KEEP_OUT.store(on, Ordering::Relaxed); }

fn hidden(kind: u8) -> bool {
    ON.load(Ordering::Relaxed) && (kind == BLOCKED || kind == IGNORED && IGNORED_TOO.load(Ordering::Relaxed))
}

fn spam_shown(kind: u64) -> bool { SPAM.load(Ordering::Relaxed) && kind as u8 == SPAMMER }

/// Whether the plugin, as set, hides what such a person writes.
pub(crate) fn hides(blocked: bool, ignored: bool) -> bool { blocked && hidden(BLOCKED) || ignored && hidden(IGNORED) }

/// What a MESSAGE_CREATE's data becomes with `ignoreMessages`, if account `me` has blocked
/// (or ignored) its author: the data of a MESSAGE_UPDATE that changes nothing.
pub fn instead(me: Option<u64>, d: &Value) -> Option<Value> {
    if !KEEP_OUT.load(Ordering::Relaxed) || !HOOKED.load(Ordering::Relaxed) { return None; }
    let author = d["author"]["id"].as_str()?.parse().ok()?;
    let (blocked, ignored) = crate::friends::shut_out(me?, author);
    if !(blocked && hidden(BLOCKED) || ignored && hidden(IGNORED)) { return None; }
    Some(json!({ "id": d.get("id")?, "channel_id": d.get("channel_id")? }))
}

/// [`GROUP`]'s answer. Only the last word's first byte is the kind (0xff: no group).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Group { first: u64, id: u64, len: u64, kind: u64 }

/// `returns`: where in Discord's code the answer goes.
fn answered(mut group: Group, index: u64, returns: u64) -> Group {
    // Only where the group is closed for: the row drawer's arguments are kept, so it changes its own copy.
    if spam_shown(group.kind) && (returns == HELD_RETURN || STEPS.iter().any(|s| s.1 == returns)) {
        group.kind |= NONE;
        return group;
    }
    if !hidden(group.kind as u8) { return group; }
    if returns == HELD_RETURN {
        // Not the first row, so its line isn't drawn, and closed: nothing at all.
        group.first = index.wrapping_add(1);
        group.id |= NOT_OPENED;
    } else if STEPS.iter().any(|s| s.1 == returns) {
        group.id |= NOT_OPENED;
    }
    group
}

unsafe extern "C-unwind" fn group_from(rows: u64, count: u64, index: u64, returns: u64) -> Group {
    unsafe {
        let original: unsafe extern "C-unwind" fn(u64, u64, u64) -> Group = std::mem::transmute(GROUP_ORIGINAL.load(Ordering::Relaxed) as usize);
        answered(original(rows, count, index), index, returns.wrapping_sub(BASE.load(Ordering::Relaxed)))
    }
}

/// In place of [`GROUP`] (rows, their count, the row's index; the answer through x8): passes on
/// who asks.
#[unsafe(naked)]
unsafe extern "C-unwind" fn group() {
    std::arch::naked_asm!("mov x3, x30", "b {from}", from = sym group_from)
}

/// The row drawer's arguments: the group's id at +0x20 and kind at +0x30.
type Row = [u64; 12];
const ROW_ID: usize = 4;
const ROW_KIND: usize = 6;

/// In place of [`ROW`]. The arguments are Discord's to keep and were made when the row was, maybe
/// before a switch: a hidden group's id is changed in a copy, for this draw only.
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn row(args: *const Row, b: u64, c: u64, d: u64, e: u64, f: u64, window: u64, app: u64) -> Element {
    unsafe {
        let original: unsafe extern "C-unwind" fn(*const Row, u64, u64, u64, u64, u64, u64, u64) -> Element = std::mem::transmute(ROW_ORIGINAL.load(Ordering::Relaxed) as usize);
        APP.store(app, Ordering::Relaxed);
        let spam = spam_shown((*args)[ROW_KIND]);
        if !spam && !hidden((*args)[ROW_KIND] as u8) { return original(args, b, c, d, e, f, window, app); }
        // Bits only: what it points to stays the original's.
        let mut now = *args;
        if spam { now[ROW_KIND] |= NONE; } else { now[ROW_ID] |= NOT_OPENED; }
        original(&now, b, c, d, e, f, window, app)
    }
}

/// The line's kind, in its drawer's second argument.
const LINE_KIND: usize = 0x20;

/// In place of [`LINE`] (everything borrowed; the element through x8).
unsafe extern "C-unwind" fn line(context: u64, args: *const u8, c: u64, d: u64, app: u64) -> Element {
    unsafe {
        if hidden(*args.add(LINE_KIND)) { return crate::ui::finish(crate::ui::div()); }
        let original: unsafe extern "C-unwind" fn(u64, *const u8, u64, u64, u64) -> Element = std::mem::transmute(LINE_ORIGINAL.load(Ordering::Relaxed) as usize);
        original(context, args, c, d, app)
    }
}

/// Hooks the three functions, if this is the build Vinny knows. After `ui::prepare`.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS.into_iter().chain(STEPS.map(|s| s.0)) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    if !crate::ui::enabled() { return Err("Discord's UI builders differ on this build".into()); }
    // The line first: a group that counts as closed must never show a line that opens nothing.
    let hooks = [(LINE, line as *const () as usize, &LINE_ORIGINAL), (ROW, row as *const () as usize, &ROW_ORIGINAL), (GROUP, group as *const () as usize, &GROUP_ORIGINAL)];
    for (range, ..) in &hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The switches and the originals are shared by the tests.
    static ONE: Mutex<()> = Mutex::new(());

    fn switches(on: bool, ignored: bool, keep_out: bool) {
        set(on);
        set_ignored(ignored);
        set_keep_out(keep_out);
    }

    /// For a test elsewhere: `ignoreMessages` on until this is dropped.
    pub(crate) struct KeepingOut(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);
    pub(crate) fn keeping_out() -> KeepingOut {
        let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        switches(true, true, true);
        HOOKED.store(true, Ordering::Relaxed);
        KeepingOut(one)
    }
    impl Drop for KeepingOut {
        fn drop(&mut self) {
            switches(false, false, false);
            HOOKED.store(false, Ordering::Relaxed);
        }
    }

    #[test]
    fn only_blocked_and_if_asked_ignored_groups_are_hidden() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        for (on, ignored, kinds) in [(false, true, vec![]), (true, false, vec![1]), (true, true, vec![1, 2])] {
            switches(on, ignored, false);
            assert_eq!((0..=0xff).filter(|&k| hidden(k)).collect::<Vec<u8>>(), kinds);
        }
        switches(false, false, false);
    }

    #[test]
    fn a_hidden_group_counts_as_closed_where_it_matters() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let group = Group { first: 3, id: 77, len: 4, kind: 0xabcd_0001 };
        switches(false, true, false);
        assert_eq!(answered(group, 3, HELD_RETURN), group, "off");
        switches(true, true, false);
        assert_eq!(answered(group, 3, 0x3bf1018), group, "a jump gets Discord's answer");
        let held = answered(group, 3, HELD_RETURN);
        assert!(held.first != 3 && held.id == 77 | NOT_OPENED && held.kind == group.kind);
        for (_, returns) in STEPS { assert_eq!(answered(group, 3, returns), Group { id: 77 | NOT_OPENED, ..group }); }
        let none = Group { kind: 0xff, ..group };
        assert_eq!(answered(none, 3, HELD_RETURN), none, "no group");
        switches(false, false, false);
    }

    #[test]
    fn a_likely_spammers_rows_are_plain_ones_whether_or_not_blocked_ones_are_hidden() {
        extern "C" fn original(args: *const Row, _: u64, _: u64, _: u64, _: u64, _: u64, _: u64, _: u64) -> Element {
            Element([args as u64, unsafe { (*args)[ROW_ID] }, unsafe { (*args)[ROW_KIND] }, 0])
        }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        ROW_ORIGINAL.store(original as *const () as u64, Ordering::Relaxed);
        let mut args: Row = [0; 12];
        (args[ROW_ID], args[ROW_KIND]) = (77, 0x1200 | SPAMMER as u64);
        let draw = || unsafe { row(&args, 0, 0, 0, 0, 0, 0, 0) }.0;
        let group = Group { first: 3, id: 77, len: 4, kind: SPAMMER as u64 };
        for blocked_too in [false, true] {
            switches(blocked_too, blocked_too, false);
            assert_eq!(draw()[1..3], [77, 0x1203], "off");
            assert_eq!(answered(group, 3, HELD_RETURN), group);
            set_spam(true);
            assert_eq!(draw()[1..3], [77, 0x12ff]);
            assert_eq!(answered(group, 3, HELD_RETURN), Group { kind: 0xff, ..group });
            assert_eq!(answered(group, 3, STEPS[0].1), Group { kind: 0xff, ..group });
            assert_eq!(answered(group, 3, 0x3bf1018), group, "a jump gets Discord's answer");
            for kind in [1u64, 2, 4] {
                if !blocked_too { assert_eq!(answered(Group { kind, ..group }, 3, HELD_RETURN).kind, kind, "other kinds stay"); }
            }
            set_spam(false);
        }
        switches(false, false, false);
    }

    #[test]
    fn the_group_hook_knows_who_asks() {
        extern "C" fn original(rows: u64, count: u64, index: u64) -> Group { Group { first: rows, id: count, len: index, kind: 0xff } }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        GROUP_ORIGINAL.store(original as *const () as u64, Ordering::Relaxed);
        let hooked: extern "C" fn(u64, u64, u64) -> Group = unsafe { std::mem::transmute(group as *const ()) };
        assert_eq!(std::hint::black_box(hooked)(1, 2, 3), Group { first: 1, id: 2, len: 3, kind: 0xff });
    }

    #[test]
    fn a_hidden_row_is_drawn_from_a_copy() {
        extern "C" fn original(args: *const Row, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> Element {
            assert_eq!((b, c, d, e, f, g, h), (2, 3, 4, 5, 6, 7, 0));
            Element([args as u64, unsafe { (*args)[ROW_ID] }, unsafe { (*args)[11] }, 9])
        }
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        ROW_ORIGINAL.store(original as *const () as u64, Ordering::Relaxed);
        let mut args: Row = [0; 12];
        (args[ROW_ID], args[ROW_KIND], args[11]) = (77, 0x1200 | BLOCKED as u64, 5);
        let at = &raw const args;
        switches(false, false, false);
        let e = unsafe { row(at, 2, 3, 4, 5, 6, 7, 0) };
        assert_eq!(e.0, [at as u64, 77, 5, 9], "off: Discord's own arguments");
        switches(true, false, false);
        let e = unsafe { row(at, 2, 3, 4, 5, 6, 7, 0) };
        assert!(e.0[0] != at as u64);
        assert_eq!(e.0[1..], [77 | NOT_OPENED, 5, 9]);
        assert_eq!(args[ROW_ID], 77, "Discord's stay as they are");
        switches(false, false, false);
    }

    #[test]
    fn a_new_message_is_kept_out_for_the_account_that_blocked_its_author() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (a, b) = (9_100_005, 9_100_006);
        crate::friends::seen("READY", &format!(r#"{{"user":{{"id":"{a}"}},"relationships":[{{"id":"1","type":1}},{{"id":"2","type":2}},{{"id":"3","type":0,"user_ignored":true}}]}}"#), None);
        crate::friends::seen("READY", &format!(r#"{{"user":{{"id":"{b}"}},"relationships":[]}}"#), None);
        let from = |who: &str| json!({ "id": "8", "channel_id": "9", "content": "x", "author": { "id": who } });
        let nothing = Some(json!({ "id": "8", "channel_id": "9" }));
        HOOKED.store(true, Ordering::Relaxed);
        switches(true, true, true);
        assert_eq!(instead(Some(a), &from("2")), nothing);
        assert_eq!(instead(Some(a), &from("3")), nothing, "ignored");
        assert_eq!(instead(Some(a), &from("1")), None, "a friend");
        assert_eq!(instead(Some(b), &from("2")), None, "the other account hasn't blocked them");
        assert_eq!(instead(None, &from("2")), None);
        assert_eq!(instead(Some(a), &json!({ "id": "8" })), None);
        switches(true, false, true);
        assert_eq!((instead(Some(a), &from("2")), instead(Some(a), &from("3"))), (nothing, None));
        switches(true, true, false);
        assert_eq!(instead(Some(a), &from("2")), None, "ignoreMessages is off");
        switches(true, true, true);
        HOOKED.store(false, Ordering::Relaxed);
        assert_eq!(instead(Some(a), &from("2")), None, "a build Vinny doesn't know");
        switches(false, false, false);
    }

    /// `cargo test -p vinny-loader -- --ignored no_blocked`: against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS.into_iter().chain(STEPS.map(|s| s.0)) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [GROUP, ROW, LINE] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        // Each return address follows a call (`bl`) to GROUP.
        let text = m.section("__TEXT", "__text").unwrap();
        for returns in STEPS.map(|s| s.1).into_iter().chain([HELD_RETURN]) {
            let at = (text.offset as u64 + returns - 4 + m.text_base - text.addr) as usize;
            let distance = (GROUP.0 as i64 - (returns as i64 - 4)) / 4;
            assert_eq!(u32::from_le_bytes(file[at..at + 4].try_into().unwrap()), 0x9400_0000 | (distance as u32 & 0x03ff_ffff), "+{returns:#x}");
        }
    }
}
