# Who Reacted (WhoReacted)

Discord stable 2.0.101989. Code: `crates/loader/src/who_reacted.rs`, `crates/vinny/src/plugins/who_reacted.rs`. [V] read in code, [L] seen live, [G] guess.

## What Vencord does [V]
- Pictures of who reacted in each reaction, after the count. Four settings: Clickable Avatars (on), Reaction Limit (1 to 10, 8), Reactor Limit (0 = always), Disable Read Only Channels (off).
- Asks for up to 100 people per reaction, one request at a time, 250 ms apart, each reaction once. Leaves out people Discord doesn't know, and blocked ones only while NoBlockedMessages is on.

## Discord's code [V]
| What | Where | Notes |
|---|---|---|
| Row of reactions | `+0x23433e0` | ctx, &message, .., app in x6. Message id +0x1e8, different reactions +0xe0. `*(ctx+0x58)+0x10`: session's name +0x108/+0x110, channel +0x118 |
| One reaction | `+0x676e99c` | message id, &props, &parts |
| Emoji and count into its box | `+0x66a2194` | box, &content -> box; one caller; props = content+0x2d0 |
| Props | | custom +0, id +8, name +0x30/+0x38, count +0x110, super +0x114, mine +0x115 |
| Click on a box | `+0x7f44228` | box, a 0x88-byte message; the reaction's own is 110. Vinny's is 171 / variant 62 with kind 0xfd, caught in `hover_bar.rs` |
| Pile of avatars | `+0x9813c54` | &pile (0x58 bytes, moved in), colour table; size 0 = 16 px |
| List of who reacted | client+0x8e80, lock +0x8e78 | get `+0xc4097d0`; key {emoji or `name:id`, message, super}; follows people adding and removing |
| Asks for it | `+0x235019c` | pane, &reaction, &context; three people; stops the app without a session for the view |
| Stores the answer | `+0xc433668` | the key comes first in its argument |
| Picture's address for a user | `+0x94c75d0` | also the server's own picture; a default one for people it doesn't know |
| Users | cache+0x3a90 | get `+0xe0e7e80` |
| Profile at the mouse | `+0x2855298` | session's name, app, {in server, server, user} |

## How Vinny does it
- Drawing only uses what is ready. After the draw, on the main thread, Vinny reads Discord's list and draws again if something changed.
- Discord's asking finds its session by a view. The row's context has one at +0x30, and `+0x9586634(id, version, app)` gives the session [L]. Vinny asks only if that is the session the row names.
- Discord asks for three people. With the plugin on, that is four.

## Differences from Vencord
- At most 4 pictures, then "+N", as the owner asked. Vencord shows up to 5.
- Discord is asked for 4 people, not 100. If one of the 4 removes their reaction, 3 pictures and "+N" stay.
- Blocked people are shown, also while NoBlockedMessages is on.
- The reactions at the bottom of a forum post and on the cards in a forum's list have no pictures [L]. Discord draws them with its own code (`forums/src/chat/post_bar.rs`, `+0x218ec64`; `forums/src/nav/forum_card.rs`), not the row Vinny hooks, and beside the chat there is little room before "Follow". Vencord changes Discord's one reaction component, so it probably shows them there [G].
- The chat's timeline view draws its reactions its own way and has no pictures.

## Learned [L]
- When a new kind of reaction takes a message over or under the Reaction Limit, Discord draws only the new one. Vinny asks for a redraw then.
- Settings changed from the command line arrive within 2 seconds (Vinny's storage check), not at once.
- The pile has no room beside it here: the first picture starts at 0, the next ones 13 px apart (16 px, 3 on the next).
