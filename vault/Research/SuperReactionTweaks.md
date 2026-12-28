# SuperReactionTweaks

Stable 2.0.102170. `crates/loader/src/super_reactions.rs`, `crates/vinny/src/plugins/super_reaction_tweaks.rs`.

## Default to super
- [V] The emoji picker's state is made by `+0x630cb80` (0x15a8 bytes through x8, one caller). It writes the switch `state+0x15a2` = 0. The picker's update flips that byte when the switch is clicked (`+0x6342354`).
- [V] The search box's words (`+0x630ca94`): `state+0xd8` set: "Find the perfect emoji"; else `+0x15a2` set: "...Super Reaction"; else "...reaction". So `+0xd8` = 0 is a picker opened to react.
- [G] Nothing later resets the switch on opening, and writing it at creation is enough for the pill and the send.
- Nitro: `premium_type` of the account on screen, from READY. [G] A change without a new READY is not seen.

## Effects at once
- [V] `+0x23337dc` counts matching effects (`+0x22bd5d4`, its only caller) and drops the new one if more than 4 play (`cmp x0, #4`). Vinny answers the count with 0 or 5 by the limit.
- [V] The count is of effects matching a key (two words, an id, a byte), not of all effects on screen. [G] The key is emoji + message.

## Differences from Vencord
- The slider is a choice between its eight marks. It is not greyed out while "unlimited" is on.

## To check on screen (with Nitro)
Add a reaction: the picker starts in Super Reaction mode; the message box's emoji picker does not. Limit 0: no burst animation plays.

Seen on screen: not yet.
