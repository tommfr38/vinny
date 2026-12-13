//! Exercise the real popup controls without Discord, an update, or a restart.
//! cargo run -p vinny-loader --example notification_check
#[path = "../src/notifications.rs"]
mod notifications;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSApplication, NSBackingStoreType, NSBitmapImageFileType, NSButton, NSView, NSWindow, NSWindowStyleMask};
use objc2_foundation::{MainThreadMarker, NSDate, NSDictionary, NSPoint, NSRect, NSRunLoop, NSSize};
use std::time::Duration;

fn log(line: &str) { println!("{line}"); }

mod theme {
    pub fn colour(_: &str) -> Option<u32> { None }
}

mod native {
    use std::sync::atomic::{AtomicUsize, Ordering};
    pub static RESTARTS: AtomicUsize = AtomicUsize::new(0);
    pub fn restart() { RESTARTS.fetch_add(1, Ordering::SeqCst); }
}

fn pump(seconds: f64) {
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
}

fn click(parent: &NSView, x: f64, y: f64) {
    let point = parent.convertPoint_toView(NSPoint::new(x, y), None);
    let button = parent.hitTest(point).expect("hit").downcast::<NSButton>().expect("button");
    // SAFETY: As with an ordinary button click, no external sender is needed.
    unsafe { button.performClick(None); }
}

fn snapshot(view: &NSView, path: std::ffi::OsString) {
    let bounds = view.bounds();
    let image = view.bitmapImageRepForCachingDisplayInRect(bounds).unwrap();
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &image);
    // SAFETY: No custom properties.
    let png = unsafe { image.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.unwrap();
    std::fs::write(path, png.to_vec()).unwrap();
}

fn main() {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.finishLaunching();
    let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(600., 410.));
    // SAFETY: Manual ownership of an ordinary window with release-on-close disabled.
    let window = unsafe {
        let w = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm), frame, NSWindowStyleMask::Titled, NSBackingStoreType::Buffered, false);
        w.setReleasedWhenClosed(false);
        w
    };
    let parent = window.contentView().unwrap();
    window.setAlphaValue(0.);
    window.orderBack(None);
    window.makeMainWindow();
    notifications::update(notifications::Update::Available);
    pump(0.15);
    assert_eq!(parent.subviews().count(), 1);
    let available = parent.subviews().firstObject().unwrap();
    assert_eq!(available.window().as_deref(), Some(&*window));
    for size in [NSSize::new(480., 360.), NSSize::new(600., 410.)] {
        window.setContentSize(size);
        let frame = available.frame();
        assert_eq!(size.width - frame.origin.x - frame.size.width, 16.);
        assert_eq!(frame.origin.y, 16.);
    }
    notifications::update(notifications::Update::Installed);
    notifications::update(notifications::Update::Installed);
    notifications::plugin("New login to your account".into(), Some("A session started from mobile on android. If this wasn't you, change your password.".into()), None);
    notifications::plugin("Friend removed".into(), Some("Amy is no longer your friend.".into()), Some(Duration::from_millis(800)));
    pump(0.25);
    assert_eq!(parent.subviews().count(), 3);
    window.setContentSize(NSSize::new(520., 380.));
    pump(0.05);
    if let Some(path) = std::env::args_os().nth(1) {
        snapshot(&parent, path);
    }
    pump(0.8);
    assert_eq!(parent.subviews().count(), 2);
    click(&parent, 480., 63.);
    assert_eq!(native::RESTARTS.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(parent.subviews().count(), 1);
    click(&parent, 300., 40.);
    assert_eq!(parent.subviews().count(), 0);
    notifications::update(notifications::Update::Installed);
    pump(0.1);
    click(&parent, 300., 40.);
    assert_eq!(native::RESTARTS.load(std::sync::atomic::Ordering::SeqCst), 1);
    println!("Passed: stacking, resize, expiry, sticky cards, close and restart actions.");
}
