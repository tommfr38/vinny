# MessageLogger: deleted media (plan and findings)

Owner (2026-12-19): "the message logger doesnt log images, gifs or videos. how it should work: the name should be red, the image, gif or vid OR voice message should be gray and if you hover it has color." Then: "it logs gifs but not b&w and i bet it doesnt log pics vids or voice messages. subagents and solo work."

## What Vencord does (src/plugins/messageLogger, fetched 2026-12-19) [V]
- A deleted message keeps all its attachments, each marked `deleted` (`MESSAGE_DELETE` handler: `attachments.map(a => (a.deleted = true, a))`).
- `messageLogger.css`: `.messagelogger-deleted-attachment` and, inside `.messagelogger-deleted`, `.emoji`, `[data-type="sticker"]`, `[class*="embedIframe"]`, `[class*="embedSpotify"]`, `[class*="imageContainer"]` get `filter: grayscale(1)` with a 150 ms ease-in-out transition; `:hover` → `grayscale(0)`. A hidden spoiler (`hiddenMosaicItem`) is gray and blurred. `.messagelogger-deleted [class*="spoilerWarning"]` is red.
- The attachment renderer (`REMOVE_ATTACHMENT_TOOLTIP_TEXT` module) adds `messagelogger-deleted-attachment` to every attachment whose `originalItem.deleted`, and turns off its remove button (`canRemoveItem && !deleted`). So images, GIFs, videos, voice messages and files of a deleted message are all gray.
- `logDeletedAttachments` (default on, restart needed): on `MESSAGE_UPDATE`, attachments the new version lacks are kept, marked deleted (`handleUpdateAttachments`), so an edit that removes an attachment leaves it on screen, gray. "Clear Message History" drops the deleted attachments (`attachments.filter(a => !a.deleted)`).
- Vinny before this work: `logDeletedAttachments` off stripped a deleted message's attachments (not Vencord's meaning); nothing was gray.

## Measured before the work (2026-12-19, 17:56) [L, on screen]
- From the owner's Vencord client (Electron, main account; the owner's own client is Electron + Vencord, not Phoenix) an uploaded PNG and MP4 in one message were sent to the alt DM and Shift-deleted. Vencord: name red, image and video gray. Vinny (10 plugins, kept 2.0.101652): the delete was kept ("rewrote a MESSAGE_DELETE as MESSAGE_UPDATE"), name red, **image and video still there, in colour**. The owner's 17:45 GIF: kept, in colour.
- So keeping works for images, videos and GIFs; what's missing is the gray (and the hover colour). Voice messages can't be recorded from the desktop clients: a real one needs a phone.
- Data shape fixed before the agents: `Effect::MessageLook { .., gone: Vec<u64> }` and `message_row::Look::gone` (ids of attachments marked deleted).

## Live check of the paint path (2026-12-19, lldb on Vinny, 2.0.101652) [L]
- While scrolling the alt DM, `Window::paint_image` +0xa105d68 was hit 74 times. Every chat image (395×300 and 200×300 at x 414, logical px) and every avatar (40×40, 48×48 ring) came from **lr +0xa0ace80**, inside a gpui-pre `div.rs` function (a div painting an image fill), by way of +0xa0317a8 and +0xa034964 (images) or +0xa034a54 (avatars). The profile panel's images came from +0x9794598.
- mana's `LayoutImage::paint` +0x9849f5c was hit once, for a 24×24 icon in the profile panel. **Chat attachments don't use it**, so Agent 1's recommended hook (its open item 1) is wrong for chat media.
- Nothing repaints while idle: hovering an image alone gave no paint calls. Hover has to force a redraw.

## Paint-time gate: what failed (2026-12-19, live) [L]
- A `deleted_media.rs` first version gated `paint_image` on the image-fill wrapper `+0xa03485c` having a `media-{}-{}-box` part in its id (x1). Live: the row lookup works (the row's entity on the window's entity stack, `found at 5` of 7; fixed a map bug where a reused row view lost its entry), but **static chat images (a 2-image mosaic's 236×236 tiles, and the 200×300 image on 4 of 35 paints) reach the wrapper with no id (x1 = 0), as avatars do**; only `LiveImageElement` paths carried `media-{}-{}-box`. No live element-id stack exists in the window at paint time (0x12000 bytes searched for the id's parts, inline or behind a pointer). So paint time can't tell an attachment from an avatar; the gate moves to build time (agent 3).
- A mosaic that isn't cut by the viewport isn't repainted on scroll (cached and replayed), so even a correct paint-time gate needs the row and its inner views redrawn when the look changes.

## Remove Attachment after an edit-removed attachment (2026-12-19, on screen) [L]
- Own message with images A, B sent after Vinny started. In Vinny: Remove Attachment on A → kept in Vinny ("rewrote a MESSAGE_UPDATE"), the plugin part works. Remove Attachment on B → **failed silently on the server**: the Vencord client still shows B (and A gray). Discord's remove copies the cached list (which MessageLogger keeps A in) and PATCHes it (agent 2's Q5). Fix in progress: agent 4 (`attachment_requests.rs`).
- The same before-Vinny-started message: Remove Attachment vanished the image (MessageLogger never saw that message arrive; as Vencord).

## Plan (2026-12-19)
Goal: Vencord 1:1 for deleted media, every kind: images, GIFs, videos, voice messages, files, custom emoji, stickers, embed images, video and Spotify embeds; gray until hovered, colour on hover; spoilers stay blurred; spoiler warning red; no remove button on a deleted attachment; `logDeletedAttachments` with Vencord's meaning; Clear Message History drops deleted attachments.

Work streams (no two agents edit the same file):
1. **Paint layer (Opus, research only, writes § Paint below):** how Phoenix (GPUI) paints images, GIF frames, video, quads, paths, glyphs and icons; GPUI's `grayscale` flag on `PolychromeSprite`/`paint_image`; whether a "gray scope" around an element's paint can desaturate every primitive it adds; the mouse position for hover; how a repaint happens on hover. Offsets and hashes for 2.0.101652.
2. **Message media elements (Opus, research only, writes § Elements below):** where a message's attachments (image, GIF, video, voice message, file), custom emoji, stickers and embeds are built and painted; how each knows its message id (to tell a deleted message) and attachment id; spoiler; the remove-attachment button; how a MESSAGE_UPDATE's attachments reach the cache.
3. **Plugin logic (Sonnet, code):** `crates/vinny/src/plugins/message_logger.rs` and `Effect::MessageLook` in `crates/vinny/src/core.rs`: Vencord's `logDeletedAttachments` (edits keep removed attachments, their ids marked deleted), deletes always keep attachments, Clear Message History drops deleted attachments; unit tests.
4. **Integrator (main session):** loader hooks (`crates/loader/src/message_row.rs` and a new `deleted_media.rs`), build, install, every on-screen test with the owner's client on the alt sending and deleting each kind.

Checks: each media kind deleted by the alt (someone else) and by tomm (own), gray at rest, colour on hover, back to gray on leave; spoiler; edit removing an attachment; Clear Message History; FakeNitro and all other plugins off; MessageLogger off leaves Discord as it was; `cargo test --release --workspace` clean.

## Paint
(agent 1, 2026-12-19, research done as far as static reading goes: static reading of stable 2.0.101652 only, nothing seen live. Offsets from vmaddr 0x100000000. Hashes are `vinny-locate --hash <start>` of the whole function. Tags: [V] read in the disassembly, [L] lldb, [G] guess.)

**Not proven yet (statically read only, no lldb):** which paint way chat images/GIFs really take (mana `LayoutImage` below is the strong candidate, [G]); which source kind a chat video's frames are; the meaning of the two colour-filter factors of Phoenix's effect. Each has an lldb recipe in "Open items".

**Element scope warning:** the row's entity id is on `rendered_entity_stack` for *everything* in the row (avatar, red name, text, role icon), so a primitive-level hook gated only on "inside a deleted row" would also gray the avatar and desaturate the red name. Vencord grays only attachments, embeds, stickers and emoji. So the gate must be an element, not the row: see Q1 (`LayoutImage`) first.

**Recommended hooks, short:** (1) images and GIFs: hook mana's media image element paint **+0x9849f5c** (`LayoutImage`, `x0` = element) and set its own **grayscale bool at element `+0x2b0`** (Discord's own field, passed through to `paint_image`'s `w6`); this touches only media images, not avatars (those are blob-mask sprites, other callers). Fallbacks: `w6` at `paint_image` +0xa105d68, and `[x1+0x28] = 1` at the PolychromeSprite insert +0x9f03100 (emoji, GPU-texture video frames, CPU video frames), both of which need an element gate; (2) video as a Surface (CVPixelBuffer / YCbCr) has **no** grayscale flag in its SDR shader: only Phoenix's render-effect pass (begin +0x9fc44f8 / end +0x9fc39c0) can gray it; (3) "everything inside an element" (voice message, file card): either desaturate at the shared primitive hook +0x9f996bc while a gray scope is open (Hsla `s = 0` in each colour slot listed below), or wrap the element's paint in the same render effect. Which message: the row's entity id is on `rendered_entity_stack` (window+0x2c98) during its paint. Mouse: window+0x4048. Hover repaint: Vinny must force it (cached views replay old primitives). Details and open items below.

Phoenix's GPUI is `vendor/gpui-pre` (+ `gpui-pre-apple` renderer, `gpui-pre-macos`), a heavy Discord fork: damage tracking (`damage.rs`), cached views (`view/discord_cached.rs`, `window/discord_cached_views.rs`), media layers (`discord_media_layers.rs`), HDR (`hdr/`), render effects (`render_effects.rs`, `scene/discord_render_effects.rs`, "the local GPUI patch's render effects (CSS opacity groups, filter and backdrop blur)" in the devtools strings), `elements/video.rs`, `elements/nv12.rs`, `window/discord_surfaces.rs`, `elements/div/discord_hover_recheck.rs`. Upstream GPUI now lives in `zed-industries/gpui` (not in zed's tree any more); its `Window::paint_image(bounds, image_bounds, corner_radii, data, frame_index, grayscale)` has Phoenix's argument order. The Metal shaders are shipped compiled (AIR), not as source; their struct field names survive in the reflection strings. [V]

### Q1. paint_image (images, GIF frames)
- `Window::paint_image` = **+0xa105d68** `(0xa105d68, 0xa1068f8, 0xdc346935b66ab0cf)` [V]: `x0` window, `x1` &bounds (Bounds<Pixels>: 4 f32 x, y, w, h, logical window pixels, the box the image is clipped to), `x2` &image_bounds (same type, the object-fit rect), `x3` &corner_radii (4 f32), `x4` Arc<RenderImage> (consumed: released at +0xa106774), `x5` frame_index, `w6` grayscale (bool). Returns `x0` = 0 Ok, else an error the caller logs. [V: gpui `Img` paint +0xa0ac858 sets up exactly these at +0xa0ace5c..+0xa0ace7c and logs `img.rs:503` on error]
- `w6` is kept in `w21` and goes into **both** ways out: the ordinary sprite (`str w21, [sp,#0x178]` = PolychromeSprite.grayscale, +0xa1066e0) and the HDR still path (`strb w21, [sp,#0xd4]` at +0xa105f94 and +0xa1061c0, then +0xa00beb0, whose `HdrSurfaceParams`/`GainMapSurfaceParams` have a `grayscale` field). So `w6 = 1` at entry grays the image on both paths. [V]
- **GIF frames:** every frame is one more `paint_image` call with its `frame_index` (`x5`); nothing caches the gray state between frames, so `w6 = 1` on each call grays each frame. [V for the code path; [G] that chat GIFs reach `paint_image` rather than a media layer, see Q3]
- **Hover test there:** `[x1]` is in the same space as the mouse (Q2): logical window pixels, already offset by scrolling. Hover = mouse inside `[x1]` (the visible box), which is what Vencord's `:hover` on the image container means. [V for both being `Pixels`; [G] that Phoenix's layer transforms (`discord_layer_transforms.rs`, used by motion effects) don't move media in chat]
- PolychromeSprite as Phoenix writes it (+0xa1066c4..+0xa106758, base sp+0x150, 0x60 bytes) [V]: `+0x00` order u32, `+0x04` pad, `+0x08` AtlasTile (texture index u32, kind u32, tile id u32, padding u32, bounds 4×i32 device px; 0x20 bytes), **`+0x28` grayscale u32 (0/1)**, `+0x2c` opacity f32, `+0x30` bounds (4 f32, device pixels = Pixels × scale), `+0x40` content_mask (4 f32), `+0x50` corner_radii (4 f32). Same order as upstream.
- 17 callers [V]: gpui `Img` (+0xa0ac858), mana-gpui blob-mask sprites (+0x974e480, +0x9793f40, +0x9794374), devtools widget (+0x458ba08), vtable-only +0x7470780, +0x75e0ae0, +0x75e1d48, and a cluster +0x93fdd74 (×4), +0x93fea3c (×3), +0x93ff390, +0x93ff4d8, +0x93ff5b0, of which +0x93fdd74/+0x93fea3c (and +0x93fd8dc, +0x93fe2e0) also open and close render effects (Q4b): images painted inside an effect group. Which one chat attachments use is for § Elements / lldb.
- **mana's media image element `LayoutImage` (`desktop/mana-gpui/src/media/layout_image.rs`) has its own grayscale field** [V]:
  - Element paint **+0x9849f5c** `(0x9849f5c, 0x984a7c0, 0xd119a8b89c55f242)` = `Element::paint` (`x0` &mut LayoutImage, `x1` global id, `x3` &bounds (Bounds<Pixels>), `x6` window, `x7` cx); only caller `Drawable<LayoutImage>::paint` +0x978d690 (vtable slot `0x18d175f8`; `into_any_element` +0x960e058 `(0x960e058, 0x960e220, 0x0736eb92493faaf3)` puts the 0x320-byte element in the arena with vtable `0x18d175c8`).
  - At +0x984a5f4 it passes `&self+0x2b0` as the grayscale pointer in the closure args (`x3`, slot +0x28) to the media image painter **+0x93fea3c** `(0x93fea3c, 0x93fef80, 0x2ee41b048a56098a)` (`x0` window, `x2` &effect, `x3` &args: [+0]=&bounds, [+8]=&image_bounds, [+0x10]=&radii, [+0x18]=Arc data, [+0x20]=&frame_index, [+0x28]=&grayscale), which does `ldrb w6, [x12]` and calls `paint_image` (+0x93feaec plain, or +0x93feec4 inside a render effect +0x9fc44f8…+0x9fc39c0 when the element's style has opacity/blur/filter/mask).
  - **So `strb #1, [x0+0x2b0]` at +0x9849f5c's entry grays that media image, every GIF frame, on the HDR path too, and inside its own effect group; nothing else in the row is touched.** Writing it is safe for Discord (it is a plain bool Discord sets itself); restore it in `after` or leave it, since the element is rebuilt every render.
  - The hover rect for it is `[x3]` (the element's bounds), the same space as the mouse.
  - Builders of LayoutImage: +0x96f622c and +0x984780c (`layout_image.rs:1140`, `mana-image/src/media/live.rs:40`), reached only through closures in vtables (`0x18d10b98`… `0x18d22530`), so **which chat element uses it is not proven** [G: chat attachments' `media-image-{}-{}` boxes host it]. lldb: `b` +0x9849f5c with an image in view.
  - Avatars are not this element: they paint through mana `blob_mask::sprite` (+0x974e480, +0x9793f40, +0x9794374 → +0x93ff5b0/+0x93ff390/+0x93fdd74/+0x93ff4d8). [V]
- **Other ways a picture becomes a PolychromeSprite with grayscale hard-wired to 0** [V]: emoji `+0xa105708` (window.rs:5755); GPU-texture sprite `+0xa0bde20` `(0xa0bde20, 0xa0be048, 0x2d804e4b9b005010)` (`str wzr,[sp,#0x50]` = sprite+0x28; callers: mana-gpui `gpu_texture.rs`, clips, devtools shader layer, and the surface painter's default arm); the surface painter's CPU-image arm `+0xa0dfb48`. **So a hook at the PolychromeSprite insert +0x9f03100 entry setting `[x1+0x28] = 1` (bounds at `[x1+0x30]`, device pixels) covers every sprite way at once**; paint_image's entry hook is still needed for the HDR still path, which doesn't go through it.

### Q2. Mouse position
- **`Window.mouse_position` = window+0x4048 (f32 x), +0x404c (f32 y)**, logical window pixels (`Point<Pixels>`), same space as `paint_image`'s bounds. [V: `dispatch_event` +0xa107480 `(0xa107480, 0xa10aa34, 0x8537d1bd96b6a1b9)` (window.rs:1632; `x0` window, `x1` &PlatformInput) stores `str d0, [x21, #0x4048]` per event kind (+0xa107b0c, +0xa107d24, …); the frame-end hit test (+0xa0fb39c) and the window's other hit test (+0xa11051c) load `s0/s1` from window+0x4048/+0x404c and pass them to `hit_test` +0xa0f1240 `(0xa0f1240, 0xa0f16cc, 0x39787711b6413ed7)` (`x1` = frame, `s0,s1` = point).]
- At paint time: `paint_image` has the window in `x0`; an insert monomorph has `x0 = window+0xdf8`, so window = `x0 − 0xdf8`. [V]
- Bounds in the Scene (sprite `+0x30`) are device pixels: compare with mouse × scale factor (window+0x4130, f32, read by paint_image and the surface painter as the scale) or test in `paint_image` before scaling. [V offsets; [G] that +0x4130 is exactly `scale_factor` — every paint function multiplies Pixels by it]

### Q3. Video
- gpui-pre's video element paint is `+0xa12ca00` `(0xa12ca00, 0xa12ccc8, 0xda41e381bd170f51)` (called from the element at +0x9b9280c; object-fit via +0xa0bc400, the same one `Img` uses). It hands a frame source to **the surface painter +0xa0df400** `(0xa0df400, 0xa0dfcec, 0x196d009c349427e5)` (`discord_surfaces.rs:42`; `x0` window, `x1` &bounds, `x2` &source, kind u32 at `[x2+0x1c]`). [V]
- By source kind (`k = [x2+0x1c]`) [V]:
  - `k = 7`: CPU image → atlas → PolychromeSprite, grayscale written 0 at +0xa0dfb48 (→ fixable by the +0x9f03100 hook).
  - `k = 8`: nothing drawn (Arc released).
  - `k = 9`: Surface primitive, inner tag 0xa (YCbCr planes, with three bytes of options) → `surface_fragment`.
  - `k = 10`: Surface primitive, inner tag 8 (CVPixelBuffer, CFRetained) → `surface_fragment`.
  - `k ≤ 6`: GPU texture → `+0xa0bde20` → PolychromeSprite grayscale 0 (→ fixable by the +0x9f03100 hook).
- **The SDR `surface_fragment` has no grayscale.** Its `DiscordSurface` reflection lists `ycbcr_to_rgb, picture, transform, area, luma_limits, chroma_limits, color, tone_map, sdr_gamut, points (RwtmoCurves)`; only `HdrSurfaceParams` and `GainMapSurfaceParams` carry `grayscale`. [V, AIR reflection strings] So a CVPixelBuffer/YCbCr video frame can only be grayed by a render effect around it (Q4b), not by a flag.
- **Media layers:** `gpui-pre-macos/window/discord_media_layers.rs` puts "the focused video" into an `AVSampleBufferDisplayLayer` and copies frames into display layers ("media layer: a video frame dropped / an animation frame dropped, every copy busy"); `hdr/media_layers.rs` ties this to HDR. Content there is outside the Scene and no hook here can gray it. [V strings; [G] that it is only used for HDR/focused (full-screen) video, not chat thumbnails]
- Which kind a chat video's frames are: not known statically → **lldb**: `b` at +0xa0df400 while a chat video plays, read `w = [x2+0x1c]`.

### Q4. One place every primitive goes through
Every primitive kind has its own monomorph of `Frame::insert_primitive<T>` (`x0` = window+0xdf8 = the frame being painted, `x1` = &T). Each copies T into a `Primitive` on its own stack (tag word at +0, payload at +8) and **first** calls the one shared **+0x9f996bc** `(0x9f996bc, 0x9f99950, 0xa02c51cd62b7d31f)` (`x0` = &Primitive on the caller's stack, `x8` = out bounds), then stores that same stack copy: into the open effect/clip group's records via +0x9f85580 (`scene/discord_render_effects.rs:151/225`) when `[frame+0x830]` (the open effect/clip depth: +1 in begin-effect +0x9fc44f8 and in clip-push +0x9fc5e6c, −1 in end-effect +0x9fc39c0) is nonzero, else into the scene (+0x9f986f8). **So changing the Primitive at `[x0]` at the entry of +0x9f996bc changes what is drawn, for every kind.** Its only callers are these 8 monomorphs. Variant = tag − 2; tag words 0/1 = variant 7 (Surface, niche in its first word). [V]

| tag | variant | insert monomorph | hash | callers |
|---|---|---|---|---|
| 2 | Shadow | +0x9f03c80 | (0x9f03c80, 0x9f04240, 0x555e39e66bb1ef99) | +0xa10cd40, +0xa10d934 |
| 3 | Quad | +0x9f036c0 | (0x9f036c0, 0x9f03c80, 0x49ae9db0e0a2df53) | paint_quad +0xa101300 (×5), +0x9fba27c (×2) |
| 4 | Path | +0x9ae2a00 | (0x9ae2a00, 0x9ae34a4, 0xb7bc6a0a6034d616) | +0x49eda24, paint_path +0x9b15a98, +0x9b15ba0 |
| 5 | Underline | +0x9f04240 | (0x9f04240, 0x9f047d8, 0xaa5864e56c00ffd6) | +0x9f5a0c4, +0x9f6b3f0, +0xa10db84, +0xa113cf8 (×3) |
| 6 | MonochromeSprite (glyphs, SVG icons) | +0x9f02b40 | (0x9f02b40, 0x9f03100, 0x92faa3b6f06adc15) | glyph +0xa105940 (window.rs:5663), SVG +0xa1182f8 |
| 7 | SubpixelSprite (glyphs) | +0x9f02580 | (0x9f02580, 0x9f02b40, 0x46e3c69f1c73e65a) | glyph +0xa105940 |
| 8 | PolychromeSprite | +0x9f03100 | (0x9f03100, 0x9f036c0, 0x68af860cc66bad8a) | paint_image, emoji +0xa105708, GPU texture +0xa0bde20, surface painter +0xa0df400 |
| 0/1 | Surface (the whole Primitive is passed) | +0x9f01f80 | (0x9f01f80, 0x9f02580, 0x16d73399a5dfae20) | scene replay +0x9f825a4 (scene.rs:233), HDR still +0xa00beb0, surface painter +0xa0df400 |

The same 0x100-byte entry also carries control entries in the frame's command list (frame+0x658 Vec, frame+0x668 len): 0xd clip push (+0x9fc5e6c), 0xe (+0xa00b8f4), 0xf effect begin (+0x9fc44f8), 0x10 effect end (+0x9fc39c0). +0x9f996bc never sees those. [V]

**Colour slots per kind, as offsets into the payload** (add 8 inside the `Primitive` that +0x9f996bc gets). Hsla = 4 f32 h, s, l, a; desaturate = write `s = 0.0`. [V: read from the stores just before each insert call]
- **Quad** (0xa0 bytes; paint_quad +0xa101b14..+0xa101bec): order u32 +0, border_style u32 +4, bounds +0x08, content_mask +0x18, Background +0x28 (tag u32 +0x28, colour space u32 +0x2c, solid Hsla +0x30 → **s +0x34**, gradient angle +0x40, stop 0 Hsla +0x44 → **s +0x48**, stop 0 % +0x54, stop 1 Hsla +0x58 → **s +0x5c**, stop 1 % +0x68, pad +0x6c), border_color Hsla +0x70 → **s +0x74**, corner_radii +0x80, border_widths +0x90. Same as upstream `Quad`/`Background`.
- **Shadow** (0x70; +0xa10cf00, +0xa10db50): order +0, blur +4, bounds +0x08, corner_radii +0x18, content_mask +0x28, colour Hsla +0x38 → **s +0x3c**, shape bounds +0x48, shape radii +0x58, inset +0x68.
- **Underline** (0x40; +0xa10dd10): order +0, pad +4, bounds +0x08, content_mask +0x18, colour Hsla +0x28 → **s +0x2c**, thickness +0x38, wavy +0x3c.
- **MonochromeSprite / SubpixelSprite** (0x70; glyph +0xa105cb0..+0xa105d38): order/animation +0, tile +0x08 (0x20), bounds +0x28, content_mask +0x38, colour Hsla +0x48 → **s +0x4c**, transformation (2×2 + translation) +0x58.
- **PolychromeSprite** (0x60): no colour; **grayscale u32 +0x28 = 1**.
- **Path**: `paint_path` +0x9b15a98 is `(window, &Arc<path>, &Background)`; the Background (0x48 bytes, layout as in Quad from +0x28: solid s at +0xc, stops' s at +0x20 and +0x34) is passed by reference, so desaturate it at that function's entry. Where it lands inside the 0x90-byte PaintedPath built by +0x9fce828 is not read yet [G]. The other two Path callers (+0x49eda24, +0x9b15ba0) not read.
- **Surface**: no colour, no flag (Q3).

### Q4b. Phoenix's own render effects (a real CSS-filter scope)
- Phoenix has a CSS-like effect group: content painted between **begin-effect +0x9fc44f8** `(0x9fc44f8, 0x9fc4e2c, 0x272c420312bd9332)` `(x0 = frame = window+0xdf8, x1 = &descriptor, 0xb8 bytes, boxed)` and **end-effect +0x9fc39c0** `(0x9fc39c0, 0x9fc44f8, 0xf0f7cec691d56b2c)` `(x0 = frame)` is recorded (all kinds, Surface too: its monomorph also branches to +0x9f85580) and composited through the `effect_fragment` pass, whose `EffectParams` has `bounds, content_mask, rect, radii, uv, color_filter, flags, mask_geometry, mask_offsets, mask_alphas`. [V for the push/pop and the reflection; [G] that recorded Surfaces are drawn into the effect texture, though the HDR devtools strings "translucent or fading, under an effect or backdrop blur" point that way]
- The devtools storybook +0x8d968fc ("filter: blur(), grayscale()", "grayscale(100%)") shows leyline boxes have a **grayscale flag**: it sets byte `+0x2b3` of the box's lazily made extra style (box `+0xa8` → make-mut +0x8e7fbcc; allocation +0x10 = data, so the flag is allocation `+0x2c3`), next to blur (style `+0x70`, Some(f32)) and backdrop blur (`+0x78`). Leyline's "has an effect" test +0x9177a90 reads allocation `+0x2c3` and `+0x2c2`. [V] So a media box built by leyline could be grayed at **build** time with Discord's own flag (the closest thing to Vencord's CSS); hover would then need a rebuild. Who reads the flag when painting is not found yet.
- Leyline's effect painter +0x8acdec4 `(0x8acdec4, 0x8ace334, 0x2899161281e5fb9e)` `(window, &bounds, &effect, &children)`. Its only caller +0x8ab5eb8 `(0x8ab5eb8, 0x8ab6238, 0xe3049da2c8b9aeb8)` (from +0x8aae504) builds a **7-stop gradient mask** (+0x9f8e74c with `w1 = 7`, then +0x9f9c470): it is a scroller edge fade, **not** a per-box effect, so it is no element-scope hook for media. The same `effect` struct type is what `LayoutImage` hands to +0x93fea3c (above); +0x93fea3c copies `effect+0x78`/`+0x7c` straight to descriptor `+0xa8`/`+0xac` (+0x93fedd0), opacity × element opacity to `+0xa0`, blur × scale to `+0xa4`. [V] Fields: effect `+0x70` opacity, `+0x74` blur, `+0x78` and `+0x7c` two factors that are 1.0 when off (no effect unless one ≠ 1.0), `+0x80` a second blur, `+0x84` a flag; descriptor `+0xa0` opacity, `+0xa4` blur × scale, `+0xa8`/`+0xac` those two factors. **The two factors are the colour filter [G: saturation and brightness-like; grayscale(100%) = saturation 0]. Confirm with lldb before using:** open the devtools render-effects story, `b` +0x9fc44f8, read `[x1+0xa8]`, `[x1+0xac]` for the "grayscale(100%)" sample.

### Q5. Hover and repaint
- Phoenix caches views: `paint_view` +0xa118e98 `(0xa118e98, 0xa119c68, 0x622ccff771928ff7)` (1107 callers: every `ViewElement`) looks a cached view up (window+0x1a80 map) [V]. Replay: `Window::reuse_paint` +0xa10b644 `(0xa10b644, 0xa10bc4c, 0xb2900f57758eb0a0)` (window.rs:4797–4827) is the only caller of the scene replay +0x9f825a4 (scene.rs:233) [V]; that paint_view's cached arm reaches +0xa10b644 (its callers are +0xa0b472c, +0xa0d947c, +0xa0daac8) and that replay copies the other primitive kinds unchanged, as upstream's `Scene::replay` clones them, is [G]. If so, a cached view keeps whatever a paint-time hook wrote the last time it really painted.
- So a paint-time gray decision is only re-made when that view paints again. Upstream GPUI repaints a view on hover only when an element in it has a hover style (its mouse-move listener notifies `current_view` when `is_hovered` flips); Phoenix's Interactivity code reads `current_view` (window+0x2ca8) at +0x9fafba4..+0x9fb2744, and has `discord_hover_recheck` +0x9f7bb3c. [V upstream; [G] same in Phoenix, and whether a chat media tile has a hover style]
- **Nested cached views:** if a media tile or a voice player is its own cached view under the row, `redraw_soon(row)` (which notifies the row entity) may not repaint it [G]. Remedy: at the paint-time hook, record the top of `rendered_entity_stack` (the innermost view painting it) with the rect, and notify that entity on enter/leave instead of (or as well as) the row.
- **Recommendation: Vinny drives the repaint itself.** Keep, per frame, the rects (window Pixels) of gray media painted for deleted messages, with their message id; on each mouse event (after `dispatch_event` +0xa107480 has stored window+0x4048) or once per frame, when the mouse enters or leaves one of those rects, call `message_row::redraw_soon(message)` (it notifies the row's entity). The next paint then re-decides gray/colour. This doesn't depend on Discord's hover styles or on caching.

### Q6. Knowing which message is painting
- Painting is not inside the row draw (+0x54f94ec is render). But every view's paint goes through `paint_view` +0xa118e98, which **pushes the view's entity id onto `rendered_entity_stack` = Vec at window+0x2c98 {cap +0x2c98, ptr +0x2ca0, len +0x2ca8}, 8 bytes each: `stp w28, w27` = {`w0` (version) low, `w1` (slot index) high}** (+0xa118f70; `w1` indexes the slot table and the slot's u32 is compared with `w0` at +0xa118f04, as in Port UI; `x7` = window), and pops it after. [V] So at any paint-time hook (`paint_image`, the inserts, +0x9f996bc), scan window+0x2ca0[0..len]: if one entry equals a deleted message's row entity (the `(App, entity id)` that `message_row.rs` already keeps in `ROWS` from the row draw's `[x2+8]`), the primitive belongs to that message. A row with the message body `Lowered` (§ Elements) also goes through `paint_view` when its entity id at `+0x388` is set.
- Element level (which attachment): the media's bounds at that call (paint_image `x1`, sprite `+0x30`). For a whole element (voice message, file card) made of quads, paths and glyphs, per-primitive bounds are too small for a hover test: record the element's bounds when its own view/box paints (a voice message player or audio player is its own view: `ViewElement<…audio_player::AudioPlayer>` in the type names, so its entity id is on the same stack with its own `paint_view` call, whose bounds are its argument) [G for the voice-message player being a separate view].
- **Caveat:** a replayed (cached) row runs no paint hook at all (Q5), so the stack test only happens when the row really paints; that is fine with the redraw rule above, which forces a real paint whenever gray/colour must change.

### Open items (for lldb, by the integrator)
1. Which paint way chat images and GIFs take (`paint_image` from gpui `Img` or the +0x93fdd74 cluster; or a media layer): `b` +0xa105d68 and +0x9f03100 while a channel with an image/GIF is on screen.
2. Video frame source kind (`[x2+0x1c]` at +0xa0df400) for a chat video, and whether a media layer is used for it.
3. The two colour-filter factors in the effect descriptor (Q4b), and whether Surfaces inside an effect are filtered.
4. The Path colour's offset inside PaintedPath (only matters if hooking at +0x9f996bc instead of `paint_path`'s entry).
5. That the row's `rendered_entity_stack` entry equals `ROWS`' entity id (same u64: version low, index high).
6. Whether chat image/GIF attachments are `LayoutImage` (`b` +0x9849f5c), and whether a media tile or voice player is its own cached view (nested-view remedy in Q5).

### Hook mechanics [V, crates/hook/src/inline.rs]
`around` and `probe` both save x0–x8 and q0–q7 at `sp+0x10`/`sp+0x60`, pass `x1 = sp+0x10` to the callback, then **reload the registers from that save area** before running the original. So a `before`/`probe` callback can change an argument (e.g. `w6` of `paint_image`, or write through `x0` of +0x9849f5c) by writing `regs[n]` (cast the `*const [u64; 9]` to `*mut`). All the hooks named here take their arguments in registers only. `chain` is not needed.

### Known difference from Vencord
The hover test is geometric (mouse inside the media rect), so a tile under an open popout or context menu turns to colour when the mouse is over the menu at that spot; Vencord's `:hover` would not. [G, by design]

## Elements
(agent 2, 2026-12-19. Static reading of stable 2.0.101652, plus the coordinator's live lldb result in "Live check of the paint path". I ran no lldb myself. Offsets are from vmaddr 0x100000000. Guards are `vinny-locate --hash` over the whole function, as `(start, end, fnv)`. Tags: [V] read in code, [L] seen with lldb, [G] a guess.)

**Not proven yet. Check these with lldb before building on them:**
1. That the global element id of a chat image's div holds `Name("…media-{msg}-{att}…")`. The code that builds the Name from the box key is [V]; the key's contents are [G]. Check 0 below.
2. That media entry `+0x2b8` is the attachment's own id [G].
3. That embeds pass the message id as `x0` [G].
4. Whether leyline's box `grayscale` flag renders children gray [G].
5. Quads and glyphs (file card, voice player) need their own gray. Nothing in this section does that yet.
6. For the video tile, file card and voice player, the coordinator asked for the paint path. What is here: their box ids and builders [V], and what finally paints them [G]. The live check only saw image attachments and avatars.
7. Animated GIFs: when only the tile repaints, does paint still go through `+0xa03485c` with `x1` set, or through a replay hole? This needs lldb (check 4).
8. Voice messages: `VoiceMessageView` is its own entity, so notifying the row entity may not repaint it when the hover changes [G].

### Answer first: where to know "this paint is media of deleted message X"
The coordinator checked this live: chat images and avatars both reach `paint_image` from gpui-pre's **img fill paint `+0xa0ac858`** `(0xa0ac858, 0xa0ad0e8, 0x6b04d06a6eb0dd6f)` (`img.rs:503`, `div.rs:4313`), at lr `+0xa0ace80`. They do not go through mana's `ImageElement`. Read together with the code:

1. **Image vs avatar: [V + L].** On the way to the paint, both pass through gpui-pre's `with_element_state` wrapper **`+0xa03485c (x0 = window, x1 = Option<&GlobalElementId>, x2 = closure)`** `(0xa03485c, 0xa034c9c, 0x56eff458baf92743)`.
   - `cbz x1` at `+0xa03487c` picks the branch.
   - Chat images come back at `+0xa034964`, so the div **has a global element id** (`x1 != 0`; state lookup `+0xa10d090` `(0xa10d090, 0xa10d644, 0xfab396aadd1adea6)`).
   - Avatars come back at `+0xa034a54`. That is the `x1 == 0` branch: `+0xa034a34` stores tag 0xfe (no id), then `bl +0xa0a0220` at `+0xa034a50` [V + L].
2. **Whether the image div's id contains the box id `media-{msg}-{att}`: [G]. The hook below stands or falls on lldb check 0.**
   - What is read: the recursive lowering `+0x9299640` `(0x9299640, 0x929f204, 0xe24538e333f5cf57)` keeps its `x3`/`x4` key at `sp+0xf8`. It calls itself for children with the **same** key (`ldp x3, x4, [sp,#0xf8]` at `+0x929d228` → `bl +0x9299640` at `+0x929d234`).
   - So that key is shared down the tree (a root or row prefix), not a per-box id [V].
   - The steps below show where a key becomes a Name. Which id finally reaches `+0xa03485c` was not traced [G].
   - The lowering `+0x927b4c0` `(0x927b4c0, 0x9280600, 0xbfea8c715e59484c)` (`leyline/src/gpui_backend.rs`; called from `+0x9299640` at `+0x929daf8`) gets the box key as `x5` (`{_, ptr, len}`; kept at `sp+0x220`).
   - At `+0x927c48c..+0x927c4b8` it builds `ElementId::Name(SharedString::from(key))` (`+0xa149cac`, tag 2). This only happens when `[x9+0x2b0] != 0` and `[+0x2f0] == 1`, and the Name goes to `+0x928fc18` `(0x928fc18, 0x928fd7c, 0xb5a7ad870a7d4d8d)`, which was not read.
   - It passes the key as `x3`/`x4` to the div builder `+0xe0091f4` `(0xe0091f4, 0xe011e00, 0x7e72abb3868c62d0)` (call at `+0x927f594`). That builder makes a SharedString from a copy of the key at `+0xe00b7e8`, only when `[sp+0x2d4] != -1`, into a local.
   - Derived ids are formatted from the same key: `{}/blur`, `{}/group-zoom-kept`, `{}/part/{}`.
3. **GlobalElementId at `+0xa10d090`: [V for the reads, G for the meaning].**
   - `x1` points at `{Arc ptr, word, word}`: `[x1]` is an Arc (strong count at +0, bumped with `ldadd`), `[x1+8]`, and `[x1+0x10]` (added to the TypeId hash).
   - Best reading: `Arc<[ElementId]>` (ptr, len) plus a hash. Entries are 0x28 bytes from Arc `+0x10`; tag byte at +0, Name's SharedString at +8.
4. **The image's grayscale flag: [V].** `paint_image`'s `w6` = `ldrb [[closure+0x38]]` (`+0xa0acc48`, `+0xa0ace60`), the div's image-fill setting. paint_image `+0xa105d68` `(0xa105d68, 0xa1068f8, 0xdc346935b66ab0cf)` copies it straight into the sprite (`strb w21,[sp,#0xd4]` at `+0xa105f94`) and reads no window state for it.

**Recommended hook (paint time, per item, hover-safe):**
- **On entry to `+0xa03485c`** (gpui-pre's own; the chain below it, `+0xa0a0220` `(0xa0a0220, 0xa0a055c, 0x68c97cd1b1fc5b86)` → … → `+0xa0ac858`, is [L] from the coordinator): if `x1 != 0`, walk the GlobalElementId. If a `Name` entry starts with `media-{id}-` (or `media-container-`, `file-card-`, `audio-`) and `{id}` is a deleted message's id, set a thread-local "gray scope" until it returns. The ids are snowflakes only, so this is D15-safe.
  - The name and text are leyline boxes outside the `media-…` box, so they stay red.
  - Avatars have no id at all.
- **In `paint_image` `+0xa105d68`:** if the scope is set and the mouse is outside `x1` (the image's bounds), force `w6 = 1`. Hovering then gives colour per item, using each image's own bounds.
- **Video and GIF frames:** surfaces have a `grayscale` field (DiscordSurface, strings `0x128c2880`/`0x128c5a77`). GIF frames are `paint_image` calls (agent 1). Both inside the same scope [G].
- **Quads and glyphs:** the file card and the voice player are quads, glyphs and icon sprites. They need the same scope applied in agent 1's primitive inserts [G].
- **Rows that don't repaint:** idle rows don't repaint (coordinator [L]). When the hover target changes, notify the row entity (`message_row.rs` `ROWS` → `notify_entity`).

**Build-time alternative:** the leyline box id setter `+0x85c4324 (x0 = box handle, x1 = &String id) -> box handle` `(0x85c4324, 0x85c441c, 0x52ffd8a481b0f528)` sees `media-{msg}-{att}` when the box is made [V]. It stores the id at box data `+0x178`, after `+0x8f3bb7c`/`+0x8db7c38`. There the box could get leyline's own `grayscale(100%)` filter (below). Hover would need a rebuild, and no per-box hover query was found.

### The row body element: Lowered [V]
- On this build a message's body is **one** gpui element, `discord_desktop_message_row::chat::row_body::Lowered`:
  - type name at `+0xe70d17e`, len 0x34;
  - built by `+0x560f028` `(0x560f028, 0x560f0b8, 0x8d5bb25cd15d84b6)`, which has one caller, `+0x55fb4b0` `(0x55fb4b0, 0x560abfc, 0x514d63327d9b5f87)` (the body builder);
  - put in the arena by `+0x5612d64` `(0x5612d64, 0x5612f28, 0x4d16e455ca9f9d17)` (0x3a8 bytes).
- Everything inside it (avatar, name, text, accessories, media) is a tree of leyline boxes. Lowering turns them into gpui divs, as above.
- The 687742 message box `+0x3d3f7cc` is not used on this build.
- Vtable **`0x18a3e600`** (`Drawable<Lowered>`: drop `+0x561d7b8`, size 0x420, align 8):

| slot | fn | calls | what (panic line proves it) | guard |
|---|---|---|---|---|
| +0x20 | `+0x5648cd0` | `+0x563f4b4` → `+0x560f1e4` | request_layout | `(0x5648cd0, 0x5648cd4, 0xf05e1071703c4ddd)`, `(0x563f4b4, 0x563f6e4, 0x25008795af32573e)`, `(0x560f1e4, 0x560f358, 0x382f25d384935c38)` |
| +0x28 | `+0x5648d44` | `+0x563f928` → `+0x560f454` | prepaint (`element.rs:538`) | `(0x5648d44, 0x5648d48, 0xf446f971711abfc8)`, `(0x563f928, 0x563fbcc, 0xd328a86b97b46710)`, `(0x560f454, 0x560f5ac, 0xbfaab44364cbabb4)` |
| +0x30 | `+0x5648cd4` | `+0x563f6e4` → `+0x560f358` | paint (`element.rs:580`) | `(0x5648cd4, 0x5648d44, 0x5c88cb30ec3c20ba)`, `(0x563f6e4, 0x563f928, 0xf669fccea684ee76)`, `(0x560f358, 0x560f454, 0x90ddb3639e4d1a74)` |
| +0x38 | `+0x5648ccc` | `+0x563f1e4` | layout as root (`element.rs:630`) | `(0x5648ccc, 0x5648cd0, 0xb18d8487b16d494e)`, `(0x563f1e4, 0x563f4b4, 0x0019ed03015c0f7d)` |

- `Lowered::paint` `+0x560f358` reads a **u32 at `+0x388`**:
  - nonzero: `paint_view` `+0xa118e98` `(0xa118e98, 0xa119c68, 0x622ccff771928ff7)`;
  - zero: `paint_component` `+0xa11b004` `(0xa11b004, 0xa11b180, 0xfa50cb1353cd4f62)`.
- **That u32 is always 0.** The constructor stores `wzr` at `sp+0x390`, which is struct `+0x388` because the struct starts at `sp+0x8`, with the name ptr/len at `+0x378`/`+0x380`. No non-stack writer of `#0x388` (64-bit `str`/`stp` or 32-bit `str w`/`stp w`) exists in `0x55f0000..0x5660000`.
  - So Lowered paints through `paint_component` and pushes no View id. That retracts my earlier claim that this element pushes one.
  - Caching sits on the **row view** (row renderer `+0x56416e8`, Port Rows). A row not notified is replayed, and none of its paint code runs.
- **Q2 answer:** all media paints *inside* Lowered's paint [V]. Image attachments are lowered to generic gpui-pre divs with an image fill (`+0xa004ba4` → `+0xa03485c` → … → `+0xa0ac858`) [L, coordinator]. That other kinds use no media-specific element type is [G].
  - mana-gpui's `ImageElement` is a second image path [V]: paint `+0x9849f5c` `(0x9849f5c, 0x984a7c0, 0xd119a8b89c55f242)` (`layout_image.rs:1624`) → `+0x93fea3c` `(0x93fea3c, 0x93fef80, 0x2ee41b048a56098a)` → `paint_image` with `w6 = ImageElement+0x2b0` (`+0x984a5f4`, `+0x93fead8`). It is a candidate for the kinds the live check didn't cover. The coordinator saw profile images reach paint_image via `+0x9794598`.

### gpui-pre element id stack [V]
- `window+0x39d0` is a SmallVec<[ElementId; 32]> of 0x28-byte entries. Its len/cap is at `+0x3ed0` (once spilled: heap ptr `+0x39d0`, len `+0x39d8`).
- Push `+0xa0f0c70` `(0xa0f0c70, 0xa0f0e5c, 0x3bea9b175baf9636)`. Pop `+0xa0f0be8` `(0xa0f0be8, 0xa0f0c70, 0x4fb9b853ef7edd50)` (0xff when empty).
- Tags: 0 = View(entity u32 pair), 2 = Name(SharedString at +8).
- The leyline div builder pushes onto it (`+0xe00c68c`, e.g. `{}/group-zoom-kept`). For a paint-time check, the GlobalElementId passed to `+0xa03485c` is the cleaner source.

### Attachment tiles: the id chain [V]
1. Registry table `0x18a02fd0` (chat `lib.rs` `+0x5121888`). Entries `0x18a03018 → +0x52a6a5c` (row_attachments.rs:124) `(0x52a6a5c, 0x52a6b30, 0x94067b7f9e0cf03e)` and `0x18a03010 → +0x52a6d2c` `(0x52a6d2c, 0x52a6dc0, 0x3e5bbf022e594b08)`.
   - Both get `x0` = message data and pass **`[x0+0x1e8]`** (message id, Port Rows) to `+0x57464dc` (at `+0x52a6aec`).
2. `+0x57464dc (x0 = msg id, x1 = &props 0xa8)` `(0x57464dc, 0x574661c, 0x1164e153dbce5792)` stores it at component `+0xa8`. Vtable `0x18a48b30`: drop `+0x573b04c`, size 0xb0.
3. Methods `+0x57513a8` `(0x57513a8, 0x57513ec, 0xebbe024616ac32ba)` (slot `0x18a48b78`) and `+0x5751400` `(0x5751400, 0x5751450, 0x2244e8d5c30be19b)` (slot `0x18a48b80`) call `+0x5746130` `(0x5746130, 0x5746464, 0xacb7e2b97373e562)`.
4. That calls the mosaic builder **`+0x574535c (x0 = msg id, x1 = props, x2 = ctx)`** `(0x574535c, 0x5745a64, 0x14841ce6fc3a3862)`.
   - It formats **`media-container-{msg}-{entry+0x2b8}`** (`0x13822a61`).
   - It calls the tile builder with `x1 = [entry+0x2b8]`.
   - Non-visual entries go to `+0x571f994`.
5. Tile **`+0x5745c70`** `(0x5745c70, 0x5746130, 0x40bc4edbb1779676)` names its box **`media-{msg}-{x1}`** with `0x137e175b` = `\x06media-\xc0\x01-\xc0\x00` (set via `+0x85c4324` at `+0x5745ef4`).
6. `media-tile-{}-{}` (`0xe7138c0`) only goes to `+0x571f750` `(0x571f750, 0x571f888, 0x873c0d01a8ea7426)`, a keyed-hash scope that returns `x0` unchanged. It is not a box id.
7. Second caller of the tile builder: `+0x57211d8` `(0x57211d8, 0x572136c, 0x927d0d91ca0bd6dc)` ← `+0x5735190` `(0x5735190, 0x5735228, 0xef8cad72fb9d9857)`.

- The entries come from the preparer `+0x6feae28` `(0x6feae28, 0x6fed918, 0x6ac1d134bea35888)`, through the media builder `+0xc6fb0e0` `(0xc6fb0e0, 0xc6fd298, 0x787700f3087ae3f2)` at `+0x6febabc`.
  - Entries are 0x2d8 bytes: kind `+0x2d2` (3; 5 = sticker [L, FakeNitro]), flag `+0x2ce`, key `+0x2b8`.
- **Key = attachment id: [G].** It is compared with the first word of 0x238-byte items in props `+0x80`.

### Per media kind
| kind | builder (box ids) | reached from | message id as x0? | painted by |
|---|---|---|---|---|
| uploaded image / GIF | tile `+0x5745c70` (`media-{msg}-{att}`, `media-{}-{}-box`, `media-image-{}-{}`, `mosaic-item`, `spoiler`); container in `+0x574535c` | chain above | **yes [V]** | gpui-pre img fill `+0xa0ac858` → `paint_image` [L, coordinator, still images]; GIFs [G] |
| gallery (attachment thunks) | `+0x574c0c0` `(0x574c0c0, 0x574c624, 0xedb0901393059c59)` (`media-{x0}-{x1}`, `media-caption`) → `+0x5747c70` `(0x5747c70, 0x574b4c8, 0xd02266deb9183bdf)` | `+0x52a6d24` → `+0x5746658` `(0x5746658, 0x5746720, 0x657315ba3fb773e6)`; `+0x52a6d28` → `+0x574b5dc` `(0x574b5dc, 0x574b890, 0x2d71aa8475896dc4)` | [G] | probably the same [G] |
| embeds (link preview, gallery, Tenor) | `+0x5692ab8` `(0x5692ab8, 0x5692fe4, 0x02fce39f42e5a3aa)` (`embed-frame`) → `+0x5692fe4` `(0x5692fe4, 0x5693178, 0xea33ca6d505328ad)` → `+0x5690d9c` `(0x5690d9c, 0x5692ab8, 0xb010d927c8e876ae)` (`embed-image`, `embed-gallery`, `embed-audio`, `embed-placeholder-media`) → `+0x5690560` `(0x5690560, 0x5690898, 0xb9227caf058517c4)` → `+0x574661c` `(0x574661c, 0x5746658, 0xc6705cc9da8db97e)` → `+0x574c0c0` | `+0x567764c` `(0x567764c, 0x5677814, 0x4dc0c7d8dc5ff462)` (embeds crate) | `x0 = [x3+0x18]`, `x1 = [item+0x2d8]` (`+0x569059c`/`+0x56905b0`): **[G]** | probably the img fill [G]; gifv/video via `embed-player` |
| video | `video`, `embed-player`, `hidden-player` in the tile; `chat-video` `+0x553d478` `(0x553d478, 0x553e384, 0x69779d5c914a7a2d)` | `+0x5587260` `(0x5587260, 0x55875b0, 0x09e7119854e25490)`, `+0x5588440` `(0x5588440, 0x55885d4, 0xbf40c7849ac472a7)` | inside the tile [V ids; G child] | `elements/video.rs` `+0x9f7981c` `(0x9f7981c, 0x9f79bc0, 0x08db99a66435c9c8)`, surfaces with `grayscale` |
| voice message / audio | `audio-{}` `+0x574c73c` `(0x574c73c, 0x574c920, 0x462446dfd6ead2ab)`, `+0x574d14c` `(0x574d14c, 0x574d418, 0xed586c9c68947044)`; `voice-message-{}.ogg` in `+0x50ee52c` `(0x50ee52c, 0x50f02ec, 0x83be43e22a6308bc)`, `+0x514b248` `(0x514b248, 0x514fcb0, 0xc846f624179f8d3b)`; `VoiceMessageView` is its own view | `+0x571f994` `(0x571f994, 0x57200f4, 0xadffac4f6e97e9a6)` ← `+0x574535c` | yes [V] (the view is separate) | quads, glyphs, waveform [G] |
| file card | `+0x574d608` `(0x574d608, 0x574d90c, 0x524fe67c2ef3d979)` → `+0x573da24` `(0x573da24, 0x573e1e4, 0x35ac8075c93305d6)` (`file-card-{}-{}`) | `+0x571f994` | yes [V] | quads, glyphs, icon |
| spoilered file/audio/text | `file-spoiler`, `audio-spoiler`, `text-preview-spoiler` in `+0x571f994` | | yes | |
| sticker | `+0x564964c` `(0x564964c, 0x56496e4, 0x4eb6e8a54d11f1c6)`, `+0x5644208` `(0x5644208, 0x5644bfc, 0x0d98e0205d96e78f)` [L, FakeNitro] | row renderer `+0x56416e8` `(0x56416e8, 0x5643ba8, 0xf9f91ff01cf116a9)` | **no `media-` id**: built in the row renderer. The `sticker-{}` template `0x137e1750` (rerun with the fixed `refs`) is used only by the sticker picker `+0x28591ac` (expressions crate, with `sticker-image-{}-{}`, `lottie-{}-{}`), not by chat [V] | image / lottie |
| custom emoji in text | `rich.rs` `+0x8ec4100` `(0x8ec4100, 0x8ed17b4, 0x87cf02d7b4690aca)` (`{}/part/{}/{}`, `{}/icon/{}`, `image{}`). `emoji-image-{}` `0x137e1770` is used only by `+0x2860314` (`emoji_uploads_shared.rs`, guild emoji settings), not by chat [V] | inside the text box | no | emoji sprite `+0xa105708` `(0xa105708, 0xa105940, 0xbf35ef073863e9af)` or `paint_image` |
| timeline (search/inbox) | `+0x6b44d2c` `(0x6b44d2c, 0x6b4674c, 0x93b415c99bf3a5db)` (`media-tile-0..9`, `spoiler-cover`, `gifv-{}`) | `+0x6aa81f8`, `+0x6b4aba8` | out of scope | |

- **Stickers and inline emoji** have no `media-{msg}` id. To gray them (Vencord grays both), use a Name in their global id: the sticker box id, or the text box's `{}/icon/{}` parts. Both sit under the row body, whose message is known when the row is built (Port Rows `+0x54f94ec`, `row+0x88`) [G].

### Q3: name, text and emoji share the one Lowered paint [V]
- The name, the text, inline emoji and the media are all leyline boxes inside one Lowered.
- Only boxes with a `media-…` key are in the gray scope, so the name and text stay red.
- Inline emoji need their own rule (above).

### Leyline's grayscale filter [V, rendering G]
- **Writer:** leyline's story `+0x8d968fc` `(0x8d968fc, 0x8d976e0, 0x6510e1c47c8bca2b)` labels it "filter: blur(), grayscale()" / "grayscale(100%)". It sets it like this (`+0x8d96ef8..+0x8d96f1c`):
  - `d = +0x8eea2f8(&box)` `(0x8eea2f8, 0x8eea3c4, 0x4985d6b8128aa00d)`;
  - if `[d+0xa8] == 0`, then `[d+0xa8] = +0x8fb9efc()` `(0x8fb9efc, 0x8fba080, 0x1530148e166d2ac4)`;
  - `p = +0x8e7fbcc(d+0xa8)` `(0x8e7fbcc, 0x8e7fce0, 0xad4f892fc1d5c410)` (Rc make_mut, 0x2e0 bytes);
  - `strb 1, [p+0x2b3]`.
- **Lowering:** `+0x927b4c0` reads Rc `+0x2c3` (= `p+0x2b3`) at `+0x927bbcc`, next to the blur (`+0x100`/`+0x104`). It stores the flag in the lowered element at `+0x773` (`+0x927f060`).
- **Div builder:** `+0xe0091f4` reads `+0x773` (`+0xe0096d4`), takes the filter path at `+0xe00b9c0`, and forces saturation to **0** at `+0xe00d4e8` (stored at `sp+0x1288`, filter field `+0x88`).
- **Spoilers (Q4):**
  - The tile has a `spoiler` box, and timeline uses `spoiler-cover`.
  - The blur comes from the same rare style (`{}/blur`, "blur(4px)/blur(16px)").
  - Text spoilers: `mana_gpui::spoiler_box` (`+0x956a738` `(0x956a738, 0x956a858, 0x8465951e3842c5ee)`, `+0x956a928` `(0x956a928, 0x956ab30, 0x8e0e7a6a5889e406)`, `+0x956ab30` `(0x956ab30, 0x956ad34, 0xb7754aa9cebc39e1)`) [V by name].
  - The SPOILER pill is a child box of the cover [G].
  - The cover sits inside `media-{msg}-{att}`, so a deleted spoilered image stays blurred and gray until it is revealed.

### Q5: the remove button and the PATCH list [V]
- **The button:** `discord-desktop-base` `features_ui/mosaic_hover_buttons.rs` `+0x8ac7a04` `(0x8ac7a04, 0x8ac9130, 0x777ecd10a9057bbd)`.
  - It builds "Modify Attachment", "Remove Message Attachment" (`REMOVE_MESSAGE_ATTACHMENT`), the "Delete" tooltip (`REMOVE_ATTACHMENT_TOOLTIP_TEXT`) and the icon (`icons.rs:1494`).
  - Called from closures `+0x8ae2360` `(0x8ae2360, 0x8ae242c, 0x2b7133cae476f5bf)`, `+0x8ae3dc0` `(0x8ae3dc0, 0x8ae3e68, 0xefb7c832a70120f4)`, `+0x8ae534c` `(0x8ae534c, 0x8ae53f4, 0x52b54af05aa39639)`, `+0x8ae611c` `(0x8ae611c, 0x8ae61e8, 0xc6d53a4c93c5acc0)`, `+0x8ae75b4` `(0x8ae75b4, 0x8ae765c, 0x763e59cf7dc406d8)`, `+0x8ae8980` `(0x8ae8980, 0x8ae8a28, 0x3dec08190dfad11e)` (vtables `0x18ca57a8..0x18ca8620`).
  - The chat side's `mosaic-hover-{}-{}` box: `+0x51f4340` `(0x51f4340, 0x51f48c8, 0xe993352dca0ebe33)` (slot `0x18a35ed8`).
  - **To hide it for a kept-deleted attachment:** skip or hide the `mosaic-hover-{msg}-{att}` box (id-setter hook), or don't call `+0x8ac7a04` for it [G that the args are (msg, att)].
  - The composer's `tile-remove` (`+0x26982e8` `(0x26982e8, 0x2698a00, 0xf9c574de111bc344)`, `+0x5060498` `(0x5060498, 0x5060c30, 0x5097102c65728374)`) is for pending uploads.
- **Confirm dialog:** `+0x545723c` `(0x545723c, 0x5457398, 0x8acac82fd723d367)` (`REMOVE_ATTACHMENT_TITLE/BODY/CONFIRM`), from the tail-call thunk `+0x54c8b34` / slot `0x18a27010`.
- **PATCH:** `confirm_remove_attachment` `+0x547d34c` `(0x547d34c, 0x547dc88, 0xcbfd6f905ac4e643)` (`accessories/attachments.rs:180`).
  1. It calls `+0xb0875a8` `(0xb0875a8, 0xb087920, 0x5c62e7555dd549a4)` (`ops/messages.rs:931`, under `cache_lock`).
  2. That function finds the message in the **cache** (`[arc+0x1f8]` = message `+0x1e8`) and **copies its whole attachment list** with `+0xb2ed098(ptr=[arc+0xb8], end=ptr+len*0x230)` `(0xb2ed098, 0xb2ed1e0, 0x86be325659a7bcd7)`.
  3. It drops the removed one and sends the PATCH (`messages.rs:918/948`, `http/endpoints.rs:754/757`).
  4. It applies the result through `+0xb087280` `(0xb087280, 0xb087494, 0xe522a46b2d855db5)` ("MESSAGE_UPDATE").
  - **So a deleted attachment kept in the cached message's `+0xa0` Vec would be sent back to Discord.** Keep kept-deleted attachments **out of the cache** and add them only on the render side.

### Q6: how MESSAGE_UPDATE replaces attachments [V]
- `MessageUpdate` has 20 serde fields (`channel_id, content, edited_timestamp, embeds, attachments, pinned, author, …`; strings `0x1360d34e`, `0x13612eb5`).
- It is applied by the state-core reducer **`+0xd39bb40`** `(0xd39bb40, 0xd39fc10, 0x23ae2371891bf275)` (`channel_map.rs:247`, `domains/pins.rs`). It has two paths: `+0xd39e450..+0xd39e490` and `+0xd39f0d8..+0xd39f154`.
- Steps:
  1. `if update+0xe0 != -1`, clone the new Vec (`+0xdc3929c` `(0xdc3929c, 0xdc39af4, 0x9f4d1359e40679ea)`);
  2. drop the old elements (`+0xdc41678` `(0xdc41678, 0xdc416f8, 0x82b415e6498654e5)`, 0x230 each);
  3. free the buffer (`+0x6c71f00` `(0x6c71f00, 0x6c71f0c, 0xd8ac8021d499627a)`);
  4. store at **message `+0xa0/+0xa8/+0xb0`**.
- So the list is taken whole when present and kept when the field is `-1` (absent) [V; G that -1 means "key absent" rather than null]. Embeds work the same way (update `+0xc8` → message `+0xb8`).
- For `logDeletedAttachments`: snapshot the old Vec (message `+0xa8`, len `+0xb0`) in Vinny's own MESSAGE_UPDATE handler, before `+0xd39bb40` drops it.

### lldb checks (print ids only, never content: D15)
0. **Most important:** break at `+0xa03485c` when `x1 != 0`, on a chat image (returns to `+0xa034964`).
   - Read `p=[x1]` and `n=[x1+8]`. For `i < n`, take `e = p+0x10+i*0x28`. If `[e] == 2`, read the SharedString at `e+8` (`{tag, ptr, len}`; for an `Arc<str>` the bytes start at `ptr+0x10`).
   - Print only strings that start with `media-`, `mosaic`, `file-card-`, `audio-`, `embed-`.
   - Do the same for an avatar, which must show `x1 == 0`.
1. `+0x85c4324`: `x1` → String; check that `media-{row msg id}-…` appears for an image, GIF, video and file.
2. `+0x5745c70`: `x0` must equal `row+0x88` and `x1` an attachment id.
3. `+0x5690560`: `[x3+0x18]` must be the message id (embeds).
4. GIF: with an animated GIF attachment on screen and nothing else moving, count hits of `+0xa03485c` (`x1 != 0`) against `paint_image` hits. If `paint_image` fires without the wrapper, frames come from a replay hole and the scope needs another anchor.

## Build-time gray (agent 3)
(agent 3, 2026-12-19, static reading of stable 2.0.101652 only: **nothing here was seen live**. Offsets from vmaddr 0x100000000. Tags: [V] read in code, [L] seen live, [G] guess.)

**Not done / not proven, first:** (1) there is **no CSS-like hover** for this flag in Phoenix: hover has to be a Vinny paint probe plus a Vinny-driven repaint (Q3); (2) nothing was seen live; (3) video Surfaces inside the gray group and the shader's desaturation are unproven; (4) stickers are not traced to a box, and custom emoji in text have no plan (Q5). Recipes at the end.

### Box handle and style layout [V]
- A leyline box handle is one pointer: an `Rc<El>` allocation (strong +0, weak +8, data +0x10). Every box function takes it in `x0` and returns it (possibly a different pointer: see make_mut).
- `+0x8eea2f8 (x0 = &mut handle) -> &mut El` `(0x8eea2f8, 0x8eea3c4, 0x4985d6b8128aa00d)`: Rc::make_mut. If the Rc isn't unique (strong 1 and weak 1) it clones the El (`+0x8f6eec4`, `+0x8ee9d2c`), drops one ref of the old one and **writes the new pointer back through x0**. `+0x8f3bb7c` is a bare `b +0x8eea2f8`.
- El fields: `+0x68` Rc<Style> (the KIT's setters: `+0x8688f00` makes it unique; colour = style `+0x88` tag 1, `+0x8c` Hsla); `+0x70` Option<Rc<0x220-byte part>> (`+0x8db7c38` makes it; box id String at its `+0x178`; the story writes blur Some(16.0) at its `+0x70`); **`+0xa8` Option<Rc<Rare>>** (Rare data 0x2e0 bytes).
- The grayscale flag is **Rare `+0x2b3`** (allocation `+0x2c3`). The devtools story `+0x8d968fc` sets it with: `el = +0x8eea2f8(&h)`; `if el[+0xa8] == 0 { el[+0xa8] = +0x8fb9efc() }` `(0x8fb9efc, 0x8fba080, 0x1530148e166d2ac4)` (el.rs:1410, a default Rare); `rare = +0x8e7fbcc(&mut el[+0xa8])` `(0x8e7fbcc, 0x8e7fce0, 0xad4f892fc1d5c410)` (el.rs:1433, make_mut); `strb 1, [rare+0x2b3]` (`+0x8d96ef8..+0x8d96f1c`).
- **Only the devtools story writes Rare `+0x2b3`.** All 531 call sites of `+0x8e7fbcc` were read 96 bytes past the call: `strb ..,#0x2b3` appears only at `+0x8d96f1c`. Neighbouring flags (`+0x2b0/1/4/5/7/9/a/b/c/d/f`) have many writers. So Discord has **no public "grayscale" setter**: Vinny must run the three calls itself (Q1). It also means the flag is not used in production; Q2 below is read in code, not inferred from Discord using it. [V]
- `+0x8fb9efc` takes no arguments (a thread-local pool of Rares, else a fresh one) and returns the Rc pointer. `+0x8e7fbcc (x0 = &mut Rc<Rare>)` reads `[x0]` without a None check, so the slot must already be Some (as the story does). [V]

### Q1. The build-time call (hook plan) [V unless tagged]
- **Hook: replace the box id setter `+0x85c4324`** `(0x85c4324, 0x85c441c, 0x52ffd8a481b0f528)` with a full wrapper (like `message_row::content`, via `vinny_hook::inline::install`), not a return probe: the gray sequence can **replace the box handle** (make_mut clones a shared Rc), so the wrapper must return the new handle.
  - Signature: `x0` = box handle (Rc<El> pointer, moved in), `x1` = `&mut String` id, **moved in and freed inside the setter** (`+0xc18d1dc` = String drop, called at `+0x85c435c` after copying the bytes into a SharedString with `+0xa149cac`). Returns the box handle in `x0`.
  - String layout `{cap, ptr @+8, len @+0x10}` (the setter does `ldp x0, x1, [x1, #8]`; the format function `+0x7c2388c` `(0x7c2388c, 0x7c23960, 0x45a01eca0a74275d)` returns 24 bytes through x8). **Parse the id on entry, before calling the original.**
  - The wrapper: read `ptr/len` → if it is a gray-able id (list below) and the attachment is deleted, `h = original(x0, x1)`, then run the sequence on `h`, return the (possibly new) `h`. Otherwise tail into the original. Cheap: one length check and a prefix compare per call.
  - The sequence (same as the story, on a slot holding `h`): `el = +0x8eea2f8(&mut slot)`; `if *(el+0xa8) == 0 { *(el+0xa8) = +0x8fb9efc() }`; `rare = +0x8e7fbcc(el+0xa8)`; `*(rare+0x2b3) = 1`; return `slot`. All four functions take/return in x0 only (C-unwind ABI as in the KIT).
- **Order:** the id is stored in El's `+0x70` part (`+0x8db7c38`, `+0x178`); the flag in El's `+0xa8` Rare. They don't interact, so gray before or after the id is the same. The setters the tile calls after the id (`+0x6a93cc0` another id variant, `+0x6b4482c`, `+0x869748c`, `+0x742ec24`) only write single fields through make_mut; nothing after the id replaces `El+0xa8`. [V, read their first instructions]
- **Who calls `+0x85c4324` (180 call sites):** tile `+0x5745c70` (at `+0x5745ef4`, `media-{}-{}`), gallery `+0x574c0c0` (`+0x574c1b4` `media-{}-{}`, `+0x574c488` `media-caption-{}-{}`), `+0x574b5dc` (`+0x574b6e8` `media-{}-{}`), file card `+0x573da24` (`+0x573dcc0` `file-card-{}-{}`), non-visual list `+0x571f994` (`file-spoiler-{}-{}`, `audio-spoiler-{}-{}`, `text-preview-spoiler-{}-{}`, **`non-visual-{}-{}`** at `+0x571ff40`), embeds `+0x5690d9c` (`embed-audio-{}-{}`, `embed-placeholder-media-{}-{}`, `embed-image-{}-{}`, `embed-footer-{}-{}`, one more at `+0x56916a8`) and `+0x5692ab8` (`embed-components-{}-{}`, `embed-frame-{}-{}`). Templates read from the adrp/add before each call. There are about 45 other id-setter monomorphs (other writers of El part `+0x178`), e.g. `+0x85c2fe8`, `+0x85c309c`, `+0x6a93cc0`; the audio player `+0x574c73c` (`audio-{}`) uses none of `+0x85c4324`.
- **Pooled Rares come back clean** [V]: a fresh Rare (`+0x8fb9efc`, 0x2f0-byte allocation) and a recycled one (el.rs:1449 `+0x8fbb3f8` `(0x8fbb3f8, 0x8fbb784, 0x7b325d0987726665)`: the same default stores at `+0x8fbb430..+0x8fbb4fc`) both zero allocation `+0x2bc..+0x2e3` (`stp q0, q0, [x12]` + `stur xzr, [x12, #0x1f]`, `x12` = alloc `+0x2bc`), which holds the flag (alloc `+0x2c3`). So the flag can't leak into an unrelated box through the pool. Boxes themselves: a new box comes from `box_pool.rs:278` `+0x8c25614` or a fresh 0x110-byte El with `+0xa8` = None (`+0x8ea9cec`).
- **Which ids to gray (exact match, so boxes aren't nested twice):**
  - `media-<digits>-<digits>`: the whole mosaic/gallery item (image, GIF, video, its spoiler cover and its hover buttons are children). Not `media-container-…`, `media-caption-…`, `media-image-…`.
  - `non-visual-<digits>-<digits>`: a per-item wrapper (every kind branch of `+0x571f994` (file card `+0x574d608`, voice `+0x574d14c`, audio `+0x574c73c`, text preview via `+0x5731f88`), spoiler-wrapped or not, ends with the item box in `x26` at `+0x571febc` (`+0x571fcd4`, `+0x571fe94`) [V]): `+0x571ff3c` names a new box (`+0x62d9264` = `+0x8ea9cec`, new box) and `+0x571ff58` adds the built item as its child (`+0x85c44e8`, KIT.child). The item is the file card, the audio/voice player or the text preview (spoilered or not). One box per non-visual attachment, so it is the right box for files and voice messages. Not `file-card-…`/`*-spoiler-…` (they are inside it).
- **Argument order (Q4):** both numbers are `u64` Display (`+0xdcc6a9c` for the first, `+0xddde504` for the second; decimal). The tile formats `[&x0, &x1]` = `[msg, att]` with `\x06media-\xc0\x01-\xc0\x00` (rustc 739adecd's template bytes: `\xc0` = a placeholder; the byte after it is 1 when literal text follows, 0 at the end; `shop-embed-\xc0\x01-\xc0\x01` shows it is not an argument index), so `media-{msg}-{att}` [V for the arguments, G for the encoding]. `non-visual-{}-{}`: first = `[x1+0x28]` of `+0x571f994`'s props (formatted like the message id), second = an id field of the item (formatted like the attachment id) [G: msg, att]. Recommended: parse `(a, b)`; gray if `a` is a kept-deleted message whose `gone` holds `b`; if not, also try `(b, a)` and log once if that ever matches. Snowflakes don't collide.
- **Embeds reach the same `media-{}-{}`:** the gallery `+0x574c0c0` is also called for embeds (`+0x5690560` → `+0x574661c` → `+0x574c0c0`), where the second number is not an attachment id. Rule for `media-a-b` and `non-visual-a-b`: gray if `b` is in `look(a).gone` (Vencord's `messagelogger-deleted-attachment`, kept with the highlight toggled off), **or** if `look(a).drawn_deleted()` (Vencord's `.messagelogger-deleted [class*="imageContainer"]`, which covers embed media and goes with the highlight). Same for the `embed-…` ids.
- Which ids are in `Look::gone`: Vencord grays every attachment of a deleted message (`a.deleted = true` for all on MESSAGE_DELETE), and only the removed ones of an edited message. The rule is "attachment marked deleted", not "message deleted".

### Q2. What gets gray [V unless tagged]
- **Lowering:** `+0x927b4c0` gets `x1` = `&El` (`x26`; `x27 = x1+0xa8` = `&El.rare`), reads **only the box's own Rare** `+0x2b3` (`ldrb [rare_alloc, #0x2c3]` at `+0x927bbcc`) and stores it at lowered element `+0x773` (`+0x927f060`), after the hover step (`+0x927eb04`, see Q3), which doesn't write it.
- **Div builder** `+0xe0091f4` (gpui_backend.rs 6989–8565; `x2` = lowered element): reads `+0x773` (`+0xe0096d4` → `sp+0x1a8`). At `+0xe00d4dc..+0xe00d4e8` it forces the saturation `s8` to **0.0** (else `s8` = 1.0, or the theme's saturation when element `+0x774` is set: `+0x95460f4` (mana theme global) `+0xa8`). It then builds **mana's effect wrapper element** around the box's own div: `+0x94a9da4` `(0x94a9da4, 0x94a9e90, 0xcec07385cf36629d)` (`x0` = the child element, `x8` = out, 0xa0 bytes: `+0x80` opacity 1.0, `+0x84` blur, **`+0x88` saturation**, `+0x8c` a second colour factor, both 1.0 by default). The saturation is stored at wrapper `+0x88` only when ≠ 1.0 (`+0xe00d9e8`, `sp+0x1288` = wrapper `+0x88` of the copy at `sp+0x1200`). `+0x960cf34` puts it in the arena with vtable `0x18d17388` (paint slot `+0x30` → `+0x9850e6c` → `+0x97883f8` `(0x97883f8, 0x9788650, 0x152f371ab91e15f4)` → `+0x95b947c`).
- **So the filter is NOT part of gpui's `Style`.** It is a wrapper element, built once at lowering, so no gpui `hover_style` can change it.
- **Paint:** the wrapper's paint `+0x95b947c` `(0x95b947c, 0x95b9988, 0x3b7955ad628b8725)` (`x0` = &wrapper, `x3` = &Bounds<Pixels>, `x6` = window) copies wrapper `+0x70..+0x8f` into an effect struct on its stack (`effect+0x70` = opacity, `+0x74` blur, **`+0x78` = saturation**, `+0x7c` the other factor) and calls **`+0x93fe2e0`** `(0x93fe2e0, 0x93fea3c, 0x1c81fc88606203b7)` (its only caller) with `x0` = window, **`x1` = &bounds (the box's own bounds, logical px)**, `x2` = &effect, `x3` = &children-paint closure.
  - `+0x93fe2e0` skips the effect when opacity ≥ 1, blur 0, both factors 1 and no mask. Otherwise it fills the 0xb8 descriptor (`+0xa0` opacity, `+0xa4` blur×scale, **`+0xa8` = effect `+0x78` (saturation)**, `+0xac` = effect `+0x7c`) at `+0x93fe664..+0x93fe670`, calls begin-effect `+0x9fc44f8` (`+0x93fe6c4`), paints the children (`+0x9fc8db4`, `+0x93fe9fc`), and ends the effect `+0x9fc39c0` (`+0x93fea08`). This settles agent 1's open item 3: **descriptor `+0xa8` is the saturation**; grayscale(100%) = 0.0.
- **Everything painted inside the box goes into the group:** every primitive insert monomorph routes into the open group when `[frame+0x830]` ≠ 0 (agent 1, Q4). That covers images (paint_image sprites, every GIF frame), quads, glyphs, SVG icons, paths, underlines, shadows (file card, voice player, waveform), and Surfaces (video), since the Surface monomorph `+0x9f01f80` also checks `+0x830` (`+0x9f02010`) and branches to `+0x9f85580`.
- **Cached child views are covered too:** the scene replay `+0x9f825a4` re-inserts each replayed primitive through `+0x9f01f80` (`+0x9f82af8`), which honours the open group. So a cached `VoiceMessageView` replayed inside the gray wrapper is gray. [V]
- [G] Not proven: that `effect_fragment` really desaturates by the `color_filter` (the shader is AIR, unread); that recorded Surfaces (CVPixelBuffer/YCbCr video frames) are drawn into the effect texture rather than skipped; media layers (`AVSampleBufferDisplayLayer`, full-screen/HDR video) are outside the Scene and stay coloured.
- [G] Every gray box costs an offscreen effect pass per frame it paints (the same as any opacity/blur group Discord uses).

### Q3. Hover
- **Upstream gpui** (a local clone of zed-industries/gpui in the scratchpad, `crates/gpui/src/elements/interactivity.rs` lines 2620–2636 and 3247–3263; the GitHub fetch 404'd today) [V]: `Div::hover(f)` sets `Interactivity::hover_style`. In paint, when it is set, a `MouseMoveEvent` listener in the Capture phase compares `hitbox_id.is_hovered(window)` with the element's `hover_state` and calls `cx.notify(current_view)` when it flips. `compute_style` then refines the base `Style` with `hover_style` while `hitbox.is_hovered(window)`. So gpui repaints by itself on hover, but **only for `Style` fields**.
- **Phoenix:** the grayscale is not a `Style` field. It is the saturation of a separate effect wrapper element, fixed when the box is lowered (Q2). So **no gpui hover style can clear it**. [V]
- **Leyline's own hover:** leyline tracks hover per box with a keyed state `{}/own-hover` and eases CSS-like transitions with `{}/eased-css`. Both are in `+0x929fec0` `(0x929fec0, 0x92ad568, 0xb514a29fafabf0c0)` (gpui_backend.rs 9622–12887; called by the lowering at `+0x927eb04`). Around `+0x92a2a5c..+0x92a2cb4` it builds the `{}/own-hover` id from the box key, reads a hovered bit (s8 = 1.0/0.0), and eases towards it through mana `motion::animate` (`+0x911c104` `{}/eased`, `+0x97dd700`: `CssRun`, `[Option<ColorSlot>; 4]`). [V for the calls; G that it eases only colour slots] The grayscale is read from the base Rare (`+0x927bbcc`) **before** that step, and the step never writes element `+0x773`. So there is **no hover variant for the grayscale flag**. [V]
- Also no Discord code sets the flag (Q1 scan), so there is no Discord "gray until hovered" to copy.
- **Cheapest correct alternative: build time marks the item, paint time handles hover.**
  - Build time (Q1): every gray-able item of a deleted attachment gets the flag, so it is painted inside its own effect wrapper with saturation 0.
  - Paint time: a probe at **`+0x93fe2e0` entry** (`x0` = window, `x1` = &Bounds<Pixels> of the item's own box, `x2` = &effect, a stack copy made for this paint only). If `f32 [x2+0x78] == 0.0`, this is a gray item. If the mouse (window `+0x4048`/`+0x404c`, same logical pixels) is inside `[x1]`, write `[x2+0x78] = 1.0` before the original runs. The item then paints in colour (with nothing else set, `+0x93fe2e0` takes its no-effect path). The rest of the row is untouched, because only these wrappers carry saturation 0.
  - **Prepaint caveat [V]:** the wrapper's prepaint `+0x95b9988` `(0x95b9988, 0x95b9c80, 0x2ed31f3ca2e61f4f)` also reads wrapper `+0x80..+0x8f` (opacity, blur, saturation, factor; `+0x95b9a2c`/`+0x95b9a48`) before paint. What it does with them (an offscreen layer, a hitbox) wasn't read. So that prepaint and paint agree on taking the effect path, write **a value just under 1.0 (e.g. 0.999)**, not 1.0, at paint: visually full colour, same path. Or decide at prepaint instead: write wrapper `+0x88` at `+0x95b9988` entry, with the bounds from its arguments (not read).
  - This needs no (msg, att) mapping at paint time and no rebuild on hover. The bounds are the item's own, so each item is hovered separately, as Vencord's `:hover` is.
  - Repaint: idle rows don't repaint ([L], above). Record each gray item's rect, plus the top of `rendered_entity_stack` (window `+0x2ca0`/`+0x2ca8`) when it painted. On each mouse event (after `dispatch_event` `+0xa107480` stores window `+0x4048`), notify that view (`settings_page::notify_entity`) or the row (`message_row::redraw_soon`) when the mouse enters or leaves a rect. This is the same mechanism `deleted_media.rs` already has; only its source of rects changes. A cached nested view inside the item is replayed into the parent's paint, so notifying the row (the view that owns the wrapper) is enough. [V for the replay path, G that the row view is the innermost view painting the wrapper]
  - Vencord's `transition: filter 150ms ease-in-out` can be matched by writing an eased value (0→1 over 150 ms) into `[x2+0x78]`, notifying the view every frame until it settles. Optional.
- **Edge (G):** with Discord's accessibility saturation at 0%, boxes that apply the theme saturation (element `+0x774`) also reach `+0x93fe2e0` with `+0x78 == 0`, and hover would colour them. To exclude it, gate on "theme saturation ≠ 0" (`+0x95460f4` (mana theme) `+0xa8`; how to read it at paint time is not worked out), or keep a per-frame count of gray items built and stop marking once that many have painted.
- **Alternative not chosen:** deciding hover at build time needs each item's rect by (msg, att). Paint-time ids carry only the template (`media-{}-{}-box`) and a hash, not the numbers (deleted_media.rs research), so that mapping would be guesswork.

### Q4. Ids by media kind (summary) [V templates, G argument meaning where noted]
| item | box to gray | template, call site | args |
|---|---|---|---|
| image, GIF, video in the mosaic/gallery | `media-{msg}-{att}` | `+0x5745ef4` (tile), `+0x574c1b4` (gallery), `+0x574b6e8` | msg, att [V for the tile] |
| file, audio, voice message, text preview (each, spoilered or not) | `non-visual-{msg}-{att}` (wraps the item) | `+0x571ff40` in `+0x571f994` `(0x571f994, 0x57200f4, 0xadffac4f6e97e9a6)` | [G] msg, att |
| don't gray (nested) | `media-container-`, `media-caption-`, `media-image-`, `file-card-`, `file-spoiler-`, `audio-spoiler-`, `text-preview-spoiler-` | | |
| embed image / gallery / audio / placeholder media | `embed-image-{a}-{b}`, `embed-audio-{a}-{b}`, `embed-placeholder-media-{a}-{b}` | `+0x5691534`, `+0x5690fec`, `+0x5691264` in `+0x5690d9c` | `a` = a local formatted like the message id, `b` = `&[x20+0x8f8]` formatted like an attachment id: [G] |
Vencord grays embed images and iframes in **any** deleted message, so for embeds the rule is "message drawn deleted", not `gone`.

### Q5. Custom emoji, stickers [G unless tagged]
- **Stickers:** built in the row renderer `+0x5644208` with no box id (no call to `+0x85c4324`) [V]. They are built inside the row draw `+0x54f94ec` (FakeNitro [L]), so `message_row::drawing()` names the message. To gray them: find the call in `+0x5644208` that returns the sticker's box and gray it there when the message is drawn deleted. Not traced.
- **Custom emoji in text:** inline parts of the rich text (`rich.rs` `+0x8ec4100`, `{}/icon/{}`), not boxes of their own. Graying the text box would gray the red text too. No per-emoji box found; open.

### Hook plan (for the integrator)
1. **Build:** replace `+0x85c4324` (hash above). On entry: parse `ptr=[x1+8]`, `len=[x1+0x10]`. Match exactly `media-<d>-<d>` or `non-visual-<d>-<d>` (later `embed-image-`, `embed-audio-`, `embed-placeholder-media-` for deleted messages). If it should be gray: `h = original(x0, x1)`; run the four-call sequence on `h`; return the new `h`. Guard the hashes of `+0x8eea2f8`, `+0x8fb9efc`, `+0x8e7fbcc`, the story `+0x8d968fc` `(0x8d968fc, 0x8d976e0, 0x6510e1c47c8bca2b)` (it proves the `+0x2b3` meaning), the lowering `+0x927b4c0` `(0x927b4c0, 0x9280600, 0xbfea8c715e59484c)`, the div builder `+0xe0091f4` `(0xe0091f4, 0xe011e00, 0x7e72abb3868c62d0)`, `+0x94a9da4`, `+0x95b947c` and `+0x93fe2e0`.
2. **Paint/hover:** probe `+0x93fe2e0` as in Q3; record the gray rects with the view entity; on mouse events notify on enter/leave. `deleted_media.rs`'s `paint_image`/`with_element_state` hooks are then not needed for graying.
3. **Off:** with MessageLogger off nothing matches, so the wrapper is a plain tail call (D25). Better: don't install it, or have it check `FOLLOWING` first.
4. **Gone ids:** the Look's `gone` (attachment ids); embeds use `drawn_deleted(msg)`.

### Unproven, with lldb recipes (ids printed as digit counts only, D15)
1. **The flag really desaturates** (shader, Surfaces): put `b +0x93fe2e0` and print `f32 [x2+0x78]` with a deleted image on screen and the hook on. Expect 0.0 for the item, and the image gray on screen. For video: same, with a chat video playing; check on screen that frames are gray.
2. **The wrapper is built for a gray box** (the div builder's branches before `+0xe00d548` weren't fully traced): `b +0xe00d9e8` (the saturation store, runs only when it is ≠ 1.0) must hit with `s8 == 0` once per gray item built; `+0x94a9da4` has many callers, so don't count that.
3. **Argument order of `non-visual-` and embed ids:** at `+0x85c4324` entry print the template's first part and the two numbers' lengths/equality against `row+0x88` (the message id of the row being drawn, `message_row` `drawing()`); never print the numbers.
4. **Build runs inside the row draw** (for stickers/embeds via `drawing()`): `b +0x85c4324` when `[x1+8]` starts with `media-`, backtrace, look for `+0x54f94ec`.
5. **Pooled boxes don't keep the flag** (`box_pool.rs:278` `+0x8c25614` reuses unique Els; `+0x8d8bffc` rebuilds them; G that Rare is reset as for Discord's own Rare flags): after "Clear Message History" the item must be in colour with the mouse away.
6. **Hover rect = item rect:** at `+0x93fe2e0` print `[x1]` (4 f32) against the image's on-screen size for a deleted image.
7. **The hover override works:** with a gray item on screen, `b +0x93fe2e0` with condition `*(float*)($x2+0x78) == 0`, then `memory write -s 4 -f f $x2+0x78 0.999` and continue: the item must paint in colour on that frame.
8. **Which view to notify:** at the same breakpoint, read the top of `rendered_entity_stack` (`[window+0x2ca0] + 8*([window+0x2ca8]-1)`) and compare it with the row entity `message_row` keeps (equal or not, no ids printed).
9. **Does Phoenix already repaint on tile hover?** (The tile has `mosaic-hover-{}-{}` buttons that appear on hover.) Count `+0x93fe2e0` hits while moving the mouse across a gray tile's edge, with Vinny's notify off. If it fires on enter and leave, the mouse-event notify is only needed for non-visual items.
10. **Media layers / full-screen video:** play a deleted chat video, open it full screen: it is expected to stay coloured (AVSampleBufferDisplayLayer, outside the Scene).
11. **0% accessibility saturation:** set Discord's saturation to 0%, hover ordinary UI: count `+0x93fe2e0` hits with `+0x78 == 0` that are not Vinny's items (expected: the edge case in Q3).

## Requests that carry the attachment list (agent 4)
(agent 4, 2026-12-19. Static reading of stable 2.0.101652 only; no lldb, no screen. Offsets from vmaddr 0x100000000; guards are `vinny-locate --hash` over the whole function. Code: `crates/loader/src/attachment_requests.rs`, not wired into `lib.rs` yet. Tags: [V] read in code, [L] lldb, [G] guess.)

**Not proven live yet:** none of this has run in Discord. The lldb recipe is at the end. Unit tests pass (7, plus the frozen-build guard test, which is `--ignored`).

**Correction to Q5 above:** `+0xb0875a8` does not copy the 0x230-byte attachments. `+0xb2ed098` allocates a `Vec<u64>` (element size 8, `+0x85878a0(n, 0, 8, 8)`) and stores only `[item+0x1f0]` of each item (`+0xb2ed15c..+0xb2ed168`, two items per pass: `+0x1f0` and `+0x420`). So the "copy" is the attachment **ids**. There is no item to drop and no allocator involved. [V]

### Remove Attachment and Modify Attachment: one function [V]
- `+0xb0875a8 (x0 = &Arc<Client>, x1 = channel, x2 = message) -> x8` `(0xb0875a8, 0xb087920, 0x5c62e7555dd549a4)`.
  - It takes the cache read lock (client `+0x798`, `+0xb7d06b4`) and finds the channel in cache `+0xac30` (hashbrown, 0x2b8-byte entries).
  - It walks the channel's message deque (`+0xd23fedc`, two slices of 16-byte entries) for `[arc+0x1f8] == x2`.
  - It copies the ids with `+0xb2ed098(ptr = [arc+0xb8], end = ptr + [arc+0xc0]*0x230)`, that is message `+0xa8`/`+0xb0`, and releases the lock before it returns.
  - Result, 0x80 bytes through x8:
    - `Ok`: u32 `-1` at +0 (`+0xb0877b4`); the `Vec`'s capacity, pointer and length at +8, +0x10, +0x18. Only those 0x20 bytes are written.
    - Error: tag 7 plus a 0x78-byte error, all 0x80 bytes written.
- **Item `+0x1f0` is the attachment id the API knows:**
  - Remove's filter `+0x5570b08` `(0x5570b08, 0x5570c44, 0x666b409186fd7f4a)` drives `+0x557d4a8` `(0x557d4a8, 0x557d648, 0x555521ba50ac0edd)`.
  - That skips the id equal to the clicked one (`[x10]` = future `+0x40`, copied from future `+0x18`).
  - For every other id it builds a JSON object with key `"id"` (`mov w9, #0x6469`, 2 bytes, `+0x557d524`) and the id as a snowflake string (`+0xa869898`).
  - The body is `{"attachments": [{"id": …}, …]}` (key built inline at `+0x547d65c` from the constant `0x10e57b6e4` + `"ents"`; serialized by `+0xc279314`). [V]
- **Callers** (only two, `--refs`) [V]:
  - **Remove:** `confirm_remove_attachment` `+0x547d34c` `(0x547d34c, 0x547dc88, 0xcbfd6f905ac4e643)`.
    - An async poll: state `+0x498`. Future `+0`: client, `+8`: channel, `+0x10`: message, `+0x18`: the clicked attachment id.
    - Its call is at `+0x547d3f0`, with the result at `sp+0x330`.
    - It sends the PATCH (`endpoints.rs:754/757`) and applies the server's answer locally through `+0xb087280` (it builds a `MESSAGE_UPDATE`).
  - **Modify:** `+0x7088d74` `(0x7088d74, 0x7089dd0, 0x1a6281bbc60ad0a7)` (`uploads/modify.rs:263`, `messages.rs:891`).
    - Its call is at `+0x7088e5c`.
    - It checks that the modified id is in the list with `slice::contains` `+0xa13f6a4` `(0xa13f6a4, 0xa13f740, 0x38c6f7aff771368b)`. If not, it takes the error branch `+0x7088fd0`.
    - It maps every id to a 0x48-byte body item with `+0x708b1dc` `(0x708b1dc, 0x708b2a4, 0xe58e789dad7e4079)`.
- **Hook:** Vinny replaces `+0xb0875a8` with a stand-in (`inline::install`; the result comes back through x8 as in `edit_hook`).
  - Discord's function runs with its own arguments.
  - Then, if the tag is `Ok` and `message_row::look(x2).gone` isn't empty, the kept ids move down in the caller's own `Vec<u64>` and its length drops. The capacity and pointer are unchanged, so Discord frees it as it made it.
  - Anything unexpected (`len > 64`, `cap < len`, an unreadable buffer) is left as it is and logged once.
  - One hook covers both Remove and Modify.
  - The log line has counts only: "MessageLogger: N deleted attachment(s) left out of a request (remove or modify an attachment)".

### Add media to a forum post: the cached items themselves [V]
- `+0x654f14c` `(0x654f14c, 0x6550778, 0x1b2830d88554ae0f)` (`forum_post_media.rs:144/162/167`, `forum_add_media.rs:236`; also `endpoints.rs:754/757`) PATCHes the original post with `"attachments"` (key from `0x110bcad55` + `"ents"`, `+0x654f7bc`).
  - The list is the post's **existing** attachments plus the new uploads: `+0x838a754` extends with the 0x48-byte upload items at `+0x654f500`.
- **Existing attachments:** `+0x6539bd4 (x0, x1 = &channel, x2 = &message, x3 = location) -> x8 Option<Vec<0x48 item>>` `(0x6539bd4, 0x6539c70, 0x15733bf22e74a320)`, called at `+0x654f49c` with `x1 = fut+0x4f0` and `x2 = fut+0x4f8`.
  - It takes the cache lock (`+0xb103fe0`).
  - It finds the message: `+0xd270734(cache+0x10, channel, message)` `(0xd270734, 0xd270964, 0x7e211436164f8969)`. `x2` is compared with `[arc+0x1f8]`, so `[x2]` is the message id.
  - It maps `[message+0xa8 .. +len*0x230]` through `+0x6558158(begin, end) -> Vec` `(0x6558158, 0x65582f0, 0x087720e35d16b3e0)`.
- **The map only reads:** every item is handed by reference to `+0x6531d14(closure, &item)` `(0x6531d14, 0x6531d84, 0x76d946429600cc65)` → `+0xdbbcba4` → `+0xdb95110` (serialize the item).
  - It is a `filter_map`: an item can turn into nothing.
  - The loop `+0x653a9f8` `(0x653a9f8, 0x653ab64, 0x18e91b71264c3b44)` stores nothing into the items.
- **Hooks (both replaced):**
  - `+0x6539bd4`: the message's deleted ids are asked for **before** Discord takes its cache lock and noted for this thread while the original runs. Restored after.
  - `+0x6558158`: when ids are noted and some item's `+0x1f0` is among them, Discord's map gets a 16-aligned bitwise copy of the other items, in Vinny's memory and in order.
    - Vinny frees the copy afterwards without dropping its items, because the cache still owns everything inside them.
    - Otherwise it gets its own `(begin, end)`.
    - Only caller of each: `+0x654f49c` and `+0x6539c2c`. [V `--refs`]

### Requests checked and not affected [V]
- **Text edit:** `+0x5485dc0` (edit.rs:133 and `s/a/b`, `messages.rs:715-748`, `endpoints.rs:731-737`) builds `content` (inline `"cont"`/`"ent"`, `+0x54869bc`), optionally `allowed_mentions` and `components`. No `attachments`. The outbox's retry of an edit, `+0xaefbde8` (`messages.rs:1337/1353`, `outbox.rs:2055/2066`), builds the same three keys (`+0xaefc5c8`).
- **Flags** (Suppress Embeds `+0x547deb8`, `+0x549e884` → `+0x548a62c`, `endpoints.rs:769/772`): `flags` only.
- Every other function using an `"attachments"` string together with a request:
  - Upload routes `+0xc31acac`, `+0xc31bce0`.
  - New-message sends `+0xaedf1c0`, `+0xb6ae460`.
  - Interactions `+0x50d5598`, `+0x8983b90`.
  - Activity frames `+0x890d7cc`.
  - `submit.rs:308` `+0xb7dce88` (a message deserializer).
  - The sensitive-media false-positive report `+0x4c6cecc` (`attachment_ids` of blocked media from the media viewer). It does not read message `+0xa8`, and it doesn't change the message.
  - None of them sends a cached message's attachment list.
  - `+0xb0f6dd8` (`messages.rs:1317`) calls `+0xb087280` only to apply locally; it is no request.

### Guards (all must match, or nothing is hooked)
`CACHED_IDS (0xb0875a8, 0xb087920, 0x5c62e7555dd549a4)`, `ID_COPY (0xb2ed098, 0xb2ed1e0, 0x86be325659a7bcd7)`, `REMOVE (0x547d34c, 0x547dc88, 0xcbfd6f905ac4e643)`, `REMOVE_FILTER (0x5570b08, 0x5570c44, 0x666b409186fd7f4a)`, `ID_JSON (0x557d4a8, 0x557d648, 0x555521ba50ac0edd)`, `MODIFY (0x7088d74, 0x7089dd0, 0x1a6281bbc60ad0a7)`, `CONTAINS (0xa13f6a4, 0xa13f740, 0x38c6f7aff771368b)`, `MODIFY_LIST (0x708b1dc, 0x708b2a4, 0xe58e789dad7e4079)`, `FORUM_POST (0x654f14c, 0x6550778, 0x1b2830d88554ae0f)`, `FORUM_EXISTING (0x6539bd4, 0x6539c70, 0x15733bf22e74a320)`, `FIND_MESSAGE (0xd270734, 0xd270964, 0x7e211436164f8969)`, `FORUM_MAP (0x6558158, 0x65582f0, 0x087720e35d16b3e0)`, `FORUM_ITEM (0x6531d14, 0x6531d84, 0x76d946429600cc65)`, `FORUM_LOOP (0x653a9f8, 0x653ab64, 0x18e91b71264c3b44)`. Hooked (each `hookable`): `+0xb0875a8`, `+0x6539bd4`, `+0x6558158`. Order: map, then existing, then ids. A failure removes the ones already in.

### Open items [G]
1. **After a successful remove, A may vanish.** `+0x547d34c` applies the server's answer through `+0xb087280` ("MESSAGE_UPDATE", built locally). Whether that reaches Vinny's MESSAGE_UPDATE rewrite (which keeps removed attachments) is not traced. If it doesn't, the cached list becomes the server's list, and the kept-deleted A disappears from the row after B is removed. Check on screen.
2. **Removing B when A (deleted) and B are the only attachments and there is no text.** The PATCH then lists none, and the server may refuse an empty message. Discord's dialog counts the cached list, which still holds A, so it would ask "remove attachment" rather than "delete message" [G]. Vencord hides the remove button on a deleted attachment; that button is in the § Q5 notes, not handled here.
3. **Clicking Remove on the deleted A itself:** the list sent is the server's own (A left out twice), so the PATCH changes nothing on the server and the local apply drops A from the cache.
4. **Multiple accounts:** `look()` answers for the account on screen, which is the one that clicks.

### lldb recipe (ids compared, never printed: D15)
- **Remove:** on your own message with images A and B, remove A, then put a breakpoint after the call, at `+0x547d3f4` (the call is `+0x547d3f0`).
  - Read `w = [sp+0x330]`, which must be `0xffffffff`, then `cap, ptr, len = [sp+0x338], [sp+0x340], [sp+0x348]`.
  - Without the hook, len = 2. With it, len = 1, and the remaining id equals B's (compare with the attachment's id in the row's media key, `media-{msg}-{att}`).
  - Then Remove B: the second client must show B gone. The loader log must say `1 deleted attachment(s) left out of a request (remove or modify an attachment)`.
- **Modify:** `b +0x7088e60` and read `[sp+0xa70..]` the same way.
- **Forum:** `b +0x6558158` from a forum post with a deleted attachment. `(x1 - x0) / 0x230` must be the kept count, and `x0` must not be the post's `[message+0xa8]`.

### Addendum to agent 4's section (same day)
- **Text-less message (not fixed by this module).** On a message with no text whose only attachments are A (deleted) and B, removing B sends `{"attachments": []}`. Discord's API refuses an edit that leaves a message empty [G, API behaviour, not tried]. Without the hook the request fails anyway, because A is listed.
  - Discord would normally offer "Delete Message" for the last attachment of a text-less message. Here its count still includes the kept A, so it offers Remove instead [G].
  - Where Phoenix makes that choice was looked for in 10 minutes and not found:
    - The dialog `+0x545723c` and the thunk `+0x54c8b34` have no count check.
    - The chat side's `+0x51f4340` reads a different struct.
  - Next step: find a compare of the cached count `[message+0xb0]` with the text length `[message+0x1e0]` on the way from the hover button `+0x8ac7a04` to the dialog.
- **Test with text, or with three images.** Run the lldb and on-screen recipe above on a message **with text** (or with 3 images A, B, C: remove A, then B). Then a refusal can only mean the hook didn't work.
- **How complete the search is:** `endpoints.rs:754/757` (the message PATCH with a body) is referenced by exactly three functions, `+0x547d34c`, `+0x7088d74` and `+0x654f14c`, and all three are covered. Of the 96 functions that use an `"attachments"` string:
  - the 12 with a request, `ops/` or http line reference were read as listed above;
  - the other 84 (serde and UI code with no such reference) were set aside without being read one by one.
- **Corrected tags:**
  - `+0x4c6cecc` (false-positive report): [G]. Its builder `+0x4ced204` (`actions.rs:298`) takes the ids from the media viewer's model (`ObscuredFalsePositiveMedia` selector, `[x25+0x1f0]` of that model), not from message `+0xa8`. It reports and does not change the message.
  - `+0xb7dce88` being a message deserializer: [G], from its strings.
  - "The map only reads": the two loops `+0x6558158` and `+0x653a9f8` were read [V]. `+0xdb95110` behind the thunk `+0xdbbcba4` was not read. The structural reason is that Discord runs it over the cache's own slice by `&item`, while holding a read lock.

## Applying an update Vinny builds (agent 5)
(agent 5, 2026-12-19. Static reading of stable 2.0.101652 only; no lldb, no screen. Offsets from vmaddr 0x100000000; guards are `vinny-locate --hash` over the whole function. Code: `crates/loader/src/inject.rs`, not wired into `lib.rs`/`native.rs` yet. Tags: [V] read in code, [L] lldb, [G] guess.)

**Not proven live yet:** nothing here has run in Discord. Recipes at the end. Option 1 of the brief was found (Discord's own "apply this JSON event locally"), so the gateway queue (option 2) was not researched.

### Discord's own local apply: JSON text in, same reducer as the gateway [V]
- **`+0xad3f43c (x0 = &Client, x1 = &Args, x2 = &Location, x8 = &mut Out)`** `(0xad3f43c, 0xad3f5d8, 0xf2b21956e88a58ad)`. `Args` = 5 words `{name ptr, name len, json ptr, json len, &key}`; `key` = 32 bytes. `Out` = 0x20 bytes: byte `+0` = applied (1) or not (0), `+8..+0x20` a `Vec<0xa8-byte change>` `{cap, ptr, len}` (cap `-1` = none).
  - It takes the cache **write** lock itself: `+0xb7d3068(cache+0x10, Location)` `(0xb7d3068, 0xb7d313c, 0x827d56ef5a7c5c6c)` = the lock-order check `+0xb77b784` (cache_lock.rs:154) then `casa 0→8`.
  - Applies: `+0xb76c738(data, name, json, &key)` `(0xb76c738, 0xb76c82c, 0x690cf09d232c304a)` → `+0xd27c838` `(0xd27c838, 0xd27c898, 0x564e8e4bb4e82503)` = kind from the name `+0xd597d54` `(0xd597d54, 0xd597f5c, 0x6cbe8d043157cb03)` then **`+0xd265194(cache, &kind, json ptr, json len)`** `(0xd265194, 0xd265378, 0xc4aee9ae0141bdb7)` → the 21 KB per-kind apply `+0xd265934` (channel_map.rs:247 = the MESSAGE_UPDATE reducer `+0xd39bb40`'s location).
  - Releases the lock and tells the views: `+0xb0fdc10` `(0xb0fdc10, 0xb0fe154, 0x9d2a1e0f1be9e5c8)` (cache_lock.rs:258). Its only writes to the caller's result are 0x18 bytes (`str q0,[x21]` + `str x8,[x21,#0x10]`), so `Out` is 0x20 bytes.
  - `key` is the fallback "what changed" key: `+0xb76c738` → `+0xd55f88c` pushes it when applying gave no change keys of its own.
- **The gateway uses the same applier:** `apply_batch` `+0xb0f9cc4` → `+0xb78cbd4` (at `+0xb0fa5b8`) → `+0xb78dd40` (at `+0xb78ccc4`) → **`+0xd265194`** (at `+0xb78df60`). So a locally applied MESSAGE_UPDATE reaches the same reducer, with the same JSON form (the payload's `d`). [V by `--refs`]
- **Discord does exactly this for MESSAGE_UPDATE itself, twice:**
  - `+0xb087280 (x0 = &Client, x1 = channel, x2 = &Message)` `(0xb087280, 0xb087494, 0xe522a46b2d855db5)`: serializes the server's Message to JSON (`+0xdabd188`), builds key `{byte 1, channel @+8, byte 0x0b @+0x18}` (the same key as `forget.rs`'s remove), calls `+0xad3f43c` with name `"MESSAGE_UPDATE"` (`0x112a8707c`, 14 bytes) and Location `0x18e786f0` (ops/group_dms.rs:49, shared by every caller of `+0xad3f43c` read), drops `Out`'s Vec (`+0xd62dab0` `(0xd62dab0, 0xd62db48, 0xd2684680e007d48d)` elements, then `+0x6a68f1c` `(0x6a68f1c, 0x6a68f28, 0xf71f881f8bc38281)` buffer, 0xa8 each, align 8; skipped when flag set and cap = -1), then sends **local event 9 `{channel}`** through `+0xafb4fb8(client, &event, 0)` `(0xafb4fb8, 0xafb5a14, 0xd525d03c71247c3b)`. Callers: Remove Attachment `+0x547d34c`, Suppress Embeds `+0x547deb8`, `+0x549e884`, forum add media `+0x654f14c`, Modify Attachment `+0x7088d74`, `+0xb0f6dd8` (messages.rs:1317).
  - `+0xb0f81e8` (ops/messages.rs:1274–1281) builds the same key and calls `+0xad3f43c` with "MESSAGE_UPDATE" at `+0xb0f8448`.
  - `+0xafabcd4 (x0 = &Client, x1/x2 name, x3/x4 json, x5 = &key) -> x8 Option<Vec>` `(0xafabcd4, 0xafabd78, 0x531ca41b621bf7a0)` is a generic wrapper over it (6 callers in UI crates). Vinny calls `+0xad3f43c` directly instead, to know whether Discord applied it (the wrapper folds "not applied" into None).
- **Answer to agent 4's open item 1 [V]:** Remove Attachment's local apply goes `+0xb087280` → `+0xad3f43c`, never through `apply_batch` or the dispatch closure, so Vinny's MESSAGE_UPDATE rewrite never sees it: the server's list replaces the cached one, and a kept-deleted A vanishes from the cache when B is removed (the later gateway echo of the same edit does go through the rewrite).

### Threads and locks
- **Never call it under a cache guard** (the lock-order check panics; a panic in Discord aborts). Vinny calls it from its own thread `vinny-inject`, never from the plugin thread: `native::rewrite` waits on that thread for up to 150 ms while the gateway holds the cache lock, so a call there could also stall the gateway. [V for the lock; design]
- **Off the client's runtime:** `+0xb5944ac(inner+0x10)` `(0xb5944ac, 0xb5945b0, 0xae9b34e6dde632ad)` compares the current runtime's id with the client's. On another thread (no runtime: tag 2 → false) `+0xad3f43c` takes the `inner+0xfc8` branch: bumps `inner+0x1040` and `[+0xfc8+0x80]`, and if `[+0xfc8+0x88]` (waiters) ≠ 0 locks the mutex at `+0xfc8+0x20` and notifies the condvar at `+0xfc8+0x30`. That is a "the cache was written" signal for waiters, built for callers off the runtime (the UI-crate callers of `+0xafabcd4`). [V for the code; G that it behaves the same from a plain std thread: `forget.rs` takes the same lock `+0xb7d3068` from `vinny-forget` (seen live), but releases through `+0xb0fcba8`, not `+0xb0fdc10`]
- **Which client:** `&Client` = pointer to one word holding the `Arc<ClientInner>`; `forget.rs` keeps weak references to every client and upgrades for the call (`forget::with_client`, added). `Effect::Enqueue` carries no account, so the native host passes the account on screen; with none, the client that last saw the channel.

### Partial updates [V unless tagged]
- MessageUpdate's visitor `+0xdb07dfc` `(0xdb07dfc, 0xdb0a5c0, 0x2e7b666cbe6e18d7)` calls missing-field (`+0xe1fff0c`) only for **`id`** (`0x11360c439`, 2 bytes) and **`channel_id`** (`0x11360c402`, 10 bytes): those two are required (an update without them isn't applied: Out flag 0, nothing changes). Every other field's slot starts at -2 ("not seen") and is turned into **-1 (None)** when absent (`+0xdb0950c..+0xdb096c0`: `cmn #2` → `mov #-1`), bools/enums into 2.
- The reducer replaces attachments only `if update+0xe0 != -1` (agent 2, § Q6), embeds likewise (`+0xc8`). So a partial MESSAGE_UPDATE `{id, channel_id, embeds}` (DeArrow) or `{id, channel_id, mentions}` (ValidUser) leaves attachments as they are. That `mentions` is applied by the reducer when present: [G], not traced.
- A message the client doesn't have cached: same as a gateway MESSAGE_UPDATE for it (the same reducer) [G that nothing is inserted].

### Guards (inject.rs; all must match, or Enqueue stays off and says so)
`APPLY (0xad3f43c, 0xad3f5d8, 0xf2b21956e88a58ad)`, `LOCK (0xb7d3068, 0xb7d313c, 0x827d56ef5a7c5c6c)`, `RUNTIME (0xb5944ac, 0xb5945b0, 0xae9b34e6dde632ad)`, `BY_NAME (0xb76c738, 0xb76c82c, 0x690cf09d232c304a)`, `PARSE (0xd27c838, 0xd27c898, 0x564e8e4bb4e82503)`, `KIND (0xd597d54, 0xd597f5c, 0x6cbe8d043157cb03)`, `APPLY_KIND (0xd265194, 0xd265378, 0xc4aee9ae0141bdb7)`, `PUBLISH (0xb0fdc10, 0xb0fe154, 0x9d2a1e0f1be9e5c8)`, `DROP_ITEMS (0xd62dab0, 0xd62db48, 0xd2684680e007d48d)`, `DROP_BUF (0x6a68f1c, 0x6a68f28, 0xf71f881f8bc38281)`, `LOCAL_EVENT (0xafb4fb8, 0xafb5a14, 0xd525d03c71247c3b)`, `DISCORDS_OWN (0xb087280, 0xb087494, 0xe522a46b2d855db5)` (proves key, name and event 9), `VISITOR (0xdb07dfc, 0xdb0a5c0, 0x2e7b666cbe6e18d7)`, `REDUCER (0xd39bb40, 0xd39fc10, 0x23ae2371891bf275)`. Location `0x18e786f0` checked at runtime (file ends `ops/group_dms.rs`, line 49), as `forget.rs` does. Nothing is hooked: no `hookable` needed.

### Unproven, with lldb recipes (ids compared, never printed: D15)
1. **It applies and redraws** (the main one): Clear Message History on an edited message whose removed attachment is kept gray. `b +0xad3f43c` with condition `$x0` not from the gateway thread (thread name `vinny-inject`); `finish`, then read the byte at the saved x8: must be 1. On screen the gray attachment goes; the log says `inject: Discord applied a MESSAGE_UPDATE Vinny built (1 so far)` (`didn't apply` = Discord refused the JSON: Out flag 0).
2. **Off-runtime branch from a plain thread:** at the same breakpoint, step to `+0xad3f470` and read `w0` (expected 0 → the `+0xfc8` branch); Discord must keep running and the UI must keep updating afterwards (no stuck writer count).
3. **Partial update keeps attachments:** with DeArrow on, a YouTube link in a message that also has an image: after the title change the image must still be there. Or by hand: `b +0xd39e450` (the attachments path) must **not** be reached for a `{id, channel_id, embeds}` update.
4. **Mentions:** ValidUser on an unknown mention: after its update the mention shows the name.
5. **Two accounts:** Clear on the account on screen applies to that account's client only (`forget::with_client` picks it).

## Build-time gray, seen live (2026-12-19, main session) [L]
- `deleted_media.rs` wraps the box id setter `+0x85c4324` and sets Rare `+0x2b3` with Discord's own three calls (agent 3's plan). **Works on screen** (Vinny on 2.0.101652, all plugins on): a deleted two-image message is gray at rest; each image is in colour only while the mouse is over it (paint-time saturation 0.999 at `+0x93fe2e0`), and gray again once it leaves. A video (poster), a GIF and a text file card in one deleted message: all gray, each hovered separately. The full-size viewer stays in colour (as Vencord: it isn't part of the message).
- **The tile ids' second number is the attachment's place in the message's list, not its id** (logged: one digit; for image, file, image: `media-…-0`, `non-visual-…-1`, `media-…-2`). So `Look::gone_at` (places in the list Discord was given) decides the gray; `Look::gone` (ids) stays for the request filter.
- Edit-removed: own message with image, file, image; Remove on the last image → kept and gray, the others in colour; Remove on the file → the request left the kept image out ("1 deleted attachment(s) left out"), the server took the file away (its MESSAGE_UPDATE came a second later) and the file card is gray. The Vencord client grays the removed image but keeps the removed file card in colour.
- A message sent and deleted while Vinny shows another page (the DM not loaded) isn't kept, as in Vencord (no cached message to keep).
- **Depends on (Vinny's core, not plugins):** the gateway hook (`gateway.parse` is where `forget::seen` meets each client) and `forget.rs`'s client list, which `inject::install` switches on by itself (`forget::track`), so it doesn't need forget's own hashes. `Effect::Enqueue` has no account: the native host passes `gateway::screen_account()`; with two accounts in one DM, adding an `account` to `Enqueue` (as `DropMessage` has) would be exact for updates not started from a click (DeArrow, ValidUser).

## Hiding Remove on a deleted attachment (agent 6)
(agent 6, 2026-12-19. Static reading of stable 2.0.101652 only; no lldb, no screen. Offsets from vmaddr 0x100000000; guards are `vinny-locate --hash` over the whole function. Code: `crates/loader/src/deleted_remove.rs`, not wired into `lib.rs`. Tags: [V] read in code, [L] lldb, [G] guess.)

**Not proven live yet:** nothing here has run in Discord. Two things rest on a guess: that `+0x6fc888c(x0)` is the message id, and that `x2` is the cached attachment (id at `+0x1f0`). If either is wrong, nothing matches and the button stays as Discord shows it; it can't hide Remove anywhere else. lldb recipes are at the end. Unit tests pass (4), and so does the frozen-build guard test (`--ignored`).

### What Vencord hides [V, src/plugins/messageLogger/index.tsx, fetched today]
- The patch on the attachment renderer (`find: "#{intl::REMOVE_ATTACHMENT_TOOLTIP_TEXT}"`) rewrites `canRemoveItem:X` to `arguments[0].canRemoveItem && !item?.originalItem?.deleted`. It touches nothing else.
- So only the Remove (trash) button goes. The Modify (pencil) button and Download stay as Discord shows them.

### Where Phoenix decides it [V]
- **`+0x51f4340` `(0x51f4340, 0x51f48c8, 0xe993352dca0ebe33)` makes a media tile's hover-button props.** It sits in the `discord-desktop-chat` accessories, next to the `mosaic-hover-{}-{}` / `mosaic-hover` key labels.
  - It is reached only through vtable `0x18a35b20` (drop `+0x538d650`, size 0x120, align 8), slot `+0x3b8` (`0x18a35ed8`) [V]. `+0x555f888` boxes the chat host with that vtable (`+0x550d28c`); it is called from `+0x54599b8` and `+0x555f484` [V].
  - **The caller of slot `+0x3b8` wasn't found.** A whole-binary scan for `ldr xN, [xM, #0x3b8]` followed within 60 instructions by `blr/br xN` gave 78 sites. The four in Discord's UI crates (`+0x55ca7a0`, `+0x5f94fa4`, `+0x5f954cc`, `+0x87cf564`) call slot `+0x3b8` of a different table: `+0x8767488` returns a 0x10b0-byte function table in `__DATA` at `0x11924c3a8`, filled at run time by `+0x87674e0`. They pass a pair `(x0, x1)` loaded from one struct, where `+0x51f4340` takes a pointer and `&flags`. So they are not this method [V for the reads, G for "not this method"]. The rest of the 78 sites weren't read.
  - Arguments: `x0` = the chat host, `x1` = `&[u8; 3]` "may" flags, `x2` = the attachment, `x3` = the tile's place [G], `w4` = the media kind, `w5` = a bool. It returns 0xa8 bytes of props through `x8`, or None (`-1` at +0).
- **`x1` is read once**, as `x0` of `+0xc6f4f98` `(0xc6f4f98, 0xc6f5004, 0xddb884d7242c7bb7)` (only caller: `+0x51f4340`). Its answer:
  - byte 0 = `[x1]` (Modify), cleared when kind == 2 and `w5` is set;
  - byte 1 = `[x1+1]` (**Remove**), copied unchanged;
  - bit 16 = a third flag, then kept only if `[x2+0x1e8] != 0` (Download: the URL's length).
- `+0xc6ac46c` `(0xc6ac46c, 0xc6ac4a0, 0x83860a950ffe4ce9)` turns that answer into the pairs `[(b0, 0), (b1, 1), (b2, 2)]` and a range 0..3. `+0xba8369c` → `+0xba84644` `(0xba84644, 0xba84734, 0xa10707df7bda0975)` collects into a `Vec<u8>` the kinds whose flag has bit 0 set. An empty Vec makes `+0x51f4340` return None (`+0x51f4404`), so there is no hover bar at all.
- **The kinds Vec is props `+0`/`+8`/`+0x10`.** `features_ui/mosaic_hover_buttons.rs` `+0x8ac7a04` `(0x8ac7a04, 0x8ac9130, 0x777ecd10a9057bbd)` builds one button per kind byte:
  - 0: "Modify Attachment" (`ATTACHMENT_UTILITIES_MODIFY`, icon `edit`), action props `+0x70`;
  - **1: "Remove Message Attachment" (`REMOVE_MESSAGE_ATTACHMENT`, tooltip "Delete" `REMOVE_ATTACHMENT_TOOLTIP_TEXT`, id `remove`), action props `+0x80`**;
  - else: "Download" (`DOWNLOAD`), action props `+0x90`.
  - Props `+0xa1` is a flag. The props reach `+0x8ac7a04` through the `MosaicHoverButtons` view's closures (`+0x8ae2360`…, a `RefCell<Option<props>>` taken on render).
- **Remove's action is set only by `+0x52b9708`** `(0x52b9708, 0x52b97c4, 0xc76a35423a6fc93f)`, called only from `+0x51f4340` (`+0x51f4740`). Its closure vtable `0x18a10070` is loaded only there (`+0x52b974c`, `+0x52b979c`), and the click poster `+0x4f9fa08` is called only by that closure's two call functions (`+0x5496690`, `+0x54dec4c`, both in that vtable). So there is no other Remove button on a chat tile [V]. Its closure (`+0x55067b0`, call `+0x5496690`) captures `(A, [x2+0x1f0])`, with `A = +0x6fc888c(x0)`. A click posts the pair to a global handler (`+0x4f9fa08` → `+0x50bed54`, handler from `+0x502e44c`), which leads to the confirm dialog `+0x545723c` and `confirm_remove_attachment` `+0x547d34c`. The handler itself wasn't traced.
- **Other places:** `+0x7417f30` (timeline, `+0x6b44d2c`) and `+0x74183e4` build hover buttons with only Modify/Download strings. `+0x6b2ea84`, the only other user of `REMOVE_MESSAGE_ATTACHMENT`, is the forum media-post share prompt. Neither offers Remove on a chat attachment.

### Ids at that call [V for the reads, G for the meaning]
- **Attachment id = `[x2+0x1f0]`.** It is the same offset agent 4 proved for the cached attachment's id (the one the PATCH sends), and Remove's action captures it [G that `x2` is that 0x230-byte item: `+0x1b0..+0x1bc` four u32 and `+0x1e0/+0x1e8` an `Arc<str>` fit an attachment].
- **Message id = `+0x6fc888c(x0)`** `(0x6fc888c, 0x6fc88ac, 0x15ad938917db472d)`. It calls slot `+0x20` of the `Rc<dyn _>` at host `+8/+0x10`, and the function calls it itself (twice). Its result is captured beside the attachment id in Remove's action, and with no attachment id the key is `mosaic-hover-{}-{}` = hash(result, `x3`). That is the same shape as the tile's `media-{msg}-{place}` [G].
- **Not the box id setter:** `mosaic-hover-{}-{}` is a hashed key label (`+0x9d191f8`, tag 0x18), not a `+0x85c4324` String, so `deleted_media.rs`'s wrapper never sees it [V].

### The hook (`deleted_remove.rs`) [V for the code; nothing live]
- `+0x51f4340` is replaced (`inline::install`). The function only reads `x1`, so the wrapper reads Discord's three flags.
  - If byte 1 bit 0 is clear (someone else's message, no Manage Messages), or `[x2+0x1f0]` is 0 or unreadable (`safe_read`), Discord runs with its own arguments.
  - Otherwise it calls `+0x6fc888c(x0)`, outside `catch_unwind`, because a Discord panic is another runtime's. It then checks `message_row::look(msg).gone.contains(att)`.
  - When the attachment is gone, Discord gets a stack copy of the flags with byte 1 = 0: Modify and Download as Discord decides, and Remove's action is never made. Remove alone → no props → no bar, Discord's own path. Discord's own flags are never written.
- Nothing is marked deleted, or MessageLogger is off: `look` is None or `gone` is empty, so Discord gets its own arguments (D25). The extra getter call happens only on tiles where Remove is on.
- Log: once per process, "MessageLogger: Remove is left off a deleted attachment's hover buttons" (no ids).
- Guards (all must match, and `+0x51f4340` must be `hookable`): `PROPS (0x51f4340, 0x51f48c8, 0xe993352dca0ebe33)`, `MESSAGE_OF (0x6fc888c, 0x6fc88ac, 0x15ad938917db472d)`, `(0xc6f4f98, 0xc6f5004, 0xddb884d7242c7bb7)`, `(0xc6ac46c, 0xc6ac4a0, 0x83860a950ffe4ce9)`, `(0xba8369c, 0xba836a0, 0x92453b08e2655f4e)`, `(0xba84644, 0xba84734, 0xa10707df7bda0975)`, `(0x8ac7a04, 0x8ac9130, 0x777ecd10a9057bbd)`, `(0x52b9708, 0x52b97c4, 0xc76a35423a6fc93f)`.
- **Fallback if recipe 1 says the getter is not the message id:** attachment ids are snowflakes, unique across messages, so a test on the attachment alone can't hide Remove on the wrong tile. Add a `pub fn` to `message_row.rs` that answers "is this attachment id in any `gone` for the account on screen". The getter call and its guard then go. That would also drop the one impurity left: the wrapper calls the getter on tiles where Discord returns None before its own call (the `+0x6fc884c` and `+0xc6f5030` exits) [G that the getter has no side effects].
- Uses `Look::gone` (attachment ids), not `gone_at` (places): the id is in hand here. `x3` is probably the place [G]. It isn't used, because a wrong guess there could hide Remove on another attachment of the same message.

### Unproven, with lldb recipes (compare, never print ids: D15)
1. **The message id:** hover your own image and `b +0x51f4410` (just after Discord's own call of `+0x6fc888c` at `+0x51f440c`): `x0` must equal the message id of the row it is in (`[row+0x88]` at the row draw `+0x54f94ec`). Print only "equal" or "not equal".
2. **The attachment id:** at `+0x51f4340` entry, `[x2+0x1f0]` must equal one of `[message+0xa8 + i*0x230 + 0x1f0]` of the cached message (agent 4's layout). Compare only.
3. **The flag:** `[x1+1]` = 1 on your own image, 0 on someone else's (in a server where you can't manage messages).
4. **On screen:** your own message with images A, B. Remove A in Vinny → A stays gray; hovering A shows the pencil and no trash, and hovering B shows both. Delete the message from the other client → hovering any tile shows no trash. Shift-delete and Clear Message History → the buttons come back as Discord's. MessageLogger off (restart): Remove as Discord.
5. **A tile hovered while its attachment becomes gone:** `MosaicHoverButtons` is its own view, and its props are made by the tile. Remove should go once the row is drawn again (`message_row::set` redraws it). If the bar stays until the mouse leaves, that is the cached view.
- **The reducer's parse picks one of two ways, both keep left-out fields as None [V]:** the reducer gets its update from `+0xd393ea8` (2072 bytes), which first runs `+0xd3e3994` over the JSON and gets a bitmask of the keys present (`w28`, u16 at its result `+0x30`).
  - Bit 5 set [G: the JSON has a full message's shape]: parse as a whole Message (`+0xd3e0ec0`), then build the update from it, each field only if its key was there: bit 0 → content (`msg+0x1d8`), bit 1 → embeds (`+0xdc3a5f0(msg+0xb8)`), **bit 2 → attachments (`+0xdc3929c(msg+0xa0)`, stored at update `+0xe0`, `+0xd39440c..+0xd394418`)**; a key not there → `-1` (`+0xd394074..+0xd394094`). If that parse fails, the second way runs.
  - Otherwise: `+0xd3e0dcc` → MessageUpdate's visitor (above), its body copied to update `+0x68..` (`+0xd393ff4`, 0x148 bytes): left-out fields are `-1` there too.
  - So MessageLogger's full JSON with `"attachments": [...]` (or `[]`) replaces the list, and DeArrow's/ValidUser's partial ones (no `attachments` key) keep it.
- **Wiring (main session):** plugins boot on Vinny's thread while the hooks are still going in, so `require_events` asks `inject::ready()`, which waits (at most 5 s, once) for `inject::install`'s result and also needs `gateway::PARSE_HOOKED`.

## Stickers and custom emoji (agent 7)
(agent 7, 2026-12-19, static reading of stable 2.0.101652 only, nothing seen live. Offsets from vmaddr 0x100000000; guards are `vinny-locate --hash`. [V] read in code, [L] seen live, [G] guess.)

### Stickers: already under the box id setter Vinny wraps [V]
- **Agent 3's "stickers have no box id" and agent 2's "`+0x28591ac` is the sticker picker" are wrong.** `+0x28591ac` `(0x28591ac, 0x285a5f0, 0x6b8e5983a9602fcc)` is `discord-desktop-expressions/src/ui/accessories/stickers.rs` (lines 166, 212): the chat sticker accessory.
  - It names a box `sticker-{i}` (template `0x137e1750` = `\x08sticker-\xc0\x00`, through another setter `+0x73b7cc0`), then calls **`+0x85c4324` at `+0x2859610`** with template `0x137e175b` (`\x06media-\xc0\x01-\xc0\x00`, the tile's) and the arguments `[&x0 (Display +0xdcc6a9c), &(x1 + 0xbb8) (Display +0xddde504)]`: **`media-{message id}-{3000 + sticker index}`**.
  - Every call after that (`+0x73f1fcc`, `+0x73f2234`, `+0x73f1be8`, `+0x73b7350`, `+0x28c1b0c`, `+0x6b275c8`, `+0x28c1a84`, `+0x742eda4`, `+0x73f1da0`, `+0x6a918f8`, `+0x73f20a0`, `+0x28b741c`, `+0x28b7300`, `+0x86977cc`, `+0x860c408`) is a setter on the same handle (each makes the El unique with `+0x8f3bb7c`/`+0x8688f00` and returns it; none makes a new box). The picture is then added to that same box: `sticker-image-{}-{}` (`+0x29046e4` → `+0x85c457c` at `+0x2859f50`) or `lottie-{}-{}` (`+0x2904824` → `+0x85c457c` at `+0x2859cd8`), or `+0x85c44e8` at `+0x28598f8`; the box is returned (`x19`). So the image, APNG/GIF frames and Lottie paint inside the gray box's effect group.
  - The message id: the accessory builder `+0x28ac510` `(0x28ac510, 0x28ac5c8, 0x691b2368258ef35c)` (registered by `discord-desktop-expressions/src/lib.rs:116`, `+0x28095b8`) gets the message data in `x1` (stickers at `+0xf0`/`+0xf8`, 0x28 each, as `link_stickers.rs`; id `[x1+0x1e8]` at `+0x28ac564`) and puts the id at closure `+0x28` (vtable `0x187d8a00`). The closure `+0x28a33a0` `(0x28a33a0, 0x28a3470, 0xa0c409f7b40b9210)` passes `&id` and index 0 to the loop `+0x28b7578` `(0x28b7578, 0x28b766c, 0x9d673cb0de688944)`, which calls `+0x28591ac(x0 = id, x1 = index, x2 = 0x90-byte item)` per sticker.
  - It is the chat path: FakeNitro's read watchpoint (§ FakeNitro Transform, [M]) saw row_body `+0x55fd97c` → … → `+0x28d2530`, inside `+0x28d2378`, whose only caller is `+0x29d0c2c`, whose only caller is `+0x28ac510`.
- `+0x5644208` (row renderer) reads the sticker for the row's accessibility text ("Sticker, {stickerName}", "Error loading sticker", i18n `+0x9570454`/`+0x9571e78`, results through `+0xba89598`/`+0xba887b0`) [V]; it never calls the box id setter [V], so that it builds no sticker box is [G].
- Embeds use `+1000` the same way (`+0x5690ddc`: `add x2, [x20+0x8f8], #0x3e8`).
- **So `deleted_media.rs` already grays a deleted message's stickers** (`media-` parsed, `deleted(msg)`). Now explicit: a second number ≥ 3000 is `Item::Sticker`, gray only while the message is drawn deleted (Vencord's `.messagelogger-deleted [data-type="sticker"]`; in colour with the highlight toggled off), never through `gone_at`. The four functions above are in `RELIED`. Hover: the effect probe, as for attachments.
- [G] A Lottie sticker animates by notifying its own view (`+0x29520e8`, "chat-sticker.lottie", an `Entity<…>`); each frame's paint goes through the row's paint and the effect probe, so it stays gray/colour per frame. lldb: with a deleted Lottie sticker on screen and the mouse away, `b +0x93fe2e0` must keep hitting with `f32 [x2+0x78] == 0`.

### Custom emoji: gpui's own `grayscale` on the `Img` [V]
- The gpui-pre `Img` (0x560 bytes; constructor `+0x9b1f4e4` `(0x9b1f4e4, 0x9b1f59c, 0xbc2705603249b4a4)` stores `strh 1, [+0x530]`: object fit 1, **grayscale `+0x531` = 0**).
  - Div paint `+0xa004ba4` `(0xa004ba4, 0xa004e08, 0x2a82592f0b687afe)` passes `&Img+0x531`, `&+0x530`, `&+0x538` into its closure env (E+0x30/+0x38/+0x40 → C+0x50/+0x58/+0x60 in `+0xa0a0220`); the image fill `+0xa0ac858` `(0xa0ac858, 0xa0ad0e8, 0x6b04d06a6eb0dd6f)` gets them at `x22+0x38/+0x40/+0x48`: `+0x40` (= `+0x530`) goes to object fit `+0xa0bc400` (`ldrb; cmp 1/2/3`), `+0x48` (= `+0x538`) is the Option tag (`ldr w; cbz`), and **`ldrb w6, [x22+0x38 → Img+0x531]` at `+0xa0ace60` is `paint_image`'s `grayscale`**.
  - `paint_image` `+0xa105d68` `(0xa105d68, 0xa1068f8, 0xdc346935b66ab0cf)` stores it as the sprite's u32 at `+0x28` (`str w21, [sp,#0x178]`, sprite at `sp+0x150`) and puts the sprite in the scene with `+0x9f03100` `(0x9f03100, 0x9f036c0, 0x68af860cc66bad8a)` (`x0 = window+0xdf8`, `x1 = &sprite`; return `+0xa106768`).
  - Discord's own grayscale setter is `+0x64dd3b8` `(0x64dd3b8, 0x64dd3d0, 0x35fda9ba85b3e0d4)`: `strb w1, [x0+0x531]` + 0x560 move, the twin of object fit `+0x9b430a4` `(0x9b430a4, 0x9b430c0, 0xaebabad0ede7ecfb)` (`strb w1, [x0+0x530]`, callers pass 0/1/2: not a bool). Its 3 callers are gift_accept and conjure, never chat.
- Rich text pictures: leyline's rich text calls `+0x9b430a4` with `w1 = 1` right after building each inline picture with mana's image builder `+0x9658c64`: the icon node `+0x8ed7380` `(0x8ed7380, 0x8ed8360, 0x26528516ba2847e6)` (rich.rs 8365–8487, two picture arms: calls at `+0x8ed7794`, `+0x8ed7b84`), the `image{}` part in `+0x8ec4100` `(0x8ec4100, 0x8ed17b4, 0x87cf02d7b4690aca)` (`+0x8ec91d8`), and the `{}.r{}/live` part in `+0x8eab140` `(0x8eab140, 0x8ec2f30, 0x254dae082bbf190d)` (`+0x8eacdb4`). Which of these a custom emoji takes is [G]; Vinny marks all four, so any picture in a deleted message's rich text goes gray.
- When: rich text is lowered from `+0x8c1fe88` (rich.rs 2423) ← gpui_backend `+0x90bb4c8`/`+0x90bf4b8` ← `+0x9299640`/`+0x9280600` ← row crate `+0x562aa48`, `+0x5664ffc`…; for the body that is inside `Lowered`'s layout (the row draw only builds the leyline tree), so `message_row::drawing()` is None there [G]. gpui-pre's view layout `+0xa119c68` `(0xa119c68, 0xa11b004, 0x813eb8438eb133c9)` (view.rs 629/630) pushes the view's entity on `window+0x2ca0` like paint_view does, so the row is on the stack while its body is lowered [G: push sites V, that the lowering runs under them G].

### Unicode emoji: colour glyphs (what `paint_emoji` does [V]; that chat's unicode emoji take it [G])
- `paint_emoji` `+0xa105708` `(0xa105708, 0xa105940, 0xbf35ef073863e9af)` builds its sprite at `sp+0x80` with **`str wzr, [sp,#0xa8]` (grayscale 0, hard-wired)**, bounds at sprite `+0x30` (origin `d0`, size `s1,s2`, device pixels; scale `[window+0x4130]`), and inserts it with the same `+0x9f03100` (`x0 = x19+0xdf8`, return `+0xa105920`).
- The insert's other callers, `+0xa0bde20` and `+0xa0df400` (discord_surfaces), are left alone.

### What Vinny does (`deleted_media.rs`)
- Build: probe `+0x9b430a4`; when the return is one of `+0x8ed7798`, `+0x8ed7b88`, `+0x8ec91dc`, `+0x8eacdb8` and a known window's entity stack holds a row whose message is drawn deleted, set `Img+0x531 = 1` before the move.
- Paint: probe `+0x9f03100`; returns `+0xa105920` (glyph emoji) or `+0xa106768` (picture with grayscale ≠ 0) in a deleted message's row: remember the logical rect as a hover spot, then grayscale = 0 under the mouse, else 1. The dispatch probe already redraws the row on enter/leave.
- Windows: every insert from those two returns records its window (newest first, 8 at most); the build probe looks for the row on their stacks.
- Guards: emoji ranges are checked on their own (`install_emoji`); a mismatch logs "a deleted message's emoji stay in colour" and leaves the attachment gray working. The frozen-build test (`--ignored`) checks every guard and that each return follows a `bl` to the hooked function.

### Differences from Vencord, and what isn't covered
- **Custom reaction emoji: not grayed.** The reaction pill `+0x285bc4c` (`bar{}-pill-{}-{}`, called from `+0x285b4ac` `reaction-bar`) calls `+0x974e404` three times, next to the blob-mask picture paint `+0x974e480` that hard-wires `paint_image`'s grayscale to 0 [G that the reaction picture goes that way]; it calls no rich text and not `+0x9b430a4`, so no build mark reaches it [V]. lldb: `b <slide>+0x974e480` while a deleted message with a custom reaction is drawn (count hits). Unicode reaction emoji are glyphs and do go gray [G].
- **Glyph emoji anywhere in the deleted row go gray**, also in the author's display name (Vencord's `.emoji` is only on twemoji `img`s, which Discord web doesn't use in names).
- Any inline picture in a deleted message's rich text built at those four returns goes gray with the emoji. If a role icon, server tag or other non-emoji picture grays on screen, recipe 2 tells which return it comes from: drop that one from `RICH_IMAGES`.
- Jumbo emoji: the same icon node with a bigger size (`s11 = [x22+0x94] * scale`) [G]; reply-preview emoji go through rich text too [G] (Vencord grays both, the class being on the whole `li`).

### Unproven, and how to check (lldb, counts only)
1. The build mark lands: with a deleted message holding a custom emoji on screen, `br s -a <slide>+0x9b430a4 -c '$lr == <slide>+0x8ed7798 || $lr == <slide>+0x8ed7b88 || $lr == <slide>+0x8ec91dc || $lr == <slide>+0x8eacdb8'` and print only `p (int)*(unsigned short*)(<window>+0x2ca8)` (stack length; must be > 0) and which return hit. If the stack is empty there, the mark needs `message_row::drawing()` (make it `pub(crate)`) or a hook on `Lowered`'s layout `+0x560f1e4` to know the row.
2. Which return a custom emoji takes: same breakpoint, count hits per return while scrolling one message with one emoji.
3. A Lottie sticker keeps repainting through the effect: `b <slide>+0x93fe2e0`, print `*(float*)($x2+0x78)` only.

### How to test on screen (every other plugin off)
- MessageLogger on; delete a message holding: a sticker (static, APNG, Lottie), inline custom emoji (static and animated), a jumbo emoji message, unicode emoji, a reply to a message with emoji, and reactions.
- Expect: sticker, custom and unicode emoji gray; each back in colour while the mouse is over it, gray again when it leaves; the text stays as MessageLogger draws it; avatars and attachments as before. Role icons and tags by the name should stay in colour (if not, see recipe 2).
- Toggle the highlight off (plain): stickers and emoji in colour (attachments marked gone stay gray). MessageLogger off: everything as Discord draws it.
- loader.log must show "hooked rich text pictures and emoji sprites" and, once, "a deleted message's custom emoji is drawn gray" / "emoji glyph is drawn gray" (no ids, no names).

## Emoji at paint time (agent 8)
(agent 8, 2026-12-19, stable 2.0.101652 frozen build, lldb on the running Vinny (read-only, seconds per attach), nothing installed. Offsets from vmaddr 0x100000000; guards are `vinny-locate --hash`. [V] read in code, [L] seen with lldb, [G] guess. Code: `crates/loader/src/deleted_media.rs` ("Stickers and emoji"), plus `message_row::any_deleted()`.)

### What was wrong with agent 7's emoji part
- **The rich text build mark (FIT `+0x9b430a4` from `+0x8ed7798`/`+0x8ed7b88`/`+0x8ec91dc`/`+0x8eacdb8`) never runs while a deleted row repaints** [L, main session and here]: the rich text is not lowered again on a repaint, and an animated emoji repaints every frame without any rich text code. A mark made at build time also can't follow hover.
- **"Unicode emoji are colour glyphs (`paint_emoji`)" is wrong for message text** [L for "not paint_emoji", V for the picture path]: during a real repaint of the deleted row (slot 580, seen at its row draw `+0x54f94ec`), `paint_emoji` `+0xa105708` was never called. Discord bundles Twemoji as `emoji/{code points joined by -}.svg`: `+0x741c8e0` reads that path back (strip `emoji/` (6 bytes) and `.svg` (4), parse the code points with `+0x7407a70`) [V]; `+0x74074f4` holds the `-` piece next to it [V for the string ref only, the function wasn't read].
- **How rich text turns an icon node's path into a source** (`+0x9286574` `(0x9286574, 0x9286a20, 0x1a59bf7b7b6b8526)`, x0 = the node's path as a small string, called by the icon node `+0x8ed7714` with option byte `0xff`) [V]: no `://` and ending in `.svg` (`+0x9b9d2b0`, which cuts at `?`/`#`), or `data:`, or `local-source://` → for an icon node, `+0x9ba5254` `(0x9ba5254, 0x9ba52c8, 0xf63b79c101510d1d)`, which returns the 32 bytes `{0, path}` as the `ImageSource`: **tag 0 with the small string at `+8`**. A `://` URL goes to `+0x90af208` and on to the URL loader. So a unicode emoji's Img has source tag 0 and `emoji/…svg` at Img `+0x4f8`; a custom emoji in rich text is the URL loader on `https://{cdn}/emojis/{id}.{ext}`.
- Heap check (read-only scan of the 149 MB of malloc regions, 3 s attached, counts only) [L]: 41 inline `emoji/…svg` small strings, 8 of them right after a `0` word (source copies kept in caches; the Imgs themselves live in the element arena). URL-loader sources decoded at Arc `+0x50`: attachments ×10, media ×6, avatars ×2, `emojis` ×2 (custom emoji on the CDN), Discord asset SVGs ×3; **none** was an `emoji/…svg` path, as the decision tree says. Custom emoji loader sources ×5.
- The INSERT probe (`+0x9f03100`) and its return-address filter are gone: sprites from avatars, emoji and stickers all come from the same `paint_image` return `+0xa106768` with the same five callers, so nothing there tells an emoji [L, main session].

### The image fill knows the picture [V, L]
- Every chat picture (avatars, emoji, stickers, the Lottie frames) is painted by gpui-pre's image fill **`+0xa0ac858` `(0xa0ac858, 0xa0ad0e8, 0x6b04d06a6eb0dd6f)`**, called only from `+0xa03167c` `(0xa03167c, 0xa031994, 0xfe247ac06ba3ab76)` (4 calls, x0 = its own stack closure). Live, every hit came from return `+0xa0317a8` [L].
- **x0 = closure C, x1 = window** [V]. `[C]` = the `Img` (`ldr x19, [x0]`, `+0xa0ac888`); `[C+0x38]` = &Img `+0x531`, the grayscale byte (`ldp x25, x8, [x22, #0x30]` at `+0xa0acc48`, kept at `sp+0x10`, then `ldrb w6, [x8]` at `+0xa0ace60` = `paint_image`'s `w6`); `[C+0x50]` = &the box, 4 f32 logical window pixels (`ldp x24, x28, [x22, #0x50]` at `+0xa0acc58`, `ldr q0, [x24]` → `paint_image`'s x1). Live: `[C+0x38] == [C] + 0x531` and `[C] + 0x530` (object fit) == `[C+0x40]` on every hit [L]. `[C+0x50]` live: see "Decision replay".
- **The Img's source is at Img `+0x4f0`** (32 bytes; the constructor `+0x9b1f4e4` copies it there) [V]. Tag 4 = `ImageSource::Custom(Arc<dyn Fn>)`: word 1 the Arc, word 2 its vtable [V, L]. Lottie frames are tag 3 (a new render image each frame) [L].
  - **Custom emoji: vtable `+0x18c994e0`** (closure size 0xd8, call `+0x8a250b0` → `+0x8a1ab78`, mana-image media.rs:716). Stored only by `+0x8a0bb7c` `(0x8a0bb7c, 0x8a0bcac, 0xb59d4cb1466a92d3)` (`adrp/add` at `+0x8a0bc58`), whose only caller is `+0x8a4cc5c` `(0x8a4cc5c, 0x8a4cce0, 0x3e423558e810a008)`: the custom emoji request (CDN domains, the emoji id at `+0x90`, size, animated flag), reached from the emoji picker, emoji popout, voice effects, welcome screen and "{name} Emoji" code [V]. The deleted test message's animated custom emoji repainted with it, 874 times in 90 s [L].
  - **URL pictures: vtable `+0x18d53bb8`** (size 0x90, call `+0x9b7d9cc`), stored only by `+0x9ba7244` `(0x9ba7244, 0x9ba7358, 0x906c64c3a671b384)` (`adrp/add` at `+0x9ba7308`). Its closure keeps the URL as a 24-byte small string at closure `+0x40` (Arc `+0x50`) [V, L: the heap scan decoded https URLs there]. Avatars (40, 48), 14×14 badges, a 240×180 attachment, a sticker and a 22×22 picture in the deleted row all used it [L]; that 22×22 one is most likely the message's still custom emoji on the CDN `/emojis/` URL [G].
  - **Paths: tag 0**, the small string at source `+8` (Img `+0x4f8`) [V]; a fill of a tag-0 `https://…/collectibles-shop/…` picture decoded that way live [L].
  - The small string (as `+0xa149884` reads it): tag ≤ 0x17 = inline (tag = length, text at +1); 0x18 = static (`ptr` +8, `len` +0x10); 0x19 = `Arc<str>` (text at `ptr + 0x10`) [V].
- Discord's own grayscale setter `+0x64dd3b8` is called only by gift_accept (`+0x12ea5bc`) and conjure's browser (`+0x2c96418`, `+0x2cde1d0`) [V]: an emoji's grayscale byte is always 0 from Discord, so Vinny can set it back to 0.

### Rows and views at paint [L]
- Stack (slots only) at the animated emoji: `… 983, 580, 1089`; at the deleted row's still pictures: `… 983, 580`. 580 is the row (its row draw ran during the capture), 1089 the animated emoji's own view, which repaints every frame while the row doesn't (no row draw in 3 s while it animated).
- So `painting_row` finds the row for both, and the hover redraw must notify the view on top (1089) as well as the row; `Spot.view` already holds it.
- **Bug fixed: `remember` dropped a row's spots by row alone.** View 1089 painting every frame removed every spot of row 580 older than 30 ms (attachments, still emoji): their hover redraw could never fire. Spots are now replaced per (row, view). `OVER` keeps the whole spot, so leaving it redraws exactly that row and view.

### What Vinny does now
- One probe at `+0xa0ac858` (`picture`), checked on its own (`install_emoji`; a mismatch logs "a deleted message's emoji stay in colour" and attachments and stickers still go gray):
  1. Three plain loads: `[C]`, the source tag (0 or 4), `[C+0x38] == Img + 0x531`. Every other picture (the Lottie's frames are tag 3) stops here.
  2. If the byte is 0 and `message_row::any_deleted()` is false (an atomic kept under the looks' lock; true only while some look is deleted, or the research fakes are on), stop: Discord paints as it would (D25).
  3. Emoji: the custom emoji loader; or the URL loader, or a tag-0 path, whose text is `emoji/<hex>(-<hex>)*.svg` exactly or `http(s)://{host}/emojis/{digits}.{ext}[?…]`. The small string is loaded directly (the source is alive); out-of-line text (every https URL) costs one `safe_read`, only while something is deleted.
  4. In a row drawn deleted (`deleted_row`: the innermost known row on the stack, its look `drawn_deleted`): remember the box `[C+0x50]` as a spot, and set the byte to 1, or 0 with the mouse in the box. Anywhere else: 0 (only written when it differs). Logs once "MessageLogger: a deleted message's emoji is drawn gray".
- Guards (all must match, and `+0xa0ac858` must be `hookable`): the fill, its caller, the div paint `+0xa004ba4`, `+0xa0a0220`, the Img constructor, `paint_image`, both loaders' makers and calls, `+0x8a4cc5c`, `+0x741c8e0`, `+0x74074f4`, the icon node `+0x8ed7380`, `+0x9286574`, `+0x9ba5254`, `+0x9b9d2b0`, `+0x90af208`, the small string reader `+0xa149884`, `paint_view` `+0xa118e98`. At install both vtables are read in memory: size and call must be as above. The `--ignored` test also decodes the two `adrp/add` pairs, the vtables in the file and the four closure loads.

### Decision replay (lldb, read-only)
- Script: `vinny/Research/lldb_emoji_decide.py` (`/usr/bin/python3 lldb_emoji_decide.py /Applications/Xcode.app/Contents/SharedFrameworks/LLDB.framework/Resources/Python <pid> <seconds>`). Read-only. It replays the decision at `+0xa0ac858` and prints counts per paint: class (custom-emoji / emoji-path / the URL's first path segment with digits as `#`), the `[C+0x38]` check, the grayscale byte, the box size at `[C+0x50]`, the sprite size and grayscale at the next insert from `paint_image`, the top two stack slots, whether a row drawn during the capture is on the stack, and any `paint_emoji` call. No ids, no URLs.
- **Not run against a repaint**: from 20:45 on Vinny drew nothing (0 % CPU; four CPU-gated 4 s attaches between 20:59 and 21:03 saw no picture paint). `sample 42265 1` at ~21:05: the main thread waits in `NSApplication nextEvent` → `mach_msg` (idle, not stuck). So `[C+0x50]` as the box, the 22×22 picture's `emoji/…svg` path, and the whole decision are not seen live yet. To check (Vinny showing the deleted test message, mouse away): run the script for 5 s while the animated emoji animates, then move the mouse over the message once during a second run. Expect `custom-emoji-loader … C+0x38 ok … box (22, 22) … sprite (22, 22)` under slots `580, 1089`, and for the row's still pictures `url-loader:cdn-emoji` / `path:emoji-path` with `row drawn on stack`; avatars and badges must show another `url-loader:url:…` class.

### Not covered, or different from Vencord
- **Reactions** [G]: Vencord grays them (its class is on the whole `li`, and reaction pictures are `.emoji`). Here they gray only if they paint through the image fill with these loaders; agent 7's guess is that the reaction pill paints through mana's blob mask `+0x974e480` instead, which this probe never sees. Needs a deleted message with reactions.
- **Role icons that are a unicode emoji** [G]: if a role's icon is the same `emoji/…svg` asset, it goes gray in a deleted message's header (Vencord's `roleIcon` isn't `.emoji`). Needs a server with such a role.
- **Hover is geometric** (mouse inside the box), as for attachments.
- Emoji painted by other code than the image fill (none seen in chat) stay in colour.

### How to test on screen (every other plugin off; replaces agent 7's list)
- loader.log: "hooked the image fill: MessageLogger draws a deleted message's emoji gray, in colour while hovered", and once a deleted emoji paints: "MessageLogger: a deleted message's emoji is drawn gray". The old "hooked rich text pictures and emoji sprites" / "emoji glyph" lines are gone.
- Delete (from the other client) a message with: a unicode emoji, a still custom emoji, an animated custom emoji, a jumbo emoji-only message, a reply to a message with emoji, reactions (unicode and custom), and in a server a header with a role icon and a clan tag.
- Expect: every emoji in the message gray; each in colour only while the mouse is on it, gray again when it leaves (the animated one keeps animating gray); avatar, name colour, role icon, clan tag, decoration in colour; attachments and stickers as before (each hovered on its own, also while an animated emoji in the same message animates).
- Toggle the highlight off: emoji in colour. Clear Message History or MessageLogger off (restart): Discord's own look.
