# Name Plugins - Rows

PlatformIndicators, AccountAge and ForceOwnerCrown: names in the member list and the DM list, badges in profiles, the phone at a picture. Stable 2.0.102170. [V] read in the binary, [L] seen live earlier by another module, [G] a guess.

What was seen on screen: [[Name Plugins]].

## Files

| File | What it does |
|---|---|
| `crates/loader/src/member_rows.rs` | hooks the rows, knows who owns a server and who a DM is with, owner crown |
| `crates/loader/src/platform_status.rs` | who is on which device; the pictures |
| `crates/loader/src/mobile_status.rs` | "color mobile indicator" |
| `crates/loader/src/profile_badges.rs` | pictures before a profile's badges |
| `crates/loader/src/account_age.rs` | AccountAge's text |
| `crates/vinny/src/plugins/tweaks.rs`, `account_age.rs` | the plugins, their options and words |

## Functions hooked

| Function | Hash | What it is | Vinny |
|---|---|---|---|
| `+0x2ba07b0`..`0x2ba2be0` | `fb2e686ba72a0c23` | a row of a server's member list, hosted | notes the user, sets the owner flag |
| `+0x2ba2be0`..`0x2ba5030` | `aab2c761930866e4` | the same, in the list itself | same |
| `+0x6818cdc`..`0x681b108` | `6cadb024ee5bda44` | a row of a group DM's (or private thread's) member list | same |
| `+0x2bb05a8`..`0x2bb07d4` | `f1a58e6dd40c3053` | adds name and server tag to a row's line, for the first two | puts the extras in front of the tag |
| `+0x67fa8a8`..`0x67faae0` | `c104c9c583eb6672` | the same helper for the third, and for the role popout | same |
| `+0xfcf804`..`0xfcfe88` | `a2618e46ffc2a77a` | a DM row's name with its server tag | puts the extras beside it |
| `+0xe249d0`..`0xe24b14` | `1b76a774f07593a5` | the badge row of a popout or the profile beside a DM | pictures before it, or alone |
| `+0x757f90c`..`0x7584598` | `ed18b4c247229db4` | the full profile | notes whose it is |
| `+0x7403840`..`0x7403948` | `b898f124a11fe3cc` | its server tag and badges as a list | pictures go in with the tag |
| `+0xe1559a0`..`0xe155ac4` | `ee94e2af0a50607b` | "is this person on a phone" | also says yes for other statuses |

One instruction is changed while the phone option is on: `+0xa23dbd4` in `+0xa23d580`..`0xa240ce4` (`31bc21b9f3af7bcf`), `csel w8, w8, wzr, eq` to `nop`.

Called: `+0xe157ca0`..`0xe157da0` (`215d4baadf74b728`), a person's status record; the cache's lock and the user look-up, as in `who_reacted.rs`. Relied on without a call: `+0xe736ba0` (`3004c4c79b3edf3e`) and `+0xe74c2b4` (`a2563a9c9de7481d`), which fill a status record; `+0xe6b2884` (`6ff9c9c05bc40d26`), which writes a user as JSON; `+0xfa0e84` (`a0d75e73ca678adb`), the DM row; `+0xcbe618` (`b8600bb2412523c7`), the profile's names; and the way from the full profile to its badges: `+0x7495bac`, `+0x7495c20`, `+0x7498b9c`, `+0x7498ce0`, `+0x7502324`, `+0x72e64b0` (hashes in `profile_badges.rs`).

PinDMs and MessageLogger hook other functions. None of the ones above was hooked before.

## A member row [V]

The row gets a block of facts. +0x00: 1 if it is in a server, +0x08 the server, +0x270 the user, +0x29d bot, +0x29e owner, +0x2a5 status. The flag at +0x29e draws the crown and its tooltip.

The line's helper gets the tooltip (24 bytes, first byte 0xff for none), the name's box at +0x18 and the server tag's box at +0x20 (0 for none). The name may get shorter; the rest keeps its size. The line has a gap of 4 px.

Vinny gives the helper a box of its own as the tag: the extras, then Discord's tag. So the order is name, extras, server tag, bot tag, crown, boost. Vencord also puts its additions first.

**Discord keeps finished rows** [V], so a window refresh alone draws a kept row again without making it again (seen on screen: after a change of `newDays` the chat's ages turned yellow, the member list's only once the list was opened again). `leyline` draws every list through a view, `ListHolder`, and keeps each row in a view of its own, `ListRow`. The holder's row closure (`+0x97b7e48`) uses a row again while these are the same: its place, its width, the list's epoch, the row's revision, and a count that goes for all of Discord's looks (`+0xa7170c4` reads it, compared at `+0x97b8e08`). The member list gives epoch and revisions (`+0x2b9d380` sets the getter), so nothing of Vinny's changes them. A list without them makes its rows anew at each draw of the holder.

Discord raises the count itself (`+0xa7170d0`: a thread-local `count += 1`, nothing else) when its language or theme changes, and then draws its windows again. `window_refresh::rows_soon` does the same, on the main queue: every list makes its visible rows anew once. This also puts the owner crown right, which Discord builds into the row. The other readers of the count keep one thing each by it (menus, texts of `leyline`), so nothing grows.

A group's member list is drawn the same way and had the same fault [V for the row closure, G that it gives revisions]. A DM row is made of gpui's boxes, in the draw of its view (`+0xfaa2d0`, called by `+0xf9cebc` and `+0xfc93a0`); those can't be kept past a draw, so a plain refresh is enough there [G, not seen]. Vinny's pictures ask for their file when they are drawn, so a late file needs only the refresh too.

## Owner [V]

Discord's flag is only wrong in large servers, where it is never set. Vinny sets it to "the user is the server's owner" while the row is built, and puts Discord's answer back after. Owners come from READY, GUILD_CREATE and GUILD_UPDATE. If no event named the owner, Discord's cached server record is read once, on a thread. An owner nobody knows leaves Discord's answer. A group's rows aren't in a server and stay as they are.

## Statuses [V]

A record has five bytes at +0x10: desktop, mobile, web, embedded, VR. 0 online, 1 idle, 2 do not disturb, 3 offline, 4 streaming, 0xff not on it. A user's record says at +0x82 whether it is a bot (1).

Discord ends itself if a thread takes the cache's lock twice, and a draw may have it. So the draw reads a table, and a thread fills it: 30 ms after somebody new is drawn, half a second after an event that can change a status, and when somebody is drawn 5 seconds after the last look. The windows are only drawn again if something changed.

Your own devices aren't in the cache. They come from `sessions` in READY and from SESSIONS_REPLACE, sorted as Vencord does.

## Differences from Vencord

- `colorMobileIndicator` also lets the VR headset through for a status that isn't online: the one word that is patched stops both.
- Order of the pictures: always desktop, mobile, web, console, VR. Vencord takes the order Discord's server sent, which the cache doesn't keep. Your own follow Vencord's order.
- The pictures of a person come a moment after their row.
- `colorMobileIndicator` shows only where this Discord draws a phone at all: profiles, the friends list, the quick switcher, voice. Its member list and DM list draw a plain dot for everybody, with or without the plugin. The friends list may follow a switch only at the next status change [G].
- In the full profile the pictures come after the server tag and before the badges.
- In the DM list they come after the server tag, before "Official".
- The popup that lists a role's members gets neither extras nor crown.
- Vencord asks for a restart after an option; here it applies at once.
- AccountAge isn't Vencord's. Its number of days is a text box now, as the settings page can't edit a number.

## Not sure

- [G] A tooltip in the DM list or a popout is a bubble inside the row. A list that cuts off its content could cut the bubble, most likely at the first row.
- [G] Which profile popouts exist besides the one ReviewDB's card is drawn in. A second one, of the other kind of boxes, is in the binary; it gets no pictures.
