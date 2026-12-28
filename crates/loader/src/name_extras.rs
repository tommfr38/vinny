//! What plugins draw beside a person's name: a short text or a small picture of several colours,
//! each with a tooltip. `vault/Research/Name Plugins - Chat.md`.
//!
//! Stable 2.0.102170. Discord builds its rows from `leyline` boxes (`message_row.rs`): one
//! pointer each, moved into and out of every function. A text is such a box. Discord's own icons
//! have one colour and come from its own files, so a picture of Vinny's is one of gpui's instead:
//! `leyline` lets a box hold a part made by a function (`+0x66605b4`, as the role icon does), and
//! Vinny's function gives back an image of an SVG file. The file is written once, on a thread of
//! its own; until it is there the picture's place stays empty.
#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::message_row::{self as row, f, Node, Range, KIT};
use crate::settings_page::Element;
use crate::ui;

/// What an extra is.
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// `size` in px; `colour` is a theme colour's name or a fixed one.
    Text { text: String, colour: Colour, size: f32 },
    /// SVG paths, each with its colour, drawn `width` x `height` px.
    Icon { view_box: [f32; 4], width: f32, height: f32, paths: Vec<(&'static str, Colour)> },
    /// What `table`'s function draws for `number`, `width` x `height` px; it can react to the mouse.
    Drawn { number: u64, width: f32, height: f32, table: &'static Table },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Colour { Theme(&'static str), Rgb(u32) /* 0xRRGGBB */ }
#[derive(Clone, Debug, PartialEq)]
pub struct Extra { pub look: Look, pub tooltip: Option<String>, pub gap_before: f32, pub gap_after: f32 }

/// What a chat row's header knows. Fields that can't be read cheaply are None.
#[derive(Clone, Copy, Debug)]
pub struct ChatName { pub message: u64, pub author: u64, pub guild: Option<u64>, pub bot: bool, pub compact: bool }

/// One plugin's extras for a chat name. Called in Discord's draw, so it must be cheap: no files, no
/// waiting, no lock on Discord's cache, and an empty `Vec` at once while its plugin is off.
pub type ChatProvider = fn(&ChatName) -> Vec<Extra>;
/// Where in a message's name line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChatSpot {
    /// Before the name, and before Discord's timeout icon.
    BeforeName,
    /// After the name, its server tag and its role icon (Vencord's MessageDecorationsAPI).
    Decorations,
    /// Behind the time; in compact mode, where the time comes first, right after the name.
    AfterTimestamp,
}
/// Who draws in a chat name line (`name_line.rs`), in the order drawn: one line per plugin. Each
/// plugin's decorations get Vencord's 4 px before them there.
pub const CHAT: &[(ChatSpot, ChatProvider)] = &[
    (ChatSpot::BeforeName, crate::name_line::latency),
    (ChatSpot::AfterTimestamp, crate::name_line::pronouns),
    (ChatSpot::Decorations, crate::platform_status::in_chat),
    (ChatSpot::Decorations, crate::account_age::in_chat),
    (ChatSpot::Decorations, crate::user_voice_show::in_chat),
];
/// The plugins with a line in [`CHAT`]: while none of them runs, name lines are left to Discord.
pub const CHAT_PLUGINS: &[&str] = &["MessageLatency", "UserMessagesPronouns", "PlatformIndicators", "AccountAge", "UserVoiceShow"];

impl Colour {
    /// As red, green, blue, alpha from the high byte down. Read at every draw, so a theme's change
    /// and MessageLogger's red follow by themselves.
    fn rgba(self) -> u32 {
        match self {
            Colour::Theme(name) => crate::theme::colour(name).unwrap_or(0x949b_a4ff),
            Colour::Rgb(rgb) => rgb << 8 | 0xff,
        }
    }
}

// Unless said otherwise a function takes a box and gives it back.
/// (box, px): width, height, margin-right.
const WIDTH: Range = (0x91d016c, 0x91d01cc, 0x133ae0a5cf7459db);
const HEIGHT: Range = (0x91d00a8, 0x91d0108, 0xe6971ec0129c8843);
const MARGIN_RIGHT: Range = (0x7f36554, 0x7f365b4, 0xf5f34e286a335d28);
/// align-items: center.
const CENTER: Range = (0x929c580, 0x929c5d0, 0xaa5ed29720a92262);
/// (box, name, length): the box's id, which its tooltip is kept under.
const KEY: Range = (0x916a3d4, 0x916a4a0, 0x884f10608c637cfc);
/// (box, &SharedString moved in, placement, seconds, nanoseconds): its tooltip after that delay.
const TOOLTIP: Range = (0x7f0b7a4, 0x7f0b8d8, 0x21972e6a0f07dd4c);
/// What Discord gives a message's time: above it, after 0.75 s.
const TOOLTIP_DELAY: (u64, u32) = (0, 750_000_000);
/// (name, length, Rc of a function, its vtable, a box moved in) -> a [`Part`] through x8. The box
/// is a stand-in, dropped when the function is there.
const PART: Range = (0x66605b4, 0x666067c, 0x07601ea2cb1e50d4);
/// (box, &Part moved in): adds it as a child.
const ADD_PART: Range = (0x916cb54, 0x916cc14, 0x37913a302caa85ed);
/// Discord's allocator: (size, align) -> memory.
const ALLOC: Range = (0x5063058, 0x50630c8, 0x4b093a0992eee73d);
const CALLED: [Range; 10] = [WIDTH, HEIGHT, MARGIN_RIGHT, CENTER, KEY, TOOLTIP, PART, ADD_PART, ALLOC, crate::translation_row::STRING];
/// Not called; the layouts here come from them.
const RELIED: [Range; 9] = [
    (0x67bb9fc, 0x67bba70, 0xf0606252c318681f), // the stand-in
    (0x916933c, 0x9169398, 0xeebb3b29d41f3e60), // a part put together:
    (0x67cbee0, 0x67cbf74, 0xc1cce778444b6ee6), // its size and fields
    (0x9998a1c, 0x9998b60, 0xfad20ff3d4634236), // and into memory of its own
    (0x9cae2b8, 0x9caf2c0, 0x2c4e9c3171248504), // a part drawn: calls the function (`+0x9caeb40`)
    (0x9b3cfd4, 0x9b41220, 0xf40224cc5342005b), // the children drawn, a part among them
    (0x9b41220, 0x9b453dc, 0x5f4070974c2f8bf8),
    (0x50630c8, 0x5063114, 0x7679fd45eb4f62b3), // frees the function's Rc
    (0xa57cb28, 0xa57cb94, 0xc2db1ff080d1b73e), // drops it
];

/// Room for a part: 0x168 bytes.
#[repr(C)]
struct Part([u64; 0x168 / 8]);

static READY: AtomicBool = AtomicBool::new(false);
/// gpui's App, from the last picture drawn.
static APP: AtomicU64 = AtomicU64::new(0);

/// Checks the code [`build`] stands on. Whoever draws extras asks for itself.
pub fn prepare(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &RELIED)?;
    if !ui::prepare(m, slide) { return Err("Vinny's own elements are off".into()); }
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

/// Discord's own element for an extra, ready to be added as a child: a `leyline` box (a
/// [`Node`]'s pointer), moved to whoever gets it. UI thread, inside a draw, and only after
/// [`prepare`]; 0 (no box) before. `id` must be unique and steady for this place (tooltips need it).
pub unsafe fn build(extra: &Extra, id: u64) -> u64 {
    if !READY.load(Ordering::Relaxed) { return 0; }
    let Some((zoom, _)) = row::scales() else { return 0 };
    make(extra, id, zoom, zoom, None)
}

/// [`build`], with text scaled by `scale`, on a line `line` px high (a picture in its middle).
pub(crate) unsafe fn make(extra: &Extra, id: u64, zoom: f32, scale: f32, line: Option<f32>) -> u64 {
    let mut node = Node::new().with(KIT.flex_none);
    match &extra.look {
        Look::Text { text, colour, size } => {
            node = node.px(KIT.text_size, size * scale).colour(row::colour_of(colour.rgba(), 1.0));
            if let Some(line) = line { node = node.px(KIT.line_height, line); }
            node = node.text(crate::translation_row::string(text));
        }
        Look::Icon { view_box, width, height, paths } => {
            let (width, height) = (width * zoom, height * zoom);
            let paths: Vec<(&'static str, u32)> = paths.iter().map(|&(d, c)| (d, c.rgba())).collect();
            let picture = Picture { file: file_for(*view_box, width, height, &paths), width, height };
            let room = part(Node::new().with(KIT.flex_none).px(WIDTH, width).px(HEIGHT, height), picture, id);
            node = node.with(KIT.flex).with(CENTER);
            if let Some(line) = line { node = node.px(HEIGHT, line); }
            node = node.child(room);
        }
        // Below.
        Look::Drawn { .. } => {}
    }
    if let Look::Drawn { number, width, height, table } = extra.look {
        node = node.with(KIT.flex).with(CENTER);
        if let Some(line) = line { node = node.px(HEIGHT, line); }
        node = node.child(Node(own(number, width * zoom, height * zoom, table)));
    }
    if extra.gap_before != 0.0 { node = node.px(KIT.margin_left, extra.gap_before * zoom); }
    if extra.gap_after != 0.0 { node = node.px(MARGIN_RIGHT, extra.gap_after * zoom); }
    if let Some(tip) = &extra.tooltip {
        node = Node(with_tip(node.0, &format!("vinny-extra-{id}"), tip));
    }
    node.0
}

/// Gives one of Discord's boxes its own kind of tooltip. `name` must be unique and steady for this
/// place. Nothing in the box may block the mouse: the box has to count as hovered.
pub(crate) unsafe fn with_tip(node: u64, name: &str, tip: &str) -> u64 {
    let keyed = f::<unsafe extern "C-unwind" fn(u64, *const u8, usize) -> u64>(KEY)(node, name.as_ptr(), name.len());
    let tip = crate::translation_row::string(tip);
    f::<unsafe extern "C-unwind" fn(u64, *const [u64; 3], u32, u64, u32) -> u64>(TOOLTIP)(keyed, &tip, 0, TOOLTIP_DELAY.0, TOOLTIP_DELAY.1)
}

/// What Vinny's function draws. Plain data: nothing to drop.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Picture { file: u64, pub width: f32, pub height: f32 }

/// `Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>`'s allocation, and that type's vtable: drop
/// (none), size, alignment, then the function as `FnOnce`, `FnMut` and `Fn` (the one Discord calls).
#[repr(C)]
struct Boxed { strong: u64, weak: u64, picture: Picture }
type Draw = unsafe extern "C-unwind" fn(*const Picture, u64, u64) -> Element;
#[repr(C)]
pub(crate) struct Table { drop: usize, size: usize, align: usize, draw: [Draw; 3] }
static TABLE: Table = Table::new(draw);
const _: () = assert!(size_of::<Picture>() == 16 && std::mem::offset_of!(Boxed, picture) == 16 && std::mem::offset_of!(Table, draw) == 0x18);

impl Picture {
    /// For [`own`].
    pub(crate) fn number(&self) -> u64 { self.file }
}
impl PartialEq for Table { fn eq(&self, other: &Table) -> bool { std::ptr::eq(self, other) } }
impl std::fmt::Debug for Table { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("Table") } }
impl Table {
    pub(crate) const fn new(draw: Draw) -> Table { Table { drop: 0, size: size_of::<Picture>(), align: 8, draw: [draw; 3] } }
}
/// A box `width` by `height` with what `table`'s function draws for `number` in it. As [`build`].
pub(crate) unsafe fn own(number: u64, width: f32, height: f32, table: &'static Table) -> u64 {
    if !READY.load(Ordering::Relaxed) { return 0; }
    part_of(Node::new().with(KIT.flex_none).px(WIDTH, width).px(HEIGHT, height), Picture { file: number, width, height }, number, table).0
}

/// Adds to `node` a part that `table` draws for `number`, laid out as the node `style`. As [`build`].
pub(crate) unsafe fn part_on(node: u64, style: u64, number: u64, table: &'static Table) -> u64 {
    if !READY.load(Ordering::Relaxed) { return node; }
    part_styled(Node(node), Picture { file: number, width: 0.0, height: 0.0 }, number, table, style).0
}

/// Adds `picture` to `node`. Without memory the box stays empty.
unsafe fn part(node: Node, picture: Picture, id: u64) -> Node { part_of(node, picture, id, &TABLE) }
unsafe fn part_of(node: Node, picture: Picture, id: u64, table: &'static Table) -> Node { part_styled(node, picture, id, table, Node::new().0) }
unsafe fn part_styled(node: Node, picture: Picture, id: u64, table: &'static Table, style: u64) -> Node {
    let at = f::<unsafe extern "C-unwind" fn(usize, usize) -> *mut Boxed>(ALLOC)(size_of::<Boxed>(), 8);
    if at.is_null() { return node; }
    at.write(Boxed { strong: 1, weak: 1, picture });
    let name = format!("vinny-picture-{id}");
    let new: unsafe extern "C-unwind" fn(*const u8, usize, *mut Boxed, *const Table, u64) -> Part = f(PART);
    let part = new(name.as_ptr(), name.len(), at, table, style);
    Node(f::<unsafe extern "C-unwind" fn(u64, *const Part) -> u64>(ADD_PART)(node.0, &part))
}

/// Discord asks for the picture's element: a gpui one.
unsafe extern "C-unwind" fn draw(picture: *const Picture, _window: u64, app: u64) -> Element {
    let picture = *picture;
    APP.store(app, Ordering::Relaxed);
    let mut around = ui::div();
    ui::style(&mut around).size(picture.width, picture.height);
    if let Some(file) = written(picture.file) { ui::add_image(&mut around, file, picture.width, picture.height, app); }
    ui::finish(around)
}

/// The picture files by what is in them; `None` while one is being written, or if that failed.
static FILES: Mutex<Option<HashMap<u64, Option<&'static ui::SharedPath>>>> = Mutex::new(None);
/// Colours, zooms and icons there can be in one run. More aren't drawn.
const MOST_FILES: usize = 1024;

fn written(key: u64) -> Option<&'static ui::SharedPath> {
    FILES.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&key).copied().flatten()
}

/// The file of this picture, by its key. New ones are written on a thread, then the windows drawn again.
fn file_for(view_box: [f32; 4], width: f32, height: f32, paths: &[(&'static str, u32)]) -> u64 {
    let key = key_of(view_box, width, height, paths);
    let mut files = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let files = files.get_or_insert_with(HashMap::new);
    if files.contains_key(&key) || files.len() >= MOST_FILES { return key; }
    files.insert(key, None);
    if cfg!(test) { return key; }
    let svg = svg(view_box, width, height, paths);
    // Not in the draw: this touches the disk.
    let started = std::thread::Builder::new().name("vinny-pictures".into()).spawn(move || {
        let Some(file) = save(key, &svg) else { return crate::log("name extras: a picture couldn't be saved; it isn't drawn") };
        if let Some(files) = FILES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { files.insert(key, Some(file)); }
        crate::window_refresh::soon(match APP.load(Ordering::Relaxed) { 0 => row::any_app().unwrap_or(0), app => app });
    });
    // Tried again at the next draw.
    if started.is_err() { files.remove(&key); }
    key
}

fn save(key: u64, svg: &str) -> Option<&'static ui::SharedPath> {
    let folder = crate::data_dir()?.join("name-icons");
    let file = folder.join(format!("{key:016x}.svg"));
    if std::fs::read(&file).ok().as_deref() != Some(svg.as_bytes()) {
        std::fs::create_dir_all(&folder).ok()?;
        let half = folder.join(format!("{key:016x}.{}.tmp", std::process::id()));
        std::fs::write(&half, svg).ok()?;
        std::fs::rename(&half, &file).ok()?;
    }
    Some(Box::leak(Box::new(ui::SharedPath::new(file.as_os_str().as_encoded_bytes())?)))
}

/// FNV-1a over all that ends up in the file.
fn key_of(view_box: [f32; 4], width: f32, height: f32, paths: &[(&'static str, u32)]) -> u64 {
    let mut key = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |bytes: &[u8]| for &b in bytes { key = (key ^ b as u64).wrapping_mul(0x100_0000_01b3); };
    for n in view_box.into_iter().chain([width, height]) { add(&n.to_bits().to_le_bytes()); }
    for (d, colour) in paths { add(d.as_bytes()); add(&colour.to_le_bytes()); }
    key
}

/// As large as it is drawn: gpui makes it sharp for that size.
fn svg([x, y, w, h]: [f32; 4], width: f32, height: f32, paths: &[(&'static str, u32)]) -> String {
    let mut out = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="{x} {y} {w} {h}">"#);
    for (d, colour) in paths {
        out += &format!(r##"<path fill="#{:06x}" fill-opacity="{:.3}" d="{d}"/>"##, colour >> 8, (colour & 0xff) as f32 / 255.0);
    }
    out + "</svg>"
}

/// An extra as a gpui box, for a row built from those (`ui.rs`). Its tooltip is the caller's
/// (`composer::add_tip`). UI thread, inside a draw, only after [`prepare`].
#[allow(dead_code)]
pub unsafe fn build_div(extra: &Extra, app: u64) -> ui::Div {
    let mut out = ui::div();
    APP.store(app, Ordering::Relaxed);
    let style = ui::style(&mut out);
    style.flex_row().center().keep_size();
    match &extra.look {
        Look::Text { text, colour, size } => {
            style.text_size(*size).text_color(row::colour_of(colour.rgba(), 1.0));
            ui::add_string(&mut out, crate::translation_row::string(text));
        }
        Look::Icon { view_box, width, height, paths } => {
            let paths: Vec<(&'static str, u32)> = paths.iter().map(|&(d, c)| (d, c.rgba())).collect();
            let file = file_for(*view_box, *width, *height, &paths);
            style.size(*width, *height);
            if let Some(file) = written(file) { ui::add_image(&mut out, file, *width, *height, app); }
        }
        Look::Drawn { number, width, height, table } => ui::add_element(&mut out, (table.draw[2])(&Picture { file: *number, width: *width, height: *height }, 0, app)),
    }
    let mut around = ui::div();
    ui::style(&mut around).flex_row().keep_size();
    for (gap, inside) in [(extra.gap_before, None), (0.0, Some(out)), (extra.gap_after, None)] {
        if gap > 0.0 { let mut space = ui::div(); ui::style(&mut space).width_kept(gap); ui::add_div(&mut around, space); }
        if let Some(inside) = inside { ui::add_div(&mut around, inside); }
    }
    around
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_every_path_in_its_colour() {
        let paths = [("M0 0h4v4z", 0xf23f_42ff), ("M8 0h4v4z", 0x949b_a480)];
        assert_eq!(svg([0.0, 0.0, 16.0, 16.0], 12.0, 13.5, &paths), concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="13.5" viewBox="0 0 16 16">"##,
            r##"<path fill="#f23f42" fill-opacity="1.000" d="M0 0h4v4z"/><path fill="#949ba4" fill-opacity="0.502" d="M8 0h4v4z"/></svg>"##));
    }

    #[test]
    fn a_colour_or_size_makes_another_file() {
        let of = |w: f32, c: u32| key_of([0.0, 0.0, 16.0, 16.0], w, 12.0, &[("M0 0h4v4z", c)]);
        assert_eq!(of(12.0, 1), of(12.0, 1));
        assert!(of(12.0, 1) != of(12.0, 2) && of(12.0, 1) != of(15.0, 1));
        let key = file_for([0.0, 0.0, 16.0, 16.0], 12.0, 12.0, &[("M0 0h4v4z", 7)]);
        assert!(written(key).is_none(), "nothing to draw until the file is there");
    }

    #[test]
    fn nothing_is_built_before_the_code_was_checked() {
        let e = Extra { look: Look::Text { text: "x".into(), colour: Colour::Rgb(0), size: 12.0 }, tooltip: None, gap_before: 0.0, gap_after: 0.0 };
        assert_eq!(unsafe { build(&e, 1) }, 0);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain(RELIED) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
    }
}
