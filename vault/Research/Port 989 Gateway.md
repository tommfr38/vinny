# Port 989 Gateway: events, account, READY, own deletes, forgetting (stable 2.0.101989)

Stream "gateway", 2026-12-22. Static reading of the new build. Rules and tags: [[Research/Port 2.0.101652]]; plan: [[Research/Port 2.0.101989]]; what each hook is for: [[Research/Port Gateway]]. Offsets from vmaddr 0x100000000; "a -> b" is 2.0.101652 -> 2.0.101989. Everything is [V] (read in the new code) unless marked.

## Layouts other streams may need
| what | old | new | read at |
|---|---|---|---|
| `&Client` -> `Arc<ClientInner>`: strong +0, weak +8 | same | same | `+0xbc68bdc` (strong) |
| tokio handle in ClientInner | +0x10 | +0x10 | `+0xb8d02e8` |
| **cache pointer in ClientInner** | +0x798 | **+0x7d8** | `+0xbc689f4`, `+0xb85b2dc` |
| cache lock in the cache's allocation | +0x10 | +0x10 | `+0xbc68a04` |
| cache data behind a guard (`guard+0x18` = lock; data = lock + 0x10) | same | same | `+0xb85b348`..`+0xb85b354` |
| views/observers in ClientInner | +0x7a0 | +0x7e0 | `+0xbc6c1fc` |
| clock in ClientInner | +0xf60 | +0x1030 | `+0xbb4c5e8` |
| **event in a finished batch** | 0xb0 bytes | **0xe8 bytes** | `+0xbc69f00` (push), `+0xbb4a5c8`, `+0xbb4a648` (walk) |
| channel -> messages map: table at cache data | | +0xbe88 (ctrl, mask, .., items +0x18, hasher +0x20), entries 0x2e8 bytes counted back from ctrl: key +0, value +8 (0x2d8), last byte a "used" mark | `+0xe196e0c` |
| a channel's messages (the value above) | | ring of 16-byte entries {`Arc<Message>`, ?}: capacity +0x198, ptr +0x1a0, head +0x1a8, len +0x1b0 | `+0xe0fab70`..`+0xe0fabe4` |
| message id | | `Arc` block +0x1f8, so message +0x1e8 | `+0xe0fabd4` |
| size of a `Message` | | 0x2b0 (a plain Vec of them at the value's +0xb0/+0xb8) | `+0xe0fab50`, `+0xe0facdc` |
| cache key: byte 0 = 1, channel +8, byte 0x18 = 0x0b, 0x20 bytes | same | same | `+0xbc65898`..`+0xbc658a8`, stride `+0xbc6c0a8` |

Functions with the same job:
| job | old | new |
|---|---|---|
| dealloc (ends in `_free`, no header) | `+0x5cac458` | `+0x50630c8` |
| alloc | | `+0x5063058` |
| cache write guard `(x8 = guard, x0 = lock, x1 = &Location)` | `+0xb7d3068` | `+0xc108dd0` |
| cache "upgradable" guard of the batch | `+0xb7d3178` | `+0xc108f2c` |
| lock order check (panics) | `+0xb77b784` | `+0xc0a460c` |
| give a write guard back and tell the views `(client, guard, keys, n)` | `+0xb0fcba8` | `+0xbc6c084` |
| channel's messages, lookup only | `+0xd273434` | `+0xe196e0c` |
| channel's messages, inserted if missing | `+0xd274c84` | `+0xe19871c` |
| remove a message from a channel's messages | `+0xd1ffe88` | `+0xe0faacc` |
| local event `(client, &event, list, n)` | `+0xafb4fb8` | `+0xbb4c530` |
| toast `(client, &toast)`; 0x800000000000000e = "message deleted" | `+0xaf96484` | `+0xbb2cfa8` |
| spawn on the client's runtime | `+0xad6b95c` | `+0xb8d01e8` |
| event name -> kind | `+0xd597d54` | `+0xde98b54` |

**New shape to know about:** writes to the cache from ordinary functions are now often one shared step, `(client, keys, n, …captures, &Location)` in x0..x5, that takes the write guard, does the closure's work and tells the views. What used to be inline in `ops/messages.rs` is now a call to one of these.

## 1. `gateway.rs`: ported
| what | old -> new | guard | find it again |
|---|---|---|---|
| "apply_batch" (probed) | `+0xb0f9cc4` -> `+0xbc68794` | `(0xbc68794, 0xbc6b300, 0xa0e42caf0bd28b55)` | the call before `gateway.apply` in the only function calling both; names state_access.rs 1307..1494 |
| the task's call to it | `+0xaeb52b4` -> `+0xba3c39c` | `(0xba3c278, 0xba3c3bc, 0x32e3f5da506953ec)` | in `+0xba37940` |
| "dispatch" closure (probed) | `+0xae8f334` -> `+0xba122b8` | `(0xba122b8, 0xba12424, 0xa5754ddbb4072390)` | names "dispatch", connection.rs:1630; +0x20 in the vtable `+0x1a5501a8` passed in x7 |
| reads an event's JSON | `+0xc1ea084` -> `+0xce35e9c` | `(0xce35e9c, 0xce35f84, 0xea2476d81d022cdf)` | first thing apply_batch calls on event+0x30 |
| frees an event's JSON | `+0xae0671c` -> `+0xb97d4cc` | `(0xb97d4cc, 0xb97d59c, 0xcf16f4fdf5a8617b)` | called on event+0x30 in the task's clean-up |
| `gateway.apply` | `+0xafb35a4` -> `+0xbb4a554` | none (found by its strings) | `--survey` |

- **The 9 words are the same.** Built at `+0xce3b7ac`..`+0xce3b84x` in `+0xce3a600` (tag/seq, name String, two u32, JSON 0x18 bytes); freed at `+0xba3a7a8`: name at +0x10 by `+0x498b0d0`, JSON at +0x30 by `+0xb97d4cc`.
- **The three JSON forms are the same**: the reader and the free differ only in addresses. Form 0 is freed as `dealloc(w7, w8, 1)` and the name as `dealloc(ptr, cap, 1)`; both end in `_free` (`+0x50630c8` -> `+0x87a8eb0` -> stub `+0xeed4570`), so `malloc` blocks are right.
- `apply_batch(x8 = out, x0 = &client, x1 = first event, ..., one stack argument)`. x1's event is copied out at `+0xbc68a60`..`+0xbc68ac0`, after the cache lock (`+0xbc68a08`). The current event is at `sp+0x2a8`; closure with x2 = 0 at `+0xbc68d34`; name (`+0xbc68d44`) and JSON (`+0xbc68db8`) are read again after it; closure with x2 = 1 at `+0xbc69e48`; push at `+0xbc69ef8`..`+0xbc69f50` copies the 9 words from `sp+0x2a8`. Every normal path from the first closure call reaches the second and the push (followed by machine; the three others are allocation panics).
- The caller gives the event up before the call: its drop flag `x25+0x373` is cleared at `+0xba3c280`, and the landing pad tests it (`+0xba3cbb0`).
- **Changed: entries of a finished batch are 0xe8 bytes** (0xb0 before). `IN_BATCH` follows. `gateway.apply` reads x1 = `&{cap, ptr, len}` as before; word 0 = 2 ends the walk.
- As before, "settle_owed_access" can move the task to another thread between the two (harmless, see [[Research/Port Gateway]]).
- New in the task: READY's user is compared with the cached one and READY_SUPPLEMENTAL is decoded before `apply_batch`. Neither is an event plugins may rewrite.

## 2. `account.rs`: ported
READY's user visitor `+0xc1c3968` -> `+0xce2e8c8`, `(0xce2e8c8, 0xce2ed00, 0x4f03884466e26b8a)`, the only function using "struct ReadyUser with 1 element". x0 = deserializer, x8 = result. Ok = cap, ptr, len (`+0xce2eb7c`); error = -1 and the error (`+0xce2e900`). Its callers (`+0xce2efd4`, `+0xce2fc2c`) compare word 0 with -1. No stack arguments. One instruction more than before (how a temporary's address is made).

## 3. `ready.rs`: ported
| what | old -> new | guard |
|---|---|---|
| the connection task | `+0xaeb3758` -> `+0xba37940` | `(0xba37940, 0xba3d430, 0xd6d26919abb34caa)` |
| JSON moves behind an `Arc` | `+0xc1ea16c` -> `+0xce35f84` | `(0xce35f84, 0xce36128, 0x430ac605ae1bfedf)`, same instructions |
| apply_batch, JSON reader | section 1 | section 1 |

- The message is at x19+0x668 (tag; 7 = event), the event at x19+0x670..+0x6b8. READY is found by name at `+0xba39408`..`+0xba39430` and goes to `+0xba39840`: `+0xce35f84` on x19+0x6a0 puts the JSON behind an `Arc` in the event itself (form 2).
- Writes to the event's slot: that one, and the second try after a failed parse (`+0xba3989c`..`+0xba398ac`: frees the old JSON, writes form 2 with the new `Arc`). The rest are clean-up and landing pads. `+0xba3bf98`..`+0xba3bfc0` then copies the 9 words for `apply_batch`.
- READY's event dies without reaching plugins only where the task ends or gives up (`+0xba39bcc`, `+0xba3a7a8`).

## 4. `own_delete.rs`: ported, hooked one step lower
The function changed: `+0xb0f6fd4` and `+0xb0f7014` are now one, **`+0xbc65874(client, channel, message)`** (messages.rs:1303, only function of that size naming it), which also shows the toast. And it is inlined five times into `+0xba79f48`, the outbox of pending edits and deletes, where a hook on it would miss them. All six places do the removal with one call nobody else makes:

`+0xb855fb8(x0 = &client, x1 = &cache key, x2 = 1, x3 = &channel id, x4 = &message id, x5 = &Location)`, guard `(0xb855fb8, 0xb856134, 0x651db5ee96ead795)`.

- It takes the write guard, gets the channel's messages (inserted if missing), removes the message, gives the guard back. It returns what the removal returned in x0; none of the six callers reads it (`+0xbc658c8`, `+0xba7b9bc`, `+0xba7c45c`, `+0xba7c640`, `+0xba7c890`, `+0xba7c964`: each reloads x0). No lock is held at entry: it takes the lock itself.
- Vinny stands in for it. Skipped, the rest still runs: `+0xbb19504` (forgets the message's "blocked by AutoMod" notice, if any), local event 9 (redraws the channel), the toast. In the old build the first two were skipped with the removal; both are harmless with the message still there.
- The delete task `+0x5487b24` -> `+0x3b8f724` reaches it when the request succeeded (`+0x3b8fdb8`, through the jump `+0x7c1a6e4`). The exit for a message still in the outbox is the same as before (`+0x3b8fd70`..`+0x3b8fda0`), before any request.
- Other callers of `+0xbc65874`: `+0x561f7d0`, `+0x649206c`, `+0x94ffc2c`, `+0x955f914` (report): the same four as before.

## 5. `forget.rs`: ported
| what | old -> new | guard |
|---|---|---|
| remove if the channel is loaded | `+0xacfba5c` -> `+0xb85b274` | `(0xb85b274, 0xb85b3ec, 0xdd3a2bfdfc9a3ca0)` |
| the lookup it uses | `+0xd273434` -> `+0xe196e0c` | `(0xe196e0c, 0xe196f40, 0x8266dd7e9fda302b)` |
| local event | `+0xafb4fb8` -> `+0xbb4c530` | `(0xbb4c530, 0xbb4d0a0, 0xa6470b552d53f1a8)` |
| `Location` of messages.rs:1303 | `+0x18e819b0` (1301) -> `+0x1a566840` | line and file name checked at install |

- **The remove has one argument more:** `(x0 = &client, x1 = &key, x2 = 1 (number of keys), x3 = &channel, x4 = &message, x5 = &Location)`. The key isn't copied; it only has to live through the call. As AutoMod calls it: `+0xbb59934`..`+0xbb59970` (automod_blocked.rs:132).
- The lookup returns 0 when the channel isn't there and never inserts.
- Local event: still `(client, &event, list, n)`, 0xb0 bytes copied (`+0xbb4cd68`), list and n only used for event 6 with a list. Event 9 = byte 0 and the channel at +8.
- **New: writers off Discord's runtime.** Both removes first ask whether the thread runs on the client's runtime (`+0xc40a830`; "no runtime" is an answer, not a panic). If not, they count themselves as waiting (ClientInner+0x10d8), and as done after the lock (+0x10e0), which makes a running batch end early. Balanced inside the function; it suits `vinny-forget`.
- Tokio's "no reactor" and "no current runtime" panics: not reachable by direct calls within 8 levels of any of the three functions. The one path there (`+0xc49bbb8` -> `+0xc4bc1d0`) is only for a missing handle, and `+0xb8d01e8` always passes the client's own (`+0xb8d02e8`). Calls through pointers weren't followed [G]; lldb check below.

## 6. `inject.rs`: ported (Enqueue and the stand-in for local updates)
Callers and shape are the same as in [[Research/MessageLogger Media]] (agents 5 and 12).

| what | old -> new | guard |
|---|---|---|
| local apply (hooked) | `+0xad3f43c` -> `+0xb897d58` | `(0xb897d58, 0xb897ef8, …)` |
| cache write lock | `+0xb7d3068` -> `+0xc108dd0` | whole function |
| on the client's runtime? | `+0xb5944ac` -> `+0xc40a830` | same instructions |
| apply by name | `+0xb76c738` -> `+0xc344328` | whole function |
| name -> kind, then the kind's apply | `+0xd27c838` -> `+0xe1a09ec` | whole function |
| the kind's apply | `+0xd265194` -> `+0xe18b2b0` | whole function |
| release, tell the views | `+0xb0fdc10` -> `+0xbc6d2dc` | whole function |
| drop the changes / their buffer | `+0xd62dab0`, `+0x6a68f1c` -> `+0xdf53298`, `+0x69ef704` | still 0xa8 each |
| Discord's own local MESSAGE_UPDATE | `+0xb087280` -> `+0xbc10dc8` | whole function |
| MessageUpdate visitor / reducer | `+0xdb07dfc`, `+0xd39bb40` -> `+0xe789d1c`, `+0xe259a40` | whole functions |
| optimistic edit, its return address | `+0xb0f81e8`, `+0xb0f844c` -> `+0xbc66a00`, `+0xbc66bdc` | whole function; the `bl` is checked at install |
| Remove Attachment | `+0x547d34c` -> `+0x3b7e144` | calls `+0xbc10dc8` through the jump `+0x7c1a3c8` |
| rollback / takes the saved action / outbox | `+0xb0f6dd8`, `+0xb0f7fbc`, `+0xaefbde8` -> `+0xbc656d0`, `+0xbc667d4`, `+0xba79f48` | whole functions |
| Message to JSON | `+0xdabd188`, `+0xda91f2c`, `+0xda91ad4`, `+0xdac3880` -> `+0xe6ddc1c`, `+0xe6b29ac`, `+0xe6b2554`, `+0xe6e4374` | whole functions |
| `Location` group_dms.rs:49 | `+0x18e786f0` -> `+0x1a55e3e8` | line and file checked at install |

The hashes are in the code (`GUARDS`, `OWN_GUARDS`).
- `Args`, `Out` (0x20 bytes: flag, then the changes), key and Location: the same (`+0xb897e24`..`+0xb897e98`; as Discord fills them `+0xbc10e24`..`+0xbc10e6c`).
- **Changed: the name -> kind step is a table lookup inside `+0xe1a09ec`**, no longer a call to the comparing function (`+0xde98b54` now only serves the gateway loop). Its guard went; `+0xe1a09ec` covers it.
- Still true: only `id` and `channel_id` are required (the visitor's two "missing field" calls, `+0xe78b44c` and `+0xe78b48c`); attachments and embeds are only replaced when the update has them (`+0xe25c1e0`, `+0xe25c1a0`; message +0xa0 and +0xb8 as before).
- The rollback now also accepts "no message" (first word 2) and then only cleans up. The outbox still reaches it only after its "was refused" step (`+0xba7c77c`).
- The reducer is found through the handler table: `{name, length, function}` with "MESSAGE_UPDATE" at `+0x1a8028c0`; GUILD_DELETE's is `+0xdeba980` at `+0x1a802728`.

## 7. `own_removal.rs`: ported
| request | old -> new | guard |
|---|---|---|
| remove a friend | `+0xc39a4dc` -> `+0xcf904fc` | `(0xcf904fc, 0xcf906c8, 0x06d3cbbcd2f4fb90)` |
| leave a server | `+0xc3bfe80` -> `+0xcfb9bf4` | `(0xcfb9bf4, 0xcfb9e5c, 0xfb2d8b366257f302)` |
| leave a group | `+0xc3b8c7c` -> `+0xcfb1c48` | `(0xcfb1c48, 0xcfb1c84, 0xe7a4c9f7fedd7e08)` |
| leave several groups | `+0xc3b8cb8` -> `+0xcfb1c84` | `(0xcfb1c84, 0xcfb1cb8, 0xdb912c98968b1325)` |

- The id is in x1 (it goes straight into the path); for several groups x1 = ids, x2 = how many (its one caller `+0x5d0e684` passes the Vec's pointer and length, `+0x5d0e764`).
- Friend: path template `+0x164a8db4`; server: `+0x164c840f` (guild_admin.rs:733). Groups: the future's vtable leads to its poll: `+0x1a608628` -> `+0xcf45908` (group_dms.rs:161), `+0x1a60a4e8` -> `+0xcf45cf8` (group_dms.rs:73, "/users/@me/channels/bulk-leave").
- The first two share `+0xce76f28`, as they shared `+0xc22d054`.

## 8. `auth_sessions.rs`: ported
Login list from bytes `+0xc434178` -> `+0xd03a844`, `(0xd03a844, 0xd03a904, 0x59a4f3d7e57db63a)`, same instructions. x0 = {pointer, length, 0, 0, pointer, length} (`+0xcea8938`..`+0xcea8950`, its only caller). Its one reader of fields, `+0xc474028` -> `+0xd06c04c` ("user_sessions"). Route account.rs:208: `+0xcf5564c`.

## 9. `server_names.rs`: ported (needs the emoji stream's `emoji_facts.rs`)
| what | old -> new | guard |
|---|---|---|
| takes the batch's lock | `+0xb7d3178` -> `+0xc108f2c` | `(0xc108f2c, 0xc109230, 0xc15e315354d2a5c6)` |
| applies an event | `+0xb78cbd4`, `+0xb78dd40` -> `+0xc0a5108`, `+0xc01ab74` | in `WRITE_STEPS` |
| the loop's other writes | `+0xb78ce34`, `+0xb78d508`, `+0xb78d764` -> `+0xc0a5370`, `+0xc0a5a48`, `+0xc0a5ca4` | in `WRITE_STEPS` |
| a server's name | `+0xd28c13c` -> `+0xe15f9b4` | `(0xe15f9b4, 0xe15faec, 0x8a2ee09f4f12b9ec)` |

- Servers: table at locked cache +0xbde8, entry 0x3c8, name at the entry's end - 0x228, length at - 0x220 (`+0xe15faa8`..`+0xe15fac4`). The emoji stream found the first two on its own.
- The lock is held at the closure for every event: taken once at `+0xbc68a08` ("upgradable": +0x14), and in the loop only the four calls that get the guard (`sp+0x1a8`) change it. Each turns it to "write" and back before it returns.
- **A batch can now end early** (a time and count limit, or a waiting writer: `+0xbc69f54`..`+0xbc69f98`). The next event is then simply not fetched, so none is lost and the lock isn't dropped between events.
- A READY prepared beforehand now waits at cache lock + 0xbd90 (was 0x52a0).
- [G] That nothing takes a lost server out before its GUILD_DELETE is applied was traced on 652 and not traced again. If wrong, the notice shows the number, as before.

## Lock order (asked by the emoji stream)
The check `+0xc0a460c` looks at the calling thread's own list of held locks, and now also refuses the cache lock on a thread that holds the store's persister lock. None of these files can bring that about:
- `forget.rs` and `inject.rs` have Discord take it on Vinny's own threads (`vinny-forget`, `vinny-inject`), which hold no lock of Discord's: every Discord function they call gives its locks back before it returns.
- The stand-ins in `inject.rs` and `own_delete.rs` take no lock. They run Discord's function, on Discord's thread, where Discord called it.
- `gateway.rs`, `ready.rs`, `account.rs` and `server_names.rs` never take it; the last only reads under the batch's own lock.

## Not proven live, with lldb checks
Compare ids, never print them (D15).
1. `+0xbc68794` and `+0xba122b8`: the log's gateway lines come, a message shows up. At `+0xba122b8`, x2 is 0, then 1, for each event.
2. `+0xb855fb8`, delete one of your own messages with MessageLogger on: lr = `+0xbc658c8`, x2 = 1, the ids at x3 and x4 are the channel and message. The message stays, marked deleted; the toast still shows.
3. `+0xb85b274`, clear a kept message: thread `vinny-forget`, x2 = 1, x3 -> channel, x4 -> message. Then `+0xbb4c530` with byte 0 of x1 = 9. Discord must keep running (no "no reactor" panic) and the row goes.
4. `+0xb897d58`, Clear Message History: thread `vinny-inject`; after it, the byte at the x8 it was called with is 1. Also edit a message (lr = `+0xbc66bdc`: passed over) and remove an attachment (lr = `+0xbc10e70`).
5. RelationshipNotifier on: the log says `server names: N of M known`. Open User Settings with BetterSessions on: `auth sessions: … (N logins)`.
6. Remove a friend or leave a server or group: only reading, not tested live on this build.
