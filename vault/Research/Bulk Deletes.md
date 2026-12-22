# Bulk Deletes (MESSAGE_DELETE_BULK): kept by MessageLogger (stable 2.0.101989)

Agent "bulk", 2026-12-22. Plan: [[Research/Open Items 2026-12-22]]. Offsets from vmaddr 0x100000000. [V] = read in the code, [G] = guess. **Unit-tested and read in the binary; not yet seen on screen.**

## In short
- Discord's bulk delete takes out **only the messages named in `ids`**. A message left out of the list isn't touched, so it needs no update. The updates MessageLogger used to ask for were never needed.
- Some messages unknown or ignored: the event stays a MESSAGE_DELETE_BULK with only those ids.
- All messages kept: the event becomes **one MESSAGE_UPDATE** of one of them, the same thing a kept single delete becomes (seen working since 2026-12-14). Nothing is added to a batch and nothing is dropped.
- A message kept earlier (deleted on its own, then named by a purge) is left out of the list too, as Vencord's handler would mark it deleted again.
- No new hook, no new address in use.

## Vencord
`src/plugins/messageLogger/index.tsx`, `handleDelete(cache, data, isBulk)`: for a bulk delete, every id in `data.ids` that is in the channel's cache is either removed (`mlDeleted`, ephemeral, `shouldIgnore`) or marked `deleted` with all its attachments. Then the store commits and Discord's own handler is skipped.

## Discord's side
| what | where | evidence |
|---|---|---|
| handler table, `{name, length, function}` | MESSAGE_DELETE `+0x1a802890`, MESSAGE_DELETE_BULK `+0x1a8028a8` | [V] both point at `+0xe2570a8` |
| **the reducer** | `(0xe2570a8, 0xe259a40, 0x657aef5f0393b7ed)`, x0 = cache, x1 = {name, length, JSON pointer, length}, x2 = the Vec of changes (0xa8 each), x8 = result | [V] |
| the event's JSON | `+0xdd57dc8` -> `+0xdddf41c`: `id` (optional), `ids` (missing = empty), `channel_id` (required). `id` and `ids` are joined into one list (`+0xdf31da4`) | [V] |
| single or bulk? | the name is compared at `+0xe2571bc`; kept in w20 | [V] |

What it does, in order. That each step goes by that list of ids is [V]; what the cache's fields are called is [G]. `+0xe0572a4`, `+0xe12df64`, `+0xdeac2dc`, `+0xdeb8b1c` and `+0xdea92a4` are handed the list (channel, ids, count); their insides weren't read.
1. `+0xe0572a4` on cache +0xbeb0 with the ids.
2. For each id, `+0xe185bd0`: if the message has a linked one (message +0x288: message and channel id), that other message is removed too. What the link means is a guess (a thread's or a forward's notice) [G].
3. For each id, `+0xe0faacc` takes the message out of the channel's loaded messages. An id in the set at cache +0x5758 is skipped, for a bulk delete here as well; what fills that set wasn't traced.
4. Things that go only if they are **in the list**: the newest message known for the channel (cache +0xbed8), pins and similar lists (`+0xdcf44a0`, `+0xdcf223c`), read state (`+0xdeac2dc`), the newest message of the read-state side (cache +0x8e20), worked out again from what is still loaded.
5. A thread's message count goes down by the number of ids (`+0xe258080`..`+0xe258298`, state-core threads.rs:2828; skipped with none).
6. Loaded messages (types 19, 21 and 23) that point at one **in the list** get message +0x60 = 3 [V]: "original deleted" [G].
7. For a thread or forum post, its parent is redrawn whatever the ids (change 0x10).
8. Change 0x1f `{channel, ids}`, for the views.

So a shortened list is safe: each step goes by the ids in the event. For a kept message this also means its replies keep showing it and a thread's count still includes it, as for a kept single delete.

**An empty list** decodes and the reducer's own loops over it are skipped [V], but change 0x1f then goes out with no ids. Neither its readers nor the five functions above were checked for that, so Vinny never sends one: with nothing left to delete the event becomes the update.

## Ways a bulk delete can come
| way | result |
|---|---|
| first in a batch | `gateway::parse`, before the cache lock |
| later in a batch | `gateway::dispatch`, before the name and the JSON are read (`+0xbc68d44`, `+0xbc68db8`), so the new name counts |
| several in one batch | each on its own |
| made up by the client | none. The name "MESSAGE_DELETE_BULK" is only in two tables, no code loads it to apply one. Every caller of `+0xe0faacc` was listed: this reducer (`+0xe2575d0`, and through `+0xe185bd0`), your own delete (`+0xb855fb8`), AutoMod (`+0xb85b274`, `+0x64949cc`), a message being sent (`+0xb8bab50`, submit.rs:158), an ephemeral one (`+0xb8bb5c4`, interactions/mod.rs:1243), background sync (`+0xb871cd8`, sync.rs:423) and a jump `+0x7c23920` nothing calls directly. All take single ids, none a list from a purge [V] |
| the list of names at `+0x1a803840` | read by `+0xe193c70`; only does bookkeeping while READY is applied [G], the same for single deletes |
| Discord's store on disk | `+0xb0f105c` / `+0xb0ddde4` (ops/store.rs) decode deletes by name too, single and bulk alike through `+0xe153f18`. Whether they get the event before or after Vinny wasn't traced; the same as for single deletes either way |
| a ban or kick that deletes history | Phoenix has no handler for a ban event and removes nothing by author [V]. The server has to name the messages. That it does so with one MESSAGE_DELETE_BULK per channel is what bots see; Discord's docs only say "sent when multiple messages are deleted at once" [G] |
| over 150 ms | the event goes ahead unchanged: those messages vanish, and nothing is drawn deleted (below) |

Background sync (`+0xbd708cc`) can remove single messages when it compares a channel with the server. Whether it could take a kept delete wasn't looked into; it isn't about bulk deletes.

## Order: a look is never set for a message that vanishes
Before, the look was set while the plugins were still being asked. If Discord's thread gave up after 150 ms, the messages went but were remembered as deleted (also in `deleted-messages.json`).
- `native.rs` `Reply` / `Waiting`: one flag decides whether the answer or the giving up came first, so both sides know the same. Only if the answer is used does what comes with `Drop` or `Replace` happen. What comes with `Keep` (an edit's history) happens either way.
- The answer is given **before** the looks are set. Each newly deleted message rewrites `deleted-messages.json` (up to 20,000 ids, read and written each time), and a purge brings up to 100. Setting them first could use up the 150 ms by itself.
- The looks then wait in a queue, one per turn of the vinny thread's loop, so the next purge isn't kept waiting. A look asked for later (Clear Message History, the toggle) first lets the queue finish, so the last one asked for stays.
- Left over after a late answer: MessageLogger still lists those messages as kept, so "Clear Message Log" may show on that channel with nothing to clear. Clicking it is harmless.

## Clearing, accounts
A message kept from a purge is in MessageLogger's log like any other kept delete: same channel and message id, so Clear Message History goes through `forget.rs` unchanged. After clearing, a purge naming it goes ahead. Each account has its own log and answers for its own client.

## What the plugin API can't do (in `core.rs`, `Rewrite`)
An event can be changed or turned into one other. `Drop` with no event or several, and `enqueue` with `Keep` or `Replace`, aren't possible: skipped and logged. An impossible `Drop` leaves the event, and its `later` isn't done. A MESSAGE_UPDATE of a plugin's own goes in `later` as `Effect::Enqueue`.

NoBlockedMessages asks for a `Drop` with nothing in its place, so it still can't work this way.

## Research switch
`VINNY_RESEARCH_BULK_DELETE=<n>` (1 to 100; off without it; `gateway.rs`): every n single deletes in one channel become one MESSAGE_DELETE_BULK before Vinny's rewriting sees them. The ones before the n-th become updates that change nothing, so those messages stay until the n-th delete. It works with every plugin off too. Delete from **another client**: a message deleted in Vinny is dropped by Discord itself, not by the event. Never leave it on.

## Checks
- `message_logger.rs`: four tests on the bulk arm. `native.rs`: kept and shortened, late answers, the order of looks, the flag under a race, impossible drops. `gateway.rs`: first or later in a batch, the research switch.
- Frozen build: `gateway::tests::the_delete_reducer_is_the_one_read` (the reducer's hash and both table rows). Nothing at run time depends on it. On a new build: find the table row by its name, then read the reducer again if the hash differs in more than call targets.
