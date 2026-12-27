# HideMedia (Vencord's hideAttachments)

Stable 2.0.102170, offsets without the vmaddr. Read in the code and checked in the running app: the message's column was compared before and after each function. Code: `hide_media.rs`.

## What draws a message's accessories
- 17 kinds, in the order of the table `+0x10cbf285`. Registered through `+0x378c35c` by `+0x393213c` (table `+0x19f4d8c8`, plus kind 4 `+0x677c5c4` and kind 6 `+0x3d7bfbc`), forums' kind 1 by `+0x20ddbb4`, safety's kind 7 by `+0x35dcfb0`.
- Seen: 0 forward, 2 poll, 4 attachments, 6 embeds, 9 stickers, 10 components. Reactions are outside this column.
- For a hidden message, kinds 4, 6, 9 and 10 give the column back unchanged.

## Inside a forward
- `+0x39ff90c` draws it, in the order `+0x10cbd731` (4, 6, 7, 9, 10; 8 is the text). Its renderers are in the `&dyn Any` data at context word 2: `+0x70` attachments, `+0x80` embeds, `+0x90` stickers, `+0xa0` components; null means none.
- Vinny hands it a copy of the context with those four null.

## Vinny
- The hover button is in Vinny's hover bar, only on messages with media. The hidden messages' ids are kept in `plugin-data/HideMedia.json`.
- "Media Hidden" in italics is under the text.

## Differences from Vencord
- The icons are a crossed-out eye and an eye: Phoenix has no crossed-out picture.

## Seen on screen (2026-12-27)
- A sent picture; attachment, embed and components, and a forward of them, in sample messages that existed on this computer only.
- Show Media, off and on while Discord runs, and the list after a restart.
- Tested by the owner afterwards, works: hiding a sticker.
