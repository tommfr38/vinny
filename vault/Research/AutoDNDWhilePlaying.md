---
tags: [research, plugin]
---
# AutoDNDWhilePlaying

Port of Vencord's `autoDndWhilePlaying.desktop`. Discord 2.0.102170, offsets from the image's start. [V] read in code, [L] seen live, [G] guess.

## How
- Every 2 s Vinny asks Discord for its running games: `+0xbc01e14(&store) -> Vec` (0x108 bytes each, a copy; freed with `+0xb919ee8`). The registered games are the same kind of list, `+0xbc03d84`. [V]
- A game: `+0x0` id (option), `+0x48` name, `+0x60` path (Discord's own key function `+0xc9b1f68` joins path and name in that order), `+0xfd` hidden (Discord's overlay page prints it as "hidden: ..."). [V], not yet read from a running game.
- The status setting: `+0xb7f37cc(&store, place)` gives 0 online, 1 idle, 2 do not disturb, 3 invisible; when it ends: `+0xb7d9564(&store, &0, place)`. [V]
- Setting it: `+0xbb9e1b0(out, &store, status, has an end, ms, null)`, what the status menu's `+0xbb9e17c` calls. Out begins with -1 when it worked. [V]
- `store` is the account on screen (`panel.rs`). Nothing is hooked or patched.

## Never leaving the status changed
- What to put back is written to `plugin-data/AutoDNDWhilePlaying.json` before the status is changed; if it can't be written, nothing is changed.
- Game stops, plugin off: put back within 2 s, with the time it had left (over by then: online, as Vencord).
- Quit or crash in the middle: put back at the next start, once the account is signed in, unless the game still runs. Until then the account keeps the game's status: Vinny can't change it while Discord is closed.
- Another account on screen: the first one gets its status back while it is still signed in; if it is signed out, when it is next on screen.
- A status you choose yourself during a game stays (Vencord's rule).

## Differences from Vencord
- Games are looked at every 2 s, not at Discord's event.
- Vencord forgets the old status at a quit and at an account switch; Vinny keeps it.
- The time a status was chosen at isn't put back (Discord sets it itself).
- A game's rule is picked with three buttons, not a drop-down. The rules are saved as text.

## To check on screen
1. Plugin on, status online, start a game Discord knows: do not disturb within a few seconds. Quit it: online.
2. The same with idle for 1 hour: idle comes back with the time left.
3. Plugin off during a game; quit Vinny during a game, end the game, start Vinny: the old status comes back each time.
4. Change the status by hand during a game: it stays.
5. The plugin's settings, "Game rules": the registered games with their right names; "Block changes" for the running game puts the status back.

## Seen on screen (2026-12-28)
- With a small program of our own under the name of a game Discord knows (it goes by the program's name): idle became do not disturb within seconds, idle came back when it ended, also when Discord was quit during the game and started again after it.
- "Block changes" on the running game gave the status back at once. The list had only Discord's registered games, which lack the one running now; it has both since.
- Not seen: a status with an end, "Set status" on a game, switching accounts during a game.
