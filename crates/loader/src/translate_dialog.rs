//! Translate's "Translate" dialog (Vencord's `TranslateModal`), its button in the message bar
//! (drawn by `composer.rs`), and the question asked once when that button turns Auto Translate on.
//!
//! Stable 2.0.102170; research and what is a guess: `vault/Research/Translate Dialog.md`.
//!
//! - **Drawn** over the window like Vinny's other dialogs, by the root's draw (`question.rs`).
//! - **Changes** are saved at once, through the settings page's own rows (`native.rs`), which
//!   the plugin reads at each use.
//! - **Keys and the wheel** come from an AppKit monitor that is there only while the dialog is
//!   open (`overlay.rs`). A list is scrolled by Vinny, so that it can open on the language chosen
//!   and follow the arrow keys.

#![allow(unsafe_op_in_unsafe_fn)]

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use vinny::core::Question;
use vinny::plugins::translate;

use crate::composer::themed;
use crate::overlay::{self, from_queue, lock, pressable, shown, stop_input, take_input, Button, Input, Key};
use crate::ui;

const PLUGIN: &str = "Translate";
const AUTO: &str = "autoTranslate";
const DISMISSED: &str = "dismissedAutoTranslateAlert";
/// The four lists, top to bottom: the setting, its description as Vencord's heading, and whether
/// "Detect language" is in it (Vencord's `includeAuto`).
const LISTS: [(&str, &str, bool); 4] = [
    ("receivedInput", "Language incoming messages are translated from", true),
    ("receivedOutput", "Language incoming messages are translated to", false),
    ("sentInput", "Language your messages are translated from", true),
    ("sentOutput", "Language your messages are translated to", false),
];
const AUTO_TEXT: &str = "Automatically translate your messages before sending. You can also Shift+click or right-click the translate button to toggle this";

type Language = (&'static str, &'static str);

fn say(line: &str) { crate::log(&format!("translate dialog: {line}")); }

/// Whether the dialog can be drawn on this build.
pub fn ready() -> bool { crate::question::can_ask() }

/// Whether the plugin runs.
pub fn enabled() -> bool { crate::native::plugins().into_iter().any(|r| r.name == PLUGIN && r.works && r.enabled) }

/// Whether Auto Translate is on.
pub fn auto() -> bool { crate::native::named_setting(PLUGIN, AUTO) == Some(true) }

// ------------------------------------------------------------------ the lists

/// The nth list, of a service (Vencord's `getLanguages`).
fn languages(service: &str, list: usize) -> &'static [Language] {
    let all = translate::languages(service);
    // Vencord's `options.shift()`: "Detect language" comes first in each.
    if LISTS[list].2 { all } else { all.get(1..).unwrap_or(&[]) }
}

/// The nth list of the service chosen now.
fn languages_now(list: usize) -> &'static [Language] { languages(&crate::native::text_setting(PLUGIN, "service"), list) }

/// `text` as it is looked for: lower case, and without accents, as `match-sorter` does (only those
/// a keyboard for Latin letters has: "bokmal" finds "Bokmål").
fn plain(text: &str) -> String {
    text.to_lowercase().chars().map(|c| match c {
        'à'..='å' => 'a', 'ç' => 'c', 'è'..='ë' => 'e', 'ì'..='ï' => 'i', 'ñ' => 'n', 'ò'..='ö' | 'ø' => 'o', 'ù'..='ü' => 'u', 'ý' | 'ÿ' => 'y',
        c => c,
    }).collect()
}

/// How well `label` answers `query`, both [`plain`]: the tiers of `match-sorter`, best first.
/// `None`: not at all.
fn rank(label: &str, query: &str) -> Option<f32> {
    if query.chars().count() > label.chars().count() { return None; }
    if label == query { return Some(6.0); }
    if label.starts_with(query) { return Some(5.0); }
    if label.contains(&format!(" {query}")) { return Some(4.0); }
    if label.contains(query) { return Some(3.0); }
    if query.chars().count() == 1 { return None; }
    let initials: String = label.split([' ', '-']).filter_map(|w| w.chars().next()).collect();
    if initials.contains(query) { return Some(2.0); }
    // Its letters in order, closer together the better.
    let (mut first, mut last, mut letters) = (None, 0, label.chars().enumerate());
    for q in query.chars() {
        let (i, _) = letters.find(|&(_, c)| c == q)?;
        first.get_or_insert(i);
        last = i;
    }
    Some(1.0 + 1.0 / (last - first.unwrap_or(0)).max(1) as f32)
}

/// What a list shows for what is typed.
fn matching(languages: &[Language], query: &str) -> Vec<Language> {
    let query = plain(query.trim_start());
    if query.is_empty() { return languages.to_vec(); }
    let mut found: Vec<(f32, Language)> = languages.iter().filter_map(|&l| Some((rank(&plain(l.1), &query)?, l))).collect();
    // As good as each other: in the list's order.
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().map(|f| f.1).collect()
}

// ------------------------------------------------------------------ the dialog's state

/// Vencord's `maxVisibleItems`.
const VISIBLE: usize = 5;
const ROW: f32 = 40.0;

/// What the keyboard is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop { List(usize), Switch, Close }
const STOPS: [Stop; 6] = [Stop::List(0), Stop::List(1), Stop::List(2), Stop::List(3), Stop::Switch, Stop::Close];

/// The list that is open.
#[derive(Clone, Debug, PartialEq)]
struct Menu {
    list: usize,
    /// What was in it as it opened: `at` and `scroll` are places in these.
    languages: &'static [Language],
    query: String,
    /// The one the arrow keys are on.
    at: usize,
    /// How far it is scrolled, in pixels.
    scroll: f32,
    /// Over its field, where there is no room under it.
    above: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Form { stop: Stop, ring: bool, menu: Option<Menu> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome { Nothing, Redraw, Close, Pick(usize, Language), Switch }

impl Menu {
    fn new(list: usize, languages: &'static [Language], now: Option<Language>, above: bool) -> Menu {
        let at = now.and_then(|n| languages.iter().position(|l| *l == n)).unwrap_or(0);
        let mut menu = Menu { list, languages, query: String::new(), at, scroll: 0.0, above };
        // The chosen one in the middle.
        menu.scroll_to((at as f32 - (VISIBLE / 2) as f32) * ROW);
        menu
    }
    fn found(&self) -> Vec<Language> { matching(self.languages, &self.query) }
    fn scroll_to(&mut self, to: f32) {
        self.scroll = to.clamp(0.0, (self.found().len() as f32 - VISIBLE as f32).max(0.0) * ROW);
    }
    /// The arrow keys: one on, and in view.
    fn go(&mut self, by: isize) {
        self.at = self.at.saturating_add_signed(by).min(self.found().len().saturating_sub(1));
        let top = self.at as f32 * ROW;
        self.scroll_to(self.scroll.clamp((top - (VISIBLE - 1) as f32 * ROW).max(0.0), top));
    }
    fn type_in(&mut self, change: impl FnOnce(&mut String)) {
        change(&mut self.query);
        (self.at, self.scroll) = (0, 0.0);
    }
}

impl Form {
    fn new() -> Form { Form { stop: Stop::List(0), ring: false, menu: None } }

    /// Closes a list that is another service's: the service was changed meanwhile, so what is on
    /// screen isn't what can be chosen any more. True: it did.
    fn follow(&mut self, look: &Look) -> bool {
        self.menu.take_if(|m| look.lists[m.list] != m.languages).is_some()
    }

    /// Opens a list, or closes it.
    fn toggle(&mut self, list: usize, look: &Look) {
        self.menu = match &self.menu {
            Some(m) if m.list == list => None,
            _ => Some(Menu::new(list, look.lists[list], look.now[list], look.above[list])),
        };
    }

    fn key(&mut self, key: Key, look: &Look) -> Outcome {
        self.ring = true;
        if self.follow(look) { return Outcome::Redraw; }
        if let Some(menu) = &mut self.menu {
            match key {
                // Escape closes what is on top first.
                Key::Escape => self.menu = None,
                Key::Tab { .. } => { self.menu = None; return self.key(key, look); }
                Key::Enter => match menu.found().get(menu.at) {
                    Some(&l) => { let list = menu.list; self.menu = None; return Outcome::Pick(list, l); }
                    None => return Outcome::Nothing,
                },
                Key::Up => menu.go(-1),
                Key::Down | Key::OpenCalendar => menu.go(1),
                Key::PageUp => menu.go(-(VISIBLE as isize)),
                Key::PageDown => menu.go(VISIBLE as isize),
                Key::Erase if !menu.query.is_empty() => menu.type_in(|q| { q.pop(); }),
                Key::Space if !menu.query.is_empty() => menu.type_in(|q| q.push(' ')),
                Key::Char(c) if menu.query.len() < 64 => menu.type_in(|q| q.push(c)),
                _ => return Outcome::Nothing,
            }
            return Outcome::Redraw;
        }
        match (key, self.stop) {
            (Key::Escape, _) => return Outcome::Close,
            (Key::Tab { back }, _) => {
                let i = STOPS.iter().position(|&s| s == self.stop).unwrap_or(0);
                self.stop = STOPS[(i + if back { STOPS.len() - 1 } else { 1 }) % STOPS.len()];
            }
            (Key::Enter | Key::Space | Key::Down | Key::Up | Key::OpenCalendar, Stop::List(i)) => self.toggle(i, look),
            // Typing on a list opens it on what is typed.
            (Key::Char(c), Stop::List(i)) => {
                self.toggle(i, look);
                if let Some(m) = &mut self.menu { m.type_in(|q| q.push(c)); }
            }
            (Key::Enter | Key::Space, Stop::Switch) => return Outcome::Switch,
            (Key::Enter | Key::Space, Stop::Close) => return Outcome::Close,
            _ => return Outcome::Nothing,
        }
        Outcome::Redraw
    }

    /// A press inside the dialog.
    fn press(&mut self, action: u64, look: &Look) -> Outcome {
        self.ring = false;
        let n = (action & 0xffff) as usize;
        if self.follow(look) && !matches!(action, CLOSE | AROUND | SWITCH) { return Outcome::Redraw; }
        match action & !0xffff {
            CLOSE | AROUND => return Outcome::Close,
            // Beside an open list: it closes.
            CARD => { if self.menu.take().is_none() { return Outcome::Nothing; } }
            FIELD if n < LISTS.len() => { self.stop = Stop::List(n); self.toggle(n, look); }
            ITEM => {
                let Some((list, l)) = self.menu.as_ref().and_then(|m| Some((m.list, *m.found().get(n)?))) else { return Outcome::Nothing };
                self.menu = None;
                return Outcome::Pick(list, l);
            }
            SWITCH => { self.menu = None; self.stop = Stop::Switch; return Outcome::Switch; }
            _ => return Outcome::Nothing,
        }
        Outcome::Redraw
    }
}

/// What the dialog is over: the chosen service's lists, the languages chosen now, and which lists
/// have no room under their field and open upwards.
struct Look { lists: [&'static [Language]; 4], now: [Option<Language>; 4], above: [bool; 4] }

impl Look {
    /// `saved`: the plugin's settings.
    fn of(saved: impl Fn(&str) -> String, above: [bool; 4]) -> Look {
        let service = saved("service");
        let lists: [&'static [Language]; 4] = std::array::from_fn(|i| languages(&service, i));
        // `None`: a language the list hasn't, for which Vencord shows its placeholder (Kagi has no
        // "en"). DeepL's "" is a language like the others: "Detect language".
        let now = std::array::from_fn(|i| { let code = saved(LISTS[i].0); lists[i].iter().find(|l| l.0 == code).copied() });
        Look { lists, now, above }
    }
    fn saved(above: [bool; 4]) -> Look { Look::of(|key| crate::native::text_setting(PLUGIN, key), above) }
    /// On Discord's UI thread.
    fn now(tight: bool) -> Look {
        let height = if cfg!(test) { None } else { overlay::key_window_height() };
        Look::saved(std::array::from_fn(|i| height.is_some_and(|h| opens_up(h, i, tight))))
    }
}

struct Dialog {
    window: u64,
    app: u64,
    /// Its `NSWindow`'s number, whose keys it takes.
    ns_window: isize,
    /// Opened by the bar's button: it goes when the plugin is switched off. The settings page
    /// opens it whether the plugin runs or not, as Vencord's does.
    from_bar: bool,
    /// Less room between its parts, in a small window.
    tight: bool,
    form: Form,
    since: Instant,
    going: Option<Instant>,
}
static DIALOG: Mutex<Option<Dialog>> = Mutex::new(None);
/// The dialog is on screen somewhere.
static ACTIVE: AtomicBool = AtomicBool::new(false);

// ------------------------------------------------------------------ presses

/// Presses: a tag none of Vinny's other actions has, then which (and which one of them).
const TAG: u64 = 0x5452_414e_0000_0000;
const CLOSE: u64 = TAG | 0x1_0000;
const AROUND: u64 = TAG | 0x2_0000;
const CARD: u64 = TAG | 0x3_0000;
const FIELD: u64 = TAG | 0x4_0000;
const ITEM: u64 = TAG | 0x5_0000;
const SWITCH: u64 = TAG | 0x6_0000;
/// The open list itself, which does nothing.
const MENU: u64 = TAG | 0x7_0000;
/// The bar's button: `BAR | n`, the n-th bar.
const BAR: u64 = TAG | 0x8_0000;

/// Whether a press is the dialog's or its button's.
pub fn owns(action: u64) -> bool { action & 0xffff_ffff_0000_0000 == TAG }

/// The action of the button in the bar being drawn.
///
/// # Safety
/// From the bar's draw, with its arguments.
pub unsafe fn button_action(pane: u64, window: u64, cx: u64) -> Option<u64> { Some(BAR | overlay::bar(pane, window, cx)? as u64) }

/// Its presses, with gpui's window and app.
pub fn clicked(action: u64, window: u64, app: u64) {
    let done = catch_unwind(AssertUnwindSafe(|| unsafe {
        if action & !0xffff == BAR { return bar_pressed((action & 0xffff) as usize, window, app); }
        // The settings are read before the dialog is locked, so neither ever waits for the other.
        let Some(tight) = lock(&DIALOG).as_ref().map(|d| d.tight) else { return };
        let look = Look::now(tight);
        let outcome = {
            let mut dialog = lock(&DIALOG);
            let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app && d.going.is_none()) else { return };
            d.form.press(action, &look)
        };
        act(outcome, window, app);
    }));
    if done.is_err() { say("a press failed; nothing was done"); }
}

/// What a press of the bar's button does: Vencord's `onClick` and `onContextMenu`.
fn asks(button: Button) -> Option<bool> {
    match button {
        Button::Left { shift: false } => Some(false),
        Button::Left { shift: true } | Button::Right => Some(true),
        Button::Other => None,
    }
}

unsafe fn bar_pressed(bar: usize, window: u64, app: u64) {
    if !enabled() || overlay::bar_pane(bar, window, app).is_none() { return; }
    match asks(overlay::pressed_with()) {
        Some(true) => toggle(window, app),
        Some(false) => open(window, app, true),
        None => {}
    }
}

/// Vencord's `toggle`: turning it on asks once whether that was meant.
unsafe fn toggle(window: u64, app: u64) {
    let Some(on) = crate::native::toggle_named_setting(PLUGIN, AUTO) else { return };
    say(if on { "Auto Translate on, from the button" } else { "Auto Translate off, from the button" });
    overlay::redraw_bars(app);
    if on && !dismissed() { crate::question::tell(ENABLED, OWN, window, app); }
}

/// Vencord's `AutoTranslateConfirmModal`.
const ENABLED: Question = Question {
    title: "Vinny Auto-Translate Enabled",
    subtitle: Some("You just enabled Auto Translate! Any message will automatically be translated before being sent."),
    body: None,
    confirm: "Disable Auto-Translate",
    cancel: "Got it",
    critical: false,
    dont_show_again: None,
    resend: false,
    by: PLUGIN,
};
const OWN: crate::question::Own = crate::question::Own { ticked: dismissed, tick: dismiss, confirm: disable };

fn dismissed() -> bool { crate::native::text_setting(PLUGIN, DISMISSED) == "true" }
fn dismiss(yes: bool) { crate::native::set_text_setting(PLUGIN, DISMISSED, if yes { "true" } else { "" }.into()); }
fn disable(_: u64, app: u64) {
    crate::native::set_named_setting(PLUGIN, AUTO, false);
    unsafe { overlay::redraw_bars(app) };
}

/// The settings page's button.
pub fn settings_button() -> crate::drive::Button {
    let on = ready();
    crate::drive::Button { label: "Customize", enabled: on, danger: false, line: (!on).then(|| "Not available on this version of Discord.".into()) }
}

/// The settings page's button was pressed, with gpui's window and app.
pub fn open_from_settings(window: u64, app: u64) {
    if catch_unwind(AssertUnwindSafe(|| unsafe { open(window, app, false) })).is_err() { say("it didn't open"); }
}

unsafe fn open(window: u64, app: u64, from_bar: bool) {
    if !ready() || !crate::question::knows(window, app) { return say("not opened: Vinny can't draw over this window"); }
    if lock(&DIALOG).as_ref().is_some_and(|d| d.window == window && d.going.is_none()) { return; }
    let tight = overlay::key_window_height().is_some_and(|h| h < card_height(false) + 16.0);
    *lock(&DIALOG) = Some(Dialog { window, app, ns_window: overlay::key_window_number(), from_bar, tight, form: Form::new(), since: Instant::now(), going: None });
    ACTIVE.store(true, Ordering::Relaxed);
    take_input(NAME, true, taken);
    say("opened");
    redraw(window, app, from_bar);
}

/// Draws what the dialog is drawn over again: the window, or the settings (which are painted
/// after all of the window, so nothing the window's root draws can be over them).
///
/// # Safety
/// On Discord's UI thread, outside any draw, with a live window.
unsafe fn redraw(window: u64, app: u64, from_bar: bool) {
    if from_bar { crate::question::redraw(window, app) } else { crate::settings_page::redraw([0, window, app]) }
}

/// Does what a key or a press asked for.
///
/// # Safety
/// On Discord's UI thread, outside any draw, with a live window.
unsafe fn act(outcome: Outcome, window: u64, app: u64) {
    let from_bar = lock(&DIALOG).as_ref().is_none_or(|d| d.from_bar);
    match outcome {
        Outcome::Nothing => return,
        Outcome::Redraw => {}
        Outcome::Close => {
            if let Some(d) = lock(&DIALOG).as_mut().filter(|d| d.going.is_none()) { d.going = Some(Instant::now()); d.form.menu = None; }
            stop_input(NAME);
        }
        // A key's work comes a moment later: the service may have changed since.
        Outcome::Pick(list, language) if !languages_now(list).contains(&language) => say("the service was changed meanwhile; nothing was set"),
        Outcome::Pick(list, language) => {
            crate::native::set_text_setting(PLUGIN, LISTS[list].0, language.0.into());
            say(&format!("{} set", LISTS[list].0));
        }
        Outcome::Switch => {
            let on = crate::native::toggle_named_setting(PLUGIN, AUTO) == Some(true);
            say(if on { "Auto Translate on" } else { "Auto Translate off" });
            overlay::redraw_bars(app);
        }
    }
    redraw(window, app, from_bar);
}

/// Follows Translate running (the vinny thread's loop). Off: a dialog the bar's button opened goes
/// at once.
pub fn follow(running: bool) {
    static ON: AtomicBool = AtomicBool::new(false);
    if !ON.swap(running, Ordering::Relaxed) || running { return; }
    let gone = { let mut d = lock(&DIALOG); if d.as_ref().is_some_and(|d| d.from_bar) { d.take().map(|d| (d.window, d.app)) } else { None } };
    let Some((window, app)) = gone else { return };
    ACTIVE.store(false, Ordering::Relaxed);
    say("Translate was switched off; closed");
    if !cfg!(test) { dispatch2::DispatchQueue::main().exec_async(|| { let _ = catch_unwind(|| stop_input(NAME)); }); }
    overlay::redraw_soon(window, app);
}

/// Whose keys the monitor takes.
const NAME: &str = "translate dialog";

/// A key press or a turn of the wheel in the Discord window `window`. True: it was the dialog's.
fn taken(window: isize, input: Input) -> bool {
    let Some(tight) = lock(&DIALOG).as_ref().filter(|d| d.going.is_none() && d.ns_window == window && window != 0).map(|d| d.tight) else { return false };
    let look = match input { Input::Key { .. } => Some(Look::now(tight)), _ => None };
    let mut dialog = lock(&DIALOG);
    let Some(d) = dialog.as_mut().filter(|d| d.going.is_none() && d.ns_window == window) else { return false };
    if crate::question::is_open_in(d.window) { return false; }
    let outcome = match (input, look) {
        (Input::Key { key, repeat }, Some(look)) => {
            // A held Enter, Space or Escape: not again.
            if repeat && matches!(key, Key::Enter | Key::Escape) || repeat && key == Key::Space && d.form.menu.is_none() { return true; }
            d.form.key(key, &look)
        }
        (Input::Wheel(by), _) => {
            let Some(menu) = d.form.menu.as_mut() else { return false };
            let before = menu.scroll;
            menu.scroll_to(before + by);
            if menu.scroll == before { Outcome::Nothing } else { Outcome::Redraw }
        }
        _ => return false,
    };
    let (window, app) = (d.window, d.app);
    drop(dialog);
    if outcome != Outcome::Nothing { from_queue(window, app, 0, Box::new(move || unsafe { act(outcome, window, app) })); }
    true
}

// ------------------------------------------------------------------ "Auto Translate Enabled"

/// Until when the button's tooltip says so.
static TIP: Mutex<Option<Instant>> = Mutex::new(None);
/// Vencord's 2000 ms.
const TIP_FOR: Duration = Duration::from_millis(2000);

/// Whether the bar's button shows it now.
pub fn tip_open() -> bool { lock(&TIP).is_some_and(|until| Instant::now() < until) }

/// A message was translated before it was sent: the button says so for two seconds, if the plugin
/// is to. From any thread; a message sent meanwhile starts the two seconds again.
pub fn auto_translated() {
    if !enabled() || crate::native::named_setting(PLUGIN, "showAutoTranslateTooltip") != Some(true) { return; }
    *lock(&TIP) = Some(Instant::now() + TIP_FOR);
    overlay::redraw_bars_soon();
    std::thread::spawn(|| {
        std::thread::sleep(TIP_FOR + Duration::from_millis(20));
        // Not if another message came since: that one's own thread does it.
        if !tip_open() { overlay::redraw_bars_soon(); }
    });
}

// ------------------------------------------------------------------ drawing

/// Whether the root draw of `window` has the dialog to draw.
pub fn draws_in(window: u64) -> bool { open_in(window, true) }
/// Whether the settings screen of `window` has it to draw, over the plugin's popup.
pub fn draws_over_settings(window: u64) -> bool { open_in(window, false) }
fn open_in(window: u64, from_bar: bool) -> bool {
    ACTIVE.load(Ordering::Relaxed) && lock(&DIALOG).as_ref().is_some_and(|d| d.window == window && d.from_bar == from_bar)
}

/// The popup it was opened from isn't on screen any more: it goes too, or it would keep the
/// keyboard without being seen. From the settings screen's draw.
pub fn settings_gone(window: u64) {
    if !draws_over_settings(window) { return; }
    *lock(&DIALOG) = None;
    ACTIVE.store(false, Ordering::Relaxed);
    stop_input(NAME);
    say("the settings went away; closed");
}

/// Draws it over `screen`. True: draw the next frame too (a fade).
///
/// # Safety
/// From the root's or the settings screen's draw of `window`, on Discord's UI thread.
pub unsafe fn draw(screen: &mut ui::Div, window: u64, app: u64) -> bool {
    use crate::question::fade_at;
    let ms = |since: Instant| since.elapsed().as_secs_f32() * 1000.0;
    let on = enabled();
    let look = Look::saved([false; 4]);
    let (form, tight, seen, still) = {
        let mut dialog = lock(&DIALOG);
        let Some(d) = dialog.as_mut().filter(|d| d.window == window && d.app == app) else { return false };
        let (seen, still) = d.going.map_or_else(|| fade_at(ms(d.since), false), |g| fade_at(ms(g), true));
        if d.going.is_some() && still || d.from_bar && !on {
            *dialog = None;
            ACTIVE.store(false, Ordering::Relaxed);
            stop_input(NAME);
            return false;
        }
        d.form.follow(&look);
        (d.form.clone(), d.tight, seen, still)
    };
    ui::add_div(screen, dialog(&form, look.now, auto(), tight, seen));
    !still
}

const NONE: ui::Color = ui::Color(0.0, 0.0, 0.0, 0.0);
const FIELD_BACK: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.06);
const GREY: ui::Color = ui::Color(0.0, 0.0, 1.0, 0.1);
const SUBTLE: ui::Color = ui::Color(0.0, 0.0, 0.65, 1.0);
const MENU_BACK: ui::Color = ui::Color(0.0, 0.0, 0.1, 1.0);

// The card's rows, in pixels: a list opens beside its field.
const TITLE: f32 = 28.0;
const HEADING: f32 = 20.0;
const HEADING_GAP: f32 = 8.0;
const FIELD_HEIGHT: f32 = 40.0;
/// The switch's row, its description over three lines.
const SWITCH_HEIGHT: f32 = 84.0;
/// An open list's padding and border, at each end.
const MENU_EDGE: f32 = 5.0;
/// Between a list and its field.
const MENU_GAP: f32 = 4.0;

/// Vencord's `Margins.bottom16`; half of it in a small window.
fn margin(tight: bool) -> f32 { if tight { 8.0 } else { 16.0 } }
/// Where the nth field starts, from the card's top.
fn field_top(list: usize, tight: bool) -> f32 {
    crate::question::PADDING + TITLE + margin(tight) + HEADING + HEADING_GAP + list as f32 * (HEADING + HEADING_GAP + FIELD_HEIGHT + margin(tight))
}
fn card_height(tight: bool) -> f32 { field_top(LISTS.len(), tight) - HEADING - HEADING_GAP + 1.0 + margin(tight) + SWITCH_HEIGHT + crate::question::PADDING + 2.0 }
fn menu_height(found: usize) -> f32 { found.clamp(1, VISIBLE) as f32 * ROW + 2.0 * MENU_EDGE }

/// Whether the nth list goes over its field in a window this tall: where it doesn't fit under it
/// and there is more room above.
fn opens_up(window: f32, list: usize, tight: bool) -> bool {
    let top = (window - card_height(tight)) / 2.0 + field_top(list, tight);
    let below = window - top - FIELD_HEIGHT - MENU_GAP;
    below < menu_height(VISIBLE) && top - MENU_GAP > below
}

unsafe fn dialog(form: &Form, now: [Option<Language>; 4], auto: bool, tight: bool, seen: f32) -> ui::Div {
    use crate::question::{line, brand, outline, PADDING, surface, RISE, scrim, ink, WIDTH};
    let inside = WIDTH - 2.0 - 2.0 * PADDING;
    let margin = margin(tight);
    let focus = themed("border-focus", brand());
    let ring = |stop: Stop| if form.ring && form.menu.is_none() && form.stop == stop { focus } else { NONE };
    let mut shade = pressable(AROUND);
    ui::style(&mut shade).cover().flex_row().center().justify_center().background(scrim()).opacity(seen).padding_top((1.0 - seen) * 2.0 * RISE);
    let mut card = ui::column(0.0);
    ui::style(&mut card).width(WIDTH).padding(PADDING).radius(8.0).border(1.0, outline()).background(surface()).text_color(ink());
    ui::block_mouse(&mut card);
    ui::on_press(&mut card, CARD);
    let space = |card: &mut ui::Div, height: f32| unsafe { let mut s = ui::div(); ui::style(&mut s).size(1.0, height); ui::add_div(card, s); };

    let mut top = ui::div();
    ui::style(&mut top).flex_row().center().space_between().size(inside, TITLE);
    line(&mut top, "Translate", |s| { s.bold().text_size(20.0); });
    let mut cross = pressable(CLOSE);
    ui::style(&mut cross).size(24.0, 24.0).flex_row().center().justify_center().radius(4.0).border(1.0, ring(Stop::Close));
    ui::add_icon(&mut cross, "icons/XLarge.svg", 18.0, ink());
    ui::add_div(&mut top, cross);
    ui::add_div(&mut card, top);
    space(&mut card, margin);

    let (text, subtle) = (themed("text-default", ink()), themed("text-subtle", SUBTLE));
    for (i, (_, heading, _)) in LISTS.into_iter().enumerate() {
        let mut head = ui::div();
        ui::style(&mut head).flex_row().center().size(inside, HEADING).medium().text_size(16.0);
        ui::add_text(&mut head, heading);
        ui::add_div(&mut card, head);
        space(&mut card, HEADING_GAP);

        let menu = form.menu.as_ref().filter(|m| m.list == i);
        let mut field = pressable(FIELD | i as u64);
        let back = themed("input-background-default", FIELD_BACK);
        let edge = if menu.is_some() || ring(Stop::List(i)).3 > 0.0 { focus } else { themed("input-border-default", outline()) };
        ui::style(&mut field).flex_row().center().space_between().size(inside, FIELD_HEIGHT).padding_sides(0.0, 12.0).radius(8.0)
            .background(back).border(1.0, edge).text_color(text).text_size(16.0);
        let label = now[i].map_or("Select a language", |l| l.1);
        let mut value = ui::div();
        ui::style(&mut value).flex_row().center();
        let caret = |value: &mut ui::Div| unsafe { let mut c = ui::div(); ui::style(&mut c).size(1.0, 20.0).background(text); ui::add_div(value, c); };
        match menu {
            Some(m) if !m.query.is_empty() => {
                line(&mut value, shown(m.query.trim_end()), |_| {});
                // A row's text loses its spaces at the ends: they are drawn as room.
                let blanks = m.query.len() - m.query.trim_end().len();
                if blanks > 0 { let mut b = ui::div(); ui::style(&mut b).size(blanks as f32 * 4.0, 1.0); ui::add_div(&mut value, b); }
                caret(&mut value);
            }
            Some(_) => { caret(&mut value); line(&mut value, label, |s| { s.text_color(subtle); }); }
            None => line(&mut value, label, |s| { if now[i].is_none() { s.text_color(subtle); } }),
        }
        ui::add_div(&mut field, value);
        ui::add_icon(&mut field, if menu.is_some() { "icons/ChevronSmallUp.svg" } else { "icons/ChevronSmallDown.svg" }, 20.0, subtle);
        ui::add_div(&mut card, field);
        space(&mut card, margin);
    }

    let mut divider = ui::div();
    ui::style(&mut divider).size(inside, 1.0).background(themed("border-subtle", outline()));
    ui::add_div(&mut card, divider);
    space(&mut card, margin);

    let mut row = ui::div();
    ui::style(&mut row).flex_row().space_between().width(inside).radius(8.0).border(1.0, ring(Stop::Switch));
    let mut words = ui::column(4.0);
    ui::style(&mut words).width_fraction(1.0);
    line(&mut words, "Auto Translate", |s| { s.medium().text_size(16.0); });
    line(&mut words, AUTO_TEXT, |s| { s.text_size(14.0).text_color(subtle); });
    ui::add_div(&mut row, words);
    ui::add_div(&mut row, ui::switch("vinny-auto-translate", auto, SWITCH));
    ui::add_div(&mut card, row);

    if let Some(m) = &form.menu { ui::add_div(&mut card, menu(m, now[m.list], inside, tight)); }
    ui::add_div(&mut shade, card);
    shade
}

/// The open list: five languages, the chosen one ticked.
unsafe fn menu(m: &Menu, now: Option<Language>, inside: f32, tight: bool) -> ui::Div {
    use crate::question::{brand, outline, PADDING, ink};
    let found = m.found();
    let (text, subtle) = (themed("text-default", ink()), themed("text-subtle", SUBTLE));
    let field = field_top(m.list, tight);
    let top = if m.above { field - MENU_GAP - menu_height(found.len()) } else { field + FIELD_HEIGHT + MENU_GAP };
    let mut around = pressable(MENU);
    ui::style(&mut around).absolute().left(PADDING).top(top).size(inside, menu_height(found.len())).padding(MENU_EDGE - 1.0).radius(8.0)
        .border(1.0, themed("border-subtle", outline())).background(themed("background-surface-higher", MENU_BACK)).text_color(text).text_size(16.0);
    let wide = inside - 2.0 * MENU_EDGE;
    let mut view = ui::div();
    ui::style(&mut view).block().cut_off().size(wide, found.len().clamp(1, VISIBLE) as f32 * ROW);
    if found.is_empty() {
        let mut none = ui::div();
        ui::style(&mut none).flex_row().center().justify_center().size(wide, ROW).text_color(subtle);
        ui::add_text(&mut none, "No results found");
        ui::add_div(&mut view, none);
    }
    // Only those in view, with the one that is half in at each end.
    let first = (m.scroll / ROW) as usize;
    for (i, l) in found.iter().enumerate().skip(first).take(VISIBLE + 1) {
        let mut b = pressable(ITEM | i as u64);
        ui::style(&mut b).absolute().left(0.0).top(i as f32 * ROW - m.scroll).size(wide - if found.len() > VISIBLE { 8.0 } else { 0.0 }, ROW)
            .flex_row().center().space_between().padding_sides(0.0, 8.0).radius(4.0);
        if i == m.at { ui::style(&mut b).background(GREY); }
        if let Some(h) = ui::hover_style(&mut b) { h.background(GREY); }
        let mut name = ui::div();
        ui::add_text(&mut name, l.1);
        ui::add_div(&mut b, name);
        if now == Some(*l) { ui::add_icon(&mut b, "icons/CircleCheck.svg", 20.0, themed("text-brand", brand())); }
        ui::add_div(&mut view, b);
    }
    if found.len() > VISIBLE {
        let (height, all) = (VISIBLE as f32 * ROW, found.len() as f32 * ROW);
        let thumb = (height * height / all).max(24.0);
        let mut bar = ui::div();
        ui::style(&mut bar).absolute().right(0.0).top(m.scroll / (all - height) * (height - thumb)).size(4.0, thumb).radius(2.0).background(themed("scrollbar-thin-thumb", GREY));
        ui::add_div(&mut view, bar);
    }
    ui::add_div(&mut around, view);
    around
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: Language = ("en", "English");
    const DETECT: &str = "Detect language";
    /// Each service, what its "Detect language" is saved as, and what choosing it sets (from, to).
    const SERVICES: [(&str, &str, &str); 4] = [("google", "auto", "en"), ("deepl", "", "en-us"), ("deepl-pro", "", "en-us"), ("kagi", "auto", "en")];
    /// The dialog's look with this service and these languages saved.
    fn saved(service: &'static str, codes: [&'static str; 4]) -> Look {
        Look::of(|key| LISTS.iter().position(|l| l.0 == key).map_or(service, |i| codes[i]).into(), [false, false, false, true])
    }
    fn look() -> Look { saved("google", ["auto", "en", "nonsense", "en"]) }
    fn typed(f: &mut Form, text: &str) { for c in text.chars() { f.key(if c == ' ' { Key::Space } else { Key::Char(c) }, &look()); } }
    fn found(service: &str, list: usize, query: &str) -> Vec<&'static str> { matching(languages(service, list), query).into_iter().map(|l| l.1).collect() }
    fn names(list: usize, query: &str) -> Vec<&'static str> { found("google", list, query) }

    #[test]
    fn its_presses_are_its_own() {
        for a in [CLOSE, AROUND, CARD, FIELD | 3, ITEM | 130, SWITCH, MENU, BAR | (overlay::BARS_KEPT as u64 - 1)] {
            assert!(owns(a));
            assert!(!crate::question::owns(a) && !crate::drive_upload::owns(a) && !crate::timestamp_picker::owns(a));
        }
        for a in [0, 4, crate::composer::SILENT_TOGGLE, 0x5155_4553_0000_0001, 0x4452_4956_0000_0001, 0x5449_4d45_0011_0000, 1 << 56] { assert!(!owns(a)); }
    }

    #[test]
    fn the_lists_are_the_plugins_own_settings() {
        use vinny::core::{OptKind, Plugin};
        let options = vinny::plugins::translate::Translate.options();
        let option = |key: &str| options.iter().find(|o| o.key == key).unwrap();
        for (key, heading, has_auto) in LISTS {
            assert_eq!(option(key).title, heading);
            assert_eq!(has_auto, key.ends_with("Input"));
            let OptKind::Hidden(default) = option(key).kind else { panic!("{key} is hidden") };
            assert!(languages("google", LISTS.iter().position(|l| l.0 == key).unwrap()).iter().any(|l| l.0 == default), "{key}'s default is in its list");
        }
        let OptKind::Select { options: services, default } = option("service").kind else { panic!("a choice") };
        assert_eq!((services.iter().map(|s| s.0).collect::<Vec<_>>(), default), (SERVICES.map(|s| s.0).to_vec(), "google"));
        assert_eq!(option(AUTO).description, AUTO_TEXT);
        assert!(matches!(option(DISMISSED).kind, OptKind::Hidden("")));
        assert!(matches!(option("showAutoTranslateTooltip").kind, OptKind::Bool(true)));
        assert!(matches!(option("manageTranslateSettings").kind, OptKind::Action));
    }

    #[test]
    fn only_the_from_lists_can_detect() {
        for (service, detect, _) in SERVICES {
            for i in 0..4 {
                assert_eq!(found(service, i, "detect").contains(&DETECT), LISTS[i].2, "{service} {i}");
                assert_eq!(languages(service, i).iter().any(|l| l.0 == detect), LISTS[i].2, "{service} {i}");
            }
            assert_eq!(languages(service, 0)[0], (detect, DETECT));
            assert_eq!(languages(service, 0)[1..], *languages(service, 1));
        }
    }

    #[test]
    fn the_lists_are_the_services() {
        let count = |service: &str| languages(service, 0).len();
        assert!(count("google") != count("deepl") && count("deepl") != count("kagi") && count("google") != count("kagi"));
        assert_eq!(languages("deepl", 0), languages("deepl-pro", 0));
        for (service, detect, to) in SERVICES {
            let l = saved(service, [detect, to, detect, to]);
            assert_eq!([l.now[0], l.now[2]], [Some((detect, DETECT)); 2], "{service}: \"\" is a language too");
            // Vencord's Kagi list has two Englishes, and no "en".
            let english = match service { "google" => Some(EN), "kagi" => None, _ => Some(("en-us", "English (American)")) };
            assert_eq!([l.now[1], l.now[3]], [english; 2], "{service}");
            assert_eq!(saved(service, ["nonsense"; 4]).now, [None; 4]);
        }
        // Nothing saved is "Detect language" only where that is what "" means, and never in a "to" list.
        assert_eq!(saved("google", [""; 4]).now, [None; 4]);
        assert_eq!(saved("deepl", [""; 4]).now, [Some(("", DETECT)), None, Some(("", DETECT)), None]);
    }

    #[test]
    fn detect_language_of_deepl_can_be_chosen() {
        let l = saved("deepl", ["de", "de", "", "en-us"]);
        let mut f = Form::new();
        f.press(FIELD, &l);
        assert_eq!(f.press(ITEM, &l), Outcome::Pick(0, ("", DETECT)));
        f.press(FIELD | 2, &l);
        assert_eq!(f.menu.as_ref().map(|m| m.at), Some(0));
        f.key(Key::Down, &l);
        assert_eq!(f.key(Key::Up, &l), Outcome::Redraw);
        assert_eq!(f.key(Key::Enter, &l), Outcome::Pick(2, ("", DETECT)));
    }

    #[test]
    fn another_service_closes_an_open_list() {
        let (kagi, google) = (saved("kagi", ["auto", "zu", "auto", "zu"]), look());
        let open = || { let mut f = Form::new(); f.press(FIELD | 1, &kagi); assert_eq!(f.menu.as_ref().unwrap().at, kagi.lists[1].len() - 1); f };
        // Its last place is past the end of Google's list: nothing is picked by that number.
        let last = ITEM | (kagi.lists[1].len() - 1) as u64;
        for a in [last, ITEM, MENU, CARD, FIELD | 1, FIELD | 2] {
            let mut f = open();
            assert_eq!((f.press(a, &google), f.menu), (Outcome::Redraw, None), "{a:#x}");
        }
        for (a, does) in [(CLOSE, Outcome::Close), (AROUND, Outcome::Close), (SWITCH, Outcome::Switch)] {
            let mut f = open();
            assert_eq!((f.press(a, &google), f.menu), (does, None), "{a:#x}");
        }
        for k in [Key::Enter, Key::Down, Key::PageDown, Key::Escape, Key::Tab { back: false }, Key::Char('a'), Key::Erase] {
            let mut f = open();
            assert_eq!((f.key(k, &google), f.menu), (Outcome::Redraw, None), "{k:?}");
        }
        // As the next draw does.
        let mut f = open();
        assert!(!f.follow(&kagi) && f.menu.is_some());
        assert!(f.follow(&google) && f.menu.is_none() && !f.follow(&google));
        // The two DeepLs have one list: it stays open.
        let (free, pro) = (saved("deepl", ["", "de", "", "de"]), saved("deepl-pro", ["", "de", "", "de"]));
        f.press(FIELD | 1, &free);
        assert!(!f.follow(&pro));
        assert_eq!(f.key(Key::Enter, &pro), Outcome::Pick(1, ("de", "German")));
    }

    #[test]
    fn odd_names_are_found() {
        for q in ["(afan", "AFAN", "oromoor", "/oriya"] { assert_eq!(found("kagi", 1, q)[0], "(Afan)/Oromoor/Oriya", "{q}"); }
        assert_eq!(found("kagi", 1, "oriya")[0], "Oriya");
        for q in ["bokmal", "bokmål", "BOKMÅL"] { for s in ["deepl", "kagi"] { assert_eq!(found(s, 1, q), ["Norwegian (Bokmål)"], "{s} {q}"); } }
        assert_eq!((found("kagi", 1, "voro"), found("kagi", 1, "baoule")), (vec!["Võro"], vec!["Baoulé"]));
        for q in ["qʼeq", "qeqchi"] { assert_eq!(found("kagi", 1, q), ["Qʼeqchiʼ"], "{q}"); }
        assert_eq!(found("deepl", 1, "spanish"), ["Spanish", "Spanish (Latin American)"]);
        // Every name finds itself, first.
        for (service, ..) in SERVICES { for l in languages(service, 0) { assert_eq!(found(service, 0, l.1)[0], l.1); } }
    }

    #[test]
    fn every_name_fits_its_row() {
        // Beside the tick, the scroll bar and the padding; in the field, beside its arrow.
        let inside = crate::question::WIDTH - 2.0 - 2.0 * crate::question::PADDING;
        let room = (inside - 2.0 * MENU_EDGE - 8.0 - 16.0 - 20.0).min(inside - 2.0 - 24.0 - 20.0);
        // 12 pixels a letter is well over what 16 pixel text takes on average.
        for (service, ..) in SERVICES { for l in languages(service, 0) { assert!(l.1.chars().count() as f32 * 12.0 < room, "{}", l.1); } }
    }

    #[test]
    fn typing_finds_languages() {
        assert_eq!(names(1, "GERMAN"), ["German"]);
        assert_eq!(names(1, "swe"), ["Swedish"]);
        assert_eq!(names(1, "chinese"), ["Chinese (Simplified)", "Chinese (Traditional)"]);
        assert_eq!(names(1, "gaelic")[0], "Scots Gaelic", "a word inside");
        assert_eq!(names(1, "hc")[0], "Haitian Creole", "its initials");
        assert_eq!(names(1, "ish")[..2], ["Danish", "English"], "as good as each other: in the list's order");
        assert_eq!(names(1, "en")[0], "English", "the start before the middle");
        assert!(names(1, "xqz").is_empty());
        assert_eq!(names(1, "").len(), languages("google", 1).len());
        assert_eq!(names(1, "  ").len(), languages("google", 1).len());
        assert!(names(1, "z").iter().all(|n| n.to_lowercase().contains('z')), "one letter isn't looked for loosely");
    }

    #[test]
    fn a_list_opens_on_the_language_it_has() {
        let mut f = Form::new();
        assert_eq!(f.press(FIELD | 1, &look()), Outcome::Redraw);
        let m = f.menu.clone().unwrap();
        assert_eq!(m.found()[m.at], EN);
        let row = m.at as f32 * ROW;
        assert!(m.scroll <= row && row + ROW <= m.scroll + VISIBLE as f32 * ROW, "in view");
        assert_eq!(f.press(FIELD | 1, &look()), Outcome::Redraw);
        assert_eq!(f.menu, None, "pressed again: closed");
        f.press(FIELD | 2, &look());
        assert_eq!(f.menu.as_ref().map(|m| (m.at, m.scroll)), Some((0, 0.0)), "nothing chosen: the top");
        f.press(FIELD | 3, &look());
        assert!(f.menu.as_ref().is_some_and(|m| m.list == 3 && m.above), "another one's opens instead");
    }

    #[test]
    fn picking_closes_the_list() {
        let mut f = Form::new();
        f.press(FIELD | 1, &look());
        assert_eq!(f.press(ITEM | 1, &look()), Outcome::Pick(1, ("sq", "Albanian")));
        assert_eq!(f.menu, None);
        assert_eq!(f.press(ITEM | 1, &look()), Outcome::Nothing, "no list is open");
        f.press(FIELD | 1, &look());
        typed(&mut f, "haitian c");
        assert_eq!(f.press(ITEM | 5, &look()), Outcome::Nothing, "not there any more");
        assert_eq!(f.key(Key::Enter, &look()), Outcome::Pick(1, ("ht", "Haitian Creole")));
        assert_eq!(f.menu, None);
        f.press(FIELD | 1, &look());
        typed(&mut f, "xqz");
        assert_eq!(f.key(Key::Enter, &look()), Outcome::Nothing);
        f.key(Key::Erase, &look());
        assert_eq!(f.menu.as_ref().map(|m| m.query.as_str()), Some("xq"));
    }

    #[test]
    fn the_arrow_keys_stay_in_view_and_in_the_list() {
        for (service, ..) in SERVICES { arrows(languages(service, 0)); }
    }
    fn arrows(languages: &'static [Language]) {
        let mut m = Menu::new(0, languages, None, false);
        let count = m.found().len();
        let seen = |m: &Menu| { let r = m.at as f32 * ROW; m.scroll <= r && r + ROW <= m.scroll + VISIBLE as f32 * ROW };
        m.go(-1);
        assert_eq!((m.at, m.scroll), (0, 0.0));
        for i in 1..count + 3 { m.go(1); assert_eq!(m.at, i.min(count - 1)); assert!(seen(&m), "{i}"); }
        m.scroll_to(1e9);
        assert_eq!(m.scroll, (count - VISIBLE) as f32 * ROW);
        // Scrolled away with the wheel, the keys bring it back.
        m.scroll_to(0.0);
        m.go(-1);
        assert!(seen(&m));
        m.type_in(|q| q.push_str("zulu"));
        m.scroll_to(500.0);
        assert_eq!((m.at, m.scroll), (0, 0.0), "one language doesn't scroll");
        m.go(5);
        assert_eq!(m.at, 0);
        m.type_in(|q| q.push_str("xqz"));
        m.go(1);
        assert_eq!((m.at, m.scroll), (0, 0.0));
    }

    #[test]
    fn escape_closes_the_list_first() {
        let mut f = Form::new();
        f.press(FIELD, &look());
        assert_eq!(f.key(Key::Escape, &look()), Outcome::Redraw);
        assert_eq!(f.menu, None);
        assert_eq!(f.key(Key::Escape, &look()), Outcome::Close);
        f.press(FIELD, &look());
        assert_eq!(f.press(CARD, &look()), Outcome::Redraw);
        assert_eq!((f.press(CARD, &look()), f.press(MENU, &look())), (Outcome::Nothing, Outcome::Nothing));
        assert_eq!((f.press(AROUND, &look()), f.press(CLOSE, &look())), (Outcome::Close, Outcome::Close));
    }

    #[test]
    fn the_keyboard_reaches_everything() {
        let mut f = Form::new();
        for s in STOPS.iter().skip(1).chain([&STOPS[0]]) { f.key(Key::Tab { back: false }, &look()); assert_eq!(f.stop, *s); }
        typed(&mut f, "fr");
        assert_eq!(f.menu.as_ref().map(|m| (m.list, m.query.as_str(), m.found()[0].1)), Some((0, "fr", "French")));
        f.key(Key::Tab { back: false }, &look());
        assert_eq!((f.menu.clone(), f.stop), (None, Stop::List(1)));
        f.stop = Stop::Switch;
        assert_eq!(f.key(Key::Space, &look()), Outcome::Switch);
        assert_eq!(f.key(Key::Char('x'), &look()), Outcome::Nothing);
        f.stop = Stop::Close;
        assert_eq!(f.key(Key::Enter, &look()), Outcome::Close);
    }

    #[test]
    fn a_list_goes_up_only_where_it_must() {
        assert!((0..4).all(|i| !opens_up(1000.0, i, false)), "room under each");
        assert!(!opens_up(560.0, 0, false) && opens_up(560.0, 3, false));
        // What the card is made of, top to bottom.
        for tight in [false, true] {
            assert_eq!(field_top(1, tight) - field_top(0, tight), 68.0 + margin(tight));
            assert!(card_height(tight) > field_top(3, tight) + FIELD_HEIGHT);
        }
        assert!(card_height(true) < 500.0);
    }

    #[test]
    fn the_buttons_presses_are_vencords() {
        assert_eq!(asks(Button::Left { shift: false }), Some(false), "opens the dialog");
        assert_eq!(asks(Button::Left { shift: true }), Some(true));
        assert_eq!(asks(Button::Right), Some(true));
        assert_eq!(asks(Button::Other), None);
    }

    #[test]
    fn odd_actions_do_nothing() {
        let mut f = Form::new();
        for a in [FIELD | 4, ITEM | 9, TAG, TAG | 0xff_0000] { assert_eq!(f.press(a, &look()), Outcome::Nothing); }
        assert_eq!((f.stop, f.menu), (Stop::List(0), None));
    }
}
