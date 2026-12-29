# SpotifyControls

Stable 2.0.102170. Tags: [V] read in Discord's code, [L] seen in the running app, [G] guess.
Code: `crates/vinny/src/plugins/spotify_controls.rs` (settings, what the player knows, requests),
`crates/loader/src/spotify_controls.rs` (hooks, drawing, mouse, menus).

**Seen on screen 2026-12-29**, with Spotify Premium: steps 1 to 16, 19, 20 (names and commas), 23, 24 and 25
of the list below, in the DM list, a server's channel list, with an open folder and with BetterFolders' second
list. Claude didn't see 17 and 18 (Spotify itself opens), 21 (five minutes paused) and 22 (another account).
The owner tested the plugin too and said the same day that it works.

## How it works

- **What plays.** Discord keeps a websocket to Spotify for your connected account.
  `+0xe62e178 (text, length) -> events` reads each of its messages on a background thread [V]; it ran
  once in 42 s with a 16 byte answer to a ping [L]. Discord keeps too little of the state (no shuffle,
  not which repeat), so Vinny reads the same text itself and then lets Discord go on. The event's
  shape is Vencord's; Discord's own reader looks for the same `type`, `event` and `state` [V], and
  real ones are read [L].
- **The state at the start.** Spotify tells changes only. When the panel is first drawn for an account,
  Vinny asks once: Discord for your connections, Discord for that Spotify account's token, Spotify
  for `GET /v1/me/player`. Only the question to Discord is tried again (five times, three seconds
  apart), for an early start. It changes nothing.
- **The token.** Discord's own answer to `/users/@me/connections/spotify/<id>/access-token`, through
  Discord's own client. Kept in memory, forgotten when the plugin goes off or the account changes,
  sent only to `https://api.spotify.com/` (checked before each request, no redirects), never logged.
- **Clicks.** One request each. Only a 401 (old token: nothing happened) gets a new token and one
  second try. The log has the status code and nothing else.
- **The panel.** `+0x72aca3c (view, props, app) -> box` draws the account panel [V], called with the
  arguments expected, returning to `+0x7245054` [L]. With a player the box is put under the player in
  a column. The player is a box with a drawn part, as `press.rs` lays over boxes. Without a player the
  box is returned as it is.
- **Room for it.** A workspace keeps how high what lies over the account's own row is (`Rc` at +0x7b8, f32 at
  0x10, before zoom); Discord measures a call's panel and writes it (`+0x71bc100`, through `+0x6fd099c`) [V].
  Three places end their lists above it: the server rail (`+0x723fb20`), the DM or channel list (`+0x7249ea8`)
  and a notice at that list's end (`+0x7227c7c`). Vinny adds the player's height while one of them runs and puts
  the number back. One draws inside another, so only the outermost adds it [L].
- **The mouse.** An element's lists of listeners [V, `+0xab33400`]: down +0x198, up +0x1b0, movement
  +0x1e0. Movement and release are told to every listener in the window, so Vinny asks whether the
  mouse is on the element.
- **The time** is drawn once a second while something plays, by telling only the view that holds the
  player (window +0x2e38: views being drawn, +0x2e40: how many) [V]. If that draws nothing but
  drawing the windows does, Vinny uses the latter from then on and logs it once. Telling the view is enough [L].
- **The volume slider** is Discord's own menu slider: a menu item of kind 6 holding an `Rc` made by
  `+0x42a23b8` from `{label, name, slider}` [V]. The slider comes from `+0x416d610`, Vinny listens
  to it with `+0xa9e741c` and `+0xab1ce08` [V]. An event is `{u32 kind, u32 bit 0: range, f32 value}` [V].

## Differences from Vencord

- Buttons, names and the cover act when the mouse goes down, not when it is let go.
- Dragging the seek bar sends one request, on release.
- The cover's brighter look under the mouse is a light layer over it. Nothing is animated.
- No system tooltip with the whole name. Artists that don't fit are cut off at the row's end.
- "Open Album" isn't shown for a song without an album page (a local file).
- A podcast episode shows its own picture and doesn't link anywhere.
- The time stops at the song's length. Vencord lets it run on until Spotify says something.
- The first state is asked for by Vinny (see above); Vencord waits for Discord to have it.
- The round handle on the seek bar is drawn by Vinny, after Vencord's look.
- The player is a rounded card of its own over the account's, not a part of it.

## To check on screen

Something must play or have been paused under five minutes ago on the connected Spotify account.
The account needs Premium for every button.

1. Switch the plugin on while a song plays: the player appears over the account panel within about 5 s, with cover, song, artists, album, times.
2. Watch for 5 s: the left time counts every second. Log: no line "didn't draw when told to".
3. Click pause, then play: the icon changes and the music and time stop and go on.
4. Click next, then previous within 3 s: next song, then the one before.
5. Wait until 0:05, click previous: the same song from 0:00.
6. `previousButtonRestartsTrack` off, wait until 0:05, click previous: the song before.
7. Click shuffle twice: green background, then none.
8. Click repeat three times: green; green with a "1"; none.
9. Mouse on the seek bar: green bar and a round handle. Click in the middle: the song goes on from there.
10. Drag the handle and let go: the left time follows, the song jumps once on release.
11. Click the cover: large over the whole width. Click it again: small.
12. Right click the cover, "View Album Cover": Discord's picture viewer opens.
13. Right click the cover, "Open Album": the album opens in the browser.
14. Right click the cover, move the Volume slider: it starts at Spotify's volume, which follows about 0.3 s after the mouse rests. Put it back.
15. Mouse on song, artist, album: each is underlined. Click each: its page opens in the browser.
16. Right click song, artist, album: "Copy Song Name", "Copy Song Link", "Open Song in Spotify" (Artist, Album). Copy both, paste into the message box, delete it again.
17. `useSpotifyUris` on, click the song: Spotify itself opens. Off again.
18. `useSpotifyUris` off, plugin OpenInApp on, click the song: Spotify itself opens.
19. `hoverControls` on: the buttons are gone; mouse on the player shows them; moving off, also out of the window, hides them again.
20. Song with several artists (use next until one comes): commas between them, each its own link.
21. Pause and wait 5 minutes: the player goes. Starting it again needs Spotify itself or another device.
22. Switch to the account without Spotify: no player. Switch back: the player is there.
23. Restart Discord while a song plays: the player comes by itself.
24. Click your own avatar in the account panel, mute and settings: as without the player. (A right click on the avatar does nothing, also without it.)
25. Switch the plugin off: the panel is as Discord makes it. On again: the player is back.
