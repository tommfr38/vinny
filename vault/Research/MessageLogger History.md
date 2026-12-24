# MessageLogger History (deletes and edits of older messages)

2026-12-22. Build: **stable 2.0.101989** only. Offsets from vmaddr 0x100000000. **[V]** read in the code, **[L]** seen live, **[G]** guess. Code: `crates/loader/src/cached_messages.rs`, `crates/vinny/src/plugins/message_logger.rs`. **Seen on screen 2026-12-22 ([[Log/2026-12-22]]).**

**Why.** Vencord patches Discord's message store, so every loaded message counts. Vinny only remembered MESSAGE_CREATE events, so deleting an older message made it vanish and editing one showed no earlier version.

**What it does.** Right before Discord applies a MESSAGE_UPDATE, MESSAGE_DELETE or MESSAGE_DELETE_BULK, Vinny asks Discord's cache for those messages, as JSON written by Discord itself, and hands them to plugins as one more event, `VINNY_CACHED_MESSAGES`: `{"guild_id"?, "parent_id"?, "messages": [...]}`. Only while a running plugin registered for it (`ctx.rewrite`). MessageLogger puts them in the account's log, then handles the real event as always.

## Why the cache and not the REST pages
- A page that was read once would have to be remembered by Vinny: every channel opened, all the time, for the rare delete. The cache is asked only when an edit or delete arrives.
- Discord also shows messages it has on disk, and changes them by local applies; a page hook would miss those. The cache has what is on screen.
- It is Vencord's rule: what the store has now counts, nothing else. Memory is Discord's own.

## Discord's functions
| what | guard | contract |
|---|---|---|
| find a message | `(0xe1945a4, 0xe194788, 0xbad81740383b884d)` | `(cache data, channel id, message id) -> &Message` or 0. Channel table at cache `+0xbe88`, entries 0x2e8, then its ring of messages. Takes no lock, inserts nothing [V] |
| message to JSON | `(0xb9e119c, 0xb9e126c, 0x0f016cbee39bd54e)` | `(&mut String, &Message)`; first word -1 = failed, second is then a boxed error [V] |
| free the text | `(0x498b0d0, 0x498b0dc, 0x23059ea3f68689f6)`, ends in `(0x4e9bbd0, 0x4e9bc20, 0x0601889cd719e332)` | `(&mut String)` [V] |
| free the error | `(0xb98017c, 0xb980230, 0x32135906ea777adf)` | `(box)` [V] |
| what writes the JSON | `(0xe6ddc1c, 0xe6ddc2c, 0xa60f210f2097d581)` → `(0xe6b29ac, 0xe6b312c, 0xd4d852cc6114253e)` | not called by Vinny, checked |
| Discord's own use of it | `(0xbc10dc8, 0xbc10f70, 0xccb77c8a449cfdc2)` | takes back a refused edit: writes a cached message as JSON and hands it to the local apply as a MESSAGE_UPDATE [V] |
| lock, unlock, channel record | `emoji_facts.rs` | [[Port 989 Emoji]] |

- A message's id is at `+0x1e8` [V] (checked before it is written). Cache = `[[client] + 0x7d8]`, lock `+0x10`, data `+0x20` [V].
- Channel record: server `+0x0/+0x8`; parent `+0x10/+0x18` (1, id), read by `(0xde56478, 0xde566bc, 0x60253fe44e99fd9d)` for thread types 10, 11, 12, 19 [V]. That it is the category for an ordinary channel: [G].
- The JSON has id, channel_id, author, content, timestamp, edited_timestamp, flags, attachments, embeds, sticker_items, message_reference, referenced_message, components, poll, message_snapshots and more [V]. `guild_id` is optional in it; the channel's is filled in if missing.
- **Safe to give back as a MESSAGE_UPDATE**: Discord does the same itself (`+0xbc10dc8`).
- **No lock inside the writer**: walked 646 functions from it; none is a cache-lock or lock-order function [V]. A few indirect calls (sorting maps, time formatting) weren't followed [G].

**Find again.** The MESSAGE_UPDATE string with `ops/group_dms.rs:49` leads to `+0xbc10dc8`; its first call is the writer, the call in the failed branch frees the error, the last frees the text. The finder is the function next to `+0xbc11084` (lock, same table, unlock) that takes cache, channel, message by value.

## What is held where
The order check `+0xc0a460c` keeps a list per thread of the locks it holds, and ends Discord if a cache lock is taken on top of another [V].
| place | cache lock on this thread | Vinny |
|---|---|---|
| `gateway.parse` (`+0xbc68794`, at its start) | none: it takes the lock itself at `+0xbc68a08` [V] | takes the read lock, gives it back, then asks plugins |
| `gateway.dispatch` (`+0xba122b8`, x2 = 0) | the loop's: others read, nobody writes; every write step ends in that form again [V] ([[Server Names]]) | reads as it is, takes nothing |
| `own_delete` (`+0xb855fb8`) | none: it takes the write lock itself [V] | as parse |
| local apply (`+0xb897d58`) | none, same reason [V] | as parse |

Write and read locks go through the same check with nothing held, so where the function may take the write lock, Vinny may take the read lock.

## In the plugin
- A message the log has keeps its history. Discord's copy replaces the logged one only if its `edited_timestamp` is later (an edit made while offline).
- **Your own edit**: Discord shows it before the server answers, by a local apply Vinny passes over, so at the gateway's echo the cache already has the new text. Vinny hands the message over once more before that local apply (`before_your_edit`, doesn't wait). If Discord's copy says what the update says, the log's text is the earlier one.
- A kept delete is still in Discord's cache and is handed over again: a later update leaves it alone, a replayed delete keeps it as it was drawn.
- Ignore Channels now matches the parent too, as Vencord's `shouldIgnore` does.
- The log still holds 5,000 messages per account at most.

## Traced: messages fetched again
Discord's behaviour is the web client's (read in its public bundle, 2026-12-22), and **Vencord loses kept deletes there too, so nothing is changed**.
| | web client | Phoenix |
|---|---|---|
| newest page | `loadComplete` → `reset`: the list becomes the page (plus messages still sending) | `(0xe0efa00, 0xe0efd1c, 0xca3dd18b82c7f775)`: the ring is rebuilt from the page, entries still sending are put back [V] |
| channel loaded but marked stale | loads the newest page again: `reset` | `(0xe0f6400, 0xe0f6d0c, 0x188457775bed1cc9)`: its filter `+0xdced6f4` drops every sent message in the page's range that the page doesn't have (so a kept delete), then `+0xe0f1770` puts each of the page's in, replacing the same id (so kept attachments go) [V] |
| older or newer page while scrolling | `merge`: same ids replaced, rest kept | modes 1, 3, 5: `+0xe0f3a28`, `+0xe0f7440`, `+0xe0f1f3c`. Not read; that they are these pages is [G] |
| background sync | `mergeDelta(new, modified, deleted)` | `(0xb871cd8, 0xb872584, 0xcfb5e590e1c5c04a)`, called from `ops/background/sync.rs`: inserts, patches, then removes the ids [V]. This is the old `+0xad1d2b8`: **not** the ordinary pages |

- Vencord's marks sit on the message in the store, and a page brings new ones: kept deletes, earlier versions and kept attachments go. In Phoenix kept deletes and kept attachments go too.
- When: the web client after a new session (CONNECTION_OPEN clears `ready`). Phoenix decides at `+0xe0fb92c` (called from `+0xde09dfc`): with messages loaded, the re-check (3, page mode 4) needs the stale byte, channel `+0x2da`; without it, a channel that is loaded isn't fetched for being opened, unless there are newer messages than it has [V]. That fits kept deletes surviving a channel switch [L, log 2026-12-14/16]. What sets the byte wasn't followed; a reconnect is the likely one [G].
- **Open**: Vinny's looks are kept by message id, not on the message. After a page came again, an edited message still shows its earlier versions (Vencord's doesn't), and one with a kept attachment is drawn by position (`Look::gone_at`), so a remaining attachment could turn gray [G]. That is in `deleted_media.rs` / `message_row.rs`.

## To prove on screen
Log at start: "found Discord's loaded messages: MessageLogger keeps deletes and edits of older messages too". Per event: "cached messages: MESSAGE_DELETE: Discord has 1 of 1 loaded".
1. Restart Discord, open a chat with older messages of a second account, delete one there: it stays, red, with text, image, sticker, reply.
2. Edit an older one there: the earlier text is above.
3. Delete and edit older ones of your own. The edit must show the earlier text once.
4. Bulk delete of older messages (a bot): all stay. In a thread: put its channel's id in Ignore Channels, delete there: it goes.
5. Scroll far up, delete one there: it stays.

lldb, if one fails (addresses + slide):
- `+0xe1945a4` returns 0 although the message is on screen: x1, x2 are the ids; the message isn't in the ring.
- `+0xb9e119c`: after return, first word of x0's block -1 = it couldn't be written.
- [G] edit times: at the same place, compare `edited_timestamp` in the text before and after your own edit's local apply. Expected: unchanged until the echo. If it changes, history still works (the text is compared).
