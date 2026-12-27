# NoUnblockToJump

Stable 2.0.102170. [V] read in the binary, [L] seen with lldb or on screen, [G] a guess.
Code: `crates/loader/src/no_unblock_to_jump.rs`. Seen on screen 2026-12-27 from a reply's preview: on, the jump scrolls there, unfolds the group and marks the message; off, the notice.

- Chain: chooser -> spawn -> alert `+0x9245650` -> text `+0xe0652bc` [V].
- Choosers, copies of one generic: `+0x7b335c`, `+0x7b3590`, `+0x189bac4`, `+0x3ae7cd0`, `+0x3ae7eb8`. `(x0, &notice, callback, cx) -> w0`. Notice `1<<63` = none: drops the callback, returns true, the caller jumps [V].
- **The sixth copy, `+0x3ae80a0`, only shows the notice:** its caller `+0x38d75fc` ignores the answer [V]. This is the reply preview's. The first version hooked it like the others, so the notice went away and nothing jumped [L].
- There the choice is made before, in `+0x3c7bedc(chat, channel, reply, message, cx)`: `+0xe1d9c84(cache, channel, reply, message; x8 = notice)` [V], its only caller. None: jumps with `+0x3c7fb70`. Else the notice is put off to later (`+0x3a1220c` -> `+0x3907138` -> `+0x38d75fc`). Vinny hooks `+0xe1d9c84`; the notice left out is freed with Discord's `+0x3aa1584`.
- The root is `+0xe1da3f0(cache, message; x8 = notice)`: blocked (`1<<63 + 1`), ignored (`+ 2`), or a likely spammer's name as a `String` ("Are you sure?", with "Jump to Message") [V, L]. iLoveSpam leaves the last one out too.

Not seen on screen: the other five ways (search results, pins, links and so on; which is which wasn't looked up).

## How it was tested
Made-up people and messages, handed to Discord on this computer only (nothing sent; the code is gone again). A jump needs a target Discord's server knows, in its right place in the list: with a made-up id even an ordinary jump doesn't move [L].
