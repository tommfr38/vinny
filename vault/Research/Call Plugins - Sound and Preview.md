# Call Plugins - Sound and Preview

**Seen on screen 2026-12-27; what was and wasn't: [[Media and Call Plugins]].** Where this note says nothing was seen, that was before the test.

Vencord's `notificationVolume` and `biggerStreamPreview`. Stable 2.0.102170, offsets from vmaddr `0x100000000`. [V] read in the binary, [G] a guess. **Status: written, unit tests and guards pass; neither was heard or seen in a running Discord yet.** Code: `crates/loader/src/sound_volume.rs`, `crates/loader/src/stream_preview.rs`; both plugins are entries in `crates/vinny/src/plugins/tweaks.rs`.

## NotificationVolume
- Every sound Discord plays by itself is a 0x70-byte command for its player's thread, and all pass through `+0x84d290c` [V]. Vinny replaces that function, multiplies the volume in the command and calls Discord's.
- The volume is 0 to 1 there, with Discord's output volume worked in and capped at 1 [V]. Vencord multiplies before the cap, so with an output volume over 100% Vinny's result is quieter than Vencord's.
- The first word is `1 << 63 | kind` [V]:

| Kind | Sound | Volume at |
|---|---|---|
| 0 | the ring, in or out (a null name at `+8` stops it) | `+0x18` |
| 1 | what plays once: message, mention, mute, join, stream and so on | `+0x48` |
| 3 | a preview; changed only if its key starts with `sounds/` (Discord's settings page) | `+0x50` |
| 0xc | a stage's waiting music | `+0x8` |
| 0xd | the orbs' hum | `+0x8` |
| 0xf | the applause | `+0xc` |

- **Never changed**: soundboard and soundmoji sounds people play (kinds 6, 7, 9), soundboard previews (kind 3, key `soundboard…`), stops and preloads. Voices and streams don't use this function.
- The setting counts from the next sound. A sound that already plays keeps its volume. Off, or 100, changes nothing.
- The settings page has a text box with Save, as for MoreQuickReactions: it can't draw a slider.

### Out of reach
When Discord hands a notification to macOS, macOS plays its sound (`UNNotificationSound`, in `+0x8d28604`) [V]. That has no volume to change. `+0x87622e0` chooses between the two ways.

## BiggerStreamPreview
- **Who streams**: Vinny looks through the voice states in Discord's cache, under its lock, when a person's menu is made. Servers: the table at `cache+0xbde8`, entries of 0x3c8, voice states 0xb0 before the entry's end. Calls: the table at `cache+0xbde8+0x348`, entries of 0x30, voice states 0x28 before the end. A voice state is 0x70 bytes: person, `+0x18` has a channel, `+0x20` the channel [V]. Discord's `+0xe1648b4` says whether they stream there. In a server you must also be able to see the channel.
- **The line** is "View Stream Preview" (id `view-stream-preview`) with a separator, at the end of a person's menu, before CopyUserURLs' line. A stream's own menu is made by `+0x3f284a0`, which has the stream's key in x0 and x1; the line is added to what it returns.
- **The picture**: `+0xbcabbec` gives the address for a key (`guild:G:C:U`, `call:C:U`) and has Discord fetch it if there is none or it is old [V]. Vinny asks it on click and then every 0.2 s for 10 s. Discord stops after its own number of failures and never has two requests under way for one stream [V]. The address opens in Discord's viewer at 1280 by 720.
- Another click, switching the plugin off or changing account ends the wait.
- The icon is Discord's `ScreenArrow`, `0x221` [V]. That it looks like Vencord's is a guess [G].

### Different from Vencord
- Vencord opens only a picture that is already loaded. Vinny waits for it, up to 10 s. If none comes, both do nothing.

## Functions
| Range and hash | What |
|---|---|
| `(0x84d290c, 0x84d2994, 0xedeb91dbc8b4ab50)` | `(&command)`: sends it to the player. **Replaced** [V] |
| `(0x84d2994, 0x84d2d0c, 0xfe9d5c170714ec95)` | makes kind 0 [V] |
| `(0x84d20b8, 0x84d21b4, 0xa25b71579d4a52c8)` | makes kind 1 [V] |
| `(0x84d2f30, 0x84d3148, 0x7d55ef8da608277b)` | makes kind 3 for `sounds/{}.mp3` [V] |
| `(0x84d0f94, 0x84d1144, 0x5a8524960bff450e)` | makes kind 3 for the soundboard's previews [V] |
| `(0x84d0ee0, 0x84d0f24, 0x3c1ad36caece7c0a)`, `(0x84d2344, 0x84d2388, 0x3ff1602fb3c14738)`, `(0x84d1d44, 0x84d1d84, 0x6490df395a5c7e4e)` | make kinds 0xc, 0xd, 0xf [V] |
| `(0x84208dc, 0x8423e70, 0xa4581908a5a2f34d)` | the player's thread [V] |
| `(0xbcabbec, 0xbcabfec, 0x401e7e7539010d6e)` | `(&client, key, length) -> Option<String>` (x8, 0x20 bytes): the preview's address [V] |
| `(0xe126dbc, 0xe127058, 0x4effa3bce18e791b)`, `(0xe1270ec, 0xe1274cc, 0xc2d598cb0431e9a1)`, `(0xb7a2f64, 0xb7a310c, 0x4b05779ebfd01cf6)` | whether to fetch; notes it; sends it [V] |
| `(0xe1648b4, 0xe1648dc, 0x1522ad4b49c3c3d7)` | `(cache, channel, person) -> bool`: streams [V] |
| `(0xe163aa0, 0xe163ec4, 0xf0a304403de2e072)` | `(cache, channel, person) -> &voice state` or 0 [V] |
| `(0x3f284a0, 0x3f292ec, 0xec028a59e5fc1e15)` | a stream's menu. **Hooked** [V] |
| `(0xe808910, 0xe8089a4, 0x28a1af9401c9477f)` | makes a stream's key [V] |

## Unsure
- Your own stream's preview can be a `data:` address. Whether Discord's viewer draws it wasn't seen [G].
- The preview function also refuses some keys and returns a byte at `+0x18` whose meaning isn't known. Vinny treats a refusal as "no picture yet" [G].
- That Vencord leaves soundboard previews alone was judged from its patch, not heard [G].

## To check on screen
1. NotificationVolume at 0: mute and unmute yourself, no sound. At 30: quieter. Off: as before, without a restart.
2. At 0 in a call: voices, streams and the soundboard are as loud as before.
3. A streaming person's menu, in a server, a DM call and a group call: the line, its icon, one separator, and the picture on click. With CopyUserURLs on: no second separator.
4. A stream's own menu (right click its tile): the same. Someone who doesn't stream: no line.
5. Your own stream.
