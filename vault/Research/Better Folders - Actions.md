# Better Folders - Actions

> Written before the live tests of 2026-12-24. The finished plugin was seen on screen: what was, what wasn't and what differs is in [[Better Folders]].

Part of [[Better Folders]]. Discord stable 2.0.101989, offsets from vmaddr `0x100000000`. [V] read in code, [G] guess. **Nothing here has been seen live yet**: static reading only, no hook was run.

## In short
- Open folders are a list of folder ids per client (account), changed by two functions only: one sets one folder, one clears all. Both take just `&Client`, no gpui context.
- The rail keeps its own copy of that list. After a change from outside, clear one byte of the rail's model and redraw; no nested entity update is needed.
- Every change of place in a window goes through one function, which gets the new place and still has the old one.
- The home tile and signing out each have one function of their own.

## 1. Opening and closing a folder

| What | Function | Arguments |
|---|---|---|
| Read the open ids | `+0xbb33464` | `(x0 = &client, x8 = out Vec<u64> {cap, ptr, len})` |
| Set one folder | `+0xbb33514` | `(x0 = &client, x1 = folder id, w2 = open)`, no result |
| Toggle (calls Set) | `+0xbb33390` | `(x0 = &client, x1 = folder id, w2 = was open) -> w0 = !was` |
| Close all | `+0xbb333c8` | `(x0 = &client)`, no result |
| Rail re-reads the list | `+0x1b824d0` | `(x0 = RailModel, x1 = cx)` |
| Is it open, in the rail's copy | `+0x6033c10` | `(x0 = RailModel+0x8a8, x1 = &id) -> bool` |

- `&client` is the address of a cell holding the client's inner pointer. From a rail `cx`: `+0x1bec70c(cx)` gives the session, `+0x9567018` the `&client` in it. [V]
- Stored as JSON under the pref `guilds_bar.expanded_folders`, in the client's store and not the shared device prefs. [V] So per account and on disk; the write ends in the local store (`ops/store.rs`), and no request to settings sync was seen on the way. [V] That nothing else syncs it later: [G].
- Read sorts, removes doubles and drops ids of folders that no longer exist. It takes the account's cache lock, and so does Set. **Never call either while Vinny holds that lock** (`emoji_facts::Locked`). [V]
- The Vec from Read must be freed the way Discord does, `+0x498b0dc(&vec)`. [V]
- Nobody is notified by the client functions. Each caller refreshes its rail and notifies it by itself. [V]
- Set and Close all send Discord's "open folders" analytics (`+0xbb3398c`); Toggle adds an expand/collapse event (`+0xbb33714`). Calling Set avoids the second.

**The rail's copy** is a hash set at RailModel+0x8a8 (count at +0x8c0). [V] The row builder `+0x1b84210(model, _, cx)`, called on every render of the rail, re-reads the list when the byte at **model+0x729** is 0 and then sets it to 1; nothing else in the rail touches that byte. [V] So:

1. call Set or Close all;
2. note that rails are stale (a counter);
3. in the hook on the rail's render `+0x1b790dc` (x0 = model; `server_list.rs` has it already), before the original, write 0 to model+0x729 if that model hasn't seen the counter;
4. `window_refresh::soon(app)`.

This reaches both sidebars and every window. The other way is Discord's own: inside an update of the RailModel, `+0x1b824d0(model, cx)`, then notify `+0xa9e8e0c`. It panics if the model is already being updated, so it would have to be deferred.

## 2. Noticing a toggle (closeOthers)
All callers that write the list [V]:

| From | Function | Calls |
|---|---|---|
| Mouse click on a folder | `+0x1b6e868` (twin `+0x1b7283c`) | Toggle |
| Keyboard: activating the focused row (which keys: [G] Enter, Space) | `+0x1b7c5d0`, kind 8 | Toggle |
| Keyboard: open only if closed, close only if open ([G] Right and Left) | `+0x1b83484` | Set |
| Menu "Close All Folders" | `+0x1b6d43c` | Close all |

- **`+0xbb33514` is therefore the one place** for every single folder. The pref's descriptor is used by Read, Set and Close all only; the import from the Electron app writes the pref by name.
- Drag-hover: the rail's drag code (`+0x1b8a728`) neither writes the list nor calls these functions, and no other caller exists. Phoenix doesn't seem to open a folder on drag-hover. [V] for the callers, [G] for the behaviour.
- Every caller of Set and Toggle re-reads the list into the rail straight afterwards. [V] So closeOthers can close the others **inside the hook**, after the original, by calling the original again with `open = 0`. The clicked rail is then right without any refresh; other rails need the stale counter.
- Vencord's rule: after *any* toggle, also one that closes, if more than one folder is open, all but the toggled one close. forceOpen and closeServerFolder toggle too, so they trigger it as well. Calls through the trampoline don't reach the hook: run the rule there by hand.

## 3. The selected server changing
**`+0x94a8a2c(x0 = PlaceModel, x1 = &Place, x2 = cx) -> w0`** (`discord_desktop_shared::open_place`). It is the only function that commits a new place. [V]

How a change gets there [V]:
1. A click asks the PlaceModel to open something. Its byte +0x17e is set to 1 by the constructor and no other write to it was found in this code, so the openers only emit a request.
2. The workspace turns that into a route.
3. `+0x71ec77c`, then `+0x6fd05b4` (Workspace, cx), publishes the route: `+0x94a88f0`, a 12-byte tail call to the function above. Don't hook that one, it is too short.

Shortcuts, back/forward, quick switcher, links and notifications live in the workspace's `nav/` code and work on the same route. [V] that history and keyboard navigation use the route model; [G] that every one of them ends in a publish. Check each live.

| PlaceModel | |
|---|---|
| +0xe0 | the client's inner pointer; `model+0xe0` is a valid `&client`, Discord passes it as one |
| +0x118, 0x20 bytes | the current Place; tag 2 until the first one |

There is one PlaceModel per workspace (at workspace+0xaf8, one place creates it). [V]

| Place tag (+0x00) | Means | Server |
|---|---|---|
| 0 / 1 | a page (name ptr +0x10, len +0x18), without / with a server | - / +0x08 |
| 2 | nothing yet | - |
| 3 | friends | - |
| 4 | DM, channel at +0x08 | - |
| 5 | server without a channel | +0x08 |
| 6 | channel, id at +0x10 | +0x08 |
| 7, 8 | favorites; unknown. The publish never makes these | 7 gives `0x175` |

`+0x94ae6b0(x0 = &Place) -> (x0 = has a server, x1 = id)` is Discord's own reading of it. Treat `0x175` as no server.

- Keep the last server per PlaceModel in Vinny, starting at none, as Vencord's `lastGuildId`. Starting in a server then counts as a change (as in Vencord), starting in DMs doesn't.
- Pages without a server (Discover, Shop): in the web client they probably don't dispatch CHANNEL_SELECT, so leave the last server as it is. [G]
- The same place may be published again; the comparison covers it.
- The workspace and the PlaceModel are being updated during this call. Don't update entities here. The client functions are fine, they know nothing of gpui; Discord calls client functions that take the same lock from this module. [V] That no caller holds the cache lock at this moment: [G], check live.

## 4. Which folder a server is in
The account's cache holds the ordered list. With `emoji_facts::Locked` on the cache (`[*client + 0x7d8]`): pointer at `cache()+0x7c28`, length at `cache()+0x7c30`, 0x48 bytes each. [V]

| Entry | |
|---|---|
| +0x00 | 1 if it is a folder, 0 for a server outside any folder |
| +0x08 | folder id |
| +0x10 / +0x18 / +0x20 | server ids: capacity, pointer, length (u64 each) |
| +0x28 | name (String; -1 = none) |

Copy the ids out, release the lock, then call Set.

The rail has the same without a lock, for use in its own hooks: RailModel+0x398 (length +0x3a0), 0x48 bytes each. First word -1 = one server (pointer at +0x08); else a Vec of server pointers (server id at +0x108 of each), **folder id at +0x38**. [V]

**Pending joins** are not a folder of this list in Phoenix. That row (kind 9, `pending-folder`) has its own open flag at RailModel+0x72a and its own client call (`+0x1b75860`). Close all never touches it, so Vencord's exception for id 1 needs no code. [V] Read still lets an id 1 through, so skip 1 when closing others.

## 5. Home button
**`+0x94a7b58(x0 = PlaceModel, x1 = cx)`**: goes to the Nitro home or the last home tab. Its only callers are the two forms of one closure (`+0x1bc9c2c`, `+0x1bd68fc`) in the rail's callback "open home". [V] That only the `rail-home` tile uses it, by mouse and keyboard: [G].

In the hook: Close all with `x0+0xe0`, mark rails stale, `soon([x1])`, then the original. It also works when home is already open, which section 3 wouldn't see.

## 6. Logout
**`+0xbc2dcd4(x0 = &client, w1 = reason, x2 = &account, 0x30 bytes) -> (x0, x1) boxed future`** (`ops/session_end.rs`) builds the "end this session" task. Log Out (`nav/log_out.rs`), signing out from the account list and the client's own sign-out all come here with reason 0. [V] One path passes 1 at times, meaning unknown; `+0x6de9298`, in the login code, calls it too.

- Call Close all before the original: the store is still attached then. One later step is named "persist and detach store", so the change should be kept. [G]
- It may run off the UI thread. [G] Close all needs no gpui, but don't touch the rail here.
- `+0xbc4fed0` posts `/auth/logout` for a token. Removing another account uses it too, so it is the wrong hook.
- **Account switcher:** Phoenix keeps both accounts running and swaps the window's workspace ("switched accounts in place", `+0x722c6a4`). The switch code read doesn't call the session end. [V] So a switch is no logout.
- **Web client:** whether it dispatches LOGOUT on a switch is not confirmed. From memory it does, with a flag saying it is a switch; about 70% sure, no source found. Folders are per account in Phoenix, so closing only on a real logout is the sensible reading.

## 7. Recommended hooks, safest first
1. **Set `+0xbb33514`**, around: closeOthers. Small, no gpui, the rail refreshes itself.
2. **Home `+0x94a7b58`**, before: closeAllHomeButton.
3. **Place `+0x94a8a2c`**, after: closeAllFolders, closeServerFolder, forceOpen. Read x1 before the original. Look up the folder, read "was open" once, then act.
4. **Session end `+0xbc2dcd4`**, before: logout.
5. The stale mark in the rail's render hook, which 2 and 3 need.

The first four instructions of 1 to 4 are stack and register moves only, so they should be movable; `points::hookable` has not been run on them. With the plugin off, install nothing or only pass through.

### Guards (start, end, FNV)
```
READ_OPEN    (0xbb33464, 0xbb33514, 0x076e72e46d6d2367)
SET          (0xbb33514, 0xbb33714, 0x374e7b56b30ade52)
TOGGLE       (0xbb33390, 0xbb333c8, 0x340c0a64e93fcef9)
CLOSE_ALL    (0xbb333c8, 0xbb33464, 0xb1ce785d1b6d3802)
FREE_IDS     (0x498b0dc, 0x498b0e8, 0x11a7d77019a5012b)
FILTER_IDS   (0xb7ebc94, 0xb7ec088, 0x36e5049657d8af00)
RAIL_REREAD  (0x1b824d0, 0x1b825c0, 0x82b7ea2aae3dbafc)
RAIL_IS_OPEN (0x6033c10, 0x6033ce4, 0xd2621129815db59c)
RAIL_ROWS    (0x1b84210, 0x1b88c5c, 0xc97be580bfbc61e2)
CLICK        (0x1b6e868, 0x1b6e8d0, 0x844546b57b1d3c38)
CLICK_TWIN   (0x1b7283c, 0x1b728a4, 0x86ebd902b70a48f0)
ACTIVATE     (0x1b7c5d0, 0x1b7c694, 0x3e46ce89480ec23b)
KEYBOARD     (0x1b83484, 0x1b84210, 0xc4c3b8055f6d4308)
MENU_CLOSE   (0x1b6d43c, 0x1b6d554, 0x7bb8159bdc3a9cae)
ROW_SESSION  (0x1bec70c, 0x1bec798, 0x9c085e4b05676b8a)
CLIENT_REF   (0x9567018, 0x9567020, 0x71e0d9b63650a972)
PLACE        (0x94a8a2c, 0x94a8d08, 0x8186dccadee1b377)
PLACE_SERVER (0x94ae6b0, 0x94ae71c, 0x3d981baf1e4bbd82)
PLACE_NEW    (0x94a88fc, 0x94a89d4, 0xc346569d51394408)
PUBLISH      (0x6fd05b4, 0x6fd07f0, 0x29a5e921b1fec01f)
HOME         (0x94a7b58, 0x94a7bc8, 0xa7d034757647a13a)
SESSION_END  (0xbc2dcd4, 0xbc2dd6c, 0xcf04b80036234fe0)
```
PLACE_NEW guards the PlaceModel's layout. For the list in section 4 also guard FILTER_IDS (it reads the same fields), with `LOCK` and `UNLOCK` from `emoji_facts.rs`.

### Check live with lldb
Counts and tags only, no names.
1. Break on SET and CLOSE_ALL: click a folder, use the keyboard, "Close All Folders", drag a server over a closed folder for a few seconds. w2 is the new state; the last should not hit.
2. Break on PLACE, read `[x1]` and `[x1+8]`: server click, channel in the same server, DM, home, back/forward, server shortcut, quick switcher, message link to another server, notification, start-up. One hit with the right server each time?
3. At PLACE and HOME: is the cache lock free? Call READ_OPEN there; a hang means it is held. Then the work has to go through `send_wait::on_main`, with the client looked up again.
4. Break on HOME: home tile by mouse and keyboard, also when home is open already; and the shortcuts that lead home.
5. After CLOSE_ALL and clearing model+0x729: does `soon` redraw the rail with closed folders, in both sidebars?
6. SESSION_END with the test account: once on Log Out, not on an account switch, not on quitting. Which thread, and are the folders closed after signing in again?

### What could crash or hang
- Read, Set or Close all while the cache lock is held: a hang or Discord's own panic.
- Updating the RailModel or PlaceModel from inside these hooks: gpui panics on a nested update. The stale byte avoids it.
- Keeping a RailModel, PlaceModel or `&client` pointer for later: it may be gone after a closed window or a logout. Use them only during the call they came with.
- Not freeing the Vec from Read leaks; freeing it with Rust's allocator may crash.
- Writing model+0x729 from another thread, or on a build whose RAIL_ROWS guard doesn't match.
