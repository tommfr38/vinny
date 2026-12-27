# TypingTweaks

Stable 2.0.102170. [V] read in the binary, [L] seen with lldb or on screen, [G] a guess. Seen on screen 2026-12-27, with typing events made up on this computer (nothing sent; the test code is gone again): one person in a DM, three and five in a server's channel, pictures, two role colours, a click on a name opens the profile, off = Discord's line. Not seen: a gradient role, the three options one by one.
Code: `crates/loader/src/typing_tweaks.rs`, settings in `crates/vinny/src/plugins/typing_tweaks.rs`.

## Discord's line
- View `+0x394dea8(view, window, cx)`: channel `+0x3e0`, `+0x3e8` 1 with a server (id `+0x3f0`), 2 without a channel [L].
- Names come from `+0x394090c`; `+0x399fa20` makes the sentence (1, 2, 3 or several people; "several" too when three names don't fit) as runs of 0x20 bytes: a `String`, then at `+0x18` whether it is bold: names are, and so is "Several people" [L]. The first version took bold for a name and left "Several people" standing; now a name must also be somebody's who types. The view keeps it at `+0x430`.
- Drawn by `+0x399f71c` > `+0x384cb60` > `+0x384c0dc` > `+0x384c738`; with somebody's own typing emoji by `+0x384c9c4` > `+0x384bdd4` > `+0x384c5a4` [V]. The two last ones are `(runs, count, cx, small) -> node`, only borrow the runs, and are hooked.
- `+0x39a0188` is the same sentence for screen readers. Left alone [V].

## Vinny's
- Around the view: which channel is drawn. In place of the two: a node with a child that draws itself, so Discord's box, text size and colour stay.
- Names are matched to people by text; one left over on both sides is the same person. Anyone else stays a bold name without a picture.
- People come from `typing_list.rs`, which now also notes DMs and groups. Role colour: the highest role with one, from the cache, on a thread.

- Switched on while somebody types, the line changes when Discord draws it anew. A picture never loaded before takes a moment.

## Differences from Vencord
- With more than three typing, Vencord says "and N others" with N the number of people it *named*, which is wrong for five or more. Here it is the number left: always 2.
- Gradient role colours are drawn in their first colour [G].
