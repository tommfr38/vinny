# Better Folders: the layout

Where a second server sidebar goes in Phoenix, what depends on the rail's width, and how to animate it. Read in the stable 2.0.101989 binary (offsets from vmaddr `0x100000000`), nothing was run or checked live. **[V]** = read in the code, **[G]** = guess. Plan: [[Better Folders]]. Drawing in general: [[Server List]].

## Short version

- Everything is flex, no grid. The rail is the first child of one row, "app-body-row"; everything else is the second child, which takes the rest. [V]
- Put the second sidebar there by hooking `+0x923a48c` and replacing the rail's `AnyElement` in its arguments by a box holding both. Notices, channel list, resize handle and page then move right by themselves. [V] for the structure, [G] until seen live.
- One function, `+0x94c178c`, is the only source of the rail's width (64/72/80). A few of its callers use it as "where the channel list starts": those need the second sidebar's width added. The rest must keep the original.
- Dragging the channel list's edge works with differences, so Vencord's resize fix is **not** needed. [V]
- Animate with `request_animation_frame` (`+0xa1d86ac`, Vinny calls it already) from inside the workspace's render.

## 1. Where the rail enters the window

Call chain [V]:

| Step | Offset | What |
|---|---|---|
| Workspace render | `+0x4f4da0c` | x8 out `AnyElement`, x0 workspace, x1 cx (first word: the App), x2 window. Gets the region views from `+0x7228a64`, fills the root's parts, calls the next one at `+0x4f4dfd8`. |
| Frame/window root | `+0x6f99a88` | x8 out, x0 workspace, x1 parts, x2 window, x3 cx. Only caller: the one above. |
| Rail view → element | call at `+0x6f9c180` to `+0xa715c70` | style: width = token · zoom, height in px, flex none |
| "app-body" box | from `+0x6f9f07c` (`frame_root.rs:616`) | relative, flex 1, min height 0, flex |
| AppBody | call at `+0x6f9f268` to `+0x923a48c` | its only caller; the result goes into "app-body" with `+0xa501210` at `+0x6f9f284` |
| The row itself | `+0x91c4db8` | called at `+0x923a848` |

`+0x7228a64` returns a pointer to the region views: `AnyView`s of 0x38 bytes. `+0x00` is the one drawn with the rail's width, `+0x38` the channel list, `+0x98` the user panel, `+0xd8` the title bar/chrome. The `AnyView` at `+0x00` is made by `+0x723fc1c`, which asks a factory registered on the App (`+0x6ee26b4`) for it. [V] That the factory's view is the guild rail itself: [G], strongly suggested by the width and the name "rail" its element gets.

`AnyView`: 4 words entity handle, `+0x20` render function, `+0x28`/`+0x30` type name pointer and length. [V]

### `+0x923a48c`, AppBody [V]

x8 = out `AnyElement` (0x20 bytes, copied by `+0x8fecf4c`), x0 = arguments by pointer (moved out of), x1 = window, x2 = App. Nothing on the stack.

| Offset in the arguments | What |
|---|---|
| `+0x00` | Vec of docked editors (developer tools and so on) |
| `+0x18` | "list": channel list, `AnyElement` |
| `+0x38` | "handle": resize handle, `Option<AnyElement>` |
| `+0x58` | "panel": user panel, `Option<AnyElement>` |
| `+0x78` | byte: 2 = none of list, handle, panel |
| **`+0x80`** | **"rail", `AnyElement`, always there: used without a check** |
| `+0xa0` | "page" |
| `+0xc0` | "notices", `Option<AnyElement>` |
| `+0xe0` | bool |

### The tree `+0x91c4db8` builds [V]

```
row "app-body-row"  (relative, flex, 100 % × 100 %)
├─ rail
├─ column A  (flex 1, min width 0)
│  ├─ notices?
│  └─ row B  (relative, flex 1, min height 0)
│     ├─ channel list?
│     ├─ resize handle?
│     ├─ panel wrapper?  (absolute, top 0, bottom 0, left −token·zoom, width 0)
│     └─ page
└─ docked editors…
```

This is Vencord's grid (`"guildsList betterFoldersSidebar notice notice"`, `"guildsList betterFoldersSidebar channelsList page"`) as soon as something stands between rail and A. The title bar is outside "app-body" and stays as it is, as in Vencord.

### When it is drawn

- Pages without a channel list (the byte at parts `+0x1bc`, from `+0x724de94`): list, handle and panel are dropped, **the rail stays** (`+0x6f9ed94`). [V] Which pages these are: [G].
- The root returns an empty element when the split's mode is `0xff` (`+0x6f9d31c`), and builds a plain "workspace" box without AppBody when it is 2 (`+0x6f9d6f0`, `frame_root.rs:283`). In both cases AppBody isn't called, so a hook there does nothing. [V] When that happens: [G] (loading, a page shown alone).
- Full-screen video: `+0x90f5d08(x0 window, x1 App) -> bool` (it looks for "video-fullscreen"). The root asks it at `+0x6f9d61c`, only for something else; the rail is **still built**. [V] The video then lies over everything [G]. Vencord hides its sidebar here (`isFullscreenInContext`), so ask the same function and add nothing.
- Popout windows have their own frame (`+0x87722b0`, "popout-title-bar") and never call AppBody. [V] The game overlay and the login/onboarding windows: no other caller of AppBody exists [V], so no rail through this path; how onboarding looks inside a workspace is [G].

## 2. Adding the second sidebar

**Hook `+0x923a48c`**, and before the original runs replace the 4 words at x0`+0x80`:

1. Read the rail's `AnyElement` (move it: from here the old slot must only be overwritten, never dropped).
2. `outer` = `ui::div()`: flex row, flex none, height 100 %.
3. `ui::add_element(&mut outer, rail)`.
4. `clip` = `ui::div()`: `width_kept(w)`, flex none, height 100 %, overflow.x hidden, relative. `w` is the animated width · zoom.
5. Into `clip` the second view's element, drawn at the **full** width, flex none. The icons keep their size and the clip uncovers them.
6. `ui::finish(outer)` → write its 4 words to x0`+0x80`.

If `w` is 0, change nothing.

Style writes `ui.rs` lacks (offsets as in its `Style`): overflow.x hidden = byte `0x270` = 2; height 100 % = word `0x1f0` = `1.0f32 bits << 32 | 2` (as `+0x9a47d78` writes it); flex none = words `0xf0` and `0xf8` = 1 (set, value 0), half `0x238` = −1 (as `+0xa6e8db4` writes it). [V]

Two ways to hook, both fit: `inline::install` with a function returning a 0x20-byte struct (the return goes through x8), or `inline::probe`, whose callback gets x0..x8 and can write through x0 before the original continues. `probe` is the simpler one. The first four instructions are plain `stp`s, so the function is hookable by reading `reloc.rs`; `points::hookable` was not run.

### An element from a view

`+0xa715c70` [V]: x8 = out `AnyElement` (0x20), x0 = `&AnyView` (0x38; cloned, the caller keeps its own), x1 = `*mut StyleRefinement` (0x280 bytes; moved in, don't drop it), w2 = bool.

- w2 = 0: gpui's `AnyView::cached(style)` (`+0xa9d5b78`), then boxed into the arena (`+0xaa69004`). The view draws again only when notified or when its bounds change.
- w2 = 1: a plain box with the style and the view uncached inside it (`+0xa6ff940`, `mana-foundation/src/cache.rs:44`): it is drawn every time. The root passes 1 when its own state asks for fresh views.

The style: start from `+0xaa3e1a4` (x8 out: an empty `StyleRefinement`), then width, height and flex none as above. This is exactly how the root turns rail, list and panel into elements.

The second view itself (which entity, who makes it) belongs to the rail note. One finding from here: `+0x723fc1c` (x8 out 0x88 bytes, x0 workspace, x1 an entity handle, x2 cx) builds the rail's host and calls the factory, returning the `AnyView` in the first 0x38 bytes. Its only caller is `+0x7228a64`, so calling it a second time is the obvious way to a second rail, but whether two hosts live side by side without harm is **[G]**. The same `AnyView` must not be drawn twice in one frame: two elements of one view would share element state and the view's cache [G].

## 3. What depends on the rail's width

`+0x94c178c` [V]: no arguments, returns s0 = 64, 72 or 80 by density, unscaled (callers multiply by the zoom). All of these call it directly.

The channel list's state ("SidebarResize", `+0x700b6b4(x0 workspace, x1 App)` → s0; from the window's state `+0x700b964(x0 window, x1 App)`) is the **total**: rail + list + 1, between 264 and 432. The list's width is always total − token − 1, so those callers must keep the original token. [V]

### Callers that need token + second sidebar

Told apart by the return address:

| Return address | Where | Without the correction |
|---|---|---|
| `+0x91c4f20` | left edge of the user panel's wrapper (`left = −token·zoom`, from row B) | the panel starts at the second sidebar instead of the window's edge |
| `+0x6f9c23c` | width of the panel's view in the root (list + token + 1) | the widened panel gets cut or squeezed |
| `+0x724517c` | the panel's own width (`token₁ + (total − token₂ − 1) + 1 − 2·inset`) | keeps its old width |
| `+0x7243b58` | room for the texts in the panel, same formula | names cut too early |
| `+0x6f9d804` | rail + list + other columns, handed to the side-panel code (`+0x6ee24e8`) | side panel thinks the page is wider [G] |
| `+0x3c3586c`, `+0x3c36a30` | page width = window − token − list − side panel | side panes too wide [G] |
| `+0x4367fe0`, `+0x43817c0` | the same for calls and stages | video area computed too wide [G] |
| `+0x9247648` | x of the menu under the server's name: `token + (list + 1 − 220) / 2`, in window coordinates | the menu opens too far left, by the sidebar's width |

In the panel code the **second** token call (`+0x7245194`, `+0x7243b70`) must keep the original: raising both changes nothing.

### Everything else

| What | Finding |
|---|---|
| Resize handle | Placed at `total − token − 4` (`+0x923a460`) inside row B, so it moves along. [V] Dragging: on press it stores the mouse's x and the width (`+0x6f4d3e0`), on move `x − start x + start width` (`+0x6f3ca7c`). Differences only: **nothing to correct**. [V] The sidebar must not change its width during a drag. |
| Title bar | One token call (`+0x52e2d08`) to size the first group above the rail. Keep. [V] |
| Inbox popout | Token only in total − token (`+0x18e663c`). Keep. [V] Where the popout stands: [G], not read. |
| Popout windows' title bar | `+0x8768f34`. Keep. [V] |
| Quests bar | Through the thunk `+0x7c10ff0`. `+0xb18ebc` uses `432 − token − 1`, the widest channel list, for its picture: keep. [V] `+0xaeb684` and `+0xaebd68` serve the same bar and were not followed: keep. [G] |
| Rounded corner and border of the content | Not read. They belong to the list or page, which move as a whole, so no fixed 72 px is expected. [G] |
| Tooltips and menus | [G] from the elements' real bounds. The server menu above is the one exception found. |
| Smallest window | `+0x875e7cc` has the constants 940 and 500. [V] that they are there, [G] that they are the minimum. The page gets 64 to 80 px less at that size; Vencord changes nothing here either. |

### The user panel

Without any correction the panel covers the second sidebar and the channel list, and leaves the rail's foot free (its place there stays empty). That isn't broken, but wrong looking. Two choices:

- **Widen it** (left −(token + second), width + second): needs the four panel addresses above, all together.
- Keep its width, at the window's edge: only `+0x91c4f20`. It then ends before the channel list does.

Vencord's CSS doesn't touch the panel at all. [V] What Discord web shows then is [G], since the panel's own CSS isn't in Vencord. Widening is the recommendation because it looks finished.

### One hook for all of them

Replace `+0x94c178c` by a naked shim that hands its return address (x30) to a Rust function: original value, plus the second sidebar's current width (unscaled) if the address is in the table. A `probe` can't do it: it restores the registers and doesn't expose x30 or s0. Discord's code never sees a changed value while the sidebar is closed. Its first instructions are `stp, mov, adrp, add`, which `reloc.rs` moves. Guard **every function holding a return address** by its hash, not only the token's.

## 4. Animation

- `+0xa1d86ac(x0 window, x1 App)` is gpui's `Window::request_animation_frame`: it takes the view being drawn now (`+0xaa0160c`, which panics outside a view's draw), and notifies it at the next frame (`+0x9deeb8c`). Vinny calls it already (`question.rs`, `settings_page.rs`). [V]
- Called inside `+0x6f99a88` or `+0x923a48c`, the current view is the workspace, whose render builds the whole tree. So one call per frame while moving is enough; no `with_animation` element is needed (it is generic code, one copy per use, nothing Vinny could call). [V] for the call, [G] that the workspace is the innermost view there.
- **Start:** outside a draw, notify the workspace's entity (`settings_page::notify_entity`), or `window_refresh::soon(app)`, which redraws every cached view and is heavier but certain. The entity id can be kept from `+0xaa0160c(x0 window) -> (w0, w1)` during the workspace's render.
- **One width per frame.** The root reads the token for the panel's view before it calls AppBody. So compute the width once at the start of the frame, in a `probe` on `+0x6f99a88` (x2 window, [x3] App), and let the token shim and the AppBody hook use that value. Computing it from the clock in each place gives different widths in one frame.
- **Cached views.** Rail, list and panel are cached with their bounds. Moving list and page right changes their bounds, so they draw again on each of the about 12 to 24 frames. [G] on the cost (a long chat is the case to watch). If it stutters: change the layout in one step, as Vencord does with its animation off.
- Vencord: 0 → width in 200 ms, or shown and hidden at once with the setting off. [V]

## 5. Hooks, smallest first

1. `probe` on `+0x923a48c`: put a plain coloured Vinny box 72 wide after the rail. This proves the place with no second view and no other change.
2. The second view in it, still without animation.
3. The token shim: first `+0x91c4f20` with the three panel widths, then `+0x9247648`, then the page widths.
4. `probe` on `+0x6f99a88` and the animation.
5. Hide it when `+0x90f5d08` says full screen.

### Code hashes (start, end, FNV-1a)

```
AppBody                    (0x923a48c, 0x923aa40, 0x244bc18af0926fd0)
app-body-row               (0x91c4db8, 0x91c526c, 0x73f92e13af5e976c)
rail width token           (0x94c178c, 0x94c17b8, 0x47665b3d5d7a4c74)
resize handle's left       (0x923a460, 0x923a48c, 0x6dfbd7cd2f013515)
server menu position       (0x9247628, 0x92476a4, 0x57f68a7bb64e1495)
user panel                 (0x7242598, 0x7247154, 0xed560ae8f8be9376)
frame root                 (0x6f99a88, 0x6fa203c, 0xb52ec517860be7b6)
workspace render           (0x4f4da0c, 0x4f4e20c, 0x4cfe2c8c8c218238)
region views               (0x7228a64, 0x722a470, 0xa665ded1fde8156b)
rail host and factory call (0x723fc1c, 0x72402fc, 0xf72f00440aca549c)
view into element          (0xa715c70, 0xa715d9c, 0xf37cb81a2f60583b)
empty StyleRefinement      (0xaa3e1a4, 0xaa3e2b0, 0xf5cff9d4da987832)
sidebar width (workspace)  (0x700b6b4, 0x700b758, 0x413b8e646f596404)
sidebar width (window)     (0x700b964, 0x700b9c0, 0x35727f8a6b2809a9)
resize: press              (0x6f4d3e0, 0x6f4d4f4, 0xfd509e2b042a29a2)
resize: move               (0x6f3ca7c, 0x6f3ccb4, 0x4aeb07c9359b447e)
page width                 (0x3c35834, 0x3c358a0, 0x31b3501f37102979)
page width, side panes     (0x3c369e0, 0x3c36b54, 0xc02a8f79e2348059)
call body                  (0x4367710, 0x436af2c, 0x5f9a28fd987fe1a8)
stage                      (0x4381048, 0x4383310, 0x00a237338ce32bdb)
request_animation_frame    (0xa1d86ac, 0xa1d8740, 0xa6a25f20b5009b19)
full-screen video?         (0x90f5d08, 0x90f5d64, 0xbec2863bcfa6ac93)
```

### To check live with lldb

1. Break on `+0x923a48c`: hit once per frame of the main window, x0`+0x80` four words with a first word that isn't 0. `bt`: `+0x6f9f26c`, `+0x4f4dfdc`.
2. At `+0x6f9c180`: `x/7gx $x0` is the rail's `AnyView`; the render function at `+0x20` and the name at `+0x28` say which type it is (settles the one [G] in part 1).
3. In the AppBody hook: `+0xaa0160c(window)` equals the workspace's id.
4. Log the distinct return addresses of `+0x94c178c` over a session (channel list, calls, side panel, server menu, quests bar): is one missing in the table?
5. Drag the channel list's edge with the sidebar open; the width must follow the mouse without a jump.
6. Go through: direct messages, a server, a page without channel list, settings, a call in full screen, the smallest window, zoom 80 % and 125 %, all three densities.

### What could crash or go wrong

- Building elements outside a draw: the arena aborts. Only inside the hooks above.
- Dropping the moved rail element, or leaving it in the arguments too: double use of one arena element.
- Leaving 0 in the rail's slot: AppBody uses it unchecked.
- `+0xaa0160c` and `+0xa1d86ac` outside a view's draw: a panic in Discord's code, which `catch_unwind` in Vinny doesn't stop. A `probe` callback must not unwind at all.
- Reading an entity that is being updated (the workspace during its own render) panics in gpui; take what is needed from x0..x3 instead.
- The return-address table after an update: a shifted function silently gets no correction. With the hashes checked it is off instead of wrong.
- Correcting only one of the panel's widths: panel and its view disagree, the panel is cut off.
