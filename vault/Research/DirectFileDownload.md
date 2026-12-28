# DirectFileDownload

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/direct_download.rs`, `crates/vinny/src/plugins/direct_file_download.rs`, one line in `hover_bar.rs`.

## Phoenix

- Its Download opens the browser: the text preview menu calls open-url `+0x8775cc0` [V]. The message and picture menus have their own Save File / Save Image items [V]; those are left alone.
- A file card's button (`+0x7f62f54`, id `mosaic-hover-download`) sends a `MessagesMsg`, variant `0x87`, with two strings; `+0x7f46ae8` boxes it [V]. Of the boxer's 29 direct callers only the card writes `0x87` (`+0x7f63060`), and no other place that names the message's vtable does [V].
- The text preview menu's handlers, `(&closure, &id, cx)`, ids `download` and `wrap`: in the chat `+0x66d394c` (address at closure `+0x0`), in the opened view `+0x3d6d790` (strings at `+0x38` and `+0x50`) [V].

## What Vinny does

- `hover_bar.rs`'s three delivers hand variant `0x87` to the plugin; with an allowed address it is saved and Discord never sees the message.
- Both menu handlers are replaced; for `download` Discord gets an empty id, so it only closes the menu.
- Allowed: `https`, host exactly `cdn.discordapp.com` or `media.discordapp.net`. Anything else is Discord's.
- Saved to `~/Downloads` under a cleaned name, through a `.part` file, never over an existing one (`name (1).ext`), marked with `com.apple.quarantine`, at most 1 GiB, off the UI thread. A failure opens the browser.

## Differences from Vencord

- No sign on screen when a file is saved.

## Picture and video tiles, and the picture viewer

Nothing is hooked there: the code read shows no browser.

- The viewer: the chat's media viewer code (`+0x65956d0`, `media_viewer.rs:1060`) calls `+0x64effbc` (`discord-desktop-kit/src/files.rs:977`), which asks for the Downloads folder (`+0x7edd250`, `XDG_DOWNLOAD_DIR`) and saves through `+0x7edd9cc` [V]. So it saves the file itself. That this is what its Download button runs is [G].
- A tile's hover buttons are `MosaicHoverButtons` (`+0x95eccd8`, `mosaic_hover_buttons.rs`): "Download", with a `downloading-spinner` state; its work is started as a `Submit` (`+0x95deb6c`) [V]. None of the 97 direct callers of open-url `+0x8775cc0` is in that component [V], so it does not open the browser itself. The future it runs comes from whoever makes the component, which wasn't found (the chat's tile builder `+0x677e368` doesn't call it directly): that it saves to Downloads is [G].
- To check on screen: hover a picture and a video, press Download, and see that no browser opens and the file is in Downloads. If a browser does open, this part is missing.

Not seen on screen: all of it.
