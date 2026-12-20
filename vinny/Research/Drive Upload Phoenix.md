# Drive upload: Discord's side in Phoenix

Agent "drive-upload", 2026-12-20. Build **stable 2.0.101652** only (the frozen copy in `reference/stable-2.0.101652`). Offsets are from vmaddr 0x100000000. Static reading only: no Discord launch and no lldb, so nothing here is [L]. Tags: **[V]** read in the code, **[G]** guess. Feature: [[Research/FakeNitro Drive Upload]]. Builds on [[Research/FakeNitro Stickers Upload]] (the add chain), [[Research/FakeNitro Hold On]] (Vinny's dialog and the resend) and [[Research/Message Send]].

**Correction to [[Research/FakeNitro Stickers Upload]]:** `+0x5310c08` is not a toast. It defers an update of the window's Workspace, and that opens a **modal** (below). The "too large" case is a modal, never a toast [V].

## In short

- Discord checks the size in the upload validator **`+0xc6301a4`**, inside the ops-uploads add `+0xa4c164c`. **One file over the limit refuses the whole batch.** Nothing is added [V]. The add skips the size check in some cases (three flags, below); what they mean is [G].
- The refusal reaches the screen through **`+0x5f41dcc` (workspace `modal.rs:547`)**. It opens one of **two different popups** [V]:
  - **most accounts:** Discord's **Nitro upsell modal**. Title "Uh oh, this file exceeds the size limit.", body "The max file size is {maxSize}. Upgrade to Discord Nitro to upload files up to {premiumMaxSize}.";
  - **accounts whose tier byte is 3** (Nitro; the tier map is now [V], § 5 — but a paid account never reaches this add-time refusal, since its add skips the check): a plain alert with id `upload-error`. Title "Your files are too powerful", body "Max file size is {maxSize} please.", and one button "Got It".
- All three ways in (the + button's file picker, drag and drop, paste) pass **`+0x521bae8`** while the files are still there. Path items reach it after their size has been read [V].
- **Correction (2026-12-20, after the live check): that is only where FREE accounts are refused.** For any paid tier (Basic, Classic, Nitro) the add skips the per-file check for every file, pasted ones too, and the refusal comes **at Enter**, through another chain that never passes `+0x521bae8`, `+0x5f41dcc`, `+0x5f462b0` or `+0x5e49ff0` (matches what was seen live). See § 5.
- **Recommendation: (b).** Vinny catches the refusal and shows its own copy of the popup, the way the Hold On dialog works. It uses Discord's texts plus the extra button. Two hooks:
  - wrap `+0x521bae8` to copy the refused files;
  - wrap `+0x5f41dcc` to show Vinny's dialog in place of Discord's.
- **Which window to draw in.** Neither hook gets a window, and `question::ask` needs one. But the window's root view **is the Workspace**: the root draw's caller `+0x5b13374` checks Workspace's TypeId, the same constants as `+0x5455588` [V]. So `[cx+8]` in `+0x5f41dcc` is the root id that `question.rs`'s ROOTS already maps to a window [V static, needs a live check].

## 1. Where Discord decides, and what it shows

### The decision [V]

`+0xc6301a4(?, files already waiting x1, &items x2 (stride 0x3b0), count x3, per-file limit x4, total limit x5, w6, w7 skip-size; x8 out 0x10)`. The checks run in this order:

1. Any item with size 0 → tag 4 ("File cannot be empty").
2. Unless w7: any item size > x4 → **tag 0**. Out byte1 = w6, byte2 = 0, out+8 = **x4 (the limit, not the file's size)**.
3. Sum of sizes > x5 → tag 2, out+8 = x5 ("Total message size must be less than {maxSize}").
4. Waiting + new > 10 → tag 3, out+8 = 10 ("Too many uploads!").
5. Otherwise 0xff (fine).

It is called from **`+0xa4c164c`** (ops-uploads add). On an error it writes `{1, error 3 words}` to the caller's out and returns without staging anything [V].

**When the size isn't checked** [V for the code, G for the meaning]. `+0xa4c164c` gets its last argument (x5) as 0 from slot +0x28. Then:
- `+0xafe2498(client)` reads a byte of the uploads store (`[client]+0x7eb8+0x251`). If it is set, only the count is checked.
- Otherwise:
  - the per-file limit comes from `+0xafa9520(client, channel)` (`ops/premium.rs:125`);
  - the total limit comes from `+0xafa9830` (`premium.rs:132`);
  - `+0xa4bda08` (`uploads.rs:938`) gives a mode; mode 2 = count only;
  - `+0xafe2a38` (`ops/uploads/native_size.rs:75`) is the validator's w7, which skips the size check.
- The strings `uploadSumTooLarge` and `showUploadFileSizeExceededError` near `0xa4c1ccc` go through `+0xdc6a5c4` / `+0xac5f42c`, the same pair as the `getMaxFileSizeForPremiumType` lookup. So they are looked-up flags; where their result goes was not read [G].
- Accounts with these flags set never see the refusal, so they never see the Drive button. That is the right outcome.

How it is reached: the module vtable at `0x18de6450` (drop 0, size 0, align 1) has slot +0x28 = `+0xa4e4e20`, which calls `+0xa4c164c`. `+0x653a790(client, kind, channel, &items; x8)` calls that slot [V].

### Who turns the error into a popup [V]

`+0x521bae8(pane, channel, &items, &vec2, cx) -> bool`:
- calls `+0x653a790`;
- on an error it takes the anchor `+0x4d3b3f8(pane+0x2288)` (a cloned `WeakEntity<Workspace>`) and calls `+0x5310c08(app, &{error, anchor})`.

From there the chain runs like this:
1. `+0x5310c08` boxes 0x38 bytes and calls `+0x9fd7028(app, box, vtable 0x18a1b7f0)`. That is gpui's defer.
2. The deferred closure is `+0x54a453c`. It upgrades the anchor ("entity released" if it is gone). Then it runs UPDATE `+0xa0e9fdc` on the `discord_desktop_workspace::workspace::Workspace` entity, with closure vtable `0x18a26d28`.
3. The update's call is `+0x5455588`. It takes the error out of the closure (tag byte 0xff means already taken) and calls **`+0x5f41dcc(&mut Workspace, &error, cx)`**.

`+0x5f41dcc`:
- **Tag 0 (too large) and `+0xc60aee0(&error, tier)` true** (true when tier ≠ 3 and tag = 0): it calls **`+0x5f462b0(workspace, &{2, max(limit, 20 MiB), 500 MiB or 1 GiB}, 0, ?, cx)`**.
  - Kind 2 is the file-upload upsell.
  - The tier byte comes from `+0xd2394b4(user+0x10)` [V]; what each value means is [G].
  - 1 GiB instead of 500 MiB is picked by the `getMaxFileSizeForPremiumType` experiment (`+0xafaa274`).
  - `+0x5f462b0` takes a function pointer from the app's registered "workspace host" (`+0x5e4c534`: `[host+0xf0]`) and jumps to it. If no host is registered, nothing shows.
  - The texts by kind: title `+0x87cb534` (kind 2 → table index 0 → "Uh oh, this file exceeds the size limit.", `UPLOAD_AREA_TOO_LARGE_TITLE_V2`) [V]; body `+0x87caf94` (`UPLOAD_AREA_PREMIUM_UPSELL_BODY_V4`) [V for the string, G for kind 2 → it].
  - Which modal draws them is [G]. Three functions call the title function: `+0x16a9358` (`premium/nav/premium_upsell_modal.rs`, 2948 bytes), `+0x879e1b0` and `+0x284d10c`. There is also a second `features_ui/premium_upsell_modal.rs`.
  - **Its buttons and how it closes are not read** [G: a "Get Nitro" button and a close ✕, as on Electron]. Check them on screen.
- **Otherwise** (any other error, or tier 3): `+0x8790870` → `+0xc60aef8` (the errors' Display) gives (title, body). Then it calls `+0x5e49ff0(workspace, "upload-error", 12, &title, &body, &GOT_IT, cx)`.
  - The last argument `0x18abcae0` is the intl key {"GOT_IT", "Got It"}. **The alert takes exactly one button.**
  - `+0x5e49ff0` also hands off to a registered host function (`+0x5f42974`), so the alert's look is built elsewhere.
  - Tag 0 texts: `UPLOAD_AREA_TOO_LARGE_TITLE` "Your files are too powerful" and `UPLOAD_AREA_TOO_LARGE_HELP` "Max file size is {maxSize} please." (or `…_PREMIUM_TIER_0_BETA` "Max file size is {maxSize} (Beta)." when error byte2 is set; the validator always writes 0 there). `{maxSize}` is made by `+0xc62ec6c(bytes; x8 String)`.
- `+0x5f41dcc` has seven other callers (`0x26b05b8`, `0x32f71a0`, `0x333a468`, `0x3869050`, `0x38c9d08`, `0x5ec9bd8`, `0x5f09cec`) [V]. Probably other upload screens [G]. Vinny must let them through untouched.
- `+0x5310c08` has other callers too. One sits inside the files+text send (`0x5205494`, after "upload text" `+0xb211868`, the message.txt route). A refusal from there reaches `+0x5f41dcc` without a fresh copy from `+0x521bae8`, so it shows Discord's popup and no Drive button. Whether that path can ever give tag 0 is [G].

**Closing.** Both popups are Discord's workspace modals; Vinny never sees their close. Nothing else happens after a close: the refused files are already freed, and the box keeps its text, reply and other waiting files [V for the free and that nothing touches the box; G for how each modal closes].

### The three ways in [V]

| Route | Entry | Then |
|---|---|---|
| + button → file picker | the chat pane's task `+0x5279378` (`pane_staging.rs:578/584`, vtable `0x189f6c48`), then the ChatPaneView update closure `+0x50ac84c`. A second task, `+0x52702b4` (vtable `0x189f6bf8`, `announcement_composer.rs:632`), uses the same closure [G: the announcement composer's picker] | `+0x521d504(pane, &Vec<PathBuf>, "file_picker", 11, cx)` → paths to items `+0x708a8fc` → gate `+0x521cf60` → `+0x521b7a0` → staging `+0x5061980` |
| drag and drop | `+0x52acf84` (in a function table at `0x18a024b8`; `+0x52aceac` at `0x18a024a8` is a path add with no source) → `+0x521bd40` (`pane_staging.rs:483/489`, source "drag_drop") | `+0x708a8fc`, its own background check `+0x5f660c8`, then `+0x521b7a0` → staging |
| paste | `+0x522a090` | images in memory `+0x521b81c` (source "clipboard"); file paths `+0x521d504(…, "clipboard", 9, …)` |

- **Staging `+0x5061980`.** An item with size 0 or a path needs the "upload-size-read" step. Staging spawns the task whose poll is `+0x526d514`. That task loads closure vtable `0x189f6ba8` → `+0x50ac53c`, which calls **`+0x50615a8`** → **`+0x521bae8`**.
  - Items that are ready (pasted images) call `+0x50615a8` at once.
  - The conversion route (heic/jxr) ends in `+0x50ac3f0` → `+0x521bae8` (task `+0x526ce7c`, vtable `0x189f6b80`).
  - So every route meets **`+0x521bae8`** before the validator [V].
- Path items reach the validator with their size read; a size of 0 would fail as "empty" instead [V].
- `+0x708a8fc` can also fail (a path it can't use). `+0x521d504` and `+0x521bd40` then defer their own error through `+0x5310c08`, before any size check. That is not the "too large" case.
- The ops-uploads add `+0x653a790` has three more callers. None of them goes through `+0x521bae8`, so they get no Drive offer:
  - share sheet staging `+0x51d9384` ("share: staging the shared files");
  - `+0x524b444` (`chat/uploads/staging.rs:183`; it never calls `+0x5310c08`);
  - a thunk `+0x4fac1b4`, called from `+0x26c2028` [G what it is].
- `+0x5223068` → gate `+0x521cf60` is the long-text-to-`message.txt` route (it builds the item with `+0x708a08c`), not a file route [V].

## 2. Where the refused file's path and size are [V]

At the start of `+0x521bae8`, `x2` is `&Vec<item>` = {cap, ptr +0x8, len +0x10}. Each element is 0x3c0 bytes:
- +0x1e8: the name, a String (cap, ptr, len);
- +0x200: the content type, `Option<String>` (cap −1 = None);
- +0x388: the size in bytes;
- +0x390/+0x398: the source, `Option<&str>` ("file_picker", "drag_drop", "clipboard", or 0);
- +0x3b0: the data tag. **0 = bytes in memory; anything else = a file on disk.**
- +0x3b8: an `Arc`. Both kinds keep (ptr, len) at **Arc+0x18, Arc+0x20**:
  - bytes: `Arc<Vec<u8>>` = {strong, weak, cap, ptr, len};
  - path: `Arc<PathBuf>`. Discord's own reader `+0x8925bcc` is `ldr x8,[x0]; ldp x0,x1,[x8,#0x18]`.

**The items are moved into the ops-uploads call.** Copy what is needed **before** calling the original:
- the path string, or the bytes for a pasted image;
- the name, the size and the content type.

After the call they are gone. The error holds only the **limit** (+8), not which file was too large or its size. Compare the copied sizes with that limit.

The path is a real file the user picked. Vinny runs in Discord's process and can open it, then stat it again before uploading [G that no sandbox gets in the way; Phoenix isn't an App Store build].

**D15:** paths and file names often hold the user's name. Never log them. Log counts and sizes only.

## 3. Which way to add the button

**(a) Hook the popup's builder and add an element: not recommended.**
- The upsell is another crate's view (`premium_upsell_modal.rs`, a 2948-byte draw, reached through a host function pointer set at run time).
- The alert's API takes exactly one button, and its look is built behind another host pointer.
- Vinny would have to map and patch two unread builders.

**(b) Catch the refusal and show Vinny's own copy: recommended.** Vinny already draws its own dialog over the window, with Discord's buttons ([[Research/FakeNitro Hold On]], `question.rs`). One sink covers every route and both popups.

1. **Wrap `+0x521bae8`** `(pane, channel, &items, &vec2, cx) -> bool`:
   - Only while FakeNitro's Drive option is on and connected; otherwise pass through.
   - Before calling the original, copy each item: path or bytes, name, size, content type, source. Also keep the pane's entity (`cx+8..+0x28`, as `question::Waiting` does) and the channel.
   - Call the original. If it returns 0, keep the copy as "refused just now" (with a time); if 1, drop it.
   - Hold none of Vinny's locks across the original: the add takes Discord's cache and uploads spin locks (see the stickers note).
2. **Wrap `+0x5f41dcc`** `(workspace, &error, cx)`. Take over only if all of these hold:
   - the error's tag byte is 0;
   - a fresh "refused just now" copy exists (taken once, under ~2 s);
   - at least one copied size is greater than the error's limit (`[error+8]`);
   - Drive is connected.

   Then don't call the original, and open Vinny's dialog. In every other case, call the original. Skipping is safe: the error is plain data (tag, two bytes, a u64), and the caller `+0x5455588` frees nothing of it [V]. The other seven callers have no copy waiting, so they pass through.
   - Matching order: gpui's defer queue runs in order [G, standard gpui], and the size check above makes a mismatch harmless.
3. **The dialog's texts.** Use what Discord would have shown:
   - the upsell's title and body when `+0xc60aee0(&error, tier)` is true;
   - otherwise the alert's.
   - `{maxSize}` from `+0xc62ec6c(limit)`. `{premiumMaxSize}` = 500 MiB or 1 GiB, as `+0x5f41dcc` picks it.
   - Read the texts through Discord's intl so they follow the user's language (the stickers and Hold On work already uses Discord's own strings).

   Buttons, using Discord's own button builders from `ui.rs`:
   - Discord's dismiss: "Got It" (`GOT_IT`) for the alert. For the upsell, its buttons as seen on screen.
   - **"Upload and Send from Drive"**.
   - **Cost, said plainly:** for most accounts this replaces Discord's upsell look (art, Nitro button) with Vinny's card. Copying the upsell 1:1 means reading `+0x16a9358`; not done here.
4. **Several files, some small.** Discord refused all of them. After "Upload and Send from Drive":
   - the files over the limit go to Drive;
   - the rest can be put back through Discord's own add: `+0x521d504(pane, &Vec<PathBuf>, src, len, cx)` for paths, `+0x521b81c` for bytes. That must run inside a pane update, as Hold On's resend does [V for the functions, G for the flow].

### Guards `(start, end, FNV)` [V]

| What | Guard |
|---|---|
| pane add + error (wrap) | `(0x521bae8, 0x521bd40, 0xc9a4efb9c8b4ccf4)` |
| show upload error (wrap) | `(0x5f41dcc, 0x5f41f14, 0xb290136ca599d086)` |
| upsell or not | `(0xc60aee0, 0xc60aef8, 0x54a2a596d3cb556b)` |
| tier byte | `(0xd2394b4, 0xd23955c, 0x13e4e1659df987b7)` |
| 500 MiB / 1 GiB experiment | `(0xafaa274, 0xafaa2c4, 0xd14ac2a7962507e3)` |
| upsell open (host jump) | `(0x5f462b0, 0x5f4637c, 0xae3a2129f6a1a64b)` |
| upsell host lookup | `(0x5e4c534, 0x5e4c5f4, 0x774bbeaf6da9b4d9)` |
| upsell title / body by kind | `(0x87cb534, 0x87cb7d4, 0xbdf9755c23ad2db9)` / `(0x87caf94, 0x87cb534, 0x16954f7ba099770b)` |
| upsell draw | `(0x16a9358, 0x16a9edc, 0xd6881e753a56df1d)` |
| alert open | `(0x5e49ff0, 0x5e4a15c, 0x452fecf432af3f32)` |
| alert host lookup | `(0x5f42974, 0x5f42a34, 0x39a883217c6a19d7)` |
| error → (title, body) | `(0x8790870, 0x8790880, 0xb4cbd2f526e32a31)`, `(0xc60aef8, 0xc60b98c, 0xfc2bf966d93cd5ee)` |
| bytes → "10 MB" | `(0xc62ec6c, 0xc62ef78, 0x3419039e76e6fb8b)` |
| defer error | `(0x5310c08, 0x5310c8c, 0x75047b5c09866e69)` |
| deferred closure / workspace call | `(0x54a453c, 0x54a4698, 0x6661c7d394a5e03d)` / `(0x5455588, 0x54556b4, 0x80d2f48af7346e47)` |
| validator | `(0xc6301a4, 0xc630270, 0xc0615425640c64f2)` |
| ops-uploads add / slot +0x28 / wrapper | `(0xa4c164c, 0xa4c1f50, 0x058910f84a2fcc63)` / `(0xa4e4e20, 0xa4e4e68, 0x8bee9776b4450490)` / `(0x653a790, 0x653a820, 0x4c54c295f6883a27)` |
| staging / ready / inner add | `(0x5061980, 0x5061bc8, 0xc21e640fd51ccad9)` / `(0x50615a8, 0x5061980, 0xc88f80b36b0af0c4)` / `(0x521b7a0, 0x521b81c, 0x3ac27b91b47e510a)` |
| size-read continuation / conversion continuation | `(0x50ac53c, 0x50ac68c, 0xe3cab4f98b0bbc3c)` / `(0x50ac3f0, 0x50ac53c, 0x92f30629c2999bea)` |
| picker closure / path add / drop / drop entry / paste | `(0x50ac84c, 0x50ac98c, 0xa2bdcadfe3a35785)` / `(0x521d504, 0x521d62c, 0xfd547910249142a3)` / `(0x521bd40, 0x521c218, 0xa926404cb58a4591)` / `(0x52acf84, 0x52acfc0, 0xd76eb9bcaf7b5f23)` / `(0x522a090, 0x522b450, 0x78f7d3340a09e9b3)` |
| paths → items | `(0x708a8fc, 0x708ab68, 0xc16129215b0c6afe)` |
| path of an item | `(0x8925bcc, 0x8925bd8, 0x7fc8001feb5a88df)` |
| add pasted image (re-add) | `(0x521b81c, 0x521b9cc, 0x5896d77760de39ab)` |
| root draw's caller (root is the Workspace) | `(0x5b13374, 0x5b134b4, 0xdc233e07b7476700)` |
| chat pane's file picker task | `(0x5279378, 0x5279b08, 0x3ef22920391fd6dd)` |
| size-check skips: store byte / native size / per-file limit / mode | `(0xafe2498, 0xafe2548, 0x1a07eb4671bcbeeb)` / `(0xafe2a38, 0xafe2c00, 0x69212ae707adb2ff)` / `(0xafa9520, 0xafa96c8, 0x4be3baea972e6907)` / `(0xa4bda08, 0xa4bda80, 0xc9e793ef743d1d56)` |

## 4. Keeping the message and making the send carry the link

- **The box is safe.** A refusal touches nothing in the box: text, reply, sticker and other waiting files stay [V: `+0x521bae8`'s error path only frees the items and defers the popup]. Closing Vinny's dialog leaves the user where they were.
- **The pending Drive file has no place in Discord's tray**, because Discord refused it. The owner's design says the user can still remove the file. So Vinny must show it itself, for example as a chip above the box with a remove ✕ (`composer.rs` / `ui.rs`). Not designed yet [G].
- **The send hook can carry the link.** `+0x5202de0` (`send_hook.rs`) already rewrites text (`Verdict::Replace`) and runs Discord's "too long" check `+0x5222fc0` on changed text. A link that pushes the text past 2000 or 4000 is refused there, with Discord's notice and the box kept [V per [[Research/Message Send]]].
  - **Correction (2026-12-20):** an empty Enter does **not** reach the send hook [V]: Discord's submit `+0x52038dc` stops at "nothing to send" (tag 3, `cbz x9` at `+0x5203dc4` → `+0x5203f28`). An empty box with a Drive file waiting is therefore caught by wrapping the submit (§ Built).
- **Holding until the upload is done.** All the parts exist:
  1. At Enter, the upload is not done: **Drop** (nothing sent; the box keeps everything [L]). Keep a `question::Waiting` (pane, its entity, channel) and the hook's `window` (x5).
  2. When the upload finishes (Vinny's thread), hop to the main queue with `dispatch_async_f(_dispatch_main_q)`, as `window_refresh.rs` and `deleted_media.rs` do.
  3. There, do what Hold On's "Send Anyway" does: READ `+0xa0d0398` (the pane must still exist and still be in that channel), then UPDATE `+0xa0e9fdc` + SUBMIT `+0x52038dc(pane, 1, window, cx)`.
  4. The hook sees the message again and adds the link.
  - Limits (same as Hold On difference 7):
    - SUBMIT sends what the box holds **then**. If the user typed more meanwhile, that goes too.
    - If the user left the channel, READ's check fails and nothing is sent. The Drive design wants the message to still go. That needs its own decision: keep it waiting until they come back, or send it another way [G].
  - Before SUBMIT, also check that the window saved at Enter still exists: look for it in the App's window slots (`App+0x108`, as `window_refresh.rs` does). READ checks only the pane.
  - Enter pressed again while waiting: the hook just holds again.
  - Show something while it waits (the box still has the text). Not designed yet.

## Open

1. **The window for the dialog.** `+0x5f41dcc` gets the Workspace, not a window. The window's root view is the Workspace [V: `+0x5b13374`, the root draw's caller, compares the root's TypeId with Workspace's `0x4ae0e8f979a64bb4` / `0xeaf9cb88df5d46f9`, as `+0x5455588` does].
   - So look up `[cx+8]` (the Workspace's entity id) in `question.rs`'s ROOTS to get the window [V static].
   - Check live: that the ids match, and that `ask()` called inside the Workspace's update (its `notify` of the root, which is the entity being updated) neither panics nor deadlocks. If it does, defer the `ask()` to the main queue.
2. The upsell modal's buttons and how it closes: not read [G]. Look on screen once (any account without Nitro, a file over 10 MB, in #test-channel).
3. ~~Tier byte values~~ settled [V] in § 5: 0 free, 1 Basic, 2 Classic, 3 Nitro.
4. The live checks, all from Vinny's side, in the test places only:
   - pick, drop and paste a file over the limit; check that `+0x521bae8` returns 0 and that `+0x5f41dcc` follows with tag 0;
   - read `[x2+8]` items at the `+0x521bae8` entry (size and tag only, never the path, per D15).

## 5. Refused at Enter: paid accounts (agent, 2026-12-20, second pass)

Live (main session): a 520 MiB and a 1.1 GiB file picked in a DM were both **added**; at the add the validator got the 1 GiB limit with **skip-size = 1** from `+0xafe2a38`. Enter with the 1.1 GiB file showed an alert, "Your files are too powerful" / "Max file size is 1.00 GB, please.", one button "Okay" and a ✕; the text and the file stayed. `+0x5f41dcc`, `+0x5e49ff0`, `+0x5f462b0`, `+0xc60aef8`, `+0x8790870` and `+0x521bae8` were reported not hit at the send. (The per-frame `+0xc62ec6c` from `0x9ee8138` is the message row's attachment sizes, `0x9ee910c`: unrelated.)

**Task 2 answer, in one line:** free accounts are refused at the add (upsell, § 1–4); every paid tier (Basic, Classic, Nitro) skips the add's per-file check because `+0xafe2a38` returns tier ≠ 0, and is refused at Enter (this section).

### Who skips the add's check [V]
- `+0xafe2a38` (native_size.rs:75) reads the current user (store lock at client+0x798), its tier `+0xd2394b4(user+0x10)` (an override byte at +0xb2ed when not 0xff), and returns **tier ≠ 0**.
- The tier map, table `0x01030200`: premium_type 0 → 0, 1 (Classic) → 2, 2 (Nitro) → 3, 3 (Basic) → 1.
- So **any paid tier** skips the add's per-file check. The call at `0xa4c19b8` takes only the client: it applies to the whole batch, whatever the source (picker, drop, paste). **Free accounts keep the add-time route** (§ 1–4, the upsell).

### The send-time chain [V statically]
1. Enter → files+text `+0x520530c` (drag/drop also calls the next one) → **`+0x518e824`** (pane_upload.rs:292): takes the files' list, empties the box, spawns the send task.
2. The task's check: ops-uploads vtable `0x18de6450` slot 0x80 = `+0xa4e4a3c`. It reads the tray (`+0xad726c8`), maps entries to 0x3b0 items, and if the store flag `+0xafe2498` is set runs the native check **`+0xafe2830`** (sizes `0xb2fe8fc`, check `0xc630158(sizes, n, per-file, total, tier≠0)`; on error code 40005 and `+0xafe200c` (native_size.rs:186) builds {tag 0, byte1 = Classic, byte2 = experiment, limit} or {tag 2, total}); else `+0xa4be388`.
3. The answer comes back through the pane's update closures `+0x50b0988` / `+0x50b0b98` into **`+0x518ec2c(pane, channel, &answer, _, _, cx)`**. Answer tag 1 = refused: the error (0x18 bytes) at +8 (tag byte at +8, limit at +0x10), the text to put back at +0x20. Tag 0 drops, 2/3 put the text back, 4 and ≥5 other pane calls (no alert).
4. Tag 1: the text goes back (`+0x5205014`), then the error is deferred with only the app: **`+0x5311ca0(app, &error)`** (vtable `0x18a1bbf0`) → `+0x54a772c` → an update of the Workspace with closure vtable `0x18a27480` → **`+0x5459edc(env, &mut Workspace, vtable, app)`** (env's first word → the error; its tag byte is set to 0xff once taken).
5. `+0x5459edc` builds cx = {app, downgrade(workspace)}, the texts through **`+0x8790870` → `+0xc60aef8`** (the only code user of `UPLOAD_AREA_TOO_LARGE_TITLE`, checked by string, adrp, data ref and xxh64 `0x58e1033572a5d1fe`), and calls **`+0x539b148(&mut Workspace, &title, &body, cx)`**: the plain alert (host `+0x5f42974`, slot +0x48, "Okay"). It owns both Strings; with no host it frees them (`0xc18d1dc`).
- **Conflict with the live report:** statically the title can come only from `+0xc60aef8`, so "`+0x8790870` / `+0xc60aef8` not hit" is suspect (a watcher not attached?). Re-check with the breakpoints below.
- `+0x539b148`'s other caller, `0x26b0db4`, is a generic Workspace update reached from `0x26e7758` (one of `+0x8790870`'s callers), inside the forum post composer (`0x26e66f8`, FORUM_POST_CREATED): not a chat send [V]. In a chat, the alert's only way is through `+0x5459edc`.
- `+0x5311ca0`'s only other caller is `0x50b6bb0` (pane_message_actions.rs:125); the wraps act only on a refusal noted ≤2 s before, so that route is Discord's.

### Discord's tray [V]
- **Read:** `+0xad726c8(&client, channel)` → Vec of 0x410-byte entries through x8 ({cap, ptr, len}; `stp xzr` when empty), cloned under the store's spin lock (client+0x7eb8, map client+0x7f58, key (channel, 0)) from 0x470-byte entries by `+0xb2f7e20`/`+0xb9d2414`. Dropped with `+0x4fd6510(&vec)`. `&client` = `+0x89a461c(+0x5299ecc(&cx))`, as the pane does.
- **Entry:** name String +0x1e8, size +0x388, data tag +0x3b0 (0 = bytes, 1 = path), Arc +0x3b8 [V: the clone]; Arc's data at +0x18/+0x20 [G: as the add's items]; **id +0x3f8** [V: the store's remove compares it, `0xa4dd97c`].
- **Remove (the tile's ✕):** `+0x521ccb8(pane, id, cx)` (pane_tray.rs:227 and two `cx.listener` closures `0x50ce044`/`0x5119da4`): `+0xad72a70(&client, [pane+8], id)` (uploads.rs:2842, slot 0x68 → `0xa4a8ce4` → store remove `0xa4dd924`), then the pane's own tray state (+0x418, +0x4a8) and a notify.

### What Vinny does (built)
- **Wrap `+0x518ec2c`:** FakeNitro on + Drive connected, answer tag 1, error tag 0 → reads the tray with Discord's read (names, sizes, paths or "bytes still in the tray", ids; a path only if the file still has that size) and notes it with the limit for 2 s. Then Discord's own runs.
- **Wrap `+0x5459edc`:** for an error with tag 0 and the noted limit (fresh, same app) it marks the one call (thread-local); Discord's own runs.
- **Wrap `+0x539b148`:** only inside that marked call: `take_over(0, limit, files)`, the window from `[cx+8]` (ROOTS, as § 3), no other popup open → takes the title and body (frees them with `FREE`) and shows Vinny's card: Discord's texts, "Okay" (English) and "Upload and Send from Drive". Anything else: Discord's alert, untouched.
- **The press:** in one update of the pane (`with_pane`): reads the tray again (with the bytes of pasted files over the limit), removes each file over the limit with `+0x521ccb8`, reads the tray again and keeps only what really went. Files under the limit stay in the tray. Then the uploads start, the queue marks the message to go when done (`send_when_done`: with its text, or the links alone on an empty box), and the card closes after Google's first good answer (≤5 s). When the uploads are done the watcher's Resend runs Discord's submit in that pane; the send hook adds the links; the tray now holds only files under the limit, so Discord sends.
- If the tray changed meanwhile, or nothing could be removed, nothing is uploaded and the card says so.
- **Known limits:** once pressed, the big file is off Discord's tray: if its upload fails or the chip's ✕ stops it, the file is gone from the tray and must be added again by hand (the text stays). "Okay" is English, not Discord's localized label. Nothing of § 5 has run in Discord yet.
- Guards: 3 wrapped `(0x518ec2c, 0x518eec0, 0x06cf1937d89fd453)`, `(0x5459edc, 0x545a034, 0x3238aea2f08911f3)`, `(0x539b148, 0x539b24c, 0x4bef998dd19777ac)`; 5 called `(0xad726c8, 0xad72884, 0x482e6af556660ad9)`, `(0x4fd6510, 0x4fd654c, 0x1dc97510adfa2219)`, `(0x5299ecc, 0x5299f58, 0x4212d5676b76a9b2)`, `(0x89a461c, 0x89a4624, 0x71e0d9b63650a972)`, `(0x521ccb8, 0x521cd50, 0x62bef2239356f306)`; 14 more relied-on ranges in `MEANING` (`0xad72a70`, `0xa4dd924`, `0x5311ca0`, `0x54a772c`, `0xafe2830`, `0xafe200c`, `0xafe2a38`, `0xa4e4a3c`, `0x518e824`, `0x5205014`, `0xb9d2414`, `0xb2f7e20`, `0xa4a8ce4`, `0x5f42974`). All match the frozen build; one flipped bit is refused; the decoded instructions are asserted (`--ignored` test).

### Still [G] at Enter
1. That the live alert really runs `+0x518ec2c` → `+0x5459edc` → `+0x539b148` (statically the only way to that title).
2. That `[cx+8]` of `+0x539b148`'s cx (the Workspace's downgraded handle) is the root id in ROOTS.
3. The Arc data offsets in a tray entry (+0x18/+0x20), and that a picked file's path is still there at Enter.
4. That x1 of `+0x518ec2c` is the pane's channel (the log says "is"/"ISN'T").
5. That the tray's remove and the resend's submit run cleanly from the press and the main queue.

lldb for the main session (numbers only): `+0x518ec2c` (read `[x2]`, byte `[x2+8]`, `[x2+0x10]`), `+0x5311ca0`, `+0x5459edc` (byte at `[[x0]]`), `+0x8790870`, `+0xc60aef8`, `+0x539b148` (`[x3+8]` vs ROOTS), `+0xafe2830` / `+0xa4be388` (which check ran), `+0xafe2a38` return `w0`, `+0x5190a14` (should not hit).

## Built (agent, 2026-12-20)

Code: `crates/loader/src/drive_upload.rs` (hooks, popup, chip, resend, private files), `crates/vinny/src/drive_queue.rs` (pure queue and texts, unit-tested), and changes to `send_hook.rs` (`drive_before`/`drive_after`), `question.rs` (draws the popup and chip in the root draw; `with_pane`, `window_of_root`, `entity`, `redraw`), `ui.rs` (`bottom(px)`, press routing), `window_refresh.rs` (`is_idle`), `sticker_file.rs` (`add_named`), `drive.rs` (`start_upload_named`), `native.rs` (`follow`), `lib.rs` (install after the question hook). Built and unit-tested only: **none of it has run in Discord yet.**

What it does:
- **The add `+0x521bae8` is wrapped.** With FakeNitro running and a Drive connected, each file's name, size, and path or pasted bytes is copied before Discord's add. A refused batch is kept for 2 s. Vinny's own adds (`own_add`) are skipped.
- **The popup `+0x5f41dcc` is wrapped.** It acts only on tag 0, a fresh batch with some file over the limit, and a known window (ROOTS by `[cx+8]`, else the app's only window).
  - Discord's own function still runs, so it still chooses which popup. Its sinks are wrapped for that one call:
    - the upsell `+0x5f462b0` gives Vinny its sizes;
    - the alert `+0x5e49ff0` gives Vinny Discord's localized title and body, which Vinny frees with `FREE`.
  - Vinny then shows its card with those texts, Discord's dismiss ("Close" for the upsell, "Got It" for the alert, in English) and "Upload and Send from Drive".
  - The upsell texts are Discord's English ones, with sizes from `+0xc62ec6c`. They aren't localized.
- **Pressing the button:**
  - big files go to Drive (a pasted file first goes to a 0600 file in a random 0700 folder under `drive-temp/`, deleted when its upload ends; the whole folder is emptied at start);
  - smaller files dropped with them go back into Discord's tray through its pasted-file add (once per popup);
  - "Uploading to your Google Drive…" shows until Google's first good answer, at most 5 s, and then the card closes;
  - an error before that shows in the card and keeps it open.
- **The send.**
  - Enter in that channel while uploading: the message is held (Drop; the box keeps it). An empty Enter is caught in the wrapped submit `+0x52038dc`.
  - When everything is done, Vinny runs Discord's submit again from the main queue in the same pane. It checks first that the pane is alive and shows that channel, and that its window is idle. The send hook then adds the links after the plugins.
  - With an empty box, the links are put in the box (`+0x95cae40`) and sent alone.
  - If that can't be done safely, the links wait; the chip says "not sent yet: go back to that chat and press Enter". A message never goes to another channel.
  - A failure sends nothing and shows a Vinny notice; the text stays in the box.
- **The chip** sits at the bottom right above the box. It shows the file count, the %, and whether a message waits, with a ✕ that stops the upload.
- **Off.** FakeNitro off or Drive disconnected (checked by `follow` and each hook): everything stops, the popup and chip go, the private copies are deleted, and every hook passes through.
- **Guards** (all matched; one changed bit is refused, in the `--ignored` test): the 5 wrapped ranges, `+0x95cae40`, `+0xa0d8db4`, `+0xc62ec6c`, `+0x5cac458`, and the 9 relied-on ranges in § 3.

Not done or different from the brief, plainly:
- **Nothing has run in Discord.**
- The upsell variant's card has only Close/✕ and "Upload and Send from Drive". Discord's own upsell buttons were never read (§ Open 2), so "keeps Discord's close/OK" is unverified for it. Its texts are English-only.
- After a channel switch, Vinny does not send automatically if the pane no longer shows that channel. It waits for Enter in that chat, and the chip says so.
- Files under the limit but over 64 MiB go to Drive too, rather than back to the tray.
- Small files come back as pasted bytes. Whether their name and type survive is unverified.
- A second batch added while a resend runs leaves the entry "not sent", so it needs a manual Enter.

Untested or [G], in the order to test them:
1. **[G] The resend from the main queue**: Discord's submit inside a pane update with the window idle in its slot (not leased, unlike Hold On's click). The riskiest step.
2. [G] `[cx+8]` of `+0x5f41dcc` equals the root id that ROOTS stores.
3. [G] The submit wrapper's empty-box path: putting the links in the box and submitting again.
4. [G] Item reads (`+0x1e8` name, `+0x388` size, `+0x3b0` tag, Arc `+0x18`/`+0x20`) for a picked file and a pasted file.
5. [G] Where the chip sits (`bottom 76 px`), and that it doesn't cover the box.
6. [G] Whether a held TEXT_WITH_FILES message keeps its tray files after the Drop.
7. [G] Whether the add's channel (x1) equals `[pane+8]`. The queue uses `[pane+8]`; the log line says "is" or "ISN'T".
8. [G] The size formatter call `+0xc62ec6c` (String via x8).
9. [G] Whether the add's `cx` is the pane's Context (`Waiting::of` reads `[cx+8..]`).

On-screen test list for the main session (#test-channel, test account, Drive connected):
1. **Every other plugin off, FakeNitro on with its emoji and sticker bypasses off.** Pick a file over the limit, then drag one, then paste a big image. Each time Vinny's card shows Discord's texts and its button.
   - Press the button: the card closes within 5 s.
   - Type text and press Enter while it uploads: nothing is sent. When it finishes, one message goes: the text, then the link on its own line. The chip goes.
   - Again with an empty Enter: the link goes alone.
   - Again pressing nothing: the chip says "press Enter"; Enter sends the link.
   - Switch to another channel before the upload ends (with Enter pressed first): it still goes to the first channel if its pane survives, or the chip says not sent. Nothing appears in the second channel.
   - Pick one small and one big file together: the small one comes back to the tray.
   - The chip's ✕ stops the upload; nothing is sent.
   - Cause a failure (disconnect the network mid-upload): a notice appears, nothing is sent, the text stays.
   - `drive-temp/` is empty afterwards. The log shows counts only (D15).
2. **FakeNitro off:** a big file shows Discord's own popup, unchanged; Enter sends normally; no chip.
3. **Drive disconnected** (FakeNitro on): Discord's own popup; a queued upload stops and its chip goes when you disconnect mid-upload.
3b. Compare Vinny's upsell title, body and sizes with Discord's own popup for the same file with FakeNitro off. Check the log says "by its root", not "the only one".
4. ~~Tier 3 account at the add~~: not reachable. A paid account is never refused at the add (§ 5); its refusal is at Enter, test 5.
5. **Paid account, refused at Enter (§ 5)** (FakeNitro on, Drive connected, every other plugin off), #test-channel:
   - Pick one file over the limit (e.g. 1.1 GiB) and one small file, type text, Enter: Vinny's card with "Your files are too powerful" / "Max file size is …", "Okay" and "Upload and Send from Drive" (not Discord's alert). Log: "Discord refused a send: 2 file(s) … 1 over the limit … channel is the pane's", then "in place of Discord's alert at Enter … by its root".
   - "Okay" or ✕: the card goes; text and both files stay; nothing uploads.
   - Enter again, then the button: the big tile leaves the tray, the small one stays, the text stays; the card closes within 5 s; the chip shows progress and "your message is sent when it's done". When done, one message goes by itself: the text, the link on its own line, and the small file attached.
   - Same with an empty box: the link goes alone (with the small file).
   - A pasted big image (over the limit) at Enter: same flow.
   - FakeNitro off, or Drive disconnected: Discord's own alert, unchanged; Enter with only small files sends normally.
   - Remove the big tile yourself between Enter and the button: the card says the list changed, nothing uploads.
6. End on a plain launch.
