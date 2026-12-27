# Pin DMs

Port of Vencord's PinDMs, started 2026-12-24. Discord stable 2.0.101989. **Works, seen on screen the same day.**

## What Vencord does [V] (source read 2026-12-24)
- **Categories** per account (`userBasedCategoryList[user id]`): id, name, colour, channels in order, collapsed. They sit between the fixed rows (Friends, Nitro, Shop, ...) and Discord's "Direct Messages" header. A pinned DM is shown in its category only.
- **Header:** Discord's own section header look, in the category's colour, 14 px, weight 500, cut off with an ellipsis, with a 16 px arrow after it (down when open, right when collapsed). A click collapses or opens it. A collapsed category still shows the selected DM. An empty category shows only its header, with one empty row.
- **Right click on the header:** Edit Category, Move Up, Move Down (each only when possible), separator, Delete Category (red).
- **Right click on a DM or group DM:** "Pin DMs" submenu, right before Close DM or at the start of the group with Leave Group. Not pinned: Add Category (brand colour), separator if there are categories, then each category by name. Pinned: Unpin DM (red), and with the custom order Move Up and Move Down when possible.
- **Popup "New Category" / "Edit Category":** Name (filled with "Pin Category N"), Color (20 swatches and a custom colour picker; default 10070709), and the button Create or Save, off while the name is empty. Enter saves.
- **Settings:** `pinOrder` "Which order should pinned DMs be displayed in?": Most recent message (default), or Custom (right click channels to reorder). `canCollapseDmSection` "Allow uncategorised DMs section to be collapsable" (off). `dmSectionCollapsed` (hidden): a click on Discord's "Direct Messages" header switches it.
- **All DMs pinned:** Discord's own header isn't shown.
- **Keys:** Alt+Up/Down and Alt+Shift+Up/Down go through the pins in the open categories first, then the rest.
- **Scrolling to a channel** takes the pins into account.
- A pinned DM that was closed isn't shown and stays pinned; it returns when the DM is opened again.

## How Vinny does it
- `crates/vinny/src/plugins/pin_dms.rs`: settings, categories and order, no Discord in it. `crates/loader/src/pin_dms.rs`: the hooks, headers and menus. `category_dialog.rs`: the popup ([[Pin DMs - Popup]]). `menus.rs`: the submenu and a menu of our own ([[Pin DMs - Menus]]).
- **List:** Discord's order function answers with Vinny's order, in which small numbers stand for headers and blank rows; the row function draws those ([[Pin DMs - List]]). Analytics still gets Discord's own order.
- **Account:** the window's own: Workspace+0xaf8 (its place model's id), then the client at +0xe0 of that model [V live]. The account drawn last is only the fallback.
- **Saved** in Vinny's own settings on this Mac. Nothing goes to Discord.

## Seen on screen (2026-12-24)
PinDMs alone:
- Submenu on a DM and a group DM; create, pin, unpin, delete; a second category; Move Up on a category and on a DM; Edit; a long name cut off with an ellipsis.
- Collapse and open; a collapsed category keeps the selected DM; an empty category has one blank row; the "Direct Messages" section collapses, and its own two buttons don't collapse it.
- Popup: swatch, dragging in the square and hue bar (also past the edge), hex code, Tab ring, Enter, Escape (picker first), a click beside it, an empty name.
- Alt+Up and Alt+Down follow the order on screen (seen between two pinned chats). Both pin orders. Scrolling to the end of the list.
- Settings page; the order changed there applies at once; off gives Discord's list and menu back at once, on brings the pins back; pins survive a restart.
- Switching to a second signed-in account and back: separate pins, header menu works on both. A closed pinned DM leaves no row and returns when reopened. Default dark theme and a custom one.

With the owner's 16 other plugins: create, open, collapse, a server and back, delete.

All DMs pinned, a muted group's menu, Alt+Shift+Up/Down, light theme, two windows: tested by the owner (said 2026-12-25).

## Not seen
> Not seen by Claude. Seen by the owner (said 2026-12-27).

- An input method in the popup; a zoomed app.
- Reset of the settings: unit tested only.

## Not as in Vencord
- A closed pinned DM takes no room; Vencord leaves a gap.
- With no DM open at all, the categories aren't shown.
- A header reacts when the mouse goes down, not when it is let go, and can't be reached with the keyboard.
- The header has no extra letter spacing (Vencord: 0.02em).
- "Add Category" is white: Phoenix draws its brand colour in menus so, as in its own "Invite to Server".
- The popup's differences: [[Pin DMs - Popup]].

## Learned
- "Leave Group"'s handler gets `(closure, &mut Workspace, window, &mut Context)`; the App is the first word of the Context.
- Phoenix keeps the Workspace of the other account in the same window. Look one up by window only after dropping older ones; gpui panics on an entity that is gone.
- "Reset" set one setting at a time, so a plugin restarted with what was left of the old ones. It is one reload now.
- Known and left: pinning in the same milliseconds in which a setting change restarts the plugin could be lost. The popup's state stays if its window is destroyed while it is open.
