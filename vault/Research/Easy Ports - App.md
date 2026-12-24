# Easy Ports - App

NoPendingCount, NoF1 and NoOnboardingDelay on stable 2.0.101989, 2026-12-24. Plan: [[Easy Ports]]. Seen on screen 2026-12-24; results and what wasn't seen: [[Easy Ports]]. [V] read in the code, [G] a guess. Vencord's side is from memory of its source; it wasn't at hand.

## NoPendingCount (`pending_counts.rs`, `set(friends, messages, offers)`)
Vencord makes the web client's three counts 0: `getPendingCount()`, `getMessageRequestsCount()` (the row itself still asks the real count) and the unviewed trials and discounts of the Nitro tab. All three settings are on by default there.

Phoenix has no such functions to make 0: `+0xe1eb068` (friends by kind) and `+0xe06c3c0` (state -> message requests, spam requests) also decide which rows and tabs exist [V]. So each place that shows a count is hooked. Every replacement calls the original first.

| Setting | Place | Function | What changes |
|---|---|---|---|
| friends | Friends row | `+0x6fc7218` (row, app) -> has count, count | count 0 |
| friends | Pending tab | `+0x55afad0` builds the tabs, count at +0x18 | count 0; which tabs exist comes from the real counts |
| friends | Dock icon, window title [G] | `+0xe160998` (state, now) -> 2 and a number, 1 for a dot, 0 | mentions (`+0xe166570`) only; without any, a dot if a server is unread (`+0xe1637ac`), as Discord does |
| friends | title bar | `+0x6fc498c`, "any friend requests" at +0xbd | no. What it draws wasn't found; the Inbox button [G] |
| messages | Message Requests row | `+0x823257c` (count, selected), only called for this row | count 0; the row stays |
| both | home button | `+0xe164d2c` (state) -> both together | the hidden one is taken out; unread DMs are added later by `+0xa74e55c` |
| offers | Nitro row, Nitro in the settings | `+0xe34ad8c` (badge, now) -> is it shown | no for kind 9 (discount) and 10 (trial) |

All [V] unless marked. Message requests are not in the Dock's number in Phoenix.

Differences from Vencord:
- Switching works at once on the Friends, Message Requests and Nitro rows. The home button and the Dock keep their number until one of their counts changes, or a restart; the Pending tab perhaps until the page is opened again [G]. Vencord always needs a restart.
- **Offers:** Phoenix has no number there, but a badge with words ("Discount", or the trial's length). That badge is hidden, whether or not the offer was looked at; the web's count is only of offers not looked at. The badge's text has one more caller, `+0x5e416cc` (through `+0x8230bd8`), which then uses a fixed text of its own; what it draws wasn't found. Referral, "% off" (churn), countdown and other marketing badges stay.
- `+0xe164d2c` is also asked when the home button is clicked: with no requests the click goes to the first unread DM. With both hidden it always may. The web does the same with its counts [G].

## NoF1 (`no_f1.rs`)
Discord binds `mod+shift+h` and `f1` to `nav::Help` in its shortcut table (`+0x1a084468`, bound at `+0x5078254`) [V]. There is no other handling of F1 [V].

**Hook:** gpui's `Keymap::bindings_for_input` `+0xaa4e018` (four callers; `+0xaa4e100` reads the keys). For a single F1 without modifiers it is asked about a key nothing is bound to. The other shortcut keeps working. At once, nothing to redraw.

A guess: no other binding on a plain F1. Shortcuts made while Discord runs weren't looked through; one on F1 alone would stop, too, if it goes through this keymap.

## NoOnboardingDelay (`onboarding_delay.rs`)
It exists in Phoenix (`onboarding_flow.rs`) [V]: the cover `+0x6417d78`; reaching it, `+0x640b9b8` starts the task `+0x642b6d8`, which waits 3 s (`+0x642b7a8: mov w1, #3`, then the timer `+0xab0aa28`); `+0x640b39c` then goes on, if the cover is still there. A time of 0 gives a task that is already done, which `+0xab7d4d8` takes at once.

**One word is changed, no hook:** `mov w1, #3` to `mov w1, #0` while on, and back when off. The number is in the middle of the task and the timer is used all over Discord, so a hook can't do it. Not touched: the waits at `+0x642cc14` (3 s, after an answer) and `+0x642da4c` (1 s).

No difference from Vencord known; it works from the next cover, without a restart.

## To check on screen
1. **F1:** plugin off, fn+F1 opens the help page in the browser. On: nothing. Cmd+Shift+H still opens it.
2. **Friends:** needs one incoming friend request (from a second account; nothing has to be accepted). Off: a red number on the Friends row, the Pending tab and in the home button and Dock numbers. On: gone from the row at once; reopen the Friends page for the tab; relaunch for the other two. The Pending page still lists the request.
3. **Messages:** needs a message request. Same, but only the row and the home button; the row stays and opens.
4. **Unread DMs:** with an unread DM, the home button and the Dock still show it with everything hidden.
5. **Offers:** only an account with a trial or discount shows the badge on the Nitro row. Without one there is nothing to see.
6. **Onboarding:** join a server that has it (a public one from Discover with "Channels & Roles"): the cover "Let's customize your experience" is the first thing after joining. Leaving and joining again shows it again. The previews in the server settings are drawings, not this page. Without joining, lldb shows the switch: `x/i` at the image's start + `0x642b7a8` says `mov w1, #0x3` when off and `#0x0` when on.
