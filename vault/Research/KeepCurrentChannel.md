# KeepCurrentChannel

Port of Vencord's: back to the channel you were in, at start and after an account switch. `crates/loader/src/keep_channel.rs`, stable 2.0.102170.

- [V] `+0x94a8a2c(PlaceModel, &Place, cx)` puts a place on screen (probed by `server_folders.rs`, shared). Place: 3 home, 4 DM `{channel}`, 5 server `{server}`, 6 `{server, channel}`, 7 Favorites `{tag, channel}`.
- [V] `+0x94a749c(model, channel, 0, 0, cx)` opens a DM, `+0x94a917c(model, server, thread, cx)` a thread, `+0x94a7bc8(model, server, channel, 0, 0, cx)` a server's channel; each returns false if it can't find it. Discord's own `+0x94a8d08` asks for the thread first, then the channel. `+0x94a8340(model, _, cx)` goes to Favorites.
- [V] Phoenix has its own "first place" at start (a restart's kept place, or the account's navigation history). [G] how often that already is the channel you were in; Vinny goes to its saved one either way.
- Saved in `plugin-data/KeepCurrentChannel.json` as Vencord's `{guildId, channelId}`, one record for all accounts, only for the account the window draws.
- A switch is seen when the window draws another account's client. A way back is tried every 0.5 s for 10 s; meanwhile nothing is saved.

Differences from Vencord: switched on in a running Discord it only records, it doesn't move (Vencord restarts to enable). Favorites: Discord picks the channel there. Discord's own "go home after switching" isn't switched off; going back comes after it.

[L] `+0x94a917c` finds threads only; an ordinary channel needs `+0x94a7bc8`. Tried in Discord's order.

Seen on screen 2026-12-28: a restart comes back to the channel; an account switch keeps a server's channel and a DM; off, each account has its own last place. Not seen: a channel the other account can't see, Favorites, a thread.
