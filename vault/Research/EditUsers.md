# EditUsers

Stable 2.0.102170. [V] read in the binary, [L] seen in the running Discord, [G] a guess.

Code: `crates/vinny/src/plugins/edit_users.rs` (what is saved, Vencord's rules, the backup), `crates/loader/src/edit_users.rs` (hooks), `edit_users_dialog.rs` (menu line, popup, settings). Saved in `plugin-data/EditUsers.json`; pictures from files in `plugin-data/EditUsers/`. Both are readable by you only. Nothing is sent to Discord.

**Missing: avatar decoration, profile effect, nameplate and profile frame.** Vencord's dialog has them, this one doesn't.

## Names
- [L] Display names come from `+0xe874a9c` (user, streamer flag; a counted `Arc<str>`), `+0xe874c34` (a plain text) and [V] `+0xe8750f4` (counted). Threads other than the main one ask too. A user has its id at `+0x28`.
- [L] `+0xe232af0` (member or 0, &nickname or 0, user or 0, id, flag): the first name there is. A member's nickname is at `+0x50`. [V] The second is a friend's nickname or one in a group. Chat messages and some 130 other places come here through `+0xe1616e0`.
- [V] `+0xe15fb54` (cache, server, channel, user: a nickname or 0; the popout's name) and `+0xe16052c` (a server's nickname, counted, or 0). Both say there is none for a user whose nickname goes; those who ask go on with the display name.
- [V] `+0xdf6386c` (members, &user) looks a member up for all of Discord. Eight places read only the nickname, to show it (`NICKNAMES`). Those get a copy of the member with another nickname; Discord's cache is not changed. Search, autocomplete, the quick switcher and the profile editor keep the real one, as do places that write.
- [V] In system messages and notifications the author has the nickname you gave a friend first (`+0xe1ea010`, asked by `+0xc645308`).
- [L] Member and DM lists: a row's name is a `SharedString` at facts `+0x240` of the three row functions (tag byte 25: a counted text). A row doesn't say whether that is a nickname. "Prefer server nicknames" therefore compares it with the account's own display name, read on a thread.

## Pronouns
- [V] The popout and the full profile show a copy of the profile that `+0x73f4470` makes. A profile has the user first, a server's part at `+0x290` (0xf8 bytes, first word 2: none) and an `Arc` of the account's own part, of the same type, at `+0x480`. The pronouns are at `+0x70` of a part; UserMessagesPronouns reads them there.
- The copy gets an own part of its own, so Discord's cache keeps the real one. Your own profile is left alone: its copy also fills Discord's editor.
- [G] That everything on screen reads the pronouns from such a copy.

## Colour and tag
- [V] The colour goes the way IrcColors' does, before it: chat, reply previews, member lists.
- [V] The tag behind a name is made by `+0x666e2d4` (verified, which, &theme`+0x268`): 0 Official, 1 Server, 2 App, 3 Original Poster. The normal layout puts it through `+0x3ae7004`; the compact one doesn't. It replaces slot 1 of the name line (`name_line.rs`).

## Pictures
- [L] An account's avatar address: `+0xd32daa4` (cdn, user, hash or 0, length, discriminator, length, &size), a `String`. Without a hash it makes the default one. [V] Default `+0xd32e5f0`, a server's `+0xd330cd8`, an account's banner `+0xd32dbf8`.
- [V] A banner's hash is in the profile's view (`+0x378`, a server's if `+0x20` isn't 0). [L] In the popout it is at `+0x920` (0, or address and 32), and a server's at `+0xbe8` only if `+0xb60` isn't 2: without that part the words there are left over. Other values are left alone. A word of Vinny's stands there and `+0xd32dbf8` answers it with the address. The popout gets its own values back after its draw.
- [V] The view's accent colour is an `Option<u32>` at `+0x3c0`. A user without a banner gets a picture of one point in the banner colour.
- A picture from a file is served on 127.0.0.1 under an address nobody can guess, as PreviewMessage does.
- [G] Discord's avatar and banner loaders take any web address, also `http://127.0.0.1`.

## Differences from Vencord
- Left out: avatar decoration, profile effect, nameplate, profile frame. Vencord takes them from Discord's shop; how Phoenix gives them to one user wasn't found.
- Pronouns can't be changed for yourself, and not for somebody whose profile isn't loaded.
- Colours are typed as a code or picked from twenty, without Vencord's colour field.
- An address is loaded for the preview 0.9 s after the last key.
- The avatar preview is the account's own; the banner preview shows only your picture or colour.
- An AVIF file is turned into a PNG of at most 1024 px: whether Discord reads AVIF isn't known.
- "Hide server avatars" without a picture of yours shows the server's until the account's is known.
- Export and import have a line for errors of the file itself.
- Names Vinny's own lists take from events (TypingTweaks) stay the real ones; their pictures follow.

## To check on screen
Two accounts and one test server; the second account is "the other".
1. Right-click the other in chat: "Edit User" with a pencil is last. The three dots of their profile have it too.
2. Click it: a popup "Edit User <username>" with four tabs. Escape, the cross and a click beside it close it, and nothing is saved.
3. Type a name, Save: toast "User edits saved."; the name changes in chat, reply previews, the member list, the DM list, the popout and the full profile. If the open chat keeps the old one, open another channel and come back [G].
4. Give the other a server nickname: the new name still shows. "Prefer server nicknames": the nickname shows. "Hide server nicknames" with an empty name: the display name shows.
5. Give the other a friend nickname and open the DM: the new name is on their messages.
6. Pick a name colour: chat, reply preview and member list have it. With a coloured role the role's stays until "Override server role colours" is on.
7. Avatar, Choose Image, a PNG and then a GIF: preview, Save, then chat, lists, popout and profile show it. Restart Vinny: still there.
8. Avatar with an `https://` address; then with `abc`: "Image URLs must start with http:// or https://." and nothing is saved.
9. "Use Discord's default avatar": the default one everywhere. The other two switches can't be flipped then.
10. With a server avatar (Nitro): "Prefer server avatars" keeps it in that server; "Hide server avatars" shows the account's.
11. Banner, Choose Image: popout and full profile show it, also for somebody without a banner.
12. Banner colour only: popout and profile have it as banner.
13. Profile, each message tag: it stands behind the name in chat, in the normal and the compact layout. "Hide tag" on a bot: its tag goes.
14. Profile, Pronouns: a newly opened popout and full profile show them; with UserMessagesPronouns also the chat, within a minute.
15. Edit yourself, then open Discord's own profile settings: the real name and pronouns are in its boxes. Save nothing there.
16. Choose a text file renamed to `.png`: "Choose a PNG, JPEG, GIF, WebP, or AVIF image."
17. "Reset All" then Escape: nothing changed. "Reset All" then Save: everything is Discord's again.
18. Settings, EditUsers, "Export Images", then remove an avatar, then "Import Images": "Imported images for 1 user(s)." and it is back.
19. Switch the plugin off: all is Discord's at once; on: all is back.
20. Make the window low: the popup scrolls inside.

Seen on screen: not yet.
