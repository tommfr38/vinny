# Profile and Server Plugins

Six plugins that are ported but had no hooks, started 2026-12-26 for Discord stable 2.0.102170. **Status: done on 2026-12-26, all six seen on screen.**

Goal: 59 of 70 plugins run, each as Vencord's, each on its own, Discord untouched when off.

| Part | Plugins | Note | New files in `crates/loader/src` |
|---|---|---|---|
| A | ShowConnections, NoProfileThemes | [[Profile Plugins - Popout]] | `connections.rs`, `profile_themes.rs` |
| B | MutualGroupDMs | [[Profile Plugins - Mutual Groups]] | `mutual_groups.rs` |
| C | MemberCount | [[Server Plugins - Member Count]] | `member_count.rs` |
| D | PermissionsViewer | [[Server Plugins - Permissions]] | `member_permissions.rs`, `permissions_dialog.rs` |
| E | ServerInfo | [[Server Plugins - Server Info]] | `server_info.rs`, `server_info_dialog.rs` |

Built by five agents, each in its own copy of the repo, then merged, reviewed, installed and tested on screen by the main session. The owner's 17 plugins and these six ran together, and each of the six alone.

## Seen on screen (2026-12-26)
- **ShowConnections:** the icon row on your own and others' small profiles, tooltips, copying a name, opening a link in the browser.
- **NoProfileThemes:** a themed friend's full profile plain, red again with the plugin off, at once; your own theme kept.
- **MutualGroupDMs:** the tab, its number, empty and with groups, a click opens the group. With six tabs the bar scrolls sideways.
- **MemberCount:** server tooltip, counts on the member list, their tooltips.
- **PermissionsViewer:** the line in all five menus, server, channel and user windows, 40 roles with icons, the shield, popout, sort, Role Details, Escape.
- **ServerInfo:** both menu lines, all four tabs, banner, description, icon and banner viewer, a person's profile and right-click menu, the owner of a server not opened before.
- **Off:** nothing of the six is left.

## Tested by the owner (said 2026-12-26)
The voice count, a themed person's small profile and the profile beside a DM, View Permissions on a channel with its own permissions, the light theme, a narrow window.

## Not seen
> Not seen by Claude. Seen by the owner (said 2026-12-27).

- MemberCount: a thread, options off, the second server list (BetterFolders).
- PermissionsViewer: the shield on large profiles, View As Role.
- ServerInfo: somebody blocked or ignored in a list.
- All: two Discord windows.

## Found on screen (2026-12-26)
- **Two hooks on one function** filled the stack: ViewIcons' `icon_clicks.rs` and `profile_themes.rs` both hook `+0xcb88fc`, and the second one's trampoline copied `ldr x16, #8`, which then read its own address. Opening any profile crashed Discord. Fixed for all in `reloc.rs`: the start of a function that Vinny has hooked goes on to that hook. Test: `two_hooks_on_one_function_both_run`.
- **A header line switched on before its parts were found** never came. `HeaderLine` has `ready` now, asked as the menu opens.
- **ServerInfo's right click on a person** crashed: `+0x725b600` wants the Workspace, not the window.
- **Members Discord doesn't know were never asked for:** the queue used first only checks known members again. Now `0xbc105c8`, and `0xbb7b380` for the owner ([[Server Plugins - Server Info]]). PermissionsViewer uses the same.
- **PermissionsViewer's popout** lay behind the profile (now a deferred box with one of Discord's own priority numbers), and sorting closed it: a changed setting restarted the plugin (now a live option).
- **NoProfileThemes** left a tint taken from the avatar: Discord tints everyone with Nitro (`+0x3e1` of the profile view).

## Left alone (found by the review)
- `inline.rs` `Hook::remove`: two hooks on one function must be removed newest first. Nothing removes hooks that way today.
- `inline.rs` doesn't refuse a function another program (Sunbird) has patched, except where the caller checks. Only matters with a second hooker loaded.
