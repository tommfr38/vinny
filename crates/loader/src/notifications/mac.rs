//! AppKit overlays on the Discord content view. All view ownership, button
//! callbacks and timers stay on the main queue, independent of the settings UI.
use super::{Notice, Update};
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSAutoresizingMaskOptions as Resize, NSBox, NSBoxType,
    NSButton, NSColor, NSFont, NSImage, NSImageView, NSTextField, NSTitlePosition, NSView,
};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::time::Duration;

const WIDTH: f64 = 348.0;
const MARGIN: f64 = 16.0;
const GAP: f64 = 10.0;

thread_local! {
    static STACK: RefCell<Stack> = RefCell::default();
}

#[derive(Default)]
struct Stack {
    next_id: isize,
    entries: Vec<Entry>,
    retrying: bool,
}

struct Entry {
    id: isize,
    notice: Notice,
    view: Option<Retained<NSView>>,
}

pub(super) fn post(notice: Notice) {
    DispatchQueue::main().exec_async(move || {
        STACK.with_borrow_mut(|stack| {
            stack.push(notice);
            stack.layout();
        });
    });
}

impl Stack {
    fn push(&mut self, notice: Notice) {
        self.next_id += 1;
        let entry = Entry { id: self.next_id, notice, view: None };
        if entry.notice.update.is_none() {
            self.entries.push(entry);
            return;
        }
        // Pin one updater card to the bottom. A later check must never
        // downgrade an installed update to "available" before the restart.
        if let Some(first) = self.entries.first() {
            if first.notice.update == Some(Update::Installed) || first.notice.update == entry.notice.update { return; }
            if first.notice.update == Some(Update::Available) { self.remove(first.id); }
        }
        self.entries.insert(0, entry);
    }

    fn remove(&mut self, id: isize) {
        if let Some(i) = self.entries.iter().position(|e| e.id == id) {
            if let Some(view) = self.entries.remove(i).view { view.removeFromSuperview(); }
        }
    }

    fn layout(&mut self) {
        if self.entries.is_empty() { return; }
        let Some(mtm) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(mtm);
        // An inactive application can have a visible window but no mainWindow.
        let window = app.mainWindow().filter(|w| w.isVisible()).or_else(|| {
            app.windows().to_vec().into_iter()
                .filter(|w| w.isVisible() && w.canBecomeMainWindow())
                .max_by_key(|w| { let size = w.frame().size; (size.width * size.height) as usize })
        });
        let Some(parent) = window.and_then(|w| w.contentView()) else {
            // The updater may finish before Discord has made a window.
            if !self.retrying {
                self.retrying = true;
                after(Duration::from_millis(500), || STACK.with_borrow_mut(|s| {
                    s.retrying = false;
                    s.layout();
                }));
            }
            return;
        };
        let size = parent.bounds().size;
        let flipped = parent.isFlipped();
        let mut bottom = MARGIN;
        // At most three cards plus one displaced by a newly pinned update.
        for (index, entry) in self.entries.iter_mut().take(4).enumerate() {
            if index >= 3 || (index > 0 && bottom + 120.0 > size.height) {
                if let Some(view) = entry.view.take() {
                    view.removeFromSuperview();
                    // Invalidate any timer from the previous presentation.
                    self.next_id += 1;
                    entry.id = self.next_id;
                }
                continue;
            }
            let view = entry.view.get_or_insert_with(|| {
                let id = entry.id;
                let view = card(mtm, id, &entry.notice);
                // Start the timer only when the card actually reaches the screen.
                if let Some(timeout) = entry.notice.timeout {
                    after(timeout, move || handle(id, false));
                }
                view
            });
            let h = view.frame().size.height;
            let y = if flipped { size.height - bottom - h } else { bottom };
            view.setFrameOrigin(NSPoint::new(size.width - WIDTH - MARGIN, y));
            view.setAutoresizingMask(Resize::ViewMinXMargin |
                if flipped { Resize::ViewMinYMargin } else { Resize::ViewMaxYMargin });
            if view.window() != parent.window() {
                parent.addSubview(view);
                if entry.notice.update.is_some() && view.window().is_some() {
                    let f = view.frame();
                    let right = size.width - f.origin.x - f.size.width;
                    let inset = if flipped { size.height - f.origin.y - f.size.height } else { f.origin.y };
                    crate::log(&format!("updater: attached notification to Discord window ({right}pt right, {inset}pt bottom)"));
                }
            }
            bottom += h + GAP;
        }
    }
}

fn after(delay: Duration, f: impl FnOnce() + Send + 'static) {
    if let Ok(when) = DispatchTime::try_from(delay) {
        let _ = DispatchQueue::main().after(when, f);
    }
}

fn handle(id: isize, body: bool) {
    STACK.with_borrow_mut(|s| {
        let Some(entry) = s.entries.iter().find(|e| e.id == id) else { return };
        if body && let Some(update) = entry.notice.update {
            if update == Update::Installed { crate::native::restart(); }
            return;
        }
        s.remove(id);
        s.layout();
    });
}

define_class!(
    // SAFETY: Stateless target. AppKit sends these actions on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct VinnyNotificationTarget;

    impl VinnyNotificationTarget {
        #[unsafe(method(vinnyDismiss:))]
        fn dismiss(&self, sender: &NSButton) { handle(sender.tag(), false); }

        #[unsafe(method(vinnyActivate:))]
        fn activate(&self, sender: &NSButton) { handle(sender.tag(), true); }
    }
);

fn button(mtm: MainThreadMarker, id: isize, frame: NSRect, body: bool, label: &str) -> Retained<NSButton> {
    thread_local! {
        static TARGET: std::cell::OnceCell<Retained<VinnyNotificationTarget>> = const { std::cell::OnceCell::new() };
    }
    let b = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
    b.setBordered(false);
    b.setTitle(&NSString::from_str(""));
    b.setRefusesFirstResponder(true);
    b.setTag(id);
    b.setAccessibilityLabel(Some(&NSString::from_str(label)));
    // SAFETY: NSObject's default init, and a retained target for both selectors
    // above. Only these buttons use this target and both pass an NSButton.
    TARGET.with(|slot| unsafe {
        let target = slot.get_or_init(|| msg_send![VinnyNotificationTarget::alloc(mtm), init]);
        b.setTarget(Some(target));
        b.setAction(Some(if body { sel!(vinnyActivate:) } else { sel!(vinnyDismiss:) }));
    });
    b
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn color(name: &str, fallback: u32) -> Retained<NSColor> {
    let [r, g, b, a] = crate::theme::colour(name).unwrap_or(fallback).to_be_bytes();
    NSColor::colorWithSRGBRed_green_blue_alpha(
        r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, a as f64 / 255.0,
    )
}

fn card(mtm: MainThreadMarker, id: isize, notice: &Notice) -> Retained<NSView> {
    let left = 58.0;
    let width = WIDTH - left - 40.0;
    let body = notice.body.as_deref().filter(|s| !s.is_empty()).map(|text| {
        let label = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
        label.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        label.setTextColor(Some(&color("text-muted", 0xc4c6ceff)));
        label.setMaximumNumberOfLines(4);
        label.setPreferredMaxLayoutWidth(width);
        let height = label.fittingSize().height.ceil().clamp(17.0, 68.0);
        label.setFrame(rect(left, 14.0, width, height));
        label
    });
    let h = body.as_ref().map_or(60.0, |b| 52.0 + b.frame().size.height);
    let frame = rect(0.0, 0.0, WIDTH, h);
    let root = NSView::initWithFrame(NSView::alloc(mtm), frame);
    root.setWantsLayer(true);
    let bg = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    bg.setBoxType(NSBoxType::Custom);
    bg.setTitlePosition(NSTitlePosition::NoTitle);
    bg.setCornerRadius(12.0);
    bg.setFillColor(&color("background-surface-higher", 0x242429ff));
    bg.setBorderColor(&color("border-subtle", 0x48484fff));
    bg.setBorderWidth(1.0);
    root.addSubview(&bg);

    let data = NSData::with_bytes(include_bytes!("../../../vinny/assets/logo-64.png"));
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let logo = NSImageView::initWithFrame(NSImageView::alloc(mtm), rect(14.0, h - 46.0, 32.0, 32.0));
        logo.setImage(Some(&image));
        root.addSubview(&logo);
    }
    let title = NSTextField::labelWithString(&NSString::from_str(&notice.title), mtm);
    title.setFont(Some(&NSFont::boldSystemFontOfSize(15.0)));
    title.setTextColor(Some(&color("text-default", 0xf6f6f8ff)));
    title.setFrame(rect(left, if body.is_some() { h - 34.0 } else { 20.0 }, width, 20.0));
    root.addSubview(&title);
    if let Some(label) = body { root.addSubview(&label); }

    // Sibling buttons: a click on × never propagates to the restart action.
    if notice.update != Some(Update::Available) {
        let action = if notice.update == Some(Update::Installed) { "Restart Discord" } else { "Dismiss notification" };
        let hit = button(mtm, id, frame, true, action);
        hit.setTransparent(true);
        root.addSubview(&hit);
    }
    let close = button(mtm, id, rect(WIDTH - 36.0, h - 36.0, 28.0, 28.0), false, "Dismiss notification");
    let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str("xmark"), None);
    close.setImage(icon.as_deref());
    close.setContentTintColor(Some(&color("interactive-icon-default", 0xc4c6ceff)));
    root.addSubview(&close);
    root
}
