# Name plugins: the chat's name line (UserMessagesPronouns, MessageLatency)

What plugins add to the line with a message's name and time. Discord Phoenix stable 2.0.102170, macOS arm64. Rows and their boxes: [[Port 989 Rows]].

`[V]` = read in the code, `[G]` = a guess. What was seen on screen: [[Name Plugins]]. Ranges are (start, end, FNV of the code).

## Discord's name line

- A chat row is drawn by `(0x39491c4, 0x3949c1c, 0x8c390bdee95530ba)` and built by the row renderer `(0x674fd74, 0x6753124, 0xc6e2322df17b85e4)` [V]. The renderer gets a table of the app's functions, `+0x19f53cd0` [V]. Slot +0x50 is the normal layout's name line, slot +0x58 the compact one's:
  - `(0x3ae6498, 0x3ae6e3c, 0x99fce65b12b6cb7b)`, called from `(0x6699ff0, 0x669a98c, 0x1ca5e8893661d459)`
  - `(0x3ae5898, 0x3ae630c, 0x643f25cb75df4a2e)`, called from the renderer at `+0x6751780`
- Trap: `(0x661e1a8, 0x661e9fc, 0xc0452d3851b7221b)` looks like the name line ("message-author-", "message-header-") and was hooked here first. No chat row reaches it: its callers go up to `+0x35a0ddc` and `+0x367b4dc`, other views [V]. Which ones: not looked into.
- Both functions make the parts, then hand them to a function only they call: x0 the text sizes, x1 the row before the name, x2 the name's box, x3 a list of what follows. All boxes are moved in; 0 in the list is left out [V].
  - Normal: `(0x3ae5724, 0x3ae5898, 0x59e689fbb222b99e)`. The row: timeout icon, role dot. The list: badges (role icon and the like), bot tag, time, one more.
  - Compact: `(0x3ae55ac, 0x3ae5724, 0x351f0d9f5a37da38)`. The row: time, one more, bot tag, timeout icon, role dot. The list: badges, one more, a space.
- The message's id is in the caller's frame: 0x350 before the sizes in the normal layout, 0x1c in the compact one [V]. The callers' hashes cover this.
- Each part in the list is in a row of `(0x661c070, 0x661c104, 0x1a1fabe889c7e327)`: flex, items on the baseline, 22 px high, keeps its width [V]. The name has 4 px behind it, the time 4 px before it [V].
- The time: 12 px in `chat-text-muted` (normal), 11 px in `text-muted` (compact) [V].
- The name's text is `+0x3ae4b88`, the timeout icon `+0x666d930`. Vinny touches neither here.

## What Vinny does (`name_line.rs`, `name_extras.rs`)

- Replaces the two functions that get the parts. Extras go: before the row (normal) or at its end (compact); at the end of the badges; behind the time (normal) or right behind the name (compact), as in Vencord.
- With no plugin of `CHAT_PLUGINS` on, a hook reads one flag and calls Discord's own.
- ShowMeYourName's second name comes first behind the name, in both layouts. Badges in a box of Vinny's need align-self: center.
- A plugin adds itself with a line in `CHAT` and, if new, its name in `CHAT_PLUGINS`. Its decorations get 4 px before them from the hook.
- Pictures stand in the middle of the line (align-self: center, `(0x695fd44, 0x695fd94, 0x2b691ee554a15f25)`), texts on its baseline.
- Who wrote a message, in which channel and server: a thread of Vinny's own asks Discord's cache once per message (`cached_messages.rs`) and has the windows drawn again. So extras come a few milliseconds after a channel opens. A draw never touches the cache.

### An extra's box

- A text is one of Discord's boxes. A picture with several colours is an SVG file of Vinny's (`name-icons/` in Vinny's folder), drawn by gpui inside such a box: `(0x66605b4, 0x666067c, 0x07601ea2cb1e50d4)` makes a part from a function, as for the role icon [V]. That gpui draws the file sharp and in its colours: [G], as Discord does it with its emoji.
- Tooltip: `(0x7f0b7a4, 0x7f0b8d8, 0x21972e6a0f07dd4c)`, above, after 0.75 s, as the time's [V].

## UserMessagesPronouns

- Vencord's two settings, defaults and tooltip ("Pronouns"). Not for bots, webhooks, system users, AutoMod's messages (type 24), or people without pronouns.
- The loaded profiles are at +0xb040 in the cache ([[Menu Plugins - Raw]]). In a record: the server's part at +0x290 (first word 2: none), a pointer to the counted own part at +0x480. In either, the pronouns are an optional string at +0x70 [V]. From their serializers: `(0xe671214, 0xe6714f0, 0x49fb2e5f96933d59)`, `(0xe684378, 0xe684464, 0x05c935a10f5ad75f)`, `(0xe684820, 0xe684910, 0xbd48768da472dee4)`, `(0xe671ef8, 0xe67226c, 0x6b4e23e564e765fd)`.
- The server's pronouns come first, then the user's own.

Differences from Vencord:
- Only people whose profile Discord has loaded (you opened it, or Discord did). Vencord asks Discord's server for the rest; Vinny makes no requests.
- A profile loaded later shows within 3 seconds: the drawn people are read again that often while the plugin is on.
- In the compact layout Vinny uses `chat-text-muted` too, not the compact time's `text-muted`.

## MessageLatency

- Vencord's four settings, limits, colours and tooltips, with old Android clients (17 days off) and clocks that are ahead.
- The nonce comes from MESSAGE_CREATE, so only messages that arrive while the plugin is on. The last 2000 are kept, also when a setting changes.

Differences from Vencord:
- Messages that came while the plugin was off have no bars. Vencord has the nonce of every message received since the start.
- In the compact layout the bars are behind the timeout icon, not before it.
- They stand in the middle of the line. Vencord puts them 1 px under the baseline.

## Unsure

- Pinned messages and search results: extras only if they use the chat's rows and the message is loaded in its channel.
- A message Discord's cache doesn't have when it is drawn (one you are just sending) is asked for again at a later draw, at most once a second.
