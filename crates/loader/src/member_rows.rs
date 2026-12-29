//! What plugins put after a name in the member list and the DM list, where Vencord's
//! MemberListDecoratorsAPI puts it; and ForceOwnerCrown.
//!
//! Research: `vault/Research/Name Plugins - Rows.md`.
//!
//! Stable 2.0.102170 [V]. A row of a member list is built of `leyline` boxes (`message_row.rs`) by
//! one of three functions ([`ROWS`]): two for a server's list, one for a group's. Each builds its
//! line of names with a helper ([`LINES`]) that adds the name, which gets shorter when there is no
//! room, and the server tag. Bot tag, owner crown and boost come after it. Vinny notes whose row is
//! being built, and hands the helper a box with the extras and Discord's tag for its tag.
//!
//! A row is told whether it is the owner's ([`OWNER`]); in a large server Discord never says so.
//! ForceOwnerCrown puts the answer right for that one build, so crown and tooltip are Discord's
//! own. A group's rows have no server, and keep Discord's answer.
//!
//! A DM row is a gpui element. [`DM_NAME`] builds its name with the server tag; Vinny puts the
//! extras beside what it gives back, before Discord's "Official" tag. Groups get none.
//!
//! Who owns a server and who a DM is with come from the gateway's events, which are followed with
//! the plugins off too. Kept in memory, ids only. No name or id is logged (D15).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use serde_json::Value;

use crate::irc_colors::{self, Colour};
use crate::message_row::{self as row, Node, Range, KIT};
use crate::name_extras::{self, Extra, Look};
use crate::settings_page::Element;
use crate::ui;

/// `(&row's facts, theme, ..) -> (box, its id)`. Replaced.
const ROWS: [Range; 3] = [
    (0x2ba07b0, 0x2ba2be0, 0xfb2e686ba72a0c23), // a server's list, in a row that another part of Discord hosts
    (0x2ba2be0, 0x2ba5030, 0xaab2c761930866e4), // and in the list itself
    (0x6818cdc, 0x681b108, 0x6cadb024ee5bda44), // a group's
];
/// `(the line, &[`Line`] moved in) -> the line`: adds the name and the tag. Replaced.
const LINES: [Range; 2] = [(0x2bb05a8, 0x2bb07d4, 0xf1a58e6dd40c3053), (0x67fa8a8, 0x67faae0, 0xc104c9c583eb6672)];
/// `(channel, &name moved in, &its element moved in, &tag moved in, window, app) -> element`. Replaced.
const DM_NAME: Range = (0xfcf804, 0xfcfe88, 0xa2618e46ffc2a77a);
/// Relied on: the only caller of [`DM_NAME`], whose row it goes into.
const DM_ROW: Range = (0xfa0e84, 0xfa5804, 0xa0d75e73ca678adb);
/// align-items: center.
const CENTER: Range = (0x929c580, 0x929c5d0, 0xaa5ed29720a92262);

/// In a row's facts: whether it is in a server and which, the user, and whether that is the owner.
const IN_SERVER: u64 = 0;
const SERVER: u64 = 8;
const USER: u64 = 0x270;
const OWNER: u64 = 0x29e;
/// The name's role colour, an `Option<Hsla>`.
const COLOUR: u64 = 0x280;
/// Discord's gap in a line of names, in px, and Vencord's before what a plugin adds.
const GAP: f32 = 4.0;
/// A one-to-one DM's channel type.
const DM: u64 = 1;

static ROW_ORIGINALS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static LINE_ORIGINALS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static DM_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static CROWN: AtomicBool = AtomicBool::new(false);

/// A row's box and its id.
#[repr(C)]
struct Built([u64; 4]);
/// What a line is made of. Boxes are pointers, moved in; a tag of 0 is none.
#[repr(C)]
struct Line { tooltip: [u64; 3], name: u64, tag: u64 }
type RowFn = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> Built;
type LineFn = unsafe extern "C-unwind" fn(u64, *mut Line) -> u64;
type DmFn = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64) -> Element;

thread_local! {
    /// Whose row is being built, until its line is.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

/// ForceOwnerCrown was switched.
pub fn set_crown(on: bool) { if CROWN.swap(on, Ordering::Relaxed) != on { crate::platform_status::redraw(); } }

fn wants_extras() -> bool { crate::platform_status::wants_list() || crate::account_age::wants_list() || crate::user_voice_show::wants_list() }

/// Everything for `user`, in the order drawn.
fn extras(user: u64) -> Vec<Extra> {
    [crate::platform_status::in_list(user), crate::account_age::in_list(user), crate::user_voice_show::in_list(user)].into_iter().flat_map(|mut of| {
        if let Some(first) = of.first_mut() { first.gap_before = GAP; }
        of
    }).collect()
}

// ------------------------------------------------------------------ what the events say

#[derive(Default)]
struct Known {
    /// Server to owner.
    owners: HashMap<u64, u64>,
    /// Servers whose owner Discord's cache was asked for.
    asked: HashSet<u64>,
    /// By account and channel: who the DM is with.
    dms: HashMap<(u64, u64), u64>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn known<R>(f: impl FnOnce(&mut Known) -> R) -> R { f(KNOWN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Known::default)) }

fn id(v: &Value) -> Option<u64> { v.as_str()?.parse().ok() }

impl Known {
    /// True if the owner changed.
    fn server(&mut self, g: &Value) -> bool {
        let (Some(server), Some(owner)) = (id(&g["id"]), id(&g["owner_id"]).or_else(|| id(&g["properties"]["owner_id"]))) else { return false };
        self.owners.insert(server, owner) != Some(owner)
    }

    fn channel(&mut self, me: u64, c: &Value) {
        let Some(channel) = id(&c["id"]) else { return };
        let mut others = c["recipients"].as_array().into_iter().flatten().filter_map(|r| id(&r["id"])).chain(c["recipient_ids"].as_array().into_iter().flatten().filter_map(id));
        if c["type"].as_u64() == Some(DM) && let Some(who) = others.next() { self.dms.insert((me, channel), who); }
    }

    /// True if an owner changed.
    fn event(&mut self, event: &str, d: &Value, me: Option<u64>) -> bool {
        match event {
            "READY" => {
                self.asked.clear();
                if let Some(me) = me {
                    self.dms.retain(|(account, _), _| *account != me);
                    for c in d["private_channels"].as_array().into_iter().flatten() { self.channel(me, c); }
                }
                d["guilds"].as_array().into_iter().flatten().fold(false, |changed, g| self.server(g) | changed)
            }
            "GUILD_CREATE" | "GUILD_UPDATE" => self.server(d),
            "CHANNEL_CREATE" => { if let Some(me) = me { self.channel(me, d); } false }
            "CHANNEL_DELETE" => { if let (Some(me), Some(c)) = (me, id(&d["id"])) { self.dms.remove(&(me, c)); } false }
            _ => false,
        }
    }
}

/// An event came for account `me`. On the vinny thread, with the plugins off too.
pub fn seen(event: &str, json: &str, me: Option<u64>) {
    if !matches!(event, "READY" | "GUILD_CREATE" | "GUILD_UPDATE" | "CHANNEL_CREATE" | "CHANNEL_DELETE") { return; }
    let Ok(data) = serde_json::from_str::<Value>(json) else { return };
    // Whole ({"t","s","op","d"}) or just "d".
    let d = if data.get("op").is_some() && data.get("d").is_some() { &data["d"] } else { &data };
    let me = if event == "READY" { id(&d["user"]["id"]).or(me) } else { me };
    if known(|k| k.event(event, d, me)) && CROWN.load(Ordering::Relaxed) { crate::platform_status::redraw(); }
}

/// Who owns `server`. If no event said so, Discord's cache is asked, once, on a thread: the draw
/// may hold its lock. The rows are drawn again when it answers.
fn owner(server: u64) -> Option<u64> {
    let (owner, ask) = known(|k| { let owner = k.owners.get(&server).copied(); (owner, owner.is_none() && crate::raw_data::ready() && k.asked.insert(server)) });
    if ask && !cfg!(test) {
        let me = crate::gateway::screen_account();
        let _ = std::thread::Builder::new().name("vinny-owner".into()).spawn(move || {
            let found = crate::raw_data::read(&crate::raw_data::Of::Guild(server), me).and_then(|g| match g.get("properties").unwrap_or(&g).get("owner_id")? {
                crate::raw_data::Json::Text(t) | crate::raw_data::Json::Plain(t) => t.parse().ok(),
                _ => None,
            });
            let Some(found) = found else {
                // Not loaded yet: a later draw asks again.
                std::thread::sleep(std::time::Duration::from_secs(5));
                known(|k| k.asked.remove(&server));
                return;
            };
            known(|k| { k.owners.entry(server).or_insert(found); });
            crate::platform_status::redraw();
        });
    }
    owner
}

// ------------------------------------------------------------------ member lists

/// Vencord's `isOwner`: what the row is told instead, if anything.
fn told(in_server: bool, server: u64, user: u64) -> Option<u8> {
    if !in_server || !CROWN.load(Ordering::Relaxed) { return None; }
    owner(server).map(|o| (o == user) as u8)
}

/// In place of [`ROWS`].
unsafe extern "C-unwind" fn build_row<const N: usize>(facts: u64, a: u64, b: u64, c: u64) -> Built { unsafe {
    let theirs: RowFn = std::mem::transmute(ROW_ORIGINALS[N].load(Ordering::Relaxed) as usize);
    /// Puts Discord's answer back, also if Discord's code panics.
    struct Done(Option<(*mut u8, u8)>, Option<(*mut Colour, Colour)>);
    impl Drop for Done { fn drop(&mut self) {
        NOW.set(0);
        if let Some((at, was)) = self.0 { unsafe { at.write(was) } }
        if let Some((at, was)) = self.1 { unsafe { at.write(was) } }
    } }
    let user = *((facts + USER) as *const u64);
    crate::edit_users::in_row(facts, user);
    let mut done = Done(None, None);
    let at = (facts + COLOUR) as *mut Colour;
    let in_server = *((facts + IN_SERVER) as *const u64) == 1;
    if let Some(new) = catch_unwind(|| irc_colors::list(user, !in_server, *(at as *const u32) == 1)).ok().flatten() {
        done.1 = Some((at, at.read()));
        at.write(new);
    }
    if let Some(is) = told(*((facts + IN_SERVER) as *const u64) == 1, *((facts + SERVER) as *const u64), user) {
        let at = (facts + OWNER) as *mut u8;
        done.0 = Some((at, at.read()));
        at.write(is);
    }
    if wants_extras() { NOW.set(user); }
    let built = theirs(facts, a, b, c);
    drop(done);
    built
} }

/// In place of [`LINES`].
unsafe extern "C-unwind" fn build_line<const N: usize>(line: u64, parts: *mut Line) -> u64 { unsafe {
    let theirs: LineFn = std::mem::transmute(LINE_ORIGINALS[N].load(Ordering::Relaxed) as usize);
    let user = NOW.take();
    if user != 0 && let Err(_) = catch_unwind(AssertUnwindSafe(|| decorate(user, &mut *parts))) { failed(); }
    theirs(line, parts)
} }

unsafe fn decorate(user: u64, parts: &mut Line) { unsafe {
    let mut extras = extras(user);
    let Some(first) = extras.first_mut() else { return };
    // The line has its own gap before them.
    first.gap_before = 0.0;
    let Some((zoom, _)) = row::scales() else { return };
    let mut group = Node::new().with(KIT.flex).with(KIT.flex_none).with(CENTER);
    for (i, extra) in extras.iter().enumerate() {
        let made = name_extras::build(extra, key(user, i));
        if made != 0 { group = group.child(Node(made)); }
    }
    let tag = std::mem::take(&mut parts.tag);
    if tag != 0 { group = group.child(Node::new().with(KIT.flex_none).px(KIT.margin_left, GAP * zoom).child(Node(tag))); }
    parts.tag = group.0;
} }

/// The id of the nth thing in `user`'s row: not one the chat uses for them.
fn key(user: u64, n: usize) -> u64 { (user ^ 0x726f_7773).wrapping_mul(0x100_0000_01b3).wrapping_add(n as u64) }

fn failed() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| crate::log("name rows: Vinny's part failed on a row; it is as Discord has it"));
}

// ------------------------------------------------------------------ the DM list

/// In place of [`DM_NAME`].
unsafe extern "C-unwind" fn dm_name(channel: u64, name: u64, element: u64, tag: u64, window: u64, app: u64) -> Element { unsafe {
    let theirs: DmFn = std::mem::transmute(DM_ORIGINAL.load(Ordering::Relaxed) as usize);
    let made = theirs(channel, name, element, tag, window, app);
    crate::platform_status::drawn_in(app);
    if !wants_extras() || !ui::enabled() { return made; }
    let boxes = catch_unwind(|| {
        let Some(user) = crate::gateway::screen_account().and_then(|me| known(|k| k.dms.get(&(me, channel)).copied())) else { return vec![] };
        boxes(extras(user), app)
    });
    match boxes {
        Ok(boxes) if boxes.is_empty() => made,
        Ok(boxes) => {
            let mut line = ui::div();
            ui::style(&mut line).flex_row().center().can_shrink();
            ui::add_element(&mut line, made);
            for one in boxes { ui::add_div(&mut line, one); }
            ui::finish(line)
        }
        Err(_) => { failed(); made }
    }
} }

/// The extras as gpui's boxes, as large as the zoom wants them, each with its tooltip.
pub(crate) unsafe fn boxes(extras: Vec<Extra>, app: u64) -> Vec<ui::Div> { unsafe {
    if extras.is_empty() { return vec![]; }
    let Some((zoom, _)) = row::scales() else { return vec![] };
    extras.into_iter().map(|extra| {
        let extra = scaled(extra, zoom);
        let mut one = name_extras::build_div(&extra, app);
        if let Some(tip) = extra.tooltip.as_deref().and_then(crate::platform_status::fixed) && ui::group(&mut one, "vinny-name-extra") {
            crate::composer::add_tip(&mut one, "vinny-name-extra", tip, false);
        }
        if let Look::Drawn { number, .. } = extra.look { crate::user_voice_show::tip(&mut one, number, zoom, app); }
        one
    }).collect()
} }

fn scaled(mut extra: Extra, zoom: f32) -> Extra {
    for gap in [&mut extra.gap_before, &mut extra.gap_after] { *gap *= zoom; }
    match &mut extra.look {
        Look::Text { size, .. } => *size *= zoom,
        Look::Icon { width, height, .. } | Look::Drawn { width, height, .. } => { *width *= zoom; *height *= zoom; }
    }
    extra
}

const HOOKS: [Range; 6] = [ROWS[0], ROWS[1], ROWS[2], LINES[0], LINES[1], DM_NAME];

/// Hooks the rows, if this is the build Vinny knows.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    name_extras::prepare(m, slide)?;
    row::prepare(m, slide, &[HOOKS.as_slice(), &[DM_ROW, CENTER]].concat())?;
    for range in HOOKS { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    // The lines first: a row that is noted has its line hooked.
    let hooks: [(Range, usize, &AtomicU64); 6] = [
        (LINES[0], build_line::<0> as *const () as usize, &LINE_ORIGINALS[0]),
        (LINES[1], build_line::<1> as *const () as usize, &LINE_ORIGINALS[1]),
        (ROWS[0], build_row::<0> as *const () as usize, &ROW_ORIGINALS[0]),
        (ROWS[1], build_row::<1> as *const () as usize, &ROW_ORIGINALS[1]),
        (ROWS[2], build_row::<2> as *const () as usize, &ROW_ORIGINALS[2]),
        (DM_NAME, dm_name as *const () as usize, &DM_ORIGINAL),
    ];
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
    use serde_json::json;

    #[test]
    fn owners_and_dms_are_followed() {
        let (mut k, a, b) = (Known::default(), Some(1), Some(2));
        let ready = json!({"private_channels": [{"id": "10", "type": 1, "recipients": [{"id": "7"}]}, {"id": "11", "type": 1, "recipient_ids": ["8"]}, {"id": "12", "type": 3, "recipients": [{"id": "7"}]}],
            "guilds": [{"id": "20", "properties": {"owner_id": "5"}}, {"id": "21"}]});
        assert!(k.event("READY", &ready, a) && !k.event("READY", &ready, a), "an owner is new once");
        assert_eq!((k.dms.get(&(1, 10)), k.dms.get(&(1, 11)), k.dms.get(&(1, 12)), k.dms.get(&(2, 10))), (Some(&7), Some(&8), None, None), "a group has nobody");
        assert!(k.event("GUILD_UPDATE", &json!({"id": "20", "owner_id": "6"}), a) && k.owners[&20] == 6);
        k.event("CHANNEL_CREATE", &json!({"id": "13", "type": 1, "recipients": [{"id": "9"}]}), b);
        k.event("CHANNEL_DELETE", &json!({"id": "10"}), a);
        assert_eq!((k.dms.get(&(2, 13)), k.dms.get(&(1, 10))), (Some(&9), None));
        k.event("READY", &json!({}), a);
        assert_eq!(k.dms.len(), 1, "that account starts over, the other stays");
    }

    /// Discord's row, asking for its line as Discord does.
    unsafe extern "C-unwind" fn a_row(facts: u64, a: u64, b: u64, c: u64) -> Built { unsafe { Built([*((facts + OWNER) as *const u8) as u64, NOW.take(), a, b * 10 + c]) } }

    #[test]
    fn a_row_is_told_the_owner_and_gets_discords_answer_back() {
        ROW_ORIGINALS[0].store(a_row as *const () as u64, Ordering::Relaxed);
        known(|k| k.owners.insert(9_300_000, 5));
        let run = |server: Option<u64>, user: u64, was: u8| {
            let mut facts = vec![0u64; 0x2b0 / 8];
            if let Some(s) = server { (facts[0], facts[1]) = (1, s); }
            facts[USER as usize / 8] = user;
            let at = facts.as_mut_ptr() as u64;
            unsafe { ((at + OWNER) as *mut u8).write(was); }
            let built = unsafe { build_row::<0>(at, 1, 2, 3) }.0;
            assert_eq!((built[2], built[3]), (1, 23));
            assert_eq!((unsafe { ((at + OWNER) as *const u8).read() }, NOW.get()), (was, 0), "as before afterwards");
            (built[0], built[1])
        };
        assert_eq!(run(Some(9_300_000), 5, 0), (0, 0), "off: as Discord says");
        CROWN.store(true, Ordering::Relaxed);
        assert_eq!(run(Some(9_300_000), 5, 0).0, 1);
        assert_eq!(run(Some(9_300_000), 6, 1).0, 0);
        assert_eq!(run(Some(9_300_001), 5, 0).0, 0, "an owner nobody knows");
        assert_eq!((run(None, 5, 1).0, run(None, 5, 0).0), (1, 0), "a group");
        CROWN.store(false, Ordering::Relaxed);
    }

    /// Gives back the name's colour it was drawn with.
    unsafe extern "C-unwind" fn a_coloured_row(facts: u64, _: u64, _: u64, _: u64) -> Built { unsafe {
        let c = *((facts + COLOUR) as *const Colour);
        Built([c.tag as u64, c.hsla[2].to_bits() as u64, 0, 0])
    } }

    #[test]
    fn irc_colors_are_a_rows_for_one_build() {
        ROW_ORIGINALS[1].store(a_coloured_row as *const () as u64, Ordering::Relaxed);
        let mut facts = vec![0u64; 0x2b0 / 8];
        facts[USER as usize / 8] = 42;
        let at = facts.as_mut_ptr() as u64;
        let run = || unsafe { build_row::<1>(at, 0, 0, 0) }.0;
        assert_eq!(run()[0], 0, "off");
        irc_colors::set(irc_colors::settings("irc-colors:70:100:true:false:false:"));
        assert_eq!(run()[..2], [1, 0.7f32.to_bits() as u64]);
        assert!(unsafe { *((at + COLOUR) as *const Colour) }.tag == 0, "Discord's answer is back");
        irc_colors::set(irc_colors::settings("irc-colors:70:100:false:false:false:"));
        assert_eq!(run()[0], 0, "memberListColors off");
        irc_colors::set(None);
    }

    #[test]
    fn extras_grow_with_the_zoom() {
        let e = Extra { look: Look::Icon { view_box: [0.0; 4], width: 17.0, height: 17.0, paths: vec![] }, tooltip: None, gap_before: 4.0, gap_after: 0.0 };
        let e = scaled(e, 2.0);
        assert!(e.gap_before == 8.0 && matches!(e.look, Look::Icon { width: 34.0, height: 34.0, .. }));
        assert!(key(5, 0) != key(5, 1) && key(5, 0) != key(6, 0));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKS.into_iter().chain([DM_ROW, CENTER]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKS { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
