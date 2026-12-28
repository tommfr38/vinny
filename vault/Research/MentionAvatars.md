# MentionAvatars

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-28: people's pictures in messages and in the message box, with and without "@"; roles' own icons behind role mentions; off = Discord's pills, at once.

Code: `crates/loader/src/mention_avatars.rs`, `asked.rs`.
- [V] `+0x7a88244` `(box, paragraph, start, end, state, style) -> box` makes the pill of a mention. The paragraph's links are at `+0x38` (pointer, count), 0x50 bytes each: start, end, kind, then the id.
- [V] Kind 6 is a person, the id at `+0x18`. Kind 7 is a role: at `+0x18` whether there is one (1), **the id at `+0x20`**. Reading a role as a person gave role "1" and always the default icon.
- [V] `+0x7a93598` `(box, icon) -> box` puts an icon in a text. Discord uses it for servers and games. `+0x7abbabc` makes a picture from an address and takes the string.
- [V] Shared strings: tag up to 0x17 inline, 0x18 static, 0x19 counted. To let one go: take one from the count, and only at the last call `+0x4995a90` with `&word 1`. `+0x7a825e4` frees a box, not a string; using it crashed Discord twice on 2026-12-28.
- [V] Message box: `+0x61e56cc` makes the chip, `+0x66a8834` puts its text in. The chip has its text at `+0x58` (a box and its vtable), at `+0x68` a counted box `{strong, weak, has server, server, user}`, and colours at `+0x78` text, `+0x88` behind, `+0x98` and `+0xa8` the same under the pointer. The number in its element id is a hash, not the person's id.
- Someone Discord didn't know at the first draw is looked for again when members arrive (`GUILD_MEMBERS_CHUNK`, `GUILD_MEMBER_LIST_UPDATE`).

Differences from Vencord: the picture doesn't start to move under the pointer. A role without an icon gets Discord's `icons/Group.svg`. Someone unknown gets no picture. Options need no restart. In the message box a chip with a picture keeps its background under the pointer.
