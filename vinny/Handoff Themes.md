# Handoff: themes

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
- **Text boxes are broken.** Measured with lldb: Discord's own reader gets a
  view whose +0xb0 is the `RichTextState` key (slot | version<<32; live versions
  are odd); lookup `+0x672ba90 (app+0x28, slot, version)`; type id
  `0xbf624ac8675906a6, 0x5cd8e39d3bc3019f`. Vinny's `new_input` handle holds key
  slot 5 / version 0x28a (even = released) while slot 5 was live at 0x287: the
  entity Vinny keeps has been released. Next: keep a real strong handle (clone
  the Entity through gpui, or keep it alive the way Discord's views do).
  `ui::field_text` now checks the key and type first and returns "" instead of
  aborting Discord. The text boxes stay hidden until this is fixed.
- The theme tile's switch sits mid-tile, not at the right edge like plugin tiles.

## Next
1. Draw the background picture behind the app.
2. Themes page like Vencord's (folder, online links, switches).
3. Work off the error log, kind by kind.

Related: [[Handoff Settings Pages]]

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
