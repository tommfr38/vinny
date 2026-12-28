//! PictureInPicture's small window without Discord, muted, for some seconds.
//! cargo run -p vinny-loader --example picture_check -- FILE.mp4
#[path = "../src/picture_window.rs"]
#[allow(dead_code)]
mod picture_window;
use objc2::msg_send;
use objc2_app_kit::NSApplication;
use objc2_foundation::{MainThreadMarker, NSDate, NSRunLoop};
use picture_window::{close, open, shows, State, LOOP};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn log(line: &str) {
    if line.contains("player is gone") { GONE.fetch_add(1, Ordering::Relaxed); }
    println!("{line}");
}
static GONE: AtomicUsize = AtomicUsize::new(0);

mod send_wait {
    pub(crate) fn on_main_after(after: std::time::Duration, work: Box<dyn FnOnce() + Send>) {
        let when = dispatch2::DispatchTime::try_from(after).unwrap();
        dispatch2::DispatchQueue::main().after(when, work).unwrap();
    }
}

fn pump(seconds: f64) { NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds)); }

fn main() {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
    // Accessory: no icon in the Dock, and the app in front stays there.
    let _: bool = unsafe { msg_send![&*app, setActivationPolicy: 1isize] };
    let url = format!("file://{}", std::env::args().nth(1).expect("a video"));
    let at = std::rc::Rc::new(std::cell::Cell::new(None));
    let run = |url: &str, from: f64, seconds: f64| {
        let to = at.clone();
        to.set(None);
        assert!(open(url, State { position: from, volume: 0.0, muted: true, playing: true }, Box::new(move |p| to.set(p))));
        assert!(shows(url));
        pump(seconds);
        close("the check");
        assert!(!shows(url));
        at.get()
    };
    // The video is 3 seconds long.
    let p = run(&url, 1.0, 1.5).expect("it played");
    println!("from 1.0, after 1.5 s: at {p:.2}");
    assert!(p > 1.2 && p < 2.9);
    let p = run(&url, 2.0, 2.5).expect("it played");
    println!("from 2.0, loop: at {p:.2}");
    assert!(p > 0.0 && p < 2.0, "it started again");
    LOOP.store(false, Ordering::Relaxed);
    let p = run(&url, 2.0, 2.5).expect("it played");
    println!("from 2.0, no loop: at {p:.2}");
    assert_eq!(p, 0.0, "at the end: Discord's own starts again");
    // Its own close button.
    let to = at.clone();
    to.set(None);
    assert!(open(&url, State { position: 0.0, volume: 0.0, muted: true, playing: true }, Box::new(move |p| to.set(p))));
    pump(1.0);
    for window in app.windows().to_vec() { window.performClose(None); }
    pump(0.5);
    assert!(!shows(&url) && at.get().is_some());
    // Can't be played: goes by itself.
    assert!(open("file:///nothing/there.mp4", State { position: 0.0, volume: 0.0, muted: true, playing: true }, Box::new(|_| {})));
    pump(Duration::from_secs(2).as_secs_f64());
    assert!(!shows("file:///nothing/there.mp4"));
    pump(3.0);
    assert_eq!(GONE.load(Ordering::Relaxed), 5, "every player is freed");
}
