//! ImageFilename (port of Vencord's): the file's name in a tooltip over a picture
//! or GIF in the chat. `vault/Research/ImageFilename.md`.
//!
//! Discord's builders are wrapped: their box gets the account panel's kind of
//! tooltip (`panel.rs`), inside the top of the picture. For an attachment the name
//! is its `url`, read from the message off Discord's draw (`asked.rs`). For an
//! embed it is one of the addresses in the media Discord is drawing.
#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use crate::asked::Asked;
use crate::message_row as row;
use crate::message_row::Range;
use vinny_hook::inline::safe_read;

/// One picture or video of a message: `(message, place in its attachments, &view,
/// ..; x0-x6, d0-d2) -> box`. No stack arguments [V].
const TILE: Range = (0x677c6d8, 0x677cca4, 0xf51f7748ad13c7f7);

/// The embed builders. Each takes the media in a register and returns one box [V].
/// A rich embed's picture: `(media, x1, w2, x3; d0)`.
const RICH: Range = (0x6759e34, 0x675a08c, 0x34e4f1ee02ac380c);
/// One tile of a rich embed's gallery: `(media, x1, x2)`.
const GALLERY: Range = (0x675a2e8, 0x675a4c4, 0xd85c57db5abda570);
/// A video or GIF embed: `(x0, x1, media, x3, w4, x5, x6; d0, d1)`.
const PLAYER: Range = (0x6755474, 0x6757444, 0x7d3998b98a498f4e);
/// The two ways into the chat's picture builder for a linked picture,
/// `(x0, x1, media, ..; d0-d2)`. The first has two stack arguments.
const LINKED: Range = (0x677d728, 0x677d770, 0x4b2608b595570d26);
const LINKED_SCALED: Range = (0x677d770, 0x677d840, 0x3e4b0432c062c88e);
/// Not called: reads the media's addresses, `String`s at +0x20, +0x50 (or none)
/// and +0x80.
const ADDRESSES: Range = (0x6757a64, 0x6757bcc, 0xfa33ea5b635380c8);

const OFF: u8 = 0;
const NAME: u8 = 1;
const URL: u8 = 2;
static MODE: AtomicU8 = AtomicU8::new(OFF);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);
static RICH_WAS: AtomicU64 = AtomicU64::new(0);
static PLAYER_WAS: AtomicU64 = AtomicU64::new(0);
static GALLERY_WAS: AtomicU64 = AtomicU64::new(0);
static LINKED_WAS: AtomicU64 = AtomicU64::new(0);
static LINKED_SCALED_WAS: AtomicU64 = AtomicU64::new(0);

/// `image-filename:<showFullUrl>`.
pub fn settings(id: &str) -> Option<bool> { id.strip_prefix("image-filename:")?.parse().ok() }

/// `None`: off. `Some(showFullUrl)`: on.
pub fn set(full: Option<bool>) { MODE.store(full.map_or(OFF, |full| if full { URL } else { NAME }), Ordering::Relaxed); }

pub fn on() -> bool { MODE.load(Ordering::Relaxed) != OFF }

/// Vencord's `getTitle`: the file's name, or the whole address (GIF sites, or
/// asked for); nothing for what isn't a picture.
fn title(url: &str, full: bool) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let rest = rest.split(['?', '#']).next()?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
    let gif = gif_site(&host);
    let picture = path.rsplit_once('.').is_some_and(|(_, ext)| ["png", "jpg", "jpeg", "gif", "webp", "avif"].iter().any(|e| ext.eq_ignore_ascii_case(e)));
    if !gif && !picture { return None; }
    if gif || full { return Some(url); }
    path.rsplit('/').next()
}

fn gif_site(host: &str) -> bool {
    ["tenor.com", "giphy.com", "imgur.com"].iter()
        .any(|site| host.strip_suffix(site).is_some_and(|sub| sub.is_empty() || sub.len() > 1 && sub.ends_with('.')))
}

/// An address as it was before Discord's picture proxy: what follows `/https/`.
fn unproxied(url: String) -> String {
    let proxied = url.strip_prefix("https://images-ext-").and_then(|rest| rest.split_once("/external/"))
        .and_then(|(_, rest)| rest.split_once("/https/"));
    match proxied { Some((_, original)) => format!("https://{original}"), None => url }
}

/// The address an embed's tooltip is about, of those its media has. A video
/// player only counts for the GIF sites.
fn chosen(addresses: impl Iterator<Item = String>, player: bool) -> Option<String> {
    addresses.map(unproxied).find(|url| {
        let gif = url.split_once("://").and_then(|(_, rest)| rest.split(['/', '?', '#']).next()).is_some_and(gif_site);
        if player { gif } else { title(url, true).is_some() }
    })
}

/// A media's addresses (see [`ADDRESSES`]).
fn addresses(media: u64) -> impl Iterator<Item = String> {
    let word = |at| safe_read(at, 8).and_then(|b| Some(u64::from_le_bytes(b.try_into().ok()?)));
    [0x20, 0x50, 0x80].into_iter().filter_map(move |at| {
        // A String: capacity (all ones: none), pointer, length. The third is
        // only there when the second is.
        if at != 0x20 && word(media + 0x50)? == u64::MAX { return None; }
        let (from, len) = (word(media + at + 8)?, word(media + at + 16)?);
        if !(9..=4096).contains(&len) { return None; }
        String::from_utf8(safe_read(from, len as usize)?).ok().filter(|url| url.starts_with("https://"))
    })
}

/// The `url` of a message's attachment at `place`, from its JSON.
fn url_of(json: &str, place: usize) -> Option<String> {
    let message: serde_json::Value = serde_json::from_str(json).ok()?;
    message.get("attachments")?.get(place)?.get("url")?.as_str().map(str::to_string)
}

static URLS: Asked<(u64, u32), Option<String>> = Asked::new(|account, (message, place)| {
    url_of(&crate::message_text::json(Some(account), None, message)?, place as usize)
});

/// A picture removed before this one moves it up a place, so what is known goes stale: once a
/// second it is looked up again as it is drawn (being hovered draws it).
fn url_at(message: u64, place: u32) -> Option<String> {
    static ASKED: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if asked.is_none_or(|at| at.elapsed().as_secs() >= 1) { *asked = Some(std::time::Instant::now()); URLS.old(); }
    drop(asked);
    URLS.get((message, place)).flatten()
}

/// A text kept for Discord's boxes to point at. Past the most, no tooltip.
fn kept(text: &str) -> Option<&'static str> {
    static KEPT: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(HashSet::new);
    if let Some(&had) = kept.get(text) { return Some(had); }
    if kept.len() >= 4096 { return None; }
    let new: &'static str = Box::leak(text.into());
    kept.insert(new);
    Some(new)
}

unsafe fn named(tile: u64, url: Option<String>, mode: u8) -> u64 {
    let Some(url) = url else { return tile };
    let Some(text) = title(&url, mode == URL).and_then(kept) else { return tile };
    let tip = crate::panel::bubble_over(text, |strip| {
        strip.top(8.0);
        // An address is wider than most pictures, whose frame cuts it off: in lines, inside it.
        if text.len() > 40 { strip.left(8.0).right(8.0); }
    });
    crate::panel::child(tile, tip)
}

type Tile = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, f64, f64, f64) -> u64;

unsafe extern "C-unwind" fn tile(message: u64, place: u64, view: u64, a: u64, b: u64, c: u64, d: u64, x: f64, y: f64, z: f64) -> u64 {
    let original: Tile = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    let made = original(message, place, view, a, b, c, d, x, y, z);
    let mode = MODE.load(Ordering::Relaxed);
    if mode == OFF { return made; }
    catch_unwind(AssertUnwindSafe(|| {
        let url = u32::try_from(place).ok().and_then(|place| url_at(message, place));
        named(made, url, mode)
    })).unwrap_or(made)
}

/// An embed's box, with `media`'s tooltip.
unsafe fn embedded(made: u64, media: u64, player: bool) -> u64 {
    let mode = MODE.load(Ordering::Relaxed);
    if mode == OFF { return made; }
    catch_unwind(AssertUnwindSafe(|| named(made, chosen(addresses(media), player), mode))).unwrap_or(made)
}

type Rich = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, f64) -> u64;

unsafe extern "C-unwind" fn rich(media: u64, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, x: f64) -> u64 {
    let original: Rich = std::mem::transmute(RICH_WAS.load(Ordering::Relaxed) as usize);
    let made = original(media, a, b, c, d, e, f, g, x);
    embedded(made, media, false)
}

type Gallery = unsafe extern "C-unwind" fn(u64, u64, u64) -> u64;

unsafe extern "C-unwind" fn gallery(media: u64, a: u64, b: u64) -> u64 {
    let original: Gallery = std::mem::transmute(GALLERY_WAS.load(Ordering::Relaxed) as usize);
    let made = original(media, a, b);
    embedded(made, media, false)
}

type Player = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, f64, f64) -> u64;

unsafe extern "C-unwind" fn player(a: u64, b: u64, media: u64, c: u64, d: u64, e: u64, f: u64, g: u64, x: f64, y: f64) -> u64 {
    let original: Player = std::mem::transmute(PLAYER_WAS.load(Ordering::Relaxed) as usize);
    let made = original(a, b, media, c, d, e, f, g, x, y);
    embedded(made, media, true)
}

type Linked = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, f64, f64, f64, u64, u64) -> u64;

unsafe extern "C-unwind" fn linked(a: u64, b: u64, media: u64, c: u64, d: u64, e: u64, f: u64, g: u64, x: f64, y: f64, z: f64, s: u64, t: u64) -> u64 {
    let original: Linked = std::mem::transmute(LINKED_WAS.load(Ordering::Relaxed) as usize);
    let made = original(a, b, media, c, d, e, f, g, x, y, z, s, t);
    embedded(made, media, false)
}

type Scaled = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, u64, f64, f64, f64) -> u64;

unsafe extern "C-unwind" fn linked_scaled(a: u64, b: u64, media: u64, c: u64, d: u64, e: u64, f: u64, g: u64, x: f64, y: f64, z: f64) -> u64 {
    let original: Scaled = std::mem::transmute(LINKED_SCALED_WAS.load(Ordering::Relaxed) as usize);
    let made = original(a, b, media, c, d, e, f, g, x, y, z);
    embedded(made, media, false)
}

const HOOKS: [Range; 6] = [TILE, RICH, GALLERY, PLAYER, LINKED, LINKED_SCALED];

/// After `panel::install`, whose boxes the tooltip is made of.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::panel::ready() || !crate::ui::enabled() { return Err("Vinny's boxes aren't available".into()); }
    row::prepare(m, slide, &HOOKS)?;
    row::prepare(m, slide, &[ADDRESSES])?;
    let hooks = [(TILE, tile as *const () as usize, &ORIGINAL), (RICH, rich as *const () as usize, &RICH_WAS),
        (GALLERY, gallery as *const () as usize, &GALLERY_WAS), (PLAYER, player as *const () as usize, &PLAYER_WAS), (LINKED, linked as *const () as usize, &LINKED_WAS),
        (LINKED_SCALED, linked_scaled as *const () as usize, &LINKED_SCALED_WAS)];
    for (range, ..) in &hooks { vinny_hook::points::hookable(m, m.text_base + range.0)?; }
    for (range, to, was) in hooks {
        let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + range.0) as usize, to)? };
        was.store(hook.original as u64, Ordering::Relaxed);
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_is_vencords() {
        let file = "https://cdn.discordapp.com/attachments/1/2/cat.PNG?ex=a&hm=b";
        assert_eq!(title(file, false), Some("cat.PNG"));
        assert_eq!(title(file, true), Some(file));
        for gif in ["https://tenor.com/view/x-123", "https://media.tenor.com/abc/x.mp4", "https://i.imgur.com/a.gifv"] {
            assert_eq!(title(gif, false), Some(gif), "a GIF site always shows the address");
        }
        for none in ["https://cdn.discordapp.com/attachments/1/2/clip.mp4", "https://nottenor.com/a", "https://example.test/png", "cat.png"] {
            assert_eq!(title(none, false), None, "{none}");
        }
        assert_eq!(settings("image-filename:true"), Some(true));
        assert_eq!(settings("image-filename:"), None);
    }

    #[test]
    fn an_embeds_address() {
        let proxied = "https://images-ext-1.discordapp.net/external/abc/https/i.imgur.com/a.png".to_string();
        assert_eq!(unproxied(proxied.clone()), "https://i.imgur.com/a.png");
        let video = "https://i.ytimg.com/vi/x/max.jpg".to_string();
        assert_eq!(chosen([video.clone(), "https://media.tenor.com/a/x.mp4".into()].into_iter(), true).as_deref(), Some("https://media.tenor.com/a/x.mp4"));
        assert_eq!(chosen([video.clone()].into_iter(), true), None, "a video's thumbnail is no GIF");
        assert_eq!(chosen(["https://example.test/page".into(), video.clone()].into_iter(), false), Some(video));
    }

    #[test]
    fn the_media_s_strings() {
        let (first, second) = ("https://a.test/1.png", "https://a.test/2.png");
        let mut media = [0u64; 19];
        for (at, text) in [(0x20, first), (0x80, second)] {
            (media[at / 8 + 1], media[at / 8 + 2]) = (text.as_ptr() as u64, text.len() as u64);
        }
        media[0x50 / 8] = u64::MAX;
        let read = |media: &[u64; 19]| addresses(media.as_ptr() as u64).collect::<Vec<_>>();
        assert_eq!(read(&media), [first]);
        media[0x50 / 8] = 0;
        assert_eq!(read(&media), [first, second]);
    }

    #[test]
    fn the_attachment_at_its_place() {
        let json = r#"{"attachments":[{"url":"https://a/1.png"},{"url":"https://a/2.png"}]}"#;
        assert_eq!(url_of(json, 1).as_deref(), Some("https://a/2.png"));
        assert_eq!(url_of(json, 2), None);
        assert_eq!(url_of("{}", 0), None);
    }

    #[test]
    #[ignore]
    fn guards_match_the_frozen_build() {
        let path = format!("{}/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord", std::env::var("HOME").unwrap());
        let data = std::fs::read(path).unwrap();
        let m = vinny_hook::macho::MachO::parse(&data).unwrap();
        for range in HOOKS.into_iter().chain([ADDRESSES]) {
            assert_eq!(crate::settings_menu::section_hash(&m, range), Some(range.2), "+{:#x}", range.0);
        }
        for range in HOOKS { vinny_hook::points::hookable(&m, m.text_base + range.0).unwrap(); }
    }
}
