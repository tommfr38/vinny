//! CopyEmojiMarkdown: "Copy Emoji Markdown" at the end of the menu that a right-click on an emoji
//! in an emoji picker opens. `vault/Research/Menu Plugins - Pictures and Emoji.md`.
//!
//! Stable 2.0.102170 has two such menus, one per picker, and neither is made of the
//! `Vec<MenuItem>` of the other menus [V]:
//! - [`CHAT_MENU`] (`discord-desktop-expressions`): a menu that starts with a Vec of rows of 0xe8
//!   bytes, each with its own click handler, an `Rc<dyn Fn(&event, window, app)>`;
//! - [`PICKER_MENU`] (`discord-desktop-expression-picker-view`, also its "refresh" form): a Vec of
//!   rows of 0x4b0 bytes. A click gives the row's id to [`PICKER_CLICK`], for a sticker to
//!   [`PICKER_STICKER_CLICK`]; both do nothing for one they don't know.
//!
//! Both also serve stickers, and both get their emoji from one function, [`ABOUT`], which says what
//! can be copied. With Developer Mode off it says nothing of an emoji's id or name, so the emoji
//! itself is read there. Vinny's row is made and added with Discord's own functions.
//!
//! ExpressionManager adds its rows here too, for a sticker as well: [`ABOUT_STICKER_ID`] is what
//! the menus ask about one.
//!
//! D15: which emoji it is is never logged.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use vinny::core::Effect;
use vinny::plugins::copy_emoji_markdown as plugin;
use vinny_hook::inline::safe_read;

use crate::menus::icons::COPY;

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `about(&client, &Emoji) -> About` (x8): only the menus call it.
const ABOUT: Range = (0xb4d9980, 0xb4d9a78, 0xb6d83ce85e73262c);
/// The same of a sticker: `(_, sticker id) -> About` (x8).
const ABOUT_STICKER_ID: Range = (0xb4dacb8, 0xb4dae34, 0x34a4732fe5f85e25);
/// `menu(&About, &image link, favourite: Rc<dyn Fn>) -> Menu` (x8).
const CHAT_MENU: Range = (0x62a7510, 0x62a7f28, 0x03407cfe8b785075);
/// `rows(&About, has an image link) -> Vec<Row>` (x8).
const PICKER_MENU: Range = (0x63ccf74, 0x63cd4ec, 0x78fc78b3a2c99d8d);
/// `click(&what the menu is about, &the row's id, app)`.
const PICKER_CLICK: Range = (0x62ebe54, 0x62ec2d0, 0xd67ef8e73d4efd2b);
/// The same for a sticker's menu, which has a function of its own. No other function takes these ids.
const PICKER_STICKER_CLICK: Range = (0x62ec3c8, 0x62ec7ec, 0x0dd928882d8de921);
/// Called for a row of the chat picker's menu: a new one `(id, length, &label)`, its icon, its
/// click handler (on the row's part at +0x38), and what adds it to the menu.
const CHAT_ROW: Range = (0x9455f50, 0x9455f94, 0xa21e5b031314d1c6);
const CHAT_ICON: Range = (0x9835b94, 0x9835ccc, 0xb6ba8f0b3ed93c0f);
const CHAT_CLICK: Range = (0x627b8d0, 0x627b9a0, 0x1a90a2974b41f3b7);
const CHAT_ADD: Range = (0x9456b28, 0x9456c64, 0x7dd103e9320aac48);
/// And for the other picker's: a new row `(id, length, &label)`, and room for one more in a Vec.
const PICKER_ROW: Range = (0x945c2cc, 0x945c41c, 0xea785018eb2ad826);
const PICKER_GROW: Range = (0x5940b68, 0x5940b98, 0x1b780c0a6a31365c);
/// The entry of a default emoji, by its characters: `(address, length) -> entry`, 0 if none.
const DEFAULT_EMOJI: Range = (0xd7338ac, 0xd733afc, 0x53b8d6eeb290abf5);
/// Discord's allocator: `alloc(size, align)`.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
/// Relied on: what `ABOUT` says and reads of the emoji, the first name of an entry, "Copy Emoji"'s
/// handler and how it is set and dropped (an `Rc`), and the insides of a chat picker's new row.
const WITNESSES: [Range; 6] = [
    (0xb4c8a18, 0xb4c8cc0, 0xc265347f38b1328d),
    (0xc6a5bf8, 0xc6a5c28, 0x5d64e8101baa6f2d),
    (0x629cc60, 0x629ccbc, 0xfc0e79df3d063c99),
    (0x627bc30, 0x627bd04, 0x43a8ca9883e6c575),
    (0xab26afc, 0xab26ba8, 0xf0d6b29959b29fda),
    (0x9db5bc0, 0x9db5d10, 0x81dcadee963c5e92),
];
const HOOKED: [Range; 6] = [ABOUT, ABOUT_STICKER_ID, CHAT_MENU, PICKER_MENU, PICKER_CLICK, PICKER_STICKER_CLICK];
const CALLED: [Range; 8] = [CHAT_ROW, CHAT_ICON, CHAT_CLICK, CHAT_ADD, PICKER_ROW, PICKER_GROW, DEFAULT_EMOJI, ALLOC];

/// In an `Emoji`: whether it is a custom one and its id, its name (a `String`), the characters of a
/// default one (address, 0 if it isn't, and length), and whether it is animated.
const EMOJI_CUSTOM: u64 = 0;
const EMOJI_ID: u64 = 8;
const EMOJI_NAME: u64 = 0x20;
const EMOJI_TEXT: u64 = 0x50;
const EMOJI_ANIMATED: u64 = 0x74;
/// In an `About`: whether it is of a sticker.
const ABOUT_STICKER: u64 = 0x60;
/// In a default emoji's entry: its names (address of the first, a `&str`; how many).
const ENTRY_NAMES: u64 = 0x10;
const LONGEST: u64 = 256;

const ID: &str = "vc-copy-emoji-markdown";
const LABEL: &str = "Copy Emoji Markdown";
const COPIED: &str = "Success! Copied emoji markdown.";

/// The part of a chat picker's row that has its label, icon and click handler.
const CHAT_PART: usize = 0x38;
#[repr(C)] struct ChatRow([u64; 0xe8 / 8]);
#[repr(C)] struct ChatPart([u64; 7]);
#[repr(C)] struct ChatMenu([u64; 0xb0 / 8]);
#[repr(C)] struct PickerRow([u64; 0x4b0 / 8]);
/// Discord's `Icon` choice of what stands before a label: which, then the icon's number.
const ICON: u64 = 5;
const PICKER_ICON: usize = 0x496;

type NewChatRow = unsafe extern "C-unwind" fn(*const u8, usize, *const [u64; 3]) -> ChatRow;
type SetIcon = unsafe extern "C-unwind" fn(*const ChatRow, *const [u64; 7]) -> ChatRow;
type SetClick = unsafe extern "C-unwind" fn(*const ChatPart, *const RcAct, *const VTable) -> ChatPart;
type AddRow = unsafe extern "C-unwind" fn(*const ChatMenu, *const ChatRow) -> ChatMenu;
type NewPickerRow = unsafe extern "C-unwind" fn(*const u8, usize, *const [u64; 3]) -> PickerRow;
type Grow = unsafe extern "C-unwind" fn(*mut [u64; 3]);
type DefaultEmoji = unsafe extern "C-unwind" fn(*const u8, usize) -> u64;
type Alloc = unsafe extern "C-unwind" fn(usize, usize) -> *mut RcAct;

/// A row of Vinny's: its element id, label, icon (Discord's number), and what a click does.
#[derive(Clone)]
pub(crate) struct Row { pub id: &'static str, pub label: &'static str, pub icon: u16, pub act: Click }

/// Given gpui's window and app where the menu says them ([`CHAT_MENU`]'s does).
pub(crate) type Click = std::rc::Rc<dyn Fn(Option<(u64, u64)>)>;

/// The click handler Discord holds: an `Rc`'s counts, then what a click does (Vinny's own memory).
#[repr(C)] struct RcAct { strong: u64, weak: u64, act: Click }
#[repr(C)] struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}
static CLICK: VTable = VTable([
    drop_act as *const (), std::mem::size_of::<Click>() as *const (), std::mem::align_of::<Click>() as *const (),
    clicked as *const (), clicked as *const (), clicked as *const (),
]);
unsafe extern "C" fn drop_act(act: *mut Click) { let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { std::ptr::drop_in_place(act) })); }
unsafe extern "C-unwind" fn clicked(act: *const Click, _event: u64, window: u64, app: u64) {
    // The menu, and this handler with it, can go while it runs.
    let act = unsafe { (*act).clone() };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(Some((window, app)))));
}

fn copy(text: String) { crate::native::effects(vec![Effect::Copy(text), Effect::Toast(COPIED.into())]); }

static ON: AtomicBool = AtomicBool::new(false);
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

/// Where the image starts in memory (its offsets are from there), 0 while nothing is hooked.
static BASE: AtomicU64 = AtomicU64::new(0);
/// Discord's function `range`, as `F`.
unsafe fn f<F: Copy>(range: Range) -> F {
    let at = BASE.load(Ordering::Relaxed) + range.0;
    unsafe { std::mem::transmute_copy(&at) }
}

thread_local! {
    /// Vinny's rows for the emoji or sticker (true) whose menu is about to be made.
    static ABOUT_TO: RefCell<Option<(bool, Vec<Row>)>> = const { RefCell::new(None) };
    /// The menu being made: where it goes, and its rows.
    static MAKING: Cell<Option<(u64, Vec<Row>)>> = const { Cell::new(None) };
    /// The rows in the last menu of [`PICKER_MENU`]. One menu is open at a time.
    static PICKER_ROWS: RefCell<Vec<Row>> = const { RefCell::new(Vec::new()) };
}

fn word(at: u64) -> Option<u64> { safe_read(at, 8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes"))) }
fn text(ptr: u64, len: u64) -> Option<String> {
    if ptr < 0x1000 || len == 0 || len > LONGEST { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

/// An emoji as Vencord copies it. `name_of`: Discord's name of a default emoji, by its characters.
fn markdown(emoji: u64, unicode: bool, name_of: impl Fn(&str) -> Option<String>) -> Option<String> {
    let name = text(word(emoji + EMOJI_NAME + 8)?, word(emoji + EMOJI_NAME + 16)?);
    let characters = text(word(emoji + EMOJI_TEXT)?, word(emoji + EMOJI_TEXT + 8)?);
    if characters.is_none() && word(emoji + EMOJI_CUSTOM)? & 1 == 1 {
        return Some(plugin::custom(word(emoji + EMOJI_ID)?, &name?, safe_read(emoji + EMOJI_ANIMATED, 1)?[0] != 0));
    }
    // Without characters Discord's own "Copy Emoji" copies the name.
    let characters = characters.or_else(|| name.clone())?;
    if unicode { return Some(characters); }
    Some(format!(":{}:", name_of(&characters).or(name)?))
}

/// The first of Discord's names of a default emoji.
fn default_name(characters: &str) -> Option<String> {
    let entry = unsafe { f::<DefaultEmoji>(DEFAULT_EMOJI)(characters.as_ptr(), characters.len()) };
    if entry == 0 || word(entry + ENTRY_NAMES + 8)? == 0 { return None; }
    let first = word(entry + ENTRY_NAMES)?;
    text(word(first)?, word(first + 8)?)
}

/// A custom emoji's id and name.
fn custom(emoji: u64) -> Option<(u64, String)> {
    if word(emoji + EMOJI_TEXT)? != 0 || word(emoji + EMOJI_CUSTOM)? & 1 == 0 { return None; }
    Some((word(emoji + EMOJI_ID)?, text(word(emoji + EMOJI_NAME + 8)?, word(emoji + EMOJI_NAME + 16)?)?))
}

extern "C" fn about(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let emoji = unsafe { (*regs)[1] };
        let mut rows = vec![];
        if ON.load(Ordering::Relaxed) {
            let unicode = crate::native::named_setting("CopyEmojiMarkdown", "copyUnicode").unwrap_or(true);
            if let Some(text) = markdown(emoji, unicode, default_name) { rows.push(Row { id: ID, label: LABEL, icon: COPY, act: std::rc::Rc::new(move |_| copy(text.clone())) }); }
        }
        if crate::expression_manager::on() && let Some((id, name)) = custom(emoji) { rows.extend(crate::expression_manager::emoji_rows(id, &name)); }
        ABOUT_TO.set(Some((false, rows)));
    });
}
extern "C" fn about_sticker(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let rows = if crate::expression_manager::on() { crate::expression_manager::sticker_rows(unsafe { (*regs)[1] }) } else { vec![] };
        ABOUT_TO.set(Some((true, rows)));
    });
}
extern "C" fn nothing(_: u64, _: *const [u64; 9]) {}

/// Before either menu is made: x0 is what it is about, x8 where it goes.
extern "C" fn making(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let r = unsafe { &*regs };
        // Taken in any case: a sticker's menu must not find the last emoji.
        let rows = ABOUT_TO.take();
        let sticker = safe_read(r[0] + ABOUT_STICKER, 1).map(|b| b[0] != 0);
        MAKING.set(rows.filter(|(of_sticker, _)| Some(*of_sticker) == sticker).map(|(_, rows)| (r[8], rows)));
    });
}

extern "C" fn chat_made(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| if let Some((out, rows)) = MAKING.take() { for row in &rows { unsafe { add_to_chat(out as *mut ChatMenu, row) } } });
}

unsafe fn add_to_chat(menu: *mut ChatMenu, made: &Row) { unsafe {
    let rc = f::<Alloc>(ALLOC)(std::mem::size_of::<RcAct>(), std::mem::align_of::<RcAct>());
    if rc.is_null() { return; }
    rc.write(RcAct { strong: 1, weak: 1, act: made.act.clone() });
    // Each takes over what it is given.
    let row = f::<NewChatRow>(CHAT_ROW)(made.id.as_ptr(), made.id.len(), &label(made.label));
    let mut row = f::<SetIcon>(CHAT_ICON)(&row, &[ICON, made.icon as u64, 0, 0, 0, 0, 0]);
    let part = (&raw mut row).byte_add(CHAT_PART).cast::<ChatPart>();
    let clickable = f::<SetClick>(CHAT_CLICK)(part, rc, &CLICK);
    part.write(clickable);
    let before = menu.read();
    menu.write(f::<AddRow>(CHAT_ADD)(&before, &row));
}}

extern "C" fn picker_made(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let (out, rows) = MAKING.take().unwrap_or_default();
        for row in &rows { unsafe { add_to_picker(out as *mut [u64; 3], row, f(PICKER_ROW), f(PICKER_GROW)) } }
        PICKER_ROWS.set(rows);
    });
}

unsafe fn add_to_picker(rows: *mut [u64; 3], made: &Row, new: NewPickerRow, grow: Grow) { unsafe {
    let mut row = new(made.id.as_ptr(), made.id.len(), &label(made.label));
    (&raw mut row).byte_add(PICKER_ICON).cast::<u16>().write(made.icon);
    let [room, _, len] = *rows;
    if len == room { grow(rows); }
    ((*rows)[1] as *mut PickerRow).add(len as usize).write(row);
    (*rows)[2] = len + 1;
}}

/// The label, a static `SharedString`.
fn label(text: &'static str) -> [u64; 3] { [0x18, text.as_ptr() as u64, text.len() as u64] }

/// A row of the picker's menu was clicked: x1 is its id.
extern "C" fn picker_clicked(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let Some(id) = crate::menus::shared_string(unsafe { (*regs)[1] }) else { return };
        if let Some(act) = PICKER_ROWS.with_borrow(|rows| rows.iter().find(|r| r.id == id).map(|r| r.act.clone())) { act(None); }
    });
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in HOOKED.iter().chain(&CALLED).chain(&WITNESSES) {
        if crate::settings_menu::section_hash(m, *range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in HOOKED { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let hooks: [(Range, extern "C" fn(u64, *const [u64; 9]), extern "C" fn(u64, *const [u64; 9])); 6] =
        [(ABOUT, about, nothing), (ABOUT_STICKER_ID, about_sticker, nothing), (CHAT_MENU, making, chat_made), (PICKER_MENU, making, picker_made), (PICKER_CLICK, picker_clicked, nothing), (PICKER_STICKER_CLICK, picker_clicked, nothing)];
    for (range, before, after) in hooks {
        std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + range.0) as usize, 0, before, after)? });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An `Emoji` with these fields.
    fn emoji(id: Option<u64>, name: &str, characters: &str, animated: bool) -> [u64; 0x10] {
        let mut e = [0u64; 0x10];
        if let Some(id) = id { (e[0], e[1]) = (1, id); }
        [e[4], e[5], e[6]] = [name.len() as u64, name.as_ptr() as u64, name.len() as u64];
        if !characters.is_empty() { [e[10], e[11]] = [characters.as_ptr() as u64, characters.len() as u64]; }
        e[EMOJI_ANIMATED as usize / 8] = (animated as u64) << (EMOJI_ANIMATED % 8 * 8);
        e
    }

    #[test]
    fn custom_and_default_emoji_as_vencord_copies_them() {
        let alien = |c: &str| (c == "👽").then(|| "alien".to_string());
        let md = |e: [u64; 0x10], unicode| markdown(e.as_ptr() as u64, unicode, alien);
        for unicode in [true, false] {
            assert_eq!(md(emoji(Some(22), "cat~1", "", false), unicode).as_deref(), Some("<:cat:22>"));
            assert_eq!(md(emoji(Some(22), "cat", "", true), unicode).as_deref(), Some("<a:cat:22>"));
        }
        let default = emoji(None, "x", "👽", false);
        assert_eq!((md(default, true).as_deref(), md(default, false).as_deref()), (Some("👽"), Some(":alien:")));
        assert_eq!(md(emoji(None, "smile", "😀", false), false).as_deref(), Some(":smile:"), "Discord doesn't know it");
        assert_eq!(markdown(0, true, alien), None);
    }

    #[test]
    fn a_picker_menu_gets_its_row_last() {
        unsafe extern "C-unwind" fn new(id: *const u8, len: usize, _: *const [u64; 3]) -> PickerRow {
            let mut row = PickerRow([0; 0x4b0 / 8]);
            (row.0[0], row.0[1]) = (id as u64, len as u64);
            row
        }
        unsafe extern "C-unwind" fn grow(_: *mut [u64; 3]) { panic!("there is room") }
        let mut room: Vec<PickerRow> = Vec::with_capacity(2);
        let mut rows = [2, room.as_mut_ptr() as u64, 1];
        unsafe {
            add_to_picker(&mut rows, &Row { id: ID, label: LABEL, icon: COPY, act: std::rc::Rc::new(|_| ()) }, new, grow);
            room.as_mut_ptr().write(PickerRow([7; 0x4b0 / 8]));
            room.set_len(2);
        }
        assert_eq!((rows[2], room[0].0[0], room[1].0[1]), (2, 7, ID.len() as u64));
        assert_eq!(room[1].0[PICKER_ICON / 8] >> (PICKER_ICON % 8 * 8) & 0xffff, COPY as u64);
    }

    #[test]
    fn a_menu_gets_only_the_rows_of_what_it_is_about() {
        let ask = |sticker: u64| {
            let mut a = [0u64; 13];
            a[ABOUT_STICKER as usize / 8] = sticker;
            making(0, &[a.as_ptr() as u64, 0, 0, 0, 0, 0, 0, 0, 9]);
            MAKING.take().map(|(out, rows)| (out, rows.len()))
        };
        let row = || Row { id: ID, label: LABEL, icon: COPY, act: std::rc::Rc::new(|_| ()) };
        ABOUT_TO.set(Some((false, vec![row()])));
        assert_eq!(ask(0), Some((9, 1)));
        ABOUT_TO.set(Some((false, vec![row()])));
        assert_eq!(ask(1), None);
        assert_eq!(ask(0), None);
        ABOUT_TO.set(Some((true, vec![row(), row()])));
        assert_eq!(ask(1), Some((9, 2)));
    }

    #[test]
    fn a_custom_emoji_is_known_by_id_and_name() {
        assert_eq!(custom(emoji(Some(22), "cat", "", true).as_ptr() as u64), Some((22, "cat".into())));
        assert_eq!(custom(emoji(None, "smile", "😀", false).as_ptr() as u64), None);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards, and what the code there shows.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKED.iter().chain(&CALLED).chain(&WITNESSES) { assert_eq!(crate::settings_menu::section_hash(&m, *range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKED { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        let word = |at: u64| u32::from_le_bytes(file[at as usize..at as usize + 4].try_into().unwrap());
        // ldp x28, x22, [x0] (custom, id); ldr x24, [x0, #text]; ldrb w8, [x23, #animated]; add x8, x23, #name.
        assert_eq!([0xb4c8a54u64, 0xb4c8a58, 0xb4c8b08, 0xb4c8b20].map(word), [
            0xa940_581c, 0xf940_0018 | (EMOJI_TEXT as u32 / 8) << 10, 0x3940_02e8 | (EMOJI_ANIMATED as u32) << 10, 0x9100_02e8 | (EMOJI_NAME as u32) << 10]);
        // What Discord writes of them itself: "<", animated, ":", name, ":", id, ">".
        assert_eq!(&file[0x163e_89e8..][..12], b"\x01<\xc0\x01:\xc0\x01:\xc0\x01>\0");
        // ldrb w23, [x0, #sticker] and ldrb w22, [x0, #sticker]: both menus.
        assert_eq!([word(0x62a7544), word(0x63ccf9c)], [0x3940_0017 | (ABOUT_STICKER as u32) << 10, 0x3940_0016 | (ABOUT_STICKER as u32) << 10]);
        // mov w9, #0xe8; mov w9, #0x4b0: the rows. strh w9, [x19, #icon]: a new row has none.
        assert_eq!([word(0x9456ba8), word(0x63cd198)], [0x5280_0009 | 0xe8 << 5, 0x5280_0009 | 0x4b0 << 5]);
        assert_eq!(word(0x945c354), 0x7900_0269 | (PICKER_ICON as u32 / 2) << 10);
        // add x8, x8, #part: a chat picker's row has it there.
        assert_eq!(word(0x9455f60), 0x9100_0108 | (CHAT_PART as u32) << 10);
        // Every caller of ABOUT, straight or by its stub: the three places that make these menus.
        let text = m.section("__TEXT", "__text").unwrap();
        let start = text.addr - m.text_base;
        const STUB: u64 = 0x7c18710;
        let callers: Vec<u64> = file[text.offset as usize..][..text.size as usize].chunks_exact(4).zip(0u64..).filter_map(|(w, i)| {
            let (w, at) = (u32::from_le_bytes(w.try_into().unwrap()), start + i * 4);
            let to = (at as i64 + (((w << 6) as i32) >> 6) as i64 * 4) as u64;
            (w >> 26 & 0x1f == 0b00101 && [ABOUT.0, STUB].contains(&to)).then_some(at)
        }).collect();
        assert_eq!(callers, [0x2288de0, 0x228a208, 0x630b668, STUB]);
    }
}
