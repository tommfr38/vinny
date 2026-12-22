# Folder Icon (PlainFolderIcon)

Discord stable 2.0.101989, `discord_desktop_guild_rail_view`. Code: `crates/loader/src/folder_icon.rs`. [V] read in code, [L] seen live, [G] guess.

## What Vencord does [V]
- Class `vc-plainFolderIcon-plain` on `folderButtonContent` of every folder in the list, open or closed; not on the drag picture. CSS: `transition: none`, `translateZ(0)` (shows the plain icon, hides the small ones), background 40 % of `--custom-folder-color`.
- The web client's own `.folderIcon:hover` still applies: a 40x40 square, radius 12, `background-mod-subtle`, fading in over 150 ms.
- A folder without a colour: `--custom-folder-color` is unset, and Vencord's fallback `--badge-background-default` was in none of the 586 web files searched, so no tile, only the blurple icon.

## Discord's code [V]
| What | Where | Notes |
|---|---|---|
| Folder tile | `+0x1b8ef88` | id at sp+0x150, colour set? +0x128, Hsla +0x130, opening 0..1 +0x184, the icon's arguments +0x190 |
| Closed face | `+0x1bb1e20` | tile, up to four small icons, badges; x2/x3 servers; s0 = opening px |
| Open icon | `+0x1b7099c` | `{&id, window, &theme, &Hsla}`, `&app` |
| Voice badge of a server list | `+0x1b5547c` | first server with byte +0xb6 set; empty list = no notch, no badge |
| Adds that badge to a box | `+0x60638b8` | box in, box out (0x1b8 bytes) |
| Hover layer / picture into a box | `+0x1b571d4` / `+0x1b572d4` | +0xe0 rest, +0xf0 hover, +0x1b0 hovered; +0x100 closure |
| Fill of a box | +0x150 | 1, colour, hover colour |
| Neutral fill | `+0x961fc60(theme)` | theme from `+0xa182034(app)` |

## What Vinny does
- Closed: Discord's face with an empty list, the real list given back to the badge lookup, and the open icon's picture and hover layer put into the box before the badges go on. Laid over the finished tile instead, the hover square painted over the badges [L].
- Open and in between: Discord's open icon with the tile's fill, standing still.
- Off: every function runs as it was called. Switching asks for a window refresh; no restart.

## Differences from Vencord
- A folder without a colour keeps Discord's neutral tile (Vencord today: no tile).
- Tile corners are Phoenix's own.
- Discord's small icons in the drag picture stay, as in Vencord.

## Research switch
`VINNY_RESEARCH_FOLDER=voice,plain`: every folder with a pretend voice badge / as if it had no colour.
