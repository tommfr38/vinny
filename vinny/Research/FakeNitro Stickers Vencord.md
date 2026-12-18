# FakeNitro's sticker bypass: what Vencord does (byte-level spec for the Rust port)

Written 2026-12-18 by a Sonnet research agent, part of [[Log/2026-12-18]]. Owner's rule: [[Master Prompt]] (match Vencord 1:1, write every difference down). Sibling note for the emoji half: [[Research/FakeNitro Picker Vencord]]. Other notes on the same feature: `Research/FakeNitro Stickers Picker.md`, `Research/FakeNitro Stickers Send.md` (Phoenix hook points, other agents).

**Tags.** [V] = read in source or seen in a live check (file and line, or the command), [G] = guess. Discord's own web code is not open, so what a Discord function does inside is [G] unless a Vencord regex proves it.

**Sources read (2026-12-18).**
- `Vendicated/Vencord` `main` at `6955774` (2026-12-17 22:32 UTC). `src/plugins/fakeNitro/index.tsx` is blob `466758f`, **byte-identical to the scratchpad copy** the brief named (same SHA-256), so the line numbers below (`fn:NNN`) are valid for both. Also `src/utils/apng.ts`, `src/api/MessageEvents.ts`, `src/plugins/_api/messageEvents.ts`, `src/plugins/greetStickerPicker/index.tsx`, `src/utils/discord.tsx`, `packages/discord-types/{src/common/messages/Sticker.d.ts,src/stores/StickersStore.d.ts,enums/messages.ts}`, the 86 commits that touched `fakeNitro/index.tsx` (read the sticker ones as patches), issues/PRs #184, #215, #1043, #1184, #1964, #2160, #2173, #3691, #4349, #4359, #4387, #4005.
- `mattdesl/gifenc` at commit `64842fca317b112a8590f8fef2bf3825da8f6fe3` (what `pnpm-lock.yaml:221-223,1268-1270` pins; package version 1.0.3; no `patchedDependencies` entry for it, `pnpm-lock.yaml:276`). Source files `src/index.js`, `src/pnnquant2.js`, `src/palettize.js`, `src/lzwEncode.js`, `src/stream.js`, `src/rgb-packing.js`. Vencord bundles gifenc's **`dist/gifenc.esm.js`** (package `module`/`browser` field), not `src/`: I ran the same test vectors through both and every output byte is identical (section 8), so `src/` is the spec.
- Discord API docs `developers/resources/sticker.mdx` and `developers/reference.mdx` (CDN rules), plus **live probes** of `media.discordapp.net` / `cdn.discordapp.com` with public standard stickers (section 7).

## 0. The idea in six lines
1. Two Discord-side patches make the picker treat every sticker as sendable (`canUseCustomStickersEverywhere` → true, and the `"SENDABLE"` function ignores `available`). [V fn:311-319, fn:389-397]
2. When you send, the pre-send listener looks at **only the first sticker id** of the message. If you may not use it, the sticker is taken out of the send and replaced by a **link to its picture** appended to the text (PNG, GIF and Lottie stickers) [V fn:887-898] or, for **APNG** stickers, by a **GIF file Vencord builds itself** and attaches to the message (it has to be a file, a link would not animate) [V fn:846-886].
3. Standard (Discord pack) stickers are never touched: "Discord Stickers are now free". [V fn:836-838]
4. The "Hold on!" embed-permission dialog runs after both halves, but only for links, never for the GIF attachment. [V fn:826, 888, 923-927]
5. The GIF is made by: fetch the APNG, decode every frame, composite on a `stickerSize`×`stickerSize` canvas, per frame `quantize(…,256)` + `applyPalette` + `writeFrame`. The browser canvas does the compositing, so the **pixels** are Chromium's; everything after the pixels is deterministic code and is specified to the byte below.
6. `transformStickers` (draw such a link as a sticker for readers, fn:159-236, 463-500, 665-735) is display-side and out of scope, except where it constrains the link format (section 2).

## 1. Every sticker rule in the send listener (fn:816-930)

`start()` (fn:816-821): `const s = settings.store;` then **`if (!s.enableEmojiBypass && !s.enableStickerBypass) return;`**: no listener is registered at all when both are off. The settings are read live inside the listener (`s.enableStickerBypass` at fn:829), but they are `restartNeeded`, so in practice they are fixed per session. [V]

### 1a. The two patches (Discord's own UI)
| # | find | replacement | predicate | what it changes |
|---|---|---|---|---|
| P1 | module containing `"canUseCustomStickersEverywhere:"` (fn:312) | match `/canUseCustomStickersEverywhere:/` → `"$&()=>true,_$&"` (fn:315-319): inserts a property `canUseCustomStickersEverywhere:()=>true,` and renames Discord's original to `_canUseCustomStickersEverywhere:` | `enableStickerBypass` (fn:318) | Discord's "may this user use stickers from other servers?" always says yes. [V text] That a duplicate key in an object literal would otherwise let the later one win is why the original is renamed rather than appended [G]. The same `replacement` array also holds the stream-quality and theme patches (fn:320-338), which have their own predicates and are out of scope. |
| P2 | module containing `'"SENDABLE"'` (fn:391) | match `/\i\.available\?/` → `"true?"` (fn:394-395) | `enableStickerBypass` (fn:392) | In Discord's sticker-sendability function (the one that returns SENDABLE / SENDABLE_WITH_PREMIUM / NONSENDABLE [G from the three strings in the name]) the first `<sticker>.available ? … : …` becomes `true ? … : …`, so a sticker with `available:false` (server lost its boost level) is treated like an available one. First occurrence only (regex without `g`). [V text, G meaning] |
Patch history [V]: `canUseStickersEverywhere` was renamed to `canUseCustomStickersEverywhere` by Discord (#1964); the `find` and match were adjusted for Discord changes in `bc59fc41`, `b5f626d1`, `66562976`, `7b63700d` (the current regex has no `function` part). The `"SENDABLE"` patch is unchanged except for quoting (`0c50e153`). Bug #2173 ("sticker bypass does not bypass the use-external-stickers permission in the picker": favourites/most-used/other-server stickers shown disabled) is why the *send* side also checks the permission (below).

### 1b. The rule list, in the order the code runs it
Parameters: `channelId`, `messageObj` (`{content, validNonShortcutEmojis, invalidEmojis, tts}`), `options` (has `stickerIds?: string[]`, `attachmentsToUpload?: CloudUpload[]`), `props` (the composer's props; has `hasStickers`, `type`). [V me.ts:23-45]

0. `const { guildId } = this;` (fn:824) = `getCurrentGuild()?.id` (fn:537-539), the **guild of the currently selected channel**, not of `channelId`. `undefined` in a DM / group DM. [V]
1. `let hasBypass = false;` (fn:826). The sticker part is a labelled block `stickerBypass:`; every `break stickerBypass` means "leave the sticker alone and carry on with the emoji part" (the sticker then goes out as a normal sticker, and Discord's server decides).
2. `if (!s.enableStickerBypass) break` (fn:829).
3. `const sticker = StickersStore.getStickerById(options.stickerIds?.[0]!)`; `if (!sticker) break` (fn:832-834). **Only index 0 is looked at.** With no ids, `getStickerById(undefined)` is `undefined` → break. A sticker Discord's store does not know (not loaded) → break. [V]
4. **`if ("pack_id" in sticker) break`** (fn:837-838), comment "Discord Stickers are now free yayyy!! :D" (added in #1184). The test is **key presence**, not truthiness: a pack (standard, `type` 1) sticker has `pack_id`, a guild sticker has `guild_id` and no `pack_id` (types in `Sticker.d.ts:18-28`). [V] [G: `"pack_id" in x` would also be true for `pack_id: null`, which Discord does not send.]
5. `const canUseStickers = this.canUseStickers && hasExternalStickerPerms(channelId);` (fn:840):
   - `this.canUseStickers` = `(UserStore.getCurrentUser().premiumType ?? 0) > 1` (fn:545-547). Discord's `premiumType`: 0 none, 1 Nitro Classic, 2 Nitro, 3 Nitro Basic [G: the numbers are Discord's `premium_type`; the emoji note and Vinny's `emoji_facts.rs` use the same 0-3]. So **Classic (1) does not count, Nitro (2) and Basic (3) do**. Whether Basic really may use external stickers is [G] (probably not, so a Basic user's sticker is then refused by the server: that is Vencord's behaviour, copy it and note it).
   - `hasExternalStickerPerms(channelId)` = `hasPermission(channelId, USE_EXTERNAL_STICKERS)` (fn:268): **no channel found, or `channel.isPrivate()` (DM and group DM): true**; else `PermissionStore.can(1n<<37n, channel)` (fn:259-265). `1n << 37n` is `USE_EXTERNAL_STICKERS` (removed constant in `ed5e1be7`: `const USE_EXTERNAL_STICKERS = 1n << 37n;`, now `PermissionsBits.USE_EXTERNAL_STICKERS`). [V]
6. **`if (sticker.available !== false && (canUseStickers || sticker.guild_id === guildId)) break`** (fn:841-842): the sticker is left alone when it is available **and** (you may use external stickers **or** it belongs to the currently selected guild). `available === undefined` counts as available. In a DM `guildId` is `undefined`, a guild sticker's `guild_id` is a string, so the "own server" escape never applies there. [V] So **every bypass condition is: `available === false`, or (not Nitro/Nitro-Basic or no External Stickers permission) and the sticker's server is not the selected one.**
7. `const link = this.getStickerLink(sticker);` (fn:844), fn:738-741:
   ```
   ext  = format_type === StickerFormatType.GIF (4) ? "gif" : "png"
   link = `https://media.discordapp.net/stickers/${id}.${ext}?size=${settings.store.stickerSize}`
   ```
   So **APNG (2), PNG (1) and Lottie (3) all get `.png`**; only GIF (4) gets `.gif`. Host is `media.discordapp.net` (not `cdn.discordapp.com`). `size` = the setting (number, default 160). [V] The `size` is ignored by the sticker CDN (section 7).
8. **`if (sticker.format_type === StickerFormatType.APNG)` (2)** (fn:846): the animated branch, 1c below.
9. **else** (PNG, Lottie, GIF, anything else) (fn:887-898): the link branch, 1d below.
10. Then, outside the block, the emoji part (fn:901-921, see the emoji note), then the "Hold on!" check (fn:923-927), then `return { cancel: false }` (fn:929).

**Order relative to the emoji part: the sticker part runs first**, and for a link-branch sticker the link has already been appended to `messageObj.content` when the emoji loop runs. `hasBypass` is shared. [V]

### 1c. The APNG branch (fn:846-886)
1. **Attach Files check.** `if (!hasAttachmentPerms(channelId))` (fn:847; `hasPermission(…, ATTACH_FILES)`, true in DMs/group DMs/unknown channel, fn:270) → `openModal` with a `ConfirmModal`, **title `Hold on!`**, `confirmText="OK"`, `variant="primary"`, body paragraph (correction 2026-12-18: ConfirmModal always adds a **Cancel** button, `cancelText ?? CANCEL`, so it has Cancel + OK; see [[Research/FakeNitro Hold On]]) (fn:857-858), exact text, with the line break after the comma being source formatting that JSX collapses into one space:
   > You cannot send this message because it contains an animated FakeNitro sticker, and you do not have permissions to attach files in the current channel. Please remove the sticker to proceed.

   then `return { cancel: true }` (fn:864). Nothing is sent, the box keeps its text and the sticker. Before `e8292f0d` (2026-12-05) this was an `if/else` where the else started the upload. [V]
2. **Make the GIF**: `file = await this.makeAnimatedStickerFile(link, sticker.id)` in a `try`; on any error `logger.error("Failed to convert animated sticker", err); return { cancel: true };` (fn:867-873). **No toast, no dialog: the message just doesn't send** (the box keeps its content). Logger name `FakeNitro`. [V]
3. **Upload limit** (fn:875-880): `draftType = props?.type?.drafts?.type ?? DraftType.ChannelMessage` (0). `UploadAttachmentStore.getUploadCount(channelId, draftType) >= MAX_UPLOADS` with `MAX_UPLOADS = 10` (fn:86) → `UploadHandler.promptToUpload([file], ChannelStore.getChannel(channelId), draftType)` and `return { cancel: true }`. Comment: "Sending doesn't check the attachment limit, but promptToUpload shows Discord's error for it, so trigger the error manually". So: with 10 or more files already in the draft, the GIF is pushed through Discord's normal upload prompt purely so Discord shows **its own "too many uploads" error**; nothing is sent. `DraftType` values: `ChannelMessage 0, ThreadSettings 1, FirstThreadMessage 2, ApplicationLauncherCommand 3, Poll 4, SlashCommand 5, ForwardContextMessage 6, InteractionModal 7, ScheduledMessage 8` (`enums/misc.ts`). [V]
4. **Attach** (fn:882-886):
   ```
   options.attachmentsToUpload = [ ...(options.attachmentsToUpload ?? []),
       new CloudUpload({ file, platform: CloudUploadPlatform.WEB }, channelId) ];   // WEB = 1
   options.stickerIds!.length = 0;
   ```
   `CloudUpload` is Discord's own class found by `findLazy(m => m.prototype?.trackUploadFinished)` (fn:35). The messageEvents patch then merges `options.attachmentsToUpload` into Discord's draft uploads (because "Discord overwrites attachmentsToUpload with the draft uploads"): `uploads=[...uploads??[],...options.attachmentsToUpload]` [V me2.ts:36-43]. So the GIF is sent **together with** any files already in the draft, as one more attachment, and **the sticker id list is emptied** (the message carries no sticker).
5. **What the message text becomes: unchanged.** The APNG branch does not touch `messageObj.content`. A sticker alone → an empty-text message with one `<stickerId>.gif` attachment. A sticker plus text → the text plus the attachment. `hasBypass` stays `false`, **so no embed check and no "Hold on!" about embeds** for an APNG sticker. [V fn:846-886 never sets it]
6. History [V]: until `e8292f0d` (#4387, 2026-12-05) the GIF was handed to `UploadHandler.promptToUpload` and the send was **cancelled** (the user had to press Enter again, which in #3691 re-inserted the sticker); now it is attached in the same send.

### 1d. The link branch (fn:887-898)
```
hasBypass = true;
const url = new URL(link);
url.searchParams.set("name", sticker.name);
url.searchParams.set("lossless", "true");
const linkText = s.hyperLinkText.replaceAll("{{NAME}}", sticker.name);
messageObj.content += `${getWordBoundary(messageObj.content, messageObj.content.length - 1)}${s.useHyperLinks ? `[${linkText}](${url})` : url}`;
options.stickerIds!.length = 0;
```
- **URL**: `https://media.discordapp.net/stickers/{id}.{png|gif}?size={stickerSize}&name={encoded name}&lossless=true`, in exactly that parameter order: `size` is already in `link`, `searchParams.set` appends `name`, then `lossless`. **Serialisation is `URLSearchParams`' (application/x-www-form-urlencoded)**: space → `+`; everything except ASCII letters, digits and `* - . _` is percent-encoded as UTF-8 bytes in upper-case hex (so `!`→`%21`, `'`→`%27`, `(`→`%28`, `)`→`%29`, `~`→`%7E`, `&`→`%26`, `=`→`%3D`, `+`→`%2B`, `%`→`%25`, `/`→`%2F`, `\`→`%5C`, `#`→`%23`, `?`→`%3F`, `é`→`%C3%A9`, emoji → 4 bytes). **Checked in node 26:** name `a b!*'()~é💀&=+%/\#?.-_` gave `name=a+b%21*%27%28%29%7E%C3%A9%F0%9F%92%80%26%3D%2B%25%2F%5C%23%3F.-_`. [V]
- **Link text**: `s.hyperLinkText.replaceAll("{{NAME}}", sticker.name)`. **JS quirk:** the replacement is a *string*, so `$` patterns in the sticker name are interpreted: `$&` → `{{NAME}}`, `` $` `` → text before the match, `$'` → text after the match, `$$` → `$`, `$1`… stay literal when there are no groups. Checked: `"{{NAME}}-x".replaceAll("{{NAME}}","a$&b$$c$`d$'e$1")` = `a{{NAME}}b$cd-xe$1-x`. A faithful port needs this expansion (sticker names may contain `$`, 2-30 chars). All occurrences of `{{NAME}}` are replaced (`replaceAll`). The text is **not escaped for markdown** (`]` in a name breaks the `[text](url)` form; same in Vencord). [V]
- **Hyperlink or bare**: `useHyperLinks` (default true) → `[linkText](url)`; false → the bare `url`. [V]
- **Word boundary**: `getWordBoundary(origStr, offset)` (fn:272-274) = `(!origStr[offset] || /\s/.test(origStr[offset])) ? "" : " "`. It is called with `offset = content.length - 1`, i.e. it looks at the **last character of the content itself**: empty content → `origStr[-1]` is `undefined` → `""`; last char whitespace (JS `\s`, which includes NBSP, U+FEFF, U+2028/2029 and the Unicode Zs class) → `""`; otherwise `" "`. The link goes **at the end, after one space if needed**; nothing is added after the link (unlike emoji, there is no trailing boundary). Index is UTF-16, so a last character that is an astral code point (emoji) is a low surrogate: not whitespace → `" "`, same as the character-level answer. Vinny already has `boundary()` + `is_js_space` (`fake_nitro.rs:~97`). [V]
- **`options.stickerIds.length = 0`**: **the whole array is emptied**, not just index 0. See section 5 for what that does with several stickers.
- Why a sticker link looks like it does: Discord shows the media-proxy URL as an embed image; the display side (`transformStickers`) recognises `/\/stickers\/(\d+?)\./` (fn:78) and `[text](url)` (fn:80). The send side must therefore keep the id followed by a dot. [V]
- **Lottie**: `getStickerLink` gives `.png`. **The sticker CDN answers 404 for a Lottie sticker as `.png`** (live probe, section 7), so the link branch for format 3 produces a link that renders nothing. Vencord does nothing special for Lottie. [V live for a *standard* Lottie sticker; a *guild* Lottie sticker is [G] the same]

### 1e. The "Hold on!" embed check that follows (fn:923-927)
`if (hasBypass && !s.disableEmbedPermissionCheck && !hasEmbedPerms(channelId))` → show the **embed** dialog (the same one as the emoji half: title `Hold on!`, subtitle "You are trying to send/edit a message that contains a FakeNitro emoji or sticker, however you do not have permissions to embed links in the current channel. Are you sure you want to send this message? Your FakeNitro items will appear as a link only.", buttons **Send Anyway** / **Cancel**, checkbox bound to `disableEmbedPermissionCheck`; fn:276-299); Cancel (or any close) → `return { cancel: true }`. `hasEmbedPerms` = `EMBED_LINKS`, true in DMs/group DMs/unknown channel. [V]
- **A sticker link alone triggers it**: yes. The link branch sets `hasBypass = true` (fn:888) before anything else, and the check does not care what else was converted. A message with only a fake sticker and no embed permission gets the dialog. [V]
- **An APNG sticker does not trigger it** (never sets `hasBypass`); it triggers the **Attach Files** dialog above (Cancel + OK) instead, when that permission is missing. [V]
- Because the sticker part ran first, a message with both a fake sticker link and fake emoji shows **one** dialog. [V]
- Cancel in the embed dialog leaves `options.stickerIds` empty and the link appended in `messageObj`; but `{cancel:true}` drops the whole send (`shouldClear:false`, so the composer keeps its draft and its sticker [G: the composer rebuilds the message from its own state on the next Enter, the mutated `messageObj`/`options` are per-send copies; not verified]). [G]

## 2. Settings (fn:88-157)
Order among **all** FakeNitro settings (the order in `definePluginSettings`), with the ones this note owns in **bold**:

| # | key | type | default | restartNeeded | description string (exact) |
|---|---|---|---|---|---|
| 1 | `enableEmojiBypass` | boolean | true | **yes** | "Allows sending fake emojis (also bypasses missing permission to use custom emojis)" |
| 2 | `emojiSize` | select | 48 | no | "Size of the emojis when sending" |
| 3 | `transformEmojis` | boolean | true | yes | "Whether to transform fake emojis into real ones" |
| 4 | **`enableStickerBypass`** | boolean | **true** | **yes** (fn:114) | **"Allows sending fake stickers (also bypasses missing permission to use stickers)"** |
| 5 | **`stickerSize`** | select | **160** | **no** (no flag) | **"Size of the stickers when sending"** |
| 6 | `transformStickers` | boolean | true | yes | "Whether to transform fake stickers into real ones" |
| 7 | `transformCompoundSentence` | boolean | false | no | "Whether to transform fake stickers and emojis in compound sentences (sentences with more content than just the fake emoji or sticker link)" |
| 8 | `enableStreamQualityBypass` | boolean | true | yes | "Allow streaming in nitro quality" |
| 9 | `useHyperLinks` | boolean | true | no | "Whether to use hyperlinks when sending fake emojis and stickers" |
| 10 | `hyperLinkText` | string | `{{NAME}}` | no | "What text the hyperlink should use. {{NAME}} will be replaced with the emoji/sticker name." |
| 11 | `disableEmbedPermissionCheck` | boolean | false | no | "Whether to disable the embed permission check when sending fake emojis and stickers" |

- `stickerSize` options (fn:82, 120-123): `mediaSizes = [16, 32, 48, 56, 64, 96, 128, 160, 256, 512, 1024]`, each `{label: "${size}px", value: size}`; the same list as `emojiSize`. [V] Vinny's `SIZES` constant already equals it (`fake_nitro.rs:~21`).
- Vencord has **no titles** for settings (the UI derives them from the key), so titles are Vinny's choice: `Enable sticker bypass` / `Sticker size` follow its existing pattern ("Enable emoji bypass", "Emoji size"). [G]
- Vinny's current list (`fake_nitro.rs:188-194`) has only emoji + link settings; the sticker pair goes **after `emojiSize`** and, since `transformEmojis` is not ported, in Vencord order they come right before `useHyperLinks` (`transformStickers`, `transformCompoundSentence`, `enableStreamQualityBypass` not ported). Also the plugin description in Vencord is "Allows you to send fake emojis/stickers, use nitro themes, and stream in nitro quality" (fn:304, the Vinny text is shorter by design).
- The sticker size is read **live** each send (no restart): `settings.store.stickerSize` in `getStickerLink` (fn:740) and `settings.store.stickerSize ?? DEFAULT_STICKER_SIZE` in `makeAnimatedStickerFile` (fn:749). `enableStickerBypass` needs a restart because the two patches are applied at load; the listener reads it live. If `enableEmojiBypass` is off and `enableStickerBypass` is on the listener still runs and skips emoji (fn:901). [V]

## 3. `makeAnimatedStickerFile(stickerLink, stickerId)` line by line (fn:743-796)

```
743 async makeAnimatedStickerFile(stickerLink, stickerId) {
744   const { frames, width, height } = await fetch(stickerLink).then(res => res.arrayBuffer()).then(parseAPNG);
748   const gif = GIFEncoder();
749   const resolution = settings.store.stickerSize ?? DEFAULT_STICKER_SIZE;      // 160
751   const canvas = document.createElement("canvas"); canvas.width = resolution; canvas.height = resolution;
755   const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
759   const scale = resolution / Math.max(width, height);
760   ctx.scale(scale, scale);
762   let previousFrameData: ImageData;
764   for (const frame of frames) {
765     const { left, top, width, height, img, delay, blendOp, disposeOp } = frame;   // shadows width/height
767     previousFrameData = ctx.getImageData(left, top, width, height);
769     if (blendOp === ApngBlendOp.SOURCE) ctx.clearRect(left, top, width, height);
773     ctx.drawImage(img, left, top, width, height);
775     const { data } = ctx.getImageData(0, 0, resolution, resolution);
777     const palette = quantize(data, 256);
778     const index = applyPalette(data, palette);
780     gif.writeFrame(index, resolution, resolution, { transparent: true, palette, delay });
786     if (disposeOp === ApngDisposeOp.BACKGROUND) ctx.clearRect(left, top, width, height);
788     else if (disposeOp === ApngDisposeOp.PREVIOUS) ctx.putImageData(previousFrameData, left, top);
791   }
793   gif.finish();
795   return new File([gif.bytesView()], `${stickerId}.gif`, { type: "image/gif" });
```
Imports: `applyPalette, GIFEncoder, quantize` from `gifenc` (fn:33); `ApngBlendOp, ApngDisposeOp, parseAPNG` from `@utils/apng` (fn:23). **Vencord's own copy of `apng-canvas` v2.1.2** (David Mzareulyan, MIT), "heavily modified and converted to Typescript" (`src/utils/apng.ts:3-9`), not `apng-js`. [V]

### 3a. Fetch and parse (`apng.ts:76-195`)
- **Fetch**: a plain `fetch(link)` with the browser's defaults (GET, no headers, no cookies needed). URL = `https://media.discordapp.net/stickers/{id}.png?size={stickerSize}`. **No error check on the HTTP status**: a 404 body goes straight to `parseAPNG`, which rejects with `"Not a PNG file (invalid file signature)"` → caught → `{cancel:true}`. [V]
- Result is **always 320×320 at the full file size, whatever `size` says** (live: section 7), so with the default `stickerSize` 160 the scale is `160/320 = 0.5`. [V live]
- `parseAPNG` steps [V apng.ts]:
  1. PNG signature check, else reject `"Not a PNG file (invalid file signature)"` (:80-85).
  2. "Fast animation test": the file must contain an `acTL` chunk, else reject `"Not an animated PNG"` (:87-99). **So an APNG-format sticker that is not really animated fails here, the whole send is cancelled.** [V]
  3. One pass over all chunks (`parseChunks`: from byte 8, `length = dword, type = 4 chars`, advance `12 + length`, stops at `IEND` or end of data, :197-208; **CRCs are not checked**):
     - `IHDR`: width/height of the animation = IHDR width/height (:109-112). The IHDR data is kept to be re-used per frame.
     - `acTL`: `numPlays` = the dword at +4 (:114-116). **Not used later** (the GIF always loops forever).
     - `fcTL`: starts a new frame (pushing the previous one). **Offsets inside the chunk data** (`off + 8` is the data start; the 4-byte sequence number is skipped): `width = dword@+4`, `height = dword@+8`, `left = dword@+12`, `top = dword@+16`, `delayN = word@+20`, `delayD = word@+22`, `disposeOp = byte@+24`, `blendOp = byte@+25` (:117-134, offsets are `off + 8 + k`).
       **Delay in ms**: `if (delayD == 0) delayD = 100; delay = 1000 * delayN / delayD; if (delay <= 10) delay = 100;` (:124-129). Float, **not rounded here**; `<= 10 ms` (including 0) becomes **100 ms**.
     - `fdAT`: data = bytes after the 4-byte sequence number (:135-137); `IDAT`: whole data (:138-140). Both are appended to the *current* frame **only if a frame exists**: **an `IDAT` before the first `fcTL` (a default image that is not part of the animation) is ignored**, the first animation frame is the first `fcTL`'s data. [V]
     - `IEND` → post chunks; **every other chunk type** (`sRGB`, `PLTE`, `tRNS`, `gAMA`, `iCCP`, `tEXt`, `pHYs`…) → kept verbatim and written into each rebuilt frame image (so `PLTE`/`tRNS` apply to every frame). [V]
  4. If no frame was found → reject `"Not an animated PNG"` (:151-154).
  5. **Frames are decoded by the browser**: for each frame a normal PNG file is rebuilt (signature + `IHDR` with the frame's own width/height + all "other" chunks + one `IDAT` per data part + `IEND`) and loaded as an `<img>` through a blob URL (:156-193); `parseAPNG` resolves when all images are loaded. So **the pixel decoding, colour handling (sRGB/gAMA/ICC), 16-bit → 8-bit, palette/grey expansion are Chromium's PNG decoder**, applied to each sub-image on its own. [V]
- Returned `Animation`: `{width, height, numPlays, playTime, frames[]}`; each frame `{width, height, left, top, delay, disposeOp, blendOp, img}`. `ApngDisposeOp`: NONE 0, BACKGROUND 1, PREVIOUS 2. `ApngBlendOp`: SOURCE 0, OVER 1 (const enums, `apng.ts:12-31`). Values other than these (disposeOp 3+, blendOp 2+) match no branch below: blend ≠ SOURCE behaves as OVER, dispose ≥ 3 behaves as NONE. [V]

### 3b. Canvas set-up and scale
- Canvas is **`resolution × resolution`** (square), CSS-pixel = device pixel (an off-DOM canvas has no device-pixel-ratio scaling). It starts fully transparent. `willReadFrequently: true` makes Chromium keep the canvas in **software, 8-bit premultiplied RGBA** and use CPU `getImageData`. [V code] [G: premultiplied 8-bit backing, usual for Chromium's Skia canvas]
- `scale = resolution / Math.max(width, height)` with the **animation's IHDR size** (fn:759), applied as a uniform `ctx.scale(scale, scale)` (the current transform matrix is never reset, so it applies to every `drawImage` and `clearRect`). A non-square sticker is **not centred**: it is drawn from the top-left and the rest of the square stays transparent. [V]
- With the standard 320×320 stickers and `stickerSize` = 160: scale 0.5. With 16 → 0.05, 512 → 1.6, 1024 → 3.2 (upscaling). [V]

### 3c. Per-frame logic, including a Vencord quirk
Canvas 2D rules that matter [G from the HTML Canvas spec / Chromium; not re-verified in a browser here]: `drawImage` and `clearRect` are **transformed by the current matrix**; `getImageData` and `putImageData` are **not** (they use device pixels, "unaffected by transformations"). Therefore with scale ≠ 1:
- `previousFrameData = ctx.getImageData(left, top, width, height)` reads the **un-scaled** rectangle `(left, top, width, height)` of the 160×160 pixel grid: for the sample sticker (`left=66, top=53, w=242, h=246`) that rectangle is mostly *outside* the canvas (the outside reads as transparent black), not the frame's real region `(33, 26.5, 121, 123)`.
- `ctx.putImageData(previousFrameData, left, top)` (dispose PREVIOUS) writes that block back at the same **un-scaled** coordinates, replacing the pixels (no blending, `putImageData` writes the premultiplied → un-premultiplied round trip) and clipping to the canvas.
- `clearRect(left, top, width, height)` (blend SOURCE before the draw, dispose BACKGROUND after) clears the **scaled** rectangle.
So **dispose = PREVIOUS is wrong in Vencord whenever scale ≠ 1** (including the default 160 vs 320): it restores a block of the canvas that is not the frame's region. The live sample sticker has 7 of 50 frames with dispose = PREVIOUS (section 7), so this is visible in practice. [V code, G canvas semantics]
**Decision for the owner: port literally (bug-compatible: same GIF as Vencord) or "correct" (restore in scaled coordinates).** A port that "fixes" it silently is not 1:1. Recommendation: literal first, behind a named constant, noted in [[Vencord Parity]].

Frame by frame, canvas `C` (premultiplied RGBA8, `res×res`), scale `s`:
1. `prev ← C[left .. left+width, top .. top+height]` in device pixels (clipped; outside the canvas reads 0,0,0,0).
2. If `blendOp === 0` (SOURCE): clear the rectangle `[left·s, (left+width)·s] × [top·s, (top+height)·s]` to transparent black. Fractional edges: Skia's `clearRect` on a non-integer rectangle [G] anti-aliases edges (partial coverage); exact edge coverage is Chromium's.
3. Draw the decoded frame image `img` into the same scaled rectangle with the **default** `imageSmoothingEnabled = true`, `imageSmoothingQuality = "low"`, composite op `source-over` (OVER: blends onto what is there; SOURCE: onto the cleared area, so effectively replaces). [G on the filter: bilinear sampling in Skia for "low"; with `s = 0.5` and an integer-aligned destination, bilinear gives each output pixel the equal-weight average of a 2×2 block of the source, computed in premultiplied space and rounded in Skia's fixed-point; exact rounding is Chromium's.]
4. `data ← getImageData(0, 0, res, res)`: **un-premultiplies** to straight RGBA8 (`c·255/a`, rounded by Chromium [G]); fully transparent pixels read `0,0,0,0`; **every frame passes the whole canvas** (`res·res·4` bytes) to the encoder, not the frame's sub-rectangle.
5. `quantize` + `applyPalette` + `writeFrame` (sections 4-6) on that full canvas.
6. Dispose: BACKGROUND (1) → `clearRect` of the scaled rectangle; PREVIOUS (2) → `putImageData(prev, left, top)` (unscaled, see above); NONE (0) → nothing.

### 3d. Exactly what gifenc is called with
| call | arguments in Vencord | options not given → gifenc default |
|---|---|---|
| `GIFEncoder()` | none | `initialCapacity = 4096`, `auto = true` (`index.js:12-14`) |
| `quantize(data, 256)` | `data` = the `Uint8ClampedArray` of `getImageData` (fn:777) | `format = "rgb565"`, `clearAlpha = true`, `clearAlphaColor = 0`, `clearAlphaThreshold = 0`, `oneBitAlpha = false`, `useSqrt` unset → true (`pnnquant2.js:145-152, 163`). **No options are passed, so alpha is ignored** (format `rgb565`) and `clearAlpha`/`oneBitAlpha` do nothing (they act only for `rgba4444`, `:271-281`). |
| `applyPalette(data, palette)` | fn:778 | `format = "rgb565"` (`palettize.js:38`) |
| `gif.writeFrame(index, res, res, { transparent: true, palette, delay })` | fn:780-784 | `transparentIndex = 0`, `repeat = 0` (forever), `colorDepth = 8`, `dispose = -1` (`index.js:48-56`) |
| `gif.finish()` | fn:793 | writes the trailer `0x3B` |
| `gif.bytesView()` | fn:795 | `contents.subarray(0, cursor)` |
- `delay` is the **float ms** from `parseAPNG` (e.g. `1000·1/30 = 33.33…`).
- File: `new File([bytesView], "<stickerId>.gif", { type: "image/gif" })` (fn:795); `<stickerId>` is `sticker.id` (the snowflake string). [V]

## 4. gifenc `quantize(rgba, 256)` with default options, to port

Source: `src/pnnquant2.js` @ `64842fc` (a modified port of `mcychan/PnnQuant.js`). `rgba` is viewed as little-endian `Uint32Array` (`:161`): `color = r | g<<8 | b<<16 | a<<24`. Palette entries are `[r,g,b]` (3 values, since `hasAlpha = format === "rgba4444"` is false). Numbers are JS doubles except where noted. [V]

**Histogram** (`create_bin_list`, `:83-143`, branch `else` for `rgb565`, `:126-141`): `bins` is an array of **65536** slots (sparse). For each pixel (alpha ignored, **transparent pixels count with colour 0,0,0**): `key = ((r<<8)&0xf800) | ((g<<2)&0x03e0) | (b>>3)` (`rgb888_to_rgb565`, `rgb-packing.js:13-15`); the bin (created on first use: all fields 0) gets `rc += r; gc += g; bc += b; cnt++`.

**Compaction** (`:176-188`): for `i` in `0..65536` ascending, every non-empty bin gets its sums divided by `cnt` (`d = 1.0/cnt; rc *= d; gc *= d; bc *= d`, so `rc/gc/bc` are the **mean colour**, doubles) and is moved down: `bins[maxbins++] = bin`. After this `bins[0..maxbins)` are the non-empty bins **in ascending key order** (so bin 0 is the lowest key present; key 0 = black/transparent if any such pixel exists). Note the array keeps length 65536, i.e. **`bincount = 65536`** and `bincountMinusOne = 65535` below.

`useSqrt`: `true`; the test `sqr(maxColors)/maxbins < 0.022` (`:190`) needs `maxbins > 2 978 909`, impossible for ≤ 65536 bins, so **`useSqrt` is always true** with `maxColors = 256`. [V]

**Chain set-up** (`:194-200`): for `i in 0..maxbins-1`: `bins[i].fw = i+1; bins[i+1].bk = i; bins[i].cnt = Math.sqrt(bins[i].cnt)`; then the last bin's `cnt = sqrt(cnt)` (`fw` of the last stays 0, `bk` of the first stays 0). **So `cnt` is the square root of the pixel count (a double)** during the whole merge. `fw == 0` is the end-of-list sentinel (bin 0 is never anyone's `fw`).

**`find_nn(bins, idx, hasAlpha=false)`** (`:23-58`), called with `false` everywhere (even for rgba4444 in this version): `nn = 0; err = 1e100; for (i = bins[idx].fw; i != 0; i = bins[i].fw)`: `n2 = bins[i].cnt; nerr2 = n1*n2/(n1+n2); if (nerr2 >= err) continue; nerr = nerr2*sqr(bin.rc - wr); if (nerr >= err) continue; nerr += nerr2*sqr(bin.gc - wg); if (nerr >= err) continue; nerr += nerr2*sqr(bin.bc - wb); if (nerr >= err) continue; err = nerr; nn = i;` then `bins[idx].err = err; bins[idx].nn = nn`. Note the **early `continue` after each partial sum** (so equal-or-larger partial sums skip; first minimal wins on exact ties: `>=` skips equal) and the **evaluation order** (`n1*n2/(n1+n2)` first).

**Heap** (`:174, 202-214`): `heap = Uint32Array(65537)`; `heap[0]` is the element count. For every bin `i` in `0..maxbins`: `find_nn(bins,i,false)`, then push index `i` keyed by `bins[i].err` (a min-heap: `for (l = ++heap[0]; l > 1; l = l2) { l2 = l>>1; if (bins[(h = heap[l2])].err <= err) break; heap[l] = h; } heap[l] = i;`).

**Merge loop** (`:216-258`): `extbins = maxbins - maxColors`; `for (i = 0; i < extbins; )`: take the heap top `b1 = heap[1]`, `tb = bins[b1]`; **valid if `tb.tm >= tb.mtm && bins[tb.nn].mtm <= tb.tm`** → break out of the inner loop; else if `tb.mtm == 65535` (a **deleted** bin) `b1 = heap[1] = heap[heap[0]--]` (replace the root with the last element, shrink); else (stale) `find_nn(bins, b1, false); tb.tm = i;`. Then sift the element `b1` down from the root: `err = bins[b1].err; for (l = 1; (l2 = l+l) <= heap[0]; l = l2) { if (l2 < heap[0] && bins[heap[l2]].err > bins[heap[l2+1]].err) l2++; if (err <= bins[(h = heap[l2])].err) break; heap[l] = h; } heap[l] = b1;`. After the loop: merge `nb = bins[tb.nn]`: `n1 = tb.cnt; n2 = nb.cnt; d = 1.0/(n1+n2); tb.rc = d*(n1*tb.rc + n2*nb.rc)` (same for `gc`, `bc`), `tb.cnt += nb.cnt`, **`tb.mtm = ++i`**, unlink `nb` (`bins[nb.bk].fw = nb.fw; bins[nb.fw].bk = nb.bk;`) and mark `nb.mtm = 65535`. (`mtm` and `tm` are initialised to 0; `bincountMinusOne` as the "deleted" mark is why `bincount` must stay 65536.) If `maxbins <= 256` the loop does not run.

**Palette** (`:260-289`): walk from `i = 0` along `fw` until it returns 0: `r = clamp(Math.round(bins[i].rc), 0, 255)` (same g, b); `Math.round` rounds half **up** (values are ≥ 0, so identical to `floor(x + 0.5)`; Rust's `f64::round` rounds half away from zero, the same for ≥ 0; JS is `floor(x+0.5)` for all), `color = [r,g,b]`; **`existsInPalette`** (`:292-302`): linear scan, skip if an entry with the same r,g,b exists; else push. So **palette length ≤ min(256, distinct colour count)** and the order is chain order = ascending first-key order of surviving bins. **`palette[0]` is always the head bin = the lowest-key bin (possibly with absorbed neighbours): if a transparent pixel (0,0,0) exists it is the 0 key, but after merges its colour can move** (V4 below: `palette[0] = (3,3,5)`).

Port notes: use `f64` everywhere; keep the exact operation order shown above (floating point is not associative); `bins` as `Vec<Bin>` after compaction is fine, but remember `mtm` values compare against the **loop counter `i`** and `65535`, and that `heap` capacity is 65537.

## 5. gifenc `applyPalette(rgba, palette)` (`palettize.js:38-126`)
- `palette.length > 256` throws (not reachable). Default `format = "rgb565"`: `bincount = 65536`, `cache = new Array(65536)` (empty), result `index = Uint8Array(w*h)`.
- For each pixel in order: `key = rgb565(r,g,b)` (**alpha ignored**); **`idx = key in cache ? cache[key] : (cache[key] = nearestColorIndexRGB(r, g, b, palette))`**. So **the first pixel seen with a given 565 key decides the index for every later pixel with the same key**, even if their exact colours differ. [V :71-79]
- `nearestColorIndexRGB(r,g,b,palette)` (`:108-126`): `k = 0; mindist = 1e100; for i in 0..len: curdist = sqr(r2-r); if (curdist > mindist) continue; curdist += sqr(g2-g); if (curdist > mindist) continue; curdist += sqr(b2-b); if (curdist > mindist) continue; mindist = curdist; k = i;`. The skips use **strict `>`**, so on an **exact tie the later palette index wins** (`mindist = curdist; k = i` also runs when `curdist == mindist`). [V]
- Consequence for transparency (a Vencord property to keep): GIF transparency is **always palette index 0** (section 6) but `quantize`/`applyPalette` ignore alpha, so a transparent pixel (stored 0,0,0) goes to **the nearest palette entry to black**, not necessarily index 0 (V4: 1432 transparent pixels, only 1429 land on index 0), and **opaque near-black pixels that land on index 0 become transparent** (V5 frame 0: 2 opaque pixels at index 0 of an image with no transparent pixel at all). [V, vectors section 8]

## 6. gifenc `GIFEncoder.writeFrame` / `finish` and the LZW coder (bytes)

`src/index.js` @ `64842fc`. `stream` = growable byte buffer (`stream.js`); `bytesView()` = the written bytes. All 16-bit values little-endian: `writeUInt16(s, v)` = `v & 0xff`, `(v >> 8) & 0xff` (`:271-274`).

**First `writeFrame`** (`auto = true`, `hasInit` false → `first = true`, `:58-70`):
1. `GIF89a` (6 bytes ASCII, `writeHeader`, `:140-142`).
2. `width = max(0, floor(width))`, `height` likewise (`:72-73`); here both = `resolution`.
3. **Logical Screen Descriptor** (`encodeLogicalScreenDescriptor`, `:207-226`): `u16 width, u16 height`, then 3 bytes: `fields = (1<<7) | ((colorDepth-1) << 4) | (0<<3) | (colorTableSize(palette.length) - 1)` = `0x80 | 0x70 | (n-1)` = **`0xF0 | (n-1)`** with `n = colorTableSize(len)` (`colorTableSize(len) = max(ceil(log2(len)), 1)`: len 1 → 1, 2 → 1, 3-4 → 2, 5-8 → 3, 9-16 → 4, 17-32 → 5, 33-64 → 6, 65-128 → 7, 129-256 → 8; use an integer ceil-log2 in Rust, not float `log2`); `backgroundColorIndex = 0`; `pixelAspectRatio = 0`.
4. **Global Colour Table** (`encodeColorTable`, `:244-255`): `1 << n` entries of 3 bytes; entries `i < palette.length` are the palette colours, the **rest are `0,0,0`**.
5. **NETSCAPE2.0 loop extension** (`encodeNetscapeExt`, `:228-242`), written when `repeat >= 0` (default 0): `21 FF 0B "NETSCAPE2.0" 03 01 <u16 repeat=0> 00` = `21 ff 0b 4e 45 54 53 43 41 50 45 32 2e 30 03 01 00 00 00`. **Loops forever** (the APNG's `num_plays` is ignored).

**Every frame** (first or not):
6. **Graphic Control Extension** (`encodeGraphicControlExt`, `:164-205`): `21 F9 04`, then the packed byte: with `transparent = true` (Vencord passes it, `transparentIndex` 0 ≥ 0 so it stays true): `transp = 1`, `disp = 2` (the code forces "restore to background" when transparent); `dispose` is -1 (not given), so no override; byte = `(disp << 2) | transp` = **`0x09`**; then `u16 delayTime` where **`delayTime = Math.round(delay / 10)`** (centiseconds; JS `Math.round` = `floor(x + 0.5)`; `delay` ≤ 10 ms was already raised to 100 → ≥ 10 cs; e.g. 33.333 ms → 3, 1000 ms → 100); then the **transparent colour index byte = `transparentIndex || 0` = `0x00`**; then `00` (block terminator). So each frame's GCE is `21 f9 04 09 <cs lo> <cs hi> 00 00`.
7. **Image Descriptor** (`encodeImageDescriptor`, `:257-...`): `2C`, `u16 x=0`, `u16 y=0`, `u16 width`, `u16 height`, flags byte: **first frame: `0x00`** (uses the global table); **later frames: `0x80 | (colorTableSize(palette.length) - 1)`** (`useLocalColorTable = Boolean(palette) && !first`; interlace, sort and reserved bits 0). For later frames a **Local Colour Table** follows (same `encodeColorTable`: `1<<n` entries, zero-padded). **Each frame has its own palette**, so the first frame's palette is global and the second onward are local; a later frame never reuses the global one.
8. **Image data** (`lzwEncode`, below): `colorDepth = 8` always, so the first byte is **`08`** (min code size) regardless of the palette size (even when it has 1-2 colours).

**`finish()`** → writes `3B` (trailer) (`:25-27`). No comment/application extension, no per-frame offsets (every frame is the full `res×res` canvas at 0,0).

**`lzwEncode(width, height, pixels, colorDepth=8, outStream, accum, htab, codetab)`** (`src/lzwEncode.js` @ `64842fc`; Kevin Weiner / Thibault Imbert / Johan Nordberg, GIF "compress"-style adaptive LZW) [V]:
- State: `HSIZE = 5003`; `accum = Uint8Array(256)`, `htab = Int32Array(5003)`, `codetab = Int32Array(5003)` are **shared across frames** (re-initialised each call: `accum.fill(0); codetab.fill(0); htab.fill(-1)`, `:61-63`).
- `initCodeSize = max(2, colorDepth) = 8`; `init_bits = initCodeSize + 1 = 9`; `g_init_bits = 9`; `n_bits = 9`; `maxcode = (1 << n_bits) - 1 = 511`; **`ClearCode = 1 << (init_bits-1) = 256`; `EOFCode = 257`; `free_ent = 258`**; `a_count = 0`; `BITS = 12`; `hshift`: loop `for (fcode = hsize; fcode < 65536; fcode *= 2) ++hshift` runs 4 times (5003, 10006, 20012, 40024), so `hshift = 8 - 4 = 4`. [V :81-105]
- Write the byte `initCodeSize` (= 8), then `output(ClearCode)`. `ent = pixels[0]`.
- For `idx = 1 .. pixels.length-1`: `c = pixels[idx]; fcode = (c << 12) + ent; i = (c << hshift) ^ ent` (**`(c << 4) ^ ent`**). If `htab[i] === fcode` → `ent = codetab[i]; continue`. Else `disp = (i === 0) ? 1 : hsize - i;` `while (htab[i] >= 0) { i -= disp; if (i < 0) i += hsize; if (htab[i] === fcode) { ent = codetab[i]; goto next pixel } }`. Not found: `output(ent); ent = c;` then `if (free_ent < (1 << 12)) { codetab[i] = free_ent++; htab[i] = fcode; } else { htab.fill(-1); free_ent = ClearCode + 2; clear_flg = true; output(ClearCode); }`. [V :112-146]
- After the loop: `output(ent); output(EOFCode); outStream.writeByte(0)` (block terminator). [V :148-153]
- **`output(code)`** (`:155-210`): `cur_accum &= MASKS[cur_bits]; if (cur_bits > 0) cur_accum |= code << cur_bits; else cur_accum = code; cur_bits += n_bits; while (cur_bits >= 8) { accum[a_count++] = cur_accum & 0xff; if (a_count >= 254) { write byte a_count; write accum[0..a_count); a_count = 0; } cur_accum >>= 8; cur_bits -= 8; }`. Then code-size growth: `if (free_ent > maxcode || clear_flg) { if (clear_flg) { n_bits = g_init_bits; maxcode = (1<<n_bits)-1; clear_flg = false; } else { ++n_bits; maxcode = (n_bits === 12) ? (1 << 12) : (1 << n_bits) - 1; } }`. Then `if (code == EOFCode)`: flush remaining bits (`while (cur_bits > 0) { accum[a_count++] = cur_accum & 0xff; flush at 254; cur_accum >>= 8; cur_bits -= 8 }`) and flush `a_count > 0` as a last sub-block. **Sub-blocks are at most 254 bytes** (flushed when `a_count >= 254`, so exactly 254, not 255). Note `maxcode` = 4096 (not 4095) when `n_bits` reaches 12: kept as is. [V]
- All `|`, `<<`, `>>` are JS 32-bit signed ops; the values stay < 2^20, so `u32`/`i32` in Rust is identical.

## 7. Live facts checked 2026-12-18 (public standard stickers, no account data)
Probed with `curl` against the public `GET /api/v10/sticker-packs` list (361 standard stickers: **136 APNG (format 2), 225 Lottie (3)**, no PNG/GIF among them) and one APNG sticker (`Wumpus Beyond / "Cursed"`). [V]
- `https://media.discordapp.net/stickers/<apng id>.png?size=160`, `…?size=512`, no `size`, `…&name=x&lossless=true`, and `https://cdn.discordapp.com/stickers/<apng id>.png?size=160` **all returned the identical 984 455-byte PNG, 320×320, `acTL` 50 frames, content-type `image/png`**. So `size` is ignored on both hosts (this matches the docs: "In the case of the Default User Avatar and Sticker endpoints, the size of images returned is constant with the "size" querystring parameter being ignored", `reference.mdx:394`) and an APNG sticker is **animated through the `.png` URL** on both hosts (docs: "the sticker will be available as PNG if its `format_type` is `PNG` or `APNG`, GIF if its `format_type` is `GIF`, and as Lottie if its `format_type` is `LOTTIE`", `:396`; "Sticker GIFs do not use the CDN base URL, and can be accessed at `https://media.discordapp.net/stickers/<sticker_id>.gif`", `:401`).
- Chunk layout of that file: `IHDR(320,320, 8-bit, colour type 6 = RGBA)`, `sRGB`, `acTL(num_frames 50, num_plays 0)`, `fcTL`, **`IDAT` (the default image is the first animation frame)**, then `fcTL`/`fdAT` pairs; **frames are sub-rectangles** (e.g. `w=242 h=246 x=66 y=53`); every `fcTL` has `delay_num 0, delay_den 1000` (→ 0 ms → Vencord's rule makes it 100 ms → GIF delay 10 cs); `dispose_op`: 40 × NONE, 7 × PREVIOUS (2) (+3 × NONE with `blend_op` OVER (1)); `blend_op`: 47 × SOURCE (0), 3 × OVER (1). So the PREVIOUS and OVER paths **do occur in real stickers**.
- **`https://media.discordapp.net/stickers/<standard lottie id>.png?size=160` → 404 (empty body)**; `https://cdn.discordapp.com/stickers/<same id>.png` → 404 (XML); `….json` → 200 `application/json` (291 805 bytes). So a Lottie sticker linked as `.png` renders nothing. (A *guild* Lottie sticker is [G] the same; guild Lottie uploads need the guild to be `VERIFIED` and/or `PARTNERED`, `sticker.mdx:156`, so they exist but are rare.)
- Docs, sticker object (`sticker.mdx:14-29`): `id`, `pack_id?` (standard only), `name`, `description`, `tags`, `type` (1 STANDARD, 2 GUILD), `format_type` (1 PNG, 2 APNG, 3 LOTTIE, 4 GIF), `available?` ("whether this guild sticker can be used, may be false due to loss of Server Boosts"), `guild_id?`. Guild sticker upload: "must be a PNG, APNG, GIF, or Lottie JSON file, max 512 KiB" (`:171`).
- A GIF-format (4) sticker was not probed (no public id): `…/stickers/<id>.gif` on `media.discordapp.net` per the docs. [G that `size` is also ignored there]

## 8. Test vectors for the byte-exact part (gifenc: RGBA → GIF)
Generated with the **pinned gifenc** by calling exactly what Vencord calls. Run twice: against `src/` (all six files at commit `64842fc`) and against the **bundled `dist/gifenc.esm.js` at the same commit**; the outputs are byte-identical (compared with `cmp`). The script is a self-contained Node file (it needs only gifenc's files; no npm install); keep it in the vault so the vectors can be re-made:

```js
// vec.mjs  — node vec.mjs [outdir]   (import ./gifenc/index.js = src @64842fc, or ./gifenc_dist.mjs = dist @64842fc)
import { GIFEncoder, quantize, applyPalette } from "./gifenc/index.js";
import { createHash } from "node:crypto";
import { writeFileSync } from "node:fs";
const h = (u8) => createHash("sha256").update(u8).digest("hex").slice(0, 16);
function frame(w, h_, f, mode) {            // deterministic RGBA, integer maths only
  let s = (0x9e3779b9 ^ Math.imul(f, 7919)) >>> 0;
  const next = () => { s = (Math.imul(s, 1664525) + 1013904223) >>> 0; return s >>> 24; };
  const px = new Uint8Array(w * h_ * 4);
  for (let i = 0; i < w * h_; i++) {
    const x = i % w, y = (i / w) | 0;
    let r, g, b, a = 255;
    if (mode === "single") { r = 10; g = 200; b = 30; }
    else if (mode === "opaque") { r = Math.floor(x * 255 / (w - 1)) >> 3 << 3; g = (y * 5) & 255; b = next() & 0x3f; }
    else if ((x + 2 * y + f) % 7 === 0) { r = g = b = a = 0; }
    else if (mode === "few") { r = (x % 4) * 80; g = (y % 3) * 100; b = (f * 90) & 255; }
    else { r = Math.floor(x * 255 / (w - 1)); g = Math.floor(y * 255 / (h_ - 1)); b = (next() + f * 30) & 255;
           if ((x * 3 + y) % 11 === 0) a = next() & 255; }
    px[i * 4] = r; px[i * 4 + 1] = g; px[i * 4 + 2] = b; px[i * 4 + 3] = a;
  }
  return px;
}
function run(name, w, h_, n, mode, delays) {
  const gif = GIFEncoder(); const lines = [];
  for (let f = 0; f < n; f++) {
    const data = frame(w, h_, f, mode);
    const palette = quantize(data, 256);
    const index = applyPalette(data, palette);
    gif.writeFrame(index, w, h_, { transparent: true, palette, delay: delays[f] });
    lines.push(`  f${f}: rgba=${h(data)} palette(${palette.length})=${h(Uint8Array.from(palette.flat()))} p0=${palette[0]} index=${h(index)}`);
  }
  gif.finish(); const bytes = gif.bytes();
  console.log(`${name}: len=${bytes.length} sha256=${createHash("sha256").update(bytes).digest("hex")}`); console.log(lines.join("\n"));
  return bytes;
}
const out = process.argv[2];
[["V1 many 32x32 x1", 32, 32, 1, "many", [100]], ["V2 few 16x16 x3", 16, 16, 3, "few", [100, 33.3333, 1000]],
 ["V3 many 64x64 x2", 64, 64, 2, "many", [40, 250]], ["V4 many 100x100 x1 (one LZW table reset)", 100, 100, 1, "many", [100]],
 ["V5 opaque 24x24 x2 (no transparent pixel)", 24, 24, 2, "opaque", [100, 100]], ["V6 single colour 8x8 x2 (palette of 1, table size 2)", 8, 8, 2, "single", [100, 100]],
].forEach((v, i) => { const b = run(...v); if (out) writeFileSync(`${out}/v${i + 1}.gif`, b); });
```
(The RGBA frames are an LCG: `s = (0x9e3779b9 ^ (f*7919)) as u32; next() { s = s*1664525 + 1013904223 (wrapping u32); s >> 24 }`; `Math.imul` = wrapping `i32`/`u32` multiply. `Math.floor(x*255/(w-1))` is integer division of the non-negative product.)

Expected output (what the Rust port must reproduce; `rgba` / `palette` / `index` are 16-hex-digit prefixes of SHA-256 over the straight RGBA bytes, over the flattened palette bytes `r,g,b,r,g,b…`, and over the index bytes, so a mismatch shows **which stage diverged**):
```
V1 many 32x32 x1: len=1979 sha256=93b5d943473cb178c8111d15bf57d67dc008e27e482cf9494e13c615e1300adb
  f0: rgba=205bdf8c0011a209 palette(256)=da1d9e8a0a036a27 p0=0,0,0 index=4a935d7273b7437d
V2 few 16x16 x3: len=635 sha256=ff7792f88b4db076f92efed8f9e7092e9a44a9492dfe9f6f4f947f521e3bc1de
  f0: rgba=8baca4243b0bcd3f palette(12)=ceffc09a22c7da6f p0=0,0,0 index=2eb630bf9667b435
  f1: rgba=0356b492cc6a07e8 palette(13)=077fb0b832183883 p0=0,0,0 index=2522f17ac3132d5e
  f2: rgba=806b7722664c2189 palette(13)=ac246c1c1aa060be p0=0,0,0 index=dba29850a0371aa9
V3 many 64x64 x2: len=9999 sha256=314130e2089de1768a31be9e4f9678ff023eee079e08c60fcd427211b5cd21ca
  f0: rgba=f29689bcca0428e2 palette(256)=40adafff15b3bbdd p0=0,0,0 index=06f6fcaaa8681149
  f1: rgba=2d6f77cd6eea488e palette(256)=d6117a432aef9ef1 p0=0,0,0 index=112974733220fb87
V4 many 100x100 x1 (one LZW table reset): len=9779 sha256=a1ced11b06d7c4581a812546a71b07143452daf2d559de274d9024ba59e2f43d
  f0: rgba=afcddf2827810152 palette(256)=856bb18317cdf55b p0=3,3,5 index=9a908d0d9a440a49
V5 opaque 24x24 x2 (no transparent pixel): len=2874 sha256=80586c9871060f5f62c4558961e254f146858161c12a16571db9b07676582dc3
  f0: rgba=e7b92e05454fc1fe palette(256)=27023dadc2c7d839 p0=0,3,2 index=22915fa59b3b636e
  f1: rgba=62c4e87b2f5c8587 palette(256)=50a6df5139ef9d6a p0=0,6,44 index=a52efabe7b61527e
V6 single colour 8x8 x2 (palette of 1, table size 2): len=117 sha256=bf82b6a20517d2b62cdc1d7a91f35b420180443d755dc78ae419bb437fdb9633
  f0: rgba=adb87b02c2ec284e palette(1)=990bf275078b7569 p0=10,200,30 index=f5a5fd42d16a2030
  f1: rgba=adb87b02c2ec284e palette(1)=990bf275078b7569 p0=10,200,30 index=f5a5fd42d16a2030
```
What each vector covers: V1 many colours + transparent + semi-transparent (merge path, 256 colours, table size 8); V2 fewer than 256 bins (no merge), 12-13 colours (table size 4, 16 entries, zero padded), delays 100 / 33.3333 / 1000 ms (→ GCE `0a`, `03`, `64`), local colour tables on frames 2-3; V3 two 256-colour frames; V4 10 000 pixels, **one LZW table reset** (counted by instrumenting a copy of `lzwEncode.js`: 0 resets in V1-V3, 1 in V4); V5 no transparent pixel, near-black opaque pixels land on index 0 (2 pixels in frame 0); V6 palette of 1 colour (table size 2 → LSD `0xF0`, 2-entry zero-padded table) and an LZW run of equal pixels.
Facts read off the files (V2 structure, bytes): header `47 49 46 38 39 61`, LSD `10 00 10 00 f3 00 00`, then the GCT (16 entries = 48 bytes), then `21 ff 0b 4e 45 54 53 43 41 50 45 32 2e 30 03 01 00 00 00`, frame 1 GCE `21 f9 04 09 0a 00 00 00` + image descriptor `2c 00 00 00 00 10 00 10 00 00` (flags 0 = global table); frame 2 GCE `21 f9 04 09 03 00 00 00` + descriptor `… 83` (local table, size field 3 → 16 entries) + 48 bytes of table + `08` + sub-blocks; ends `… 00 3b`.
In **V4**: of 1 432 transparent pixels only 1 429 land on index 0 (`palette[0] = 3,3,5`); in **V5** (no transparent pixel at all) 2 opaque pixels land on index 0 and will be shown transparent.

**Where byte-equality ends.** Section 4-6 are exact given the same straight-RGBA8 canvas. The canvas stage (decode of each APNG frame by Chromium, bilinear/AA scaling by Skia, the premultiplied 8-bit round trip, `getImageData` un-premultiply rounding) is **Chromium's and cannot be reproduced bit for bit** from Vencord's source; a Rust rasteriser can only be made visually equal (and exact in simple cases, e.g. fully opaque 2×2 box averages). So the contract for the Rust port is: **identical bytes from RGBA onward (test with the vectors), a faithful emulation of the canvas rules before that** (section 3c), judged on screen against a sticker sent from Vencord (e.g. the "Cursed" sticker, 50 frames).

## 9. What a Rust port needs
- **GIF/quantize**: hand-port `pnnquant2.js` (rgb565 path only), `palettize.js` `applyPalette` (rgb565 path), `index.js` `writeFrame` and `lzwEncode.js`. ~250 lines. **Do not use `weezl`**: `weezl-0.1.12` is in `~/.cargo/registry/src` but **not in `Cargo.lock`**, and a general LZW encoder would not reproduce gifenc's code-table growth/reset rule, hash-based code assignment and 254-byte blocks; and the `gif` crate is not available offline. [V `Cargo.lock` grep; G on weezl's output]
- **APNG decoding**: `png` **0.18.1** is in `Cargo.lock` (line 527) and `~/.cargo/registry/src/*/png-0.18.1`, but only because `crates/xtask` depends on `image` (features `png`); **`crates/vinny` and `crates/loader` do not depend on it yet**, so adding `png = "0.18"` to the crate that decodes (a dependency addition, builds offline from the registry cache, but changes `Cargo.lock` dependency edges) is the main session's call. It can decode APNG: `Decoder::new(BufReader)`, `reader.info().animation_control` (`num_frames`, `num_plays`), `reader.next_frame_info()` → `&FrameControl { sequence_number, width, height, x_offset, y_offset, delay_num: u16, delay_den: u16, dispose_op: DisposeOp::{None,Background,Previous}, blend_op: BlendOp::{Source,Over} }`, `reader.next_frame(&mut buf)` → each sub-image **raw, not composited** (the docs say so explicitly: "decodes raw subframes that need to be mixed according to blend-op and dispose-op by the caller") (`decoder/mod.rs:341-416`). Details a port must handle: (1) **default image**: if no `fcTL` precedes `IDAT`, `png` counts the `IDAT` as an *extra* first frame (`decoder/mod.rs:229-241`); Vencord ignores such an `IDAT`, so skip the first decoded frame in that case (`reader.info().frame_control.is_none()` after the first `next_frame`); (2) set `Transformations::EXPAND` (palette/low-bit/tRNS → 8-bit with alpha) and `STRIP_16` (16 → 8 bit) so the output is 8-bit, then convert **grey / grey+alpha / RGB / RGBA** yourself to RGBA8 (the default `IDENTITY` transform does none of this; `EXPAND` does not turn grey into RGB); Chromium's colour management for `gAMA`/`iCCP`/`sRGB`/`cHRM` is **not** replicated by `png` (the sample sticker has only `sRGB`, so no conversion happens) [G]; (3) `delay_den == 0` → 100, delay ms = `1000·num/den` as f64, `≤ 10` → 100 (mirror `apng.ts:124-129`), not the `png` crate's own delay helpers; (4) reject (cancel the send) when there is no `acTL`, as `parseAPNG` does; (5) CRC and chunk-order errors: the `png` crate is **stricter** than `parseChunks` (which never checks a CRC); a sticker `png` refuses but Chromium accepts is an edge case [G].
- **Canvas emulation**: premultiplied RGBA8 `res×res` buffer; `scale = res / max(IHDR w, IHDR h)`; per-frame steps of section 3c in this order; `getImageData` un-premultiply; keep the unscaled `getImageData`/`putImageData` quirk behind a constant. Bilinear resample with the scale (dest-pixel-centre mapping) for `drawImage`, rectangle clear with the scaled rectangle.
- **Message plumbing** (the Phoenix side is the other agents' job): the hook needs, at send time, the sticker id list (first element, and the ability to empty it), the message text (append the link), the **attachments list** (append one GIF: file name `<id>.gif`, MIME `image/gif`) and the count of files already in the draft (≥ 10 → Discord's own error), and facts: `premium_type` as a number (not just "has Nitro"), `USE_EXTERNAL_STICKERS`, `ATTACH_FILES`, `EMBED_LINKS` for the destination channel (true in DMs), the selected guild id, the sticker's `{format_type, available, guild_id, pack_id presence, name}`.
- **Vinny's existing `link_for` / settings are not enough for stickers**: it builds `name=` without URL-encoding (fine for emoji names, `\w+`, wrong for sticker names), has no `$`-pattern handling in the `{{NAME}}` replacement (JS `replaceAll` quirk, section 1d), and no `stickerSize`/`enableStickerBypass` options.

## 10. Which surfaces reach the pre-send listener
**What the source proves [V]**: the only place Vencord installs the pre-send hook is the patch on the module containing `.handleSendMessage,onResize:` (`_api/messageEvents.ts:30-40`): in the `…channel:X}).then(` continuation of the **message composer's send handler**, right after `let M = parse(content, …)` and `.getSendMessageOptions({… uploads: U …})`. It calls `Vencord.Api.MessageEvents._handlePreSend(channel.id, parsedMessage, options, props)` and, if it returns true, `return {shouldClear:false, shouldRefocus:true}`. So **anything that goes through that composer function reaches the listener, and anything that calls Discord's send action directly does not**. The type `SendMessageProps` carries `hasStickers`, `hasAttachments`, `type` (`me.ts:35-41`) and the listener reads `props?.type?.drafts?.type` with a `ChannelMessage` fallback, which shows the same composer handler also serves other draft types (thread creation, forward, scheduled …). [V]
**Surfaces that bypass it [V, from Vencord's own code]**: `MessageActions._sendMessage(channelId, msg, options)` (what `GreetStickerPicker` calls for multi-greets / "Normal Message" mode, `greetStickerPicker/index.tsx:42-60`), `MessageActions.sendGreetMessage(channelId, stickerId, options)` (the single "Wave to say hi!" greet), and `sendMessage()` in `utils/discord.tsx:146` (used by plugins; it builds `options.stickerIds`). None of them passes through `_handlePreSend`, so **a fake sticker sent through any of those is never converted**; the sticker goes out as a normal sticker and the server refuses it if you may not use it. Greet stickers are standard stickers, which FakeNitro skips anyway (`pack_id`).
**Not provable from Vencord's source, all [G]**: which of the sticker picker click, the sticker suggestions in the autocomplete popup ("sticker suggestions" while typing `:`), the sticker button in the expression picker, replies, threads and forum posts use the composer send handler or `_sendMessage` directly. What speaks for "the picker click goes through the composer": Vencord's own bug reports describe the picker flow working (#2173 is about the picker's own lock state, #3691 about Enter re-inserting a sticker after a cancelled send), the listener reads `options.stickerIds` and `props.hasStickers` exists, and Discord (since 2022) stages a sticker in the composer's draft (a chip above the text box) and sends it with the text on Enter [G]. What speaks for "sticker autocomplete / some quick-send paths skip it": Discord's quick actions (greet, sticker suggestions that send immediately [G]) historically call the send action directly; no Vencord issue mentions suggestions, forums or replies in connection with the sticker bypass, so **there is no evidence either way**; replies and threads use the same composer component with a different `messageReference` / `props.type` [G]. The main session should decide from Phoenix: wherever Phoenix has one send path the port gets all of them for free, and the difference list is "Vencord: composer path only".

## 11. Edge cases
1. **Sticker plus message text**: the link branch appends after the text: `"hello"` + `" "` + `[name](url)`; text ending with whitespace gets no extra space; empty text: just the link. The APNG branch leaves the text as is and adds the file. [V]
2. **Sticker plus files**: the APNG GIF is **added to** the draft's files (`[...(attachmentsToUpload ?? []), new CloudUpload]`, then merged with the draft uploads by the patch) → one more attachment; if the draft already has `>= 10` uploads Discord's error appears and nothing is sent. The link branch ignores files. [V]
3. **Replies**: nothing in the listener looks at `messageReference`; replies are handled by whatever surface sends them. If the reply goes through the composer (a reply is a composer send with `messageReference`), the conversion is the same. [V that the code ignores it, G on the surface]
4. **DMs and group DMs**: `hasPermission` → true for private channels, so External Stickers, Attach Files and Embed Links are always "yes"; `guildId` is `undefined` so "own server" never matches. Result: a **Nitro (2) or Basic (3)** user's guild sticker in a DM is **left alone** (sent as a real sticker); a user without Nitro / with Classic gets a **link** (or the GIF for APNG); an `available:false` sticker is always bypassed. No embed dialog in DMs even without Nitro. [V]
5. **A Lottie sticker that isn't standard**: can exist (guild stickers may be Lottie if the guild is VERIFIED/PARTNERED, `sticker.mdx:156`; `format_type 3`). It falls in the **link branch** with a `.png` URL that **404s** for standard Lottie stickers (live) → [G] the same for guild ones → the message shows an unrenderable link. Vencord has no Lottie handling. A *standard* Lottie sticker (`pack_id`) is skipped before any of this. [V + live]
6. **An unavailable sticker of this server** (`available === false`, server lost a boost level): step 6 does **not** let it through even though `guild_id === guildId`, so it is bypassed like a foreign one: APNG → GIF built from the CDN file, others → link. Patch P2 makes the picker offer it. [V]
7. **Several stickers in `stickerIds`**: only `[0]` is inspected; if it is bypassed **all** ids are dropped (`length = 0`), so ids `[1…]` are lost silently; if `[0]` is a standard sticker (`pack_id`) or allowed, **nothing** is changed for any of them. The composer holds one sticker at a time [G], so this only matters on code paths that pass several (greet "multi" sends one at a time via `_sendMessage`, which skips the listener). [V]
8. **Failed fetch / non-APNG file / decode error / timeout**: `{cancel: true}`, no message, no toast; the draft stays. A **stalled `fetch` has no timeout** (the send simply never completes). [V]
9. **`enableStickerBypass` on, `enableEmojiBypass` off**: the listener still runs; the emoji loop is skipped; the "Hold on!" check still applies to sticker links. [V]
10. **Standard (pack) sticker with `available:false`** (hypothetical): skipped by the `pack_id` rule first. [V]
11. **The pack-sticker rule and Nitro**: Discord made standard stickers free ("Discord Stickers are now free", #1184); that is why the `pack_id` check exists. [V]
12. **Link-branch sticker whose name contains `]`, `)` or `$`**: not escaped for markdown; `$` patterns are expanded in the link text (section 1d). [V]

## 12. Differences to expect in Vinny (for the main session; Phoenix-side items belong to the other agents)
1. **Not built at all**: stickers, the two patches (Phoenix equivalents: "may use this sticker" and "sendability / available"), the APNG→GIF encoder, canvas emulation, the dialogs.
2. **No Chromium canvas**: the GIF's pixels can only be made visually equal; the bytes from RGBA onward can be exact (vectors in section 8).
3. **No way to show the two "Hold on!" dialogs** in the native client unless Phoenix's own modals can be driven (the emoji note says a native "Hold Up!" card exists but is not wired); the "attach files" dialog and the embed dialog need the same facility. (Built 2026-12-18 with Vinny's own dialog: [[Research/FakeNitro Hold On]].) Without it: the attach-files case must refuse (cancel) and the embed case follows the emoji rule (drop unless `disableEmbedPermissionCheck`), both silently, and both are differences to write down.
4. **Size of the work in the send hook**: appending an attachment (a file Vinny builds in memory) and emptying the sticker id list both need Phoenix's send request, not just the text.
5. **`stickerSize` default 160 and `.png` URL for APNG/PNG/Lottie, `.gif` for GIF, host `media.discordapp.net`**: copy as is.
6. **Premium type** must be the raw value (`> 1`), not Vinny's emoji `nitro = premium > 0`.
7. **Selected guild vs destination guild** (same difference as the emoji part: Vencord uses the *selected* channel's guild, `fn:537`).
8. **Vencord quirks to keep or decide on** (owner decides): the unscaled `getImageData`/`putImageData` (dispose PREVIOUS), transparent index always 0 (near-black opaque pixels become transparent), `Math.round` delay, APNG default image ignored, 404 → silent cancel, Lottie link 404, only `[0]` examined / all dropped, Basic counts as Nitro, `$`-pattern expansion, no markdown escaping, no fetch timeout.
