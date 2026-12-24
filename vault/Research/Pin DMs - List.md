# Pin DMs - List

> Written before the live tests of 2026-12-24. What was seen on screen, and what wasn't: [[Pin DMs]].

Agent notes for [[Pin DMs]], 2026-12-24. Discord stable 2.0.101989, offsets from vmaddr `0x100000000`. Read from the frozen binary only; **nothing was run**. [V] read in the code, [G] guess.

## In short
- One function hands out the DM order: `+0x6fd1b90`. Nobody else reads it in this list or its keys. Put pseudo-ids (small numbers no channel can have) in what it returns and every index in the list stays right by itself: row count, keys, heights, scrolling, the cache of row views.
- One function draws row N and gives back a gpui element: `+0xfad050`. A pseudo-id row is drawn by Vinny there.
- The list only syncs its rows when Discord thinks something changed. `+0xfd022c` runs on every window draw and has a "sync everything" flag Vinny can turn on. So `window_refresh::soon` alone isn't enough; with that hook it is.
- Four hooks, all `inline::install`, no stack arguments. No `around` needed.

## A. The order
- [V] `+0x6fd1b90 (x0 workspace, x1 App) -> (x0 *const u64, x1 len)`: the channel ids, in the order shown. It reads the selector model `DmListOrder` (entity id at workspace `+0xbd8`), refreshes it if stale (`+0xe2388d0`, when `[model+0x30] != 7`), then returns the slice inside the model's `Arc` (`[[model+0x268]+0x10]`, pointer `+0x18`, length `+0x20`). No value: `(8, 0)`. The slice is borrowed.
- [V] Of all code that names this model's type, it is the only one reading it for the screen; the others make and update it (`+0x4f42aa0`, `+0x506fcc0`, `+0x508a9d4`).
- [V] Its nine calls:

| Call | In | For |
|---|---|---|
| `+0xfac428` | `+0xfac1d8` sync | one key per row |
| `+0xfac460` | same | which row views to keep (visible rows and 20 around them) |
| `+0xfac5e0` | same | **the analytics event `dm_list_viewed`: the ids are copied into it.** Once per visit of the page |
| `+0xfacdc8` | `+0xfacd38` | row index to channel id |
| `+0xface5c`, `+0xfacee0`, `+0xfacf2c` | `+0xfacdfc` | scroll to the selected DM |
| `+0xfad14c` | `+0xfad050` | is the list empty? |
| `+0x6fd45f0` | `+0x6fd41cc` | Alt+Up/Down |

- [V] `+0x6fcaac0` and `+0x6fb1ff8` are the server rail (`RailRows`, workspace `+0xdf8`), not this list. `+0x1ea7ccc` is the friends sidebar. Alt+Shift+Up/Down (unread) uses another source, `+0xe16e450`: see [[Pin DMs - Menus]].
- [G] The quick switcher has its own source; nothing in it calls this function.

## B. Drawing
- [V] The list is mana-gpui's keyed list with variable heights (`virtual_list`), named `dm-list`. Rows are drawn on demand: `+0xfc8324 -> +0xf8a4c4 -> +0xfc2ef4 -> +0xfad050`. `+0xf8a4c4` puts each row in a box with 8 px of right padding (`+0x7ed18d0`), Vinny's rows too.
- [V] `+0xfad050 (x8 out AnyElement (32 bytes), x0 workspace, x1 panel, x2 index, x3 &Sections, x4 window, x5 &cx)`, `[x5]` = App. No stack arguments. Every return is a **gpui AnyElement**, no leyline node.
- [V] `Sections` (0x20 bytes): Vec of 8-byte entries (cap, ptr `+0x8`, len `+0x10`), u8 `+0x18` = there is a Message Requests row. **`first` = len + that byte + 1** is the index of the first DM; `first - 1` is the "Direct Messages" header.

| Index | Drawn as |
|---|---|
| `< first - 1` | fixed row, wrapped as `dm-top-item` (`+0xfc6400`) |
| `first - 1` | Discord's header, not wrapped |
| `first`, no ids at all | the "no DMs" picture (`+0xfcf614`, key `dm-empty`, 444 px) |
| `first ..` | the DM `ids[index - first]` (`+0xfacd38 (x0 workspace, x1 panel, x2 index, x3 App) -> (x0 some, x1 id)`, which takes `first` from the page state) |
| after the last | 16 px spacer |

- [V] Fixed rows and header are drawn together by `+0xfaa97c (x8 out Vec<AnyElement>, x0 workspace, x1 panel, x2 &Sections, x3 window, x4 &cx)` and kept in the page state (`+0x50` cap, `+0x58` ptr, `+0x60` len, 32 bytes each, first word 0 = taken). Row N takes its element out; if it is already taken all of them are drawn again. Elements nobody took are dropped at the next sync pass (`+0xfc2a90`).
- [V] Discord's header: a 1 px divider (12 above, 12 below, 8 from the left), then a box 24 px high with 4 at the bottom, left padding 12, 16 or 20 by density: the localized `DIRECT_MESSAGES` label, the "more" button (`dm-header-more`) and the create-message button (a view of its own), 4 px apart, both on the right. Together **49 px**. Label colour: theme `+0x1fc`, hovered `+0x6b4`. All times the UI scale (`+0xa729540(n) -> f32`).
- [V] A DM row is a view of its own (`DmRowView`), one per channel, made on first use by `+0xf96ff4` and kept in the page state's map (`+0xc8`, by channel id). Render: `+0xfaa2d0 (x8 out, x0 view, x1 window, x2 &cx)`, then `+0xfa0e84 (x8 out, x0 view, x1 &facts, x2 window, x3 &cx)`. Moving a DM in the order doesn't touch its view. Where the row reads "selected" from wasn't followed; Vinny doesn't need it.

## C. Sync, heights, scrolling
- [V] The page state is a boxed `dyn` at panel `+0x4f8` (data) / `+0x500` (table); null until the page is first shown. `+0xf8879c(&slot)` makes it.

| State | |
|---|---|
| `+0x20`, `+0x28` | selection last scrolled to (kind, id) |
| `+0x30` | the keyed list |
| `+0x50..+0x68` | drawn fixed rows and header |
| `+0x68..+0x88` | Sections |
| `+0x88..+0xa8` | scroll place at the last sync |
| `+0xc8` | row views by channel id |
| `+0xf8` | keyboard focus of the rows |
| `+0x140` | `first` |
| `+0x148` | `dm_list_viewed` was sent |

- [V] **What starts a sync.** `+0x724ac1c` registers a closure in the window's list at `+0x2d68`. gpui's window draw (`+0xaa0db40`, read at `+0xaa0dc60`) runs that list first, before anything is drawn, every time. The closure (`+0x71c2c10`) ends in `+0x71b2098`, which calls the page's hook through a table (`+0x19d4a0f0`, entry `+0x28`):
  `+0xfd022c (x0 workspace, x1 panel, x2 &Option<server>, w3 shown, w4 all, x5 window, x6 &cx)`.
  - `w4` = 1 only when the sidebar's region entity was notified since the last pass (`+0x71e6414` sets a flag) or was made new.
  - Home page (`w3` and `[x2] == 0`): with `w4` it calls `+0xfac1d8`; without, only if the list was scrolled, and then only the row views and focus are tidied: **no new rows**.
  - `w3 == 0` or a server open, with `w4`: the page's views and state are cleared.
- [V] `+0xfac1d8 (x0 workspace, x1 panel, w2 all, x3 window, x4 &cx)`: makes a key per row (fixed rows and header: hash of `dm-top`, index and `first`; a DM: hash of `dm` and its id), a rough height for each, and hands both to the keyed list (`+0x94b494c`), which splices only what changed. Then scrolls to the selected DM.
- [V] Rough heights (px, before scale): header 49, fixed rows 40, first row 8 more, DM row its density's height + 2, spacer 16. The real height is measured when a row is drawn and kept by key.
- **Rule: a key must always have the same height.** Then the list never has to forget one (`+0x9edb7b4`, as `server_list.rs` does). That matters at index `first - 1`, whose key is the same whether Discord's header or a category is drawn there: both must be 49 px.
- [V] Scroll to the selected DM (`+0xfacdfc`): only when the selection changed; looks the id up in the slice and goes to `(first + place) * 44` px. Pseudo-rows are counted, as they are in the slice. Off by a few px per header; Discord's own fixed rows are already counted as 44 though they are 40.
- [V] Keyboard focus in the list: `+0xfa9b08 (x8 out Vec, x0 &iterator)` gives (key, index) pairs of 16 bytes, without the header, the empty row and the spacer. Pseudo-rows would be in it and a focus on them would show nowhere, so they must be taken out.
- [V] Rows carry no "N of M" for screen readers; nothing to correct.

## D. Clicks
- [V] Vinny's own header is a `ui::div`: `ui::on_press` for the click. It answers to **every** mouse button: the listener has to look at the button (`message_click.rs` has the event's layout, left = 2) and open the menu on a right click ([[Pin DMs - Menus]]).
- Discord's header: put its element in a box (`ui::add_element`) with an absolute, empty box over the lower 24 px, from the left edge to about 64 px before the right one, and `on_press` on that. The label then takes the click and the two buttons keep theirs. Don't use `ui::block_mouse` on it: the label's hover colour and the "more" button depend on the mouse reaching Discord's header. [G] 64 px clears both buttons; check on screen.
- [G] Listening on the whole header instead would also fire for the buttons if they don't stop the press.

## E. The selected DM
- [V] `+0x6fcb07c (x8 out place 0x118, x0 workspace, x1 &cx)`, then `+0xfcf018 (x0 &place, moved) -> (x0 kind, x1 id)`. Kind 7 = a DM or group, 1 to 6 = fixed pages, -1 = other. `+0xfcf018` drops the place, so don't drop it again. Never call the first without the second.

## F. Hooks
All four: `inline::install`. Their first 16 bytes hold no address (`sub sp` / `stp` / `add x29` only) [V]. None reads arguments from the stack [V]. `extern "C-unwind"`, no Rust borrow held while Discord's code runs.

| Range | FNV | Does |
|---|---|---|
| `0xfd022c..0xfd05ec` | `0xfdfba9c9728bbf6e` | before the original, on the home page only: compares Vinny's revision and the selected DM with the last sync's, and passes `w4` = 1 if either changed. Marks "in the DM list" while it runs. Keeps `[x6]` (App) for `window_refresh::soon` |
| `0x6fd1b90..0x6fd1c64` | `0xfd13d0b1ee66aa4f` | always calls the original (it refreshes the model). Then returns Vinny's rows, Vinny's key order, or the original, see below |
| `0xfad050..0xfad774` | `0x1dd5a1f866ec3c69` | draws Vinny's rows. Marks "in the DM list" too |
| `0xfa9b08..0xfa9c28` | `0x62c1563bae32d2ec` | after the original: removes the pairs of pseudo-rows from the Vec in place (plain numbers; only make the length smaller) |

Called or relied on, check but don't hook:

| Range | FNV | |
|---|---|---|
| `0xfac1d8..0xfacbe0` | `0xa9833f2b7a4c5147` | sync |
| `0xfaa97c..0xfac1d8` | `0xd3f000206180384e` | fixed rows and header |
| `0xfacd38..0xfacdfc` | `0xfbdec657f6becba1` | index to id |
| `0xfacdfc..0xfacfc8` | `0x383949f414f1eb23` | scroll to selected |
| `0xf8879c..0xf88be4` | `0xec3d8cc47b86eb3e` | page state |
| `0xfaa85c..0xfaa904` | `0x0dd21e162c0020a3` | Sections |
| `0x6fcb07c..0x6fcb0f4` | `0x1222cd0d23f797b0` | place |
| `0xfcf018..0xfcf21c` | `0x17b76024179df0ae` | place to kind and id |
| `0x6fd41cc..0x6fd4b44` | `0x156f171ed780a188` | Alt+Up/Down |
| `0x71b2098..0x71b2514` | `0xb43d02a35724cd51` | the pass |
| `0xaa0db40..0xaa1305c` | `0x796221cf7f476244` | the window draw that runs it (already a guard of `window_refresh.rs`) |
| `0x71125e4..0x71128dc`, `0x71123e8..0x71125e4` | `0x98dde0e2b6ec4533`, `0x6d5cf88dc4fb1085` | the two callers of `+0xfd022c` |
| `0xfc2ef4..0xfc30f4` | `0xbd08b8d88d64671f` | only caller of `+0xfad050` |
| `0x94b494c..0x94b4c60` | `0xf698cabde04b002f` | keyed list sync |

### The rows
`D` = Discord's ids, unpinned = `D` without pinned ones. A pinned DM not in `D` (closed) isn't shown.

1. **Index `first - 1` draws the first category's header.** No row with no height is needed.
2. The slice holds: the first category's DMs, then per further category a pseudo-id for its header and its DMs, then a pseudo-id for Discord's header, then the unpinned DMs.
3. Collapsed category: only the selected DM, if it is in there. Empty category: one pseudo-row, blank, as high as a DM row (Vencord has one too).
4. Every DM pinned: leave out the pseudo-id of Discord's header. Uncategorised section collapsed: leave out its DMs. (Vencord hides the selected one there as well.)
5. **Never return an empty slice when `D` isn't empty**, or Discord shows its "no DMs" picture. Use one blank pseudo-row, 1 px.
6. `D` empty, or no categories and nothing collapsed: return the original, untouched.

Drawing in the `+0xfad050` hook: index `first - 1` with categories: first header, **49 px** like Discord's (with its divider). A pseudo-id: header, blank, or for Discord's header call the original with index `first - 1` and wrap the result for the click. Anything else: the original with the same arguments.

Pseudo-ids: below `1 << 22`, which no snowflake is. A fixed one per meaning and category, so that a key always means the same height.

### What `+0x6fd1b90` returns
- In the DM list: Vinny's rows, from a buffer kept per workspace. Build it at the first call of a sync pass that has `w4` = 1, and not again until the next one: Discord holds the pointer between calls and the drawing must match the sync.
- **The analytics call must get Discord's own slice**, or pseudo-ids and the pinned order go out to Discord. It can be told apart exactly: state `+0x148` is 0 when the pass begins and Discord sets it to 1 right before that call (`+0xfac5d4`, call at `+0xfac5e0`). So: 0 at the start (or no state yet), 1 now, not used yet in this pass = this call.
- Outside the DM list (only the keys): open categories' DMs, then the unpinned, no pseudo-ids, in a second buffer. The caller copies it at once (`+0x713838c`).

### Switching on or off
Leave the hooks in; count the revision up and call `window_refresh::soon(app)`. The next draw passes `w4` = 1, the slice is Discord's again, the rows are spliced back. Same for every change of pins, names, colours or collapsing. Without the revision check the new rows would only come with the next message or page change, and until then drawing would not match the sync.

### Risks
| Risk | What to do |
|---|---|
| The buffer changes or is freed while Discord reads it: crash | only rebuild in a `w4` pass; main thread only |
| Drawing disagrees with the last sync: rows shifted, a blank row at the end | draw from the synced rows, never from the live settings |
| Same id twice (two categories, damaged settings): two rows with one key and one view | drop repeats while building |
| Pseudo-id reaches Discord's code as a channel: a `DmRowView` for a channel that isn't there | the hook must catch every pseudo-id before the original; unknown pseudo-id = blank row |
| An element of `+0xfad050` not used: leak, or drop after its arena is gone | return it or `add_element` it, exactly once; never drop it |
| Discord's header asked for twice in one draw: all fixed rows are drawn again | ask once per draw; it is only slow, not wrong [V] |
| `+0xfcf018` skipped after `+0x6fcb07c`: leaks a reference | always both |
| Inside `+0xfad050` the panel is taken out of its entity | don't read or update the panel or the workspace through the App there; Discord's `+0xed7d060` panics |
| A panic in Vinny's code | catch it inside the hook and call the original; no `catch_unwind` around Discord's code |
| "In the DM list" stays set after a panic | set and clear it with a guard that restores the old value on drop |
| Two windows or accounts | buffers and revisions by workspace pointer (x0) |

## To confirm live
1. `+0xfd022c`: is hit on every draw while DMs are shown; `w4` mostly 0; `w3` = 1 and `[x2]` = 0 on the home page.
2. The same after `window_refresh::soon` with nothing changed: hit with `w4` = 0. The code says so; the design depends on it, so look once.
3. With `w4` set to 1 by hand at that breakpoint: `+0xfac1d8` is hit with `w2` = 1.
4. `+0x6fd1b90` on return (`+0x6fd1c3c`): `x1` = the number of DMs shown, `x0` points at their ids in order.
5. `+0xfad050`: `x2` runs over the visible rows; `[x3+0x10] + byte[x3+0x18] + 1` = index of the first DM.
6. Once after opening the DM page, `+0xfac5e0` is hit, and state `+0x148` (`[x22+0x4f8]+0x148`) is 1 there and 0 at the start of that `+0xfac1d8`.
7. Selecting another DM: does `+0xfd022c` get `w4` = 1 by itself? (Vinny's own check covers it either way.)
8. On screen: Discord's header is 49 px at the default size; how far its buttons reach from the right edge; that a press on them doesn't collapse the section.
9. On screen: the 1 px blank row and scrolling to a DM far down with several categories.

Not looked at: where a DM row reads "selected" from, dragging, the width of the header's buttons, the quick switcher's own source.
