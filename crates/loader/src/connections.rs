//! ShowConnections: a row of platform icons on the popout and on the profile beside a DM.
//!
//! Research: `vault/Research/Profile Plugins - Popout.md`.
//!
//! Stable 2.0.102170 [V]. `review_card.rs` hooks those profiles and puts the row in where Vencord
//! does. The accounts are read from the profile's view, which loads them anyway; the icons, the
//! addresses and the old Twitter's name come from Discord's own functions, as on its full profile.
//!
//! No name, id or address is logged (D15).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;

use vinny::core::Effect;
use vinny_hook::inline::safe_read;

use crate::composer::themed;
use crate::emoji_facts::word;
use crate::message_row::{self as row, f, Range};
use crate::review_card::{colour, Profile, WHITE};
use crate::settings_page::Element;
use crate::translation_row::{string, STRING};
use crate::ui::{self, Color, Div};

/// `(&account, out)`: the address of its page, or none.
const ADDRESS: Range = (0xe6878b0, 0xe6883f0, 0x7b0e3fa5d176bb9f);
/// `(type, length, dark theme?) -> (path, length)`: its icon among Discord's files; 0: none.
const ICON: Range = (0x9236520, 0x9236838, 0x990ed22ac6906c71);
/// `(type, length, old Twitter?) -> (type, length)`.
const LEGACY: Range = (0xe2f4a6c, 0xe2f4adc, 0xeed9e87b2471d3a8);
/// `(app) -> bool`: whether Twitter is to look old.
const OLD_TWITTER: Range = (0x9976870, 0x99769e0, 0xb0f1daba9a49bc58);
/// Not called: the two tables [`ICON`] chooses from.
const TABLES: [Range; 2] = [(0x923577c, 0x9235e40, 0xfdc584f74dba76ec), (0x9235e40, 0x9236520, 0x858cd060ca6b8489)];
/// Not called: a style's fields by name (the cursor is one byte at `+0x27d`), and the cursor's
/// number made into macOS' (5: the pointing hand).
pub(crate) const CURSOR: [Range; 2] = [(0xaa3e2fc, 0xaa3ed1c, 0xf579aacef6e596c8), (0x9f4789c, 0x9f47ee4, 0x759623184739ad7e)];
const CALLED: [Range; 5] = [ADDRESS, ICON, LEGACY, OLD_TWITTER, STRING];

/// In a profile's view: 2 until it is loaded, then the accounts' list (pointer, count).
const LOADED: u64 = 0x8d0;
const ACCOUNTS: u64 = 0xc90;
/// An account: type, id and name as Rust strings (room, pointer, length), more, and a flag.
const ACCOUNT: usize = 0x98;
const TYPE: usize = 0x0;
const NAME: usize = 0x30;
const VERIFIED: usize = 0x90;
const LONGEST: u64 = 1 << 10;
/// More than Discord lets anybody connect.
const MOST: usize = 255;

/// Without the content's sides: a popout is 300 px wide, the profile beside a DM 340.
const POPOUT: f32 = 268.0;
const SIDEBAR: f32 = 308.0;

static READY: AtomicBool = AtomicBool::new(false);
/// Whether a box can have the hand cursor.
static HAND: AtomicBool = AtomicBool::new(false);
/// The icons' size (upper half) and gap in px; 0: off.
static LOOK: AtomicU64 = AtomicU64::new(0);
/// Discord's App once a row was drawn.
static APP: AtomicU64 = AtomicU64::new(0);

/// The options in the plugin's tweak: `show-connections:<size>:<gap>`.
pub fn settings(id: &str) -> Option<(u32, u32)> {
    let (size, gap) = id.strip_prefix("show-connections:")?.split_once(':')?;
    Some((size.parse().ok().filter(|s| *s > 0)?, gap.parse().ok()?))
}

pub fn set(look: Option<(u32, u32)>) {
    let look = look.map_or(0, |(size, gap)| (size as u64) << 32 | gap as u64);
    if LOOK.swap(look, Ordering::Relaxed) == look { return; }
    crate::window_refresh::soon(match APP.load(Ordering::Relaxed) { 0 => row::any_app().unwrap_or(0), app => app });
}

/// Whether profiles get the row.
pub fn on() -> bool { LOOK.load(Ordering::Relaxed) != 0 && READY.load(Ordering::Relaxed) }

/// After `review_card.rs`, which draws the row.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    row::prepare(m, slide, &CALLED)?;
    row::prepare(m, slide, &TABLES)?;
    match row::prepare(m, slide, &CURSOR) {
        Ok(()) => HAND.store(true, Ordering::Relaxed),
        Err(e) => crate::log(&format!("ShowConnections: no hand cursor over the icons: {e}")),
    }
    READY.store(true, Ordering::Relaxed);
    Ok(())
}

// ------------------------------------------------------------------ the accounts

/// One icon: what its tooltip says, and what a click does.
#[derive(Clone, Debug, PartialEq)]
struct Account { name: String, verified: bool, address: Option<String> }

#[repr(C)]
#[derive(Clone, Copy)]
struct Text { at: *const u8, len: usize }

/// Where the accounts are, and how many.
fn list(view: u64) -> Option<(u64, usize)> {
    if word(&safe_read(view + LOADED, 8)?, 0)? == 2 { return None; }
    let list = safe_read(view + ACCOUNTS, 16)?;
    let (at, count) = (word(&list, 0)?, word(&list, 8)?);
    (at >= 0x1000 && count > 0).then_some((at, (count as usize).min(MOST)))
}

/// The Rust string at `at` in an account.
fn text(account: &[u8], at: usize) -> Option<String> {
    let (ptr, len) = (word(account, at + 8)?, word(account, at + 16)?);
    if ptr < 0x1000 || len == 0 || len > LONGEST { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok()
}

unsafe extern "C" { fn free(at: *mut std::ffi::c_void); }

/// The account numbered `n` of those at `at`, and its icon's file.
unsafe fn read(at: u64, n: usize, dark: bool, old_twitter: bool) -> Option<(Account, Text)> { unsafe {
    // A copy, never dropped: Discord's stays as it is while its type is another one.
    let mut account: [u8; ACCOUNT] = safe_read(at + (n * ACCOUNT) as u64, ACCOUNT)?.try_into().ok()?;
    // Without a readable name it still has an icon, and maybe a page.
    let name = text(&account, NAME).unwrap_or_default();
    let kind = text(&account, TYPE)?;
    let kind = f::<unsafe extern "C-unwind" fn(*const u8, usize, bool) -> Text>(LEGACY)(kind.as_ptr(), kind.len(), old_twitter);
    account[TYPE + 8..TYPE + 16].copy_from_slice(&(kind.at as u64).to_le_bytes());
    account[TYPE + 16..TYPE + 24].copy_from_slice(&(kind.len as u64).to_le_bytes());
    // As aligned as Discord's.
    let aligned: [u64; ACCOUNT / 8] = std::array::from_fn(|i| word(&account, i * 8).unwrap_or(0));
    let icon = f::<unsafe extern "C-unwind" fn(*const u8, usize, bool) -> Text>(ICON)(kind.at, kind.len, dark);
    if icon.at.is_null() { return None; }
    let [room, at, len] = f::<unsafe extern "C-unwind" fn(*const [u64; ACCOUNT / 8]) -> [u64; 3]>(ADDRESS)(&aligned);
    let address = (room != u64::MAX).then(|| {
        let address = String::from_utf8_lossy(std::slice::from_raw_parts(at as *const u8, len as usize)).into_owned();
        // Discord allocates with the system's malloc.
        if room != 0 { free(at as *mut std::ffi::c_void); }
        address
    });
    Some((Account { name, verified: account[VERIFIED] == 1, address: address.filter(|a| crate::review_dialog::is_link(a) || is_skype(a)) }, icon))
} }

/// Whether an address is the one Discord makes for Skype: `skype:<id>?userinfo`, the id as
/// `encodeURIComponent` leaves it. Nothing else can follow the scheme.
fn is_skype(address: &str) -> bool {
    address.strip_prefix("skype:").and_then(|a| a.strip_suffix("?userinfo"))
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.!~*'()%".contains(&b)))
}

// ------------------------------------------------------------------ clicks

/// "CONN", then 8 bits for the profile and 8 for the account.
const TAG: u64 = 0x434f_4e4e_0000_0000;
pub fn owns(action: u64) -> bool { action & !0xffff == TAG }

/// The accounts drawn last, by their profile's view: an action only holds small numbers.
struct Drawn { views: VecDeque<(u64, Vec<Account>)>, gone: u64 }
/// shortcut: a profile on screen that isn't drawn again while 128 others open loses its clicks
/// until its next draw; hold the accounts in the elements if that ever happens.
const KEEP: usize = 128;

thread_local! { static DRAWN: RefCell<Drawn> = const { RefCell::new(Drawn { views: VecDeque::new(), gone: 0 }) }; }

impl Drawn {
    /// Keeps what a view shows now; gives the action of its first account.
    fn keep(&mut self, view: u64, accounts: Vec<Account>) -> u64 {
        let i = self.views.iter().position(|(v, _)| *v == view).unwrap_or_else(|| {
            if self.views.len() == KEEP { self.views.pop_front(); self.gone += 1; }
            self.views.push_back((view, vec![]));
            self.views.len() - 1
        });
        self.views[i].1 = accounts;
        TAG | ((self.gone + i as u64) & 0xff) << 8
    }
    fn of(&self, action: u64) -> Option<&Account> {
        let i = ((action >> 8) as u8).wrapping_sub(self.gone as u8);
        self.views.get(i as usize)?.1.get(action as u8 as usize)
    }
}

/// Opens the account's page, or copies its name where there is none.
pub fn clicked(action: u64) {
    if !matches!(crate::overlay::pressed_with(), crate::overlay::Button::Left { .. }) { return; }
    let Some(account) = DRAWN.with_borrow(|d| d.of(action).cloned()) else { return };
    // Plugins may only open web pages (`native.rs`), so this one is opened here.
    if let Some(address) = account.address.clone().filter(|a| is_skype(a)) {
        let _ = std::thread::Builder::new().name("vinny-skype".into()).spawn(move || std::process::Command::new("/usr/bin/open").arg(address).status());
        return;
    }
    crate::native::effects(does(account));
}

fn does(account: Account) -> Vec<Effect> {
    match account.address {
        // As Vencord's: OpenInApp has its say, if it is on.
        Some(address) if crate::open_in_app::open(&address) => vec![],
        Some(address) => vec![Effect::OpenUrl(address)],
        // Nothing to copy: what is on the clipboard stays.
        None if account.name.is_empty() => vec![],
        None => vec![Effect::Copy(account.name), Effect::Toast("Copied to clipboard!".into())],
    }
}

// ------------------------------------------------------------------ drawing

const MUTED: Color = Color(0.0, 0.0, 0.6, 1.0);
/// The tooltip's icons, and Vencord's 0.25em between its parts.
const TIP_ICON: f32 = 16.0;
const TIP_GAP: f32 = 4.0;
/// A longer name wraps, as a popout cuts off what is outside it.
const TIP_NAME: f32 = 130.0;

/// About how wide a name is in the tooltip's 14 px.
fn name_width(name: &str) -> f32 { name.chars().map(|c| if c.is_ascii() { 7.7 } else { 14.0 }).sum() }

/// Where the tooltip of icon `n` starts, from that icon's left edge: over its middle, but inside
/// the row, `row` px wide.
fn tip_left(n: usize, size: f32, gap: f32, row: f32, tip: f32) -> f32 {
    let columns = (((row + gap) / (size + gap)) as usize).max(1);
    let left = (n % columns) as f32 * (size + gap);
    (left + (size - tip) / 2.0).clamp(0.0, (row - tip).max(0.0)) - left
}

/// The groups' names, which have to be there forever.
fn group(n: usize) -> &'static str {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    &NAMES.get_or_init(|| (0..MOST).map(|n| format!("vinny-connection-{n}")).collect())[n]
}

/// Discord's mark of a verified account: a check on a star.
unsafe fn verified(parent: &mut Div) { unsafe {
    let mut mark = ui::div();
    ui::style(&mut mark).keep_size().size(TIP_ICON, TIP_ICON);
    ui::add_icon(&mut mark, "mana/flower-star.svg", TIP_ICON, themed("interactive-muted", MUTED));
    let mut check = ui::div();
    ui::style(&mut check).absolute().top(0.0).left(0.0).size(TIP_ICON, TIP_ICON);
    ui::add_icon(&mut check, "icons/CheckmarkSmallBold.svg", TIP_ICON, themed("interactive-icon-active", WHITE));
    ui::add_div(&mut mark, check);
    ui::add_div(parent, mark);
} }

unsafe fn tip(icon: &mut Div, n: usize, account: &Account, left: impl Fn(f32) -> f32) { unsafe {
    if !ui::group(icon, group(n)) { return; }
    let name = name_width(&account.name);
    let icons = if account.verified { 2.0 } else { 1.0 };
    // The bubble has 12 px at its sides and a border.
    let wide = name.min(TIP_NAME) + icons * (TIP_ICON + TIP_GAP) + 26.0;
    crate::composer::tip_at(icon, group(n), |bubble| {
        let mut line = ui::div();
        ui::style(&mut line).flex_row().center().gap(TIP_GAP);
        if !account.name.is_empty() {
            let mut words = ui::div();
            ui::style(&mut words).line_height(18.0);
            if name > TIP_NAME { ui::style(&mut words).width(TIP_NAME); }
            ui::add_string(&mut words, string(&account.name));
            ui::add_div(&mut line, words);
        }
        if account.verified { verified(&mut line); }
        let does = if account.address.is_some() { "icons/Link.svg" } else { "icons/Copy.svg" };
        ui::add_icon(&mut line, does, TIP_ICON, themed("text-default", WHITE));
        ui::add_div(bubble, line);
    }, false, |over| { over.left(left(wide)).bottom_fraction(1.0).padding_bottom(8.0); });
} }

/// The row for the profile being drawn; none without accounts.
pub(crate) unsafe fn icons(p: &Profile) -> Option<Element> { unsafe {
    let look = LOOK.load(Ordering::Relaxed);
    let (at, count) = list(p.view)?;
    let (zoom, _) = row::scales()?;
    APP.store(p.app, Ordering::Relaxed);
    // A dark theme has light text; the profile's own theme counts, as for Vencord.
    let dark = colour(p, "text-default", WHITE).2 > 0.5;
    let old_twitter = f::<unsafe extern "C-unwind" fn(u64) -> bool>(OLD_TWITTER)(p.app);
    let (accounts, files): (Vec<Account>, Vec<Text>) = (0..count).filter_map(|n| read(at, n, dark, old_twitter)).unzip();
    if accounts.is_empty() { return None; }

    let (size, gap) = ((look >> 32) as f32 * zoom, look as u32 as f32 * zoom);
    let width = if p.sidebar { SIDEBAR } else { POPOUT } * zoom;
    let first = DRAWN.with_borrow_mut(|d| d.keep(p.view, accounts.clone()));
    let mut whole = ui::div();
    ui::style(&mut whole).flex_row().flex_wrap().gap(gap).width_fraction(1.0);
    for (n, (account, file)) in accounts.iter().zip(files).enumerate() {
        let mut icon = ui::div();
        ui::style(&mut icon).keep_size().size(size, size);
        ui::add_built_in(&mut icon, file.at, file.len, size, p.app);
        tip(&mut icon, n, account, |tip| tip_left(n, size, gap, width, tip));
        if HAND.load(Ordering::Relaxed) { ui::style(&mut icon).pointing_hand(); }
        ui::on_press(&mut icon, first | n as u64);
        ui::add_div(&mut whole, icon);
    }
    Some(ui::finish(whole))
} }

#[cfg(test)]
mod tests {
    use super::*;

    fn account(name: &str, address: Option<&str>) -> Account { Account { name: name.into(), verified: false, address: address.map(Into::into) } }

    #[test]
    fn the_tweak_holds_both_options() {
        assert_eq!(settings("show-connections:32:6"), Some((32, 6)));
        for odd in ["show-connections:0:6", "show-connections:32", "show-connections:a:6", "show-name:1:2"] { assert_eq!(settings(odd), None, "{odd}"); }
    }

    #[test]
    fn a_click_opens_the_page_or_copies_the_name() {
        assert!(matches!(&does(account("a", Some("https://b.c")))[..], [Effect::OpenUrl(u)] if u == "https://b.c"));
        assert!(matches!(&does(account("a", None))[..], [Effect::Copy(n), Effect::Toast(_)] if n == "a"));
        assert!(does(account("", None)).is_empty());
    }

    #[test]
    fn only_discords_own_skype_address_is_let_through() {
        for good in ["skype:some.body-1?userinfo", "skype:a%20b%3Fcall?userinfo"] { assert!(is_skype(good), "{good}"); }
        for bad in ["skype:?userinfo", "skype:a?call", "skype:a?call&x?userinfo", "skype:a b?userinfo", "skype:a/b?userinfo", "skype:\u{e9}?userinfo",
            "Skype:a?userinfo", "file:a?userinfo", "https://a.b/?userinfo"] { assert!(!is_skype(bad), "{bad}"); }
        assert!(!crate::review_dialog::is_link("skype:a?userinfo"), "nobody else's text may open it");
    }

    #[test]
    fn a_click_finds_its_account() {
        let mut d = Drawn { views: VecDeque::new(), gone: 0 };
        let first = d.keep(1, vec![account("a", None), account("b", None)]);
        assert_eq!(d.of(first | 1).unwrap().name, "b");
        assert_eq!(d.keep(1, vec![account("c", None)]), first, "drawn again");
        assert_eq!((d.of(first).unwrap().name.as_str(), d.of(first | 1)), ("c", None));
        for view in 2..1000 {
            let action = d.keep(view, vec![account(&view.to_string(), None)]);
            assert!(owns(action | 0xff));
            assert_eq!(d.of(action).unwrap().name, view.to_string());
        }
        assert_eq!(d.views.len(), KEEP);
        let theirs = [crate::hidden_page::owns, crate::who_reacted::owns, crate::question::owns, crate::server_list::owns, crate::pin_dms::owns, crate::typing_list::owns,
            crate::translate_dialog::owns, crate::category_dialog::owns, crate::drive_upload::owns, crate::timestamp_picker::owns, crate::raw_dialog::owns,
            crate::review_dialog::owns, crate::review_card::owns];
        assert!(theirs.iter().all(|owns| !owns(TAG) && !owns(TAG | 0xffff)));
    }

    #[test]
    fn accounts_are_read_as_discord_keeps_them() {
        let (kind, name) = ("github", "octocat");
        let mut accounts = vec![0u64; 2 * ACCOUNT / 8];
        accounts[1..3].copy_from_slice(&[kind.as_ptr() as u64, kind.len() as u64]);
        accounts[NAME / 8 + 1..NAME / 8 + 3].copy_from_slice(&[name.as_ptr() as u64, name.len() as u64]);
        let bytes = safe_read(accounts.as_ptr() as u64, ACCOUNT).unwrap();
        assert_eq!((text(&bytes, TYPE).as_deref(), text(&bytes, NAME).as_deref(), text(&bytes, 0x18)), (Some(kind), Some(name), None));
        let mut view = vec![0u64; 0xca0 / 8];
        let at = view.as_ptr() as u64;
        assert_eq!(list(at), None, "no accounts");
        view[ACCOUNTS as usize / 8..][..2].copy_from_slice(&[accounts.as_ptr() as u64, 2]);
        assert_eq!(list(at), Some((accounts.as_ptr() as u64, 2)));
        view[LOADED as usize / 8] = 2;
        assert_eq!(list(at), None, "not loaded yet");
    }

    #[test]
    fn a_tooltip_stays_inside_its_row() {
        assert_eq!(tip_left(0, 32.0, 6.0, 268.0, 100.0), 0.0, "at the left edge");
        assert_eq!(tip_left(3, 32.0, 6.0, 268.0, 100.0), -34.0, "over the middle of its icon");
        assert_eq!(tip_left(6, 32.0, 6.0, 268.0, 100.0), 168.0 - 228.0, "at the right edge");
        assert_eq!(tip_left(7, 32.0, 6.0, 268.0, 100.0), 0.0, "the next line");
        assert_eq!(tip_left(4, 400.0, 6.0, 268.0, 100.0), 150.0, "icons wider than the row");
    }

    /// `cargo test -p vinny-loader -- --ignored connections::`: the guards against the frozen copy.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in CALLED.into_iter().chain(TABLES).chain(CURSOR) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        let text = m.section("__TEXT", "__text").unwrap();
        let code = |at: u64| u32::from_le_bytes(file[(text.offset as u64 + at + m.text_base - text.addr) as usize..][..4].try_into().unwrap());
        // Discord goes through the accounts of the same view.
        assert_eq!(code(0xcff674), 0xf940_0000 | (ACCOUNTS as u32 / 8) << 10 | 23 << 5 | 26, "ldr x26, [x23, #0xc90]");
        assert_eq!(code(0xcff678), 0xf940_0000 | ((ACCOUNTS as u32 + 8) / 8) << 10 | 23 << 5 | 21, "ldr x21, [x23, #0xc98]");
        assert_eq!(code(0xcff6b8), 0x5280_0008 | (ACCOUNT as u32) << 5, "mov w8, #0x98");
        assert_eq!(code(0xcff6c4), 0xa97f_f319, "ldp x25, x28, [x24, #-0x8]: the type");
        assert_eq!(code(0xcc5a8c), 0xf940_0000 | (LOADED as u32 / 8) << 10 | 8, "ldr x8, [x0, #0x8d0]");
        assert_eq!(code(0x72eed68), 0x3940_0000 | (VERIFIED as u32) << 10 | 21 << 5 | 27, "ldrb w27, [x21, #0x90]");
        // The cursor: its byte in a style, "mouse_cursor" by name, and number 5 in the table of cursors.
        assert_eq!(code(0xaa3ec18), 0x3940_0000 | 0x27d << 10 | 19 << 5 | 8, "ldrb w8, [x19, #0x27d]");
        assert_eq!((code(0xaa3ec28), &file[0x1531e63c..][..12]), (0x9118_f021, &b"mouse_cursor"[..]));
        let hand = 0x9f479f0 + u32::from_le_bytes(file[0x14907100 + 5 * 4..][..4].try_into().unwrap()) as u64;
        assert_eq!(code(hand), 0x9400_0000 | ((0xa53c25c - hand) / 4) as u32, "pointingHandCursor");
        // Skype's address holds the id, encoded as encodeURIComponent does (mode 1).
        assert_eq!((code(0xe6878d8), code(0xe6878e4)), (0xf940_1000, 0x5280_0022));
        assert!(file[0x164f1d66..].starts_with(b"\x06skype:\xc0\x09?userinfo\0"));
        // The files drawn in the tooltip.
        for icon in ["mana/flower-star.svg", "icons/CheckmarkSmallBold.svg", "icons/Link.svg", "icons/Copy.svg"] {
            assert!(file.windows(icon.len()).any(|w| w == icon.as_bytes()), "{icon}");
        }
    }
}
