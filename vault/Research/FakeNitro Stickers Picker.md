# FakeNitro: stickers in the picker (Discord's "sendability")

Agent (stickers), 2026-12-18. Build: **stable 2.0.101652** only. Offsets count from vmaddr 0x100000000; the file address is 0x100000000 + offset. Tags: **[V]** read in the code (the binary, or Discord's or Vencord's JS), **[L]** seen live, **[G]** guess. Static reading only: Discord was not launched and lldb was not used, so nothing here is [L] yet. The emoji version is in [[Research/FakeNitro Picker]] and [[Research/FakeNitro Picker UI]]. The send side (another agent) is in [[Research/FakeNitro Stickers Send]].

## In short
- Phoenix ports Discord's `getStickerSendability` line by line as **one function, `+0xd56fd1c(ctx, sticker) -> u8`**, with the same answers 0/1/2/3. It answers the picker lists, the picker's item padlock and inspector, the composer's sticker suggestions **and Discord's own send check** [V].
- Phoenix's `canUseCustomStickersEverywhere` is **perks byte +0x44**. It is filled from the Nitro feature check **`+0xd239340(cache, 2)`**. Nothing calls that check with a literal 2: only the perks loop `+0xd5cd2d4` asks feature 2, one feature at a time [V].
- `available` is one byte, **sticker +0x118**, read once at `+0xd570008`. It is the only way to answer 3 [V].
- **Design: two hooks, one for each of Vencord's two patches.** Hook `+0xd239340` and answer feature 2 only (patch 1). Hook `+0xd56fd1c` and, when Discord's answer is 3, ask again as if the sticker were available (patch 2). Both pass straight through when the setting is off.

## Sources
- Vencord `src/plugins/fakeNitro/index.tsx` (main, read 2026-12-18) [V]:
  - Patch 1: `find: "canUseCustomStickersEverywhere:"`, `$&()=>true,_$&`.
  - Patch 2: `find: '"SENDABLE"'`, `/\i\.available\?/` → `true?`.
  - Both patches are behind `enableStickerBypass`, which defaults to **true** and has `restartNeeded: true`. Its description reads "Allows sending fake stickers (also bypasses missing permission to use stickers)".
  - The send listener `stickerBypass` sends a real sticker only if `sticker.available !== false && ((premiumType > 1 && hasPermission(USE_EXTERNAL_STICKERS)) || sticker.guild_id === currentGuildId)`. Pack stickers are left alone.
- Discord's web client JS: `web.2855cc471b54d119.js` plus 311 chunks, the copy the emoji agents read (scratchpad `djs/`) [V].
- The frozen binary `~/Library/Application Support/Vinny/reference/stable-2.0.101652/Discord.app/Contents/MacOS/Discord`. Read with llvm-objdump and `vinny-locate` (`--refs`, `--at`, `--fn`, `--hash`) [V].

## Discord's JS `getStickerSendability` (module 361670, `W$`) [V]
The `StickerSendability` enum: SENDABLE 0, SENDABLE_WITH_PREMIUM 1, NONSENDABLE 2, SENDABLE_WITH_BOOSTED_GUILD 3.
```js
function getStickerSendability(sticker e, user t, channel n) {
    if (t == null) return 2;
    let i = PremiumUtils.canUseCustomStickersEverywhere(t);        // Vencord: always true
    if (isStandardSticker(e)) return 2 * (getStickerPack(e.pack_id) == null);
    if (isGuildSticker(e) && n != null)
        return getSelfMember(e.guild_id) == null ? 2
            : e.available /* Vencord: true */
                ? (n.guild_id != null && n.guild_id !== "" && n.guild_id === e.guild_id ? 0
                   : n.guild_id == null || can(USE_EXTERNAL_STICKERS, t, n) ? +!i : 2)
                : 3;
    return 2;
}
```
- `canUseCustomStickersEverywhere(user)` is `hasPremiumFeature(STICKERS_EVERYWHERE, user)` (ProductCatalog module 678022, export `PL` = `V(e){return f(STICKERS_EVERYWHERE,e)}`, re-exported by PremiumUtils) [V].
- STICKERS_EVERYWHERE is in the TIER_0 (Basic) and TIER_2 (Nitro) sets but **not** TIER_1 (Classic) [V]. Vencord's send side says the same with `premiumType > 1`.
- **Web callers of `canUseCustomStickersEverywhere`** (whole cached bundle and chunks) [V]: `W$` itself, plus the two sticker picker list variants. Those compute `y = canUseCustomStickersEverywhere(user)` and pass it as `canUseStickersEverywhere` to the picker's Nitro upsell. Vencord's patch 1 changes all three. The web sticker popout's chunk is not in the cache, so whether it calls the function too is [G].
- **Web consumers of `W$`** [V]:
  - Picker (239601): 3 is filtered out of the lists. A server section is `isNitroLocked` when all its stickers answer 1. An item looks locked when the answer is not SENDABLE.
  - Inspector (745421): `isLocked = W$ !== SENDABLE`.
  - Recent stickers (256449): keeps answers other than NONSENDABLE.
  - Click (172552): 0 selects the sticker; 1 tracks PREMIUM_PROMOTION_OPENED and opens the Nitro upsell; 2 and 3 do nothing.
  - Search (633014): splits results into sendable and sendable-with-premium.
  - `queryStickers` (53799), the autocomplete suggestions: filtered with `W$`.

## Phoenix's port: `+0xd56fd1c(ctx x0, sticker x1) -> u8` [V]
Guard `(0xd56fd1c, 0xd570090, 0xa2e929fc7cfaef35)`. One function serves every caller. Branches, in order:
1. `ctx+0x0 == 0` (nobody signed in) → **2**.
2. Sticker kind byte **+0x119**:
   - **1 (standard/pack):** pack tag `[x1]` bit 0 clear → 2. Otherwise look up the pack id (+0x8) in the cache's pack table (count cache+0xaa00; control/mask +0x9e8/+0x9f0; 0x88-byte entries, hash `+0x7c2095c`, eq `+0x7c25200`): found → **0**, not found → **2**.
   - **2 (server sticker):**
     - `ctx+0x10 == 2` (the channel isn't known) → 2.
     - Sticker server tag +0x10 == 0 → 2.
     - Look up the sticker's server (+0x18) in the server table (cache+0xab78 count, +0xab60/+0xab68). Not there → 2.
     - Membership (JS `getSelfMember`): the entry's member tag at entry−0x120 is 0 → 2. Tag 1: compare `ctx+0x8` (your user id) with `[[entry−0x128]+0xe8]`. Otherwise use the member map `+0xd0804e8(entry−0x130, hash, &ctx+0x8)`. Not a member → 2.
     - **`+0xd570008 ldrb w9,[sticker,#0x118]; cbz w9 → +0xd570028 mov w0,#3`**: this is the **`available` check** (Vencord's patch 2 site). It is the only place that answers 3.
     - Available: `ctx+0x10 != 1` (a DM, no server) → `ctx+0x30 ^ 1`. Same server (`cmp x23,x22`) → **0**. Otherwise use **`ctx+0x31`** (USE_EXTERNAL_STICKERS): 0 → 2; 1 → `ctx+0x30 ^ 1`; 2 (not asked yet) → `+0xe1d363c(&ctx+0x31, ctx)` fills it, then the same test.
   - Any other kind → 2.

The answers are the JS ones, so `ctx+0x30 ^ 1` is the JS `+!i`. `i` = **ctx+0x30**, stickers everywhere.

### The ctx (0x32 bytes, plain data, owns nothing) [V]
Two builders fill it.
- **`+0xd191b88(out x8, cache x0, channel x1)`**, guard `(0xd191b88, 0xd191df8, 0xe455a23554573f65)`. It is called by the picker model builders `+0xa9cfcd0`/`+0xa9d1c90` and by the autocomplete builder `+0xbac32c4`.
- **Inline in the send check `+0xd1918c8`** (below).

| off | what |
|---|---|
| +0x0 | signed in (cache+0x3180 != 2) |
| +0x8 | your user id (cache+0x31a8) |
| +0x10 / +0x18 | the channel's server: tag (0 none/DM, 1 server, 2 channel not found) and id. Channel table cache+0x3698.., 0xc0-byte entries |
| +0x20 | cache |
| +0x28 | channel id |
| **+0x30** | **stickers everywhere** = perks byte +0x44, from `+0xd23c8a8(out, cache)` (`+0xd191d50`; the byte is read at `+0xd191d54` from `sp+0x54`) |
| **+0x31** | USE_EXTERNAL_STICKERS, lazy: 2 = not asked. `+0xe1d363c` guard `(0xe1d363c, 0xe1d36a0, 0x5bffbc15ab41d1ab)` asks `+0xd28f554(cache, channel)` bit 37 and writes 0/1 here. Sendability is its only caller |

### Sticker record (via `+0xd7b8b00(L+0xa980, id)`, L = the locked cache; = lock word+0xa990) [V][L]
+0x0/+0x8 pack (tag, id); +0x10/+0x18 server (tag, id); +0xc0 name (String); +0x110 (used by the picker's filter `+0xdbe1870` and autocomplete `+0xd87bc30`); **+0x118 available**; **+0x119 kind** (1 pack, 2 server); +0x11a format. On the server path, sendability reads only +0x10, +0x18, +0x118 and +0x119; on the pack path, only +0x0, +0x8 and +0x119.

### Every caller of sendability (`--refs 0xd56fd1c`) [V]
| caller | call | what it does with the answer |
|---|---|---|
| `+0xa9cfcd0` picker model (strings "Search Results", "Available with Nitro", "Stickers you might like", "Favorites", "Frequently Used"), guard `(0xa9cfcd0, 0xa9d1c90, 0x99c94a8b031c0c3c)` | `+0xa9d030c` | 0 → main list (sp+0x248); **1 → the second list (sp+0x438), the "Available with Nitro" section [G which label]**; 2/3 → item dropped (`+0xa9cdf9c`). In its other mode (flag sp+0x54) it sorts by the item byte +0x58 instead (below) |
| `+0xa9d1c90` second picker model, guard `(0xa9d1c90, 0xa9d3bd8, 0x4b852285d68f4336)` | `+0xa9d22f0` | same three-way split |
| `+0xa9e4338` (from `+0xa9dcca0`/`+0xa9e324c`, used by both models), guard `(0xa9e4338, 0xa9e4794, 0xb02c2f5eb20cb197)` | `+0xa9e46ac` | drops only answer 2, keeps 0/1/3 (like JS recent stickers `!== NONSENDABLE`) [G which list] |
| `+0xbacda34` item maker, guard `(0xbacda34, 0xbacdb54, 0x3b5d90c81c4af3b6)` | `+0xbacda5c` | item +0x58 = (answer == 1) Nitro-locked; +0x59 = (answer == 3) boost-locked; **+0x5a = (answer != 0) locked**; +0x5b = sticker +0x11a |
| `+0xbac32c4` autocomplete (ops/autocomplete.rs: via `+0xaf6525c` :160/:164 and `+0xaf67304` :31), guard `(0xbac32c4, 0xbac408c, 0x61750ba4c1c15438)` | `+0xbac35d4` | **only answer 0 is suggested** (`cbnz w8 → skip`) |
| `+0xd1918c8` send check (channel_map.rs:247), guard `(0xd1918c8, 0xd191b54, 0x5627807290269f1f)` | `+0xd191ae4` | answer returned to `+0xac8fb2c`, which **refuses the send unless it is 0** |

Item maker callers: `+0xa9d0270`, `+0xa9d2254`, `+0xa9dca74`, `+0xa9dcb20`, `+0xa9e3008`, `+0xa9e4274`, `+0xa9e460c`.

## Stickers everywhere: where perks +0x44 comes from [V]
- **Feature 2 is STICKERS_EVERYWHERE**, shown two ways:
  1. The feature check's tail `+0xdb86524` maps Phoenix's 0-based feature to the server's proto perk number through a jump table (byte table `0x11360c2cd`): 0 → 1 ANIMATED_EMOJIS, 1 → 2 EMOJIS_EVERYWHERE, **2 → 3 STICKERS_EVERYWHERE**, 3 → 4 SOUNDBOARD_EVERYWHERE, 4 → 19 CUSTOM_CALL_SOUNDS, 5 → 5, 18 → 12 VIDEO_FILTER_ASSETS… Past 3, Phoenix's order is not the proto's.
  2. The per-tier lists: Basic `[0,1,2,8,18,21,22,23]` (`0x1135b9ea0`), Classic `[0,1,5,6,8,11,13,15,21,22,23]` (`0x11360f575`), Nitro 0..27 (`0x11360f580`). Basic has exactly two features Classic lacks: 2 and 18. That is the web client's TIER_0 minus TIER_1 (STICKERS_EVERYWHERE and VIDEO_FILTER_ASSETS).
- Chain: perks builder **`+0xd23c8a8(out x8, cache)`** (strings getUserMaxFileSize), guard `(0xd23c8a8, 0xd23cc14, 0x0bbc75b39f6194e6)` → **`+0xd419780`**, guard `(0xd419780, 0xd419c10, 0x932e48dfc42a0479)` → **`+0xd5cd2d4`**, guard `(0xd5cd2d4, 0xd5cd47c, 0xcd2229b03325439b)`.
  - `+0xd5cd2d4` walks the feature list 0..0x1b (bytes `0x1135ba8c8`) and keeps each `f` for which **`+0xd239340(cache, f)`** answers true (`+0xd5cd324`, `+0xd5cd3f0`). The result is a Vec<u8>.
  - `+0xd419780` turns that Vec into bytes with slice-contains `+0x93b0478`: +0x42 f0, +0x43 f1, **+0x44 f2**, +0x45 f3, +0x46 f4, +0x47 f5, +0x48 f9, +0x49 f7, +0x4a f0x18, +0x4b f8, +0x4c f0xa, +0x4d f0x17 …. It also **keeps the Vec in the perks at +0x18 (cap, ptr, len)**.
  - Each function in the chain has one caller: `+0xd5cd2d4` ← `+0xd419780` ← `+0xd23c8a8`.
- **Callers of the feature check `+0xd239340`** (`--refs`) [V]:
  - `+0xacd8e28` (premium.rs:107): features from its callers 0xc, 0xb, 6, 0xa, 0x11, 0x10.
  - `+0xb1f7bb4`: 0x12.
  - `+0xbad545c` ×2 and `+0xbad5568` ×2: the emoji asking builders, 1 and 0.
  - `+0xd0ed15c` ×2 and `+0xd1aaff8` (tail): 0x18.
  - `+0xd239fc0`: 0xd/0xe.
  - The perks loop ×2: any feature.

  **Only the loop can pass 2.** The tail `+0xdb86524` is reached only from `+0xd239340` (4 tail branches). No data references.
- The other perks builder `+0xd56f880` (nitro_subscriber_home.rs, perks of a given tier for the Nitro page) does **not** call `+0xd239340`, so the hook leaves it alone.

### Every reader of perks byte +0x44 (= JS `canUseCustomStickersEverywhere`) [V]
I checked every call site of the perks builder (84 sites through `+0xd23c8a8`, thunk `+0x7c1d978`, `+0xafaa2c4` premium.rs:101, and thunk `+0x7c16260`; 29 thunk sites). For each, I followed the out pointer for 400 instructions and looked for loads of +0x40..+0x58, then confirmed the unclear ones by hand. The readers of +0x44:

| reader | what it gates |
|---|---|
| `+0xd191b88` ctx builder | ctx+0x30 for the picker and autocomplete |
| `+0xd1918c8` send check | its inline ctx+0x30 (`+0xd191aa0`) for Discord's own send check |
| `+0x280f17c` (sticker_picker.rs:3207/3232), guard `(0x280f17c, 0x280f944, 0x5bac9f86ceb91cc0)` | the picker's **floating upsell** ("sticker-floating-upsell", "Unlock every sticker with [{nitroTierName}]", "Sticker Picker Floating Upsell"). Called by the old picker `+0x280ba58` and the refresh picker `+0x282aed8`. Same as the web `canUseStickersEverywhere` → upsell |
| `+0x274a0e8`, guard `(0x274a0e8, 0x274a1c0, 0xf7e68992cda38dea)` | sticker popout facts (byte 0 = everywhere) for ops/sticker_popout.rs `+0x27e8758` |
| `+0xb84be28` (two sites), guard `(0xb84be28, 0xb84c69c, 0xd3f036d6d7e617da)` | sticker popout description: picks the text variant ("from this server. Get Nitro to use it everywhere", "Get Nitro and join the server" …) from kind, membership, perks +0x40 and +0x44. Reached from `+0x275d16c` → `+0x273dcdc` → `+0x28714f4` → thunk `+0x7c18464` |

- **The feature list at perks +0x18..+0x30.** Its only named reader is the has-feature helper `+0xd56f820(perks, f)`. Its callers (`+0xacb0700`, `+0xace35ac`, `+0xaf55578`, thunk `+0x7c1ebe4` ← `+0x5e47b0`) ask 0x18 and 0x1b, never 2 [V].
- A reader that searches the list inline for 2 can't be ruled out statically [G]. Any such reader would be asking "stickers everywhere?" by definition, which is exactly what patch 1 changes.

## Hook design (exact to Vencord's two patches)
Both hooks follow the `emoji_unlock.rs` pattern: `vinny_hook::inline::install`, an `extern "C-unwind"` hook, and a pure function `fn(original, flags, …)` for the tests. The hooks take no lock, write no log and allocate nothing. Flags come from the plugin through `crate::native`. A new `native::sticker_unlock()` carries bit `BYPASS = 0x01`, published while FakeNitro is on with `enableStickerBypass` true (Vencord's default: true). The research bit `NO_NITRO = 0x80` is set when `VINNY_PREMIUM=0` is read at install, as in `emoji_unlock.rs`. **Flags 0 → both hooks call the original with Discord's own arguments and return its answer unchanged** (D25: plugin off = Discord as it was).

### Hook A: "stickers everywhere" (Vencord patch 1)
- **Target `+0xd239340(cache x0, feature w1) -> w0`**, guard `(0xd239340, 0xd2394b4, 0x474327f16d81e8bc)`. Hookable: the first 16 bytes are `mov; mov; add; mov`, and no branch in the function targets them [V].
- Answer:
  ```rust
  fn everywhere(original: Feature, flags: u8, cache: u64, feature: u64) -> u32 {
      if feature & 0xff != STICKERS_EVERYWHERE /* 2 */ || flags == 0 { return original(cache, feature) }
      if flags & BYPASS != 0 { return 1 }
      if flags & NO_NITRO != 0 { return 0 }
      original(cache, feature)
  }
  ```
- Return a full `u32` 0/1, not a Rust `bool`. The perks loop tests it with `cbnz w0` (`+0xd5cd3f8`), which reads all 32 bits. Pass the original's answer through untouched.
- **Effect:** perks +0x44 and the perks feature list hold feature 2 for every perks built while the flag is on. That covers all five +0x44 readers: picker ctx, send ctx, floating upsell, both popout functions. This is Vencord's "replace the function for every caller".
- Every other feature, and feature 2 with flags 0, is Discord's own answer.
- The perks are rebuilt on every ask [V]:
  - each consumer calls `+0xd23c8a8` itself;
  - every path through `+0xd23c8a8` reaches `bl +0xd419780` at `+0xd23ca54`;
  - after it, only +0x30 (max file size) is adjusted before the struct is copied out, so +0x44 is the loop's answer.

  So a flag change counts at once. Vencord needs a restart (`restartNeeded`), and Vinny doesn't.
- Guards of meaning (checked, not hooked): `+0xd5cd2d4`, `+0xd419780` (feature 2 → +0x44), `+0xd23c8a8`, `+0xd191b88` (+0x30 ← +0x44), `+0xd1918c8`, and the tail `+0xdb86524` (see Risks).

### Hook B: `available` (Vencord patch 2)
- **Target `+0xd56fd1c(ctx x0, sticker x1) -> w0`**, guard `(0xd56fd1c, 0xd570090, 0xa2e929fc7cfaef35)`. Hookable: the first 16 bytes are `ldr; cbz (to +0xd56fde8, outside them); sub; stp`, and no branch in the function targets them [V].
- Answer:
  ```rust
  fn sendability(original: Sendability, flags: u8, ctx: *const u8, sticker: *const u8) -> u32 {
      let answer = original(ctx, sticker);
      if flags & BYPASS == 0 || answer & 0xff != 3 /* WITH_BOOSTED_GUILD */ { return answer }
      // Ask again as if available: a zeroed copy with the bytes the server path reads.
      let mut s = [0u8; 0x11a];
      s[0x10..0x20].copy_from_slice(&sticker[0x10..0x20]);   // server tag, id
      s[0x118] = 1;                                         // available (Vencord: `true?`)
      s[0x119] = sticker[0x119];                            // kind (2 here)
      original(ctx, s.as_ptr())
  }
  ```
- **Why this is exact:** Vencord's `available? → true?` changes the result only where `available` is false, and in Phoenix that is exactly the one place that answers 3 (only on the server path, after the membership test) [V].
- The second call runs the same lookups and takes the same "available" branch Discord would take. It passes Discord's real ctx, so if `+0xe1d363c` fills ctx+0x31 it writes the same fact Discord would have written. Nothing needs to be written back.
- NO_NITRO plays no part here: `available` is about the server's boosts, not your Nitro. NO_NITRO reaches sendability through ctx+0x30 (Hook A).

### What the picker then does (bypass on, no Nitro)
- Your other servers' stickers answer 0: same server → 0 as before; DM → `!everywhere` = 0; another server with USE_EXTERNAL_STICKERS → 0; without it → **2, as in Vencord** (the web `W$` with patch 1 is also 2 there).
- Stickers that had lost their boost slot answer 0/2 instead of 3. So they enter the lists instead of being dropped.
- The floating upsell goes. The popout text changes to the Nitro variant.
- Autocomplete suggests every answer-0 sticker.
- Pack stickers are unchanged (same as Vencord: neither patch touches them).

### What the send side must use (contract for [[Research/FakeNitro Stickers Send]])
- **Discord's own send check now passes foreign stickers.** `+0xac8fb2c` → `+0xd1918c8` → hooked sendability → 0. So without a send-side change, Discord sends the real sticker id and the server refuses it [G: the exact error]. `send_hook.rs` doesn't help: stickers never reach its `+0x5202de0` (its own header says so). The send side must act before or around the sticker check `+0xac8fb2c` (sticker task `+0x549c68c` → `+0xb1c4c8c` → `+0xac8fb2c`; also `+0xaedf1c0`, `+0xb1e39b4`).
- **Hooks A and B must not be switched on without that send-side change** (same setting, same release).
- Vencord's send test asks the **unpatched** facts. With both hooks in, `+0xd1918c8` and `+0xd191b88` give hooked answers. Export from the picker module:
  - `pub fn everywhere_original() -> Option<usize>`: Hook A's trampoline, or the plain `+0xd239340` if its guard passed but the hook stayed out.
  - `pub fn sendability_original() -> Option<usize>`: the same for Hook B.
  - **`pub unsafe fn real_sendability(cache, channel, sticker) -> u8`**, under the cache read lock (as `+0xac8fb2c` holds it):
    1. Build the ctx with `+0xd191b88(out, cache, channel)` (0x32 bytes, nothing to drop).
    2. Overwrite **ctx+0x30** with `everywhere_original(cache, 2) & 1`, or 0 under NO_NITRO.
    3. Call **`sendability_original(&ctx, sticker)`**.
  - Answer 0 = send the real sticker. Anything else, for a server sticker = the fake link. Pack stickers (kind 1) = leave alone.
  - This matches Vencord's `available && ((premiumType > 1 && perm) || same guild)`, up to two differences. (a) Discord also asks membership: a non-member's sticker answers 2, so it gets a link, where Vencord's test could say "send real" and the server would refuse. (b) In a DM, Vencord's `hasPermission` is true; Phoenix uses `!everywhere`, which is the same thing.

### Guards, and what a failed guard does
- **Hooked:** A `(0xd239340, 0xd2394b4, 0x474327f16d81e8bc)`, B `(0xd56fd1c, 0xd570090, 0xa2e929fc7cfaef35)`.
- **Relied on (checked):** ctx builder `(0xd191b88, 0xd191df8, 0xe455a23554573f65)`; send check `(0xd1918c8, 0xd191b54, 0x5627807290269f1f)`; perks chain `(0xd23c8a8, 0xd23cc14, 0x0bbc75b39f6194e6)`, `(0xd419780, 0xd419c10, 0x932e48dfc42a0479)`, `(0xd5cd2d4, 0xd5cd47c, 0xcd2229b03325439b)`; lazy perm `(0xe1d363c, 0xe1d36a0, 0x5bffbc15ab41d1ab)`; item maker `(0xbacda34, 0xbacdb54, 0x3b5d90c81c4af3b6)`.
- **For the send side:** the send check list `(0xac8fb2c, 0xac8fe8c, 0xa03cf6787c216d7b)` and channel perms `(0xd28f554, 0xd28fd74, 0x0fa3c9fd4df18d22)`.
- **The tail `+0xdb86524`:** its range is not a separate function for `--hash` (it is reached only by tail branches from `+0xd239340`). Hash it as `0xdb86524:0xdb866b0` ([[Research/FakeNitro Picker UI]] has `(0xdb86524, 0xdb866b0, 0x54958740f3ab7a44)`).
- **Guards hash the executable file**, not live memory: `settings_menu::section_hash` hashes `m.data`, read with `std::fs::read(current_exe)` (`lib.rs:322`) [V]. Hooking `+0xd239340` therefore does not trip the `emoji_unlock`/`emoji_facts` guards on the same range. `emoji_facts` only lists it as a read-alike and never calls it [V].
- **On a failed guard:** that hook stays out and one log line says why (as `emoji_unlock::install`). Keep the plain address as "original" only if that function's own guard passed (as `emoji_unlock`'s `ORIGINAL`), so the send side still works when a meaning guard failed.
- Install A and B **together or not at all**, since the picker would be half Vencord's otherwise. Test it with a guard test that flips one bit, as in `emoji_unlock.rs`.

### Unit tests to write
- `everywhere`:
  - flags 0 → original for every feature;
  - BYPASS → 1 for 2 and original for 0, 1, 3, 0x18;
  - NO_NITRO → 0 for 2 and original otherwise;
  - BYPASS|NO_NITRO → 1;
  - a feature byte with high garbage bits (`0x1_0000_0002`) still counts as 2;
  - the answer is a full `u32`.
- `sendability`: with a fake original over a fake ctx and sticker:
  - flags 0 → untouched, including 3;
  - BYPASS, answers 0/1/2 → untouched and the original called once;
  - BYPASS, answer 3 → the second call sees +0x118 = 1, the same kind and server, and Discord's ctx pointer;
  - pack stickers never reach the second call.
- `real_sendability`: ctx+0x30 is overwritten from the original feature answer, and from 0 under NO_NITRO.

## What Discord shows today (no hooks) [V unless tagged]
- **Picker lists:**
  - Answer 0 → the normal list.
  - Answer 1 → a separate list: the "Available with Nitro" section [G label]. Items are drawn locked (item +0x5a = 1, +0x58 = 1).
  - Answer 2/3 → not in the main models (`+0xa9cfcd0`, `+0xa9d1c90`).
  - `+0xa9e4338` keeps 3 and drops only 2 [G which list: probably Frequently Used/Favorites, like the web recent stickers].
  - The refresh picker's list (`+0x2839a40`, list.rs) copies item bytes +0x58..+0x5b into each 0x60-byte cell.
- **Inspector:** the refresh picker (`+0x282aed8` mod.rs, at `+0x282b9d0`) passes **item +0x5a (locked)** as w1 to the inspector `+0x28578f8` (inspector.rs). The inspector holds the "sticker-locked", "sticker-lock-badge" and "sticker-nitro-heading-backing-glow" ids.
- **Floating upsell:** "Unlock every sticker with Nitro", shown while perks +0x44 = 0.
- **Clicking a locked sticker:** not found statically [G]. By the web client (172552), answer 1 opens the Nitro upsell and 2/3 do nothing. Phoenix's own send check refuses anything but 0 ("sticker {name} can't be sent here", error tag 7), so Discord can't send a locked sticker even if a click reached the send task. To confirm live, see below.
- **Suggestions while typing:** yes [V]. ops/autocomplete.rs (`+0xaf6525c`, `+0xaf67304`) → `+0xbac32c4` builds the ctx and keeps only **answer 0**. The rows are drawn by `+0x28511f4` (chat/autocomplete_rows.rs, "ac-sticker", AUTOCOMPLETE_STICKERS_QUERY_MATCH). So today only stickers you could send appear; with the hooks, every sticker answering 0 appears. `/sticker` (chat/sticker_command.rs `+0x284fa54`, `+0x284ff34`) is a separate path that was not decoded [G].

## Risks
- **Send side first:** see the contract. Without it, the bypass makes Discord send stickers the server refuses.
- **Hook A is on a hot path:** the perks loop calls it about 28 times per perks build, and consumers build perks often. The hook adds one compare and one atomic load.
- **Hook A also changes the perks feature list (+0x18).** Every reader found asks other features (0x18, 0x1b). An inline reader of 2 would be a stickers-everywhere question, which patch 1 means to change anyway [G that none exists outside sticker code].
- **Popout text** changes to the Nitro-user variant. That is Vencord's global patch semantics. Whether the web popout changes too is [G] (chunk not cached).
- **The second call in Hook B reads a stack copy.** Only the server-path bytes are copied, and those are all the server path reads [V for this build; the guard covers the function]. A future build that reads more of the record would fail the guard first.
- **Membership:** a sticker from a server you left still answers 2 with the bypass, as in the web client with Vencord.
- **Pack stickers** (kind 1): neither hook changes their answer.

## Confirm live with lldb (Phoenix's addresses are file addresses; with `-s Discord`, lldb slides them)
Use `br set -s Discord -a <file address>`: with `-s`, lldb takes the address as a file address in that module and applies the ASLR slide itself. The alternative is `image list -o -f Discord` (slide S), then `0x100000000 + S + offset`. Never log user, server or sticker ids or names (D15): read tags and flags only, as below.
1. **Sendability, per caller:** `br set -s Discord -a 0x10d56fd1c`. On a hit:
   - `bt 2` shows which caller (return addresses `+0xa9d0310`, `+0xa9d22f4`, `+0xa9e46b0`, `+0xbac35d8`, `+0xbacda60`, `+0xd191ae8`).
   - `memory read -s1 -fx -c2 '$x0+0x30'` gives everywhere and the lazy perm (expect 0 and 2/0/1 without Nitro).
   - `memory read -s1 -fx -c2 '$x1+0x118'` gives available and kind.
   - `memory read -s8 -fx -c1 '$x0+0x10'` gives the channel tag (0 DM, 1 server).
   - `finish`, then `register read w0` (expect 1 for another server's sticker without Nitro, 3 for a sticker whose slot is gone).
2. **Everywhere into the ctx:** `br set -s Discord -a 0x10d191d54` → `memory read -s1 -fx -c1 '$sp+0x54'` (perks +0x44). With Hook A on, expect 1.
3. **The feature check asked for 2:** `br set -s Discord -a 0x10d239340 -c '($w1 & 0xff) == 2'` → `bt 3` (expect `+0xd5cd328`/`+0xd5cd3f4`), then `finish` → `register read w0`.
4. **Picker split:** `br set -s Discord -a 0x10a9d0310` → `register read w8`. That is the answer each sticker sorts by: 0 main, 1 Nitro list, else dropped.
5. **Item lock bytes:** `br set -s Discord -a 0x10bacdb08` (just after the four stores; x19 = the item) → `memory read -s1 -fx -c4 '$x19+0x58'` (Nitro-locked, boost-locked, locked, format).
6. **Inspector:** `br set -s Discord -a 0x1028578f8` → `register read w1` (the locked flag the inspector was given; hit by hovering a sticker in the refresh picker).
7. **Click on a locked sticker:** set breakpoints on `0x10ac8fb2c` (the send check; a hit means Discord tried to send) and `0x10d56fd1c`, click a Nitro-locked sticker, and `bt 12` on each hit to find the click handler. Then note whether a Nitro upsell opens.
8. **Suggestions:** type part of a sticker name. `br set -s Discord -a 0x10bac35d8` → `register read w0` per candidate (only 0 is kept).
9. **Discord's send check:** `br set -s Discord -a 0x10d191ae8` → `register read w0` (the answer `+0xac8fb2c` acts on), and `bt 6` to see which send path (sticker task `+0x549c68c` → `+0xb1c4c8c`, or `+0xaedf1c0`).

End on a plain launch (no research environment variables) and detach lldb.

## Checked live (integrator, 2026-12-18, pid 13536, plain launch, signed in to the alt: no Nitro)
`lldb_watch.py` on `+0xd56fd1c` with returns, opening the composer's sticker picker in the alt DM (26 hits) [L]:
- Called from the picker item maker (`lr` `+0xbacda60`, in `+0xbacda34`) and once from `+0xa9e46b0`, on the main thread; the ctx is on the stack.
- ctx +0x30 (stickers everywhere) = **0** and +0x31 = **2** on every hit: no Nitro, as expected.
- sticker +0x118 (available) = 1 on every hit; +0x119 (kind) = 1 or 2.
- Kind 1 (standard pack stickers) answered **0** (sendable); kind 2 (the alt's own server's stickers, in a DM) answered **1** (needs Nitro), which the picker shows padlocked. Matches the design: hook A turns +0x30 to 1, and kind 2 then answers 0.
