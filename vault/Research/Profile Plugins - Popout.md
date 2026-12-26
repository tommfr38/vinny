# Profile Plugins - Popout

ShowConnections and NoProfileThemes, for [[Profile and Server Plugins]]. Built 2026-12-26 for Discord stable 2.0.102170; offsets from the image base. **Both work, seen on screen on 2026-12-26:** the icon row on your own and others' small profiles, tooltips, copying a name, opening a link; a themed friend's full profile plain with the plugin on and red with it off, your own theme kept.
[V] = read in the binary, [G] = a guess. Vencord's source: `showConnections`, `noProfileThemes`.

Code: `crates/loader/src/connections.rs`, `profile_themes.rs`, `review_card.rs` (the shared hooks), `ui.rs` (`add_built_in`); options in `crates/vinny/src/plugins/`.

## ShowConnections
- **Place:** the hooks of [[ReviewDB - Card]] (BODY, BLOCKS). They now work if ReviewDB or ShowConnections runs. Both on: the icons come right before the card, as with Vencord, where both patches insert at the same spot and the later one lands first.
- **Where it shows:** user popout and the profile beside a DM. Not in the account's own panel, the full profile or the settings' previews (as the card).
- **Options:** `iconSize` (32, at least 1), `iconSpacing` (Compact 4 px, Cozy 6 px, Roomy 8 px; default Cozy). `iconSize` is a text box, because the settings page can't edit numbers. Tweak: `show-connections:<size>:<gap>`. Applies without a restart.
- **Accounts** [V]: the view at `+0x8d0` is 2 until the profile is loaded; the list's pointer is at `+0xc90`, its count at `+0xc98`. The view takes the record from the cache when it opens and again when the request ends, then draws again. So no lock and no request of ours.
- **An account** [V]: 0x98 bytes. Rust strings (room, pointer, length): type `+0x0`, id `+0x18`, name `+0x30`. Metadata `+0x48`. Verified `+0x90` (the only flag; the record has five JSON fields).
- **Icons:** Discord's own files, drawn with gpui's `img(path)` (`+0x9e25c00`), as Discord does with other built-in colour pictures [V]. Light or dark follows the profile's own text colour (light text: dark icons), so a Nitro theme counts.
- **Skype** [V]: its address is `skype:<id>?userinfo`, the id encoded as `encodeURIComponent` does (`+0xe923790`, mode 1). Vinny opens exactly that shape itself; what plugins may open stays http(s).
- **Hand cursor** [V]: a style's byte `+0x27d` is `mouse_cursor` (named by the style's own debug printer `+0xaa3e2fc`), 5 is the pointing hand (table of `+0x9f4789c`, entry 5 calls `pointingHandCursor`). `Style::pointing_hand` in `ui.rs`. If its guard fails, only the hand is missing.
- **Tooltip:** name, a check on a star if verified, link or copy icon. It is moved sideways to stay inside the row, because a popout cuts off what sticks out [G]. A name over about 130 px wraps.

| Function | Range | Hash |
|---|---|---|
| `(&account, out)`: address, first word -1: none | `0xe6878b0..0xe6883f0` | `0x7b0e3fa5d176bb9f` |
| `(type, length, dark) -> (path, length)`: icon, 0: none | `0x9236520..0x9236838` | `0x990ed22ac6906c71` |
| light icons / white icons (its tables, not called) | `0x923577c..0x9235e40` / `0x9235e40..0x9236520` | `0xfdc584f74dba76ec` / `0x858cd060ca6b8489` |
| `(type, length, old Twitter) -> (type, length)` | `0xe2f4a6c..0xe2f4adc` | `0xeed9e87b2471d3a8` |
| `(app) -> bool`: Twitter looks old; the full profile asks it | `0x9976870..0x99769e0` | `0xb0f1daba9a49bc58` |
| a style's fields by name / the cursor's number for macOS (not called) | see `CURSOR` in `connections.rs`: `(0xaa3e2fc, 0xaa3ed1c, 0xf579aacef6e596c8)` / `(0x9f4789c, 0x9f47ee4, 0x759623184739ad7e)` | |

## NoProfileThemes
- **What Discord does** [V]: the "profile view" function fills a 0x3e8-byte record; its first word is 2 without a profile. `+0x3c8` = tag of the theme colours (2: none), `+0x3cc` and `+0x3d0` the colours, `+0x3e0` = light or dark (2: neither). It fills them only if the owner's Nitro allows it: Vencord's `canEditThemes`.
- **The avatar tint** [V]: `+0x3e1` is the owner's Nitro (0 none, 1 Classic, 2 Nitro, 3 Basic; made from the raw kind at `+0xe107a4c`, written at `+0xe108360`). Where it is 2 (`+0x563ddec`), a profile without theme colours is still tinted: the missing colours come from the avatar's picture (`+0x90fdea0`, asked with the avatar's address), or a fixed pair until those are known. That was the plum. Without Nitro nothing is tinted: Discord's own plain.
- **Who asks** [V]: the full profile (`+0x72e2d48`, `+0x72e2ec4`, `+0x752ab78`, `+0x753283c`; the byte is copied to `+0x281` of the display record by `+0xa8a4e10`), the popout and the profile beside a DM (`+0xcfa83c`, then `+0xbcfe70`), a light or dark flag in their banner (`+0xcba0a8`). All ask only for the tint; no other reader was found in the profile's code.
- **What Vinny does:** after the call, writes 2 to `+0x3c8` and `+0x3e0` and 0 to `+0x3e1`, unless the user is you. Those are Discord's own bytes for "no theme" and "no Nitro". You: cache `+0x3870` isn't 2 and `+0x3898` is the id.
- **Two ways past it** [V]: a function that gives the raw colours, whoever has them (a popout in some states, the full profile's editor), and the popout's banner, which reads them from its view without asking about Nitro. Both are covered; the banner by a mark that is only set while somebody else's banner is drawn.
- Not touched [V]: usage statistics (`+0xb7ec6c0`), and `+0xe045c8c`, which puts your own unsaved edits onto a view.
- The banner is drawn after its profile was asked for [V]: its only caller `+0xced9ec` calls `+0xcf953c` first (`+0xceda58`), which asks for the same user (`+0xcf9858`), then the banner (`+0xcedb44`). So "you" is known by then.
- Four `around` hooks, none with stack arguments. The switch applies without a restart.

| Function | Range | Hash |
|---|---|---|
| profile view `(cache, user, server?, .., out)` | `0xe107880..0xe108468` | `0xbdad33b03c9d189f` |
| raw theme colours `(cache, user, server?, out)` | `0xe10b51c..0xe10b720` | `0x1d992671bc8378f9` |
| popout banner `(view, data, window, cx)`; user at view `+0x2630` | `0xcb88fc..0xcbc2ac` | `0x7e4c6c845480cea2` |
| colours of a loaded part `(part, out)`; at part `+0xe0` | `0xe687838..0xe687884` | `0x250a81f0eabd2c2a` |

## Different from Vencord
- `iconSize` ends at 512, above any profile's width. A row holds at most 255 icons.
- An account whose type Discord has no icon for is left out. Vencord's row would fail as a whole.
- Links go to the browser; there is no OpenInApp in Vinny.
- An account without a readable name keeps its icon; with no page either, a click does nothing.
- The old port's `verifiedOnly` is gone: Vencord has no such option. `profiles.rs` (only this port used it) is gone too.

## Unsure
- [G] The content's width (268 px in a popout, 308 px beside a DM, from Discord's 300 and 340 [V]). It only decides how far tooltips are moved.
- [G] The size of the check in the verified mark, and the two colours by name (`interactive-muted`, `interactive-icon-active`).
- One path of the full profile (`+0x752a010`) also tints without Nitro, for anybody, if a byte of its state (`+0x10c`) or an app-wide value (`+0x9101330`) is set. [G] Editing your own profile, and an experiment or setting. Left alone: it is Discord's own look for everyone then.
- The moderator view (`+0x35f1fa4`) shows avatar colours for everybody, Nitro or not [V]. Left alone.

## Look at on screen
1. Popout and DM side profile of someone with several connections: icons, order, wrapping, both icon looks (light and dark app theme, a themed profile).
2. Tooltip at the first, middle and last icon of a line, a long name, a verified and an unverified account.
3. The hand cursor over an icon. A click on one with a page (GitHub, Steam; Skype opens its app) and on one without: "Copied to clipboard!".
4. Someone without connections: nothing, no gap. A profile opened for the first time: the row comes with the rest.
5. Icon size and each margin, changed while a profile is open.
6. ReviewDB alone, ShowConnections alone, both, neither.
7. NoProfileThemes on: a themed Nitro friend's popout, side profile and full profile (dialog, left card, Message button) look like those of a friend without Nitro, no plum. A banner without a picture keeps the plain colour it has for everybody; yours keeps its theme. Off: all as before.
8. Twitter/X: which of the two icons Discord's full profile shows, and that the row shows the same.
