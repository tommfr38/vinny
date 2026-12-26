# Media Plugins: BlurNSFW (stable 2.0.102170)

**Seen on screen 2026-12-27; what was and wasn't: [[Media and Call Plugins]].** Where this note says nothing was seen, that was before the test.

**Status 2026-12-26: built, unit tests and frozen-build guards pass, not seen on screen.** Code: `crates/loader/src/blur_nsfw.rs`, `crates/vinny/src/plugins/blur_nsfw.rs`. The old port (renaming files to `SPOILER_`) is gone; no message data is changed. **[V]** read in the frozen build, **[G]** guess. Offsets are from the image base; hashes are in the code.

## What Vencord does
- `filter: blur(Npx); transition: filter 0.2s` on a message's `imageContainer` and `wrapperPaused` (a paused video), `blur(0)` on `:hover`.
- Only if the channel is `nsfw` and neither its id nor its `parent_id` is in `ignoredChannels`. `blurAmount` 10, at least 0.

## Discord's own blur
- [V] `+0x7d5b7c4 (box, px) -> box` sets a content blur on a leyline box: style part `+0x70` = there, `+0x74` = px. Discord uses it itself with 96 and 200 px, and in its developer stories.
- [V] Lowering `+0x9caf2c0` and the div builder `+0xeccf8e4` carry it into the same group element as the saturation of [[MessageLogger Media]]. The builder multiplies it with a number kept per thread (key `+0x1a3be0f8`, read by `+0xa73df64`); [G] that is the zoom. On one of its two ways it cuts it to 532 / pixel scale. Which way a tile takes isn't known; Vinny recognises both results.
- [V] The group's paint is `+0x9daf964 (window, &bounds, &effect, &closure)`: blur at effect `+0x74`, saturation `+0x78`. Logical px times the window's scale `+0x43b8`.
- [V] Where Discord makes room for the spread it uses 3 x the blur, at most 1024 device px. So the number is a sigma, as CSS' `blur()` ([G] that the shader takes it as one).
- [V] The visible part of what paints is the last entry of a list at window `+0x2e60` (room), `+0x2e68` (pointer), `+0x2e70` (length), 16 bytes each.

## How it works
1. **Which messages.** The message renderer `+0x67317a0` is probed. x0 = item, its message at `+0x7e0`; there id `+0x1f8`, channel `+0x200` [V: the renderer compares the two for a thread's first message, and the JSON writer `+0xe6b33ec` writes `channel_id` from it]. x5 = session. Chat, and three more places through `+0x3d74104`, use this renderer.
2. **Age-restricted?** The channel's record in the cache: server `+0x0`, parent `+0x10`, type `+0xbc`, nsfw `+0xbe` ([[Show Hidden Channels - Page]]). A thread (10, 11, 12) also counts if its channel does. No server: never. The renderer takes the same lock itself further on [V], so it is free at its start. An answer is used for 1 s.
3. **Blur.** The box id setter `+0x916ca70` is replaced. After `media-{message}-{n}`, `embed-image-…` and `embed-placeholder-media-…` Vinny calls Discord's blur setter. Not stickers (n from 3000), files, audio. Tiles name their boxes this way in `+0x677c6d8`, `+0x67845cc` and `+0x67838e0`, embeds in `+0x6759e34`, `+0x66d60c8` and `+0x675a4c4` [V].
4. **Hover.** The group's paint is replaced. Vinny's groups are told from Discord's by 0.0137 px added to the blur. The blur in the paint's own copy is lowered by CSS' `ease` over 0.2 s, turning back part-way as CSS does. At 0 the saturation is 0.999, so that it stays a group, as its prepaint was. The visible part is cut to the box meanwhile, else the blur would lie over what is beside it.
5. **Redraw.** After each window event the picture under the mouse is looked up; if it changed, both rows are drawn again, and every 8 ms while one fades.

An embed's picture box can hold a `media-` box: only the outer one is blurred.

## Different from Vencord
- A playing video is blurred too while the mouse is elsewhere; Vencord blurs only a paused one. If Discord paints a playing video outside the group it is not blurred [G].
- What lies on the picture (play button, ALT, Discord's "Spoiler") is blurred with it.
- The blur is cut off at the box's straight edges, not at round corners. It fades out there, so little should show.
- More than 200 px counts as 200.
- `ignoredChannels` compares whole ids; Vencord finds an id also inside a longer one.

## Unsure
- That a channel's change of the age restriction shows at once: a row has to be drawn again after it.
- That Discord moves the mouse position away when the mouse leaves the window; if not, the last picture stays clear.
- A picture under a dialog or popout counts as hovered while the mouse is over it.
- That nothing turns groups off. The paint asks `+0xa9dd81c` first and paints without effects on a no. MessageLogger's gray goes the same way and was seen working.

## To check on screen
In a channel marked age-restricted: one picture, several in one message, a GIF, a video paused and playing, a link's picture, a sticker (stays clear), a file (stays clear), a Discord spoiler. Hover each, click each (viewer opens, clear). A thread of it. The same pictures in an ordinary channel and a DM. Options 0, 3, 40; the channel's and the category's id in the list. MessageLogger off, and on with a deleted picture. Zoom at 125 %.
