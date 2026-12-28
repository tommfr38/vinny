# AlwaysAnimate

Stable 2.0.102170. [V] read in the binary, [L] seen with lldb, [G] a guess. `crates/loader/src/always_animate.rs`. Seen on screen: 2026-12-28, see the end.

Vencord's has no options. It sets every `canAnimate:` to true, and the same for a member's status emoji, a server's banner, gradient names (chat, member list) and name plates.

## How Discord decides

There is no one place: each surface asks for the pointer itself. What comes after is shared:

- [V] `+0xa1c28bc (app)`: is motion reduced (`app+0x5f1`, or the settings' `+0xb3`). `+0xa1c2644 (window, app)`: the window is in front and motion isn't reduced.
- [V] `+0xd22327c (prefs, kind, asked, visible part)`: Discord's own rules for emoji (0), GIFs and stickers (1, 2) and icons (3 to 5). Emoji follow "Play animated emoji" there with no pointer. The member list asks for a status emoji with fixed yeses (`+0x2b96c2c`).
- [V] A picture's description has a mode at `+0x85` (0 still, 1 plays in a window in front, 2 always); `+0xa5989fc` has the last word when it is loaded.

Vinny answers "the pointer is on it" and leaves the rest alone:

| Surface | Where | What Vinny does | |
|---|---|---|---|
| Avatars | `+0xa23d580` | animated picture there (`+0x40` isn't -1): `+0x60` = 1 | [V]; the function and both fields' place [L], an animated one not yet |
| Names with a gradient or a style | `+0x95efd24` | `+0x107`: 1 (still effect) becomes 2 (moving) | the check of 2 against `+0xa1c2644` is [V]; plain names have 0 [L]; that 1 is a name off the pointer is [G] |
| Avatar decorations | `+0xd23c9ec (when, reduced)` | yes in a window in front, unless reduced | [V]; called for member rows with "off the pointer", window behind [L] |
| Server icons in the server list | `+0x1b8a914` in `+0x1b8a728` | the branch on the pointer is a `nop` | [V] |
| Name plates | `+0x82be6c8` in `+0x82bdac0` | the branch on "pointer or picked" is always taken; reduced motion was asked before | [V] |
| Server banner over the channels | `+0x2cb7d1c` in `+0x2cb7614` | mode 1, only reached with an animated banner | [V] |

`when`: kind at 0 (0, 1: under the pointer, for some time; 4: under it or picked; 6: speaking; 2, 3, 5: neither), `+8`, `+9`, and for 0 and 1 the window at `+0x10`, off the pointer at `+0x11`. The kind's names are [G].

## Not changed

- Status emoji: already move without the pointer when "Play animated emoji" is on [V].
- GIFs, stickers, emoji in chat: Discord's own settings for them stay.
- The small emoji beside a name in the DM list: only a still address is made there (`+0x557d628`) [V].
- Server icons outside the server list, profile banners and effects: not looked into.

## Differences from Vencord

- "Reduce motion" is respected, and nothing moves behind another window, as Discord does itself.
- Discord's settings for GIFs, stickers and emoji win.
- A server's banner no longer stops by itself after a while.

## Cost

Not measured: it needs a list with many animated avatars on screen. Vinny's own part is one byte per avatar and name drawn. The pictures are Discord's: each one that moves is downloaded and drawn frame by frame, which it otherwise only does under the pointer.

## To check on screen

1. Off, with the window in front: an animated server icon, avatar, decoration, name plate and gradient name are still, and move under the pointer.
2. On, no restart: they move by themselves. "Reduce motion" stops them; so does another window in front.
3. A server with an animated banner: it moves and goes on moving.
4. A long member list scrolls as smoothly as with the plugin off.
5. Off again: everything is still without the pointer.

## Seen on screen (2026-12-28)
- On: all animated avatars in the chat and the member list move without the pointer, and an animated server icon does. Off: only the avatar of the message under the pointer. [L]: an animated avatar has `+0x60` = 0 before Vinny, a server icon 0 or 1 by the pointer.
- In a channel with a few animated avatars Discord took about 10% of a processor core with it on, 1% with it off.
- Not seen: gradient names, decorations and server banners (nobody on screen had one). The owner's name plate doesn't move under the pointer either, so it proves nothing. The avatar in your own account panel stays still.
