//! FakeNitro's animated stickers (port of Vencord's `makeAnimatedStickerFile`): an APNG sticker you
//! can't use is sent as a GIF that Vencord makes itself, because a link to an APNG wouldn't
//! animate. Every frame of the APNG is drawn on a `stickerSize`×`stickerSize` canvas and the whole
//! canvas goes through gifenc 1.0.3 (`quantize`, `applyPalette`, `writeFrame`).
//! Spec: `Research/FakeNitro Stickers Vencord` (sections 3-6, 8).
//!
//! What is exact: from the canvas's RGBA onward ([`quantize`], [`apply_palette`], [`GifEncoder`])
//! this is gifenc byte for byte (tested against gifenc's own output). The APNG is read as
//! Vencord's `parseAPNG` reads it: its own loose chunk walk, then each frame rebuilt as a PNG of
//! its own and decoded on its own (by Chromium there, by the `png` crate here).
//!
//! What is not: Vencord's canvas is Chromium's (Skia's bilinear `drawImage`, 8-bit premultiplied
//! pixels, its PNG decoder). Here it's emulated by Chromium's rules (which pixels a scaled
//! rectangle fills, when edges are anti-aliased, premultiplied blending), but the arithmetic is
//! plain rounding, not Skia's fixed point: wherever the scale blends neighbouring pixels a value
//! can be off by one or so, so the GIF looks the same but isn't byte-equal to Vencord's. Chromium
//! also colour-manages `gAMA`/`iCCP` images (stickers are sRGB) and may round 16-bit samples where
//! this cuts them. Also different: a chunk cut off by the end of the file is an error (Vencord
//! reads what is there and hands it to Chromium), and the limits below (Vencord has none).

use std::io::Cursor;
use std::ops::Range;

/// The smallest and largest "Sticker size" (Vencord's `mediaSizes`: 16 to 1024).
pub const MIN_SIZE: u32 = 16;
pub const MAX_SIZE: u32 = 1024;
/// Limits against a hostile file: a real sticker is 320×320 with about 50 frames.
const MAX_FRAMES: usize = 1000;
const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: u64 = 1 << 28;
/// Discord's largest upload (500 MB, with Nitro): a bigger GIF couldn't be sent by anyone, so stop
/// there rather than hold it in memory (1000 frames at 1024 px could be over a gigabyte).
const MAX_GIF_BYTES: usize = 500 << 20;

/// Vencord's dispose-PREVIOUS quirk, kept on purpose (same GIF as Vencord). Vencord saves a frame's
/// region with `getImageData(left, top, width, height)` and puts it back with
/// `putImageData(saved, left, top)`, but those two ignore the canvas's `scale` (they work in canvas
/// pixels) while `drawImage` and `clearRect` use it. So whenever the scale isn't 1 (always, with
/// the default 160 px and Discord's 320 px stickers) it saves and restores the *unscaled* rectangle
/// instead of the one the frame was drawn in. `false` restores the drawn region (the APNG rule).
pub const PREVIOUS_UNSCALED: bool = true;

/// `makeAnimatedStickerFile` from the APNG's bytes: the GIF Vencord attaches as `<stickerId>.gif`.
/// `size` is the "Sticker size" setting. Errors (not an APNG, a broken file) cancel the send in
/// Vencord; the two `parseAPNG` messages are Vencord's own.
pub fn apng_to_gif(apng: &[u8], size: u32) -> Result<Vec<u8>, String> {
    apng_to_gif_with(apng, size, PREVIOUS_UNSCALED, MAX_GIF_BYTES)
}

fn apng_to_gif_with(apng: &[u8], size: u32, previous_unscaled: bool, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut gif = GifEncoder::new();
    render(apng, size, previous_unscaled, |rgba, delay| {
        let palette = quantize(rgba, 256);
        let index = apply_palette(rgba, &palette)?;
        gif.write_frame(&index, size, size, &palette, delay)?;
        if gif.out.len() > max_bytes { return Err(format!("GIF is over {max_bytes} bytes")) }
        Ok(())
    })?;
    Ok(gif.finish())
}

// ------------------------------------------------------------------ parseAPNG

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// JS's `bytes[off]`: `undefined` past the end.
fn byte(b: &[u8], off: u64) -> Option<u8> { usize::try_from(off).ok().and_then(|o| b.get(o).copied()) }
/// `readDWord`: big-endian, bytes past the end read as 0 (`undefined << n` is 0).
fn dword(b: &[u8], off: u64) -> u32 { (0..4).fold(0, |x, i| x << 8 | byte(b, off + i).unwrap_or(0) as u32) }
/// `readWord`.
fn word(b: &[u8], off: u64) -> u16 { (0..2).fold(0, |x, i| x << 8 | byte(b, off + i).unwrap_or(0) as u16) }
/// `subarray(start, end)`: clamped to the data.
fn slice(b: &[u8], start: u64, end: u64) -> &[u8] {
    let (s, e) = (start.min(b.len() as u64) as usize, end.min(b.len() as u64) as usize);
    if s < e { &b[s..e] } else { &[] }
}

/// `parseChunks`: from byte 8, a chunk is `length`, `type`, data, CRC (not checked); `f` gets the
/// type (shorter at the very end), offset and length. Stops after IEND, at the end of the data or
/// when `f` says `false`.
fn walk(b: &[u8], mut f: impl FnMut(&[u8], u64, u32) -> Result<bool, String>) -> Result<(), String> {
    let mut off = 8u64;
    loop {
        let len = dword(b, off);
        let ty = slice(b, off + 4, off + 8);
        let go = f(ty, off, len)?;
        off += 12 + len as u64;
        if !go || ty == b"IEND" || off >= b.len() as u64 { return Ok(()) }
    }
}

/// `parseAPNG`'s frame delay in ms: `den` 0 counts as 100, and 10 ms or less becomes 100 ms (as
/// Firefox does). Not rounded here; gifenc rounds it to centiseconds.
fn delay_ms(num: u16, den: u16) -> f64 {
    let den = if den == 0 { 100 } else { den };
    let ms = 1000.0 * num as f64 / den as f64;
    if ms <= 10.0 { 100.0 } else { ms }
}

struct Frame<'a> {
    width: u32,
    height: u32,
    left: u32,
    top: u32,
    delay: f64,
    /// Raw bytes: anything but 1 (BACKGROUND) and 2 (PREVIOUS) is NONE, anything but 0 (SOURCE)
    /// is OVER, as Vencord compares them. `None` is a byte past the end (JS `undefined`).
    dispose: Option<u8>,
    blend: Option<u8>,
    parts: Vec<&'a [u8]>,
}

struct Animation<'a> {
    width: u32,
    height: u32,
    ihdr: &'a [u8],
    /// Every chunk `parseAPNG` doesn't handle itself, whole and in file order: they go into every
    /// frame's PNG (so `PLTE`, `tRNS`, `sRGB`… apply to each frame).
    other: Vec<&'a [u8]>,
    frames: Vec<Frame<'a>>,
}

fn parse(b: &[u8]) -> Result<Animation<'_>, String> {
    if b.len() < 8 || b[..8] != SIGNATURE { return Err("Not a PNG file (invalid file signature)".into()) }
    // "fast animation test": there must be an acTL somewhere.
    let mut animated = false;
    walk(b, |ty, _, _| { animated |= ty == b"acTL"; Ok(!animated) })?;
    if !animated { return Err("Not an animated PNG".into()) }

    let (mut ihdr, mut width, mut height) = (None, 0, 0);
    let mut other = Vec::new();
    let mut frames = Vec::new();
    let mut frame: Option<Frame> = None;
    let mut pixels = 0u64;
    walk(b, |ty, off, len| {
        let end = off + 12 + len as u64;
        // IEND carries nothing, so a cut-off IEND is fine (each frame gets a fresh one).
        if ty != b"IEND" && end > b.len() as u64 { return Err("Truncated APNG chunk".into()) }
        let data = slice(b, off + 8, off + 8 + len as u64);
        match ty {
            b"IHDR" => { ihdr = Some(data); width = dword(b, off + 8); height = dword(b, off + 12); }
            b"acTL" | b"IEND" => {}
            b"fcTL" => {
                frames.extend(frame.take());
                if frames.len() >= MAX_FRAMES { return Err(format!("APNG has more than {MAX_FRAMES} frames")) }
                // Read at the offsets of a whole fcTL even when the chunk is shorter, as Vencord does.
                let d = off + 8;
                let (w, h) = (dword(b, d + 4), dword(b, d + 8));
                if w > MAX_SIDE || h > MAX_SIDE { return Err(format!("APNG frame is over {MAX_SIDE} pixels")) }
                pixels += w as u64 * h as u64;
                if pixels > MAX_PIXELS { return Err("APNG frames are too large".into()) }
                frame = Some(Frame {
                    width: w, height: h, left: dword(b, d + 12), top: dword(b, d + 16),
                    delay: delay_ms(word(b, d + 20), word(b, d + 22)),
                    dispose: byte(b, d + 24), blend: byte(b, d + 25), parts: Vec::new(),
                });
            }
            // Image data before the first fcTL (a default image that isn't part of the animation)
            // belongs to no frame and is dropped.
            b"fdAT" => if let Some(f) = &mut frame { f.parts.push(data.get(4..).unwrap_or(&[])) },
            b"IDAT" => if let Some(f) = &mut frame { f.parts.push(data) },
            _ => other.push(slice(b, off, end)),
        }
        Ok(true)
    })?;
    frames.extend(frame);
    if frames.is_empty() { return Err("Not an animated PNG".into()) }
    let ihdr = ihdr.filter(|h| h.len() >= 8).ok_or("APNG has no IHDR")?;
    if width > MAX_SIDE || height > MAX_SIDE { return Err(format!("APNG is over {MAX_SIDE} pixels")) }
    Ok(Animation { width, height, ihdr, other, frames })
}

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 { c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }; k += 1; }
        t[i] = c;
        i += 1;
    }
    t
};

fn crc32(parts: &[&[u8]]) -> u32 {
    !parts.iter().flat_map(|p| p.iter()).fold(!0u32, |c, &x| (c >> 8) ^ CRC_TABLE[((c ^ x as u32) & 0xff) as usize])
}

/// `makeChunkBytes`.
fn push_chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[ty, data]).to_be_bytes());
}

/// The PNG `parseAPNG` builds for one frame: signature, the IHDR with the frame's size, every
/// other chunk as it was, the frame's data as IDATs, IEND.
fn frame_png(anim: &Animation, f: &Frame) -> Vec<u8> {
    let mut ihdr = anim.ihdr.to_vec();
    ihdr[..4].copy_from_slice(&f.width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&f.height.to_be_bytes());
    let mut out = SIGNATURE.to_vec();
    push_chunk(&mut out, b"IHDR", &ihdr);
    for c in &anim.other { out.extend_from_slice(c); }
    for p in &f.parts { push_chunk(&mut out, b"IDAT", p); }
    push_chunk(&mut out, b"IEND", &[]);
    out
}

/// Decodes one frame's PNG to straight RGBA8 (Chromium decodes it in Vencord): palette and low bit
/// depths expanded, 16 bits cut to 8, grey to RGB. No colour management (Chromium converts
/// `gAMA`/`iCCP` images to sRGB; stickers are sRGB).
fn decode(png_bytes: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let err = |e: png::DecodingError| format!("Image creation error: {e}");
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(err)?;
    let len = reader.output_buffer_size().ok_or("Image creation error: frame too large")?;
    let mut buf = vec![0; len];
    let info = reader.next_frame(&mut buf).map_err(err)?;
    if info.bit_depth != png::BitDepth::Eight { return Err("Image creation error: unexpected bit depth".into()) }
    let (w, h) = (info.width as usize, info.height as usize);
    let samples = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err("Image creation error: palette not expanded".into()),
    };
    if w == 0 || h == 0 || info.line_size < w * samples || buf.len() < info.line_size * h { return Err("Image creation error: short frame".into()) }
    if samples == 4 && info.line_size == w * 4 {
        buf.truncate(w * h * 4);
        return Ok((w, h, buf));
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for row in buf.chunks_exact(info.line_size).take(h) {
        for p in row[..w * samples].chunks_exact(samples) {
            out.extend_from_slice(&match *p {
                [g] => [g, g, g, 255],
                [g, a] => [g, g, g, a],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a, ..] => [r, g, b, a],
                [] => [0; 4],
            });
        }
    }
    Ok((w, h, out))
}

// ------------------------------------------------------------------ canvas

fn premultiply(c: u8, a: u8) -> u8 { ((c as u32 * a as u32 + 127) / 255) as u8 }
fn unpremultiply(c: u8, a: u8) -> u8 {
    if a == 0 { 0 } else { ((2 * c as u32 * 255 + a as u32) / (2 * a as u32)).min(255) as u8 }
}
fn to_u8(v: f32) -> u8 { (v + 0.5).clamp(0.0, 255.0) as u8 }

/// A `getImageData` block (straight RGBA), only the part on the canvas: the rest reads as
/// transparent and `putImageData` drops it.
struct Saved { x: usize, y: usize, w: usize, h: usize, data: Vec<u8> }

/// The 2D canvas: `size`×`size`, 8-bit premultiplied RGBA like Chromium's.
struct Canvas { size: usize, px: Vec<u8> }

impl Canvas {
    fn new(size: usize) -> Self { Canvas { size, px: vec![0; size * size * 4] } }

    fn clip(&self, from: f64, to: f64) -> Range<usize> {
        let clip = |v: f64| v.clamp(0.0, self.size as f64) as usize;
        clip(from)..clip(to).max(clip(from))
    }

    /// The pixels `[from, to)` fills along one side without anti-aliasing: Skia rounds each edge
    /// (`floor(v + 0.5)`), so a pixel counts when its centre is inside. Clipped to the canvas.
    fn span(&self, from: f64, to: f64) -> Range<usize> { self.clip((from + 0.5).floor(), (to + 0.5).floor()) }

    /// Every pixel `[from, to)` touches (anti-aliased).
    fn touched(&self, from: f64, to: f64) -> Range<usize> { self.clip(from.floor(), to.ceil()) }

    /// How much of pixel `i` lies in `[from, to)`.
    fn cover(i: usize, from: f64, to: f64) -> f32 { (to.min(i as f64 + 1.0) - from.max(i as f64)).clamp(0.0, 1.0) as f32 }

    /// `getImageData` of canvas pixels (the transform doesn't apply).
    fn get(&self, xs: Range<usize>, ys: Range<usize>) -> Saved {
        let mut data = Vec::with_capacity(xs.len() * ys.len() * 4);
        for j in ys.clone() {
            for p in self.px[(j * self.size + xs.start) * 4..(j * self.size + xs.end) * 4].chunks_exact(4) {
                data.extend([unpremultiply(p[0], p[3]), unpremultiply(p[1], p[3]), unpremultiply(p[2], p[3]), p[3]]);
            }
        }
        Saved { x: xs.start, y: ys.start, w: xs.len(), h: ys.len(), data }
    }

    /// `putImageData(saved, x, y)` back where it came from: replaces the pixels, no blending.
    fn put(&mut self, s: &Saved) {
        for j in 0..s.h {
            for i in 0..s.w {
                let p = &s.data[(j * s.w + i) * 4..][..4];
                let at = ((s.y + j) * self.size + s.x + i) * 4;
                self.px[at..at + 4].copy_from_slice(&[premultiply(p[0], p[3]), premultiply(p[1], p[3]), premultiply(p[2], p[3]), p[3]]);
            }
        }
    }

    /// `clearRect` of a rectangle in canvas pixels (already scaled). Chromium clears with its own
    /// paint, which isn't anti-aliased.
    fn clear(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        let xs = self.span(x0, x1);
        for j in self.span(y0, y1) { self.px[(j * self.size + xs.start) * 4..(j * self.size + xs.end) * 4].fill(0); }
    }

    /// The canvas pixels `drawImage(img, left, top, w, h)` under `scale(s, s)` touches, and
    /// whether its edges are anti-aliased: Chromium anti-aliases an image only when it lands
    /// under one pixel wide or high (`ShouldDrawImageAntialiased`).
    fn drawn(&self, left: f64, top: f64, w: f64, h: f64, s: f64) -> (Range<usize>, Range<usize>, bool) {
        let (x0, x1, y0, y1) = (left * s, (left + w) * s, top * s, (top + h) * s);
        if w * s < 1.0 || h * s < 1.0 { (self.touched(x0, x1), self.touched(y0, y1), true) } else { (self.span(x0, x1), self.span(y0, y1), false) }
    }

    /// `drawImage(img, left, top, w, h)` under `scale(s, s)`: bilinear sampling (smoothing on,
    /// quality "low": no mipmaps) at each canvas pixel's centre mapped back into the image, edges
    /// clamped, premultiplied, `source-over`. `img` is premultiplied RGBA, `iw`×`ih`.
    fn draw(&mut self, img: &[u8], iw: usize, ih: usize, left: f64, top: f64, s: f64) {
        let texel = |x: usize, y: usize| { let p = &img[(y * iw + x) * 4..][..4]; [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32] };
        let (xs, ys, aa) = self.drawn(left, top, iw as f64, ih as f64, s);
        // Per column / row: the two texels, the weight of the second and the coverage.
        let taps = |range: Range<usize>, origin: f64, n: usize| -> Vec<(usize, usize, f32, f32)> {
            let (from, to) = (origin * s, (origin + n as f64) * s);
            range.map(|i| {
                let f = (i as f64 + 0.5) / s - origin - 0.5;
                let base = f.floor();
                let t = (f - base) as f32;
                let at = |v: f64| v.clamp(0.0, (n - 1) as f64) as usize;
                (at(base), at(base + 1.0), t, if aa { Self::cover(i, from, to) } else { 1.0 })
            }).collect()
        };
        let cols = taps(xs.clone(), left, iw);
        let rows = taps(ys.clone(), top, ih);
        for (j, &(ya, yb, ty, cy)) in ys.zip(&rows) {
            for (i, &(xa, xb, tx, cx)) in xs.clone().zip(&cols) {
                let cov = cx * cy;
                if cov <= 0.0 { continue }
                let (p00, p10, p01, p11) = (texel(xa, ya), texel(xb, ya), texel(xa, yb), texel(xb, yb));
                let mut src = [0f32; 4];
                for k in 0..4 {
                    let top = p00[k] + (p10[k] - p00[k]) * tx;
                    let bottom = p01[k] + (p11[k] - p01[k]) * tx;
                    src[k] = (top + (bottom - top) * ty) * cov;
                }
                let keep = 1.0 - src[3] / 255.0;
                let at = (j * self.size + i) * 4;
                for (k, c) in self.px[at..at + 4].iter_mut().enumerate() { *c = to_u8(src[k] + *c as f32 * keep); }
            }
        }
    }

    /// `getImageData(0, 0, size, size).data`: the whole canvas, straight RGBA, transparent pixels
    /// as 0,0,0,0.
    fn image_data(&self, out: &mut Vec<u8>) {
        out.clear();
        for p in self.px.chunks_exact(4) {
            out.extend([unpremultiply(p[0], p[3]), unpremultiply(p[1], p[3]), unpremultiply(p[2], p[3]), p[3]]);
        }
    }
}

/// `makeAnimatedStickerFile` up to the encoder: each frame's whole canvas (straight RGBA,
/// `size`×`size`) and delay in ms, in order.
fn render(apng: &[u8], size: u32, previous_unscaled: bool, mut emit: impl FnMut(&[u8], f64) -> Result<(), String>) -> Result<(), String> {
    if !(MIN_SIZE..=MAX_SIZE).contains(&size) { return Err(format!("sticker size {size} is outside {MIN_SIZE}..={MAX_SIZE}")) }
    let anim = parse(apng)?;
    // `ctx.scale(scale, scale)`; a canvas ignores a scale that isn't finite (an IHDR of 0×0).
    let scale = size as f64 / anim.width.max(anim.height) as f64;
    let s = if scale.is_finite() { scale } else { 1.0 };
    let mut canvas = Canvas::new(size as usize);
    let mut data = Vec::with_capacity(canvas.px.len());
    for f in &anim.frames {
        let (iw, ih, mut img) = decode(&frame_png(&anim, f))?;
        // Chromium keeps decoded images premultiplied, and draws from that.
        for p in img.chunks_exact_mut(4) { for k in 0..3 { p[k] = premultiply(p[k], p[3]); } }
        let (left, top, w, h) = (f.left as f64, f.top as f64, iw as f64, ih as f64);
        let (x0, y0, x1, y1) = (left * s, top * s, (left + w) * s, (top + h) * s);
        let saved = (f.dispose == Some(2)).then(|| {
            if previous_unscaled { canvas.get(canvas.span(left, left + w), canvas.span(top, top + h)) } else {
                let (xs, ys, _) = canvas.drawn(left, top, w, h, s);
                canvas.get(xs, ys)
            }
        });
        if f.blend == Some(0) { canvas.clear(x0, y0, x1, y1); }
        canvas.draw(&img, iw, ih, left, top, s);
        canvas.image_data(&mut data);
        emit(&data, f.delay)?;
        match (f.dispose, &saved) {
            (Some(1), _) => canvas.clear(x0, y0, x1, y1),
            (_, Some(saved)) => canvas.put(saved),
            _ => {}
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ gifenc: quantize

/// gifenc's `rgb888_to_rgb565` (green keeps 5 bits; bit 10 stays 0).
fn rgb565(r: u8, g: u8, b: u8) -> usize { ((r as usize) << 8 & 0xf800) | ((g as usize) << 2 & 0x03e0) | (b as usize >> 3) }

const DELETED: u32 = 65535;

#[derive(Clone, Copy, Default)]
struct Bin {
    rc: f64, gc: f64, bc: f64, cnt: f64, err: f64, nn: u32, fw: u32, bk: u32, tm: u32, mtm: u32,
    /// Not gifenc's: the least red this bin's mean can have (see [`find_nn`]).
    red_floor: f64,
}

/// `find_nn(bins, idx, false)`: the nearest bin further along the chain, by gifenc's weighted
/// error, with its early outs (they change which bin wins, so they stay).
///
/// `prune` stops the scan early with the same answer (gifenc's scan is quadratic: over a second
/// for a 160×160 canvas of distinct colours). The chain is in 5-6-5 key order and a bin only ever
/// absorbs bins after it, so every pixel in a bin has at least the red of its own key's top 5 bits:
/// `red_floor` grows along the chain. A bin's error is `nerr2 * (dr² + …)` with `nerr2 =
/// n1·n2/(n1+n2) ≥ ½` (every `cnt` is at least 1), so once `0.49 · (red_floor − red)²` is over the
/// best error so far, neither that bin nor any later one can win.
fn find_nn(bins: &mut [Bin], idx: usize, prune: bool) {
    let b1 = bins[idx];
    let (n1, wr, wg, wb) = (b1.cnt, b1.rc, b1.gc, b1.bc);
    let (mut nn, mut err) = (0, 1e100);
    let mut i = b1.fw as usize;
    while i != 0 {
        let bin = &bins[i];
        if prune {
            let d = bin.red_floor - wr;
            if d > 0.0 && 0.49 * (d * d) > err { break }
        }
        let n2 = bin.cnt;
        let nerr2 = (n1 * n2) / (n1 + n2);
        if nerr2 < err {
            let mut nerr = nerr2 * ((bin.rc - wr) * (bin.rc - wr));
            if nerr < err {
                nerr += nerr2 * ((bin.gc - wg) * (bin.gc - wg));
                if nerr < err {
                    nerr += nerr2 * ((bin.bc - wb) * (bin.bc - wb));
                    if nerr < err { err = nerr; nn = i as u32; }
                }
            }
        }
        i = bin.fw as usize;
    }
    bins[idx].err = err;
    bins[idx].nn = nn;
}

/// gifenc's `quantize(rgba, maxColors)` with Vencord's (default) options: format `rgb565`, so
/// alpha is ignored and a transparent pixel counts as black. A pairwise-nearest-neighbour merge of
/// the 5-6-5 histogram down to `max_colors` (clamped to 1..=256), each colour once. A trailing
/// partial pixel is ignored; no pixels give no colours (gifenc throws).
pub fn quantize(rgba: &[u8], max_colors: usize) -> Vec<[u8; 3]> { quantize_with(rgba, max_colors, true) }

fn quantize_with(rgba: &[u8], max_colors: usize, prune: bool) -> Vec<[u8; 3]> {
    let max_colors = max_colors.clamp(1, 256);
    // Histogram: sums are whole numbers, as gifenc's `+=` on doubles is.
    let mut hist = vec![(0u64, 0u64, 0u64, 0u64); 65536];
    for p in rgba.chunks_exact(4) {
        let h = &mut hist[rgb565(p[0], p[1], p[2])];
        h.0 += p[0] as u64;
        h.1 += p[1] as u64;
        h.2 += p[2] as u64;
        h.3 += 1;
    }
    // Non-empty bins in key order, each its mean colour (times `1.0 / cnt`, as gifenc does).
    let mut bins: Vec<Bin> = hist.iter().enumerate().filter(|(_, h)| h.3 > 0).map(|(key, h)| {
        let d = 1.0 / h.3 as f64;
        // Less a little for rounding in the means.
        let red_floor = (key >> 11 << 3) as f64 - 0.01;
        Bin { rc: h.0 as f64 * d, gc: h.1 as f64 * d, bc: h.2 as f64 * d, cnt: h.3 as f64, red_floor, ..Bin::default() }
    }).collect();
    let maxbins = bins.len();
    if maxbins == 0 { return Vec::new() }
    // Always true for 256 colours (it would take 2.9 million bins).
    let use_sqrt = !(((max_colors * max_colors) as f64 / maxbins as f64) < 0.022);
    for i in 0..maxbins - 1 {
        bins[i].fw = i as u32 + 1;
        bins[i + 1].bk = i as u32;
        if use_sqrt { bins[i].cnt = bins[i].cnt.sqrt(); }
    }
    if use_sqrt { bins[maxbins - 1].cnt = bins[maxbins - 1].cnt.sqrt(); }

    // A min-heap of bin indices by `err`; `heap[0]` is the count.
    let mut heap = vec![0u32; maxbins + 1];
    for i in 0..maxbins {
        find_nn(&mut bins, i, prune);
        let err = bins[i].err;
        heap[0] += 1;
        let mut l = heap[0] as usize;
        while l > 1 {
            let l2 = l >> 1;
            let h = heap[l2];
            if bins[h as usize].err <= err { break }
            heap[l] = h;
            l = l2;
        }
        heap[l] = i as u32;
    }

    // Merge the pair that adds the least error until `max_colors` bins are left.
    let extbins = maxbins.saturating_sub(max_colors);
    let mut i = 0u32;
    'merge: while (i as usize) < extbins {
        let tb = loop {
            let mut b1 = heap[1] as usize;
            let tb = bins[b1];
            if tb.tm >= tb.mtm && bins[tb.nn as usize].mtm <= tb.tm { break b1 }
            if tb.mtm == DELETED {
                // Can't run dry while bins are left to merge; stop rather than panic if it did.
                if heap[0] <= 1 { break 'merge }
                b1 = heap[heap[0] as usize] as usize;
                heap[1] = b1 as u32;
                heap[0] -= 1;
            } else {
                find_nn(&mut bins, b1, prune);
                bins[b1].tm = i;
            }
            // Push it down.
            let err = bins[b1].err;
            let n = heap[0] as usize;
            let mut l = 1;
            while l + l <= n {
                let mut l2 = l + l;
                if l2 < n && bins[heap[l2] as usize].err > bins[heap[l2 + 1] as usize].err { l2 += 1; }
                let h = heap[l2];
                if err <= bins[h as usize].err { break }
                heap[l] = h;
                l = l2;
            }
            heap[l] = b1 as u32;
        };
        let nbi = bins[tb].nn as usize;
        let nb = bins[nbi];
        let t = &mut bins[tb];
        let (n1, n2) = (t.cnt, nb.cnt);
        let d = 1.0 / (n1 + n2);
        t.rc = d * (n1 * t.rc + n2 * nb.rc);
        t.gc = d * (n1 * t.gc + n2 * nb.gc);
        t.bc = d * (n1 * t.bc + n2 * nb.bc);
        t.cnt += nb.cnt;
        i += 1;
        t.mtm = i;
        // Unchain it (`fw` 0 ends the chain, and gifenc still writes bin 0's `bk` then).
        bins[nb.bk as usize].fw = nb.fw;
        bins[nb.fw as usize].bk = nb.bk;
        bins[nbi].mtm = DELETED;
    }

    // The chain from bin 0, rounded (half up), each colour once.
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut i = 0;
    loop {
        let b = &bins[i];
        let c = [b.rc, b.gc, b.bc].map(|v| v.round().clamp(0.0, 255.0) as u8);
        if !palette.contains(&c) { palette.push(c); }
        i = b.fw as usize;
        if i == 0 { break }
    }
    palette
}

// ------------------------------------------------------------------ gifenc: applyPalette

/// gifenc's `applyPalette(rgba, palette)` (format `rgb565`): each pixel's palette index, alpha
/// ignored. The first pixel of a 5-6-5 key decides the index for every later pixel with that key,
/// and on an exact tie the later palette colour wins. More than 256 colours is an error (gifenc
/// throws).
pub fn apply_palette(rgba: &[u8], palette: &[[u8; 3]]) -> Result<Vec<u8>, String> {
    if palette.len() > 256 { return Err("applyPalette() only works with 256 colors or less".into()) }
    let mut cache = vec![u16::MAX; 65536];
    Ok(rgba.chunks_exact(4).map(|p| {
        let key = rgb565(p[0], p[1], p[2]);
        if cache[key] == u16::MAX { cache[key] = nearest(p[0], p[1], p[2], palette); }
        cache[key] as u8
    }).collect())
}

/// `nearestColorIndexRGB`: squared distance with its early outs (`>`, so ties go to the later one).
fn nearest(r: u8, g: u8, b: u8, palette: &[[u8; 3]]) -> u16 {
    let sqr = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
    let (mut k, mut min) = (0, i32::MAX);
    for (i, p) in palette.iter().enumerate() {
        let mut d = sqr(p[0], r);
        if d > min { continue }
        d += sqr(p[1], g);
        if d > min { continue }
        d += sqr(p[2], b);
        if d > min { continue }
        min = d;
        k = i as u16;
    }
    k
}

// ------------------------------------------------------------------ gifenc: GIFEncoder

const HSIZE: usize = 5003;
const BITS: u32 = 12;
const CLEAR: u32 = 256;
const EOF: u32 = 257;

/// gifenc's `colorTableSize`: `max(ceil(log2(len)), 1)`.
fn color_table_size(len: usize) -> u32 {
    let mut n = 1;
    while (1usize << n) < len { n += 1; }
    n
}

/// JS `Math.round` (half towards +∞), then `writeUInt16`'s `& 0xff` / `>> 8 & 0xff` on its 32-bit
/// integer.
fn js_u16(x: f64) -> [u8; 2] {
    let f = x.floor();
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    let v = if r.is_finite() { r.rem_euclid(4_294_967_296.0) as u32 } else { 0 };
    [v as u8, (v >> 8) as u8]
}

/// gifenc's `GIFEncoder()` with Vencord's frame options: `{ transparent: true, palette, delay }`,
/// so index 0 is transparent, every frame says "restore to background", the GIF loops forever, the
/// first frame's palette is the global table and every later frame has its own local table.
pub struct GifEncoder { out: Vec<u8>, started: bool, htab: Vec<i32>, codetab: Vec<i32> }

impl Default for GifEncoder { fn default() -> Self { Self::new() } }

impl GifEncoder {
    pub fn new() -> Self { GifEncoder { out: Vec::with_capacity(4096), started: false, htab: vec![-1; HSIZE], codetab: vec![0; HSIZE] } }

    /// `writeFrame(index, width, height, { transparent: true, palette, delay })`, `delay` in ms.
    /// Refused (nothing written): a size over 65535 or with no pixels, `index` not `width×height`
    /// long, more than 256 colours.
    pub fn write_frame(&mut self, index: &[u8], width: u32, height: u32, palette: &[[u8; 3]], delay: f64) -> Result<(), String> {
        self.write(index, width, height, palette, delay, 0, true)
    }

    /// The same with `transparentIndex`, and the first frame's palette for every frame.
    pub fn write_global(&mut self, index: &[u8], width: u32, height: u32, palette: &[[u8; 3]], delay: f64, clear: u8) -> Result<(), String> {
        self.write(index, width, height, palette, delay, clear, false)
    }

    #[allow(clippy::too_many_arguments)] // gifenc's options
    fn write(&mut self, index: &[u8], width: u32, height: u32, palette: &[[u8; 3]], delay: f64, clear: u8, own_table: bool) -> Result<(), String> {
        if width > 0xffff || height > 0xffff || index.is_empty() || index.len() as u64 != width as u64 * height as u64 {
            return Err("GIF frame size doesn't match its pixels".into());
        }
        if palette.len() > 256 { return Err("GIF palette has more than 256 colors".into()) }
        let (w, h) = ((width as u16).to_le_bytes(), (height as u16).to_le_bytes());
        let table = color_table_size(palette.len());
        let first = !self.started;
        if first {
            self.started = true;
            self.out.extend_from_slice(b"GIF89a");
            // Logical screen: global table, colour resolution 8, background 0, no aspect ratio.
            self.out.extend_from_slice(&[w[0], w[1], h[0], h[1], 0x80 | 7 << 4 | (table - 1) as u8, 0, 0]);
            self.color_table(palette, table);
            // NETSCAPE2.0, repeat 0 (forever).
            self.out.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
        }
        // Graphic control: disposal 2 and the transparent flag, delay in centiseconds, the clear index.
        let cs = js_u16(delay / 10.0);
        self.out.extend_from_slice(&[0x21, 0xf9, 4, 2 << 2 | 1, cs[0], cs[1], clear, 0]);
        // Image descriptor at 0,0; later frames carry their palette as a local table.
        self.out.extend_from_slice(&[0x2c, 0, 0, 0, 0, w[0], w[1], h[0], h[1], if first || !own_table { 0 } else { 0x80 | (table - 1) as u8 }]);
        if !first && own_table { self.color_table(palette, table); }
        lzw_encode(&mut self.out, index, &mut self.htab, &mut self.codetab);
        Ok(())
    }

    /// `finish()` and `bytesView()`: the trailer, then the file.
    pub fn finish(mut self) -> Vec<u8> {
        self.out.push(0x3b);
        self.out
    }

    /// `encodeColorTable`: `2^table` entries, black past the palette.
    fn color_table(&mut self, palette: &[[u8; 3]], table: u32) {
        for i in 0..1usize << table { self.out.extend_from_slice(&palette.get(i).copied().unwrap_or_default()); }
    }
}

/// gifenc's `lzwEncode` output state: codes packed LSB first into sub-blocks of 254 bytes.
struct Lzw<'a> {
    out: &'a mut Vec<u8>,
    accum: [u8; 256],
    a_count: usize,
    cur_accum: u32,
    cur_bits: i32,
    n_bits: u32,
    maxcode: u32,
    free_ent: u32,
    clear_flg: bool,
}

impl Lzw<'_> {
    fn char_out(&mut self, c: u8) {
        self.accum[self.a_count] = c;
        self.a_count += 1;
        if self.a_count >= 254 { self.flush(); }
    }

    fn flush(&mut self) {
        if self.a_count > 0 {
            self.out.push(self.a_count as u8);
            self.out.extend_from_slice(&self.accum[..self.a_count]);
            self.a_count = 0;
        }
    }

    fn output(&mut self, code: u32) {
        self.cur_accum &= (1u32 << self.cur_bits) - 1;
        self.cur_accum = if self.cur_bits > 0 { self.cur_accum | code << self.cur_bits } else { code };
        self.cur_bits += self.n_bits as i32;
        while self.cur_bits >= 8 {
            self.char_out(self.cur_accum as u8);
            self.cur_accum >>= 8;
            self.cur_bits -= 8;
        }
        // Grow the code size when the next code won't fit (12 bits at most), or reset after a clear.
        if self.free_ent > self.maxcode || self.clear_flg {
            if self.clear_flg {
                self.n_bits = 9;
                self.maxcode = (1 << self.n_bits) - 1;
                self.clear_flg = false;
            } else {
                self.n_bits += 1;
                self.maxcode = if self.n_bits == BITS { 1 << BITS } else { (1 << self.n_bits) - 1 };
            }
        }
        if code == EOF {
            while self.cur_bits > 0 {
                self.char_out(self.cur_accum as u8);
                self.cur_accum >>= 8;
                self.cur_bits -= 8;
            }
            self.flush();
        }
    }
}

/// gifenc's `lzwEncode(width, height, pixels, 8, …)`: "compress"-style LZW with a 5003-slot
/// double-hashed table, a clear code when 4096 codes are used up, minimum code size 8.
fn lzw_encode(out: &mut Vec<u8>, pixels: &[u8], htab: &mut [i32], codetab: &mut [i32]) {
    htab.fill(-1);
    codetab.fill(0);
    let hshift = {
        let (mut fcode, mut n) = (HSIZE, 0);
        while fcode < 65536 { n += 1; fcode *= 2; }
        8 - n
    };
    out.push(8);
    let mut lzw = Lzw { out, accum: [0; 256], a_count: 0, cur_accum: 0, cur_bits: 0, n_bits: 9, maxcode: 511, free_ent: CLEAR + 2, clear_flg: false };
    lzw.output(CLEAR);
    let Some((&first, rest)) = pixels.split_first() else { return };
    let mut ent = first as u32;
    'pixels: for &c in rest {
        let c = c as u32;
        let fcode = ((c << BITS) + ent) as i32;
        let mut i = ((c << hshift) ^ ent) as usize;
        if htab[i] == fcode { ent = codetab[i] as u32; continue }
        let disp = if i == 0 { 1 } else { HSIZE - i };
        while htab[i] >= 0 {
            i = if i >= disp { i - disp } else { i + HSIZE - disp };
            if htab[i] == fcode { ent = codetab[i] as u32; continue 'pixels }
        }
        lzw.output(ent);
        ent = c;
        if lzw.free_ent < 1 << BITS {
            codetab[i] = lzw.free_ent as i32;
            lzw.free_ent += 1;
            htab[i] = fcode;
        } else {
            htab.fill(-1);
            lzw.free_ent = CLEAR + 2;
            lzw.clear_flg = true;
            lzw.output(CLEAR);
        }
    }
    lzw.output(ent);
    lzw.output(EOF);
    lzw.out.push(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------------------------------------------------------------- SHA-256 (no hash crate here)

    fn sha256(data: &[u8]) -> [u8; 32] {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
            0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
            0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
            0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
            0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
            0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
            0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
        ];
        let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
        let mut msg = data.to_vec();
        msg.push(0x80);
        while msg.len() % 64 != 56 { msg.push(0); }
        msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
        for block in msg.chunks_exact(64) {
            let mut w = [0u32; 64];
            for i in 0..16 { w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap()); }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
            for i in 0..64 {
                let t1 = hh.wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25)).wrapping_add((e & f) ^ (!e & g)).wrapping_add(K[i]).wrapping_add(w[i]);
                let t2 = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22)).wrapping_add((a & b) ^ (a & c) ^ (b & c));
                hh = g; g = f; f = e; e = d.wrapping_add(t1); d = c; c = b; b = a; a = t1.wrapping_add(t2);
            }
            for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) { *x = x.wrapping_add(y); }
        }
        let mut out = [0u8; 32];
        for (i, x) in h.iter().enumerate() { out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes()); }
        out
    }

    fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
    /// The 16-digit prefix the vault's vectors use.
    fn h16(b: &[u8]) -> String { hex(&sha256(b))[..16].to_string() }

    #[test]
    fn sha256_known_answers() {
        assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(&sha256(&[b'a'; 1000])), "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3");
    }

    // ---------------------------------------------------------------- gifenc vectors

    /// `frame()` of the vault's `vec.mjs` (Research/FakeNitro Stickers Vencord, section 8).
    fn vec_frame(w: usize, h: usize, f: u32, mode: &str) -> Vec<u8> {
        let mut s: u32 = 0x9e37_79b9 ^ f.wrapping_mul(7919);
        let mut next = || { s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); s >> 24 };
        let mut px = vec![0u8; w * h * 4];
        for i in 0..w * h {
            let (x, y) = (i % w, i / w);
            let (r, g, b, a) = if mode == "single" { (10, 200, 30, 255) }
            else if mode == "opaque" { (((x * 255 / (w - 1)) as u32 >> 3) << 3, (y as u32 * 5) & 255, next() & 0x3f, 255) }
            else if (x + 2 * y + f as usize) % 7 == 0 { (0, 0, 0, 0) }
            else if mode == "few" { ((x as u32 % 4) * 80, (y as u32 % 3) * 100, (f * 90) & 255, 255) }
            else {
                let (r, g) = ((x * 255 / (w - 1)) as u32, (y * 255 / (h - 1)) as u32);
                let b = (next() + f * 30) & 255;
                (r, g, b, if (x * 3 + y) % 11 == 0 { next() & 255 } else { 255 })
            };
            px[i * 4..i * 4 + 4].copy_from_slice(&[r as u8, g as u8, b as u8, a as u8]);
        }
        px
    }

    /// One frame's expected stage hashes: rgba, palette length, palette, palette[0], index.
    type Stage = (&'static str, usize, &'static str, [u8; 3], &'static str);

    fn check_vector(name: &str, (w, h, mode): (usize, usize, &str), delays: &[f64], stages: &[Stage], len: usize, sha: &str) {
        let mut gif = GifEncoder::new();
        for (f, (delay, want)) in delays.iter().zip(stages).enumerate() {
            let data = vec_frame(w, h, f as u32, mode);
            assert_eq!(h16(&data), want.0, "{name} f{f}: rgba");
            let palette = quantize(&data, 256);
            assert_eq!(palette.len(), want.1, "{name} f{f}: palette length");
            assert_eq!(h16(&palette.concat()), want.2, "{name} f{f}: palette");
            assert_eq!(palette[0], want.3, "{name} f{f}: palette[0]");
            let index = apply_palette(&data, &palette).unwrap();
            assert_eq!(h16(&index), want.4, "{name} f{f}: index");
            gif.write_frame(&index, w as u32, h as u32, &palette, *delay).unwrap();
        }
        let bytes = gif.finish();
        assert_eq!(bytes.len(), len, "{name}: length");
        assert_eq!(hex(&sha256(&bytes)), sha, "{name}: sha256");
    }

    #[test]
    fn v1_many_32x32() {
        check_vector("V1", (32, 32, "many"), &[100.0], &[("205bdf8c0011a209", 256, "da1d9e8a0a036a27", [0, 0, 0], "4a935d7273b7437d")],
            1979, "93b5d943473cb178c8111d15bf57d67dc008e27e482cf9494e13c615e1300adb");
    }

    #[test]
    fn v2_few_16x16_three_frames() {
        check_vector("V2", (16, 16, "few"), &[100.0, 33.3333, 1000.0], &[
            ("8baca4243b0bcd3f", 12, "ceffc09a22c7da6f", [0, 0, 0], "2eb630bf9667b435"),
            ("0356b492cc6a07e8", 13, "077fb0b832183883", [0, 0, 0], "2522f17ac3132d5e"),
            ("806b7722664c2189", 13, "ac246c1c1aa060be", [0, 0, 0], "dba29850a0371aa9"),
        ], 635, "ff7792f88b4db076f92efed8f9e7092e9a44a9492dfe9f6f4f947f521e3bc1de");
    }

    #[test]
    fn v3_many_64x64_two_frames() {
        check_vector("V3", (64, 64, "many"), &[40.0, 250.0], &[
            ("f29689bcca0428e2", 256, "40adafff15b3bbdd", [0, 0, 0], "06f6fcaaa8681149"),
            ("2d6f77cd6eea488e", 256, "d6117a432aef9ef1", [0, 0, 0], "112974733220fb87"),
        ], 9999, "314130e2089de1768a31be9e4f9678ff023eee079e08c60fcd427211b5cd21ca");
    }

    #[test]
    fn v4_many_100x100_lzw_reset() {
        check_vector("V4", (100, 100, "many"), &[100.0], &[("afcddf2827810152", 256, "856bb18317cdf55b", [3, 3, 5], "9a908d0d9a440a49")],
            9779, "a1ced11b06d7c4581a812546a71b07143452daf2d559de274d9024ba59e2f43d");
        // Of 1432 transparent pixels only 1429 land on index 0 (gifenc ignores alpha).
        let data = vec_frame(100, 100, 0, "many");
        let index = apply_palette(&data, &quantize(&data, 256)).unwrap();
        let transparent: Vec<u8> = data.chunks_exact(4).zip(&index).filter(|(p, _)| p[3] == 0).map(|(_, &i)| i).collect();
        assert_eq!((transparent.len(), transparent.iter().filter(|&&i| i == 0).count()), (1432, 1429));
    }

    #[test]
    fn v5_opaque_24x24_two_frames() {
        check_vector("V5", (24, 24, "opaque"), &[100.0, 100.0], &[
            ("e7b92e05454fc1fe", 256, "27023dadc2c7d839", [0, 3, 2], "22915fa59b3b636e"),
            ("62c4e87b2f5c8587", 256, "50a6df5139ef9d6a", [0, 6, 44], "a52efabe7b61527e"),
        ], 2874, "80586c9871060f5f62c4558961e254f146858161c12a16571db9b07676582dc3");
        // No transparent pixel, yet two opaque ones land on index 0 and show as transparent.
        let data = vec_frame(24, 24, 0, "opaque");
        let index = apply_palette(&data, &quantize(&data, 256)).unwrap();
        assert_eq!(index.iter().filter(|&&i| i == 0).count(), 2);
    }

    /// The whole file, readable: palette of 1 (table size 2), LZW of a run of one index.
    #[test]
    fn v6_single_colour_bytes() {
        check_vector("V6", (8, 8, "single"), &[100.0, 100.0], &[
            ("adb87b02c2ec284e", 1, "990bf275078b7569", [10, 200, 30], "f5a5fd42d16a2030"),
            ("adb87b02c2ec284e", 1, "990bf275078b7569", [10, 200, 30], "f5a5fd42d16a2030"),
        ], 117, "bf82b6a20517d2b62cdc1d7a91f35b420180443d755dc78ae419bb437fdb9633");
        let mut gif = GifEncoder::new();
        for _ in 0..2 { gif.write_frame(&[0; 64], 8, 8, &[[10, 200, 30]], 100.0).unwrap(); }
        let want = "47494638396108000800f000000ac81e00000021ff0b4e45545343415045322e30030100000021f904090a0000002c000000000800080000080f0001081c48b0a0c18308132a4c18100021f904090a0000002c0000000008000800800ac81e000000080f0001081c48b0a0c18308132a4c1810003b";
        assert_eq!(hex(&gif.finish()), want);
    }

    /// Canvas-sized frames (160×160, as Vencord's default), made with the same gifenc copy.
    #[test]
    fn v7_many_160x160_three_frames() {
        check_vector("V7", (160, 160, "many"), &[100.0, 50.0, 70.0], &[
            ("eca58606bfb45806", 256, "f4fe85696a221696", [1, 4, 1], "c3d6df3ab7d5402f"),
            ("9d89e4718b718174", 256, "738bd0ac53bf9757", [5, 5, 3], "c99277b0d21c1ec2"),
            ("79a87bb95f74d0b7", 256, "3c20bde06ef381b7", [0, 0, 0], "6116f328bb444ccf"),
        ], 63656, "2fe8738f3ff56002226b89f1031f7a8d10fc6084fa6d61a01f599f22f577b1bb");
    }

    #[test]
    fn v8_opaque_160x160_two_frames() {
        check_vector("V8", (160, 160, "opaque"), &[100.0, 100.0], &[
            ("31d9b44ce1fe8940", 256, "b1bc8b60da44553c", [4, 15, 19], "f67dcaedce75869e"),
            ("b4c90214198c81aa", 256, "82dee14e58967c08", [11, 10, 12], "c94cf3d02906ff61"),
        ], 40699, "286bfddc618d84ca03411c81bb644905fdab9512cdc2434174a8f959619e9e1c");
    }

    /// Section 8's V2 facts, byte by byte.
    #[test]
    fn v2_structure() {
        let mut gif = GifEncoder::new();
        for (f, delay) in [100.0, 33.3333, 1000.0].into_iter().enumerate() {
            let data = vec_frame(16, 16, f as u32, "few");
            let palette = quantize(&data, 256);
            gif.write_frame(&apply_palette(&data, &palette).unwrap(), 16, 16, &palette, delay).unwrap();
        }
        let b = gif.finish();
        assert_eq!(b[..13], [0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x10, 0, 0x10, 0, 0xf3, 0, 0]);
        assert_eq!(b[13 + 48..13 + 48 + 19], *b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
        let f1 = 13 + 48 + 19;
        assert_eq!(b[f1..f1 + 18], [0x21, 0xf9, 4, 9, 0x0a, 0, 0, 0, 0x2c, 0, 0, 0, 0, 0x10, 0, 0x10, 0, 0]);
        let f2 = f1 + 18 + skip_image_data(&b[f1 + 18..]);
        assert_eq!(b[f2..f2 + 18], [0x21, 0xf9, 4, 9, 3, 0, 0, 0, 0x2c, 0, 0, 0, 0, 0x10, 0, 0x10, 0, 0x83]);
        assert_eq!(b[b.len() - 2..], [0, 0x3b]);
    }

    // ---------------------------------------------------------------- LZW

    fn lzw(pixels: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        lzw_encode(&mut out, pixels, &mut [0; HSIZE], &mut [0; HSIZE]);
        out
    }

    /// The length of a min-code-size byte plus sub-blocks plus terminator.
    fn skip_image_data(b: &[u8]) -> usize {
        let mut p = 1;
        while b[p] != 0 { p += 1 + b[p] as usize; }
        p + 1
    }

    /// A plain GIF LZW decoder (min code size 8), and the sub-block sizes it saw.
    fn lzw_decode(b: &[u8]) -> (Vec<u8>, Vec<usize>) {
        assert_eq!(b[0], 8);
        let (mut data, mut sizes, mut p) = (Vec::new(), Vec::new(), 1);
        while b[p] != 0 { let n = b[p] as usize; sizes.push(n); data.extend_from_slice(&b[p + 1..p + 1 + n]); p += 1 + n; }
        assert_eq!(p + 1, b.len(), "nothing after the terminator");
        let mut dict: Vec<Vec<u8>> = (0..=255).map(|i| vec![i]).chain([vec![], vec![]]).collect();
        let (mut size, mut bit, mut prev, mut out) = (9, 0usize, None::<usize>, Vec::new());
        loop {
            let code = (0..size).fold(0usize, |c, k| c | ((data[(bit + k) / 8] >> ((bit + k) % 8) & 1) as usize) << k);
            bit += size;
            if code == 256 { size = 9; dict.truncate(258); prev = None; continue }
            if code == 257 { break }
            let entry = if code < dict.len() { dict[code].clone() } else {
                assert_eq!(code, dict.len());
                let mut e = dict[prev.unwrap()].clone();
                e.push(e[0]);
                e
            };
            out.extend_from_slice(&entry);
            if let Some(p) = prev { if dict.len() < 4096 { let mut e = dict[p].clone(); e.push(entry[0]); dict.push(e); } }
            prev = Some(code);
            if dict.len() == 1 << size && size < 12 { size += 1; }
        }
        (out, sizes)
    }

    /// Worked by hand: codes 256 (clear), 0, 258 ("0 0"), 0, 257 (end), 9 bits each, LSB first.
    #[test]
    fn lzw_hand_vector() {
        assert_eq!(lzw(&[0, 0, 0, 0]), [8, 6, 0x00, 0x01, 0x08, 0x04, 0x10, 0x10, 0]);
        assert_eq!(lzw(&[7]), [8, 4, 0x00, 0x0f, 0x04, 0x04, 0]);
    }

    #[test]
    fn lzw_round_trips_with_resets_and_254_byte_blocks() {
        let mut s = 12345u32;
        let mut rnd = || { s = s.wrapping_mul(1_103_515_245).wrapping_add(12345); (s >> 16) as u8 };
        let noise: Vec<u8> = (0..200 * 200).map(|_| rnd()).collect();
        let runs: Vec<u8> = (0..300 * 300).map(|i| ((i / 37) % 5) as u8).collect();
        let few: Vec<u8> = (0..160 * 160).map(|_| rnd() % 3).collect();
        for pixels in [noise, runs, few, vec![9; 70_000], vec![200]] {
            let enc = lzw(&pixels);
            let (dec, sizes) = lzw_decode(&enc);
            assert_eq!(dec, pixels);
            assert!(sizes[..sizes.len() - 1].iter().all(|&n| n == 254) && *sizes.last().unwrap() <= 254, "{sizes:?}");
        }
    }

    // ---------------------------------------------------------------- gifenc pieces

    #[test]
    fn colour_table_sizes() {
        for (len, n) in [(0, 1), (1, 1), (2, 1), (3, 2), (4, 2), (5, 3), (8, 3), (9, 4), (16, 4), (17, 5), (33, 6), (65, 7), (128, 7), (129, 8), (256, 8)] {
            assert_eq!(color_table_size(len), n, "{len}");
        }
    }

    /// `Math.round(delay / 10)` and `writeUInt16`.
    #[test]
    fn gce_delay_centiseconds() {
        assert_eq!(js_u16(100.0 / 10.0), [10, 0]);
        assert_eq!(js_u16(33.3333 / 10.0), [3, 0]);
        assert_eq!(js_u16(25.0 / 10.0), [3, 0]);
        assert_eq!(js_u16(1000.0 / 10.0), [100, 0]);
        assert_eq!(js_u16(65_535_000.0 / 10.0), [0x9c, 0xff]);
        assert_eq!(js_u16(f64::NAN), [0, 0]);
    }

    #[test]
    fn quantize_edges() {
        assert!(quantize(&[], 256).is_empty());
        assert_eq!(quantize(&[1, 2, 3, 0], 256), [[1, 2, 3]]);
        // Two colours in one 5-6-5 cell are one bin: their mean.
        assert_eq!(quantize(&[8, 0, 0, 255, 14, 0, 0, 255], 256), [[11, 0, 0]]);
        let data = vec_frame(32, 32, 0, "many");
        assert_eq!(quantize(&data, 0).len(), 1);
        assert_eq!(quantize(&data, 16).len(), 16);
    }

    /// The pruned nearest-neighbour scan gives gifenc's palette exactly (the vectors check it too).
    #[test]
    fn pruned_quantize_is_exact() {
        let mut s = 5u32;
        let mut rnd = move || { s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); s >> 24 };
        let mut inputs: Vec<Vec<u8>> = vec![vec_frame(160, 160, 2, "many"), vec_frame(160, 160, 1, "opaque"), vec_frame(64, 64, 3, "few")];
        inputs.push((0..120 * 120).flat_map(|_| [rnd() as u8, rnd() as u8, rnd() as u8, 255]).collect());
        inputs.push((0..120 * 120).flat_map(|_| { let v = rnd() as u8; [v, v / 2 + rnd() as u8 % 8, 255 - v, 255] }).collect());
        inputs.push((0..100 * 100).flat_map(|i| { let k = (i * 7919 % 65536) as usize; [(k >> 8) as u8 & 0xf8, (k >> 3) as u8 & 0xfc, (k << 3) as u8, 255] }).collect());
        inputs.push((0..90 * 90).flat_map(|i| if i % 3 == 0 { [0; 4] } else { [200 + rnd() as u8 % 56, rnd() as u8 % 40, rnd() as u8, 255] }).collect());
        for (n, data) in inputs.iter().enumerate() {
            for colours in [256, 64, 7] {
                assert_eq!(quantize_with(data, colours, true), quantize_with(data, colours, false), "input {n}, {colours} colours");
            }
        }
    }

    #[test]
    fn apply_palette_cache_and_ties() {
        // Exact tie: the later colour wins.
        assert_eq!(apply_palette(&[1, 1, 1, 255], &[[0, 0, 0], [2, 2, 2]]).unwrap(), [1]);
        // 8,0,0 and 15,0,0 share a key: the first pixel decides for both.
        assert_eq!(apply_palette(&[8, 0, 0, 255, 15, 0, 0, 255], &[[8, 0, 0], [15, 0, 0]]).unwrap(), [0, 0]);
        assert_eq!(apply_palette(&[15, 0, 0, 255, 8, 0, 0, 255], &[[8, 0, 0], [15, 0, 0]]).unwrap(), [1, 1]);
        assert!(apply_palette(&[0; 4], &[[0, 0, 0]; 257]).is_err());
    }

    #[test]
    fn write_frame_refuses_without_writing() {
        let mut gif = GifEncoder::new();
        assert!(gif.write_frame(&[0; 3], 2, 2, &[[0, 0, 0]], 100.0).is_err());
        assert!(gif.write_frame(&[], 0, 0, &[[0, 0, 0]], 100.0).is_err());
        assert!(gif.write_frame(&[0; 4], 2, 2, &[[0, 0, 0]; 257], 100.0).is_err());
        assert!(gif.write_frame(&[0; 65536], 65536, 1, &[[0, 0, 0]], 100.0).is_err());
        assert_eq!(gif.finish(), [0x3b]);
    }

    // ---------------------------------------------------------------- APNG files for the tests

    fn adler32(d: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &x in d { a = (a + x as u32) % 65521; b = (b + a) % 65521; }
        b << 16 | a
    }

    /// zlib with stored (uncompressed) deflate blocks.
    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = if data.is_empty() { vec![&[]] } else { data.chunks(65535).collect() };
        for (i, c) in blocks.iter().enumerate() {
            out.push((i + 1 == blocks.len()) as u8);
            out.extend_from_slice(&(c.len() as u16).to_le_bytes());
            out.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
            out.extend_from_slice(c);
        }
        out.extend_from_slice(&adler32(data).to_be_bytes());
        out
    }

    /// Rows with filter 0.
    fn rows(row_bytes: usize, data: &[u8]) -> Vec<u8> { data.chunks(row_bytes).flat_map(|r| std::iter::once(0).chain(r.iter().copied())).collect() }

    fn ihdr(w: u32, h: u32, depth: u8, colour: u8, interlace: u8) -> Vec<u8> {
        [&w.to_be_bytes()[..], &h.to_be_bytes(), &[depth, colour, 0, 0, interlace]].concat()
    }

    fn png_of(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        for (ty, data) in chunks { push_chunk(&mut out, ty, data); }
        out
    }

    /// One APNG frame: placement, delay, ops and straight RGBA8 pixels.
    #[derive(Clone)]
    struct F { w: u32, h: u32, x: u32, y: u32, delay: (u16, u16), dispose: u8, blend: u8, rgba: Vec<u8> }

    fn f(w: u32, h: u32, x: u32, y: u32, dispose: u8, blend: u8, rgba: Vec<u8>) -> F { F { w, h, x, y, delay: (1, 10), dispose, blend, rgba } }

    fn solid(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> { c.repeat((w * h) as usize) }

    fn fctl(seq: u32, fr: &F) -> Vec<u8> {
        [&seq.to_be_bytes()[..], &fr.w.to_be_bytes(), &fr.h.to_be_bytes(), &fr.x.to_be_bytes(), &fr.y.to_be_bytes(),
         &fr.delay.0.to_be_bytes(), &fr.delay.1.to_be_bytes(), &[fr.dispose, fr.blend]].concat()
    }

    /// An 8-bit RGBA APNG. `default`: a separate default image (an IDAT before the first fcTL);
    /// without it the first frame is the IDAT.
    fn apng(w: u32, h: u32, default: Option<Vec<u8>>, frames: &[F]) -> Vec<u8> {
        let mut chunks: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"IHDR", ihdr(w, h, 8, 6, 0)), (b"acTL", [frames.len() as u32, 0].map(u32::to_be_bytes).concat())];
        if let Some(d) = &default { chunks.push((b"IDAT", zlib(&rows(w as usize * 4, d)))); }
        let mut seq = 0;
        for (i, fr) in frames.iter().enumerate() {
            chunks.push((b"fcTL", fctl(seq, fr)));
            seq += 1;
            let z = zlib(&rows(fr.w as usize * 4, &fr.rgba));
            if i == 0 && default.is_none() { chunks.push((b"IDAT", z)); } else {
                chunks.push((b"fdAT", [&seq.to_be_bytes()[..], &z].concat()));
                seq += 1;
            }
        }
        chunks.push((b"IEND", vec![]));
        png_of(&chunks)
    }

    fn canvases(file: &[u8], size: u32, previous_unscaled: bool) -> Result<Vec<(Vec<u8>, f64)>, String> {
        let mut out = Vec::new();
        render(file, size, previous_unscaled, |d, delay| { out.push((d.to_vec(), delay)); Ok(()) })?;
        Ok(out)
    }

    fn px(c: &[u8], size: usize, x: usize, y: usize) -> [u8; 4] { c[(y * size + x) * 4..][..4].try_into().unwrap() }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const CLEAR_PX: [u8; 4] = [0, 0, 0, 0];

    fn all(c: &[u8], want: [u8; 4]) -> bool { c.chunks_exact(4).all(|p| p == want) }

    // ---------------------------------------------------------------- parseAPNG

    #[test]
    fn delay_rule() {
        assert_eq!(delay_ms(0, 0), 100.0);
        assert_eq!(delay_ms(1, 0), 100.0); // 1/100 s = 10 ms: not over 10
        assert_eq!(delay_ms(2, 0), 20.0);
        assert_eq!(delay_ms(0, 1000), 100.0); // Discord's stickers
        assert_eq!(delay_ms(10, 1000), 100.0);
        assert_eq!(delay_ms(11, 1000), 11.0);
        assert_eq!(delay_ms(1, 30), 1000.0 / 30.0);
        assert_eq!(delay_ms(65535, 1), 65_535_000.0);
        let mut fr = f(16, 16, 0, 0, 0, 0, solid(16, 16, RED));
        let frames: Vec<F> = [(0, 1000), (1, 30), (3, 0)].into_iter().map(|d| { fr.delay = d; fr.clone() }).collect();
        let got: Vec<f64> = canvases(&apng(16, 16, None, &frames), 16, true).unwrap().into_iter().map(|c| c.1).collect();
        assert_eq!(got, [100.0, 1000.0 / 30.0, 30.0]);
    }

    #[test]
    fn default_image_is_not_a_frame() {
        let frames = [f(16, 16, 0, 0, 0, 0, solid(16, 16, GREEN)), f(16, 16, 0, 0, 0, 0, solid(16, 16, BLUE))];
        let separate = canvases(&apng(16, 16, Some(solid(16, 16, RED)), &frames), 16, true).unwrap();
        assert_eq!(separate.len(), 2);
        assert!(all(&separate[0].0, GREEN) && all(&separate[1].0, BLUE));
        let first = canvases(&apng(16, 16, None, &frames), 16, true).unwrap();
        assert_eq!(first.len(), 2);
        assert!(all(&first[0].0, GREEN) && all(&first[1].0, BLUE));
    }

    /// Frame count is the fcTLs present: acTL's count isn't read (more or fewer).
    #[test]
    fn actl_frame_count_is_ignored() {
        let frames = [f(16, 16, 0, 0, 0, 0, solid(16, 16, GREEN)), f(16, 16, 0, 0, 0, 0, solid(16, 16, BLUE))];
        let mut file = apng(16, 16, None, &frames);
        let at = file.windows(4).position(|w| w == b"acTL").unwrap();
        for n in [1u32, 7] {
            file[at + 4..at + 8].copy_from_slice(&n.to_be_bytes());
            let crc = crc32(&[&file[at..at + 12]]);
            file[at + 12..at + 16].copy_from_slice(&crc.to_be_bytes());
            assert_eq!(canvases(&file, 16, true).unwrap().len(), 2);
        }
    }

    #[test]
    fn not_animated_and_broken_files() {
        let plain = png_of(&[(b"IHDR", ihdr(16, 16, 8, 6, 0)), (b"IDAT", zlib(&rows(64, &solid(16, 16, RED)))), (b"IEND", vec![])]);
        assert_eq!(apng_to_gif(&plain, 160), Err("Not an animated PNG".into()));
        let no_frames = png_of(&[(b"IHDR", ihdr(16, 16, 8, 6, 0)), (b"acTL", vec![0; 8]), (b"IDAT", zlib(&rows(64, &solid(16, 16, RED)))), (b"IEND", vec![])]);
        assert_eq!(apng_to_gif(&no_frames, 160), Err("Not an animated PNG".into()));
        let bad_sig = "Not a PNG file (invalid file signature)".to_string();
        assert_eq!(apng_to_gif(&[], 160), Err(bad_sig.clone()));
        assert_eq!(apng_to_gif(b"\x89PNG\r\n\x1a", 160), Err(bad_sig.clone()));
        assert_eq!(apng_to_gif(b"<html>404</html>", 160), Err(bad_sig));
        assert_eq!(apng_to_gif(&SIGNATURE, 160), Err("Not an animated PNG".into()));
        let mut s = 7u32;
        let garbage: Vec<u8> = SIGNATURE.iter().copied().chain((0..5000).map(|_| { s = s.wrapping_mul(747_796_405).wrapping_add(2_891_336_453); (s >> 24) as u8 })).collect();
        assert!(apng_to_gif(&garbage, 160).is_err());
        // acTL and fcTL, but the frame has no image data.
        let empty = png_of(&[(b"IHDR", ihdr(16, 16, 8, 6, 0)), (b"acTL", vec![0; 8]), (b"fcTL", fctl(0, &f(16, 16, 0, 0, 0, 0, vec![]))), (b"IEND", vec![])]);
        assert!(apng_to_gif(&empty, 160).unwrap_err().starts_with("Image creation error"));
        // No IHDR.
        let no_ihdr = png_of(&[(b"acTL", vec![0; 8]), (b"fcTL", fctl(0, &f(16, 16, 0, 0, 0, 0, vec![]))), (b"IEND", vec![])]);
        assert_eq!(apng_to_gif(&no_ihdr, 160), Err("APNG has no IHDR".into()));
    }

    fn small_apng() -> Vec<u8> {
        apng(8, 8, Some(solid(8, 8, RED)), &[
            f(8, 8, 0, 0, 0, 0, solid(8, 8, BLUE)),
            f(4, 4, 2, 2, 2, 1, solid(4, 4, [255, 0, 0, 128])),
            f(3, 5, 5, 3, 1, 0, solid(3, 5, GREEN)),
        ])
    }

    /// Every cut of the file returns (no panic); a cut inside a chunk is an error.
    #[test]
    fn truncated_files() {
        let file = small_apng();
        let mut boundaries = vec![8];
        walk(&file, |_, off, len| { boundaries.push(off + 12 + len as u64); Ok(true) }).unwrap();
        let iend = file.len() - 12;
        for cut in 0..file.len() {
            let r = apng_to_gif(&file[..cut], 16);
            if cut < iend + 8 && !boundaries.contains(&(cut as u64)) { assert!(r.is_err(), "cut at {cut}"); }
        }
        assert!(apng_to_gif(&file[..iend + 8], 16).is_ok(), "IEND without its CRC");
        assert!(apng_to_gif(&file[..iend], 16).is_ok(), "no IEND");
        assert!(apng_to_gif(&[&file[..], b"trailing junk"].concat(), 16).is_ok());
    }

    /// Flipped bytes anywhere: an answer, never a panic.
    #[test]
    fn corrupted_files_never_panic() {
        let file = small_apng();
        for i in 0..file.len() {
            for x in [0x01, 0x80, 0xff] {
                let mut bad = file.clone();
                bad[i] ^= x;
                let _ = apng_to_gif(&bad, 16);
            }
        }
    }

    #[test]
    fn limits() {
        let file = small_apng();
        assert!(apng_to_gif(&file, 15).is_err() && apng_to_gif(&file, 1025).is_err());
        assert!(apng_to_gif(&file, 16).is_ok() && apng_to_gif(&file, 1024).is_ok());
        let big = png_of(&[(b"IHDR", ihdr(4097, 1, 8, 6, 0)), (b"acTL", vec![0; 8]), (b"fcTL", fctl(0, &f(1, 1, 0, 0, 0, 0, vec![]))), (b"IEND", vec![])]);
        assert_eq!(apng_to_gif(&big, 160), Err("APNG is over 4096 pixels".into()));
        let wide = png_of(&[(b"IHDR", ihdr(16, 16, 8, 6, 0)), (b"acTL", vec![0; 8]), (b"fcTL", fctl(0, &f(4097, 1, 0, 0, 0, 0, vec![]))), (b"IEND", vec![])]);
        assert_eq!(apng_to_gif(&wide, 160), Err("APNG frame is over 4096 pixels".into()));
        let mut many: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"IHDR", ihdr(16, 16, 8, 6, 0)), (b"acTL", vec![0; 8])];
        for i in 0..1001 { many.push((b"fcTL", fctl(i, &f(1, 1, 0, 0, 0, 0, vec![])))); }
        assert_eq!(apng_to_gif(&png_of(&many), 160), Err("APNG has more than 1000 frames".into()));
        let gif = apng_to_gif(&file, 64).unwrap();
        assert_eq!(apng_to_gif_with(&file, 64, true, gif.len() - 1), Ok(gif.clone()), "the trailer isn't counted");
        assert_eq!(apng_to_gif_with(&file, 64, true, gif.len() - 2), Err(format!("GIF is over {} bytes", gif.len() - 2)));
        let mut huge: Vec<(&[u8; 4], Vec<u8>)> = vec![(b"IHDR", ihdr(16, 16, 8, 6, 0)), (b"acTL", vec![0; 8])];
        for i in 0..17 { huge.push((b"fcTL", fctl(i, &f(4096, 4096, 0, 0, 0, 0, vec![])))); }
        assert_eq!(apng_to_gif(&png_of(&huge), 160), Err("APNG frames are too large".into()));
    }

    // ---------------------------------------------------------------- decoding

    fn decoded(file: &[u8]) -> Vec<u8> { decode(file).unwrap().2 }

    #[test]
    fn colour_types_become_rgba() {
        let png1 = |hdr: Vec<u8>, extra: Vec<(&'static [u8; 4], Vec<u8>)>, raw: Vec<u8>| {
            let mut c = vec![(b"IHDR", hdr)];
            c.extend(extra);
            c.push((b"IDAT", zlib(&raw)));
            c.push((b"IEND", vec![]));
            png_of(&c)
        };
        assert_eq!(decoded(&png1(ihdr(2, 1, 8, 0, 0), vec![], rows(2, &[7, 200]))), [7, 7, 7, 255, 200, 200, 200, 255]);
        assert_eq!(decoded(&png1(ihdr(2, 1, 1, 0, 0), vec![], rows(1, &[0b1000_0000]))), [255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(decoded(&png1(ihdr(1, 1, 8, 4, 0), vec![], rows(2, &[50, 60]))), [50, 50, 50, 60]);
        assert_eq!(decoded(&png1(ihdr(1, 1, 8, 2, 0), vec![], rows(3, &[1, 2, 3]))), [1, 2, 3, 255]);
        assert_eq!(decoded(&png1(ihdr(1, 1, 16, 6, 0), vec![], rows(8, &[0xab, 0xcd, 0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc]))), [0xab, 0x12, 0x56, 0x9a]);
        let plte = vec![(b"PLTE", vec![10, 20, 30, 40, 50, 60]), (b"tRNS", vec![128])];
        assert_eq!(decoded(&png1(ihdr(2, 1, 8, 3, 0), plte, rows(2, &[0, 1]))), [10, 20, 30, 128, 40, 50, 60, 255]);
        // Grey with a tRNS colour key.
        assert_eq!(decoded(&png1(ihdr(2, 1, 8, 0, 0), vec![(b"tRNS", vec![0, 7])], rows(2, &[7, 8]))), [7, 7, 7, 0, 8, 8, 8, 255]);
    }

    /// Adam7 rows of an 8-bit RGBA image.
    fn adam7(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for (x0, y0, dx, dy) in [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)] {
            if x0 >= w { continue }
            for y in (y0..h).step_by(dy) {
                out.push(0);
                for x in (x0..w).step_by(dx) { out.extend_from_slice(&rgba[(y * w + x) * 4..][..4]); }
            }
        }
        out
    }

    #[test]
    fn interlaced_frames() {
        let img: Vec<u8> = (0..5 * 3).flat_map(|i| [i as u8 * 10, 255 - i as u8, 7, 255]).collect();
        let file = png_of(&[(b"IHDR", ihdr(5, 3, 8, 6, 1)), (b"IDAT", zlib(&adam7(5, 3, &img))), (b"IEND", vec![])]);
        assert_eq!(decoded(&file), img);
        // As an APNG sub-frame smaller than the image (the IHDR keeps the interlace flag).
        let sub = png_of(&[(b"IHDR", ihdr(16, 16, 8, 6, 1)), (b"acTL", [1u32, 0].map(u32::to_be_bytes).concat()),
            (b"fcTL", fctl(0, &f(5, 3, 2, 1, 0, 0, vec![]))), (b"IDAT", zlib(&adam7(5, 3, &img))), (b"IEND", vec![])]);
        let c = &canvases(&sub, 16, true).unwrap()[0].0;
        for i in 0..15 { assert_eq!(px(c, 16, 2 + i % 5, 1 + i / 5), img[i * 4..][..4], "pixel {i}"); }
        assert_eq!(px(c, 16, 0, 0), CLEAR_PX);
    }

    /// PLTE and tRNS are "other" chunks: every rebuilt frame carries them.
    #[test]
    fn palette_apng() {
        let z = |idx: &[u8]| zlib(&rows(2, idx));
        let file = png_of(&[(b"IHDR", ihdr(2, 2, 8, 3, 0)), (b"acTL", [2u32, 0].map(u32::to_be_bytes).concat()),
            (b"PLTE", vec![255, 0, 0, 0, 255, 0]), (b"tRNS", vec![255, 0]),
            (b"fcTL", fctl(0, &f(2, 2, 0, 0, 0, 0, vec![]))), (b"IDAT", z(&[0, 0, 0, 0])),
            (b"fcTL", fctl(1, &f(2, 2, 0, 0, 0, 0, vec![]))), (b"fdAT", [&2u32.to_be_bytes()[..], &z(&[1, 1, 1, 0])].concat()),
            (b"IEND", vec![])]);
        let c = canvases(&file, 16, true).unwrap();
        assert!(all(&c[0].0, RED));
        // Scale 8: the canvas is filled by bilinear blends of 3 transparent pixels and a red one.
        assert_eq!(px(&c[1].0, 16, 0, 0), CLEAR_PX);
        assert_eq!(px(&c[1].0, 16, 15, 15), RED);
    }

    // ---------------------------------------------------------------- canvas

    #[test]
    fn blend_source_and_over() {
        let mut top = solid(8, 8, [255, 0, 0, 128]);
        for y in 0..8 { for x in 0..4 { top[(y * 8 + x) * 4..][..4].copy_from_slice(&CLEAR_PX); } }
        for (blend, transparent, half) in [(1, BLUE, [128, 0, 127, 255]), (0, CLEAR_PX, [255, 0, 0, 128])] {
            let file = apng(16, 16, None, &[f(16, 16, 0, 0, 0, 0, solid(16, 16, BLUE)), f(8, 8, 4, 4, 0, blend, top.clone())]);
            let c = &canvases(&file, 16, true).unwrap()[1].0;
            assert_eq!(px(c, 16, 5, 5), transparent, "blend {blend}");
            assert_eq!(px(c, 16, 10, 10), half, "blend {blend}");
            assert_eq!(px(c, 16, 0, 0), BLUE);
            assert_eq!(px(c, 16, 12, 12), BLUE);
        }
    }

    #[test]
    fn dispose_ops_at_scale_1() {
        for (dispose, after) in [(0, RED), (1, CLEAR_PX), (2, BLUE), (3, RED)] {
            let file = apng(16, 16, None, &[
                f(16, 16, 0, 0, 0, 0, solid(16, 16, BLUE)),
                f(8, 8, 4, 4, dispose, 0, solid(8, 8, RED)),
                f(1, 1, 0, 0, 0, 1, solid(1, 1, GREEN)),
            ]);
            for unscaled in [true, false] {
                let c = canvases(&file, 16, unscaled).unwrap();
                assert_eq!(px(&c[1].0, 16, 6, 6), RED);
                assert_eq!(px(&c[2].0, 16, 6, 6), after, "dispose {dispose}");
                assert_eq!((px(&c[2].0, 16, 0, 0), px(&c[2].0, 16, 15, 15)), (GREEN, BLUE));
            }
        }
    }

    /// Scale 0.5: the frame is drawn at canvas 4..12, Vencord saves and restores canvas 8..16.
    #[test]
    fn dispose_previous_quirk() {
        let file = apng(32, 32, None, &[
            f(32, 32, 0, 0, 0, 0, solid(32, 32, BLUE)),
            f(16, 16, 8, 8, 2, 0, solid(16, 16, RED)),
            f(2, 2, 0, 0, 0, 1, solid(2, 2, GREEN)),
        ]);
        let quirk = canvases(&file, 16, true).unwrap();
        let fixed = canvases(&file, 16, false).unwrap();
        assert_eq!(quirk[1].0, fixed[1].0);
        assert_eq!(px(&quirk[1].0, 16, 5, 5), RED);
        assert_eq!((px(&quirk[2].0, 16, 5, 5), px(&quirk[2].0, 16, 10, 10), px(&quirk[2].0, 16, 14, 14)), (RED, BLUE, BLUE));
        assert_eq!((px(&fixed[2].0, 16, 5, 5), px(&fixed[2].0, 16, 10, 10)), (BLUE, BLUE));
        // Entirely off the canvas (unscaled 16..32): nothing comes back.
        let off = apng(32, 32, None, &[f(32, 32, 0, 0, 0, 0, solid(32, 32, BLUE)), f(16, 16, 16, 16, 2, 0, solid(16, 16, RED)), f(2, 2, 0, 0, 0, 1, solid(2, 2, GREEN))]);
        assert_eq!(px(&canvases(&off, 16, true).unwrap()[2].0, 16, 12, 12), RED);
        assert_eq!(px(&canvases(&off, 16, false).unwrap()[2].0, 16, 12, 12), BLUE);
        // The public entry point is Vencord's behaviour.
        assert!(PREVIOUS_UNSCALED);
        assert_eq!(apng_to_gif(&file, 16), apng_to_gif_with(&file, 16, true, MAX_GIF_BYTES));
        assert_ne!(apng_to_gif(&file, 16), apng_to_gif_with(&file, 16, false, MAX_GIF_BYTES));
    }

    #[test]
    fn scale_half_averages_premultiplied_2x2() {
        let img: Vec<u8> = (0..32 * 32).flat_map(|i| [(i % 2) as u8 * 100, (i / 32 % 2) as u8 * 100, 0, 255]).collect();
        let c = &canvases(&apng(32, 32, None, &[f(32, 32, 0, 0, 0, 0, img)]), 16, true).unwrap()[0].0;
        assert!(all(c, [50, 50, 0, 255]));
        // Two transparent and two white: premultiplied, so still white at half alpha.
        let img: Vec<u8> = (0..32 * 32).flat_map(|i| if i % 2 == 0 { [255; 4] } else { [0; 4] }).collect();
        let c = &canvases(&apng(32, 32, None, &[f(32, 32, 0, 0, 0, 0, img)]), 16, true).unwrap()[0].0;
        assert!(all(c, [255, 255, 255, 128]));
    }

    #[test]
    fn non_square_is_drawn_top_left() {
        let c = &canvases(&apng(32, 16, None, &[f(32, 16, 0, 0, 0, 0, solid(32, 16, RED))]), 16, true).unwrap()[0].0;
        assert!(all(&c[..16 * 8 * 4], RED) && all(&c[16 * 8 * 4..], CLEAR_PX));
        let c = &canvases(&apng(10, 20, None, &[f(10, 20, 0, 0, 0, 0, solid(10, 20, RED))]), 16, true).unwrap()[0].0;
        for y in 0..16 { assert_eq!((px(c, 16, 7, y), px(c, 16, 8, y)), (RED, CLEAR_PX)); }
    }

    #[test]
    fn upscale_and_fractional_edges() {
        let c = &canvases(&apng(16, 16, None, &[f(16, 16, 0, 0, 0, 0, solid(16, 16, GREEN))]), 64, true).unwrap()[0].0;
        assert!(all(c, GREEN));
        // Scale 0.5 with an odd offset: canvas 1.5..3.5, Skia rounds the edges and fills 2 and 3,
        // for the clear (blend SOURCE) and the draw alike.
        let file = apng(32, 32, None, &[f(32, 32, 0, 0, 0, 0, solid(32, 32, BLUE)), f(4, 4, 3, 3, 1, 0, solid(4, 4, RED)), f(1, 1, 0, 0, 0, 1, solid(1, 1, GREEN))]);
        let c = canvases(&file, 16, true).unwrap();
        assert_eq!((px(&c[1].0, 16, 1, 2), px(&c[1].0, 16, 2, 2), px(&c[1].0, 16, 3, 3), px(&c[1].0, 16, 4, 4)), (BLUE, RED, RED, BLUE));
        // Dispose BACKGROUND clears the same pixels.
        assert_eq!((px(&c[2].0, 16, 1, 2), px(&c[2].0, 16, 2, 2), px(&c[2].0, 16, 3, 3), px(&c[2].0, 16, 4, 4)), (BLUE, CLEAR_PX, CLEAR_PX, BLUE));
        // An image that lands under one pixel is anti-aliased: a quarter of pixel 1,1.
        let file = apng(32, 32, None, &[f(32, 32, 0, 0, 0, 0, solid(32, 32, BLUE)), f(1, 1, 2, 2, 0, 1, solid(1, 1, RED))]);
        let c = &canvases(&file, 16, true).unwrap()[1].0;
        assert_eq!((px(c, 16, 1, 1), px(c, 16, 0, 1), px(c, 16, 2, 1)), ([64, 0, 191, 255], BLUE, BLUE));
    }

    /// A zero-sized IHDR makes Vencord's scale infinite, which a canvas ignores: scale 1.
    #[test]
    fn zero_sized_ihdr_draws_unscaled() {
        let mut file = apng(16, 16, None, &[f(4, 4, 0, 0, 0, 0, solid(4, 4, RED))]);
        file[16..24].fill(0);
        let crc = crc32(&[&file[12..29]]);
        file[29..33].copy_from_slice(&crc.to_be_bytes());
        let c = &canvases(&file, 16, true).unwrap()[0].0;
        assert_eq!((px(c, 16, 3, 3), px(c, 16, 4, 4)), (RED, CLEAR_PX));
    }

    // ---------------------------------------------------------------- the GIF, read back

    /// Reads our GIF back: per frame its delay (cs), palette and pixels' indices.
    fn read_gif(b: &[u8]) -> (u16, Vec<(u16, Vec<[u8; 3]>, Vec<u8>)>) {
        assert_eq!(&b[..6], b"GIF89a");
        let size = u16::from_le_bytes([b[6], b[7]]);
        let global: Vec<[u8; 3]> = b[13..13 + 3 * (2 << (b[10] & 7))].chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
        let mut p = 13 + global.len() * 3;
        assert_eq!(b[p..p + 19], *b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
        p += 19;
        let mut frames = Vec::new();
        while b[p] != 0x3b {
            assert_eq!(b[p..p + 4], [0x21, 0xf9, 4, 9]);
            let delay = u16::from_le_bytes([b[p + 4], b[p + 5]]);
            assert_eq!(b[p + 6..p + 8], [0, 0]);
            p += 8;
            assert_eq!(b[p], 0x2c);
            let flags = b[p + 9];
            p += 10;
            let palette = if flags & 0x80 != 0 {
                let n = 3 * (2 << (flags & 7));
                let t = b[p..p + n].chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
                p += n;
                t
            } else { global.clone() };
            let len = skip_image_data(&b[p..]);
            frames.push((delay, palette, lzw_decode(&b[p..p + len]).0));
            p += len;
        }
        assert_eq!(p + 1, b.len());
        (size, frames)
    }

    #[test]
    fn gif_matches_the_canvases() {
        let mut frames = vec![
            f(32, 32, 0, 0, 0, 0, solid(32, 32, BLUE)),
            f(16, 16, 8, 8, 1, 0, solid(16, 16, RED)),
            f(8, 8, 0, 0, 2, 1, solid(8, 8, GREEN)),
            f(32, 16, 0, 16, 0, 0, solid(32, 16, CLEAR_PX)),
        ];
        frames[1].delay = (1, 30);
        frames[3].delay = (3, 2);
        let file = apng(32, 32, None, &frames);
        let gif = apng_to_gif(&file, 16).unwrap();
        let (size, read) = read_gif(&gif);
        assert_eq!(size, 16);
        let want = canvases(&file, 16, PREVIOUS_UNSCALED).unwrap();
        assert_eq!(read.iter().map(|r| r.0).collect::<Vec<_>>(), [10, 3, 10, 150]);
        assert_eq!(read.len(), want.len());
        for ((_, palette, index), (rgba, _)) in read.iter().zip(&want) {
            for (p, &i) in rgba.chunks_exact(4).zip(index) {
                if p[3] == 0 { assert_eq!(i, 0) } else { assert_eq!(palette[i as usize], [p[0], p[1], p[2]]) }
            }
        }
        // Index 0 is the transparent one whatever its colour: the first frame (all blue, nothing
        // transparent) has only blue, at index 0, so the GIF shows it empty. Vencord's too.
        assert_eq!((read[0].1[0], read[0].2.iter().all(|&i| i == 0)), ([0, 0, 255], true));
    }

    // ---------------------------------------------------------------- timing / real sticker

    /// A 320×320, 50-frame sticker-like APNG: a shaded, noisy disc on transparency, moving, with
    /// sub-rectangle frames and every dispose/blend op.
    fn synthetic_sticker() -> Vec<u8> {
        let mut s = 99u32;
        let mut rnd = move || { s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); s >> 24 };
        let frames: Vec<F> = (0..50u32).map(|n| {
            let (w, h, x, y) = if n == 0 { (320, 320, 0, 0) } else { (242, 246, 66 - n % 7, 53 + n % 5) };
            let (cx, cy, r) = (w as f32 / 2.0 + n as f32, h as f32 / 2.0, 100.0 + (n % 10) as f32);
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for j in 0..h {
                for i in 0..w {
                    let d = ((i as f32 - cx).powi(2) + (j as f32 - cy).powi(2)).sqrt();
                    let a = ((r - d) * 64.0).clamp(0.0, 255.0) as u8;
                    let shade = (255.0 - d * 1.5).clamp(0.0, 255.0) as u32;
                    rgba.extend([((shade + rnd() % 24).min(255)) as u8, ((i * 255 / w + n * 3) % 256) as u8, ((j * 255 / h) as u32 ^ rnd() % 16) as u8, a]);
                }
            }
            let (dispose, blend) = [(0, 0), (2, 0), (0, 1), (1, 0)][(n % 4) as usize];
            F { w, h, x, y, delay: (0, 1000), dispose, blend, rgba }
        }).collect();
        apng(320, 320, None, &frames)
    }

    /// `cargo test --release -p vinny sticker_gif::tests::timing -- --ignored --nocapture`, alone.
    /// `STICKER_GIF_APNG=<file>` also times a real sticker; `STICKER_GIF_DUMP=<dir>` writes its
    /// canvases (`f<n>.rgba`, `delays.txt`) and the GIF, to check the encoder against gifenc.
    #[test]
    #[ignore]
    fn timing() {
        let file = synthetic_sticker();
        let start = std::time::Instant::now();
        let gif = apng_to_gif(&file, 160).unwrap();
        println!("synthetic 50×320×320 → 160: {:?}, {} bytes", start.elapsed(), gif.len());
        // gifenc's quantize is quadratic in distinct 5-6-5 colours: the worst canvas.
        for side in [160usize, 256] {
            let rgba: Vec<u8> = (0..side * side).flat_map(|k| { let k = k * 65536 / (side * side); [(k >> 8) as u8 & 0xf8, (k >> 3) as u8 & 0xf8, (k << 3) as u8, 255] }).collect();
            for prune in [false, true] {
                let start = std::time::Instant::now();
                let palette = quantize_with(&rgba, 256, prune);
                println!("quantize {side}×{side}, every pixel its own colour, prune {prune}: {:?} ({} colours)", start.elapsed(), palette.len());
            }
        }
        let Ok(path) = std::env::var("STICKER_GIF_APNG") else { return };
        let file = std::fs::read(path).unwrap();
        for size in [160, 512, 16] {
            let start = std::time::Instant::now();
            let gif = apng_to_gif(&file, size).unwrap();
            println!("sticker → {size}: {:?}, {} bytes", start.elapsed(), gif.len());
        }
        let Ok(dir) = std::env::var("STICKER_GIF_DUMP") else { return };
        let dir = std::path::Path::new(&dir);
        let mut delays = String::new();
        let mut n = 0;
        render(&file, 160, PREVIOUS_UNSCALED, |rgba, delay| {
            std::fs::write(dir.join(format!("f{n}.rgba")), rgba).unwrap();
            delays += &format!("{delay}\n");
            n += 1;
            Ok(())
        }).unwrap();
        std::fs::write(dir.join("delays.txt"), delays).unwrap();
        std::fs::write(dir.join("rust.gif"), apng_to_gif(&file, 160).unwrap()).unwrap();
        // The same with dispose PREVIOUS restoring the drawn region, to see what the quirk does.
        let mut n = 0;
        render(&file, 160, false, |rgba, _| {
            std::fs::write(dir.join(format!("fixed_f{n}.rgba")), rgba).unwrap();
            n += 1;
            Ok(())
        }).unwrap();
    }
}
