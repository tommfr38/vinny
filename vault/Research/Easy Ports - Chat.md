# Easy Ports: Chat

ShowAllMessageButtons, FixCodeblockGap, DontRoundMyTimestamps. Discord stable 2.0.101989, offsets from the image base. [V] read in the code, [G] guess. Seen on screen 2026-12-24; results and what wasn't seen: [[Easy Ports]].

## ShowAllMessageButtons
Code: `crates/loader/src/all_message_buttons.rs`.

| What | Where |
|---|---|
| What a row's bar may show, packed in one word; lowest byte = expanded | `+0x9112f50 (&row state, message + 0x10, client state)`, one caller `+0x3d36458` [V] |
| Expanded = row state +0x41 (Shift, for the hovered row) and not +0x3c (a popover of this message is open) | same [V] |
| Extra buttons made from it | `+0xa8fb17c` [V] |
| The bar's properties, and their update from the row | `+0x66f7a34`, `+0x66f7c80` [V] |
| The click's own look at Shift | `+0x39ccc2c`, then `+0x3af9fdc` [V] |

- Expanded: the extra buttons appear, the quick reactions and their divider go, and Delete takes the place of "..." when the message can be deleted. [V]
- Hook: `+0x9112f50` replaced. Discord's answer, with the lowest byte set unless a popover is open. Nothing else reads that byte.
- Delete still opens the confirmation: the click asks for Shift itself, at the moment of the click. [V]
- MessageLogger's `hover_bar.rs` changes the bar that comes out of this, in other functions. Each works alone.
- Vencord changes `isExpanded: shift && rest` to `isExpanded: rest`; this is the same.

### To check on screen
1. On, hover a message without Shift: the bar looks as it does with Shift held. Off: as before.
2. Click Delete on an own test message without Shift: the confirmation must open. Cancel it.
3. Open the emoji picker from the bar: the bar changes to the short one while it is open, as Discord's does with Shift held.
4. With MessageLogger on, hover a kept deleted message: still only the clock.

## FixCodeblockGap: not needed
Phoenix already does what the plugin does, so there is no module. [V]

- The code block rule is `+0xd7404c8` (matcher `+0xd74a290`, closing fence `+0xd70f1dc`). It ends right after the closing fence, so the text after it does begin with the newline, as on the web.
- The message builder `+0x7ae7dd0` then drops it. After each block it keeps `(0x1050 >> kind) & 1` (`+0x7ae87ac`), which is set for kind 4, the code block (`+0x7ae88c4`), and hands it to `+0x7ae1c98` with the text that follows. That calls `+0x9226684 (text, 1)`, which removes exactly one leading newline and moves the styles along.
- Vencord adds `\n?` after the closing fence: also one newline. A second one stays as an empty line in both.
- Path: message parser `+0x7aed5b8`, tree `+0xd7410a8`, `+0x7b143dc`, `+0x7ae7dd0`.
- Not followed: a code block inside bold, italics or a list item.

### To check on screen
A message with a code block, a newline and text, next to one with the text straight after the closing fence: the same distance.

## DontRoundMyTimestamps
Code: `crates/loader/src/relative_time.rs`.

Phoenix rounds to the nearest, so the plugin has an effect. [V]

| What | Where |
|---|---|
| moment's `relativeTime`: seconds and "fine" to unit, has a count, count; `frinta` = `Math.round` | `+0xea1a1a4` |
| `fromNow`: locale, target - now, fine | `+0xea1a53c` |
| `humanize`: no "ago" | `+0xea1a608` |
| The text from unit and count | `+0xea1b78c` |
| Next age at which the text changes, and the last one | `+0xea1b698`, `+0xea1b748` |

- Thresholds are moment's: hours to 22, days to 26, months to 11. With "fine" (`<t:...:R>`) seconds are counted to 60 and minutes to 60, otherwise "a few seconds" to 44 and minutes to 45. One or less has no number ("an hour").
- Hooks: the first, second and last two are replaced. On, Vinny rounds down with the same thresholds and gives the matching times for the next change.
- moment counts calendar months between two dates (`momentsDifference`), so two years are "2 years" on the day. Average months rounded down would say "a year" for up to two days more. `fromNow` keeps the difference for this; `humanize` has only a length, as in moment.
- What it reaches: every `fromNow` and `humanize` in Discord: `<t:...:R>`, "Last played", forum activity, Jump Back In, safety hub, raid alerts, call durations ("started a call that lasted 3 minutes" for 3:45, seen). That the web uses moment for each of these is [G].
- Not reached, since these don't go through moment's port: "{count}d ago" and the like in the member list's activity, friends' connections and other translated plurals.

### Differences from Vencord
- Around a month or year change the text can be up to an hour late.
- Phoenix counts whole seconds, so a future time can change one second off.

### Switching
Message text is built once and kept: the time text is made in the builder (`+0x7ae8d2c`). A window refresh redraws other places at once, but an open message keeps its text until Discord builds it again. The builder's helper `+0x7ae1e98` asks for that after 1 second to 2 hours, depending on the age [G]. New messages are right at once.

### To check on screen
Send these in a test channel after switching, with N the current Unix time:

| Text | Off | On |
|---|---|---|
| `<t:N-100:R>` | 2 minutes ago | a minute ago |
| `<t:N-20700:R>` (5 h 45 min) | 6 hours ago | 5 hours ago |
| `<t:N-146880:R>` (1.7 days) | 2 days ago | a day ago |
| `<t:N-239850000:R>` (7.6 years) | 8 years ago | 7 years ago |
| `<t:N+20800:R>` | in 6 hours | in 5 hours |

Leave the first one open for a minute: it must turn to "2 minutes ago" at 120 seconds.
