# FixImagesQuality

Stable 2.0.102170. [V] read in the binary, [L] seen live in the debugger, [G] a guess. **Nothing about the hook is [L] yet**: two passive looks (18 s each) saw no picture being prepared; the probe below needs a channel to be opened.

Code: `crates/vinny/src/plugins/fix_images_quality.rs` (the address), `crates/loader/src/image_quality.rs` (the hook).

## How Discord makes a chat picture's address

- One function, `+0xd34f714` [V]: `(x8 out String, x0/x1 address, x2 &size, x3 &box, x4 animated, x5 &allowed sizes, x6 mode, x7 bool, s0 scale)`. It takes the attachment's proxied address and adds `format=webp`, `quality=lossless` (PNG and WebP, not animated) and `width`/`height`.
- `x2` is the picture's own size: known or not, width, height (three u32). The size asked for is what fits the box (550 x 350 in the chat, set by `+0x7aed9cc`) times the screen's scale, at most 4096 [V].
- `x4` is 1 for the moving version of an animated picture and 0 for its still and for all other pictures [V]. `x6` is 2, or bit 5 of the attachment's flags (animated) [V].
- It has 19 callers, all in the code that lists a message's media: attachments and plain embeds (`+0xd2441a4`), an embed's picture (`+0xd202d94`), forwards, app components [V: the calls; G: what each list is for]. No avatar, emoji or sticker address goes through it [V: no such caller].
- A second one, `+0xd35bd30`, makes the media viewer's addresses. The attachment list calls it too, but only when its options' word at +0x30 is set, and the chat's options leave that 0 [V]. Left alone.
- A click on a picture finds it by its place in the message, not by its address (`+0x3d3e858`) [V], so a changed address doesn't stop the viewer from opening [G until seen].

## What the plugin does

- `+0xd34f714` is replaced. For a PNG, JPEG, GIF, WebP or AVIF under `/attachments/` on Discord's two media hosts, whose size is known, it answers with Vencord's `getSrc`. Everything else goes to Discord's own function.
- Default: no `width`, `height`, `format` or `quality`. Over 2,400,000 pixels (Vencord's 2000 x 1200) the size is scaled down to that many.
- `originalImagesInChat`: the same on `cdn.discordapp.com`, no limit.

## Memory

- Discord shrinks a decoded picture to the size it is wanted in (`+0xa5941c8`: x2, x3 = that size) before it is kept [V]. If the chat always gives that size [G], what stays in memory is the same with the plugin on and off, and only the decoding costs more for a moment.
- By calculation, 4 bytes a pixel, at scale 2: Discord's largest chat picture is 1100 x 700 = 3.1 MB. With the plugin at most 9.6 MB while decoding (Vencord's limit). With `originalImagesInChat` there is no limit: a 4000 x 3000 photo is 48 MB while decoding.
- So 20 large pictures: 62 MB off; 62 MB on if they are shrunk, up to 192 MB if they aren't. **Not measured.** The probe adds up what is kept (`KEPT BYTES`).
- Not looked at: how many frames of a full-size GIF are kept.

## Differences from Vencord

- Only pictures Discord can decode unconverted. A HEIC or another format stays converted by Discord; Vencord asks for it as it is, which shows nothing in a browser.
- The type is told by the file's ending, since Discord's function isn't given the content type. A picture without an ending stays Discord's.
- `animated=false` is also asked for a PNG, WebP or AVIF that doesn't move: Discord's function doesn't say which of them could.
- A picture without a known size stays Discord's.
- The media viewer isn't touched. Vencord loads the original there; in Vinny ImageZoom does that for its lens.
- Vencord's box about the behaviour and the caveats is in the option's description: Vinny's settings have no such box.
- Works without a restart, but a message already prepared keeps its picture until it is prepared again, for example when the channel is opened again [G].

## The probe

`fiq_p.py` (scratchpad): counts each kind of request with its sizes, format and host, and what is decoded and kept. No address, id or text. It works with the plugin on and off.

- `SIZED from +…`: the hook's place is the right one. No such line while pictures appear: it isn't, and the plugin does nothing.
- `ASKED FOR media/attachments .jpg format=webp …`: Discord's. On: `animated=…` only, or `width=2000 height=1200` for a very large one. With the option: `cdn/attachments`.
- `BUCKET from +d244…`: the chat does use the second function; then that must be hooked too.
- `DECODED 4000x2400 wanted in 1100x660`, `KEPT 1100x660`: the memory claim above holds. `KEPT` in the full size: it doesn't.

## To check on screen

Send `fiq_sharp.jpg`, `fiq_large.png` and `fiq_moving.gif` (scratchpad `t10/fiq`) in the test server, each alone, then three pictures in one message. The JPEG has one pixel wide red lines on blue: WebP halves the colour's resolution, so Discord's version smears them. On an ordinary photo the difference is small, because Discord already asks for as many pixels as the screen shows.

1. Plugin off, open the channel, zoom into a screenshot of the JPEG: red and blue run into each other.
2. Plugin on, open another channel and this one again: the lines are clearly apart, or at least cleaner; same size and place.
3. `originalImagesInChat` on, open the channel again: exactly the file's own pixels.
4. The large PNG: shows, same size as before, scrolling stays smooth.
5. The GIF: moves; with another app in front it stops as before. With the option it may go on moving there.
6. Three pictures in one message: none stretched or cut differently from plugin off.
7. A click on each: the viewer opens on the right picture.
8. A video, an avatar, an emoji, a sticker, a linked picture from another site: as before.
9. A forwarded picture and a link to a Discord attachment: shown.
10. Memory: `footprint <pid>` after opening a channel with 20 pictures, off and on.
11. Plugin off, channel opened again: as in 1.

Seen on screen 2026-12-28: pictures sharp with it on and as before with it off, one and several in a message, and the viewer opening on the right one. Not measured: memory (10).
