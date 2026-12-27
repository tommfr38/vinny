# StickerPaste

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-27: a standard sticker and a server's sticker (through FakeNitro) wait above the box and nothing is sent; off = sent at once.
Code: `crates/loader/src/sticker_send.rs`.

- Every pick goes through `+0x3c850ec`; `stage` 1 waits above the box [V]. On: `stage` is always 1, set before the FakeNitro and silent checks, so neither presses Enter.
- `install` (FakeNitro) needs the send hook, sticker facts, Discord's sticker answer and the file add. `install_paste` hooks the dispatch alone if those failed [V].
- Other callers: `+0x3c72c28` already passes 1; the trait slot `+0x3a01060` passes its own and is forced too [V].
