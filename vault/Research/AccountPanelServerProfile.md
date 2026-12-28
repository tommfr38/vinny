# AccountPanelServerProfile

Stable 2.0.102170. `crates/loader/src/account_panel.rs`, `crates/vinny/src/plugins/account_panel_server_profile.rs`.

## The panel
- [V] `UserPanelView::update` is `+0x72ae2d0 (view, &msg, window, cx)`, called from `+0x71b4ab0` (with a window) and `+0x72ab060` (without). Kinds from 16 on are jumped by the table at `+0x13535b12`.
- [V] Kind 24 opens or closes the account popout; `view+0x3e0` not 0 means open; opening reaches `AccountPopoutView::new` (`+0x73feeac`).
- [V] Kind 25 stores a bool at `view+0x540`, which the panel's draw (`+0x72abfec`) reads.
- [L] That bool is the hover of the WHOLE panel: used as the right click's test, the menu also opened on mute and the gear. Not used any more.
- [V] The draw's helper `+0x72b0ecc` builds the avatar and name box and gives it the id `user-panel-account-trigger` through `+0x72b8d2c (node, ptr, len) -> node`, which has one other caller, with another id.

## What Vinny does
- A hook on the update: a prioritized left click (kind 24, popout closed, a server on screen) opens the server profile instead.
- A hook on `+0x72b8d2c`: the box with that id gets a layer of Vinny's over it, with a mouse-down listener (`press.rs`, the technique of BetterRoleContext). A right press there with a server on screen opens Vinny's menu (`menus::open_at`).
- [G] That the layer covers exactly the box: not seen. If it has no size, a right click does nothing.
- A local NSEvent monitor only notes where a right press was; "View Account Profile" posts a left click there and lets that one through, so the popout is Discord's own.
- [L] Seen with the first version: the menu, the checkbox, the server profile, the prioritized left click and "View Account Profile" work.
- The checkbox's tick isn't redrawn while the menu stays open (right when reopened). No other Vinny menu has a `Line::Check`, so left so.

## Differences from Vencord
- With no server on screen there is no menu at all (Vencord shows it with the item greyed out).
- The server profile opens as a popout at the mouse.

## To check on screen (in a server)
1. Right click the avatar or name: Vinny's menu. Right click mute, deafen, the gear: nothing of Vinny's. Again with the sidebar made wider.
2. The left click on the avatar and name still does what it did.

Seen on screen: the first version only (see [L]).
