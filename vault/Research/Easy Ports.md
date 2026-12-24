# Easy Ports

Port of eleven small Vencord plugins, started 2026-12-24. Discord stable 2.0.101989. **Done:** ten work, FixCodeblockGap isn't needed.

## Plan
Goal: each works alone, switches on and off at once where it can, and is seen on screen. Each is a small module in `crates/loader/src/` with `set(on)` and `install`, reached through the host's `tweak(id)` (LoadingQuotes has settings, so its own host call).

| Stream | Plugins | Note and modules (owned by the agent) |
|---|---|---|
| Chat | ShowAllMessageButtons, FixCodeblockGap, DontRoundMyTimestamps | [[Easy Ports - Chat]]; `all_message_buttons.rs`, `codeblock_gap.rs`, `relative_time.rs` |
| Look | ColorSighted, NoTypingAnimation, AlwaysExpandRoles | [[Easy Ports - Look]]; `status_shapes.rs`, `typing_dots.rs`, `expand_roles.rs` |
| App | NoPendingCount, NoF1, NoOnboardingDelay | [[Easy Ports - App]]; `pending_counts.rs`, `no_f1.rs`, `onboarding_delay.rs` |
| Quotes and calls | LoadingQuotes, DisableCallIdle | [[Easy Ports - Quotes and Calls]]; `loading_quotes.rs`, `call_idle.rs` |

The main session wires them in, reviews, builds, installs and tests on screen. Agents never launch Discord, use the screen or commit.

## Results (2026-12-24)
Each was tested with all other plugins off, then all ten with the owner's 17 on. "Off" was seen too: Discord is as before.

| Plugin | On | Off |
|---|---|---|
| ShowAllMessageButtons | all buttons without Shift; Delete still asks; the short bar while the emoji picker is open | short bar |
| DontRoundMyTimestamps | 5 hours ago, a day ago, 7 years ago, in 5 hours | 6 hours, 2 days, 8 years, in 5 hours |
| ColorSighted | discs for idle, do not disturb and offline (friends, DM list, member list, user panel); the phone stays | moon, bar, ring |
| NoTypingAnimation | dots in the chat and the DM list the same in 8 of 8 pictures | they change |
| AlwaysExpandRoles | all 13 roles at once; the button collapses them to "+9" | not looked at again |
| DisableCallIdle | still in the call after 3:45 alone | Discord left by itself after 3 minutes |
| LoadingQuotes | own quote under "Did you know" | not looked at |
| NoPendingCount | friend request count gone from the row, the tab and the home button | count back at once, without a restart |
| NoF1 | F1 does nothing | F1 opens the help page |
| NoOnboardingDelay | the wait's instruction says 0 (read with lldb) | says 3 |
| FixCodeblockGap | no gap in Discord itself, so there is no plugin | |

Typing was made by a temporary change that turned presence events into "the alt is typing" on this Mac; it is out of the code again.

**Not seen:**
- NoOnboardingDelay's cover: needs joining a server that has onboarding.
- NoPendingCount: message requests and Nitro offers (none on the account), the Dock's number.
- DisableCallIdle: the move to an AFK channel and the 5 hour limit (needs changed server settings).
- NoF1: that Cmd+Shift+H still opens the help page.
- LoadingQuotes: Vencord's preset quotes and the "nothing left" line on screen (tests only).
- ColorSighted: streaming, the status picker. NoTypingAnimation: forum cards, a call's chat button, the member list.

**Switching:** all but LoadingQuotes apply at once; that one asks for a restart.

**Review:** an independent agent checked all ten against the disassembly: no crash or serious fault. Fixed: DontRoundMyTimestamps a second off in years, and slow for ages over a century.
