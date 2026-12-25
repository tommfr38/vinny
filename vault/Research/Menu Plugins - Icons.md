# Menu Plugins - Icons (ViewIcons)

Vencord's ViewIcons for Discord Phoenix stable 2.0.101989 (macOS arm64). Plan: [[Menu Plugins]]. `[V]` = read in the code, `[G]` = guess. Seen on screen 2026-12-25: the menu items for a person, a group and a server; the DM side panel's avatar; the small icon on top of a DM and of a group; the large icon at a group's start; a popup's banner; the large profile's avatar; the profile editor's items; the viewer's buttons and menu, whose link has size 4096. The group's name still opens "Edit Group", an attachment's own link is unchanged, and with the plugin off the clicks are Discord's again. **Not seen:** the large icon at a DM's start, default and animated avatars, a group without an icon, another person's large banner. Save was not pressed. Offsets are from vmaddr 0x100000000; the hashes are in the modules.

Code: `crates/loader/src/image_viewer.rs` (opens the viewer), `view_icons.rs` (cache, menu items), `icon_clicks.rs` (clickable pictures), `avatar_edit_menu.rs` (profile editor), `crates/vinny/src/plugins/view_icons.rs` (addresses, settings).

## Discord's media viewer

- `0x922a378(&mut Vec<Item>, index, source ptr, len, window, app) -> bool` opens it [V]. It takes the Vec over. An item is 0x80 bytes: id +0, address +0x10, file name +0x28, type +0x40, description +0x58, width +0x70, height +0x78 (each after a "known" word).
- Everything down to `0xd1c1300(&mut Vec<Model>, items)` runs before it returns [V]. A model is 0x2f8 bytes and has the address six times; +0x88 (share), +0xa0 (copy, open in browser) and +0xb8 (save) get the size=4096 address, as Vencord's `original` does. A hook does that only while Vinny opens the viewer.
- Vencord gives a banner no height. Vinny passes "unknown", and the viewer takes the room there is [G on screen].

- Buttons and right-click menu: byte +0x21 of the options that `0xd358434` returns (x8) says "none", and it is always 1 for a profile's media (`sturh w8, [x19, #0x21]` at 0xd358500) [V]. The viewer has it at +0x231 and reads it for the buttons (0x4a2fdbc: save, open in browser, "...") and the menu's picture (0x4a32ad8, 0xd35c374) [V]. "Save Image" also needs model +0x2ed, which 0xd1c1300 leaves 0 and an attachment's constructor sets to 1 for a picture [V]. Vinny sets 0 and 1 for its own openings only. "Forward" needs a message, so it stays away [V].
- "Copy Image Link" and "Open Image Link" in that menu take the address of the picture on screen, not model +0xa0: `0x4a1edb0` hands it to `0x49a7818` in x2, `0x49a5e60` copies it for those two items only, and after that it is only freed [V]. The hook in `picture_menu.rs` puts the larger address there if the media's +0xa0 is the one Vinny opened last. "Save Image" and "Copy Image" in the menu still use the picture on screen (`0x7c20bdc` makes their address from it) [V].

## The cache

Reading takes the cache's lock. The user, server and group menu builders each take and release it themselves, so it is free right after them [V]. The large card's click runs its action without the lock [V].

- User record: avatar hash +0x40 (shared text), decoration box +0x60 (asset `String` at +0x20), discriminator +0x86, id +0x28. Users at cache +0x3a90, your own record at +0x3870 [V].
- Server avatar: `0xe1362c4(cache, server, user) -> (ptr, len)` [V].
- Server, back from its entry's end: icon -0x300, banner -0x2e8 [V].
- Group: channel record's box +0x90, icon at +0x40 in it. Without one, Discord shows picture `id >> 22 & 7` of eight PNGs inside the app (table 0x1a0a7630, 0x68 bytes each, PNG pointer +0x58, length +0x60) [V].

## Menus

- User builder 0xf26454: x1 bit 0 = opened in a server, x2 = the server [V]. `menus.rs` now puts it in `MenuSubject::guild_id`.
- Icon: Discord's IMAGE, 0x164.
- Profile editor: `0x73a8ac0(editor) -> Vec<Entry>` makes the pencil menu's entries (0x30 bytes: label +0, id +0x18, action u16 +0x28, danger +0x2e); editor +0x50 = 1 for the avatar. A choice arrives at `0x7397d74(editor, id, len, cx)`, which has no window [V]. The window is noted where the pencil is drawn, `0x73443b0(&(editor, window, cx))` [V]. `0x73a8b70(editor)` says which server's profile is edited [V].

## Clicks on pictures

- A box's click message is an `Rc<dyn Any>` at +0x90 of its data. It goes to the handler of the surface the box is in, and that handler **panics on a message of another type** [V]. Vinny's first version put a message of its own type there and only caught `0x9c0b980`; `0x9bd9e00` and others deliver as well, so Discord exited with status 101. Never put a foreign type in a surface.
- Popup and side panel: the type is `()` (vtable 0x1a3b7578, checked by 0x9bb94ec) [V]. Vinny sends `()` (`0x9c4f498(node)`) and gives the surface a handler of its own, `Rc<dyn Fn(&(), window, app)>`. The side panel's avatar has a `()` click already, so there only the handler changes.
- Elsewhere Vinny sends a message of the surface's own type with a first word that Discord never uses. One function checks each type, and what follows it always calls the same handler, which Vinny replaces [V]:

| Place | Type | Made by | Handler |
|---|---|---|---|
| Start of a DM | DmPress, 0x20 bytes, nothing to free | 0x6700da4 | 0x17dc8d4 |
| Start of a group | GroupDmPress, 1 byte | by hand, vtable 0x1a161f78 | 0x17dbcdc, the group at +0x20 |
| Top of a DM | DmHeaderMsg, 0x40 bytes | 0x66fe828 | 0x5173c0c |
| Large card | FpMsg, 0x38 bytes | 0x75255b4 | 0x7362e2c |

- Top of a group: other code than a DM's, "gdm-header-title" (0x510c2b0). Its message, vtable 0x1a097188, is any `Rc<dyn Fn(&ClickEvent, window, app)>`, put on a box by `0x519cde4(node, rc, vtable)`; the two functions that check the type (0x96eec28, 0x9b39d90) both just call it [V]. Discord's own there is "Edit Group", on the whole title. Vinny's box over the picture has a handler of its own, so no token is needed.

- The first word must be above `1 << 63 | 0x1c`: for DmHeaderMsg a smaller one is a text's size, which is freed (0x66407f8) [V].
- Handlers run from the front back, and a handled click stops there [V], so Discord's click on the same picture does not run as well.
- A surface without a handler gets no clicks [G: read from how the listener is registered]; the profile banner's has none, so Vinny gives it one.

| Place | Function | Picture |
|---|---|---|
| Banner, popup and DM side panel | top 0xcb88fc, surface 0x74b6938 "profile-banner-host" | profile +0x4d8, addresses +0x108, +0xa8 |
| Avatar, DM side panel | the same, "profile-avatar-host" | cache, by user |
| Banner, large card | 0x7499200, named by 0x742f088 "profile-card-banner" | props +0x150 |
| Avatar, large card | 0x922a790(user, has server, server, window, app), Discord's own "View Profile Picture" | cache |
| Small icon on top of a DM | 0x6692194, drawn by 0x98e6824 | args +0x18: a pointer to the shared text (header data +0x3d0) that becomes the avatar's own address, spec +0x20 [V]; +0x308 and +0x320 are names |
| Small icon on top of a group | 0x5202b0c (group's id at x0 +0x38), picture added by 0x511cca0(title, picture) | cache, by channel |
| Large icon, DM | 0x672a558, drawn by 0x98e6824 or 0x65b3e6c | data +0x98 |
| Large icon, group | 0x655c198, drawn by 0x98e6824 or 0x648a5c0; channel from the handler | cache, by channel |

That the large card's avatar click ends in 0x922a790 is [G]: action 21 in 0xf1cd68 calls it, and the label fits.

## Differences from Vencord

- A group without an icon opens Discord's PNG from inside the app through a `data:` address. The image loader accepts those [V]; that the viewer shows and saves them is [G]. There is no larger original.
- Discord's default avatars come from the CDN as PNG.
- A clicked picture whose hash starts with `a_` always opens animated. Vencord goes by the address shown, which can be a still.
- In the profile editor the items follow Discord's directly: its entries have no separators.
- The DM side panel's avatar keeps Discord's "View Full Profile" hint, though the click now opens the picture.
- As with Vencord, a click on a group's large icon opens the picture instead of "Edit Group Icon", and a popup's avatar still opens the profile.
- The banner in the profile editor's preview (0x749a090) is not clickable: its surface is another one, not checked.
- Provisional accounts' default avatars (`rn_default_provisional_avatar_N`) are not clickable.

## Checks

Unit tests, and one `#[ignore]` frozen-build test in each of the four loader modules. Run those by name with `--skip live`: the whole `--ignored` set includes a live Google Drive upload.
