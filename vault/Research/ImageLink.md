# ImageLink

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/image_link.rs`, `crates/vinny/src/plugins/image_link.rs`.

- Phoenix hides such text natively. One rule decides: `+0xd6e2a7c` (one `image`/`gifv` embed and the text is one link to it), six argument registers, no stack ones [V]. Asked from `+0x7afd6c8`, the function holding `+0x66215a4` and `+0xa88c10c` [V].
- While on, the replacement answers false.

## Differences from Vencord

- The reply quote's own "Click to see attachment" check (`+0xd6e2c18`) is left as it is, as Vencord's patch leaves the web's.
- Rows already prepared may keep their old look until drawn afresh, for example after switching channels [V].

Seen on screen 2026-12-28 on a linked png: on, and off. After switching off, a message on screen keeps its link until the channel is opened again (Vencord needs a restart).
