# Better Folders: the rail

How Discord's server list view is made, how its rows are built, and how to run a second one that shows only open folders. Read in the stable 2.0.101989 binary (offsets from vmaddr `0x100000000`); **nothing was run or checked live**. **[V]** = read in the code, **[G]** = guess. Plan: [[Better Folders]]. Where it is placed: [[Better Folders - Layout]]. Rows in general: [[Server List]].

## Short version

- A second rail can be made with Discord's own two factory functions (state, then view). Nothing found in them forbids two. [V] for the code, [G] that two run well side by side.
- All rows come from one function, `BUILD_ROWS`, and it takes its servers and folders from one field, `model+0x488`. Swap that field during the call and keys, rows, index map and list all agree. [V]
- A folder and its servers are **one row**. Rail 1 needs an empty "open folders" set while it draws, no change to rows. [V]
- Drag and drop is saved by ids against the stored settings, not from the rail's own list, so a filtered rail can't overwrite the folder layout. [V]
- Two traps: rail 2 erases rail 1's folder animation state unless one function is held back, and opening a folder in one rail doesn't reload the other's set.

## 1. Making the view

Three entities [V]: **RailFeed** (0x368 bytes, selectors), **RailModel** (0xa60 bytes, everything interesting; the "view" of the older notes), **RailView** (thin wrapper that draws the model).

`+0x1bd9134` puts a table of functions on the App; `+0x6e80a40` (x0 app, x8 out: 4 pointers, first one 0 if missing) reads it.

| Step | Offset | ABI |
|---|---|---|
| State | `+0x1b91ce0` | x8 out `AnyEntity` (0x20 bytes), x0 `WeakEntity<Workspace>` (0x20 bytes, **consumed**), x1 window, x2 app. Makes feed and model. |
| View | `+0x1b920f0` | x8 out `AnyView` (0x30 bytes), x0 `&AnyEntity` (the state, cloned), x1 props (0xe0 bytes, **consumed**), x2 app. New RailView every call. Panics if the state isn't a RailModel. |
| Weak workspace | `+0x55ad4a8` | what Discord passes to the state function |
| Drop an entity handle | `+0x1b5f6b8` | x0 `&mut AnyEntity` |

- Discord calls the state function once, from the workspace's constructor (`+0x5074898`), and keeps the result at **workspace`+0xe18`**. The view function is called at `+0x723fc1c`. [V]
- The props are a session handle (0x38 bytes) plus workspace callbacks and entities. They are handed to the **model**, and hold the click callbacks. Rail 2 needs its own set. Safest source: hook the view function, let Discord build the props for rail 1, and make rail 2's by calling the same caller path again rather than copying bytes. [G]: the props contain owned handles, a byte copy would be released twice.
- Subscriptions: made by entity id (`+0x1b9ae40`, `+0x1b9ab20`, `+0x1b9aac8`, `+0x1b9aa60`), released with the entity. The window handler of RailView's first draw (`+0xa9cc8bc`) goes into a list, so two are fine. [V]
- `+0x1ba57e4`, run while the model is made, sets a thread-local "current account" and enters the model in a global table keyed by entity id. [V] The previous value being put back afterwards: [G].
- Context: Discord makes the state in an entity constructor and the view in a workspace update, both with a plain App pointer. Making it inside a draw should work as long as the entity being drawn isn't updated again [G]; making it from the main queue, outside any draw, avoids the question.
- Keep: one `AnyEntity` of the state and the `AnyView`. Drop both on logout, account change and when the workspace goes. The state holds only a weak workspace, so no cycle from that side. [V]

**With two of them:** focus handles, scroll state, child views and drag state live in the model, one each. [V] Element ids repeat ("rail", "rail-list"); gpui prefixes ids with the view's entity [G]. Shared per window: the hover and animation state (section 5). Shared per client: the "visible servers" list, last one to draw wins (`+0x1b9254c` region of render, compared with `model+0x438`) [V]; what it affects is probably loading priority [G].

## 2. RailModel fields [V]

| Offset | What |
|---|---|
| `+0x00` | session handle, 0x38 bytes |
| `+0x98` | key of the last build, 0xa8 bytes, first word 2 = none |
| `+0x140` | keyboard drag, 2 = none |
| `+0x200`, `+0x208` | dragged item (0 server, 1 folder, 2 none) and its id |
| `+0x258` | drop target, −1 = none |
| `+0x270` | copy of the stored folder layout, taken when a drag starts |
| `+0x358`, `+0x370` | keyed list, its list state |
| `+0x380`, `+0x388` | rows, 16 bytes each: u32 kind, u32, u64 index |
| `+0x398`, `+0x3a0` | entries, 0x48 bytes each |
| `+0x480` | `Arc<Vec>` of DMs |
| **`+0x488`** | **`Arc<Vec<Entry>>`, the source of the entries** |
| `+0x598` | map element id → row index |
| `+0x640`, `+0x670` | per folder and per server child state |
| `+0x729` | 1 once the open folders were loaded |
| `+0x72a` | the pending requests folder is open |
| `+0x818` | focusable elements, 0x60 bytes each |
| **`+0x8a8`** | **`HashSet<u64>` of open folders**: ctrl, mask, growth left, items (`+0x8c0`), two hash keys |
| `+0x970` | weak workspace |

`Arc<Vec<T>>`: strong `+0`, weak `+8`, capacity `+0x10`, pointer `+0x18`, length `+0x20`; 0x28 bytes. [V]

Entry [V]: first word −1 = one server (its Arc at `+8`, server id at server`+0x108`). Otherwise a folder: Vec of server Arcs (capacity, pointer, length), `+0x18` `Option<String>` name, `+0x30` has a colour, `+0x34` colour, **`+0x38` u64 folder id**, `+0x40` mentions, `+0x44..46` flags.

## 3. Building the rows

`BUILD_ROWS` `+0x1b84210(x0 model, x1 window, x2 cx)`, called once per draw of the model, at `+0x1b79310`. [V]

1. Loads the open folders if `+0x729` is 0 (`+0x1b824d0(model, cx)`, from the stored setting).
2. Builds a key and compares it with `+0x98` (`+0x1be9a68`). The Arcs are compared **by pointer**, the open folders **by content**. Equal: nothing is touched.
3. Otherwise copies the entries out of `+0x488` and makes everything else from that copy: focusable elements, rows, keys, index map, `+0x398`.
4. Keys come from `+0x1b94d8c(x8 out Vec, x0 args)`: args[0] and [1] are begin and end of the u64 keys, [3] the rows Vec, [4] the entries Vec, [7] the open folders. Key n belongs to row n; more keys than rows panics (`rail.rs:1270`). It is the last step before the list is told about the new rows.

The key keeps a strong reference to each Arc, so an Arc made by Vinny can't be freed and reused while it is being compared. [V]

Row kinds [V]: 0 home, 7 DM, 8 pending requests folder, 9 separator, **10 server or folder** (u64 = index into `+0x398`), 11 unavailable servers, 12 age or region restricted, 14 action button (Add Server, Discover [G]), 16 spacer, always last. 1–6, 13, 15 are conjure, favourites, notifications, calls, checkpoint and downloads; which is which: [G].

Drawing: `DRAW_ROW` `+0x1b7cddc` (x8 out, x0 model, x1 index, w2, w3, x4, x5 window, x6 cx). Five callers: the list closure `+0x1b6b258` and four child-view closures (`+0x1b6c4d0`, `+0x1b6c694`, `+0x1b6c8c8`, `+0x1b6cac4`), so rows are also drawn **outside** the model's render. [V] The first list closure's own height estimate (`+0x1be2c0c`, x4 = `model+0x8a8`) runs outside it too. [V]

Must stay consistent if rows are removed after the build: `+0x598` holds row indexes, and render **panics** when the home button's index is not smaller than the number of rows (`+0x1b7a064`). [V] Never leave a rail with no rows at all.

## 4. How a folder draws

`FOLDER_TILE` `+0x1b8ef88` draws header, background and servers in one element. A single server goes to `+0x1b8a728`. [V]

Open = the id is in `model+0x8a8` and the folder isn't being dragged. The motion comes from `+0x1b67788` (x8 out, x0 `&ElementId` "{}-motion", w1 open, x2 window, x3 app, x4 location), called **only** by FOLDER_TILE [V]:

| Out | Meaning |
|---|---|
| f32 `+0` | height of the servers, 0..1, 150 ms |
| f32 `+4` | icon, 0 = small icons, 1 = open folder, between = both |
| u8 `+8` | servers and background are built at all |
| u8 `+9` | open |

| Out values | Result |
|---|---|
| `0, 0, 0, 0` | closed with small icons, no servers: `keepIcons` on |
| `1, 1, 0, 1` | open folder icon, no servers, no background, no animation: `keepIcons` off |
| `1, 1, 1, 1` | open at once, no animation |

The header (48 high) is always built, so "never show the folder icon" in rail 2 is done with entries: give it the servers as single entries. They then have no folder background, as in Vencord. The unread bar and badge of the folder are hidden while it counts as open and shown while closed. [V]

**Opening** (click closures `+0x1b6e868` and `+0x1b7283c`; keyboard `+0x1b7c5d0`, x1 = 8, x2 = folder id) [V]: looks the id up in the model's own set, tells the client the opposite (`+0xbb33390(client, id, was open)`), reloads **its own** set, asks for a redraw of itself. So:

- the set must be the real one whenever a click can come: swap it only while drawing, never permanently. With an empty set a folder could never be closed;
- the other rail needs `+0x1b824d0(model, cx)` as well after each change. `+0x1b824d0` has six callers: these three, a close-all handler (`+0x1b6d43c`), keyboard dragging and the first build. None is an observer of the setting, so nothing tells the other model. [V] How to toggle from Vinny: [[Better Folders - Actions]].

## 5. Shared animation state: the trap

`mana-foundation`'s window state (`+0x1b6134c`) keeps hover and progress per folder id, per **window**. Each draw, `+0x1b61820` (x8 out map, 0x30 bytes, w0/w1 window id, x2 app, x3 `&HashSet` of this rail's folder ids; only caller `+0x1b79960`) throws away every folder that isn't in this rail. [V] With only single servers in rail 2 it would throw away all of rail 1's, every draw.

For rail 2: don't call the original, write an empty map to x8 (the 0x20 bytes at `+0x19dd5b18`, then any two hash keys). The only reader, `+0x1b68108`, checks items first. [V]

`+0x1b626d8` does the same for DMs from `model+0x3d8`: leave rail 2's DM input alone and drop the DM rows later.

If rail 2 shows folder icons (Always), both rails write progress for the same id into this state, one 0 and one 1. Effect not worked out; check live. [G]

## 6. Drag and drop

- When a drag enters a rail (`+0x1b78448`), the model copies the folder layout from the **client's settings** to `+0x270`, not from its rows. [V]
- The drop (`+0x1b78a8c`) checks the target against that copy (`+0x603a6e4`) and sends item, target and two flags (`+0x1b78d08`). [V]
- The client (`+0xbb82b50`, `guild_folders.rs`) reads the stored folders again, checks again (`+0xde98430`), moves the one item by id (`+0xde974b0`) and saves. [V]

So a filtered rail can't save a filtered layout. Dropping next to a server that is in a folder puts the item in that folder, also from rail 2. [V] A drag from one rail to the other should work, each rail takes the item from the drag itself [G]. Dropping into a folder drawn closed in rail 1 is Discord's normal "onto a folder" case [G].

## 7. The root

- Width: 64, 72 or 80 by density, from `+0x94c178c`, times the zoom. Set by the rail itself on "rail-nav" (`+0x6062dac`, only caller render at `+0x1b7aea4`). [V]
- Tree: "rail-nav" → column "rail" (full size) → "rail-scroll"/"rail-list", a 16 px fade at the top, "unread above/below" bars (`+0x1b739d8`, w2 0 or 1), scrollbar. Background only when the theme asks for it. [V]
- No footer: Add Server and Discover are ordinary rows. No title bar inset found in the rail. [V]
- Rail 2 therefore needs nothing removed from the root, only rows.

## 8. Recommended hooks

Tell the rails apart by the model's address, kept from the state entity; an unknown model gets Discord's own behaviour. Restore swapped fields also when Discord unwinds.

| # | Hook | Rail 1 | Rail 2 |
|---|---|---|---|
| 1 | `RailModel::render` `+0x1b790dc` (x0 model) | swap the first 0x20 bytes of `+0x8a8` for an empty set, restore after | nothing |
| 2 | `DRAW_ROW` `+0x1b7cddc` (x0 model) | the same swap | nothing |
| 3 | Height estimate `+0x1be2c0c` (x4 = `model+0x8a8`) | pass a pointer to an empty set | nothing |
| 4 | Motion `+0x1b67788` | `keepIcons` off only: `1, 1, 0, 1` for folders that are really open | nothing |
| 5 | `BUILD_ROWS` `+0x1b84210` | covered by 1 | swap `+0x488` for Vinny's Arc, restore after |
| 6 | Keys `+0x1b94d8c` | nothing | remove rows that aren't kind 10 or 16, and their u64 keys; fix `+0x598` after BUILD_ROWS |
| 7 | `+0x1b61820` | nothing | empty map, original not called |

Hooks 1–3 alone give rail 1 with `keepIcons` on and can be tested first, without a second rail.

Details:
- `render` is (x8 out, x0 model, x1 window, x2 cx), and `+0x1b824d0(model, cx)` takes the same cx. [V] So when `+0x729` is 0, or a folder was toggled elsewhere (the "stale" counter of [[Better Folders - Actions]]), hook 1 does what BUILD_ROWS would: write 1 to `+0x729`, call `+0x1b824d0(x0, x2)`, and only then swap. Only writing 0 to `+0x729` isn't enough for rail 1: BUILD_ROWS would load the real set over the swapped one, draw open folders for a frame, and the restore would leak the new table.
- The empty set's first 0x20 bytes can be copied from `+0x19dd5b18`, the constant Discord starts its own from. [V]
- Hook 2 already exists for [[Server List]] (`server_list.rs`). A second patch on the same function isn't possible as is; share it.
- Hook 4 gets only an element id. FOLDER_TILE is called inside DRAW_ROW, so hook 2 can leave the folder id and whether it is really open in a thread-local.
- Vinny's Arc: allocated with Discord's allocator (`+0x5063058(size, align)`), server Arcs with strong +1, entries as single servers (first word −1) or, for "show folder icon", the folder copied with `+0x1b77544(x8 out, x0 &Entry)`. Make a new one only when the source Arc, the open folders or the option changed, otherwise the list is rebuilt every draw. Release it with strong −1 and, at 0, `+0xa8e1de8(&list)`. [V] (Corrected 2026-12-24: `+0x1b5be98`, named here before, frees another kind of block, 0x280 bytes.)
- Fields after `+8` of a single-server entry: copy them from a real one if there is one, otherwise zero [G].
- Hook 6: rows are plain data, so compact in place and lower the length; lower args[1] with it. In `+0x598` drop or renumber each index. If in doubt set "home" to 0.
- After a folder opens or closes: `+0x1b824d0` on the other model and a redraw of both. Child views are cached, so a notify of the model may not redraw a tile [G]; Vinny's whole-window refresh does.

### Hashes (start, end, FNV)

| What | Range |
|---|---|
| state | `(0x1b91ce0, 0x1b920f0, 0x1517ff5743f5dc3c)` |
| view | `(0x1b920f0, 0x1b922d8, 0x2b88b3696ff3152b)` |
| table reader | `(0x6e80a40, 0x6e80ad4, 0x73ce50b80201da98)` |
| weak workspace | `(0x55ad4a8, 0x55ad4e0, 0xba62040f6b649936)` |
| drop AnyEntity | `(0x1b5f6b8, 0x1b5f6f4, 0x15b133eccf262ba8)` |
| render | `(0x1b790dc, 0x1b7c5d0, 0x69ff8084936c0a60)` |
| BUILD_ROWS | `(0x1b84210, 0x1b88c5c, 0xc97be580bfbc61e2)` |
| key compare | `(0x1be9a68, 0x1be9c68, 0x5581047a20ab697e)` |
| keys | `(0x1b94d8c, 0x1b94e24, 0x5fe312f6235abd90)` |
| keys, inner | `(0x1b59fe0, 0x1b5a15c, 0x7b51a2bad8dca85c)` |
| list splice | `(0x94b494c, 0x94b4c60, 0xf698cabde04b002f)` |
| DRAW_ROW | `(0x1b7cddc, 0x1b8205c, 0xf550464aa1a5e5fb)` |
| list closure | `(0x1b6b258, 0x1b6c4d0, 0x03a0f799b1e66570)` |
| height estimate | `(0x1be2c0c, 0x1be2d4c, 0x0600cc9182f99597)` |
| FOLDER_TILE | `(0x1b8ef88, 0x1b9105c, 0x31cdc33cfab4355e)` |
| server tile | `(0x1b8a728, 0x1b8cf88, 0x98e62c229dcccabc)` |
| motion | `(0x1b67788, 0x1b67a1c, 0x85c7b4e7ad3214ab)` |
| folder state cleanup | `(0x1b61820, 0x1b619b4, 0x6b65ee10111de04e)` |
| DM state cleanup | `(0x1b626d8, 0x1b627e4, 0xe8b13298a3762598)` |
| its reader | `(0x1b68108, 0x1b68384, 0xff79bdac36eb365c)` |
| load open folders | `(0x1b824d0, 0x1b825c0, 0x82b7ea2aae3dbafc)` |
| contains | `(0x6033c10, 0x6033ce4, 0xd2621129815db59c)` |
| folder click | `(0x1b6e868, 0x1b6e8d0, 0x844546b57b1d3c38)`, `(0x1b7283c, 0x1b728a4, 0x86ebd902b70a48f0)` |
| keyboard opening | `(0x1b7c5d0, 0x1b7c694, 0x3e46ce89480ec23b)` |
| set folder open | `(0xbb33390, 0xbb333c8, 0x340c0a64e93fcef9)` |
| clone entry | `(0x1b77544, 0x1b77660, 0xf62a144e9881bc86)` |
| inputs from the feed | `(0x1b8221c, 0x1b824d0, 0xb7cbd9e593b621b5)` |
| free the Arc | `(0xa8e1de8, 0xa8e1eac, 0x0781f39525ec95af)` |
| allocate | `(0x5063058, 0x50630c8, 0xd33211794d888c6c)` |
| free | `(0x50630c8, 0x5063114, 0xecded33f6dbd295c)` |
| notify | `(0xa9e8e0c, 0xa9e9438, 0x843e186f7f39e559)` |
| update entity | `(0xa9e7b14, 0xa9e7d28, 0x3c638c83832d8309)` |
| rail-nav | `(0x6062dac, 0x6062ed0, 0x40e61c5fa59aa634)` |
| width | `(0x94c178c, 0x94c17b8, 0x47665b3d5d7a4c74)` |
| drop | `(0x1b78a8c, 0x1b78d08, 0x0b9cf6f0c49c074c)` |
| drop, send | `(0x1b78d08, 0x1b78e1c, 0xaebe01554b1fe29e)` |
| drop, client | `(0xbb82b50, 0xbb82e80, 0x83a8b4d06a1e06e1)` |

The first four instructions of `render`, `BUILD_ROWS`, `DRAW_ROW`, `keys`, `motion` and `folder state cleanup` only move the stack and save registers, so Vinny's inline hook can take them [V, read by eye; `points::hookable` still has to agree]. The height estimate too: they save registers only.

## 9. What could crash

- A Vinny Arc with a wrong count, or memory from another allocator: crash later, on release.
- The set not restored before a click or on unwinding: folders that won't close, or a double free of the table.
- A swap while `+0x729` is 0 (see section 8).
- Rows removed without fixing `+0x598`, or no rows at all: panic in render.
- Props of rail 1 reused by byte copy: double release.
- Calling `App::update_entity` on a model from inside its own draw: gpui panics on a nested update [G].
- The state or view kept after its window or account is gone: stale session.

"Rail item drawn without a focus handle" in Discord's log is only a warning. [V]

## 10. Check live (lldb)

Addresses are image base + offset.

| Where | Look at | Expect |
|---|---|---|
| `+0x5074898` | x0 (4 words), x1, x2; after: workspace`+0xe18` | called once per workspace; 4 words `{ids, pointer, type}` |
| `+0x723fc1c` call | x0, x1, x2 | x0 the state's handle, how often it runs per window |
| `+0x1b84210` entry | x0; `[x0+0x488]` → `+0x18`, `+0x20`; `x0+0x8c0`; byte `x0+0x729` | length = folders + servers outside folders; `+0x8c0` = number of open folders; 0 only the first time |
| `+0x1b84210` return | `x0+0x388`, `x0+0x3a0`, rows at `x0+0x380` | entries = the length above; last row kind 0x10 |
| a second draw, nothing changed | break at `+0x1b94d8c` | not reached |
| `+0x1b94d8c` entry | x0: 9 words | `(args[1]-args[0])/8` equals the length in args[3]`+0x10` |
| `+0x1b67788` return | out: 2 floats, 2 bytes | open at rest `1.0 1.0 1 1`, closed `0 0 0 0` |
| `+0x1be2c0c` entry | x4 − 0x8a8 | the model's address |
| `+0x1b7cddc` entry, backtrace | the caller | which of the five callers draws folders |
| `+0x1b6e868`, `+0x1b7283c` entry | x1 (model), `[[x0]]` (folder id) | one of them on a mouse click on a folder; x1`+0x8c0` must be the real count here, not 0 |
| second rail present | `+0x1b61820` | twice per frame, different x3 |

Still open: the exact source of rail 2's props; the shared progress state when both rails show the same folder.
