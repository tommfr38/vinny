# ImageFilename

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/image_filename.rs`, `crates/vinny/src/plugins/image_filename.rs`, `panel.rs` (`bubble_over`).

- Phoenix has no such tooltip [G: none found].
- Vencord's rule for the text: the file name; the whole address for tenor, giphy and imgur or with `showFullUrl`; only png, jpg, jpeg, gif, webp, avif otherwise.

## Attachments

- The picture tile `+0x677c6d8`: x0 = message id, x1 = place in the message's attachments, no stack arguments, returns a box [V]. It is wrapped and the box gets a tooltip child.
- The address is `attachments[place].url` from the message's JSON, read off the draw (`asked.rs`).

## Embeds

- One media struct goes through all the builders. `+0x6757a64` reads its addresses: a `String` at +0x20, an optional one at +0x50 (capacity all ones: none) with another at +0x80 [V]. Which field is which address wasn't read.
- Wrapped, each returning one box [V]: `+0x6759e34` (a rich embed's picture, media = x0), `+0x6755474` (video and GIF embeds, media = x2), `+0x677d728` (two stack arguments) and `+0x677d770` (the two ways into the chat's picture builder `+0x67845cc` for a linked picture, media = x2).
- The first `https` address that has a title wins, with Discord's picture proxy undone (`images-ext-…/external/…/https/…`). In a video player only a GIF site's address counts, so a video's thumbnail gets none.

## Differences from Vencord

- A rich embed with several pictures (the gallery, `+0x66187d0`) gets no tooltip: its tiles are built apart and weren't hooked.
- The full address of an embed may be the proxied one's original without its query, not the message's own text [G].
- The bubble is inside the top of the picture, not above it. A text over 40 characters wraps inside the picture; its end is cut off on a low picture.
- Forwarded messages' pictures get none [G].

- Known fault: if the list is scrolled while the mouse stays on a picture, its bubble stays until the mouse has been on that picture again (gpui's hover style isn't refreshed).

Seen on screen 2026-12-28: an attachment, a linked png, a giphy link (whole address), `showFullUrl` on both, off = gone at once. Not seen: tenor, rich embeds, videos.
