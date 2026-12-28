# BetterRoleContext

Stable 2.0.102170. [V] read in the binary, [G] a guess. Not seen on screen yet.

Code: `crates/loader/src/better_role_context.rs`, `crates/vinny/src/plugins/better_role_context.rs`.
- [V] A profile's role pill `+0x73cbc18` adds its right click (`+0x743c518`) only if the role's byte `+0x3b` is set; Vinny sets it. [G] That byte is Developer Mode.
- [V] The click reaches the popout `+0xc680e8` (message 4), which opens a menu with one item: `+0xe07014` (the role's id) through `+0xe24670` (x2 = the items' Vec). Vinny adds its items to that Vec.
- [V] "Edit Role" is `+0x4fb9c7c (x8 = item, &label, _, _, server, role)`, "Open in Server Settings" of a role mention's menu.
- [V] "View Role Members" is `+0x3c2dc54 (&mut Workspace, server, 1, role, &anchor, 3, window, cx, x, y)`, a role mention's popout.
- A member list header has no click: a box of Vinny's behind the title's text reaches 200 px back over it with a gpui right-click listener. [G] Its layout inside Discord's text box, and `MouseButton::Right` = 3.

Differences from Vencord: Developer Mode is not switched on (Vencord turns it on for good). The header's click area is the title's line, not the whole row. Copying shows no toast, as in Vencord.
