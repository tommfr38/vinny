# Context menus and clearing messages (stable 687742)

Static research by subagents on 2026-12-15 (the `/private/tmp` scratchpad was wiped by a reboot; this note keeps the findings), corrected and completed with live tests on 2026-12-16 (see "Verified in Vinny" at the end). Offsets are from __TEXT vmaddr 0x100000000. Hash guards are `(start, end, FNV)` as `settings_menu::section_hash` computes them. Confidence: **[V]** read in the code, **[L]** seen with lldb, **[G]** guess.

## Vencord's messageLogger menus (main branch, `src/plugins/messageLogger/index.tsx`)
- Message menu: **"Clear Message History"** (id `ml-remove-history`, danger colour). Shown only if the message is deleted, has edit history, or has deleted attachments. Deleted messages also get "Toggle Deleted Highlight" (`ml-toggle-style`), and Discord's own items are stripped for them.
- Channel / thread / user (DM) / group-DM menus: **"Clear Message Log"** (id `vc-ml-clear-channel`, danger), added next to `mark-channel-read`, only if a loaded message there has history.
- No server (guild) menu item in Vencord. The owner asked for one: Vinny adds it.
- Deleted message: `MESSAGE_DELETE` with `mlDeleted` → removed from the store. Edited: `editHistory = []`, shown normally. Channel clear = that, for every loaded message of the channel. No dialogs or toasts.

## Sidebar menus: one builder per menu, all return `Vec<Item210>`
There is no shared "add item" helper, but every builder returns the same `Vec<MenuItem>` (0x210 bytes per item) through **x8** (`{cap, ptr, len}`), so one build-and-push routine plus one `around` hook per builder covers them all.

| Menu | Builder (hook) | Target at entry | Hash guard |
|---|---|---|---|
| Server (guild icon) | `0x20d1ed8` (240 B) | x0 = guild id | `(0x20d1ed8, 0x20d1fc8, 0x2ba106800fa3c350)` |
| Channel (also favorites, categories; threads probable) | `0x21263e4` (4460 B) | x0 = channel id | `(0x21263e4, 0x2127550, 0xe31bc26cd60cf25e)` |
| DM (the *user* menu) | `0xab6ec4` (10352 B) | x3 = `&UserMenuCtx`: if `[x3] & 1`, `[x3+8]` = DM channel id (x0 = user id, probable) | `(0xab6ec4, 0xab9734, 0xd57e73f86213e267)` |
| Group DM | `0x184eb90` (1400 B) | x0 = group-DM channel id, x1 = `&mut App` | `(0x184eb90, 0x184f108, 0x9d621dcaab824259)` |

- Sources: guild_menu.rs (channel-list-view), channel_menu.rs (channel-list), profile `nav/user_menu/builders.rs` (holds `dm_context_menu`, `close-dm`), friends `nav/menus/group_dm.rs`.
- Server: `0x20d1ed8` calls the leyline builder `0x429f9fc` (Item488 items) then converts to `Vec<Item210>` (`0x21088dc`). `0x213c89c` (the API-table slot) is 8 bytes: can't be hooked.
- Channel: returns an empty Vec early if the channel isn't found. Group DM: empty Vec if store check `0x9441ce8` is true.
- 0x21263e4, 0xab6ec4, 0x184eb90 start with `mov xN, x30; bl 0x10000f62c; mov x30, xN` (outlined register save): the 16-byte patch relocates the `bl` (xN isn't an argument register). 0x20d1ed8 has a normal prologue.
- Rebuilt on every right-click (fresh Vec each call, no cache found) **[V]**; the menu *may* call the builder again while open **[G]**, so the hook keeps no state between calls.
- One-hook alternative rejected: the normalizer `0x3f86b7c` (48 callers) sees every menu but has no target id or kind.

### Item210 layout [V]
```
+0x00 u64 tag: 2 = action (handler + Entry at +0x20); 0/1/3 other entry kinds (Entry at +0x30);
               4 = separator; 5 = header (SharedString at +0x08); >=6 custom element; -1 = no item
-- tag 2 --
+0x08 u64 handler kind (0 or 1)
+0x10 handler: an Rc<dyn Fn> (RcBox {strong, weak, closure}), +0x18 its vtable [drop, size, align, call_once, call_mut, call]
+0x20 Entry (0x1e0 bytes, from Entry::new): Entry+0x90 label SharedString, Entry+0xa8 Option<SharedString> id
      (0xff = None), Entry+0x1c8 icon u16 (0xffff none), Entry+0x1d0 checkable, Entry+0x1d1 checked,
      Entry+0x1dd colour (0 normal, 2 danger)
```
- **The handler is an `Rc`, not a `Box`** (an earlier version of this note said Box: wrong, and a Box-shaped pointer would be read as a strong count). Verified 2026-12-15: the item's handler drop `0x487088` decrements the strong count and calls `drop_slow` `0x3f69000` at zero (closure at `ptr + ((align-1) & !0xf) + 0x10`, `vtable[0]`); the weak count and free follow (`0x36c3a8` → `0x296dd0(ptr, align, size)`). Allocate it with Discord's `0x6c5dc8(align, size)` so its byte counter stays balanced. Details: `Message Menu.md` §3.
- **Item drop** `0x3afade8(x0 = &item)`, guard `(0x3afade8, 0x3afaebc, 0x30f2870349db73fe)` **[V]**: switches on the tag (outlined `0x17345bc`: `x9 = tag - 2`; table at `0x10cb71e94` = `[0, 6, 0x14, 0xe]`): tag 2 → Entry at +0x20, handler at +8 (`0x5ee858`); tags 0/1/3 → Entry at +0x30, payload (`0x78dd7c`), +0x18 (`0x5e301c`); tag 4 (separator) → nothing; tag 5 → +8 (`0x28e118`); tag ≥6 → an Rc at +8. Discord's slice drop `0x3b192d0(ptr, len)` calls it every 0x210 bytes. Vinny uses it to take items out (`menus.rs` `hide_items`).
- Handler `call(data, a1, a2, a3)`: **x3 = `&mut App`** [V]; a1/a2 probably (event, window), as in Vinny's settings-row handlers.
- The message menu uses the same item (item size 528, action tag 2, on_click at +8/+16, props at +32 (480 B), separator tag 4; message struct at +0x70, channel id +0x80, message id +0x88: from the message-menu research, cross-checked with Sunbird's old `locators.json`, whose addresses are for another build).
- Danger (red): Entry+0x1dd = 2, as Delete Message (found by the message-menu research; Leyline's Item488 has its own at +0x481).
- Icons (this build): Clock 0x88, Trash 0x281, Eye 0x118, Id 0x15b, Pencil 0x1e5, Flag 0x126, ChatMarkUnread 0x62. No history icon: "Clear Message History" uses the clock.

### Helpers [V]
| Helper | Offset | Signature | Hash guard |
|---|---|---|---|
| `Entry::new` | `0x544ecdc` (156 B) | x0 = &SharedString label (moved, 24 B), w1 = checkable, w2 = checked, x8 = out Entry (0x1e0) | `(0x544ecdc, 0x544ed78, 0x13a3f147c5020349)` |
| `Item::with_id` | `0x540d5d0` (92 B) | x0 = &Item210 (moved), x1 = id ptr, x2 = id len, x8 = out Item210 | `(0x540d5d0, 0x540d62c, 0x3e84ff28bc49a036)` (not used: Vinny writes a static SharedString `[0x18, ptr, len]` at Entry+0xa8 itself) |
| `Vec<Item210>::push` | `0x211e934` (84 B) | x0 = &mut Vec, x1 = &Item210 (moved) | `(0x211e934, 0x211e988, 0xa368adf9004de8d2)` |
| `RawVec<Item210>::grow_one` | `0x3f69a28` (40 B) | x0 = &mut Vec | `(0x3f69a28, 0x3f69a50, 0x7f169e46f6a7076d)` |
| normalizer | `0x3f86b7c` (124 B) | x0 = &mut Vec (moved), x8 = out Vec | `(0x3f86b7c, 0x3f86bf8, 0x43e037fc5707d612)` |

## Dropping a message on demand (`crates/loader/src/forget.rs`)
- `client` (x0 of Discord's message functions) = `&Client`, one word: the `Arc<ClientInner>` address. ArcInner: +0 strong, +8 weak, +0x10 data. Cache = `*(inner + 0x7a0)` (`Arc<CacheLock>`: +0x10 parking_lot RwLock word, +0x20 Store). x0 of `gateway.parse` and `gateway.apply` is the same `&Client` **[V]**; seen live 2026-12-15: own_delete's x0 points at the client the gateway showed ("yes").
- Discord's own drop `0x7919cb4(client, channel, message)` (ops/messages.rs:1301): `cache_mut`, **entry-or-insert** the channel (`0x9519ce0`), `ChannelState::remove` (`0x94a9bf4`), commit `0x792c910` (publishes key `{1, channel, 0x0b}`), outbox cancel `0x77b2fc8`, local event 9 via `0x77e6138`. Vinny hooks it (own_delete); never call the hooked entry to clear.
- **Used for clearing:** `0x7527eb4(client, &key32, &channel, &message, &Location)`: `cache_mut`, **lookup only** (`0x9518258`), remove, commit. Hash `(0x7527eb4, 0x7527f64, 0x8a9eacaccd8ea303)`. Key: `[0]=1, [8..16]=channel, [0x18]=0x0b`. Location: `0x113dadd78` = ops/messages.rs:1301:14. Then once per channel `0x77e6138(client, &event, 0, 0)` with a zeroed 0xb0-byte event, `[0]=9`, `[8..16]=channel`. Hash `(0x77e6138, 0x77e69e4, 0xf796ca5a1b8aa884)`. This is what Discord does for AutoMod-blocked messages (loop at `0x77f1708`).
- **Thread:** the cache lock has a lock-order tracker that panics (abort: Discord's panic can't be caught by Vinny) if the thread already holds a cache guard. A Vinny-owned thread is safe. Never from a draw, a row hook or a gateway observer. No tokio context needed (static call tree). Bulk drops not on the plugin thread (it would delay gateway rewrites past 150 ms).
- No bulk or channel op exists. MESSAGE_DELETE_BULK is handled by the state-core handler `0x9637d60` inside the batch.
- Redraw is automatic (commit publishes the channel key; event 9 notifies). A missing message is a no-op; a missing channel is a no-op with `0x7527eb4`.
- Multi-account: several clients may exist. Vinny maps channel → the client whose batch carried it.

## Where "Mark As Read" is (for Vencord's placement) [V]
Vencord pushes "Clear Message Log" into the group holding `mark-channel-read`. Phoenix's sidebar menus, as built (logged live 2026-12-16, kinds only):
| Menu | "Mark As Read" | How Vinny finds it |
|---|---|---|
| DM (user menu) | first item, id `mark-channel-read` | id |
| Server | first item, id `mark-guild-read` | id |
| Channel | first item, **no id** | its click handler `0x211619c` (channel_menu.rs:1048), guard `(0x211619c, 0x2116224, 0xf95172a46272c7db)` |
| Group DM | first item, **no id** | its click handler `0x18c7c54` (group_dm.rs:36), guard `(0x18c7c54, 0x18c7cf4, 0xaf5ccba210abe7fe)` |
- The handler is `vtable[5]` (`call`) of the item's Rc. Both handlers spawn the same task as the DM menu's (`0xa4dbac`, user_menu/builders.rs:452). `mark-read` (`0x5fe543c`) belongs to some other menu.
- In every one it is alone in its group, so the item lands right under it. If a guard fails, the item goes in a group of its own at the end (logged once at install).
- **D15:** element ids can hold names (the DM menu's mute row is `row-mute--<username>`). Never log id text; `menus.rs` logs counts only.

## Verified in Vinny (2026-12-16, test server #test-channel and the alt DM)
- Message menu: "Clear Message History" at the bottom in its own group, red, clock icon; on an edited message it removes the old version; on a kept delete it removes the message ("forget: asked Discord to forget 1 message(s)").
- DM menu: "Clear Message Log" right under Mark as Read; cleared one kept delete and one history (3 forgotten in that run).
- Channel menu: right under Mark as Read (after the handler fix); cleared two kept deletes and one history.
- Server menu: right under Mark as Read; cleared #test-channel's two kept deletes and one history ("Guild menu" click, "forget: asked Discord to forget 2 message(s)").
- Group DM menu: opens normally with no item when nothing is logged there. Cleared in "the test group" (a group DM with only the owner, made for testing): "Clear Message Log" right under Mark as Read, two kept deletes and one history gone ("forget: asked Discord to forget 2 message(s)"; log: "Mark As Read item 0, by its handler", so the group DM handler guard holds live).
- Vinny stayed up after every menu closed (the Rc handlers are freed by Discord without trouble).
- Final pass on the installed build (2026-12-16 07:40): DM ("by its id"), group DM and channel ("by its handler") and server ("by its id") menus each showed "Clear Message Log" under Mark as Read, and the DM, group and server clears each dropped their fresh kept deletes on screen.
