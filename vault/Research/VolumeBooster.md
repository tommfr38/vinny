# VolumeBooster

Raises the end of the volume sliders of people and streams (Vencord's volumeBooster, by Nuckyz and sadan).
Stable 2.0.102170. Marks: [V] read in the code, [L] seen live, [G] guess.

Code: `crates/loader/src/volume_booster.rs`, `crates/vinny/src/plugins/volume_booster.rs`.

## The engine clamps

A person's volume can't go above 200% in Discord's voice engine, whatever is asked for [V]:

- `libdiscord_media_core.dylib` `+0x179f1dc`: volume to gain, held to 0..200, divided by 100.
- `+0xb55604` (the voice thread's own command): held to 0..2 again.
- Before that, the voice session in Discord's main program, `+0xcccae2c`, holds it to 0..200 too.

So a longer slider alone would lie. The engine has a second gain for each person, "source gain", which Discord uses
for sound with a direction:

- `+0xb555b4`, then `+0x1321d14`: held to 0..10, 1 by default, multiplied with the volume's gain at stream `+0x298` [V].
- The mixer (`+0x132af74`, `+0x132f65c`) multiplies that with Discord's output volume and one more gain
  (`+0x2dc`, its meaning not known [G]: attenuation), and holds the product to 0..10 [V].
- Discord's session, `+0xcccb630`, takes a source gain of 1 or more for "none" and never passes it on [V].

What is above 200% therefore goes into the source gain, past the session's own limit.

### Why 2 is the largest multiplier

The slider's curve is 6 dB for each 100 above 100 [V], as on the web: `volume = 100 * 10^((slider/100 - 1) * 6/20)`.

| Slider | Volume | Gain |
|---|---|---|
| 200 | 199.5 | 2.0x |
| 300 | 398 | 4.0x |
| 400 | 794 | 7.9x |
| 433 | 1000 | 10x, the mixer's end |
| 500 | 1585 | 15.8x, never heard |

Vencord's multipliers from 2.5 on would end past 433, so they are left out. With Discord's own output volume above
126% the mixer's end is already below 400: the last part of the slider then does nothing. That is not shown.

## The way of a volume [V]

- Sliders: the menu's, `+0x416d3fc` (its end, 200, at `+0x416d47c`), on change `+0x41c1da8`. On a stream: dragged
  `+0x3f3150c` (`+0x3f315d0`), drawn `+0x3f31658` (`+0x3f31814`), a step `+0x3f32f28` (`+0x3f33074`).
- The menu keeps the sliders of the last 32 people, by person, stream or not, and place, each with the end it was made
  with: looked up at `+0x3f13df8`, a new one put in the old one's place at `+0x3f13f40`. The slider on a stream keeps
  no end: it reads it each time.
- Curve: slider to volume `+0x911a2e8`, no upper end; back `+0x926b7c0`, 200 at most.
- Store, sync, apply: person `+0xbaf4fd0`, stream `+0xbaf61e4` `(&client, place, person, volume)`, held to 0..200.
- Read: person `+0xe496870`, stream `+0xe496948` `(settings, person)`: for the sliders, for RPC, for the voice sessions
  on a change (`+0xb817fe8`, `+0xbaf4ed8`) and for all people at once when a call starts (`+0xe1ff0cc`, only used by
  `ops/local_audio.rs`).
- To the session: command `0x2a` (`+0xb9e2a04`), taken at `+0xade1c08`, then `+0xcccae2c`. Source gain: command `0x2b`,
  taken at `+0xade1dbc`, then `+0xcccb630`. The session keeps both by person (`+0x1318`, `+0x1408`) and repeats them for
  who joins (`+0xccc9f98`) and after a reconnect.

## What Vinny does

1. The four 200s in the sliders' code become 200 times the multiplier while the plugin is on. When that changes, the
   menu's kept sliders count as not there once, so Discord makes them again with the new end.
2. The two setters: a volume above 200 is stored by Discord as 200, so nothing above its own limit is synced. The rest
   is kept in `plugin-data/VolumeBooster.json`, by account and person, a stream apart. While the plugin is off nothing
   is kept anew, also not from a slider that was open before; moving a slider then ends the boost.
3. The two lookups give the larger volume back, but only while Discord's own value is still its limit (199.9 or more:
   Discord's own slider ends at 199.53).
4. The session: volume above 200, then the source gain `volume / 200`, written into the session's table and into the
   engine's command after Discord made them from 0.5.
5. Switching the plugin on or off, or the multiplier, tells running calls again (`+0xbaf4034`, `+0xbaf4444`).

No volume rises unless a slider was moved there. A volume lowered on another device ends the boost.

## A media engine in its own program

With `media_mode` "oop" the engine runs in `Discord Helper (Media Engine).app`, which keeps Discord's signature, and
Vinny isn't in it. The source gain is one of Discord's own commands to that program, made in the main one, so it should
work there as well [G]: the helper's side wasn't read.

## Differences from Vencord

- Multipliers 1, 1.5 and 2; Vencord's go to 5. See above. The setting is a list, as Vinny's page has no slider.
- A volume changed on another device to less than 200% counts here too. Vencord keeps its own.
- While the plugin is off the volume is Discord's 200%, and the boost comes back with the plugin.
- Sound with a direction: while Discord sets a person's source gain below 1 itself, their boost isn't used [V]. When
  Discord ends its own, the boost is back at the next change of the volume or the next call.
- A program that asks over Discord's local RPC is told the larger volume.

## To check on screen

Join a call with someone who talks at an even level, output volume 100%, own ears protected.

1. Right-click them: User Volume ends at 400. Drag slowly from 200 to 300: louder, without a jump.
2. Open the menu again: the slider is where it was left. Leave and join: still that loud.
3. Switch the plugin off in the call: back to 200% at once, and the slider ends at 200.
4. Their stream: the menu's slider and the one on the stream, the same.
5. Probe `d_vol.py` during 1: `STORE_USER` never above 200, `SESSION_VOLUME` 398 at 300,
   `ENGINE_USER_GAIN` 2, `ENGINE_SOURCE_GAIN` 1.99.

## Seen on screen

2026-12-28, before the menu's kept sliders were handled:

- The slider goes to 400; what Discord stores never went above 200; `SESSION_VOLUME` 794 at 400 and 342 at 278; the
  volume is still there after a restart [L].
- Plugin off: all four ends in the code are 200 again [L].
- Bug: a person's slider opened before the plugin went off still ended at 400, for more than 40 s and from another view,
  and moving it saved a boost of 794.3 [L]. The cause above is [V].

The fix, the same day, in a call and without a restart: off, a slider that stood at 108 of 400 stands in the middle of
its new 200; on again, 200 stands in the middle of 400. Nothing is left in `plugin-data/VolumeBooster.json` afterwards.

**Not proven: that it is louder.** The other account was only present, not talking, and `ENGINE_SOURCE_GAIN` was never
reached. Step 1 above needs a second person. A stream's slider wasn't seen either, nor a menu that stays open during the switch.
