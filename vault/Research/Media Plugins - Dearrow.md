# Media Plugins: Dearrow

**Seen on screen 2026-12-27; what was and wasn't: [[Media and Call Plugins]].** Where this note says nothing was seen, that was before the test.

2026-12-26, stable 2.0.102170, offsets from the image base. **[V]** read in the binary, **[G]** guess. Not seen on screen yet. Code: `crates/loader/src/dearrow.rs`, `crates/vinny/src/plugins/dearrow.rs`.

## Status
- Built and unit-tested. The guards match the frozen build, and both of DeArrow's web answers were tried for real. Nothing has run inside Discord.
- The message is never changed: MessageLogger, ViewRaw and copying see the true one. Off means the next draw is Discord's own.

## How it works
1. `card` replaces `+0x675a4c4 (message id, &record, env) -> box`, which makes an embed's card at every draw.
2. A YouTube embed is one whose provider is named "YouTube" and whose player address matches Vencord's pattern. All others go straight to Discord's function.
3. The first draw of a video queues one lookup (at most 3 at once, own threads). Its messages are drawn again when the answer is there.
4. Discord's function gets a bitwise copy of the record (never dropped) with DeArrow's title and picture address in it.
5. The button goes into the box that comes back.

## The record (0x990 bytes) [V]
| At | What |
|---|---|
| `+0x0` | large picture's record; first word 2: none |
| `+0x20` | its address, a String |
| `+0x50` | -1, or other addresses drawn instead of `+0x20` |
| `+0x240..0x24c` | its sizes, left alone |
| `+0x250` | byte: who plays it; 1 and 2 are players of other sites |
| `+0x2a0` | the player's address, a String |
| `+0x600` | title, 0x110 bytes |
| `+0x928`, `+0x930` | provider's name, an `Arc<str>` |
| `+0x938` | -2: no provider |
| `+0x958` | the embed's place in the message |
| `+0x960` | the title's link, 0: none |

Made by `+0x6722a58`, whose picture part comes from `+0xd202d94`. That one also adds the CDN's size to addresses, before Vinny's copy, so Vinny's address reaches the loader as it is.

## The picture [V]
- A player that isn't playing is drawn by `+0x6755474` as a picture from `+0x6757a64`'s address, at the record's size. The player itself is made from `+0x2a0`, so it still plays.
- `+0xa565700` is the bytes part of Discord's picture loader: an address that starts with `data:` is read by `+0xa597b70` (base64), without the web. No list of allowed hosts was seen in it, but Discord's web client behind it wasn't read. So Vinny fetches the picture and hands it over as `data:`.
- That also covers DeArrow's 204 (no picture made yet): the original stays.
- 100 pictures are kept, about 0.1 MB each. An older one is fetched again when it is drawn.

## The title [V]
- `+0xd741ae8 (text, length, &rules)` reads it, `+0x7b13c6c (nodes, count, &options, resolver, vtable, 0)` makes the record, `+0xd69f224` drops the nodes. Rules and options are those of `+0xd6e1194` and `+0x7ae480c`.
- The resolver is asked about mentions, custom emoji and the like. A title with such a node is drawn as its plain words, so it is never asked.
- Titles made are kept until Discord closes, some KB for each video.

## The button
- Discord's box with Vinny's element in it (`name_extras::own`), absolute, 12 px from the top and right, 24 px, all times the zoom.
- A press sets `app + 0x5f0` to 0, so the title under the button doesn't open. In 102170 that is read after each listener by `(0xaa0b31c, 0xaa0c0a8, 0xbda4fecc49bdab6d)` [V]. The range in [[Message Click Actions - Clicks]] is an older build's.

## DeArrow's answers (tried 2026-12-26)
- `sponsor.ajay.app/api/branding?videoID=ID`: 200 with JSON; an unknown video is 404 with empty lists.
- `getThumbnail`: 200 `image/webp` 1280x720, or 204 without a body for a time nobody has asked for.
- Only the video's id is sent.

## Different from Vencord
- A thumbnail DeArrow has no picture for keeps the original; Vencord shows a broken one.
- All three options apply at once; in Vencord two need a restart.
- "Dearrow videos automatically" also changes embeds already on screen, except those whose button was pressed.
- Titles don't wait for the picture. A video without an answer (no web, 429, 5xx) is asked about again after 60 s, at the next draw.
- The tooltip is Discord's own kind, after 0.75 s.
- An embed pressed stays so until Discord closes, also after leaving the channel (as Vencord).

## Unsure
- [G] That the card's box places an absolute child from its own edge, inside the coloured border. A spoilered embed gives the box around the card instead.
- [G] The suppress X may lie close to the button on your own messages.
- [G] How large `data:` addresses do while scrolling: each draw of such an embed copies one.

## To check on screen
1. A YouTube link in a chat: title and thumbnail change after a moment, the size stays, the button is at the top right.
2. Hover: hand and "This embed has been dearrowed, click to restore". Click: the original comes back, the icon is grey, the tooltip is "Click to dearrow". Click again.
3. The button over a long title: the video's page must not open.
4. Play a dearrowed video.
5. An old message, a spoilered link, two links in one message, zoom 125 %.
6. Each option, then the plugin off: everything is Discord's at once.
