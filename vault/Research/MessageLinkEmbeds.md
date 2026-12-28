# MessageLinkEmbeds

2026-12-28, stable 2.0.102170, offsets from the image base. **[V]** read in the code, **[L]** seen live, **[G]** guess. Code: `crates/loader/src/message_link_embeds.rs`, `crates/vinny/src/plugins/message_link_embeds.rs`.

**Seen on screen, 2026-12-28 [L]:** the text, a picture from a DM, the jump from the top line, the edit box, a preview beside a web embed. Two bugs were seen: a click on the picture opened the browser, and on a second account the previews were grey boxes. Both are fixed and seen: the picture opens in Discord's viewer, and the second account has its own previews. An empty whitelist takes them away at once, off too. Previews cost no measurable processor time. Not seen: the list with ids in it, "Clear", links to channels you can't see, six links in one message, forwards.

## How it works
1. A row's embeds are read twice: `+0x7b19a20 (&message, its Arc or 0, ..)` prepares their texts, `+0x6722a58 (&message, &prepared, ..)` makes their cards. It takes the smaller of the two numbers, so a row prepared without previews draws none [V].
2. Both get x0 changed to a copy of the message's record whose embeds are the message's own, then the previews. Discord's message is never written to: editing, ViewRaw, MessageLogger and the server don't see a preview.
3. A preview is an embed of Discord's. Vinny writes a small message as JSON with one embed, `+0xe88a328` makes the record, and the embed is taken out of that.
4. The linked message comes from Discord's cache, else from `GET /channels/{c}/messages?limit=1&around={id}`: one at a time, the newest first, two retries. Vinny's own thread does this; a draw may not take the cache's lock.
5. When there is an answer, the row is prepared anew once: the hooks of ValidReply on "is what was prepared still right" (`+0x3802310`, `+0x6621600`) answer 0.

## The code [V]
| What | Where |
|---|---|
| Message: embeds, number, author, text (`Arc<str>`), id, flags (4: embeds removed) | `+0xc0`, `+0xc8`, `+0x1d0`, `+0x1d8`, `+0x1e8`, `+0x210` |
| Size of a message, an embed, a card | 0x2b0, 0x3a8, 0x990 |
| Which embed a card is | card `+0x958` |
| `+0x6722a58` has one caller, the embed accessory `+0x39fd434` | |
| Items of an accessory: `+0x64a0de8` calls `+0x675bc24` (the item), then `+0x6759998` (the X on it) | |

- **The Arc.** A prepared row keeps the message's `Arc`, and is compared with the message at every draw. The preparer keeps the `Arc` in x1; without one it clones x0 (`+0x7b1a5e0`). A clone of the copy would never match, and the row would be prepared at every draw. So Vinny makes the `Arc` of the real message in that case, the way the preparer does.
- **The X** ("Remove all embeds", action 0x8c) would remove the message's own embeds. `+0x6759998` is replaced and leaves it off a preview.
- **A click on a preview's picture** is action 0x5c, `+0x3d3e678 (host, message id, &media key, address, length, window, app)`. It asks `+0x3d3e858`, which looks for the picture in the message as Discord keeps it, where there is no preview. That says no, so the address opened in the browser [V]. `+0x3d3e678` is replaced: if the address is that of a picture in a preview of this message (compared without host and query, as Discord adds a size), Vinny asks `+0x3d3e858` first and on a no opens Discord's viewer (`image_viewer.rs`). Every other click goes to Discord. That the clicked address keeps its path is [G].
- **Grey boxes.** Prepared rows have a byte for each embed that says why it is covered (`+0x1c0`, 0xff: it isn't). `+0xd340d80` takes the embed's flags (`+0x3a0`: 0x10, 0x40, 0x80) and `content_scan_version` (`+0x368`), `+0xd2a200c` decides: with a sensitive content filter on, an embed without a version is 3, "not scanned yet", and `+0x67236cc` covers the whole card. Vinny's JSON had no version [V]. The preview now has the version and those flags of the attachment or embed its picture is from; without a picture it counts as scanned. That the second account has such a filter on is [G].
- **Accounts.** Previews are kept by (account, channel, message), and a row is prepared anew when its previews change, so also when the account does.
- `+0x7b19a20` was already probed by `link_stickers.rs`; that probe calls this module after its own work.

## Settings
- `listMode`, `idList`, `clearMessageCache` as in Vencord. An answer is dropped if the cache was cleared meanwhile.
- `messageBackgroundColor` and `automodEmbeds` are left out: there is one kind of card, Discord's embed. Vencord's put a whole chat message in it, or an AutoMod card.

## Differences from Vencord
- The preview is an embed, not a drawn message: on top "Server - #channel" with the server's picture (a link to the message), then the text, the first picture, and the author with avatar and time at the bottom. Only the first picture shows. GIF links, stickers, polls, other files and the message's own embeds don't. A message without text says "[no content, 1 attachment]", as Vencord's AutoMod card does.
- With "Show embeds" off in Discord's settings the previews are gone too.
- No previews in previews (Vencord goes three deep).
- An edit of the linked message doesn't change its preview until the cache is cleared or Discord restarts.
- A channel you can't see is looked at again after 60 s. Losing a channel later doesn't take away a preview already made; Vencord checks at each draw.
- A linked message whose preview is another account's isn't shown to the account on screen.
- At most 1000 previews until Discord restarts.

## Unsure
- [G] A linked picture that Discord hasn't scanned stays covered, with the whole preview, for an account with the filter, until the cache is cleared.
- [G] What forwards with a link show: their embeds come from the forwarded message, so probably nothing.

## To check on screen
1. A link to a message in the same channel, to one far up in another channel (asked for), and to one in a DM: a preview each, the row doesn't jump again afterwards.
2. `<link>` in angle brackets, a link to a channel you can't see, the same link twice, six links: none, none, one, five.
3. A link beside a normal web link with an embed: both, the X only on the web one. Remove all embeds: the preview stays.
4. A linked message with a picture: it shows; click it; right-click it.
5. A click on the top line. Edit the linking message: the box has the link only.
6. Blacklist with the server's id, whitelist empty, Clear, and the plugin off: Discord's own rows at once.
7. The log has no "Discord can't read a preview", and the processor is quiet while a preview is on screen.
