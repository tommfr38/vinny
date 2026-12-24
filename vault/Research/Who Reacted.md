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
| Post's bar: which fit | `+0xc655844` | list, how many, how many fit. The number comes from `+0xc655ad8`: (width - 280) / 58, or 3 before it was measured. The row comes right after |
| Post's bar: its box | `+0x213c12c` | (name, length 18, ..), called only by the bar `+0x218ec64` ("post-reactions-bar"). Vinny gives it another name of the same length when its pictures change |
| A card's reaction | `+0x2188ac8` | card (post id +0x318), &entry (as in the bar's list), context (view +0x38), window, app |
| Its pill, made and drawn | `+0x20fd3ec`, `+0x82960f8` | found again by its element id (+0xa8). The count is added in `+0x8004578` |
| Card in a forum shown as a list | `+0x20d2a58` | (forum, which, window, context: app, then view). Other code than the gallery's cards, made of the chat's boxes |
| Its reaction | `+0x212ef30` | (post, &entry of 0x98 bytes, view, app) -> box. The entry starts as the bar's; count +0x88, +0x8d the unused default one, +0x8e super |
| What is pressed there | `+0x207bc20` | (window, app, &handler, &message). Forum messages, 0x60 bytes, attached by `+0x216e79c`; first word 0 or 1 = react |
| Session of a window | `+0x95a0d48` | window, app. Name: a session number +0x30 (not the account), `+0xbd1d5f0`(session+0x20). The account: `gateway::account_of` of the client in session+0x20 |
| Profile at the mouse | `+0x2855298` | session's name, app, {in server, server, user} |

## How Vinny does it
- Drawing only uses what is ready. After the draw, on the main thread, Vinny reads Discord's list and draws again if something changed.
- Discord's asking finds its session by a view. The row's context has one at +0x68, in a chat and in a forum post's bar (+0x30 is a view only in a chat), and `+0x9586634(id, version, app)` gives the session [L]. Vinny asks only if that is the session the row names.
- A post's bar draws the same row on one line. Vinny shares out the room Discord's rule leaves: pictures first, from the first reaction on, then "+N" (`allot`). Super reactions there may have none when it is narrow.
- Under one name Discord keeps where each reaction in the bar stood, so a gap stayed when the pictures went, and reactions were placed by old widths when they came. A new name plus a second draw fixes both [L].
- A card's reaction is drawn with gpui's own boxes, so Vinny builds its pictures with `ui.rs`.
- In a list's card a picture sends a forum message with a first word of Vinny's own (`LIST_CLICK`). Vinny catches it in `+0x207bc20`, the only way to Discord's handler [V], and Discord frees nothing for it. Seen: one click sends only that message, no reaction [L].
- Discord asks for three people. With the plugin on, that is four.

## Differences from Vencord
- At most 3 pictures, then "+N", as the owner asked (first 4, changed the same day). Vencord shows up to 5.
- Discord is asked for 4 people, not 100: one spare. If two of them remove their reaction, 2 pictures and "+N" stay.
- **Hide Blocked People** (off) is a fifth switch, Vinny's own: Vencord leaves blocked people out while NoBlockedMessages is on, but no plugin of Vinny's needs another. They are left out of "+N" too, as far as they are among the 4 people asked for; the spare moves up. Who is blocked comes from the gateway (`friends.rs`). Until 2026-12-24 it asked for the blocked people of a session number and so hid nobody. Now it asks the session's client for its account when it looks (`blocked_by`), for chat, cards and lists alike. Seen in a test build that added people to the real account's blocked ones [L]: chat 193 from "+190" to "+189", a gallery card's 30 from "+27" to "+26", the spare moving up; list cards with 1, 3 and 2 people showed 0, 2 and 1. Seen before that with one person taken as blocked in a test build, on and off at once [L]; the owner's account has nobody blocked as far as Vinny knows, so not with a real one.
- A forum card only knows its own reaction, so the Reaction Limit counts 1 there until the post was opened.
- A super reaction's emoji in a post's bar is sometimes missing until the post is opened again. Discord does this too with all plugins off [L]. About as often either way: 1 of 6 times Vinny rebuilt the bar, 1 of 4 openings with all plugins off (few tries).
- The chat's timeline view draws its reactions its own way and has no pictures.

## Learned [L]
- When a new kind of reaction takes a message over or under the Reaction Limit, Discord draws only the new one. Vinny asks for a redraw then.
- Settings changed from the command line arrive within 2 seconds (Vinny's storage check), not at once.
- The pile has no room beside it here: the first picture starts at 0, the next ones 13 px apart (16 px, 3 on the next).
