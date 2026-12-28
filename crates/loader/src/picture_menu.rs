//! ReverseImageSearch: "Search Image" in the menu of a message whose image was right-clicked, and
//! in the media viewer's image menu. `vault/Research/Menu Plugins - Pictures and Emoji.md`.
//!
//! The message menu's props have the media that was clicked at +0xa8: an `Option<Box<Media>>` [V].
//! `Media` (0x2f8 bytes) is what the media viewer shows too [V]. The message menu asks here through
//! `menu_plugins.rs`; the viewer's menu is hooked here, at the function that makes its items: two
//! sections (copy, save, share; the link's items), put together by its caller, which leaves out
//! empty ones [V].
//!
//! D15: addresses are never logged.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use vinny::core::Effect;
use vinny::plugins::reverse_image_search as search;
use vinny_hook::inline::safe_read;

use crate::menus::{icons, Line, Place, Rich};

/// Start, end and FNV-1a of a function of this build.
type Range = (u64, u64, u64);

/// `items(&groups, &Rc<Media>, &address) -> [Vec<MenuItem>; 2]` (x8), for the viewer's menu only.
const VIEWER_ITEMS: Range = (0x49a7818, 0x49a790c, 0x57238bd585f65d0d);
/// Relied on: its caller (the viewer's image menu), what puts the sections together, which address
/// of a `Media` is shown and which is its link, and its constructor for attachments and embeds.
/// The viewer draws the items its own way: one item, and what a submenu opens (it asks the
/// content's closure, as the message menu does). [`CLICK`] and what it calls run an item's click.
const WITNESSES: [Range; 9] = [
    (0x4a1edb0, 0x4a1f5f4, 0xe55602f4b7404d3c),
    (0x4a06b98, 0x4a06d5c, 0x86145b53d8b64732),
    (0x4a01730, 0x4a04a58, 0xc6607ab05393a1ff),
    (0x4a131fc, 0x4a13360, 0xf82bb4ba6ed1c575),
    CLICK,
    (0x92336b8, 0x92337ac, 0xe8e61762b21c8d33),
    SHOWN,
    LINK,
    MEDIA_NEW,
];
const CLICK: Range = (0x49c6050, 0x49c6068, 0xe58945fe397d97e4);
const SHOWN: Range = (0xd358564, 0xd3585a0, 0xc8040fd1cfd7a87c);
const LINK: Range = (0xa903244, 0xa90332c, 0x237d95a2ab915153);
const MEDIA_NEW: Range = (0xd3575b0, 0xd358394, 0xd8317106be1db8be);

/// In the message menu's props: the clicked media, 0 if none.
const PROPS_MEDIA: u64 = 0xa8;
/// In a `Media`: the address it is shown from, its own address (what "Copy Link" gives), both
/// `String`s, and whether it is a video (1), a GIF played as one (2) or an image (0).
const MEDIA_SHOWN: u64 = 0x40;
const MEDIA_LINK: u64 = 0x88;
const MEDIA_FORM: u64 = 0x2f1;
/// A `Media` behind an `Rc` or `Arc`: after the two counts.
const COUNTS: u64 = 0x10;
const LONGEST: u64 = 1 << 16;

static ON: AtomicBool = AtomicBool::new(false);
/// Whether [`install`] found everything it knows.
static KNOWN: AtomicBool = AtomicBool::new(false);
pub fn set(on: bool) { ON.store(on, Ordering::Relaxed); }

thread_local! {
    /// The viewer menu being made: where its sections go, and the image's address.
    static VIEWER: Cell<Option<(u64, String)>> = const { Cell::new(None) };
    /// The same menu, for ImageZoom.
    static ZOOM: Cell<Option<u64>> = const { Cell::new(None) };
}

fn word(at: u64) -> Option<u64> { safe_read(at, 8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes"))) }

/// A web address in a `String` (capacity, pointer, length).
fn address(at: u64) -> Option<String> {
    let (ptr, len) = (word(at + 8)?, word(at + 16)?);
    if len == 0 || len > LONGEST { return None; }
    String::from_utf8(safe_read(ptr, len as usize)?).ok().filter(|a| a.starts_with("https://") || a.starts_with("http://"))
}

fn is_image(media: u64) -> bool { safe_read(media + MEDIA_FORM, 1).is_some_and(|b| b[0] == 0) }

/// The address of the image that was right-clicked, from the message menu's props. Vencord's
/// `itemHref ?? itemSrc`.
pub fn clicked(props: u64) -> Option<String> {
    if !ON.load(Ordering::Relaxed) || !KNOWN.load(Ordering::Relaxed) { return None; }
    image(props)
}

/// The same whether ReverseImageSearch runs or not (ExpressionManager's "Upload as Emoji").
pub fn any(props: u64) -> Option<String> { if KNOWN.load(Ordering::Relaxed) { image(props) } else { None } }

fn image(props: u64) -> Option<String> {
    let media = word(props.checked_add(PROPS_MEDIA)?)?;
    if media < 0x1000 || !is_image(media) { return None; }
    address(media + MEDIA_LINK).or_else(|| address(media + MEDIA_SHOWN))
}

/// "Search Image" for the image at `src`; `kind` is the menu's kind of item.
pub fn line(src: &str, kind: fn(Rich) -> Line) -> Line {
    let item = |id, label: &str, icon, urls: Vec<String>| kind(Rich {
        id, label: label.into(), icon,
        act: Rc::new(move |_, _| crate::native::effects(urls.iter().cloned().map(Effect::OpenUrl).collect())),
    });
    let urls = search::searches(src);
    let mut lines: Vec<Line> = search::ENGINES.iter().zip(&urls).map(|((name, id, _), url)| item(id, name, None, vec![url.clone()])).collect();
    lines.push(item("search-image-all", "All", Some(icons::OPEN_EXTERNAL), urls.to_vec()));
    Line::Sub { id: "search-image", label: "Search Image".into(), icon: Some(icons::SEARCH), lines }
}

extern "C" fn before(_: u64, regs: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(|| {
        let r = unsafe { &*regs };
        let asked = ON.load(Ordering::Relaxed).then(|| {
            let media = word(r[1])?.checked_add(COUNTS)?;
            is_image(media).then(|| address(r[2])).flatten().map(|src| (r[8], src))
        });
        VIEWER.set(asked.flatten());
        ZOOM.set(word(r[1]).and_then(|rc| rc.checked_add(COUNTS)).filter(|&media| crate::image_zoom::has_lens(media)).map(|_| r[8]));
        // After the image's address was read: ViewIcons, for a picture it opened.
        if let Some(media) = word(r[1]).and_then(|rc| rc.checked_add(COUNTS)) { unsafe { crate::image_viewer::link(media, r[2]) } }
    });
}

extern "C" fn after(_: u64, _: *const [u64; 9]) {
    let _ = std::panic::catch_unwind(search_items);
    let _ = std::panic::catch_unwind(|| {
        let (Some(out), Some(lines)) = (ZOOM.take(), crate::image_zoom::menu()) else { return };
        // At the end of the menu: after the link's items, if it has any.
        let add = |section: u64| if word(section).is_none_or(|cap| cap == u64::MAX) { 0 } else { unsafe { crate::menus::add(section, Place::End, &lines) } };
        if add(out + 0x18) == 0 { add(out); }
    });
}

fn search_items() {
    let Some((out, src)) = VIEWER.take() else { return };
    let line = [line(&src, Line::Viewless)];
    // At the end of the link's items, as Vencord; without them, a group of its own.
    let add = |section: u64, place| if word(section).is_none_or(|cap| cap == u64::MAX) { 0 } else { unsafe { crate::menus::add(section, place, &line) } };
    if add(out + 0x18, Place::GroupOf("copy-native-link")) == 0 { add(out, Place::End); }
}

pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    for range in WITNESSES.iter().chain([&VIEWER_ITEMS]) {
        if crate::settings_menu::section_hash(m, *range) != Some(range.2) {
            return Err(format!("this Discord's code at +{:#x} isn't what Vinny knows", range.0));
        }
    }
    vinny_hook::points::hookable(m, m.text_base + VIEWER_ITEMS.0)?;
    std::mem::forget(unsafe { vinny_hook::inline::around((m.text_base + slide + VIEWER_ITEMS.0) as usize, 0, before, after)? });
    KNOWN.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `Media` with these addresses, as the message menu's props hold it.
    struct Fake { media: Box<[u8; 0x2f8]>, _text: [String; 2] }
    fn fake(link: &str, shown: &str, form: u8) -> Fake {
        let text = [link.to_string(), shown.to_string()];
        let mut media = Box::new([0u8; 0x2f8]);
        for (at, t) in [(MEDIA_LINK, &text[0]), (MEDIA_SHOWN, &text[1])] {
            for (i, v) in [t.capacity() as u64, t.as_ptr() as u64, t.len() as u64].into_iter().enumerate() {
                media[at as usize + i * 8..][..8].copy_from_slice(&v.to_le_bytes());
            }
        }
        media[MEDIA_FORM as usize] = form;
        Fake { media, _text: text }
    }
    fn found(f: &Fake) -> Option<String> {
        let mut props = [0u64; 0x20];
        props[PROPS_MEDIA as usize / 8] = f.media.as_ptr() as u64;
        image(props.as_ptr() as u64)
    }

    #[test]
    fn an_image_that_was_clicked_gives_its_link_else_what_is_shown() {
        assert_eq!(found(&fake("https://a/b.png", "https://m/b.png", 0)).as_deref(), Some("https://a/b.png"));
        assert_eq!(found(&fake("", "https://m/b.png", 0)).as_deref(), Some("https://m/b.png"));
        assert_eq!(found(&fake("https://a/b.mp4", "https://m/b.png", 1)), None, "a video");
        assert_eq!(found(&fake("/Users/a.png", "", 0)), None, "not on the web");
        assert_eq!(image([0u64; 0x20].as_ptr() as u64), None, "no media: the message itself");
        assert_eq!(image(0), None);
        assert!(clicked(0).is_none(), "off");
    }

    #[test]
    fn the_menu_is_vencords() {
        let Line::Sub { id, label, lines, .. } = line("https://a/b.png", Line::Rich) else { panic!("a submenu") };
        assert_eq!((id, label.as_str(), lines.len()), ("search-image", "Search Image", 8));
        let names: Vec<_> = lines.iter().map(|l| match l { Line::Rich(r) => (r.id, r.label.as_str()), _ => panic!("an item") }).collect();
        assert_eq!((names[0], names[7]), (("search-image-Google", "Google"), ("search-image-all", "All")));
    }

    /// `cargo test -p vinny-loader -- --ignored`: the guards, and what the code there shows.
    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let home = std::env::var("HOME").unwrap();
        let file = std::fs::read(format!("{home}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord")).expect("the frozen build");
        let m = vinny_hook::macho::MachO::parse(&file).unwrap();
        for range in WITNESSES.iter().chain([&VIEWER_ITEMS]) { assert_eq!(crate::settings_menu::section_hash(&m, *range), Some(range.2), "+{:#x}", range.0); }
        vinny_hook::points::hookable(&m, m.text_base + VIEWER_ITEMS.0).unwrap();
        let word = |at: u64| u32::from_le_bytes(file[at as usize..at as usize + 4].try_into().unwrap());
        // ldrb w8, [x0, #form]; ldp x8, x1, [x0, #shown + 8]: what is shown, unless it is a video.
        assert_eq!([word(SHOWN.0), word(0xd35858c)], [0x3940_0008 | (MEDIA_FORM as u32) << 10, 0xa940_0408 | (MEDIA_SHOWN as u32 / 8 + 1) << 15]);
        // add x0, x20, #link: a media's link.
        assert_eq!(word(0xa903290), 0x9100_0280 | (MEDIA_LINK as u32) << 10);
        // ldr x25, [x19, #media]: the message menu's props (x19) have the media.
        assert_eq!(word(0x3c3ed04), 0xf940_0279 | (PROPS_MEDIA as u32 / 8) << 10);
        // The viewer's menu: x8, x0, x1 and x2 on its stack, then the call.
        assert_eq!([0x4a1f210u64, 0x4a1f214, 0x4a1f218, 0x4a1f21c].map(word), [0x9130_e3e8, 0x9125_03e0, 0x9124_e3e1, 0x9118_83e2]);
        assert_eq!(word(0x4a1f220) & 0x3ff_ffff, ((VIEWER_ITEMS.0 as i64 - 0x4a1f220) / 4) as u32 & 0x3ff_ffff);
        // A click there: ldr x8, [x0], #8; cbz x8, the ret: a handler that asks for a view does nothing.
        assert_eq!([CLICK.0, CLICK.0 + 4, CLICK.0 + 0x14].map(word), [0xf840_8408, 0xb400_0088, 0xd65f_03c0]);
        // The id that Vencord's place is found by.
        assert!(file.windows(16).any(|w| w == b"copy-native-link"));
    }
}
