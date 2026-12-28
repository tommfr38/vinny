# BetterRoleContext

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/better_role_context.rs`, `crates/vinny/src/plugins/better_role_context.rs`.
- [V] A profile's role pill `+0x73cbc18` adds its right click (`+0x743c518`) only if the role's byte `+0x3b` is set; Vinny sets it. That byte is Developer Mode [V, on screen: with it on, Discord's own menu is there without Vinny].
- [V] The click reaches the popout `+0xc680e8` (message 4), which opens a menu with one item: `+0xe07014` (the role's id) through `+0xe24670` (x2 = the items' Vec). Vinny adds its items to that Vec.
- [V] "Edit Role" calls `+0x7021af4 (&mut Workspace, server, role, window, cx)`, what "Open in Server Settings" of a role mention's menu calls. Discord's own item for it (`+0x4fb9c7c`) can't be used in a profile's menu: its click gets the profile's view as the Workspace and crashes Discord (12-28). So both clicks run in an update of the window's Workspace (`question::with_root`), 100 ms later, when the menu is gone.
- [V] "View Role Members" is `+0x3c2dc54 (&mut Workspace, channel, 1, role, &anchor, 3, window, cx, x, y)`, a role mention's popout. x1 is a **channel** of the role's server, not the server: with a server nothing opens. Vinny gives it the server's first channel.
- A member list header has no click: in the title's box goes a covering layer (`panel.rs`), out of the layout, and in it a box 200 px wide with a gpui right-click listener. As a plain child the box lay under the title and moved it up. `MouseButton::Right` = 3 [V].

Differences from Vencord: Developer Mode is not switched on (Vencord turns it on for good). The header's click area is the title's line, not the whole row. Copying shows no toast, as in Vencord.

Seen on screen 2026-12-28: a header's menu and a role pill's with every item clicked but the header's "Copy Role ID"; off = as before. With Developer Mode off a role pill's menu has all its items. Not seen: a header's menu then, and its "Copy Role ID".
