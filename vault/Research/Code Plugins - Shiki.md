# Code Plugins - Shiki

ShikiCodeblocks on stable 2.0.102170, written 2026-12-27 and seen on screen the same day. [V] read in the code or unit tested, [S] seen on screen.

## Where (offsets from vmaddr 0x100000000)

| Offset | What | Guard FNV |
|---|---|---|
| `+0x7af0244` | highlighter, replaced | `0x492ae9e269379b0b` |
| `+0x7ae7dd0` | message markup tree; calls it at `+0x7ae8874` | `0xef3cda0d4970eb18` |
| `+0x654f1d4` | a text file's preview: its text, kept per file; replaced | `0x3b7f85772cd1447c` |
| `+0x66a1608` | last style step of the preview's card (background, border), replaced | `0x878c87ef7568032f` |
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

[V] The third caller, `+0x619dec0`, is the message box (`chat-editor-view/src/markdown.rs`). It keeps Discord's.

[V] Messages call the highlighter for any block with a language tag, known to Discord or not. A block with no tag never calls it.

## The code block builder

[V] Chat messages use it: the row's content function `+0x6697044` (which Vinny's edit history already hooks, live) reaches it through `+0x69a2908` (markup `tree.rs`) and `+0x7a95c9c`. A second renderer with its own code block (`+0x6608594`, chat-timeline-view `text.rs`) exists and is not hooked; whether any screen uses it is unknown.

[V] `+0x7a97148(x0,x1 code; x2 Option<&result> or null; x3, x4, x5 words; x6 drawing context; w7 flag) -> box`. All in registers. It only reads the result and copies the text.

[V] The context holds colour ids that are `0xRRGGBBAA` (`+0xab58158`): fill `+0x2dc` (`+0x7aa699c` writes the style's background), edge `+0x414` (`+0x7aa68fc`, border colour), plain text `+0xcc0`. Vinny sets them for one call and puts them back.

[V] `+0x7a8ae84(x0, code, len, context) -> box`. Discord's button: absolute, top 8, right 4, shown while the block is hovered, labels "Copy"/"Done". Vinny moves it to bottom 0, right 0 on its own blocks.

[S] A message keeps its parsed tree, with the highlighter's result in it, so the highlighter isn't asked again on a redraw. Vinny's highlighter hook therefore only notes the tag by the code's hash (also while the plugin is off), and the builder's hook puts the block in at every draw. Switching on or off and changing the theme show at once.

## How it works

`crates/vinny/src/textmate.rs` (tokenizer, theme), `plugins/shiki_codeblocks.rs` (options, languages, the text shown), `crates/loader/src/code_blocks.rs` (hook, worker, downloads). The builder hook gives a message's block its text, colours and fill; the preview hook does it for files, without the padding (the card is narrow) and with the card filled. First draw is Discord's; a `shiki` thread fetches and tokenizes, then asks for a redraw. Downloads: https only, language list 1 MiB, theme 1 MiB, grammar 4 MiB, cached in `~/Library/Application Support/Vinny/shiki/`. Code over 50,000 bytes or 2,000 lines, or over 5 s of work, stays Discord's.

Sources are Vencord's: `grammars.json` of `Vencord/ShikiPluginAssets@75d69df`, grammars and themes of `shikijs/textmate-grammars-themes@bc54365`, Material Candy from its own repo.

New crate: `fancy-regex`. TextMate grammars need lookbehind, back-references, `\G` and atomic groups; `regex-lite` (and `regex`) have none of the first three. It is pure Rust with a backtrack limit, unlike `onig` (C).

## Differences from Vencord

Untagged blocks, and tags neither side knows: as Vencord, they depend on `tryDiscordHighlighter`. Never and Secondary (default): no title, numbered, theme colours. Primary and Always: Discord's block. (Vencord's Primary numbers an unknown tag; Vinny leaves it Discord's.)

Not ported:
- **`useDevIcon`**: no language icons. Not tried. Vencord uses the devicon web font; Vinny has no way to register a font, and the title is text inside the block's one text element. An SVG per language as an image over the header may work (`ui::add_image` takes a `ui::Div`; whether the builder's box can take one is unproven).
- **Copy button's look**: Discord's button, moved to Vencord's corner. Differs: no theme accent colours, "Done" for "Copied!", Discord's own timing and radius.
- **Discord-highlighter blocks** (when `tryDiscordHighlighter` picks Discord's): Discord's block as is. Vencord still puts them in its container with title, numbers and theme background.
- **Settings preview** of a sample block.
- **The whole-file view** ("View whole file"): Discord's look. It highlights in a background task of its own, which isn't hooked. The card in the chat is themed.
- Two blocks with the same code but other tags share the look of the one parsed last.
- **Grammar `injections`**: not read. Which of Vencord's languages look wrong without them wasn't checked.

Different:
- Title and line numbers are part of the block's text, so selecting text takes them along, and a wrapped line doesn't indent past its number.
- `bgOpacity` is a text field, not a slider.
- The title isn't CSS-capitalised (the list's `displayName` as is).
- `ansi` blocks are always Discord's.
- `-` exclusions in theme selectors aren't read.
- A custom theme must be https; one with comments in its JSON doesn't parse.
- Patterns are run by fancy-regex, not Oniguruma. VS Code's C++, TypeScript, Python, Rust and Markdown grammars compile fully (ignored test `vscode_grammars_work`); the grammars Vencord downloads weren't tried.
- Code at most 50,000 bytes (Vencord: no limit).

## Found on screen

Oniguruma's `$` also matches before a line's newline; fancy-regex's needs `multi_line`. Without it every `…$` rule failed, comments first.

## Checked on screen

Rust and Python blocks in the alt DM (coloured by themselves a moment after sending), an untagged block, Dark Plus and Catppuccin Latte, opacity 50, Copy (code only), a `.rs` file's card, everything back to Discord's when switched off.

Not checked: a custom theme's address, the other values of `tryDiscordHighlighter`, very long blocks, other languages.
