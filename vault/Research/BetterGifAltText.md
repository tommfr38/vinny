# BetterGifAltText

Port of Vencord's: a GIF's alt text is "GIF - happy dance gif" instead of "GIF". `crates/loader/src/gif_alt_text.rs`, `crates/vinny/src/plugins/better_gif_alt_text.rs`, stable 2.0.102170. [V] read in the code, [L] seen live, [G] a guess.

- [V] A chat picture's tile is made by `+0x6782a20` (still, picture = x2) or `+0x677e368` (moving, picture = x2). With an empty alt text and a GIF (`+0xd24a8dc`: a GIF embed that plays, or the picture made from one) both set the label "GIF" (translated).
- [V] Each moves its state away in one place: `+0x670b064` (0x168 bytes: alt text `+0xf0`, label `+0x108`) and `+0x670afd0` (0x3e0 bytes: a copy of the picture first, alt text `+0x368`, label `+0x380`; `0xff` = no label).
- [V] A picture (0x2d8 bytes) has its GIF record at `+0x1e8` (`+0xd23d324`); it starts with the embed's address (else the media's), which is what the web client hands Vencord as `original` (`href` of a GIF embed, read in the public web bundle, 2026-12-28).
- [V] What the texts do, in `mana_gpui`'s ImageLoadingOverlay (`+0xa10483c`): the label is written on the tile only when the picture failed to load; the alt text becomes the accessibility label of an image element. There is no tooltip.
- [V] With "GIF" Phoenix leaves the alt text empty, so a screen reader gets nothing; the web client says "GIF". Vinny fills both.
- [L] None of that is what a screen reader gets, seen 2026-12-28: a Tenor GIF is one button named "GIF", with no image under it. [V] The moving tile's function (it also makes the still tile) takes that name from the app's shared words (`+0x92250ac`, `+0x30`) and hands its place to `+0x66da140`, which makes the button over every chat tile and names it in `+0x6697d34`. Its first argument is a list of places: name 1, picture 2. [L] For a GIF there: name "GIF" (fixed text), picture kind 4 (`+0x2d2`), address known. Vinny gives that function another name. [V] The function copies it, and a fixed text is never freed.
- [V] The ALT button gets its text separately, before this, so GIFs don't get one.
- The text is Vencord's `altify`, with its own patterns.

## Differences from Vencord
- Only GIF embeds and links. Vencord's other patch is on the zoomed picture; there an uploaded .gif keeps "Image" here.
- A GIF outside a message's own tiles (`+0x6755474`, drawn by `gate.rs`) also takes "GIF" from the shared words and keeps it.
- After 4096 different GIFs in one run, new ones keep "GIF" until a restart.

## To check on screen
1. A Tenor GIF in the chat, plugin on: Accessibility Inspector (or VoiceOver) on it reads "GIF - ...". Off: "GIF".
2. The same GIF with GIFs not playing by themselves (the still tile).
3. A GIF that can't load shows the text on its tile.
4. No ALT button on GIFs; a picture with a real description keeps it.

Seen on screen (2026-12-28), read from the accessibility tree: a Tenor GIF's button is "GIF - rickroll roll rick ..." with the plugin on and "GIF" off. Not seen: a still tile, one that failed to load.
