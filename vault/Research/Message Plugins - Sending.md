# Message plugins: sending

SilentMessageToggle and NoReplyMention, on stable 2.0.102170. Offsets are from `0x100000000`; the last number is the range's hash. **[V]** was read in the binary, **[G]** is a guess. Both were seen on screen on 2026-12-25 ([[Message Plugins]]).

## SilentMessageToggle

A bell in the main chat's message bar (`composer.rs`), between SendTimestamps' button and SilentTyping's. While it is on, what you send goes silently.

**How Discord does it [V].** The only thing that carries "silent" from the message bar to the request is the text itself. A message whose text starts with `@silent`, then whitespace or the end, loses that word and gets the message flag `0x1000`. This happens in the send task, before the grey row and the request are made.

**What Vinny does.** While the bell is on, the send hook puts `@silent ` in front of the message's own copy of the text, after every plugin has had its say. Nothing appears in the box. Discord takes it off again and sets its own flag.

| What | Range | Hash |
|---|---|---|
| takes `@silent` off | `0xe2eaffc..0xe2eb050` | `0xd8dc714ba6845f18` |
| its check | `0xe2eb050..0xe2eb158` | `0x81c1c53598a096c5` |
| the text's task, calls it | `0xba62740..0xba65640` | `0x437f414730d10ff7` |
| the files' tasks, call it | `0xaf5fa68..0xaf62cd4` | `0x3f4986424d932913` |
| | `0xaf85bc8..0xaf88e24` | `0xf6072a877bb9e3ad` |
| the files' request | `0xbd95cb8..0xbd965a8` | `0x1519550a86f5a83d` |
| sends a picked GIF, **hooked** | `0x3c8522c..0x3c855e8` | `0xe01439bddd8383a2` |
| the GIF's task | `0x3bae6fc..0x3baf14c` | `0x9537f341137ef6f8` |
| from there to the text's task | `0x3b90010..0x3b9014c` | `0x85bf35723766219f` |
| | `0xbc107c0..0xbc108a8` | `0xb1b66fa3be480104` |
| | `0xba624a4..0xba62740` | `0xba827e80eee21e73` |

- **Too long:** Discord counts a text without its `@silent`, but a text with files with it. So with files Vinny asks Discord's own check first. If it is too long, Discord says so, nothing is sent, and the box and the bell stay as they are.
- **GIFs from the picker** have their own route. Its link ends in the text's task [V], so it gets the prefix too.
- **Stickers sent at once** have no text. While the bell is on, a picked sticker goes through the box and Enter, the way FakeNitro's do.
- **If the text can't be read,** the message isn't sent. One that should be silent never goes out loud. A GIF that can't be changed does go as Discord sends it.
- The icon is Discord's `icons/BellZ.svg` with `icons/Slash.svg` over it while off.

**Differences from Vencord**
- The bell goes off when another channel is drawn in the main chat. Leaving for a page without a message bar (Friends) and coming back to the same channel keeps it on.
- With Auto Disable, the bell goes off when the message really goes on to Discord. A message that a plugin stops leaves it on. A GIF switches it off even if Discord then refuses it.
- A message that waits (a Drive upload, a question) asks the bell again when it goes. If you switched channels meanwhile, it isn't silent.
- As in Vencord, the first message of a new thread or forum post isn't changed.

**Unsure**
- [G] The GIF route has a branch to `0x3c1c060` that hands the link to something else first, probably a confirmation. Whether that leads to the same task wasn't read.
- A sticker without text goes silently too (seen live).

## NoReplyMention

**How Discord does it [V].** Every reply starts in the message action `0x3af9fdc..0x3afa4c0` `0x4915f9030a270236`, `(&{pane, window, cx}, what, message id, flag)`, with `what` 0. That covers the menu, the hover toolbar, the reply key and the row's own action, and MessageClickActions calls it too. It leads to `0x3ca4a40`, the only function that sets a pending reply. The reply pings unless the flag is set (Shift was held) or the message is yours.

**What Vinny does** (`reply_ping.rs`). It hooks the action and, for a reply, changes only the flag to what the plugin says. So the reply bar shows the real state and its "@ ON" switch still works.

| What | Range | Hash |
|---|---|---|
| a member of a server `(cache, server, user)` | `0xca4d360..0xca4d454` | `0x93d8ffd42b3660a7` |
| your own roles; shows where a member's roles are (`+0x38`, count `+0x40`) | `0xc6d4d38..0xc6d4e54` | `0x92bf05429972f4f9` |
| `(cx) -> store` | `0x3d06ea0..0x3d06f2c` | `0xb58bd51cf4b4fd59` |
| `(store) -> &client` | `0x9567018..0x9567020` | `0x71e0d9b63650a972` |

The author comes from the cached message. The cache's lock is taken and given back before Discord goes on. The action's own steps and tables are checked by `message_actions.rs`; if they differ, neither plugin does anything.

**As in Vencord:** the lists are searched as text, so any part of a listed number counts, and a member Discord hasn't loaded has no roles.

**Differences from Vencord**
- A reply to your own message never pings: that is Discord's own rule, applied after the flag.
- In direct messages Discord hides the switch, so there the plugin's choice can't be changed on the bar.
