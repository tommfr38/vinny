//! EditUsers' "Edit User" popup (Vencord's `modal.tsx`), its line in the menus, and the backup of
//! pictures in the plugin's settings (`index.tsx`, `ImageBackup`).
//!
//! Drawn over the window by the root's draw, with Discord's own text boxes and the keys of
//! `category_dialog.rs`. What is saved and shown is `edit_users.rs`.

#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{ns_string, NSString};
use vinny::core::{MenuKind, MenuSubject};
use vinny::plugins::edit_users::{self as plugin, flags::*, Override, Picture, Tag, BAD_ADDRESS};

use crate::category_dialog::{focus, hex, parse, swatch, FOCUSED, HANDLE, SWATCHES};
use crate::edit_users::{self as users, File, Known};
use crate::member_permissions::toast;
use crate::menus::{icons, Line, Place, Rich};
use crate::overlay::{self, from_queue, lock, pressable, redraw_soon, stop_input, word, Input, Key};
use crate::ui;

const TITLES: [&str; 4] = ["Display Name", "Avatar", "Banner", "Profile"];
/// The boxes: the name, its colour, the avatar's and the banner's address, the banner's colour, the pronouns.
const NAME: usize = 0;
const NAME_COLOUR: usize = 1;
const ADDRESS: [usize; 2] = [2, 3];
const BANNER_COLOUR: usize = 4;
const PRONOUNS: usize = 5;
/// Those of each tab.
const OF_TAB: [&[usize]; 4] = [&[NAME, NAME_COLOUR], &[ADDRESS[0]], &[ADDRESS[1], BANNER_COLOUR], &[PRONOUNS]];
const BAD_COLOUR: &str = "Colours must be six hexadecimal digits, for example #5865F2.";
const NOT_DECODED: &str = "The selected file could not be decoded as an image.";

#[derive(Clone, Copy)]
struct Boxes { inputs: [ui::Entity; 6], ids: [u64; 6], nowhere: u64 }

/// What the popup has now. Nothing is kept or shown elsewhere until "Save".
#[derive(Clone, Default)]
struct Form {
    texts: [String; 6],
    flags: u32,
    tag: Tag,
    files: [File; 2],
    /// Where the pictures from files are served: saved ones and new ones.
    local: [Option<String>; 2],
    /// Addresses as typed, and since when: a preview waits until the typing stops.
    typed: [(String, Option<Instant>); 2],
}

struct Dialog { serial: u64, window: u64, app: u64, ns_window: isize, user: u64, known: Option<Known>, boxes: Boxes, before: u64, tab: usize, form: Form, wrong: Option<&'static str>, choosing: bool }

static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static SERIAL: AtomicU64 = AtomicU64::new(1);
const INPUT: &str = "edit user dialog";
/// How long the typing has to rest before an address is loaded for the preview.
const REST: Duration = Duration::from_millis(900);

fn say(line: &str) { crate::log(&format!("edit user dialog: {line}")); }

// ------------------------------------------------------------------ the menus

/// "Edit User" in a user's menu, and in the menu of their profile's three dots.
pub(crate) fn lines(s: &MenuSubject) -> Option<(Place, Vec<Line>)> { if s.kind == MenuKind::User { on_profile(s.user_id?) } else { None } }
pub(crate) fn on_profile(user: u64) -> Option<(Place, Vec<Line>)> {
    if !users::on() || !crate::category_dialog::ready() { return None; }
    Some((Place::End, vec![Line::Rich(Rich { id: "vc-edit-user", label: "Edit User".into(), icon: Some(icons::PENCIL), act: Rc::new(move |window, app| open(user, window, app)) })]))
}

// ------------------------------------------------------------------ the form

impl Form {
    fn of(is: &Override, local: [Option<&'static str>; 2]) -> Form {
        let colour = |c: Option<u32>| c.map(hex).unwrap_or_default();
        let addresses = [is.avatar_url.clone(), is.banner_url.clone()];
        Form {
            texts: [is.username.clone(), colour(is.name_colour), addresses[0].clone(), addresses[1].clone(), colour(is.banner_colour), is.pronouns.clone()],
            flags: is.flags,
            tag: is.tag,
            files: Default::default(),
            local: local.map(|l| l.map(str::to_owned)),
            typed: addresses.map(|a| (a, None)),
        }
    }

    fn result(&self) -> Result<Override, &'static str> {
        let colour = |i: usize| match self.texts[i].trim() { "" => Ok(None), t => parse(t).map(Some).ok_or(BAD_COLOUR) };
        // A picture from a file comes before an address, which stays for when the file is taken out.
        let address = |i: usize| match self.texts[ADDRESS[i]].trim() { a if a.is_empty() || plugin::is_address(a) => Ok(a.to_string()), _ => Err(BAD_ADDRESS) };
        Ok(Override {
            username: self.texts[NAME].trim().into(), name_colour: colour(NAME_COLOUR)?,
            avatar_url: address(0)?, banner_url: address(1)?, banner_colour: colour(BANNER_COLOUR)?, pronouns: self.texts[PRONOUNS].trim().into(),
            tag: self.tag, flags: self.flags,
        })
    }

    fn has(&self, flag: u32) -> bool { self.flags & flag != 0 }

    /// Whether a switch can be flipped, and what it says then.
    fn can(&self, flag: u32) -> bool {
        match flag {
            PREFER_SERVER_NICKS => !self.has(DISABLE_NICKS),
            KEEP_SERVER_AVATAR => !self.has(DISABLE_SERVER_AVATARS) && !self.has(USE_DEFAULT_AVATAR),
            DISABLE_SERVER_AVATARS => !self.has(USE_DEFAULT_AVATAR),
            KEEP_SERVER_BANNER => !self.has(DISABLE_SERVER_BANNERS),
            OVERRIDE_ROLE_COLOR => parse(&self.texts[NAME_COLOUR]).is_some(),
            _ => true,
        }
    }

    /// The picture for the preview: the file's, else the address once the typing has stopped.
    fn preview(&self, i: usize) -> Option<String> {
        self.local[i].clone().or_else(|| Some(&self.typed[i]).filter(|t| t.1.is_none_or(|at| at.elapsed() >= REST) && plugin::is_address(t.0.trim())).map(|t| t.0.trim().to_string()))
    }
}

// ------------------------------------------------------------------ opening and closing

/// The boxes of an `NSWindow`, made once: a box is never freed.
unsafe fn boxes_of(ns_window: isize, window: u64, app: u64) -> Option<Boxes> {
    static KEPT: Mutex<Vec<(isize, Boxes)>> = Mutex::new(Vec::new());
    if let Some(b) = lock(&KEPT).iter().find(|k| k.0 == ns_window) { return Some(b.1); }
    let all: [ui::Entity; 7] = std::array::from_fn(|_| ui::new_input(app, window));
    let mut ids = [0; 7];
    for (id, input) in ids.iter_mut().zip(&all) { *id = word(ui::field_state(input, app)? + HANDLE).filter(|&i| i as u32 != 0)?; }
    let boxes = Boxes { inputs: std::array::from_fn(|i| all[i]), ids: std::array::from_fn(|i| ids[i]), nowhere: ids[6] };
    lock(&KEPT).push((ns_window, boxes));
    Some(boxes)
}

fn open(user: u64, window: u64, app: u64) {
    // Discord's cache isn't to be asked while it draws.
    std::thread::spawn(move || {
        let known = catch_unwind(|| users::look_up(user)).ok().flatten();
        from_queue(window, app, 0, Box::new(move || unsafe { begin(user, known, window, app) }));
    });
}

unsafe fn begin(user: u64, known: Option<Known>, window: u64, app: u64) {
    if !crate::category_dialog::ready() || !crate::question::knows(window, app) { return say("not opened: Vinny can't draw over this window"); }
    let ns_window = overlay::key_window_number();
    if ns_window == 0 { return say("not opened: no Discord window has the keyboard"); }
    let Some(boxes) = boxes_of(ns_window, window, app) else { return say("not opened: Discord's text boxes aren't as Vinny knows them") };
    let (is, local) = users::saved(user);
    let form = Form::of(&is, local);
    if !fill(&boxes, &form.texts, window, app) { return say("not opened: Discord's text boxes couldn't be filled"); }
    let before = word(window + FOCUSED).unwrap_or(0);
    *lock(&DIALOG) = Some(Dialog { serial: SERIAL.fetch_add(1, Ordering::Relaxed), window, app, ns_window, user, known, boxes, before, tab: 0, form, wrong: None, choosing: false });
    ACTIVE.store(true, Ordering::Relaxed);
    focus(boxes.ids[NAME], window, app);
    overlay::take_input(INPUT, false, taken);
    crate::question::redraw(window, app);
}

unsafe fn fill(boxes: &Boxes, texts: &[String; 6], window: u64, app: u64) -> bool {
    boxes.inputs.iter().zip(texts).all(|(input, text)| ui::set_field_text(input, app, window, text))
}

unsafe fn close(window: u64, app: u64) {
    let Some(d) = lock(&DIALOG).take_if(|d| d.window == window) else { return };
    ACTIVE.store(false, Ordering::Relaxed);
    stop_input(INPUT);
    let now = word(window + FOCUSED);
    if d.boxes.ids.iter().chain([&d.boxes.nowhere]).any(|&i| Some(i) == now) {
        focus(if d.before as u32 != 0 { d.before } else { d.boxes.nowhere }, window, app);
    }
}

/// With the dialog of `window`, if it is open.
fn with<R>(window: u64, f: impl FnOnce(&mut Dialog) -> R) -> Option<R> { lock(&DIALOG).as_mut().filter(|d| d.window == window).map(f) }

fn read_boxes(window: u64, app: u64) {
    let Some(boxes) = with(window, |d| (d.app == app).then_some(d.boxes)).flatten() else { return };
    // Read without the lock: these are Discord's functions.
    let texts = boxes.inputs.map(|i| unsafe { ui::field_text(&i, app) });
    let waits = with(window, |d| {
        let mut waits = false;
        for (i, typed) in d.form.typed.iter_mut().enumerate() {
            let new = &texts[ADDRESS[i]];
            if typed.0 != *new { *typed = (new.clone(), Some(Instant::now())); waits |= plugin::is_address(new.trim()); }
        }
        if d.form.texts != texts { d.wrong = None; }
        d.form.texts = texts;
        waits
    });
    if waits == Some(true) { crate::send_wait::on_main_after(REST + Duration::from_millis(50), Box::new(move || if draws_in(window) { redraw_soon(window, app) })); }
}

unsafe fn save(window: u64, app: u64) {
    read_boxes(window, app);
    let Some((user, form)) = with(window, |d| (d.user, d.form.clone())) else { return };
    let wrong = match form.result() {
        Ok(is) => {
            if users::save(user, is, form.files) { toast("User edits saved."); return close(window, app); }
            "The edits couldn't be saved."
        }
        Err(why) => why,
    };
    with(window, |d| d.wrong = Some(wrong));
}

/// "Reset All": the form only, until "Save".
unsafe fn reset(window: u64, app: u64) {
    let Some(boxes) = with(window, |d| {
        d.form = Form { files: [File::Gone, File::Gone], ..Form::default() };
        d.wrong = None;
        d.boxes
    }) else { return };
    fill(&boxes, &Default::default(), window, app);
}

/// Enter, Escape and Tab; the boxes have the rest.
fn taken(window: isize, input: Input) -> bool {
    let composing = overlay::composing();
    let Some((win, app, boxes, tab, free)) = lock(&DIALOG).as_ref().filter(|d| d.ns_window == window && window != 0)
        .map(|d| (d.window, d.app, d.boxes, d.tab, d.form.local[0].is_none())) else { return false };
    let Input::Key { key, repeat } = input else { return false };
    if crate::question::is_open_in(win) || composing { return false; }
    let work: Box<dyn FnOnce() + Send> = match key {
        Key::Enter | Key::Escape if repeat => return true,
        Key::Enter => Box::new(move || unsafe { save(win, app); crate::question::redraw(win, app) }),
        Key::Escape => Box::new(move || unsafe { close(win, app); crate::question::redraw(win, app) }),
        Key::Tab { .. } => Box::new(move || unsafe {
            let all = OF_TAB[tab];
            let now = all.iter().position(|&i| word(win + FOCUSED) == Some(boxes.ids[i]));
            // The avatar's address can't be typed in beside a file.
            let next = all.get(now.map_or(0, |n| (n + 1) % all.len())).filter(|_| tab != 1 || free);
            focus(next.map_or(boxes.nowhere, |&i| boxes.ids[i]), win, app);
            crate::question::redraw(win, app);
        }),
        // Drawn again once the box has had the key: colours and previews follow the text.
        _ => { redraw_soon(win, app); return false; }
    };
    from_queue(win, app, 0, work);
    true
}

// ------------------------------------------------------------------ files

/// macOS's own window for one file of the `kind`, a type identifier. `then` gets it on the main thread.
fn choose_file(kind: &'static str, then: impl Fn(Option<PathBuf>) + 'static) {
    // SAFETY: AppKit on the main thread; the panel lives until its handler has run, which macOS sees to.
    unsafe {
        let panel: Retained<AnyObject> = msg_send![class!(NSOpenPanel), openPanel];
        allow(&panel, kind);
        ask(panel, then);
    }
}

unsafe fn allow(panel: &AnyObject, kind: &str) {
    let kind: Option<Retained<AnyObject>> = msg_send![class!(UTType), typeWithIdentifier: &*NSString::from_str(kind)];
    let Some(kind) = kind else { return };
    let kinds: Retained<AnyObject> = msg_send![class!(NSArray), arrayWithObject: &*kind];
    let _: () = msg_send![panel, setAllowedContentTypes: &*kinds];
}

unsafe fn ask(panel: Retained<AnyObject>, then: impl Fn(Option<PathBuf>) + 'static) {
    let its = panel.clone();
    let done = RcBlock::new(move |answer: isize| {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let url: Option<Retained<AnyObject>> = msg_send![&*its, URL];
            let path: Option<Retained<NSString>> = url.and_then(|u| msg_send![&*u, path]);
            then(path.filter(|_| answer == 1).map(|p| p.to_string().into()));
        }));
    });
    let _: () = msg_send![&*panel, beginWithCompletionHandler: &*done];
}

/// A picture as Discord can show it, or what is wrong with it.
fn usable(bytes: Vec<u8>) -> Result<Vec<u8>, &'static str> {
    if let Some(why) = plugin::wrong(&bytes) { return Err(why); }
    // macOS reads AVIF; whether Discord does isn't known.
    let avif = plugin::kind_of(&bytes) == Some("image/avif");
    let read = crate::petpet::small_png(&bytes, if avif { 1024 } else { 1 }).ok_or(NOT_DECODED)?;
    Ok(if avif { read } else { bytes })
}

/// "Choose Image".
fn choose(window: u64, app: u64, i: usize) {
    let Some(serial) = with(window, |d| (!std::mem::replace(&mut d.choosing, true)).then_some(d.serial)).flatten() else { return };
    let ours = move |d: &&mut Dialog| d.serial == serial;
    choose_file("public.image", move |path| {
        if let Some(d) = lock(&DIALOG).as_mut().filter(ours) { d.choosing = false; }
        let Some(path) = path else { return };
        std::thread::spawn(move || {
            let read = || {
                // Its size first: a file of any size can be chosen.
                if std::fs::metadata(&path).map_err(|_| NOT_DECODED)?.len() > plugin::LARGEST as u64 { return Err(plugin::TOO_BIG); }
                usable(std::fs::read(&path).map_err(|_| NOT_DECODED)?)
            };
            let new = catch_unwind(AssertUnwindSafe(read)).unwrap_or(Err(NOT_DECODED));
            let address = new.as_ref().ok().and_then(|b| crate::preview_message::serve_for_now(b.clone()));
            if let Some(d) = lock(&DIALOG).as_mut().filter(ours) {
                match new {
                    Ok(bytes) => (d.form.files[i], d.form.local[i], d.wrong) = (File::New(bytes), address, None),
                    Err(why) => d.wrong = Some(why),
                }
            }
            redraw_soon(window, app);
        });
    });
}

/// "Import Images" and "Export Images" of the settings.
fn import() {
    choose_file("public.json", |path| {
        let Some(path) = path else { return };
        std::thread::spawn(move || {
            let read = || {
                let text = std::fs::read_to_string(&path).map_err(|_| "The backup can't be read.")?;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut all = plugin::read_backup(&name, &text)?;
                for picture in &mut all { picture.2 = usable(std::mem::take(&mut picture.2))?; }
                users::restore(all).ok_or("The images couldn't be saved.")
            };
            match catch_unwind(AssertUnwindSafe(read)).unwrap_or(Err("The backup can't be read.")) {
                Ok(n) => toast(&format!("Imported images for {n} user(s).")),
                Err(why) => toast(why),
            }
        });
    });
}

fn export() {
    // SAFETY: as in `choose_file`.
    unsafe {
        let panel: Retained<AnyObject> = msg_send![class!(NSSavePanel), savePanel];
        allow(&panel, "public.json");
        let _: () = msg_send![&*panel, setNameFieldStringValue: ns_string!(plugin::BACKUP_NAME)];
        ask(panel, |path| {
            let Some(path) = path else { return };
            std::thread::spawn(move || if std::fs::write(&path, users::backup()).is_err() { toast("The images couldn't be exported."); });
        });
    }
}

// ------------------------------------------------------------------ presses

const TAG: u64 = 0x4544_5553_0000_0000;
const CLOSE: u64 = TAG | 0x1_0000;
const AROUND: u64 = TAG | 0x2_0000;
const CARD: u64 = TAG | 0x3_0000;
/// Plus the tab's place.
const TAB: u64 = TAG | 0x4_0000;
/// Plus the flag.
const FLAG: u64 = TAG | 0x5_0000;
/// Plus 0 for the avatar, 1 for the banner.
const CHOOSE: u64 = TAG | 0x6_0000;
const NO_FILE: u64 = TAG | 0x7_0000;
/// Plus the box, and in the byte above it the colour's place, or [`NO_COLOUR`].
const COLOUR: u64 = TAG | 0x8_0000;
const NO_COLOUR: usize = 0xff;
/// Plus the tag's place.
const MESSAGE_TAG: u64 = TAG | 0x9_0000;
const RESET: u64 = TAG | 0xa_0000;
const SAVE: u64 = TAG | 0xb_0000;
const IMPORT: u64 = TAG | 0xc_0000;
const EXPORT: u64 = TAG | 0xd_0000;

pub(crate) fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// A press or a button, with gpui's window and app.
pub(crate) fn clicked(action: u64, window: u64, app: u64) {
    let done = catch_unwind(AssertUnwindSafe(|| unsafe {
        let i = (action & 0xffff) as usize;
        match action & !0xffff {
            IMPORT => return crate::send_wait::on_main(Box::new(import)),
            EXPORT => return crate::send_wait::on_main(Box::new(export)),
            CARD => return,
            CLOSE | AROUND => close(window, app),
            SAVE => save(window, app),
            RESET => reset(window, app),
            TAB if i < TITLES.len() => {
                read_boxes(window, app);
                let Some((boxes, taken)) = with(window, |d| { d.tab = i; (d.boxes, d.form.local.each_ref().map(Option::is_some)) }) else { return };
                let first = OF_TAB[i].iter().find(|&&b| !ADDRESS.iter().zip(taken).any(|(&a, t)| a == b && t));
                focus(first.map_or(boxes.nowhere, |&b| boxes.ids[b]), window, app);
            }
            FLAG => { with(window, |d| if d.form.can(i as u32) { d.form.flags ^= i as u32 & 0xff; }); }
            CHOOSE if i < 2 => return crate::send_wait::on_main(Box::new(move || choose(window, app, i))),
            NO_FILE if i < 2 => { with(window, |d| (d.form.files[i], d.form.local[i], d.wrong) = (File::Gone, None, None)); }
            COLOUR => {
                let (which, place) = (i & 0xff, i >> 8);
                if which != NAME_COLOUR && which != BANNER_COLOUR { return; }
                let Some(boxes) = with(window, |d| d.boxes) else { return };
                let text = if place == NO_COLOUR { String::new() } else { SWATCHES.get(place).map(|c| hex(*c)).unwrap_or_default() };
                ui::set_field_text(&boxes.inputs[which], app, window, &text);
            }
            MESSAGE_TAG => if let Some(tag) = Tag::ALL.get(i) { with(window, |d| d.form.tag = *tag); },
            _ => return,
        }
        crate::question::redraw(window, app);
    }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

// ------------------------------------------------------------------ drawing

/// Whether the root draw of `window` has the popup to draw.
pub(crate) fn draws_in(window: u64) -> bool { ACTIVE.load(Ordering::Relaxed) && lock(&DIALOG).as_ref().is_some_and(|d| d.window == window) }

const INSIDE: f32 = crate::question::WIDTH - 2.0 - 2.0 * crate::question::PADDING;

unsafe fn words(parent: &mut ui::Div, text: &str, width: f32, size: f32, colour: ui::Color) {
    let mut d = ui::div();
    ui::style(&mut d).width(width).text_size(size).text_color(colour);
    ui::add_text(&mut d, crate::settings_page::transient(text));
    ui::add_div(parent, d);
}

unsafe fn section(title: &'static str) -> ui::Div {
    let mut s = ui::column(8.0);
    ui::style(&mut s).width(INSIDE);
    crate::question::line(&mut s, title, |s| { s.medium().text_size(16.0); });
    s
}

/// A switch with its words. One that can't be flipped is pale.
unsafe fn flag(to: &mut ui::Div, form: &Form, flag: u32, id: &'static str, title: &str, about: &str) {
    use crate::question::ink;
    let can = form.can(flag);
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().space_between().width(INSIDE);
    if !can { ui::style(&mut row).opacity(0.5); }
    let mut said = ui::column(2.0);
    words(&mut said, title, INSIDE - 80.0, 15.0, ink());
    if !about.is_empty() { words(&mut said, about, INSIDE - 80.0, 13.0, ink()); }
    ui::add_div(&mut row, said);
    ui::add_div(&mut row, ui::switch(id, can && form.has(flag), FLAG | u64::from(flag)));
    ui::add_div(to, row);
}

/// A colour: its code, and colours to pick from.
unsafe fn colour(to: &mut ui::Div, form: &Form, boxes: &Boxes, which: usize, title: &'static str, id: &'static str) {
    const ROW: usize = 10;
    let now = parse(&form.texts[which]);
    let mut s = section(title);
    ui::add_field(&mut s, &boxes.inputs[which], "Default");
    for (r, colours) in SWATCHES.chunks(ROW).enumerate() {
        let mut row = ui::div();
        ui::style(&mut row).flex_row().center().space_between().width(INSIDE);
        for (i, c) in colours.iter().enumerate() {
            let mut one = swatch(COLOUR | ((r * ROW + i) << 8 | which) as u64, *c, 36.0, 24.0, (now == Some(*c)).then_some(14.0), ui::Color(0.0, 0.0, 0.0, 0.0));
            ui::style(&mut one).pointing_hand();
            ui::add_div(&mut row, one);
        }
        ui::add_div(&mut s, row);
    }
    if !form.texts[which].is_empty() { ui::add_button(&mut s, ui::secondary(ui::button(id, "Reset Colour", COLOUR | (NO_COLOUR << 8 | which) as u64))); }
    ui::add_div(to, s);
}

/// A picture: how it looks, a file for it, or its address.
unsafe fn picture(to: &mut ui::Div, form: &Form, boxes: &Boxes, which: Picture, known: Option<&Known>, user: u64, app: u64) {
    use crate::question::{ink, outline};
    let (i, title, size, placeholder) = match which { Picture::Avatar => (0, "Avatar Image", (80.0, 80.0), "Optional avatar URL"), Picture::Banner => (1, "Banner Image", (INSIDE, 120.0), "Optional banner URL") };
    let round = if i == 0 { 40.0 } else { 8.0 };
    let mut s = section(title);
    let default = i == 0 && form.has(USE_DEFAULT_AVATAR);
    let address = Some(()).filter(|_| !default).and_then(|_| form.preview(i)).or_else(|| (i == 0).then(|| match known.and_then(|k| k.avatar.as_ref()).filter(|_| !default) {
        Some(hash) => format!("https://cdn.discordapp.com/avatars/{user}/{hash}.webp?size=160"),
        None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
    }));
    let mut frame = ui::div();
    ui::style(&mut frame).size(size.0, size.1).radius(round).border(1.0, outline());
    if i == 1 && let Some(c) = parse(&form.texts[BANNER_COLOUR]) { ui::style(&mut frame).background(crate::category_dialog::colour(c)); }
    if let Some(a) = address { ui::add_picture_at(&mut frame, crate::translation_row::string(&a), size, (0.0, 0.0), round, app); }
    ui::add_div(&mut s, frame);
    if default { words(&mut s, "Using Discord's default avatar.", INSIDE, 14.0, ink()); }
    let mut buttons = ui::div();
    ui::style(&mut buttons).flex_row().center().gap(8.0);
    let ids = [("vinny-edit-avatar", "vinny-edit-avatar-gone"), ("vinny-edit-banner", "vinny-edit-banner-gone")][i];
    ui::add_button(&mut buttons, ui::button(ids.0, "Choose Image", CHOOSE | i as u64));
    if form.local[i].is_some() { ui::add_button(&mut buttons, ui::secondary(ui::button(ids.1, "Reset Image", NO_FILE | i as u64))); }
    ui::add_div(&mut s, buttons);
    // A file comes first: the address does nothing beside it, so it isn't shown.
    if form.local[i].is_none() { ui::add_field(&mut s, &boxes.inputs[ADDRESS[i]], placeholder); }
    ui::add_div(to, s);
}

/// Draws it over `screen`.
///
/// # Safety
/// From the root's draw of `window`, on Discord's UI thread.
pub(crate) unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) {
    use crate::question::{brand, ink, line, outline, scrim, surface, PADDING, WIDTH};
    // Reading them here also has gpui draw this again when what is typed changes.
    read_boxes(window, app);
    let Some((boxes, user, known, tab, wrong, form)) = with(window, |d| {
        // The pictures' bytes aren't needed to draw.
        let f = &d.form;
        (d.boxes, d.user, d.known.clone(), d.tab, d.wrong, Form { texts: f.texts.clone(), flags: f.flags, tag: f.tag, files: Default::default(), local: f.local.clone(), typed: f.typed.clone() })
    }) else { return };

    let mut shade = pressable(AROUND);
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim());
    let mut card = pressable(CARD);
    ui::style(&mut card).flex_column().width(WIDTH).padding(PADDING).gap(12.0).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());
    if ui::can_scroll() { ui::style(&mut card).max_height_fraction(1.0); }

    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().width(INSIDE).keep_size();
    let title = known.as_ref().map_or("Edit User".into(), |k| format!("Edit User {}", k.username));
    line(&mut top, crate::settings_page::transient(&title), |s| { s.bold().text_size(20.0); });
    let mut cross = pressable(CLOSE);
    ui::style(&mut cross).size(24.0, 24.0).flex_row().center().justify_center();
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);

    let mut tabs = ui::div();
    ui::style(&mut tabs).flex_row().center().gap(20.0).width(INSIDE).keep_size();
    for (i, title) in TITLES.iter().enumerate() {
        let mut one = pressable(TAB | i as u64);
        ui::style(&mut one).flex_column().gap(6.0).pointing_hand();
        line(&mut one, title, |s| { s.medium().text_size(15.0); });
        let mut under = ui::div();
        ui::style(&mut under).height(2.0).width_fraction(1.0);
        if i == tab { ui::style(&mut under).background(brand()); }
        ui::add_div(&mut one, under);
        ui::add_div(&mut tabs, one);
    }
    ui::add_div(&mut card, tabs);

    let mut body = ui::column(16.0);
    ui::style(&mut body).width(INSIDE);
    match tab {
        0 => {
            let mut s = section(TITLES[0]);
            ui::add_field(&mut s, &boxes.inputs[NAME], crate::settings_page::transient(known.as_ref().map_or("", |k| &k.display)));
            ui::add_div(&mut body, s);
            colour(&mut body, &form, &boxes, NAME_COLOUR, "Username Colour", "vinny-edit-name-colour");
            flag(&mut body, &form, OVERRIDE_ROLE_COLOR, "vinny-edit-role", "Override server role colours", "Use the custom username colour even when the user has a coloured role.");
            flag(&mut body, &form, DISABLE_NICKS, "vinny-edit-no-nick", "Hide server nicknames", "");
            flag(&mut body, &form, PREFER_SERVER_NICKS, "vinny-edit-nick", "Prefer server nicknames over the override", "");
        }
        1 => {
            picture(&mut body, &form, &boxes, Picture::Avatar, known.as_ref(), user, app);
            flag(&mut body, &form, USE_DEFAULT_AVATAR, "vinny-edit-default", "Use Discord\u{2019}s default avatar", "Show the default Discord avatar for this user in every server and DM.");
            flag(&mut body, &form, DISABLE_SERVER_AVATARS, "vinny-edit-no-avatar", "Hide server avatars", "");
            flag(&mut body, &form, KEEP_SERVER_AVATAR, "vinny-edit-server-avatar", "Prefer server avatars over the override", "");
        }
        2 => {
            picture(&mut body, &form, &boxes, Picture::Banner, None, user, app);
            colour(&mut body, &form, &boxes, BANNER_COLOUR, "Banner Colour", "vinny-edit-banner-colour");
            flag(&mut body, &form, DISABLE_SERVER_BANNERS, "vinny-edit-no-banner", "Hide server banners", "");
            flag(&mut body, &form, KEEP_SERVER_BANNER, "vinny-edit-server-banner", "Prefer server banners over the override", "");
        }
        _ => {
            let mut s = section("Pronouns");
            ui::add_field(&mut s, &boxes.inputs[PRONOUNS], "Enter pronouns");
            ui::add_div(&mut body, s);
            let mut s = section("Message Tag");
            let mut row = ui::div();
            ui::style(&mut row).flex_row().flex_wrap().gap(8.0).width(INSIDE);
            for (i, tag) in Tag::ALL.iter().enumerate() {
                let mut one = pressable(MESSAGE_TAG | i as u64);
                ui::style(&mut one).padding_sides(8.0, 14.0).radius(8.0).border(1.0, if *tag == form.tag { brand() } else { outline() }).pointing_hand();
                line(&mut one, tag.label(), |s| { s.text_size(14.0); });
                ui::add_div(&mut row, one);
            }
            ui::add_div(&mut s, row);
            ui::add_div(&mut body, s);
        }
    }
    const NAMES: [&str; 4] = ["vinny-edit-user-0", "vinny-edit-user-1", "vinny-edit-user-2", "vinny-edit-user-3"];
    ui::add_div(&mut card, if ui::can_scroll() { ui::scrolling(NAMES[tab], body, 0.0) } else { body });
    if let Some(why) = wrong { words(&mut card, why, INSIDE, 14.0, ui::Color(0.0, 0.8, 0.65, 1.0)); }

    let mut foot = ui::div();
    ui::style(&mut foot).flex_row().center().space_between().width(INSIDE).keep_size();
    ui::add_button(&mut foot, ui::danger(ui::button("vinny-edit-reset", "Reset All", RESET)));
    let mut around = ui::column(0.0);
    ui::style(&mut around).radius(9.0).background(brand());
    ui::add_button(&mut around, ui::button("vinny-edit-save", "Save", SAVE));
    ui::add_div(&mut foot, around);
    ui::add_div(&mut card, foot);

    ui::add_div(&mut shade, card);
    ui::add_div(screen, shade);
}

/// The backup, in the plugin's settings.
///
/// # Safety
/// From a draw, on Discord's UI thread.
pub(crate) unsafe fn settings_block() -> ui::Div {
    let mut block = ui::column(8.0);
    ui::style(&mut block).width_fraction(1.0);
    let mut about = ui::div();
    ui::style(&mut about).width_fraction(1.0).text_size(14.0);
    ui::add_text(&mut about, "Back up local avatars and banners. Import replaces matching images by user ID.");
    ui::add_div(&mut block, about);
    let mut row = ui::div();
    ui::style(&mut row).flex_row().center().gap(8.0);
    ui::add_button(&mut row, ui::button("vinny-edit-import", "Import Images", IMPORT));
    ui::add_button(&mut row, ui::secondary(ui::button("vinny-edit-export", "Export Images", EXPORT)));
    ui::add_div(&mut block, row);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_gives_back_what_is_saved() {
        let is = Override { username: "New".into(), name_colour: Some(0x00ff10), avatar_url: "https://a.b/c.png".into(), pronouns: "a/b".into(), flags: DISABLE_NICKS, tag: Tag::App, ..Default::default() };
        let mut form = Form::of(&is, [None, Some("http://127.0.0.1:1/x")]);
        assert_eq!(form.result(), Ok(is));
        assert_eq!(form.preview(0).as_deref(), Some("https://a.b/c.png"));
        assert_eq!(form.preview(1).as_deref(), Some("http://127.0.0.1:1/x"));
        form.typed[0] = ("https://a.b/other.png".into(), Some(Instant::now()));
        assert_eq!(form.preview(0), None, "not while it is typed");
        form.texts[ADDRESS[0]] = "a.b/c.png".into();
        assert_eq!(form.result(), Err(BAD_ADDRESS));
        form.texts[ADDRESS[0]] = " ".into();
        form.texts[BANNER_COLOUR] = "#12".into();
        assert_eq!(form.result(), Err(BAD_COLOUR));
        assert_eq!(Form::default().result(), Ok(Override::default()));
    }

    #[test]
    fn switches_that_do_nothing_cant_be_flipped() {
        let f = |flags| Form { flags, ..Form::default() };
        assert!(f(0).can(PREFER_SERVER_NICKS) && !f(DISABLE_NICKS).can(PREFER_SERVER_NICKS));
        assert!(!f(USE_DEFAULT_AVATAR).can(DISABLE_SERVER_AVATARS) && !f(USE_DEFAULT_AVATAR).can(KEEP_SERVER_AVATAR));
        assert!(!f(DISABLE_SERVER_BANNERS).can(KEEP_SERVER_BANNER) && !f(0).can(OVERRIDE_ROLE_COLOR));
    }

    #[test]
    fn presses_are_its_own() {
        for a in [CLOSE, FLAG | 128, COLOUR | 0xff04, EXPORT] {
            assert!(owns(a) && !crate::tag_dialog::owns(a) && !crate::category_dialog::owns(a) && !crate::question::owns(a) && !crate::expression_dialog::owns(a) && !crate::review_dialog::owns(a));
        }
        assert_eq!(usable(plugin::plain(5)), Ok(plugin::plain(5)));
        assert_eq!(usable(b"GIF89a nothing".to_vec()), Err(NOT_DECODED));
    }
}
