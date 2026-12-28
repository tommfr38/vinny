# MessageLinkEmbeds

2026-12-28, stable 2.0.102170, offsets from the image base. **[V]** read in the code, **[L]** seen live, **[G]** guess. Code: `crates/loader/src/message_link_embeds.rs`, `crates/vinny/src/plugins/message_link_embeds.rs`.

**Seen on screen: not yet.** Nothing here is [L]: a passive probe on the two functions had no hit in 30 s (no row was drawn).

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
- **A click on a preview's picture** is action 0x5c: `+0x3d3e858` looks for the picture among the media it knows, and if it says no, `+0x3d3e678` opens the address as a link. What it does for a picture that isn't in the message is [G].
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
- [G] That Discord reads Vinny's JSON. If not, the log says "Discord can't read a preview" and nothing is drawn.
- [G] That the list's own view of a message without embeds of its own leaves the accessory in.
- [G] That a click on the top line jumps to the message inside Discord.
- [G] What forwards with a link show: their embeds come from the forwarded message, so probably nothing.

## To check on screen
1. A link to a message in the same channel, to one far up in another channel (asked for), and to one in a DM: a preview each, the row doesn't jump again afterwards.
2. `<link>` in angle brackets, a link to a channel you can't see, the same link twice, six links: none, none, one, five.
3. A link beside a normal web link with an embed: both, the X only on the web one. Remove all embeds: the preview stays.
4. A linked message with a picture: it shows; click it; right-click it.
5. A click on the top line. Edit the linking message: the box has the link only.
6. Blacklist with the server's id, whitelist empty, Clear, and the plugin off: Discord's own rows at once.
7. The log has no "Discord can't read a preview", and the processor is quiet while a preview is on screen.
