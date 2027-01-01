//! Vinny Installer: one window that installs Vinny, or takes it out. The page is HTML in
//! macOS's own web view, so it looks like the website; it has no scripts and loads nothing
//! from the internet. `cargo xtask installer` makes the app.
mod page;
mod setup;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::{ns_string, NSNotification, NSURL, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::*;
use page::{Action, Screen};
use std::cell::{Cell, OnceCell, RefCell};

struct Ivars {
    window: OnceCell<Retained<NSWindow>>,
    web: OnceCell<Retained<WKWebView>>,
    screen: RefCell<Screen>,
    /// The user has chosen Discord's folder, which lets this app into it.
    chosen: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Delegate doesn't implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_launch(&self, _: &NSNotification) { self.build(); }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn closes_with_window(&self, _: &NSApplication) -> bool { true }
    }

    unsafe impl WKNavigationDelegate for Delegate {
        /// Lets in only the pages `show` loads. A button is a link, and never followed.
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(&self, _: &WKWebView, action: &WKNavigationAction, answer: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            let (kind, link) = unsafe { (action.navigationType(), action.request().URL().and_then(|u| u.absoluteString())) };
            let ours = kind == WKNavigationType::Other;
            answer.call((if ours { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
            if kind != WKNavigationType::LinkActivated { return; }
            let Some(action) = link.and_then(|l| Action::from_link(&l.to_string())) else { return };
            // After this answer, not inside it: the folder panel waits for its user.
            later(move |delegate| delegate.press(action));
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { window: OnceCell::new(), web: OnceCell::new(), screen: RefCell::new(Screen::Start { installed: setup::installed() }), chosen: Cell::new(false) });
        unsafe { msg_send![super(this), init] }
    }

    fn build(&self) {
        let mtm = self.mtm();
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(820.0, 400.0));
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
        let window = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, style, NSBackingStoreType::Buffered, false) };
        // The title bar is the website's top bar.
        let bar = NSColor::colorWithSRGBRed_green_blue_alpha(29.0 / 255.0, 32.0 / 255.0, 33.0 / 255.0, 1.0);
        unsafe {
            window.setReleasedWhenClosed(false);
            window.setAppearance(NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua).as_deref());
        }
        window.setTitle(ns_string!("Vinny Installer"));
        window.setTitlebarAppearsTransparent(true);
        window.setBackgroundColor(Some(&bar));

        let web = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            config.defaultWebpagePreferences().setAllowsContentJavaScript(false);
            config.preferences().setTabFocusesLinks(true);
            let web = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config);
            web.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            web.setUnderPageBackgroundColor(Some(&bar));
            web
        };
        window.setContentView(Some(&web));
        window.center();
        window.makeKeyAndOrderFront(None);
        let _ = (self.ivars().window.set(window), self.ivars().web.set(web));
        let first = self.ivars().screen.borrow().clone();
        self.show(first);
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }

    fn show(&self, screen: Screen) {
        if let Some(web) = self.ivars().web.get() { unsafe { web.loadHTMLString_baseURL(&NSString::from_str(&screen.html()), None); } }
        *self.ivars().screen.borrow_mut() = screen;
    }

    fn press(&self, action: Action) {
        if !self.ivars().screen.borrow().offers(action) { return; }
        match action {
            Action::Settings => return setup::open_privacy_settings(),
            Action::Folder => return self.choose_folder(),
            _ => self.start(action),
        }
    }

    /// macOS lets an app into a folder that its user picks in this panel.
    fn choose_folder(&self) {
        let Screen::ChooseFolder(action) = *self.ivars().screen.borrow() else { return };
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&setup::discord().to_string_lossy()))));
        panel.setMessage(Some(ns_string!("Let Vinny Installer into this folder, where Discord keeps Phoenix.")));
        panel.setPrompt(Some(ns_string!("Allow")));
        if panel.runModal() != NSModalResponseOK { return; }
        self.ivars().chosen.set(true);
        self.start(action);
    }

    fn start(&self, action: Action) {
        let chosen = self.ivars().chosen.get();
        self.show(Screen::Working(action));
        std::thread::spawn(move || {
            let next = setup::run(action, chosen);
            later(move |delegate| match next {
                Some(screen) => delegate.show(screen),
                None => NSApplication::sharedApplication(delegate.mtm()).terminate(None),
            });
        });
    }
}

/// Runs `f` on the main thread, once it is free.
fn later(f: impl FnOnce(&Delegate) + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        let app = NSApplication::sharedApplication(MainThreadMarker::new().expect("the main queue runs on the main thread"));
        if let Some(delegate) = app.delegate().and_then(|d| { let d: Retained<AnyObject> = d.into(); d.downcast::<Delegate>().ok() }) { f(&delegate); }
    });
}

/// Only what the keyboard needs: Cmd+Q, Cmd+W, and Cmd+C for an error.
fn menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    for (title, items) in [
        ("Vinny Installer", [("Quit Vinny Installer", sel!(terminate:), "q")].as_slice()),
        ("Edit", &[("Copy", sel!(copy:), "c")]),
        ("Window", &[("Close", sel!(performClose:), "w")]),
    ] {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for (name, action, key) in items {
            unsafe { menu.addItemWithTitle_action_keyEquivalent(&NSString::from_str(name), Some(*action), &NSString::from_str(key)); }
        }
        let item = NSMenuItem::new(mtm);
        item.setSubmenu(Some(&menu));
        bar.addItem(&item);
    }
    bar
}

fn main() {
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.setMainMenu(Some(&menu(mtm)));
    let delegate = Delegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
}
