//! FixImagesQuality (port of Vencord's, by Nuckyz and Ven): pictures in the chat are asked for at
//! full resolution. Which address that is is decided here; the loader (`image_quality.rs`) puts it
//! in Discord's place.

use crate::core::{Category, Ctx, Opt, OptKind, Plugin};

pub struct FixImagesQuality;

impl Plugin for FixImagesQuality {
    fn name(&self) -> &'static str { "FixImagesQuality" }
    fn description(&self) -> &'static str { "Improves quality of images by loading them at their original resolution" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("fixImagesQuality") }
    fn options(&self) -> Vec<Opt> {
        vec![Opt {
            key: "originalImagesInChat",
            title: "Original Images In Chat",
            description: "Also load the original image in Chat. By default, optimised but full resolution images are loaded. WARNING: animated images (GIF, WebP, etc.) in chat will always animate, regardless of if the App is focused, and it may cause lag. Shown once the channel is opened again",
            kind: OptKind::Bool(false),
        }]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = format!("image-quality:{}", ctx.config.bool("originalImagesInChat"));
        ctx.tweak(&id)
    }
}

/// `image-quality:<originalImagesInChat>`.
pub fn settings(id: &str) -> Option<bool> { id.strip_prefix("image-quality:")?.parse().ok() }

/// Vencord's `limit`: an optimised picture has at most this many pixels.
const LIMIT: f64 = 2000.0 * 1200.0;
const MEDIA: &str = "https://media.discordapp.net";
const CDN: &str = "https://cdn.discordapp.com";

/// Vencord's `getSrc`: the address to load instead for the attachment at `src`, a picture of
/// `size`; `still`: only its first frame is wanted. `None`: Discord's own (videos, files, what
/// isn't an attachment, a picture whose size isn't known).
pub fn address(src: &str, size: Option<(u32, u32)>, still: bool, original: bool) -> Option<String> {
    let path_on = |host| src.strip_prefix(host).filter(|path: &&str| path.starts_with("/attachments/"));
    let (host, rest) = path_on(MEDIA).map(|rest| (MEDIA, rest)).or_else(|| path_on(CDN).map(|rest| (CDN, rest)))?;
    let rest = rest.split('#').next()?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    // Discord's function isn't told the content type. Only what Discord can show unconverted.
    let ext = path.rsplit('/').next()?.rsplit_once('.')?.1.to_ascii_lowercase();
    if !["png", "jpg", "jpeg", "gif", "webp", "avif"].contains(&ext.as_str()) { return None; }
    let (width, height) = size.filter(|&(w, h)| w > 0 && h > 0)?;

    let mut query: Vec<&str> = query.split('&')
        .filter(|part| !matches!(part.split('=').next(), Some("" | "animated" | "format" | "quality" | "width" | "height"))).collect();
    // A JPEG has no other frames.
    let still = still && !matches!(ext.as_str(), "jpg" | "jpeg");
    query.push(if still { "animated=false" } else { "animated=true" });
    // GIFs don't support animated=false.
    if still && ext == "gif" { query.push("format=webp"); }
    let mut sized = String::new();
    let pixels = f64::from(width) * f64::from(height);
    if !original && pixels > LIMIT {
        let scale = (pixels / LIMIT).sqrt();
        let side = |n: u32| (f64::from(n) / scale).round().max(1.0);
        sized = format!("&width={}&height={}", side(width), side(height));
    }
    Some(format!("{}{path}?{}{sized}", if original { CDN } else { host }, query.join("&")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &str = "https://media.discordapp.net/attachments/1/2/a.png?ex=a&is=b&hm=c&";

    #[test]
    fn full_resolution_in_the_chat() {
        assert_eq!(address(PNG, Some((2000, 1200)), false, false).as_deref(), Some("https://media.discordapp.net/attachments/1/2/a.png?ex=a&is=b&hm=c&animated=true"));
        assert_eq!(address(&format!("{PNG}=&format=webp&quality=lossless&width=10&height=9"), Some((10, 9)), false, false), address(PNG, Some((10, 9)), false, false), "Discord's own size goes");
        assert_eq!(address("https://media.discordapp.net/attachments/1/2/a.JPG", Some((9, 9)), true, false).as_deref(), Some("https://media.discordapp.net/attachments/1/2/a.JPG?animated=true"));
    }

    #[test]
    fn a_very_large_one_is_limited() {
        let url = address(PNG, Some((4000, 2400)), false, false).unwrap();
        assert!(url.ends_with("&animated=true&width=2000&height=1200"), "{url}");
        let url = address(PNG, Some((100_000, 30)), false, false).unwrap();
        assert!(url.ends_with("&width=89443&height=27"), "{url}");
        assert!(!address(PNG, Some((4000, 2400)), false, true).unwrap().contains("width"), "the original has no limit");
    }

    #[test]
    fn a_still_of_an_animated_one() {
        let gif = PNG.replace("a.png", "a.gif");
        assert!(address(&gif, Some((9, 9)), true, false).unwrap().ends_with("&animated=false&format=webp"));
        assert!(address(&gif, Some((9, 9)), false, false).unwrap().ends_with("&hm=c&animated=true"));
        assert!(address(PNG, Some((9, 9)), true, false).unwrap().ends_with("&animated=false"));
    }

    #[test]
    fn the_original() {
        assert_eq!(address(PNG, Some((9, 9)), false, true).as_deref(), Some("https://cdn.discordapp.com/attachments/1/2/a.png?ex=a&is=b&hm=c&animated=true"));
    }

    #[test]
    fn everything_else_is_discords() {
        for other in ["https://media.discordapp.net/attachments/1/2/a.mp4", "https://media.discordapp.net/attachments/1/2/a.heic", "https://media.discordapp.net/attachments/1/2/a",
            "https://media.discordapp.net/ephemeral-attachments/1/2/a.png", "https://media.discordapp.net/stickers/1.png", "https://cdn.discordapp.com/emojis/1.webp", "https://cdn.discordapp.com/avatars/1/a.png",
            "https://images-ext-1.discordapp.net/external/a/https/example.test/attachments/a.png", "https://example.test/attachments/1/2/a.png", "https://media.discordapp.net.example.test/attachments/a.png", "data:image/png;base64,AA"] {
            assert_eq!(address(other, Some((9, 9)), false, false), None, "{other}");
        }
        assert_eq!(address(PNG, None, false, false), None);
        assert_eq!(address(PNG, Some((0, 9)), false, true), None);
        assert_eq!(settings("image-quality:true"), Some(true));
        assert_eq!(settings("image-quality:"), None);
    }
}
