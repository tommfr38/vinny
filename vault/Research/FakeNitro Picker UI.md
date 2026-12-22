# FakeNitro: the emoji picker and the message box (Agent B)

Agent B, 2026-12-18. Build: **stable 2.0.101652** only (frozen copy in `reference/stable-2.0.101652`). Offsets from vmaddr 0x100000000. Tags: **[V]** read in the code, **[L]** seen live, **[G]** guess. Plan: [[Log/2026-12-18]]. Inside of "may use": [[Research/FakeNitro Picker]] (Agent A). Vencord side: [[Research/FakeNitro Picker Vencord]] (Agent C). Earlier map: [[Research/Message Send]] ("What Discord does with an emoji you can't use").

Static reading only: no Discord launch, no lldb. The one live fact used here is the integrator's probe of 2026-12-18 (marked [L], not mine).

## Short answer
- **Every per-emoji decision for a custom emoji goes through "may use" `+0xbaeb1e8`** [V]: picker items (lock flag, shown or hidden), picker search, the per-server "usable" state, autocomplete, typed `:name:`, the picker click, and the send-time usage list. Its only Nitro knowledge is two bytes in the asking struct, `+0x1a` and `+0x1b`, and both come from one function, **Nitro feature check `+0xd239340`**, called by the two asking builders and by nothing else with feature 0 or 1 [V].
- **A second, separate Nitro check exists, but only for Discord's own Nitro-exclusive default emoji packs** (not custom emoji): the **Nitro tier getter `+0xd2394b4`** ("tier == 3" = full Nitro) [V]. Upsell cards in the picker also use tier/flags, not may use [V/G below].
- **Research switch**: hook `+0xd239340` only when `VINNY_PREMIUM=0` and return 0 for feature 0 (animated emojis) and feature 1 (emojis everywhere); call the original for everything else. One hook, pure function, no requests, no settings writes. Picker, autocomplete, `:name:`, click and send then all agree on "no Nitro" for custom emoji [V for the path; untested].
- **Contradiction with [[Research/Message Send]]**: in the picker click `+0x28a2b64`, answer 2 (needs Nitro) goes down the same "select" path as 0xff, 0 and 3; it does not open a Nitro offer there [V]. Where the Nitro offer opens is still open (see Q2).

## Names used here
- **may use** `+0xbaeb1e8(asking, server, roles, n, &emoji) -> u8`: 0 external not allowed (or a role you lack), 1 unavailable, 2 needs Nitro, 3 only its own server, 4/5 role subscription locked/unavailable, 0xff usable. These match JS `EmojiDisabledReasons` order (0 DISALLOW_EXTERNAL, 1 GUILD_SUBSCRIPTION_UNAVAILABLE, 2 PREMIUM_LOCKED, 3 ONLY_GUILD_EMOJIS_ALLOWED, 4 ROLE_SUBSCRIPTION_LOCKED, 5 ROLE_SUBSCRIPTION_UNAVAILABLE) [G for the names, V for the values].
- **asking** (0x20 bytes): +0x0/+0x8 server, +0x10 cache, +0x18 channel kind has permissions, +0x19 external allowed, +0x1a Nitro "emojis everywhere", +0x1b Nitro "animated emojis", +0x1c what for.
- **what for** = Discord's `EmojiIntention`. **Corrected 2026-12-18 (second pass)**: Phoenix's own enum, from its type description string ("Reaction Status CommunityContent Chat GuildStickerRelatedEmoji GuildRoleBenefitEmoji Soundboard VoiceChannelTopic Gift AutoSuggestion Polls Profile GuildProfile DefaultReactEmoji NoCustomEmoji TypingIndicator") numbered in order: **0 Reaction, 1 Status, 2 CommunityContent, 3 Chat, 4 GuildStickerRelatedEmoji, 5 GuildRoleBenefitEmoji, 6 Soundboard, 7 VoiceChannelTopic, 8 Gift, 9 AutoSuggestion, 10 Polls, 11 Profile, 12 GuildProfile, 13 DefaultReactEmoji, 14 NoCustomEmoji, 15 TypingIndicator**. This matches the current web client (datamined: REACTION 0 ... SOUNDBOARD 6, VOICE_CHANNEL_TOPIC 7, GIFT 8, AUTO_SUGGESTION 9, POLLS 10, PROFILE 11, GUILD_PROFILE 12, CHANNEL_NAME 13, DEFAULT_REACT_EMOJI 14) up to 12, and Vencord's `discord-types` `EmojiIntention` [V]. Checks: the picker shows the header "Add emoji confetti" (gift) exactly when the value is 8 (`+0x284099c`); the web client's set `{2, 4, 5, 6, 8}` is the low part of Phoenix's pack-lock exemption mask 0x145d `{2, 4, 5, 6, 8, 12, 14}` [V]. The first pass used an older JS list with COMMUNITY_CONTENT_ONLY = 6 and was **wrong from 6 up**: 0xb is Profile (not Polls), 8 is Gift (not VoiceChannelTopic). Agent A's Polls = 10, Profile = 11 is right.
- **Nitro feature check** `+0xd239340(cache, feature u8) -> bool`. Feature numbers follow the premium feature string order: 0 ANIMATED_EMOJIS, 1 EMOJIS_EVERYWHERE, 2 STICKERS_EVERYWHERE, 3 SOUNDBOARD_EVERYWHERE, 4 ANIMATED_AVATAR, ... 0xd/0xe message length [V for 0/1 being the asking bytes, G for the names past 1].
- **Nitro tier getter** `+0xd2394b4(cache) -> 0..3` (0 none, 1 Basic, 2 Classic, 3 Nitro) [V].

## How the asking struct gets its Nitro bytes [V]
- Two builders. `+0xbad545c(out x8, cache x0, channel x1, what_for w2)` and `+0xbad5568(out x8, cache x0, flag w1, channel-or-server x2, what_for w3)` (flag 1 = a server is given directly; then +0x18/+0x19 are 0). Both call `+0xd239340(cache, 1)` then `+0xd239340(cache, 0)` and store the answers at +0x1a and +0x1b. They read nothing else about Nitro.
- `+0xd239340`: tier from cache+0x3394 (present) / +0x3395 (type: 1 Classic -> rank 2, 2 Nitro -> 3, 3 Basic -> 1). The override byte cache+0xb2ed (0xff = none) is honoured only when staff/developer flags are set (cache+0xb2ec bit 0, +0x3210/+0x3218, +0x3188, +0x3220; +0x3180 == 2 is signed out). Then tail-calls `+0xdb86524(feature, tier, &cache+0x3390 or 0, &cache+0x3298 or 0)`, which looks the feature up in per-tier lists (at 0x1135b9ea0 with 8 entries, 0x11360f575 with 11, 0x11360f580 with 28). `+0xdb86524` has no other caller.
- Every caller of `+0xd239340` and the feature it passes: the two asking builders (1 and 0); `+0xacd8e28` (premium.rs:107, generic; its callers pass 0xc, 0xb, 6, and `+0xafa94f4` passes 0xa, 0x11, 0x10); `+0xb1f7bb4` (0x12); `+0xd0ed15c`, `+0xd1aaff8` (0x18); `+0xd239fc0` (0xd or 0xe, message length); `+0xd5cd2d4` (from a list, under getUserMaxFileSize; feature not read, [G] not 0/1). **So features 0 and 1 are asked only by the asking builders** [V for static calls].
- Live [L, integrator probe]: on the owner's Nitro account the picker's asking struct had +0x1a = +0x1b = 1, what for 0, and may use answered 0xff (call chain `+0xbad4bf0` <- `+0xbaaa4d8` <- `+0xbace5d4` <- `+0xbace8f0` <- `+0x6c14824`, i.e. the search builder below).

Who builds an asking struct [V]:
| Builder call | Where | What for |
|---|---|---|
| `+0xbad545c` from `+0xbad0020` | send path (compose) | 3, hard-coded at `+0xbad00f8` |
| `+0xbad545c` from `+0xe115c90` | once-cell used by typed `:name:` (`+0xbaefda0`, composer_shortcodes.rs) | 3, hard-coded at `+0xe115cb4` |
| `+0xbad545c` from `+0xbac482c` | autocomplete | from caller: `+0xbac2ad4` (chat text autocomplete) passes 3; `+0xbac4170` (autocomplete.rs:231) passes 0; `+0xbac5928` (autocomplete.rs:164) passes its own argument |
| `+0xbad545c` from `+0xbad4b50` | wrapper (asking + roles + may use), reached by the picker click via `+0x2791c00` | the click's value |
| `+0xbad5568` from `+0xb68be84` | picker model, per-server state (emoji_picker.rs:1306 in crates/expressions) | request byte +0x6e |
| `+0xbad5568` from `+0xbad4ba8` | wrapper `(cache, flag, channel, server, &emoji, what_for)` used by the per-emoji picker builder `+0xb6fd958` | from its context |

The search builder `+0xbaaa384` hard-codes what for 0 [V] (matches the probe's what for 0).

## Q1. Picker drawing: what decides lock, dimming, hidden, sections
Custom emoji: **only may use** [V].
- Item maker `+0xbac8cac(out, &emoji, answer)`: makes an item only for answers 0xff, 1, 2, 4, 5 (mask 0x6d on answer+1); **answers 0 and 3 are hidden** (no item at all). Item +0x74 = animated, +0x75 = locked (1 for answers 1, 2, 4, 5), +0x70 = 0xff. Called by the per-emoji builder `+0xb6fd958` (via `+0xbad4ba8`; answers 0xff and 2 go straight to the maker, others through `+0xbaec148` first).
- Search builder `+0xbaaa384` (what for 0): shows 0xff/2/4/5, hides 0/1/3, locked byte at record+0x75.
- Per-server state `+0xb8d895c`: answer 1 -> "not usable"; answer 2 -> sets a "needs Nitro" flag byte and "not usable"; anything else -> usable. `+0xb68be84` combines these (`and w19, w20`) into the server row's state.
- The locked byte +0x75 is read by the section builder `+0xb6895dc` (several sites), a sort comparator pair at `+0xbabaa60`/`+0xbabb0a4` ([G] locked after usable), the view code `+0x29a3b3c`, `+0x29a67b0`, `+0x51aad4c`, and `+0xbaed8ac`, `+0xbafa0e0`, `+0xbafa468`. That byte is the dim/lock source [V that it only comes from the answer; G that these are the draw sites].
- So with a may-use hook answering 0xff, custom emoji from other servers / animated / no "Use External Emoji" become normal items: shown (0 and 3 are no longer hidden), not locked, not dimmed, not counted as "needs Nitro" for the server row [V by construction].

Separate Nitro checks in the picker [V]:
- **Default emoji packs** (Nitro-exclusive unicode packs, crates/ops `emoji_pack_store`, `+0xd2bfa00`/`+0xd2bfa54`/`+0xd2bf724`): locked by the tier getter, not by may use. `+0xbada1e0` marks a unicode item locked when tier != 3, unless what for is in {2, 4, 5, 6, 8, 12, 14} (mask 0x145d on what_for-2); `+0xbaeaac4` "pack may use" = table answer or (tier == 3 ? 0xff : 2); `+0xb6895dc` (2 sites, the "Available with Nitro" pack sections), `+0xbaaa2f4` (search), `+0xbae9688` (send), `+0xbac482c` (autocomplete), `+0xbaefda0` (`:name:`). Vencord does not touch these packs (they don't exist in Vencord's client), so FakeNitro should leave them alone.
- **Upsell cards**: the picker draw at `+0x289fc70..+0x289fce0` calls `+0x284dadc` (picker+0x5d9 flag or picker+0x18 set -> `+0x284ddbc`); if true it draws the retention card `+0x286a728` (Nitro Basic/Classic wheel, "emoji-retention-close") and the first time calls `+0xaf5a858` (emoji_packs.rs:305, impression "default emoji packs") [V for the calls; G that `+0x284ddbc` is a tier/flag check, not read]. The upsell card `+0x289e414` ("emoji-picker-upsell-scrim/card/video", emoji_picker.rs:2310) is drawn there with w2 = 0. What decides "EMOJI_AVAILABLE_WITH_PREMIUM" (`+0x284c67c`, callers `+0x2918760`, `+0x299f5a4`) and the floating upsell `+0xd764b98` is **not traced** [open]. None of these call may use [V for `+0x284dadc`; G for the others].
- Hover panel (inspector, `+0x29b1a80`, expression_picker_refresh/emoji/inspector.rs): copies item bytes +0x17c/+0x17d/+0x17e into the panel; +0x17c and +0x17e are zeroed unless a kind value == 2 [V]. It makes no may-use call of its own [V]; it shows what the item says. What +0x17c..+0x17e mean is not decoded [open].

## Q2. Picker click [V]
`+0x28a2b64(picker, item, x2, cx)`:
1. `+0x284da4c` (emoji_shared.rs:951): normally returns 2 and the click goes on. Otherwise its answer comes from `+0xb1c1080` (premium.rs:570) -> `+0xacd53a8`, a separate premium path that skips may use and calls the callback at picker+0xa18 [G: super reactions].
2. What for = picker+0xe69 if it isn't 0xff, else (picker+0x900 == 1 ? 0 : 3). Channel = picker+0x8b0/+0x8b8, else `+0x5129b88`.
3. Custom emoji: `+0x2791c00(cache, channel or 0, server, emoji id, what_for)` finds the emoji in its server's table (not found -> 0xff) and calls `+0xbad4b50` -> may use. **This is the only check on click** for custom emoji.
4. Answer 1 or 5 -> nothing happens. Answer 4 -> role subscription popup (picker+0x9c8, `+0x7c15348`). **Answers 0xff, 0, 2, 3 -> select**: event {tag 4, byte} through `+0x284d88c`, which writes the event to the picker's cell at +0x138 and sends analytics (`+0x877ae10`, with "other server" and "animated" booleans from `+0xd758ba0`).
- Callers: `+0x27d4190`, `+0x286c258` (emoji_picker.rs:2686, the tile click; before the click it may call `+0x286cafc` and `+0x286ca2c`, not decoded), `+0x28a23b0` (emoji_picker.rs:1204: item+0x17c set -> analytics `+0x286cd90` then click; else `+0x28a1d7c`, the unicode path), `+0x2998484` (expression_picker_refresh/search.rs).
- **Contradiction**: [[Research/Message Send]] says answer 2 opens the Nitro offer. In `+0x28a2b64` answer 2 selects like 0xff. The offer may open from the select event's consumer, from `+0x286cafc`/`+0x286ca2c`, or only when the item is locked (+0x75) in the view [G]. Not resolved here. With a may-use hook answering 0xff the question goes away for custom emoji.
- What is inserted: the select event carries the emoji; the composer turns it into text. The insertion function was **not confirmed** statically (candidates: `+0x51c1a20` composer_emoji.rs:40 <- `+0x51de848` editor.rs; `+0x5216b58` pane_pickers.rs:1290..1353; `+0x5214654` pane_pickers.rs:660..897) [G]. [[Research/Message Send]] already has [L] that the send hook sees `<:name:id>` / `<a:name:id>`.
- Analytics: `+0x286d1c8` (reaction_picker_analytics.rs:448, strings PREMIUM_LOCKED, ROLE_SUBSCRIPTION_LOCKED) recomputes may use through `+0x2791c00` for its event. With the hook, analytics report "not locked" [V for the call; G for the event fields].

## Q3. Autocomplete and typed `:name:` [V]
- Autocomplete `+0xbac482c`: builds asking with `+0xbad545c` (what for from caller, 3 for chat text). For a custom emoji it keeps the entry **only when may use answers 0xff** (any other answer drops it, so locked custom emoji simply don't appear) after a search match `+0xcadfc74`. Pack (unicode) entries use the tier flag (`w24` = tier == 3, forced 0 for what for in the 0x145d set). No other check.
- Typed `:name:` `+0xbaefda0` (composer_shortcodes.rs:29..38): asking from the once-cell `+0xe115c90` (what for 3), then may use. Answers 0xff, 2, 4, 5 (mask 0x34) go to `+0xbaf0240`, which formats the emoji with the "a" prefix when animated, i.e. `<a:name:id>` / `<:name:id>`; answers 0, 1, 3 leave the typed text alone [V]. So **a typed `:name:` of a "needs Nitro" emoji is already converted by Discord itself**; only 0 (external not allowed), 1 (unavailable) and 3 (only its own server) stop it. Pack emoji: `+0xd2bfa00` then the tier getter.
- So both go through may use for custom emoji; the only extra checks are the pack-emoji tier checks.

## Q4. Send and edit [V]
- `+0xbad0ca0(out, cache, channel, text, len)` (called by the send task `+0xaedf1c0` via `+0xacc26d8`, and by the classifier path `+0xbad0b7c`) parses emoji (`+0xbae2174`), builds asking CHAT with `+0xbad0020`, and `+0xbae9688` collects the emoji answering 2 or 4 (custom via may use; pack emoji via `+0xd2bfa00` + tier) into a set; `+0xbad621c` filters the usage list with that set. **Nothing rejects the message.** With the hook answering 0xff for CHAT the set is empty: harmless.
- No length or premium.rs check between box and `+0x5202de0` touches emoji [V for this path; message length 0xd/0xe is a separate premium feature]. The text reaching the send hook is the composer's text with `<:name:id>` / `<a:name:id>` ([L] in [[Research/Message Send]]).
- Edit: not separately traced [open]; it shares the composer but its send function differs.

## Q5. Surfaces and their "what for"
[V] unless tagged.
| Surface | What for | Where it comes from |
|---|---|---|
| Composer emoji picker | 3 (picker+0xe69 = 0xff -> click uses 3) | `+0x28a2b64` |
| Reaction picker | 0 (picker+0x900 == 1) | `+0x28a2b64` |
| Picker search | 0 hard-coded | `+0xbaaa384` (probe [L] what for 0) |
| Chat `:` autocomplete | 3 | `+0xbac2ad4` -> `+0xbac1eac` w6 = 3 |
| Other autocomplete (autocomplete.rs:231) | 0 | `+0xbac4170` [G: `+:` reactions] |
| Typed `:name:` and send | 3 | `+0xe115c90`, `+0xbad0020` |
| Value 8 (Gift) | 8 | header "Add emoji confetti" (`+0x284099c`); the analytics location is "Voice Channel Effect Emoji Picker" exactly when picker+0xe69 == 8 and picker+0x888 != 2 (`+0x28a2f3c`, `+0x286c3d8`, `+0x27d3c74`, `+0x2866428`). Both read the same value, so either Phoenix labels the gift picker's analytics wrongly or the voice-effect picker opens with Gift [open, see "Poll picker" section] |
| Chat pane pickers (pane_pickers.rs:1768) | from the caller's struct byte | `+0x521abf0` writes picker+0xe69 at `+0x521acc0`, and picker+0xe63 = (value == 0xb, **Profile**, corrected) |
| Custom status | 1 (Status) | `+0x521a090` passes 1 to `+0x521abf0` (strings "custom_status") [V] |
| A gpui-closure picker | 2 (CommunityContent) | `+0x26b20f0` |
| Create channel ("cc-emoji"/"ch-topic") | from context | `+0x1d83a48` (stack write, byte from [x20+0x68]) |
| Another | from context | `+0xa870de8` |
| Status, soundboard, forum tags, super reactions, edit box | **not traced** [open] |

~~So in Phoenix the voice-call picker is not CHAT~~ (withdrawn in the second pass: 8 is Gift, and the voice-effect picker's what-for is not proven; it may fall through to 3 like the poll picker, see the next section).

lldb plan for the integrator (to fill the open rows): break at `+0x28a2c0c` (click reads what for) and `+0xbad5568` entry (w3) / `+0xbad545c` entry (w2), open each picker (status, soundboard, forum tag, edit box, super reaction) and read the value. Read-only; no ids needed.

## Q6. Research switch: "Discord believes no Nitro" under `VINNY_PREMIUM=0`
**Design** [V for the path; untested]:
- Hook `+0xd239340` (guard below), installed **only when `VINNY_PREMIUM=0`**; when unset nothing is installed and Discord is unchanged.
- Hook body: `if feature == 0 || feature == 1 { return 0 } else { call original }`. Arguments: x0 cache, w1 feature byte; return w0 bool. It is a pure read of the cache: no requests, no settings writes, no state change.
- Effect: every asking struct gets +0x1a = +0x1b = 0, so may use answers 2 for other-server and animated emoji (FakeNitro off), and every surface above agrees: picker locks and dims them, search shows them locked, the server row shows "needs Nitro", autocomplete drops them, the send-time usage set contains them. With FakeNitro on, the FakeNitro may-use hook turns those answers back to 0xff for CHAT, which is exactly the test we need.
- Vinny's own facts already read `VINNY_PREMIUM` (`pretend_no_nitro()` in `crates/loader/src/emoji_facts.rs`), so Vinny and Discord agree. If Vinny calls `+0xd239340` itself it will now get 0 too: consistent.
- **What still says "Nitro"** under the switch [V]: the tier getter `+0xd2394b4` (97 caller functions: Nitro-exclusive default emoji packs stay usable, the retention/upsell cards that read tier, upload size, profile perks), the many functions that read cache+0x3394 directly (`+0xd194f00`, `+0xd195c40`, `+0xd1c9b40`, `+0xd1cb240`, `+0xd1cbc00`, `+0xd239dfc`, `+0xd239f18`, `+0xd239fc0`, `+0xd23a2a0`, `+0xd23a528`, `+0xd23a980`, `+0xd23ade0`, `+0xd23ba6c`, `+0xd23c8a8`, `+0xd304d70`, `+0xd304f00`, `+0xd389704`), and message length (features 0xd/0xe). None of these decide custom-emoji use. Making them all say "no Nitro" would need the tier getter hooked too, which changes upload size, profile and themes UI: too broad for an emoji test; not recommended.
- **Rejected**: writing the override byte cache+0xb2ed (only honoured for staff/developer accounts, and needs a cache write); writing cache+0x3394/+0x3395 (cache write, changes everything); post-hooking both asking builders (two hooks, x8 return pointer to keep; same result as one hook on `+0xd239340`).
- **Caution** [G]: with the switch on and FakeNitro off, clicking a locked emoji or the upsell cards may open Discord's Nitro offer, which can fetch plans and send tracking events. Tracking also runs normally (`+0x286d1c8`, `+0x284d88c`, `+0xaf5a858`). Test with FakeNitro on, and don't click upsell cards.

## Poll picker and other fall-through pickers
Second pass, same day. Static only. Live fact from the integrator [L]: FakeNitro on, `VINNY_PREMIUM=0`, Create a Poll in a server channel, emoji button of answer 1: 224 may-use hits, all what-for 3, perms 1, external 1, Nitro 1/1 in the asking struct, answer 0xff after the hook. Frames `+0xbad4bf0` <- `+0xb6fd998` <- `+0xb25ead0` (2 hits then `+0xb2be098`), the same chain as the composer picker (`+0xb25ea34` <- `+0xb2be004` <- sections `+0xb6895dc` <- `+0xacc4c58` <- ops/emoji_picker.rs:118 `+0xb7719fc`).

### How a chat-pane picker gets its what-for [V]
- Every chat-pane emoji picker is built again on each open by the constructor `+0x5214654` (pane_pickers.rs:660..897), called from the shared opener `+0x5217180(pane, kind, ...)`. The constructor stores `kind` (u64) at pane+0x900 and writes the u32 0xff0600ff at pane+0xe66 (`+0x5215608..+0x521561c`), so **pane+0xe69 = 0xff (no what-for) on every open**. It also zeroes pane+0x8b0..+0x8e0 and sets the target tag pane+0xe38 = 0xff.
- When e69 == 0xff the what-for falls back to **0 if kind is 1 or 8 (reaction pickers), else 3**. This rule is inlined in many places: `+0x2857774` (expression_picker_refresh/emoji/sort.rs:22, `kind == 1 || kind == 8 ? 0 : 3`), `+0x284ddbc`, `+0x286a728`, and the click `+0x28a2b64` (there only kind 1 gives 0). With e69 == 0xff the server context comes from the live lookup `+0x5129b88(pane, pane+0x888)`. With e69 != 0xff it comes from pane+0x8b0 (tag) and +0x8b8 (id) instead (`+0x2857774`, `+0x28a2b64`, `+0x5216880`, `+0x28546b0`).
- The model request (byte +0x6e of the `+0xb7719fc` request) goes through a generic selector. I did not find the exact site that fills +0x6e. Every what-for computation I found for this picker uses the e69-first rule [V for those sites, G for the request]. The live 3 fits.
- After open, only `+0x521abf0` (pane_pickers.rs:1768) writes e69, along with +0x8b0..+0x8c8 and e63 = (value == 0xb, Profile). It opens kind 7 through `+0x5218738`. Callers: `+0x521a090` custom status (value 1), and `+0x52a90a4` (a trait-object method; value from the caller's struct).

### The poll picker
- Opener **`+0x51fe75c(pane, x1, &target, x3, x4)`** [V]: calls `+0x5217180(pane, kind = 4, x1, 0, ...)`. If the picker is then open (pane+0x888 != 2) and a target was given, it copies the 16-byte target to pane+0xe28 and sets pane+0xe38 = 1. It is the **only static call site that passes kind 4**. The three dynamic openers (`+0x521ad50`, `+0x50c42c8`, `+0x52a8c7c`) pass a runtime kind [V]. Kind 4 is otherwise only seen in layout (`+0x28a0e40`, smaller padding) [V].
- It sits among the pane_polls.rs functions (`+0x51fd9a0` pane_polls.rs:262..271, `+0x51fdc40` with CREATE_POLL_REPLACE_EMOJI / "poll-emoji-menu", `+0x51fe108` pane_polls.rs:348..373). Callers are two gpui closures, `+0x50bf8c0` and `+0x5467484` [V]. That kind 4 is the poll answer picker is [G], strongly supported by the neighbours, the answer-target write and the live hits.
- So the poll picker keeps e69 = 0xff with kind 4, which falls through to **3 (Chat)**. FakeNitro lifts 3, so the picker is unlocked. The web client asks with POLLS = 10, and Vencord leaves that locked.
- The Create a Poll modal itself is in `discord-desktop-chat-cards/src/poll_create.rs` (`+0x56d8380`, CREATE_POLL_ADD_EMOJI_ARIA / CREATE_POLL_EDIT_EMOJI_ARIA). It doesn't build the picker. The picker comes from the chat pane through the opener above [V for the strings, G for the dispatch in between].

### Where Vinny can make it ask with 10
**Recommended: a post-hook on `+0x51fe75c`, installed by FakeNitro together with its may-use hook:**
```
orig(pane, x1, target, x3, x4)
if u64 pane[+0x888] != 2 && u64 pane[+0x900] == 4 && u8 pane[+0xe69] == 0xff {
    (tag, id) = +0x5129b88(pane, pane + 0x888)   // the server context the picker uses today
    u64 pane[+0x8b0] = tag; u64 pane[+0x8b8] = id
    u8  pane[+0xe69] = 10                          // Polls
}
```
- **Why all three writes**: once e69 != 0xff the picker stops calling `+0x5129b88` and reads pane+0x8b0/+0x8b8, which the constructor zeroed (no server). Writing only e69 would make the poll picker ask with no server context, which could change answers (for example to 0, which hides items) [G]. Copying the live lookup keeps everything else as it is today. `+0x5129b88` is a short pure lookup (a dyn method on pane+0xde8, then pane+0x8d0/+0x8d8, then pane+0/+8) and runs on the main thread in the same click callback [V for the body].
- **Narrow**: only the poll opener, only kind 4, only when nothing set e69. The constructor resets e69 to 0xff on every open, so nothing persists into other pickers [V].
- **What else value 10 changes** [V for the readers]: e69 readers compare it with 0xff, 1 (`+0x5133b80`, `+0x52a6e2c`, status), 8 (gift header, height, analytics location), 0xb (`+0x29a4680`, e63, profile) and 0xe (`+0x28410d8`, `+0x2843dfc`, `+0x289fe34`, NoCustomEmoji). None of these is 10. So the only effects are: may use is asked with 10 (picker items, click, reaction-picker analytics `+0x286d1c8`), the fixed server context, and the analytics branch in `+0x28546b0` that reads +0x8b0..+0x8c8 for non-0xff values [G: the event fields differ slightly]. What may use answers for 10 is Agent A's part.
- **The e63 flag at `+0x521acc0` is Profile (0xb), not polls**. It is set only on the `+0x521abf0` path, not here.
- **Search is separate**: the search builder `+0xbaaa384` hard-codes what-for 0 (Reaction) whatever e69 is [V]. So search results in the poll picker, and in the composer picker too, ask with 0, and FakeNitro's 3/4 lift doesn't reach them. Check live whether the picker's search actually goes through `+0xbaaa384` (the earlier probe chain `+0xbaaa4d8` <- `+0xbace5d4` <- `+0x6c14824` suggests it does) [G].
- **Rejected**: reading the kind from the may-use hook (the asking struct has no picker kind) [V]. Hooking the shared opener `+0x5217180` with kind == 4 (same effect, but it is on every picker's path). Patching an instruction in `+0x51fe75c` (there is no what-for on this path to patch, unlike the web client's poll picker, which passes an intention).
- If the voice-channel-effect picker also turns out to fall through to 3 (see below), the same pattern works at its opener with e69 = 1 (Status), which is what Vencord's `fork_and_knife` patch does.

### Other chat-pane pickers (kind passed to `+0x5217180`)
[V for the kind at each call site and the constructor's placeholder/tab choice; names G unless stated]
| kind | opener | constructor | what-for when e69 unset | web intention |
|---|---|---|---|---|
| 0 | `+0x5219c60` (pane trait method) | emoji placeholder | 3 | CHAT, composer [G] |
| 1 | `+0x52198e8` | SEARCH_FOR_REACTION | 0 | REACTION |
| 2 | `+0x521a0fc` | SEARCH_FOR_STICKER | 3 | sticker picker (emoji tab = CHAT) [G] |
| 3 | dynamic only | constructor turns 3 into 3 or 0 (`+0x52146b4`, via `+0x5f5d6e8`) | 3 | ? |
| 4 | `+0x51fe75c` | answer target +0xe28/+0xe38 = 1 | **3 (should be 10)** | POLLS 10 |
| 5 | `+0x521a62c` (pane_pickers.rs:470..483; callers `+0x50ad30c`, `+0x5461c40`, trait method) | emoji tab | 3 | ? |
| 6 | `+0x50bb850` (gpui closure) | emoji tab | 3 | ? |
| 7 | `+0x5218738` <- `+0x521abf0` | e69 set by caller | set (custom status = **1**) | STATUS 1 |
| 8 | `+0x521b588` | SEARCH_FOR_REACTION | 0 | REACTION [G: second reaction entry] |
| 9 | none static | tab 3 | 3 | ? |
- **Custom status** asks with 1 (Status) [V], so FakeNitro's 3/4 lift leaves it locked, as Vencord does.
- **Edit box**: [G] same pane, kind 0, so 3 (Chat). That is fine and matches the web client.
- **Soundboard, forum tags, server profile, voice-channel effects**: not identified. Pickers outside the chat pane build the same picker struct and write e69 themselves, so they don't fall through: `+0x1d83a48` (create channel "cc-emoji"/"ch-topic", byte from context), `+0xa870de8`, `+0x26b20f0` (2, CommunityContent).
- The voice-channel-effect question stays open: the analytics location "Voice Channel Effect Emoji Picker" is chosen when e69 == 8 (Gift), but the gift picker also uses 8 ("Add emoji confetti").
- **Closed 2026-12-18 (integrator)** [V]: Phoenix 2.0.101652 has no voice-channel-effect picker. It can't send effects: API paths are literal pieces in the binary (`channels/…/send-soundboard-sound`), and `voice-channel-effects` is absent; only receiving is there (`VOICE_CHANNEL_EFFECT_SEND`, the "reacted" announcements). The DM call bar shows the soundboard and no effects button. The label on 8 is the gift picker's. The poll picker is fixed in `emoji_unlock.rs` (asks with 10 when the bypass is on; lldb: 300 asks with 10, answer 2).
- lldb plan (read-only, no ids): break at `+0x5214654` entry and read x1 (kind) plus 3 return frames; break at `+0x521acc0` and read w8. Then open the composer, edit-box, reaction, super-reaction, poll-answer, custom-status, voice-effect, soundboard, forum-tag, server-profile and channel-topic pickers. Confirm with asking+0x1c at `+0xbaeb1e8`. After the poll hook, the poll picker's hits should read 10.

## Hash guards
From `vinny-locate <binary> --hash <start>` on stable 2.0.101652 [V].
| Function | Guard | Find it again |
|---|---|---|
| may use | `(0xbaeb1e8, 0xbaeb4d0, 0xc1c24d9f5ad7c234)` | the only callee shared by the 6 sites below; called right after `+0xbaeb4d0` (roles) |
| Nitro feature check | `(0xd239340, 0xd2394b4, 0x474327f16d81e8bc)` | called twice (w1 = 1 then 0) by both asking builders; only caller of `+0xdb86524`; same as `emoji_facts.rs` "Nitro" guard |
| Nitro tier getter | `(0xd2394b4, 0xd23955c, 0x13e4e1659df987b7)` | starts right where the feature check ends; same cache+0x3394/+0xb2ed pattern |
| tier feature lists | `(0xdb86524, 0xdb866b0, 0x54958740f3ab7a44)` | tail call of the feature check |
| asking builder (channel) | `(0xbad545c, 0xbad5568, 0xe3a4734b21a8ddc0)` | called with literal w2 = 3 by `+0xe115c90` and `+0xbad0020` |
| asking builder (server) | `(0xbad5568, 0xbad568c, 0x24b401f3696d7e4e)` | directly after the channel builder |
| wrapper (channel) | `(0xbad4b50, 0xbad4ba8, 0x666ebad272e970df)` | asking + roles + may use; tail target of `+0x2791c00`'s thunk |
| wrapper (server) | `(0xbad4ba8, 0xbad4c00, 0x08fa1c5892443f1e)` | directly after the channel wrapper |
| click lookup | `(0x2791c00, 0x2791d88, 0x6d7a9996df3392ae)` | called by the click and by `+0x286d1c8` |
| picker click | `(0x28a2b64, 0x28a2f3c, 0xbafe7b241acb7e68)` | reads picker+0xe69 and +0x900; callers carry emoji_picker.rs:1204/2686 |
| voice-effect location | `(0x28a2f3c, 0x28a2f98, 0xb65d9a08005fb993)` | string "Voice Channel Effect Emoji Picker", `cmp w9, #0x8` |
| tile click | `(0x286c258, 0x286c70c, 0xaad47de2dbfa7066)` | emoji_picker.rs:2686 |
| item click | `(0x28a23b0, 0x28a2908, 0x8ef6600a66c61d5e)` | emoji_picker.rs:1204 |
| click pre-check | `(0x284da4c, 0x284dadc, 0x4c39a6e27a978d02)` | emoji_shared.rs:951 |
| select event | `(0x284d88c, 0x284da4c, 0xf60e6e7cf1e6d207)` | writes the {4, byte} event; directly before the pre-check |
| super-reaction path | `(0xb1c1080, 0xb1c10ec, 0xf73fcaeb0574afa2)` | premium.rs:570 |
| reaction analytics | `(0x286d1c8, 0x286d7f4, 0x37cb6c177e623167)` | reaction_picker_analytics.rs:448, PREMIUM_LOCKED |
| picker item maker | `(0xbac8cac, 0xbac8dc0, 0x6ff15491794e0b80)` | mask 0x6d on answer+1, writes +0x74/+0x75 |
| per-emoji picker builder | `(0xb6fd958, 0xb6fdb04, 0xa24452efa0ce2af6)` | calls `+0xbad4ba8` then the maker |
| per-server state | `(0xb8d895c, 0xb8d8b08, 0x918431899eb47ec7)` | may-use caller, answer 2 sets a flag |
| picker model server rows | `(0xb68be84, 0xb68c300, 0x552a77fabb763f3e)` | emoji_picker.rs:1306 (crates/expressions) |
| picker sections | `(0xb6895dc, 0xb68b6d0, 0x73d44770c79e4d6c)` | tier getter twice, reads item+0x75 |
| picker search | `(0xbaaa384, 0xbaaa84c, 0x267398330647bb17)` | what for 0 hard-coded |
| search pack check | `(0xbaaa2f4, 0xbaaa384, 0xe1b175b4ca2afaca)` | tier getter, directly before search |
| unicode lock | `(0xbada1e0, 0xbada3bc, 0xdfc7b02e5f6cf9e5)` | mask 0x145d, tier getter |
| pack may use | `(0xbaeaac4, 0xbaeab18, 0x84856b5f5e4e5961)` | tier == 3 ? 0xff : 2 |
| autocomplete | `(0xbac482c, 0xbac5268, 0xc1ade1b106ba2a14)` | mask 0x145d, asking builder, may use |
| autocomplete driver | `(0xbac1eac, 0xbac1ff4, 0x84d14f4a2b9a72e4)` | passes what for (w6) on the stack |
| chat autocomplete | `(0xbac2ad4, 0xbac2fec, 0x254824d7a644de9c)` | tail-calls the driver with w6 = 3 |
| other autocomplete | `(0xbac4170, 0xbac42a8, 0xa0c0aa3ad2c7224e)` | calls the driver with w6 = 0 |
| `:name:` | `(0xbaefda0, 0xbaf05a4, 0x857dfb130efaabbe)` | composer_shortcodes.rs:29; mask 0x34 after may use |
| `:name:` asking cell | `(0xe115c90, 0xe115d18, 0x559a91f65225c5a6)` | asking builder with w2 = 3 |
| send emoji scan | `(0xbad0ca0, 0xbad0ddc, 0x89f833b1b5e0f7d0)` | calls `+0xbad0020` and `+0xbae9688` |
| send asking | `(0xbad0020, 0xbad01f8, 0xe701a2f42a68df9d)` | what for 3 at `+0xbad00f8` |
| send usage set | `(0xbae9688, 0xbae9968, 0xc0a0a826b8497928)` | collects answers 2/4 |
| chat pane picker setup | `(0x521abf0, 0x521ad50, 0x834617643edc0083)` | pane_pickers.rs:1768, writes picker+0xe69 |
| premium generic | `(0xacd8e28, 0xacd8fbc, 0x3fa7e44802c73960)` | premium.rs:107 |
| hover panel | `(0x29b1a80, 0x29b2228, 0xd0e2b8a3c730fc5c)` | inspector.rs:53..65 |
| upsell decision | `(0x284dadc, 0x284db28, 0x044695aca60efeed)` | reads picker+0x5d9 |
| retention card | `(0x286a728, 0x286adc0, 0x7dcbe03023184a24)` | "Nitro Basic"/"Nitro Classic" wheel strings |
| pack impression | `(0xaf5a858, 0xaf5a9e8, 0xaba569369575ff7a)` | emoji_packs.rs:305 |
| **poll picker opener (hook here)** | `(0x51fe75c, 0x51fe7fc, 0xec53ea753257bab2)` | the only static `mov w1, #0x4` call to the shared opener; writes pane+0xe28 and pane+0xe38 = 1; next to the pane_polls.rs functions |
| current-context lookup (call from the hook) | `(0x5129b88, 0x5129bf8, 0x70b3dc7d926f6913)` | 112 bytes; reads pane+0x888+0x560/+0x568 (dyn) then +0x48/+0x50; called with (pane, pane+0x888) wherever e69 == 0xff |
| shared picker opener | `(0x5217180, 0x521765c, 0x016782bcaf7cae05)` | calls the constructor with w3 = 1, then writes pane+0x8d0/+0x8d8 |
| picker constructor | `(0x5214654, 0x5216468, 0xc3ea5bed8296ba9c)` | SEARCH_FOR_REACTION/STICKER/EMOJI; `movk w9, #0xff06, lsl #16` stored at +0xe66; kind to +0x900 |
| fall-through rule | `(0x2857774, 0x2857820, 0xa666173d7c050e79)` | sort.rs:22; `kind == 1 or 8 ? 0 : 3` |
| custom status opener | `(0x521a090, 0x521a0fc, 0x2d38c948c50ba9cd)` | passes what-for 1 to `+0x521abf0` |
| intention picker opener | `(0x5218738, 0x5218838, 0x85dd5c4f745a1b5e)` | kind 7 |
| reaction opener | `(0x52198e8, 0x52199a4, 0x45defe54c724168d)` | kind 1 |
| reaction opener (2) | `(0x521b588, 0x521b690, 0x3271aba80980932b)` | kind 8 |
| sticker opener | `(0x521a0fc, 0x521a298, 0x87666579e3249f3c)` | kind 2 |
| kind 0 opener | `(0x5219c60, 0x5219ce8, 0xd8d58502eb327f23)` | kind 0 |
| kind 5 opener | `(0x521a62c, 0x521a970, 0x2717e2a6e8760169)` | pane_pickers.rs:470..483 |
| dynamic-kind opener | `(0x521ad50, 0x521aedc, 0x06688c8347898101)` | kind from caller |
| gift picker header | `(0x28408d0, 0x2843598, 0x2e5d198276727827)` | "Add emoji confetti" when e69 == 8 |

## Open
- Poll picker: confirm live that kind 4 is the poll answer picker and that the model request follows e69 (the hits should read 10 after the hook). Also: what may use answers for 10 (Agent A), and whether the picker's search uses the hard-coded 0.
- Kinds 0, 3, 5, 6, 9 and the dynamic openers: name them (lldb plan in the poll section). Also the voice-channel-effect picker's what-for (8 = Gift conflicts with its analytics label).
- What draws "Available with Nitro" (`+0x284c67c`) and the floating upsell (`+0xd764b98`); whether answer 2 opens a Nitro offer anywhere for custom emoji.
- The composer insertion function for a selected emoji (candidates above); the edit box's send path.
- What for of status, soundboard, forum tag, super reaction and edit-box pickers (lldb plan in Q5).
- What item bytes +0x17c..+0x17e mean (click and hover panel).
