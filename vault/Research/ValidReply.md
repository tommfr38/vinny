# ValidReply

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/valid_reply.rs`, `crates/vinny/src/plugins/valid_reply.rs`; the hover comes from `hover_bar.rs`.
- [V] `+0xe0a6bdc (cache, &reply) -> &message or 0` is where a reply's original is looked up (types 19 and 23, the reference at record `+0x218`). Vinny replaces it and, for a message it fetched, hands out its own record.
- [V] `+0xd6e0f74` writes the original's state: `1 << 63` not loaded, `1 << 63 | 1` deleted. The second is written when the server answered with another message.
- [V] `+0xe88a328 (x8 = record, json, length)` is Discord's record from JSON (0x2b0 bytes, id at `+0x1e8`).
- [V] A message update keeps the old record's original (`+0xe2377b8`), so it can't be set through one.
- [V] A row keeps what it prepared of its message: `+0x3802310` (message = x2) and `+0x6621600` (message = x3) say whether that is still good, 0 = no. Vinny says 0 once for each row and reply when an answer is there or the plugin goes off; a redraw alone changes nothing.

Differences from Vencord: hovering anywhere on the message fetches, not only the preview; places without the hover toolbar (search, pins) never fetch [G]. Nothing is written to Discord's store, so later edits and deletions of the original aren't seen. A failed fetch (2 retries) is asked again only at a later hover. Fetched records are kept until Discord quits (at most 1000).

Seen on screen 2026-12-28: a real "Message could not be loaded" that loaded on hover, and back when switched off. A deleted original ("Original message was deleted" on hover) too, made in a test build that pointed a reply at a message that doesn't exist.
