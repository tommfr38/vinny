# FakeNitro's emoji picker: what Vencord does

Written 2026-12-18 by Agent C (Sonnet), part of [[Log/2026-12-18]]. Owner's rule: [[Master Prompt]] (match Vencord 1:1, write every difference down). Vinny's side: [[Research/Message Send]] ("What Discord does with an emoji you can't use"), and the notes by Agents A and B (`Research/FakeNitro Picker.md`, `Research/FakeNitro Picker UI.md`).

**Tags.** [V] = read in source (file and line), [G] = guess. Vencord is open source, **Discord's own web code is not**: it is only known from what Vencord's regexes and comments reveal. So everything about what a Discord function does *inside* is [G] unless a regex proves it.

**Source read.** `Vendicated/Vencord`, `src/plugins/fakeNitro/index.tsx`, blob `466758f`, on `main` at `6955774` (read 2026-12-18). Line numbers below are that file (`fn:NNN`). Also its commit history, issues #427, #897, #1424, #2897, #4239, #4872, PR #2901, `packages/discord-types/enums/misc.ts`, `src/webpack/patchWebpack.ts`, `src/api/MessageEvents.ts`, `src/plugins/_api/messageEvents.ts`.

## 0. The idea in four lines
1. Discord's picker, autocomplete and `:name:` conversion all ask one function, `getEmojiUnavailableReason({emoji, channel, intention, …})`. It returns `null` (usable) or a reason (`DISALLOW_EXTERNAL`, `GUILD_SUBSCRIPTION_UNAVAILABLE`, `PREMIUM_LOCKED`, …). [G] for "all of them ask it"; the reasons are named in the regexes [V fn:350-380].
2. Vencord patches that one function so that, **only when the intention is CHAT or GUILD_STICKER_RELATED_EMOJI**, four of its refusals no longer fire. [V fn:70, fn:349-380]
3. A second patch makes Discord's `isUnusableRoleSubscriptionEmoji` say "usable" to every Discord caller, for every intention. [V fn:381-388]
4. Nothing is sent as an emoji that Discord's server would refuse: the send listener (`canUseEmote`) turns each emoji you really can't use into a link. [V fn:798-930]

## 1. Patch by patch (emoji only)
Vencord replaces text in Discord's minified module: a string `match` replaces the **first** occurrence only, a regex without `g` too [V patchWebpack.ts:537 `patchedCode.replace(match, replace)`]. A `group: true` patch is **all or nothing**: if one replacement matches nothing or throws, the whole group is undone [V patchWebpack.ts:566, :605].

The intention numbers Vencord uses (FakeNitro's own enum, fn:55-68): REACTION 0, STATUS 1, COMMUNITY_CONTENT 2, **CHAT 3**, **GUILD_STICKER_RELATED_EMOJI 4**, GUILD_ROLE_BENEFIT_EMOJI 5, COMMUNITY_CONTENT_ONLY 6, SOUNDBOARD 7, VOICE_CHANNEL_TOPIC 8, GIFT 9, AUTO_SUGGESTION 10, POLLS 11. Vencord's shared enum (`discord-types/enums/misc.ts:18-35`) has no COMMUNITY_CONTENT_ONLY and so numbers everything after 5 one lower (SOUNDBOARD 6 … POLLS 10, then PROFILE 11, MESSAGE_CONFETTI 12, GUILD_PROFILE 13, CHANNEL_NAME 14, DEFAULT_REACT_EMOJI 15). Both agree on 0-5. The two lists disagree from 6, so FakeNitro's list may be stale for the later ones, which does not matter because it only ever uses 3 and 4. [V]

### 1a. Group `find: ".GUILD_SUBSCRIPTION_UNAVAILABLE;"`, predicate `enableEmojiBypass` (fn:349-380)
This finds `getEmojiUnavailableReason`. Five replacements:

| # | match (what it finds) | replace | Discord behaviour changed |
|---|---|---|---|
| 1 | right after the first `;` that follows `.USE_EXTERNAL_EMOJIS`, provided `intention:X` appears earlier in the function (the destructured parameter) | `const fakeNitroIntention=X;` | no change; just a local copy of the intention for the next four |
| 2 | `&&!a&&!b` right before `)return …DISALLOW_EXTERNAL;` | appends `&&![3,4].includes(fakeNitroIntention)` | **`DISALLOW_EXTERNAL` is no longer returned** for CHAT/4. That is the refusal for "an emoji from another server and you may not use external emoji here". The last `!b` was `canUseExternal` in the older regex (fn history 0ba3e9f). So: **missing "Use External Emoji" no longer blocks.** [V text] [G exact meaning of `a`] |
| 3 | `!x.available` right before `)return …GUILD_SUBSCRIPTION_UNAVAILABLE;` | appends `&&![3,4].includes(…)` | **`GUILD_SUBSCRIPTION_UNAVAILABLE` is no longer returned**: emoji of a server whose boost level fell, or over the slot limit (`available:false`), are pickable. (Added in #1184 after issue #897: before it, "they do not show up when trying to type them in the message input" [V issue 897]). |
| 4 | `canUseEmojisEverywhere(user)` directly after `!(x\|\|` | wraps to `(canUseEmojisEverywhere(user)\|\|[3,4].includes(…))` | the "needs Nitro for an emoji from another server" check (`PREMIUM_LOCKED`) passes for CHAT/4. (Written `&&!` first, wrong, fixed to `\|\|` in `ada5cfe` "ACTUALLY fix emojis".) [V] |
| 5 | `canUseAnimatedEmojis(user)` directly after `\|\|` | wraps to `(canUseAnimatedEmojis(user)\|\|[3,4].includes(…))` | the "animated emoji needs Nitro" check passes for CHAT/4. [V] |

**Intentions that get the lift: 3 (CHAT) and 4 (GUILD_STICKER_RELATED_EMOJI), nothing else.** For every other intention all five conditions are unchanged, so they behave as without the plugin. [V fn:70]
**Reasons it does not touch:** `ONLY_GUILD_EMOJIS_ALLOWED` (the "only this server's emoji" rule that some intentions apply; not in any regex) and any other reason. [V: not in the patch] Which intentions return it is [G].
Why 4 is in the list: Vencord never says. It is the emoji you attach to a *guild sticker* (the sticker-upload modal) [G]. Whether Phoenix has anything like it is for Agents A/B.

**Before the 2024-05 rewrite** (`0c50e15`): Vencord also patched `canUseEmojisEverywhere`/`canUseAnimatedEmojis` themselves to take an intention and answer true for "no intention given" (`fakeNitroIntention==null`). That is gone; today only the reason function is patched, and callers of those two Nitro checks elsewhere are untouched. [V history]

### 1b. `find: ".getUserIsAdmin("`, **no predicate** (fn:381-388)
- Match `(function(a,b)){…getUserIsAdmin(…return!1}` (within 250 chars). Replace: the function gets a **third parameter** `fakeNitroOriginal` and starts with `if(!fakeNitroOriginal)return false;`, then the original body.
- The function is Discord's `isUnusableRoleSubscriptionEmoji(emoji, guildId)`: "this emoji belongs to a role subscription you don't have (and you aren't the server admin)". [G from the name and from `getUserIsAdmin`; the plugin's own use at fn:802 confirms the meaning: `if (isUnusable…(e, guildId, true)) return false`]
- So: **every Discord caller (two arguments) gets `false` = "not unusable" = usable, for every intention** (reactions, status, soundboard, everything). Only FakeNitro's own call (`fn:802`, third argument `true`) runs the real check. So Discord's own role-subscription refusals (Vinny's 4 and 5) should never come out of the UI any more. [G: that the reason function is the only caller; the patch itself is [V]]
- History: first version (`5d049534`, May 2024) did the same by replacing the export; rewritten `d0704223` (June 2024) as the current form.
- **No predicate means it is on whenever FakeNitro is on, even with `enableEmojiBypass` off.** Then Discord's UI offers role-subscription emoji as usable everywhere, while the send listener does nothing (the settings guard `fn:901`: `if (s.enableEmojiBypass)`), so such an emoji goes out as `<:name:id>` raw and Discord's server decides. [V code, G server result]
- **What literal 1:1 means:** role-subscription locks are lifted for **every intention** and **regardless of `enableEmojiBypass`** (it is on whenever FakeNitro is on). [V] That is Vencord's behaviour; whether it is intended is [G]: every other emoji patch has a predicate, so a forgotten one is likely, and #427 wanted reactions to stay locked.
- **Recommendation (a deviation the owner chooses):** lift role-subscription locks only for chat intentions and only with `enableEmojiBypass`. Not a [[Decisions]] D25 matter (1b is switched off together with the plugin); it is about not changing Discord where Vencord's own author did not mean to. If the owner wants literal 1:1, drop both conditions.

### 1c. `find: '.getByName("fork_and_knife")'`, predicate `enableEmojiBypass`, match `".CHAT"` → `".STATUS"` (fn:340-348)
- Which module: the one that builds the **emoji picker you get inside a voice call** (the "VC reactions" of issue #2897). The same module holds the profile popout with `targetUserId`, which ShowConnections patches too ("Same as FakeNitro", `showConnections/index.tsx` second patch) [V]. `fork_and_knife` is the default emoji name of that module [G].
- Why: the voice-call picker called the reason function with intention CHAT. After FakeNitro's patch it therefore showed locked emoji as usable, but **a voice-call reaction cannot be a fake emoji** (nothing is sent as a message, so nothing can turn into a link). Issue #2897: "FakeNitro incorrectly shows the vc emojis as useable when they aren't … it won't work". [V]
- Fix (PR #2901, 2024-09-23): "the intentions for `STATUS` seem to be the same as `CHAT`, and fake nitro doesn't patch `STATUS`". So the first `.CHAT` in that module is switched to `.STATUS`: same lock rules as chat, but **not** lifted. (History [V]: `d7cbe270`, 2024-09-23, found the module with `find: "emojiItemDisabled]"` and `match: /CHAT/`; `575421f4` "fix everything" (2026-01-24) re-targeted the **same patch** to `.getByName("fork_and_knife")` and `".CHAT"`, with the same comment and predicate; `66562976` only moved it. Why the find string changed is [G]: Discord's code changed.) The tag for "voice-call picker": it rests on that comment, issue #2897 and PR #2901 [V], not on seeing the module. ShowConnections' `targetUserId` patch sits in the same module [V], so the module also builds a user popout, probably the one you get from a voice-call participant [G].
- Result in Vencord: voice-call picker = locked like for a user without the plugin. First occurrence only [V patchWebpack.ts:537], so any second `.CHAT` in that module stays.

## 2. What is pickable, what stays locked
"Pickable" = Discord's own UI treats it as usable. Assumes the emoji is listed at all (Discord lists emoji from servers you are in, plus recents/favourites) [G]. "Locked" = the way Discord shows it without the plugin.

| surface (intention) | Vencord with enableEmojiBypass on |
|---|---|
| chat message box picker (CHAT 3) | every custom emoji pickable: other-server static and animated, own-server animated, `available:false`, no "Use External Emoji", no Nitro [V] |
| chat autocomplete `:na…`, and typed `:name:` (CHAT 3 [G]) | same as picker: formerly locked ones are offered and converted to `<:name:id>` [V issue 897; G that autocomplete asks with CHAT] |
| edit-message box picker (CHAT 3 [G]) | same as the box. The edit has its own listener (section 3) [V] |
| sticker-related emoji (4) | lifted as chat [V fn:70] |
| reactions, super reactions (REACTION 0) | locked [V fn:70; #427 "should be fixed now"] for the external, Nitro, animated and unavailable refusals. Only the role-subscription refusal is lifted (1b) [V]; the other refusals still apply to such an emoji [G] |
| custom status (STATUS 1) | locked, role-sub usable (1b) |
| voice-call picker | locked (1c); role-subscription refusal alone lifted |
| soundboard sound emoji (SOUNDBOARD) | locked (role-subscription refusal alone lifted). (The separate soundboard patch fn:527-534 unlocks the *sounds*, not emoji.) |
| polls, voice channel status/topic, gift, auto-suggestion, profile, others | locked (role-subscription refusal alone lifted) |
| community-content-only / role-benefit intentions (2, 5, 6) | locked; they may also answer `ONLY_GUILD_EMOJIS_ALLOWED`, which is never patched [G] |

Locked-or-not does not depend on the user's Nitro or permissions in Vencord: the patch lifts DISALLOW_EXTERNAL, UNAVAILABLE, PREMIUM_LOCKED for CHAT/4 **for everybody**. Without the plugin: Nitro + "Use External Emoji" → other-server emoji already unlocked; no Nitro → other-server and animated locked (`PREMIUM_LOCKED`); no permission → `DISALLOW_EXTERNAL` for everyone, Nitro or not; `available:false` → locked for all. [G, from the names]

## 3. After picking, what is in the box, and what gets sent
**In the box.** Discord's own behaviour, untouched [G]: a picked or autocompleted usable emoji becomes an emoji chip, serialised on send as `<:name:id>` / `<a:name:id>`. A typed `:name:` is turned into that form by Discord's parser **only if it considers the emoji usable**, otherwise it stays literal `:name:` and the emoji lands in `invalidEmojis`. That is why the picker patch is needed at all: with the patch, Discord's parser itself fills `validNonShortcutEmojis` with the formerly refused ones. [G; the field names are Vencord's `MessageObject` type, `api/MessageEvents.ts`: `content`, `validNonShortcutEmojis`, `invalidEmojis`, `tts`]

**Listener plumbing.** `MessageEventsAPI` (a separate plugin FakeNitro depends on, fn:306) patches the send function so that, **after Discord has parsed the text and before it sends**, `_handlePreSend(channelId, parsedMessage, options, props)` runs. If a listener returns `{cancel:true}` the send is dropped with `{shouldClear:false, shouldRefocus:true}` (box keeps its text) [V `_api/messageEvents.ts`]. Same for edit with `_handlePreEdit`. Vinny has no such dependency (D25).

**Send listener** (`start()`, fn:816-930; not registered at all if both `enableEmojiBypass` and `enableStickerBypass` were off when it started):
0. Role-restricted emoji: **nothing in Vencord looks at `emoji.roles` except for managed (Twitch) emoji** (`fn:804-808`), and no regex touches a role check. A non-managed emoji limited to a role you lack is therefore treated by `canUseEmote` like any other (with Nitro, or static in its own server: kept as an emoji and sent raw). Whether Discord's web picker even lists it as usable is [G] (the web keeps usability per server in `GuildEmojis.isUsable`, `discord-types EmojiStore.d.ts`, not in the reason function). Phoenix's answer 0 also means "a role you lack": the hook must not lift that part, or the picker offers an emoji nothing turns into a link.
1. Sticker part first (not covered here).
2. `if (s.enableEmojiBypass)` (read live): `for (emoji of messageObj.validNonShortcutEmojis)`: `if (canUseEmote(emoji, channelId)) continue;` else `hasBypass = true`, build `<a?:originalName||name:id>` and replace **its first occurrence** in `messageObj.content` with the link. [V fn:901-921]
   - link: `new URL(IconUtils.getEmojiURL({id, animated, size}))` + `size`, `name` (= `emoji.name`, the disambiguated name if two servers have the same name), `lossless=true` [V fn:910-913]; `animated=true` is read back on display as `params.get("animated")` [V fn:242], so the URL carries it [G how: from Discord's `getEmojiURL` for animated webp, history `4c8a7342`].
   - text: `useHyperLinks` ? `[linkText](url)` : bare url; `linkText = hyperLinkText.replaceAll("{{NAME}}", emoji.name)`; a space is added on a side only if the neighbouring character is not whitespace and exists (`getWordBoundary`, fn:272-274). [V]
   - Only the first occurrence per list entry. Two copies of one emoji work only if Discord lists it twice in `validNonShortcutEmojis` [V string-replace; G list behaviour]. **Test it.**
3. The "Hold on!" check (section 4). Then `{cancel:false}`.

**`canUseEmote(e, channelId)`** (fn:798-814), in this order. This replaced Discord's reason function in the send listener (older versions had inline checks, `b158cec`):
1. `e.type === 0` (unicode): usable. (`6547cc1` fixed it trying to convert unicode emoji.)
2. `e.available === false`: **link**.
3. `isUnusableRoleSubscriptionEmoji(e, this.guildId, true)` (the original check): **link**.
4. `e.managed && e.guildId`: `isUsableTwitchSubEmote = e.roles.some(r => myRoles.includes(r))` (your roles in that emoji's server). (`bbf43c3`, issue #2499.)
5. If `canUseEmotes` (`premiumType > 0`: Classic 1, Nitro 2, Basic 3 all count; fn:541-543) **or** it is a usable Twitch emote: usable iff `e.guildId === this.guildId || hasExternalEmojiPerms(channelId)`.
6. Otherwise (no Nitro): usable iff `!e.animated && e.guildId === this.guildId`.
`this.guildId` is the guild of the **currently selected channel** (`getCurrentGuild()`, fn:537-539, `utils/discord.tsx:90`), not of the channel the message goes to. In a DM it is `undefined`, so nothing matches "same server" there. [V]
`hasPermission` (fn:259-265): no channel or a **private channel (DM and group DM) → true**, else `PermissionStore.can(permission, channel)`. [V; that `isPrivate()` covers group DMs is [G]]

**Edit listener** (fn:932-963): if `enableEmojiBypass` is off, nothing. Otherwise it runs a regex over the text, `(?<!\\)<a?:\w+:(\d+)>` (all occurrences, skips an escaped `\<`), looks the id up in `EmojiStore.getCustomEmojiById`; **unknown emoji (not in the store: left server, unloaded) are left as they are**; usable ones too; the rest become links the same way (name from the store, not the disambiguated one). It works on text already in the message, so pasted `<:name:id>` is covered in edits. For sends, a pasted `<:name:id>` is only covered if Discord's parser lists it in `validNonShortcutEmojis` [G].

### Settings that matter (fn:88-157)
| setting | default | restart | does |
|---|---|---|---|
| `enableEmojiBypass` | on | **yes** | the picker patches (1a, 1c) and both listeners' emoji part. The patches only change at load; the listeners read it live. 1b ignores it. If it is off while `enableStickerBypass` is on the send listener still runs but skips emoji. |
| `emojiSize` | 48 | no | `size` of the link; options 16, 32, 48, 56, 64, 96, 128, 160, 256, 512, 1024 |
| `transformEmojis` | on | yes | **display** only: shows such a link as an emoji in messages (AST rewrite, notice in the emoji popout). Not part of the picker. Issue #4621: with it on, people saw a blank message when the transform failed. |
| `useHyperLinks` | on | no | `[text](url)` vs bare url |
| `hyperLinkText` | `{{NAME}}` | no | link text; `{{NAME}}` = emoji name |
| `disableEmbedPermissionCheck` | off | no | skip the "Hold on!" dialog |
| `transformCompoundSentence` | off | no | display only: also transform links inside longer messages |
| `enableStickerBypass`, `stickerSize`, `transformStickers`, `enableStreamQualityBypass` | on/160/on/on | partly | stickers and stream quality: out of scope |
No setting for "Nitro users too": with Nitro the plugin still turns an emoji into a link if you lack "Use External Emoji" (issue #4239: "yes if you don't have permission to use external emotes it will also send them as FakeNitro emoji"). [V]

## 4. The "Hold on!" dialog (emoji)
Shown by the send listener (fn:923-927) and the edit listener (fn:956-960) when **all three** hold:
1. at least one emoji (or one non-animated fake sticker) was just turned into a link (`hasBypass`), and
2. `disableEmbedPermissionCheck` is off, and
3. `!hasEmbedPerms(channelId)`: you lack "Embed Links" in that channel. **Never in a DM or group DM** (`hasPermission` is true there). [V]
It is shown once per message, however many emoji. Title **"Hold on!"**, text "You are trying to send/edit a message that contains a FakeNitro emoji or sticker, however you do not have permissions to embed links in the current channel. Are you sure you want to send this message? Your FakeNitro items will appear as a link only.", buttons **Send Anyway** / **Cancel**, and a checkbox bound to `disableEmbedPermissionCheck` (ticking it saves the setting for next time, even if you then cancel). Send Anyway → `resolve(true)`; any close → `resolve(false)` one tick later (the first resolve wins). Cancel → `{cancel:true}`: nothing is sent, the box keeps its text (and for an edit the edit stays open). [V fn:276-299]
It does **not** show when no emoji had to be converted, nor for unicode emoji (`6547cc1`, issue #2470), nor when the converted content has no link (never the case). A different modal ("Hold on!" with Cancel and OK, about attach-files permission) is for animated stickers only. [V fn:848-863]

## 5. What Vinny does differently (read against `crates/vinny/src/plugins/fake_nitro.rs`, called `rs:NNN`)
**Already the same as Vencord [V]:** `can_use` (rs:26-31) has the same order as `canUseEmote` except unicode (not in the text anyway): unavailable or role-subscription lock first → link; `nitro || usable Twitch` → `this_server || external`; else `!animated && this_server`. DM: server `None` never equals an emoji's server (rs:28). Edit tokens follow `(?<!\\)<a?:\w+:(\d+)>` incl. case-insensitive `a` and the escape (rs:57-85). Word boundary (rs:97), first-occurrence replace in the send path in the text as already changed (rs:137-143), all matches at once in the edit path (rs:149-166), unknown emoji untouched (rs:134, :155), `enableEmojiBypass` off → no hook at all (rs:197), the same defaults and sizes (rs:21-23, :186-193), unit tests that quote Vencord run in node (rs:231-232).

**Differences:**
1. **Picker, autocomplete, typed `:name:`: not built.** The whole of this note. Plan item 5 in [[Log/2026-12-18]].
2. **Role subscription (Phoenix 4/5).** The plan's hook leaves 4 and 5 alone, so a role-subscription emoji stays locked in Vinny's picker while Vencord offers it (1b) and then sends a link (`no_subscription`, rs:27). To pick it, the chat hook must answer usable for 4/5, while `emoji_facts.rs` still asks the original (it needs the real 4/5). See the recommendation in 1b: chat only and only with `enableEmojiBypass`, or literal. Owner decides. [V Vencord, G Phoenix path]
3. **Role-restricted (non-managed) emoji: Phoenix's 0 also means "a role you lack"** [[Research/Message Send]]. Vencord lifts nothing for roles (section 3, point 0). If the hook lifts every 0, the picker offers a role-limited emoji and Vinny's `can_use` has no fact for it (rs:26-31 only knows `managed`/`my_role`), so it goes out as an emoji and fails. Lift only the external-emoji part of 0 (Agent A's job).
4. **"What for" values are Phoenix's own** (3 = chat; compared against 2, 8, 0xe, 0xf per Message Send). Vencord bypasses CHAT and GUILD_STICKER_RELATED_EMOJI; whether Phoenix has the second is for Agents A/B. [G]
5. **Voice-call picker.** Vencord needs patch 1c because that picker asked with CHAT. Phoenix may use another value or none; if it shares chat's, the hook must exclude it by call site. [G, Agent B]
6. **Which server counts.** Vencord: the **selected** channel's (`fn:537`, `getCurrentGuild`). Vinny: the channel the message goes to (`facts.server`, rs:28; [[Research/Message Send]] "FakeNitro's facts"). Differs only when sending to a channel that is not the selected one (popout, voice chat). Vinny's is the more correct one; keep and note. [V]
7. **Duplicates.** Vencord walks Discord's `validNonShortcutEmojis` list, so a second copy of one emoji is only converted if the list has it twice (first-occurrence `String.replace`). Vinny walks every token in the text (rs:133), so each copy is converted. Vinny is the saner one; note it. [V Vinny, G Vencord list]
8. **Pasted `<:name:id>` on send.** Vencord depends on Discord's parser listing it; Vinny sees the text, so always. [G Vencord]
9. **Link URL.** Vinny: `https://cdn.discordapp.com/emojis/{id}.{gif|webp}?size=S&quality=lossless&name=N&lossless=true` (rs:102). Vencord: `IconUtils.getEmojiURL({id, animated, size})` plus `size`, `name`, `lossless` set (fn:910-913), and the display side accepts `.gif` or `animated=true` (fn:242). The exact string of Discord's `getEmojiURL` is not in Vencord's source (only used, fn:910), so equality with Vinny's `quality=lossless` is [G]; the vault's tests say they were compared by running Vencord in node (rs:231), taken as [G] here. Not part of the picker.
10. **Name in the link.** Vencord's send uses `emoji.name` (disambiguated `name~1` if two servers share a name) for link text and `name=`, but `originalName||name` to find the token (fn:908, :915); the edit uses the store's name. Vinny uses the fact's name for the link and the token's own for finding it (rs:138, :103): same split. [V]
11. **"Hold on!" dialog.** Built 2026-12-18, see [[Research/FakeNitro Hold On]]; what follows was the state before. Vinny drops the message (`Outcome::NoEmbedPermission` → `Verdict::Drop`, rs:114-118, :169, :174) with no dialog unless `disableEmbedPermissionCheck` is on; Vencord asks (Send Anyway / Cancel, checkbox). A native "Hold Up!" card exists but isn't wired ([[Research/Message Send]]), and can't serve an edit. The dialog would also not appear in a DM in Vencord; in Vinny `facts.embed` is true for DMs [V Message Send], so equal.
12. **Not ported at all** (rs:6-10): stickers, stream quality, themes, `transformEmojis` (draw a link as an emoji for readers), `transformStickers`, `transformCompoundSentence`, soundboard unlocks, emoji notice in the popout.
13. **Restart.** Vencord's `enableEmojiBypass` has `restartNeeded`; Vinny's `start` reads it once (rs:197). Same, as long as the picker hook is installed only then too. [V]
14. **Group undo.** Vencord: a broken picker patch group is undone whole and the send listener keeps working [V patchWebpack.ts:566]. Vinny's equivalent: a failed guard keeps the picker as Discord has it and the send path keeps working.
15. **Dependencies.** Vencord's FakeNitro needs MessageEventsAPI (fn:306); Vinny's must need nothing (D25).

## 6. Test list for the native port
Expected results are Vencord's. Every row's send result is [V] from `canUseEmote` (fn:798-814); the picker/autocomplete/typed column is [V] for what the patch lifts and [G] for how Discord's UI uses the reason function. "Picker / autocomplete / typed" = whether Discord's UI treats the emoji as usable. Assumes `enableEmojiBypass` on, defaults, FakeNitro the only plugin on. "Embed" = you may embed links in the channel. Nitro here means any of 1/2/3.

| # | account / place | emoji | picker, autocomplete, typed `:name:` | sent / edited |
|---|---|---|---|---|
| 1 | Nitro, server, ext. emoji allowed | other-server static | usable | emoji |
| 2 | same | other-server animated | usable | emoji |
| 3 | same | own-server animated | usable | emoji |
| 4 | same | own-server `available:false` (boost lost) | usable | **link** |
| 5 | Nitro, server, **no** "Use External Emoji", embed ok | other-server static | usable | **link** |
| 6 | same, **no** embed | other-server static | usable | "Hold on!" dialog; Send Anyway → link; Cancel → nothing sent, box intact |
| 7 | same, no embed, `disableEmbedPermissionCheck` on | other-server | usable | link, no dialog |
| 8 | Nitro, server, no "Use External Emoji" | own-server static | usable | emoji (same server) |
| 9 | Nitro, DM | any custom | usable | emoji (private channel counts as allowed) |
| 10 | Nitro, group DM | any custom | usable | emoji |
| 11 | **no Nitro**, server | own-server static | usable | emoji |
| 12 | no Nitro, server | own-server animated | usable | **link** |
| 13 | no Nitro, server | other-server static | usable | **link** |
| 14 | no Nitro, server | other-server animated | usable | **link** |
| 15 | no Nitro, server | own-server `available:false` | usable | **link** |
| 16 | no Nitro, DM | any custom | usable | **link** (every custom emoji, even own-server) |
| 17 | no Nitro, server | unicode | usable | emoji, **no dialog even without embed** |
| 18 | any | role-subscription emoji you do **not** have | usable (Vencord lifts it for everyone) | **link** |
| 19 | any | role-subscription emoji you do have | usable | follows rows 1-16 |
| 20 | no Nitro | managed (Twitch) emoji you are subscribed to, other server, ext. allowed | usable | **emoji** (a usable Twitch emote counts as Nitro) |
| 21 | no Nitro | managed (Twitch) emoji you are **not** subscribed to, other server | usable | link. (Own server static: **emoji**, step 6.) |
| 21b | any | non-managed emoji restricted to a role you lack | as Discord does today [G] | **emoji, sent raw** (Vencord never checks `roles` for non-managed) |
| 22 | any, message box | same custom emoji typed twice | usable | both converted if Discord lists it twice, else the second stays `<:n:id>` (**Vencord quirk; decide: convert both is the sane result**) |
| 23 | any, message box | two servers with the same emoji name (picker shows `name~1`) | usable | link text and `name=` use the disambiguated name; original name in `<:…:>` |
| 24 | any | `:name:` typed, emoji not in your servers | not offered | stays `:name:` |
| 25 | any, **edit** | pasted `<:n:id>` of a known emoji you can't use | n/a | link; unknown id left as is |
| 26 | any, edit of own message with a link-able emoji, no embed | | | dialog; Cancel keeps the edit open |
| 27 | any | **reaction picker / super reaction** | **locked as without the plugin** | n/a |
| 28 | any | custom status picker | locked | n/a |
| 29 | any | poll answer, soundboard emoji, voice channel status picker | locked | n/a |
| 30 | any | voice-call emoji picker | locked as without the plugin | n/a |
| 31 | FakeNitro off | all of the above | exactly as Discord, no `:name:` conversion, no link | as typed |
| 32 | FakeNitro on, `enableEmojiBypass` off (restart) | all | as Discord (Vencord's quirk 1b excepted) | as typed |
| 33 | FakeNitro on, `useHyperLinks` off | other-server | usable | bare url |
| 34 | FakeNitro on, `emojiSize` 96, `hyperLinkText` "x-{{NAME}}" | | | `[x-name](…size=96&name=name&lossless=true)` |
| 35 | adjacent text `a:name:b` | | | spaces added on both sides of the link only where a neighbour exists |

Not testable by the owner on this account: what Discord's server does with `<:n:id>` of a role-subscription emoji without the plugin; a channel without "Use External Emoji" while not its owner (plan: [[Research/Message Send]] item 6).

## 7. Open points for the integrator
- Everything about what Discord's reason function does internally is [G]. Confirm with Agents A/B on Phoenix: does "may use" also drive the dim/lock drawing and the Nitro offer, or does the UI have separate premium checks?
- Whether Phoenix's typed `:name:` conversion and autocomplete both go through "may use" is already [V] in [[Research/Message Send]] (`+0xbaefda0`, `+0xbac482c`). This note only adds that Vencord's patch targets exactly that single decision point, so the two are equivalent.
- Decision for the owner: role-subscription emoji (items 2 and 3 of section 5), and whether to copy 1b's missing predicate (recommended: no).
