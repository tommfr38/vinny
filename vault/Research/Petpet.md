# petpet

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-28: `user`, `url`, `image`, `resolution`, `delay` with `no-server-pfp`; "No Image specified!" without a picture; the GIF in the message box, and one sent; off = no such command.

Code: `crates/loader/src/petpet.rs`, `crates/vinny/src/plugins/petpet.rs` (options and GIF). No new hooks: the command goes through [[Command Plugins]], the file through the same way as StickerPaste's.
- macOS draws the frames, off the UI thread. No address, name or id is logged (D15).

Differences from Vencord:
- `image` takes the file from Discord's own field, or the first file waiting in the message box.
- With several given: `url`, then `user`, then the file.
- `resolution` is 1 to 4096. Its description names Vencord's real default, 128.
- Pictures over 64 MB are refused, SVG isn't read, and the smoothing is macOS'.
- A `delay` that isn't a whole number gets a message.

Not seen: whether `delay` changes the speed (the GIF was made, its frames were not timed), `no-server-pfp` on somebody with a server picture.
