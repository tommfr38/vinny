# Code Plugins - Shiki

ShikiCodeblocks on stable 2.0.102170, written 2026-12-27. **Never seen on screen or in lldb**: everything here is [V] (read in the code, or unit tested) or [G] (a guess).

## Where (offsets from vmaddr 0x100000000)

| Offset | What | Guard FNV |
|---|---|---|
| `+0x7af0244` | highlighter, replaced | `0x492ae9e269379b0b` |
| `+0x7ae7dd0` | message markup tree; calls it at `+0x7ae8874` | `0xef3cda0d4970eb18` |
| `+0x654f1d4` | second caller at `+0x654f2d4`, cuts at `\n` | `0x3b7f85772cd1447c` |
| `+0x7a97148` | leyline's code block, replaced | `0x4b5b0508a1809c09` |
| `+0x7a8ae84` | its Copy button, replaced | `0x5785579efde1c8d8` |
| `+0x7f6a9a0` | a box's style | `0x14f47e3678dac158` |
| `+0xa1a45d4` | span style to gpui highlight | `0x19c3fa31033ed5c4` |
| `+0xa0f9868` | colour (tag 1: RGB bytes) to HSLA | `0xfd5df01d6bf3209c` |
| `+0x7aeff50` | `ansi` path, fills the same result | `0xca0557d342ac797f` |
| `+0x7ad963c` | token classes into spans | `0xb3463735248b39c3` |

[V] Signature: `x0,x1` language `&str`, `x2,x3` code `&str`, `w4` flag, `x8` out. Out: `{String cap, ptr, len, Vec cap, ptr, len}`; capacity `-1` is `None`.

[V] Span, 0x28 bytes: start `u64`, end `u64`, tag at `0x10` (0 class name, 1 explicit). Explicit: bold, italic, underline, struck at `0x11..0x14`; foreground tag `0x15` + RGB; background tag `0x19` + RGB. Colour tag 0 palette, 1 RGB, 2 none.

[V] The block shows the returned `String`; in `+0x7a97148` the copy button gets the node's own code (`x0,x1`), so the title and numbers aren't copied by it.

[V] A third caller, `+0x619dec0` (cached, returns an Arc), is left to Discord: what surface it is is unknown.

[V] Messages call the highlighter for any block with a language tag, known to Discord or not. A block with no tag never calls it.

## The code block builder

[V] Chat messages use it: the row's content function `+0x6697044` (which Vinny's edit history already hooks, live) reaches it through `+0x69a2908` (markup `tree.rs`) and `+0x7a95c9c`. A second renderer with its own code block (`+0x6608594`, chat-timeline-view `text.rs`) exists and is not hooked; whether any screen uses it is unknown.

[V] `+0x7a97148(x0,x1 code; x2 Option<&result> or null; x3, x4, x5 words; x6 drawing context; w7 flag) -> box`. All in registers. It only reads the result and copies the text.

[V] The context holds colour ids that are `0xRRGGBBAA` (`+0xab58158`): fill `+0x2dc` (`+0x7aa699c` writes the style's background), edge `+0x414` (`+0x7aa68fc`, border colour), plain text `+0xcc0`. Vinny sets them for one call and puts them back.

[V] `+0x7a8ae84(x0, code, len, context) -> box`. Discord's button: absolute, top 8, right 4, shown while the block is hovered, labels "Copy"/"Done". Vinny moves it to bottom 0, right 0 on its own blocks.

Guesses [G]:
- The drawing context is writable heap memory (it holds owned strings).
- What draws the second, result-less call at `+0x7a96308` (it gets Vinny's numbers like any untagged block).
- `+0x654f1d4` is the file preview (Vencord's third patch).
- `window_refresh::rows_soon` makes Discord build the block's markup again. If the tree is cached per message, a block stays Discord's until something else rebuilds it.

## How it works

`crates/vinny/src/textmate.rs` (tokenizer, theme), `plugins/shiki_codeblocks.rs` (options, languages, the text shown), `crates/loader/src/code_blocks.rs` (hook, worker, downloads). The highlighter hook gives a tagged block its title, numbers and colours; the builder hook fills the box, and numbers untagged blocks. First draw is Discord's; a `shiki` thread fetches and tokenizes, then asks for a redraw. Downloads: https only, language list 1 MiB, theme 1 MiB, grammar 4 MiB, cached in `~/Library/Application Support/Vinny/shiki/`. Code over 50,000 bytes or 2,000 lines, or over 5 s of work, stays Discord's.

Sources are Vencord's: `grammars.json` of `Vencord/ShikiPluginAssets@75d69df`, grammars and themes of `shikijs/textmate-grammars-themes@bc54365`, Material Candy from its own repo.

New crate: `fancy-regex`. TextMate grammars need lookbehind, back-references, `\G` and atomic groups; `regex-lite` (and `regex`) have none of the first three. It is pure Rust with a backtrack limit, unlike `onig` (C).

## Differences from Vencord

Untagged blocks, and tags neither side knows: as Vencord, they depend on `tryDiscordHighlighter`. Never and Secondary (default): no title, numbered, theme colours. Primary and Always: Discord's block. (Vencord's Primary numbers an unknown tag; Vinny leaves it Discord's.)

Not ported:
- **`useDevIcon`**: no language icons. Not tried. Vencord uses the devicon web font; Vinny has no way to register a font, and the title is text inside the block's one text element. An SVG per language as an image over the header may work (`ui::add_image` takes a `ui::Div`; whether the builder's box can take one is unproven).
- **Copy button's look**: Discord's button, moved to Vencord's corner. Differs: no theme accent colours, "Done" for "Copied!", Discord's own timing and radius.
- **Discord-highlighter blocks** (when `tryDiscordHighlighter` picks Discord's): Discord's block as is. Vencord still puts them in its container with title, numbers and theme background.
- **Settings preview** of a sample block.
- **File previews**: coloured and numbered, but the fill is per line of text, not the whole block.
- **Grammar `injections`**: not read. Which of Vencord's languages look wrong without them wasn't checked.

Different:
- Title and line numbers are part of the block's text, so selecting text takes them along, and a wrapped line doesn't indent past its number.
- `bgOpacity` is a number field, not a slider.
- The title isn't CSS-capitalised (the list's `displayName` as is).
- `ansi` blocks are always Discord's.
- `-` exclusions in theme selectors aren't read.
- A custom theme must be https; one with comments in its JSON doesn't parse.
- Patterns are run by fancy-regex, not Oniguruma. VS Code's C++, TypeScript, Python, Rust and Markdown grammars compile fully (ignored test `vscode_grammars_work`); the grammars Vencord downloads weren't tried.
- Code at most 50,000 bytes (Vencord: no limit).

## To check on screen

1. A `rust` or `ts` block in the test channel turns coloured by itself a moment after first drawn (tests the redraw guess).
2. The whole box in the theme's background with no edge; `bgOpacity` 50; an untagged block is numbered.
3. A light theme (`github-light`) is readable.
4. Hover: the copy button is at the bottom right and copies the code only; long collapsible blocks.
5. A text file's preview; typing a block in the message box (should be unchanged).
6. Each `tryDiscordHighlighter` value; the plugin off again: Discord's look returns.
