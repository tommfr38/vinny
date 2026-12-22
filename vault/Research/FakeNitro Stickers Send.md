# FakeNitro: sending a sticker as a link or a GIF

Agent "stickers-send", 2026-12-18. Build: **stable 2.0.101652** only (frozen copy in `reference/stable-2.0.101652`). Offsets from vmaddr 0x100000000. Tags: **[V]** read in the code, **[L]** seen live, **[G]** guess. Static reading only: no Discord launch, no lldb, so nothing here is [L]. Background: [[Research/Message Send]], [[Research/FakeNitro Picker UI]], [[Research/FakeNitro Picker]]. Vencord's side in full: [[Research/FakeNitro Stickers Vencord]]. Plugin side (already written): `sticker_plan` in `crates/vinny/src/plugins/fake_nitro.rs`, `StickerFacts` in `crates/vinny/src/core.rs`.

## Summary
> [!note] Built differently (2026-12-18 afternoon): "sent at once" goes through Discord's own submit from the picker's handler, not the dispatch + task hooks recommended below. See "Sent at once: built" at the end.

- **Two ways a sticker leaves the chat box** [V]:
  - **Staged** (box has text, or files are waiting, or a sticker is already staged): it sits above the box, and Enter sends it **with the text, in one message**, through `+0x5202270`.
  - **Sent at once** (empty box): its own task with empty content.
- **Staged:** passes Vinny's send hook `+0x5202de0` **before** Discord takes it. So the conversion fits into the existing hook: peek, decide, change the text, remove the staged sticker, go on.
- **Sent at once:** never passes the send hook. It has no in-place point on the UI thread (the content is a constant inside the task), and starting a new text send needs a window it doesn't have.
  - Recommended: a hook on its dispatch `+0x5218060` (decide, fix the nonce), plus two small hooks inside the task.
  - The check `+0xac8fb2c` (drop the sticker so Discord doesn't refuse it) and the row/request builder `+0xb76b358` (put the link in) are matched by nonce.
- **APNG → GIF file:** not possible yet. Phoenix can upload a file made in memory (its own "message.txt" does), but getting the GIF into the same message needs more research. Listed as a parity gap, not a PNG-link fallback.
- **Request layer:** no native HTTP hook exists. Also, Phoenix refuses an unusable sticker before any request is built, so a request hook would never see the case FakeNitro exists for.

## Vencord's behaviour (read 2026-12-18, `src/plugins/fakeNitro/index.tsx` main) [V]
- Runs in the chat box's pre-send listener (`addMessagePreSendListener`), patched into the text area's `handleSendMessage`, so only the composer.
  - Sticker part first, then emoji, then one embed check for both.
  - Vencord's `guildId` is the selected channel's server.
- **Which stickers it touches:**
  - `sticker = StickersStore.getStickerById(options.stickerIds?.[0])`; none → skip.
  - `"pack_id" in sticker` (Discord's own pack stickers) → skip.
  - `canUseStickers = premiumType > 1 && hasExternalStickerPerms(channel)`; in DMs the permission is always true.
  - Skip if `sticker.available !== false && (canUseStickers || sticker.guild_id === guildId)`.
- **The link:** `https://media.discordapp.net/stickers/{id}.{gif if format_type == GIF(4) else png}?size={stickerSize, default 160}`.
- **APNG (2):**
  - No Attach Files → "Hold on!" alert ("You cannot send this message because it contains an animated FakeNitro sticker, and you do not have permissions to attach files in the current channel. Please remove the sticker to proceed.", OK) and `{cancel: true}`.
  - Otherwise it makes `{id}.gif`: APNG frames drawn at `stickerSize` px, a 256-colour palette per frame, transparent, frame delays kept.
  - If the draft already has `>= 10` uploads (`MAX_UPLOADS`), it calls `UploadHandler.promptToUpload([file])` to show Discord's own "too many files" error, and cancels.
  - Otherwise it adds the file to `options.attachmentsToUpload` (sent **in the same message**, with the text) and empties `stickerIds`.
  - A conversion failure → cancel.
- **PNG 1, GIF 4, LOTTIE 3:**
  - `url.searchParams.set("name", sticker.name)` and `set("lossless", "true")`.
  - `content += wordBoundary + (useHyperLinks ? "[" + hyperLinkText.replace("{{NAME}}", name) + "](" + url + ")" : url)`. The word boundary is "" if the content is empty or ends in whitespace, else " ".
  - `stickerIds.length = 0`.
  - Sets `hasBypass`, so the embed check ("Hold on!" confirm, Send Anyway / Cancel, checkbox `disableEmbedPermissionCheck`) applies when the channel lacks Embed Links.
- **Patches with `enableStickerBypass`** (picker side): `canUseCustomStickersEverywhere: () => true`, and in the `"SENDABLE"` module `x.available ?` → `true ?`.
- **Settings:** `enableStickerBypass` (default on, restart), `stickerSize` (16..1024, default 160), `transformStickers`, `useHyperLinks`, `hyperLinkText` (`{{NAME}}`), `disableEmbedPermissionCheck`.

## Q1: every route that sends sticker ids
| route | how it goes | passes `+0x5202de0`? | Phoenix's check `+0xac8fb2c` | Vencord converts? |
|---|---|---|---|---|
| Picker click, **box empty** | picker select `+0x5217ea8` → stage-or-send `+0x51339c0` says send → dispatch `+0x5218060` → send now `+0x5219ce8` → task `+0x549c68c` | **no** [V] | yes, via `+0xb1c4c8c` at `0x549ca20` [V] | yes [G: the web picker stages into the composer] |
| Picker click, **box has text or files** | same, stage-or-send says stage → `+0x521855c`. Enter → submit → send step → **hook** → `+0x5202270` takes it (`+0x5064624` at `0x520234c`) → text task `+0xaedf1c0` | **yes** [V] | yes, at `0xaedf79c` [V] | yes |
| Sticker suggestion in the autocomplete (type a name) | accept `+0x52064c4` → dispatch `+0x5218060` (stage from its caller) | only if staged [V] | yes | [G] (Vencord's notes: no evidence either way) |
| Pane trait slot +0x100 `+0x52acc78` (table `0x18a02418`) | → dispatch `+0x5218060` | only if staged | yes | [G] |
| `sticker_command.rs` (`+0x284fa54` :26, in a table at `0x187e3770`; `+0x284ff34` :137, called by `+0x27d7138`, `+0x2800a74`) | not decoded; reaches the pane through the trait slot above [G] | [G] | [G] | [G] |
| Files waiting + staged sticker, Enter | send step → **hook** → files `+0x5134a04` → pane slot +0x40 (`+0x52ac5fc`, table `0x18a02358`) → `+0x502fba0` → `+0x520530c` → `+0x518e824` (pane_upload.rs:292, "instant_upload") takes the sticker (`+0x5064624`). Refs: `+0x520530c` has no other caller, and `+0x518e824` has one more: the drop route below. Callers of slot +0x40 can't be listed statically. | **yes** [V] | in the media send (`+0xb1e39b4`, media.rs:2833) [G] | yes |
| **Files dropped onto the chat (instant upload)** with a staged sticker | drag and drop `+0x521bd40` (pane_staging.rs:483/489, "drag_drop") → `+0x502f298` → `+0x518e824`, which takes the staged sticker. `+0x502f298` is also called by `+0x50b1638` (a closure in a table at `0x189f76e0`; surface [G]). | **no** [V] | [G] | [G] (web's instant upload doesn't run the composer listener [G]) |
| Send later (scheduled) with a staged sticker | hook → `+0x5220af4` takes the sticker | **yes** [V, as in [[Research/Message Send]]] | [G] | yes |
| Reply | the reply is read in the task (send now: `+0x51332a0`; Enter: `+0x51333e0` in `+0x5202270`); same routes as above | as above | as above | yes |
| Thread pane | same pane code, so same routes [G] | as above [G] | as above | yes |
| Forum post / new thread first message | `+0x25eae60` (forums nav/threads.rs:2074, stickers.rs:342..415, uploads.rs:1905/2654, messages.rs:477/495), with **its own staged-sticker functions** (`+0x25c116c` get-copy, `+0x25c13b0` remove, `+0x25c1238`/`+0x25c1490`; same store, another key kind) | **no** (as for its text: [[Handoff Plugins]]) [V] | yes, thunk `+0x7c17284` [V] | [G] |
| `chat_host.rs` (`+0x115b5f4` in a table at `0x186d9620` → `+0x115c16c`, stickers.rs:415, outbox) | own copy of the sticker task | no [V] | yes, thunk `+0x7c17284` [V] | [G] (surface unknown) |
| Greet / "Wave to say hi" | `+0xc3ad330` (`POST /channels/{id}/greet`, `sticker_ids`) from `+0x55f11e4` (row_body.rs:3420) and `+0x5635aa8` (system_parts.rs:126) | no [V] | no [V] | **no**: Vencord skips greets, and they are pack stickers [V for Vencord] |

**Where they join** [V]:
- All chat-box picks go through the **dispatch `+0x5218060`**. Staged ones later go through **`+0x5202de0`**.
- Every sender that builds a message with stickers calls **the check `+0xac8fb2c`** (directly or through `+0xb1c4c8c`/thunk `+0x7c17284`).
- Every sender then builds the request with **`+0xb60dec0`** and the grey row with **`+0xb76b358`**. Callers of `+0xb76b358`: `+0x549c68c`, `+0x56ba74c`, `+0x7cddd90`, `+0xaedf1c0`, `+0xb1e39b4`, and thunk `+0x7c18300` (used by `+0x115c16c`, `+0x255f3ec`, `+0x25eae60`).
- The generic text op `+0xb086e24` (messages.rs) is **not** used by the sticker task: that task inlines its own copy.

## Q2: a sticker picked while the box has text
- **Stage or send** `+0x51339c0(pane, mode, cx) -> bool` copies the box's text (rich text entity +0x38/+0x40) and asks `+0x5064518` → `+0xbaefd18(mode, text, len, has_files, has_staged)` [V]:
  - stage if files are waiting or a sticker is already staged;
  - mode 0: stage if the trimmed text isn't empty;
  - mode 1: stage if a count is > 1;
  - other modes: never.
  - Which mode the picker passes is [G] (lldb).
- **Staged:** the sticker waits above the box (one per channel; a new one replaces it [G]). The box, the reply and the files are untouched [V].
- **On Enter:** submit → the hook → `+0x5202270` takes the reply, **empties the box**, takes the staged sticker, and sends **text + sticker in one message** (text task `+0xaedf1c0`). With files waiting, the files path takes the sticker instead (`+0x518e824`) [V].
- **Box empty or blank** (picker, mode 0): **send now** `+0x5219ce8`. Content "" and the sticker. The box is not read and not emptied [V].
  - The reply is read with `+0x51332a0` [V]; whether it is cleared is [G].
  - A whitespace-only box also sends at once and stays as it is [V: trimmed].
- **Empty box with a staged sticker** (text deleted after staging), then Enter:
  - submit trims the text, and an empty text skips the classifier and still calls the send step `+0x5204104` (`0x5203d34..0x5203dac`) [V]. So it reaches `+0x5202de0` as tag 0xc with an **empty** String [G that the send step passes it on; Message Send saw an empty send pass the hook live].
  - **The current send hook ignores len 0** (`find_text`), so the hook needs a change for this case (below).

## The pieces, in detail [V unless tagged]
- **Dispatch `+0x5218060(pane, &item, src x2, stage w3, has_nonce w4, nonce x5, cx x6)`**:
  - `item` is 0x28 bytes and moved: name String (cap, ptr, len), **sticker id +0x18**, a byte +0x20 (the format [G]).
  - Pane: `[pane] != 0` means a channel at `pane+0x8`.
  - If there is no channel, or `+0x518fce4(pane, channel, cx)` (announcement_slots.rs:141) says no: it closes the picker (pane+0x888 := 2) and drops the item with `+0xc18d1dc`.
  - Else stage → `+0x521855c(pane, &item, src, cx)`; else → `+0x5219ce8(pane, &item, has_nonce, nonce, cx)`.
  - `x2` only goes to the stage function (the autocomplete passes 1) [V].
  - **No window argument** [V].
- **Send now `+0x5219ce8`** (`PanePickers::chat_send_sticker_now`, pane_pickers.rs:1470..1485):
  - closes the picker, calls `+0x519705c` (state.rs:3249), reads the reply (`+0x51332a0`);
  - makes a nonce if none (`+0xb3d0ef4`);
  - spawns a 0x1658-byte future: +0x0 has reply, +0x8 reply id, +0x10 client, +0x18 **nonce**, +0x20 channel, +0x28 **sticker id**, +0x1650 a byte from `+0x5195328`, +0x1651 the mention flag, +0x1652 the state.
- **Its task `+0x549c68c`** (poll fn; ops/stickers.rs:380/415, outbox.rs inlined), in order:
  - content = **"" (ptr 1, len 0, a constant)**; ids = `&[future+0x30]`, n = 1; location "chat_input";
  - `+0xafaa90c` (stickers.rs:151/158);
  - nonce;
  - `+0xb087254` (messages.rs:675);
  - **the check: `+0xb1c4c8c(&client, channel, ids, n)` at `0x549ca20`**. Err → leaves for the error path; Ok (tag -1) → `0x549ccc4`;
  - `@silent` strip (`+0x7c1f740`), trim, length (`+0xafaa144`);
  - **request `+0xb60dec0(text, len, nonce)` into future+0x298** (`0x549cf14`);
  - sticker ids copied **from the original slice** (not from the check's items) into a new `Vec<u64>` at **request+0x128** (`0x549cf60..0x549cf98`);
  - reply `+0xb76bd64` if there is one;
  - **row `+0xb76b358(request, channel, x2, x3, x4, nonce x5)` into future+0x500** (`0x549d020`);
  - then the **check's items go to row+0xe8** (`0x549d040..`);
  - **a second copy of the original ids**: `+0xd72fe34` (thunk `+0x7c1ffdc`, `0x549d070`) turns the slice `(future+0x30, n)` into a Vec of 0x18-byte elements [G: the ids as Strings], which goes into the outbox entry. What it is for is [G] (retry? local echo?);
  - `+0xb751f6c(future+0x1e8)` gives the analytics source "OVERLAY" if byte +0x95 is set, else none; nothing about ids [V];
  - content copied again from future+0x268/+0x270 (an Option; for this task the content is "" [G]) into future+0xa90..; **future+0xab8 = a pointer to the request (future+0x298)** [V];
  - outbox `+0xb16ad84`, `+0xb162a78`.
  - From the Ok branch to the row there is no await [G: straight-line code between `0x549ccc4` and `0x549d020`].
  - Before the check: `+0xafaa90c` (stickers.rs:151/158, under the cache lock) updates a per-client list keyed by (id, byte) [G: recent stickers]; it has no error result [G]. `+0xb087254` (messages.rs:675) → `+0xac90ec0` [G].
- **The body serializer `+0xc2ab408(request, …)` reads the same layout** (+0x0, +0x10, +0x78, +0xc0, +0x120, +0x138, +0x198, +0x1b8) [V]:
  - writes `attachments` (from +0x110) only if +0x120 ≠ 0;
  - writes **`sticker_ids` (from +0x128) only if its len +0x138 ≠ 0** (`0xc2ab5e4..0xc2ab608`).
  - So a request whose sticker Vec has len 0 goes out with no `sticker_ids` key [V].
- **Request** (out of `+0xb60dec0(text ptr x0, len x1, nonce x2; x8 = request)`):
  - +0xe0 **content String (cap, ptr, len)**, a fresh copy made by `+0x85878a0` (RawVec, Discord's global allocator);
  - +0xf8 the nonce as a decimal String;
  - +0x110 an empty Vec (cap 0, ptr 8, len 0) [G: attachments];
  - **+0x128 `sticker_ids` Vec<u64> (cap, ptr, len)**, empty at first;
  - +0x10/+0x78/+0xc0 = 2 (Option tags, None [G]).
- **The check `+0xac8fb2c(&client x0, &(ids ptr, n) x1, &channel x2, &Location x3; x8 = out)`** (stickers.rs:459):
  - Takes the cache lock `+0xb7d06b4([client]+0x798 + 0x10, loc)`, reads `(ptr, n)` from x1 (**read only**), and allocates n × 0x28.
  - Per id: `+0xd7b8b00(L + 0xa980, id)` = the **sticker record** (or 0) (the stickers map is at **0xa980 from L = guard.lock+0x10**, which is guard.lock+0xa990: the check `+0xac8fb2c` adds 0xa990 to the lock word; corrected 2026-12-18 after a crash on pid 30809 [V][L]).
  - Then `+0xd1918c8(L, record, &channel)`: nonzero → **Err tag 7 "sticker {name} can't be sent here"** (`0x1138ea4bc`), nothing sent.
  - Else an item {name (copy of record+0xc0), id, format (record+0x11a)}. An unknown id gives an item with an empty name.
  - Ok = tag -1 with `Vec<item>`. n = 0 skips the loop (Ok, empty) [V `0xac8fba8`].
  - Callers: `+0xaedf1c0`, `+0xb1c4c8c` (the sticker task; thunk `+0x7c17284` for `+0x115c16c` and `+0x25eae60`), `+0xb1e39b4` (media.rs:2833).
- **Sendability `+0xd1918c8(L, record, &channel) -> u8`** (only caller: the check):
  - builds {me: (some, id at L+0x31a8) unless L+0x3180 == 2; the channel's server from the channel map L+0x3698..0x36c8 (entries 0xc0: +0x0 tag, +0x8 id; 2 = channel unknown); the Nitro byte from `+0xd23c8a8(L)` (+0x44); a lazy permission flag (2 = not yet asked)};
  - then calls **`+0xd56fd1c(&that, record)`**, which returns:
    - **0** sendable;
    - **1** needs Nitro;
    - **2** not allowed or unknown: signed out, a pack you don't have, not a member of the sticker's server, or no "Use External Stickers" [G for that last cause: the lazy flag];
    - **3** unavailable.
  - What `+0xd56fd1c` checks, in order: kind byte record+0x119 is 1 (standard: its pack, record+0x0/+0x8, must be in L+0xa9e8 (entries 0x88) → 0) or 2 (server sticker: the guild Option is record+0x10/+0x18). Then the server must be in your servers (L+0xab60, entries 0x3c0) with you a member. Then **record+0x118 available == 0 → 3**. Then the same server as the channel → 0; else permission → (Nitro ? 0 : 1).
  - It is Phoenix's own rule, **not Vencord's** (`premiumType > 1`), so Vinny must decide itself and only use Phoenix's verdict to know whether its own check will refuse.
- **Staged-sticker store** (client store slot `+0xabed468(&client)`: a byte lock at +0, an LRU map at +8 keyed by (channel, kind byte); the chat pane uses kind 0, the forum other kinds):
  - `+0x5064340` put;
  - **`+0x5064444(&client, channel) -> bool` remove**;
  - `+0x54ec700(map, &key)` has;
  - **`+0x5064624(&client, channel; x8) -> (some, id)` take**: removes and frees the item;
  - **`+0x25c116c(&client, channel, kind w2; x8 = Option<item 0x28>)` get a copy**: locks, looks the key up (`+0xabe9b2c(map, &key)` → value pointer or 0; whether it also moves the entry to the front of the LRU is [G], harmless either way), copies the item (name String cloned with `+0xddcd0ac`, id +0x18, byte +0x20) or writes -1 at +0 for none. Used by the forum (its own kind). The chat functions write kind 0 at `0x5064660` [V].
  - **`+0xabf6c80(&client, channel; x8 = Option<item 0x28>)` peek: the chat box's own** [V]. Same store slot (key `0x119289148`, as `+0xabed468`), key (channel, 0), lookup `+0xabe6cf4` (no removal), copies the item (name cloned with `+0xddcd0ac`, id +0x18, byte +0x20) or writes -1 at +0.
    - The classifier `+0xabfab38` calls it **just before the send hook**, to tell `+0xafa7794` (w4) that a sticker is staged. Its copy is dropped with `+0xc18d1dc`.
    - Use this one, not the forum's `+0x25c116c`.
  - `&client` = `+0x89a461c(+0x5299ecc(cx))` = store + 0x20 [V].
- **`chat_send_gif_link` `+0x52181a0`** and **`+0x5202270`** both need a window: `+0x5202270` empties the box through pane slot +0x18 with the window, copies window+0x3780..0x37a8 into its task and spawns a 0x4f0-byte future on the window (`[x24+0x2f8]`, `x24+0x340`) [V].
  - So Vinny can't start a text send from the dispatch.
  - `+0x52181a0` would also send false "GIF Picker" analytics.

## Q3: where to change the send
### Staged (R2): the existing send hook `+0x5202de0` [V]
- **Where the parts are:**
  - text: the message's String (tag 0xc at +0x8, tag -1 at +0x28);
  - the sticker: in the store, under (channel, 0);
  - channel: x1; client: `[store(cx) + 0x20]`;
  - nothing is taken yet: the reply, the box, the files and the sticker all leave further down.
- **Steps:**
  1. If FakeNitro's sticker part is on: `+0xabf6c80(&client, channel)` → copy (what the classifier did a moment before). Read the id (+0x18); drop the copy with `+0xc18d1dc`, as the classifier does.
  2. Facts for that id (below) → `sticker_plan(text, facts)`.
  3. `Keep` → as now.
  4. `Link(new)` → like `Replace(new)`:
     - Discord's too-long check `+0x5222fc0` on the new text. Too long → drop, box and sticker stay.
     - The embed check as FakeNitro does now (`NoEmbedPermission` → drop, or later the "Hold Up!" card of [[Research/Message Send]]).
     - Then **`+0x5064444(&client, channel)` removes the sticker**, `put` swaps the text, and Discord's function goes on. `+0x5202270`/`+0x518e824`/`+0x5220af4` then find no sticker and send the text with the link.
  5. Remove the sticker **only after** both checks passed: an unusable sticker left staged after the box empties would hit error 7 in the task.
  6. `NoAttachPermission` → drop (the box and the sticker stay) and log. (Since 2026-12-18 evening: the attach "Hold on!" is shown, and a pick without Attach Files makes no GIF; it goes at once so the question shows at once. A sticker sent at once is taken off the box again on a close that doesn't send. [[Research/FakeNitro Hold On]].) Vencord shows a "Hold on!" (Cancel + OK). Since 2026-12-18 Vinny shows it too: [[Research/FakeNitro Hold On]].
  7. `Gif` → see Q6 (gap).
- **Changes the hook needs:**
  - accept tag 0xc/-1 with an **empty** String when a sticker is staged (`put` already handles an old String with cap 0);
  - for files, an empty text is normal;
  - a staged sticker with blank text and `Keep` goes on as now.
- **Pending row:** built by `+0xaedf1c0` (`0xaee0ffc`) from the changed text, so it shows the link [V].

### Sent at once (R1): dispatch + two hooks in the task
1. **D: hook `+0x5218060`** (UI thread [G: same thread as the picker click]).
   - Stage bit set → straight on (R2 handles the Enter).
   - Else: id = item+0x18, channel = pane+0x8 (only if `[pane] != 0`).
   - `Keep` → straight on.
   - `Link(new)` (the text is "" so `new` is just the link):
     - nonce = x5 if w4, else `+0xb3d0ef4()`;
     - remember `{nonce, channel, id, link, time}`;
     - call the original with w4 = 1, x5 = nonce. This is neutral [V]: `+0x5219ce8` only checks w4 to skip `+0xb3d0ef4` (`0x5219db0`) and uses the value the same way.
   - Facts from D: the cx D gets (x6) is what `+0x5219ce8` passes to `+0x5299ecc` → `+0x89a461c` for the client (`0x5219d90..0x5219d98`) [V].
   - `NoEmbedPermission` / `NoAttachPermission` / `Gif`: call the original with **stage = 1** instead. The pick stays visible above the box, nothing is sent, and Enter takes it through R2, which answers the same way. This is the closest thing to "cancel" without a window. Vencord shows an alert here.
2. **A: hook `+0xac8fb2c`**.
   - If nothing is remembered (one atomic load), straight on.
   - Else read `(ptr, n)` and `[x2]` (channel). Drop every id remembered for that channel and call the original with a slice of the rest (Vinny's own `(ptr, n)` on its stack). The check only reads it [V].
   - So Phoenix neither refuses the sticker nor puts it in the row's items.
3. **B: hook `+0xb76b358`**.
   - If nothing is remembered, straight on.
   - Else look up **x5 (nonce)**. If found:
     - request+0xe0: new String = old + boundary + link, in Discord's memory (`ALLOC`), old freed if cap != 0, as `put` does;
     - request+0x128: remove the converted id(s) from the Vec (shift, lower len at +0x138; cap/ptr stay);
     - forget the entry;
     - call the original.
   - The row is built from this request, so it shows the link and no sticker. The items the caller stores at row+0xe8 lack the sticker thanks to A.
- **Why both A and B:**
  - A alone: the request still carries the id (copied from the original slice), so the server refuses.
  - B alone: Phoenix refuses before B is reached.
- **Install rule:** A, B and D need one guard set; if any guard fails, none is installed.
- **Entries expire** after 30 s [G value]. B is keyed by nonce (exact); A by (channel, id).
- **Same send rule:** a stale A entry can only drop an id for a send that FakeNitro would convert anyway. If B misses (nonce changed), the request goes out with the sticker and the server refuses, as without the plugin.
- **Other callers of A/B** (text task, chat_host, forum, media) are only touched when D registered something. This keeps Vencord's "composer only" scope.

### Rejected
- **Starting a new text send from D:** needs a window and a 0x4f0-byte inline future [V].
- **`+0x52181a0`:** window, and GIF analytics [V].
- **Hooking only `+0xd1918c8`:** lets the sticker through to the server and into the row.
- **Forcing every pick to stage:** an extra Enter, not 1:1. It is used only for the cases Vencord would stop with an alert.
- **The request layer:** Q7.

### Reuse
- R2 goes through the existing send hook, so the too-long check `+0x5222fc0` and the FakeNitro embed check apply as for emoji.
- In R1 the link is the whole text. Length: about 140 characters with `useHyperLinks` [G], far below 2000. So the too-long check isn't needed there, and it has no pane-free form anyway.
- **Other plugins:** in R2 they see the text with the link (FakeNitro runs inside the same send-hook pass). In R1 no plugin sees it: as in Vencord, where another listener sees an empty message with a sticker.

## Q4: the pending row
- **R1:** `+0xb76b358` in `+0x549c68c` (`0x549d020`) builds the row after the check and from the request. B runs at its start, so the row shows the link [V].
  - The sticker items are written to row+0xe8 by the caller after it [V].
- **R2:** the row is made in `+0xaedf1c0` (`0xaee0ffc`), long after the send hook. The hook changed the text before, so the row shows the link [V].
- **Request level:** after the row, so the row would keep the sticker image while the server got a link [V order].

## Q5: the facts, and how to read them
All under Discord's cache lock, as `emoji_facts.rs` does: `LOCK(cache + 0x10, &HERE)` → base `L`, then `UNLOCK`. Offsets below are from `L`, the same base emoji_facts uses for 0x3180/0x3394.
- **The sticker:** `rec = +0xd7b8b00(L + 0xa980, id)` (the stickers map is at **0xa980 from L = guard.lock+0x10**, which is guard.lock+0xa990: the check `+0xac8fb2c` adds 0xa990 to the lock word; corrected 2026-12-18 after a crash on pid 30809 [V][L]). It is a pure lookup (packs, server stickers, a list), returns the record or 0, and doesn't lock [V].

  | field | where | tag |
  |---|---|---|
  | id | record+0x110 (the lookup compares it) | [V] |
  | name | String at record+0xc0 (cap, ptr, len); copy with `safe_read` | [V] |
  | format | byte record+0x11a: Discord's `format_type` (1 PNG, 2 APNG, 3 Lottie, 4 GIF) | [V byte; **G mapping**: raw values like the kind byte (1/2), or a 0-based enum? It decides `.gif`/`.png` and the APNG branch, so lldb step 11 must settle it before building] |
  | available | byte record+0x118, 0 = not | [V] |
  | kind | byte record+0x119: 1 = standard (pack), 2 = server | [V branches; G names] |
  | pack id | Option at record+0x0 (bit 0) / +0x8 → `standard` (Vencord's `"pack_id" in sticker`) | [V] |
  | server | Option at record+0x10 (≠ 0 = some) / +0x18 | [V] |

  An id the lookup doesn't find → `Keep` (Vencord: unknown sticker → skip).
- **The channel's server, and DMs:** `+0xd1e4ce4(L + 0x3690, &channel)`: server at +0x0/+0x8, type u16 at +0xbc; private types 1, 3, 18. Exactly as emoji_facts [V there].
- **Permissions:** `+0xd28f554(L, channel) -> u64`:
  - **USE_EXTERNAL_STICKERS = bit 37**, **EMBED_LINKS = bit 14**, **ATTACH_FILES = bit 15**.
  - Private channels: all true, as Vencord does. Phoenix's fixed DM set 0x318e40 has bit 15 but **not 14 or 37**, so don't read the bits there [V].
- **Premium:** `premium = [L+0x3394] != 0 ? [L+0x3395] : 0` (as emoji_facts). The rule is `premium > 1` **raw**: Nitro Basic (3) counts, as in Vencord.
  - `VINNY_PREMIUM=0` must make it 0 here too (`pretend_no_nitro()`), so the owner (who has Nitro) can test the conversion.
- **The UI-thread entry points:** both D and the send hook have `cx`, so cache = `[[+0x5299ecc(cx) + 0x20] + 0x798]` as the send hook already does [V].

## Q6: a file send (APNG → GIF): parity gap, research done so far
- **Phoenix can upload a file made in memory** [V]. Pasting a long text makes "message.txt" (`+0x522a090`, composer.rs:2941..2993):
  - it allocates a 0x30-byte file {name String "message.txt", 0x18 bytes of data [G: a `Vec<u8>` or shared bytes]};
  - it puts the file in a Vec (cap 1, len 1) and calls **`+0x52356d4(pane, &source, x2, &Vec<file>, cx)`**, which adds it to the box's waiting files. Its strings include "pasted file's path isn't UTF-8", so it takes both paths and bytes [G].
- **What's missing for Vencord's "same message":**
  - the GIF has to be made off the UI thread: fetch the APNG (the loader has `ureq`), decode it (`png`), encode a GIF (a new crate);
  - then, on the UI thread with pane, window and cx, add it with `+0x52356d4` and send as files + text (`+0x5134a04` → `+0x520530c`);
  - Vinny has no way yet to get back onto the UI thread with that pane later [V]: the native loader has no command or "send this" delivery (`native.rs` handles no `on_command`/`Outcome::Send`), and the pane, window and cx are only borrowed for the length of a hook.
  - The file layout (+0x18..+0x30), the arguments of `+0x52356d4` (is x2 the window?) and the count limit are **[G]**. This Q is only partly answered.
- **Upload limit:** Phoenix shows "Too many uploads!" / "You can only upload {limit} files at a time!" (`+0xc60aef8`, upload errors). The limit is a parameter: [G 10, as on web].
- **Until built:** `Gif` is treated like `NoAttachPermission`: R2 drops with the box intact, R1 stages. Nothing is sent, and the log says why. **Owner's call:** keep it this way, or build the upload (above).

## Q7: the request layer
- **No native request hook** [V]:
  - `require_requests` returns "Discord API requests unavailable" (`crates/loader/src/native.rs:601`);
  - `RequestVerdict` is only asked for typing (`typing.rs:122/173` → `native::verdict(Route::Typing)`).
- **Serializers:**
  - The create-message body: `+0xc2ab408`, called only by `+0xc2a01e8`. Keys: content, nonce, tts, message_reference, attachments, **sticker_ids**, flags, enforce_nonce, mobile_network_type, …
  - Other `sticker_ids` users: `+0xc2b0300` (UpdateScheduledMessage), `+0xc2b0db8` (scheduled create [G]), `+0xc3ad330` (greet), `+0xd7b616c` (deserializer), `+0xbed8828`/`+0xbef7d40` (local store), `+0xb9a2bb0` (RPC).
- **Why it can't work:** a sticker you may not use is refused **before** any request is built (`0x549ca20`, then the error path) [V]. So a request hook never sees FakeNitro's case. Even when it does, it comes after the row (Q4). Not recommended.

## Guards `(start, end, FNV)` (from `vinny-locate --hash`, 2.0.101652)
**Hooked**
- send hook `(0x5202de0, 0x520328c, 0xeccd614276d7f119)`
- D dispatch `(0x5218060, 0x52181a0, 0xee026bc72a5b105f)`
- A check `(0xac8fb2c, 0xac8fe8c, 0xa03cf6787c216d7b)`
- B row `(0xb76b358, 0xb76bcbc, 0xd842565332c850ed)`

**Called**
- staged peek (chat) `(0xabf6c80, 0xabf6d94, 0x58aaab930dd06647)`; its lookup `(0xabe6cf4, 0xabe6dc4, 0x05f721db59861e9b)`
- staged remove `(0x5064444, 0x5064518, 0xeba30eadcde4a2e8)`
- store `(0x5299ecc, 0x5299f58, 0x4212d5676b76a9b2)`
- client `(0x89a461c, 0x89a4624, 0x71e0d9b63650a972)`
- nonce `(0xb3d0ef4, 0xb3d0f34, 0x2abc593f78254683)`
- sticker lookup `(0xd7b8b00, 0xd7b8d24, 0x634486fe24b55b66)`
- lock `(0xb7d06b4, 0xb7d079c, 0xef5e3d9d0de99c99)`
- unlock `(0xadb1190, 0xadb12d4, 0x35fbdd136c7b3eac)`
- channel record `(0xd1e4ce4, 0xd1e4e4c, 0x5f51b2cb4ca10fdd)`
- permissions `(0xd28f554, 0xd28fd74, 0x0fa3c9fd4df18d22)`
- server of `(0xb120de0, 0xb120fa4, 0xd447ae08becfd52e)`
- too long `(0x5222fc0, 0x5223068, 0x95d6d7d23009098d)`
- alloc `(0x5cac3ec, 0x5cac458, 0x6cfa2e52ed6002a1)`
- free `(0x5cac458, 0x5cac4a4, 0x0f59bf328bdffe71)`
- String drop thunk `(0xc18d1dc, 0xc18d1e0, 0xd788d87bf56d0f8e)`

**Checked for layout and order**
- picker select `(0x5217ea8, 0x5218060, 0xf9fcae5ca9d0f457)`
- autocomplete accept `(0x52064c4, 0x5206ed8, 0x95d89ddd63dcd5bd)`
- trait slot `(0x52acc78, 0x52accbc, 0x5b9f09222381275d)`
- send now `(0x5219ce8, 0x5219f80, 0x128dd0fd16f9f14d)`
- stage `(0x521855c, 0x5218738, 0x4601b26347a87fb3)`
- stage or send `(0x51339c0, 0x5133b3c, 0x25c81209e4eb2aa2)`, `(0x5064518, 0x5064624, 0x856fb851224dbd36)`, `(0xbaefd18, 0xbaefda0, 0x485fb8ce78561182)`
- take `(0x5064624, 0x506472c, 0x282455d74dfcc434)`
- forum get-copy `(0x25c116c, 0x25c1238, 0xe7d8b322406b01f9)`
- files take `(0x518e824, 0x518ec2c, 0x535b4afbff676623)`
- drop closure `(0x502f298, 0x502f4c4, 0x4fe8cb83f6b22939)`
- put `(0x5064340, 0x5064444, 0x07d44f7d792bffd6)`
- store slot `(0xabed468, 0xabed474, 0x25517a9d3ce2e0ea)`
- map remove `(0x52e83ec, 0x52e858c, 0xcd13b6499e41a4a1)`
- has `(0x54ec700, 0x54ec7d4, 0xd6df120827139017)`
- check wrapper `(0xb1c4c8c, 0xb1c4cc0, 0x8bfdf7db2c3da8b2)`
- sendability `(0xd1918c8, 0xd191b54, 0x5627807290269f1f)`, `(0xd56fd1c, 0xd570090, 0xa2e929fc7cfaef35)`
- Nitro features `(0xd23c8a8, 0xd23cc14, 0x0bbc75b39f6194e6)`
- request `(0xb60dec0, 0xb60e058, 0x62d384190de274d6)`
- reply `(0xb76bd64, 0xb76be48, 0x757446c4058a6dca)`
- sticker task `(0x549c68c, 0x549e698, 0x69a1f968ae297f0a)`
- text task `(0xaedf1c0, 0xaee1f38, 0x4e56124cf0f1481e)`
- send text `(0x5202270, 0x5202764, 0xd94ef91437359ef0)`
- GIF link `(0x52181a0, 0x521855c, 0x30f3a8e15e74d4f7)`
- Hold Up card `(0x51288f0, 0x51289ec, 0x900c7ef261bffeec)`
- paste text → file `(0x522a090, 0x522b450, 0x78f7d3340a09e9b3)`
- add files `(0x52356d4, 0x5235db8, 0x8c1269162f216061)`
- upload errors `(0xc60aef8, 0xc60b98c, 0xfc2bf966d93cd5ee)`
- greet `(0xc3ad330, 0xc3ad83c, 0xe047bb2041486c93)`
- body serializer `(0xc2ab408, 0xc2ab898, 0xe42ec56dc6073c38)`
- chat_host sticker send `(0x115c16c, 0x115db5c, 0x7a8b086282868c96)`
- forum create `(0x25eae60, 0x25eda70, 0xe8f60c2f3a2fd6a9)`

## Risks
- **A and B run inside Phoenix's task, on whatever thread polls it** [G which].
  - The remembered entries must sit in a global mutex, not a thread-local.
  - A/B must cost one atomic load when nothing is remembered: `+0xac8fb2c` and `+0xb76b358` run on every text send.
- **B writes into Discord's request.** The content must be in Discord's allocator; the sticker Vec only gets shorter. If `+0xb76b358`'s x0 isn't the request on some caller [G for the thunk callers], B finds no entry (nonce lookup) and does nothing.
- **A and B are unbuilt.** "A + B is enough" is [G] until lldb steps 5 and 12:
  - the task keeps its own copy of the original ids for the outbox (`0x549d070`); what it is used for (a retry?) is unknown;
  - the body itself is serialized from the request B changes [V].
- **The peek** `+0xabf6c80` clones the name into Discord's memory; drop it with `+0xc18d1dc` as the classifier does.
- **Drag and drop:** a staged sticker leaves with dropped files through `+0x502f298` → `+0x518e824` without passing the send hook [V]. It goes out unconverted (and Phoenix refuses it if unusable), as without the plugin. Vencord probably has the same gap [G].
- **The empty-text R2 case** changes the send hook's rule "len 0 → untouched". It applies only when a sticker is staged and the plan isn't `Keep`.
- **Every mod alone (D25):** all of this lives in FakeNitro's sticker part. The picker unlock ([[Research/FakeNitro Stickers Picker]]) is separate; without it, Phoenix's picker may not even offer a locked sticker. The send side must still work on its own when a locked sticker reaches it: the suggestion list, a favourite, a pick made before Nitro ran out [G which of these exist].
- **Not 1:1 (write into the difference list):**
  - APNG → GIF (gap);
  - the two "Hold on!" alerts for R1 (the pick is staged instead), and R2's NoAttach (a drop then; both dialogs since 2026-12-18, [[Research/FakeNitro Hold On]]);
  - forum posts and chat_host sends (not converted; Vencord's composer-only scope may or may not include its forum composer [G]).

## To confirm live (lldb)
Add the slide: `image list -o -f Discord`, then `br s -a <slide+addr>`. Read ids, lengths, flags and pointers only, **never text bytes** (D15).
1. **Picker click, empty box:**
   - `0x1051339c0`: w1 = the mode.
   - `0x105218060`: x1+0x18 = the id (`memory read -c1 -fx $x1+0x18`), w3 = stage (expect 0), w4/x5 = nonce. `thread info` gives the thread.
   - Then `0x105219ce8` is hit.
2. **Same with text in the box:** w3 = 1, then `0x10521855c`. Then press Enter:
   - `0x105202de0`: tag `[x4]`, len `[x4+0x18]`;
   - `0x105064624` called from `0x10520234c`: after `finish`, x0 = 1 and x1 = the id.
3. **Empty box, staged sticker, Enter:** is `0x105202de0` hit with tag 0xc and len 0? Then `0x105064624` from `0x10520234c`.
4. **Peek:** `0x10abf6c80` is hit from the classifier just before `0x105202de0`. x1 = the channel; after `finish`, the out buffer (x8 at entry) starts with a word ≠ -1 and holds the id at +0x18 when a sticker is staged, and -1 when not.
5. **Task:**
   - `0x10ac8fb2c`: `memory read -c2 -fx $x1` (ptr, n), `memory read -c<n> -fx <ptr>`, `memory read -c1 -fx $x2` (channel); `thread info` (is it the UI thread or not?).
   - `0x10d1918c8`: x1 = the record. Read +0x110 (8), +0x118 (3 bytes: available, kind, format), +0x0/+0x8, +0x10/+0x18. `finish` → w0 (0/1/2/3). Compare with a pack sticker, your server's sticker, another server's sticker in a server without "Use External Stickers" (expect 2), and an unavailable one (expect 3).
   - `0x10b76b358`: x5 = the nonce (same as at the dispatch); `memory read -c3 -fx $x0+0xe0` (content cap/ptr/len; the len only), `memory read -c3 -fx $x0+0x128` (cap/ptr/len; then the ids).
6. **Premium** (owner has Nitro; test the conversion with `VINNY_PREMIUM=0`): after the lock, `memory read -c2 -fx <L>+0x3394`.
7. **Files waiting + staged:** `0x10518e824`, then `0x105064624` called from it.
8. **Suggestion:** type a sticker's name, accept: `0x1052064c4` → `0x105218060` (w3?).
9. **In-memory file:** paste a text over the limit: `0x1052356d4` x3 → (cap, ptr, len), then 6 words at ptr: is +0x18..+0x30 a `Vec<u8>` (cap, ptr, len)? Also x1/x2 (is x2 the window?).
10. **Error path:** in a server without "Use External Stickers", send another server's sticker with an empty box:
    - `0x10549ca24` (w9 = `[sp+0x1b70]` ≠ -1);
    - `0x10b60dec0` must **not** be hit for that send;
    - note what Phoenix shows (notice text not needed, only whether a row appears).
11. **Format byte:** for one known PNG, APNG, Lottie and GIF sticker (the API's `format_type` is visible in the sticker's CDN URL / web), read record+0x11a at `0x10d1918c8` (x1 = the record). Expect 1/2/3/4 if raw.
12. **The outbox copy of the ids:** at `0x10549d070`, x0/x1 = the ids slice; after it, `memory read -c3 -fx $sp+0x750` (cap, ptr, len; elements 0x18 bytes). Then make a send fail (network off), press Retry, and check whether the retried request (`0x10c2ab408`, x0+0x138) has a sticker again.
13. **Drop route:** drop a file with a sticker staged: `0x10502f298` → `0x10518e824` → `0x105064624`, and `0x105202de0` not hit.

## Checked live (integrator, 2026-12-18, pid 13536, plain launch, alt account, alt DM; two pack stickers sent)
`lldb_watch.py` on stage-or-send, the dispatch, send now, the send hook, take, the check and the row builder [L]:
- **Picker click, box empty:** stage-or-send `+0x51339c0` runs twice on the main thread (once from the picker's draw `+0x27d681c`, once from the click path `+0x5217fb4`), both with **mode 0**. Then the dispatch `+0x5218060` with **x2 = 0, w3 (stage) = 0, w4 (has nonce) = 1, x5 = a nonce**: the picker makes the nonce itself. Then send now `+0x5219ce8` (main thread).
- **The check `+0xac8fb2c` and the row builder `+0xb76b358` run on the `libdiscord` thread**, not the main thread (from `+0x549ca24` and `+0x549d024`). The row builder's **x5 is the same nonce** the dispatch got. So B's nonce match works, and the remembered sends need a lock shared between threads.
- **Picker click with text in the box:** dispatch with x2 = 0, **w3 = 1**, w4 = 1, x5 = a nonce (not used later). A forced stage passes the same x2 = 0.
- **Text deleted, Enter with the sticker staged:** the send hook `+0x5202de0` is hit with tag 0xc and **length 0**, then take `+0x5064624` from `+0x5202350`, the check from the text task (`+0xaedf7a0`) and the row builder from `+0xaee1000` (libdiscord thread, a new nonce). So an empty box with a staged sticker reaches the hook [L], and the hook must accept length 0 when a sticker is staged.
- **The format byte** (record +0x11a; read in the picker probe as the third byte of the +0x118 word): 3 on every pack sticker seen (Lottie; most pack stickers are Lottie) and 1 on all three of the alt's server stickers (PNG): Discord's own `format_type` values [L, PNG and Lottie only; APNG = 2 and GIF = 4 not seen yet].

### Checked live, the finished build (integrator, 2026-12-18) [L]
- With the map at L+0xa980 and the readable-pointers pre-check, picking a server sticker from an empty box stages it (no crash; pid 31358 and later), and Enter sends the link (`0 to 106 characters ... took the sticker off`). In #test-channel (server channel) too, alone and with text (pid 32686), on the UI thread with `real_sendability`'s lazy permission path: no freeze.
- The dispatch's stage bit: Vinny sets it only for a sticker Discord's own answer (real perks) says it wouldn't send; pack stickers from an empty box still go at once through Discord's task, and pack stickers staged with text (or with the text then deleted: tag 0xc, len 0) go as Discord's own sticker.
- An animated sticker's GIF: see [[Research/FakeNitro Stickers Upload]] "Checked live".

## Sent at once: built 2026-12-18 afternoon (integrator) [L]
The R1 plan above (dispatch + hooks A and B inside the task) was **not** built. Measured instead:
- **A picker click goes picker → `+0x5196178` → pane trait slot `+0x52acc30` (vtable `0x18a02410`) → `+0x5217d4c(pane, &item, source, x3, x4, window x5, cx x6)` → select `+0x5217ea8` (no window) → stage-or-send `+0x51339c0` → dispatch `+0x5218060`** [L, lldb on pid 34200]. Slot `+0x52acbf0` (select without the window) wasn't hit by a click.
- **x5 there is the window:** the same pointer submit `+0x52038dc(pane, 1, window, cx)` gets on Enter [L]. Both `cx` hold the same app pointer and pane entity id in their first two words [L], so the pick's `cx` can be handed to submit.
- **So:** `+0x5217d4c` is hooked (`sticker_send.rs`, `pick`). While it runs, the dispatch hook marks a pick it staged in Discord's place (Discord's stage bit was 0: an empty box). When the original returns (picker closed, sticker staged), Vinny calls submit, which is exactly Enter: the message goes through the send hook, and FakeNitro sends the link or the GIF as for a staged sticker. Nothing in Discord's task is changed.
- **An animated sticker** goes at once only if its GIF is made already (`sticker_file::ready`, which changes nothing); else it waits above the box for Enter (the GIF is started at the pick and takes ~0.3-0.4 s). Vencord waits for it and sends at once.
- **Not covered:** the autocomplete sticker suggestion `+0x52064c4` (it seems to have the window as x5 too [G], not measured) and slot `+0x52acc78` reach the dispatch without `+0x5217d4c`, so a sticker from them still waits for Enter.
- Guards: `PICK (0x5217d4c, 0x5217ea8, 0xa1d791c46006cd0b)`, `SUBMIT (0x52038dc, 0x5204104, 0xaa00fff289686ace)`, relied on: slot `(0x52acc30, 0x52acc78, 0x87e9ffaab2a411b1)`, Enter slot `(0x52a8f24, 0x52a8f34, 0xf691964e601d0465)`. If any fails, only the at-once part is off: picks still stage.
- Seen on screen: see [[Log/2026-12-18]] "Sticker sent at once".
