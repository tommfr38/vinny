# ValidUser (stable 2.0.102170, 2026-12-27)

`[V]` = read in the code, `[G]` = a guess. Nothing was run on screen yet.

## What Vinny does
`crates/loader/src/valid_user.rs`: the hover toolbar is drawn (only for the hovered message), so its draw (`hover_bar.rs`) is the hover. Once per hover, off the UI thread, the message's JSON is read from the cache, every `<@id>` in it is taken (content, embeds, forwards; 10 at most) and handed one by one, 300 ms apart, to Discord's own fetch on the UI queue (`server_info::fetch`). No new hooks or addresses: `server_info`'s guards cover the fetch.

## Found
- [V] The fetch is `+0xbb7b380 (&client, ids, count)`: skips users Discord has or is fetching, one `GET /users/{id}` task each (`+0xba47040` → `+0xba46a90`), the answer stored by the user store (`+0xb8a93c4`) and announced (`+0xbb0e8f0`, local event 6).
- [V] A failure is kept per user with a wait (`+0xc597938`): a 429 keeps to its retry_after; other 4xx answers and more than four attempts are not asked again. Discord does not retry by itself: the next hover does.
- [V] Chat text: the model is made by `+0x7ae8a14` (node tag 25 = a user mention). The names come from a resolver (vtable `+0x1a228d20`): name `+0x7b218e0`, "is this user known" `+0x7b21190` → `+0xe04b810`, which reads the same user store (cache `+0x3aa0`). Unknown: "@unknown-user". The span keeps the id either way.
- [V] The name lookup records the id in the resolver (`+0xb0`). [G] That this is what redraws the row once the user arrives.
- [V] The mention is drawn as a "mention-pill" by the markup view (`+0x7a97a80`, pill content `+0x7a88244 (box, paragraph, start, end, ..)`). No way to hang a hover listener on that box was found; a lead if exact mention hover is wanted.
- The old way (MESSAGE_UPDATE with `mentions`) is gone.

## Differences from Vencord
- Hovering anywhere on the message looks up its mentions, not only hovering the mention.
- Up to 10 mentions per hover; one hover, one mention in Vencord.
- No retry of a 429 without a new hover.
- No toolbar, no lookup (search results, pins) [G].

## Check on screen (test channel only)
1. ValidUser on, everything else off: the switch is offered and works without a restart.
2. A message with `<@id>` of a user the client doesn't know shows "@unknown-user". Note: Discord's server puts pinged users into the message, which makes them known; send without the ping (`allowed_mentions` empty, or a silent edit) if the name is there at once.
3. Hover the message: the name appears, without switching channels. If only after switching, the redraw guess is wrong.
4. Hover again: no second request. A made-up id: stays unknown, no crash.
5. Off: hovering changes nothing.
