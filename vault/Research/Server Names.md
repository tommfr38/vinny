# Server names (which server you lost)

Agent "send-hook", 2026-12-17. Build: **stable 2.0.101652** only. Offsets from vmaddr 0x100000000. Tags: **[V]** read in the code, **[L]** seen live, **[G]** guess. Code: `crates/loader/src/server_names.rs`. Seen live 2026-12-17 (pid 89449): 69 of 69 names read; the notice itself not yet, nobody left a server.

**Why.** READY names 0 or 1 of the servers on this build [L] and GUILD_DELETE only carries the id, so RelationshipNotifier could only say "Server" and a number. Discord has every name in its cache.

**What it does.** Right before Discord applies a GUILD_DELETE, Vinny copies the server's name out of the cache. After Discord applied it, the copy of the event that plugins get has it as `name`, if Discord sent none. Discord's own event isn't touched. RelationshipNotifier uses what it remembers first, then that name, then the number. `unavailable: true` (the server is only down) is left alone and stays silent.

## Where, and why no lock is taken
The event's path is in [[Research/Port Gateway]]: "apply_batch" `+0xb0f9cc4` loops over the events; for each it calls the "dispatch" closure `+0xae8f334` with x2 = 0, then decides the kind, then applies it. The name is read at that call, for every event of a batch, the first one too.

- **Discord holds the cache lock there.** `apply_batch` takes it before the loop (`0xb0f9f1c`) with `+0xb7d3178`, and gives it back after the loop (`0xb0fb394`..`0xb0fb3b8`) [V]. That function adds 0x14 to the lock word: one reader plus the "upgradable" bit. Others may read; nobody else may write.
- **It isn't held for writing at that moment.** Every write in the loop is a step of its own that turns the lock to "write" (-0xc) and back (+0xc) before it returns: `+0xb78cbd4` (the event itself, in `+0xb78dd40`), `+0xb78ce34`, `+0xb78d508`, `+0xb78d764` [V].
- So this thread already keeps every writer out, and Vinny reads the cache as it is. **It takes no lock**, so it can't wait, can't block itself and can't trip Discord's check. (A read lock would also pass that check here. At `parse`, before the lock, it would be needed; that's why the name isn't read there.)
- **The client** is x0 of `apply_batch`, remembered per thread by `gateway::parse`; `apply_batch` never waits in between, so the closure runs on the same thread [V]. Cache = `[[x0] + 0x798] + 0x20`, as `apply_batch` itself finds it.
- `gateway.apply` can run on another thread than the batch did ([[Research/Port Gateway]]), so the names wait in a shared list, by server id.

## Is the server still there then?
Yes, by everything read; one step is [G].
- The name is read before Discord decides the event's kind (`+0xd597d54`) and applies it [V].
- **An event is applied in one way only** [V]: `apply_batch` → `+0xb78cbd4` → `+0xb78dd40` → `+0xd2744e4`, each with a single caller. There is no second, local way, for example when you leave a server yourself.
- `+0xd3f517c` takes an entry out of the server table (marks the slot, copies the 0x3c0 bytes out). It has four callers [V].
- Three of them replace the entry: `+0xd18c738`, `+0xd279ed8`, `+0xd38d458`. On every path they put one back with `+0xd540a9c`; the only exit without it is when there was no entry [V].
- Only `+0xd16e5e0` takes it out for good. Its one caller is `+0xd5a7100`, the handler named "GUILD_DELETE" in the table of event handlers (`+0x190ecff0`, and again `+0x190f27a0`) [V]. It only does so when the event's `unavailable` isn't true (`0xd5a7598`), so a server that is down stays in the table and can still be named.
- **[G]** Nobody but the apply function calls that handler. Both tables are only read to build a lookup from names to handlers once (`+0xd47aef8`, domains/mod.rs:212) [V]; who else uses that lookup wasn't followed.

If the guess is wrong, the notification shows the number, as before. Nothing else depends on it.
Not followed: code that throws the whole cache away (logging out), and servers a new READY no longer lists.

**The count in the log can't come too early** [V]: a READY prepared beforehand waits at cache + 0x5290 and is put into the cache when a batch begins (`+0xb7d3178` → `+0xd21c314`), before the loop. The count is taken at the first event that isn't READY or READY_SUPPLEMENTAL, once the table isn't empty.

## The name
Server table and entries: [[Research/Message Send]], "FakeNitro's facts". Name: entry + 0x1a0 (shared string, text at pointer + 0x10), length + 0x1a8, as Discord's own getter `+0xd28c13c(cache, server) -> (ptr, len)` reads it [V]. It isn't called, because it hands out a counted copy that would have to be freed.

## Guards and how to find them again
None of these is called; each holds a fact the code relies on. If one differs, no name is read and the event goes on as it came.
| what | range, FNV | find it again |
|---|---|---|
| "apply_batch" | `(0xb0f9cc4, 0xb0fc04c, 0xe257f22a71834b28)` | [[Research/Port Gateway]] |
| takes the batch's lock | `(0xb7d3178, 0xb7d3474, 0x6b111664a3e520e0)` | the call in "apply_batch" that gets the `Location` state_access.rs:1253 |
| applies the event | `(0xb78cbd4, 0xb78ce34, 0x3f68c92dd7be7495)`, `(0xb78dd40, 0xb78e00c, 0x0adfc53d81c603ef)` | the call with state_access.rs:1288, and the one call in it |
| the loop's other writes | `(0xb78ce34, 0xb78d088, 0x350cee168f9609ff)`, `(0xb78d508, 0xb78d764, 0xf0dc01faa9681cf9)`, `(0xb78d764, 0xb78d9e0, 0x0faeb5afc7bca9d4)` | the calls with state_access.rs:1340, :1329, :1361 |
| a server's name | `(0xd28c13c, 0xd28c2c0, 0x86c1937a067a488e)` | called by the "leave server" dialog (server_menu/leave.rs:19) |

## Checked live 2026-12-17: 1, 2 and 3 as described
1. RelationshipNotifier on, every other plugin off, plain launch. The log says `server names: a plugin told that you lost a server is told its name`, and once, at the first event after READY, `server names: N of M known`. M is the number of servers, N should be the same. It is read by the same code, at the same call, under the same lock as a real GUILD_DELETE.
2. RelationshipNotifier off (and NewGuildSettings and ServerListIndicators, which also ask for GUILD_DELETE): no `N of M` line.
3. `emoji_facts.rs` now shares its walk over the servers with this. So once more: FakeNitro with `VINNY_PREMIUM=0`, one send with another server's emoji becomes a link.
4. Not testable without leaving a server: the notification itself. Unit tests cover the way from the cache to the text of the notification.

## Different from Vencord
Vencord says nothing when you leave a server yourself: it notes the id in `leaveGuild` (`manuallyRemovedGuild`). Vinny's plugin has no such note, so it also tells you about servers you left on purpose. That was so before; it would need a hook on Discord's own "leave server". Not built.

**READY can leave out a server you are in** [L] (2026-12-22, second account: 1 listed at some launches, 2 at others, both shown in Discord). RelationshipNotifier now counts a saved server as lost only if the cache, read right after READY, hasn't got it either. If the cache can't be read or names no server at all, nothing is said.
