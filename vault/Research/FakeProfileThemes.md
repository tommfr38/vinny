---
tags: [research, plugin]
---
# FakeProfileThemes

Port of Vencord's `fakeProfileThemes`. Discord 2.0.102170, offsets from the image's start. [V] read in code, [L] seen live, [G] guess. Neighbour: [[Profile Plugins - Popout]] (NoProfileThemes), whose four hooks are shared.

## How
- The colours are `[#rrggbb,#rrggbb]` in Unicode's invisible tag characters (U+E0000 + ASCII) in the bio. Same reading and writing as Vencord.
- The profile view `+0xe107880(cache, user, server?, server)` makes what is drawn of a profile, from the record that `+0xe135968` (same arguments) finds. [V]
- In that record: the server's part at `+0x290` (first word 2: none), an `Arc` of the account's own part at `+0x480` (part at `+0x10`). In a part: `+0x58` and `+0x70` are the two texts the editor's `+0xe04401c` compares. `+0x58` is the bio by Discord's own field order (bio, pronouns, accent colour, banner) [G, to be seen], `+0x88` the banner [V].
- Theme colours in the view: `+0x3c8` four 32-bit words (1, primary, 1, accent; first word 2: none), `+0x3e0` light or dark, by the primary's brightness (as `+0xe1080c8` does). [V]
- The card is painted in the theme colours only if the view's Nitro byte `+0x3e1` is 2 (`+0xcfa840` in `+0xcf953c`; it asks `+0x563ddec`). So Vinny writes 2 there too, only where the bio's colours are used. [V]
- The popout's banner reads the colours itself (`+0xe687838`); during the banner of the user last asked for it gets the same pair. [V]
- `+0xe10b51c` (the raw theme) is left as it is: the profile editor compares your changes with it, so fake colours can't be saved as real ones.

## Differences from Vencord
- Left out: the "Fake Profile Theme" section and the "Copy 3y3" button in Discord's own profile editor, and the preview in the plugin's settings. No place in the editor was looked for.
- The colour pickers are a hex box and twenty swatches each. They start with your bio's colours if your profile was drawn since the start, else black.
- Somebody whose Nitro ran out but still has theme colours stored: the bio's colours are used. Vencord shows the stored ones.
- With NoProfileThemes on, others have no theme at all.

## To check on screen
1. Settings: choose two colours, "Copy 3y3", paste into your bio, save: popout, full profile and the profile beside a DM have them, banner too. The bio itself shows no odd characters.
2. "Fake colors" on a Nitro account with a theme: the bio's win; "Nitro colors": Nitro's.
3. Plugin off: as before, without a restart.
4. The profile editor doesn't say there are unsaved changes.

## Seen on screen
2026-12-28, an account without Nitro: the banner had the bio's colours in the popout, your own popout and beside a DM; the card stayed plain, because the Nitro byte was left alone. With the fix (above) the whole card has the two colours beside a DM and in the full profile, buttons and boxes follow, and the profile editor doesn't say there are unsaved changes. Off: gone at once. The pickers and "Copy 3y3" work.

Not seen: "Nitro First" on an account that has both.

The bio's box shows the invisible characters as small squares while you edit it, and one backspace deletes them all.
