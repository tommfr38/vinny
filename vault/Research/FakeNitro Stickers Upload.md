# FakeNitro: the animated sticker as a GIF upload, the outbox's copy of the ids, and premium_type

Agent "stickers-upload", 2026-12-18. Build: **stable 2.0.101652** only (frozen copy in `reference/stable-2.0.101652`). Offsets from vmaddr 0x100000000. Tags: **[V]** read in the code, **[L]** seen live, **[G]** guess. Static reading only: no Discord launch and no lldb, so nothing here is [L]. Follows [[Research/FakeNitro Stickers Send]] (B), [[Research/FakeNitro Stickers Picker]] and [[Research/Message Send]]. Guards are `(start, end, FNV)` from `vinny-locate --hash`, listed at the end.

## Answers in short
- **Adding a GIF made in memory:** call **`+0x521b81c(pane, &name String, &bytes Vec<u8>, cx) -> bool`**. This is Discord's own "pasted image" function. It takes the name and the bytes by value, picks the MIME from the name (`.gif` → `image/gif`), and runs the whole add on the UI thread before it returns. It needs no window, only the hook's pane (x0) and cx (x6). It returns 1 if the GIF is in the tray, or 0 if it isn't (Discord shows its own toast when it refuses the file for size or count) [V].
- **(a) and (b) are both possible** [V for the path; how it behaves live still needs the lldb checks below]:
  - **(b)** add the GIF, remove the staged sticker, drop the message and return. The box keeps its text and the GIF waits in the tray. On the next Enter, text and GIF go out as one message. This matches Vencord before 2026-12-05.
  - **(a)** add the GIF, remove the staged sticker, and if the message is the text kind (tag 0xc), rewrite it in place into Discord's own "text with files" layout (tag -1). Then call the original. The same Enter sends text and GIF together through Discord's files route.
- **Retry:** the outbox keeps the **JSON body** of the message (OutboxEntry +0x4a0). That body is serialized from the request at 0x549d2d0, after the row builder (0x549d020). A retry re-queues that stored entry and never serializes a request again. So if Vinny changes the request before 0x549d2d0, a retry can't bring the sticker back [V]. The "second copy" from `+0xd72fe34` is the entry's **`sticker_uses`** field (+0x410, decimal strings). It is built from the **original** ids slice. It is not part of the body and is not sent [V]. What reads it later is [G], probably the sticker "recently used" list.
  - For the GIF path all of this is moot: the staged sticker is removed in the send hook, so the sticker task `+0x549c68c` never runs.
- **Premium:** cache +0x3394 = "known" (0/1) and cache +0x3395 = **the raw API `premium_type`** (0 none, 1 Classic, 2 Nitro, 3 Basic). This is [V]: Discord's own Nitro reader `+0xd239340` turns that byte into tier order with the constant 0x01030200. That gives 0→0, 1→2, 2→3 and 3→1, which is Basic < Classic < Nitro. `emoji_facts::premium_type()` already returns the raw byte, so **`premium_type(cache)? > 1`** is exactly Vencord's sticker rule (Nitro or Basic, not Classic).

## Q1: a file made in memory into the chat box's waiting uploads

### B's lead was the wrong function [V]
`+0x52356d4` is **not** "add to the waiting uploads". It is reached only when a paste lands in a slash command's file option (its string: "pasted file's path isn't UTF-8; not filling the option"). The paste handler `+0x522a090(pane x0, clipboard x1, cx x2)` (composer.rs:2941..3015) picks one of these:
- `+0x522b86c(pane, channel, cx; x8)` (composer.rs:494) says whether a slash command option is waiting for a file. Its answer is 0xb0 bytes; first word 2 means no option.
- **No option** (the normal chat box):
  - text over 4000 UTF-16 units (`+0xc62f274`: `+0xdb7d3f0(ptr, len) > 0xfa0`; not Nitro-dependent) → **`+0x521cd50(pane, text ptr, text len, cx)`** makes "message.txt";
  - pasted images → **`+0x521b81c(pane, &name String, &bytes Vec<u8>, cx)`** once per image (the images come from `+0x55ab998` as 0x30-byte {name String, bytes Vec<u8>});
  - pasted file paths → `+0x521d504(pane, &Vec<path>, "clipboard", 9, cx)`.
- **Option waiting** → `+0x52356d4(pane, &option 0xa8, x2, &files enum, cx)` (tag 0 paths; tag 1 in-memory files of 0x30 bytes {name String, bytes Vec<u8>}).

### The function to call: `+0x521b81c` (pasted image) [V]
`+0x521b81c(pane x0, &name x1, &bytes x2, cx x3) -> w0`:
1. Copies the name String (cap, ptr, len) off x1 and calls **`+0xb94e148(&name, size = bytes.len; x8 = item 0x3b0)`**. That builds the upload item with the MIME taken from the name's extension (below).
2. Sets the item's source to "clipboard" (item +0x390 = ptr of the static "clipboard", +0x398 = 9).
3. `alloc(0x3c0, 8)` for the boxed item; copies the item in.
4. `alloc(0x28, 8)` for an `Arc<Vec<u8>>` = {strong 1, weak 1, cap, ptr, len}, made of x2's Vec. Box +0x3b0 = 0 (source: bytes), +0x3b8 = the Arc.
5. Items Vec {cap 1, ptr box, len 1} plus an empty Vec {0, 8, 0} → **`+0x521cf60(pane, &items, &empty, cx)`**, whose bool it returns.

**Ownership:** the name and the bytes are **moved** in. Discord frees them, so they must come from Discord's allocator `+0x5cac3ec(size, align)`: the name as alloc(len, 1) and String {cap len, ptr, len}, the bytes as alloc(len, 1) and Vec {cap len, ptr, len}. Vinny must not free them after the call, whatever it returns [V].

### The add chain under it [V]
- **`+0x521cf60(pane, &Vec<item 0x3c0>, &Vec<0x28>, cx) -> bool`**: needs pane +0x0 ≠ 0 (pane +0x8 = the channel id). Then the gate `+0xb1c4aec(&client, channel; x8 out 0x18)`, whose byte out+0x10 ≠ 0 means "may attach here" [G meaning]. The gate takes the cache lock (composer.rs:184) and asks permissions `+0xd28f554` via `+0xd5a084c`. **If the gate says no, it frees both Vecs and returns 0 with no notice.** Otherwise it calls `+0x521b7a0(pane, channel, &items, &vec2, cx)`, which returns 0 for an empty list, or else `+0x5061980(pane, &items, cx, &{vec2, channel})`.
- **`+0x5061980`** (uploads/staging.rs:31/36): `+0x5f660c8(&items, app; x8)` (staging.rs:106) says whether any item needs background work. Only an item with size 0 or with a path does ("upload-size-read", staging.rs:127/132, `+0x5f661a4`). An in-memory item with a size is ready, so **`+0x50615a8` runs at once** (staging.rs:172..178) and its bool is returned. The other path spawns a task (poll `+0x526d514`, vtable 0x189efcd8 {drop 0x4fe0e98, size 0x1e0, align 8}) that needs the pane's window ("entity has no current window") and returns 1 at once.
- **`+0x50615a8`**: per item `+0xb1e57b0(&client, item)`. The async conversion path (`+0x50679d4`) is taken only for MIME category 2 or 3 (`+0xc6a0abc` / `+0xc6a0328`: heic/heif → 2, jxr/wdp/hdp → 3) over a size threshold `+0xc70f9bc` with a setting. A GIF is neither [V for the table, G that nothing else maps GIF there]. Otherwise **`+0x521bae8(pane, channel, &{items, pane, cx}, &x3, cx)`**, whose result it returns.
- **`+0x521bae8`**: `+0x55aae04(items, vec2)`. Then x24 = `+0x5195328(pane, app)` (submit.rs:59, a byte). Then client = `+0x89a461c(+0x5299ecc(cx))`. Then **`+0x653a790(client, x24, channel, &items; x8 out)`**: the ops-uploads module (registry `+0xb22396c`, uploads.rs:2842), vtable slot +0x28 (module, client, kind, channel, 0, &items).
  - **Error** (out word0 ≠ 0): `+0x4d3b3f8(pane+0x2288; x8)` gives an anchor, then `+0x5310c08(app, &{error 3 words, anchor 0x20})` boxes 0x38 bytes and defers a **toast** (`+0x9fd7028`). Returns 0.
  - **Ok**: `+0x54f7d74(pane+0x418, id, &elem 0x28)` per item (the pane's per-upload map; thumbnails [G]). Then `+0xa0eb220(app, [cx+8], [cx+0xc])` notifies the pane, so it redraws. Returns 1.
- So for a GIF in memory, **everything is done before `+0x521b81c` returns**, on the calling (UI) thread, with only pane + cx. cx is a `Context<ChatPane>`: [cx] = App, cx+0x8/+0xc = entity id, cx+0x10 = weak ref. The send hook's x6 is the same kind of cx: the hooked function and `+0x520530c` use [cx] as App and notify through [cx+8] [V].
- **Locks:** the gate takes the cache lock, and the waiting-uploads store has its own byte lock (client +0x7eb8). Both are spin locks (`casab`). **Vinny must hold no lock of its own (no `emoji_facts` `Locked`) when it calls `+0x521b81c`, or the UI thread deadlocks** [V for the locks; the deadlock follows].

### The item [V offsets, G names where marked]
`+0xb94e148(&String name, size; x8)` and `+0xb94e440(name ptr, len, size; x8)` (the second is used for "message.txt") both build a 0x3b0 item:
- +0x1e8 name String (cap, ptr, len);
- +0x200 content type Option<String> (cap or -1 = None, ptr, len), from **`+0xc8d5d34(name, len) -> Option<&'static str>`**. That function compares the extension: three bytes "gif" branch to 0xc8d6060, which returns `image/gif` [V]. Its table: image/jpeg, png, gif, webp, heic, heif, avif, bmp, tiff, video/mp4, quicktime, webm, audio/mpeg, ogg, wav, application/pdf, zip, text/plain, image/x-adobe-dng, image/jxr;
- +0x388 size (bytes);
- +0x390/+0x398 source Option<&'static str> (0 = None; "clipboard" for paste);
- +0x3ae and +0x3af flag bytes; many other Option fields start as None (-1 or 2): spoiler, description and dimensions are among them [G names];
- the boxed form is 0x3c0: the item, then +0x3b0 the data enum (0 = bytes, with `Arc<Vec<u8>>` at +0x3b8; anything else is a path, which `+0x8925bcc` reads at [[+0x3b8]+0x18]).
- "message.txt" (`+0x708a08c`) shows that Discord itself overwrites +0x200 with "text/plain" after building the item. A GIF needs no such step.

### What the user sees [V where marked]
- The GIF appears in the upload tray above the box, named as given (Vencord: `{sticker id}.gif`), with MIME image/gif. The pane is notified to redraw [V]. Whether it gets an image thumbnail is [G]: the per-upload map at pane +0x418 suggests it does.
- A refused file (too large, too many, empty, wrong type) shows Discord's own toast. The Display of the upload errors is `+0xc60aef8` ("Too many uploads!" / "You can only upload {limit} files at a time!", "Your files are too powerful" / "Max file size is {maxSize} please.", Nitro Classic variants, "Total message size must be less than {maxSize}", "File cannot be empty", "Invalid file type", "You don't have permission to do that here."). The toast is deferred by `+0x5310c08` [V].
- **Limits:** the count and size are checked inside the ops-uploads add, which is reached through a runtime vtable. The constant is not found statically; the count is **[G] 10**. A missing attach permission is refused **silently** by the gate in `+0x521cf60` (0, no toast) [V]. So Vinny must show its own notice for that case, as Vencord does ("Hold on!" when it may not attach files).

### The waiting uploads and the next Enter [V]
- The store is in the client, by channel: `+0xad726c8(&client, channel; x8 = Vec<0x410>)` takes the byte lock at [client]+0x7eb8 and looks in a hash map at +0x7f58 (control bytes; mask +0x7f60, count +0x7f70, hasher +0x7f78). Entries are 0x28 bytes {channel u64, kind byte (0 = chat), Vec<0x470 upload>}, cloned through `+0xb2f7e20`. Batches live in a map at client +0x7ec0 (`+0xb997344`); `+0xa4bcc00(&client, batch, byte)` sets batch +0x14a.
- **"Has files" is decided before the hook.** The classifier `+0xbacf95c` asks `+0xabfab38(&client, channel, …)`. That peeks the staged sticker (`+0xabf6c80`) and calls `+0xafa7794`, which counts the store (`+0xad726c8` count > 0).
  - The message enum it writes: **tag 0xc** (text) = String +0x8, Vec<String> +0x20 (the message's emoji uses; the outbox stores the same list as `emoji_uses`), flag byte +0x38. **Tag -1** (text with files) = word0 -1, words +0x8..+0x28 **not written**, String +0x28, flag byte +0x40. Both flag bytes are the same `w24`.
- **The hooked `+0x5202de0(pane, channel, typed, typed_len, message x4, window x5, cx x6)`:**
  - k = (tag > 2 signed) ? tag-3 : 5, so tags -1, 0, 1, 2 → 5 (files), 0xc → 9 (text), 7 → 4 (slash).
  - `+0x512ea68(pane, cx)` (scheduled send?) sends k 9/5 to `+0x5220af4`.
  - Permission: k 5 → `+0xb1c2c0c` (files), else `+0xb1c3354` (text). A refusal goes to the pane trait slot +0x10 (a notice).
  - k 9 → `+0x5202270(pane, channel, &String +0x8, &Vec +0x20, w4 = byte +0x38, window, cx)`.
  - k 5 (0x5203008) → `+0x5134a04(pane, channel, &String +0x28, &head{words 0..4, byte +0x40}, x4 = 0, x5 unset, window x6, cx x7)`.
  - Drops: the head's String at +0x8 is freed only if word0 ≤ 1 **unsigned** (`cmp x8, #1; b.hi`, 0x52030f4). So tag -1 never frees words 1..4, and Discord leaves them as garbage [V].
- **The files route:** `+0x5134a04` → pane trait slot +0x40 → closure `+0x502fba0` → **`+0x520530c`**:
  - head ≠ -2 → too-long check `+0x5222fc0`;
  - `+0x5132f20(pane, channel, &{-1, w1..w4}, cx)` → pane trait slot +0x28;
  - reply `+0x51333e0`;
  - **`+0xb211868(&client, channel, text, len, has_reply, reply, w6; x8)`** (ops-uploads slot +0x80, "upload text"; result byte 0xff = ok; errors → toast, or "Message is too long" at pane +0x1368);
  - ok → **`+0x518e824(pane, channel, batch, …, w5 = chat_input, w6 = flag byte, …, [sp] x23, [sp+8] window, [sp+0x10] cx)`** (pane_upload.rs:292..304). That calls `+0xb1c307c`. If w6, it calls `+0xa4bcc00(&client, batch, 1)`. Then `+0xb2144d4(&client, batch, +0x5195328(…))`, and the source ("chat_input" if w5, else "instant_upload") through `+0xb213b34`. **If w5, it takes the staged sticker `+0x5064624(&client, channel)` and attaches it to the batch (`+0xb213c78(&client, batch, &Option<sticker>)`).** Then `+0x5134894`, pane slot +0x18 empties the box, and the send task is spawned.
  - So the waiting files, the text and any staged sticker go out as **one message**.

### Design (b): add, then drop this send [V]
In Vinny's send hook, when the staged sticker is an animated one Vinny must convert:
1. Build the GIF (outside Discord), then allocate the name `"{id}.gif"` and the bytes with `+0x5cac3ec`.
2. Release every lock Vinny holds.
3. `ok = +0x521b81c(pane, &name, &bytes, cx)`.
4. If ok: remove the staged sticker `+0x5064444(&client, channel)`. Either way: `+0x4fffca0(message)` and return without calling the original. If not ok and the reason is permission, show Vinny's notice (Discord showed nothing). A size or count refusal already showed Discord's toast.
- Result: the box keeps its text and the reply ([[Research/Message Send]] "Drop"), the GIF sits in the tray, and the sticker is gone. On the next Enter the classifier sees files (tag -1), and text + GIF (+ any other waiting files) go out in one message through Discord's own route, permission check included.

### Design (a): add, then let this send carry it [V path; G no hidden dependency]
Steps 1–3 as in (b), then, if ok:
4. Remove the staged sticker `+0x5064444(&client, channel)`. Otherwise `+0x518e824` would attach it to the batch and Discord would refuse it.
5. Look at the tag `[x4]`:
   - **-1, 0, 1, 2** (already a files message): change nothing.
   - **0xc** (text): rewrite in place. First read the String (+0x8, 3 words), the Vec<String> (+0x20, 3 words) and the byte (+0x38) into locals, because the new String at +0x28 overlaps the old Vec. Then free the Vec<String> with Discord's drop `+0xc18cb74(&vec)`. Then write word0 = -1, words +0x8..+0x20 = 0, the String to +0x28..+0x40, and the byte to +0x40. The enum holds the -1 variant, so it is at least 0x48 bytes [V].
   - **7** (slash) or anything else: don't convert; fall back to (b).
6. Call the original with the same registers. It now takes k 5: the files permission (`+0xb1c2c0c`, Discord's own ATTACH refusal notice), scheduling, then `+0x520530c` → `+0xb211868`, which reads the store where the GIF already is → **one message with text + GIF**.
- Costs: the message's emoji-uses list is dropped, so the emoji "frequently used" list misses this one message [G minor]. A sticker with no text gives an empty String: Discord sends files with no text through this route, but which tag the classifier gives a sticker-only message is [G] (check in lldb, below).
- If `+0x521b81c` returns 0, do as in (b): drop the message and keep the box. This matches Vencord's prompt-and-cancel.

### Recommendation
(a) is what one Enter in current Vencord does; (b) is Vencord before 2026-12-05 and has fewer moving parts. Both use only Discord's functions and its own routes. Start with (a) and its lldb checks; keep (b)'s path for tags other than 0xc / -1..2.

## Q2: the outbox's second copy of the sticker ids, and what a retry sends

### The send-at-once task `+0x549c68c` [V]
- 0x549cf14: the request is built at future+0x298 (`+0xb60dec0`).
- 0x549cf74..0x549cf98: the sticker ids (slice x24, length x28) are copied into a new Vec<u64> at **future+0x3c0 = request+0x128**, after the old one is dropped (`+0x5353168`).
- 0x549cfbc: `+0xb76bd64(request, …)` if [sp+0x18] ≠ 0. 0x549d020: the row builder **`+0xb76b358`** (request → local row at future+0x500).
- 0x549d070: **`+0x7c1ffdc(x24, x24 + x28·8; x8 = sp+0x750)`** → `+0xd72fe34`: the ids as **decimal Strings** (Vec<String>, freed with `+0xc18cb74`). **It reads the original slice x24, not request+0x128.**
- 0x549d080: `+0xb751f6c(future+0x1e8; x8 = sp+0x768)` → an Option<String> (the entry's `client_event_source`, below). 0x549d094..0x549d0dc: a copy of the Option<&str> at future+0x268/+0x270 (the entry's `location`).
- 0x549d2d0: **`+0xb162a78(client, &request (future+0x298), &row copy; x8)`** (outbox.rs:554), the outbox add:
  - `+0xb15cbbc(client, &request, &row; x8)` → **`+0xc3cfcf0(&request; x8)`** serializes **the request** into a JSON value (`serde_json::Value`, 0x48 bytes). The names it uses: content, sticker_ids, attachments, message_reference, tts, enforce_nonce, mobile_network_type, signal_strength, has_poggermode_enabled, …;
  - `+0xac76968(client, &row, …; x8)` → the local message (0x2b0), put in the cache (`+0xb63e7b0(client+0x8228, …)` under the lock at +0x81d0);
  - result: {local message 0x2b0, **JSON body 0x48 at +0x2b0**, 2 words}; tag 2 = failure.
- 0x549d4dc..0x549d524: `+0x7c22b14` clones the message, then **`+0x7c208dc` → `+0xd7b7f10(&message, &json, now; x8 = future+0x10e8)`** builds the **OutboxEntry** (0x518 bytes).
- 0x549d55c..0x549d610: the task fills the entry: **+0x410 (future+0x14f8) = the id Strings**, +0x470 (future+0x1558) = client_event_source, +0x488 (future+0x1570) = location, +0x513 (future+0x15fb) = a flag byte.
- 0x549d614..0x549d7e0: `+0xb1cb2c0(client, channel, nonce, attachments count, byte)`, then `+0xb5dff70(client+0x8270, …)`, then **`+0x4f93994(client, …, 2, &entry, outbox.rs:610)`**, which takes the entry into the outbox. Then `+0xb16305c`, `+0xb15851c(client, 1)` and `+0xb15dddc(client, channel)` (wakes the outbox worker, outbox.rs:239). Then it awaits `+0xb48226c(future+0x1610)`.
- The future's +0x14f8 / +0x1558 / +0x1570 are the entry's fields **in place** (entry at future+0x10e8). That is why the poll function only writes them: the entry is moved out whole.

### OutboxEntry: field names from its serializer `+0xbed79e8` [V]
(Strings "struct OutboxEntry with 21 elements", field names at 0x1132a9xxx.)

| entry + | field | note |
|---|---|---|
| 0x0..0x2b0 | the local message | built from the request (row builder → `+0xac76968`) |
| 0x2c8, 0x2f8 | two Options | uploads / send options [G] |
| 0x3f8 | `emoji_uses` Vec<String> | the classifier's Vec at message +0x20 on the text route [G link] |
| **0x410** | **`sticker_uses` Vec<String>** | the `+0xd72fe34` copy, from the **original** ids |
| 0x428, 0x440 | `uploads` / `files` [G which] | Vec |
| 0x458 | `error` Option<String> | |
| 0x470 | `client_event_source` Option<String> | |
| 0x488 | `location` Option<String> | a retry sets it to "explicit_retry" |
| **0x4a0** | **the JSON body** (`message`) | `serde_json::Value`: tags 0x8000…0000+k (Null, Bool, Number, String, Array), else Object |
| 0x4e8 / 0x4f0 | channel id / nonce (the map key) | |
| 0x4f8 | `created_ms` | |
| 0x500 | `run` [G] | |
| 0x508, 0x50c..0x50f, 0x514 | counters, flags, `state` (0x514) | |

`+0xb6e6568(&json)` = `json.get("attachments")` as an Array → its length (the attachments count passed to `+0xb1cb2c0`). `+0xb6e65ac(entry)` = a byte from `client_event_source`.

### What a retry rebuilds from [V]
- The "Retry" action (pane_message_actions.rs:115) runs the task **`+0x5102180`** ("explicit_retry"). It calls **`+0x6b890ec`**, which looks the entry up by nonce in the map at +0x4c40 of the locked client state (`+0xd7bb9e0`) and checks entry +0x4e8 == channel. It checks the entry's state (`+0xd7bbd4c`), sets `location` = "explicit_retry", stamps it (`+0xd7baf98`) and notifies. It returns {state, attachments count `+0xb6e6568(entry+0x4a0)`, byte `+0xb6e65ac(entry)`}.
- `+0x5102180` then runs the same tail as the first send: `+0xb1cb2c0(client, channel, nonce, count, byte)`, `+0xb16305c`, `+0xb16ad84`, `+0xb5dff70(client+0x8270, …)`, `+0xb15dddc(client, channel)`, then it awaits `+0xb48226c`.
- **Nothing on the retry path serializes a request.** `+0xc3cfcf0` (request → JSON) has exactly three callers, and all three create entries: `+0xb15cbbc` (← the outbox add `+0xb162a78`), `+0xb16255c` (outbox.rs:899/924) and `+0xb163eec` (outbox.rs:924). The last two also build an entry with `+0xd7b7f10`; they are called from the ops-uploads crate (`+0xa4e5224`, `+0xa4dd4b8`). So a retry re-sends the **stored JSON body** and re-shows the stored message [V]. Which worker function turns entry +0x4a0 into the HTTP body was not traced [G], but the entry holds no other body.
- **So:** if Vinny changes the request (content at +0xe0, sticker ids at +0x128) anywhere before 0x549d2d0 (B's row-builder hook at 0x549d020 qualifies), the JSON body, the local message and every retry carry the change. A retry can't put the sticker back, whether or not the check `+0xac8fb2c` is filtered [V].
- **`sticker_uses` keeps the original id** (it comes from the slice, not the request). It is not in the body. Its consumer was not found: no function in the outbox region (0xb150000..0xb170000) reads +0x410 except to free it. It is **probably** the sticker "recently used" list after delivery [G]. Harmless for what is sent. If parity in "recent stickers" matters, check live (below).
- For the **GIF** path none of this applies: the staged sticker is removed in the send hook, so the message goes through the files route and `+0x549c68c` never runs.

## Q3: premium_type

### The byte and its encoding [V]
Discord's Nitro feature check **`+0xd239340(cache x0, feature w1) -> bool`** (the READ_ALIKE that `emoji_facts.rs` guards):
- `[cache+0x3180]` == 2 → nobody signed in → no perks.
- **Staff override:** byte `[cache+0xb2ed]` ≠ 0xff with some flag conditions (cache +0xb2ec bit 0, +0x3210/+0x3218, +0x3188, +0x3220) → that byte is used as the tier. It is the developer "Premium Type Override" (`premium_type_override.rs`, `developer_options.rs`). Normal accounts have 0xff [G that it is always 0xff for them].
- Otherwise: `[cache+0x3394]` = 0 → tier 0. Else t = `[cache+0x3395]`, **tier = (0x01030200 >> 8·t) & 0xff**, and 0 if t > 3. So t 0 → 0, **1 → 2, 2 → 3, 3 → 1**.
- That is the raw API value turned into price order: Basic(1) < Classic(2) < Nitro(3). **So +0x3395 holds the raw API `premium_type`: 0 none, 1 Nitro Classic, 2 Nitro, 3 Nitro Basic** [V]. +0x3394 is "is it there" (0/1).
- The tier then goes to `+0xdb86524(feature, tier, &cache+0x3390 or 0, &cache+0x3298 or 0)`: the per-tier perk lists Basic `[0,1,2,8,18,21,22,23]` (0x1135b9ea0), Classic `[0,1,5,6,8,11,13,15,21,22,23]` (0x11360f575), Nitro 0..27 (0x11360f580). Basic-not-Classic = {2, 18}: 2 = STICKERS_EVERYWHERE, 18 = VIDEO_FILTER_ASSETS (`video_backgrounds.rs` asks 18) [V]; the details are in [[Research/FakeNitro Stickers Picker]].
- Where READY's `premium_type` is parsed and copied to +0x3395 was not pinned: the user parsers `+0xafff464` and `+0xb4ebe04` copy the user as a block [G]. The encoding above doesn't depend on it.

### For Vinny [V]
- `emoji_facts::premium_type(cache)` reads the same two bytes and returns the raw value: `(Some(0), _) → 0`, `(Some(1), Some(t)) → t`. **Vencord's `premiumType > 1` is `premium_type(cache)? > 1`** (Nitro 2 or Basic 3; Classic 1 is out), and emoji's `> 0` stays as it is. The same read, the same lock, the same guard `(0xd239340, 0xd2394b4, 0x474327f16d81e8bc)`; `VINNY_PREMIUM=0` (`pretend_no_nitro()`) must zero it here too.
- Vinny ignores the staff override; Discord's own check honours it. That only matters for staff accounts.

## Guards (vinny-locate --hash) [V]
| Function | Guard |
|---|---|
| add pasted image | `(0x521b81c, 0x521b9cc, 0x5896d77760de39ab)` |
| add uploads (gate) | `(0x521cf60, 0x521d044, 0x0cf830af399ae64d)` |
| add uploads (inner) | `(0x521b7a0, 0x521b81c, 0x3ac27b91b47e510a)` |
| staging | `(0x5061980, 0x5061bc8, 0xc21e640fd51ccad9)` |
| staging, ready | `(0x50615a8, 0x5061980, 0xc88f80b36b0af0c4)` |
| add to ops-uploads + toast | `(0x521bae8, 0x521bd40, 0xc9a4efb9c8b4ccf4)` |
| ops-uploads add | `(0x653a790, 0x653a820, 0x4c54c295f6883a27)` |
| item from String | `(0xb94e148, 0xb94e440, 0x526a3b15df249c24)` |
| item from &str | `(0xb94e440, 0xb94e79c, 0x9bed37369f50178c)` |
| MIME from name | `(0xc8d5d34, 0xc8d6158, 0x5cdaa932b6a0f8ce)` |
| message.txt item | `(0x708a08c, 0x708a3b8, 0x48f8a6a3bbbf6293)` |
| message.txt add | `(0x521cd50, 0x521ceb4, 0xad73583f719d6e07)` |
| paste | `(0x522a090, 0x522b450, 0x78f7d3340a09e9b3)` |
| slash option files (not the tray) | `(0x52356d4, 0x5235db8, 0x8c1269162f216061)` |
| needs background read | `(0x5f660c8, 0x5f661a4, 0x30d847a0234abd8f)` |
| needs conversion | `(0xb1e57b0, 0xb1e592c, 0x50a4cd906d2fc1aa)` |
| may attach (gate) | `(0xb1c4aec, 0xb1c4c8c, 0xc1d4c1f4e78692ce)` |
| waiting uploads of a channel | `(0xad726c8, 0xad72884, 0x482e6af556660ad9)` |
| has files | `(0xafa7794, 0xafa7aec, 0x364bbb783ca0f48c)` |
| sticker + files peek | `(0xabfab38, 0xabfabb8, 0xd4c18b5d514ab13e)` |
| classifier | `(0xbacf95c, 0xbad0020, 0x4c54f428b62edcb6)` |
| send (hooked) | `(0x5202de0, 0x520328c, 0xeccd614276d7f119)` |
| scheduled? | `(0x512ea68, 0x512eaa8, 0x2a493a806fe09e65)` |
| files permission | `(0xb1c2c0c, 0xb1c2c94, 0x931b15b9fc20bc22)` |
| text permission | `(0xb1c3354, 0xb1c35a8, 0xb8daa423b61affc7)` |
| files route | `(0x5134a04, 0x5134b30, 0xb45f8be8522c3a47)` |
| files closure | `(0x502fba0, 0x502fc38, 0x52bb06d1b5286801)` |
| files + text | `(0x520530c, 0x5205728, 0x0ca72238033fec2e)` |
| pane slot +0x28 caller | `(0x5132f20, 0x5132fe0, 0x5cfb05f3759e4754)` |
| upload text | `(0xb211868, 0xb211ae4, 0xf9935c7631dbf71a)` |
| take files (+ staged sticker) | `(0x518e824, 0x518ec2c, 0x535b4afbff676623)` |
| staged sticker peek / remove / take | `(0xabf6c80, 0xabf6d94, 0x58aaab930dd06647)` / `(0x5064444, 0x5064518, 0xeba30eadcde4a2e8)` / `(0x5064624, 0x506472c, 0x282455d74dfcc434)` |
| deferred toast | `(0x5310c08, 0x5310c8c, 0x75047b5c09866e69)` |
| upload errors (Display) | `(0xc60aef8, 0xc60b98c, 0xfc2bf966d93cd5ee)` |
| 4000-unit check | `(0xc62f274, 0xc62f290, 0xbcea0749bb113125)` |
| drop message | `(0x4fffca0, 0x4fffd9c, 0xc917884d53b27819)` |
| Vec<String> drop | `(0xc18cb74, 0xc18cbc0, 0xc871e7c8feceaf00)` |
| alloc / free | `(0x5cac3ec, 0x5cac458, 0x6cfa2e52ed6002a1)` / `(0x5cac458, 0x5cac4a4, 0x0f59bf328bdffe71)` |
| store / client | `(0x5299ecc, 0x5299f58, 0x4212d5676b76a9b2)` / `(0x89a461c, 0x89a4624, 0x71e0d9b63650a972)` |
| sticker task | `(0x549c68c, 0x549e698, 0x69a1f968ae297f0a)` |
| row builder | `(0xb76b358, 0xb76bcbc, 0xd842565332c850ed)` |
| sticker check | `(0xac8fb2c, 0xac8fe8c, 0xa03cf6787c216d7b)` |
| ids → Strings (thunk / body) | `(0x7c1ffdc, 0x7c1ffe0, 0x5ee7a10fd2e91e18)` / `(0xd72fe34, 0xd72fed8, 0xc49c467d0f455760)` |
| outbox add | `(0xb162a78, 0xb162fc8, 0x8a067c4ddcc8ab4d)` |
| request → JSON (outer / inner) | `(0xb15cbbc, 0xb15d240, 0x43508e54904e523c)` / `(0xc3cfcf0, 0xc3cfee0, 0x2e5bf5c00e5fae79)` |
| OutboxEntry build (thunk / body) | `(0x7c208dc, 0x7c208e0, 0x5adc5cc223914fa2)` / `(0xd7b7f10, 0xd7b8194, 0x89264889a67c43e0)` |
| outbox take entry | `(0x4f93994, 0x4f93c34, 0xc4aac6a37d8c11e8)` |
| OutboxEntry serializer | `(0xbed79e8, 0xbed7d78, 0xa86eb5ed26081ceb)` |
| outbox helper (`+0xb16ad84`) | `(0xb16ad84, 0xb16af8c, 0xff9356843c93fb8b)` |
| send tail | `(0xb1cb2c0, 0xb1cb468, 0x9fb4e2662afb80ef)` |
| retry task / explicit_retry | `(0x5102180, 0x5103994, 0x9ad43614223153b5)` / `(0x6b890ec, 0x6b89374, 0xdaf0bb157f2d4773)` |
| outbox retry prep | `(0xb165680, 0xb165ea8, 0x681b97cb595bdfd8)` |
| entry lookup | `(0xd7bb9e0, 0xd7bba64, 0x6fd94e3b0afad4fa)` |
| attachments count / event-source byte | `(0xb6e6568, 0xb6e65ac, 0x7b743fdea0ed1841)` / `(0xb6e65ac, 0xb6e65fc, 0x56bc69296c2f1508)` |
| Nitro feature check | `(0xd239340, 0xd2394b4, 0x474327f16d81e8bc)` |
| perk lists | `(0xdb86524, 0xdb866b0, 0x54958740f3ab7a44)` |

## lldb checks for the integrator (ids and lengths only, never text)
Addresses use the `br set -s Discord -a 0x1…` form (Discord's own image, slide applied).
1. **The add** (with Vinny's call in place): `br set -s Discord -a 0x10521b81c`.
   - At the stop: `memory read -fx -c2 $x0` → {non-zero, channel id}, and the channel id equals the hook's x1.
   - `memory read -fx -c3 $x1` → name {cap, ptr, len}: len = length of "{id}.gif".
   - `memory read -fx -c3 $x2` → bytes {cap, ptr, len}: len = the GIF's size.
   - `finish`, then `register read w0` → 1.
2. **The ops-uploads answer:** `br set -s Discord -a 0x10653a790`. Note `$x8`, `finish`, then `memory read -fx -c1 <x8>` → 0 = accepted. Anything else = Discord's toast should appear.
3. **The tray holds it:** `br set -s Discord -a 0x10ad726c8`. Note `$x8`, `finish`, then `memory read -fx -c3 <x8>` → the third word = the number of waiting uploads for that channel (≥ 1 after the add). It is hit on every classification, so enable it just before Enter.
4. **The message at the hook:** `br set -s Discord -a 0x105202de0`, then `memory read -fx -c1 $x4` → the tag (0xc text, 0xffffffffffffffff files). Lengths: 0xc → `memory read -fx -c1 $x4+0x18`; -1 → `memory read -fx -c1 $x4+0x38`. Do it once with a sticker and **no text**, to learn that case's tag.
5. **(a) took the files route:** `br set -s Discord -a 0x105203008` (k 5 branch in the original) must hit after Vinny's rewrite. Then `br set -s Discord -a 0x10518e824` → `register read w5 w6` (w5 = 1 chat_input).
6. **No sticker in the batch:** `br set -s Discord -a 0x105064624` and continue to its caller 0x10518e928. `finish` and check the returned Option is None (layout per [[Research/FakeNitro Stickers Send]]).
7. **(b) kept the box:** nothing of 4–6 runs. The box still shows the text and the tray shows the GIF; Enter then hits 0x105203008.
8. **Retry (B's link path):**
   - `br set -s Discord -a 0x10549d2d0` → `memory read -fx -c3 $x1+0x128` → sticker ids {cap, ptr, len}: len 0 after Vinny's edit.
   - Then fail a send (offline) and press Retry: `br set -s Discord -a 0x106b890ec` must hit, and **`br set -s Discord -a 0x10c3cfcf0` must not** during the retry.
   - `br set -s Discord -a 0x10b6e6568` + `finish` → `register read x0` = the attachments count in the stored body.
9. **sticker_uses:** at 0x10549d570 (before the store to future+0x14f8), `memory read -fx -c3 $sp+0x1b70` → {cap, ptr, len}: len 1 for one sticker. Whether the sticker then shows under "recently used" in the picker is the open question.
10. **Premium:** `memory read -fx -c2 <cache>+0x3394` → `01 0t` (t = 2 for the owner's Nitro). `memory read -fx -c1 <cache>+0xb2ed` → 0xff (no staff override).

## Open
- The upload count and size limits sit behind the ops-uploads vtable (`+0x653a790` slot +0x28); the value 10 is [G]. lldb: add 11 files and read the error from step 2.
- The `sticker_uses` consumer (Q2) is [G]: probably "recently used" stickers.
- The parse of READY's `premium_type` into +0x3395 is not pinned (Q3); the encoding is [V] without it.
- Whether a GIF item gets a thumbnail in the tray is [G]; check on screen.

## Checked live (integrator, 2026-12-18, [[Log/2026-12-18]]) [L]
Vinny's `sticker_file.rs` + `send_hook.rs` on stable 2.0.101652, alt account (no Nitro), research switch `VINNY_RESEARCH_STICKER_APNG` (a server PNG sticker counted as animated; the GIF made from a real APNG pack sticker fetched from `media.discordapp.net`).
- **`+0x521b81c` works as read:** name and bytes from `+0x5cac3ec`, moved in; returns 1; the GIF shows in the upload tray at once **with an image thumbnail**, named `{id}.gif`, with Discord's own eye/pencil/bin buttons. No lock of Vinny's held at the call; no freeze.
- **Design (b)** (pid 32859, hold switch): add, `+0x5064444` remove, `+0x4fffca0` drop: the box keeps its text, the tray the GIF, the sticker is gone; the next Enter sends text + GIF as one message.
- **Design (a)** (pid 32949, the default): for tag 0xc the message is rewritten in place to the -1 layout (list freed with `+0xc18cb74`, words +0x8..+0x28 zeroed, String to +0x28, flag to +0x40) and the original called: **one Enter sends text + GIF as one message**, and with no text the GIF alone. So a sticker-only Enter is **tag 0xc with an empty String** (also seen in the send hook's log: "kept the text (0 to 0 characters)").
- The web client (Electron, same account) shows both messages as GIF attachments.
- Still [G]: the upload count limit (10), what reads `sticker_uses`; not tried: the "too many uploads" refusal.
