# DirectFileDownload

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/direct_download.rs`, `crates/vinny/src/plugins/direct_file_download.rs`, one line in `hover_bar.rs`.

## Phoenix

- Its Download opens the browser: the text preview menu calls open-url `+0x8775cc0` [V]. The message and picture menus have their own Save File / Save Image items [V]; those are left alone.
- **A file card's Download** is one of `MosaicHoverButtons` (`+0x95dec48`). Its closure `+0x3ba604c` `(&closure, _, window, app) -> work (x8)`: address (ptr, len) at +0x18; kind at +0x38: 2 saves by itself (`+0x7ed3f94`), and if that isn't possible, or for any other kind, it calls `+0x723ba7c (address, len, window, app)`, what a clicked link does: the "Potentially Dangerous Download" popup, then the browser [V, by lldb].
- Another button (`+0x7f62f54`, id `mosaic-hover-download`) sends a `MessagesMsg`, variant `0x87`, with two strings; `+0x7f46ae8` boxes it [V]. Of the boxer's 29 direct callers only the card writes `0x87` (`+0x7f63060`), and no other place that names the message's vtable does [V].
- The text preview menu's handlers, `(&closure, &id, cx)`, ids `download` and `wrap`: in the chat `+0x66d394c` (address at closure `+0x0`), in the opened view `+0x3d6d790` (strings at `+0x38` and `+0x50`) [V].

## What Vinny does

- During the closure `+0x3ba604c`, `+0x723ba7c` saves the file instead. So the popup doesn't show, as with Vencord.
- `hover_bar.rs`'s three delivers hand variant `0x87` to the plugin; with an allowed address it is saved and Discord never sees the message.
- Both menu handlers are replaced; for `download` Discord gets an empty id, so it only closes the menu.
- Allowed: `https`, host exactly `cdn.discordapp.com` or `media.discordapp.net`. Anything else is Discord's.
- Saved to `~/Downloads` under a cleaned name, through a `.part` file, never over an existing one (`name (1).ext`), marked with `com.apple.quarantine`, at most 1 GiB, off the UI thread. A failure opens the browser.

## Differences from Vencord

- No sign on screen when a file is saved.
- A file being saved when Discord quits leaves a hidden `.vinny-….part` in Downloads.

## Picture and video tiles, and the picture viewer

Nothing is hooked there: the code read shows no browser.

- The viewer: the chat's media viewer code (`+0x65956d0`, `media_viewer.rs:1060`) calls `+0x64effbc` (`discord-desktop-kit/src/files.rs:977`), which asks for the Downloads folder (`+0x7edd250`, `XDG_DOWNLOAD_DIR`) and saves through `+0x7edd9cc` [V]. So it saves the file itself. That this is what its Download button runs is [G].
- On screen the viewer's Download opens macOS's save dialog, not the browser, so there is nothing to change.

macOS asks once whether Vinny may use the Downloads folder. Until it is answered the save waits.

Seen on screen 2026-12-28: Download of a zip's card (no popup, no browser), of a text file's menu in the chat and in the opened view; a second file gets "name (1)"; off on a card = Discord's popup again. A video too. Not seen: the button of variant `0x87`.
