# RevealAllSpoilers

Stable 2.0.102170. [V] read in the binary, [L] seen with lldb or on screen.
Code: `crates/loader/src/reveal_spoilers.rs`, called from `hover_bar.rs` (`deliver`).

Seen on screen 2026-12-27: a click opens one, Cmd+click the message's, Cmd+Shift+click all in the chat; open ones stay open; `||` in a code block is left alone; off = always one.

- A click on a text spoiler is a `MessagesMsg`: word 0 is 171, the variant `0x8000_0000_0000_0002`, word 2 the message's id, u16 at `+0x18` the spoiler's number in the message, from 0 [L].
- Way of a click: `+0x9ea231c` -> `+0x9791aa0` -> `+0x9bea0c0` -> `+0x3d253dc` -> `+0x3d23270` (deliver) -> `+0x3d2a910` -> `+0x3a07674` -> `+0x38e8bf4` -> `+0x39fbadc` -> `+0x3c7d8fc`.
- `+0x3c7d8fc(chat, message, number, cx)` **turns over** (message, number) in the set of opened spoilers (`[chat+0x1aa0]+0x10c8`) and redraws the row; a message not loaded is skipped [V]. Vinny's hook there leaves open ones open.
- Cmd and Shift are read from the event being handled: `[NSEvent modifierFlags]` didn't have them [L].
- How many a message has: at most half the `||` in its text, 800 at the most. A number too many does no harm.

## Differences from Vencord
- Pictures: Vencord's selector is for text spoilers too, but its handler also sits on a picture's spoiler. Here a Cmd+click on a picture's spoiler opens that one only.
- A press through the accessibility API (VoiceOver) takes another way and opens one.
