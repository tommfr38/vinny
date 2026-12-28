//! PictureInPicture's small window: a floating `NSPanel` with macOS' own player view, one at a
//! time. It lives on the main thread ([`OPEN`]); [`close`] is the only way out of it.
//! `cargo run -p vinny-loader --example picture_check -- FILE` tries it without Discord.
#![allow(unsafe_op_in_unsafe_fn)]

use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::{autoreleasepool, Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send, Encode, Encoding};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// Vencord's "loop".
pub static LOOP: AtomicBool = AtomicBool::new(true);

/// How a video starts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct State { pub position: f64, pub volume: f32, pub muted: bool, pub playing: bool }

/// Whether the window shows `url`. Main thread.
pub fn shows(url: &str) -> bool { OPEN.with_borrow(|o| o.as_ref().is_some_and(|o| o.url == url)) }

/// `CMTime`.
#[derive(Clone, Copy)]
#[repr(C)]
struct Time { value: i64, scale: i32, flags: u32, epoch: i64 }
unsafe impl Encode for Time { const ENCODING: Encoding = Encoding::Struct("?", &[i64::ENCODING, i32::ENCODING, u32::ENCODING, i64::ENCODING]); }

impl Time {
    fn of(seconds: f64) -> Time { Time { value: (seconds * 600.0) as i64, scale: 600, flags: 1, epoch: 0 } }
    /// None: not a time yet.
    fn seconds(self) -> Option<f64> { (self.flags & 0b11101 == 1 && self.scale > 0).then(|| self.value as f64 / self.scale as f64) }
}

struct Open {
    url: String,
    /// Which window this is, for what comes later.
    number: usize,
    then: Then,
    window: Retained<AnyObject>,
    view: Retained<AnyObject>,
    player: Retained<AnyObject>,
    watchers: Vec<Retained<AnyObject>>,
}

/// What follows, with the second it was at (None: it never started).
pub type Then = Box<dyn FnOnce(Option<f64>)>;

thread_local! {
    /// The small window. Main thread. Never borrowed while macOS is called.
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}
static NUMBER: AtomicUsize = AtomicUsize::new(0);
/// Vinny's players macOS has not freed yet.
static PLAYERS: AtomicUsize = AtomicUsize::new(0);

const WIDEST: f64 = 480.0;
const HIGHEST: f64 = 360.0;
const EDGE: f64 = 20.0;

/// The window's size for a video's.
fn fitted(width: f64, height: f64) -> (f64, f64) {
    if !(width >= 1.0 && height >= 1.0) { return (WIDEST, WIDEST * 9.0 / 16.0); }
    let by = (WIDEST / width).min(HIGHEST / height);
    ((width * by).max(120.0), (height * by).max(68.0))
}

/// Main thread.
pub fn open(url: &str, from: State, then: Then) -> bool { autoreleasepool(|_| unsafe { make(url, from, then) }) }

unsafe fn make(url: &str, from: State, then: Then) -> bool {
    // Loaded with the first window: Discord doesn't have it, and off is off.
    let kit: Option<Retained<AnyObject>> = msg_send![class!(NSBundle), bundleWithPath: &*NSString::from_str("/System/Library/Frameworks/AVKit.framework")];
    if let Some(kit) = kit { let _: bool = msg_send![&*kit, load]; }
    let (Some(view_class), Some(player_class)) = (AnyClass::get(c"AVPlayerView"), AnyClass::get(c"AVPlayer")) else { return false };
    let address: Option<Retained<AnyObject>> = msg_send![class!(NSURL), URLWithString: &*NSString::from_str(url)];
    let Some(address) = address else { return false };
    let player: Option<Retained<AnyObject>> = msg_send![player_class, playerWithURL: &*address];
    let Some(player) = player else { return false };
    PLAYERS.fetch_add(1, Ordering::Relaxed);
    let _: () = msg_send![&*player, setVolume: from.volume];
    let _: () = msg_send![&*player, setMuted: from.muted];
    // At the end it stops; the watcher below starts it again.
    if from.position > 0.0 { let _: () = msg_send![&*player, seekToTime: Time::of(from.position), toleranceBefore: Time::of(0.0), toleranceAfter: Time::of(0.0)]; }

    let (width, height) = fitted(0.0, 0.0);
    let screen: Option<Retained<AnyObject>> = msg_send![class!(NSScreen), mainScreen];
    let room: NSRect = match &screen { Some(s) => msg_send![&**s, visibleFrame], None => NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1280.0, 800.0)) };
    let frame = NSRect::new(NSPoint::new(room.origin.x + room.size.width - width - EDGE, room.origin.y + EDGE), NSSize::new(width, height));
    // Titled, closable, resizable, its content under the title bar; a click leaves the other app in front.
    const STYLE: usize = 1 | 2 | 8 | 1 << 7 | 1 << 15;
    let window: Option<Retained<AnyObject>> = msg_send![msg_send![class!(NSPanel), alloc], initWithContentRect: frame, styleMask: STYLE, backing: 2usize, defer: false];
    let view: Option<Retained<AnyObject>> = msg_send![msg_send![view_class, alloc], initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), frame.size)];
    let (Some(window), Some(view)) = (window, view) else { forget(player); return false };
    let _: () = msg_send![&*window, setReleasedWhenClosed: false];
    let _: () = msg_send![&*window, setTitle: &*NSString::from_str("Picture in Picture")];
    let _: () = msg_send![&*window, setTitleVisibility: 1isize];
    let _: () = msg_send![&*window, setTitlebarAppearsTransparent: true];
    let _: () = msg_send![&*window, setMovableByWindowBackground: true];
    let _: () = msg_send![&*window, setBecomesKeyOnlyIfNeeded: true];
    let _: () = msg_send![&*window, setHidesOnDeactivate: false];
    let _: () = msg_send![&*window, setLevel: 3isize]; // NSFloatingWindowLevel
    let _: () = msg_send![&*window, setCollectionBehavior: 1usize | 1 << 8]; // every space, beside full screen apps
    for other in [1usize, 2] { // minimise, zoom
        let button: Option<Retained<AnyObject>> = msg_send![&*window, standardWindowButton: other];
        if let Some(button) = button { let _: () = msg_send![&*button, setHidden: true]; }
    }
    let _: () = msg_send![&*view, setControlsStyle: 1isize]; // inline
    let _: () = msg_send![&*view, setUpdatesNowPlayingInfoCenter: false];
    let _: () = msg_send![&*window, setContentView: &*view];

    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    let item: Option<Retained<AnyObject>> = msg_send![&*player, currentItem];
    let watchers = [
        watch("NSWindowWillCloseNotification", Some(&window), move || close_number(number, "its own button")),
        watch("AVPlayerItemDidPlayToEndTimeNotification", item.as_deref(), move || ended(number)),
    ].into_iter().flatten().collect();
    let _: () = msg_send![&*player, play];
    let _: () = msg_send![&*window, orderFrontRegardless];
    OPEN.with_borrow_mut(|o| *o = Some(Open { url: url.to_string(), number, then, window, view, player, watchers }));
    settle(number, 0);
    true
}

/// `then` on the main thread whenever `object` posts `name`.
unsafe fn watch(name: &str, object: Option<&AnyObject>, then: impl Fn() + 'static) -> Option<Retained<AnyObject>> {
    let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
    let queue: Retained<AnyObject> = msg_send![class!(NSOperationQueue), mainQueue];
    let block = RcBlock::new(move |_: *mut AnyObject| { let _ = catch_unwind(AssertUnwindSafe(&then)); });
    msg_send![&*center, addObserverForName: &*NSString::from_str(name), object: object, queue: &*queue, usingBlock: &*block]
}

fn player(number: usize) -> Option<Retained<AnyObject>> { OPEN.with_borrow(|o| o.as_ref().filter(|o| o.number == number).map(|o| o.player.clone())) }

/// Played to its end.
fn ended(number: usize) {
    if !LOOP.load(Ordering::Relaxed) { return; }
    let Some(player) = player(number) else { return };
    unsafe {
        let _: () = msg_send![&*player, seekToTime: Time::of(0.0)];
        let _: () = msg_send![&*player, play];
    }
}

/// Once macOS knows the video: the window gets its shape, or goes if it can't be played.
fn settle(number: usize, tries: u32) { autoreleasepool(|_| settle_in(number, tries)) }

fn settle_in(number: usize, tries: u32) {
    let Some(player) = player(number) else { return };
    unsafe {
        let item: Option<Retained<AnyObject>> = msg_send![&*player, currentItem];
        let Some(item) = item else { return };
        let status: isize = msg_send![&*item, status];
        let size: NSSize = msg_send![&*item, presentationSize];
        if status == 2 { return close_number(number, "macOS can't play this video"); }
        if status == 1 && size.width >= 1.0 && size.height >= 1.0 {
            let Some((window, view)) = OPEN.with_borrow(|o| o.as_ref().map(|o| (o.window.clone(), o.view.clone()))) else { return };
            // Not before: AVKit never lets go of a player whose video failed.
            let _: () = msg_send![&*view, setPlayer: &*player];
            let (width, height) = fitted(size.width, size.height);
            let old: NSRect = msg_send![&*window, frame];
            let _: () = msg_send![&*window, setContentAspectRatio: size];
            let _: () = msg_send![&*window, setContentMinSize: NSSize::new(width / 2.0, height / 2.0)];
            // The corner it stands in stays.
            let new = NSRect::new(NSPoint::new(old.origin.x + old.size.width - width, old.origin.y), NSSize::new(width, height));
            let _: () = msg_send![&*window, setFrame: new, display: true];
            return;
        }
    }
    // A slow line: for a minute.
    if tries < 600 { crate::send_wait::on_main_after(Duration::from_millis(100), Box::new(move || settle(number, tries + 1))); }
}

fn close_number(number: usize, why: &str) {
    if OPEN.with_borrow(|o| o.as_ref().is_some_and(|o| o.number == number)) { close(why); }
}

/// Ends the small window, if there is one: its player is stopped and freed, and Discord's own goes
/// on. Main thread.
pub fn close(why: &str) {
    let Some(open) = OPEN.with_borrow_mut(|o| o.take()) else { return };
    // Its own pool: what macOS hands out here holds the player.
    let position = autoreleasepool(|_| unsafe {
        let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
        for watcher in &open.watchers { let _: () = msg_send![&*center, removeObserver: &**watcher]; }
        let (now, item): (Time, Option<Retained<AnyObject>>) = (msg_send![&*open.player, currentTime], msg_send![&*open.player, currentItem]);
        let whole: Option<Time> = item.map(|i| msg_send![&*i, duration]);
        let _: () = msg_send![&*open.player, pause];
        let _: () = msg_send![&*open.view, setPlayer: None::<&AnyObject>];
        let _: () = msg_send![&*open.player, replaceCurrentItemWithPlayerItem: None::<&AnyObject>];
        let _: () = msg_send![&*open.window, setContentView: None::<&AnyObject>];
        let _: () = msg_send![&*open.window, close];
        after(now.seconds(), whole.and_then(Time::seconds))
    });
    crate::log(&format!("PictureInPicture: closed ({why})"));
    forget(open.player);
    (open.then)(position);
}

/// Where Discord's own goes on: a video at its end starts again, as in a browser. None: the small
/// one never started, so nothing is moved.
fn after(now: Option<f64>, whole: Option<f64>) -> Option<f64> {
    let now = now?;
    Some(if whole.is_some_and(|w| now >= w - 0.05) { 0.0 } else { now.max(0.0) })
}

/// Lets a player go, and says in the log whether macOS freed it.
fn forget(player: Retained<AnyObject>) {
    let weak = Weak::from_retained(&player);
    drop(player);
    count(weak, 0);
}

fn count(weak: Weak<AnyObject>, tries: u32) {
    if weak.load().is_none() {
        let left = PLAYERS.fetch_sub(1, Ordering::Relaxed) - 1;
        return crate::log(&format!("PictureInPicture: the player is gone, {left} left"));
    }
    if tries >= 10 { return crate::log(&format!("PictureInPicture: a stopped player is still kept by macOS, {} left", PLAYERS.load(Ordering::Relaxed))); }
    // Only the main thread looks at it.
    struct Main(Weak<AnyObject>);
    unsafe impl Send for Main {}
    let weak = Main(weak);
    crate::send_wait::on_main_after(Duration::from_millis(500), Box::new(move || { let weak = weak; count(weak.0, tries + 1) }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discords_own_goes_on_where_the_small_one_was() {
        assert_eq!(after(Some(7.0), Some(20.0)), Some(7.0));
        assert_eq!(after(Some(20.0), Some(20.0)), Some(0.0), "at its end: from the start");
        assert_eq!((after(Some(7.0), None), after(None, Some(20.0))), (Some(7.0), None));
        assert_eq!(Time::of(2.5).seconds(), Some(2.5));
        assert_eq!(Time { value: 0, scale: 0, flags: 17, epoch: 0 }.seconds(), None, "indefinite");
    }

    #[test]
    fn the_window_has_the_videos_shape() {
        assert_eq!(fitted(1920.0, 1080.0), (480.0, 270.0));
        assert_eq!(fitted(1080.0, 1920.0), (202.5, 360.0));
        assert_eq!(fitted(0.0, 0.0), (480.0, 270.0), "not known yet");
    }
}
