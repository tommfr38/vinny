# FakeNitro "transform emojis / stickers"

Stable 2.0.101652. Measured and built 2026-12-18 ([[Log/2026-12-18]]). Code: `crates/vinny/src/plugins/link_transform.rs` (Vencord's rules, pure), `crates/loader/src/link_transform.rs` (the hooks). [V] = seen in Vencord's source or on screen, [M] = measured with lldb, [G] = a guess.

## What Vencord does (fakeNitro/index.tsx)

- `transformEmojis` (default on), `transformStickers` (on), `transformCompoundSentence` (off). Drawing only: the message's text stays what was sent. [V]
- `transformAst`: without compound, only a message that is one node (a bare link, `<link>` or `[text](link)`); `transformLink` turns an emoji link (`/\/emojis\/(\d+?)\.(png|webp|gif)/`) into a custom emoji node, animated for `.gif` or `animated=true`, named by `name=` else "FakeNitroEmoji". [V]
- `shouldIgnoreEmbed(embed, message)`: an `image` embed whose url (`embed.url ?? embed.image.url`) is an emoji link (or, with stickers on, a sticker link) is not drawn. Without compound only when `content.split(/\s/)` is one item equal to the url (or a `[text](url)` around it), or the whole text is one hyperlink. [V]
- `patchFakeNitroStickers` adds stickers for sticker links (and GIF attachments of a known sticker); the link is taken out only when the sticker is drawn; `filterAttachments` drops those GIFs. [V]

## Phoenix (measured)

**Message text.** Discord's caching parser `+0xcae02e8 (out, cache, key, &text, flag)`: the text is `(ptr, len)` borrowed, or (first word 0) `&(ArcInner, len)`. A cached result is used only while its text equals the text given; another text is parsed afresh by the core `+0xcb61c08`. [M] A message's text is `Arc<str>` at message `+0x1d8` (the prepare step `+0xcae21b4` hands the parser `(0, &message+0x1d8)`). [M]

Who parses what is drawn [M] (frame records above the parser: wrapper, then caller):
- The chat model's preparers (`prepare.rs`, three copies `+0x4fb867c`, `+0x561594c`, `+0x566aa9c`): `+0x6feae28` (11 KB, takes stack arguments), `+0x6fedc30`, `+0x6fee4e4`, through wrappers `+0xcae1f9c`, `+0xcae20a4`/`+0xcae2524`, and `+0xb04d814` (the link pass, `+0xcae2644`).
- A message preview (search results): `+0x4f90a3c`, from `+0x513aaf8` (`ui/content.rs`, `chat/message/preview.rs`).
- The view-data builder `+0x9ee910c` (`list_hub.rs`) parses the same texts twice (`+0xcae1618`, `+0xcae263c`). **Rewriting only there changed nothing on screen**; the preparers' parse is what is drawn.
- Not drawn: the outbox `+0xb15e9b0`, history `+0xb04f9a4`/`+0xb13f500` (`ops/history.rs`), the row's accessibility label (`+0x55410f4` → `+0xcb6dd30`, uncached), embed texts (`+0xcb62424`, uncached).

A lone image link's text is hidden by Discord when its picture is drawn (Vencord's ImageLink plugin undoes the same rule on the web). Once the drawn parse has no link, Discord draws the text. [V]

**Embeds.** The main preparer maps the message's embeds (`[message+0xc0]`, count `+0xc8`, 0x3a8 bytes each) to what is drawn: `+0x6fb04a8`, collected by `+0x6fca304` (called at `+0x6febd90`, with the message in x20). An item whose first word is -1 is drawn as nothing; one way there is `+0xcafdaec(embed) -> bool` (Discord's own use: some "article" embeds), whose only caller is that map. [M] Embed fields: type `String` at `+0x30` (cap, ptr, len), its link `Arc<str>` at `+0x390` (len `+0x398`). [M] A second map `+0x6fb0708` keeps only "components" embeds; image embeds are already nothing there. [M]

## How Vinny does it

- **Text.** The caching parser is replaced. When the function that called its wrapper (the second or third frame record) is one of the drawers (the three preparers, the builder, the preview), the parser gets the rewritten text (`transform_text`): an emoji link becomes `<:name:id>` / `<a:name:id>`, so Discord draws its own emoji (small, as Vencord's node, which isn't jumboable). The rewritten text is interned for the run. All drawers get the same text, so the cache doesn't flip. Edit and Copy Text show the original link. [V]
- **Embed.** `+0xcafdaec` is replaced: when its frames are the main preparer's (`+0x6fb0600`, `+0x6fca370`, `+0x6febd94`), the message is read from the collect's saved x20 (`fp - 0x10`) and used only if the embed lies in its embed list. The picture is hidden only when that message's text is drawn rewritten (checked directly, `rewritten`), then `hides_embed` (Vencord's `shouldIgnoreEmbed`) decides; else Discord's answer stands. Sticker pictures stay until stickers are drawn (a lone sticker link would be left blank).
- **Reply quote.** Discord's quote builder `+0xcafd6ec` writes "Click to see attachment" (`+0xcadb220`, kind 5) for a message that `+0xcafdb80(msg) -> bool` says is only a link to its one image/gifv embed (it parses the text uncached through `+0xcb62424`; for a forward it reads the snapshot's text at `[[msg+0x150]+0x28]`, when `[msg+0x158] != 0` and `[msg+0x218]` bytes `+0x60 != 0`, `+0x61 == 1`). Vinny replaces `+0xcafdb80`: from the quote builder's chain (`QUOTE_CHECK`) it answers false when the rewritten text is not empty, so Discord quotes the text. The quote's own parse (`+0xcad91b8` → `+0xcae0cf0` → the caching parser, return addresses `QUOTE_PARSE`) counts as drawn, so the quote shows the emoji. `+0xcafd6ec` is also reached from `+0xcafa054` (a vtable's view, not identified): only the reply quote's own chain is changed. [M]
- **Off.** FakeNitro's switch applies at the next start: it isn't in the live list (`LIVE`, `native.rs`), and Vencord's FakeNitro also needs a restart. Off: the parser and the checks give Discord's own answers. [V]

## Stickers (2026-12-19): drawn

`crates/loader/src/link_stickers.rs`: a probe at the main preparer's entry `+0x6feae28` (x0 = &message, x1 = an `Arc` of it or 0; stack arg 1 = the locked cache) adds the link's stickers to **Discord's cached message itself**, once. [M][V]

Why that and not a copy [M]:
- A row's own copy (Discord's clone `+0xdc35398` into a 0x2c0 `ArcInner` from Discord's alloc `+0x5cac3ec`, handed to the preparer as x0/x1 and to the layout `+0x6fe9454`) reached message_row: sticker count 1, media builder entry kind 5 index 0, the sticker element built, all as for a native sticker. The row still drew nothing. Also handing the list view's sticker clone `+0x9ea3284` (called at `+0x9eeb63c` in `+0x9ee910c`) the added sticker, and dropping the copy's embeds, changed nothing.
- A read watchpoint on a sticker written into the cached message found six readers: the list view's clone (`+0x9eeb640`), the media builder (`+0xc6fc8c0`, `+0xc6fc90c`), the layout (`+0x9df3e14`), the sticker element (`+0x5644750`, through `[row+0x850]`), and row_body (`row_body.rs`, `+0x55fd97c` → … → a sticker list clone at `+0x28d2530`). The cached message is what they share; with it written, the sticker drew.

How it is written safely:
- Only inside the preparer (its caller holds the cache lock) and only on the main thread (`pthread_main_np`), where rows read their message.
- A new list from Discord's allocator (the message drop `+0xd0cef44` frees it); pointer and length stored by one 16-byte `stp` (the list header is 16-aligned). An old list (own stickers) is not freed: a reader off the main thread may hold it.
- Skipped when the list already ends with the same stickers (re-prepares).
- Discord's allocator: alloc `+0x5cac3ec` `(0x5cac3ec,0x5cac458,0x6cfa2e52ed6002a1)`; message drop `(0xd0cef44,0xd0cf6f0,0x21144f04158bf85e)`; preparer `(0x6feae28,0x6fed918,0x6ac1d134bea35888)`.

Seen on screen (2026-12-19) [V]: FakeNitro alone, the 14:05 sticker link is drawn as the sticker (no link text, no picture), one sticker after channel switches; the native sticker row (14:57) unchanged; transformStickers off and FakeNitro off: Discord's own picture of the link; all ten plugins: drawn as the sticker. No crash report.

## GIF sticker attachments (2026-12-19)

Vencord's `getGifSticker` + `filterAttachments`: an `image/gif` attachment whose link matches `/attachments/\d+/\d+/(\d+)\.gif` of a sticker `StickersStore` knows is drawn as that sticker, and the GIF is filtered out of the attachments. [V]

Measured [M]:
- A message's attachments are the list at message `+0xa0` (cap, ptr, len; items 0x230 bytes, dropped by `+0xdc41678`/`+0xdba4d08`). Item: content type `String` at `+0xa0` (`image/gif`), link `Arc<str>` at `+0x1e0` (cdn `/attachments/`), proxy link at `+0x218`.
- Adding the sticker alone draws nothing on a row with an attachment: message_row `+0x56416e8` skips its sticker section (`0x5642ae4`) for such rows (flags at `sp+0xe30/0xe31`, `0x56429b4 cbz` / `0x56429bc tbz` → `0x5643450`). So the GIF has to come out, as Vencord's filter does.
- The author: the user record pointer at message `+0x1d0`, its id at `+0x38` (32 messages of a DM: the only field with two ids, split as the two people's messages). The account the cache belongs to: cache `+0x3180` (2 = nobody) and `+0x31a8` (its id), read the same way by the chat list's view `+0x9ee910c`; equal to the author of 66 of 90 messages, exactly the account's own.
- Phoenix fills its sticker store lazily: before the sticker picker opens, even Discord's own pack stickers drawn in messages aren't in it (`known 0`); after it opens they are. A server's stickers come in as the picker shows them (14 servers' tables after scrolling it).

How Vinny does it (`link_stickers.rs`): in the same probe, after the stickers are added, a new attachment list from Discord's allocator without the GIFs is stored (length, then pointer, then capacity; the old list is left alone, never freed, as for stickers). Only on **someone else's** message, and only when the GIF stickers are all of its attachments (a picture left beside them would keep message_row from drawing the sticker, and the GIF would be lost). The author check needs both ids to be real ids (above 2^50, so never a pointer); else the GIFs are left alone. The view `+0x9ee910c` that reads the account as Vinny does is in the install's hash check; the preparer that reads the author (`+0x6feb3a0`: `[message+0x1d0]`, then `+0x38`) already was.

A link in the text to a GIF a sticker was sent as (Vencord's `getStickerContentItems` + `getGifSticker`): when the store knows the sticker, it is drawn as that sticker (the store's name and format), the link is taken out of the text, and its picture hidden (`shouldIgnoreEmbed`'s `isStickerLink`). The probe remembers which such ids the store knew; the text and embed checks run inside the same preparer after it. Unit-tested only: no message with such a link exists in the test chats. **Different from Vencord:** your own GIF stickers stay GIFs. Vencord filters at draw time, Vinny writes Discord's cached message, and Discord's "Remove Attachment" sends back the attachments left on its copy of your message, so taking the GIF out there could delete it from the server. Nobody can edit someone else's message. Also different (Phoenix's store, not Vinny): a GIF sticker stays a GIF until its sticker is in the store (open the sticker picker once).

Seen on screen (2026-12-19) [V]:
- With a research switch that let unknown ids through as PNG stickers, the alt's message with text and a GIF named after a server sticker showed the text and that sticker, no GIF (2 messages, `1 GIF(s) drawn as their stickers`). No crash.
- The same with the author check live: 8 of the alt's GIF messages counted as someone else's and were drawn as stickers ("gif hold" showed the sticker); one of the account's own messages with an attachment counted as its own (no filtering). An own GIF sticker wasn't seen (none in the test chats).
- The shipped build (only known stickers): the alt's GIF stickers in the DM stay GIFs, because this account's store doesn't have their sticker (a server it isn't in, checked after loading every server in the picker). This matches Vencord. Sticker links are still drawn. FakeNitro off: Discord's own pictures.
- **Seen with the shipped build (17:40):** the alt sent a GIF named `<a Discord pack sticker's id>.gif` (FakeNitro's shape) from the owner's client. Vinny, after the sticker picker had opened once, drew it as that sticker with no GIF (`1 GIF(s) drawn as their stickers`): with all ten plugins and with FakeNitro alone. FakeNitro off: Discord's own attachment. (The test GIF itself was malformed, so Discord's own drawing shows "Image failed to load".) Opened before the picker in the same run, the row kept the GIF: the lazy store.
- **Not seen by Claude; seen by the owner (said 2026-12-27):** a pasted GIF-sticker link, and a GIF sticker beside another attachment (unit-tested only).

**Not done:** search results, pins and reply quotes of a sticker link not looked at (the search box takes no background typing).

## Seen on screen (2026-12-18)

FakeNitro alone:
- Defaults (compound off): the lone emoji link (21:21) is drawn as the emoji, small (Vencord's node isn't jumboable), with no picture; the messages of text + an emoji link (three of them, one with a picture link too) stay links with their pictures. A picked emoji (22:17) went out as a real emoji tag. A hand-typed `[name](emoji link)` (22:18) is drawn as the emoji with no picture. [V]
- Reply quotes: the quote of 22:18 (in 22:19) and of 21:21 (in 22:44) show the emoji, not "Click to see attachment"; 22:44's own content (the emoji link) is drawn as the emoji. [V]
- Search (compound off): the results show the lone emoji links as emojis and keep the other pictures. [V]
- Compound on: the three text + emoji link messages each show their text and the emoji, with no picture. [V]
- Edit shows the link; Copy Text copies it. FakeNitro off and restarted: the links and pictures again, and the quote is "Click to see attachment". [V]
- A sticker link (14:05, Vencord's `[name](…/stickers/<id>.png?…&name=…)`) is drawn as Discord draws it with FakeNitro off. [V]

All ten plugins on: the emoji links and the quotes are drawn the same. [V]

**Not seen by Claude; seen by the owner (said 2026-12-27):** a forwarded emoji link (the quote check's snapshot branch is unseen); the `<link>` form; a server channel and the alt DM (only the test group); the second sticker-link row on the final build.
