# CustomIdle, CharacterCounter, PreviewMessage, JumpToTop

Stable 2.0.102170, macOS arm64. [V] read in the code, [G] guess. Seen on screen on 2026-12-27, in a test group.

## CustomIdle (`custom_idle.rs`)
- [V] Set-idle `+0xbc1402c`, its timer `+0xba65640`. The 10 minutes are `movz`/`movk` pairs at `+0xbc128b0`, `+0xbc13554`, `+0xbb43550`.
- [V] NOP at `+0xbc12a9c`: idle no longer forces AFK (Vencord's decouple). NOP at `+0xbb436a4`: waking the Mac doesn't clear idle while "remain" is on.
- [G] What presence shows as idle is the state these write.
- Differences: minutes are a list, not a slider. A shorter time reaches a running timer at its next wake (at most about 10 minutes); a restart applies it at once. The "Exit idle" bar is Vinny's own.
- Check: 1 minute, restart, wait; the bar; "Exit idle"; X.

## CharacterCounter (`char_counter.rs`)
- [V] Discord's long-message counter `+0x3c96298` and its facts `+0x6228ed4`: count and maximum are Discord's own.
- [G] The place of Discord's counter is the message box, so bottom 4, right 11 is inside it.
- Differences: colours approximate Discord's, no colour fade. Not on the announcement composer or the forward box.
- Check: place, colours, a selection, a paste over the limit.

## PreviewMessage (`preview_message.rs`)
- [V] A local `MESSAGE_CREATE` with flags 64, as a command's reply; the author is your user from the cache.
- A waiting file has no address Discord can load. A PNG, GIF or JPEG is served on 127.0.0.1 under a random name (newest 32 kept, while Vinny runs). Other files show as a name and size.
- Seen: Discord loads a picture from such an address (a PNG).
- Differences: WebP and video have no picture; a spoiler isn't marked.
- Check: the eye appears with text or a file only; text; a pasted picture; a dragged picture; dismiss.

## JumpToTop (`jump_to_top.rs`)
- [V] `+0x6fb7a50` builds the header toolbar; its first item function is `+0x6f13d40(toolbar, context)`. The toolbar is a `Div` (items are pushed to it at `+0x40`); the context's fourth word is the workspace's `Context`, its fifth `&channel`.
- [V] `+0x6fc20c4(workspace, channel, message, cx)` is Discord's jump (`jump.rs`): it sets the pending jump at workspace `+0x330`.
- [G] With the channel's id as the message, Discord shows the top and no error.
- [G] `ArrowLargeUp` is the icon nearest Vencord's; the tooltip's place under the button.
- Differences: no arrow in forum posts, as in Vencord. A switched plugin shows or hides at the header's next draw.
- Check: a long channel, a DM, a thread, a forum post (no arrow).

## Seen on screen (2026-12-27)
- CustomIdle at 1 minute: the bar after coming back, X, "Exit idle". Background clicks aren't input to the Mac, so with those the bar comes back at once. The account was on Do Not Disturb, so the idle dot others see was left to the owner.
- CharacterCounter: plain and yellow (over half), and a selection ("1/2111/4000"). Orange and red were left to the owner.
- PreviewMessage: a text, and a PNG waiting to be sent.
- JumpToTop: the arrow, its tooltip, and the jump to the first message, in a group.
- All off again while Discord ran: nothing of them stayed.
- Tested by the owner afterwards, all work: CustomIdle with the status on Online, CharacterCounter's orange and red, JumpToTop in a server channel and a thread.
- Not seen by Claude, seen by the owner (said 2026-12-27): a GIF or JPEG in PreviewMessage.
