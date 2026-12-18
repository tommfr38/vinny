# FakeNitro Picker: Discord's "may use" (`+0xbaeb1e8`) and the hook

Agent A, 2026-12-18. Build: **stable 2.0.101652** only; offsets from vmaddr 0x100000000. Tags: **[V]** read in the code (binary or Discord's/Vencord's JS), **[L]** seen live, **[G]** guess. Plan: [[Log/2026-12-18]]. Earlier facts: [[Research/Message Send]] ("FakeNitro's facts", "What Discord does with an emoji you can't use"). Code that calls it today: `crates/loader/src/emoji_facts.rs`.

**In short:** Phoenix's may use is a line-by-line port of Discord's JS `getEmojiUnavailableReason` plus `GuildEmojis.isUsable`, with the same intention numbers (3 Chat, 4 GuildStickerRelatedEmoji). Vencord's two patches become one hook on `+0xbaeb1e8`: for what for 3 and 4 (with `enableEmojiBypass`) call the original with a copy of `asking` (+0x19, +0x1a, +0x1b = 1) and of the emoji's read bytes (+0x4a = 1); for every what for while FakeNitro runs, turn 4/5 into 0xff. `emoji_facts.rs` calls the trampoline. Checked against the JS for every input combination (below); not yet seen live.

## Sources
- Vencord `src/plugins/fakeNitro/index.tsx` (main, read 2026-12-18) [V].
- Discord's own web client JS, read 2026-12-18 (`web.2855cc471b54d119.js`): `getEmojiUnavailableReason` (module 690521), the enums (module 307731), `isUnusableRoleSubscriptionEmoji` and `isPurchasableRoleSubscriptionEmoji` (module 492494), `SubscriptionRoleStore` (384684), `GuildEmojis.isUsable` (121681) [V]. Phoenix turns out to be a line-by-line port of this JS (below).

## Discord's JS, for comparison [V]
Enums (module 307731), the current ones; **Vencord's own `EmojiIntentions` list is out of date after CHAT/GUILD_STICKER_RELATED_EMOJI** (it still has COMMUNITY_CONTENT_ONLY 6), but it only uses 3 and 4, which are unchanged:
- Reason (`Am`): DISALLOW_EXTERNAL 0, GUILD_SUBSCRIPTION_UNAVAILABLE 1, PREMIUM_LOCKED 2, ONLY_GUILD_EMOJIS_ALLOWED 3, ROLE_SUBSCRIPTION_LOCKED 4, ROLE_SUBSCRIPTION_UNAVAILABLE 5, DISALLOW_CUSTOM 6.
- EmojiIntention: REACTION 0, STATUS 1, COMMUNITY_CONTENT 2, CHAT 3, GUILD_STICKER_RELATED_EMOJI 4, GUILD_ROLE_BENEFIT_EMOJI 5, SOUNDBOARD 6, VOICE_CHANNEL_TOPIC 7, GIFT 8, AUTO_SUGGESTION 9, POLLS 10, PROFILE 11, GUILD_PROFILE 12, DEFAULT_REACT_EMOJI 13, NO_CUSTOM_EMOJI 14, TYPING_INDICATOR 15.
- `isExternalEmojiAllowedForIntention(i)` = `!{2,4,5,6,8}.has(i)`.

`getEmojiUnavailableReason({emoji t, channel n, guildId c = n.getGuildId(), intention u, forceIncludeExternalGuilds _, bypassPremiumEmojiEntitlement p})`, de-minified:
```js
if (t.type === PACK) return /* pack emoji: own rules, not touched by Vencord */;
if (!isCustomEmoji(t)) return null;
if (u === GUILD_PROFILE || u === NO_CUSTOM_EMOJI) return DISALLOW_CUSTOM;
let m = n && isGuildChannelTypeA(n.type), g = n && isGuildChannelTypeB(n.type);
let N = isInternalEmojiForGuildId(t, c);              // same server
let C = PermissionStore.can(USE_EXTERNAL_EMOJIS, n);
/* Vencord inserts here: const fakeNitroIntention = u; */
if (u === COMMUNITY_CONTENT) return N && t.guildId != null && t.available ? null : DISALLOW_EXTERNAL;
if (!isExternalEmojiAllowedForIntention(u) && !isInternal(t, c) && !_ || (m || g) && !N && !C /* Vencord: && !BYPASS */)
    return DISALLOW_EXTERNAL;
if (t.id != null && !t.available /* Vencord: && !BYPASS */) return GUILD_SUBSCRIPTION_UNAVAILABLE;
let O = getCurrentUser();
if (!(p || canUseEmojisEverywhere(O) /* Vencord: || BYPASS */) && !N) {
    if (u === STATUS) return PREMIUM_LOCKED;
    else if (!t.managed) return PREMIUM_LOCKED;
}
return isUnusableRoleSubscriptionEmoji(t, c)            // Vencord's 2nd patch: always false
    ? (isMonetizationRestricted(t.guildId) ? ROLE_SUBSCRIPTION_UNAVAILABLE : ROLE_SUBSCRIPTION_LOCKED)
    : (!t.animated || p || canUseAnimatedEmojis(O) /* Vencord: || BYPASS */ || isPurchasableRoleSubscriptionEmoji(t)) ? null : PREMIUM_LOCKED;
```
BYPASS = `[3, 4].includes(fakeNitroIntention)` (CHAT, GUILD_STICKER_RELATED_EMOJI). Note the precedence: `A && B && C || D && !N && !C && !BYPASS`, so **Vencord lifts only the channel-permission half of DISALLOW_EXTERNAL**; the "this intention allows no external emoji" half (intentions 2, 4, 5, 6, 8) stays. For CHAT that half never applies; for GUILD_STICKER_RELATED_EMOJI it does, so another server's emoji stays DISALLOW_EXTERNAL there even with Vencord.

`isUnusableRoleSubscriptionEmoji(e, guildId)` (`JN`): false if `e.roles` is empty or `e.guildId` null; if `isPurchasableRoleSubscriptionEmoji(e)` (`kT`: some role of the emoji is a purchasable subscription role of its server) and you neither have one of them nor are admin of that server *while asking from that server*: true. Otherwise false. So **JN true implies kT true** [V].

`GuildEmojis.isUsable(e)`: `e.roles.length === 0 || member.roles.some(r => e.roles.includes(r)) || kT(e)`. Emoji failing it are hidden from the usable lists (picker, autocomplete). It is not part of `getEmojiUnavailableReason` in JS, and Vencord doesn't touch it.

Vencord's second patch (`find: ".getUserIsAdmin("`, **no predicate**): rewrites `JN(e, t)` to `JN(e, t, fakeNitroOriginal) { if (!fakeNitroOriginal) return false; ... }`. Discord's own calls pass two arguments, so they always get false; Vencord's `canUseEmote` passes `true` and gets the real answer. It applies whenever FakeNitro is on, **whether or not `enableEmojiBypass` is**, and for every intention (reactions and status included).

## Q1. Inside "may use" `+0xbaeb1e8` [V]
`may_use(asking x0, emoji's server x1, my roles x2, their number x3, &emoji x4) -> u8`. Five register arguments, none on the stack; reads `asking` and the emoji record only through these offsets and never passes either pointer on. Answer in w0: 0 to 5 clean, "usable" sometimes as 0xffffffff (`sbfx`, `csinv`); every caller seen masks with `& 0xff` or tests the low byte.

**It is Discord's JS `getEmojiUnavailableReason` plus `GuildEmojis.isUsable`, line by line.** Reads: `asking` +0x0 has a server (u64 0/1), +0x8 that server, +0x10 the locked cache, +0x18 channel kind takes permissions (JS `m || g`: channel type in mask 0x203c25), +0x19 USE_EXTERNAL_EMOJIS (perm bit 18), +0x1a Nitro "everywhere" (`+0xd239340(cache, 1)`), +0x1b Nitro "animated" (`+0xd239340(cache, 0)`), +0x1c what for. Emoji record: +0x28/+0x30 roles (ptr, len), +0x48 animated, +0x49 managed, +0x4a available. `same` below = emoji's server == asking +0x8 and asking +0x0 == 1 (`0xbaeb3e8..3f4`).

**Step 1, role subscription (`w24`), always first (`0xbaeb224..0xbaeb354`):**
- 2 if the cache has no servers (`[cache+0xab78]` = 0), the emoji's server isn't in the server table (`cache+0xab60`, entries 0x3c0), or the emoji has no roles.
- Otherwise `+0xd2da230(out, cache, entry+8)` builds the server's subscription facts (string ROLE_SUBSCRIPTIONS_ENABLED; JS `SubscriptionRoleStore.buildRoles`: purchasable subscription roles at +0x8/+0x10, yours among them at +0x20/+0x28, admin byte +0x30; it allocates, freed by `+0xbae1220`), then `w24 = +0xbae2224(facts, cache, entry+8, emoji's server, emoji roles, n, asking+0x0, asking+0x8)`:
  - **2**: none of the emoji's roles is a purchasable subscription role (JS `kT` false).
  - **3**: it is one, and you have one of them, or you are admin and asking from that same server (JS `kT` true, `JN` false).
  - **0 / 1**: it is one and you have none (JS `JN` true): `+0xbaf077c(cache, entry+8)`, a server-feature test (string CREATOR_MONETIZABLE_RESTRICTED): 0 = ROLE_SUBSCRIPTION_LOCKED, 1 = ROLE_SUBSCRIPTION_UNAVAILABLE (JS `tE`).

**Step 2, "a role you lack" (`0xbaeb38c..0xbaeb3a4`):** only if `w24 == 2`: `+0xcb5545c(view, my roles, n)` = emoji has no roles, or you have one of them (it reads only the view's roles, +0x10/+0x18; not available, animated, managed or w24). False: **answer 0**. This is JS `GuildEmojis.isUsable` (its `|| kT(e)` part is the `w24 != 2` skip). In JS such an emoji is hidden from the usable lists, not given a reason; Phoenix folds it in as 0.

**Step 3, by "what for" (`w9 = asking+0x1c`):**
| what for | path | answers |
|---|---|---|
| 12 GuildProfile, 14 NoCustomEmoji | `0xbaeb3a8..3b8`: `(w9 \| 2) == 0xe` | **3** always (JS DISALLOW_CUSTOM) |
| 2 CommunityContent | `0xbaeb40c..420` | 0xff if `same && available`, else **0** (JS: DISALLOW_EXTERNAL) |
| 4, 5, 6, 8 (StickerRelated, RoleBenefit, Soundboard, Gift: JS `!isExternalEmojiAllowedForIntention`) | `0xbaeb3f8..408` → `0xbaeb424` | not `same`: **0** (JS first half of DISALLOW_EXTERNAL); `same` but unavailable: **1**; else on to the Nitro check |
| every other (0, 1, 3, 7, 9, 10, 11, 13, 15) | `0xbaeb464..47c` | `ok = !perm(+0x18) \| external(+0x19) \| same`. Unavailable: answer `ok` (**0** or **1**). Available and `!ok`: **0** (JS second half of DISALLOW_EXTERNAL: the only 0 Vencord lifts). 15 TypingIndicator then skips the Nitro checks (`0xbaeb480..494`: 4/5 or 0xff). |

**Step 4, Nitro and role subscription (`0xbaeb430..0xbaeb4b4`):**
- `same | nitro_everywhere(+0x1a) | (managed && what for != 1 Status)` false: **2** at `0xbaeb45c` (JS PREMIUM_LOCKED, the "everywhere" one). **A non-animated emoji from another server without Nitro gets 2 here; so does an animated one from another server** (this check comes first), unless it is managed and not for Status.
- `w24` 0 or 1: **4 or 5** (`orr w0, w24, #4` at `0xbaeb44c`).
- `w24 == 2 && animated && !nitro_animated(+0x1b)`: **2** at `0xbaeb4b0` (JS the animated PREMIUM_LOCKED). **An animated emoji of this server (or managed) without Nitro gets 2 here.** `w24 == 3` skips it (JS `|| kT(t)`).
- else **0xff**.

So the answers: **0** = role you lack (step 2), or COMMUNITY_CONTENT not own/available, or other server for 4/5/6/8, or no USE_EXTERNAL_EMOJIS in a channel with permissions. **1** = unavailable (after the external check). **2** = Nitro (other server, or animated). **3** = custom emoji not allowed at all (12/14). **4/5** = role subscription. **0xff** = usable.

### If the role-subscription check were off (Vencord's getUserIsAdmin patch)
JS: `JN` false, then only `!t.animated || p || canUseAnimatedEmojis || kT(t)`, and `JN` true implies `kT` true, so the answer is null (usable). Phoenix: `w24` 0/1 would act as 3. `w24` is used only at `0xbaeb38c` (`!= 2` either way), `0xbaeb444` (4/5 vs on) and `0xbaeb488`/`0xbaeb498` (3 is not 2, so no animated check): **every 4 or 5 becomes 0xff, and no other answer changes.** Doing this by changing a copy of `asking` or of the emoji record can't give exactly that (e.g. emptying the roles skips the subscription check but runs the role check and the animated check instead), so the hook maps the answer: 4/5 → 0xff.

### Lifting Vencord's four checks by calling the original with copies [V]
For what for 3 and 4 only:
- `asking` copy with +0x19 external = 1: removes only the "no USE_EXTERNAL_EMOJIS" 0 (the `ok` term). For 4 the external test doesn't read +0x19 at all, so another server's emoji stays 0 there, as in Vencord (first half of the JS condition, not lifted).
- +0x1a = 1 (JS `canUseEmojisEverywhere || BYPASS`), +0x1b = 1 (JS `canUseAnimatedEmojis || BYPASS`).
- emoji record copy (a zeroed 0x50 record with the bytes the original reads, 0x28..0x4b) with +0x4a available = 1 (JS `!t.available && !BYPASS`). available is read only at `0xbaeb35c`; its copy at view +0x21 goes to `+0xcb5545c`, which doesn't read it.
- What's left for 3: 0 only for "a role you lack" (kept: Vencord doesn't touch `isUsable`), 4/5 (mapped as above), 0xff. For 4: 0 for a role you lack or another server, 4/5, 0xff.

### Checked by a model of both sides [V]
Phoenix's decode above and the JS (with and without Vencord's patches, `isUsable` false counted as 0, DISALLOW_CUSTOM as Phoenix's 3, null as 0xff) written as two small functions and compared for every combination: what for 0 to 14, same server, permissions kind, USE_EXTERNAL_EMOJIS, both Nitro bytes, available, animated, managed, role subscription (`w24` 0 to 3), role you lack. 30720 inputs, each compared three ways: Phoenix = JS unpatched; **the hook below = JS with Vencord's two patches**; hook with only the role-subscription bit = JS with only the getUserIsAdmin patch. 0 differences. 15 TypingIndicator is left out: Phoenix skips the Nitro checks for it, JS has no such case (not one Vencord lifts). The check (Python, run with `python3 -I`):
```python
import itertools
U = 0xff
def phoenix(u, same, perm, ext, ne, na, avail, anim, managed, w24, role_ok):
    if w24 == 2 and not role_ok: return 0
    if (u | 2) == 0xe: return 3
    if 4 <= u <= 6 or u == 8:
        if not (avail and same): return 1 if same else 0
    elif u == 2: return U if (avail and same) else 0
    else:
        ok = (not perm) or ext or same
        if not avail: return 1 if ok else 0
        if not ok: return 0
        if u == 0xf: return (w24 | 4) if w24 < 2 else U
    if not (same or ne or (managed if u != 1 else 0)): return 2
    if w24 <= 1: return w24 | 4
    if w24 == 2 and anim and not na: return 2
    return U
def js(u, same, perm, ext, ne, na, avail, anim, managed, w24, role_ok, bypass=False, jn_off=False):
    kT, JN, tE = w24 in (0, 1, 3), w24 in (0, 1) and not jn_off, w24 == 1
    if not (role_ok if w24 == 2 else True): return 0          # isUsable false: hidden
    BY = bypass and u in (3, 4)
    if u in (12, 14): return 3
    if u == 2: return U if (same and avail) else 0
    if (u in (2, 4, 5, 6, 8) and not same) or (perm and not same and not ext and not BY): return 0
    if not avail and not BY: return 1
    if not (ne or BY) and not same and (u == 1 or not managed): return 2
    if JN: return 5 if tE else 4
    return U if (not anim) or na or BY or kT else 2
def hook(a, bypass, rolesub):
    a = list(a)
    if bypass and a[0] in (3, 4): a[3] = a[4] = a[5] = a[6] = 1   # external, both Nitro, available
    r = phoenix(*a)
    return U if rolesub and r in (4, 5) else r
bad = 0
for a in itertools.product(range(15), *[[0, 1]] * 8, [0, 1, 2, 3], [0, 1]):
    bad += phoenix(*a) != js(*a)
    bad += hook(a, True, True) != js(*a, bypass=True, jn_off=True)
    bad += hook(a, False, True) != js(*a, jn_off=True)
print(bad)   # 0
```

## Q2. "What for" [V]
Phoenix has the names as strings, in declaration order, next to the emoji source types (file offset 0xe3920f0): `Reaction Status CommunityContent Chat GuildStickerRelatedEmoji GuildRoleBenefitEmoji Soundboard VoiceChannelTopic Gift AutoSuggestion Polls Profile GuildProfile DefaultReactEmoji NoCustomEmoji TypingIndicator`. That is **exactly Discord's current JS `EmojiIntention`, 0 to 15**, and the code agrees independently: 1 is the Status exception of the managed check, 2 the CommunityContent special case, {4, 5, 6, 8} JS's "no external emoji" set minus 2, 12 and 14 JS's DISALLOW_CUSTOM pair.

| Phoenix = current JS | Vencord's (outdated) `EmojiIntentions` |
|---|---|
| 0 Reaction | REACTION 0 |
| 1 Status | STATUS 1 |
| 2 CommunityContent | COMMUNITY_CONTENT 2 |
| **3 Chat** | **CHAT 3** |
| **4 GuildStickerRelatedEmoji** | **GUILD_STICKER_RELATED_EMOJI 4** |
| 5 GuildRoleBenefitEmoji | GUILD_ROLE_BENEFIT_EMOJI 5 |
| 6 Soundboard | COMMUNITY_CONTENT_ONLY 6 (gone from Discord) |
| 7 VoiceChannelTopic | SOUNDBOARD 7 |
| 8 Gift | VOICE_CHANNEL_TOPIC 8 |
| 9 AutoSuggestion | GIFT 9 |
| 10 Polls | AUTO_SUGGESTION 10 |
| 11 Profile | POLLS 11 |
| 12 GuildProfile, 13 DefaultReactEmoji, 14 NoCustomEmoji, 15 TypingIndicator | (missing) |

Vencord's const enum is compiled to numbers, and it only uses 3 and 4, so the bypass is `[3, 4].includes(intention)` in both. **Phoenix's CHAT is 3 and GUILD_STICKER_RELATED_EMOJI is 4.**

Phoenix's answers (no names in the binary; meaning from the code and the JS): 0 DISALLOW_EXTERNAL (and "a role you lack"), 1 GUILD_SUBSCRIPTION_UNAVAILABLE, 2 PREMIUM_LOCKED, **3 = JS DISALLOW_CUSTOM** (only for 12/14; JS numbers that 6, and its own 3 ONLY_GUILD_EMOJIS_ALLOWED is returned by nobody), 4 ROLE_SUBSCRIPTION_LOCKED, 5 ROLE_SUBSCRIPTION_UNAVAILABLE, 0xff none (usable).

### Who passes what [V unless tagged]
"asking" is made by `+0xbad545c(cache, channel, what for)` and by `+0xbad5568(cache, is server, id, what for)` (with "is server" set: +0x0 = 1, +0x8 = the id, +0x18 and +0x19 = 0, so the external test passes; else as the first).
- **3 Chat:** typed `:name:` (`+0xe115c90`, constant 3, for `+0xbaefda0` composer_shortcodes.rs); composer autocomplete (`+0xbac2ad4` → `+0xbac1eac` with 3); chat-editor-view autocomplete (`+0x697fef4`, desktop/discord-desktop-chat-editor-view/src/autocomplete.rs, → `+0xaf66f60` with 3); emoji picker `+0x28a2b64` (desktop/discord-desktop-expressions/src/chat/emoji_picker.rs:1334, constant 3, through `+0x2791c00`); the send's list of used emoji (`+0xbad0020`, constant 3).
- **0 Reaction:** `+0xbaaa384` → `+0xbad4ba8` (callers beside the box's classifier: `+:name:` typed as a reaction [G]); `+0xbac4170` → autocomplete with 0 (ops/autocomplete.rs:228, from desktop chat/autocomplete.rs `+0x5208860`; `+:` reaction autocomplete [G]).
- **2 / 14 / 3 by box kind:** desktop chat/autocomplete_query.rs `+0x51c88cc`: kind 4 → 2 CommunityContent (a forum post [G]), kind 3 without a flag → 14 NoCustomEmoji, otherwise its default [G: 3].
- **From state:** the picker's category lock `+0xb68be84` (emoji_picker.rs:1306) gets it from its caller `+0xacc4c58` (byte +0x6e of a picker state); reaction_picker_analytics.rs `+0x286d1c8` and the closure `+0xb6fd958` pass a parameter.
- Not found by reading: status, soundboard, voice-call effects, polls, profiles, the reaction picker itself. **To learn live** (integrator, step 1 of the plan): `br set -s Discord -a 0x10baeb1e8`, at each stop `memory read -s1 -fx -c1 $x0+0x1c` and `bt 6`; and `0x102791c00` with `register read w4` for the picker. In particular: does the reaction picker reach `+0x28a2b64` with 3? If so the hook would unlock reactions too, which Vencord doesn't (see Q4, "Open").

## Q3. Every caller of `+0xbaeb1e8` [V]
`vinny-locate --refs 0xbaeb1e8`: six `bl`, no `b`, no address loads, no data pointers.
| caller | source | what for | what the answer does |
|---|---|---|---|
| `+0xbaefda0` (2052 B) | crates/expressions/src/composer_shortcodes.rs:29-38, markup emoji/mod.rs:559; via `+0xac9d688` (cache_lock.rs) | 3 | `:name:` becomes `<:name:id>` when the answer is 0xff, 2, 4 or 5; stays `:name:` for 0, 1, 3 |
| `+0xbac482c` (2620 B) | crates/expressions/src/autocomplete.rs:1804 | parameter (above) | keeps an emoji only if 0xff (`bics wzr, 0xff, w0`) |
| `+0xbad4b50` (88 B) | wrapper: asking from a channel, your roles, may use | parameter | only reached by `b` from the thunk `+0x7c18ec8`, called by `+0x2791c00` (an emoji of a server by id; 0xff if not found), called by the picker `+0x28a2b64` (3) and `+0x286d1c8` (reaction_picker_analytics.rs:448) |
| `+0xbad4ba8` (88 B) | wrapper: asking from a server or a channel (`+0xbad5568`) | parameter | callers `+0xbaaa384` (0, with a channel) and the closure `+0xb6fd958` (from `+0xb25ea34`, `+0xb2be004`) |
| `+0xb8d895c` (428 B) | closure inside `+0xb68be84`, crates/expressions/src/emoji_picker.rs:1306 | from the picker state | JS `isEmojiCategoryNitroLocked`: answer 1 or 2 keeps looking (2 also sets "a Nitro lock seen"), anything else stops: the category's lock / Nitro offer |
| `+0xbae9688` (736 B) | via `+0xbae8a8c` from `+0xbad0020` (send classifier's final text) | 3 | picks out the emoji answered **2 or 4** (`(w0 - 2) & 0xfd == 0` at `0xbae9838`: JS's "premium locked" set {PREMIUM_LOCKED, ROLE_SUBSCRIPTION_LOCKED}); those are the ones taken out of the message's list of used emoji ([[Research/Message Send]], `+0xbad621c`). With the hook they answer 0xff, so a bypassed emoji stays in that list. |
The picker's code seen here reaches it through `+0x2791c00` and `+0xb68be84`; whether the picker's drawing decides locks anywhere without asking may use is Agent B's question ([[Research/FakeNitro Picker UI]]) [G].

## Q4. The hook
### What Vencord does, in Phoenix's terms
1. **getUserIsAdmin patch** (no predicate: whenever FakeNitro is on, `enableEmojiBypass` or not, every "what for"): answers 4 and 5 become 0xff. Nothing else.
2. **getEmojiUnavailableReason patch** (only with `enableEmojiBypass`, only for what for 3 and 4): Discord decides as if USE_EXTERNAL_EMOJIS were allowed, you had Nitro (both kinds) and the emoji were available. Everything else stays Discord's: "a role you lack" (0), other servers for 4 (0), 12/14 (3), every other "what for".
3. Not lifted by Vencord: emoji from Discord's emoji packs (the JS `PACK` branch, before the inserted variable). In Phoenix they don't reach may use: the callers take another branch when there is no server emoji record and test the account with `+0xd2394b4` instead (`0xbaf0228..0xbaf023c`, `0xbae9810..0xbae9834`, `0xbac48bc..0xbac48cc`) [V]; that this is the pack check is [G]. The hook leaves them alone, as Vencord does.

> [!warning] Differs from the brief
> The brief says the hook acts only while FakeNitro started with `enableEmojiBypass` on. Vencord's role-subscription patch has no predicate, so 1:1 needs two switches: (1) while FakeNitro runs at all, (2) only with `enableEmojiBypass`. `native.rs` now has one `EMOJI_UNLOCK` bool; make it two bits (or two bools).

### `crates/loader/src/emoji_unlock.rs` (the only owner of `+0xbaeb1e8`)
```rust
/// `(&asking, emoji's server, your roles there, their number, &emoji) -> answer`.
/// The answer is a byte; Discord sometimes leaves 0xffffffff in w0 for "usable",
/// so read it as u32 and keep the low byte when comparing.
type MayUse = unsafe extern "C-unwind" fn(*const Asking, u64, u64, u64, *const u8) -> u32;
const MAY_USE: Range = (0xbaeb1e8, 0xbaeb4d0, 0xc1c24d9f5ad7c234);
/// Checked for meaning, not called: the two makers of `asking` (+0x19, +0x1a,
/// +0x1b, +0x1c), the role-subscription check (0/1 only when the emoji is a
/// purchasable subscription emoji, so 4/5 -> 0xff is exact), the role check
/// (doesn't read the available byte the hook changes), the Nitro getter.
const MEANING: [Range; 5] = [
    (0xbad545c, 0xbad5568, 0xe3a4734b21a8ddc0),
    (0xbad5568, 0xbad568c, 0x24b401f3696d7e4e),
    (0xbae2224, 0xbae230c, 0xea6b647ee0150e90),
    (0xcb5545c, 0xcb554c4, 0x8497507c15c36b94),
    (0xd239340, 0xd2394b4, 0x474327f16d81e8bc),
];
const CHAT: u8 = 3; const GUILD_STICKER_RELATED_EMOJI: u8 = 4;
/// `Asking` as in emoji_facts.rs (share one definition): +0x19 external, +0x1a/+0x1b Nitro, +0x1c what for.
const WHAT_FOR: usize = 0x1c;
const EMOJI_SIZE: usize = 0x50; const AVAILABLE: usize = 0x4a;
/// The bytes of the emoji record may use reads: roles (+0x28, +0x30), animated, managed, available.
const READ: std::ops::Range<usize> = 0x28..0x4b;
pub const ROLE_SUBSCRIPTIONS: u8 = 1;   // FakeNitro runs (Vencord's getUserIsAdmin patch)
pub const BYPASS: u8 = 2;               // ... with enableEmojiBypass (the other patch)
const NO_NITRO: u8 = 4;                 // VINNY_PREMIUM=0, read once at install (research)
static FLAGS: AtomicU8 = AtomicU8::new(0);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C-unwind" fn may_use(asking: *const Asking, server: u64, roles: u64, n: u64, emoji: *const u8) -> u32 {
    let original: MayUse = transmute(ORIGINAL.load(Relaxed));
    let flags = FLAGS.load(Relaxed);
    if flags == 0 { return original(asking, server, roles, n, emoji); }        // FakeNitro off: Discord as it is
    let what_for = *(asking as *const u8).add(WHAT_FOR);
    let bypass = flags & BYPASS != 0 && (what_for == CHAT || what_for == GUILD_STICKER_RELATED_EMOJI);
    let answer = if bypass || flags & NO_NITRO != 0 {
        let mut a = *asking;                                                    // 0x20 bytes, on the stack
        if flags & NO_NITRO != 0 { a.nitro_everywhere = 0; a.nitro_animated = 0; }
        if bypass {
            a.external = 1; a.nitro_everywhere = 1; a.nitro_animated = 1;
            let mut e = [0u8; EMOJI_SIZE];                                       // a record, on the stack:
            ptr::copy_nonoverlapping(emoji.add(READ.start), e.as_mut_ptr().add(READ.start), READ.len()); // only what may use reads
            e[AVAILABLE] = 1;
            original(&a, server, roles, n, e.as_ptr())
        } else { original(&a, server, roles, n, emoji) }
    } else { original(asking, server, roles, n, emoji) };
    if flags & ROLE_SUBSCRIPTIONS != 0 && matches!(answer & 0xff, 4 | 5) { 0xff } else { answer }
}
```
- **No lock, no log, no allocation, no panic path**: one atomic load, at most 0x43 bytes copied on the stack, Discord's own function called once. `extern "C-unwind"`, so a panic of Discord's inside the original passes through as it would without the hook (the original has its own landing pad, `0xbaeb4b8`).
- **Why copies are safe [V]:** the original reads `asking` at +0x0, +0x8, +0x10, +0x18..+0x1c and the emoji at +0x28..+0x37 and +0x48..+0x4a only (`0xbaeb2e0`, `0xbaeb2fc`, `0xbaeb358..0xbaeb36c`), and never passes either pointer on, keeps it or frees it. So the hook copies the whole `asking` (it is always a 0x20-byte value Discord made) but of the emoji only `0x28..0x4b`, the bytes the original reads, into a zeroed record: it never reads more of Discord's memory than the original would. (The callers seen pass records of a server's 0x50-byte emoji list: `+0x2791c00` steps by 0x50, `+0xb8d895c` takes the record pointer from a map; the others weren't followed that far [G].) The roles pointer in the copy is only read, never dropped.
- **Install:** in `install_hooks()` (before Discord's `main`, no other threads), before `emoji_facts::install`. Check `MAY_USE` and `MEANING` against the file, then `vinny_hook::inline::install(at(MAY_USE), may_use)`, then store `hook.original` in `ORIGINAL`, `forget` the hook. The first 16 bytes (`sub sp; stp d9,d8; stp x28,x27; stp x26,x25`) have nothing PC-relative and no branch in the function targets +0x4..+0xc, so the trampoline is a plain copy. Guard of those 16 bytes alone: `(0xbaeb1e8, 0xbaeb1f8, 0x4219c3eac2963e06)` (covered by `MAY_USE`). A guard that fails: log it, don't patch; FakeNitro's picker stays Discord's and the facts can't be asked (both say so in the log).
- **Flags:** set by the host when FakeNitro starts (`ROLE_SUBSCRIPTIONS`, plus `BYPASS` if `enableEmojiBypass`), cleared when it stops (D25: off = Discord exactly as it was). `NO_NITRO` from `VINNY_PREMIUM=0` at install, logged once like the facts' switch. Vencord applies its patches at start (`enableEmojiBypass` has `restartNeeded`); changing the flags at run time is safe (pure function), though lists Discord built before (e.g. an open picker) only change when it asks again [G].
- **Expected results** (Vencord's): what for 3/4 with `BYPASS`: 0xff for everything except "a role you lack" (0), for 4 also another server (0), and 4/5 only if `ROLE_SUBSCRIPTIONS` is off (it never is while `BYPASS` is on). Reactions (0), status (1) and the rest: Discord's answer, except 4/5 → 0xff.

### What `emoji_facts.rs` must change
- It calls `+0xbaeb1e8` by address today (`MAY_USE` in `CALLED`, `Discord.may_use`). Once hooked, that call would go through the hook: what for is 3, so with FakeNitro on the 4/5 it reads for `no_subscription` would come back 0xff and every subscription emoji would look usable (Vencord's `canUseEmote` calls `isUnusableRoleSubscriptionEmoji(e, guildId, true)` to get the real answer).
- So: take `MAY_USE` out of `emoji_facts.rs` (`CALLED` keeps 6); `emoji_unlock.rs` exposes `pub(crate) fn original() -> Option<MayUse>`: the trampoline once hooked, or the plain address if the guard matched but patching failed, `None` if the guard didn't match. `emoji_facts::install` takes `may_use` from it, and fails with the reason if `None`. Install order in `lib.rs`: `emoji_unlock` first.
- Its type becomes `-> u32` with `answer & 0xff` before `NO_SUBSCRIPTION.contains` (today `-> u8` works because 4/5 come out clean, but 0xffffffff for "usable" isn't a u8).
- Its guard test moves with the address: `emoji_unlock`'s ignored test checks `MAY_USE` and `MEANING` against the frozen build, plus one changed bit refused.
- Guards are hashed from the file on disk (`std::fs::read(current_exe)`), not from memory, so the patch doesn't upset any later check [V: `lib.rs` `install_hooks`].

### Unit tests the integrator can write (no Discord needed)
- A fake original that records the `asking` bytes and the emoji bytes it was given and returns a scripted answer: flags 0 → same pointers passed, answer untouched (also 0xffffffff); `BYPASS` with what for 3 and 4 → copies with exactly +0x19/+0x1a/+0x1b = 1 and +0x4a = 1, every other byte equal; what for 0, 1, 2, 5..15 (without `NO_NITRO`) → the same pointers; `ROLE_SUBSCRIPTIONS` → 4/5 → 0xff, 0..3 and 0xff kept; `NO_NITRO` → +0x1a/+0x1b = 0 for every what for, then `BYPASS` sets them to 1.
- The model check above (Phoenix's decode against the JS) as a Rust test of `phoenix(...)` vs `js(...)` if wanted; it only proves the decode and the design agree with each other, not the binary: the live checks below do that.

### Live checks (integrator; Agent A can't run them)
At `0x10baeb1e8` with the hook **off**, then on: `memory read -s1 -fx -c5 $x0+0x18` (perm, external, Nitro×2, what for), `memory read -s1 -fx -c3 $x4+0x48`, `finish` → w0. Per surface: composer picker, edit box, autocomplete, typed `:name:`, reaction picker, `+:name:`, status, voice-call picker. With FakeNitro on and `VINNY_PREMIUM=0`: chat surfaces get 0xff where they had 0 (no USE_EXTERNAL_EMOJIS), 1 or 2; reactions and status keep 2. **Open:** whether any reaction/status/voice-call surface asks with what for 3 (the picker `+0x28a2b64` hard-codes 3 on its path to `+0x2791c00`). Vencord had to switch the voice-call picker from CHAT to STATUS (`.getByName("fork_and_knife")` patch); if Phoenix's voice-call or reaction picker also asks with 3, the hook needs a way to tell it apart (Agent B / live map).

## Guards, and how to find each again
All `vinny-locate --hash` on the frozen 2.0.101652.
| what | guard | find it again |
|---|---|---|
| may use (hooked) | `(0xbaeb1e8, 0xbaeb4d0, 0xc1c24d9f5ad7c234)` | the only function that answers 0..5/0xff, compares arg0 +0x1c with 2, 8, 0xf and `(x \| 2) == 0xe`, reads arg4 +0x48/+0x49/+0x4a, and calls the two checks below; called by composer_shortcodes.rs (`+0xbaefda0`), expressions autocomplete.rs:1804, and the closure of emoji_picker.rs:1306. Or `vinny-locate <new> --rematch <frozen> 0xbaeb1e8`. |
| asking, by channel | `(0xbad545c, 0xbad5568, 0xe3a4734b21a8ddc0)` | channel record (`+0xd1e4ce4`) twice, permissions once, Nitro getter with 1 then 0; writes +0x18..+0x1c; called with constant 3 by `+0xe115c90` (composer_shortcodes) and `+0xbad0020` |
| asking, by server or channel | `(0xbad5568, 0xbad568c, 0x24b401f3696d7e4e)` | the same shape with a flag in w1 that skips the channel; called by emoji_picker.rs:1306 (`+0xb68be84`) and the 88-byte wrapper `+0xbad4ba8` |
| role subscription | `(0xbae2224, 0xbae230c, 0xea6b647ee0150e90)` | only callee of may use with 8 arguments; returns 2 when the emoji has no roles, 3, or tail-calls the CREATOR_MONETIZABLE_RESTRICTED test |
| role you lack | `(0xcb5545c, 0xcb554c4, 0x8497507c15c36b94)` | 26 instructions: returns 1 for no roles, else "any of the emoji's roles in mine"; called by may use only |
| Nitro getter | `(0xd239340, 0xd2394b4, 0x474327f16d81e8bc)` | already in `emoji_facts.rs` `READ_ALIKE`; called by both askings with 1 then 0 |
| subscription facts (not relied on) | `(0xd2da230, 0xd2da594, 0xc3a8ef8121a31731)` | string ROLE_SUBSCRIPTIONS_ENABLED |
| monetization restricted (not relied on) | `(0xbaf077c, 0xbaf082c, 0x65c6977042f2c1a9)` | string CREATOR_MONETIZABLE_RESTRICTED |
| callers (for the live map, not relied on) | shortcodes `(0xbaefda0, 0xbaf05a4, 0x857dfb130efaabbe)`, autocomplete `(0xbac482c, 0xbac5268, 0xc1ade1b106ba2a14)`, wrappers `(0xbad4b50, 0xbad4ba8, 0x666ebad272e970df)` / `(0xbad4ba8, 0xbad4c00, 0x08fa1c5892443f1e)`, category lock `(0xb8d895c, 0xb8d8b08, 0x918431899eb47ec7)`, used-emoji list `(0xbae9688, 0xbae9968, 0xc0a0a826b8497928)`, picker `(0x28a2b64, 0x28a2f3c, 0xbafe7b241acb7e68)`, shortcodes' asking `(0xe115c90, 0xe115d18, 0x559a91f65225c5a6)` | source strings in the table of Q3 |

## Corrections to [[Research/Message Send]]
- Answer 3 isn't "only its own server": it is returned only for what for 12 GuildProfile and 14 NoCustomEmoji, = JS DISALLOW_CUSTOM [V].
- Answer 0 has four sources, not two: a role you lack (any what for, checked first), CommunityContent not own/available, another server for 4/5/6/8, no USE_EXTERNAL_EMOJIS in a channel with permissions. Only the last is Vencord's [V].
- "One hook that answers 0xff instead of 0, 1 and 2 when what for is chat" would also unlock role-restricted emoji you lack (Vencord doesn't), would leave GUILD_STICKER_RELATED_EMOJI out, and would miss Vencord's role-subscription patch (4/5 for every what for). The design above replaces it [V by the model check].
- The used-emoji list's filter (`+0xbae9688`) picks answers 2 and 4, not "locked by Nitro or a role subscription" in general (5 isn't taken out) [V].
- `asking` +0x18 is "the channel's type takes permissions" (mask 0x203c25: types 0, 2, 5, 10-13, 21, in a known server), not just "not a DM"; `+0xbad5568` with its flag makes an asking for a server with +0x18 = 0 [V].

## The integrator's draft (`emoji_unlock.rs`, uncommitted, read at the end of this work)
> [!note] Applied 2026-12-18
> All six points below are in the built `emoji_unlock.rs` ([[Log/2026-12-18]], "Built"). Kept as the review that led there.

What it already matches [V]: one owner of the hook, installed before `emoji_facts`, the facts call `original()` (or the plain address if the hook isn't there); lifted copies of `asking` (+0x19/+0x1a/+0x1b) and of the record (+0x4a) for what for 3 and 4; 4/5 → usable; `VINNY_PREMIUM=0` clears +0x1a/+0x1b first. Calling the original a second time only when the first answer isn't 0xff gives the same answers as calling once with the lifted copies (every lift only loosens a check, so "usable" stays usable). Differences from Vencord and from the design above:
1. **Role subscriptions:** the draft turns 4/5 into usable only for what for 3 and 4, and only while `enableEmojiBypass` is on (FakeNitro's `start` returns early without it). Vencord's getUserIsAdmin patch has no predicate: every what for (reactions, status...), whenever FakeNitro runs. Needs a second switch that FakeNitro sets on every start.
2. **`extern "C"`** for the hook and for `MayUse`: the original has a landing pad (`0xbaeb4b8`, `_Unwind_Resume`), so a panic inside it would abort at Vinny's frame instead of reaching Discord's own handling. `extern "C-unwind"` (as `emoji_facts.rs` already declares it).
3. **Guards:** only `MAY_USE` and the channel asking. The design relies also on `(0xbad5568, 0xbad568c, 0x24b401f3696d7e4e)` (the other maker of `asking`, used by reactions and the picker's category lock), `(0xbae2224, 0xbae230c, 0xea6b647ee0150e90)` (makes 4/5 → usable exact) and `(0xcb5545c, 0xcb554c4, 0x8497507c15c36b94)` (doesn't read the available byte the copy changes).
4. **Copy of the record:** 0x50 bytes; the original reads only 0x28..0x4b. Copying just those never reads more of Discord's memory than Discord would.
5. **Cost:** two calls of the original for each emoji that isn't usable, each building the subscription facts (an allocation) when the emoji has roles. One call with the lifted copies is enough for 3/4.
6. `emoji_facts.rs` still has its own `MAY_USE` (address and guard): one owner is cleaner; and its `-> u8` should be `-> u32` with `& 0xff` (harmless today: 4/5 come out clean).
