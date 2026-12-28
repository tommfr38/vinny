//! VoiceMessages (port of Vencord's): "Send Voice Message" in the menu of the message box's "+"
//! opens a window that records or takes a sound file, plays it, and sends it as a voice message.
//!
//! Stable 2.0.102170; `vault/Research/VoiceMessages.md`. Discord has a recorder of its own that it
//! only shows to some; this doesn't touch it. The item goes into the menu's items ([`TIDY`]) while
//! [`MENU`] builds it. Sending is Discord's own way for its recorder's clips ([`POLL`]): it checks
//! the permission, uploads and signs. Vinny never sees the token. The sound is `voice_audio.rs`'s.

#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Wake, Waker};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_foundation::{ns_string, NSString};
use vinny::core::Outgoing;

use crate::menus::{Line, Place, Rich};
use crate::message_row::{f, Range};
use crate::overlay::{self, from_queue, lock, pressable, redraw_soon, stop_input, word, Input, Key};
use crate::question::Waiting;
use crate::ui;
use crate::voice_audio::{waveform, Clip, Player, Recorder};

/// `(x8 element, pane, cx)`: the menu of the message box's "+". The pane starts with whether it
/// has a channel, then the channel.
const MENU: Range = (0x3c8efa0, 0x3c8fc14, 0x4535589430a257eb);
/// `(&mut Vec<MenuItem>) -> Rc`: takes a menu's items over; [`MENU`]'s last step with them.
const TIDY: Range = (0x720241c, 0x72024a8, 0x565bba40cc8e444a);
/// `(cx) -> it`, then `(it) -> &client`, as the menu asks them.
const CONTEXT: Range = (0x3d06ea0, 0x3d06f2c, 0xb58bd51cf4b4fd59);
const CLIENT: Range = (0x9567018, 0x9567020, 0x71e0d9b63650a972);
/// `(&client, channel) -> bool`: whether a voice message can be sent there.
const MAY: Range = (0xbba16e0, 0xbba1878, 0xf60425de42d61b50);
/// `(x8 out, future, context)`: sends a clip of Discord's recorder.
const POLL: Range = (0x3b95124, 0x3b959dc, 0x8aab1a5dd508c8fa);
/// Relied on: what makes such a future (its layout), what makes a clip (its layout), what frees
/// one (its size), what the attachment is made with, and what the menu's element is made by (its size).
const RELIED: [Range; 5] = [(0x3c19188, 0x3c19720, 0x621265bc39c270ca), (0x3b8b3d4, 0x3b8bd48, 0x42abc14f31c7b532),
    (0x60af324, 0x60af3bc, 0xd6b36bd525ee63d9), (0xd2de284, 0xd2de5c0, 0xc35c128ed7107312), (0x7f8cfd0, 0x7f8d060, 0xe85e0d92ab4c2939)];

/// Discord's microphone, as its own "Record Voice Message" has it.
const MICROPHONE: u16 = 0x194;
const NAME: &str = "voice message dialog";

static ON: AtomicBool = AtomicBool::new(false);
static MENU_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TIDY_ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// Where a voice message goes: the chat pane the menu was in, and that window's client.
#[derive(Clone, Copy)]
struct To { pane: Waiting, client: u64, app: u64 }

thread_local! {
    /// Where the menu being built is, if it gets the item.
    static BUILDING: Cell<Option<To>> = const { Cell::new(None) };
}

/// The plugin's switch. From any thread.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
    // Nothing stays open that the plugin opened, the microphone least of all.
    if !on && ACTIVE.load(Ordering::Relaxed) { crate::send_wait::on_main(Box::new(|| { end(None); })); }
}

// ------------------------------------------------------------------ the menu's item

/// What `MENU` returns: an element of 0xb0 bytes, through x8.
#[repr(C)]
struct Element([std::mem::MaybeUninit<u64>; 0xb0 / 8]);

unsafe extern "C-unwind" fn menu(pane: u64, cx: u64) -> Element {
    let to = if ON.load(Ordering::Relaxed) && crate::category_dialog::ready() { place(pane, cx) } else { None };
    BUILDING.set(to);
    let original: unsafe extern "C-unwind" fn(u64, u64) -> Element = std::mem::transmute(MENU_ORIGINAL.load(Ordering::Relaxed));
    let element = original(pane, cx);
    BUILDING.set(None);
    element
}

/// Where the menu is, if a voice message can be sent there.
unsafe fn place(pane: u64, cx: u64) -> Option<To> {
    if word(pane)? & 1 == 0 { return None; }
    let channel = word(pane + 8)?;
    let context = f::<unsafe extern "C-unwind" fn(u64) -> u64>(CONTEXT)(cx);
    let client = f::<unsafe extern "C-unwind" fn(u64) -> u64>(CLIENT)(context);
    if !crate::forget::knows(client) || !f::<unsafe extern "C-unwind" fn(u64, u64) -> bool>(MAY)(client, channel) { return None; }
    Some(To { pane: Waiting::of(Outgoing::Send, pane, channel, cx)?, client: word(client)?, app: word(cx)? })
}

unsafe extern "C-unwind" fn tidy(items: u64) -> u64 {
    if let Some(to) = BUILDING.take() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let item = Rich { id: "vc-send-vmsg", label: "Send Voice Message".into(), icon: Some(MICROPHONE), act: Rc::new(move |window, app| open(window, app, to)) };
            // Vencord pushes it to the menu's end, with no line above.
            crate::menus::add(items, Place::At(usize::MAX), &[Line::Rich(item)])
        }));
    }
    std::mem::transmute::<u64, unsafe extern "C-unwind" fn(u64) -> u64>(TIDY_ORIGINAL.load(Ordering::Relaxed))(items)
}

// ------------------------------------------------------------------ the dialog

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}

enum Now {
    /// Nothing is happening; a clip may be there.
    Idle,
    /// macOS is asked for the microphone, or opens it.
    Starting,
    Recording(Recorder, Instant),
    /// A sound is made ready.
    Working,
}

/// A clip, its bars, its player, and where the player was paused.
struct Take { clip: Arc<Clip>, bars: Vec<u8>, player: Option<Player>, paused: f64 }

struct Dialog { serial: u64, window: u64, app: u64, ns_window: isize, to: To, now: Now, take: Option<Take>, wrong: Option<String>, choosing: bool }

static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// Works on the dialog if it is still the one of that number. No function of Discord's in `f`.
fn with<R>(serial: u64, f: impl FnOnce(&mut Dialog) -> R) -> Option<R> { lock(&DIALOG).as_mut().filter(|d| d.serial == serial).map(f) }

/// Drops `it` away from the main thread: closing a microphone can take a moment.
fn away<T: Send + 'static>(it: T) { std::thread::spawn(move || drop(it)); }

/// Runs `work` on a thread of its own and `then`, with what came of it, on the main one.
fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(T) + Send + 'static) {
    std::thread::spawn(move || {
        if let Ok(t) = catch_unwind(AssertUnwindSafe(work)) { crate::send_wait::on_main(Box::new(move || then(t))); }
        else { crate::log("VoiceMessages: work on a sound failed"); }
    });
}

fn open(window: u64, app: u64, to: To) {
    from_queue(window, app, 0, Box::new(move || {
        let ns_window = overlay::key_window_number();
        if ns_window == 0 || !crate::category_dialog::ready() || !crate::question::knows(window, app) { return crate::log("VoiceMessages: not opened: Vinny can't draw over this window"); }
        end(None);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed) + 1;
        *lock(&DIALOG) = Some(Dialog { serial, window, app, ns_window, to, now: Now::Idle, take: None, wrong: None, choosing: false });
        ACTIVE.store(true, Ordering::Relaxed);
        overlay::take_input(NAME, false, taken);
        redraw_soon(window, app);
    }));
}

/// Closes the dialog (that one, or whichever is open), its microphone and its player. Main thread.
fn end(serial: Option<u64>) -> Option<(To, Option<Take>)> {
    let d = lock(&DIALOG).take_if(|d| serial.is_none_or(|s| s == d.serial))?;
    ACTIVE.store(false, Ordering::Relaxed);
    stop_input(NAME);
    redraw_soon(d.window, d.app);
    if let Now::Recording(r, _) = d.now { away(r); }
    if let Some(p) = d.take.as_ref().and_then(|t| t.player.as_ref()) { p.stop(); }
    Some((d.to, d.take))
}

/// The keys stay with the dialog, or they would go to the message box behind it.
fn taken(window: isize, input: Input) -> bool {
    let Some((serial, win)) = lock(&DIALOG).as_ref().filter(|d| d.ns_window == window && window != 0).map(|d| (d.serial, d.window)) else { return false };
    let Input::Key { key, repeat } = input else { return false };
    if crate::question::is_open_in(win) || matches!(key, Key::Other) { return false; }
    if key == Key::Escape && !repeat { crate::send_wait::on_main(Box::new(move || { end(Some(serial)); })); }
    true
}

fn failed(words: &str, why: &str) {
    crate::log(&format!("VoiceMessages: {why}"));
    crate::member_permissions::toast(words);
}

/// "Start recording" and "Stop recording".
fn record(serial: u64) {
    let begin = with(serial, |d| match std::mem::replace(&mut d.now, Now::Working) {
        Now::Idle => {
            (d.now, d.wrong) = (Now::Starting, None);
            if let Some(t) = &mut d.take { pause(t); }
            true
        }
        Now::Recording(r, _) => { aside(move || r.finish(), move |clip| ready(serial, "Failed to finish recording", clip)); false }
        same => { d.now = same; false }
    });
    if begin == Some(true) { allowed(serial); }
}

/// Asks macOS for the microphone if it hasn't been asked before, then starts. Its answer stands.
fn allowed(serial: u64) {
    let go = move |yes: bool| {
        if yes { return start(serial); }
        with(serial, |d| d.now = Now::Idle);
        failed("Failed to start recording", "macOS doesn't allow the microphone");
        redraw(serial);
    };
    // SAFETY: documented selectors with the types they take; AVFoundation copies the block.
    unsafe {
        let device = class!(AVCaptureDevice);
        let audio = ns_string!("soun"); // AVMediaTypeAudio
        let status: isize = msg_send![device, authorizationStatusForMediaType: audio];
        if status != 0 { return go(status == 3); }
        // macOS ends an app that asks without saying what for.
        let bundle: Retained<AnyObject> = msg_send![class!(NSBundle), mainBundle];
        let why: Option<Retained<AnyObject>> = msg_send![&*bundle, objectForInfoDictionaryKey: ns_string!("NSMicrophoneUsageDescription")];
        if why.is_none() { return go(false); }
        let answered = RcBlock::new(move |yes: Bool| crate::send_wait::on_main(Box::new(move || go(yes.as_bool()))));
        let _: () = msg_send![device, requestAccessForMediaType: audio, completionHandler: &*answered];
    }
}

fn start(serial: u64) {
    if with(serial, |d| matches!(d.now, Now::Starting)) != Some(true) { return; }
    let processed = crate::native::named_setting("VoiceMessages", "noiseSuppression").unwrap_or(true);
    aside(move || Recorder::start(processed), move |made| match made {
        Ok(r) => {
            let mut r = Some(r);
            with(serial, |d| if matches!(d.now, Now::Starting) && let Some(r) = r.take() { d.now = Now::Recording(r, Instant::now()); d.take = None; });
            // Closed while the microphone was opening.
            if let Some(r) = r { return away(r); }
            tick(serial);
        }
        Err(e) => { with(serial, |d| d.now = Now::Idle); failed("Failed to start recording", &e); redraw(serial); }
    });
}

/// A recording or a file is ready to be heard and sent.
fn ready(serial: u64, words: &str, clip: Result<Clip, String>) {
    let made = clip.map(|clip| Take { bars: waveform(&clip.samples), player: Player::new(&clip), clip: Arc::new(clip), paused: 0.0 });
    let wrong = with(serial, |d| {
        d.now = Now::Idle;
        match made { Ok(t) => { d.take = Some(t); None } Err(e) => Some(e) }
    }).flatten();
    if let Some(e) = wrong { failed(words, &e); }
    redraw(serial);
}

fn redraw(serial: u64) { if let Some((window, app)) = with(serial, |d| (d.window, d.app)) { redraw_soon(window, app); } }

/// While something runs, ten times a second: the time and the bars move on.
fn tick(serial: u64) {
    let Some((ns_window, moving, full)) = with(serial, |d| (d.ns_window,
        matches!(d.now, Now::Recording(..)) || d.take.as_ref().and_then(|t| t.player.as_ref()).is_some_and(|p| p.playing()),
        matches!(&d.now, Now::Recording(r, _) if r.full()))) else { return };
    // Its window was closed: the microphone goes with it.
    if overlay::window_size(ns_window).is_none() { end(Some(serial)); return; }
    if full { record(serial); }
    redraw(serial);
    if moving { crate::send_wait::on_main_after(Duration::from_millis(100), Box::new(move || tick(serial))); }
}

/// "Upload File": macOS's own window for it.
fn choose(serial: u64) {
    if with(serial, |d| matches!(d.now, Now::Idle) && !std::mem::replace(&mut d.choosing, true)) != Some(true) { return; }
    // SAFETY: AppKit on the main thread; the panel lives until its handler has run, which macOS sees to.
    unsafe {
        let panel: Retained<AnyObject> = msg_send![class!(NSOpenPanel), openPanel];
        let kind: Option<Retained<AnyObject>> = msg_send![class!(UTType), typeWithIdentifier: ns_string!("public.audio")];
        if let Some(kind) = kind {
            let kinds: Retained<AnyObject> = msg_send![class!(NSArray), arrayWithObject: &*kind];
            let _: () = msg_send![&*panel, setAllowedContentTypes: &*kinds];
        }
        let its = panel.clone();
        let done = RcBlock::new(move |answer: isize| {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                with(serial, |d| d.choosing = false);
                let url: Option<Retained<AnyObject>> = msg_send![&*its, URL];
                let path: Option<Retained<NSString>> = url.and_then(|u| msg_send![&*u, path]);
                if let Some(path) = path.filter(|_| answer == 1) { chosen(serial, path.to_string().into()); }
            }));
        });
        let _: () = msg_send![&*panel, beginWithCompletionHandler: &*done];
    }
}

fn chosen(serial: u64, path: PathBuf) {
    if with(serial, |d| { let idle = matches!(d.now, Now::Idle); if idle { (d.now, d.wrong) = (Now::Working, None); if let Some(t) = &mut d.take { pause(t); } } idle }) != Some(true) { return; }
    redraw(serial);
    aside(move || Clip::of_file(&path), move |clip| {
        if let Err(e) = &clip { with(serial, |d| d.wrong = Some(format!("Failed to parse selected audio file: {e}"))); }
        ready(serial, "Failed to parse selected audio file", clip);
    });
}

fn pause(t: &mut Take) { if let Some(p) = t.player.as_ref().filter(|p| p.playing()) { t.paused = p.at(); p.stop(); } }

/// The preview's button.
fn play(serial: u64) {
    with(serial, |d| if matches!(d.now, Now::Idle) && let Some(t) = &mut d.take {
        if t.player.as_ref().is_some_and(|p| p.playing()) { return pause(t); }
        if let Some(p) = &t.player { p.play(std::mem::take(&mut t.paused)); }
    });
    tick(serial);
}

// ------------------------------------------------------------------ sending

/// What the future is made of, as Discord's recorder lays it out: the message replied to and
/// whether it pings (2: no reply), then the client, the clip and the channel. The rest is its state.
fn future(reply: Option<(u64, bool)>, client: u64, clip: u64, channel: u64) -> Box<Future> {
    let mut all = Box::new([0; 0x458 / 8]);
    all[..5].copy_from_slice(&[reply.map_or(0, |r| r.0), reply.map_or(2, |r| r.1 as u64), client, clip, channel]);
    all
}
type Future = [u64; 0x458 / 8];

/// An `Arc` of these words, as Discord allocates it.
fn arc<const N: usize>(words: [u64; N]) -> Option<u64> { crate::gateway::malloc_copy(&[1, 1].iter().chain(&words).flat_map(|w: &u64| w.to_le_bytes()).collect::<Vec<_>>()) }

/// Discord's clip: the bars as base64, the file, how many seconds.
fn discords(clip: &Clip) -> Option<u64> {
    let bars = vinny::util::base64(&waveform(&clip.samples));
    let (bars_len, file_len) = (bars.len() as u64, clip.ogg.len() as u64);
    let file = arc([file_len, crate::gateway::malloc_copy(&clip.ogg)?, file_len])?;
    arc([bars_len, crate::gateway::malloc_copy(bars.as_bytes())?, bars_len, file, clip.seconds().to_bits()])
}

/// "Send": closes the dialog and sends what it had, once.
fn send(serial: u64) {
    if with(serial, |d| matches!(d.now, Now::Idle) && d.take.is_some()) != Some(true) { return; }
    let Some((to, Some(take))) = end(Some(serial)) else { return };
    crate::member_permissions::toast("Now sending voice message... Please be patient");
    let made = crate::forget::with_inner(to.client, |_| {
        let clip = discords(&take.clip)?;
        // The future's own count of the client; it gives it back.
        crate::forget::upgrade(to.client).then_some(clip)
    }).flatten();
    let Some(clip) = made else { return failed("Failed to upload voice message", "Discord's client is gone") };
    let reply = answered(&to);
    poll(Arc::new(Job(Mutex::new(Some(future(reply, to.client, clip, to.pane.channel))))));
}

/// The message the chat was replying to, which it no longer is then.
fn answered(to: &To) -> Option<(u64, bool)> {
    let mut reply = None;
    // SAFETY: the main thread, outside any update of the pane, which is looked up again.
    let done = unsafe {
        crate::question::with_pane(to.app, &to.pane, &mut |pane, cx| {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                reply = crate::send_wait::reply_of(pane, cx);
                if reply.is_some() { crate::quick_reply::drop_reply(pane, cx); }
            }));
        })
    };
    if let Err(e) = done { crate::log(&format!("VoiceMessages: sent without a reply: {e}")); }
    reply
}

/// The future stays where it is: once polled, it points into itself.
struct Job(Mutex<Option<Box<Future>>>);
impl Wake for Job {
    fn wake(self: Arc<Self>) { crate::send_wait::on_main(Box::new(move || poll(self))); }
}

fn poll(job: Arc<Job>) {
    let Ok(mut slot) = job.0.lock() else { return };
    let Some(future) = slot.as_mut() else { return };
    let waker = Waker::from(job.clone());
    // SAFETY: `POLL` by its hash, for a future laid out as Discord's, never after it ended.
    let out = crate::friend_invites::in_runtime(|| unsafe { f::<unsafe extern "C-unwind" fn(*mut Future, *mut Context<'_>) -> [u64; 0x2b0 / 8]>(POLL)(&mut **future, &mut Context::from_waker(&waker)) });
    // Its first word: -1 not done yet, 2 an error, else the message. It has let go of what it held by then.
    match out.map(|o| o[0]) {
        Some(u64::MAX) => return,
        Some(2) | None => failed("Failed to upload voice message", "Discord couldn't send it"),
        // shortcut: the message (0x2b0 bytes and its texts) is left allocated: its drop isn't proven.
        Some(_) => crate::log("VoiceMessages: Discord sent a voice message"),
    }
    *slot = None;
}

// ------------------------------------------------------------------ presses

const TAG: u64 = 0x564d_5347_0000_0000;
const CLOSE: u64 = TAG | 1;
const AROUND: u64 = TAG | 2;
const CARD: u64 = TAG | 3;
const RECORD: u64 = TAG | 4;
const UPLOAD: u64 = TAG | 5;
const PLAY: u64 = TAG | 6;
const SEND: u64 = TAG | 7;

pub(crate) fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// A press or a button, with gpui's window and app.
pub(crate) fn clicked(action: u64, window: u64, _app: u64) {
    let Some(serial) = lock(&DIALOG).as_ref().filter(|d| d.window == window).map(|d| d.serial) else { return };
    // Outside this event: the dialog's work reaches into Discord's views and AppKit.
    crate::send_wait::on_main(Box::new(move || {
        match action {
            CLOSE | AROUND => { end(Some(serial)); }
            RECORD => record(serial),
            UPLOAD => choose(serial),
            PLAY => play(serial),
            SEND => send(serial),
            _ => return,
        }
        redraw(serial);
    }));
}

// ------------------------------------------------------------------ drawing

/// Whether the root draw of `window` has the dialog to draw.
pub(crate) fn draws_in(window: u64) -> bool { ACTIVE.load(Ordering::Relaxed) && lock(&DIALOG).as_ref().is_some_and(|d| d.window == window) }

fn clock(seconds: f64) -> String { let s = seconds as u64; format!("{}:{:02}", s / 60, s % 60) }

/// `bars` as `n` heights from 0 to 1: the loudest of each part.
fn heights(bars: &[u8], n: usize) -> Vec<f32> {
    let n = n.min(bars.len());
    (0..n).map(|i| bars[i * bars.len() / n..(i + 1) * bars.len() / n].iter().copied().max().unwrap_or(0) as f32 / 255.0).collect()
}

struct Shown { record: &'static str, busy: bool, recording: bool, time: f64, label: &'static str, has: bool, playing: bool, bars: Vec<f32>, done: f32, wrong: Option<String> }

fn shown(d: &Dialog) -> Shown {
    let recording = match &d.now { Now::Recording(_, since) => Some(since.elapsed().as_secs_f64()), _ => None };
    let take = d.take.as_ref().filter(|_| !matches!(d.now, Now::Recording(..) | Now::Starting));
    let playing = take.and_then(|t| t.player.as_ref()).is_some_and(|p| p.playing());
    let at = take.map_or(0.0, |t| if playing { t.player.as_ref().map_or(0.0, |p| p.at()) } else { t.paused });
    let length = take.map_or(0.0, |t| t.clip.seconds());
    Shown {
        record: if recording.is_some() { "Stop recording" } else { "Start recording" },
        busy: matches!(d.now, Now::Starting | Now::Working),
        recording: recording.is_some(),
        time: recording.unwrap_or(if at > 0.0 { at } else { length }),
        // macOS takes about a second to open the microphone: what is said before isn't recorded.
        label: match d.now { Now::Recording(..) => "RECORDING", Now::Starting => "STARTING", _ => "----" },
        has: take.is_some(),
        playing,
        bars: take.map_or(vec![], |t| heights(&t.bars, 64)),
        done: if length > 0.0 { (at / length) as f32 } else { 0.0 },
        wrong: d.wrong.clone(),
    }
}

/// Draws it over `screen`.
///
/// # Safety
/// From the root's draw of `window`, on Discord's UI thread.
pub(crate) unsafe fn draw(screen: &mut ui::Div, window: u64) {
    use crate::question::{line, brand, outline, PADDING, surface, scrim, ink, WIDTH};
    let Some(s) = lock(&DIALOG).as_ref().filter(|d| d.window == window).map(shown) else { return };
    let inside = WIDTH - 2.0 - 2.0 * PADDING;
    let red = ui::Color(0.0, 0.8, 0.65, 1.0);
    let faint = |c: ui::Color, a: f32| ui::Color(c.0, c.1, c.2, c.3 * a);

    let mut shade = pressable(AROUND);
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim());
    let mut card = pressable(CARD);
    ui::style(&mut card).flex_column().width(WIDTH).padding(PADDING).gap(16.0).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());

    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().width(inside);
    line(&mut top, "Record Voice Message", |s| { s.bold().text_size(20.0); });
    let mut cross = pressable(CLOSE);
    ui::style(&mut cross).size(24.0, 24.0).flex_row().center().justify_center();
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);

    // A button of Discord's in a box of the brand's colour; greyed while it does nothing.
    let button = |to: &mut ui::Div, id, label, action, can: bool| {
        let mut around = ui::column(0.0);
        ui::style(&mut around).radius(9.0).background(brand());
        if !can { ui::style(&mut around).opacity(0.5); }
        ui::add_button(&mut around, ui::button(id, label, action));
        ui::add_div(to, around);
    };
    let mut buttons = ui::div();
    ui::style(&mut buttons).flex_row().center().gap(8.0).width(inside);
    button(&mut buttons, "vinny-vmsg-record", s.record, RECORD, !s.busy);
    button(&mut buttons, "vinny-vmsg-upload", "Upload File", UPLOAD, !s.busy && !s.recording);
    ui::add_div(&mut card, buttons);

    line(&mut card, "Preview", |s| { s.medium().text_size(16.0); });
    if let Some(wrong) = &s.wrong { line(&mut card, overlay::shown(wrong), |s| { s.width(inside).text_size(14.0).text_color(red); }); }
    let mut preview = ui::div();
    ui::style(&mut preview).flex_row().center().gap(8.0).width(inside).height(48.0).padding_sides(0.0, 16.0).radius(24.0).background(faint(ink(), 0.06));
    if s.has {
        let mut b = pressable(PLAY);
        ui::style(&mut b).size(32.0, 32.0).flex_row().center().justify_center().radius(16.0).background(brand());
        ui::add_icon(&mut b, if s.playing { "icons/Pause.svg" } else { "icons/Play.svg" }, 18.0, ui::Color(0.0, 0.0, 1.0, 1.0));
        ui::add_div(&mut preview, b);
        let mut bars = ui::div();
        ui::style(&mut bars).flex_row().center().gap(2.0).height(32.0).grow();
        let many = s.bars.len() as f32;
        for (i, h) in s.bars.iter().enumerate() {
            let mut bar = ui::div();
            let colour = if s.done > 0.0 && i as f32 / many <= s.done { ink() } else { faint(ink(), 0.4) };
            ui::style(&mut bar).size(3.0, 3.0 + h * 25.0).radius(1.5).background(colour).keep_size();
            ui::add_div(&mut bars, bar);
        }
        ui::add_div(&mut preview, bars);
        line(&mut preview, overlay::shown(&clock(s.time)), |s| { s.text_size(14.0).mono().keep_size(); });
    } else {
        let mut dot = ui::div();
        ui::style(&mut dot).size(16.0, 16.0).radius(8.0).background(if s.recording { red } else { faint(ink(), 0.3) });
        ui::add_div(&mut preview, dot);
        line(&mut preview, overlay::shown(&clock(s.time)), |s| { s.text_size(14.0).mono().opacity(0.8); });
        let mut label = ui::div();
        ui::style(&mut label).flex_row().justify_center().grow().medium().text_size(14.0).opacity(0.5);
        ui::add_text(&mut label, s.label);
        ui::add_div(&mut preview, label);
    }
    ui::add_div(&mut card, preview);

    let mut footer = ui::div();
    ui::style(&mut footer).flex_row().center().justify_end().width(inside);
    button(&mut footer, "vinny-vmsg-send", "Send", SEND, s.has && !s.busy);
    ui::add_div(&mut card, footer);
    ui::add_div(&mut shade, card);
    ui::add_div(screen, shade);
}

// ------------------------------------------------------------------ install

fn check(m: &vinny_hook::macho::MachO) -> Result<(), String> {
    let all = [MENU, TIDY, CONTEXT, CLIENT, MAY, POLL].into_iter().chain(RELIED);
    if let Some(r) = all.into_iter().find(|r| crate::settings_menu::section_hash(m, *r) != Some(r.2)) {
        return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", r.0));
    }
    [MENU, TIDY].iter().try_for_each(|r| vinny_hook::points::hookable(m, m.text_base + r.0).map(|_| ()))
}

/// After the menus, the message rows and the requests, whose parts it uses.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    check(m)?;
    if !crate::friend_invites::found() { return Err("no requests can be made".into()); }
    crate::message_row::prepare(m, slide, &[])?;
    // The one that starts the other last.
    for (range, replacement, original) in [(TIDY, tidy as *const () as usize, &TIDY_ORIGINAL), (MENU, menu as *const () as usize, &MENU_ORIGINAL)] {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_and_its_future_are_laid_out_as_discords() {
        let samples = vec![8192; 48_000];
        let clip = Clip { ogg: b"OggS file".to_vec(), samples };
        let w = |at: u64| word(at).unwrap();
        let c = discords(&clip).unwrap();
        assert_eq!([w(c), w(c + 8)], [1, 1]);
        let text = vinny_hook::inline::safe_read(w(c + 0x18), w(c + 0x20) as usize).unwrap();
        assert_eq!((w(c + 0x10), String::from_utf8(text).unwrap()), (44, vinny::util::base64(&waveform(&clip.samples))));
        let file = w(c + 0x28);
        assert_eq!(([w(file), w(file + 8)], w(file + 0x10), w(file + 0x20), f64::from_bits(w(c + 0x30))), ([1, 1], 9, 9, 1.0));
        assert_eq!(vinny_hook::inline::safe_read(w(file + 0x18), 9).unwrap(), b"OggS file");
        assert_eq!(future(Some((7, true)), 1, 2, 3)[..6], [7, 1, 1, 2, 3, 0]);
        assert_eq!(future(None, 1, 2, 3)[..5], [0, 2, 1, 2, 3]);
        assert_eq!(size_of::<Future>(), 0x458);
    }

    #[test]
    fn what_the_preview_shows() {
        assert_eq!((clock(0.9), clock(65.0), clock(600.0)), ("0:00".into(), "1:05".into(), "10:00".into()));
        assert_eq!(heights(&[0, 255, 51, 0], 2), [1.0, 0.2]);
        assert_eq!((heights(&[], 64).len(), heights(&[1; 32], 64).len(), heights(&[1; 256], 64).len()), (0, 32, 64));
        assert!(owns(SEND) && !owns(0) && !crate::voice_download::owns(SEND) && !crate::question::owns(SEND) && !crate::tag_dialog::owns(SEND));
    }

    #[test]
    #[ignore = "needs the frozen 2.0.102170 build"]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        check(&vinny_hook::macho::MachO::parse(&file).unwrap()).unwrap();
    }
}
