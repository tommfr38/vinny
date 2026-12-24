# Port Gateway: gateway, account, own deletes, forgetting (stable 2.0.101652)

Agent port-gateway, 2026-12-17. Static reading of the new build only, except where it says [L] (the integrator's live checks). Rules and tags: [[Research/Port 2.0.101652]]. Offsets are from vmaddr 0x100000000. How these hooks came about (687742, stale offsets): [[Handoff Plugins]].

## 1. Gateway events (`gateway.rs`): ported, tests pass, partly seen live

Everything here is [V] (read in the new code). [L], 2026-12-17: lldb checks 1 to 3 passed for batches of one event (43 traced: same thread, same sequence number and same JSON block from start to finish). Still to be seen: real deletes, and batches of several events (checks 4 and 5).

| what | address | guard | in the module |
|---|---|---|---|
| "apply_batch" | `+0xb0f9cc4` | `(0xb0f9cc4, 0xb0fc04c, 0xe257f22a71834b28)` | probed (`PARSE`) |
| the gateway task's call to it | `+0xaeb52b4` | `(0xaeb51ac, 0xaeb52d0, 0x763ce3b0623fb946)` | checked |
| per-event "dispatch" closure | `+0xae8f334` | `(0xae8f334, 0xae8f4a0, 0x449d35f5718c9974)` | probed (`DISPATCH`) |
| reads an event's JSON | `+0xc1ea084` | `(0xc1ea084, 0xc1ea16c, 0x6507f889304959a6)` | checked |
| frees an event's JSON | `+0xae0671c` | `(0xae0671c, 0xae067bc, 0x8c524bcb23908060)` | checked |
| `gateway.apply` | `+0xafb35a4` | none (found by its strings) | probed, as before |

**The shape changed.** On 687742 one function parsed the batch and Vinny looked for copies of the event in its frame. Now `apply_batch` takes the first event, then pulls the rest itself from a queue or the gateway's channel. The frame copies are gone, and so is the module's code for them.

**The event**, 9 words. Built at `+0xc1ee7e4`..`+0xc1ee874`, freed by `+0xae06c48`:

| word | what |
|---|---|
| 0 | 0/1 = has a sequence number; 2 = no event |
| 1 | sequence number |
| 2, 3, 4 | name: cap, ptr, len (freed by `+0x596adf0` if cap isn't 0) |
| 5 | two u32s, not used |
| 6 | low byte = form of the JSON |
| 7, 8 | the JSON |

Forms of the JSON (`+0xc1ea084`):
- **0**: its own text, ptr in word 7, length in word 8. Used for payloads up to 1 MiB. Freed as `dealloc(w7, w8, 1)`.
- **1**: word 7 points at a box `{cap, ptr, len, start, end}` (0x30 bytes), a slice of the whole payload. Used for payloads above 1 MiB.
- **2**: word 7 points at an `Arc`; ptr at +0x18, len +0x20, start +0x28, end +0x30.

Discord's dealloc is `+0x5cac458` → `+0x7df6058` → the import stub `+0xe20c28c` = `_free`, with no header in front of the block. So a `malloc` block given to an event is freed correctly.

**`apply_batch(x8 = out, x0 = &client, x1 = first event, …)`**
- `[x0]` is the `Arc<ClientInner>` block (strong at +0: `ldadd` at `+0xb0fb2c4`; weak at +8: the downgrade loop at `+0xafb3db0`).
- x1's event is moved in. The caller clears its drop flag (`x25+0x342`) at `+0xaeb51b4`, before the call, and its landing pad (`+0xaeb59b4`) doesn't free the event. One owner, so changing x1's event is enough.
- For each event (current one at `sp+0x260`): closure with x1 = the event and x2 = 0 (`+0xb0fa0d8`), then the kind is read from the name (`+0xd597d54`), the JSON is parsed and applied, then the closure again with x2 = 1 (`+0xb0faec8`), then the event moves into the result.
- The result is a Vec `{cap, ptr, len}` of 0xb0-byte entries: the 9 words, then the outcome from +0x48. There is one push (`+0xb0faf30`), and it copies from `sp+0x260` after the second closure call, so the entry is always the event the closure had.
- **The batch can change threads before `gateway.apply`, in one case.** If applying it left "owed access" (`[task+0x1400]` isn't 0, `+0xaeb5394`), the task awaits `settle_owed_access` (connection.rs:1433) with the batch saved in the task; it picks up again at `+0xaeb3930` or `+0xaeb3bcc`, on whichever worker runs it. Otherwise nothing waits between the two. Vinny's `DONE` list is per thread, so in that case `apply` doesn't find it. That is harmless: the batch already holds the new events, and a list left behind is cleared at that thread's next batch and can't match anything else (the old JSON blocks are never freed, so their addresses aren't used again).
- After the closure the loop loads the name again (`ldr x0,[sp,#0x278]`, `ldr x1,[sp,#0x280]` at `+0xb0fa0e8`) and the JSON from event+0x30 (`+0xb0fa150`), so a change made in the closure is what gets applied.
- It has one stack argument. `inline::probe`'s stub gives back `sp` as it was and jumps to the original, so that argument stays in place.
- The cache lock is taken at `+0xb0f9f1c`, after the entry. **So the first event is rewritten before the lock, every later one under it** (at the closure), for up to 150 ms each (`native::rewrite`'s limit) if a plugin is slow. No deadlock: that wait has a limit, and the one thing Vinny does that takes the lock (`forget`) has its own thread.
- Second caller: `+0xad468c4`, the devtools "faked event" (`ops/content_inventory/devtools.rs`), with its own closures.

**`gateway.apply` (`+0xafb35a4`)**: x0 = &client, x1 = `&{cap, ptr, len}`, entries 0xb0 apart, word 0 = 2 means none. `event_at` and `event_addrs` are right for it. One caller, `+0xaeb5720`.

**What the module does now:** `parse` rewrites x1's event at entry; `dispatch` rewrites each later one when x2 = 0; `apply` only steps in if a batch still holds an old event (it shouldn't). New text always goes into new `malloc` blocks as form 0. The old blocks are not freed: a few hundred bytes per rewritten event, or the whole payload for one above 1 MiB (forms 1 and 2). The entry size 0xb0 is set when the hooks go in, so it is never guessed from a batch on this build.

**Find it again**
- `gateway.apply`: the only function using "panic while applying event" and "dispatch didn't apply" (`--survey`).
- `apply_batch`: in the only function that calls `gateway.apply`, the call right after the "apply_batch" label (connection.rs:1418). It names `state_access.rs` lines 1253-1409.
- The closure: the only function naming "dispatch" with connection.rs near line 1406; it also sits at +0x20 in the vtable passed in x7.
- The JSON accessor: the function `apply_batch` calls on event+0x30.

**lldb checks** (S = slide; pointers, tags and lengths only)
1. `br s -a 0x10b0f9cc4+S`, then let any event come in. `x/9gx $x1`: word 0 is 0 or 1, word 4 is the name's length (14 for a create or delete), low byte of word 6 is 0, word 8 is the JSON's length. `x/2gx *(uint64_t*)$x0`: two small counts.
2. `br s -a 0x10ae8f334+S`: it stops twice per event with the same x1, first x2 = 0, then x2 = 1. `x/9gx $x1` as above.
3. `br s -a 0x10afb35a4+S`: `x/3gx $x1` = cap, ptr, len; with len > 1, `x/2gx ptr+0xb0` is the next event (word 0 is 0 or 1, word 1 the next sequence number).
4. On screen, MessageLogger on, from the other account: send, edit and delete a message. Log: "gateway: rewrote a MESSAGE_DELETE as MESSAGE_UPDATE (… at parse)".
5. The loop's path: `kill -STOP` Discord, then send and delete several messages from the other account, then `kill -CONT`. At least one log line must say "at dispatch", and none may say "the batch still held the old event". **Nobody may run `cargo test` meanwhile:** the unit tests write the same lines into the real `loader.log` (theirs say "json 30 bytes").

## 2. Your account (`account.rs`): ported, replaced by 2.0.101989 ([[Research/Port 989 Gateway]])

| what | address | guard |
|---|---|---|
| READY's user visitor | `+0xc1c3968` | `(0xc1c3968, 0xc1c3d9c, 0x5f78b3efe46d2369)` |

[V] unless marked:
- x0 = the deserializer, x8 = where the result goes. No stack arguments, so `inline::around` fits. The first four instructions are `sub sp` and three `stp`.
- **Ok:** `[x8]` = cap, `[x8+8]` = ptr, `[x8+0x10]` = len of the id's String (stored at `+0xc1c3c18`; the String reader `+0xdc9cb74` → `+0xdc93b14` writes the same three words).
- **Error:** `[x8]` = -1, `[x8+8]` = the error (`+0xc1c39a0`). Both callers compare the first word with -1 (`+0xc1c6720` in `+0xc1c667c`; `+0xc1c5ce4`). Same layout and same niche as on 687742, so only the address and guard changed.
- Both callers belong to the `ReadyHead` visitor `+0xc1c3d9c`: `+0xc1c5ce4` when READY comes as a map, `+0xc1c667c` as a list. They turn an error into -3 and -2, and "no user" into -2 and -1, in their own result; the hook reads the visitor's, before that. A second reader of READY (`+0xb54c5a4` → `+0xb93d9dc`) goes through the same visitor.
- The session handler (`+0xc1ed680`) and the gateway task (`+0xaeb3758`) both lead to it. **[G]** that it runs at every connect and reconnect: the conditions on the way weren't read. The check below shows it.

**Find it again:** the only function using "struct ReadyUser with 1 element".

**lldb check:** `br s -a 0x10c1c3968+S` with Vinny started under lldb. It should stop once or twice per connect. Keep x8, `finish`, then `x/3gx <x8>`: a length of 17 to 19 in word 2, and word 0 not smaller. Log: "account: Vinny knows your account (from READY)".

## 3. Your own deletes (`own_delete.rs`): ported, replaced by 2.0.101989 ([[Research/Port 989 Gateway]])

| what | address | guard |
|---|---|---|
| Discord's local drop | `+0xb0f7014` | `(0xb0f7014, 0xb0f70f8, 0x0fb8dfb7fae23d3c)` |

[V] unless marked:
- `(x0 = &client, x1 = channel id, x2 = message id)`, returns nothing. Same body as the Development twin `+0x7a60ce8`. It takes the cache's write guard, removes the message, and tells the views (local event 9).
- **The delete task reaches it when the request succeeded:** `+0x5487b24` (messages.rs:962) → `+0x54881a0` → `+0xb0f6fd4` → here.
- The task has another exit at `+0x5488158` (`+0xb15e5e4`, outbox.rs:720) that skips this function. It is taken **before any request** [V], when the message's entry in the cache has a flag byte set. **[G]** that the flag means "still in the outbox, never sent": read from the function it calls, not from what sets the flag.
- After every request the task calls `+0x89438ac`. For a delete that went through and has an edit or delete of the same message still pending, that finishes the job itself: `+0xb0f6fd4` → here (`+0x8943b20`), or it applies the pending edit. A refused delete puts the message back (`+0xb0f6dd8`, messages.rs:1317) or, for "unknown message" (10008), only forgets the pending action. No removal there goes around this function (direct calls, five levels deep).
- The function has six call sites. One is in `+0xb0f6fd4`. Five are in `+0xaefbde8` (messages.rs:1337/1353), which replays edits and deletes left pending by the last launch; there it runs when the delete went through, or when Discord answers 10008, "unknown message". At all of them the code after the call sets its registers again, so a Rust replacement is safe.
- `+0xb0f6fd4` has five callers: the delete task, deleting from a report (`+0x8995e1c`), `+0x66423d0`, `+0x6b8652c` (messages.rs:1261) and `+0x89438ac` (messages.rs:1261, see above).

**Find it again:** the only function naming ops/messages.rs near line 1301.

**lldb checks**
1. `br s -a 0x10b0f7014+S`, delete your own message in a test channel: x1 = the channel's id, x2 = the message's id, LR = `+0xb0f6fec`.
2. MessageLogger on: the message stays and turns red. Log: "kept your deleted message (Discord's own drop skipped)" or "(the gateway's delete came first)", and "own_delete: Discord's drop uses the client the gateway showed: yes" (it says NO if `forget` refused to install).
3. MessageLogger off: the message disappears.
4. Delete a message that failed to send (for the flag above): `+0xb15e5e4` is hit and `+0xb0f7014` isn't.

## 4. Forgetting a kept message (`forget.rs`): ported, replaced by 2.0.101989 ([[Research/Port 989 Gateway]])

**One fact under this hook is still [G]** (the last point below). If it is wrong, Discord aborts when somebody clicks a Clear item; not at startup, and not in a loop. Do check 2 before anyone else uses it.

| what | address | guard |
|---|---|---|
| remove a message if its channel is loaded | `+0xacfba5c` | `(0xacfba5c, 0xacfbb0c, 0x65d492864624e2aa)` |
| the channel lookup it uses | `+0xd273434` | `(0xd273434, 0xd2735c0, 0x6729e2dc0fd1e29d)` |
| local event | `+0xafb4fb8` | `(0xafb4fb8, 0xafb5a14, 0xd525d03c71247c3b)` |
| `Location` of messages.rs:1301 | `+0x18e819b0` | line and file name checked at install |

All [V] unless marked:
- **Remove:** `(x0 = &client, x1 = &key, x2 = &channel, x3 = &message, x4 = &Location)`. It copies 32 bytes of key, takes the write guard, looks the channel up, removes the message if the channel is there, and releases the guard through `+0xb0fcba8`.
- **It never inserts:** `+0xd273434` returns 0 when the channel isn't in the map. Its sibling `+0xd274c84`, which the own drop uses, does insert. The guard on the lookup is new.
- **Key:** byte 0 = 1, channel at +8, byte 0x18 = 0x0b. The own drop and the AutoMod loop (`+0xafc0e5c`) write the same three fields and nothing else.
- **Local event:** `(x0 = &client, x1 = &event, x2 = list, x3 = its length)`. The length is only used for event 6, and only if the list isn't 0 (`+0xafb53e4`). Discord passes x2 = 0 for event 9. It copies 0xb0 bytes of event. For event 9 only byte 0 and the channel at +8 are set by Discord, so the rest can be anything.
- **Client:** strong count at +0, weak at +8 (see section 1). The cache pointer is at `ClientInner+0x798` and its lock 0x10 further (`+0xacfba88`). `looks_alive` read +0x7a0 before; that is now a different field, so it reads +0x798.
- **Locks:** taking the cache guard checks the thread's list of cache guards (`+0xb514244`) and panics on a clash, or if the thread holds a lock that comes after the cache (`+0xb77b784`, cache_lock.rs). `vinny-forget` holds neither.
- **Its own thread is fine for the tasks event 9 starts** (basic_guilds.rs:93, rich_presence.rs:1400): `+0xad6b95c` starts them on the runtime handle kept in the client (`ClientInner+0x10`), not on the calling thread's.
- **[G]** Nothing else in there needs a Tokio thread. No direct call within six levels of either function reaches Tokio's "no reactor running" panic (`+0xd0239f8`). The calls through pointers (162 sites in those six levels) were not followed. Check 2 below settles it.

**Find it again**
- Remove: in the function naming automod_blocked.rs near line 132, the call that gets that `Location` in x4.
- Local event: the next call after it in the same loop.
- Lookup: the remove's second call, after the guard.

**lldb checks**
1. Log at start: "found Discord's own message remove: MessageLogger can clear what it kept", then "forget: found Discord's client (1 so far)" once an event arrives.
2. `br s -a 0x10acfba5c+S`, then "Clear Message Log" on a kept message: the thread is `vinny-forget`; `x/4gx $x1` = 1, the channel's id, 0, 0x0b; `x/gx $x2` = the channel's id, `x/gx $x3` = the message's id, `x/gx $x0` = the client the gateway showed. Continue: the message goes, Discord keeps running, log "forget: asked Discord to forget 1 message(s)".
3. Do it once in a server channel and once in a DM: event 9 starts its two tasks only under conditions (`+0xaf6962c`, `+0xb1097f8`), so one clear may not run either. `br s -a 0x10ad6b95c+S` on the `vinny-forget` thread shows when one does.
4. The same with the channel not open, and with several kept messages in one channel.

## Not done, not certain
- Live, only checks 1 to 3 of section 1 have been done.
- `forget`: the [G] above.
- `gateway`: JSON forms 1 and 2 are read and replaced by the module, but need a payload above 1 MiB to show up, so they may never be seen in a test.
