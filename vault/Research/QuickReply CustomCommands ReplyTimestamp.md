# QuickReply, CustomCommands, ReplyTimestamp

Stable 2.0.102170, offsets without the vmaddr. [V] read in code, [G] guess. Seen on screen on 2026-12-27, in a test group.

## Loaded messages of a channel
- [V] `FIND` `+0xe194fe4`: table at cache `+0xbe88`, entries 0x2e8, first word the channel id. In an entry a `VecDeque`: capacity `+0x1a0`, buffer `+0x1a8`, head `+0x1b0`, length `+0x1b8`; 16-byte elements, the first word an `Arc`; message id at `Arc+0x1f8`.
- [G] Order in the deque isn't relied on: ids are sorted.

## QuickReply
- An AppKit key monitor while the plugin runs, the chat pane of the last drawn row, the message action `+0x3af9fdc`, the pending reply read by `+0x3c7c0a4`.
- [V] Jump (`jump.rs`): `+0x6fc20c4(workspace, channel, message, cx)`, what search results and the keyboard's jumps call. Vinny updates the window's root entity (the Workspace) for it.
- [V] No reply: `+0x3c77ea0(pane, &[u64; 7], cx)` with first word -1. [V] Close the editor without saving: `+0x3ca4438(pane, cx)`.
- [G] The window is the first one of the App whose root drew. [G] The root context Vinny kept is good for an update of the Workspace.
- Difference: Vencord jumps only when the message is off screen; which are on screen isn't known, so every step jumps.

## CustomCommands
- `/tags create` opens `tag_dialog.rs` (Vencord's `CreateTagModal`); the plugin's settings list the tags with edit and delete.
- [V] Discord's one-option parser `+0xe230ea4`: trim, strip the option's name and a `:` after it.
- [G] How the command bar writes two options as text was not read. Vinny takes both `name: value` labels and one word per option.
- Differences: the response box is one line (`\n` for a break); "ephemeral" is a text option (type `true`); all options show as text; the arguments guide is plain text.

## ReplyTimestamp
- In `show_name.rs`'s preview hooks: the time goes after the name. The answered id comes from the reply's JSON (`message_reference`), its time from the snowflake.
- [V] Discord's formatters (crate `intl`): language name `+0xa19ca78`, its `&str` `+0xab87f04`, time alone `+0xea16514` with the pattern at language data `+0x7e8` (data from `+0xea09564`), calendar form `+0xea161b4(out, language, secs, offset, now, offset)`.
- Difference: a preview of a deleted or unloaded message has no name box and gets nothing.

## Seen on screen (2026-12-27)
- QuickReply: up twice, down past the end, the editor opened, moved and closed without saving, a reply sent with Enter; off, the keys are Discord's again.
- CustomCommands: `/tags create`, `list` and `delete`; a tag sent with both options, with its default, and with `ephemeral: true`; create, edit and delete in the settings.
- ReplyTimestamp: a reply on the same day and one from days before, also with ShowMeYourName.
- Tested by the owner afterwards, works: QuickReply in a server channel and a thread.
- Not seen by Claude, seen by the owner (said 2026-12-27): ReplyTimestamp in another Discord language.

Two faults only the screen showed:
- Discord's jump gives the message list the keyboard, so Enter didn't send. `keep_focus` gives it back 100 ms later.
- The tag popup opened from the settings was drawn behind the plugin's popup. It is drawn by the settings screen now, as Translate's dialog is (`draws_over_settings`).

HideMedia has its own note: [[Hide Media]].
