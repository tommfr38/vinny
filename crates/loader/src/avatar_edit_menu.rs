//! ViewIcons in the profile editor: "View Avatar" and the others at the end of the menu that the
//! pencil on your own avatar opens. Stable 2.0.102170; `vault/Research/Menu Plugins - Icons.md`.
//!
//! [`ENTRIES`] makes the menu's entries each time they are needed. A choice comes back to
//! [`CHOOSE`] as the entry's id, which makes the entries again, closes the menu and does what the
//! entry of that id says; for Vinny's ids [`choose`] only closes it. No window is at hand there, so
//! the picture opens in the one the pencil was last drawn in ([`DRAW`]).

use std::cell::Cell;
use std::panic::catch_unwind;
use std::sync::OnceLock;

use vinny_hook::inline::safe_read;

use crate::overlay::{from_queue, word};
use crate::view_icons::{of_person, on, person};

type Range = (u64, u64, u64);

/// `(editor) -> Vec<Entry>`.
const ENTRIES: Range = (0x73a8ac0, 0x73a8b70, 0x25a40b2c38f3cc6c);
/// `(editor, id, its length, cx)`.
const CHOOSE: Range = (0x7397d74, 0x7398640, 0xbbe5bf008481112e);
/// `(&(editor, window, cx), ..) -> node`.
const DRAW: Range = (0x73443b0, 0x734443c, 0x141fd69182dd4efe);
/// `(editor, cx)` closes the menu; `(&mut Vec<Entry>, &Entry)` moves one in; `(editor) -> (whether
/// it is a server's profile, server)`.
const CLOSE: Range = (0x7397d08, 0x7397d74, 0x529273261de4853c);
const PUSH: Range = (0x72f0140, 0x72f021c, 0x3713a0b8ab3c2b59);
const SERVER: Range = (0x73a8b70, 0x73a8bb8, 0x00232cdb35d2c204);
/// Not called: the entries themselves, and the way from the view's window to [`DRAW`].
const RELIED: [Range; 4] = [
    (0x73e9c58, 0x73ea864, 0xf74cc66d614b84e5),
    (0x734cd98, 0x734d4d4, 0xcacf553bb3bbd04d),
    (0x7342240, 0x73422cc, 0x65cc0b6f571984e0),
    (0x7344b88, 0x7344c0c, 0x287e29a277a6c70c),
];
/// In the editor: 1 for the avatar's pencil, 0 for the banner's.
const OF_AVATAR: u64 = 0x50;

#[repr(C)]
struct Entry { label: crate::settings_page::Name, id: u64, id_len: u64, action: u16, _more: [u8; 4], danger: bool, _end: u8 }
const _: () = assert!(size_of::<Entry>() == 0x30 && std::mem::offset_of!(Entry, id) == 0x18 && std::mem::offset_of!(Entry, action) == 0x28 && std::mem::offset_of!(Entry, danger) == 0x2e);

struct Discord {
    choose: unsafe extern "C-unwind" fn(u64, u64, u64, u64),
    close: unsafe extern "C-unwind" fn(u64, u64),
    push: unsafe extern "C-unwind" fn(u64, *mut Entry),
    server: unsafe extern "C-unwind" fn(u64) -> [u64; 2],
}
static DISCORD: OnceLock<Discord> = OnceLock::new();

thread_local! {
    /// The editor whose entries are being made, and where they go.
    static MAKING: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    /// The avatar's pencil that was drawn last, and its window.
    static DRAWN: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

fn of_avatar(editor: u64) -> bool { safe_read(editor + OF_AVATAR, 1).is_some_and(|b| b[0] == 1) }

/// Your pictures as this editor has them. It takes the cache's lock, as
/// Discord's own part of [`ENTRIES`] does.
fn mine(d: &Discord, editor: u64) -> Vec<(&'static str, &'static str, vinny::plugins::view_icons::Picture)> {
    let [has, server] = unsafe { (d.server)(editor) };
    crate::gateway::screen_account().and_then(|me| person(me, (has == 1).then_some(server))).map(of_person).unwrap_or_default()
}

extern "C" fn draw(_: u64, regs: *const [u64; 9]) {
    let _ = catch_unwind(|| {
        let args = unsafe { (*regs)[0] };
        if let (Some(editor), Some(window)) = (word(args), word(args + 8)) && of_avatar(editor) { DRAWN.set((editor, window)); }
    });
}

extern "C" fn before(_: u64, regs: *const [u64; 9]) { let r = unsafe { &*regs }; let _ = MAKING.try_with(|m| m.set((r[0], r[8]))); }

extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let _ = catch_unwind(|| {
        let (editor, entries) = MAKING.take();
        // An empty menu doesn't open, and stays so.
        let Some(d) = DISCORD.get().filter(|_| on() && of_avatar(editor) && word(entries + 16).is_some_and(|n| n > 0)) else { return };
        for (id, label, _) in mine(d, editor) {
            let mut entry = Entry { label: crate::settings_page::static_string(label), id: id.as_ptr() as u64, id_len: id.len() as u64, action: 0, _more: [0; 4], danger: false, _end: 0 };
            unsafe { (d.push)(entries, &mut entry) };
        }
    });
}

unsafe extern "C-unwind" fn choose(editor: u64, id: u64, len: u64, cx: u64) { unsafe {
    let Some(d) = DISCORD.get() else { return };
    let chosen = catch_unwind(|| {
        if !on() || !of_avatar(editor) || !(1..64).contains(&len) { return None; }
        let id = safe_read(id, len as usize)?;
        if !id.starts_with(b"view-") { return None; }
        mine(d, editor).into_iter().find(|(ours, ..)| ours.as_bytes() == id).map(|(.., picture)| picture)
    }).ok().flatten();
    let Some(picture) = chosen else { return (d.choose)(editor, id, len, cx) };
    let app = word(cx).unwrap_or(0);
    (d.close)(editor, cx);
    let (drawn, window) = DRAWN.get();
    if drawn != editor { return crate::log("view icons: the profile editor's window isn't known"); }
    from_queue(window, app, 0, Box::new(move || crate::view_icons::open(&picture, window, app)));
}}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [ENTRIES, CHOOSE, DRAW, CLOSE, PUSH, SERVER].into_iter().chain(RELIED) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) { return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0)); }
    }
    for range in [ENTRIES, CHOOSE, DRAW] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    let at = |r: Range| (m.text_base + slide + r.0) as usize;
    unsafe {
        // The choice first: there is no entry of Vinny's before it can be answered.
        let hook = vinny_hook::inline::install(at(CHOOSE), choose as *const () as usize)?;
        let _ = DISCORD.set(Discord {
            choose: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64, u64, u64)>(hook.original as usize),
            close: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, u64)>(at(CLOSE)),
            push: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64, *mut Entry)>(at(PUSH)),
            server: std::mem::transmute::<usize, unsafe extern "C-unwind" fn(u64) -> [u64; 2]>(at(SERVER)),
        });
        std::mem::forget(hook);
        std::mem::forget(vinny_hook::inline::probe(at(DRAW), 0, draw)?);
        std::mem::forget(vinny_hook::inline::around(at(ENTRIES), 0, before, after)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p vinny-loader -- --ignored`: the guards, and what the code there shows.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let data = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in [ENTRIES, CHOOSE, DRAW, CLOSE, PUSH, SERVER].into_iter().chain(RELIED) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [ENTRIES, CHOOSE, DRAW] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
        let word = |at: u64| u32::from_le_bytes(data[at as usize..at as usize + 4].try_into().unwrap());
        // `ldrb w20, [x0, #0x50]`; `ldr x0, [x19]`, `ldr x1, [x19, #0x10]`: the editor and cx, the
        // window between them (`stp x23, x21, [x29, #-0x90]`).
        assert_eq!((word(0x73a8adc), word(0x73443f4), word(0x73443f8), word(0x734cfac)), (0x3941_4014, 0xf940_0260, 0xf940_0a61, 0xa937_57b7));
        // The action moves as a half word: `ldrsh w8, [x1, #0x28]`.
        assert_eq!(word(0x72f0158), 0x79c0_5028);
    }
}
