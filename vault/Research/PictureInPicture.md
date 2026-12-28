# PictureInPicture

Stable 2.0.102170. [V] read in the binary, [L] seen live or in a run, [G] a guess.

Code: `crates/loader/src/picture_in_picture.rs` (Discord's side), `crates/loader/src/picture_window.rs` (the window), `crates/vinny/src/plugins/picture_in_picture.rs`. The window can be tried without Discord: `cargo run -p vinny-loader --example picture_check -- FILE.mp4`.

## What Phoenix has

- `media_pip` (`+0x3cc45ec`, setting `desktop.media_pip`) is a card inside Discord's window, and the voice pop-out is for calls. Neither is a window above other apps [G, from their names and strings]. So the window is Vinny's own.

## The button

- `+0x95eccd8` `(&props, window, app)` builds the row of buttons over a tile [V]. It hands the row's box to `+0x95dc5a4` `(box, &props+0xb0, &theme)`, whose only caller it is, and adds its own buttons to the box after that [V]. Hooked: a child added there comes before Discord's buttons and shows and hides with them.
- The Download action is at props `+0xa0` (an `Rc`), its table at `+0xa8` (`+0x19f59468`, set by `+0x3a10f38`) [V]. In the `Rc` the address is a counted text at `+0x28` (text 16 bytes in) and its length at `+0x30`: `+0x3ba604c` opens exactly that [V].

## Discord's player

- A player's view renders in `+0x6af79b8` `(&mut view, window, cx)`; `cx` is the App, then the view's id [V]. Hooked, to remember which view shows which address.
- The view's handle is at `+0x8a0`. `+0x921be24(&handle)` gives a text the view compares with a source (`+0x6ae7840`) [V]; that it is the file's address is [G].
- On the handle, all `(&handle, app)`: play `+0x921be2c`, pause `+0x921c620`, seek `+0x921c6b8` (seconds in d0), state `+0x921be5c` (through x8, freed by `+0x91b3928`) [V]. Play and pause are told apart by the toggle `+0x921c650`.
- The state: position f64 `+0xc0`, volume f32 `+0xd0`, playing `+0xda`, muted `+0xde` [V].
- Behind them are the player's own play `+0x4ef2cc4`, pause `+0x4ef2eac` and position `+0x4ef3738` [V].

They are called on the UI thread, with the window idle, and only while gpui still has the view's id.

## The window

- A floating `NSPanel` in every space with macOS' `AVPlayerView`. AVKit is loaded with the first window.
- `picture_check` [L]: starts at the given second, loops, stops at the end without loop, closes with its own button, and closes by itself when macOS can't play the file. Every player was freed.
- AVKit never frees a player whose video failed [L], so the view gets the player only once it is ready.
- Counting players: Vinny holds a weak reference and writes `PictureInPicture: the player is gone, N left` to its log after macOS freed it. After closing, N must be 0.

## Differences from Vencord

- Only mp4, mov and m4v: macOS doesn't play webm.
- A second click on the same video closes the window. In Vencord it starts it anew.
- If Discord's own player isn't found, the video starts at the beginning and Discord's isn't paused.
- If the chat with the video was left meanwhile, closing the window starts nothing.
- A changed Loop counts for the open window too.
- The button is also on a file card whose Download is such a video, if Discord shows its hover buttons there [G].

## Probe wanted before trusting the above

`pictureinpicture_probe.py` (scratch folder; 15 s; kinds and yes/no only). A first run of 15 s saw nothing: no video was on screen. During it: open a chat with an mp4 video, play it, rest the mouse on it, pause it.

- `view ... source: https host=cdn or media ext=.mp4`: the text is the address. `no-address`: it is something else, and position and pause can't be carried over this way.
- `corner ... address: https host=cdn ext=.mp4 is_a_view=True`: the button gets the right file and the player is found by path. `is_a_view=False`: the paths differ. `other action`: another table, no button.
- `play` and `pause`, each once, with a sensible `pos`: the calls are the ones meant.
- No `corner` line: a video tile's buttons are built elsewhere, and there is no button.

## To check on screen

1. Plugin on, mouse over an mp4 in the chat: the button is left of Download, tooltip "Toggle Picture in Picture".
2. Play the video to about 5 s, click the button: Discord's pauses, the small window goes on at 5 s with the same volume.
3. Click another app: the small window stays above it, also beside a full screen app.
4. Close it with its own button: Discord's video goes on from there; the log says `0 left`.
5. Click the button twice: the window opens, then closes.
6. Loop on, let it reach the end: it starts again. Loop off: it stops at the end.
7. Open it, turn the plugin off: window and button go; the log says `0 left`.
8. Open it, quit Discord: the window goes and no sound is left.
9. Click the button on a video never played: it starts at the beginning.
10. Click the button: the big viewer doesn't open and nothing else is clicked.
11. A webm video and a picture: no button.

## Seen on screen

2026-12-28/29: the button, the window playing on above Discord, moving and closing it, loop on and off, and the plugin switched off while it is open.

Not seen: above other apps in full screen, quitting Discord with it open (8), and a video never played before (9).
