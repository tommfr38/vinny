# VoiceDownload

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/voice_download.rs`, `crates/vinny/src/plugins/voice_download.rs`.

- Phoenix's player has no download control; the message menu has "Save File" [V].
- The player's render `+0x3cc6f8c`: `(&mut view, window, cx)`, element through x8, no stack arguments [V]. It is wrapped in a row with the icon after it.
- Starting playback (`+0x3bdc8a0`) loads the string at view `+0x50` [V]; that it is the file's address is [G], so it is used only if it is on one of Discord's file hosts.
- A click opens it in the browser, as Vencord's does on desktop, whether DirectFileDownload is on or not.

## Differences from Vencord

- The icon is beside the player's card, not inside it after the volume control.

Not seen on screen: all of it.
