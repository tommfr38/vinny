# DirectFileDownload

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/direct_download.rs`, `crates/vinny/src/plugins/direct_file_download.rs`, one line in `hover_bar.rs`.

## Phoenix

- Its Download opens the browser: the text preview menu calls open-url `+0x8775cc0` [V]. The message and picture menus have their own Save File / Save Image items [V]; those are left alone.
- A file card's button (`+0x7f62f54`, id `mosaic-hover-download`) sends a `MessagesMsg`, variant `0x87`, with two strings; `+0x7f46ae8` builds it [V]. That it is the only sender of `0x87` is [G].
- The text preview menu's handlers, `(&closure, &id, cx)`, ids `download` and `wrap`: in the chat `+0x66d394c` (address at closure `+0x0`), in the opened view `+0x3d6d790` (strings at `+0x38` and `+0x50`) [V].

## What Vinny does

- `hover_bar.rs`'s three delivers hand variant `0x87` to the plugin; with an allowed address it is saved and Discord never sees the message.
- Both menu handlers are replaced; for `download` Discord gets an empty id, so it only closes the menu.
- Allowed: `https`, host exactly `cdn.discordapp.com` or `media.discordapp.net`. Anything else is Discord's.
- Saved to `~/Downloads` under a cleaned name, through a `.part` file, never over an existing one (`name (1).ext`), marked with `com.apple.quarantine`, at most 1 GiB, off the UI thread. A failure opens the browser.

## Differences from Vencord

- No sign on screen when a file is saved.

Not seen on screen: all of it. A picture tile's own download button (`+0x95eccd8`) was not traced: whether chat pictures show it and what it sends is unknown.
