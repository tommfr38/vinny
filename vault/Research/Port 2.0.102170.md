# Porting Vinny to stable 2.0.102170 (from 2.0.101989)

Started 2026-12-25, while 2.0.101989 said it expires in 7 days. Rules: [[Master Prompt]] and "Rules for a port" in [[Research/Port 2.0.101652]]. The one before: [[Research/Port 2.0.101989]].

**This is almost a hotfix build.** Of 2876 numbers in the source, 2468 are in functions that are the same in both builds down to every field, constant and call.

## The new way: `vinny-locate <new> --port <old> <offsets>`
It finds each function again, then compares old and new one instruction at a time with every address worked out.

| It says | meaning |
|---|---|
| PROVEN | nothing differs: what was read in the old code holds in the new one |
| calls | only calls or loads whose match nothing vouches for (here: log call sites that moved 0x4000) |
| fields | another number or register: read it by hand |
| code | another length: read it by hand |
| data | an address outside the code, matched by who loads it or by what is there; `?` is not found, or not an address at all |

Output: `vault/Research/Port 2.0.102170 data/port.txt`; the counts per module: `by-module.txt`.

- PROVEN covers the function's own body. A function it calls may differ: that is a separate check ([[Research/Port 2.0.102170 Review]]).
- Not found by it: addresses written with underscores and numbers that only look like addresses (`0x1100_0000`, `BUTTON_SETTING`). The first rewrite changed those too; two tests caught it, and it was redone without them.
- Instruction words with a branch distance in them change without the code changing: `typing_dots.rs` (patched while running) and some frozen-build checks.

## What really changed
See [[Research/Port 2.0.102170 Changed Code]].

## Decisions
- Module addresses move to 2.0.102170 in place, as before. `builds.rs` gets a fifth table, the older ones stay.
- The frozen copy is in `reference/stable-2.0.102170`, taken from the build Discord downloaded itself.

## Result
Every hook installed, none refused, no crash. Tests: 967 passed; 76 frozen-build checks passed (the Drive test left out). [[Research/Port 2.0.102170 Review]] found no wrong address left in running code, and lists the weak spots of `--port`: read them before the next port. Its own comparison program is `Port 2.0.102170 data/compare.rs`.

**Seen on screen, working:**
- Server list: folder icons, Read All, counters, BetterFolders' sidebar.
- Friends page, pinned DM, GameActivityToggle's button.
- Chat: ClearURLs, relative times, double-click to edit, the kept earlier version, a kept delete (text, gray emoji and reaction), Clear Message History, WhoReacted on a new reaction, FakeNitro emoji, Translate, the timestamp picker, both message toolbars.
- Menus: message, picture, reaction picker emoji, DM, server and channel, with the six menu plugins' items; View Raw and the icon viewer open.
- Profile: ReviewDB's card. Vinny's Plugins and Themes pages.

**Not seen by Claude on this build; seen by the owner (said 2026-12-27):**
- ShowHiddenChannels, stickers through FakeNitro, SilentTyping's effect, NoTypingAnimation, AlwaysExpandRoles with many roles, picture search opening the browser, CustomRPC.
- Live reactions from others and reactions that load late; bulk deletes.
- Vinny's other settings pages, the Drive upload, BetterFolders' drag and drop, calls, Reload Discord.
