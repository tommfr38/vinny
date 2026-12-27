# New Guild Settings

Vencord's NewGuildSettings for Discord Phoenix stable 2.0.102170 (macOS arm64). `[V]` = read in the code or measured, `[G]` = guess. Plan: [[Handoff Plugins]].

Code: `crates/loader/src/new_guild_settings.rs` (join, patch, menu lines), `crates/vinny/src/plugins/new_guild_settings.rs` (options, which events count), `friend_invites.rs` (Discord's runtime and the request probe).

## Saving a server's settings
- `+0xbb84bc8 (x8 future, &client, 1, server, &patch, overrides, how many)` is an async fn that all of Discord's own notification settings go through. It changes the cache at once and returns a future of 0x78 bytes that sends the PATCH. [V]
- `+0x56e9828 (x8 out, future, context)` polls it. Output 0x80 bytes, the first four: -2 not done, -1 saved, else an error. The future points into itself after the first poll, so it must not move. It needs Discord's tokio runtime. [V]
- The patch, 0x40 bytes [V, from the serializer `+0xc513fb4` and the empty patch `+0xc70c0f4`]: +0x0 1 if there are flags, +0x8 flags, +0x10 mute time (-1 none), then bytes +0x38 muted, +0x39 suppress @everyone, +0x3a suppress roles, +0x3b mobile push, +0x3c hide muted channels, +0x3d mute events (each 2 = leave it), +0x3e highlights, +0x3f messages (each 0xff = leave it).
- "Show all channels" is in the flags: `1 << 13` all are shown, `1 << 14` only those picked. The flags are replaced whole, so Vinny reads the present ones first: a hash table at cache +0xc0b8, entries of 0xb8 bytes, `1` and the server's id first, flags at +0xa0. [V]

## Seeing a join
- A request about to be made (`+0xcf1a32c`, state byte +0x448 = 0) has its address at +0xa0 (pointer, length) and its method at +0xd0 (2 POST, 3 PUT). [V, measured with ids masked]
- Joining from Discover is `PUT /guilds/{id}/members/@me?lurker=false`; looking around first is the same with `lurker=true` and more in the query. An invite is `POST /invites/{code}`. [V for the first two paths; the values of `lurker` and the invite path are G]
- Vinny applies the settings when a `GUILD_CREATE` with a fresh `joined_at` comes within 60 s of such a request, and the server isn't yours. So servers you are in already, servers back from an outage and servers you make are left alone. That Discord sends this event after a join from the preview is [G].
- `GUILD_JOIN_REQUEST_UPDATE` with `APPROVED` for yourself counts too, as in Vencord.

## Seen on screen, 2026-12-27
- "Apply NewGuildSettings" under the server's name, below Privacy Settings, with a gear. On the test server it muted it and turned on Suppress @everyone, roles, highlights and Mute New Events; Discord saved it. With the options off it turned all of it off again.
- Looking around in a public server changed nothing.
- **A real join: tested by the owner, works** (reported 2026-12-27). Claude couldn't: Discord asked for a CAPTCHA, which only the owner may answer.
- **Not seen by Claude; seen by the owner (said 2026-12-27):** "Show all channels" on a server with channels to pick, the right-click menu's line, an approved join request.

## Differences from Vencord
- One request, not up to three; the result is the same.
- An invite to a server you are in already changes nothing; Vencord applies the settings again.
- "Show all channels" looks only at whether channels are picked, not at the server being a Community.
- If Discord refuses, Vinny says so.
