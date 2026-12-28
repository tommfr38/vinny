# OpenInApp

Stable 2.0.102170. [V] read in the binary, [L] seen running.

Code: `crates/vinny/src/plugins/open_in_app.rs` (Vencord's five rules), `crates/loader/src/open_in_app.rs`, the hook in `always_trust.rs`.

- [V] Discord asks what a clicked link does in `+0xb74dc0c` ([[AlwaysTrust]]), called from the chat (`+0x3c4e5d8`) and from everything else that opens as a link (`+0x721f620`). Both then hand an "open it" answer to `+0xa6e057c (app, address, len, ..)`, which gives it to macOS.
- Vinny asks its rules right after that answer. For a link it takes, a "Leaving Discord" answer becomes "open it", and the opening that follows on the same thread is left out. Vinny opens the app's address with `/usr/bin/open` on a thread of its own.
- Short links (`spotify.link`, `s.team`) are followed with HEAD requests first, https only, at most 10 hops.
- A profile's connected accounts open through the same path [L]. The icons of ShowConnections ask OpenInApp themselves, as in Vencord.
- The hook is Vinny's own, so OpenInApp works with AlwaysTrust off and the other way round.

Differences from Vencord: if no app takes the address, or a short link can't be followed, the browser opens; there nothing happens. Vencord's patch of the Spotify player for the web version isn't needed.

Seen on screen 2026-12-28: a Spotify link, a short Steam link, a Spotify connection on a profile; off = the browser. Not seen: Epic, Tidal and Apple Music (unit tests only), `spotify.link`.
