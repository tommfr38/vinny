# Name plugins: names and timeouts (ShowMeYourName, ShowTimeoutDuration)

Two plugins on the header of a chat message. Discord Phoenix stable 2.0.102170, macOS arm64. Code: `show_name.rs`, `timeout_left.rs`, and `name_facts.rs`, which both use.

`[V]` = read in the code, `[G]` = a guess. What was seen on screen: [[Name Plugins]]. Ranges are (start, end, FNV of the code).

## ShowMeYourName

Vencord replaces the text of the author's name: "username (nickname)" with the second part muted, four modes, three ways to use friend nicknames, display names instead of usernames, and reply previews as an option.

### How Discord draws the name
- `(0x3ae4b88, 0x3ae5500, 0x23bb81511c53e279)` makes the name's box [V]. Only the compact header `(0x3ae5898, 0x3ae630c, 0x643f25cb75df4a2e)` and the normal one `(0x3ae6498, 0x3ae6e3c, 0x99fce65b12b6cb7b)` call it. It flows its children like text: a second box put into it lands under the name or, one box deeper, over what follows the name [on screen]. It gets: message id, the name as an `Arc<str>` (moved in) and its length, the colour, what a click does, a ready styled name or 0, the hover text, an alternative text and its length, the theme.
- The name it gets is already Vencord's `author.nick` [V]: `+0xc645308` gives the server nickname, in a DM or group the friend nickname, else the display name.
- `(0x3b344dc, 0x3b345b0, 0x3c35995704fb5534)` is the first step of making the box clickable. Only the function above calls it, after the text went in [V].

### Reply previews
- `(0x6618b08, 0x661afdc, 0x3467cfa6306db291)` makes the preview [V]. Nine arguments, the last on the stack. x1 is the reply: author id at +0x8 (if bit 0 of +0x0), name `String` at +0x78, "@" before it if +0x312 is 1. x2 is the id of the message that replies.
- The name goes through one of three functions [V]: plain `(0x65ba808, 0x65baa08, 0xf05e77816b1b8cac)`, with a display name style `(0x64ee664, 0x64eea1c, 0x0c6a05d4695caeb1)`, with a server tag `(0x665a914, 0x665aa20, 0x3f42a7ef516d2c71)`. If the styled one gives 0, Discord draws the name plain.

### What Vinny does
- Hooks the name function, the preview and the three text functions. The name function gets another first part. The second part, in `text-muted`, is put behind the name when the line is put together ([[Name Plugins - Chat]], `name_line.rs`), so a click on it does nothing and it has no underline. Vencord's is part of the name.
- The three text functions change something only while a preview is being made, only for the name, and only with `inReplies` on.
- Decided at every draw. A switch or option change draws the windows again at once.
- Discord's messages, users and members are never written to.

## ShowTimeoutDuration

Vencord: at the timeout icon, "<countdown> timeout remaining" next to it (default), or Discord's "time remaining" sentence as its tooltip.

- `(0x6776d04, 0x6777030, 0x9e7aaed325e20c8b)` makes the icon with its tooltip, for every layout [V]. Vinny hooks only this.
- `(0x9aa52e4, 0x9aa5300, 0xfacf7b2a2f51bcf7)` sets a tooltip and lets the old one go [V]. Vinny calls it again on the finished icon.
- The tooltip's sentence is Discord's text `GUILD_ENABLE_COMMUNICATION_TIME_REMAINING`, "{username} has $[](countdown) remaining in timeout.", found as TypingIndicator finds its own. Trap: `(0x90fe8e8, 0x90feaac, 0xdd653bef6d4a1c16)` writes it too, but gives a list of styled parts, not a text [V, on screen it read "to"]. Discord uses it in its "Remove Timeout" dialog (`+0x781a67c`).
- `(0xde9ee6c, 0xde9eec4, 0x291bc5eaccd4cc1d)` writes the countdown, never less than one second [V], as Vencord's `stopAtOneSec`.
- `(0xe1a4600, 0xe1a4654, 0xdf7f5ee5d7c02f17)`: until when a member is timed out [V].
- Discord's own countdowns are drawn again by a timer of their dialog. Vinny has a thread that draws the rows with an icon again once a second. It runs only while an icon was drawn in the last 2.5 seconds.

## What both ask Discord's cache (`name_facts.rs`)

- A draw may not take the cache's lock, so one thread of Vinny's asks: the message, its channel, the user (`who_reacted::USER`), the member `(0xca4d360, 0xca4d454, 0x93d8ffd42b3660a7)`, the friend nickname `(0xe1ea010, 0xe1ea10c, 0xb20195e5aaa014c8)`, the timeout, and Discord's language `(0xde975b8, 0xde9765c, 0x50b678c15add09b8)`, which it gives back with `(0xe2222a0, 0xe222470, 0x94ceeb6c1ab0417a)`.
- The first draw waits 5 ms at most. If the answer is late, Discord's name is drawn, then the row is drawn again. One wait in vain stops all waiting for half a second.
- Asked again when drawn and older than 30 seconds (names) or 10 seconds (timeouts). At most 2048 answers are kept.
- Streamer mode is bit 0 of `(0x84c43dc, 0x84c4454, 0xb5235f7f0135d35f)` [V]. It may take the cache's lock, so it is asked on the main queue outside a draw, once a second while names are drawn. Until the first answer names stay Discord's.
- Nothing is asked of Discord's servers.

## Differences from Vencord

- `fallback`: Vencord uses the friend nickname if `author.nick` is empty, which it practically never is. Vinny does what the label says: the friend nickname if they have no nickname on the server.
- A name with a display name style loses the style when another name comes first, as the style has the old text in it. When the first part is Discord's own name the style stays.
- In a preview with a server tag the second part comes after the tag. Vencord has it before.
- A username or friend nickname that changes shows after up to 30 seconds. After streamer mode is switched on, the full username can still show until the next draw (up to about a second, longer if nothing is drawn).
- The tooltip's text is made when the row is drawn. Whether an open tooltip counts down wasn't checked.

## Unsure

- Whether a role's gradient comes in as the ready styled name [G]. If so, it is gone too when the username comes first; the role's plain colour is used then.
- How the second part sits next to a very long name in a narrow window [G].
- A second message renderer (`+0x67b0a08`, name `(0x6692e68, 0x6693230)`) has its own names. Which view it is wasn't found, and its names don't change. It uses the same timeout icon, but the countdown is only drawn again there when Discord does.
- A message Discord doesn't have in its cache (perhaps in search or pins) keeps Discord's name and icon.
