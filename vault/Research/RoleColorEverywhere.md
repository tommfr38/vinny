# RoleColorEverywhere

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-28: real role colours on mentions and on the member list's headers; with IrcColors its colours on mentions in messages and the message box, a name in a call, reactors, poll voters and message text; off = as before.

Code: `crates/loader/src/role_colors.rs`, `message_row.rs`, `asked.rs`, `crates/vinny/src/plugins/role_color_everywhere.rs`.
- [V] Calls: `+0x3f86370` takes a colour (whether there is one, then rgba), which Discord uses for who speaks.
- [V] Voters `+0x654a5c0` (user at `voter + 0x10`) and reactors `+0x22fa918` (people at `+0x10`, count `+0x18`, server `+0x20`) both write the name with `+0x665e094`.
- [V] Headers: `+0x681c994` gets the group as text; a role's group is its id. `+0x67df210` puts the title and the count in.
- [V] Message text: the arguments of `+0x6697044` (`message_row.rs`'s content) have at `+0x10` a pointer to the colours, the text's first, rgba from the high byte down. It is copied before the theme is read, so swapping the theme's colours alone changes nothing. Vinny changes both for the one call.
- Mentions are coloured in MentionAvatars' pill hook and chip.
- Mixing is CSS' `color-mix(in oklab, ..)`.

Differences from Vencord: a gradient is one colour. Options need no restart. Under the pointer a pill has Discord's own solid colour.

Not seen on screen: a real role colour in a call, among reactors, voters and in message text (the test server has no coloured roles).
