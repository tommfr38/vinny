---
tags: [research, plugin]
---
# AutoDNDWhilePlaying

Port of Vencord's `autoDndWhilePlaying.desktop`. Discord 2.0.102170, offsets from the image's start. [V] read in code, [L] seen live, [G] guess.

## How
- Every 2 s Vinny asks Discord which game you play: `+0xbc01cdc(&store) -> game` (0x108 bytes, a copy; first word 2: none; dropped with `+0xa75fcd4`). The registered games: `+0xbbffcdc(&store, 0) -> Vec` (0x88 bytes each; freed with `+0xc9a638c`). These two are what Discord's Registered Games page is made of. [V]
- The game: `+0x0` id (option), `+0x48` name, `+0x60` path. A registered one: `+0x0` id, `+0x28` name, `+0x40` path (`+0xc9bc854` makes it; Discord's own key function `+0xc9b1f68` joins path and name in that order). [V]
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
- One game at a time: the one Discord shows as played. With two running, a rule of the second doesn't count.
- A rule saved before Discord knew the game's id counts for it by name, as in Vencord, but has no second row, and "Default" on the game removes it. In Vencord "Default" there leaves the old rule in force.
- A game's rule is picked with three buttons, not a drop-down. The rules are saved as text.

## Firefox among the games
The list used to come from two longer lists: every program Discord noticed running (`+0xbc01e14`) and every one it has seen (`+0xbc03d84`). Before Discord counts one as a game (`+0xc9bc7a8`) it leaves out those marked hidden (`+0xfd`) and those whose detection is off (a set, `+0xc9bd810`); the seen list isn't on the Registered Games page at all. [V] So a program could stand in Vinny's list, and change your status, while the page said "No games added". Which of the two lists had Firefox isn't known: with Firefox closed both were empty [L]. Now both the list and the rule ask what the page asks. A rule saved for Firefox before still has its row, "Not registered", until "Default" is pressed.

## To check on screen
1. Plugin on, status online, start a game Discord knows: do not disturb within a few seconds. Quit it: online.
2. The same with idle for 1 hour: idle comes back with the time left.
3. Plugin off during a game; quit Vinny during a game, end the game, start Vinny: the old status comes back each time.
4. Change the status by hand during a game: it stays.
5. "Game rules" with no game running and none registered: no games, also while Firefox runs; Firefox doesn't change the status.
6. "Default": start the test game, press "Block changes" on it: the old status is back within 2 s and "Reset all" is there. Press "Default": do not disturb again within 2 s, and "Reset all" is gone, as no rule is left. Quit the game: its row is gone too, unless it is registered (with a rule left it would stay as "Not registered").
7. "Set status" on a game that isn't running (keep one as "Not registered"): the running test game no longer changes the status. "Default" on it: the row goes, and the running game changes the status again.
8. The plugin's settings, "Game rules": the registered games with their right names; "Block changes" for the running game puts the status back.

## Seen on screen (2026-12-28)
- With a small program of our own under the name of a game Discord knows (it goes by the program's name): idle became do not disturb within seconds, idle came back when it ended, also when Discord was quit during the game and started again after it.
- "Block changes" on the running game gave the status back at once. The list had only Discord's registered games, which lack the one running now; it has both since.
- Not seen: a status with an end, "Set status" on a game, switching accounts during a game.
