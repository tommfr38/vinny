# QuickReply, CustomCommands, ReplyTimestamp (and HideMedia, not built)

Stable 2.0.102170, offsets without the vmaddr. [V] read in code, [G] guess. None of this was seen on screen yet.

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

## HideMedia: not built
- [V] A row (`+0x674fd74`) gets its accessories from `+0x39fece0`, through a registry (`+0x3acf52c`) of `{fn, kind}`, each `(env, column) -> column`. Built-in kinds at `+0x19f4d8c8`.
- [V] Kinds that add an element built before (taken from env, so leaving it is safe): 0 `+0x39a9e0c` (env `+0xb8`), 8 `+0x39a9c48` (`+0xc8`), 11 `+0x39a9bb0` (`+0xd0`), 12 `+0x39a9df8` (`+0xd8`), 13 `+0x39a9c5c` (`+0xe0`), 15 `+0x39a9bc4` (`+0xe8`).
- [V] Kinds that build through a callback or the message: 2 `+0x39a9bd8` (`+0xb0`), 5 `+0x39a9c70` (`+0x188`), 9 `+0x39a9e20` (`+0x1a8`), 10 `+0x39a99d4`, 16 `+0x39a9ce4`. Stickers come from an extension (`+0x237e924`, `+0x2350c44`).
- Missing: which kind draws what. Reactions and the thread are among them, so the lot can't be dropped. The elements come in from the row renderer's closures, which carry no names.
- Next: in the running app, `b` on each of the eleven functions and note which add something for a message with only an attachment, only an embed, only components, only reactions. Then each media kind returns the column for a hidden message.
- Message data offsets (JSON serializer `+0xe6b33ec`): attachments `+0xa0`, embeds `+0xb8`, reactions `+0xd0`, stickers `+0xe8`, components `+0x130`, snapshots `+0x148`.

## On screen, first
1. QuickReply: Cmd+Up in a chat (a reply bar, the chat jumps to it), far up (older message), Cmd+Down past the end (bar gone, nothing else closed); Cmd+Shift+Up and Down (editor opens and closes, text not saved).
2. `/tags create` (popup opens; type, Tab, Enter), `/greet` from the list, the list in the plugin's settings (edit, delete, Create Tag over the settings popup), `ephemeral: true`.
3. ReplyTimestamp: a reply from today and one to an old message, in the Mac's and in another Discord language (a crash here would be the formatter calls); with ShowMeYourName on too.
