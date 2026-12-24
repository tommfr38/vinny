# Message Click Actions: what Discord does with the message (2026-12-24)

For `crates/loader/src/message_actions.rs`. Stable 2.0.101989, offsets from the image base. **[V]** read in the code, **[G]** a guess, **[L]** seen live. **Nothing here is [L] yet.** Plan: [[Message Click Actions]]; the click itself: [[Message Click Actions - Clicks]].

## One function does all three
**`+0x3af9fdc` `(&{pane, window, cx}, what, message id, flag)`** [V]. The message toolbar, the menus and the rows' own controls call it (13 closures, and `+0x39ccc2c` for a row). It returns at once if the pane shows no channel (`pane+0x0` is 0).

A jump table (`+0x10cc0c3f`, a byte times 4, from `+0x3afa048`) picks the action [V]:

| what | does | flag 1 means |
|---|---|---|
| 0 | reply: `+0x3c8edd8`, table entry 0, `+0x3ca4a40` | no mention |
| 1 | edit: `+0x3c8ed68`, table entry `+0x10`, `+0x3ca3b5c` | not used |
| 12 | delete: `+0x3c8ee90`, table entry `+0x28`, `+0x3ca2df4` | no question |

- `flag` is Shift's in Discord too: `+0x39ccc2c` takes it from the window's modifiers (`window+0x43c8`) or the pane's state (`+0x20ce`) [V].
- **Reply** [V]: mention = not flag and not your own message; the mention toggle is left out in a DM or group (channel types 1, 3, 18) and for your own. That is Vencord's rule. A message that isn't in the pane's list: nothing happens.
- **Edit** [V]: finds the message in the pane's list, asks Discord's own "may edit" (`+0xa8fb14c`), and does nothing if the answer is no.
- **Delete** [V]: flag 1 starts the delete task (`+0x3b06c8c`) at once; flag 0 opens the question unless the message had failed to send. The task is the one MessageLogger's `own_delete.rs` already knows (`+0x3b8f724`).
- The first argument is only borrowed and the rest are numbers, so nothing changes owner [V]. The function takes the cache's lock itself: never call it with the lock held.
- The table is at `+0x19f50050` (data); `install` checks the three entries and the jump table as well as the code.

The pane must be updated by gpui while it runs. `question::with_pane` does that the way Discord does from a row (`+0x3a07120`: the weak handle, then `+0xa9e7b14`).

## From the clicked row to its chat pane [V]
```
row view +0x88   message id
row view +0x120  -> shared cell; +0x28 -> counted pointer to the row's part (contents from +0x10)
part +0x28       byte: 1 = a pane's handle follows
part +0x30       gpui handle: id (2 x u32), map, type (2 words)
part +0xa8       weak pointer to the pane's state, the same one as pane +0x1aa0
```
- Made in the pane's list, `+0x3bf45f8` (list.rs:2232): the pane's own handle and state go in there. The row view's draw (`+0x39491c4`) and the list end that pointer with the same function, `+0x395adbc`, so it is the same type.
- The type is `937a9962871a7551 c3598759dffd884c` (ChatPaneView), the value `+0x3af7944` compares with before it uses this handle.
- Vinny asks for all of it: the message, the byte, the type, a live entity, the pane's state equal to the row's, a channel. Pinned messages, search results and previews have no pane there, so a click on them does nothing [G: which byte each of them has wasn't followed].

## The facts
| Fact | From | |
|---|---|---|
| channel | `pane+0x8` | [V] |
| guild | the channel's record, `emoji_facts::where_to` | [V] |
| you | cache `+0x3870` (2: nobody), `+0x3898`, as `+0xa8fbe7c` reads them. The cache of the pane's own account: `+0x3d06ea0(cx)`, `+0x9567018` | [V] |
| mine, my_app, replyable | the message as Discord's own JSON (`cached_messages`): `author.id`, `interaction_metadata.authorizing_integration_owners["1"]`, `type`, `flags` | [V] the fields are written; [G] a user id is what "1" holds |
| sent | `+0xc657788(cache, &message)`: 0 sent, 1 on its way, 2 failed. It reads only the ids at `+0x1e8` and `+0x1f0`, so it gets an otherwise empty message | [V] |
| editing | the state's `+0x1cb0` (message) if its `+0x1cb8` (editor, u32) isn't 0, as `+0x39dc4bc` | [V] |
| deleted | `message_row::kept_delete`, for the account on screen | |
| can_send, can_manage | `+0xe162300`, bits 11 and 13; Manage Messages in servers only | [V] |

- **Types you can reply to**: Discord's "may reply" (`+0xe22acf4`) takes 0, 7, 19, 20, 23 to 25, 32 to 42, 45, 46 and 69, without the ephemeral flag [V]. It is a longer list than the four types in older write-ups.
- **Threads**: the same function asks for bit 11 (Send Messages) in every channel, threads too, so the bits Discord works out for a thread must have it there [V that it asks, G that the bits are mapped].
- No facts at all (the click does nothing): the row, pane, account, server, editor or deleted state can't be read; the message isn't loaded in that channel; or MessageLogger has kept deletes and the pane's account isn't the one on screen.

## Forget
MessageLogger's own "Clear history" hover button, clicked by code: `native::hover_buttons(message)` gives its tag, `native::hover_click` runs it on Vinny's thread. The plugin drops its record, the look is reset and `forget.rs` removes Discord's copy. If the buttons aren't known yet (5 ms wait) that click does nothing and the next one works.

## Hashes
All in `CALLED` and `RELIED_ON` in the file, checked at start and by the ignored test `this_is_the_discord_it_is_for`. The main one: `(0x3af9fdc, 0x3afa4c0, 0x91903aaafe7f7bf6)`.

## To check on screen
1. Edit, reply with and without Shift, reply to a bot, delete of your own: does each happen, and does the text box have the focus afterwards (the mouse release is still being handled) [G: yes].
2. A reply in a DM has no mention toggle. Someone else's message in a DM can't be deleted.
3. A kept delete disappears for good. An open editor: a double click in it leaves it alone.
4. If nothing happens, the log says why once per reason: `message clicks: ...; nothing is done`.
5. With lldb: break at base + `0x3af9fdc`; `w1` is 0, 1 or 12, `x2` the message, `w3` the flag; `[x0]+0x8` is the channel.

## Differences from Vencord
- A message that isn't loaded in the channel, or whose facts can't be read, is left alone; Vencord would still try.
- Discord asks "may edit" once more, so an uneditable message of yours (a call, a voice message) stays as it is.
- NoReplyMention isn't in Vinny, so its setting isn't asked.
- As in Vencord, a delete isn't checked against the types Discord never deletes; Discord's server refuses those.
