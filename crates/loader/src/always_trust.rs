//! AlwaysTrust: a clicked link opens without the "Leaving Discord" popup (`domain`) or the
//! "Potentially Dangerous Download" one (`file`) (Vencord's AlwaysTrust).
//!
//! Research: `vault/Research/AlwaysTrust.md`.
//!
//! Stable 2.0.102170 [V]: `+0xb74dc0c` answers what a clicked link does, through `+0xb73b27c`
//! (`ops-chat/src/masked_links.rs`). The answer's first word: 0x4c open it, 0x4d "Leaving
//! Discord" (with the domain, a `String` at +0x20, and at +0x38 whether the link is something
//! other than http or https), 0x4f a download, others not Vinny's to
//! change (0x50 comes from the blocked domains). The download answer is given before the
//! later checks, so it isn't rewritten: `+0xd6d95f8`, which says whether a link is a
//! download, says no while that function asks, and Discord's other checks still run.
//! A link that isn't http or https opens another app: Discord asks about those even on a trusted
//! domain, and so does Vencord, so that popup stays.
//! Nothing is saved: the list of domains you trusted stays as it is.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

type Range = (u64, u64, u64);

unsafe extern "C" { fn free(at: *mut c_void); }

const ANSWER: Range = (0xb74dc0c, 0xb74dc58, 0x56ef5765935b0b8c);
const DOWNLOAD: Range = (0xd6d95f8, 0xd6d9be4, 0x5e508d2924860392);
/// Relied on: what gives the answers their meaning, and who reads them.
const MEANING: [Range; 4] = [
    (0xd6ca824, 0xd6ca8d0, 0x397b37d556035e27),
    (0xb73b27c, 0xb73c070, 0xffa59bc46ecebd74),
    (0x3c4e5d8, 0x3c4ea14, 0x457f9b76e2b3499d),
    (0x721f620, 0x7220150, 0x663be9078e018274),
];

const OPEN: u64 = 0x4c;
const LEAVING: u64 = 0x4d;
/// In a "Leaving Discord" answer, in words: the domain's capacity and pointer.
const DOMAIN_CAPACITY: usize = 4;
const DOMAIN_TEXT: usize = 5;
/// The byte that says the link isn't http or https: `+0xd6ca824`.
const OTHER_SCHEME: usize = 0x38;

static DOMAIN: AtomicBool = AtomicBool::new(false);
static FILE: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Where the answers being made go (x8 on the way in).
    static ASKING: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// gpui's `Option<String>`: capacity (-1 for none), pointer, length.
#[repr(C)]
struct Text([u64; 3]);

type Download = unsafe extern "C-unwind" fn(u64, u64) -> Text;

/// `domain` was switched. Any thread, as the next.
pub fn set_domain(on: bool) { DOMAIN.store(on, Ordering::Relaxed); }
pub fn set_file(on: bool) { FILE.store(on, Ordering::Relaxed); }

extern "C" fn asked(_: u64, regs: *const [u64; 9]) {
    let answer = unsafe { (*regs)[8] };
    crate::open_in_app::fresh();
    ASKING.with_borrow_mut(|a| a.push(answer));
}

extern "C" fn answered(_: u64, _: *const [u64; 9]) {
    let Some(at) = ASKING.with_borrow_mut(Vec::pop) else { return };
    let answer = at as *mut u64;
    unsafe {
        let asks = answer.read() == LEAVING;
        // OpenInApp's links: no app needs a popup first, whoever else is on.
        if (asks || answer.read() == OPEN) && link(answer).is_some_and(|l| crate::open_in_app::takes(l)) {
            if asks { trust(answer); }
            return;
        }
        if !DOMAIN.load(Ordering::Relaxed) || !asks || (at as *const u8).add(OTHER_SCHEME).read() != 0 { return; }
        trust(answer);
    }
}

/// The link in an "open it" or a "Leaving Discord" answer: a `String` at +0x8.
unsafe fn link<'a>(answer: *const u64) -> Option<&'a str> {
    unsafe {
        let (text, len) = (answer.add(2).read(), answer.add(3).read());
        if text < 0x1000 || len > 1 << 16 { return None; }
        std::str::from_utf8(std::slice::from_raw_parts(text as *const u8, len as usize)).ok()
    }
}

/// "Leaving Discord" becomes "open it".
unsafe fn trust(answer: *mut u64) {
    unsafe {
        // Nobody will read the domain now; Discord's strings are the system's to free.
        if answer.add(DOMAIN_CAPACITY).read() != 0 { free(answer.add(DOMAIN_TEXT).read() as *mut c_void); }
        answer.write(OPEN);
    }
}

unsafe extern "C-unwind" fn download(link: u64, len: u64) -> Text {
    if FILE.load(Ordering::Relaxed) && ASKING.with_borrow(|a| !a.is_empty()) { return Text([u64::MAX, 0, 0]); }
    let original: Download = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize) };
    unsafe { original(link, len) }
}

/// Runs before Discord's main.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in [ANSWER, DOWNLOAD].into_iter().chain(MEANING) {
        if crate::settings_menu::section_hash(m, range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    for range in [ANSWER, DOWNLOAD] { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + ANSWER.0) as usize, 0, asked, answered)? });
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + DOWNLOAD.0) as usize, download as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" { fn malloc(size: usize) -> *mut c_void; }

    #[test]
    fn only_the_two_popups_are_left_out_and_only_as_switched() {
        unsafe extern "C-unwind" fn discords(_: u64, _: u64) -> Text { Text([3, 0, 3]) }
        ORIGINAL.store(discords as *const () as u64, Ordering::Relaxed);
        let run_as = |kind: u64, other_scheme: u64| {
            let domain = unsafe { malloc(8) } as u64;
            let mut answer = [kind, 0, 0, 0, 8, domain, 3, other_scheme];
            let mut regs = [0; 9];
            regs[8] = answer.as_mut_ptr() as u64;
            asked(0, &regs);
            let download = unsafe { download(0, 0) }.0[0] == 3;
            answered(0, &regs);
            if answer[0] == kind { unsafe { free(domain as *mut c_void) }; }
            (answer[0], download)
        };
        let run = |kind: u64| run_as(kind, 0);
        assert_eq!(run(LEAVING), (LEAVING, true), "off");
        set_domain(true);
        assert_eq!(run(LEAVING), (OPEN, true));
        assert_eq!(run_as(LEAVING, 1).0, LEAVING, "steam: and the like still ask");
        for other in [0x4b, 0x4e, 0x4f, 0x50] { assert_eq!(run(other).0, other); }
        set_domain(false);
        set_file(true);
        assert_eq!(run(LEAVING), (LEAVING, false));
        assert_eq!(unsafe { download(0, 0) }.0[0], 3, "others who ask get Discord's answer");
        set_file(false);
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards against the frozen copy of stable 2.0.102170.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in [ANSWER, DOWNLOAD].into_iter().chain(MEANING) { assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0); }
        for range in [ANSWER, DOWNLOAD] { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
