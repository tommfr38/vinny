# Handoff: Vinny settings pages inside Discord

Start the next session here. Goal: clicking a Vinny row opens a Vinny page in Discord's settings content area, built from Discord's own UI pieces so it looks native (1:1 with the Vencord screenshots: Vinny, Plugins, Themes, Updater, Backup & Restore, Patch Helper; no Cloud, no Donate).

## Working now (committed)
- "Vinny Settings" heading, six rows, divider, placed above Billing. Code: `crates/loader/src/settings_menu.rs`.
- Icons = alphabetical index of Discord's `icons/*.svg` names: Settings 547, PuzzlePiece 506, PaintbrushThick 431, Download 166, Refresh 524, Wrench 696.
- Each row's click handler (row words 10/11, a Box<dyn Fn>) is swapped for Vinny's. Clicks reach `click_call` and set `CLICKED` (row index + 1). No more Log Out box.
- Vinny.app is signed with the owner's Developer ID if one is installed, so the keychain prompt doesn't come back after rebuilds.

## Known dead ends (don't retry)
- Row bytes 0xa4/0xa5 don't choose the page.
- Giving a row a Discord id (`us-Notifications`) doesn't select that page.
- Forwarding the click to Discord's page-row handler (`+0x46150c`) always opens Messaging Permissions. Research-only (`VINNY_PAGE_CLICK`).
- `+0x4197ca4` (page → id) isn't called on page select.
- page_view.rs panic sites `+0x49c684` and `+0x4a041c` never run (cold).

## How Sunbird does it (the model to follow)
- Each Sunbird row has its own click fn (libphoenix `+0x661bac…+0x661f7c`). It sets Sunbird's own page flag and dispatch_async's a redraw. It does not use Discord's page switch.
- It draws pages with Discord's own UI builders, which it finds by signature. Names in its strings: `div_new div_flex_col div_style_mut div_child_div div_into_any div_push_any str_into_any text_block switch_new switch_into_div switch_label switch_desc button_new button_on_click action_row modal_new modal_child_div modal_footer_button text_input_new text_area_new option_new` and sidebar fields `page_offset sidebar_args selected_via selected_call click_vtable click_offset takes_page select PageSelect`.

## Plan (estimate 4–8M tokens total; use a fresh session per piece)
1. **Content hook** (0.5–1M). The settings view render is `+0x4483c0` (~48 KB). It calls the sidebar builder `+0x36d660` at `+0x454258`. Find the content-element call in it. When `CLICKED != 0`, replace the content with Vinny's. Clear `CLICKED` when a Discord row is clicked (hook `+0x46150c`) or settings close.
2. **UI builders** (2–4M). Locate about 10–15 of Discord's builders (list above): address, arguments, a test in Discord each. Use Sunbird's names as the search list.
3. **Pages** (1.5–3M). Plugins first (search, filters, card grid with switches, settings popup), then Vinny, Themes, Updater, Backup & Restore, Patch Helper. Settings data: the existing settings store (`crates/launcher/src/settings.rs`).
4. Then remove the separate `vinny ui` window.

## Research tools
- `VINNY_PROBE_ADDRS=<hex,...>` hooks raw offsets. `VINNY_PROBE_LR=1` logs each distinct caller once (numbers only).
- `VINNY_MENU_DUMP=1` dumps the sidebar list and click handlers. `VINNY_TEST_ID` / `VINNY_MENU_PAGE` / `VINNY_PAGE_CLICK` are research overrides.
- Scripts in the session scratchpad (may be gone): `click.swift <pid> fx fy`, `bounds.swift <pid>`, `scroll.swift`, `xref.py`, `loc.py` (finds code that uses a source file's panic locations).
- Privacy: crop screenshots to the area needed. Delete any that show account data. Logs are scrubbed.

See [[Log/2026-12-12]], [[Roadmap]].
