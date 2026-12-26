# Server Plugins - Permissions (PermissionsViewer)

Vencord's `permissionsViewer` for Discord Phoenix stable 2.0.102170. Offsets from vmaddr 0x100000000.
[V] = read in the binary, [G] = a guess. **Status (2026-12-26): works, seen on screen: menu lines, server, channel and user windows, shield, popout, sort, Role Details, Escape.**

## Decided
- `crates/loader/src/permissions.rs` already exists (the macOS microphone/screen consent), so the data and menu lines go in `member_permissions.rs`; window and popout in `permissions_dialog.rs`.
- Data: `raw_data::read(&Of::Guild / Of::Channel / Of::User, account)` on a thread of Vinny's own gives Discord's JSON: roles with permissions, position, colour; owner; overwrites. Members: `name_facts.rs` `MEMBER (0xca4d360, 0xca4d454, 0x93d8ffd42b3660a7)` `(cache, server, user) -> member or 0`, nick at +0x50. The member's role list: see Found.
- Vencord today hides permissions that are neither allowed nor denied ("default" rows return null). Follow it.
- "View As Role" shows in Vencord only with the undeclared setting `unsafeViewAsRole`.
- The window covers the Workspace, whose menus would be drawn under it [G]: the window draws its own small menu.

## Found
- Menus already hooked in `menus.rs`: user `0xf26454`, channel `0x2cc7f7c`, server `0x2cbf074`, the server header's dropdown rows `0x5709e20` (rows, not menu items).
- Texts [V: strings]: the server-wide permission list (key, English title, key, English description, in Discord's role settings order) lies at file offset 0x16193b.. to 0x161967.., from `ROLE_PERMISSIONS_VIEW_CHANNEL` to `ADMINISTRATOR`. `typing_list::discords_text(key)` gives a key's text in Discord's language.
- Permission bit names in bit order: file offset 0x15dda5.. (`CREATE_INSTANT_INVITE` ... `MANAGE_OFFICIAL_MESSAGES`).
- View as role exists in Phoenix [V: strings]: `crates/client/src/ops/impersonate.rs`, Roles settings ids `view-as-role`, `role-view-as`.
- Permission list [V]: 0x48-byte entries from `0x1a81bb00` (title key, English title, description key, bit number at +0x30, English description at +0x38; each text is pointer and length), sections of (key, title, flag, entries, count) from `0x1a81ca30`. 53 different bits.
- A member's roles [V]: pointer +0x38, count +0x40 (`MY_ROLES 0xc6d4d38` does the same lookup as `MEMBER 0xca4d360` and returns those two).
- User menu in a server [V]: ids come from `(0x73a3708, 0x73a3aa4, 0xb48bac702dcca50c)`, called by `(0xf23ec8, 0xf26150, 0x547bfed061fbfff3)`; the roles item's id is `roles`.
- Channel menu: Mute has no id [V]. `(0x2c7a5d0, 0x2c7aadc, 0x02959d3934f7475b)` makes it: not muted, a submenu (`0x2c8ab50`) whose content function is `(0x2c9f9a0, 0x2c9f9d4, 0x9590488709382853)`; muted, an action (`0x2c8bd60`) whose handler is `(0x2c9f82c, 0x2c9f908, 0x6c669c4635f7b6d1)`.
- View As Role [V]: "View Server As Role" in the server settings (`(0x1af0a68, 0x1af0b00, 0x8279d66304d52afb)`) calls `(0xbaf2a74, 0xbaf2aa8, 0x1d66b1cbc054ebef)` `(&client, server, &role ids, how many, 1)`; its own thunk is `0x7c198ac`.
- Profile roles [V]: `(0x73cc384, 0x73cc554, 0xfd44c6b69e9dc401)` `(args, theme) -> node` makes the list, last the "+" (args +0x40). Two callers: `(0xcc4280, 0xcc4bb0, 0xff45aab1974d03f9)` (popout and side panel, inside `BODY 0xcc59e8`) and `(0x73babc0, 0x73bae80, 0x77526e15afac6cdb)` `(view, data, _, _, app)` (large profile; server at data+8 if data+0 is 1, user at data+0x478).
- `0xcc4280` itself has more than one caller [V]: `BODY 0xcc59e8` (small profiles) and, at `0xcd8198`, `TILE (0xcd80e0, 0xcd8314, 0x3cf74188a77b034c)` `(view, data, window, cx) -> Option<element>`, the tile titled "Roles". `TILE` has two callers: `0xcfe9b8` (a profile drawn as tiles, from the view's renderer `0xced9ec` when its place byte +0x2c41 is 1) and `0xd236dc` (draws one part of the same kind of view by its number, asked through `0xf2f560`, `nav/profile/shared_modal.rs`).
  - Views with place 1 are made by `0xbfe810`, for the dialog `UserProfileModalV2` (`0xf19bbc`), and by `0xbffd8c`, for the server profile editor (`0xd42908`). So people see it as a profile, and `TILE` is hooked too. Which of the large profiles this build really opens, this one or the card of `0x73babc0`, wasn't seen [G]. In the editor your own profile has the shield too.
- Clicks there [V]: messages are three words, put on a node by `(0x75261b4, 0x75262c0, 0x0dbc5bae54e28409)` `(node, &message) -> node`; the popout's handler is `(0xc680e8, 0xc6880c, 0x2a2b5c4b80a91cca)` `(state, &message, window, app)`; first words 0 to 6 are Discord's. In the large profile `(0x74dffcc, 0x74e0138, 0x8bac74fea9a47a42)` turns them into the card's messages, and hands messages of another type on unchanged.
- `(0x743528c, 0x743533c, 0x7ec604cce4766c04)` `(node, child node or 0) -> node` adds a child.
- Header menu rows [V]: `menus.rs` hooks `ROWS 0x5709e20` and what gives a row its id, icon, label and click. The row to look for has the id `privacy`.
- Profile view (`BODY 0xcc59e8`, hooked in `review_card.rs`) [V]: +0 is 1 with a server, the server at +8, the user at +0x2630.
- The arguments of `0x73cc384`, by words [V]: 5 how many are hidden, 6 (a byte) whether all are shown (2: no such button), 8 the "+" node or 0, 9 how many there are. The button is `(0x73cb864, 0x73cbc18, 0x718503baf17aadce)`, which `expand_roles.rs` replaces.
- The large card's user at +0x478 [V]: read at `0x73bc328` in `(0x73bc2e4, 0x73bc390)`, which it calls.
- A channel's JSON [V]: `0xca62a14` writes `guild_id`, `name` and `permission_overwrites` (left out when there are none); `(0xca86340, 0xca86448)` writes each entry's `id`, `type` (a number), `allow` and `deny`.
- Icon number 0x200 is `PrivacyAndSafety` [V]; that it is the picture Vencord's `SafetyIcon` has is [G].

## How it is built
- `crates/vinny/src/plugins/permissions_viewer.rs`: Vencord's name, words and option; the permission list; order and marks (pure, unit-tested).
- `crates/loader/src/member_permissions.rs`: reads the cache on a thread, the menu lines, the shield on profiles, View As Role.
- `crates/loader/src/permissions_dialog.rs`: the window, a line's menu, the popout.
- `menus.rs`: `set_header_line(HeaderLine { id, label, icon, act }, on)` adds a line to the header menu's privacy group (ServerInfo can use it: ids start with `vc-`, lines go in the order of their ids). New places: `MuteGroup`, `GroupOrBeforeLast`.
- `name_extras.rs`: `own` puts a gpui box of any module in one of Discord's boxes. The shield is one, so its click is Vinny's own and none of the profile's click messages above are used.
- `raw_dialog.rs` draws this window too when a settings screen covers Discord's window.
- The shield: `0x73cc384` is called without its two buttons, then the button for more roles, the shield and the "+" are added in that order. Vencord puts its button after the roles and one more call, before the "+"; that call is most likely the button for more roles [G]. The tooltip is Discord's own (`name_extras::with_tip`), so nothing cuts it off. The shield may not block the mouse, or the box with the tooltip wouldn't count as hovered.
- Small profiles, the large card and profiles of tiles each depend on their own guards; the log names those that have the button. The small ones need only `BODY` of `review_card.rs`, not ReviewDB's other guards.
- Members Discord hasn't loaded: `View.missing`. The window asks once per opening through `server_info::need`, which now uses Discord's own request for unknown members (before that, members that weren't loaded never came). After `GUILD_MEMBERS_CHUNK` it reads all again and keeps the chosen line. The request is made once, so closing only stops the waiting. ServerInfo can be off, but its guards must have passed.
- Presses in the popout are taken from macOS before Discord gets them (`overlay::take_presses`) and matched to its two buttons by place. So they can't close the profile, however Discord decides that.
- The sort order is a live option (`live_option`). Seen on screen 2026-12-26: without that, a press on the sort button closed the popout, because a changed setting restarts the plugin and stopping it closes its windows.
- The log has a line for each press ("a press (macOS): sort") and one when the plugin's stop closes the window.
- View As Role is only there with `"unsafeViewAsRole": true` in PermissionsViewer's saved options (`storage.json`), as in Vencord, where it is on no page either.

## Over Discord's popovers (seen wrong on screen 2026-12-26, then changed)
The popout was painted behind the small profile: gpui paints `deferred` boxes after the window's other ones, and Vinny's were ordinary boxes of the root.
- gpui sorts all deferred boxes by priority, also those inside others, and finds what a press is on in the same order (`+0xaa0d150`, used by `+0xa9f67f4`) [V].
- Discord numbers each popover, profile and dialog as it opens, from one counter (`+0x9e7b148`). Kind and number give the priority, with `s = 2 * number` [V]:

| Kind | Priority | Used by |
|---|---|---|
| 0 | `0x400 + s`; `0x8000400 + s` inside a dialog | popovers, profiles and menus unless they say otherwise [G]; some dialogs |
| 1 | `0x8000400 + s` | dialogs of the chat (`chat/modal.rs`), what is open inside dialogs [G] |
| 2, 3, 4 | `0x10000400`, `0x10000800`, `0x20000000` | the area for dropped files, title bar, whole-window overlays |
| 5 | `0x40000000 or s` | tooltips |
| above | `0x50000000` | web pages |

- A popover's content is one above that, a dialog 10 below (`+0xa6e3c2c`).
- The popout and the window take the next number N of kind 1 when they open and are drawn at `0x8000400 + 2N`, then take five more that nobody uses (`next_priority`). A dialog with number M is at `0x8000400 + 2M - 10`, over them only from M = N + 6; without the five, a dialog opened soon after would be under them and Vinny's box would get its presses. So they are over every popover, profile and dialog of kind 0 or 1 open then, and under tooltips and dialogs of kind 1 opened later.
- Cmd+W while they are open: the next draw finds no such macOS window, forgets them and stops both input monitors. Stopping the plugin forgets them at once, without the fade, also when the window is gone.
- Without those guards they are drawn as before, under popovers; the log says so. While one of Vinny's own questions is open they are too, so the question stays in front.

## Differences from Vencord
- A Discord dialog of kind 0 (which ones: not read) that opens while the window or popout is open lies under it until that is closed.
- Someone in a channel's list who left the server, and whom Discord doesn't know, stays "Unknown User".
- View As Role leaves the server settings open, if the window was opened over them.
- The popout is placed by the mouse, not the button: a few pixels off. Its height is estimated from the letters (Chinese, Japanese, Korean and emoji at full width), so above the button it can stand a line too high. When it is taller than the window it scrolls, and tooltips in it can be cut off.
- Permissions are in the order of Discord's role settings, from Phoenix's own list.
- Someone whose profile shows no role row has no shield.
- The shield has the app theme's colours, not those of a coloured profile.
- The window and buttons can't be reached with Tab. Arrow keys, Page Up/Down and Space scroll the permissions; Escape closes.
- A role's emoji is drawn as text, not as Discord's picture.
- If the cache takes over 50 ms, the line is missing in that user menu.

## Unsure [G]
- That a gpui box in a profile gets clicks and hover.
- How Discord decides that a press was outside a profile: its popover keeps an "outside-press" state (`+0xa110d9c`); what sets it wasn't read. The popout's cover lies over the profile now, so a press outside the popout closes the popout; whether the profile closes with it is to be seen.
- That the server's JSON always has `permissions` for each role (without, nothing opens and a toast says so).
- Colours of the popout and chips; `primary-300` as #c4c9ce.
- That the header menu's row with id `privacy` is there for everyone.

## To check on screen
1. User menu in a server: line in the roles group; for someone without roles above Copy ID; none for someone who left, none in a DM.
2. Channel menu, muted and not, text, voice and category: line at the end of Mute's group. Server menu and header menu (with icon): line in the privacy group.
3. Window: title, dots, pictures, crown, marks, tooltips at the top and bottom, both scroll bars and the wheel over each list, a small Discord window.
4. A channel without overwrites: "No permissions to display!". One with a member; in a big server one with members not loaded yet: names come after about a second, with ServerInfo on and off.
5. Right click on a role and on a member: Copy ID; none on @owner.
6. Shield on the popout, beside a DM, on the large profile (the log names the kinds that are hooked), in the server profile editor and with more roles than fit: its place, hover, tooltip, click. AlwaysExpandRoles on and off.
7. Popout: a press on its two buttons and beside them leaves the profile open; a press outside closes the popout, and does the profile stay? "Granted By" tooltips, sorting (kept after a restart), Role Details. The owner's has "Server Owner" first.
   It is over the profile, whole, with both buttons and their tooltips. A press on the shield while it is open closes it. Role Details and "View Permissions" of a profile's own menu open over the profile. The same on a profile opened from a dialog. Discord's tooltips and a dialog opened later (Cmd+K) are over it or not.
8. `unsafeViewAsRole`: View As Role closes the window and shows the server as that role.
9. Plugin off: no lines, no shield, profiles as before. ReviewDB's card still there, on and off.
10. The window opened from a member list in the server's settings: over the settings.

## Tests
Run `cargo test --release -p vinny -p vinny-loader`, and `--ignored member_permissions::`, `permissions_dialog::`, `menus::`, `review_card::`, `name_extras::`, `server_info`. Never the whole ignored set.
