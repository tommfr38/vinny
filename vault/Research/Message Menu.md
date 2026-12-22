# Message context menu (stable 687742)

Static research by a subagent, 2026-12-15/16 (no process touched). Offsets are from __TEXT vmaddr 0x100000000. Hash guards are `(start, end, FNV)` from `vinny-locate --hash`. Confidence: **[V]** read in the code, **[G]** guess. Shares the item type with [[Context Menus and Clearing]]; read that first for `Item210`, `Entry::new`, `with_id` and push.

## Answers in short
- **Builder:** `0x3c1da38` (6388 B, `discord-desktop-chat/src/context_menu.rs`), hash `(0x3c1da38, 0x3c1f32c, 0x6b755aec687af1d9)`. It is the only place that builds the message menu's items. Both ways of opening the menu call it: right-click and the hover bar's "Message Actions" button. **[V]**
- **Ids at entry:** x0 = `&Props` (call it A). **Message id = `*(A+0x88)`**, **channel id = `*(A+0x80)`** (u64 each). The message itself is at A+0x70. **Guild id: not found.** A is consumed by the builder (dropped before it returns), so read the ids in `before`. **[V]**
- **Output:** `Vec<Item210>` `{cap, ptr, len}` through **x8**, as in the sidebar menus. An `around` hook can append to it in `after`. **[V]**
- **Push:** the message menu uses its own copy, `0x3bf6e68`. It does the same as `0x211e934`: the same `grow_one` (`0x3f69a28`), the same 0x210-byte copy and `len += 1`, and the same global allocator. **`0x211e934` is safe on this Vec.** **[V]**
- **Danger (red): `Entry+0x1dd` (u8) = 2**, which is byte **item+0x1fd**. The setter is `0x3f650cc` (x0 = &item, w1 = colour, x8 = out item). Delete Message, Flag to Mods and the group-DM menu all call it with 2. `Entry::new` writes 0 (normal). **[V]**
- **Correction to the sidebar note:** the handler at item+0x10/+0x18 is an **`Rc<dyn Fn>`, not a `Box<dyn Fn>`** (see "Handler"). Vinny's `ui.rs` `Handler {strong, weak, action}` already has the right shape.

## 1. Builder `0x3c1da38`
- Strings: `context_menu.rs` lines 170, 184, 502, 514, 652 and 677, `"MessageContextMenu"`, experiment `2026-03-conversation-highlighting-utility` / `message_context_menu`, "Search with Google", Copy Image / Save Image. **[V]**
- Arguments **[V]**:
  - x0 = `&A`, the menu's props, moved in (the builder drops them: `bl 0x3cee1c4` at `0x3c1eeb4` = `mov x0, x19; b 0x3b0b364`, where x19 = x0).
  - x1 = `&B`, a 64-byte context that every handler clones (the chat view's handle and more) **[G on its contents]**.
  - x2 = the caller's closure env.
  - w3 = a flag byte.
  - x4 = a value whose meaning is unknown. The second caller computes it with `0x53c576c(cx)`, and only when `[props+0xbd] == 4`; otherwise it passes 0.
  - x5 = cx.
  - s0 = a float.
  - x8 = out `Vec<Item210>`.
  - No arguments on the stack, so `inline::around` can be used.
- Prologue: `mov x6, x30; bl 0x10000f62c; mov x30, x6; stp x29, x30, [sp, #0x50]`. This is the same outlined register save as the sidebar builders, and the 16-byte patch relocates the `bl`. The fragment `0x1ec08` sets x19 = x0 and x20 = x8. **[V]**
- Ids: `0x3c1da74: ldp x9, x8, [x19, #0x80]`, then `[sp+0x58]` = channel id and `[sp+0x50]` = message id; `[sp+0x48]` = `0x3cd9404(A+0x70)` (the message). **[V]**
- Out pointer: `str x20, [sp, #0x28]` at `0x3c1db0c`. At `0x3c1ee7c`, `ldr x8, [sp, #0x28]; bl 0x3b3ec50` writes the final Vec. **[V]**

### How it is reached [V]
`--refs 0x3c1da38` finds exactly two callers:
1. **Right-click:** `0x3b9d04c` (call at `0x3b9d104`). This is the `call` slot of a closure (vtable `0x1139cdf80`: drop `0x3b0576c`, size 0x148, align 8, call_once `0x3bb76b8`, call `0x3b9d04c`). It builds the quick-reaction row first (`0x3c1c0b8`, if env+0x144 is set) and then calls the builder. Next, `0x3b3e7bc` maps every item: through `0x3b353ec` and `0x3bdd654`, it wraps each handler with an extra callback (vtable `0x1139c56d0`). Last, `0x3b4c500` appends the items after the reactions. The closure is created in an `Rc` by `0x3c1bfe4` ← `0x3c1f3dc` ("Message Actions" label, opens the menu through `0x3a3b5b0`, which calls a global menu host) ← `0x3c57670` (`discord_desktop_workspace::message_menu::MessageMenu`) ← `0x3c570f4` ← `0x3cde814` (traced no higher).
2. **Hover bar "Message Actions" menu:** `0x3c1d780` (696 B, call at `0x3c1d8b0`; strings `message-menu` and `MESSAGE_ACTIONS_MENU_LABEL`, context_menu.rs:819) ← `0x3b765c0` (in `0x3b76464`, a vtable slot). It does not wrap the handlers.
- `0x3c1bfe4` and `0x3c1d780` are both registered by `0x3bbb5b0` (desktop-chat lib.rs; pointers loaded at `0x3bbbb58` and `0x3bbbb60`).

## 2. Items Discord builds
- Action list: `0x457a654` (message_menu.rs:336) returns 4 groups of `Vec<(action u8, flag u8)>`, filled with `0x37ab3c4`.
  - **Delete (24) is pushed only if the byte at `[sp+0x2d]` is set** (`0x457a9d8`). That is the permission / own-message check. The item builder itself does no check.
  - Copy Message ID (28) is pushed if `0x99f3954(store+0x2b0)` is true. **[V]**; that this is the developer-mode setting is **[G]**.
- Groups loop (`0x3c1dd84`): each group is mapped with `0x3a4ea38` → closure shim `0x3cce128` → **per-action item builder `0x3b9dd04`** (2836 B, hash `(0x3b9dd04, 0x3b9e818, 0x11c8e13961800529)`). Each section is pushed into a `Vec<Vec<Item210>>` (`0x3bf6c14`). The builder pushes extra items into a section at sp+0x458 with `0x3bf6e68`. Copy Message ID is also added directly at `0x3c1ece0` (`0x3b9dd04` with w1 = 28).
- `0x3b3ec50` flattens the sections into the out Vec. Before each non-empty section after the first, it pushes a **separator**: a 528-byte item with only the u64 at +0 written, = 4. Empty sections are skipped. **[V]**
- An indirect `blr x20` at `0x3c1e19c` may push one more optional item (a callback from `0x3df0520(cx)`). **[G]**: it may be an existing extension point. Not explored.

### Per-action item builder `0x3b9dd04` [V]
- Arguments: x0 = env, w1 = action, w2 = flag, x8 = out item. The env is a block on the builder's stack at sp+0xf8:
  - [0] = B, [1] = a store handle, [2] = &channel id, [3] = &flag byte, [4] = A+0x90, [5] = A+0xa0, [6] = A+0x78
  - **[7] = &message id**, [8] = the caller's env, [9] = &message, [10] = &float
- Labels: `0x4570c94(action, flag)` → SharedString (i18n). Jump tables are at `0x10cb72302` (items) and `0x10cc163a0` (labels).
- Action numbers:

| # | Action | # | Action | # | Action |
|---|---|---|---|---|---|
| 0 | AddReaction | 10 | Publish | 20 | EndPoll |
| 1 | ViewReactions | 11 | Bookmark | 21 | InteractionInfo |
| 2 | Edit | 12 | Reminder | 22 | RemoveReactions (submenu) |
| 3 | Reply | 13 | Apps | 23 | RemoveAllReactions |
| 4 | Forward | 14 | Resend | **24** | **Delete** |
| 5 | Thread | 15 | MarkUnread | 25 | Report |
| 6 | CopyText | 16 | Configure | 26 | [STAFF] test report |
| 7 | Translate | 17 | CopyLink | **27** | **FlagToMods** |
| 8 | Pin | 18 | ShareLink | **28** | **CopyMessageID** |
| 9 | Official | 19 | Speak | | |

- **Copy Message ID** (`0x3b9e528`):
  1. Fragment `0x1bbcf8`: x22 = env[0] (B), x21 = `*env[7]` (message id).
  2. Label 28.
  3. `0x3b2b074(x0 = B, x1 = &label, x2 = message id)` builds the item. Its closure is B cloned (64 B) plus the message id (8 B), 72 B in all.
  4. `with_id("copy-id")` (`0x3abdc68`, a copy of the sidebar's `0x540d5d0`), `with_icon(0x15b)`, `enabled(true)`.
- **Delete Message** (`0x3b9e0b4`):
  1. Label 24, item through `0x3b2af6c`.
  2. `with_id("delete")`, `with_icon(0x281)`, `enabled(true)`.
  3. Then `0x3cf0c28` = `mov w1, #2; b 0x3f650cc`: **with_color(2)**.
- **Flag to Mods** (27): `with_icon(0x126)` and with_color(2) (call at `0x3b9ded0`). **[V]**
- Item constructor `0x3b2b074` → `0x3b1b2ac` (`mov x3, x1; mov w1, #0`) → `0x3b3fe1c`:
  1. `Entry::new(&label, 0, ?)` into the stack. w2 is never set: an undefined payload byte for kind 0, so pass 0.
  2. `Rc::new` (`0x3be7150`).
  3. `0x11048` writes `[+0] = 2`, `[+8] = 0`, `[+0x10] = Rc pointer`, `[+0x18] = vtable` (`0x1139b8250` for Copy ID).
  4. `0x153a0` copies the Entry (0x1e0 bytes) to +0x20. +0x200..+0x210 are not written (padding of the action variant).

### Entry fields used by the modifiers [V]
Each modifier calls `0x51e93c(item)`, which returns the Entry pointer: +0x20 for tag 2, +0x30 for tags 0/1/3, null otherwise.

| Field | Offset | Setter (outer → inner) | Values |
|---|---|---|---|
| label | Entry+0x90 (SharedString) | `Entry::new` | |
| id | Entry+0xa8 (Option\<SharedString\>, 0xff = None) | `0x3abdc68` → `0x3abdd90` | |
| icon | Entry+0x1c8 (u16) | `0x3f650ac` → `0x3ecad54` | 0xffff = none; this build's menu uses 0x281 Trash, 0x15b Id, 0x126 Flag, 0x1e5 Pencil, 0x62 MarkUnread |
| disabled | Entry+0x1d2 (u8) | `enabled(b)` = `0x1c13aac` → `0x1baa1d4` writes `!b` | `Entry::new` zeroes it |
| colour | Entry+0x1dd (u8) | `0x3f650cc` → `0x3ecad88` | 0 normal, **2 danger** |

Icon names come from Sunbird's table, which is for another build. The numbers above are the ones this build's arms use.

## 3. Handler: `Rc<dyn Fn>` [V]
- **Drop glue:** `0x3afade8` (Item210) drops the Entry, then the handler enum at +8 (`0x5ee858`). For both handler kinds (0 and 1) it does `ldr x8, [item+0x10]; ldr x9, [x8]; subs x9, x9, #1; str x9, [x8]` (a strong count). At zero it calls `drop_slow` `0x3f69000`. That computes data = `ptr + ((align-1) & ~0xf) + 0x10`, calls `vtable[0](data)`, then drops the weak count and frees. **This is an RcBox:** `{strong, weak, closure}`.
- **The sidebar crate's copy agrees:** the landing pad of `0x211e934` drops through `0x213cf8c` → `0x20fc554` → handler drop `0x487088`. That is the same strong-count decrement and the same `drop_slow` `0x3f69000` (tag 0), or `0x29a4d4` (tag 1). So the sidebar menus' handlers are `Rc` as well. **[V]**
- **Allocation:** Discord's `Rc::new` (`0x3be7150`) writes strong = weak = 1, copies the closure and allocates with `0x6c5dc8(x0 = align 8, x1 = size 0x58)`.
- **Vinny's shape:** `Handler { strong: 1, weak: 1, action }` from `ui.rs`, with the vtable `[drop, size, align, call, call, call]` (size/align of the closure part). A Box-shaped pointer would be read as a strong count: memory corruption.
- **Call:** vtable+0x28 (`call`), `(x0 = &closure data (rcbox+16), x1, x2, x3)` → bool in w0.
  - Discord's handlers return `true` on success. The Copy ID shim `0x3b725bc` → … → `0x3bbcea4` ends with `cset w0, eq`.
  - The wrapper that the right-click path adds (`0x3b975b4`) calls its extra callback with `*x3`, then tail-calls the original, so the bool is passed through.
- **Likely invoker:** leyline hosted/menu.rs:1153, `0x5e2c72c`. It calls `[vt+0x28]` at `0x5e2c8cc` with x1 = &a stack struct, x2 = x21, x3 = x20, and ignores w0. After the call it runs `App::notify` (`0x6af6d4c`, as in `builds.rs`) with x0 = x20, so **x3 = `&mut App`** (agrees with the sidebar note). That this is the site that runs message-menu items is **[G]**, medium.
- **Allocator:** Discord's frees go to libc `free` (GOT `0x1140fe448`), so a libc-`malloc`ed RcBox is memory-safe (ui.rs already does this). But Discord's allocator also adds and subtracts a byte counter (`0x4bfb904` / `0x4bfb938`, `ldadd`). A malloc'd box freed by Discord pushes that counter down by its size. To keep it balanced, allocate with `0x6c5dc8(8, 16 + closure_size)`. **[V]** for the mechanism; what the counter is used for is unknown.

## 4. When it runs
- The right-click closure `Rc` is created per open (`0x3c1bfe4` from `0x3c1f3dc`), so the builder runs at least once per opening. **[V]**
- Leyline's context-menu update `0x5f2f52c` (context_menu.rs; ContextMenu state: builder at state+0x358/+0x360, version check state+0x3b8/+0x3c0, items at state+0x258..+0x268, 0x488-byte leyline items) can call its builder again when a version changes. It compares the new items with the old ones (`0x5be8540`) and replaces them if they differ. Whether the message builder is under that path (after conversion to leyline items) is **[G]**. Treat it as: **the builder may run more than once while the menu is open. Build a fresh item on every call and keep no state.** Discord's own items get fresh Rcs every call too, so an appended item behaves like theirs.

## 5. Hook recipe for "Clear Message History"
1. `inline::around(0x3c1da38, id, before, after)`, after checking the hash guards below.
2. **before(regs):**
   - A = regs[0]; message = `read(A+0x88)`, channel = `read(A+0x80)`.
   - out = regs[8].
   - Push `(message, channel, out)` onto a thread-local stack. Main thread **[G]**: menus are UI.
3. **after(results):**
   - Pop the entry. Results[8] also holds the entry x8 (the stub never overwrites that slot), but the thread-local follows the existing `message_row.rs` pattern.
   - If MessageLogger has history for the message (deleted, edited or deleted attachments, as in Vencord), append:
     - a **separator**: a zeroed 0x210-byte item with u64 [0] = 4;
     - **the item**:
       - `Entry::new(&static_string("Clear Message History"), 0, 0)` into item+0x20;
       - item [0] = 2, [8] = 0, [0x10] = RcBox (strong 1, weak 1, closure `{message, channel}`), [0x18] = Vinny vtable;
       - Entry+0xa8 = static string `"vinny-clear-history"` (byte at item+0xc8 was 0xff, so nothing to drop);
       - Entry+0x1c8 = 0x281 (Trash) or leave 0xffff;
       - Entry+0x1dd = 2 (red).
   - Push each with `0x211e934(&mut vec, &item)` (or `0x3bf6e68`).
4. **Handler call:** queue the clear for the message (the vault's `forget.rs` route: a Vinny-owned thread, never inside the click), then `redraw_soon(message)` if needed. Return `true`. Its drop does nothing beyond what the RcBox needs; the closure is plain u64s.
5. **Position:** the item lands last, after the Copy Message ID section. In the right-click path it also gets Discord's wrapper, as their own items do.
6. **Deleted messages:** Vencord also removes edit/reply/forward/thread/pin/delete/mark-unread/apps/bookmark/reminder from deleted messages and adds "Toggle Deleted Highlight". To remove items, filter the Vec in `after` by Entry+0xa8 ids (e.g. "delete", "reply"). Each removed item must be dropped with `0x3afade8`. Whether a Vinny-kept deleted message opens this menu at all needs a live test.

## 6. Hash guards
| What | Guard |
|---|---|
| Builder (whole) | `(0x3c1da38, 0x3c1f32c, 0x6b755aec687af1d9)` |
| Builder entry (ids, x19/x20) | `(0x3c1da38, 0x3c1da78, 0xc05f92931d03dc6f)`, fragments `(0x1ec08, 0x1ec14, 0x9908c677fafc6022)`, `(0xf62c, 0xf644, 0x1845aa4b55b9d5ed)` |
| Item drop glue (Rc witness) | `(0x3afade8, 0x3afaebc, 0x30f2870349db73fe)`, `(0x5ee858, 0x5ee868, 0x8b2a8ef410235e80)`, `(0x2d06a8, 0x2d06c4, 0xbe32cb9618e71d43)`, `(0x3f69000, 0x3f69050, 0x8068f3c1475e670f)` |
| Builder tail (out Vec, drop A) | `(0x3c1ee7c, 0x3c1eec8, 0x45ae443c66205574)` |
| Right-click caller | `(0x3b9d04c, 0x3b9d194, 0xd77967a912013702)` |
| Message Actions caller | `(0x3c1d780, 0x3c1da38, 0x9b86e2646ddce6d8)` |
| Action list (Delete condition) | `(0x457a654, 0x457ab68, 0x24bc7aeaeb628003)` |
| Item builder (layout witness) | `(0x3b9dd04, 0x3b9e818, 0x11c8e13961800529)` |
| Item ctor / tag write / Entry copy | `(0x3b3fe1c, 0x3b3fe70, 0x96ab5d2866ccaae3)`, `(0x11048, 0x11058, 0x84917284300bc36c)`, `(0x153a0, 0x153b4, 0x084241e4189b3ce3)` |
| `Entry::new` (leaf) | `(0x544ecdc, 0x544ed78, 0x13a3f147c5020349)` |
| colour / icon / enabled / id inner setters | `(0x3ecad88, 0x3ecadbc, 0x9b5b95fde29f1ab0)`, `(0x3ecad54, 0x3ecad88, 0x39023db8e131b6ac)`, `(0x1baa1d4, 0x1baa20c, 0xdeafdf5e703cd09b)`, `(0x3abdd90, 0x3abde0c, 0x3dc1ddf80be652d6)` |
| Entry accessor | `(0x51e93c, 0x51e968, 0xa9c5f0bf01493c8c)` + fragment `(0x8358, 0x8368, 0xac3858a08d3fae4d)` |
| Push `0x3bf6e68` + fragments | `(0x3bf6e68, 0x3bf6eb4, 0x0828150a4e622689)`, `(0x29ec8, 0x29ee0, 0x16337c6ba076b7e6)`, `(0xe6e78, 0xe6e84, 0xf26ab0abf042ca58)`, `(0x11970, 0x1197c, 0x3618d1cc3b970229)`, `(0xc6e8, 0xc6f4, 0x767f1b81045a9fea)` |
| `grow_one` + fragment + generic grow | `(0x3f69a28, 0x3f69a50, 0x7f169e46f6a7076d)`, `(0x11e34, 0x11e44, 0xfbd5116401356085)`, `(0x6e41254, 0x6e412f0, 0x8db10f271bab2d87)` |
| Discord alloc (for the RcBox) | `(0x6c5dc8, 0x6c5e00, 0x13314bd12953d08d)`, `(0x681144, 0x681174, 0x7effbd7de4d371d7)`, `(0xc758, 0xc764, 0x9823742a57d8c24f)`, `(0x1edef8, 0x1edefc, 0x2fe42bc03800fb45)`, `(0xdd9c, 0xdda8, 0x85c4dbc3c0747737)`, `(0x36a2c90, 0x36a2ccc, 0x9579e793bb848784)` |
| Rc::new (shape witness) | `(0x3be7150, 0x3be718c, 0x064af9932671ab34)` |

`0x3f650cc` and `0x3abdc68` are built from outlined fragments. Writing the fields directly (as above) avoids calling them; their inner setters are listed as layout witnesses.

## 7. Not established
- **Guild id:** not among the builder's arguments as far as read. Vinny can map channel → guild from its gateway cache.
- The exact meaning of handler args x1/x2 (probably event/focus and `&mut Window`), and whether the returned bool matters (ignored at the hosted site).
- Whether the builder runs again while the menu is open (see 4).
- The callers above `0x3cde814`, B's contents, and the `blr x20` extension point at `0x3c1e19c`.
- Whether the right-click menu opens on a Vinny-kept deleted message: needs a live test.
- Sunbird's `locators.json` (`menu::message_context_menu`) was made for **another build** (its `build_fn` is not this offset). It is cited only because its layout numbers match what was read here (item 528, tag 2, on_click +8/+16, Entry +32 of 480 B, separator 4, ids +0x80/+0x88).

## 7. Implemented (2026-12-16) [V]
- Items are added and taken out in `crates/loader/src/menus.rs`; seen on screen in #test-channel.
- **Taking items out:** by element id. Each one is moved out of the Vec, the Vec is compacted and its length lowered, and only then is it dropped with `0x3afade8` (so a failing drop can only leak). Separators left at the start, at the end or doubled go too. The drop's tag switch is decoded in [[Research/Context Menus and Clearing]].
- **Quick-reaction row:** `0x3c1c0b8(&message, _, _, cx)` (context_menu.rs:833), `x8` = `Vec<MenuItem>` (0x210 a piece: the callers append the menu's items to it with `0x3b4c500`, stride 0x210). Called by both the right-click closure (`0x3b9d080`) and the "..." caller (`0x3c1d830`). The channel and message ids are at +0x80/+0x88 of x0, as in the builder's props. Guard `(0x3c1c0b8, 0x3c1c168, 0xee7c63e7ee695b46)`. The row is 4 items. Its prologue is `mov x4, x30; bl; mov x30, x4` (x4 is not an argument), so `around` is safe.
- A kept delete's menu (log: "20 items, 4 of them separators ... 3 added, 14 taken out", then "took the quick-reaction row out (4 items)"): Copy Text, Copy Message Link, Share Link, Speak Message | Copy Message ID | Toggle Deleted Highlight, Clear Message History. Opened 6+ times by right-click and "...", then a normal message's menu: Vinny stayed up.
- The builder can run twice per opening (two log lines in the same second), as §4 expected.
- Vencord's row removal is its "Remove the first section if message is deleted" patch on the message context base menu. That the web section holds the quick reactions is **[G]** (from the regex; the web source wasn't read).

