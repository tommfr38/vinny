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
- A rich embed's gallery (`+0x66187d0`) builds its tiles apart, with `+0x675a2e8 (media, x1, x2) -> box`, called only from its loop at `+0x64a1ab8` [V]. Wrapped too.
- The first `https` address that has a title wins, with Discord's picture proxy undone (`images-ext-…/external/…/https/…`). In a video player only a GIF site's address counts, so a video's thumbnail gets none.

## Differences from Vencord

- The full address of an embed may be the proxied one's original without its query, not the message's own text [G].
- The bubble is inside the top of the picture, not above it. A text over 40 characters wraps inside the picture; its end is cut off on a low picture.
- Forwarded messages' pictures get none [G].

## Scrolling and removed pictures

- gpui refreshes a hover style only when the mouse moves. So 200 ms after the last wheel event the windows are drawn again (`panel.rs`, `watch_scrolling`), only while ImageFilename or CopyFileContents is on.
- A picture removed before another one moves that one up a place. So an answer is looked up again, at most once a second, when a picture is drawn (`url_at`).

Seen on screen 2026-12-28: an attachment, a linked png, a giphy and a tenor link (whole address), an embed's gallery (made in a test build), `showFullUrl`, a video (none), scrolling, a removed picture, off = gone at once. Not seen: a rich embed's single picture, forwards.
