# VoiceDownload

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/voice_download.rs`, `crates/vinny/src/plugins/voice_download.rs`.

- Phoenix's player has no download control; the message menu has "Save File" [V].
- The player's render `+0x3cc6f8c`: `(&mut view, window, cx)`, element through x8, no stack arguments [V]. It is wrapped in a row with the icon after it.
- Starting playback (`+0x3bdc8a0`) loads the string at view `+0x50` (its text pointer at `+0x58`) [V]. It is the file's address [V, on screen]; it is still used only if it is on one of Discord's file hosts.
- A click opens it in the browser, as Vencord's does on desktop, whether DirectFileDownload is on or not.

## Differences from Vencord

- The icon is beside the player's card, not inside it after the volume control.

- `cx` is a `&Context` whose first word is the App. Handing it to the icon builder as the App crashed Discord (12-28, fixed).

Seen on screen 2026-12-28: the icon, a click (the browser saved the .ogg), off = gone at once.
