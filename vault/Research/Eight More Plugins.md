# Eight more plugins (plan, 2026-12-27)

> Done the same day. What was found and seen: [[StickerPaste]], [[TypingTweaks]], [[IrcColors]], [[RevealAllSpoilers]], [[ILoveSpam]], [[NoUnblockToJump]], [[VoiceChatDoubleClick]], [[AlwaysTrust]]. This is the plan as it was; where they differ, the notes are right.

StickerPaste, TypingTweaks, IrcColors, RevealAllSpoilers, ILoveSpam, NoUnblockToJump, VoiceChatDoubleClick, AlwaysTrust. Stable 2.0.102170. [V] read in the binary, [L] seen with lldb, [G] a guess.

Goal: all eight as in Vencord, off for the owner, each working alone, off = Discord untouched. 78 → 86 plugins, 77 → 85 of Vencord's.

## Order

First the small decisions: NoUnblockToJump, ILoveSpam, AlwaysTrust, VoiceChatDoubleClick, StickerPaste. Then the drawn ones: IrcColors, TypingTweaks, RevealAllSpoilers.

Unit tests and frozen-build guards for each, install, each plugin alone on screen, off again, then all together with the owner's 19.

## What Vencord does (source read 2026-12-27)

- **StickerPaste:** a sticker picked in the picker always waits in the box. No settings.
- **TypingTweaks:** `showAvatars`, `showRoleColors`, `alternativeFormatting` (all on). Names in "X is typing" get a 16 px picture and their role colour; a click opens the profile. With more than 3 typing: all but two by name, then "and 2 others are typing...".
- **IrcColors:** `hsl(xxh64(id + seed) % 360, saturation%, lightness%)`. `lightness` 70, `saturation` 100, `seed` "", `memberListColors` on, `applyColorOnlyToUsersWithoutColor` off, `applyColorOnlyInDms` off. Chat names and the member list.
- **RevealAllSpoilers:** Cmd (Ctrl elsewhere) + click on a spoiler opens all in that message, Cmd+Shift + click all in the chat. No settings.
- **iLoveSpam:** the user flag "spammer" (1 << 20) counts as not set. No settings.
- **NoUnblockToJump:** the check before a jump to a blocked, ignored or likely spammer's message always says yes. No settings.
- **VoiceChatDoubleClick:** a click on a voice or stage channel joins only as the second within 500 ms (counted per channel); the channel you are in reacts at once. Accepting an invite to a voice channel doesn't join by itself.
- **AlwaysTrust:** `domain` (every domain is trusted, so no "Leaving Discord"), `file` (no "Potentially Dangerous Download"), both on. Discord's warning for known bad links isn't part of it and stays.

## Entry points [V]

| For | Where | Seen so far |
|---|---|---|
| NoUnblockToJump | `+0xe0652bc` (hash `0d2b1dc1b2c0e1db`) | builds the "unblock to jump" notice from a kind (1, 2 or the spammer one); -1 in x8 = no notice. One caller, `+0x9245650`. Whoever decides on the notice instead of the jump is further up |
| ILoveSpam | `+0xa7b8344` and the row byte `+0x6c9` | a row's group kind; likely spammers are one of the kinds next to blocked (1) and ignored (2) ([[Message Plugins - Blocked]]). Hook where the byte is set |
| AlwaysTrust | `+0xb74d778` (`f7f5458fcd989237`), `+0xb73b27c`, `+0xb74dc58`; the dialog `+0x95ebaf8` | `crates/ops-chat/src/masked_links.rs`; `+0xb74d778` answers in w0, three callers. `+0x84e03f4` is the bad-link warning: leave it alone |
| VoiceChatDoubleClick | `+0x3f80190 (ws, channel, cx)` (`1a393039374ab598`), called from `+0x6fb9cd0` | the voice row's click; the join itself is `+0x3f585c8`, used by others too |
| StickerPaste | the dispatch `+0x3c850ec`, argument `stage` | already hooked by `sticker_send.rs`: `stage` 1 waits above the box |
| TypingTweaks | `+0x394dea8` (the typing line's view), `+0x8269510` (`features_ui/typing_users.rs`), `+0xa7e5274` (the sentence's parts) | `chat/src/chat/typing.rs`. Pictures and profile clicks: as in `typing_list.rs` |
| IrcColors | the name's maker `+0x3ae4b88` (`show_name.rs`, gets the role colour); member rows in `member_rows.rs` | both already hooked: add to those hooks, don't hook twice |
| RevealAllSpoilers | `+0x9f71ea0`, `+0x9f63cc0`, `+0x9f1dff4`, `+0x9f1e1fc` (`mana-gpui/src/spoiler_box.rs`) | drawing only; the click and the set of opened spoilers still have to be found |
