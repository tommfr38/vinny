# Easy Ports - Quotes and Calls

LoadingQuotes and DisableCallIdle on stable 2.0.101989, 2026-12-24. Plan: [[Easy Ports]]. Seen on screen 2026-12-24; results and what wasn't seen: [[Easy Ports]]. [V] read in the code, [G] a guess.

## LoadingQuotes (`loading_quotes.rs`, plugin `loading_quotes.rs` + `.txt`)
The loading screen (`StartupScreen`, drawn by `discord-desktop-auth-view/src/connecting.rs`) shows "Did you know" and a line under it, unless Discord has a status page incident to show instead [V].

- `+0x51b0140` runs when a loading screen opens [V]. If none is open already, it picks a line and keeps its number in the app until all are closed. So one line per loading, also for a second window.
- `+0x6e13a54` (language) -> how many: 58, and one more for `en-` (the polls line) [V]. `+0x6e13a34` (count x0, random d0) -> which. One caller each, both in `+0x51b0140` [V].
- `+0x6e127f4` (which) -> the text through x8: `{0, SharedString}`, 0x20 bytes. One caller, the screen `+0x6d954d0`, on every draw [V]. `+0x6d96498` draws it: plain text, only Discord's private-use key glyphs become key caps [V].
- **No event quotes** [V]: the 59 lines are the general, accessibility and shortcut tips plus the polls line. Discord's holiday flag changes only the spinner picture (`+0x6e12304`).

**Hook:** `+0x6e13a34` and `+0x6e127f4` replaced. On, the pick is over Discord's lines (if wanted) plus the plugin's, evenly, with Discord's own random number; one of the plugin's gets a number Discord never uses, which `+0x6e127f4` answers with the text.

**Timing:** hooks go in before Discord's main, and the first pick is after it. The plugins start on Vinny's thread meanwhile; the log of 2026-12-24 shows them started before the last hook, but nothing guaranteed it. `native::start` now says when they have, and the loader waits for that at the end of its own start, 1 s at most.

Differences from Vencord:
- There is no "replaceEvents" setting: this Discord has no event quotes.
- A line break in a quote becomes a space.
- A changed setting counts from the next loading screen (Vencord needs a restart).
- With an empty delimiter an emoji stays whole (JavaScript cuts it in two).

To check on screen:
Discord skips this screen when it can start from its cache (`libdiscord/store/<account>/`), so it normally shows only without one. For the test the cache was moved aside with Vinny closed, and put back.

1. Plugin on, only the custom quote set (presets off): relaunch. The loading screen shows it under "Did you know". It is short: record with `screencapture -v` or take shots every 0.2 s from the launch.
2. Presets on, some launches: different lines, `( ͡° ͜ʖ ͡°)` and the long GNU one drawn well [G].
3. Everything off in the options: the "buffoon" line. Plugin off: Discord's tips.

## DisableCallIdle (`call_idle.rs`)
Vencord makes two things do nothing: `idleTimeout.start/stop` of the web's `CallIdleManager`, and `handleIdleUpdate` (AFK). The web's code wasn't at hand; what follows is Phoenix's, whose names match (the string `CallIdleManager`, the message `BOT_CALL_IDLE_DISCONNECT_2`).

**Alone in a DM call:**
- `+0xbbff7c8` (client, optional channel) -> the channel if it is a DM, group or ephemeral DM (types 1, 3, 18) with one person at most, and the experiment `2026-10-camp-in-dm` doesn't exempt you [V]. Three callers, all below.
- `+0xbbffa94` (voice change) and `+0xbd8b78c` (joining): a channel starts the timer `+0xbbffaec` (180 s); in the first, none stops it (`+0xbbff8b8`) [V].
- `+0xba5daec`, the timer's task: at its end it asks `+0xbbff7c8` again; only with a channel does it add Clyde's message and leave the call [V].

**AFK** (`ops-voice/src/guild_afk_timeout.rs`):
- `+0xae8eef4` cancels its timers, and if you are idle in a voice channel starts [V]: `+0xae63ad8` ("afk move") after the server's timeout, not in a stage or in the AFK channel itself; `+0xae63dc4` ("afk disconnect") after 5 hours (18000 s).
- That the web's `handleIdleUpdate` holds the 5 hour one as well is a guess [G]: here both come from one function.

**Hook:** `+0xbbff7c8` answers none, which ends all three paths; the two AFK tasks answer "not yet" without looking at their timer. Timers already running do nothing either. No redraw needed.

**The two tasks take two arguments** [V]: the task and the async context, which they pass on untouched to `+0xd386c28` (it reads x1). The hook first declared only the task, so with the plugin off Discord got a broken context and crashed in `+0xdc909e0` as soon as the timers started. Fixed 2026-12-24, with a test. For any hook: an argument the function doesn't read itself may still be passed on.

Differences from Vencord: works at once, without a restart. Switched off while alone in a call, the 3 minutes start at the next voice change. An AFK timer that ended (or was started) while on stays dead after switching off, until Discord sets its timers anew: the next time you go idle or change channel. The experiment above isn't looked up while on.

The plugin has no settings, like Vencord's (its two old switches are gone).

To check (the test group has the alt account in it, which is rung):
1. Plugin off: call alone in the test group. After 3 minutes Discord leaves, with Clyde's message (only you see it). If it doesn't, the account has the experiment and this can't show anything.
2. Plugin on: the same call lasts 4 minutes, no message. Also: start with it off, switch on after a minute, still there at 4.
3. Without waiting (lldb): break on `+0xbbffaec`. Off, joining the call hits it; on, it doesn't.
4. AFK: test server with an AFK channel and a 1 minute timeout, join another voice channel, leave the Mac alone until you are idle and the minute is over. Off: moved; on: not (seen 2026-12-24). Any mouse movement cancels it. Discord calls you idle after 10 minutes (600000 ms at `+0xbc12a30`, `+0xbc136d4`, `+0xbc13d80`, `+0xbb436d0`). Needs changed server settings, so ask the owner. With lldb: break on `+0xbd9c8b0` (the move, only called from there).
