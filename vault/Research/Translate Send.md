# Translate Send: a message that waits for the web (2026-12-22)

Stream D of [[Research/Translate]]. Stable 2.0.101989, offsets from vmaddr 0x100000000. **[V]** read in the code, **[G]** guess. Seen on screen 2026-12-22: [[Log/2026-12-22]]. Code: `send_wait.rs`, `send_hook.rs`, `drive_upload.rs`, `thread_send.rs`.

## What Vencord and Discord's web client do [V]
Read in `src/api/MessageEvents.ts`, `src/plugins/_api/messageEvents.ts`, Translate's `index.tsx`, and Discord web's `web.e0c8523067f57eee.js` (public, 2026-12-22).
- The listener is awaited inside Discord's `onSubmit`. The text, files, stickers, reply and channel are those of the Enter.
- While it is awaited `submitting` is true: another Enter does nothing (`if (submitting) return`). The box is only drawn as disabled (`useDisabledStylesOnSubmit` is a class name there).
- Afterwards the **whole box** is emptied, with anything typed meanwhile. In another channel by then: the message still goes to the first one, and that channel's draft is emptied.
- **A listener that throws doesn't stop the message:** `_handlePreSend` catches it, logs it and goes on. Translate throws after its toast, so **Vencord sends the message untranslated when translating fails.** Vinny sends nothing, as the plan asks: a difference on purpose, and the plan's description of Vencord was wrong there.
- The "Auto Translate Enabled" tooltip is set **before** the request, for every message with text, whatever comes of it.

## What Vinny does
| Case | What happens | Why |
|---|---|---|
| Enter | Message freed, box untouched, web asked on its own thread | everything is taken further down than the hook |
| Answer | Discord's submit again in the same pane; plugins from the typed text, the answer in place | |
| Failure, empty answer | toast, nothing sent | |
| Enter again meanwhile | same request: nothing. Another text: a new request, the old answer counts for nothing | web ignores it too |
| Text, sticker, files, Drive files, reply (or its ping switch) or Send Later changed | nothing sent, toast; Enter sends | Vencord would send the old text and lose the new |
| Other chat, pane or window closed, other account | nothing sent, toast; Enter there sends at once (answer kept) | Vencord sends to the first channel; Vinny can only send what a pane shows |
| Plugin switched off, language changed | nothing sent, toast | it would go untranslated |
| Too long, slowmode | Discord's own notice, box kept, answer kept | |
| "Hold on!" | before: `confirmed` (and "sent at once") is kept in the ticket. After: the question's button finds the kept answer | |
| Plugins too late, Vinny's own failure, a bug in Translate, on any Enter while Auto Translate is on | nothing sent, one toast | |
| Drive upload running | held before the plugins; its own resend then waits here | |
| Drive links alone | never translated (`cant_wait`) | the text is Vinny's |
| New thread, forum post | `cant_wait`: the waiting plugin is passed over, the others count | Vencord's listeners don't see these |

**Checked twice before sending again:** `Shown` (box text, sticker, file ids, Drive files, reply, Send Later) before the submit, and in the hook the plugin must still ask the very same thing (asked once without the answer).

## Addresses
| what | guard | evidence |
|---|---|---|
| submit | `(0x3c6ff0c, 0x3c70734, 0xd847f99daca55978)` | `(pane, flag, window, cx)`. Flag bit 0 only guards the check at `0x3c701c0` (`+0xb4820d4`, forum_post_media.rs) and its dialog `+0x60b06c4` (forum_add_media.rs, "forum-add-media-to-original-post"); the callers `+0x38e361c` and `+0x3922554` pass 0 [V] |
| "this pings everyone?" (wrapped) | `(0xb74a8e4, 0xb74a918, 0xbac9e11d9ddcb77e)` | `(&client, channel, ptr, len; x8)`. Submit is its only caller [V]; it reads the first byte, 2 = no, and then nothing else of the answer [V]. The confirm goes to the send step without submit (`+0x3be3b7c`) [V], so without the wrap a resend asks twice |
| sticker of the chat box | `thread_send.rs` PEEK with kind 0 | the chat's own peek `+0xb74766c` reads the same store with the key (channel, 0) [V] |
| the pane's reply | `(0x3c7c0a4, 0x3c7c268, 0x117dc789da9f67df)` | `(pane, cx; x8 = 0x38 bytes)`, below [V] |
| Send Later's time | `(0x3be9b74, 0x3be9bb4, 0x1f9b95688015f2f2)` | `(pane, cx) -> (x0 bit 0, x1 time)`; asked by submit (`+0x3c70428`) and send (`+0x3c6f4d4`) [V] |

Find again: the pings check is the call in submit whose result byte is compared with 2, right after the trimmed text is chosen.

## The reply and Send Later, from both sides [V, read in the code; not seen live]
Neither is a field of the pane: both are records Discord keeps **per channel**.
- **Table:** `+0x3acefbc` copies a table of 40 functions registered at `+0x3932a2c` (`+0x37c2734`, TypeId `+0x10cb50a8`) from `+0x19f4fc30`. Entry `+0x58` = thunk `+0x39fb904` -> **`+0x3c7c0a4`, the reader**; `+0x60` = `+0x39fb91c` -> **`+0x3c77ea0`, the setter**; `+0x68` = `+0x3c798a0`, take (reads, then sets none).
- **Reader:** `+0xbc629c8(&client, channel)` -> `+0xbc60df0` loads the channel's record. **Setter:** compares with `+0xbc60df0`, then `+0xbc619d0` stores it under the same key (the same format string `+0x1649d99a` with the channel).
- **Record:** `+0` tag (-1 none, 2 no preview), `+8..+0x20` preview, `+0x20` message id (what a click on the bar jumps to, `+0x3d11bd0`), `+0x28` author id [G], `+0x30` pings, `+0x31` a flag. The setter compares exactly these.
- **Closing** (`+0x3d11c54`): the setter with none. **The ping switch** (`+0x3d11cc8`): reads `+0x30`, `+0xb01be9c(&client, channel, !ping)` writes that byte through `+0xbc619d0`.
- **The send reads the same:** Send Later `+0x3c8e020`, files with text `+0x3c71aac`, text `+0x3c6e8e4`, all through `+0x3bee0f4` = entry `+0x58`.
- **Send Later:** `+0x3be9b74` -> `+0xbd45d08` reads the channel's record of kind 8 (`+0xbc632e4`). Its setter `+0x3c8dd68` -> `+0xbd45f74` writes kind 8 (`+0xbc63520`) or clears it (`+0xbc60a7c`).

## Two questions about one message
- **Was endless [V in the code]; the fix is seen on screen, with `VINNY_RESEARCH_PINGS=1`:** a message that pings everyone and gets "Hold on!". Enter -> pings -> its Send Now goes straight to the send step -> "Hold on!" -> Send Anyway runs submit -> pings again -> Send Now, by then without the yes -> "Hold on!" again. The pings check is now answered "no" while a question's confirm sends too: plugins are always asked after it.
- **The same loop** with the forum dialog above, because Send Anyway passed flag 1. It passes 0 now.

## Not covered
- One plugin can wait per message (`Again` carries one answer); a second one holds the message with a toast.

## Testing
`VINNY_RESEARCH_WAIT=<ms>` holds every answer back (60 s at most), `=fail` fails it without the web, a clicked translation's too. `VINNY_RESEARCH_PINGS=1`: Discord's "Hold Up!" card for every message (its token answer), without a ping.
