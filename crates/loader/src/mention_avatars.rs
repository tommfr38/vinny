//! MentionAvatars: the picture of the person in front of a mention, and a role's icon behind its
//! (`vault/Research/MentionAvatars.md`).
//!
//! [`PILL`] adds what a mention's pill has besides its text: Discord puts a server's or a game's
//! icon in there with [`ADD_ICON`], and Vinny a person's the same way. Pictures' addresses are
//! read on Vinny's own thread, and the rows drawn again.
//!
//! D15: no id or address is logged.

#![allow(improper_ctypes_definitions)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::asked::Asked;
use crate::message_row::{self as row, f, Range};
use crate::raw_data::{Json, Of};
use crate::translation_row::{string, STRING};
use crate::ui::{self, Div};

/// `(box, paragraph, start, end, state, style) -> box`: the pill of the text from `start` to `end`.
const PILL: Range = (0x7a88244, 0x7a8925c, 0x7977c1bf85fe483e);
/// `(box, icon) -> box`: an icon at a place in the box's text.
const ADD_ICON: Range = (0x7a93598, 0x7a93818, 0x635e83ad14f7b5ad);
/// `(address: String, 6, size) -> source`: a picture from the web. Takes the string.
const WEB_PICTURE: Range = (0x7abbabc, 0x7abbc6c, 0x7d4ce31db299ec7c);
/// `(string) -> str`, and `(&text)`: frees a string's counted text once nobody has it.
const AS_STR: Range = (0xab87f04, 0xab87f40, 0x3358b26630209de8);
const FREE_TEXT: Range = (0x4995a90, 0x4995ac0, 0xae0d7c14bea5834d);
/// `(chip, ..)`: a mention in the message box. Its element's name is at `+0x18`, at
/// `+0x58` what makes its text (a box with just that `String`, and its vtable), and at `+0x68` a counted box with whether there is a server, the server and the person.
const CHIP: Range = (0x61e56cc, 0x61e6328, 0x231d7a73bbaadcac);
/// `(box, font, text, window, app) -> box`: puts the chip's text in its box.
const CHIP_TEXT: Range = (0x66a8834, 0x66a8954, 0x89fd2c6c5c0e500c);
const CALLED: [Range; 6] = [ADD_ICON, WEB_PICTURE, STRING, AS_STR, FREE_TEXT, crate::who_reacted::PICTURE];

/// In a paragraph: its links (pointer, count), 0x50 bytes each: start, end, kind, id.
const LINKS: u64 = 0x38;
const LINK_SIZE: u64 = 0x50;
const USER: u64 = 6;
const ROLE: u64 = 7;
/// In a pill's style.
const FONT_SIZE: u64 = 0x10;

/// Discord's text with its pills and icons.
type TextBox = [u64; 21];
type Pill = unsafe extern "C-unwind" fn(*mut TextBox, u64, u64, u64, u64, u64) -> TextBox;

static ON: AtomicBool = AtomicBool::new(false);
static NO_AT: AtomicBool = AtomicBool::new(false);
static PILL_WAS: AtomicU64 = AtomicU64::new(0);

/// Whose picture: a person's in a message (its server decides which), or a role's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Who { User(u64), Role(u64) }

/// Where somebody is mentioned: the server decides which picture they have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Place { Message(u64), Server(Option<u64>) }

static PICTURES: Asked<(Place, Who), Option<String>> = Asked::new(look);

fn word(at: u64) -> Option<u64> { vinny_hook::inline::safe_read(at, 8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes) }

pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    if !on { PICTURES.forget(); }
    crate::platform_status::redraw();
}

/// EditUsers changed somebody: pictures are asked for again.
pub(crate) fn edited() { if ON.load(Ordering::Relaxed) { PICTURES.old(); } }

pub fn set_no_at(on: bool) { NO_AT.store(on, Ordering::Relaxed); crate::platform_status::redraw(); }

/// An event came. On the vinny thread.
pub fn seen(event: &str) {
    if !ON.load(Ordering::Relaxed) { return; }
    match event {
        "GUILD_MEMBER_UPDATE" | "USER_UPDATE" | "GUILD_ROLE_UPDATE" => PICTURES.old(),
        // People Discord didn't know until now.
        "GUILD_MEMBERS_CHUNK" | "GUILD_MEMBER_LIST_UPDATE" => PICTURES.missing(Option::is_none),
        _ => {}
    }
}

/// The channel and the server of a message. On Vinny's own thread.
pub(crate) fn place_of(account: u64, message: u64) -> (Option<u64>, Option<u64>) {
    // A message stays where it is, and reading one is slow.
    static FOUND: Mutex<Vec<(u64, (Option<u64>, Option<u64>))>> = Mutex::new(Vec::new());
    let found = || FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, place)) = found().iter().find(|f| f.0 == message) { return *place; }
    let channel = crate::message_text::json(Some(account), None, message)
        .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok()?.get("channel_id")?.as_str()?.parse::<u64>().ok());
    let place = (channel, channel.and_then(|c| crate::server_info::server_of(account, c)));
    if channel.is_some() {
        let mut found = found();
        if found.len() >= 200 { found.remove(0); }
        found.push((message, place));
    }
    place
}

/// The picture's address. On Vinny's own thread.
fn look(account: u64, (place, who): (Place, Who)) -> Option<String> {
    match who {
        Who::Role(id) => {
            let Json::Map(role) = crate::raw_data::read(&Of::Role(id), Some(account))? else { return None };
            let (_, Json::Text(hash)) = role.into_iter().find(|(k, _)| k == "icon")? else { return None };
            Some(format!("https://cdn.discordapp.com/role-icons/{id}/{hash}.webp?size=24&quality=lossless"))
        }
        Who::User(id) => {
            // Somebody Discord doesn't have would get a picture that isn't theirs.
            crate::raw_data::read(&Of::User(id), Some(account))?;
            let (channel, server) = match place { Place::Message(id) => place_of(account, id), Place::Server(server) => (None, server) };
            // SAFETY: this thread holds no lock of Discord's, and the function was checked.
            crate::forget::with_client(account, channel.unwrap_or(0), |client| unsafe { crate::who_reacted::picture(client as u64, server, id) }).flatten()
        }
    }
}

// ------------------------------------------------------------------ the pill

/// Whom the text from `start` to `end` of `paragraph` mentions.
pub(crate) unsafe fn mentioned(paragraph: u64, start: u64, end: u64) -> Option<Who> {
    let (links, count) = (word(paragraph + LINKS)?, word(paragraph + LINKS + 8)?);
    (0..count.min(1000)).map(|i| links + i * LINK_SIZE).find_map(|link| {
        if word(link)? > start || word(link + 8)? < end { return None; }
        match word(link + 0x10)? {
            USER => Some(Who::User(word(link + 0x18)?)),
            // One word further: before it is whether there is one.
            ROLE if word(link + 0x18)? == 1 => Some(Who::Role(word(link + 0x20)?)),
            _ => None,
        }
    })
}

/// Discord's icon in a text, as its pills make them.
struct Icon([u64; 22]);
impl Icon {
    fn new(content: [u64; 8], at: u64, size: f32, round: bool, left: f32, right: f32) -> Icon {
        const NAME: &str = "vinny-mention-icon";
        const STATIC: u64 = 0x18;
        let mut icon = [0; 22];
        icon[..8].copy_from_slice(&content);
        icon[10] = 0xff; // no label
        (icon[13], icon[14], icon[15]) = (STATIC, NAME.as_ptr() as u64, NAME.len() as u64);
        icon[16] = at;
        let two = |a: f32, b: f32| u64::from(a.to_bits()) | u64::from(b.to_bits()) << 32;
        icon[19] = two(0.0, size);
        icon[20] = two(left, 0.0);
        icon[21] = two(right, if round { size / 2.0 } else { 0.0 });
        Icon(icon)
    }

    unsafe fn web(address: &str) -> [u64; 8] { unsafe {
        // A `String` without room of its own is not freed.
        let mut text = [0, address.as_ptr() as u64, address.len() as u64];
        let source = f::<unsafe extern "C-unwind" fn(*mut [u64; 3], u32, f32) -> [u64; 4]>(WEB_PICTURE)(&mut text, 6, 16.0);
        let label = string(address);
        [source[0], source[1], source[2], source[3], label[0], label[1], label[2], 0]
    } }

    /// One of Discord's own, by its file.
    fn own(file: &'static str) -> [u64; 8] { [5, 0x18, file.as_ptr() as u64, file.len() as u64, 0, 0, 0, 0] }
}

unsafe fn with_icon(text: *mut TextBox, paragraph: u64, start: u64, end: u64, style: u64) -> Option<()> { unsafe {
    let who = mentioned(paragraph, start, end)?;
    let size = f32::from_bits(word(style + FONT_SIZE)? as u32);
    if !(4.0..200.0).contains(&size) { return None; }
    let message = row::last_drawn().first().map_or(0, |r| r.0);
    if NO_AT.load(Ordering::Relaxed) && matches!(who, Who::User(_)) { without_at(text); }
    let known = PICTURES.get((Place::Message(message), who))?;
    let mut icon = match (who, known) {
        (Who::User(_), None) => return None,
        (Who::User(_), Some(address)) => Icon::new(Icon::web(&address), 0, size, true, 4.0, 2.0),
        (Who::Role(_), Some(address)) => Icon::new(Icon::web(&address), end - start, size, false, 4.0, 0.0),
        (Who::Role(_), None) => Icon::new(Icon::own("icons/Group.svg"), end - start, size, false, 4.0, 0.0),
    };
    let with = f::<unsafe extern "C-unwind" fn(*mut TextBox, *mut [u64; 22]) -> TextBox>(ADD_ICON)(text, &mut icon.0);
    text.write(with);
    Some(())
} }

/// Takes the "@" off a mention. Only the box's text changes: Discord measures it later.
unsafe fn without_at(text: *mut TextBox) -> Option<()> { unsafe {
    // Another kind of box (its text elsewhere) has the tag 1.
    if (*text)[8] as u8 & 1 != 0 { return None; }
    let at = text.cast::<u64>().add(9).cast::<[u64; 3]>();
    let (from, len) = f::<unsafe extern "C-unwind" fn(*const [u64; 3]) -> [u64; 2]>(AS_STR)(at).into();
    let name = String::from_utf8(vinny_hook::inline::safe_read(from, usize::try_from(len).ok().filter(|l| *l < 2000)?)?).ok()?;
    let new = string(name.strip_prefix('@').filter(|n| !n.is_empty())?);
    let_go(at.read());
    at.write(new);
    Some(())
} }

// ------------------------------------------------------------------ the message box

thread_local! {
    /// The picture for the chip being made, and what's behind the chip.
    static IN_CHIP: std::cell::RefCell<Option<(String, ui::Color)>> = const { std::cell::RefCell::new(None) };
}

/// The server, if any, and whom a chip mentions, if it is a person.
fn chip_user(chip: u64) -> Option<(Option<u64>, u64)> {
    const NAME: &[u8] = b"text-area-user-mention";
    if word(chip)? as u8 != 5 || word(chip + 0x20)? != NAME.len() as u64 { return None; }
    if vinny_hook::inline::safe_read(word(chip + 0x18)?, NAME.len())? != NAME { return None; }
    let whom = word(chip + 0x68)?;
    Some(((word(whom + 0x10)? == 1).then_some(word(whom + 0x18)?), word(whom + 0x20)?))
}

/// Takes the "@" off a chip's text, in place: the `String` is the chip's own.
unsafe fn chip_without_at(chip: u64) -> Option<()> {
    let (text, size) = (word(chip + 0x58)?, word(word(chip + 0x60)? + 8)?);
    let (from, len) = (word(text + 8)?, word(text + 0x10)?);
    if size != 0x18 || !(2..2000).contains(&len) || vinny_hook::inline::safe_read(from, 1)? != b"@" { return None; }
    unsafe {
        std::ptr::copy((from + 1) as *const u8, from as *mut u8, len as usize - 1);
        ((text + 0x10) as *mut u64).write(len - 1);
    }
    Some(())
}

/// What's behind a chip (hsla), and under the pointer.
const BEHIND: u64 = 0x88;
const BEHIND_POINTED: u64 = 0xa8;

extern "C" fn chip(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| unsafe {
        let at = (*regs)[0];
        let Some((server, user)) = chip_user(at) else { return };
        crate::role_colors::chip(at, server, user);
        if !ON.load(Ordering::Relaxed) { return; }
        if NO_AT.load(Ordering::Relaxed) { chip_without_at(at); }
        let Some(address) = PICTURES.get((Place::Server(server), Who::User(user))).flatten() else { return };
        // Discord draws what's behind around the text only. Here it is to be behind the picture
        // too, so the box gets it (without the change under the pointer, which only the text knows).
        let [usual, pointed] = [BEHIND, BEHIND_POINTED].map(|b| (at + b) as *mut [f32; 4]);
        let [h, s, l, a] = usual.read_unaligned();
        for c in [usual, pointed] { c.write_unaligned([h, s, l, 0.0]); }
        IN_CHIP.set(Some((address, ui::Color(h, s, l, a))));
    });
}

static CHIP_TEXT_WAS: AtomicU64 = AtomicU64::new(0);
type ChipText = unsafe extern "C-unwind" fn(*mut Div, u64, u64, u64, u64) -> Div;
unsafe extern "C-unwind" fn chip_text(div: *mut Div, font: u64, text: u64, window: u64, app: u64) -> Div { unsafe {
    if let Some((address, behind)) = IN_CHIP.take() {
        const SIZE: f32 = 16.0;
        let mut before = ui::div();
        ui::style(&mut before).keep_size().size(SIZE + 5.0, SIZE);
        ui::add_picture(&mut before, string(&address), SIZE, 2.0, SIZE / 2.0, app);
        ui::style(&mut *div).flex_row().center().radius(3.0).background(behind);
        ui::add_div(&mut *div, before);
    }
    let was: ChipText = std::mem::transmute(CHIP_TEXT_WAS.load(Ordering::Acquire) as usize);
    was(div, font, text, window, app)
} }

/// The message box by itself: without it, mentions in messages still work.
pub fn install_chips(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &[CHIP, CHIP_TEXT])?;
    for r in [CHIP, CHIP_TEXT] { vinny_hook::points::hookable(m, m.text_base + r.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    // SAFETY: the code there is what the arguments were read from; the callback doesn't unwind.
    unsafe {
        let hook = vinny_hook::inline::install(at(CHIP_TEXT), chip_text as *const () as usize)?;
        CHIP_TEXT_WAS.store(hook.original as u64, Ordering::Release);
        std::mem::forget(hook);
        std::mem::forget(vinny_hook::inline::probe(at(CHIP), 0, chip)?);
    }
    Ok(())
}

/// Gives back one of Discord's strings. Only a counted text (tag 0x19) has anything to free.
unsafe fn let_go(old: [u64; 3]) { unsafe {
    if (old[0] as u8) < 0x19 { return; }
    if (*(old[1] as *const AtomicU64)).fetch_sub(1, Ordering::Release) != 1 { return; }
    std::sync::atomic::fence(Ordering::Acquire);
    f::<unsafe extern "C-unwind" fn(*const u64)>(FREE_TEXT)(&old[1]);
} }

unsafe extern "C-unwind" fn pill(text: *mut TextBox, paragraph: u64, start: u64, end: u64, state: u64, style: u64) -> TextBox { unsafe {
    if ON.load(Ordering::Relaxed) { with_icon(text, paragraph, start, end, style); }
    crate::role_colors::pill(text.cast(), || mentioned(paragraph, start, end));
    let was: Pill = std::mem::transmute(PILL_WAS.load(Ordering::Acquire) as usize);
    was(text, paragraph, start, end, state, style)
} }

// ------------------------------------------------------------------ installing

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &[PILL])?;
    vinny_hook::points::hookable(m, m.text_base + PILL.0)?;
    // SAFETY: the code there is what the arguments were read from.
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + PILL.0) as usize, pill as *const () as usize)? };
    PILL_WAS.store(hook.original as u64, Ordering::Release);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_knows_whom_it_mentions() {
        let name = "text-area-user-mention";
        let whom = [1u64, 1, 1, 77, 88];
        let mut chip = [0u64; 14];
        (chip[0], chip[3], chip[4], chip[13]) = (5, name.as_ptr() as u64, name.len() as u64, whom.as_ptr() as u64);
        assert_eq!(chip_user(chip.as_ptr() as u64), Some((Some(77), 88)));
        let whom = [1u64, 1, 0, 0, 88];
        chip[13] = whom.as_ptr() as u64;
        assert_eq!(chip_user(chip.as_ptr() as u64), Some((None, 88)), "a direct message");
        chip[3] = "text-area-role-mention".as_ptr() as u64;
        assert_eq!(chip_user(chip.as_ptr() as u64), None);
    }

    #[test]
    fn a_chip_loses_only_an_at() {
        let vtable = [0u64, 0x18, 8, 0];
        let mut text = String::from("@someone");
        for shown in ["someone", "someone"] {
            let mut parts = [text.capacity() as u64, text.as_mut_ptr() as u64, text.len() as u64];
            let mut chip = [0u64; 14];
            (chip[11], chip[12]) = (parts.as_mut_ptr() as u64, vtable.as_ptr() as u64);
            unsafe { chip_without_at(chip.as_ptr() as u64); }
            text.truncate(std::hint::black_box(&parts)[2] as usize);
            assert_eq!(text, shown);
        }
    }

    #[test]
    fn a_pill_knows_whom_it_mentions() {
        let link = |start: u64, end: u64, kind: u64, id: u64| { let mut l = [0u64; 10]; (l[0], l[1], l[2], l[3]) = (start, end, kind, id); l };
        let mut links = [link(0, 4, 0, 9), link(5, 9, USER, 77), link(10, 14, ROLE, 1)];
        links[2][4] = 78;
        let mut paragraph = [0u64; 10];
        (paragraph[7], paragraph[8]) = (links.as_ptr() as u64, 3);
        let of = |a, b| unsafe { mentioned(paragraph.as_ptr() as u64, a, b) };
        assert_eq!((of(5, 9), of(10, 14), of(0, 4), of(20, 24)), (Some(Who::User(77)), Some(Who::Role(78)), None, None));
    }

    #[test]
    #[ignore = "reads the owner's frozen Discord build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain([PILL, CHIP, CHIP_TEXT]) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for r in [PILL, CHIP, CHIP_TEXT] { vinny_hook::points::hookable(&m, m.text_base + r.0).unwrap(); }
    }
}
