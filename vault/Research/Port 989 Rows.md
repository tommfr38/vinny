# Port 989 Rows: message row, Up arrow, hover toolbar, menus (stable 2.0.101989)

Stream "rows", 2026-12-22. Static reading of the new build. Rules and tags: [[Research/Port 2.0.101652]]; plan: [[Research/Port 2.0.101989]]. What each hook needs and why: [[Research/Port Rows]], [[Research/Port Menus]]; only what was re-proved or changed is written here. Offsets from vmaddr 0x100000000, `old -> new`.

## 1. Up arrow (`edit_last.rs`): ported

| what | old -> new | guard |
|---|---|---|
| "may you edit this message?" (replaced) | `+0xbaef620 -> +0xc6d7c94` | `(0xc6d7c94, 0xc6d7d54, 0x9ce1924141bc4308)` |
| finder, Up (checked) | `+0xbaf082c -> +0xc6d9d70` | in the module |
| `s/old/new` walk (checked) | `+0xbae9f00 -> +0xc6d2ed4` | in the module |

All [V] in the new code:
- **New at the top of the predicate:** `[x0+0x210]`, bits 15 and 16 both set, or bit 21 set: a no straight away. The rest is as before (author id `[[x0+0x1d0]+0x38]` against x1, then the same conditions). It only adds refusals.
- Message id at `x0+0x1e8`: the finder returns `[Arc+0x1f8]` (`+0xc6d9efc`, `+0xc6d9fbc`), the `Arc` being what `x0 = Arc+0x10` was made from (`+0xc6d9f50`).
- Result: every caller tests bit 0 only (`tbz` `+0xc6d9f68`, `tbnz` `+0xc6d2f20`, `+0xc6d2f6c`). A no goes on to the next older message (`+0xc6d9f1c`; `+0xc6d2f24`, `+0xc6d2f70`).
- Callers: three `bl` (`+0xc6d9f5c`, `+0xc6d2f1c`, `+0xc6d2f68`), no pointer in data. None keeps anything in x1-x17 or v0-v7 across the call.
- Hookable: first 16 bytes `ldr; mvn; ubfx; tst`, position-independent, no branch into them.
- Lock: still under the cache read guard (`+0xb740c78`: guard `+0xbc73ac4`, drop `+0xb744438`).
- Finder: only offsets into the store moved (your id is `store+0x3898`; channel entries are 0x2e8 bytes). Path: pane_edit.rs:455 `+0x3ca2ed4` (and the re-pick `+0x3ca470c`) -> chat_host.rs:833 `+0xb74f3ec` -> `+0xb740c78` -> finder.

Find again: `--lines chat_host.rs`, the 52-byte function at line 833 -> its only `bl` -> third `bl` is the finder -> the `bl` followed by `tbz w0,#0` in its backwards loop.

lldb: `b` at image`+0xc6d7c94`, Up in an empty bar whose newest message is yours: `[x0+0x1e8]` = its id, x1 = your id.

## 2. Message row's draw (`message_row.rs`): ported

`+0x54f94ec -> +0x39491c4` (row_view.rs:369/371/417/432). All [V]:
- x0 = row view (x20), x1 = window (x22), x2 = Context (x21: `[x2]` is passed as the App at `+0x39494fc`, `[x2+8]` two u32 copied as the entity id at `+0x3949678` and `+0x3949838`), x8 = result (x19). First 16 bytes are four `stp`; no branch into them.
- New inside it: what it drew is wrapped once more (`+0x3ac07b4`) when `[x2+0x10]` is not -1. Doesn't touch what the hook uses.
- **Message id at `row+0x88`:** the view data constructor `+0x3a31a4c` stores `[message+0x1e8]` at view data `+0x7f8` (was `+0x7e0`), next to the `Arc<Message>` at `+0x7e0`; the props maker `+0x3954398` (row_view.rs:1088) loads `[[item+0x40]+0x808]` (Arc header 0x10 + 0x7f8) and passes it as x1 to `+0x39a85ec` -> `+0x393a18c` (stores x1 at result `+0x30`, `+0x393a268`), copied to props `+0x88` (`+0x39a8774`). The row starts with its props (`+0x39cd384` clones them from x0). As on 652, the constructor the list itself uses was not found: lldb check 1.
- Callers: `+0x384e998` and `+0x39cce1c` (which draws `+0x3afabd4` instead when `[row+0x180]` is set, as before).
- **Synchronous:** row -> `+0x3ac53f0` -> `[[row+0x150]]` = `+0x3d740d4` (row kit `0x19f827a8`) -> the renderer, now in its own crate, discord-desktop-chat-timeline-view, `+0x67317a0`, given a second kit (`0x19f82e90`) -> its slot +8 `+0x3d3f2bc` (called at `+0x67329b8`) -> `+0x3d237a4` -> `+0x3d16bc4` -> body builder `+0x3d30214`.
- **Colours:** the body builder copies the theme's table at `+0x3d302d8`: `0xbc4` bytes (753 colours, as before), from `[theme+0x40]` = tag, `+0x48` = pointer: tag 0 the pointer itself, 1 at `+0x70`, others at `+0x10`. The same shape as on 652.

## 3. Earlier versions above a message's text (`message_row.rs`): ported

Replaced: `+0x506ca8c -> +0x6697044`, `(column, &args) -> column`. All guards are in `KIT` (20 functions called or replaced, 24 relied on). Everything in this section is [V].

- One caller: `+0x50f1110 -> +0x66d5784`, at `+0x66d58d4`. It is called twice by the row renderer `+0x674fd74` (`+0x6751b18` in a nested column, `+0x6751b8c`), which merges the old `+0x51a9ee4` and `+0x51a7954`. The renderer's one caller is `+0x66222f8`, from `+0x6754888`, from `+0x394034c` (timeline_rows.rs:306) and `+0x398593c`.
- **The args grew from 0x48 to 0x58 bytes.** Laid out at `+0x66d58b0..+0x66d58c8`:

| at | what | on 652 |
|---|---|---|
| +0 | pointer to the "shown" byte: 0 when the inline editor or another box stands in for the text (`+0x669e72c`), or there is no text, name or mark. The function then drops the leading box and the mark itself | +0 |
| +8 | the message, its id at +0x1f8 | +8 |
| +0x20 | env: the text's weight (f32) **+0x264** (was +0x234), the "(edited)" SharedString **+0x128** (was +0x118) | +0x20 |
| +0x30 | new: where a small text chip before the text is, or a null (`+0x6697150`, drawn by `+0x6746bc0`). Vinny leaves it, so it stays with the message's own text | - |
| +0x38 | pointer to the hang (f32) | +0x30 |
| +0x40 | new: the chat's own function table | - |
| +0x48 | leading box (time and name in compact mode), 0 none | +0x38 |
| +0x50 | Discord's own mark, 0 none | +0x40 |

- Text `+0x6aee6bc -> +0x69a2908` with its size maker `+0x69a1f3c`: weight from env+0x264, 16 px on a 22 px line, zoom `+0x6a0b304`, font scale `+0x6a0b2e4`. Those two getters read the same thread-local slots (0x1a9f1178, 0x1a9f1148) as the renderer's own pair `+0x67cc3a8` / `+0x67cc358`. Fixed font scale: `+0xa728418`.
- Mark `+0x4fb4fc4 -> +0x64b7820`, sizes in `+0x6563480`: 10 px on 22, margin 4, label env+0x128, element ids "message-edited-" and "edited-".
- Compact mode with something else before the text: the leading box alone, `+0x67517e4`. Vinny copies that.
- The setters write the same style fields with the same values (flex +0x277, column +0x278, wrap +0x276, items end +0x279 = 3, width +0x1e8, min-width +0x1f8, margin-left +0x230, colour +0x88/+0x8c). Their landing pads now call an outlined drop, `+0x9d405e8`, so they are about 20 bytes shorter.
- What is done to the column before and after only sets padding and minimum height (`+0x6699c58`, `+0x6699d38`, `+0x6699e0c`, `+0x6699ef4`, `+0x6699f7c`, `+0x66a0204`) or adds the avatar and name (`+0x6699ff0`); `+0x6696fd8` and `+0x6697548` are absolute and take no room.
- The env builder (`+0x875335c -> +0x9209d88`) writes the weight at +0x264. It isn't guarded: the readers above are.
- [G] Search results and pins come through preview_row_view.rs into the same renderer, so they show earlier versions too.

Find again: the function that calls both the text (16.0 / 22.0 constants) and the mark ("message-edited-"); its one caller stores eleven words on the stack first.

## 4. Hover toolbar (`hover_bar.rs`): ported

| what | old -> new |
|---|---|
| the bar (replaced) | `+0x6ac6928 -> +0x661f244` |
| Add Reaction adder (replaced) | `+0x6af60f8 -> +0x6694d20` |
| a button (called) | `+0x6b04a9c -> +0x66b969c` |
| button factory, layout of its message | `+0x6b00fb8 -> +0x66b19f4` |
| click message into an `Rc` | `+0x6b2b764 -> +0x67280e0` |
| delivers (replaced): chat, quests, flagged view | `+0x562a830 -> +0x3d23270`, `+0x92db78 -> +0x9e94dc`, `+0x6b05fb8 -> +0x66bb570` |
| their other halves (checked) | `+0x562c130 -> +0x3d23708`, `+0x9329c4 -> +0x9ec2d0` |
| downcast, its one caller | `+0x6d2dd30 -> +0x685904c`, `+0x6aa4cdc -> +0x65e0f10` |

The hashes, and the 24 functions checked but not called, are in `BUILD`. All [V]:
- Bar: x0 = &props, x1 = theme, w2 = scale byte. Path: renderer (`+0x67524f8`) -> `+0x6622288` (scale scope) -> bar; the old step `+0x6ac7070` was inlined. Afterwards `+0x66fc56c` sets one style byte on the box. The other bar, `+0x661efe0`, is built when props+0x6c is set.
- **Props are 0x90 bytes**: id +0x58, scale +0x60, react +0x64, edit +0x65, reply +0x66, forward +0x69, open flag +0x6b, other bar +0x6c, official +0x81, publish +0x89 (2 = none), open kind +0x8a. Copied by `+0x679fde0`, last bytes written by the renderer at `+0x6752488`. A second extras struct at +0x38..+0x57 is new and the bar never reads it. Bytes zeroed for Vinny's own bar: `OFF_AT_ZERO` in the module, each tied to the part it turns off.
- **Message numbers moved:** group 171 (0xab); click = variant 62, `0x8000_0000_0000_003e`, kind at +0x18; bounds = variant 71, `0x8000_0000_0000_0047`, `{id, bounds, kind +0x28}`; the bar's own hover = variant 72, no kind.
- Discord's button kinds are matched only after the downcast. Its TypeId is now `d41baf63f6f4193d_6b12e4e64239ab83`. A scan of all of `__text` for it finds ten `type_id` leaves and the downcast, nothing else, and the downcast's wrapper has six callers: the three handlers, their other halves, and a by-value twin `+0x66e6df8`, unhooked as before. So the three delivers are still the only way a kind of Vinny's can reach a `match`.
- New and harmless: Add Reaction is tagged "add-reaction" (`+0x65c64bc`), Forward "hover-bar-forward".
- The buttons' icon numbers (0x20c, 0x1ec, 0x1a7, 0x288) are unchanged, which fits [[Research/Port 989 UI]]: none of the 713 names moved. Vinny's Clock 0x88 stays.

Find again: the function with the ids "message-hover-edit" and the like is the bar's adders; their common caller is the bar.

## 5. Context menus (`menus.rs`): ported

All five builders, the quick-reaction row and both Mark As Read handlers. All [V] unless tagged.

| what | old -> new | guard |
|---|---|---|
| Server | `+0x3211c54 -> +0x2cbf074` | `0x2cbf074, 0x2cbf1c4, 0x5ec17a331335ab87` |
| Channel, thread | `+0x321a9a0 -> +0x2cc7f7c` | `0x2cc7f7c, 0x2ccad34, 0xcdd33ade7ece2044` |
| DM / user | `+0xe1ff04 -> +0xf26454` | `0xf26454, 0xf283dc, 0x1c9fc6fcbf42f757` |
| Group DM | `+0x248998c -> +0x1f65aec` | `0x1f65aec, 0x1f66630, 0x9de997b731455aee` |
| Message | `+0x5531de4 -> +0x3c3e64c` | `0x3c3e64c, 0x3c40e1c, 0x34e0b505c9f4c2d1` |
| Quick-reaction row | `+0x553090c -> +0x3c3d1f8` | `0x3c3d1f8, 0x3c3d2d8, 0x64f4e23520ee271f` |
| `Entry::new` | `+0x8623250 -> +0x921bcb4` | `0x921bcb4, 0x921bd5c, 0x0e6158c518b82ae8` |
| `Vec<MenuItem>::push` | `+0x321105c -> +0x2cbea20` | `0x2cbea20, 0x2cbea98, 0xaee8e98549b45dcf` |
| alloc | `+0x5cac3ec -> +0x5063058` | `0x5063058, 0x50630c8, 0xd33211794d888c6c` |
| Item drop | `+0x535b938 -> +0x70e7904` | `0x70e7904, 0x70e7a2c, 0x88ae8387508aeb2d` |
| Rc witness: handler drop | `+0x3b3f4c -> +0x324ec4` | `0x324ec4, 0x324f00, 0x40c35acd8592dda8` |
| Rc witness: drop_slow | `+0x60cf758 -> +0x720092c` | `0x720092c, 0x7200998, 0x64c43e0bcc5d9be1` |
| Rc witness: free | `+0x335f7c -> +0x1c6634` | `0x1c6634, 0x1c6684, 0x1e181e40197ce31a` |
| Rc witness: dealloc | `+0x5cac458 -> +0x50630c8` | `0x50630c8, 0x5063114, 0xecded33f6dbd295c` |
| Layout witness: action ctor | `+0x53c3dac -> +0x3857cd0` | `0x3857cd0, 0x3857d60, 0x8ad15af161115e3a` |
| Layout witness: id setter | `+0x52e1ed0 -> +0x7097afc` | `0x7097afc, 0x7097bf8, 0x51e681206b6dfcf4` |
| Layout witness: icon setter | `+0x60c87a0 -> +0x71ff8b4` | `0x71ff8b4, 0x71ff8f8, 0xbbc4801c040d661c` |
| Layout witness: colour setter | `+0x60c87e4 -> +0x71ff8f8` | `0x71ff8f8, 0x71ff93c, 0xd1b31de706aaaa8b` |
| Mark As Read handler, channel | `+0x31f830c -> +0x2cacdc4` | `0x2cacdc4, 0x2caced0, 0x2403db78a682aa72` |
| Mark As Read handler, group DM | `+0x235ea54 -> +0x1e58f7c` | `0x1e58f7c, 0x1e59078, 0x3d58ca36532bd74f` |

**What moved. Each of these would have been silent or a crash with only the addresses changed.**
- **Item 0x218 -> 0x220, entry 0x1e8 -> 0x1f0** (one new word at entry +0x1d0). Read in `Entry::new`, push, the setters, the slice drop `+0x1f138d4`, every append.
- **Entry:** label +0x90 and id +0xa8 stay; icon +0x1d0 -> **+0x1d8**, checkable +0x1e0, checked +0x1e1, colour +0x1e6 -> **+0x1ee**. Entry still at +0x20 for kind 2 and +0x30 for 0, 1 and 3; kinds are the same; danger is still 2 (Delete, `+0x3d03668`).
- **Message menu's props:** channel +0x80 -> **+0x90**, message +0x88 -> **+0x98**, for the builder (`+0x3c3e6e4`) and the quick row (`+0x3c3d224`). The channel is the key looked up in the channel map (`+0x3c3e71c`), the message id what Copy Message ID captures: the builder puts its address at +0x40 of what the per-action builder `+0x55acab8 -> +0x3d033e4` gets (`+0x3c3ebcc`), whose action 28, "copy-id", reads it there (`+0x3d03e28`).

**The builders.** Each has one `ret`, no stack arguments, hookable first 16 bytes.
- Server: x0 = guild id, passed on to the function with "mark-guild-read" (`+0x65c9e98 -> +0x5705bdc`).
- Channel: x0 = channel id, key of the channel map (now store+0x3b00). It takes five arguments now (x2 and x3 the name of the place, x4 the Context); only x0 and x8 matter here. The favourites builder is `+0x3213cf0 -> +0x2cc1cb8`: outside the Favourites list it ends in this one. **In the Favourites list it builds its own menu, which has never had Vinny's item, on 652 either** (gate `+0x3217ef0 -> +0x2cc57bc`, unchanged). Port Menus.md says it always gets the item; that isn't right.
- Group DM: x0 = channel id, x1 = Context. Registered by address at `+0x1e648b4`, no direct call.
- Message: x0 = props. Callers: right click `+0x3b9efc0` (skips the quick row when its byte +0x164 is 0) and the "..." button `+0x3c3e138`.
- **DM / user.** The old function was split up: the items are made one at a time by `+0xf23ec8` from a list of actions. `+0xf26454` is the builder with the old contract: x0 = user id, x3 = &ctx, `[0]` = 1 and `[8]` = the DM channel, x8 = out.
  - With a DM channel it takes a path of its own (`+0xf265e8` on), where that channel gets mark-channel-read (`+0xf26a18`), close-dm and mute-dm.
  - Every user menu goes through it: 14 context makers -> `+0x602b124 -> +0x713771c` -> slot 0 of the profile hooks (`0x19d42e68`), with ctx copied to the stack in the same shape; or the popout's delayed menu, `+0xe84fc8`.
  - The friends sidebar's DM row (`+0x1ea7ccc`) uses the context maker `+0x9200694`, which sets `[0]` = 1 and `[8]` = its channel.
  - The table's other slots build menus of their own now (`+0xf2871c`, `+0xf15a04`, `+0xf14f50`). They get a user and a server, not a DM channel, and "Clear Message Log" only shows on a DM, so they are not hooked. A plugin that wants an item on every user menu would need them.

**Mark As Read.** The channel's handler (channel_menu.rs:1057/1058) and the group DM's (menus/group_dm.rs:39/40) got a step more, but are still `call` (slot 5) of the item labelled "Mark As Read".
- The channel's item comes from `+0x2cc3f7c` (vtable `0x19ea2f60`), used for text channels and threads.
- A category (type 4) has its own, `+0x2cada6c`, right in the builder at `+0x2cc849c`. It is the nearer one and easy to take by mistake.
- The group DM's item: `+0x1e265d0`, vtable `0x19df9c88`.
- "Mark Unread" takes their place as before, id `mark-channel-unread`: `+0x2c8edac` (channel), `+0x1f24ce8` (group DM), `+0xe3975c` (DM).

**Handlers.** `call(data, x1, x2, x3 = cx)`: Discord's wrapper around a message menu's handlers (`+0x3c09b8c`, call `+0x3b91380`) finds the closure at `((align-1)&!0xf)+0x10` and passes x1-x3 on, as before. The `Rc` functions are the same instructions, apart from one register in alloc. alloc still takes the size first: Discord calls it with (0x220, 8), (0x48, 8), (0x20, 8).

**Ids.** All 11 in `OFF_DELETED` still exist. They come from one function now, `+0x3bdb2d0` (action -> id), next to the icons' `+0x3bdb4e4`. New: `copy-project-id`. Icons: Clock 0x88 (reminder) and Trash 0x288 (delete) are what Discord's own items use; Eye 0x11f by the name list only.

Find again: as in [[Research/Port Menus]]. For the user menu: the function with "DMUserContextMenu", "close-dm" and "mark-channel-read". For push: the `madd` with 0x220 after `grow_one` in the channel builder's crate.

## 6. The guards against the frozen build

Each of the four modules has an ignored test, `guards_match_the_frozen_build`: every guard, `points::hookable` for every function that is replaced, and for the menus the item size, entry size, icon and colour places and the props' ids, decoded from the witnesses. `cargo test -p vinny-loader --lib -- --include-ignored menus::`

## 7. lldb checks

`S` = slide + 0x100000000. Numbers only. With Vinny installed don't put a breakpoint in the first 16 bytes of a hooked function.

1. **Row id.** Vinny off: `b S+0x39491c4`, open a channel: `[x0+0x88]` = a message id of that channel.
2. **Up arrow.** Vinny off: `b S+0xc6d7c94`, Up in an empty bar: `[x0+0x1e8]` = the newest message's id, x1 = your id.
3. **Earlier versions.** `b S+0x66d58d4`: `[[x1+8]+0x1f8]` = the message's id; `[x1+0x48]` = 0 in cozy, not 0 in compact on a group's first message; `[x1+0x50]` not 0 only on an edited message. Then on screen: edit a message twice, in cozy and in compact, with a long text, two lines, and after deleting it. Log line: "earlier version(s) drawn above a message's text".
4. **Toolbar.** Vinny off: `b S+0x661f244`, hover a message: `[x0+0x58]` = its id. With Vinny: `b S+0x66b969c`: a history button comes with w3 = 0x88 and x5 >= 0xc0. Click it: at `S+0x3d23270` `[[x3]+0x10]` = 171. `S+0x65e0f10` must never see a kind >= 0xc0 of Vinny's.
5. **Menus.** Open each once and read "menu: first ... menu": the target is read, the separators match the screen, Mark As Read is found on the four sidebar menus. Before Vinny adds anything, the Vec is complete at:

| menu | stop at | out |
|---|---|---|
| Server | `S+0x2cbf128` | x19 |
| Quick row | `S+0x3c3d290` | x19 |
| DM / user | `S+0xf26580` | x19 |

   `{cap, ptr, len}`: the u64 at `ptr + i*0x220` is a small kind for every i.
6. **Message ids.** `b S+0x3c3e6e8`: x9 = channel, x8 = message.
7. **Colour and icon.** "Clear Message Log" is red with a trash can. A wrong colour or no icon means the entry's places are wrong.
8. **Handler memory.** Open, close without clicking, open, click, ten times per menu: no crash.

When this was written nothing here had run in Discord; the hooks were seen working 2026-12-22 ([[Log/2026-12-22]]).
