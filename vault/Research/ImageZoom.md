# ImageZoom

Stable 2.0.102170. [V] read in the binary, [L] seen live in the debugger, [G] a guess. 

Code: `crates/loader/src/image_zoom.rs`, `crates/vinny/src/plugins/image_zoom.rs`; the menu goes through `picture_menu.rs`, with `Line::ViewlessCheck` in `menus.rs`.

## Discord's viewer

- `+0x4a2c910` makes the picture's box [V]: x0 = the viewer, x1 = four numbers (left, top, width, height, before Discord's zoom), x2 = a kind, x3 = the video's entity if any, x4 = window, x5 = context, s0 = opacity; an element through x8, placed absolutely in its parent. Hooked.
- The viewer's media: list at +0x218, count +0x220, index +0x4f8, 0x2f8 bytes each [V]. Its own zoom is at +0x55c (1: none) [V]. Zoomed in, `+0x49de2a0` ("media-viewer-pan") lets you drag the picture [V].
- A click on the picture zooms in or out, and so does the button in the bar [G: read, not tried].
- `+0xaa007c0` is gpui's `paint_image`: x2 = where the picture goes, x4 = the image, x5 = the frame [V]. The frame is 0 for a GIF file too [L]: gpui decodes it as a stream, and each frame is a new image with the same stream at +0x18 (0 on a still one [L]), its own number at +0x1a0 and one frame at +0x1a8 [V: the painter replaces the stream's tile when the number changes, "a stream frame has no pixels"]. A frame (0x38 bytes) has its pixels at +8, their length at +0x10, width and height at +0x18 [V; the length fits the size on still pictures, L]. Hooked.
- Video frames go through `+0xa9dc040`: x1 = where, x2 = the source, whose word at +0x1c says what it is [V]. A Tenor GIF: 10, a `CVPixelBuffer` whose pointer comes first [V], painted at the very place of the picture's box [L]; about every second paint has a new one [L]. Hooked.
- Both hooks read one flag and go on unless a lens is on screen.

## How it works

- The picture's box and a transparent one of Vinny's over it go into one box that covers their parent. gpui tells the transparent one of a press, so buttons and arrows over the picture keep theirs, and its hitbox says where the picture is in the window.
- While the button is held an AppKit monitor has the mouse and the wheel. The lens is an `NSView` with its own layers over Discord's view. Moving it moves layers; Discord draws nothing.
- When the button goes up, Discord is told that it went up far outside the window. Its click-to-zoom doesn't fire, as in Vencord, where the picture no longer takes clicks. The zoom button still works.
- The picture is loaded in its own size when the viewer opens, and let go within seconds after it closes. An attachment comes from Discord's CDN, anything else from the address on Discord's own servers. No other server is ever asked.
- What moves shows each frame as Discord paints it: a copy of a GIF file's pixels, or of the video's buffer. So it is as sharp as what Discord decoded. A press asks for a redraw, so the current frame is there at once.
- New zoom and size values are saved when the button goes up, not at every turn of the wheel.

## Differences from Vencord

- `zoom`, `size` and `zoomSpeed` are text boxes, not sliders: Vinny's page has no sliders. In the picture's menu each is a submenu with the marks of Vencord's slider.
- No lens while the picture is zoomed in with Discord's own button: dragging moves the picture then.
- The mouse wheel with shift works with a normal mouse too. In Vencord on a Mac it doesn't, because macOS turns it sideways.
- No grey glow inside the lens's edge. Vencord's is only visible past the picture's edge.
- Zoom ends at 1000 and size at 10000; Vencord has no end.
- Videos have no lens, in Vencord neither.
- Vencord keeps the viewer's buttons from hiding while Discord's zoom is on. Not ported.
- Pressing a key while the button is held (Escape, the arrows) takes the lens away.

## To check on screen

Send a large photo and an animated GIF file in the test server, and pick a GIF from the picker. Plugin on.

1. Click the photo, hold the button on it: a round lens with a grey edge, the point under the mouse in its middle, sharper than the picture.
2. Move while holding: it follows without lag. Leave the picture: gone. Come back: there again. Let go: gone; the viewer stays open and doesn't zoom.
3. Hold and scroll up: zooms in. Scroll down: out, never under 1x. With shift: larger and smaller, with a mouse and a trackpad.
4. Let go, hold again: same zoom and size; the plugin's settings show the new numbers. With `saveZoomValues` off: back to the saved ones.
5. `invertScroll` off: scrolling up zooms out. `square` on: a square. `nearestNeighbour` on, zoom 20: hard pixels.
6. Right-click the photo in the viewer: at the end Square Lens and Nearest Neighbour with boxes; Zoom, Lens Size and Zoom Speed open the marks. Each does what it says; the boxes show it the next time.
7. The GIF file: the lens moves in step with the picture.
8. The GIF from the picker: the same. A video: no lens, Discord as always.
9. The zoom button: zooms and drags as always. Back to normal size: the lens again.
10. The arrows with several pictures, the X, a click beside the picture: as always. Hold, press Escape: viewer and lens gone.
11. Discord's zoom at 125%: the lens still has the point under the mouse in its middle.
12. A linked picture from another site (embed): a lens.
13. Plugin off: a click on the picture zooms as before, and the menu's group is gone.

Seen on screen 2026-12-28: the lens on a still picture, following the mouse, zoom by the wheel and saved, size with shift (the flag set by the debugger), Square Lens in the menu. A GIF file's lens stood still and a Tenor GIF had none; both fixed and seen again, moving (2026-12-29).

Not seen: "Invert Scroll" off, Escape while holding, the viewer's zoom button and arrows, a video, an embed's picture, and Discord's zoom at 125%.
