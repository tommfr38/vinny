# ValidUser (stable 2.0.102170, 2026-12-27)

`[V]` = read in the code or measured, `[G]` = a guess.

## What Vinny does
`crates/loader/src/valid_user.rs`: the hover toolbar is drawn (only for the hovered message), so its draw (`hover_bar.rs`) is the hover. Once per hover, off the UI thread, the message's JSON is read from the cache, every `<@id>` in it is taken (content, embeds, forwards; 10 at most) and handed one by one, 300 ms apart, to Discord's own fetch on the UI queue (`server_info::fetch`). Before that, all of them are asked for as members of the message's server (`server_info::need`, the gateway's member request). No new hooks or addresses: `server_info`'s guards cover both.

## Found
- [V] The fetch is `+0xbb7b380 (&client, ids, count)`: skips users Discord has or is fetching, one `GET /users/{id}` task each (`+0xba47040` → `+0xba46a90`), the answer stored by the user store (`+0xb8a93c4`) and announced (`+0xbb0e8f0`, local event 6).
- [V] A failure is kept per user with a wait (`+0xc597938`): a 429 keeps to its retry_after; other 4xx answers and more than four attempts are not asked again. Discord does not retry by itself: the next hover does.
- [V] Chat text: the model is made by `+0x7ae8a14` (node tag 25 = a user mention). The names come from a resolver (vtable `+0x1a228d20`): name `+0x7b218e0`, "is this user known" `+0x7b21190` → `+0xe04b810`, which reads the same user store (cache `+0x3aa0`). Unknown: "@unknown-user". The span keeps the id either way.
- [V] The name lookup records the id in the resolver (`+0xb0`). [G] That this is what redraws the row once the user arrives (that it is redrawn is [V]).
- [V] The mention is drawn as a "mention-pill" by the markup view (`+0x7a97a80`, pill content `+0x7a88244 (box, paragraph, start, end, ..)`). No way to hang a hover listener on that box was found; a lead if exact mention hover is wanted.
- The old way (MESSAGE_UPDATE with `mentions`) is gone.

## What Discord answers (measured 2026-12-27)
- [V] `GET /users/{id}` was refused with **403** for all six accounts whose answers were traced: three well-known bots, and three owners of servers the account is in. Discord doesn't ask again. This request is all that Vencord's plugin does, so Vencord's most likely can't fix such mentions for this account either [G: Vencord itself was not run].
- [V] The member request answers for the same kind of people (owners of servers the account is in): three "@unknown-user" turned into names while the message stayed hovered. So the row is redrawn when the user arrives.
- So a mention is fixed if the person is a member of the server the message is in. For anyone else, and in DMs, it is fixed only if Discord allows the fetch, which was never seen.

## Seen on screen, 2026-12-27
- A real message with the example id from Discord's documentation (its answer was not traced): stays "@unknown-user", no crash, no second request.
- A message mentioning people you share a server with can't be made by sending one: Discord's server puts pinged users into the message, so they are known at once. The test changed Vinny's own message locally (temporary code, removed) to mention three owners not loaded, and asked for them as members of their own servers. The lookup of the message's server (`server_of`) was seen giving servers, but Claude did not see the two together on a real message.
- **A real message: tested by the owner, works** (reported 2026-12-27): hovering it turned "@unknown-user" into a name.

## Differences from Vencord
- Also asks for the people as members of the message's server; Vencord doesn't.
- Vencord also replaces the words "@unknown-user" [G: by the raw id, its patch switches the placeholder off]. Vinny leaves Discord's words. Not done.
- Vencord fills in a profile (badges, banner) from the answer. Vinny doesn't.
- Hovering anywhere on the message looks up its mentions, not only hovering the mention.
- Up to 10 mentions per hover; one hover, one mention in Vencord.
- No retry of a 429 without a new hover.
- No toolbar, no lookup (search results, pins) [G].

