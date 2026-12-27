# Media and Call Plugins

Five plugins that are ported but have no hooks, started 2026-12-26 for Discord stable 2.0.102170. **Status: done on 2026-12-27, all five seen on screen.**

Goal: 64 of 70 plugins run, each as Vencord's, each on its own, Discord untouched when off.

| Part | Plugins | Note | New files in `crates/loader/src` |
|---|---|---|---|
| A | BlurNSFW | [[Media Plugins - Blur]] | `blur_nsfw.rs` |
| B | Dearrow | [[Media Plugins - Dearrow]] | `dearrow.rs` |
| C | CallTimer | [[Call Plugins - Timer]] | `call_timer.rs` |
| D | NotificationVolume, BiggerStreamPreview | [[Call Plugins - Sound and Preview]] | `sound_volume.rs`, `stream_preview.rs` |

## What Vencord does (source read 2026-12-26)
- **BlurNSFW:** in an age-restricted channel, pictures and videos of messages (attachments and embeds) are blurred until the mouse is over them; 0.2 s fade. Options: `blurAmount` (px, 10), `ignoredChannels` (channel or category ids).
- **Dearrow:** YouTube embeds get DeArrow's title and thumbnail when drawn, old messages too, and a button at the embed's top right puts the original back. Options: `hideButton`, `replaceElements` (all, titles, thumbnails), `dearrowByDefault`.
- **CallTimer:** the time since you joined, under "Voice Connected", in the green of that text; and "In voice for ..." in the card shown over a person in a voice channel, also when they do nothing. Options: `format` ("30d 23:00:42" or "30d 23h 00m 42s"), `showInHoverCard`. The start is the voice state's `connectedAt`.
- **NotificationVolume:** `notificationVolume` (0 to 100, 100) multiplies the volume of Discord's own sounds, not of voices.
- **BiggerStreamPreview:** "View Stream Preview" in the menus of a person who streams and of a stream; opens Discord's own preview picture in the image viewer. No line when nobody streams.

## State on 2026-12-27
Built by four agents, merged, reviewed, installed and tested on screen by the main session, each plugin alone and all five with the owner's 17. 1101 tests and 107 checks against the frozen Discord pass.

## Seen on screen (2026-12-27)
- **BlurNSFW:** three pictures in one message, a video and a YouTube thumbnail blurred; only the one under the mouse clears; the viewer opens clear; a playing video blurs when the mouse leaves; one zoom step up; 10 and 25 px; with MessageLogger a deleted picture is gray and blurred, and both go on hover; off at once.
- **Dearrow:** title, thumbnail and button; tooltip; back and forth; the player starts; "Titles" only; off at once, also while playing.
- **CallTimer:** the line in the panel, also while streaming; the card for someone without activities and for someone streaming; switched on in a call it shows the time since joining; the human format; off at once. It can take a second or two to appear after the switch.
- **NotificationVolume:** measured, not heard: the deafen sound reached Discord's player at 0.4 with 100, 0.12 with 30 and 0 with 0. The number applies while typing.
- **BiggerStreamPreview:** the line in a person's menu and a stream's; the picture in the viewer (own stream, so `data:` works or isn't used); no line for someone who doesn't stream; off at once.

## Fixed on the way
- Dearrow never started: its hook went in before Vinny's own elements were ready. It is installed next to ShowConnections now.
- BlurNSFW: a box left by a closed popout could keep the picture under it blurred (review; has a test, not reproduced on screen).

## Not seen
> Not seen by Claude. Seen by the owner (said 2026-12-27).

- **BlurNSFW in a really age-restricted channel.** The tests ran in a build that took every channel for restricted, because Discord asks for a confirmation of age there. Reading the restriction, threads, DMs staying clear and Ignored Channels have unit tests only.
- NotificationVolume by ear, and that voices, streams and the soundboard stay as loud.
- CallTimer and BiggerStreamPreview in DM and group calls and for other people; CallTimer with two accounts.
- Dearrow: a spoilered link, two links in one message, Hide Button, Thumbnails only, Dearrow By Default off.
