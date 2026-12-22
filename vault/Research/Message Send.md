# Message Send (changing a message before it goes out)

Agent "send-hook", 2026-12-17. Build: **stable 2.0.101652** only. Offsets from vmaddr 0x100000000. Tags: **[V]** read in the code, **[L]** seen live, **[G]** guess. **Live since 2026-12-17 [L]:** plain and longer text, a reply, a file with text, too long (with and without a file), empty, 21 sends in a row; also seen from a second account. Goal and rules: [[Research/Port 2.0.101652]], [[Log/2026-12-17]]. Code: `crates/loader/src/send_hook.rs`.

**The hook point: the start of `+0x5202de0(pane x0, channel x1, typed ptr x2, typed len x3, *message x4, window x5, cx x6)`.** Discord's own checks are done, the message owns one final string, and everything that follows (row, request, emptying the box, taking the reply and the files) happens further down.

## The path from Enter to the request
All [V]. It is one call chain up to the spawned task, on the main thread [L].

1. **Submit `+0x52038dc(pane, bool, window, cx)`** (pane_submit.rs). Copies the box's text (rich text entity, ptr `+0x38`, len `+0x40`) into a String, parses it (`+0xb12ca34`), classifies the result. Entered by slot 0 of the pane's table (`+0x52a8f24`, flag 1) and again after a confirm dialog (`+0x5462f38`, `+0x54cb22c`, flag 0). The dialog path returns without sending, so a message passes the hook once.
2. **Classify `+0xabfab38`** → `+0xafa7794` → `+0xbacf95c`: trims, slash command, `s/old/new`, reaction, slowmode, final text (`+0xbacbda4`, `+0xbad0ca0`), length. Writes the 0x48-byte message below.
3. Not sendable (nothing, blank, too long, slowmode, unknown command) ends here with its own notice. `+0xb020208` then counts the **typed** text for Discord's analytics (composer_analytics.rs); it runs before the hook.
4. **Warning** (`+0xabfabb8`, "this pings everyone?"): dialog `+0x51288f0` holds the String and the message; "send anyway" (`+0x51289ec`) goes on at step 5 if the pane still shows the same channel.
5. **Send step `+0x5204104`**: `s/old/new` and reactions leave here (`+0x52037d4`). Anything else is copied to its own stack and given to `+0x5202de0`, whose **only caller** this is. The callee owns and frees the message.
6. **`+0x5202de0`** looks at permissions (`+0xb1c2c0c` files, `+0xb1c3354` text; refused = a notice, box untouched) and sends the message on:
   - text → **`+0x5202270`** (`PaneSubmit::chat_send_text`): takes the reply (`+0x51333e0`), **empties the box** (slot `+0x18`), moves the String into a task: `+0x54989b4` → `+0x54883f8` → `+0xb086e24` (messages.rs) → `+0xaedf1c0`.
   - text with files → **`+0x5134a04`** → slot `+0x40` → **`+0x520530c`**: checks the length **again** (`+0x5222fc0`), takes files and reply, hands the text to ops-uploads (`+0xb211868` → `+0xa4c1020`, copied with its exact length), then empties the box (`+0x518e824`).
   - either while scheduling → **`+0x5220af4`** (pane_schedule.rs).
   - slash command → `+0x520420c` (the only use of the typed text in x2/x3).

**One text for the row and the request [V]:** `+0xaedf1c0` strips a leading `@silent` (`+0xd6843b8`, sets flag 0x1000), then `+0xb60dec0` copies the text into the request (`+0xe0`), and `+0xb76b358` builds the grey "sending" row **from that request** (reads `+0xe0` again). Both go to the outbox (`+0xb162a78`). For files, `+0xa4d2c2c` makes the request from the upload's one copy with the same `+0xb60dec0`; that the row of an upload reads that copy too is [G].
Nothing past the hook classifies the text again [V]: a replacement that starts with `/` or `s/` goes out as text.

## The message (`*x4`, 0x48 bytes; word 0 = tag)
| tag | what | fields | reaches the hook |
|---|---|---|---|
| **-1** | text with files | **String +0x28**, flag +0x40 | yes |
| 0, 1 | `s/old/new` or reaction typed with files waiting | String +0x28 (empty), String +0x10 | yes, ignored |
| 3 / 4 | nothing / only blanks | | no |
| 5 | too long | count +0x8, limit +0x10, limit<2001 +0x18 | no |
| 6 | slowmode or blocked | | no |
| 7 | slash command | String +0x8 | yes, ignored |
| 9 | unknown command | String +0x8 | no |
| 0xa, 0xb | reaction, `s/old/new` | | no |
| **0xc** | text | **String +0x8**, Vec<String> +0x20, flag +0x38 | yes |

2 and 8 are never written. String = `{cap, ptr, len}`; cap 0 owns nothing (ptr 1). The Vec<String> is names, not positions in the text (freed string by string, `+0xc18cb74`; filtered by set lookup, `+0xbad621c`), so a changed text can't break it. They are the emoji used that you may use, see "FakeNitro's facts" below.

The String is the text after Discord's final transform (`+0xbacbda4`, `+0xbad0ca0`): custom emoji are `<:name:id>` / `<a:name:id>` in it [L]. x2/x3 still hold the text before classifying.

**Owner and allocator [V]:** `+0x4fffca0(*message)` frees a message. Strings come from `+0x5cac3ec(size, align)` (system `malloc` plus Discord's byte counts) and go to `+0x5cac458(ptr, size, align)` (system `free`, counts down by `cap`). Vinny calls these two, with `cap` = the size asked for.

## What the hook does
- No plugin for sends on: one atomic load, then Discord's function. The message isn't read.
- Only tags 0xc and -1 with a non-empty string. Read with `safe_read`, must be UTF-8. Anything odd, a panic in Vinny, no memory, or no answer in 250 ms: sent as written.
- **Replace:** new memory, copy, swap the three words, free the old text.
- **Drop:** `+0x4fffca0(message)` and return without calling Discord's function. Box, reply and files are untouched, because all are taken further down. This is what Vencord's `{shouldClear: false, shouldRefocus: true}` does.
- **Too long:** Discord would only notice in the task (`+0xafa9cfc`, "message is …"), after emptying the box (files: noticed in time). So for every changed text, Vinny runs Discord's own `+0x5222fc0(pane, ptr, len, cx)`: it knows this account's limit (`+0xd23a214`: 2000, 4000 with Nitro), shows Discord's "too long" notice and says 1. The count (`+0xdb7d3f0`) is in **UTF-16 units**, not characters: lead bytes from 0xf0 up count 2, so most emoji are 2 [V]. Then the message is dropped with the box intact.
- **Empty or blank:** for plain text Discord says "nothing to send" only in the task, after emptying the box. Vinny treats it as Drop. With files, an empty text is normal and goes on.
- **Place:** channel = x1 [V]. The server isn't an argument; it comes from Discord's lookup `+0xb120de0(cache, channel) -> (some, id)`, with cache = `[[+0x5299ecc(cx) + 0x20] + 0x798]` (the store and client as in `+0x5222fc0`; the cache as both callers pass it, `+0xb121aec` and `+0xafc1588`) [V]. If those two functions aren't the known ones, only the server is missing.

## What passes here, what doesn't
The hook runs before `+0x5202de0`'s own permission check, so plugins can be asked about, and change, a message Discord then refuses with its notice (box untouched).
Passes: every chat pane with a channel (server channels, threads, DMs, group DMs, voice chat), replies, text with files, scheduled messages, "send anyway".
Doesn't: edits; `s/old/new`, reactions, slash commands (pass untouched or leave earlier); GIFs from the picker (`+0x52181a0`, `chat_send_gif_link`: own route); stickers, forwards, polls, voice messages, announcements (own routes: `+0x5202de0` has no other caller [V]); files without text (pass, plugins aren't asked). A pane without a channel (branch at `+0x52039a4`, slot `+0x30` of `+0x502e350`; probably a thread or post being made [G]) doesn't come here: its first message is **not** covered.
Seen on screen 2026-12-17: messages in a thread pass (link cleaned); the first message of a new thread doesn't (sent by Discord's "create thread").
Difference from Vencord: GIFs from the picker, and files without text, do reach Vencord's listeners.

## Rejected hook points
- **Classifier `+0xabfab38`:** also used by the GIF picker, and runs before the warning dialog, so a message could be asked about and never sent.
- **`+0x5202270`:** plain text only; misses files and scheduled messages.
- **`+0xb086e24`, outbox, `+0xb60dec0`:** about 20 users (forwards, invites, stickers…), and the box is already empty.

## Guards and how to find them again
All computed with `vinny-locate --hash`, and checked against the binary in one test run.

| function | range, FNV | find it again |
|---|---|---|
| send (hooked) | `+0x5202de0..0x520328c` `0xeccd614276d7f119` | only callee of the send step that gets the copied message |
| classifier | `+0xbacf95c..0xbad0020` `0x4c54f428b62edcb6` | expressions/src/compose.rs:551; writes the tags |
| send step | `+0x5204104..0x520420c` `0x2c8181c096871ada` | called at the end of submit (pane_submit.rs) with the 0x48-byte copy |
| text | `+0x5202270..0x5202764` `0xd94ef91437359ef0` | pane_submit.rs:797-827 |
| files | `+0x5134a04..0x5134b30` `0xb45f8be8522c3a47` | calls slot `+0x40` of `+0x502e0a8` |
| files, text | `+0x520530c..0x5205728` `0x0ca72238033fec2e` | string "upload text" |
| scheduled | `+0x5220af4..0x522100c` `0x17286efeea8e05de` | pane_schedule.rs:257-273 |
| frees a message | `+0x4fffca0..0x4fffd9c` `0xc917884d53b27819` | called by submit, send step and send on the same pointer |
| too long + notice | `+0x5222fc0..0x5223068` `0x95d6d7d23009098d` | first call in "files, text" |
| limit, locked | `+0xb21042c..0xb2105d4` `0x389314c8449afa43` | client/src/ops/uploads.rs:1420 |
| limit, count | `+0xbad0fd8..0xbad1038` `0x874c2f54dff8d70d` | compares with 0x7d1 |
| alloc / free | `+0x5cac3ec..0x5cac458` `0x6cfa2e52ed6002a1` / `+0x5cac458..0x5cac4a4` `0x0f59bf328bdffe71` | end in `_malloc` / `_free`, counters at `+0x192edac0` |
| store of cx | `+0x5299ecc..0x5299f58` `0x4212d5676b76a9b2` | called with cx in "too long + notice" |
| server of a channel | `+0xb120de0..0xb120fa4` `0xd447ae08becfd52e` | client/src/ops/threads.rs:384 |
| frees a `Vec<String>` (`DROP_STRINGS`, optional) | `+0xc18cb74..0xc18cbc0` `0xc871e7c8feceaf00` | frees a plain-text message's emoji list (+0x20) when FakeNitro's GIF turns it into "text with files"; without it the GIF waits for a second Enter ([[Research/FakeNitro Stickers Upload]]) |

Emptying the box is slot `+0x18` of the pane's table (`+0x502e0a8`; data `+0x18a02318`): `+0x5203400`. The table is matched by size and by how each slot is used [V]; not by name.

## lldb checks before the hook goes live
Hook off (don't install it), Discord started plain, then attach. Read ids, tags and lengths only; never print text.
```
br set -s Discord -a 0x105202de0     # A: the hook point
br set -s Discord -a 0x105203400     # B: empties the box
br set -s Discord -a 0x10b60dec0     # C: text into the request (x0 ptr, x1 len)
br set -s Discord -a 0x10b76b358     # D: row from the request
```
At A: `thread info`, `register read x1 x3`, `memory read -fx -s8 -c9 $x4`.
1. Type `hello` in a channel, Enter. **A** stops on thread 1 (main thread). x1 = the channel's id, x3 = 5, word 0 = `0xc`, word 3 = 5, word 1 ≥ 5, `expr (size_t)malloc_size((void*)<word 2>)` ≥ word 1. The box still shows `hello`.
2. Continue: **B** with A's function in `bt`, then **C** with x1 = 5, then **D** with `memory read -fx -s8 -c3 $x0+0xe0` ending in 5.
3. The same at A for a DM, a reply and a thread (x1 = the thread's id).
4. A file with the text `hello`: word 0 = `0xffffffffffffffff`, word 7 = 5 (string in words 5 to 7). A file alone: words 5 to 7 are 0, 1, 0.
5. Make a thread and a forum post with a starter message: does **A** stop? (Expected: no; see "doesn't" above.) A must **not** stop for: a sticker, a picker GIF, a forward, a poll, `+:smile:`, `s/a/b`. A slash command may stop with word 0 = 7.

Then with the hook on and one test plugin:
1. Text changed to shorter and to longer: the row, and the message seen from another account, both show the new text; the log shows lengths.
2. The same for a reply (still a reply) and for a file with text.
3. The plugin gets the right server id in a server channel, none in a DM.
4. A stopped message: nothing sent, text, reply bar and files still there, and Enter works again.
5. Changed to over 2000 units (4000 with Nitro), once with plain letters and once only by emoji (1999 letters and one emoji is 2001): Discord's "too long" notice, box as it was, nothing sent.
6. Plugin off: log silent, messages as typed.
7. Twenty sends in a row, then `leaks`/Activity Monitor: no crash, no growth.

## FakeNitro's facts: Discord's own answers
Code: `crates/loader/src/emoji_facts.rs`. Why: READY on this build lists the servers but carries no emoji and no channels [L], so a plugin can't learn them from the gateway. The plugin keeps Vencord's `canUseEmote`; the module only brings the facts.

**The cache.** Client = `[store + 0x20]` (send: store = `+0x5299ecc(cx)`; edit: `[x0]` of `+0xb1c1f30`), cache = `[client + 0x798]`, its lock at cache + 0x10. `+0xb7d06b4(out 0x20-byte guard, lock, &Location)` takes it for reading, `+0xadb1190(&guard)` gives it back; the locked cache is `[guard] + 0x10`. Offsets below count from there.

**May it be taken at the hook points? Yes.**
- Discord keeps a list per thread of the locks it holds (`+0xb77b784`, `+0xb514244`). For a reader it only objects (a panic) when the same thread holds this lock for **writing**; a reader inside a reader, or inside a gateway batch, is let through, and the lock is taken in the way that can't block on itself [V].
- Send: Vinny's `+0xb120de0` takes it there. Lock word 0 (nobody has it) each time [L].
- Edit: `+0xb1c1f30` takes it itself on every path, in `+0xacc287c` (at `0xacc28b0`) [V]. The earlier takes, in `+0xb1d8b38` and at `0xb1c1fb4`, only happen when a byte in the client (+0xdd43) is set [V]. Its only caller `+0x5236a48` takes none directly before the call [V]. Lock word 0 [L].
- It can wait for another thread that is writing (a gateway event being applied), as every draw of Discord's own does. Vinny holds it only while copying, never while the plugins are asked.

**The facts** (what the module asks):
| fact | from | evidence |
|---|---|---|
| server, kind of channel | record `+0xd1e4ce4(cache + 0x3690, &channel)`: +0x0/+0x8 server, u16 +0xbc type | [V], the server [L] |
| your permissions there | `+0xd28f554(cache, channel) -> u64`: bit 14 embed links, 18 external emoji, 10 view | [V] [L] |
| Nitro | `premium_type`: byte cache + 0x3394 is it there, + 0x3395 the type (1 Classic, 2 Nitro, 3 Basic); cache + 0x3180 = 2: nobody signed in | [V] [L] |
| the emoji | every server's list, see the record below | [V] [L] |
| your roles in its server | `+0xbaeb4d0(asking, server) -> (ptr, len)`, borrowed | [V] [L] |
| role subscription you don't have | `+0xbaeb1e8`, asked with everything else allowed: answer 4 or 5 | [V] |

- **Permissions.** Threads (types 10, 11, 12, 19) use their parent's (`+0xd55d84c`) [V]. 0 = Discord doesn't know the channel, the server or the parent. **A DM (types 1, 3, 18) gives a fixed 0x318e40** [V] [L], which has neither bit 14 nor 18, so a DM is told by its type and then allows everything, as in Vencord. The function keeps its answer in a small memo under a lock of its own (cache + 0x5200) and may start a timer that empties it; Discord calls it on every draw [L].
- **Emoji record** (0x50): +0x0 = 1, +0x8 id, +0x28/+0x30 roles, +0x38/+0x40 name (shared string: text at pointer + 0x10), +0x48 animated, +0x49 managed, +0x4a available [V] [L].
- **Servers**: hash table at cache + 0xab60 (control bytes, mask, room left +0x10, count +0x18), entries of 0x3c0 bytes lying before the control bytes, id first; emoji list at entry + 0x2d8 (pointer, length). No function finds an emoji by id alone, so the module walks the table once. Server emoji only: an emoji from Discord's emoji packs (`emoji_pack_store`) isn't in it, so it has no fact and is left alone.
- **A server's name**: entry + 0x1a0 (shared string), length + 0x1a8; Discord's getter `+0xd28c13c(cache, server) -> (ptr, len)` hands out a counted copy [V] (the "leave server" dialog uses it). Guard `(0xd28c13c, 0xd28c2c0, 0x86c1937a067a488e)`. Not used here; for RelationshipNotifier.
- **Nothing to free:** every answer is a number or borrowed from the cache, and is copied before the lock goes back.
- **Unknown = no facts = the text stays as it is**: no channel record, no permissions (bit 10 missing), neither server nor DM, nobody signed in, a byte that isn't 0 or 1, a table that doesn't add up. An emoji nobody has: no fact for that one.
- Two faults of the gateway version went with it: unknown roles counted as "no permissions" (so a message was dropped), and a missing server id counted as a DM.

**Research switch:** `VINNY_PREMIUM=0` (passed on by the launcher like the others) makes the facts say "no Nitro" and changes nothing else. The log then says `research: VINNY_PREMIUM=0` at start.

## What Discord does with an emoji you can't use
- **One function decides** [V]: `+0xbaeb1e8(asking, emoji's server, my roles, their number, &emoji)`, a byte (read the low byte of w0: Discord sometimes leaves 0xffffffff for usable): 0 external emoji not allowed here (or a role you lack), 1 unavailable, 2 needs Nitro, 3 no custom emoji for this "what for" (12 and 14 only; corrected 2026-12-18), 4/5 role subscription locked/unavailable, 0xff usable. Full decode: [[Research/FakeNitro Picker]]. `asking` (0x20 bytes) is made by `+0xbad545c(out, cache, channel, what for)`: +0x0/+0x8 server, +0x10 cache, +0x18 channel kind that takes permissions (a mask, not just "not a DM"), +0x19 external allowed, +0x1a Nitro: everywhere, +0x1b Nitro: animated, +0x1c what for (3 = chat) [V] [L]. FakeNitro doesn't follow it: `VINNY_PREMIUM=0` couldn't change it.
- **In the text** [V]: `<:name:id>` already there is copied as it is, usable or not (`+0xcb57380`). `:name:` in the box becomes `<:name:id>` when usable or only locked (2, 4, 5), and stays `:name:` for 0, 1 and 3 (`+0xbaefda0`).
- **Nothing stops such a message** [V]: between Enter and the hook nothing looks at emoji, and the send task's two looks (premium.rs:344 and :315) only work out the list below and the length limit (`+0xbacf83c`). Without Nitro it would go out as `<:name:id>` and Discord's server decides. (Not seen live: the account has Nitro.)
- **The message's `Vec<String>`** [V]: ids (custom) and names (standard) of the emoji used, with those answering 2 or 4 taken out (`+0xbad621c`, from `+0xbae9688`; corrected 2026-12-18). A usage list, not Vencord's `invalidEmojis`. One usable emoji = 1 entry [L]. It travels along with the text as a list of its own; what reads it in the end wasn't followed, probably "frequently used" [G]. It keeps an emoji Vinny has turned into a link.
- **Autocomplete** (`+0xbac482c`) offers only usable ones [V]. **Picker** (`+0x28a2b64`): 0xff, 0, 2 and 3 select, 4 opens the role subscription, 1 and 5 do nothing [V] (corrected 2026-12-18 by [[Research/FakeNitro Picker UI]]: 2 selects, it doesn't open the Nitro offer; locked items are padlocked or left out by the item maker). So without Nitro you get the emoji into the box only by typing `:name:` (2, 4, 5), by pasting `<:name:id>`, or by editing.
- **Built 2026-12-18** (`emoji_unlock.rs`, [[Log/2026-12-18]]); what was planned here first: one hook on `+0xbaeb1e8` that answers 0xff instead of 0, 1 and 2 when "what for" is chat. That plan would also have unlocked role-restricted emoji you lack and missed what for 4 and the role-subscription patch; the built hook follows [[Research/FakeNitro Picker]] Q4. Picker, autocomplete and `:name:` all follow it; `emoji_facts.rs` asks the original, so its 4 and 5 are Discord's own.

## A question before sending ("Hold on!")
Built 2026-12-18 another way, with Vinny's own dialog over the window root, for sends and edits: [[Research/FakeNitro Hold On]]. Discord's "Hold Up!" card below was not used (no checkbox, no edits).

Vencord asks when the link would get no preview. Vinny holds the message back and only logs it. Discord's own dialog can ask. **Not built; everything here is [V] unless tagged.**

**What Discord has** (content_warning.rs): a card over the chat box: title "Hold Up!", a text, maybe a second one, **Edit Message** (ESC) and **Send Now** (ENTER). Used for "this pings everyone" and "this looks like an API token".
- Open: `+0x51288f0(pane, channel, *String typed, *message, &warning, window, cx)`. It looks the real function up in a table and calls `+0x3c7ef24` with the same arguments. It takes over the String and the message (both copied into a 0xc8-byte state, pointer at pane + 0x1df8), puts the focus on the card and redraws.
- Words: `+0xafa835c(out, client, &warning)` gives two Strings: the text (+0x0), and the second one (+0x18, first word -1 = none), both in Discord's memory. **Only the opener calls it.** The title and the buttons are fixed.
- It also reports "@Everyone Warning" / "API Token Warning" shown to Discord: `+0xabfb028(client, channel, &warning)`. **Only the opener calls it.**
- warning: first byte 0 = everyone, 1 = token. 1 lays the card out differently, probably without the everyone picture [G].
- Send Now: `+0x3c7ecd4` takes the state; if the pane still shows that channel, `+0x51289ec` → `+0x5204104` → `+0x5202de0`, so **the message comes through Vinny's hook again**. Edit Message: `+0x3c7ec5c` frees state, String and message and redraws. The box, the reply and the files were never touched, so they are still there.

**How Vinny would use it, for sending:**
1. The plugin answers with a new kind of verdict: the text to send, and the question. FakeNitro's text is the one with the links.
2. The send hook puts that text in the message (as for Replace, after Discord's length check), makes a String for `typed` (empty is enough [G]), and calls `+0x51288f0` with warning byte 1 instead of going on.
3. Only during that call (a flag of this thread) two more hooks act: on `+0xafa835c`, which returns Vinny's words in Discord's memory, and on `+0xabfb028`, which returns without reporting a warning that never was. Both are called nowhere else; otherwise they just pass on.
4. The hook remembers the address of the message's text. When Send Now brings the same text back, it goes out without asking the plugins again (else TextReplace would run twice). The address is forgotten at the next send.

Guards: `(0x51288f0, 0x51289ec, 0x900c7ef261bffeec)`, `(0x51289ec, 0x51289f0, 0xf31b5bb01e30a17b)`, `(0x3c7ef24, 0x3c7f38c, 0xf4f127b0299004fb)`, `(0x3c7ecd4, 0x3c7ef24, 0x45f1d3b2e36a4b8e)`, `(0x3c7ec5c, 0x3c7ecd4, 0xfed3d04ba8d9e0de)`, `(0xafa835c, 0xafa8448, 0xe15a35328764e01f)`, `(0xabfb028, 0xabfb540, 0xf1c6ca068c88f29b)`, drawing `(0x3c3e494, 0x3c3fed4, 0x4c75e5d7f4735e30)`.

**Differences and gaps:** the title is "Hold Up!", not "Hold on!", and there is no room for Vencord's checkbox (it stays in FakeNitro's settings). **Edits:** Send Now always sends a new message, so the dialog can't be used for an edit as it is. The hook would have to see its text come back and save the edit (`+0x5236a48`) instead of sending; whether the card is even drawn while an edit is open is [G].

**To check live before building:** ping `@everyone` in a server of your own with more than a few members and press Enter: does the card look right; does **Edit Message** leave the text, the reply and the files; does **Send Now** stop at `+0x5202de0` again with x4 + 0x10 (the text's address) as it was at `+0x51288f0` (x3 + 0x10)?

## Guards for the facts
Called: lock `(0xb7d06b4, 0xb7d079c, 0xef5e3d9d0de99c99)`, unlock `(0xadb1190, 0xadb12d4, 0x35fbdd136c7b3eac)`, channel record `(0xd1e4ce4, 0xd1e4e4c, 0x5f51b2cb4ca10fdd)`, permissions `(0xd28f554, 0xd28fd74, 0x0fa3c9fd4df18d22)`, asking `(0xbad545c, 0xbad5568, 0xe3a4734b21a8ddc0)`, my roles `(0xbaeb4d0, 0xbaeb5f0, 0x0669bc721d353c7e)`, may use `(0xbaeb1e8, 0xbaeb4d0, 0xc1c24d9f5ad7c234)`.
Checked for the layout only: emoji of a server by id `(0x2791c00, 0x2791d88, 0x6d7a9996df3392ae)`, emoji name `(0xbac8cac, 0xbac8dc0, 0x6ff15491794e0b80)`, permissions in a server `(0xd293b88, 0xd293ecc, 0xf9e13bfb5bb05e93)`, a thread's channel `(0xd55d84c, 0xd55da80, 0x6eadb2825ae1ad41)`, Nitro `(0xd239340, 0xd2394b4, 0x474327f16d81e8bc)`.
| find it again | how |
|---|---|
| lock / unlock | first and last call of any function in crates/client/src/ops; `+0xb77b784` inside it holds the text about "cache() read guard" |
| may use | the only function that answers 0 to 5 or 0xff and compares "what for" with 2, 8, 0xe and 0xf; called by autocomplete and picker |
| asking | makes may use's first argument: calls the channel record twice, permissions once, Nitro twice |
| permissions | called by "asking"; returns the constant 0x318e40 for channel types in mask 0x4000a |
| my roles | called right before "may use"; reads cache + 0x31a8 (your id) |
| Nitro | called by "asking" with 1, then 0 |

## Live checks for FakeNitro
FakeNitro seen on screen 2026-12-17 [L] (the integrator): the link in a DM, in a server channel and in an edit with `VINNY_PREMIUM=0`; a plain launch with Nitro unchanged. Points 3 and 4 below not reported yet.
1. FakeNitro on, every other plugin off, plain launch: another server's emoji in a server channel and in a DM goes out as an emoji (Nitro), the log says `emoji: asked Discord about 1 custom emoji in the text; it knows 1`.
2. `VINNY_PREMIUM=0`: the same two, and an edit with that emoji, become `[name](link)`; a still emoji of the server you are in stays an emoji, an animated one becomes a link.
3. Same switch, a server channel where you may not embed links: nothing is sent, the box keeps its text. With "Disable embed permission check" on: the link goes out.
4. Same switch, an emoji you paste from a server you aren't in: goes out as written, the log says `it knows 0`.
5. FakeNitro off: no `emoji:` line in the log, messages as typed.
6. Not testable on this account: what Discord's server does with `<:name:id>` without Nitro; a channel without "Use External Emoji" while not its owner.
