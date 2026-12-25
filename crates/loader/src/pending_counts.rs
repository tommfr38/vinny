//! No red number for friend requests, message requests and Nitro offers (Vencord's
//! NoPendingCount). The requests themselves stay where they are.
//!
//! Research: `vault/Research/Easy Ports - App.md`.
//!
//! Vencord makes the web client's three counts 0. Stable 2.0.102170 has no such single functions:
//! the same code that counts also decides whether a row is there. So each place that shows a
//! count is hooked [V]:
//! - `+0x6fc7218`: the count on the Friends row;
//! - `+0x55afad0`: the Friends page's tabs, with the Pending tab's count at +0x18 (which tabs
//!   there are comes from the real counts);
//! - `+0x82325a0`: the count on the Message Requests row, its only caller;
//! - `+0xe16576c`: friend and message requests together, which the home button adds to the unread
//!   DMs, and which a click on it asks before going to the first unread DM;
//! - `+0xe1613d8`: the Dock icon's badge (and the window title's): friend requests and mentions,
//!   or a dot for unread servers when there are none;
//! - `+0x6fc498c`: what the title bar shows, with "any friend requests?" at +0xbd;
//! - `+0xe34b7cc`: whether the badge of an offer (Nitro row, Nitro in the settings) is shown.
//!
//! Discord keeps the home button's and the Dock's numbers until one of their counts changes, so
//! a switch shows there only then; the rest changes at once. Off, every function runs as called.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

const FRIENDS_ROW: Range = (0x6fc7218, 0x6fc7268, 0x459db454649e2664);
const TABS: Range = (0x55afad0, 0x55afc88, 0xcb8f0e3ed7c883c3);
const REQUESTS_BADGE: Range = (0x82325a0, 0x8232658, 0x5ce312d486f23c90);
const HOME: Range = (0xe16576c, 0xe1658d0, 0xcc5a311ff5273166);
const DOCK: Range = (0xe1613d8, 0xe16162c, 0x87962f29e841941a);
const TITLE_BAR: Range = (0x6fc498c, 0x6fc4f6c, 0x99f9db260232c633);
const OFFER_SHOWN: Range = (0xe34b7cc, 0xe34b810, 0x038c11eab5b197bc);
/// Called: the message requests, the mentions and unread DMs, and whether a server is unread.
const MESSAGE_REQUESTS: Range = (0xe06ce00, 0xe06d1fc, 0xf5921bde847de8a0);
const MENTIONS: Range = (0xe166fb0, 0xe167bc0, 0x875b686eb7a3b461);
const SERVER_UNREAD: Range = (0xe1641ec, 0xe1647ac, 0x46d550203e36c5ee);
/// Relied on: what draws the Friends row, the tabs, the DM rows and the two offer badges, and
/// what an offer's badge says.
const DRAW_FRIENDS: Range = (0x1e8ff48, 0x1e90880, 0x692e0d5a92a079a2);
const DRAW_TABS: Range = (0x55b3868, 0x55b3ad0, 0x35f34729dd293313);
const DRAW_ROWS: Range = (0xfaa97c, 0xfac1d8, 0xabc0c93cc2d3757d);
const DRAW_OFFER: Range = (0x10c7e2c, 0x10c80ac, 0xc54783991dcdbe74);
const DRAW_OFFER_MORE: Range = (0x10c80ac, 0x10c88d0, 0xd12c6d58f6e68e6d);
const DRAW_OFFER_SETTINGS: Range = (0x5dbf2ec, 0x5dbfb08, 0x882395fdb1f10726);
const OFFER_TEXT: Range = (0x8231078, 0x82316fc, 0xfc7f3dd50894fa3e);
const GUARDS: [Range; 17] = [
    FRIENDS_ROW, TABS, REQUESTS_BADGE, HOME, DOCK, TITLE_BAR, OFFER_SHOWN, MESSAGE_REQUESTS, MENTIONS, SERVER_UNREAD,
    DRAW_FRIENDS, DRAW_TABS, DRAW_ROWS, DRAW_OFFER, DRAW_OFFER_MORE, DRAW_OFFER_SETTINGS, OFFER_TEXT,
];

static FRIENDS: AtomicBool = AtomicBool::new(false);
static MESSAGES: AtomicBool = AtomicBool::new(false);
static OFFERS: AtomicBool = AtomicBool::new(false);

/// The hooked functions' originals.
static ROW_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TABS_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static BADGE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static HOME_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static DOCK_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static TITLE_ORIGINAL: AtomicU64 = AtomicU64::new(0);
static OFFER_ORIGINAL: AtomicU64 = AtomicU64::new(0);
/// Where the called functions are.
static REQUESTS_AT: AtomicU64 = AtomicU64::new(0);
static MENTIONS_AT: AtomicU64 = AtomicU64::new(0);
static UNREAD_AT: AtomicU64 = AtomicU64::new(0);
/// Discord's App, from the last Friends row drawn.
static APP: AtomicU64 = AtomicU64::new(0);

/// Two numbers of 32 bits in x0 and x1, so not a pair of u32 (that would be x0 alone).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pair { first: u64, second: u64 }

// Results that Discord writes where x8 points, by their size.
#[repr(C)]
struct Tabs([u32; 0x28 / 4], [u64; 0]);
#[repr(C)]
struct Badge([u64; 0xb0 / 8]);
#[repr(C)]
struct TitleBar([u8; 0xc0], [u64; 0]);

/// In [`Tabs`]: the Pending tab's count. In [`TitleBar`]: whether there are friend requests.
const PENDING: usize = 0x18 / 4;
const ANY_PENDING: usize = 0xbd;

type Row = unsafe extern "C-unwind" fn(u64, u64) -> Pair;
type BuildTabs = unsafe extern "C-unwind" fn(u64, u64, u64, u64, f32) -> Tabs;
type NumberBadge = unsafe extern "C-unwind" fn(u64, u64) -> Badge;
type Home = unsafe extern "C-unwind" fn(u64) -> u32;
type Requests = unsafe extern "C-unwind" fn(u64) -> Pair;
type Dock = unsafe extern "C-unwind" fn(u64, u64) -> Pair;
type Mentions = unsafe extern "C-unwind" fn(u64, u64) -> u32;
type ServerUnread = unsafe extern "C-unwind" fn(u64, u64, u64) -> u32;
type Title = unsafe extern "C-unwind" fn(u64, u64, u64, u64) -> TitleBar;
type Shown = unsafe extern "C-unwind" fn(*const u64, u64) -> u32;

/// Discord's function whose address is in `at`, as `F`.
unsafe fn f<F: Copy>(at: &AtomicU64) -> F {
    let at = at.load(Ordering::Relaxed) as usize;
    unsafe { std::mem::transmute_copy(&at) }
}

fn on(setting: &AtomicBool) -> bool { setting.load(Ordering::Relaxed) }

/// Hides or shows one of the counts again. Any thread.
fn switch(setting: &AtomicBool, hide: bool) {
    if setting.swap(hide, Ordering::Relaxed) != hide { crate::window_refresh::soon(APP.load(Ordering::Relaxed)); }
}
pub fn set_friends(hide: bool) { switch(&FRIENDS, hide); }
pub fn set_messages(hide: bool) { switch(&MESSAGES, hide); }
pub fn set_offers(hide: bool) { switch(&OFFERS, hide); }

/// Whether there is a count, and the count.
unsafe extern "C-unwind" fn friends_row(row: u64, app: u64) -> Pair {
    APP.store(app, Ordering::Relaxed);
    let real = unsafe { f::<Row>(&ROW_ORIGINAL)(row, app) };
    // Without a count Discord would count for itself.
    if on(&FRIENDS) { Pair { first: 1, second: 0 } } else { real }
}

unsafe extern "C-unwind" fn tabs(counts: u64, some: u64, tab: u64, chosen: u64, width: f32) -> Tabs {
    let mut tabs = unsafe { f::<BuildTabs>(&TABS_ORIGINAL)(counts, some, tab, chosen, width) };
    if on(&FRIENDS) { tabs.0[PENDING] = 0; }
    tabs
}

unsafe extern "C-unwind" fn requests_badge(count: u64, selected: u64) -> Badge {
    unsafe { f::<NumberBadge>(&BADGE_ORIGINAL)(if on(&MESSAGES) { 0 } else { count }, selected) }
}

/// Of friend and message requests together, what is left to show.
fn home_count(both: u32, messages: u32, hide_friends: bool, hide_messages: bool) -> u32 {
    match (hide_friends, hide_messages) {
        (false, false) => both,
        (true, false) => messages,
        (false, true) => both.saturating_sub(messages),
        (true, true) => 0,
    }
}

unsafe extern "C-unwind" fn home(state: u64) -> u32 {
    let both = unsafe { f::<Home>(&HOME_ORIGINAL)(state) };
    let (friends, messages) = (on(&FRIENDS), on(&MESSAGES));
    if !friends && !messages { return both; }
    let requests = unsafe { f::<Requests>(&REQUESTS_AT)(state) };
    home_count(both, requests.first as u32, friends, messages)
}

/// The servers in Discord's state, a hashbrown table: where its control bytes are and how many
/// servers there are. Each entry (its first word the server's id) lies before the control bytes.
const SERVERS: u64 = 0xbde8;
const SERVER_COUNT: u64 = 0xbe00;
const SERVER: u64 = 0x3c8;

/// Whether any server is unread, asked the way Discord asks it for the Dock's dot.
unsafe fn any_server_unread(state: u64, now: u64) -> bool {
    unsafe {
        let unread: ServerUnread = f(&UNREAD_AT);
        let control = ((state + SERVERS) as *const u64).read();
        let mut left = ((state + SERVER_COUNT) as *const u64).read();
        let mut slot = 0;
        while left > 0 {
            // A used slot's control byte has its top bit clear.
            if ((control + slot) as *const u8).read() < 0x80 {
                let id = ((control - (slot + 1) * SERVER) as *const u64).read();
                if unread(state, id, now) != 0 { return true; }
                left -= 1;
            }
            slot += 1;
        }
    }
    false
}

/// 2 and a number, 1 for a dot, or 0 for nothing.
unsafe extern "C-unwind" fn dock(state: u64, now: u64) -> Pair {
    let real = unsafe { f::<Dock>(&DOCK_ORIGINAL)(state, now) };
    // Only a number can have friend requests in it.
    if !on(&FRIENDS) || real.first as u32 != 2 { return real; }
    match unsafe { f::<Mentions>(&MENTIONS_AT)(state, now) } {
        0 => Pair { first: unsafe { any_server_unread(state, now) } as u64, second: 0 },
        count => Pair { first: 2, second: count as u64 },
    }
}

unsafe extern "C-unwind" fn title_bar(a: u64, b: u64, c: u64, d: u64) -> TitleBar {
    let mut bar = unsafe { f::<Title>(&TITLE_ORIGINAL)(a, b, c, d) };
    if on(&FRIENDS) { bar.0[ANY_PENDING] = 0; }
    bar
}

/// The kinds of Nitro badge that stand for an offer waiting: a discount and a trial.
const DISCOUNT: u64 = 0x8000_0000_0000_0009;
const TRIAL: u64 = 0x8000_0000_0000_000a;

unsafe extern "C-unwind" fn offer_shown(badge: *const u64, now: u64) -> u32 {
    if on(&OFFERS) && matches!(unsafe { *badge }, DISCOUNT | TRIAL) { return 0; }
    unsafe { f::<Shown>(&OFFER_ORIGINAL)(badge, now) }
}

/// Runs before Discord's main (no other threads of its own yet), like the other hooks.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in GUARDS {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for (range, at) in [(MESSAGE_REQUESTS, &REQUESTS_AT), (MENTIONS, &MENTIONS_AT), (SERVER_UNREAD, &UNREAD_AT)] {
        at.store(m.text_base + slide + range.0, Ordering::Relaxed);
    }
    let hooks: [(Range, usize, &AtomicU64); 7] = [
        (FRIENDS_ROW, friends_row as *const () as usize, &ROW_ORIGINAL),
        (TABS, tabs as *const () as usize, &TABS_ORIGINAL),
        (REQUESTS_BADGE, requests_badge as *const () as usize, &BADGE_ORIGINAL),
        (HOME, home as *const () as usize, &HOME_ORIGINAL),
        (DOCK, dock as *const () as usize, &DOCK_ORIGINAL),
        (TITLE_BAR, title_bar as *const () as usize, &TITLE_ORIGINAL),
        (OFFER_SHOWN, offer_shown as *const () as usize, &OFFER_ORIGINAL),
    ];
    for (range, ..) in hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, replacement, original) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, replacement)? };
        original.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(friends: bool, messages: bool, offers: bool) {
        set_friends(friends);
        set_messages(messages);
        set_offers(offers);
    }

    /// One test, because the switches are shared.
    #[test]
    fn each_switch_hides_its_own_counts_and_off_discord_decides() {
        unsafe extern "C-unwind" fn row(_: u64, _: u64) -> Pair { Pair { first: 1, second: 4 } }
        unsafe extern "C-unwind" fn build(_: u64, _: u64, _: u64, _: u64, width: f32) -> Tabs {
            let mut t = [9; 10];
            t[0] = width as u32;
            Tabs(t, [])
        }
        unsafe extern "C-unwind" fn badge(count: u64, selected: u64) -> Badge { Badge([count * 10 + selected; 22]) }
        unsafe extern "C-unwind" fn both(_: u64) -> u32 { 7 }
        unsafe extern "C-unwind" fn requests(_: u64) -> Pair { Pair { first: 3, second: 5 } }
        unsafe extern "C-unwind" fn number(_: u64, _: u64) -> Pair { Pair { first: 2, second: 6 } }
        unsafe extern "C-unwind" fn mentions(_: u64, now: u64) -> u32 { now as u32 }
        unsafe extern "C-unwind" fn bar(_: u64, _: u64, _: u64, _: u64) -> TitleBar { TitleBar([1; 0xc0], []) }
        unsafe extern "C-unwind" fn shown(_: *const u64, _: u64) -> u32 { 1 }
        unsafe extern "C-unwind" fn is_40(_: u64, id: u64, _: u64) -> u32 { (id == 40) as u32 }
        for (at, function) in [
            (&ROW_ORIGINAL, row as *const () as u64), (&TABS_ORIGINAL, build as *const () as u64),
            (&BADGE_ORIGINAL, badge as *const () as u64), (&HOME_ORIGINAL, both as *const () as u64),
            (&REQUESTS_AT, requests as *const () as u64), (&DOCK_ORIGINAL, number as *const () as u64),
            (&MENTIONS_AT, mentions as *const () as u64), (&TITLE_ORIGINAL, bar as *const () as u64),
            (&OFFER_ORIGINAL, shown as *const () as u64), (&UNREAD_AT, is_40 as *const () as u64),
        ] { at.store(function, Ordering::Relaxed); }

        // A table of 16 slots with servers in slots 2 and 11, and a state that points to it.
        let mut table = vec![0u64; (16 * SERVER as usize + 16) / 8];
        let control = 16 * SERVER as usize / 8;
        table[control..].fill(u64::MAX);
        let start = table.as_mut_ptr() as u64 + 16 * SERVER;
        let server = |slot: u64, id: u64| unsafe {
            ((start + slot) as *mut u8).write(0x11);
            ((start - (slot + 1) * SERVER) as *mut u64).write(id);
        };
        server(2, 30);
        server(11, 40);
        let mut state = vec![0u64; 0xbe08 / 8];
        state[SERVERS as usize / 8] = start;
        state[SERVER_COUNT as usize / 8] = 2;
        let at = state.as_ptr() as u64;

        // Everything there is to see, with 0 mentions.
        let look = || unsafe {
            let t = tabs(1, 2, 3, 4, 80.0);
            assert_eq!((t.0[0], t.0[PENDING - 1], t.0[PENDING + 1]), (80, 9, 9), "the tabs themselves stay");
            let shown = [DISCOUNT, TRIAL, 0x8000_0000_0000_0005, 24].map(|kind| offer_shown(&kind, 0));
            (friends_row(1, 0).second, t.0[PENDING], title_bar(1, 2, 3, 4).0[ANY_PENDING], dock(at, 0), requests_badge(3, 1).0[21], home(at), shown)
        };
        let number_6 = Pair { first: 2, second: 6 };
        let dot = Pair { first: 1, second: 0 };
        assert_eq!(look(), (4, 9, 1, number_6, 31, 7, [1; 4]));
        set(true, false, false);
        assert_eq!(look(), (0, 0, 0, dot, 31, 3, [1; 4]));
        assert_eq!(unsafe { dock(at, 5) }, Pair { first: 2, second: 5 }, "mentions stay");
        state[SERVER_COUNT as usize / 8] = 1;
        assert_eq!(unsafe { dock(state.as_ptr() as u64, 0) }, Pair { first: 0, second: 0 }, "no server unread");
        set(false, true, false);
        assert_eq!(look(), (4, 9, 1, number_6, 1, 4, [1; 4]));
        set(false, false, true);
        assert_eq!(look(), (4, 9, 1, number_6, 31, 7, [0, 0, 1, 1]));
        set(true, true, false);
        assert_eq!(unsafe { home(at) }, 0);
        set(false, false, false);
        assert_eq!(look().5, 7);
    }

    #[test]
    fn results_have_the_sizes_discord_writes() {
        assert_eq!([std::mem::size_of::<Tabs>(), std::mem::size_of::<Badge>(), std::mem::size_of::<TitleBar>()], [0x28, 0xb0, 0xc0]);
        assert_eq!([std::mem::align_of::<Tabs>(), std::mem::align_of::<TitleBar>()], [8, 8]);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in GUARDS { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [FRIENDS_ROW, TABS, REQUESTS_BADGE, HOME, DOCK, TITLE_BAR, OFFER_SHOWN] {
            vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap_or_else(|e| panic!("+{:#x}: {e}", range.0));
        }
    }
}
