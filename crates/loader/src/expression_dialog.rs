//! ExpressionManager's popup: clone an emoji or sticker into one of your servers (a name and the
//! list of servers), change its name, or delete it. Drawn as `tag_dialog.rs` is, over the window by
//! the root's draw, with Discord's own text boxes and the keys of `category_dialog.rs`.
//!
//! Every request goes out on one press, once; nothing is tried again. Discord's words are shown
//! when it refuses.

#![allow(unsafe_op_in_unsafe_fn)]

use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use vinny::core::HttpMethod;
use vinny::plugins::expression_manager::{self as plugin, Kind};

use crate::category_dialog::{focus, FOCUSED, HANDLE};
use crate::expression_manager::{all, candidates, say, toast, Server, Sticker};
use crate::expression_requests::{self as requests, Reply};
use crate::overlay::{self, from_queue, lock, pressable, redraw_soon, stop_input, word, Input, Key};
use crate::translation_row::string;
use crate::ui;

/// What to do, and with which. No `Debug`: it has names.
#[derive(Clone)]
pub(crate) enum What {
    /// `message`: where it was clicked, if in one (its channel and id), to find its name.
    CloneEmoji { id: u64, name: Option<String>, message: Option<(Option<u64>, u64)> },
    CloneSticker { id: u64, gif: bool },
    /// The picture at this address, made an emoji.
    Upload(String),
    EditEmoji { id: u64, server: u64, name: String },
    EditSticker(Sticker),
    Delete { kind: Kind, id: u64, gif: bool, server: u64, name: String },
}

impl What {
    fn kind(&self) -> Kind {
        match self { What::CloneSticker { .. } | What::EditSticker(_) => Kind::Sticker, What::Delete { kind, .. } => *kind, _ => Kind::Emoji }
    }
    fn clones(&self) -> bool { matches!(self, What::CloneEmoji { .. } | What::CloneSticker { .. } | What::Upload(_)) }
    /// How many text boxes it has.
    fn boxes(&self) -> usize { match self { What::EditSticker(_) => 2, What::Delete { .. } => 0, _ => 1 } }
    /// The small picture beside the title.
    fn picture(&self) -> String {
        match self {
            What::CloneEmoji { id, .. } | What::EditEmoji { id, .. } | What::Delete { kind: Kind::Emoji, id, .. } => format!("https://cdn.discordapp.com/emojis/{id}.webp?size=48&animated=true"),
            What::CloneSticker { id, gif } => plugin::sticker_link(*id, *gif, 128),
            What::EditSticker(s) => plugin::sticker_link(s.id, s.format == 4, 128),
            What::Delete { id, gif, .. } => plugin::sticker_link(*id, *gif, 128),
            What::Upload(address) => address.clone(),
        }
    }
}

/// What is cloned, once it is here.
struct Loaded { name: String, description: String, tags: String, file: Vec<u8>, mime: &'static str, animated: bool, servers: Vec<Server> }

#[derive(Clone, Copy)]
struct Boxes { inputs: [ui::Entity; 2], ids: [u64; 2], nowhere: (ui::Entity, u64) }

/// `state`: what is cloned, or why it can't be; None while it loads. `busy`: a request is out.
/// `drawn`: it has covered the window. `pressed` and `picker`: that, and when, Vinny's click that closes the picker behind went out ([`close_picker`]).
struct Dialog { serial: u64, window: u64, app: u64, ns_window: isize, me: u64, boxes: Boxes, what: What, title: String, name: String, description: String, state: Option<Result<Loaded, String>>, busy: bool, before: u64, drawn: bool, pressed: bool, picker: Option<Instant> }

static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static SERIAL: AtomicU64 = AtomicU64::new(0);
const NAME: &str = "expression dialog";

/// The boxes of an `NSWindow`, made once: a box is never freed.
unsafe fn boxes_of(ns_window: isize, window: u64, app: u64) -> Option<Boxes> {
    static KEPT: Mutex<Vec<(isize, Boxes)>> = Mutex::new(Vec::new());
    if let Some(b) = lock(&KEPT).iter().find(|k| k.0 == ns_window) { return Some(b.1); }
    let inputs: [ui::Entity; 3] = std::array::from_fn(|_| ui::new_input(app, window));
    let mut ids = [0; 3];
    for (id, input) in ids.iter_mut().zip(&inputs) { *id = word(ui::field_state(input, app)? + HANDLE).filter(|&i| i as u32 != 0)?; }
    let boxes = Boxes { inputs: [inputs[0], inputs[1]], ids: [ids[0], ids[1]], nowhere: (inputs[2], ids[2]) };
    lock(&KEPT).push((ns_window, boxes));
    Some(boxes)
}

/// Opens the popup for the account `me`; `picker`: from the menu of a picker, which is closed. From any thread.
pub(crate) fn open(window: u64, app: u64, picker: bool, me: u64, what: What) {
    from_queue(window, app, 0, Box::new(move || unsafe { begin(window, app, picker, me, what) }));
}

unsafe fn begin(window: u64, app: u64, picker: bool, me: u64, what: What) {
    if !crate::category_dialog::ready() || !crate::question::knows(window, app) { return say("not opened: Vinny can't draw over this window"); }
    let ns_window = overlay::key_window_number();
    if ns_window == 0 { return say("not opened: no Discord window has the keyboard"); }
    let Some(boxes) = boxes_of(ns_window, window, app) else { return say("not opened: Discord's text boxes aren't as Vinny knows them") };
    let (title, name, description) = match &what {
        What::CloneEmoji { name, .. } => { let n = name.clone().unwrap_or_default(); (format!("Clone {}", if n.is_empty() { "Emoji" } else { &n }), n, String::new()) }
        What::CloneSticker { .. } => ("Clone Sticker".into(), String::new(), String::new()),
        What::Upload(address) => ("Upload as Emoji".into(), plugin::name_of_file(address), String::new()),
        What::EditEmoji { name, .. } => ("Edit Emoji".into(), name.clone(), String::new()),
        What::EditSticker(s) => ("Edit Sticker".into(), s.name.clone(), s.description.clone()),
        What::Delete { name, .. } => (format!("Delete {name}"), name.clone(), String::new()),
    };
    if !(ui::set_field_text(&boxes.inputs[0], app, window, &name) && ui::set_field_text(&boxes.inputs[1], app, window, &description)) {
        return say("not opened: Discord's text boxes couldn't be filled");
    }
    let before = word(window + FOCUSED).unwrap_or(0);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed) + 1;
    let (typed, clones) = (what.boxes() > 0, what.clones());
    if clones {
        let what = what.clone();
        std::thread::spawn(move || {
            let loaded = catch_unwind(AssertUnwindSafe(|| load(&what, me))).unwrap_or_else(|_| Err("Something went wrong".into()));
            from_queue(window, app, 0, Box::new(move || unsafe { came(serial, loaded) }));
        });
    }
    *lock(&DIALOG) = Some(Dialog { serial, window, app, ns_window, me, boxes, what, title, name, description, state: None, busy: false, before, drawn: false, pressed: false, picker: None });
    ACTIVE.store(true, Ordering::Relaxed);
    // Without a box the keys must still not reach the chat behind it.
    focus(if typed { boxes.ids[0] } else { boxes.nowhere.1 }, window, app);
    overlay::take_input(NAME, false, taken);
    crate::question::redraw(window, app);
    if picker { close_picker(serial, window, app); }
}

/// Discord draws an open picker over the popup, and takes the first press outside the picker only
/// to close it. So Vinny makes that press, once the popup covers the window: at the left, where
/// the popup's shade is, so nothing behind can get it. Discord then gives the keyboard to the
/// message box, a few frames later: the popup takes it back.
fn close_picker(serial: u64, window: u64, app: u64) {
    std::thread::spawn(move || for wait in [60, 60, 60, 100, 200, 300] {
        std::thread::sleep(Duration::from_millis(wait));
        from_queue(window, app, 0, Box::new(move || {
            let mut open = lock(&DIALOG);
            let Some(d) = open.as_mut().filter(|d| d.serial == serial) else { return };
            // Before the popup is there, the press would reach the server list.
            if !d.drawn { return; }
            if !d.pressed {
                (d.pressed, d.picker) = (true, Some(Instant::now()));
                let number = d.ns_window;
                drop(open);
                if let Some((_, height)) = overlay::window_size(number) { overlay::post_click(number, (24.0, height / 2.0)); }
                return;
            }
            let ours = if d.what.boxes() > 0 { d.boxes.ids[0] } else { d.boxes.nowhere.1 };
            let Some(now) = word(window + FOCUSED) else { return };
            if d.boxes.ids.contains(&now) || now == d.boxes.nowhere.1 { return; }
            // What Discord chose now, not the picker's box, gets it back at the end.
            d.before = now;
            drop(open);
            // SAFETY: on Discord's UI thread, outside any draw; the window is alive.
            unsafe { focus(ours, window, app); crate::question::redraw(window, app); }
        }));
    });
}

/// Whether a press beside the popup is [`close_picker`]'s own, which arrives here if no picker took it.
fn is_own_press(sent: &mut Option<Instant>) -> bool { sent.take().is_some_and(|at| at.elapsed() < Duration::from_millis(400)) }

/// What is cloned has come, or not.
unsafe fn came(serial: u64, loaded: Result<Loaded, String>) {
    let mut open = lock(&DIALOG);
    let Some(d) = open.as_mut().filter(|d| d.serial == serial) else { return };
    // A name typed meanwhile stays.
    let name = loaded.as_ref().ok().map(|l| l.name.clone()).filter(|n| d.name.is_empty() && !n.is_empty());
    if let Some(n) = &name { (d.title, d.name) = (format!("Clone {n}"), n.clone()); }
    d.state = Some(loaded);
    let (window, app, input) = (d.window, d.app, d.boxes.inputs[0]);
    drop(open);
    if let Some(n) = name { ui::set_field_text(&input, app, window, &n); }
    crate::question::redraw(window, app);
}

unsafe fn close(window: u64, app: u64) {
    let Some(d) = lock(&DIALOG).take_if(|d| d.window == window) else { return };
    ACTIVE.store(false, Ordering::Relaxed);
    stop_input(NAME);
    let now = word(window + FOCUSED);
    if d.boxes.ids.iter().chain([&d.boxes.nowhere.1]).any(|&i| Some(i) == now) {
        focus(if d.before as u32 != 0 { d.before } else { d.boxes.nowhere.1 }, window, app);
    }
}

/// The plugin was turned off. From any thread.
pub(crate) fn close_all() {
    let open = lock(&DIALOG).as_ref().map(|d| (d.window, d.app));
    if let Some((window, app)) = open { from_queue(window, app, 0, Box::new(move || unsafe { close(window, app); crate::question::redraw(window, app) })); }
}

// ------------------------------------------------------------------ loading

/// A file of Discord's, up to `most` bytes: more is `Ok(None)`.
fn fetch(address: &str, most: usize) -> Result<Option<Vec<u8>>, String> {
    let failed = || "The picture couldn't be loaded.".to_string();
    let agent = ureq::AgentBuilder::new().https_only(true).redirects(0).timeout(Duration::from_secs(30)).build();
    let reply = agent.get(address).call().map_err(|_| failed())?;
    if reply.status() != 200 { return Err(failed()); }
    let mut file = Vec::new();
    reply.into_reader().take(most as u64 + 1).read_to_end(&mut file).map_err(|_| failed())?;
    Ok((file.len() <= most).then_some(file))
}

/// The first of `addresses` that isn't too large.
fn fetch_first(addresses: &[String], most: usize) -> Result<Vec<u8>, String> {
    for a in addresses { if let Some(file) = fetch(a, most)? { return Ok(file); } }
    Err("The picture is too large.".into())
}

/// Waits for one request's reply. On a thread of Vinny's own.
fn ask(me: u64, path: String) -> Option<String> {
    let (tell, told) = mpsc::channel::<Reply>();
    crate::send_wait::on_main(Box::new(move || {
        // SAFETY: on the main queue.
        if let Err(why) = unsafe { requests::send(me, HttpMethod::Get, path, &[], Box::new(move |r| { let _ = tell.send(r); })) } { say(&format!("nothing is asked: {why}")); }
    }));
    told.recv_timeout(Duration::from_secs(20)).ok()?.ok()
}

/// A sticker as Discord has it, else as its server says.
fn find_sticker(id: u64, me: u64) -> Option<Sticker> {
    if let Some(s) = all(me).and_then(|a| a.stickers.into_iter().find(|s| s.id == id)) { return Some(s); }
    let j: serde_json::Value = serde_json::from_str(&ask(me, format!("/stickers/{id}"))?).ok()?;
    let text = |key: &str| j[key].as_str().unwrap_or_default().to_string();
    Some(Sticker { id, server: 0, name: text("name"), description: text("description"), tags: text("tags"), format: j["format_type"].as_u64().unwrap_or(0) as u8 })
}

/// An emoji's name: Discord's, else that in the message it was clicked in.
fn name_of(id: u64, me: u64, message: Option<(Option<u64>, u64)>) -> Option<String> {
    if let Some(e) = all(me).and_then(|a| a.emoji.into_iter().find(|e| e.id == id)) { return Some(plugin::plain(&e.name).into()); }
    let (channel, message) = message?;
    let j: serde_json::Value = serde_json::from_str(&crate::message_text::json(Some(me), channel, message)?).ok()?;
    let is = |v: &serde_json::Value| v.as_str().map_or(v.as_u64(), |t| t.parse().ok()) == Some(id);
    if let Some(r) = j["reactions"].as_array().and_then(|l| l.iter().find(|r| is(&r["emoji"]["id"]))) && let Some(n) = r["emoji"]["name"].as_str() { return Some(plugin::plain(n).into()); }
    let texts = std::iter::once(&j["content"]).chain(j["message_snapshots"].as_array().into_iter().flatten().map(|s| &s["message"]["content"]));
    texts.filter_map(|t| t.as_str()).find_map(|t| plugin::name_in(t, id))
}

fn load(what: &What, me: u64) -> Result<Loaded, String> {
    let kind = what.kind();
    let (name, description, tags, file) = match what {
        What::CloneEmoji { id, name, message } => {
            let name = name.clone().or_else(|| name_of(*id, me, *message)).unwrap_or("emoji".into());
            (name, String::new(), String::new(), fetch_first(&kind.addresses(*id, false), kind.most())?)
        }
        What::CloneSticker { id, gif } => {
            let s = find_sticker(*id, me);
            if s.as_ref().is_some_and(|s| s.format == 3) { return Err("Discord's own animated stickers can't be cloned.".into()); }
            let gif = s.as_ref().map_or(*gif, |s| s.format == 4);
            let file = fetch_first(&kind.addresses(*id, gif), kind.most())?;
            let s = s.unwrap_or(Sticker { id: *id, server: 0, name: "sticker".into(), description: String::new(), tags: String::new(), format: 0 });
            // Discord wants one; Vencord's.
            (s.name, s.description, if s.tags.is_empty() { "\u{1f47b}".into() } else { s.tags }, file)
        }
        What::Upload(address) => {
            // As large as a file in a message can be.
            let mut file = fetch(address, 500 << 20)?.ok_or("The picture is too large.")?;
            if file.len() > kind.most() || plugin::picture(&file).is_none() {
                file = crate::petpet::small_png(&file, 128).ok_or("Discord doesn't take this kind of picture.")?;
            }
            (plugin::name_of_file(address), String::new(), String::new(), file)
        }
        _ => return Err(String::new()),
    };
    let (mime, animated) = plugin::picture(&file).ok_or("Discord doesn't take this kind of picture.")?;
    let servers = candidates(kind, animated, me).ok_or("Your servers couldn't be read.")?;
    Ok(Loaded { name, description, tags, file, mime, animated, servers })
}

// ------------------------------------------------------------------ doing it

fn read_boxes(window: u64, app: u64) {
    let Some(boxes) = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app).map(|d| d.boxes) else { return };
    // Read without the lock: these are Discord's functions.
    let [name, description] = unsafe { boxes.inputs.map(|i| ui::field_text(&i, app)) };
    if let Some(d) = lock(&DIALOG).as_mut().filter(|d| d.window == window) { (d.name, d.description) = (name, description); }
}

/// Clones into the `i`th server of the list.
unsafe fn clone_into(i: usize, window: u64, app: u64) {
    read_boxes(window, app);
    let mut open = lock(&DIALOG);
    let Some(d) = open.as_mut().filter(|d| d.window == window && !d.busy) else { return };
    let kind = d.what.kind();
    if kind.name_error(&d.name).is_some() { return; }
    let Some(Ok(l)) = &d.state else { return };
    let Some(server) = l.servers.get(i) else { return };
    let (serial, me, name, to, there, animated) = (d.serial, d.me, d.name.clone(), server.id, server.name.clone(), l.animated);
    let then = Box::new(move |reply: Reply| {
        say(if reply.is_ok() { "cloned one" } else { "Discord didn't take a clone" });
        toast(match &reply { Ok(_) => plugin::cloned(&name, &there), Err(why) => plugin::not_cloned(why) });
        refresh(serial, kind, animated, me, window, app);
    });
    d.busy = true;
    let sent = match kind {
        Kind::Emoji => {
            let fields = [("name", d.name.clone()), ("image", format!("data:{};base64,{}", l.mime, vinny::util::base64(&l.file)))];
            drop(open);
            requests::send(me, HttpMethod::Post, format!("/guilds/{to}/emojis"), &fields, then)
        }
        Kind::Sticker => {
            let sticker = requests::Sticker { name: d.name.clone(), description: l.description.clone(), tags: l.tags.clone(), file: l.file.clone(), file_name: if l.mime == "image/gif" { "sticker.gif" } else { "sticker.png" }, mime: l.mime };
            drop(open);
            requests::upload(me, to, &sticker, then)
        }
    };
    if let Err(why) = sent { not_sent(serial, why); toast(plugin::not_cloned(why)); }
}

fn not_sent(serial: u64, why: &str) {
    say(&format!("nothing is sent: {why}"));
    if let Some(d) = lock(&DIALOG).as_mut().filter(|d| d.serial == serial) { d.busy = false; }
}

/// The servers with room again, once Discord's cache has heard of the new one.
fn refresh(serial: u64, kind: Kind, animated: bool, me: u64, window: u64, app: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        let servers = catch_unwind(|| candidates(kind, animated, me)).ok().flatten();
        if let Some(d) = lock(&DIALOG).as_mut().filter(|d| d.serial == serial) {
            d.busy = false;
            if let (Some(s), Some(Ok(l))) = (servers, &mut d.state) { l.servers = s; }
        }
        redraw_soon(window, app);
    });
}

/// "Save" or "Delete".
unsafe fn confirm(window: u64, app: u64) {
    read_boxes(window, app);
    let mut open = lock(&DIALOG);
    let Some(d) = open.as_mut().filter(|d| d.window == window && !d.busy && !d.what.clones()) else { return };
    let (kind, name) = (d.what.kind(), d.name.clone());
    let delete = matches!(d.what, What::Delete { .. });
    if !delete && kind.name_error(&name).is_some() { return; }
    let (method, path, fields) = match &d.what {
        What::EditEmoji { id, server, .. } => (HttpMethod::Patch, format!("/guilds/{server}/emojis/{id}"), vec![("name", name)]),
        What::EditSticker(s) => (HttpMethod::Patch, format!("/guilds/{}/stickers/{}", s.server, s.id), vec![("name", name), ("description", d.description.clone())]),
        What::Delete { id, server, .. } => (HttpMethod::Delete, format!("/guilds/{server}/{}/{id}", if kind == Kind::Emoji { "emojis" } else { "stickers" }), vec![]),
        _ => return,
    };
    let (serial, me) = (d.serial, d.me);
    d.busy = true;
    drop(open);
    let then = Box::new(move |reply: Reply| {
        say(match (&reply, delete) { (Ok(_), true) => "deleted one", (Ok(_), false) => "edited one", _ => "Discord refused" });
        match &reply {
            _ if delete => toast(plugin::deleted(kind, reply.is_ok())),
            Ok(_) => {}
            Err(why) => toast(format!("Failed to edit: {}", if why.is_empty() { "Something went wrong" } else { why })),
        }
        let done = reply.is_ok() || delete;
        from_queue(window, app, 0, Box::new(move || {
            let mut open = lock(&DIALOG);
            let Some(d) = open.as_mut().filter(|d| d.serial == serial) else { return };
            d.busy = false;
            drop(open);
            unsafe { if done { close(window, app); } crate::question::redraw(window, app); }
        }));
    });
    if let Err(why) = requests::send(me, method, path, &fields, then) { not_sent(serial, why); toast(why.into()); }
}

/// Enter, Escape and Tab; the boxes have the rest.
fn taken(window: isize, input: Input) -> bool {
    let composing = overlay::composing();
    let Some((win, app, ids, boxes)) = lock(&DIALOG).as_ref().filter(|d| d.ns_window == window && window != 0).map(|d| (d.window, d.app, d.boxes.ids, d.what.boxes())) else { return false };
    let Input::Key { key, repeat } = input else { return false };
    if crate::question::is_open_in(win) || composing { return false; }
    let work: Box<dyn FnOnce() + Send> = match key {
        Key::Enter | Key::Escape if repeat => return true,
        Key::Enter => Box::new(move || unsafe { confirm(win, app); crate::question::redraw(win, app) }),
        Key::Escape => Box::new(move || unsafe { close(win, app); crate::question::redraw(win, app) }),
        Key::Tab { .. } => Box::new(move || unsafe {
            if boxes > 0 { focus(ids[if boxes == 2 && word(win + FOCUSED) == Some(ids[0]) { 1 } else { 0 }], win, app); }
            crate::question::redraw(win, app);
        }),
        _ if boxes == 0 => return true,
        // Drawn again once the box has had the key: what is wrong with the name follows it.
        _ => { redraw_soon(win, app); return false; }
    };
    from_queue(win, app, 0, work);
    true
}

// ------------------------------------------------------------------ presses

const TAG: u64 = 0x4558_504d_0000_0000;
const CLOSE: u64 = TAG | 0x1_0000;
const AROUND: u64 = TAG | 0x2_0000;
const CARD: u64 = TAG | 0x3_0000;
const CONFIRM: u64 = TAG | 0x4_0000;
/// Plus the server's place in the list.
const SERVER: u64 = TAG | 0x5_0000;

pub(crate) fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// A press or a button, with gpui's window and app.
pub(crate) fn clicked(action: u64, window: u64, app: u64) {
    let done = catch_unwind(AssertUnwindSafe(|| unsafe {
        match action & !0xffff {
            AROUND if lock(&DIALOG).as_mut().is_some_and(|d| is_own_press(&mut d.picker)) => return,
            CLOSE | AROUND => close(window, app),
            CONFIRM => confirm(window, app),
            SERVER => clone_into((action & 0xffff) as usize, window, app),
            _ => return,
        }
        crate::question::redraw(window, app);
    }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

// ------------------------------------------------------------------ drawing

/// Whether the root draw of `window` has the popup to draw.
pub(crate) fn draws_in(window: u64) -> bool { ACTIVE.load(Ordering::Relaxed) && lock(&DIALOG).as_ref().is_some_and(|d| d.window == window) }

/// A line of text that wraps.
unsafe fn words(parent: &mut ui::Div, text: &str, width: f32, size: f32, colour: ui::Color) {
    let mut d = ui::div();
    ui::style(&mut d).width(width).text_size(size).text_color(colour);
    ui::add_text(&mut d, crate::settings_page::transient(text));
    ui::add_div(parent, d);
}

const ICON: f32 = 32.0;
const ROW: f32 = 44.0;
/// How many servers are seen at once.
const SEEN: usize = 6;

/// A server of the list, as its picture (or its letters) and its name.
unsafe fn server_row(i: usize, name: &str, icon: Option<&str>, id: u64, busy: bool, app: u64) -> ui::Div {
    use crate::question::{ink, outline};
    let mut row = pressable(SERVER | i as u64);
    ui::style(&mut row).flex_row().center().gap(12.0).width_fraction(1.0).height(ROW).padding_sides(6.0, 8.0).radius(8.0);
    if busy { ui::style(&mut row).opacity(0.5); } else { ui::style(&mut row).pointing_hand(); }
    let mut picture = ui::div();
    ui::style(&mut picture).size(ICON, ICON).keep_size().flex_row().center().justify_center().radius(ICON / 2.0);
    match icon {
        Some(hash) => ui::add_round_picture(&mut picture, string(&format!("https://cdn.discordapp.com/icons/{id}/{hash}.webp?size=64")), ICON, 0.0, app),
        None => {
            ui::style(&mut picture).border(1.0, outline()).text_size(12.0).text_color(ink());
            ui::add_text(&mut picture, crate::settings_page::transient(&crate::server_info::acronym(name).chars().take(4).collect::<String>()));
        }
    }
    ui::add_div(&mut row, picture);
    let mut text = ui::div();
    ui::style(&mut text).text_size(14.0).text_color(ink());
    ui::add_text(&mut text, crate::settings_page::transient(name));
    ui::add_div(&mut row, text);
    row
}

/// Draws it over `screen`.
///
/// # Safety
/// From the root's draw of `window`, on Discord's UI thread.
pub(crate) unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) {
    use crate::question::{brand, ink, line, outline, scrim, surface, PADDING, WIDTH};
    // Reading them here also has gpui draw this again when what is typed changes.
    read_boxes(window, app);
    type Rows = Vec<(String, Option<String>, u64)>;
    struct Now { boxes: Boxes, what: What, title: String, name: String, busy: bool, state: Option<Result<Rows, String>> }
    let now = lock(&DIALOG).as_ref().filter(|d| d.window == window && d.app == app).map(|d| Now {
        boxes: d.boxes, what: d.what.clone(), title: d.title.clone(), name: d.name.clone(), busy: d.busy,
        state: d.state.as_ref().map(|s| s.as_ref().map(|l| l.servers.iter().map(|s| (s.name.clone(), s.icon.clone(), s.id)).collect()).map_err(Clone::clone)),
    });
    let Some(Now { boxes, what, title, name, busy, state }) = now else { return };
    if let Some(d) = lock(&DIALOG).as_mut() { d.drawn = true; }
    let kind = what.kind();
    let inside = WIDTH - 2.0 - 2.0 * PADDING;
    let red = ui::Color(0.0, 0.8, 0.65, 1.0);

    let mut shade = pressable(AROUND);
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim());
    let mut card = pressable(CARD);
    ui::style(&mut card).flex_column().width(WIDTH).padding(PADDING).gap(12.0).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());

    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().width(inside);
    let mut head = ui::div();
    ui::style(&mut head).flex_row().center().gap(8.0);
    let mut picture = ui::div();
    ui::style(&mut picture).size(24.0, 24.0).keep_size();
    ui::add_picture(&mut picture, string(&what.picture()), 24.0, 0.0, 0.0, app);
    ui::add_div(&mut head, picture);
    let mut heading = ui::div();
    ui::style(&mut heading).bold().text_size(20.0);
    ui::add_text(&mut heading, crate::settings_page::transient(&title));
    ui::add_div(&mut head, heading);
    ui::add_div(&mut top, head);
    let mut cross = pressable(CLOSE);
    ui::style(&mut cross).size(24.0, 24.0).keep_size().flex_row().center().justify_center();
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);

    let error = kind.name_error(&name);
    let deletes = matches!(what, What::Delete { .. });
    if deletes { words(&mut card, plugin::delete_question(kind), inside, 14.0, ink()); }
    let titles: &[(&str, &str)] = match &what {
        What::Delete { .. } => &[],
        What::EditSticker(_) => &[("Name", "Name"), ("Description", "Description")],
        What::EditEmoji { .. } => &[("Name", "Name")],
        _ => &[("Custom Name", "Name")],
    };
    for (i, (title, placeholder)) in titles.iter().enumerate() {
        let mut section = ui::column(8.0);
        ui::style(&mut section).width(inside);
        line(&mut section, title, |s| { s.medium().text_size(16.0); });
        ui::add_field(&mut section, &boxes.inputs[i], placeholder);
        ui::add_div(&mut card, section);
    }
    // Not while the name is still on its way.
    if !deletes && (state.is_some() || !name.is_empty()) && let Some(e) = error { words(&mut card, e, inside, 14.0, red); }

    if what.clones() {
        match &state {
            None => words(&mut card, "Loading...", inside, 14.0, ink()),
            Some(Err(why)) => words(&mut card, why, inside, 14.0, red),
            Some(Ok(servers)) if servers.is_empty() => words(&mut card, &format!("None of your servers has room for this {} and lets you add it.", kind.title().to_lowercase()), inside, 14.0, ink()),
            Some(Ok(servers)) => {
                let mut list = ui::column(0.0);
                ui::style(&mut list).width_fraction(1.0);
                let scrolls = ui::can_scroll() && servers.len() > SEEN;
                for (i, (server, icon, id)) in servers.iter().enumerate().take(if ui::can_scroll() { 0xffff } else { SEEN }) {
                    ui::add_div(&mut list, server_row(i, server, icon.as_deref(), *id, busy || error.is_some(), app));
                }
                let mut view = ui::div();
                ui::style(&mut view).flex_column().width(inside).height(ROW * servers.len().min(SEEN) as f32);
                ui::add_div(&mut view, if scrolls { ui::scrolling("vinny-expression-servers", list, 0.0) } else { list });
                ui::add_div(&mut card, view);
            }
        }
    } else {
        let mut actions = ui::div();
        ui::style(&mut actions).flex_row().center().gap(12.0).width(inside);
        let mut cancel = pressable(CLOSE);
        ui::style(&mut cancel).padding_sides(8.0, 16.0).radius(8.0).border(1.0, outline());
        line(&mut cancel, "Cancel", |s| { s.text_size(14.0); });
        ui::add_div(&mut actions, cancel);
        let mut around = ui::column(0.0);
        ui::style(&mut around).radius(9.0).background(if deletes { red } else { brand() });
        if busy || !deletes && error.is_some() { ui::style(&mut around).opacity(0.5); }
        let button = ui::button("vinny-expression-confirm", if deletes { "Delete" } else { "Save" }, CONFIRM);
        ui::add_button(&mut around, if deletes { ui::danger(button) } else { button });
        ui::add_div(&mut actions, around);
        ui::add_div(&mut card, actions);
    }
    ui::add_div(&mut shade, card);
    ui::add_div(screen, shade);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_vinnys_own_press_leaves_the_popup_open() {
        let mut sent = Some(Instant::now());
        assert!(is_own_press(&mut sent) && !is_own_press(&mut sent), "once");
        assert!(!is_own_press(&mut Instant::now().checked_sub(Duration::from_secs(1))));
    }

    #[test]
    fn each_kind_of_popup() {
        let delete = What::Delete { kind: Kind::Sticker, id: 1, gif: false, server: 2, name: "a".into() };
        assert_eq!((delete.kind(), delete.boxes(), delete.clones()), (Kind::Sticker, 0, false));
        let clone = What::CloneSticker { id: 7, gif: true };
        assert!(clone.clones() && clone.boxes() == 1 && clone.picture().contains("/stickers/7.gif?size=128&"));
        assert!(owns(SERVER | 99) && owns(CONFIRM) && !owns(0) && !crate::tag_dialog::owns(CLOSE) && !crate::question::owns(CLOSE) && !crate::category_dialog::owns(CLOSE));
    }
}
