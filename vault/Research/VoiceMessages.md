# VoiceMessages

Port of Vencord's (by Ven, Vap and Nickyux): "Send Voice Message" in the menu of the message box's "+" opens a window that records or takes a sound file, plays it and sends it as a voice message. `crates/loader/src/voice_messages.rs` (menu, window, sending), `voice_audio.rs` (sound), stable 2.0.102170.

## Discord's own recorder
- [V] Phoenix has one: a bar in the message box with delete, stop, send and a preview, opened by "Record Voice Message" in the same menu or by Option+R.
- [V] It is shown only if the experiment `2026-09-desktop-voice-message-recording` is on (off by default) and the voice engine can record: `+0xbba1fe4 (&client)`, asked by the menu at `+0x3c8f64c`. [G] whether it is on for a given account: the menu shows it.
- [V] It can't take a file, and starting it takes only a path: no choice of noise suppression or echo cancellation.
- Vinny leaves it and its experiment alone. Where it is shown, the menu has both lines.

## The menu
- [V] `+0x3c8efa0 (x8 element, pane, cx)` builds the menu, with one caller (`+0x3ca5a00`). Its element is 0xb0 bytes (`+0x7f8cfd0` writes it, the caller copies it). The pane starts with whether it has a channel, then the channel.
- [V] Its items are a `Vec<MenuItem>` on the stack, which `+0x720241c (&mut vec) -> Rc` takes over, called once (`+0x3c8f87c`). 46 places call it, so Vinny only adds its line while the menu is being built on that thread.
- [V] `+0xbba16e0 (&client, channel) -> bool` says whether voice messages may be sent there. Discord's own line and its send ask it, and so does Vinny's line.

## Sending
- [V] The recorder's send (`+0x3c19188`) makes a future of 0x458 bytes, polled by `+0x3b95124 (x8 out, future, context)`: the message replied to (+0), whether it pings (+8; 2: no reply), the client's `Arc` (+0x10), the clip's `Arc` (+0x18), the channel (+0x20), its state (+0x450, 0 at first). It takes over both counts and gives them back at its end.
- [V] The clip, after the two counts: the waveform as base64 text (cap, pointer, length), an `Arc<Vec<u8>>` with the file, the seconds as f64. `+0x3b8b3d4` makes it, `+0x60af324` frees it (0x38 bytes).
- [V] The poll asks for the permission again, uploads and sends. Its answer's first word: -1 not done, 2 an error, else the message. It never asks for the experiment. Discord signs the request; Vinny never sees the token.
- One click makes one future. It is never made again after a failure.
- The chat's reply is read and dropped by the functions Translate and QuickReply use (`+0x3c7c0a4`, `+0x3c77ea0`).

## Sound
- macOS's own frameworks only. The microphone is an audio unit, opened by "Start recording" and closed by "Stop recording", closing the window, its Discord window going, or the plugin going off. macOS asks for the permission as it does for any app; its "no" stands.
- A recording is only in memory, never in a file.
- AudioConverter makes Opus but macOS can't write it into Ogg (`fmt?`), so Vinny writes the pages itself. Tested: macOS reads the file back with the same length and loudness.
- The voice processing unit only starts if what it records and what it plays have the same format. Before, only the first was set, and macOS logged `client-side input and output formats do not match (err=-10875)` (AUVPAggregate.cpp), read in the system log. Vinny now sets both and plays silence. [G] That it starts then: its log line says "recording with noise suppression and echo cancellation, after N ms". If it can't start, it records without and logs that.
- Setting that unit up takes macOS about 1.1 s (system log: created 34.17, refused 35.29). The refusal and the second try made it 1.8 s. The window says `STARTING` until the microphone runs, and the time counts from there. The microphone isn't opened ahead of the click.

## Differences from Vencord
- One switch for noise suppression and echo cancellation (`noiseSuppression`): macOS's voice processing does both or neither. Vencord has two.
- The microphone is macOS's default one, not the one chosen in Discord.
- A file that isn't Ogg Opus is turned into it. Vencord sends it as it is and warns that iOS can't play it, so that warning isn't here.
- 20 minutes at most, recorded or chosen.
- "Upload File" waits while a recording runs.

## To check on screen
First the probe `voicemessages_menu.py`: attach, open the "+" menu of a chat once. Expected: `menu` with `has_channel=1 channel_is_id=True caller=+0x3ca5a04`, then `gate`, then `tidy` with the number of items in the menu.
1. Plugin on, open the "+" menu in the test server: "Send Voice Message" with a microphone is the last line. Off: the menu is Discord's.
2. Click it: "Record Voice Message" opens, with "Send" greyed and `0:00 ----`. Escape, the cross and a click beside it each close it. Typed letters don't reach the message box.
3. "Start recording": macOS's orange microphone dot appears, the time counts, `RECORDING`. "Stop recording": the dot goes, bars and a play button appear.
4. Play: it is heard and the bars fill. Pause and play: it goes on from there.
5. "Send": the window closes, a toast says so, and one voice message appears, which plays on the other account and on a phone.
6. Reply to a message first, then send one: it is a reply, and the reply bar is gone. With the ping switched off, it doesn't ping.
7. "Upload File" with an mp3 or m4a: preview, then sent. With a text file renamed to .mp3: "Failed to parse selected audio file".
8. Close the window while it records: the orange dot goes. The same for switching the plugin off and for closing Discord's window.
9. A channel where the other account may not send voice messages: no line in the menu.
10. The switch off, a recording with a fan or music near: more noise than with it on.
11. Open the window, change to another channel, send: it goes to the first channel, without a reply.
12. Microphone refused in macOS's settings: "Failed to start recording", and nothing else happens.
13. BetterUploadButton on as well: a right click on the "+" opens the menu with the line in it.

Seen on screen 2026-12-28/29: recording, playing, sending, a picked file, the preview, the window above a loaded YouTube player (its clicks stay in the window), and no line in the menu in a channel where the second account may not send voice messages.

Not seen: macOS refusing the microphone (12), and whether the noise reduction (10) can be heard.
