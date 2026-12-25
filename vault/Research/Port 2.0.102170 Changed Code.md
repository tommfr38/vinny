# Port 2.0.102170: code that looked changed

Old build 2.0.101989, new build 2.0.102170. These are the addresses the matcher called changed, or could not place. Data: `Port 2.0.102170 data/port.txt`.

**Result: none of this code changed.** One function had moved and was not found (WhoReacted), and one table had moved (a gateway test). The rest were false alarms. Nothing here was seen running.

How it was compared: every instruction of the old and new function side by side. Branch targets and page addresses were worked out, then the functions called and the data loaded were compared too. [V]: read in both binaries. [G]: a guess.

## Clearing kept messages (`forget.rs`)
- Lock order check `+0xc0a460c` -> `+0xc43bd68`. Both are 472 bytes of the same code [V]. The old one has 12 zero bytes behind it (padding), which made 484.
- What it calls is the same three calls deep, its core `+0xc493774` -> `+0xbfb6f98` included [V]. It has 7 callers in both builds [V].
- So the rule still holds: Discord ends itself if a thread takes the cache lock on top of another. Vinny keeps clearing on its own thread.
- AutoMod's loop `+0xbb587d0` -> `+0xbb58650` and local events `+0xbb4c530` -> `+0xbb4c3b0`: the same code, calls and data [V]. The "calls" flags in port.txt were data that had moved.
- Find again: the remove `+0xb85b0b4` calls the cache's write lock `+0xc4a606c`, which calls the check. Its panic text starts "a queued cache read" [V].

## WhoReacted: storing the answer (`who_reacted.rs`)
- `(0xc433668, 0xc433ccc)` -> `(0xc553588, 0xc553bf4, 0x511a5946adf43872)` [V]. 1584 bytes of the same code, fields included; 8 fewer padding bytes behind it. No other function in the new build has this code [V].
- Contract, read in the new code [V]:
  - x0 = &answer, the only argument; nothing is returned.
  - Answer: the emoji's text +8, its length +0x10, message +0x18, super +0x20, people +0x28 (moved out), client data +0x40, and at +0x50 a number that must equal the one kept with the reaction, or the answer is dropped.
  - It takes the list's lock itself at client data +0x8e68, which is +0x8e78 in Vinny's client (`LIST_LOCK`), and gives it back on every way out.
- The list it writes to is the one Vinny reads: insert `+0xc4096f4` -> `+0xc528ce8`, get `+0xc4097d0` -> `+0xc528dc4` [V].
- The other 49 ranges of the file have the same code as before [V].
- Find again: three small functions `+0x2075cbc`, `+0x2122c24` and `+0x21d79a4` (same places in both builds) call it at their +0x10, through a branch island (see below).

## Gateway (`gateway.rs`)
- The code that builds an event, `+0xce3a600` -> `+0xce3b040`, is the same, and so is what it calls [V]. The flag was data that had moved.
- The test was wrong, not the module. It still had the old addresses of Discord's table of handlers, so it read a row of another event.
- MESSAGE_DELETE `+0x1a802890` -> `+0x1a802930`, MESSAGE_DELETE_BULK `+0x1a8028a8` -> `+0x1a802948` [V]. Both still point at one function, `+0xe257ae8`.
- The whole table (90 rows, from `+0x1a802678`) has the same names in the same order, and each function has the same code [V].
- Find again: the 24-byte row {name, length 14, function} whose name is MESSAGE_DELETE and whose function is also in the next row.

## Constants loaded through a page register
The offset within the page changed because the constant moved. The 16 bytes are the same [V]:

| Function | At | Constant | Bytes |
|---|---|---|---|
| `+0x7edc614` -> `+0x7edc638` (`deleted_media.rs`) | +0x334 | `+0x109ca310` -> `+0x109caf20` | `0102040810204080` twice |
| `+0xc6b74d0` -> `+0xc6b7f10` (`sticker_unlock.rs`) | +0x234 | the same one | the same |
| `+0xaa15104` (`deleted_media.rs`, `window_refresh.rs`) | +0x2f8, +0x32c, +0x800, +0x838 | `+0x14905460` -> `+0x14906060` | `002474c9002474c90024f4490024f449` |

- In each case every way to the load comes from the instruction that sets the page register, with nothing writing it in between [V].
- `deleted_media.rs` only names `+0xaa15104` as the end of the range before it. `window_refresh.rs` hashes the function: its new hash `0x36bf44a277000892` is right.
- The frozen test of `deleted_media.rs` passes as it is. It works its branch distances out from the addresses, so no instruction word needed a new value.

## Better Folders (`folder_sidebar.rs`)
- `+0xc11a2c8` (old) drops a shared pointer: count down, free at zero. In the new build it is `+0xc4b7564`, with the same code [V].
- `+0x7c1ca8c` is one instruction, a jump to `+0xc4b7564`: a branch island, which the linker adds when a call would be too far [V]. Counting those jumps, both builds have 31015 calls to it.
- It doesn't matter: nothing merged, nothing to edit. `+0x4367710` and `+0x4381048` are the same code as before.

## For the next port
- The matcher doesn't follow islands. If a target is a lone `b`, follow it before comparing. That is probably also why WhoReacted's function was lost [G].
