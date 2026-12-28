//! petpet (port of Vencord's): /petpet makes a headpet GIF of a picture and puts it in the
//! message box. This file reads the options and builds the GIF; the loader's `petpet.rs` fetches
//! and draws the pictures.

use serde_json::Value;

use super::sticker_gif::{quantize, GifEncoder};
use crate::core::{Category, Config, Ctx, Outcome, Param, ParamKind, Place, Plugin};

pub const FRAMES: usize = 10;
const DELAY: u32 = 20;
const RESOLUTION: u32 = 128;
/// Vencord has no limit, and freezes Discord. This is 64 MB a frame.
const MOST: u32 = 4096;

/// The picture to pet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    /// The first file waiting in the message box.
    Attached,
    Url(String),
    User { id: u64, server: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask { pub from: From, pub delay: u32, pub resolution: u32 }

/// A mention or a bare id.
fn user(s: &str) -> Option<u64> {
    let id = s.strip_prefix("<@").and_then(|s| s.strip_suffix('>')).map_or(s, |s| s.trim_start_matches('!'));
    id.parse().ok().filter(|id| *id > 1 << 22)
}

fn is_url(s: &str) -> bool { s.starts_with("https://") || s.starts_with("http://") }

/// The options as Discord's box gives them: all text, and without labels in the options' order, so
/// an address or a person can stand in a number's place.
pub fn ask(args: &Value) -> Result<Ask, String> {
    let get = |name: &str| args.get(name).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let mut loose = None;
    let mut number = |name: &str, default: u32| match get(name) {
        None => Ok(default),
        Some(s) if is_url(s) || s.starts_with("<@") => { loose = Some(s); Ok(default) }
        Some(s) => s.parse::<i64>().map(|n| n.clamp(0, u32::MAX.into()) as u32).map_err(|_| format!("The {name} must be a whole number.")),
    };
    let (delay, resolution) = (number("delay", DELAY)?, number("resolution", RESOLUTION)?);
    let loose = loose.or(get("image").filter(|s| is_url(s) || s.starts_with("<@")));
    let server = !get("no-server-pfp").is_some_and(|s| s.eq_ignore_ascii_case("true"));
    let from = if let Some(url) = get("url").or(loose.filter(|s| is_url(s))) { From::Url(url.trim_matches(['<', '>']).into()) }
        else if let Some(who) = get("user").or(loose) {
            From::User { id: user(who).ok_or("Failed to fetch user. Check the console for more info.")?, server }
        } else { From::Attached };
    if delay < DELAY { return Err("Delay must be at least 20.".into()); }
    if !(1..=MOST).contains(&resolution) { return Err(format!("The resolution must be from 1 to {MOST}.")); }
    Ok(Ask { from, delay, resolution })
}

/// Where a picture goes: x, y, width and height, from the top left.
pub type Rect = [f64; 4];

/// One drawing: the canvas' size, where the avatar goes, which hand and where it goes, over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawing { pub width: u32, pub height: u32, pub avatar: Rect, pub hand: usize, pub hand_at: Rect }

/// The hand and the avatar both fully in sight, for the palette.
fn palette_drawing(resolution: u32) -> Drawing {
    let size = resolution.min(120);
    let p = f64::from(size);
    Drawing { width: size, height: 2 * size, avatar: [0.0, p, 0.8 * p, 0.8 * p], hand: 0, hand_at: [0.0, 0.0, p, p] }
}

fn frame_drawing(i: usize, resolution: u32) -> Drawing {
    let r = f64::from(resolution);
    let j = if i < FRAMES / 2 { i } else { FRAMES - i } as f64;
    let (width, height) = (0.8 + j * 0.02, 0.8 - j * 0.05);
    let (x, y) = ((1.0 - width) * 0.5 + 0.1, 1.0 - height - 0.08);
    Drawing { width: resolution, height: resolution, avatar: [x * r, y * r, width * r, height * r], hand: i, hand_at: [0.0, 0.0, r, r] }
}

/// The GIF. `draw` gives a drawing's pixels: RGBA, not premultiplied, `width * height` of them.
pub fn gif(ask: &Ask, mut draw: impl FnMut(&Drawing) -> Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    const FAILED: &str = "The picture couldn't be drawn.";
    let palette = quantize(&draw(&palette_drawing(ask.resolution)).ok_or(FAILED)?, 255);
    let mut cache = vec![u16::MAX; 1 << 16];
    let mut out = GifEncoder::new();
    for i in 0..FRAMES {
        let rgba = draw(&frame_drawing(i, ask.resolution)).ok_or(FAILED)?;
        let index: Vec<u8> = rgba.chunks_exact(4).map(|p| {
            if p[3] == 0 { return 255; }
            let key = usize::from(p[0] >> 3) << 11 | usize::from(p[1] >> 2) << 5 | usize::from(p[2] >> 3);
            if cache[key] == u16::MAX { cache[key] = nearest([p[0], p[1], p[2]], &palette); }
            cache[key] as u8
        }).collect();
        out.write_global(&index, ask.resolution, ask.resolution, &palette, ask.delay.into(), 255)?;
    }
    Ok(out.finish())
}

/// gifenc's `nearestColorIndex`: the first of the nearest.
fn nearest(c: [u8; 3], palette: &[[u8; 3]]) -> u16 {
    let far = |p: &[u8; 3]| (0..3).map(|i| (i32::from(p[i]) - i32::from(c[i])).pow(2)).sum::<i32>();
    palette.iter().enumerate().min_by_key(|(_, p)| far(p)).map_or(0, |(i, _)| i as u16)
}

pub struct Petpet;

impl Plugin for Petpet {
    fn name(&self) -> &'static str { "petpet" }
    fn description(&self) -> &'static str { "Adds a /petpet slash command to create headpet gifs from any image" }
    fn category(&self) -> Category { Category::Fun }
    fn vencord(&self) -> Option<&'static str> { Some("petpet") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let option = |name, description, kind| Param { name, description, kind, required: false };
        ctx.command(0, "petpet", "Create a petpet gif. You can only specify one of the image options", &[
            option("delay", "The delay between each frame in ms. Rounded to nearest 10ms. Defaults to the minimum value of 20.", ParamKind::Integer),
            option("resolution", "Resolution for the gif. Defaults to 128, at most 4096.", ParamKind::Integer),
            option("image", "Image attachment to use", ParamKind::Attachment),
            option("url", "URL to fetch image from", ParamKind::Text),
            option("user", "User whose avatar to use as image", ParamKind::User),
            option("no-server-pfp", "Use the normal avatar instead of the server specific one when using the 'user' option", ParamKind::Boolean),
        ])
    }
    fn on_command(&self, _: u16, args: &Value, _: Place, _: &Config) -> Outcome { ask(args).map_or_else(Outcome::Reply, Outcome::Petpet) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_options_are_read_as_vencords() {
        let is = |args: Value, from: From| assert_eq!(ask(&args), Ok(Ask { from, delay: 20, resolution: 128 }), "{args}");
        let id = 175928847299117063;
        is(json!({}), From::Attached);
        is(json!({"url": "https://a.b/c.png"}), From::Url("https://a.b/c.png".into()));
        is(json!({"delay": "https://a.b/c.png"}), From::Url("https://a.b/c.png".into()));
        is(json!({"user": "<@175928847299117063>"}), From::User { id, server: true });
        is(json!({"delay": "<@!175928847299117063>", "no-server-pfp": "True"}), From::User { id, server: false });
        assert_eq!(ask(&json!({"delay": "50", "resolution": "64"})), Ok(Ask { from: From::Attached, delay: 50, resolution: 64 }));
        assert_eq!(ask(&json!({"delay": "10"})), Err("Delay must be at least 20.".into()));
        for bad in [json!({"delay": "x"}), json!({"resolution": "0"}), json!({"resolution": "-5"}), json!({"resolution": "9999"}), json!({"user": "amy"})] { assert!(ask(&bad).is_err(), "{bad}"); }
    }

    #[test]
    fn the_avatar_is_squeezed_and_let_go() {
        let near = |a: Rect, b: Rect| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9);
        assert!(near(frame_drawing(0, 100).avatar, [20.0, 12.0, 80.0, 80.0]));
        assert!(near(frame_drawing(5, 100).avatar, [15.0, 37.0, 90.0, 55.0]));
        assert_eq!(frame_drawing(4, 100).avatar, frame_drawing(6, 100).avatar);
        assert_eq!((palette_drawing(500).height, palette_drawing(50).height), (240, 100));
    }

    #[test]
    fn a_gif_of_ten_frames_shares_one_palette() {
        let ask = Ask { from: From::Attached, delay: 50, resolution: 4 };
        let file = gif(&ask, |d| Some([[255, 0, 0, 255], [0, 0, 0, 0]].concat().repeat((d.width * d.height / 2) as usize))).unwrap();
        assert_eq!((&file[..6], file.last()), (&b"GIF89a"[..], Some(&0x3b)));
        // Graphic control: disposal 2 and transparent, 5 centiseconds, index 255.
        assert_eq!(file.windows(8).filter(|w| *w == [0x21, 0xf9, 4, 9, 5, 0, 255, 0]).count(), FRAMES);
        // No frame has a table of its own.
        assert_eq!(file.windows(10).filter(|w| *w == [0x2c, 0, 0, 0, 0, 4, 0, 4, 0, 0]).count(), FRAMES);
        assert!(gif(&ask, |_| None).is_err());
        assert_eq!(nearest([1, 1, 1], &[[0, 0, 0], [2, 2, 2]]), 0, "the first on a tie");
    }
}
