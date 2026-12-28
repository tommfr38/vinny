# StreamerModeOnStream

Port of Vencord's: streamer mode on while you stream. `crates/loader/src/streamer_on_stream.rs`, stable 2.0.102170.

- [V] `+0x268d4c` (the "toggle streamer mode" action) calls `+0x84d9294(!on, 0, cx)`, or `+0x84d9554` with a window's account. Vinny calls `+0x84d9294`, inside an update of the window's root view.
- [V] Phoenix handles `STREAM_CREATE` / `STREAM_DELETE` on its own gateway (go live waits for `STREAM_CREATE`). `stream_key` ends in the streamer's id.
- [G] Whether a stream you start from another device reaches this client (Vencord follows those too, if it gets them).
- [G] With two accounts, the setting switched is that of the account on screen, not of the one streaming.

Seen on screen 2026-12-28: going live in a voice channel switched streamer mode on, stopping switched it off; with the plugin off nothing changed.
