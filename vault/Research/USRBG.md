---
tags: [research, plugin]
---
# USRBG

Port of Vencord's `usrbg`. Discord 2.0.102170, offsets from the image's start. [V] read in code, [L] seen live, [G] guess. Code: `crates/loader/src/usrbg.rs`, `crates/vinny/src/plugins/usrbg.rs`. Neighbours: [[FakeProfileThemes]], [[Profile Plugins - Popout]].

## The server
- `https://usrbg.is-hardly.online/users` answers `{endpoint, bucket, prefix, users: {id: etag}}` (6 MB, about 215,000 people on 2026-12-28). A banner is `endpoint/bucket/prefix + id?etag`: JPEG, PNG and GIF were seen. [L, by hand]
- Vinny asks for the list once each time the plugin starts, as Vencord. It refuses a list that names another server, and follows no redirect. No account data goes along.
- Discord never talks to that server: it gets an address on 127.0.0.1 (PreviewMessage's little server, which it is known to load from), and Vinny gets the banner when that address is asked for.

## Banner
- `+0xd32dbf8(cdn, user, hash, length, &size) -> String` makes every account banner's address (`/banners/..` and `/users/../banners/..`). [V]
- The profile view of `+0xe107880` has the banner's hash at `+0x378` and, at `+0x20`, whether it is a server's (which would go to `+0xd330db4` instead). [V] The large profile, the panel beside a DM and others are made from it.
- The popout's banner `+0xcb88fc` also reads its own record: the account's hash at `+0x920` (address, length), the server's at `+0xbe8` if the part at `+0xb60` isn't 2. Vinny changes those only while the function runs. [V]
- In both places Vinny puts a word of its own as the hash; the address function answers for that word.

## Voice tiles
- `+0x436f0f0(.., &who, ..)` makes a tile; `who` is a user when its first word is `1 << 63` (the id follows). [V]
- Without video it draws the avatar with `+0x42f6ee4` (first argument the user) in a centred box as large as the tile. [V] Vinny answers with a box of 100% by 100%: the banner behind (cover, corners of 8), the avatar in front.
- A picture's fit: byte `+0x538` of gpui's `Img`. Its maker `+0x9e25c00` sets 1 there, as the older build's did at `+0x530`, where Discord's setter was read. That 2 is "cover" is gpui's order of names. [G]

## Differences from Vencord
- "Get your own USRBG banner" is a settings row with the button "Open".
- "Use USRBG banners as voice chat backgrounds" needs no restart.
- The small call window (picture in picture) has no banner behind it.
- A banner that can't be got leaves no banner, also with "USRBG banner" first (as in Vencord).
- ViewIcons on such a banner, and "Copy link" there, have the address on this computer, which only works while Discord runs.

## Not covered [G]
Places that read the banner from the account's record and not from a view: `+0x1269a80`, `+0x327825c`, `+0x32c7238`, `+0x1e86f38`, `+0x8271a8`. Which screens they are wasn't found out; they look like your own account's settings and editor.

## To check on screen
1. The popout, large profile and DM panel of somebody in the list without Nitro: the banner is there, and the popout has a banner's height.
2. Somebody with both: Nitro's by default, USRBG's after the setting is changed.
3. A GIF banner moves.
4. A call: the tile of somebody in the list has the banner over all of it, with the avatar in the middle. Camera on and off. A small and a large tile.
5. Plugin off: all as before without a restart.
6. Your own profile editor doesn't say there are unsaved changes.

## Seen on screen (2026-12-28)
- 215,558 banners read. An account without a Nitro banner has its USRBG one in the popout, beside the DM, in the full profile and on its voice tile. An account with both: Nitro's by default, USRBG's after the setting is changed. Off: gone at once.
- Not seen: an animated banner.
