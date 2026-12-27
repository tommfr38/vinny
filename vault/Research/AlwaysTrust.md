# AlwaysTrust

Stable 2.0.102170. [V] read in the binary, [G] a guess. The hook loads and Discord runs with it on, alone and with the other plugins; **a click on a link was not tried by Claude** (it may not click web links): the owner's test.
Code: `crates/loader/src/always_trust.rs`.

- `+0xb74dc0c(..; x8 = answer)` wraps `+0xb73b27c`. First word: 0x4c open, 0x4d "Leaving Discord" (URL +0x8, domain +0x20), 0x4f download, 0x50 from the blocked domains (`+0xbc79c70`), below 0x4b app links [V]. Meaning of 0x4e and 0x50's dialog [G].
- `domain`: 0x4d becomes 0x4c, the domain string freed. Nothing saved. Both answers have the link at +0x8, and Discord's drop (`+0x3a9ca34`) frees +0x20 for 0x4d only, so the rewrite leaves nothing behind [V].
- Byte +0x38 of 0x4d: the link isn't http or https (`+0xd6ca824`) [V]. Discord asks about those on trusted domains too, unless the protocol is trusted (`+0xb74da38`). Vencord only patches `isTrustedDomain`, so this popup stays here as well.
- `file` exists here: `+0xd6d95f8` answers "is a download" and is made to say no while `+0xb74dc0c` runs, so the blocked-domain and domain checks still follow [V].
- `+0xb740fe4` is about a DM's channel, not trust; not used.
- The function gets only the address, never the link's text [V]. So a masked link ("google.com" leading elsewhere) opens without a warning: that is what the plugin removes, in Vencord too.
