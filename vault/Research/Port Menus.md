# Port Menus: context menus on stable 2.0.101652

Agent port-menus, 2026-12-17. `crates/loader/src/menus.rs` is ported: all five menus, the quick-reaction row, taking items out. Everything here was read in the new code; **nothing has been seen live**. Method and rules: [[Port 2.0.101652]]. Old facts (687742): [[Context Menus and Clearing]], [[Message Menu]].

Offsets from vmaddr 0x100000000. **[V]** read in the new code, **[G]** guess, **[L]** seen live. "Find again" lines use `vinny-locate` (`--lines <file>`, `--hash 0xstart`) on the Discord binary.

## What changed since 687742
| | 687742 | 2.0.101652 |
|---|---|---|
| Menu item | 0x210 bytes | **0x218** |
| `Entry` in it | 0x1e0 | **0x1e8** (still at +0x20 for kind 2, +0x30 for kinds 0, 1, 3) |
| Entry icon (u16) | +0x1c8 | **+0x1d0** |
| Entry colour (u8) | +0x1dd | **+0x1e6** |
| Entry id, label | +0xa8, +0x90 | same |
| Allocator | `alloc(align, size)` | **`alloc(size, align)`** |
| Icons | Trash 0x281, Eye 0x118 | **Trash 0x288, Eye 0x11f**, Clock 0x88 as before |
| "Mark As Read" with nothing unread | stays | **replaced by "Mark Unread"**, id `mark-channel-unread` (DM, group DM, channel) |
| Channel menu | `+0x21263e4` (4460 B) | `+0x321a9a0` (11536 B): it took in what were separate functions |

## Guards
All hashed over the whole function; `menus.rs` holds the same triples. The loader's own `section_hash` gives these values on the reference binary, and `points::hookable` accepts the six hooked functions.

| What | Range | FNV-1a |
|---|---|---|
| Server builder | 0x3211c54..0x3211da4 | 0xd67b8fc66a1c5051 |
| Channel builder | 0x321a9a0..0x321d6b0 | 0x87bf001b68b04298 |
| DM / user builder | 0xe1ff04..0xe24ee4 | 0x90da3b07b5b2a8a9 |
| Group DM builder | 0x248998c..0x248a4cc | 0x20cb6f65a684f0d9 |
| Message builder | 0x5531de4..0x55343e0 | 0xf933ca6da745c4ae |
| Quick-reaction row | 0x553090c..0x55309ec | 0x9f6f958c56ff6fc4 |
| `Entry::new` | 0x8623250..0x86232f8 | 0x15881bdcd3c4e394 |
| `Vec<MenuItem>::push` | 0x321105c..0x32110d4 | 0xab9c7e17871e41ab |
| alloc | 0x5cac3ec..0x5cac458 | 0x6cfa2e52ed6002a1 |
| Item drop | 0x535b938..0x535ba60 | 0xead4d8c014662887 |
| Rc witness: handler drop | 0x3b3f4c..0x3b3f88 | 0x5a991de753ec747a |
| Rc witness: drop_slow | 0x60cf758..0x60cf7c4 | 0xecb4e63c7f3430c1 |
| Rc witness: free | 0x335f7c..0x335fcc | 0x6e927ec3a3c0b0d2 |
| Rc witness: dealloc | 0x5cac458..0x5cac4a4 | 0x0f59bf328bdffe71 |
| Layout witness: action ctor | 0x53c3dac..0x53c3e3c | 0x0e4e192c5a488949 |
| Layout witness: id setter | 0x52e1ed0..0x52e1fcc | 0x07a5c0e031baf52d |
| Layout witness: icon setter | 0x60c87a0..0x60c87e4 | 0xe8ed30a544414dbf |
| Layout witness: colour setter | 0x60c87e4..0x60c8828 | 0x8ceafaf8db60fa62 |
| Mark As Read handler, channel | 0x31f830c..0x31f83e8 | 0xcf9703e4a11d39ad |
| Mark As Read handler, group DM | 0x235ea54..0x235eb30 | 0xdaebf2e7d0d47317 |

The four layout witnesses are new: if any differs, no menu is hooked. They are checked, never called.

## The item (all [V])
- **Size 0x218**: slice drop `+0x538e938`, flattener `+0x53c22bc`, `grow_one` `+0x60d0cc4`, append `+0x612ca98`, push `+0x321105c`, every setter's memcpy.
- **Kinds** (u64 at +0): 2 action; 4 separator (nothing else written); 5 header (SharedString at +8); 0, 1, 3 submenus and rich rows; 6 and up an `Rc` at +8; −1 = no item, dropped later by the normalizer `+0x602c5c4`.
- **Action** (ctor `+0x53c3dac`): `[+0]=2, [+8]=0, [+0x10]=Rc, [+0x18]=vtable`, Entry (0x1e8) at +0x20.
- **Entry** (`Entry::new`, a leaf): label +0x90; id +0xa8 (first byte 0xff = none); icon +0x1d0 (0xffff = none); checkable +0x1d8; checked +0x1d9; disabled +0x1db; colour +0x1e6 (0 normal, 2 danger).
- **SharedString**: first byte up to 0x17 = that many bytes inline from +1; 0x18 static (ptr +8, len +0x10); 0x19 `Arc<str>` (text at ptr+0x10). Reader `+0xa149884`.
- **Vec**: `{cap, ptr, len}`.

## The helpers (all [V])
- `Entry::new(x0=&label (moved), w1 checkable, w2 checked, x8=out)`. Find again: the 168-byte leaf called first in the action ctor; writes 0xff at +0xa8, 0xffff at +0x1d0.
- `push(x0=&vec, x1=&item)`. Find again: in the channel builder's crate, `madd` with 0x218 after a `grow_one` call; twin `+0x432de84`.
- `alloc(x0=size, x1=align)`, null on failure. Both it and `dealloc(ptr, size, align)` hand the inner allocator (align, size), so the order is certain; Discord's `Rc::new` `+0x5506130` calls it with (0x58, 8). Find again: the function just before dealloc, which the free witness tail-calls.
- `drop_item(x0=&item)`: 2 → entry +0x20 and handler +8; 0/1/3 → entry +0x30 and the words before it; 4 nothing; 5 string; else `Rc` +8. Find again: called every 0x218 bytes by the slice drop.
- `Rc<dyn Fn>`: strong +0, weak +8, closure at `((align-1)&!0xf)+0x10`; freed with `(size+max(align,8)+0xf)&-align`. For Vinny's 0x30-byte closure: 0x40 bytes, align 8.
- **Click**: vtable `[drop, size, align, call_once, call_mut, call]`; `call(data, x1, x2, x3=cx)`. The right-click wrapper (`+0x53b1a10` → `+0x548a9c4`) calls the original handler exactly so. Discord's handlers (`+0x31f830c`, `+0x235ea54`, `+0x543c440`) return with whatever their last call left in x0, so the type returns nothing and Vinny's `true` can't be read.

## The builders
All have one `ret`, take no stack arguments, and have no branch into their first 16 bytes, so `around` fits **[V]**.

- **Message** `+0x5531de4`: x0=&props (channel +0x80, message +0x88), x4=cx, s0, x8=out. The channel is the key looked up in the store's channel map (+0x36a0), the same map the channel builder uses; the message id is what Copy Message ID captures. Called by the right click `+0x5491bdc` and the "..." button `+0x5531ac0`. Find again: `--lines context_menu.rs`, the largest function; it calls the action list `+0x6b38d30`.
- **Quick-reaction row** `+0x553090c`: x0=&props (same two words), x3=cx, x8=out. Same two callers, which append the menu to its Vec. The right click (`+0x5491ae8`) skips it when byte +0x154 of its own state is 0, and starts from an empty Vec then. Find again: context_menu.rs:936.
- **Server** `+0x3211c54`: x0=guild id, x2=cx, x8=out. Passes x0 as the guild key to `+0x65c9e98` (the only function with "mark-guild-read"), then converts its items (0x498 each) with `+0x31d4f9c`. Find again: the caller of the function with "mark-guild-read".
- **Channel** `+0x321a9a0`: x0=channel id (key of the same channel map), x1=flag, x2=cx, x8=out. Threads too. The favourites builder `+0x3213cf0` ends in it only outside the Favourites list; in that list it builds its own menu, without Vinny's item (corrected 2026-12-22, [[Research/Port 989 Rows]]). `+0x3217390` is the channel header's menu, not hooked (it wasn't before). Find again: `--lines channel_menu.rs`, the function with lines 385..574.
- **Group DM** `+0x248998c`: x0=channel id, x1=cx, x8=out. No direct call: the friends crate registers it at slot +0x38 of a table of nine functions (`+0x236fa00`). Who calls that slot wasn't traced **[G]**, see check 4. Find again: `--lines menus/group_dm.rs`, the largest function.
- **DM / user** `+0xe1ff04`: x0=user id (compared with your own), x3=&ctx with an Option: `[0]`=1 and `[8]`=DM channel; Close DM and Mark As Read act on that channel. x8=out. 11 callers (any user menu). Find again: the function with both "close-dm" and "mark-channel-read".

## Where "Clear Message Log" goes
At the end of the group holding Mark As Read.
- DM: id `mark-channel-read`; server: id `mark-guild-read`.
- Channel, thread, group DM: no id, known by the click handler (channel_menu.rs:1051, menus/group_dm.rs:36). A category's is another handler, `+0x31f9158`, and isn't needed.
- Nothing unread: Discord swaps the item for "Mark Unread", id `mark-channel-unread` (DM `+0xf7b6b4`, group DM `+0x2407448`, channel `+0x31d9288`). `mark_read_id` accepts it; without that, the item would have gone to the bottom of most menus. The message menu's `mark-unread` is another id and doesn't match.

## Icons
The number is the place in the binary's alphabetical list of icon names ("... Accessibility Achievements ..."). Checked against numbers Discord's own items use: Clock 0x88 (Reminder), Id 0x162, Pencil 0x1ec, Flag 0x12d, Trash 0x288 (Delete Message). That gives Eye 0x11f; no Discord item using the eye was looked up. Seven `Experimental*` icons came in before Eye, so **every icon from there on is +7**.

Other files with icon numbers need the same shift. `settings_menu.rs` `ROWS`, by the same list: Settings 547→554, PuzzlePiece 506→513, PaintbrushThick 431→438, Refresh 524→531, Wrench 696→703; Download 166 and DoorExit 162 stay.

## MessageLogger's `OFF_DELETED` against the new message menu
All 11 ids still exist with the same names: add-reaction, edit, reply, forward, thread, pin, delete, mark-unread, apps, bookmark, reminder **[V]**. The quick-reaction row is still apart. Add Reaction and Apps are kind 1, whose id is read at +0x30+0xa8. Nothing to change in the list.

All ids the per-action builder `+0x55acab8` knows: add-reaction, reactions, edit, reply, forward, thread, copy-text, pin, guild-official-set / -unset, publish, bookmark, reminder, resend, mark-unread, configure, copy-link, share-link, tts, end-poll-early, view-interaction-info, remove-emoji-reactions, remove-reactions, delete, report, staff-test-message-report, report-to-mod, copy-id, **message-details**; built apart: apps `+0x51a0128`, translate / revert-translation `+0x51cf4ec`.
- **New: `message-details`.** The action list pushes either it or `copy-id`, by one flag (`+0x6b39610`), so a menu may have no `copy-id`. What the flag means wasn't read **[G]**.

## lldb checks for the integrator
`S` = slide + 0x100000000. Numbers and kinds only. With Vinny installed, don't put a breakpoint in a builder's first 16 bytes: they are Vinny's jump.

1. **Simplest, no lldb.** Open each menu once and read Vinny's log line `menu: first <name> menu: target ...; N items, M of them separators; Mark As Read item i, by its id|handler; A added, H taken out`. M must equal the separators on screen (a wrong item size gives 0 or nonsense), the target must be read, and Mark As Read found on the four sidebar menus.
2. **Item size and out Vec, before Vinny touches it.** Stop where the Vec is complete, read `{cap, ptr, len}` at *out*, then the u64 at `ptr + i*0x218` for every i. All must be small kinds (mostly 2; 4 = separator).
   | Menu | Stop at | out |
   |---|---|---|
   | Server | S+0x3211d08 | x19 |
   | Channel | S+0x321ced4 | [sp+0x18] |
   | Group DM | S+0x248a244 | x19 |
   | DM / user | S+0xe24300 | [sp+0x28] |
   | Message | S+0x5533a38 | [sp+0x20] |
   | Quick row | S+0x55309a4 | x19 |
3. **Ids.** S+0x5531e80 (message builder): x9 = channel, x8 = message: two different snowflakes; x9 must match S+0x321a9d8's x0 after right-clicking that same channel in the sidebar. S+0x3211c70: x20 = server id. S+0x24899b8: x20 = group DM channel id.
4. **Group DM is reached.** Right-click a group DM in the list: S+0x24899b8 must hit. If it never does, the menu is built elsewhere and the hook, though installed, does nothing.
5. **DM channel.** Right-click a DM in the list: at the builder, x3 → `[0]`=1, `[8]`=a snowflake. From a name in a server: `[0]`=0. Expected lines: "target channel + user" and "target user".
6. **Style.** At S+0x5533a38 on your own message, the last danger item (Delete Message): u16 at item+0x20+0x1d0 = 0x288, byte at item+0x20+0x1e6 = 2. On screen Vinny's items show a clock, a trash can (red), and an eye for the history toggle. **The eye is the one to look at.**
7. **Handler memory.** With a Vinny item in the menu, close it without clicking: S+0x335fc8 must hit with x1=0x40, x2=8 and x0 = the `Rc` Vinny allocated. Then open, click, close and reopen ten times per menu: no crash.
8. **Place.** "Clear Message Log" sits in Mark As Read's group both on a channel with unread messages and on one without (then under "Mark Unread"). Try a DM, a group DM, a channel and a thread.
9. **Deleted message.** Right click and "..." on a kept deleted message: the quick row and the 11 items gone, no doubled separators, "Clear Message History" there; then the same menus on a normal message, unchanged.
10. **Alone.** MessageLogger on with every other plugin off; then MessageLogger off: no items added, none taken out.

## Not certain
- Nothing has run in Discord; checks 1 to 10 are open.
- Who calls the group DM builder's slot (check 4).
- leyline's own click invoker wasn't read; the argument order comes from Discord's wrapper and handlers, which agree.
- What the `message-details` flag means.
