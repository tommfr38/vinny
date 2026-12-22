//! Server folders in the server list with a plain folder icon instead of the
//! small server icons (Vencord's PlainFolderIcon).
//!
//! Research and hook recipe: `vault/Research/Folder Icon.md`.
//!
//! Stable 2.0.101989 (`discord_desktop_guild_rail_view`, `rail/tile_view.rs`) [V]:
//! - `+0x1b8ef88` builds a folder's tile. It keeps how far the folder is open
//!   (0 to 1, at its sp+0x184) and draws the face by it: 1 is the open
//!   folder's icon, 0 the tinted tile with up to four small server icons, and
//!   in between both, in a box that cuts off what sticks out: the icon comes in
//!   from above while the tile leaves at the bottom.
//! - `+0x1bb1e20` is the tinted tile with the small icons. Its list of servers
//!   is used for the icons and, through `+0x1b5547c`, for the notch it cuts for
//!   the voice/stream badge. With an empty list it draws the bare tile. A folder
//!   with a colour is filled with 40 % of it, which is what Vencord's CSS asks
//!   for; one without gets a neutral fill (Vencord asks for a colour the web
//!   client no longer has, so it shows no tile there).
//! - `+0x1b7099c` is the open folder's icon, in the folder's colour. It takes
//!   `{&element id, window, &theme, &colour}`, which the tile fills in at its
//!   sp+0x190 before it looks at how far the folder is open.
//!
//! - Both are the same kind of box (0x1b8 bytes): a fill (+0x150), a layer that
//!   fades in under the mouse, 40 x 40 with radius 12 (+0xe0 at rest, +0xf0
//!   hovered, +0x1b0 whether it is), a picture (+0x100, a boxed closure) and the
//!   badges over all of it. `+0x60638b8` adds the voice badge to such a box.
//!
//! What Vinny does while the plugin is on: Discord draws the small-icon tile with
//! an empty list (the notch still gets the real one), and just before the badges
//! go on, the tile's box gets the open folder's picture and hover layer. So it is
//! Vencord's look: the web client's plain icon has that hover square too.
//! An open folder's icon keeps the tile's fill, and nothing slides while a folder
//! opens or closes: Vencord's class is on every folder's icon, open ones too, with
//! `transition: none`. Everything else is Discord's: badges, clicks, dragging (the
//! picture under the mouse has the small icons, in Vencord too).
//!
//! Off, every function runs as it was called. Nothing is hooked unless
//! every function still has the code measured here.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::settings_page::Element;
use crate::ui;

/// A function of this build: where it starts and ends, and its code's FNV-1a.
type Range = (u64, u64, u64);

/// The closed folder's tile with its small icons, the open folder's icon,
/// "which of these servers has a voice or stream badge", and "add that badge to
/// this box". All replaced.
const FACE: Range = (0x1bb1e20, 0x1bb2468, 0xdde4f65975ac4370);
const ICON: Range = (0x1b7099c, 0x1b70c54, 0x0af62ca4e9cee1ea);
const BADGE: Range = (0x1b5547c, 0x1b554e0, 0x0b4b6536f4b315af);
const ADD_BADGE: Range = (0x60638b8, 0x6063b88, 0x039802cd1fc9c4bc);
/// A box with a hover layer, which only the open folder's icon uses. Replaced.
const LAYER: Range = (0x1b571d4, 0x1b57248, 0x06d34e21c2bd9e65);
/// Called: a box with a folder picture (the same icon's), the state of the mouse
/// over an element, the theme, and the fill of a folder without a colour.
const PICTURE: Range = (0x1b572d4, 0x1b573b8, 0x34ea3e0dffe72368);
const HOVERED: Range = (0x9f276b4, 0x9f276dc, 0x564ea03c7255498e);
const THEME: Range = (0xa182034, 0xa1822f4, 0x7b6d873d4e799da6);
const NEUTRAL: Range = (0x961fc60, 0x961fcb4, 0xf64c7c2c36b1005f);
/// Relied on: the folder's tile, the only caller of the first two and the owner
/// of the frame [`Drawn`] is read from; the folder's colour; the icon's painter;
/// the start of every such box (no picture, no layer).
const TILE: Range = (0x1b8ef88, 0x1b9105c, 0x31cdc33cfab4355e);
const COLOUR: Range = (0x1be2a9c, 0x1be2bd0, 0xe1dd91f1a1f3997c);
const PAINT: Range = (0x1b71660, 0x1b71798, 0x355ce5ff2ded36cd);
const NEW_BOX: Range = (0x6045de8, 0x6045e60, 0x64f4b199b59570fe);
const GUARDS: [Range; 13] = [THEME, NEUTRAL, FACE, ICON, BADGE, ADD_BADGE, LAYER, PICTURE, HOVERED, TILE, COLOUR, PAINT, NEW_BOX];

/// In the tile's frame, from the element id (its sp+0x150): what the icon is
/// drawn from (sp+0x190) and the folder's colour (sp+0x130).
const DRAWN: u64 = 0x40;
const HSLA: u64 = 0x20;
/// From what the icon is drawn from: whether the folder has a colour (sp+0x128).
const COLOURED: u64 = 0x68;
/// And from what the icon is drawn from: how far the folder is open (sp+0x184).
const PROGRESS: u64 = 0xc;

static ON: AtomicBool = AtomicBool::new(false);
static HOOKED: AtomicBool = AtomicBool::new(false);
static FACE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static ICON_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BADGE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static ADD_BADGE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static LAYER_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where Discord's code starts, for the functions that are called.
static BASE: AtomicU64 = AtomicU64::new(0);
/// Discord's App, from the last folder drawn.
static APP: AtomicU64 = AtomicU64::new(0);

/// What the tile hands the icon: the element id, the window, the theme and the
/// folder's colour.
#[repr(C)]
struct Drawn { id: u64, window: u64, theme: *const [u64; 2], colour: *const [f32; 4] }

/// gpui's `ElementId` as the tile uses it: a hash and a name (0x28 bytes).
type Id = [u64; 5];

/// Discord's box, in words, and where Vinny writes: the layer at rest and
/// hovered (a colour each) and whether the mouse is on it.
#[repr(C)]
struct Shape([u64; 0x1b8 / 8]);
/// Whether there is a fill, then its colour and its colour under the mouse.
const FILL: usize = 0x150;
const REST: usize = 0xe0 / 8;
const OVER: usize = 0xf0 / 8;
const MOUSE: usize = 0x1b0;

/// What the folder picture is drawn from: its id and colour.
#[repr(C)]
#[derive(Clone, Copy)]
struct Picture { id: Id, colour: [f32; 4] }

/// A tile's fill: 40 % of the folder's colour, or the theme's neutral one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fill { Colour([f32; 4]), Neutral(u32) }

/// 40 % of a colour, as Discord fills a closed folder's tile.
fn tinted([h, s, l, a]: [f32; 4]) -> [f32; 4] { [h, s, l, a * 0.4] }

/// The default folder colour (0x5865f2).
const BLURPLE: [f32; 4] = [0.6526, 0.8556, 0.6471, 1.0];

/// What a closed folder's box gets before its badges.
#[derive(Clone, Copy)]
struct Plain { picture: Picture, hover: u32, mouse: u8 }

/// `VINNY_RESEARCH_FOLDER=voice,plain`: every folder looks as if one of its servers had a voice
/// badge, or as if it had no colour. For looking at both without joining a channel or
/// changing a folder.
static RESEARCH_VOICE: AtomicBool = AtomicBool::new(false);
static RESEARCH_PLAIN: AtomicBool = AtomicBool::new(false);

/// The tile's fill: gpui's `Option<Hsla>`.
#[repr(C)]
struct Tint { set: u32, colour: [f32; 4] }

type Face = unsafe extern "C-unwind" fn(u64, *const Tint, u64, u64, u64, u64, u64, u64, u64, u64, f32) -> Element;
type Icon = unsafe extern "C-unwind" fn(*const Drawn, *const u64) -> Element;
type Badge = unsafe extern "C-unwind" fn(u64, u64) -> u64;
type AddBadge = unsafe extern "C-unwind" fn(*mut Shape, u64, u64, u64, u64) -> Shape;
type Layer = unsafe extern "C-unwind" fn(*mut Shape, *const [f32; 4], u32) -> Shape;
type AddPicture = unsafe extern "C-unwind" fn(*mut Shape, *const Picture) -> Shape;
type Hovered = unsafe extern "C-unwind" fn(u64, u64, u64) -> u32;

thread_local! {
    /// The servers (start, end) of the tile being drawn with an empty list.
    static SERVERS: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
    /// What that tile's box gets.
    static PLAIN: Cell<Option<Plain>> = const { Cell::new(None) };
    /// The fill the open folder's icon being drawn gets.
    static FILLED: Cell<Option<Fill>> = const { Cell::new(None) };
}

/// The plugin was switched on or off. Any thread.
pub fn set(on: bool) {
    if ON.swap(on, Ordering::Relaxed) != on { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}

fn on() -> bool { ON.load(Ordering::Relaxed) && HOOKED.load(Ordering::Relaxed) && ui::enabled() }

/// Whether the folder is between closed and open.
fn moving(progress: f32) -> bool { progress > 0.0 && progress < 1.0 }

/// The list Discord's badge lookup gets: the real one for a tile that is drawn
/// with an empty list.
fn servers(asked: (u64, u64), real: Option<(u64, u64)>) -> (u64, u64) {
    match real {
        Some(real) if asked.0 == asked.1 && asked.0 == real.0 => real,
        _ => asked,
    }
}

/// Discord's function at `range`, as `F`.
unsafe fn f<F: Copy>(range: Range) -> F {
    let at = (BASE.load(Ordering::Relaxed) + range.0) as usize;
    unsafe { std::mem::transmute_copy(&at) }
}

/// The picture's id: its own for each folder, never another element's.
fn picture_id(tile: &Id) -> Id {
    let name: [u64; 3] = unsafe { std::mem::transmute(crate::settings_page::static_string("vinny-folder")) };
    [tile[0], tile[1].rotate_left(17) ^ 0x7669_6e6e_795f_6664, name[0], name[1], name[2]]
}

/// The colour of the open folder's hover layer, read as Discord's icon does:
/// from the theme, which is kept in one of three ways.
unsafe fn hover_colour(theme: *const [u64; 2]) -> u32 {
    let [kind, at] = unsafe { *theme };
    let table = match kind { 0 => at, 1 => at + 0x70, _ => at + 0x10 };
    unsafe { ((table + 0xb0) as *const u32).read() }
}

unsafe extern "C-unwind" fn layer(shape: *mut Shape, rest: *const [f32; 4], hover: u32) -> Shape {
    let original: Layer = unsafe { std::mem::transmute(LAYER_ORIGINAL.load(Ordering::Relaxed) as usize) };
    let Some(fill) = FILLED.take() else { return unsafe { original(shape, rest, hover) } };
    unsafe {
        let colour = match fill {
            Fill::Colour(c) => tinted(c),
            // Discord turns the theme's number into a colour on the way.
            Fill::Neutral(number) => {
                let asked = original(shape, rest, number);
                let colour = (&raw const asked.0[OVER] as *const [f32; 4]).read();
                shape.write(asked);
                colour
            }
        };
        let mut shape = original(shape, rest, hover);
        let at = (&raw mut shape as *mut u8).add(FILL);
        (at as *mut u32).write(1);
        (at.add(4) as *mut [f32; 4]).write_unaligned(colour);
        (at.add(20) as *mut [f32; 4]).write_unaligned(colour);
        shape
    }
}

/// Discord's open folder icon on a tile with its fill, as a closed folder has it.
unsafe fn filled(drawn: *const Drawn, app: *const u64, coloured: bool) -> Element {
    let original: Icon = unsafe { std::mem::transmute(ICON_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe {
        let fill = if coloured { Fill::Colour(*(*drawn).colour) } else {
            Fill::Neutral(f::<unsafe extern "C-unwind" fn(u64) -> u32>(NEUTRAL)(f::<unsafe extern "C-unwind" fn(u64) -> u64>(THEME)(*app)))
        };
        FILLED.set(Some(fill));
        let icon = original(drawn, app);
        FILLED.set(None);
        icon
    }
}

unsafe extern "C-unwind" fn add_badge(shape: *mut Shape, badge: u64, name: u64, name_len: u64, app: u64) -> Shape {
    let original: AddBadge = unsafe { std::mem::transmute(ADD_BADGE_ORIGINAL.load(Ordering::Relaxed) as usize) };
    if let Some(plain) = PLAIN.take() {
        unsafe {
            // Each moves the box it is given; the last is put back where the caller's was.
            let mut layered = layer(shape, &[0.0; 4], plain.hover);
            // At rest the same colour, unseen.
            layered.0[REST] = layered.0[OVER];
            layered.0[REST + 1] = layered.0[OVER + 1] & 0xffff_ffff;
            (&raw mut layered as *mut u8).add(MOUSE).write(plain.mouse);
            shape.write(f::<AddPicture>(PICTURE)(&mut layered, &plain.picture));
        }
    }
    unsafe { original(shape, badge, name, name_len, app) }
}

unsafe extern "C-unwind" fn badge(start: u64, end: u64) -> u64 {
    let original: Badge = unsafe { std::mem::transmute(BADGE_ORIGINAL.load(Ordering::Relaxed) as usize) };
    let (start, end) = servers((start, end), SERVERS.get());
    if start != end && RESEARCH_VOICE.load(Ordering::Relaxed) {
        // Of a server Discord reads four bytes here: "has a badge" (+0xb6) and what for (+0xb1 to +0xb3).
        let mut server = [0u8; 0x100];
        (server[0xb1], server[0xb6]) = (1, 1);
        let list = [server.as_ptr() as u64];
        return unsafe { original(list.as_ptr() as u64, list.as_ptr().add(1) as u64) };
    }
    unsafe { original(start, end) }
}

unsafe extern "C-unwind" fn icon(drawn: *const Drawn, app: *const u64) -> Element {
    let original: Icon = unsafe { std::mem::transmute(ICON_ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe {
        if !on() { return original(drawn, app); }
        // The folder is opening or closing: [`face`] draws the icon, standing still.
        if moving(((drawn as u64 - PROGRESS) as *const f32).read()) { return ui::finish(ui::div()); }
        if RESEARCH_PLAIN.load(Ordering::Relaxed) { return filled(&Drawn { colour: &BLURPLE, ..drawn.read() }, app, false); }
        filled(drawn, app, ((drawn as u64 - COLOURED) as *const u32).read() == 1)
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn face(
    id: u64, tint: *const Tint, list: u64, count: u64, mentions: u64, scale: u64, scale_more: u64,
    label: u64, label_len: u64, app: u64, progress: f32,
) -> Element {
    let original: Face = unsafe { std::mem::transmute(FACE_ORIGINAL.load(Ordering::Relaxed) as usize) };
    APP.store(app, Ordering::Relaxed);
    let drawn = (id + DRAWN) as *const Drawn;
    // The research switch's folder without a colour: no fill of its own, the default colour's icon.
    let bare = Tint { set: 0, colour: [0.0; 4] };
    let plain = RESEARCH_PLAIN.load(Ordering::Relaxed);
    let tint = if plain { &bare } else { tint };
    unsafe {
        // Always so for this build's tile; anything else is drawn as Discord wants it.
        if !on() || (*drawn).id != id || (*drawn).colour as u64 != id - HSLA {
            return original(id, tint, list, count, mentions, scale, scale_more, label, label_len, app, progress);
        }

        let drawn = if plain { &Drawn { colour: &BLURPLE, ..drawn.read() } } else { &*drawn };
        // Opening or closing: no badges, and the icon on its tile stands still.
        if progress > 0.0 { return filled(drawn, &app, (*tint).set == 1); }
        PLAIN.set(Some(Plain {
            picture: Picture { id: picture_id(&*(id as *const Id)), colour: *drawn.colour },
            hover: hover_colour(drawn.theme),
            mouse: f::<Hovered>(HOVERED)(id, drawn.window, app) as u8,
        }));
        SERVERS.set(Some((list, list + count * 8)));
        let tile = original(id, tint, list, 0, mentions, scale, scale_more, label, label_len, app, progress);
        SERVERS.set(None);
        PLAIN.set(None);
        static DREW: AtomicBool = AtomicBool::new(false);
        if !DREW.swap(true, Ordering::Relaxed) { crate::log("folder icon: drew a closed folder with the plain icon"); }
        tile
    }
}

/// Hooks the folder's face if this is the build Vinny knows. Runs before
/// Discord's main (no other threads yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    if !ui::prepare(m, slide) { return Err("Vinny can't build Discord's boxes on this Discord".into()); }
    BASE.store(m.text_base + slide, Ordering::Relaxed);
    let hooks: [(Range, usize, &AtomicU64); 5] = [
        (FACE, face as *const () as usize, &FACE_ORIGINAL),
        (ICON, icon as *const () as usize, &ICON_ORIGINAL),
        (BADGE, badge as *const () as usize, &BADGE_ORIGINAL),
        (ADD_BADGE, add_badge as *const () as usize, &ADD_BADGE_ORIGINAL),
        (LAYER, layer as *const () as usize, &LAYER_ORIGINAL),
    ];
    for (range, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    let research = std::env::var("VINNY_RESEARCH_FOLDER").unwrap_or_default();
    RESEARCH_VOICE.store(research.split(',').any(|w| w == "voice"), Ordering::Relaxed);
    RESEARCH_PLAIN.store(research.split(',').any(|w| w == "plain"), Ordering::Relaxed);
    HOOKED.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_emptied_list_gets_the_real_servers() {
        let real = Some((0x1000, 0x1020));
        assert_eq!(servers((0x1000, 0x1000), real), (0x1000, 0x1020), "the tile Vinny draws without icons");
        assert_eq!(servers((0x1000, 0x1020), None), (0x1000, 0x1020), "a tile Discord draws itself");
        assert_eq!(servers((0x1000, 0x1010), real), (0x1000, 0x1010), "a list that isn't empty is left alone");
        assert_eq!(servers((0x2000, 0x2000), real), (0x2000, 0x2000), "another folder that is really empty");
        assert_eq!(servers((0x1000, 0x1000), None), (0x1000, 0x1000), "nothing being drawn");
    }

    #[test]
    fn a_folder_moves_only_between_closed_and_open() {
        assert!(!moving(0.0) && !moving(1.0));
        assert!(moving(0.01) && moving(0.99));
        assert!(!moving(f32::NAN), "Discord draws what it makes of that");
    }

    #[test]
    fn the_frame_is_read_where_the_tile_keeps_it() {
        // The tile's frame: id at sp+0x150, colour at +0x130, progress at +0x184, the icon's part at +0x190.
        assert_eq!(0x150 + DRAWN, 0x190);
        assert_eq!(0x150 - HSLA, 0x130);
        assert_eq!(0x190 - PROGRESS, 0x184);
        assert_eq!(0x190 - COLOURED, 0x128);
        assert_eq!(std::mem::offset_of!(Drawn, colour), 0x18);
        assert_eq!(std::mem::offset_of!(Tint, colour), 4);
    }

    #[test]
    fn a_tile_is_filled_with_40_percent_of_its_colour() {
        assert_eq!(tinted([0.1, 0.2, 0.3, 1.0]), [0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn a_picture_is_drawn_from_what_discord_expects() {
        assert_eq!((std::mem::size_of::<Shape>(), std::mem::size_of::<Picture>()), (0x1b8, 0x38));
        assert_eq!(std::mem::offset_of!(Picture, colour), 0x28);
        let (one, other) = (picture_id(&[5, 1234, 0x18, 0, 6]), picture_id(&[5, 1235, 0x18, 0, 6]));
        assert_ne!(one[1], other[1], "each folder's picture has its own id");
        assert_ne!(one[1], 1234, "and not the tile's");
        assert_eq!((one[0], one[2] & 0xff, one[4]), (5, 0x18, 12), "a hash and a name that is never freed");
    }

    #[test]
    fn the_hover_colour_is_read_from_each_kind_of_theme() {
        let mut table = [0u32; 0x130 / 4];
        (table[0xb0 / 4], table[0xc0 / 4], table[0x120 / 4]) = (10, 20, 30);
        let at = table.as_ptr() as u64;
        assert_eq!([0, 2, 1].map(|kind| unsafe { hover_colour(&[kind, at]) }), [10, 20, 30]);
    }

    #[test]
    fn without_hooks_nothing_is_on() {
        set(true);
        assert!(!on());
        set(false);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.101989.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [FACE, ICON, BADGE, ADD_BADGE, LAYER] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0)); }
    }
}
