# AccountPanelServerProfile

Stable 2.0.102170. `crates/loader/src/account_panel.rs`, `crates/vinny/src/plugins/account_panel_server_profile.rs`.

## The panel
- [V] `UserPanelView::update` is `+0x72ae2d0 (view, &msg, window, cx)`, called from `+0x71b4ab0` (with a window) and `+0x72ab060` (without). Kinds from 16 on are jumped by the table at `+0x13535b12`.
- [V] Kind 24 opens or closes the account popout; `view+0x3e0` not 0 means open; opening reaches `AccountPopoutView::new` (`+0x73feeac`).
- [V] Kind 25 stores a bool at `view+0x540`, which the panel's draw (`+0x72abfec`) reads.
- [L] That bool is "the mouse is on the avatar and name" (where Discord swaps the status for the username). Not seen.

## What Vinny does
- One hook, on the update. A prioritized left click (kind 24, popout closed, a server on screen) opens the server profile instead.
- A local NSEvent monitor takes a right press while `view+0x540` is 1 and a server is on screen, and opens Vinny's menu (`menus::open_at`).
- "View Account Profile" posts a left click where the right press was, and lets that one through, so the popout is Discord's own.
- [L] The server is `+0x6f96aa4 (workspace, app)`, the session `+0x7069110` of the Workspace's Context, the popout `+0x2855298`, as ShowHiddenChannels and WhoReacted use them.
- [G] The checkbox is an `Entry` made checkable; that the menu draws its box is not seen.

## Differences from Vencord
- With no server on screen there is no menu at all (Vencord shows it with the item greyed out).
- The server profile opens as a popout at the mouse.

## To check on screen (in a server)
1. Right click the avatar or name: menu with "View Server Profile" and the checkbox. Right click mute, deafen, the gear: Discord's own.
2. The item opens your server profile. Tick the box: the left click opens the server profile, and the menu says "View Account Profile", which opens the account popout.
3. In DMs: both clicks are Discord's.

Seen on screen: not yet.
