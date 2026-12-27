# QuickReply, CustomCommands, ReplyTimestamp (and HideMedia, not built)

Stable 2.0.102170, offsets without the vmaddr. [V] read in code, [G] guess. None of this was seen on screen yet.

## Loaded messages of a channel
- [V] `FIND` `+0xe194fe4`: table at cache `+0xbe88`, entries 0x2e8, first word the channel id. In an entry a `VecDeque`: capacity `+0x1a0`, buffer `+0x1a8`, head `+0x1b0`, length `+0x1b8`; 16-byte elements, the first word an `Arc`; message id at `Arc+0x1f8`.
- [G] Order in the deque isn't relied on: ids are sorted.

## QuickReply
- No new hooks: an AppKit key monitor while the plugin runs, the chat pane of the last drawn row, the message action `+0x3af9fdc`, the pending reply read by `+0x3c7c0a4`.
- [G] Going past the end posts an Escape key event: Discord closes the reply or the editor with it.
- [G] The window is the first one of the App whose root drew.
- Missing: Vencord jumps to a message that is off screen. Discord's jump (`chat::ChatJumpTo`, `+0x6fc20c4` asks the veto for it) was not traced.

## CustomCommands
- [V] Discord's one-option parser `+0xe230ea4`: trim, strip the option's name and a `:` after it.
- [G] How the command bar writes two options as text was not read. Vinny takes `name: value` labels, else one word per option and the rest to the last.
- Differences: no "Create New Tag" dialog and no tag list in settings (`/tags create` has `name` and `message` options); "ephemeral" is a text option (type `true`); all options show as text; an overwrite is said in the reply.

## ReplyTimestamp
- In `show_name.rs`'s preview hooks: the time goes after the name. The answered id comes from the reply's JSON (`message_reference`), its time from the snowflake.
- Differences: English format whatever Discord's language; [G] older days as `MM/DD/YYYY h:mm AM`; a preview of a deleted or unloaded message has no name box and gets nothing.

## HideMedia: not built
- [V] A row (`+0x674fd74`) gets its accessories from `+0x39fece0`, through a registry (`+0x3acf52c`, `+0x37c6180`) of `{fn, kind}`. Built-in kinds at `+0x119f4d8c8`: 0 `+0x39a9e0c`, 2 `+0x39a9bd8`, 5 `+0x39a9c70`, 8 `+0x39a9c48`, 9 `+0x39a9e20`, 10 `+0x39a99d4`, 11 `+0x39a9bb0`, 12 `+0x39a9df8`, 13 `+0x39a9c5c`, 15 `+0x39a9bc4`, 16 `+0x39a9ce4`; stickers come from an extension (`+0x237e924`, `+0x2350c44`).
- Which kind draws attachments, embeds or components is not known, and reactions are among them, so the whole result can't be dropped.
- Next: in the running app, break on those functions and note which run for a message with only an attachment, only an embed, only reactions.

## On screen, first
1. QuickReply: Cmd+Up in a chat (a reply bar on the newest message), again, Cmd+Down past the end (bar gone); Cmd+Shift+Up (editor on your newest); off: the keys are Discord's.
2. `/tags create name: greet message: hi {{who=you}}`, then pick `/greet` from the list and send; with a pending reply; `ephemeral: true`; `/tags list`, `/tags delete`.
3. ReplyTimestamp: a reply from today and one to an old message; with ShowMeYourName on too.
