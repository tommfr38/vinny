# BetterRoleDot (not ported)

Stable 2.0.102170. [V] read in the binary, [G] a guess. No plugin yet; this is where the reading stopped.

- [V] Discord's dot is a gpui view `RoleDot` (`discord-desktop-kit/src/role_dot.rs`). Six copies of its draw: `+0x2153afc`, `+0x24d5fe8`, `+0x607aed8`, `+0x66ba768`, `+0x6833c6c`, `+0x7667080`, each `(x0 = &RoleDot, x8 = element)`.
- [G] In the view, `+0x40` is the colour (hsla, 16 bytes), `+0x50` the size.
- [G] Click to copy: replace the six, put the element in a box with a mouse-down listener (as `better_role_context.rs` does), check the element's size first.
- Not looked at: where the role colour setting ("dot") is read, needed for `bothStyles`; the dot of a profile's role pill (`copyRoleColorInProfilePopout`, pill `+0x73cbc18`).
