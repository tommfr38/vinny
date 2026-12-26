# Call Plugins - Timer

**Seen on screen 2026-12-27; what was and wasn't: [[Media and Call Plugins]].** Where this note says nothing was seen, that was before the test.

Vencord's `callTimer`. Stable 2.0.102170, offsets from vmaddr `0x100000000`. [V] read in the binary, [G] a guess. **Status: written 2026-12-26, built and unit-tested, guards match the frozen build. Not seen on screen yet.** Code: `crates/loader/src/call_timer.rs`; settings and format: `crates/vinny/src/plugins/call_timer.rs`.

## How it works
- **Voice panel**: a third line under "Voice Connected" and the channel, in `text-voice-connected`, with digits of one width (gpui font feature `tnum`), 12/16 medium like the channel's line. The time is worked out in `+0x40b76b4` (what the panel shows, called right before the panel is drawn, from both of its callers) and the line is added in the drawer at `+0x7a61e70`, where x0 is "rtc-label-wrapper" with both of Discord's lines in it [V].
- **Hover card**: Discord has the card ("voice-user-popout-card"), for people in a server's voice channels in the channel list [V]. "In voice for TIME" becomes its first child, above the header, as in Vencord. The time is worked out in `+0x7944778`, the line added at `+0x7967e50`, where x0 is the card without children [V].
- **The card without activities**: every place that asks whether there is a card (the hover's start, the opener, the layer, the facts) goes through `+0x7966594`, whose only source is `+0xa9121c0`. When that answers "nothing" and the person's start is known, Vinny answers with an empty record, the one Discord builds itself before throwing it away [V]. The row's own hover code checks no activities [V].
- **The start** is `connected_at` in the voice state in Discord's cache, so it is right for calls that began before the plugin was switched on, and in DMs and groups [V]. The cache is that of the session the panel or card belongs to, so with two accounts the one on screen counts.
- **Ticking**: `+0x7e7621c` is Discord's own clock of whole seconds (`clock_selectors::ElapsedSecs`). It draws the view that asked again when the second changes and goes away when that view stops asking [V]. Vinny has no timer.
- **Off**: the probes do nothing and `+0xa9121c0` gives Discord's answer. Switches and settings take effect at once.

## Functions
| Range and hash | What |
|---|---|
| `(0x40b76b4, 0x40b8088, 0x9e0e8ba7c60ab648)` | `(_, session, channel, .., [sp] window, [sp+8] app)`. **Probed** [V] |
| `(0x7a612d0, 0x7a62aa0, 0x9c82d6ff4a8e4af3)` | draws the voice panel. **Probed** at `+0x7a61e70` [V] |
| `(0x3f4ba98, 0x3f4da44, 0x07b3423a25356cc5)` | `(window, app)`: the card's layer. **Probed** [V] |
| `(0x7944778, 0x794536c, 0x862e59a94034de3b)` | `(&[user, server, channel], session, app)`: the card's facts. **Probed** [V] |
| `(0x796684c, 0x7969180, 0x8fe1c4b76879beda)` | draws the card. **Probed** at `+0x7967e50` [V] |
| `(0xa9121c0, 0xa912580, 0xb78e142465b72409)` | `(cache, server, channel, user, streams, _, _) -> 0x50 bytes` (x8; first word -1: nothing). **Replaced** [V] |
| `(0x7966594, 0x796684c, 0xaccdc0ec5c7fdbfe)` | `(&[user, server, channel], &client)`: locks the cache and calls the last one [V] |
| `(0x7e7621c, 0x7e76348, 0xb9169e3442ffb7c3)` | `(session, &element id, start in ms, paused, window, app) -> (has, seconds)`; the session is only borrowed [V] |
| `(0xe164e58, 0xe1651b0, 0x5168f280ebc7bc75)` | `(cache, channel) -> Vec<&state>`, for servers, DMs and groups [V] |

The boxes' functions are listed with their hashes in the code.

## Offsets
- Voice state: has channel `+0x10`, channel `+0x18`, has `connected_at` `+0x20`, `connected_at` `+0x28`, session `+0x30`, user `+0x48`. From the reader of the event (`+0xe71fdc0`), whose error for a double field names it [V]. That it is in seconds comes from Vencord, which multiplies it by 1000 [G].
- The empty record: two lists of capacity 0 (pointers 8 and 16), user `+0x30`, server `+0x38`, channel `+0x40`, "streams" `+0x48`, 0xff `+0x49`, the last argument `+0x4a` [V].
- Card header padding by density: top 10, 12, 16; sides 12, 16, 20 [V]. The timer's line has the same top and sides, and nothing below.

## Different from Vencord
- Someone without `connected_at` and without activities gets no card. Vencord shows an empty one.
- A server that never sends `connected_at` for you: the panel counts from when Vinny first saw the call, as Vencord does, but leaving and joining the same channel keeps the first time.
- "30d 23h 00m 42s" is Vencord's label; its text has no leading zeros ("30d 23h 0m 42s"), and Vinny's is the same.
- Text sizes are the channel line's in the panel and 16/20 on the card. Vencord's is "1em" of what surrounds it.
- Opening a card sends Discord's usual analytics event for it ("Voice User Activities", `+0xbd4b928`). With the option on that also happens for people without activities.
- Discord shows no card on rows of people on a console, and Vinny doesn't change that.

## Not sure
- That the panel grows by the line: it has no fixed height in the code read, but this was not seen [G].
- That nothing is drawn while the window is hidden: left to Discord's clock and window, not looked into [G]. Discord pauses this clock when a window isn't active; Vinny doesn't, because Vencord's keeps ticking.

## To check on screen
1. Join a voice channel: a third line counts up under the channel, nothing below is cut off; also while streaming, and with the connection details open.
2. Join before switching the plugin on: the time is that since joining, not since the switch.
3. A call in a DM and in a group.
4. Mouse over someone in a voice channel without a game: the card shows "In voice for" and counts. With a game or stream: the same line above Discord's.
5. Format to "30d 23h 00m 42s"; "Show In Hover Card" off: no line, and no card for people without activities.
6. Plugin off during a call: the line goes at once.
7. Two accounts, each window its own time.
