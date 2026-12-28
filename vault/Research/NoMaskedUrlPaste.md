# NoMaskedUrlPaste

Port of Vencord's: a link pasted over selected text replaces it. `crates/loader/src/no_masked_url_paste.rs`, stable 2.0.102170.

- [L] Phoenix does make masked links: a word selected and `https://example.com/vinny` pasted gives `[word](https://example.com/vinny)`. Reading the code alone had said it doesn't (this note's first version); the screen said otherwise.
- [V] The message box's paste (`+0x3c970c4`, then `RichTextState`'s `+0xa12707c`) asks a callback of the box for a replacement (`blr` at `+0xa127220`). For the composer it ends in `+0xd73de2c (selected, len, pasted, len) -> Option<String>` (x8), which formats `[{}]({})` (`+0x164d51b0`). A first word of -1 is "none": the plain text is pasted.
- Vinny answers "none" while the plugin is on. Three callers, all the same callback (`+0x621fbf8`, `+0x623f978`, `+0x623f98c`): every text box that makes masked links stops, as in Vencord.

Seen on screen 2026-12-28: off, a masked link; on, the bare link.
