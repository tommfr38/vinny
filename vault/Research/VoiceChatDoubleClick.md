# VoiceChatDoubleClick

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-27: one click does nothing, a double click joins, one click while connected opens the call; off = one click joins.
Code: `crates/loader/src/vc_double_click.rs`.

- Row click: `+0x2beed04` -> `+0x6fba8dc` (only caller) -> `+0x6fb9d48` with connect = 1. Every other opener passes 0 [V]. `+0x6fb9cd0`'s other three callers pass 0 too.
- The join: `+0x6fb9cd0` -> `+0x6fba67c` -> const table slot `+0x3f80190`; from another server `+0x6fb9d48` calls the next slot `+0x3f7f9dc` [V]. Both are behind the click hooked.
- A first click is stopped before anything: no view change, no join [V]. The row's handler still sets and clears its own busy flag (`+0x2bcb290`, `+0x2bcb324`).
- Connected: Discord's own `+0xbd9eb74(&client, channel)`.
- Invites: no join by itself seen. `invite_accept.rs` and `invite_landing.rs` functions read don't call the join table; async continuations were not all traced [G]. So Vencord's second patch isn't ported.
