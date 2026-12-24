# Handoff: themes

> The Themes page is a **colour picker** since 2026-12-12 (last section); the CSS steps below are history. How Discord's colours are found today: "2026-12-24".

Owner: themes are CSS. First Vinny has to understand a `.theme.css`; what it
can't do goes in an error log, and the errors get worked off over time.
Effects with no Phoenix equivalent get written into Vinny by hand, one by one.

## Built (step 1: understanding)
- `crates/vinny/src/css.rs`: parses a theme, follows https `@import`s, resolves
  `var()`, and sorts each line into understood or an error with file and line.
- `vinny theme [file or https link]` (no argument: every `.css` in the themes
  folder). Errors are written to `themes.log` next to `loader.log`.
- Understood: Discord's colour names (747, `discord_colours.txt`), the older names
  themes still use (table in `css.rs`), `--background-image` and its blur, size
  and position.

## Colours are applied (step 2)
- `vinny theme use <file or link>` writes `theme.json`; `vinny theme off` removes it.
- `crates/loader/src/theme.rs` hooks `set_global` (+0x5e40f54, in front of
  Sunbird's). Colour lookup by name: +0x6667974. A colour is `0xRRGGBBAA`.
- A built-in theme is `{0, record, 0, record+48}`; the 3000-byte colour table
  starts 48 bytes into the record. Both are constants, so Vinny edits a copy.
- Log after start: `theme: 36 colours set` (Frosted Glass). **Owner hasn't
  confirmed it on screen yet.**
- The background picture is not drawn yet, so see-through panels have nothing behind.

## First run
| Theme | Understood | Errors |
|---|---|---|
| Frosted Glass 2.2.0 | 32 | 521: 433 rules for web-page parts, 84 of the theme's own settings, 2 animations, 2 other whole-app styles |
| ClearVision 6.9.0 | 3 | 79: its imported `main.css` is a 404, so only its settings were read |

## Parts translated (step 3)
- `PARTS` in `css.rs` maps web class names (before the hash) to Phoenix colour
  names for background, text and border. The last compound selector decides.
- Hover, active and selected states map to Phoenix's `-hover`/`-active`/`-selected` colours.
- Gradients use their first colour (noted in the log).
- Frosted Glass now: 106 understood, 466 errors (343 unmatched rules: 54 are
  `::before`/`::after`, the rest classes with no Phoenix part mapped yet), 65 colours set.

## Themes page (step 4), checked on screen with computer use
- Works: tabs, notes, links, Open Themes Folder, Load missing Themes, theme tile
  switch, Restart required banner.
- **Text boxes fixed 2026-12-13** (checked on screen: plugin search filters live).
  The handle was never released: an entity id is `version | slot << 32`
  (version odd while alive); the old reading had the halves swapped, and the
  lookup's `id >> 40 == 0` check threw real ids away. On stable two more things
  differed: the click's arguments (app is second; the window is now taken from
  the settings `layer` hook and must be among them) and the `RichTextState` type
  id, which is now read from Discord's reader (`ui::rich_text_id`).
- The theme tile's switch sits mid-tile, not at the right edge like plugin tiles.

## Next
1. Draw the background picture behind the app.
2. Themes page like Vencord's (folder, online links, switches).
3. Work off the error log, kind by kind.

Related: [[Handoff Settings Pages]]

## 2026-12-24: the colours in use, custom (Nitro) themes too
**Seen on screen** with a custom theme and built-in dark. Kept deletes weren't red with a custom theme: `theme.rs` only
knew built-in themes and kept using the last one. Stable 2.0.101989, all [V] unless marked:
- A theme (0xc0 bytes, boxed in the App's globals by `set_global` `+0x9fd13d0`): `+0` record
  reference, `+0x10` colours in use, `+0x20` the colours before contrast/saturation (tag -1: none).
- A colours reference is (tag, pointer): 0 = the table; 1 = counted record, table at `+0x70`;
  2 = counted table, at `+0x10` (`+0xa1a421c`, `+0x3d302b4`). Counters: strong, weak.
- A custom theme's table is made at `+0x9fd05f0` (0xbd8 bytes: counters + 0xbc4) and also kept
  in a small cache on that thread. Its record stays a built-in one (tag 0). Changed contrast or
  saturation gives a heap table for built-in themes as well.
- Let go of a reference: `+0xa013ca4`; the last one frees it (`+0xa18ee30`).
- The theme drawn with: `+0xa182034` (&App) -> &theme: a part's own, else the window's, else the
  app's. The message list takes `+0x10` from it (`+0x3bf470c`) and a message's body copies the
  table as it draws (`+0x3d302d8`).
- Vinny asks `+0xa182034` each time, keeps no pointer, and holds a count of its own on the
  table while a row's colours are swapped. The picker still only touches built-in records.
- [G] The list's reference and the active theme are the same table whenever a row draws. If the
  theme changed and the list hasn't drawn since, that one draw isn't red; nothing else happens.

## 2026-12-12: colour picker replaces CSS themes
- The Themes page is now a colour picker (`crates/loader/src/colours.rs` model,
  `settings_page::themes_page` UI). Groups: Backgrounds, Text, Accent, Borders,
  Danger, Mentions, Status. Each has a main colour; shades follow it (lightness
  offset, alpha) until set by hand. Palette: 18 hues + grey, Lighter/Darker,
  More/Less colour, Reset, Reset all.
- Changes are live: `theme::set_live` writes into Vinny's copy of Discord's
  colour table; `theme::discord_colour` reads Discord's own from the original.
  The hook is now installed even with no colours.
- Saved in `theme.json` as `picker` (choices) and `colours` (read at start).
  Checked on screen: live change, shade by hand, restart keeps 38 colours, Reset all.
- Removed from the UI: Local/Online CSS tabs, Edit QuickCSS, Edit ClientTheme,
  Notification Log, the Enable Custom CSS toggle. The CSS reader (`vinny::css`,
  `vinny theme` in the launcher) is still in the code.
- No hex entry yet: Vinny's text boxes still read a released entity.
- Later the same day: a full picker (32×16 saturation/lightness square of press
  cells + 36-cell hue bar; presses carry no mouse position, so cells it is) and
  two groups: Buttons (primary, primary text, secondary) and Switches (on, on
  hover, off, off hover, knob; also checkboxes, radios, sliders). Tabs wrap in
  rows of five. Checked on screen.
- Buttons and Switches follow Accent's main colour until picked (`Group::follows`).
  Accent also sets Discord's other blurple names (badges, tab line, progress,
  send button, reactions...), found by dumping every default colour.
- Light/dark warning: the Backgrounds main colour's lightness vs Discord's own
  `background-base-low`, split at 0.5. Shown above the tabs. Checked on screen.
- 2026-12-13: the warning has a "Switch to light/dark mode" button. It opens
  Discord's Appearance page (page number learnt from the title hook when the
  title "Appearance" comes back). Switching Discord's theme for real wasn't found:
  `set_global`'s callers are text-box code.
- Colours now go straight into Discord's own theme records (they're in __DATA,
  rw-), with Discord's own kept for Reset. The old copy-and-redirect lost the
  colours when Discord's theme was switched (Discord keeps its own value of the
  theme). Checked: light -> dark keeps the picks.
- Light/dark warning and its Appearance button removed (user: Vinny's colours
  make Discord's own themes irrelevant). "Text" group is now "Font": until
  picked, it follows the background by being readable on it (light on dark,
  dark on light); a dark font's shades fade lighter.
