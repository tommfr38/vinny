# IrcColors

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-27: names in a group's and a server's chat, a reply's preview, both member lists, a colour for each person, off = as before, at once.

Code: `crates/loader/src/irc_colors.rs`, `crates/vinny/src/plugins/irc_colors.rs`. No new hooks.
- [V] A name's colour is an `Option<Hsla>`: u32 tag 1, then h, s, l, a.
- [V] Chat: argument `x3` of `+0x3ae4b88`. A ready styled name (gradient) is dropped.
- [V] Reply preview: model `+0x2f8` in `+0x6618b08`, swapped for the one draw.
- [V] Member rows: facts `+0x280` in all three row functions; `+0x681bf50` reads it.
- [V] The author's id comes from `name_facts.rs`, so a new row may show the role colour for one frame.
- [G] `@intrnl/xxhash64` hashes UTF-8. Only a non-ASCII seed could differ.

Differences from Vencord: a deleted message's name without a role colour stays MessageLogger's red
(Vencord shows the IRC colour). Option changes need no restart.

Not seen on screen: compact mode, each option by itself, together with ShowMeYourName.
