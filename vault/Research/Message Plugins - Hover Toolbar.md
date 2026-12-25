# Message plugins: the hover toolbar (QuickMention, MoreQuickReactions)

Two buttons-and-emoji plugins on the bar that shows over a hovered message. Discord Phoenix stable 2.0.102170, macOS arm64. The bar itself: [[Hover Toolbar]] and [[Port 989 Rows]].

`[V]` = read in the code, `[G]` = a guess. `[L]` = seen live. Both were seen on screen on 2026-12-25 ([[Message Plugins]]). Ranges are (start, end, FNV of the code).

## MoreQuickReactions

Vencord: one setting, `reactionCount`, "Number of reactions (0-42)", default 5. It changes `.slice(0, 3)` to `.slice(0, reactionCount)` in the hover bar only. The message menu's row is not touched, so neither does Vinny.

### Where the three is
- `(0xc6d90a8, 0xc6d9240, 0x37b9a775b62d1f35)` makes the list [V]. It takes your most used emoji from `(0xc6d8d58, 0xc6d90a8, 0xbe204fbfa932da6b)`, filters them, adds from three fixed emoji if there are fewer than three, and ends with `take(3).collect()`.
- That last step is a function of its own, `(0xc69a5fc, 0xc69a6f4, 0x59d9a338ce493edf)`, with the number at +0x20 of its argument. Only the function above calls it [V].
- The source has a 42 in it (`+0xc6d8eb0`), the same as Vencord's maximum: at most 42 emoji [G on what exactly it caps].
- The message menu has its own lists (`+0xc6d9248` takes 12, `+0xc6d94f8` takes 4) [V].

### From the list to the bar and back
- `(0x6586068, 0x65861c0, 0xc51f09234efcc89f)` calls it for the chat's cached value (`HoverQuickReactions`), which is only made anew when its inputs change [V]. `chat/modal.rs` (`+0x399d400`) calls it directly for the messages shown there.
- The chat keeps its own copy: `(0x3a10b88, 0x3a10d3c, 0x9493001671cc6dc1)`.
- `(0x67536d0, 0x6754888, 0x45973d28394ea071)` hands (pointer, length) to `(0x66f7a34, 0x66f7c80, 0x09ec3327105faa09)`, x3 and x4. That makes one 0xf0-byte item per 0x50-byte emoji, in order, dropping none [V].
- `(0x65c0cec, 0x65c1718, 0x290459f5ff316148)` draws every item. With no items the divider is left out too [V].
- A click is `MessagesMsg` variant 61: message id at +0x10 and the item's place, one byte, at +0x18. The chat's handler `(0x3d2a910, 0x3d2dabc, 0xca73d030dc9f85fe)`, at `+0x3d2b74c`, looks the place up in a list of 0x50-byte emoji, checked against its length, and does nothing past the end [V]. That this is the chat's own copy above is inferred from its shape [G].

### What Vinny does (`quick_reactions.rs`, `hover_bar.rs`)
- `take` is replaced: 3 becomes 42.
- The bar's builder, which `hover_bar.rs` replaces anyway, sees a shorter length (+0x10 of its properties) while it draws: the setting's number, or 3 when the plugin is off. Then the length is put back, so the row keeps and frees the whole list.
- The cut has to be that late. The chat caches the list, and each row makes its bar's properties once; the later update (`+0x66f7c80`) never touches the emoji. The first version cut when the properties were made, and an open chat kept its old number [L].
- The list is therefore long with the plugin off too. It costs about 0.1 ms for each new row instead of 0.015 [L].
- Without `hover_bar.rs`'s hook the list stays Discord's three.
- The bar always gets the start of the list, so a place in a click means the same emoji [L].

### Differences from Vencord
- With fewer than three used emoji Discord fills up with fixed ones; Vinny can then show up to three of those as well. Vencord shows none below three.
- The setting is a text box, as the settings page can't edit numbers. Anything that isn't a number counts as 5; others are held to 0–42.
- Shift, or ShowAllMessageButtons, hides the quick reactions, as in Discord and Vencord.
- Many reactions in a narrow window: nothing in the bar shortens itself, so a wide bar runs over the left edge of the chat [L].

## QuickMention

Vencord: a button "Quick Mention" with an @ in a circle. Not there if the channel is in a server and you may not send messages. A click inserts `<@author id> ` at the caret. MessageLogger's style hides it on a deleted message.

### What Vinny does (`quick_mention.rs`, `hover_bar.rs`)
- The button is one of the hover bar's plugin buttons (`HoverIcon::Mention`), with Discord's icon `At`, number **0x26** in its icon list [V].
- Author and permission are read from Discord's cache by a thread of Vinny's own: `cached_messages::message`, then `emoji_facts::where_to` and Send Messages. Never in the draw, because Discord ends itself if a thread takes that lock twice. The first draw waits at most 5 ms; later answers redraw the row. Asked again on each new hover.
- The click is caught in the bar's three deliver hooks, before Discord's handler, on the UI thread. The row view gives the chat pane (`message_actions::pane_of`), and `timestamp_picker::in_box` puts the text in that pane's box and focuses it.
- It hooks nothing itself, and works with SendTimestamps and MessageClickActions off: it only uses their code.
- Not shown on a message MessageLogger draws as deleted, nor on rows outside a chat (pins, search), which have no box.

### Unsure
- Threads: Vencord asks for Send Messages, not Send Messages in Threads. Vinny asks for the same bit, from Discord's own calculation. Whether that gives the same answer in a thread wasn't checked [G].
- That the row view found while the bar draws is the one a click needs: it is, seen live [L].
- Each insert leaves one weak count up in the box, a few bytes, as the timestamp picker does.
- Translate's and ViewRaw's buttons do show on kept deleted messages; Vencord hides them there. Not changed here.
