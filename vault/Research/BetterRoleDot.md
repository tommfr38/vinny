# BetterRoleDot

Stable 2.0.102170. [V] read in the binary, [G] a guess.

Code: `crates/loader/src/better_role_dot.rs`, `crates/vinny/src/plugins/better_role_dot.rs`.

## The dot's click
- [V] Every `RoleDot` that becomes an element does so in `+0x99bce1c (x0 = &dot, x8 = element)`: the six views of `leyline::hosted::role_dot` and Discord's role marker (`discord-desktop-kit/src/role_marker.rs`) among its callers. Colour (hsla) at `+0x50`, size at `+0x60` (`+0x811a078`).
- Vinny puts the element into a box with a mouse-down listener and the pointing hand. Left button copies `#rrggbb`, toast "Copied to clipboard!".

## Name and dot
- [V] The role style is byte 8 of the 16-byte display settings (`+0x84c74d0`): 0 in names, 1 next to names, 2 hidden.
- [V] It is looked at in `+0x90d53a4` (dot), `+0x90d5598` (name), `+0x90d5648` / `+0x90d56c8` (their gradients), `+0x90d53f8` (one of the two) and in two copies `+0x911df4c` (dot), `+0x911dff8` (name). Vinny hands each a copy of the settings with the style it needs; `+0x90d53f8` is asked twice.
- [G] No other function compares that byte (all direct callers of the colour conversion `+0x90d5094` were checked).

## Profile
- [V] A role pill's mark is made by `+0x522b2e0` (slot `+0x38` of the module's table, called from the pill builder `+0xcc31d0` through `+0xe398d0`): a `RoleDot` in the "next to names" style, else a plain circle. With the option on (and "both styles" off, as Vencord) the style read while it is made is "next to names".

Differences from Vencord: the copied colour is the one drawn (Discord's saturation and contrast settings change it) [G], not the role's stored one. No restart. The profile option leaves the pill's left padding as in your own style (4 px more than in the "next to names" style). [G] A profile view that builds its pills another way than `+0xcc31d0` keeps plain circles.

A click on a dot in the member list also opens the member's profile, as Vencord's does (it doesn't stop the click).

Seen on screen 2026-12-28: both styles in messages, replies, mentions and the member list, the copied colour, the profile option alone, off = as before. With Discord's own setting on "next to names" and hidden, "both styles" still colours name and dot (seen in the settings' preview).
