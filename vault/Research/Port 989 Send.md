# Port 989 Send (send, edit, stickers) — stable 2.0.101989

Agent "send", 2026-12-22. Plan: [[Research/Port 2.0.101989]]. What each function means and why it was chosen: [[Research/Message Send]], [[Research/Message Edit Save]], [[Research/FakeNitro Stickers Send]], [[Research/FakeNitro Stickers Upload]], [[Research/FakeNitro Stickers Picker]] (all for 652). Offsets from vmaddr 0x100000000. **[V]** read in the 989 code, **[L]** seen live, **[G]** guess. Nothing here is [L] yet.

How it was compared: old and new disassembly side by side, every differing instruction looked at, every call paired. "Same body" below means instruction for instruction the same apart from call targets and data addresses.

## For every stream (drive and question above all)
| what | 652 | 989 | layout |
|---|---|---|---|
| **client → cache** | client `+0x798` | client **`+0x7d8`** [V] | lock still at cache + 0x10 |
| `(cx) -> &store` | `+0x5299ecc` | `+0x3d06ea0` `(0x3d06ea0, 0x3d06f2c, 0xf218e637aa17a800)` | client still at store `+0x20` (`+0x9567018` adds it) [V] |
| cache read lock / unlock | `+0xb7d06b4` / `+0xadb1190` | `+0xc106ea4` / `+0xb924da0` | paired in 5 functions; the emoji stream proves them |
| channel record | `+0xd1e4ce4(locked cache + 0x3690, &ch)` | `+0xe0e8794(locked cache + `**`0x3af0`**`, &ch)` | see below |
| alloc / free | `+0x5cac3ec` / `+0x5cac458` | `+0x5063058` / `+0x50630c8` | same arguments |
| submit (Enter) | `+0x52038dc` | `+0x3c6ff0c` `(0x3c6ff0c, 0x3c70734, 0xd847f99daca55978)` | `(pane x0, w1 = 1, window x2, cx x3)` [V] |
| send | `+0x5202de0` | `+0x3c6f410` | `(pane x0, channel x1, typed x2, len x3, *message x4, window x5, cx x6)` [V] |
| save an edit | `+0x5236a48` | `+0x3ca318c` | `(pane x0, window x1, cx x2)` [V] |
| **file add** (pasted image) | `+0x521b81c` | `+0x3c88b8c` `(0x3c88b8c, 0x3c88d3c, 0xdcff219e799c97d4)` | `(pane x0, &String name x1, &Vec<u8> x2, cx x3) -> w0`, both moved in [V]. The item inside grew 0x3b0 → 0x3b8 (boxed 0x3c0 → 0x3c8); only Discord sees it |
| add's inner gate | `+0x521cf60` | `+0x3c8a398` | `(pane, &Vec<item 0x3c8>, &Vec<0x28>, cx)` [V] |
| frees a message | `+0x4fffca0` | `+0x3aa07d8` | `(*message)` |
| too long + notice | `+0x5222fc0` | `+0x3c90824` | `(pane, ptr, len, cx) -> 1` |
| pane has a channel / channel | pane `+0x0` / `+0x8` | the same [V] | |
| pane fields submit reads (their meaning isn't checked) | `+0x7d0`, `+0x884`, `+0x1820`/`+0x1824` | `+0x980`, `+0xa34`, `+0x1a80`/`+0x1a84` | |
| composer's table of functions | lookup `+0x502e0a8`, data `+0x18a02318` | lookup `+0x3acef88`, data **`+0x19f4fe90`** | same order of slots |

Channel record, exactly: "server of a channel" (`+0xbc8db80`) computes `[guard] + 0x3b00` where 652 had `+ 0x36a0`. `[guard]` is the lock word; the locked cache is `[guard] + 0x10`. So in the locked cache it is **+0x3af0** (was +0x3690).

**Branch islands, new in this build:** calls between far parts of the binary go through single `b` instructions in a block around `+0x7c16000`–`+0x7c30000`. `--refs` of a function then shows one `b` from the island: ask `--refs` of the island for the real callers. The matcher stops at them too.

More of the pane's functions, matched and compared, for whoever needs them (no guard of this stream is on them):
| what | 652 | 989 |
|---|---|---|
| empties the box (table slot `+0x18` → `+0x3a00924`) | `+0x5203400` | `+0x3c6fa30` [V] |
| opens Discord's warning dialog | `+0x51288f0` | `+0x3be3a80` [V] same body |
| takes the reply | `+0x51333e0` | `+0x3bee0f4` [V] same body |
| attach a batch of files | `+0x518e824` | `+0x3c1a7a0` [V] same but for one pane field, `+0x3780` → `+0x3958` |
| reads the waiting files | `+0xad726c8` | `+0xb8dafac` [V] the store it reads moved: `+0x7eb8` → **`+0x86c8`** in what `[x0]` points to; its item grew 0x470 → 0x478 |
| "upload text" (ops-uploads) | `+0xb211868` | `+0xbdb6ff8`, island `+0x7c1b5a8` [V] its items grew 0x220 → **0x230**, fields at +0x178/+0x180/+0x218 now +0x188/+0x190/+0x228 |
| paste handler | `+0x522a090` | `+0x3c970c4` [G] **rewritten** (5056 → 2484 bytes): read it afresh, nothing about it is proven |
| may send text / may attach files | `+0xb1c3354` / `+0xb1c2c0c` | `+0xbd66ad0` / `+0xbd6641c` [V] same but for one field, `+0xf60` → `+0x1030` |
| strips `@silent` | `+0xd6843b8` | `+0xe2ea5bc` (same body) |
| the send task | `+0xaedf1c0` | `+0xba62a00` (found from the task's table `+0x1a5641d8`) [V] |
| text into the request | `+0xb60dec0` | `+0xbf2bad4` |

## Send (send_hook.rs): ported, all [V]
Every guard was read in the new code. The message's layout, the tags (0xc text, -1 with files), the strings at +0x8 / +0x28, the list at +0x20 and the flags at +0x38 / +0x40 are the same.
| const | 989 guard | what changed in the body |
|---|---|---|
| SEND (hooked) | `(0x3c6f410, 0x3c6f8bc, 0x91c32b70330c9ece)` | nothing. One caller, the send step |
| CLASSIFY | `(0xc6b86c8, 0xc6b8d8c, 0x72ed2f3d8a86e199)` | stack frame smaller |
| SEND_STEP | `(0x3c70734, 0x3c7083c, 0x6803f5230c97c544)` | copies the same 0x48 bytes |
| SEND_TEXT | `(0x3c6e89c, 0x3c6ed94, 0xbccc1ca01d897d2b)` | pane field offsets |
| SEND_FILES | `(0x3bef6b0, 0x3bef7dc, 0x576f1f0f098e0cc9)` | |
| SEND_FILES_TEXT | `(0x3c719ec, 0x3c71e08, 0xccf810b737c774ed)` | length check is still first |
| SEND_LATER | `(0x3c8df94, 0x3c8e4b0, 0x8b4f38f9edb22de7)` | |
| DROP_MESSAGE | `(0x3aa07d8, 0x3aa08d4, 0xf0436c898273f673)` | nothing |
| TOO_LONG | `(0x3c90824, 0x3c908cc, 0x79f2f109e8079a73)` | |
| TOO_LONG_CHECK | `(0xbdb5b54, 0xbdb5cfc, 0x2495bb542e63313f)` | client +0x7d8; reached through island `+0x7c1b594` |
| TOO_LONG_COUNT | `(0xc6b9d60, 0xc6b9dc0, 0xd03f536b7ae757d4)` | still 0x7d1 |
| ALLOC / FREE | `(0x5063058, 0x50630c8, 0xd33211794d888c6c)` / `(0x50630c8, 0x5063114, 0xecded33f6dbd295c)` | one more argument on alloc's failure path |
| STORE | `(0x3d06ea0, 0x3d06f2c, 0xf218e637aa17a800)` | |
| SERVER_OF | `(0xbc8db80, 0xbc8dd44, 0xd6553fd2e1bba632)` | the map's offset |
| DROP_STRINGS | `(0x3a78b20, 0x3a78b5c, 0x5a0214506882e9e8)` | **the matcher's `+0xb8fc72c` is wrong** (it has a -1 check). This is the one SEND and DROP_MESSAGE call on message + 0x20 |

The task still strips `@silent` first and then copies the one text into the request, so the row and the request get the same text.

Find again: SEND is the last call of the send step; the send step is what submit calls after CLASSIFY; pane_submit.rs line references lead to submit and send text.

## Edit (edit_hook.rs): ported, all [V]
| const | 989 guard | |
|---|---|---|
| PREPARE (hooked) | `(0xbd65738, 0xbd65b9c, 0x803bda5d89b32cb0)` | ops/composer.rs:507/522. `(&client, channel, message, text, len; x8 outcome)`. Tags unchanged: …00 same text, …01 empty, …02 too long, …03 wait, else a String. Still compares before the emoji conversion |
| SAVE (hooked) | `(0x3ca318c, 0x3ca3b5c, 0x828f84308bda3f40)` | pane_edit.rs:332/340/358. The one caller of PREPARE, through island `+0x7c1b200`. Frees its own copy of the text. Tag 3 calls the table's second function and leaves the box |
| TOO_QUICK (hooked) | `(0x3c71678, 0x3c716f4, 0x954b54667690030b)` | `(pane, cx)` |
| TABLE_LOOKUP / TABLE_COPY | `(0x3acef88, 0x3acefbc, 0x7f60cd4492935005)` / `(0x37bba1c, 0x37bbac8, 0x8952be17476423d1)` | |
| TOO_QUICK_JUMP | `(0x3a00aa4, 0x3a00aa8, 0x6566b812779cc1bb)` | |
| TABLE_SECOND | `+0x19f4fe98` | was `+0x18a02320`; all 13 slots correspond |

PREPARE still takes the cache's lock itself on every path (`+0xb80f3a4`), and SAVE holds none when it calls it.

## Stickers sent (sticker_send.rs, sticker_file.rs): ported, all [V]
| const | 989 guard | |
|---|---|---|
| DISPATCH (hooked) | `(0x3c850ec, 0x3c8522c, 0xea367fb2f2902b72)` | same arguments |
| PICK (hooked) | `(0x3c84dd8, 0x3c84f34, 0xb53af3b11907168e)` | window x5, cx x6 |
| SUBMIT | `(0x3c6ff0c, 0x3c70734, 0xd847f99daca55978)` | the Enter slot still passes 1 |
| PEEK / REMOVE | `(0xb74766c, 0xb747780, 0x0126abf539e63a4c)` / `(0x60a4ba8, 0x60a4c7c, 0x67fd7a81e9d4ce18)` | item id at +0x18, -1 is none |
| DROP_ITEM / its body | `(0xb7440d4, 0xb744110, 0xe81e2e2cd21ae089)` / `(0x498b0d0, 0x498b0dc, 0x23059ea3f68689f6)` | was one branch; now calls a function that only returns (`+0x24b88`, by island `+0x7c2b5e4`), then the body. It is what Discord's own classifier frees its peeked copy with |
| ADD | see the top | |
| relied on | the slots, staging, the take, the classifier's peek; the add's chain, item maker, type by extension: in the source | the waiting file item is 8 bytes bigger |

## Sticker facts (sticker_facts.rs): ported, layout changed [V]
- STICKER `(0xe42f8cc, 0xe42faf0, 0x71ee9a3a9992c606)`. The stickers are at locked cache **+0xaec8** (was +0xa980; `+0xe079ae4` adds exactly that).
- **The container changed.** Servers' table: control +0xe0, length +0xf8. Packs' table: control +0x108, length +0x120. List: length +0x148, first +0x160, next still +0x130. (652: +0x40/+0x58, +0x68/+0x80, +0x18/+0x30.)
- The old names had packs and servers swapped; the sizes were right, so nothing was wrong on screen. Which is which: sendability looks a pack up in the 0x88-byte table.
- The lookup reads the first entry's "next" even when the list is empty, on both builds, so `map_looks_right` now always asks for it (652's check let an empty list with a bad pointer through).
- The record is the same: 0x120 bytes, pack +0x0, server +0x10, name +0xc0, id +0x110, available +0x118, kind +0x119, format +0x11a.
- **Needs the new `emoji_facts.rs`** (lock, unlock, channel record, permissions). Until it is merged, sticker_facts refuses to install and the frozen test of this one file fails at `+0xb7d06b4`. Tried with the four new guards put into a clone's emoji_facts.rs: passes.

## Sticker picker (sticker_unlock.rs): ported, all [V]
| const | 989 guard | |
|---|---|---|
| FEATURE (hooked) | `(0xe130f40, 0xe1310b4, 0x9ca9e864adcad1e8)` | `(cache, feature) -> 0/1` |
| SENDABILITY (hooked) | `(0xde7a018, 0xde7a2ac, 0x57fd7a862b757bad)` | same answers; 3 only from available = 0 |
| CTX | `(0xe079c80, 0xe079eac, 0xb53cf251c40c3adf)` | same 0x32 bytes |
| relied on | in the source | Discord's send check now calls CTX instead of building it inline. Feature 2 still ends in perks +0x44, which ctx +0x30 copies |

## Checked in the clone
The frozen-build tests of all six files pass on 989 (sticker_facts with the emoji guards, see above), each refuses one changed bit, and the hooked functions pass `hookable`. No branch inside a hooked function lands in its first 16 bytes. Workspace tests pass, no warnings.

## lldb checks (main session)
Hooks off, Discord started plain. Read ids, tags and lengths only, never text.
```
br set -s Discord -a 0x103c6f410     # A send
br set -s Discord -a 0x103c6fa30     # B empties the box
br set -s Discord -a 0x10bf2bad4     # C text into the request
br set -s Discord -a 0x10bd65738     # D what becomes of an edit
br set -s Discord -a 0x103c850ec     # E a sticker picked
br set -s Discord -a 0x103c88b8c     # F file add
```
1. **Send.** Type `hello`, Enter. A, main thread: x1 = channel id, x3 = 5, `memory read -fx -s8 -c9 $x4`: word 0 = 0xc, word 3 = 5. Then B, then C with x1 = 5.
2. **With a file and `hello`:** A with word 0 = 0xffffffffffffffff, word 7 = 5.
3. **Client and cache.** At D `memory read -fx -s8 -c1 "*(unsigned long*)$x0+0x7d8"` is a heap pointer, not 0.
4. **Edit.** Change a message to `hello`, Enter: D with x1 = channel, x2 = message id, x4 = 5; note x8, `finish`, then the outcome's words at that x8: a capacity, a pointer, 5. Unchanged text: word 0 = 0x8000000000000000. (If the note's tags and this differ, stop.)
5. **Sticker.** Pick one with text in the box: E with x3 = 1 (waits above the box). With an empty box: x3 = 0. `memory read -fx -s8 -c4 $x1`: word 3 = the sticker's id.
6. **Paste an image:** F with x1 a String (word 2 = the name's length) and x2 a Vec (word 2 = the bytes); `finish`: w0 = 1.
7. **Hooks on:** the "with the hook on" list in [[Research/Message Send]], one FakeNitro sticker from another server (still and animated), then a sticker picked without FakeNitro.
