# Message plugins: NoBlockedMessages

Stable 2.0.102170. [V] read in the binary, [G] a guess. **No message has been seen hidden yet:** nobody is blocked. Normal chats draw as before with it on.
Code: `crates/loader/src/no_blocked.rs`, `crates/vinny/src/plugins/no_blocked_messages.rs`.

## What Vencord does

- "N blocked messages" and, with `applyToIgnoredUsers` (on), "N ignored messages" draw nothing. The messages stay in the store.
- `ignoreMessages` (off): MESSAGE_CREATE from such a person is skipped in the message store and the read states.
- There is no option for replies to blocked people any more. Vinny's old "Also hide replies" is gone too.

## What Discord does [V]

- Each chat row says whether its author is blocked (row `+0x6c5`), ignored (`+0x6c6`) or of another kind (`+0x6c9`). Discord sets this for the list's own account, so Vinny doesn't have to ask who is blocked.
- `+0xa7b8344(rows, count, index)` finds a row's group: neighbours of one kind. A day or "New" divider starts a new group. Answer: first row, the first row's message id, length, kind (1 blocked, 2 ignored, 0xff none).
- All rows stay in the list. The first row of a closed group draws its divider and the line; the others an empty box. The pane keeps the ids of opened groups.
- A jump into a group opens it.
- While a page changes, another function draws the old rows (`+0x3b7feb0`).

## What Vinny does

| Hook | Range and hash | While a group is hidden |
|---|---|---|
| the group of a row | `0xa7b8344..0xa7b84c8` `a2c11b41f5b197c9` | for the old rows and the keyboard's steps: closed, with an id no message has (bit 63); for the old rows also "not the first" |
| a row's drawer | `0x399ac8c..0x399c8e4` `9ec40cc0354ebb7a` | gets a copy of its arguments with that id, so an opened group is closed too |
| the line's drawer | `0x3c27414..0x3c288d0` `7f83e127bf7f16d4` | an empty box |

Relied on, also checked: `0x3b8c548` (makes the rows), `0x3954398` (runs the drawer), `0x3a63a64` (calls the line's drawer), `0x3b7feb0` and the callers below that are marked "closed"; their ranges and hashes are in `no_blocked.rs`. The ignored test checks all of them, and that each return address follows a call to the group function. If one differs nothing is hooked and the log says so.

The switches are read at each draw, and a switch redraws the windows.

**`ignoreMessages`:** an event can't be left out, so the MESSAGE_CREATE becomes a MESSAGE_UPDATE with only `id` and `channel_id`. Those are the only fields it needs [V, `inject.rs`]. That Discord skips an update for a message it doesn't have is [G], but the gateway sends such updates all the time. Who is blocked or ignored comes from `friends.rs`, kept for each account by its id, with the plugin off too. "Ignored" is `user_ignored` on a relationship (public docs; the name is in the binary [V]). No other plugin sees such a message.

## Cases

- **Only messages from blocked people loaded:** an empty chat with its dividers. Discord itself draws such a group as one line, so it must already cope with a page that short; whether it then loads older ones by itself is [G].
- **Dividers** belong to the group's first row and stay, as in Vencord. While a page changes, a hidden group's divider is missing for that moment.
- **A jump to a hidden message** lands there and shows nothing. It opens the group in Discord's own list, so the group is open once the plugin is off.
- **Replies to a blocked person** stay, with Discord's own "Blocked message" quote.
- **Threads** use the same list.
- **MessageLogger:** a kept delete from a blocked person is an ordinary row in the group, so it is hidden too. With `ignoreMessages` MessageLogger never gets the message.

## Differences from Vencord

- `ignoreMessages` needs no restart.
- With `ignoreMessages`, a message kept out comes back once Discord loads that history again, and is then only hidden. The same in Vencord.
- The other chat view (`topical_nav.rs`) has its own groups: the line is hidden there, but a group opened before stays open.

## Unsure

- Nothing was run in Discord: heights after a switch, loading older messages, and keyboard steps need a look.
- A group with a divider is a stop for the keyboard, as it is in Discord with a closed group.
- What `+0x43b7754` collects is only partly read. It is nothing the chat draws itself.

## Who asks for a row's group (all 26 calls) [V]

"Closed": while the group is hidden the answer has an id that is never in the opened set (`STEPS`).

| Caller | For | Answer |
|---|---|---|
| `+0x3a5b394`, `5b590`, `5b78c`, `5b988`, `+0x3b0858c`, `0870c`, `0888c`, `08a0c`, `+0x3b319c4`, `31b3c`, `31cb4`, `31e24` | the keyboard's steps | closed |
| `+0x3b7feb0` | the old rows while a page changes | closed, and not the first row |
| `+0x379c33c` (`cards.rs`, `list.rs`) | what is kept for cards; a closed group's is dropped | closed |
| `+0x3992984`, twice (`shop_embed_near.rs`) | loading shop embeds near the screen | closed |
| `+0x3a2c2e4` (`focus.rs:252`) | keyboard steps by what is on screen | closed |
| `+0x3beba20` (`focus.rs:586`) | where the keyboard goes when its message is gone | closed |
| `+0x3b8c548`, `+0x39cc5a8` | the row drawer's arguments | Discord's; the drawer hook closes the group at each draw |
| `+0x399a1c8` | may the line be opened (its click); doesn't read the set | Discord's; the line isn't drawn |
| `+0x3c2119c` | opening and closing; doesn't read the set | Discord's; as above |
| `+0x3bf0d14`, `+0x3c78140` | jumps: they put the id in the set | Discord's: a marked id put there would open the hidden group |
| `+0x3cb7bb0` | rows compared (`+0x39562e8`) with the arguments kept by their views | Discord's: a marked id would never match |
| `+0x43b7754` | a list its caller `+0x3a339e8` filters by the set | Discord's: kept until the messages change, so a mark would outlive the switch. An opened hidden group still counts as open here |

RELATIONSHIP_UPDATE reaches `friends.rs`: `gateway::read_batch` takes events of any name, `ready::settle`, `server_names::add` and `own_removal::mark` pass it on as it is, and `Vinny::gateway` gives every event to `friends::seen` before it asks what plugins want.
