# Translate, under the message (stable 2.0.101989)

Stream A, 2026-12-22. Plan: [[Research/Translate]]. Row and boxes: [[Research/Port 989 Rows]], [[Research/Hover Toolbar]]. Offsets from vmaddr 0x100000000. [V] = read in the code, [G] = guess. **Unit-tested and read in the binary; not yet seen on screen.**

## The icon
Discord has the glyph itself: `icons/Language.svg`, number **`0x178`**, path string at `+0x152c15e9`. One colour, viewBox 24, 文 with an A [V]. Discord's own "translate" action in the message menu uses this number (`+0x3bdb588`) [V]. Install checks that the path is still there.

## In short
- A translation goes in at the very end of the message's column, by replacing `+0x669a98c`. With none to draw the replacement reads one flag and nothing else.
- Discord's markdown is used: a profile bio's parser, then the function that draws a message's text.
- "Dismiss" is Discord's own link (colour, pointer, hover, keyboard focus). Its click is caught by `hover_bar.rs`, which needs a small change (last section).
- MessageLogger isn't needed. `message_row.rs` always hooked the row's draw to know which view shows which message; that part is shared. `message_row::prepare` checks the box functions for whoever asks, so neither feature needs the other's hook.

## Where it goes
Vencord: `_modifyAccessories` appends to the end of the accessories container when no position is given [V, source].

The row renderer `(0x674fd74, 0x6753124, 0x8b7c3ddf4a822b7c)` adds to one column, in this order [V]: name and text (`+0x66d5784` -> `+0x6697044`), accessories (`+0x39fece0`, added at `+0x67521e4`), an error box, an optional box, then `+0x669a98c`. After that only padding, the hover toolbar and the flash.

`+0x669a98c (column, &{&ephemeral byte, message, env, &x}) -> column` adds "Only you can see this • Dismiss message" when the byte isn't 0. Two callers, both in the renderer: `+0x67523f4` (ordinary), `+0x6750e0c` (the other path, system messages [G]). Message id at message +0x1f8 [V]. Vinny runs it first, then adds its box.

| message | result |
|---|---|
| plain, edited, grouped (no avatar), reply, kept-deleted | the same column and the same call [V]: under the text |
| attachment, embed, reactions, thread below | after all of them, as they are in the container added before [V]. That Vencord's web order also has reactions and thread before the end is from memory [G] |
| ephemeral | after Discord's line; the web order there is a [G] |
| forwarded snapshot | none of its own: built by `+0x39ff90c` / `+0x6605af8`, which don't call the renderer directly [V]; no indirect way was seen [G] |
| the same message in search or pins | also there, as they use the renderer [G] |

## Markdown
| what | guard | contract |
|---|---|---|
| parser (a bio's) | `0x7aed5b8, 0x7aed90c, 0x0821108b3d50e008` | x0 text, x1 length, x2/x3 guild id or none, x4/x5 id to ask Discord for unknown users with, or none, x6/x7 empty list (8, 0), stack `&Client`; x8 = tree (0x20), unknown users (Vec, 0x18), a flag |
| tree drop, users drop | `0x64dc0bc..`, `0x3813c50..` | x0 = & |
| tree -> box | `0x69a2908, 0x69a2f7c, 0x4adcbe995f4bc73f` | &tree, message id, env, &style, mark 0, leading 0, 0, hang 0 |

- Called as the bio does (`+0x6561944`) and as a forwarded text does (`+0x66944f8`) [V]. The box doesn't borrow the tree: the bio drops it right after [V].
- **No guard held:** the parser takes the cache's read guard itself (`+0xbc73ac4`). Vinny calls it from its own turn on the main queue, never while drawing. It can wait for a writer there, as Discord's own call can.
- **No request:** x4 = 0, so unknown users aren't asked for [V, `+0x7aed800`].
- `&Client` from `forget::with_client`. If the account on screen isn't known: plain text, line by line, and a log line.
- The drawing function stops Discord if the cell at `[env+0x1e8]+0x10` is held. Vinny looks first and falls back to plain text.
- Trees live on the main thread only (made, drawn, dropped). They aren't dropped at quitting.
- **Rules:** a bio is rule set 7, a message set 0 (table of bits at `+0x15ed0180`, 8 bytes each). Set 7 lacks bits 2, 10, 21, 28, 29 and 30 [V]. What those rules are wasn't traced.

## Dismiss
`+0x656a314 (&string, &message, env) -> box`, `(0x656a314, 0x656a498, 0x06de3ec08627ba44)`. Both are moved in; the message is 0x68 bytes. Vinny gives `{0x8000_0000_0000_003e, message id, kind 0xfe}`: variant 62, the hover toolbar's click.

How it gets to `hover_bar` [V]: `+0x7f445f4` puts the message in an `Rc` of the messages crate's type. `+0x68b7d74` on the row around it (Discord does the same for the ephemeral line) makes `+0x68f961c` copy it to +8 of an app message whose first word is 171. That is the layout `hover_bar::ours` reads: 171, variant, id, kind at +0x18. The copy keeps the kind byte as it is (`+0x695c1d0`), and dropping frees nothing for this variant.

Kinds from 0xc0 up never reach Discord, so without the change below a click does nothing. If the toolbar's hooks are off, only "(translated from X)" is drawn.

## Looks
Vencord's styles.css: 0.5em above, `--text-muted`, italic, weight 400, 1.2rem lines, icon 16 px with 0.25em after it. Vinny: 8 px, "text-muted", weight from the env as Discord's text, 16 px on 19.2 px lines, 16 + 4 px, times Discord's zoom and font scale.

Italic: `+0x67d8be8` writes 1 at +0xcc of the box's text style. Called when byte +0x20 of a text style's table entry is set, which only the four "nitro-" styles have [V]. That it means italic is a [G]; it is a function Discord calls itself, so a wrong guess only looks wrong.

**Differences from Vencord**
- The icon stands beside the text, so wrapped lines start after it, not under it. The last line starts at the left edge, as in Vencord.
- A translation stays until dismissed or replaced, also after leaving the channel. Vencord drops it when the message leaves the screen.
- Bio rules instead of Vencord's `Parser.parse` defaults (above).
- Spoilers and links get the message's id, so a spoiler may open together with the original's [G].

## Redraw, height, memory
- `redraw_soon`: window refresh, then notify on the row's view. MessageLogger's earlier versions use the same and change the height too. That the list measures the row again and doesn't jump is a [G] until seen.
- At most 200 translations; the oldest goes, and its row is redrawn. Texts are counted strings, nothing is leaked.
- `follow(false)` empties everything, frees the trees and redraws.

## Find again
- The end of the column: `--lines` of the ephemeral string's function `+0x64b84d4`; its caller that also reads message +0x1f8.
- Parser: `--lines bio.rs` (discord-desktop-chat-model); called with w6 = 8, x7 = 0.
- Link: the function with "dismiss-link".
- `+0x69a2908`: in `message_row.rs`'s list.
- Icon number: the path table, as for `builds.rs` icons.

## Hook-up
`lib.rs`: `translation_row::install(&m, slide)` after the rows. `hover_bar.rs`, not in this stream: `SLOTS` 0x3f -> 0x3e, and kind `translation_row::DISMISS_KIND` (0xfe) as a click calls `translation_row::dismissed(id)`. Built and tested in a copy.

## To check on screen
1. Translate alone on: a plain message, own, other's, edited, grouped, reply, with an image, embed, reactions, thread, kept-deleted.
2. Bold, code, link, custom emoji, mention, list, quote, spoiler; a long text; a text at the bottom of the chat and one scrolled up (no jump).
3. Dismiss; zoom and chat font scale changed; Translate off: everything goes.

lldb (image base + offset):
- `b 0x669a98c`, scroll: `x/gx $x1+8`, that pointer +0x1f8 = the message's id, `x/gx $x1+0x10` = the env.
- `b 0x68f9650`, click Dismiss: `x/3gx $sp+0x10` = `0x800000000000003e`, id, `..fe`.
- `b 0x67d8c08`, translate: `$w8` = 1 is written; the text must turn italic.
