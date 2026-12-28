//! ImageZoom (port of Vencord's, by Aria): a lens over a picture in the media viewer while the
//! mouse button is held. The numbers are worked out here; the lens is the loader's
//! (`image_zoom.rs` there).

use crate::core::{Category, Config, Ctx, Opt, OptKind, Plugin};

pub const NAME: &str = "ImageZoom";

/// The marks on Vencord's sliders, which the picture's menu offers.
pub const ZOOMS: [f32; 7] = [1.0, 5.0, 10.0, 20.0, 30.0, 40.0, 50.0];
pub const SIZES: [f32; 6] = [50.0, 100.0, 250.0, 500.0, 750.0, 1000.0];
pub const SPEEDS: [f32; 7] = [0.1, 0.5, 1.0, 2.0, 3.0, 4.0, 5.0];

const LEAST_ZOOM: f32 = 1.0;
const LEAST_SIZE: f32 = 50.0;
/// Vencord has no upper end for the wheel. Past these there is one pixel, or no window, to see.
const MOST_ZOOM: f32 = 1000.0;
const MOST_SIZE: f32 = 10_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub save: bool,
    pub invert: bool,
    pub nearest: bool,
    pub square: bool,
    pub zoom: f32,
    pub size: f32,
    pub speed: f32,
}

impl Settings {
    /// The lens's zoom (or with shift its size) after the wheel turned by `down` pixels.
    pub fn scrolled(&self, zoom: f32, size: f32, down: f32, shift: bool) -> (f32, f32) {
        let by = down * if self.invert { -1.0 } else { 1.0 } * self.speed;
        if shift { (zoom, (size + by).clamp(LEAST_SIZE, MOST_SIZE)) } else { ((zoom + by / 100.0).clamp(LEAST_ZOOM, MOST_ZOOM), size) }
    }
}

/// Where the picture is inside a lens `size` across, from the lens's top left, while the mouse is
/// at `mouse` in a picture that is `shown` wide and tall: (left, top, width, height).
pub fn placed(mouse: (f32, f32), shown: (f32, f32), zoom: f32, size: f32) -> [f32; 4] {
    [size / 2.0 - mouse.0 * zoom, size / 2.0 - mouse.1 * zoom, shown.0 * zoom, shown.1 * zoom]
}

/// A number as it is saved and shown in its box.
pub fn written(n: f32) -> String {
    let n = format!("{n:.3}");
    n.trim_end_matches('0').trim_end_matches('.').into()
}

const PREFIX: &str = "image-zoom:";

/// The options as one tweak: `image-zoom:<four 0 or 1>:<zoom>:<size>:<speed>`.
fn tweak(cfg: &Config) -> String {
    let number = |key, default: f32, least: f32, most: f32| {
        let n = cfg.str(key).trim().replace(',', ".").parse().ok().filter(|n: &f32| n.is_finite()).unwrap_or(default);
        written(n.clamp(least, most))
    };
    let on = |key| cfg.bool(key) as u8;
    format!("{PREFIX}{}{}{}{}:{}:{}:{}", on("saveZoomValues"), on("invertScroll"), on("nearestNeighbour"), on("square"),
        number("zoom", 2.0, LEAST_ZOOM, MOST_ZOOM), number("size", 100.0, LEAST_SIZE, MOST_SIZE), number("zoomSpeed", 0.5, 0.01, 100.0))
}

/// The plugin's tweak.
pub fn settings(id: &str) -> Option<Settings> {
    let mut parts = id.strip_prefix(PREFIX)?.split(':');
    let on: Vec<bool> = parts.next()?.chars().map(|c| c == '1').collect();
    let [save, invert, nearest, square] = on[..] else { return None };
    let mut number = || parts.next()?.parse().ok();
    Some(Settings { save, invert, nearest, square, zoom: number()?, size: number()?, speed: number()? })
}

/// Where the picture is loaded from, of the addresses the viewer has for it (best first): only
/// from Discord's own servers, so a stranger's never learns that you looked. An attachment comes
/// from Discord's CDN in its own size, as in Vencord.
pub fn source<'a>(addresses: impl IntoIterator<Item = &'a str>) -> Option<String> {
    addresses.into_iter().find_map(|address| {
        let (host, rest) = address.strip_prefix("https://")?.split_once('/')?;
        if !["discordapp.com", "discordapp.net", "discord.com"].iter().any(|d| host.strip_suffix(d).is_some_and(|h| h.is_empty() || h.ends_with('.'))) { return None; }
        if host != "media.discordapp.net" || !["attachments/", "ephemeral-attachments/"].iter().any(|p| rest.starts_with(p)) { return Some(address.into()); }
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        // What the media server is asked to change about it.
        let kept: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && !["width", "height", "format", "quality"].contains(&p.split('=').next().unwrap_or(""))).collect();
        Some(format!("https://cdn.discordapp.com/{path}?{}", kept.join("&")).trim_end_matches('?').into())
    })
}

pub struct ImageZoom;

impl Plugin for ImageZoom {
    fn name(&self) -> &'static str { NAME }
    fn description(&self) -> &'static str { "Lets you zoom in to images and gifs. Use scroll wheel to zoom in and shift + scroll wheel to increase lens radius / size" }
    fn category(&self) -> Category { Category::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("imageZoom") }
    fn options(&self) -> Vec<Opt> {
        let switch = |key, title, description, on| Opt { key, title, description, kind: OptKind::Bool(on) };
        let number = |key, title, description, default| Opt { key, title, description, kind: OptKind::Text(default) };
        vec![
            switch("saveZoomValues", "Save Zoom Values", "Whether to save zoom and lens size values", true),
            switch("invertScroll", "Invert Scroll", "Invert scroll", true),
            switch("nearestNeighbour", "Nearest Neighbour", "Use Nearest Neighbour Interpolation when scaling images", false),
            switch("square", "Square", "Make the lens square", false),
            number("zoom", "Zoom", "Zoom of the lens", "2"),
            number("size", "Size", "Radius / Size of the lens", "100"),
            number("zoomSpeed", "Zoom Speed", "How fast the zoom / lens size changes", "0.5"),
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let id = tweak(ctx.config);
        ctx.tweak(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(saved: serde_json::Value) -> Settings { settings(&tweak(&Config::new(&ImageZoom.options(), Some(&saved)))).unwrap() }

    #[test]
    fn options_go_into_the_tweak_and_out_again() {
        let vencords = Settings { save: true, invert: true, nearest: false, square: false, zoom: 2.0, size: 100.0, speed: 0.5 };
        assert_eq!(of(json!({})), vencords);
        assert_eq!(of(json!({"square": true, "saveZoomValues": false, "zoom": "3.25", "size": "1", "zoomSpeed": "2,5"})),
            Settings { square: true, save: false, zoom: 3.25, size: 50.0, speed: 2.5, ..vencords });
        assert_eq!(of(json!({"zoom": "a lot", "size": "NaN", "zoomSpeed": ""})), vencords);
        assert_eq!((settings("image-zoom:11"), settings("image-link")), (None, None));
    }

    #[test]
    fn the_wheel_does_what_vencords_does() {
        let s = of(json!({}));
        // Up zooms in, unless the scroll isn't inverted.
        assert_eq!(s.scrolled(2.0, 100.0, -100.0, false), (2.5, 100.0));
        assert_eq!(Settings { invert: false, ..s }.scrolled(2.0, 100.0, 100.0, false), (2.5, 100.0));
        assert_eq!(s.scrolled(2.0, 100.0, 1000.0, false), (1.0, 100.0));
        assert_eq!(s.scrolled(2.0, 100.0, -20.0, true), (2.0, 110.0));
        assert_eq!(s.scrolled(2.0, 100.0, 500.0, true), (2.0, 50.0));
    }

    #[test]
    fn the_point_under_the_mouse_is_in_the_middle_of_the_lens() {
        let [x, y, w, h] = placed((30.0, 10.0), (200.0, 100.0), 4.0, 100.0);
        assert_eq!((w, h), (800.0, 400.0));
        assert_eq!((x + w * 30.0 / 200.0, y + h * 10.0 / 100.0), (50.0, 50.0));
    }

    #[test]
    fn numbers_are_written_short() {
        assert_eq!([2.0, 2.35, 100.0, 0.1, 1.23456].map(written), ["2", "2.35", "100", "0.1", "1.235"]);
    }

    #[test]
    fn only_discords_servers_are_asked() {
        let one = |a: &str| source([a]);
        assert_eq!(one("https://media.discordapp.net/attachments/1/2/a.png?ex=1&width=3&hm=2&format=webp").as_deref(), Some("https://cdn.discordapp.com/attachments/1/2/a.png?ex=1&hm=2"));
        assert_eq!(one("https://media.discordapp.net/attachments/1/2/a.png").as_deref(), Some("https://cdn.discordapp.com/attachments/1/2/a.png"));
        assert_eq!(source(["https://example.com/a.png", "https://images-ext-1.discordapp.net/external/x/a.png"]).as_deref(), Some("https://images-ext-1.discordapp.net/external/x/a.png"));
        for no in ["https://example.com/a.png", "https://notdiscord.com/a.png", "http://cdn.discordapp.com/a.png", "data:image/png;base64,", "/a.png", ""] { assert_eq!(one(no), None, "{no}"); }
    }
}
