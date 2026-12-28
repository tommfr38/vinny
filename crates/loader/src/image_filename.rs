//! ImageFilename (port of Vencord's): the file's name in a tooltip over a picture
//! attachment in the chat. `vault/Research/ImageFilename.md`.
//!
//! Discord's tile builder is wrapped: its box gets the account panel's kind of
//! tooltip (`panel.rs`), inside the top of the picture. The name is the
//! attachment's `url`, read from the message off Discord's draw (`asked.rs`).
//!
//! Attachments only: a picture that is an embed is built elsewhere.
#![allow(unsafe_op_in_unsafe_fn)]

use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};

use crate::asked::Asked;
use crate::message_row as row;
use crate::message_row::Range;

/// One picture or video of a message: `(message, place in its attachments, &view,
/// ..; x0-x6, d0-d2) -> box`. No stack arguments [V].
const TILE: Range = (0x677c6d8, 0x677cca4, 0xf51f7748ad13c7f7);

const OFF: u8 = 0;
const NAME: u8 = 1;
const URL: u8 = 2;
static MODE: AtomicU8 = AtomicU8::new(OFF);
static ORIGINAL: AtomicU64 = AtomicU64::new(0);

/// `image-filename:<showFullUrl>`.
pub fn settings(id: &str) -> Option<bool> { id.strip_prefix("image-filename:")?.parse().ok() }

/// `None`: off. `Some(showFullUrl)`: on.
pub fn set(full: Option<bool>) { MODE.store(full.map_or(OFF, |full| if full { URL } else { NAME }), Ordering::Relaxed); }

/// Vencord's `getTitle`: the file's name, or the whole address (GIF sites, or
/// asked for); nothing for what isn't a picture.
fn title(url: &str, full: bool) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let rest = rest.split(['?', '#']).next()?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next()?.split(':').next()?.to_ascii_lowercase();
    let gif = ["tenor.com", "giphy.com", "imgur.com"].iter()
        .any(|site| host.strip_suffix(site).is_some_and(|sub| sub.is_empty() || sub.len() > 1 && sub.ends_with('.')));
    let picture = path.rsplit_once('.').is_some_and(|(_, ext)| ["png", "jpg", "jpeg", "gif", "webp", "avif"].iter().any(|e| ext.eq_ignore_ascii_case(e)));
    if !gif && !picture { return None; }
    if gif || full { return Some(url); }
    path.rsplit('/').next()
}

/// The `url` of a message's attachment at `place`, from its JSON.
fn url_of(json: &str, place: usize) -> Option<String> {
    let message: serde_json::Value = serde_json::from_str(json).ok()?;
    message.get("attachments")?.get(place)?.get("url")?.as_str().map(str::to_string)
}

static URLS: Asked<(u64, u32), Option<String>> = Asked::new(|account, (message, place)| {
    url_of(&crate::message_text::json(Some(account), None, message)?, place as usize)
});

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

unsafe fn named(tile: u64, message: u64, place: u64, mode: u8) -> u64 {
    let Some(url) = u32::try_from(place).ok().and_then(|place| URLS.get((message, place))).flatten() else { return tile };
    let Some(text) = title(&url, mode == URL).and_then(kept) else { return tile };
    let tip = crate::panel::bubble_over(text, |strip| { strip.top(8.0); });
    crate::panel::child(tile, tip)
}

type Tile = unsafe extern "C-unwind" fn(u64, u64, u64, u64, u64, u64, u64, f64, f64, f64) -> u64;

unsafe extern "C-unwind" fn tile(message: u64, place: u64, view: u64, a: u64, b: u64, c: u64, d: u64, x: f64, y: f64, z: f64) -> u64 {
    let original: Tile = std::mem::transmute(ORIGINAL.load(Ordering::Relaxed) as usize);
    let made = original(message, place, view, a, b, c, d, x, y, z);
    let mode = MODE.load(Ordering::Relaxed);
    if mode == OFF { return made; }
    catch_unwind(AssertUnwindSafe(|| named(made, message, place, mode))).unwrap_or(made)
}

/// After `panel::install`, whose boxes the tooltip is made of.
pub fn install(m: &vinny_hook::macho::MachO, slide: u64) -> Result<(), String> {
    if !crate::panel::ready() || !crate::ui::enabled() { return Err("Vinny's boxes aren't available".into()); }
    row::prepare(m, slide, &[TILE])?;
    vinny_hook::points::hookable(m, m.text_base + TILE.0)?;
    let hook = unsafe { vinny_hook::inline::install((m.text_base + slide + TILE.0) as usize, tile as *const () as usize)? };
    ORIGINAL.store(hook.original as u64, Ordering::Relaxed);
    std::mem::forget(hook);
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
        assert_eq!(crate::settings_menu::section_hash(&m, TILE), Some(TILE.2));
        vinny_hook::points::hookable(&m, m.text_base + TILE.0).unwrap();
    }
}
