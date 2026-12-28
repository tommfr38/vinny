# Better Folders

Port of Vencord's BetterFolders, done 2026-12-24. Discord stable 2.0.101989. Works on screen; what wasn't seen is listed below.

## Plan
A second copy of Discord's own server list view beside the first, as Vencord does with `GuildsBar`: the second shows only open folders and their servers, the first leaves out the servers of open folders. Menus, drag and drop, unread dots and voice badges then stay Discord's.

| Stream | Question | Note |
|---|---|---|
| Rail | how the view is made, how its rows are built and drawn, where "open" is kept | [[Better Folders - Rail]] |
| Layout | where the window puts the rail, how to add a column, fullscreen, resizing | [[Better Folders - Layout]] |
| Actions | opening and closing a folder from code, server selection, home button, logout | [[Better Folders - Actions]] |


## What Vencord does [V]
- `sidebar` (on, restart): the second sidebar, right of the server list, as wide as it, only while a folder with servers is open. Hidden in fullscreen calls. Keeps the server list part only: no home button, DMs, Add Server or Discover.
- `sidebarAnim` (on): width 0 to full and back, 200 ms.
- `keepIcons` (off, restart): on, an open folder in the first list looks closed (small icons). Off, it looks open but without its servers and without the height animation.
- `showFolderIcon` (Always; Never; When more than one folder is expanded; restart): folder icon and background in the second sidebar.
- `closeAllFolders` (off): going to a server in no folder closes all. DMs count too: they are in no folder.
- `closeAllHomeButton` (off, restart): a click on the home button closes all.
- `closeOthers` (off): opening a folder closes the others.
- `closeServerFolder` (off): going to a server closes its folder if it was open.
- `forceOpen` (off): going to a server opens its folder if it was closed. With both on, the open state is read once before: closed opens, open closes.
- These three act only when the server changes, not the channel.
- Logging out closes all folders.
- The channel list's resize handle is corrected by the second sidebar's width.
- The folder of pending join requests (id 1) is left alone.

## How Vinny does it
- `crates/vinny/src/plugins/better_folders.rs` and `Folders` in `core.rs`: the settings and the rules, without Discord.
- `server_folders.rs`: replaces Discord's "set a folder open" (`+0xbb33514`) for "close others", and looks at a new place (`+0x94a8a2c`), the home button (`+0x94a7b58`) and the end of a session (`+0xbc2dcd4`).
- `folder_sidebar.rs`: has Discord make a second rail (state and view) for each workspace, and puts it beside the first.
  - The first rail draws with an empty set of open folders, so its folders look closed; clicks see the real one.
  - The second makes its rows from a list of Vinny's: the open folders, or only their servers. Its other rows (home, DMs, buttons) are 0 high and drawn as nothing, by asking Discord for a row that doesn't exist.
  - Ten callers of the rail's width get the width of both.
  - Its height is the first rail's, which the window root takes from its parts (`+0x6f99a88`, x1 `+0x1b8`, px): it ends above the user panel. With 100 % the last server stayed under the panel (seen by the owner, fixed 2026-12-24).
- Folder rules run on the main queue after the click, not inside Discord's own update.

## Seen on screen (main account, test account)
Every setting on and off; switching the plugin off and on, and "Sidebar" off, while Discord runs; several open folders; closing a folder from either list; scrolling and the "NEW" bar in the second list; opening a server there, with marker and tooltip; the menu under a server's name; dragging the channel list's edge; the slide both ways; going back to a server with the back button (Force Open); an account switch there and back with the second list open; hiding and showing the window; alone, with the three other server list plugins, and with the owner's 15.

Right-click menus and drag and drop in the second list: tested by the owner (said 2026-12-25).

## Not seen
> Not seen by Claude. Seen by the owner (said 2026-12-27).

- A fullscreen video, calls, stages, and other zoom and density settings.
- A real logout (it would sign an account out). Since 2026-12-28 it also takes the client out of `gateway`'s account list, whether BetterFolders is on or not (unit test). Whether the hook's argument is the client there is only read in the code; if not, nothing closes.
- Keyboard focus: the second list's hidden rows may still take it. An unread DM may show in its "NEW" bar.

## Differences from Vencord
- Settings marked "restart" there apply at once.
- "The last server" is kept per window, and also while the three rules that use it are off. After switching one on, the next channel of the same server doesn't count as a change.
- "When more than one folder is expanded" counts folders that have servers; Vencord also counts empty ones.
- The user panel grows over both lists.
- With two main windows open the width of the last one drawn would count for both. Discord offers no second main window.

## Learned
- Discord starts on Friends, about 2 s before Vinny knows the account's client: rules for a server opened in that time are tried again for 20 s.
- "Close" on the window only hides it; the workspace lives on. An account switch makes a new one, and the old one's second rail is let go at once.
