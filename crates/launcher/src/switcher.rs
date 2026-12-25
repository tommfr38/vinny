//! `vinny switcher`: when Discord starts, closes it and asks which build to open.
//! Temporary, until Vinny injects into Phoenix instead of being an app of its own.
//! `vinny switcher on` has macOS run it from login (a LaunchAgent), `off` removes it.
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBox, NSBoxType, NSButton, NSColor,
    NSFloatingWindowLevel, NSFont, NSImage, NSImageView, NSRunningApplication, NSTextAlignment, NSTextField,
    NSTitlePosition, NSView, NSWindow, NSWindowStyleMask, NSWindowTitleVisibility, NSWorkspace,
    NSWorkspaceApplicationKey, NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification,
};
use objc2_foundation::{MainThreadMarker, NSData, NSNotification, NSObject, NSPoint, NSRect, NSSize, NSString};
use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

const AGENT: &str = "com.tommfr38.vinny.switcher";
/// How long the picked Discord may take to show up.
const STARTING: Duration = Duration::from_secs(120);
/// How long Discord's launcher may take to hand over to the build it opens.
const HANDOVER: Duration = Duration::from_secs(10);
/// How long a caught Discord may take to close before it is forced to.
const CLOSING: Duration = Duration::from_secs(5);

/// Whether a Discord that starts was picked by the user. Every pick is good for one start.
/// `launcher`: it is the app in /Applications, which people open, not the build that one
/// may open in turn (`phoenix-*/Discord.app`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gate { Ask, Picked(Instant), Running, HandingOver(Instant) }

impl Gate {
    fn starts(&mut self, now: Instant, launcher: bool) -> bool {
        *self = match *self {
            Gate::Running => Gate::Running,
            Gate::Picked(until) if now < until => Gate::Running,
            Gate::HandingOver(until) if now < until && !launcher => Gate::Running,
            _ => Gate::Ask,
        };
        *self == Gate::Running
    }
    fn ends(&mut self, now: Instant, launcher: bool, others: bool) {
        if *self == Gate::Running && !others { *self = if launcher { Gate::HandingOver(now + HANDOVER) } else { Gate::Ask }; }
    }
}

/// Which apps are watched and opened.
struct Apps { id: String, discord: PathBuf, vinny: PathBuf }

fn apps() -> Apps {
    // Tests: stand-in apps from a folder, so the real Discord is never touched.
    match env::var_os("VINNY_RESEARCH_SWITCHER").map(PathBuf::from) {
        Some(dir) => Apps { id: format!("{AGENT}.stand-in"), discord: dir.join("Discord.app"), vinny: dir.join("Vinny.app") },
        None => Apps { id: "com.hnc.Discord".into(), discord: "/Applications/Discord.app".into(), vinny: crate::clone_path() },
    }
}

fn running(id: &str) -> Vec<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id)).to_vec()
        .into_iter().filter(|a| !a.isTerminated()).collect()
}

/// Asks every running Discord to quit, and forces those that don't.
fn close(id: String) {
    let caught: Vec<i32> = running(&id).iter().map(|a| { a.terminate(); a.processIdentifier() }).collect();
    thread::spawn(move || {
        thread::sleep(CLOSING);
        for app in running(&id) {
            if caught.contains(&app.processIdentifier()) { app.forceTerminate(); }
        }
    });
}

/// The arguments for `open`. Discord's own launcher takes the build as `--distribution`.
fn open_args(choice: isize, apps: &Apps) -> Vec<String> {
    let path = |p: &Path| p.display().to_string();
    match choice {
        0 => vec!["-a".into(), path(&apps.discord), "--args".into(), "--distribution=app".into()],
        1 => vec!["-a".into(), path(&apps.discord), "--args".into(), "--distribution=phoenix".into()],
        _ => vec!["-a".into(), path(&apps.vinny)],
    }
}

fn open(choice: isize) {
    let apps = apps();
    thread::spawn(move || {
        // `open` only brings a Discord that is still closing to the front.
        let end = Instant::now() + CLOSING * 2;
        while !running(&apps.id).is_empty() && Instant::now() < end { thread::sleep(Duration::from_millis(100)); }
        match Command::new("/usr/bin/open").args(open_args(choice, &apps)).status() {
            Ok(s) if s.success() => {}
            other => eprintln!("switcher: couldn't open the build: {other:?}"),
        }
    });
}

struct Switcher { apps: Apps, gate: Gate, window: Retained<NSWindow>, _target: Retained<Target> }
thread_local! { static SWITCHER: OnceCell<RefCell<Switcher>> = const { OnceCell::new() }; }

fn with(f: impl FnOnce(&mut Switcher)) {
    SWITCHER.with(|s| if let Some(s) = s.get() { f(&mut s.borrow_mut()) });
}

/// The Discord a notice is about, if it is one: whether it is the launcher.
fn discord(note: &NSNotification, apps: &Apps) -> Option<bool> {
    // SAFETY: AppKit's constant, set for as long as the process runs.
    let key = unsafe { NSWorkspaceApplicationKey };
    let app = note.userInfo()?.objectForKey(key)?.downcast::<NSRunningApplication>().ok()?;
    if app.bundleIdentifier()?.to_string() != apps.id { return None; }
    // An unknown path counts as the launcher: then the user is asked.
    Some(app.bundleURL().and_then(|u| u.path()).is_none_or(|p| Path::new(&p.to_string()) == apps.discord))
}

define_class!(
    // SAFETY: Stateless target. AppKit calls these on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Target;

    impl Target {
        #[unsafe(method(launched:))]
        fn launched(&self, note: &NSNotification) {
            let mut ask = None;
            with(|s| if let Some(launcher) = discord(note, &s.apps) && !s.gate.starts(Instant::now(), launcher) {
                close(s.apps.id.clone());
                ask = Some(s.window.clone());
            });
            if let Some(window) = ask { show(&window); }
        }

        #[unsafe(method(ended:))]
        fn ended(&self, note: &NSNotification) {
            with(|s| if let Some(launcher) = discord(note, &s.apps) { s.gate.ends(Instant::now(), launcher, !running(&s.apps.id).is_empty()) });
        }

        #[unsafe(method(pick:))]
        fn pick(&self, sender: &NSButton) {
            let choice = sender.tag();
            let mut window = None;
            with(|s| {
                if choice < 2 { s.gate = Gate::Picked(Instant::now() + STARTING); }
                window = Some(s.window.clone());
            });
            if let Some(window) = window { window.orderOut(None); }
            open(choice);
        }
    }
);

fn show(window: &NSWindow) {
    if !window.isVisible() { window.center(); }
    #[allow(deprecated)] // the replacement may leave a background app's window behind
    NSApplication::sharedApplication(window.mtm()).activateIgnoringOtherApps(true);
    window.makeKeyAndOrderFront(None);
    window.orderFrontRegardless();
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect { NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)) }
fn colour(rgb: u32) -> Retained<NSColor> {
    let part = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), 1.0)
}

const WIDTH: f64 = 360.0;
const HEIGHT: f64 = 366.0;

fn window(mtm: MainThreadMarker, target: &Target) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::FullSizeContentView;
    // SAFETY: kept in SWITCHER, and closing it doesn't release it.
    let window = unsafe {
        let w = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect(0.0, 0.0, WIDTH, HEIGHT), style, NSBackingStoreType::Buffered, false);
        w.setReleasedWhenClosed(false);
        w
    };
    window.setTitle(&NSString::from_str("Vinny Switcher"));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);
    window.setMovableByWindowBackground(true);
    window.setBackgroundColor(Some(&colour(0x242429)));
    window.setLevel(NSFloatingWindowLevel);

    let root = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, WIDTH, HEIGHT));
    let data = NSData::with_bytes(include_bytes!("../../../icons/out/vinny-logo-256.png"));
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let logo = NSImageView::initWithFrame(NSImageView::alloc(mtm), rect((WIDTH - 96.0) / 2.0, HEIGHT - 132.0, 96.0, 96.0));
        logo.setImage(Some(&image));
        root.addSubview(&logo);
    }
    let title = NSTextField::labelWithString(&NSString::from_str("Which build do you want to open?"), mtm);
    title.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
    title.setTextColor(Some(&NSColor::whiteColor()));
    title.setAlignment(NSTextAlignment::Center);
    title.setFrame(rect(10.0, HEIGHT - 172.0, WIDTH - 20.0, 24.0));
    root.addSubview(&title);

    for (tag, label, fill) in [(0, "Discord Electron", 0x5c5e66), (1, "Discord Phoenix", 0xc9353b), (2, "Vinny", 0x5865f2)] {
        let frame = rect(24.0, 132.0 - 54.0 * tag as f64, WIDTH - 48.0, 44.0);
        let back = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
        back.setBoxType(NSBoxType::Custom);
        back.setTitlePosition(NSTitlePosition::NoTitle);
        back.setBorderWidth(0.0);
        back.setCornerRadius(8.0);
        back.setFillColor(&colour(fill));
        root.addSubview(&back);
        let button = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
        button.setBordered(false);
        button.setTitle(&NSString::from_str(label));
        button.setFont(Some(&NSFont::boldSystemFontOfSize(15.0)));
        button.setContentTintColor(Some(&NSColor::whiteColor()));
        button.setTag(tag);
        // SAFETY: `pick:` takes an NSButton, and SWITCHER keeps the target.
        unsafe {
            button.setTarget(Some(target));
            button.setAction(Some(sel!(pick:)));
        }
        root.addSubview(&button);
    }
    window.setContentView(Some(&root));
    window
}

fn watch() -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // SAFETY: NSObject's plain init.
    let target: Retained<Target> = unsafe { msg_send![Target::alloc(mtm), init] };
    let apps = apps();
    // A Discord that is already open stays open.
    let gate = if running(&apps.id).is_empty() { Gate::Ask } else { Gate::Running };
    let centre = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: both selectors take the notification; SWITCHER keeps the target for good.
    unsafe {
        centre.addObserver_selector_name_object(&target, sel!(launched:), Some(NSWorkspaceDidLaunchApplicationNotification), None);
        centre.addObserver_selector_name_object(&target, sel!(ended:), Some(NSWorkspaceDidTerminateApplicationNotification), None);
    }
    let window = window(mtm, &target);
    SWITCHER.with(|s| { let _ = s.set(RefCell::new(Switcher { apps, gate, window, _target: target })); });
    app.run();
    Ok(())
}

fn agent_plist(vinny: &Path) -> String {
    let path = vinny.display().to_string().replace('&', "&amp;").replace('<', "&lt;");
    format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{AGENT}</string>
<key>ProgramArguments</key><array><string>{path}</string><string>switcher</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>
<key>ProcessType</key><string>Interactive</string>
</dict></plist>
"#)
}

fn agent(on: bool) -> Result<(), String> {
    let plist = crate::home().join("Library/LaunchAgents").join(format!("{AGENT}.plist"));
    let uid = Command::new("/usr/bin/id").arg("-u").output().map_err(|e| e.to_string())?;
    let domain = format!("gui/{}", String::from_utf8_lossy(&uid.stdout).trim());
    let service = format!("{domain}/{AGENT}");
    // Fails when it isn't running, which is fine.
    let _ = Command::new("/bin/launchctl").args(["bootout", &service]).output();
    if !on {
        if plist.exists() { fs::remove_file(&plist).map_err(|e| format!("{}: {e}", plist.display()))?; }
        println!("The switcher is off.");
        return Ok(());
    }
    let vinny = crate::support().join("vinny");
    if !vinny.exists() { return Err(format!("{} is missing: run cargo xtask install", vinny.display())); }
    fs::create_dir_all(plist.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&plist, agent_plist(&vinny)).map_err(|e| format!("{}: {e}", plist.display()))?;
    // The old one may need a moment to go.
    let mut result = Ok(());
    for _ in 0..10 {
        result = crate::run(Command::new("/bin/launchctl").args(["bootstrap", &domain]).arg(&plist));
        if result.is_ok() { break; }
        thread::sleep(Duration::from_millis(300));
    }
    result?;
    println!("The switcher is on: starting Discord asks which build to open. Turn it off with `vinny switcher off`.");
    Ok(())
}

pub fn run(arg: Option<&str>) -> Result<(), String> {
    match arg {
        None => watch(),
        Some("on") => agent(true),
        Some("off") => agent(false),
        Some(_) => Err("usage: vinny switcher [on|off]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_open_is_asked_about() {
        let now = Instant::now();
        let mut gate = Gate::Ask;
        for _ in 0..3 {
            assert!(!gate.starts(now, true));
            gate.ends(now, true, false);
            assert!(!gate.starts(now, true), "closing a caught Discord lets nothing through");
            gate = Gate::Picked(now + STARTING);
            assert!(gate.starts(now, true) && gate.starts(now + STARTING * 2, false), "picked, and still open");
            gate.ends(now, true, true);
            assert_eq!(gate, Gate::Running, "another one is still open");
            gate.ends(now, true, false);
        }
        assert!(!gate.starts(now, true), "reopened at once");

        gate = Gate::Picked(now + STARTING);
        assert!(!gate.starts(now + STARTING, true), "the picked one never came");
    }

    #[test]
    fn the_launcher_may_hand_over_once() {
        let now = Instant::now();
        let mut gate = Gate::Running;
        gate.ends(now, true, false);
        let mut late = gate;
        assert!(gate.starts(now, false));
        assert!(!late.starts(now + HANDOVER, false));
        gate.ends(now, false, false);
        assert!(!gate.starts(now, false) && !gate.starts(now, true));
    }

    #[test]
    fn each_button_opens_its_build() {
        let apps = Apps { id: String::new(), discord: "/d".into(), vinny: "/v".into() };
        assert_eq!(open_args(0, &apps), ["-a", "/d", "--args", "--distribution=app"]);
        assert_eq!(open_args(1, &apps), ["-a", "/d", "--args", "--distribution=phoenix"]);
        assert_eq!(open_args(2, &apps), ["-a", "/v"]);
    }
}
