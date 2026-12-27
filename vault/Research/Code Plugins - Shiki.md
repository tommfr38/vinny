# Code Plugins - Shiki

ShikiCodeblocks on stable 2.0.102170, written 2026-12-27. **Never seen on screen or in lldb**: everything here is [V] (read in the code, or unit tested) or [G] (a guess).

## Where (offsets from vmaddr 0x100000000)

| Offset | What | Guard FNV |
|---|---|---|
| `+0x7af0244` | highlighter, replaced | `0x492ae9e269379b0b` |
| `+0x7ae7dd0` | message markup tree; calls it at `+0x7ae8874` | `0xef3cda0d4970eb18` |
| `+0x654f1d4` | second caller at `+0x654f2d4`, cuts at `\n` | `0x3b7f85772cd1447c` |
| `+0x7a97148` | leyline's code block, reads the result | `0x4b5b0508a1809c09` |
| `+0xa1a45d4` | span style to gpui highlight | `0x19c3fa31033ed5c4` |
| `+0xa0f9868` | colour (tag 1: RGB bytes) to HSLA | `0xfd5df01d6bf3209c` |
| `+0x7aeff50` | `ansi` path, fills the same result | `0xca0557d342ac797f` |
| `+0x7ad963c` | token classes into spans | `0xb3463735248b39c3` |

[V] Signature: `x0,x1` language `&str`, `x2,x3` code `&str`, `w4` flag, `x8` out. Out: `{String cap, ptr, len, Vec cap, ptr, len}`; capacity `-1` is `None`.

[V] Span, 0x28 bytes: start `u64`, end `u64`, tag at `0x10` (0 class name, 1 explicit). Explicit: bold, italic, underline, struck at `0x11..0x14`; foreground tag `0x15` + RGB; background tag `0x19` + RGB. Colour tag 0 palette, 1 RGB, 2 none.

[V] The block shows the returned `String`; in `+0x7a97148` the copy button gets the node's own code (`x0,x1`), so the title and numbers aren't copied by it.

[V] A third caller, `+0x619dec0` (cached, returns an Arc), is left to Discord: what surface it is is unknown.

[V] Messages call the highlighter for any block with a language tag, known to Discord or not. A block with no tag never calls it.

Guesses [G]:
- `+0x654f1d4` is the file preview (Vencord's third patch).
- `window_refresh::rows_soon` makes Discord build the block's markup again. If the tree is cached per message, a block stays Discord's until something else rebuilds it.

## How it works

`crates/vinny/src/textmate.rs` (tokenizer, theme), `plugins/shiki_codeblocks.rs` (options, languages, the text shown), `crates/loader/src/code_blocks.rs` (hook, worker, downloads). First draw is Discord's; a `shiki` thread fetches and tokenizes, then asks for a redraw. Downloads: https only, language list 1 MiB, theme 1 MiB, grammar 4 MiB, cached in `~/Library/Application Support/Vinny/shiki/`. Code over 50,000 bytes or 2,000 lines, or over 5 s of work, stays Discord's.

Sources are Vencord's: `grammars.json` of `Vencord/ShikiPluginAssets@75d69df`, grammars and themes of `shikijs/textmate-grammars-themes@bc54365`, Material Candy from its own repo.

New crate: `fancy-regex`. TextMate grammars need lookbehind, back-references, `\G` and atomic groups; `regex-lite` (and `regex`) have none of the first three. It is pure Rust with a backtrack limit, unlike `onig` (C).

## Differences from Vencord

Not ported:
- **Theme background for the whole block.** Vinny gives the text the theme's `editor.background` and fills lines with spaces to the longest one (80 at most). Discord's block, border and padding stay.
- **`bgOpacity`**: no option.
- **`useDevIcon`**: no language icons, no option.
- **Vencord's hover "Copy"/"Copied!" button**: Discord's own copy button stays instead.
- **Settings preview** of a sample block.

Different:
- Title and line numbers are part of the block's text, so selecting text takes them along, and a wrapped line doesn't indent past its number.
- A block with no language tag gets no numbers and stays Discord's.
- The title isn't CSS-capitalised (the list's `displayName` as is).
- `ansi` blocks are always Discord's.
- Grammar `injections` and `-` exclusions in theme selectors aren't read.
- A custom theme must be https; one with comments in its JSON doesn't parse.
- Patterns are run by fancy-regex, not Oniguruma. VS Code's C++, TypeScript, Python, Rust and Markdown grammars compile fully (ignored test `vscode_grammars_work`); the grammars Vencord downloads weren't tried.
- Code at most 50,000 bytes (Vencord: no limit).

## To check on screen

1. A `rust` or `ts` block in the test channel turns coloured by itself a moment after first drawn (tests the redraw guess).
2. Title, numbers, background panel; a long line; a narrow window.
3. A light theme (`github-light`) is readable.
4. The copy button copies the code only.
5. A text file's preview; typing a block in the message box (should be unchanged).
6. Each `tryDiscordHighlighter` value; the plugin off again: Discord's look returns.
