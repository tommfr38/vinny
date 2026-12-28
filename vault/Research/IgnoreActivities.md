---
tags: [research, plugin]
---
# IgnoreActivities

Port of Vencord's `ignoreActivities`. Discord 2.0.102170, offsets from the image's start. [V] read in code, [L] seen live, [G] guess.

## How
- One function makes your presence: `+0xe156448` with `+0xe157b68`. It is used for the gateway's IDENTIFY (`+0xbb58650`), for op 3 (`+0xbc147ec`) and for what Discord shows of you itself. [V]
- It ends with `+0xdcf3338(&mut Vec<activity>, &&state)`, Discord's own `retain` that drops what you hid in Discord. One caller. [V] It ran with the custom status as kind 4 in a list of one, off the main thread. [L] Vinny's probe takes its activities out just before, the same way: drop with `+0xdd40874`, move the rest up, write the length.
- An activity is 0x190 bytes: `+0x0` the application's id (option), `+0x128` name (`Arc<str>`), `+0x18a` kind. Kinds 0 playing, 1 streaming, 2 listening, 4 custom status. [V] 3 watching and 5 competing are what is left. [G]
- After a change of the settings, and when the plugin goes on or off: `+0xbc147ec(out, &store, 0, 0)` on the main thread, as the status menu ends. It compares with the last presence and sends only a different one; if one went out just before, it waits by itself. [V]
- Discord holds its cache lock while the probe runs, so the probe only reads Vinny's own copy of the settings.
- The eye: `+0x195f3c` makes a row of the Registered Games page, also the one of the current game. Vinny puts the row and an eye into a box of its own. The row's game: `+0x0` id (option), `+0x10` Discord's key (path and name), `+0x28` name. [V]
- CustomRPC goes through Discord's Rich Presence, so it is in the same list with its application id and follows the filter list, "Ignore Playing" and so on, as in Vencord. [V]

## The rule (Vencord's)
1. The activity's id is on the filter list: shown with Whitelist, hidden with Blacklist. Nothing else counts then.
2. The switch of its kind is on: hidden.
3. Its game was switched off with an eye: hidden. By id; a game without an id by its name.

A custom status is never touched.

## Differences from Vencord
- The eye is beside the game. Vencord has "Enable Activity" in the game's "..." menu, and there also switches Discord's own detection back on; Discord has that switch in the same row.
- No eye on activities in the app launcher. Such an activity can be put on the filter list by its id (Blacklist).
- The eye has no tooltip.
- A game without an id is saved with Discord's key and recognised by its name. Vencord compares paths. Two programs with the same name count as one.
- Vencord forgets switched off games that Discord has no longer seen, at each start. Discord's list of seen games is empty after a start here [L], so that would forget all of them. They are listed under the plugin's settings instead, each with its eye.
- "is not set" and "is already added" stand under the import button, not in a toast.
- Vencord also leaves the games out of a second store, the one that tracks play time. No such request was found in this Discord, so nothing is done there. [G]
- With several accounts signed in, one that wasn't on screen yet since the start follows at its next presence.

## Proof that it isn't sent
`ignoreact_proof.py` (an lldb module, kept in the session's scratch folder, not in the repo) prints counts only:
- at `+0xdcf3338` the kinds in the list, and again at `+0xe157c44`, where it returns: "kinds before ['4', '0+id'] after ['4']";
- `op3 sent` for each call of `+0xbb4b81c` from `+0xbc14b24`. The list just before it is what was sent.

The other proof is the second account: it sees only what was sent.

## To check on screen
The second account's view of your profile is what counts; your own profile shows the same. "Share my activity" is on.
1. Plugin off, start the test program with a known game's name: both accounts see the game. Discord's settings, Registered Games: no eyes.
2. Plugin on: an eye at the right of the game's row; the row looks and works as before (switch, "...").
3. Press the eye: it is red and struck through; the game goes from both views within a few seconds. It stands under "Ignored activities" in the plugin's settings.
4. Press it again, on the page or in the plugin's settings: the game comes back in both.
5. Eye off (red), quit the test program and start it again: still hidden. Restart Discord with the program running: still hidden.
6. "Ignore Playing" on: the game is hidden with its eye open. Off: back.
7. CustomRPC with an application id and a name, type Playing, no game running: shown. "Ignore Playing" on: hidden.
8. The same with CustomRPC's type and the matching switch: Streaming (with a stream link), Listening, Watching, Competing. Each switch hides its own type and no other.
9. "Import CustomRPC ID" with Whitelist and "Ignore Playing" on: the id stands in the filter list and the CustomRPC status is shown again; the game stays hidden.
10. List mode Blacklist: the CustomRPC status is hidden, also with all switches off.
11. Import again: "CustomRPC application ID is already added." under the button. With CustomRPC's application id empty: "CustomRPC application ID is not set."
12. Spotify playing with "Ignore Listening" on: gone from both; off: back.
13. A custom status with every switch on: stays.
14. Plugin off while something is hidden: it comes back in both within a few seconds.
15. Resize the settings window: the row's name is cut off, the eye stays whole.

## Seen on screen, 2026-12-28/29

Each of the five switches hides only its own kind; importing CustomRPC's id, and "already added" the second time; Whitelist shows it although "Ignore Playing" is on; Blacklist hides it; the eye on a registered game hides it, stays pressed over a restart, and shows the game again when pressed once more.

Not seen: real music from Spotify (12). The kinds were made with CustomRPC.
