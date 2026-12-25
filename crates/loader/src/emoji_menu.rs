//! CopyEmojiMarkdown: "Copy Emoji Markdown" at the end of the menu that a right-click on an emoji
//! in an emoji picker opens. `vault/Research/Menu Plugins - Pictures and Emoji.md`.
//!
//! Stable 2.0.101989 has two such menus, one per picker, and neither is made of the
//! `Vec<MenuItem>` of the other menus [V]:
//! - [`CHAT_MENU`] (`discord-desktop-expressions`): a menu that starts with a Vec of rows of 0xe8
//!   bytes, each with its own click handler, an `Rc<dyn Fn(&event, window, app)>`;
//! - [`PICKER_MENU`] (`discord-desktop-expression-picker-view`, also its "refresh" form): a Vec of
//!   rows of 0x4b0 bytes. A click gives the row's id to [`PICKER_CLICK`], which does nothing for
//!   one it doesn't know.
//!
//! Both also serve stickers, and both get their emoji from one function, [`ABOUT`], which says what
//! can be copied. With Developer Mode off it says nothing of an emoji's id or name, so the emoji
//! itself is read there. Vinny's row is made and added with Discord's own functions.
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
const ABOUT: Range = (0xb4d9980, 0xb4d9a78, 0xc793a678668407b9);
/// `menu(&About, &image link, favourite: Rc<dyn Fn>) -> Menu` (x8).
const CHAT_MENU: Range = (0x62a7510, 0x62a7f28, 0x745e13f5e8945d28);
/// `rows(&About, has an image link) -> Vec<Row>` (x8).
const PICKER_MENU: Range = (0x63ccf74, 0x63cd4ec, 0x6a8cdb62473f70bc);
/// `click(&what the menu is about, &the row's id, app)`.
const PICKER_CLICK: Range = (0x62ebe54, 0x62ec2d0, 0xdb0910872ec07b41);
/// Called for a row of the chat picker's menu: a new one `(id, length, &label)`, its icon, its
/// click handler (on the row's part at +0x38), and what adds it to the menu.
const CHAT_ROW: Range = (0x9455f50, 0x9455f94, 0xa21e5b031314d1c6);
const CHAT_ICON: Range = (0x9835b94, 0x9835ccc, 0x682319b7c6240682);
const CHAT_CLICK: Range = (0x627b8d0, 0x627b9a0, 0xf29d1ecf3cccbd6d);
const CHAT_ADD: Range = (0x9456b28, 0x9456c64, 0x0c0514ca63ac036a);
/// And for the other picker's: a new row `(id, length, &label)`, and room for one more in a Vec.
const PICKER_ROW: Range = (0x945c2cc, 0x945c41c, 0x90ff36ba5c5d9bba);
const PICKER_GROW: Range = (0x5940b68, 0x5940b98, 0x39ce1563e6dc78d3);
/// The entry of a default emoji, by its characters: `(address, length) -> entry`, 0 if none.
const DEFAULT_EMOJI: Range = (0xd732e6c, 0xd7330bc, 0x00a4871cccea7534);
/// Discord's allocator: `alloc(size, align)`.
const ALLOC: Range = (0x5063058, 0x50630c8, 0xd33211794d888c6c);
/// Relied on: what `ABOUT` says and reads of the emoji, the first name of an entry, "Copy Emoji"'s
/// handler and how it is set and dropped (an `Rc`), and the insides of a chat picker's new row.
const WITNESSES: [Range; 6] = [
    (0xb4c8a18, 0xb4c8cc0, 0x39e13c22466bd1f8),
    (0xc6a51b8, 0xc6a51e8, 0xfeb0bd981a6652ec),
    (0x629cc60, 0x629ccbc, 0x67720dd0a9dd5b20),
    (0x627bc30, 0x627bd04, 0xffeae8bf614c3d5d),
    (0xab26afc, 0xab26ba8, 0x6f977ae12f6d7e74),
    (0x9db5bc0, 0x9db5d10, 0xe32761653dd1a214),
];
const HOOKED: [Range; 4] = [ABOUT, CHAT_MENU, PICKER_MENU, PICKER_CLICK];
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
type SetClick = unsafe extern "C-unwind" fn(*const ChatPart, *const RcText, *const VTable) -> ChatPart;
type AddRow = unsafe extern "C-unwind" fn(*const ChatMenu, *const ChatRow) -> ChatMenu;
type NewPickerRow = unsafe extern "C-unwind" fn(*const u8, usize, *const [u64; 3]) -> PickerRow;
type Grow = unsafe extern "C-unwind" fn(*mut [u64; 3]);
type DefaultEmoji = unsafe extern "C-unwind" fn(*const u8, usize) -> u64;
type Alloc = unsafe extern "C-unwind" fn(usize, usize) -> *mut RcText;

/// The click handler Discord holds: an `Rc`'s counts, then what is copied (Vinny's own memory).
#[repr(C)] struct RcText { strong: u64, weak: u64, text: String }
#[repr(C)] struct VTable([*const (); 6]);
unsafe impl Sync for VTable {}
static CLICK: VTable = VTable([
    drop_text as *const (), std::mem::size_of::<String>() as *const (), std::mem::align_of::<String>() as *const (),
    clicked as *const (), clicked as *const (), clicked as *const (),
]);
unsafe extern "C" fn drop_text(text: *mut String) { let _ = std::panic::catch_unwind(|| unsafe { std::ptr::drop_in_place(text) }); }
unsafe extern "C-unwind" fn clicked(text: *const String, _event: u64, _window: u64, _app: u64) {
    let _ = std::panic::catch_unwind(|| copy(unsafe { &*text }.clone()));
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
    /// What to copy of the emoji whose menu is about to be made.
    static ABOUT_TO: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The menu being made: where it goes, and what its row copies.
    static MAKING: Cell<Option<(u64, String)>> = const { Cell::new(None) };
    /// What the row in the last menu of [`PICKER_MENU`] copies. One menu is open at a time.
    static PICKER_TEXT: RefCell<Option<String>> = const { RefCell::new(None) };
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

extern "C" fn about(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let emoji = unsafe { (*regs)[1] };
        let text = ON.load(Ordering::Relaxed).then(|| {
            let unicode = crate::native::named_setting("CopyEmojiMarkdown", "copyUnicode").unwrap_or(true);
            markdown(emoji, unicode, default_name)
        });
        ABOUT_TO.set(text.flatten());
    });
}
extern "C" fn nothing(_: u64, _: *const [u64; 9]) {}

/// Before either menu is made: x0 is what it is about, x8 where it goes.
extern "C" fn making(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let r = unsafe { &*regs };
        // Taken in any case: a sticker's menu must not find the last emoji.
        let text = ABOUT_TO.take();
        let emoji = safe_read(r[0] + ABOUT_STICKER, 1).is_some_and(|b| b[0] == 0);
        MAKING.set(text.filter(|_| emoji).map(|t| (r[8], t)));
    });
}

extern "C" fn chat_made(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| if let Some((out, text)) = MAKING.take() { unsafe { add_to_chat(out as *mut ChatMenu, text) } });
}

unsafe fn add_to_chat(menu: *mut ChatMenu, text: String) { unsafe {
    let rc = f::<Alloc>(ALLOC)(std::mem::size_of::<RcText>(), std::mem::align_of::<RcText>());
    if rc.is_null() { return; }
    rc.write(RcText { strong: 1, weak: 1, text });
    // Each takes over what it is given.
    let row = f::<NewChatRow>(CHAT_ROW)(ID.as_ptr(), ID.len(), &label());
    let mut row = f::<SetIcon>(CHAT_ICON)(&row, &[ICON, COPY as u64, 0, 0, 0, 0, 0]);
    let part = (&raw mut row).byte_add(CHAT_PART).cast::<ChatPart>();
    let clickable = f::<SetClick>(CHAT_CLICK)(part, rc, &CLICK);
    part.write(clickable);
    let before = menu.read();
    menu.write(f::<AddRow>(CHAT_ADD)(&before, &row));
}}

extern "C" fn picker_made(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let made = MAKING.take();
        let text = made.map(|(out, text)| { unsafe { add_to_picker(out as *mut [u64; 3], f(PICKER_ROW), f(PICKER_GROW)) }; text });
        PICKER_TEXT.set(text);
    });
}

unsafe fn add_to_picker(rows: *mut [u64; 3], new: NewPickerRow, grow: Grow) { unsafe {
    let mut row = new(ID.as_ptr(), ID.len(), &label());
    (&raw mut row).byte_add(PICKER_ICON).cast::<u16>().write(COPY);
    let [room, _, len] = *rows;
    if len == room { grow(rows); }
    ((*rows)[1] as *mut PickerRow).add(len as usize).write(row);
    (*rows)[2] = len + 1;
}}

/// The label, a static `SharedString`.
fn label() -> [u64; 3] { [0x18, LABEL.as_ptr() as u64, LABEL.len() as u64] }

/// A row of the picker's menu was clicked: x1 is its id.
extern "C" fn picker_clicked(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        if crate::menus::shared_string(unsafe { (*regs)[1] }).as_deref() != Some(ID) { return; }
        if let Some(text) = PICKER_TEXT.with_borrow(Clone::clone) { copy(text); }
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
    let hooks: [(Range, extern "C" fn(u64, *const [u64; 9]), extern "C" fn(u64, *const [u64; 9])); 4] =
        [(ABOUT, about, nothing), (CHAT_MENU, making, chat_made), (PICKER_MENU, making, picker_made), (PICKER_CLICK, picker_clicked, nothing)];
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
            add_to_picker(&mut rows, new, grow);
            room.as_mut_ptr().write(PickerRow([7; 0x4b0 / 8]));
            room.set_len(2);
        }
        assert_eq!((rows[2], room[0].0[0], room[1].0[1]), (2, 7, ID.len() as u64));
        assert_eq!(room[1].0[PICKER_ICON / 8] >> (PICKER_ICON % 8 * 8) & 0xffff, COPY as u64);
    }

    #[test]
    fn a_menu_of_a_sticker_gets_nothing_and_forgets_the_emoji() {
        let about = |sticker: u64| { let mut a = [0u64; 13]; a[ABOUT_STICKER as usize / 8] = sticker; a };
        let ask = |sticker| {
            let a = about(sticker);
            making(0, &[a.as_ptr() as u64, 0, 0, 0, 0, 0, 0, 0, 9]);
            MAKING.take()
        };
        ABOUT_TO.set(Some("a".into()));
        assert_eq!(ask(0), Some((9, "a".into())));
        ABOUT_TO.set(Some("a".into()));
        assert_eq!(ask(1), None);
        assert_eq!(ask(0), None);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards, and what the code there shows.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in HOOKED.iter().chain(&CALLED).chain(&WITNESSES) { assert_eq!(crate::settings_menu::section_hash(&m, *range), Some(range.2), "+{:#x}", range.0); }
        for range in HOOKED { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
        let word = |at: u64| u32::from_le_bytes(file[at as usize..at as usize + 4].try_into().unwrap());
        // ldp x28, x22, [x0] (custom, id); ldr x24, [x0, #text]; ldrb w8, [x23, #animated]; add x8, x23, #name.
        assert_eq!([0xb4c8a54u64, 0xb4c8a58, 0xb4c8b08, 0xb4c8b20].map(word), [
            0xa940_581c, 0xf940_0018 | (EMOJI_TEXT as u32 / 8) << 10, 0x3940_02e8 | (EMOJI_ANIMATED as u32) << 10, 0x9100_02e8 | (EMOJI_NAME as u32) << 10]);
        // What Discord writes of them itself: "<", animated, ":", name, ":", id, ">".
        assert_eq!(&file[0x163e_8238..][..12], b"\x01<\xc0\x01:\xc0\x01:\xc0\x01>\0");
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
