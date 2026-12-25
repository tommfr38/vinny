# Message plugins: files and GIFs

AnonymiseFileNames (`file_names.rs`) and GifPaste (`gif_paste.rs`), for stable 2.0.102170. Read in the frozen build on 2026-12-25. Both were seen on screen the same day ([[Message Plugins]]). [V] was read in the binary, [G] is a guess.

## GifPaste

Vencord makes every pick in the GIF picker count as a Shift-click. Vinny does the same.

- [V] `+0x3c83204` (`e8e0f8900ca34580`) gets every GIF picked for a chat pane; Shift is its fifth argument. The GIF grid (`+0x225b2b8`), a refreshed search (`+0x2282200`) and the GIF tab (`+0x223d2a0`) all come here through `+0x3c216a4` (`45871ff7aa62199e`). So favourites and search results both do.
- [V] It closes the picker (pane `+0xa38` = 2). Then it gives the link to whoever opened the picker, which is the starter box of a new thread (`+0x20f14ac`, `7e8abadb129659b7`), or writes it in the pane's box (`+0x3b717fc`, `3895a379dbe11f7d`), or sends it.
- [V] Spacing is Discord's own: a space before the link if the text doesn't end in one, nothing after it.
- [V] Picks made with no picker open are left alone. [G] Those are the rows of `/gif`.

Unsure: whether the web puts the same spaces around the link and closes its picker (that is Discord's code there, not Vencord's), and whether the form for a new forum post has a GIF picker, and which way it goes.

## AnonymiseFileNames

A waiting file is an entry of 0x478 bytes: name (String) `+0x1e8`, spoiler flag `+0x3ac`, id `+0x400`, upload `+0x418`. "Spoiler" is a flag, not a `SPOILER_` prefix, so there is no prefix to keep. [V]

### Renaming

- [V] Chat and threads: `+0xaf66dd8` (`1da9c8d121021775`) is the only maker of send jobs. The job owns its entries (`+0x58`: capacity, pointer, length). The grey row and the request are both made from them afterwards, so one new name serves both. A send Discord refuses earlier never gets here.
- [V] A new forum post: the task `+0xaf58c44` (`a6b951fac374d2ca`) reads the store's entries under its lock and calls `+0xaf94928` (`8d27b25a648c8472`, its only caller) just before it uses the names.
- The new text is made with Discord's allocator and the old one freed with it.
- FakeNitro's sticker GIFs keep their name (`{sticker id}.gif`): `link_transform::gif_sticker_id` recognises them by it. `sticker_file.rs` and `thread_send.rs` tell `file_names::keep` each name.

### The button

- [V] `+0x8094584` (`c03917dd76b827a9`) adds one button to a waiting file's bar and is called for nothing else. When the button's name is `tile-spoiler`, Vinny adds its own first. That is only so on files that can be edited, as in Vencord.
- [V] A button is 0x58 bytes: id (tag 5, number, name) `+0`, label `+0x28`, click `+0x40`, icon `+0x50`. `+0x3a1620c` (`1e0c0ebef8386ff6`) puts the click in: a `Box<dyn Fn(event, window, app)>`. Vinny's has size 0 with the file's id as its data, so there is nothing to free.
- A click is remembered by the file's id until Discord quits, and wins over "by default", as in Vencord.

### Differences from Vencord

- A new forum post's files have a bar of another kind (`+0x6137158`, `9afb380687c39abd`), whose clicks are messages of the form's own type. Vinny adds no button there; "by default" decides.
- The icons are Discord's disguised face and neutral face. Discord has no hat and glasses.
- Vinny's sticker GIFs aren't renamed.
- "Random characters length" stops at 200.
- The length and the consistent name are hidden, not greyed out, when the method doesn't use them.

### Unsure

- [V] Discord starts an upload when the file is added, under the original name; the new name is the one in the message. So Discord's servers may see the original name. [G] It is the same on the web.
- [G] The bar is placed for three buttons (`+0x3afecc0`), so with four it may sit about 8 px too far left.
- [G] The icons' numbers come from the order of Discord's list of names, checked against five icons Vinny already uses.
- Files FakeNitro puts on Google Drive are links, not uploads, and keep their names.
