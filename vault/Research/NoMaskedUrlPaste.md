# NoMaskedUrlPaste

Stable 2.0.102170. **Not ported: nothing to patch.** No masked link was found on Phoenix's paste path, so a plugin would change nothing.

## The paste path (read statically)
- [V] `chat::ComposerPaste` is `+0x3c970c4`. Files and images go to the tray; a command option takes its own branch (`+0x7c1a924`, `ops/command_input.rs`). Otherwise the update closure (vtable `+0x19f6b298`) calls `RichTextState`'s paste `+0xa12707c` and nothing else.
- [V] `+0xa12707c` asks the box's paste hook (`state+0x258`). Its only setter `+0xa12c668` has one caller, in leyline (`+0x97867c0`), not the composer. Without a hook it inserts the clipboard's text over the selection (`+0xa12f7bc`), stripping only the `mana-rich-text:` mark of the box's own copies.
- [V] The insert (`+0xa12f7bc` and what it calls) has no URL check and writes no `](`.
- [G] So a URL pasted over selected text replaces it with the bare URL. Vencord's patch removes a branch the web client has and Phoenix lacks.

## To check on screen
Type a word, select it, paste a URL. Expected: the bare URL.

Seen on screen: not yet.
