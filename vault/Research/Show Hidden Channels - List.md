# Show Hidden Channels - List

How the channel list of a server chooses its rows, draws them and handles clicks, and where Vinny can let hidden channels in. Read from the binary only, nothing was run. Offsets are from vmaddr `0x100000000`.

[V] read in the code, [G] guess. Nothing here was seen live.

## Short version

- One permission test drops hidden channels: `+0xde56478` (returns the permission bits of a channel), called from two places inside `+0xde5604c`. Bit 10 (`0x400`) is View Channel. [V]
- Making that call answer "View" only inside the desktop list builder `+0xc6ffa18` lets text, voice, stage and category rows through, and touches nothing else. [V for the code path, G that the result looks right]
- The name needs no hook. Discord already writes its localized "No Access" for a channel with flag `1 << 17`. [V]
- Hidden voice and stage rows already get the plain lock icon, because they lack Connect. Text-like rows need one hook. [V]
- Unread and mention counts test View themselves, so hidden rows stay at 0 and feed no pill, as long as the faked answer is not used there. [V]
- The finished list is cached. While the plugin is on, that cache has to be skipped, or switching on does nothing and switching off leaves rows behind. [V for the cache, G for how it looks]

## Model

Path, top to bottom [V]:

| Function | What it does |
|---|---|
| `+0xc71a930` | view selector; asks for the rows |
| `+0xc7118c0` | only caller of the next one |
| `+0xc6eaf78` | memo switch: `+0xe18b194` true: memo `+0xc6e985c`; false: builds directly with `+0xc6fe410` |
| `+0xc6e985c` | memo (object at cache `+0x5bf0`), keyed by server, selected channel and a bool. It has an expiry time and dependency checks, and can rebuild single changed rows (`+0xc6e8c20`, `+0xc7028fc`, `+0xc7074b0`) |
| `+0xc6fe410`, `+0xc6e8d5c` | full rebuild |
| `+0xc6ffa18` | **desktop list builder**: rows, then shapes. x8 out, x0 cache, x1 server, x2/x3 Option selected id, x4 now, x5 bool. One direct caller |
| `+0xc700198` | rows (24 bytes each). Also reached through the thunk `+0xc7028f4` by the keyboard channel jump (alt+up/down) |
| `+0xe1700d8`, `+0xde55be4`, `+0xde5604c` | the viewable channels and categories of the server. No cache on this stretch |
| `+0xc7074b0` | one row to one shape (`0xd8` bytes): name, counts, flags. x3 = &row |

Channel record (`0xc0` bytes) [V]: `+0x10/+0x18` parent, `+0x58` id, `+0x60/+0x68` name, `+0x88` flags as u64 (bit 17 is byte `+0x8a` & 2), `+0xb8` position, `+0xbc` u16 type. Lookup: `+0xe0e8794` (x0 = cache + `0x3af0`, x1 = &id), returns &channel or 0.

### Where hidden channels are dropped

All in `+0xde5604c` (x8 out, x0 &ctx, x1/x2 Option selected, x3 &set of ids) [V]:

- **Text, voice, stage, forum**: iterator `+0xdf11cc4`, `bl +0xde56478` at `+0xdf11db4`, `tbnz w0, #10` at `+0xdf11db8`. A channel is kept if it is selected, or has bit 10, or its id is in the set.
- **Categories**: the second call, at `+0xde562bc`, test at `+0xde562c0`. This covers a category with no children that were kept.
- The set comes from `+0xe05659c` and holds channels gated behind a role subscription. So Discord itself already lists some channels that cannot be viewed. Only for this feature.

### What is decided elsewhere [V]

- **Collapsed categories and "Hide muted channels"**: later, in `+0xc700198` (`+0xc700cdc` to `+0xc700d78`, `+0xc6ef308`). Hidden rows follow them by themselves.
- **Channels & Roles opt-in**: when it is on (`+0xe14c054`), each channel must also pass `+0xe14d3b4` at `+0xc700acc`. Hidden channels that are not opted in are still left out. Forcing them needs one more hook there, not recommended for a first version.
- **Favourites**: a flag on the row (`+0x13`), not a filter.
- `+0xe05659c` and `+0xde56478` have many other callers. Never change them outside the scope below.

## One row

Row function `+0x2c21790` (x0 = row view; the shape sits at `+0x48`), called by the dispatcher `+0x2c28868`, which draws categories itself. The shape is built by `+0xc7074b0`.

| Shape | Meaning |
|---|---|
| `+0x80/+0x88` | name (Arc str) |
| `+0x90` | channel id |
| `+0xa0` | mentions |
| `+0xb4` | type (u16) |
| `+0xb6` | is a category |
| `+0xb7` | unread |
| `+0xbb` | muted |
| `+0xbc` | collapsed |
| `+0xbd` | private (`+0xc6ff8f4`) |
| `+0xbe` | no Connect (types 2 and 13 only) |
| `+0xcc`, `+0xcf` to `+0xd1` | always written 0; possible place for a marker [G that nothing reads them] |

- **Name** [V]: `+0xe22aba8` (x0 cache, x1 &channel) tests flag bit 17 and then takes `+0xe22a9f4`, the localized `NO_ACCESS` ("No Access"). A channel that is not obfuscated but cannot be viewed would show its real name.
- **Icon** [V]: at `+0x2c24698` the row calls `+0xc73bc98` (x8 out 14 bytes, x0 &shape), then at `+0x2c246d8` `+0x7ed2bf4` (w0 type, x1 the 14 bytes), which returns the icon id. Ids: Lock `0x187`, EyeSlash `0x122`, TextLock `0x270`, VoiceLock `0x2a9`. No Connect gives voice and stage Lock already. For the others, return `0x187`. Both functions have callers outside the list, so scope the change.
- **Muted style** [V]: `+0x5674484` (w0 type, w1 muted, w2 selected) decides dimmed text and icon. Shape `+0xbb` = 1 dims a row, except types 2, 6, 13 and 14: voice and stage rows are never dimmed this way.
- **Unread dot** [V]: needs `+0xb7` set and `+0xbb` clear. Off for hidden rows.
- **Hover buttons**:
  - Open chat is not drawn when `+0xbe` is set. [V]
  - Edit `+0xc73d4ac` needs View as well as a manage permission, so it is off. [V]
  - Invite `+0xc73d924` (x0 cache, x1 id, w2) does **not** test View. It returns 1 if a server field is set (likely the vanity link [G]) or if the user may create invites. [V] It can therefore appear on a hidden row. Answer 0 for hidden ids.
- **Eye-slash at the right** [G]: the right slot is an element built inside the row function (from `+0x2c21f68`). There is no simple value to change. Use the lock icon instead.
- **Users below a voice row** [V as far as read]: shape `+0x30` is filled by `+0xc6ff42c` from the voice states in the cache. I found no View test in it. If Discord sends voice states for hidden channels, the users would show up. Whether it does is unknown. To be safe, empty this list for hidden rows, or check live first.

## Handlers

| Action | Entry | Notes |
|---|---|---|
| Click | `+0x2ca2dd8` | x0 = &{&Option<{closure, event, window}>, view id, &done}, x1 app. Channel id is `*closure`. Same function for text and voice rows [V] |
| Navigate, from the click | `+0x2bd24c0` | x0 app, x2 &{&already, closure, &launch, window}. Only caller is the click body. Modified clicks that open a new tab (`+0x6ff5df0`) and threads (`+0x703782c`) leave the click body before it [V] |
| Mouse down | `+0x2c215ac` | x0 = id. Message prefetch [V] |
| Hover | `+0x2c21440` | x0 = id. Message prefetch [V] |
| Right click | `+0x2c9c694`, `+0x2cade5c`, `+0x2ca411c`, then `+0x2cc490c` | the last: x0 app, x1 id, x2 window, s0/s1 position. Opens the menu for every channel type; no result is used by the row [V] |
| Middle button | `+0x2c9bba0`, `+0x2c9ca58`, `+0x2c9cb6c` | registered with button 4 = middle; call functions held in app globals [V], likely "open in new tab" [G] |
| Drag | `+0x2c953d0` puts a drag value on the row (`+0x2c5b774`); drop side is `+0x2c2ff60`, `+0x2c2e288` | not read further. Whether a user without Manage Channels can drag is unknown [G] |

A replacement for `+0x2ca2dd8` that skips the original must write 0 to `[[x0]]` and 1 to the byte at `[x0+0x10]`, otherwise gpui panics. [V for the two writes, which every one of these closures does]

## Counters and pills

- Row unread (`+0xe161060`) and mentions (`+0xe16539c`) end in `+0xe10361c`, which tests View near its end (`+0xe103ad0`). Hidden: 0. [V]
- The top and bottom pills are computed from the shapes in `+0xc735830`: they need mentions `+0xa0` ≠ 0, or shape `+0xba` set on a row that is not muted, not voice and not a category. The other passes (`+0xc7353e8`, `+0xc750ef4`, `+0xc752a04`, `+0xc753a04`) count rows by index. A hidden row does not light a pill. [V]
- Pills work with row indexes. Hidden rows are in the same shape list as everything else, so the indexes agree. Do not add rows after `+0xc6ffa18`. [V]

## Recommended hooks, smallest first

1. **Let rows in.** `around +0xc6ffa18` sets thread flag A. `around +0xde5604c` sets B if A is set. After `+0xde56478`: if B is set and `[x1+0x8a] & 2`, return `x0 | 0x400`. Nothing between A and the counters sees the faked bit, because B is off again by then.
2. **Skip the cache.** `around +0xc6eaf78` sets a one-shot flag. The next `+0xe18b194` on this thread clears it and returns 0. One-shot matters: the permission functions called further down ask `+0xe18b194` too. The memo then never holds hidden rows, so switching off is clean. Switching on or off still needs a redraw that asks for the list again. [G]
3. **Icon.** In the row function's thread scope: remember "hidden" from the shape in `+0xc73bc98` (id at `+0x90`), and in the `+0x7ed2bf4` that follows return `0x187`.
4. **Click.** Replace the navigation at `+0x2bd24c0` for hidden ids. For a full block, including new-tab clicks, handle `+0x2ca2dd8` as described above.
5. **No requests for hidden channels.** Return early from `+0x2c21440` and `+0x2c215ac` when x0 is a hidden id.
6. **Invite button.** `+0xc73d924` returns 0 for hidden ids.
7. Optional: `+0xbb` = 1 in the shape after `+0xc7074b0` for the dimmed look (not voice, stage); skip the menu at `+0x2cc490c`; empty the voice users.

Test "hidden" with the flag, not with the name. All these functions start with instructions that can be moved: stack setup, plain moves and loads. Exception: `+0x7ed2bf4` has a `bl` as its fifth instruction, just after the 16 bytes that are moved.

## What could go wrong

- **Wrong scope of the View answer.** Set for the whole builder instead of `+0xde5604c`, it would create false unreads and buttons.
- **Cost.** With the memo skipped, the list is rebuilt on every request, for every channel of the server. Not measured.
- **New list each time.** The caller compares lists (`+0x572a500`) before it redraws, which should prevent extra redraws. [G]
- **Early return in entity closures.** Not clearing the option and the done byte panics.
- **Row heights and focus handles** are made from the same shape list, so more rows should be fine. The entry builder `+0x2bebc74` was only located, not read. [G]
- **Role subscription rows** are already listed without View. They have no bit 17 and must stay as Discord draws them.
- **A selected hidden channel** is kept by Discord itself, plugin or not.

## Check live

1. Does a server with hidden text, voice, stage and category rows show them in the right order, with "No Access"?
2. Does switching the plugin on and off change the open list at once?
3. Do voice users appear under a hidden voice row?
4. Does the invite button appear on hover without hook 6?
5. Can a hidden row be dragged?
6. Does a server with Channels & Roles leave hidden channels out?

## Hashes

`(start, end, FNV-1a)`

```
(0xc6ffa18, 0xc700198, 0xe78540fb39536c4b)  desktop list builder
(0xde5604c, 0xde56478, 0x4ca51bf527337757)  viewable channels
(0xdf11cc4, 0xdf1201c, 0x9d4bf87e69264fe3)  its iterator
(0xde56478, 0xde566bc, 0x60253fe44e99fd9d)  permission bits
(0xc6eaf78, 0xc6eb0c8, 0x586023fb8dd77d52)  memo switch
(0xe18b194, 0xe18b2a8, 0x0150755e51024d10)  memo allowed
(0xc6e985c, 0xc6eaf78, 0x4ad86738f64a4583)  memo
(0xc6fe410, 0xc6fe630, 0x78279ea0b86e4519)  full rebuild
(0xc700198, 0xc7011e4, 0x49d8b93581926cc3)  rows
(0xc7028f4, 0xc7028fc, 0xfa58574346738e62)  rows, keyboard jump
(0xe1700d8, 0xe1703c0, 0x9ebb8d4b2ae76027)  channels of a server
(0xde55be4, 0xde55db4, 0x136c35e24b779451)  same, inner
(0xe05659c, 0xe0567d8, 0x711a82f5c2f0eb72)  role subscription set
(0xe14d3b4, 0xe14d514, 0x0449df9dce458e4f)  opt-in test
(0xc7074b0, 0xc707f0c, 0xc84696d231828feb)  shape
(0xe22aba8, 0xe22acf4, 0x851c1a0659f19a72)  channel name
(0xe22a9f4, 0xe22aba8, 0xcf8ddc860c5fc1e7)  "No Access"
(0xe0e8794, 0xe0e88d8, 0x4c0eb9e88a69c9e4)  channel by id
(0xc6ff42c, 0xc6ff4ac, 0xac4c828166471be1)  voice users
(0x2c21790, 0x2c26d04, 0xdfa3ce1db0d88f18)  row
(0x2c28868, 0x2c297f0, 0x002c28979aab1a00)  row dispatcher
(0xc73bc98, 0xc73bcfc, 0xb14f28af0efd3643)  icon arguments
(0x7ed2bf4, 0x7ed2db8, 0x346a93f2a339cb9c)  icon id
(0x5674484, 0x56744b0, 0x94777a2fcd19e352)  muted style
(0xc73d924, 0xc73d9b8, 0x7a22401741eca8f6)  invite button
(0xc73d4ac, 0xc73d580, 0x9df64f702471fc4b)  edit button
(0x2ca2dd8, 0x2ca3004, 0xcb5a92fb1a91b510)  click
(0x2bd24c0, 0x2bd2534, 0x009e6788d1b4b4e0)  navigate
(0x2c215ac, 0x2c21790, 0xb2dee5599aee41d1)  mouse-down prefetch
(0x2c21440, 0x2c215ac, 0x3d94f960dd440cc6)  hover prefetch
(0x2ca411c, 0x2ca4220, 0xe7b448b1bc3d1eb7)  right click
(0x2cc490c, 0x2cc4a08, 0x9ea9558263ad5f3c)  open channel menu
(0xe10361c, 0xe103b20, 0xc3a7bbe6ee9072a5)  unread, View test
(0xc735830, 0xc735b70, 0xa518632f575df25a)  unread pills
```

## Corrections from the live tests (2026-12-24) [V]
- The dispatcher `+0x2c28868` draws only **voice and stage** rows for the server list. It returns a gpui `AnyElement` (4 words at x8).
- A **text** row is drawn by `+0x2c80cc4` (x0 = row with the same layout: channel at `+0x48`; x0 to x6, nothing on the stack). Its only call is at `+0x2c2cd04`. It returns a pointer to one of **Discord's own nodes**, which are **not gpui elements**: a counted box of 0x100 bytes, turned into elements later by the view `+0x9a0a7b8`.
- A child of a node is 32 bytes, `{u32 kind, ...}`: 0 node (counted), 1 shared text, 2 style, **4 a counted object that draws itself** `{4, object, methods}`, 5, 6, 9 and 0xa boxes of several sizes. Add one with `+0x9d01204(&node) -> &mut inner` (it may copy a shared node and replace the pointer), then `+0x9c45dd4(inner, &child)`.
- **Never put an `AnyElement` in a node, and never treat `+0x2c9a1e8` or `+0x2cb2070` as returning one** (they write a whole 0x100-byte node at x8). Both corrupted the heap and crashed Discord a little later in the drawing (`+0x9b931dc`, below `+0x9a0a878`), three times on 2026-12-24.
- The object of a kind 4 child: strong count at `+0`, weak at `+8`, payload at `+0x10`. Its methods, 10 words: drop, size, alignment, id `() -> (u32, u32)`, style (x8 out, -1 = none), watch, notify, **draw (x8 out element, x0 payload, x1 style of 0x280 bytes that is moved in and must be dropped with `+0x967a3d0`, x2 app)**, key (x8 out, 0 = none), takes a style. Asked from `+0x9974e30`. An example of Discord's own is at `+0x1a3ada10`.
- The next and previous (unread) channel keys walk the rows **as shown** in `+0x6fd3c50(workspace, step, window, cx)`. `+0x726d654` collects where they can stop, as `(kind, channel)` pairs in a Vec; Vinny takes the hidden ones out there. `+0x6fcaac0` is the walk through private messages, not channels (the Page note has that wrong), and `+0xa8aaa58` isn't used by these keys.
- Both ask `+0x5674484` for the muted look, and both take the icon's facts from `+0xc73bc98`.
- An element (`AnyElement`) with tag 0 is an ordinary div, not "nothing".
