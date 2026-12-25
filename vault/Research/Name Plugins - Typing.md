# Name Plugins - Typing (TypingIndicator)

Vencord's `typingIndicator`: who is typing, at the end of a channel's row in a server's channel list. Code: `crates/loader/src/typing_list.rs`, settings in `crates/vinny/src/plugins/typing_indicator.rs`. Stable 2.0.102170. [V] was read in the binary, [G] is a guess. What was seen on screen: [[Name Plugins]].

## How it works
- **Who types** comes from the gateway events Vinny already reads. A server's `TYPING_START` brings the person with nickname, display name and picture, so Discord's cache isn't needed. An entry ends after 10 seconds, with that person's message, or with a new `READY` of that account. Your own events are skipped. Entries are kept for each account; only those of the account on screen are drawn.
- **Where:** `+0x2c80cc4` draws the row of a text channel and of a thread out of Discord's nodes. Its last step on the row's box is `+0x2c917d0 (box, &bool, &channel) -> box`, called from nowhere else [V]. After it Vinny adds one more child, so the indicator stands after the name, the badge and the hover buttons, as in Vencord. The name takes all free room (flex 1), so the child is at the right end [V].
- The caller holds the row in `x20` at that call [V]; the hook reads two bytes of it: `+0x104` muted, `+0x106` selected [V].
- **Muted** is the channel's own mute (`+0xe202324`), without its category or server [V]. That is Vencord's `isChannelMuted`. For a thread it is the thread's own mute (`+0xe17c0f0`) [V].
- The child is a counted object that draws itself with gpui's boxes, like the eye of ShowHiddenChannels ([[Show Hidden Channels - List]]). There is one for each channel somebody typed in (about 100 bytes, never freed).
- **The dots** are Discord's: `+0x962b938 (&id, &colour)` makes them as a forum card does, `+0x99c0400` turns them into an element [V]. In what the first makes, `+0x40` is the gap (already zoomed) and `+0x44` a dot's width (Discord zooms it) [V]. They ask for frames only while drawn, through `+0xa04f7c0`, which NoTypingAnimation holds still.
- **The tooltip** is Discord's sentence in Discord's language. `+0xa19e2f0` gives the texts (counted once more), `+0xa1f8504 (texts + 0x10, key, length)` the sentence with `{a}`, `{b}`, `{c}`; keys `ONE_USER_TYPING`, `TWO_USERS_TYPING`, `THREE_USERS_TYPING`, `SEVERAL_USERS_TYPING` [V]. The marks for bold are taken out. If a translation has something else to fill in, the English sentence is used.
- **Every row gets Vinny's child**, also while the plugin is off. Discord keeps a finished row until something of its channel changes; a window refresh draws the child again but doesn't make the row again [on screen]. So the child decides at each draw what it shows, and nothing takes no room.
- **Drawing again:** all windows once (`window_refresh.rs`), only when somebody starts or stops in a channel whose row was drawn since the last time. Somebody who goes on typing causes nothing.
- **A press** on a picture opens the profile (`+0x2855298`). The pictures keep the press from the row.

## Functions
| Address | Hash | Use |
|---|---|---|
| `+0x2c917d0` | `62b92b2cad2703c3` | **hooked**, the last step on a row's box |
| `+0x2c80cc4` | `33e746a54f2ddce8` | relied on: the row (hooked by ShowHiddenChannels) |
| `+0x5674484` | `94777a2fcd19e352` | relied on: gets muted and selected |
| `+0x962b938` | `81edba719d65f86f` | called: makes the dots |
| `+0x99c0400` | `9fe566f595929727` | called: the dots as an element |
| `+0x99ff418`, `+0x9d28d68` | `d88b55b05e1f66a5`, `d8d2869036bac4c5` | relied on: draw the dots |
| `+0xa19e2f0` | `0008a71431a631de` | called: the texts |
| `+0xa1f8504` | `d8e2d9a830bfc3fe` | called: one text |
| `+0xa19c0d4` | `40a9764f44c3ecde` | relied on: how those two are used |
| `+0x95a0d48` | `ccb03148d529fef4` | called on a press: the window's session |

The node functions are `hidden_channels.rs`'s, the profile's and the strings' are `who_reacted.rs`'s and `translation_row.rs`'s.

## Differences from Vencord
- Voice and stage channels don't get it (people typing in a voice channel's chat). Their rows are drawn by other code, `+0x2c28868`.
- A muted thread counts as muted. Vencord's test only knows channels, so it shows the indicator there.
- A channel that is hidden because its category is collapsed has no row, so no indicator (the same in Vencord).
- After switching the plugin on, people already typing appear with their next `TYPING_START` (Discord sends one about every 8 seconds).
- The names in the tooltip aren't bold. The hand cursor is missing.
- A tooltip longer than 26 characters is 200 wide and wraps, because the list's edge would cut it.

## Unsure
- [G] That a press on a picture never reaches the row. It works that way on a forum card (WhoReacted); a list row is one of Discord's nodes.
- [G] The dots' colour (`text-default`), and whether the tooltip is cut at the top row.
- [G] How much the dots cost: while they are drawn the list is drawn up to 40 times a second.
- A typing event reaches an account only while it is on screen, as far as was seen. Discord sends one's own about 3 seconds after the first letter, and none if the channel is left before that.
