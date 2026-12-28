# ImageFilename

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/image_filename.rs`, `crates/vinny/src/plugins/image_filename.rs`, `panel.rs` (`bubble_over`).

- Phoenix has no such tooltip [G: none found].
- The picture tile `+0x677c6d8`: x0 = message id, x1 = place in the message's attachments, no stack arguments, returns a box [V]. It is wrapped and the box gets a tooltip child.
- The address is `attachments[place].url` from the message's JSON, read off the draw (`asked.rs`).
- Vencord's rule for the text: the file name; the whole address for tenor, giphy and imgur or with `showFullUrl`; only png, jpg, jpeg, gif, webp, avif otherwise.

## Differences from Vencord

- Attachments only. Pictures and GIFs that are embeds are built elsewhere and get no tooltip.
- The bubble is inside the top of the picture, not above it, and a narrow picture may cut a long name [G].
- Forwarded messages' pictures get none [G].

Not seen on screen: all of it.
