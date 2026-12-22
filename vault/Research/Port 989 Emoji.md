# Port to 2.0.101989: emoji facts, emoji unlock, link transform, link stickers

Stream "emoji" of [[Research/Port 2.0.101989]]. All offsets from vmaddr 0x100000000; "old" = 2.0.101652, "new" = 2.0.101989. **[V]** read in the new code, **[G]** guess (each is an lldb check). Work log: written as found.

## emoji_facts.rs
| what | old | new | evidence |
|---|---|---|---|
| take the cache lock for reading | `+0xb7d06b4` | `+0xc106ea4` | [V] same body; `(x0 lock, x1 &Location, x8 out)`, guard = lock, 3 words |
| give it back | `+0xadb1190` | `+0xb924da0` | [V] same body (guard +0 lock, +8/+0x10/+0x18 note) |
| channel record by id | `+0xd1e4ce4` | `+0xe0e8794` | [V] rewritten (other hasher; now also compares the id at record `+0x58`), same contract `(channels, &id) -> &record or 0`, records 0xc0 |
| your permissions in a channel | `+0xd28f554` | `+0xe162300` | [V] `(cache, channel) -> bits`; memo now at cache `+0x5c50`; 0 when signed out |
| asking | `+0xbad545c` | `+0xc6be228` | [V] same but the channels' offset |
| your roles in a server | `+0xbaeb4d0` | `+0xc6d42f8` | [V] `(&asking, server) -> (ptr, len)` |
| emoji of a server by id (witness) | `+0x2791c00` | `+0x62da1a8` | [V] |
| emoji item maker, reads the name (witness) | `+0xbac8cac` | `+0xc6b262c` | [V] fields the same |
| permissions, no memo (witness) | `+0xd293b88` | `+0xe169d90` | [V] tail of the memo function; DM types 1, 3, 18 give 0x318e40 |
| a thread's channel (witness) | `+0xd55d84c` | `+0xde56478` | [V] |
| Nitro feature check (witness) | `+0xd239340` | `+0xe130f40` | [V] |
| usable emoji of all servers (new witness) | none | `+0xb842a48` | [V] takes the same lock on `[client+0x7d8]+0x10`, walks the servers' emoji as Vinny does, asks with what for 15 |

Fields (locked cache): signed in `0x3180` -> `0x3870` [V] (`+0xc6d431c`, `+0xe162328`: compared with 2); your id `0x31a8` -> `0x3898` [V] (`+0xc6d432c`); premium type `0x3394` -> `0x3a84` [V] (`+0xe130f4c`: `+0x3a80` then `+4`, `+5`); channels `0x3690` -> `0x3af0` [V] (`+0xc6be258`); servers `0xab60` -> `0xbde8` [V] (`+0xc6d407c` control, `+0xc6d4078` mask, `+0xc6d4058` count at +0x18; the hasher at +0x20 is now a word, not inline); a server's entry `0x3c0` -> `0x3c8` [V]; its emoji, back from the entry's end, `0xe8` -> `0xf0` (length `0xe8`) [V] (`+0x62da2bc`, `+0xb842b58`).
Unchanged [V]: the lock at cache allocation `+0x10` and the cache after its word (`+0xb842a7c`, `+0xb842a90`); channel record server `+0x0/+0x8`, type `+0xbc`; emoji record (0x50; there, id `+8`, roles `+0x28/+0x30`, name `+0x38/+0x40` with text at `+0x10`, animated/managed/available `+0x48..+0x4a`).

**For every stream: the client's cache is at client `+0x7d8` (was `+0x798`)** [V] (`+0xb842a74`).

### Lock order: a new rule
The per-thread list of held locks (`+0xb77b784` -> `+0xc0a460c`, its core `+0xb514244` -> `+0xc493774`) panics as before when this thread holds the cache for **writing**. New in 989:
- it also panics when this thread holds a lock "ordered after the cache (the store's persister)", for any cache lock [V] (count at the list's `+0x30`);
- a "queued" read (its w2 = 1) refuses a thread that already holds a read guard. The lock Vinny uses passes w2 = 0 [V] (`+0xc106edc`), so a read inside a read is still let through.
Whether the persister's lock can be held at the send/edit hook points: Discord takes the cache lock itself further down both paths without giving anything back first, so no [G for the send path, stream send owns it].

### Guards and how to find them again (emoji_facts)
Called: LOCK `(0xc106ea4, 0xc106f9c, 0x5bdb0b11e258a3e4)`, UNLOCK `(0xb924da0, 0xb924ee4, 0xb41568987a783739)`, CHANNEL `(0xe0e8794, 0xe0e88d8, 0x4c0eb9e88a69c9e4)`, PERMISSIONS `(0xe162300, 0xe162b54, 0x6f1b6495c0605691)`, ASKING `(0xc6be228, 0xc6be334, 0x739ee376d5cf549f)`, MY_ROLES `(0xc6d42f8, 0xc6d4414, 0x37a68411d1444f63)`.
Witnesses: `(0x62da1a8, 0x62da32c, 0xceaca5bbebeb2c4f)`, `(0xc6b262c, 0xc6b2740, 0x4984551f546be564)`, `(0xe169d90, 0xe16a06c, 0x5ba4c53ec6be096c)`, `(0xde56478, 0xde566bc, 0x60253fe44e99fd9d)`, `(0xe130f40, 0xe1310b4, 0x9ca9e864adcad1e8)`, `(0xb842a48, 0xb842ec8, 0xa4bc33990ccac1cb)`.
Find again: start at "may use" (next section); its callers build `asking` with ASKING (`mov w2, #what for` before it), which calls PERMISSIONS and CHANNEL. LOCK and UNLOCK are the first and last calls of the all-servers witness. MY_ROLES follows "may use" directly. The sticker map at locked cache `+0xaec8` (stream send) agrees: `+0xe079aec` adds it to the locked cache [V].

## emoji_unlock.rs
| what | old | new and guard | evidence |
|---|---|---|---|
| "may use" (hooked) | `+0xbaeb1e8` | `(0xc6d4014, 0xc6d42f8, 0x4e8f9f6c2420ee72)` | [V] same logic and reads: asking `+0`, `+8`, `+0x10`, `+0x18..+0x1c`; emoji `+0x28`, `+0x30`, `+0x48..+0x4a`; no branch into, nothing PC-relative in, the first 16 bytes |
| asking, by channel / by server | `+0xbad545c` / `+0xbad5568` | `+0xc6be228` / `(0xc6be334, 0xc6be458, 0x7cb0713fd0f9d86e)` | [V] |
| role subscription check | `+0xbae2224` | `(0xc6ca68c, 0xc6ca774, 0xfef5189ce173ef7f)` | [V] 0/1 only for a purchasable one |
| role check | `+0xcb5545c` | `(0xd730a5c, 0xd730ac4, 0x7c6bd48f8eb5d429)` | [V] doesn't read "available" |
| poll picker opener (hooked) | `+0x51fe75c` | `(0x3c6ad54, 0x3c6adf8, 0xce6b3c8ad514f43b)` | [V] passes kind 4 to the shared opener `+0x3c83f64` |
| the picker's server | `+0x5129b88` | `(0x3be4bc4, 0x3be4c34, 0xe749e5980c4aa913)` | [V] `(pane, &picker) -> (has, server)` |
| picker constructor | `+0x5214654` | `(0x3c8130c, 0x3c83204, 0x7bcea091ae5d2c45)` | [V] "what for" = 0xff on both paths (`+0x3c82364`, `+0x3c82b58`) |
| rule reading the fields | `+0x2857774` | `(0x2282e98, 0x2282f34, 0x7d996ad2760d29fe)` | [V] |
| Discord's setter (custom status) | `+0x521abf0` | `(0x3c87dc8, 0x3c87f2c, 0xa270d3beca2e924e)` | [V] |

Pane fields [V]: picker `0x888` -> `0xa38`, kind `0x900` -> `0xab0`, server tag/id `0x8b0/0x8b8` -> `0xa60/0xa68`, "what for" `0xe69` -> `0x1099`; 2 = none open, kind 4 = poll, 0xff = unset, POLLS = 10 unchanged.
Every reader of "what for" compares it with 0xff, 1, 8, 0xb or 0xe only, none with 10 [V]. The picker's draw (`+0x23630f8`) has two "is it set" tests: `+0x2363a94` is reached only for kind 0, and `+0x23641b4` gives the same answer for "set" as for "unset with a server", which is the only case Vinny writes [V].
"May use" has a new caller, `+0xc6d3fd0` (roles + "may use" in one, what for 15 from the all-servers witness): the bypass doesn't lift 15, as in Vencord [V].
Find again: "may use" loads "what for" from `[asking+0x1c]` and answers 3 when `value | 2` is 0xe, i.e. 12 or 14 (`+0xc6d41d0`); `--lines emoji_picker.rs autocomplete.rs` give callers. The opener: the callers of `+0x3c83f64`, the one with `#4`.

## link_transform.rs
| what | old | new and guard |
|---|---|---|
| caching parser (hooked) | `+0xcae02e8` | `(0xd719dc4, 0xd71a8fc, 0x1e1acfb9217f1460)` |
| main preparer | `+0x6feae28` | `(0x7b19a20, 0x7b1c014, 0x2dc84e7faaba6abe)` |
| second / third preparer | `+0x6fedc30` / `+0x6fee4e4` | `(0x7b1c2f4, 0x7b1ca88, 0xa75c2cc07dc557d8)` / `(0x7b1ca88, 0x7b1cde8, 0xfdd9a3629555690b)` |
| the list's view | `+0x9ee910c` | `(0xa90e054, 0xa911794, 0x2fe0501920cfc4bb)` |
| message preview | `+0x4f90a3c` | `(0x3a312a8, 0x3a315fc, 0x090a1b94e367950a)` |
| quote builder | `+0xcafd6ec` | `(0xd6e1d14, 0xd6e1fec, 0x0d56bfff85eb7b25)` |
| "only a link to its picture" (hooked) | `+0xcafdb80` | `(0xd6e21d8, 0xd6e2404, 0x712ef0af7b476e22)` |
| "embed drawn as nothing" (hooked) | `+0xcafdaec` | `(0xd6e2144, 0xd6e219c, 0x57dcfd79060a0ea3)` |
| per-embed map / its collect | `+0x6fb04a8` / `+0x6fca304` | `(0x7ad7c90, 0x7ad7ef0, 0xfa73c84b0df45727)` / `(0x7af5b9c, 0x7af5c48, 0xe25b20de8b13d366)` |

- Parser [V]: still `(out, cache, key, &text, flag)`; `text` with first word 0 is `&(ArcInner, len)`, else borrowed (`+0xd719f3c..+0xd719f7c`); a hit needs equal length and `memcmp` 0; on a miss a borrowed text is copied into the cache's own string (`+0xd71a30c..`). `out` grew (0x31 bytes, one more shared pointer at `+0x20`): only Discord's side sees it.
- Return addresses [V]: quote parse `[0xd6c10fc, 0xd6e1eec, 0xd6e0570]` (the builder's `blr` goes to `+0xd6c1040`, handed over as x5 at `+0xd6e0554`); quote check `[0xd6e1fa4, 0xd6e0570]`; embed check `[0x7ad7de8, 0x7af5c08, 0x7b1a150]`.
- The matcher's trap: the collect at `+0x7af5c48` is the **other** one (items 0x30, map `+0x7ad7ef0`). The embeds' is right before it.
- The collect still saves x20 at x29 - 0x10; in the preparer x20 = the message there (`+0x7b19fbc mov x20, x22`, x22 = x0; embeds read from it at `+0x7b1a0f0`) [V].
- Fields unchanged [V]: embeds `+0xc0` by 0x3a8, embed kind `+0x30`, link `+0x390/+0x398`, text `+0x1d8`, forward `+0x218` (`+0x60`, `+0x61`), snapshot `+0x158/+0x150/+0x28` (`+0xd6e21f0..+0xd6e2390`).
- The parser's wrappers are fewer (`+0xd71ba24`, `+0xd71bb8c`, `+0xd71bcb0`, `+0xd71bf6c`, `+0xd71c208`, `+0xd71c39c`; short entries go on into them with a `b`, so no extra frame). The preview comes through islands `+0x7c21738`/`+0x7c2173c`, also plain `b`. Both parts of the caller test (skip 1, take 2) still fit. The one new caller of a wrapper, `+0xbf95a14` (channel_mentions.rs), doesn't draw and gets Discord's own parse.
Find again: the parse core's caller with the 5-argument prologue; `--refs` on it gives the wrappers, `--refs` on those the drawers. Embed check: 22 instructions comparing a 7-letter kind with "article".

## link_stickers.rs
Guards: preparer and view as above; alloc `(0x5063058, 0x50630c8, 0xd33211794d888c6c)` (old `+0x5cac3ec`; same `(size, align)`, same shared heap as the free `+0x50630c8`, which the message's drop reaches through the island `+0x7c0d244`); message drop `(0xdfbb874, 0xdfbc008, 0xb0b4524824020dc3)` (old `+0xd0cef44`).
- Entry [V]: x0 = message, x1 = its `Arc` (message - 0x10) or 0, stack arg 1 = the locked cache (`+0x7b19a78`, `+0x7b19a8c`). All three callers (`+0x38015f8`, `+0x66207dc`, `+0x7b1881c` under `+0x398594c`) take the lock on `[client+0x7d8]+0x10` first and hold it over the call. That they run on the main thread is not proved [G]; the hook checks and does nothing elsewhere.
- Stickers `+0xe8`, items 0x28 (dropped as a name string at item `+0`, `+0xe8ccbd4`); attachments `+0xa0`, items 0x230 (`+0xe8ccd84`), type `+0xa0`, link `+0x1e0` (item drop `+0xe82ee50`: same as old, instruction for instruction) [V]. That `+0xa0` is the type and not another optional string rests on that sameness and the 652 measurement.
- Account: signed in `+0x3870`, id `+0x3898`; author `+0x1d0` -> `+0x38`. The view compares the two (`+0xa9103ac..+0xa9103b8`) [V]. The preparer itself no longer reads the author's id, so the view is the witness for both.
- Readers [V]: media `+0xd243764`, layout `+0xa796c1c` (`+0xa797058`), the view's clone `+0xa8c0438` (from `[message+0xf0]`, `+0xa91058c`), message_row's renderer `+0x67317a0` (`+0x6732c44`: `[view data+0x698]`, stickers at `+0x100/+0x108` of the `ArcInner`). row_body's reader wasn't traced [G].
- message_row still leaves its sticker section on a row with attachments: `+0x6732be0 cbz` / `+0x6732be8 tbz` (was `0x56429b4`/`0x56429bc`), so GIFs still have to go [V].
Find again: the preparer is the largest caller of the parser's wrappers; the message drop is called by the `Arc<Message>` drop; the view asks for `[cache+0x3870]`, then `[cache+0x3898]` in its first 40 instructions.

## Tests
In a clone with the repo's send files: every test of the four modules passes, `--ignored` ones on stable-2.0.101989 included; so does sticker_facts' frozen test. `link_stickers.rs` had no frozen test: it has one now. In the whole workspace 8 tests of `server_names.rs` (stream gateway) fail: their made-up cache is `0xb400` bytes, shorter than the servers' new place (`+0xbde8`). With `0xc000` they pass (tried in the clone, taken back). That module's own `SERVER_NAME` and `CLIENT_CACHE` need porting anyway.

## To see live (lldb)
1. `+0xc6d4014`: `[x0+0x1c]` = 3 in the composer's picker, 0 for a reaction, 0xa for a poll's answer with the bypass on (3 with it off).
2. `+0xc106ea4` in a send with a custom emoji: x0 = `[client+0x7d8]+0x10`, no panic (the lock-order rule above).
3. `+0xd719dc4` while a chat with an emoji link draws: return addresses `+0xd71baa4`, then `+0x7b19bc8`.
4. `+0xd6e2144`: return addresses as listed; `[[x29 of the collect] - 0x10]` = the message, `+0xc0` its embeds.
5. `+0x7b19a20`: `[sp+8]` = locked cache, x0 = x1 + 0x10 or x1 = 0; after a sticker link `[x0+0xf8]` is 1 more.
