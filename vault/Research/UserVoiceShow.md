# UserVoiceShow

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-28: the icon in chat, in the member list and in the profile popup, the muted states, the tooltip in chat with the channel and its people, a click that opens the channel, the icons gone after leaving, off = as before.

Code: `crates/loader/src/user_voice_show.rs`; places in `member_rows.rs`, `profile_badges.rs`, `name_line.rs`.
- [V] `+0x1e385dc` `(&box of buttons, &[flag, &user, ..]) -> box` adds a friend's "Message" button. Its only caller is the friends list's row (`+0x1e97c24`). The icon goes in before the button.
- [V] `+0x6fb9d48` `(workspace, channel, whether to join, window, &cx)` opens a channel. It runs through `+0x7002870`, as in `mutual_groups.rs`.
- A draw may not take the cache's lock, so a thread of Vinny's reads who is in voice, after the events that can change it.

Differences from Vencord: the tooltip lists names instead of avatars. The profile's icon stands before the badges. A DM call has no channel line unless the record has a name.

Not seen on screen: a double click (joins), the friends list's icon, the DM list, the tooltip in the member list (a pointer moved there for two seconds showed none).
