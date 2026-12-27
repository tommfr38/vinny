# Handoff: Vinny settings pages inside Discord

For plugin work start at [[Handoff Plugins]]. Goal: each Vinny row opens a Vinny page in Discord's settings, built from Discord's own UI pieces so it looks native (1:1 with the Vencord screenshots: Vinny, Plugins, Themes, Updater, Backup & Restore, Patch Helper; no Cloud, no Donate).

## Update 2026-12-13
- Every page works: Vinny, Plugins, Themes, Updater, Backup & Restore, Patch Helper. Runs on vanilla stable Phoenix, no Sunbird ([[Decisions]] D18), so "in front of Sunbird's hook" below now means "on Discord's own function". Addresses below are from the Development build.
- Plugin popups now have real controls: Discord text boxes **filled with the saved value** (`replace_text_in_range`), dropdowns for choices, tabs for big plugins, a "Reset everything" row. Details and offsets: [[Handoff Plugins]].
- Search filtering is confirmed on stable. The sidebar jump fix still holds.
- Popups scroll since 2026-12-17: at most the window less 40 px above and below, name and X stay put (`ui::scrolling`, `TALLEST_TAB`), a click on the dark area closes ([[Research/Port UI]]). TextReplace has a rule editor (`OptKind::Rules`).
- Open: number settings have no control; a scrolling popup draws no scrollbar.

## Where it stood (2026-12-12, night; out of date, see the update above)
**The Plugins page works** (owner): tiles, red restart banner and restart, cog and info buttons, plugin popup, "Uh Oh!" popup, search and filters. The other pages are still a placeholder line, except the **Vinny** page (installed, not yet checked in Discord).
- Vinny page, laid out like Vencord's (owner's screenshot): a dark red banner with the wordmark (no Donate; the owner's line: "A client mod for Discord Phoenix. In rust, for rust."), Quick Actions as icon tiles, three to a row (Relaunch Discord, Open Settings Folder, Open Log; then Notification Log and Edit QuickCSS greyed; no source link: there was no public repo then, there is since 2026-12-20), then Settings with a greyed Enable Custom CSS. Greyed ones open "Uh Oh! This doesn't work yet...". Vencord's other settings (analytics, background optimisation, title bar) are left out: Vinny has nothing behind them.
- Pictures: `+0x6065b38 img(ptr, len, app)`, then the source at `+0x4e8` is overwritten with `{1, Arc<Path>, len}` = a file. Icons: `+0x688e258 svg()`, `+0x5ff9154 path(&svg, "icons/<Name>.svg")`, text colour required. Both keep their style box at `+0x410`.
- **Sidebar jump fixed** (owner: "it stays put finally").
- **Seen by the owner (said 2026-12-27):** that typing in the search box narrows the tiles; that the popup's switches sit on the right.
- `cargo xtask test` passed and the build is installed. Committed to `master`.

**Next:** the text box and select for other setting kinds (no working plugin has any yet), then Themes, Updater, Backup & Restore and Patch Helper.

Sunbird hooks the settings screen too, so Vinny goes in front of its hook. `ui::switch` removes the 12px above and below that Discord gives a switch.

Popups fade and rise in, and fade out: opacity and top padding set from the time since opening, with `Window::request_animation_frame(window, app)` (+0x5f7e8e4) until done.

### How popups are drawn
- The function drawing the whole settings screen (+0x4146340, `(state, window, app) -> AnyElement`) is hooked. With a popup open, Vinny returns a box holding Discord's screen plus a covering shade with the popup in the middle. It sets byte `state+0x68` to a marker first: if Discord leaves it, settings are closed.
- A box blocks the mouse with byte `0x4df` of its Interactivity (`+0x68a2d48`); mouse-down listeners are a `Vec<Box<dyn Fn>>` at `+0x198` (push `+0x410096c`, hover test `+0x6757374`).

## Plugins page spec (owner, with Vencord screenshots)
- "Plugin Management" card: "Press the cog wheel or info icon to get more info on a plugin" / "Plugins with a cog wheel have settings you can modify!"
- Filters: "Search for a plugin...", "Show All", "Filter by Tags". *(stage 3)*
- Plugins as tiles, two to a row, by name: name, info button (no settings) or cog (has settings), switch, description. *(buttons: stage 2)*
- After a switch: a red "Restart required!" card (owner changed it from orange), "Restart now to apply new plugins and their settings", with a Restart button.
- Unavailable tiles are greyed out. Pressing one shows a popup: title "Uh Oh!", message "This mod doesn't work yet...", button "OK". *(stage 2)*
- Vencord's "Manage plugin UI elements" card is left out: Vinny has nothing for it to manage.

## Plugin popup (owner: like Vencord's)
The info, cog, close, filter arrows and tick are Discord's icons (`CircleInformation`, `Settings`, `XLarge`, `ChevronSmallUp/Down`, `CheckmarkSmall`).
Black box; name and ✕; description; category tag; "Settings" heading; each setting with a grey line under its title and the switch at the far right. Not done, since Vinny has no data or function for them: favourite/website/GitHub icons, Authors, Vencord's tags (Vinny shows its own category), and RelationshipNotifier's Notices, Offline Removals and Groups settings.

## Search and filters (confirmed on stable, 2026-12-13)
- The field is Discord's own `TextInput`: `+0x435600 (app, window) -> Entity` (made in the click that opens a Vinny page, kept forever), `+0x5636ee0 (&Entity) -> element` (placeholder at `0x1d8`), `+0x57e97ec` into_any, `+0x5efb078` reads the text.
- The two filters are Vinny's own inline lists (they push the page down; a floating list would be painted under the tiles). Tags are Vinny's five categories.

## Sidebar jump
- **Fixed**, confirmed 2026-12-12: the real sidebar is drawn by `+0x41253fc` (`user-settings-sidebar-scroller`), not `+0x36d660` (that builds its rows). Its scroll handler `+0x40fc060` gets request `x2 = 1` = "bring row x3 into view" on a page change; page 24's row is Sunbird's. Vinny passes `x2 = 0` while a Vinny page is open. Found by watching the scroll offset in lldb (handle = `+0x30` of the sidebar's first argument). Didn't work: lowering `state+0x63a`, hooking the `+0x51333d8` setter, writing `state+0x63d` without the page setter.

## How it works
Discord draws most settings pages with their own functions, and a few "section" pages with one shared renderer. A Vinny page is a section page wearing Vinny's content.
1. **Sidebar build** (probe on `+0x454204`): remembers the view. Args: `x0` closure (view handle at `[x0+8]`), `x1` view state, `x3` app. It also closes Vinny's page if the view or page changed by another route.
2. **Click** on a Vinny row (`settings_page::open`): calls Discord's page setter `+0x356cf0(state, 24, &Context)`, which also redraws. Page 24 is the staff-only "Phoenix Dev" page, which has no row. The click args are (event, window, app).
3. **Content hook** (full hook on `+0x41f548`, the wrapper around the section renderer `+0x359058`): while a Vinny row is open, the returned element (32 bytes, via `x8`) is swapped for Vinny's.
- Placeholder text comes from `str_into_any` `+0x67cded0` with `[0x18, ptr, len]` (a static `SharedString`).
- `Context` = `{app, view id, weak counts, type id[2]}`. Redraw: `App::notify` `+0x67536e4(app, id_lo, id_hi)`.
- Page byte: state `+0x63d`.
- Sidebar row (168 bytes): icon u16 at `0xa0`, **selected at `0xa2`**, red at `0xa3`, click `Box<dyn Fn>` at words 10/11.
- Every other row's click is wrapped so it closes Vinny's page first; while Vinny's page is open their highlight byte is cleared.
- Each address is guarded by a hash of the code (`BUILD.check`). On another Discord build the pages stay off.

## Next steps
1. **Title** (done): `+0x50a8a98` (page in x0 → `SharedString` in x8). Sunbird patches it first, so Vinny chains in front (`vinny_hook::inline::chain`).
2. **UI builders** (piece 2). Addresses below. For each: read the arguments, try it in Discord. Text, div and button come first.
3. **Pages** (piece 3). Plugins first: search, filter, card grid with switches, settings popup. Then Vinny, Themes, Updater, Backup & Restore, Patch Helper. Settings data: the existing store (`crates/launcher/src/settings.rs`).
4. Remove the separate `vinny ui` window.

## Sunbird's patches (read from the running app)
- Sunbird patches `+0x50a8a98` (page name), `+0x43f8cd8` (header), `+0x359058` (section renderer) and `+0x36aea0` (row push). Don't hook these plainly.
- Its patch is 20 bytes: `nop; ldr x17, #8; br x17; .quad thunk`. The thunk shifts x0-x6 up one, moves x8 (the output pointer) to x0 and jumps to Sunbird's Rust function. Swapping the quad and calling the old value keeps both hooks working.
- Sunbird uses page 24 too.

## How the builders are called (read from the code, this build)
| what | arguments → result |
|---|---|
| `div_new` | → `Div` (136 bytes, x8) |
| `div_flex_col` `+0x68b1bb4` / gap `+0x5eb5b00` | `&Div` (+ f32 in s0) → new `Div` |
| `div_push_any` | `&mut div.children` (at `0x40`), `&AnyElement` |
| `div_child_div` / `div_into_any` | `&Div, &Div` → `Div` / `&Div` → `AnyElement` |
| `button_new` | id ptr, id len, `&SharedString` label → `Button` (816 bytes; variant byte `0x32c`) |
| `action_row` | `&title, &description, &Button` → `Div` (Discord's row with a button) |
| `switch_new` | id ptr, id len, checked → `Switch` (600 bytes; `on_change` at `0x240`, also `Option<Rc<dyn Fn>>`) |
| `switch_label` | `&Switch, &SharedString` → `Switch` |
| `switch_desc` | `&Switch, &RichText` → `Switch`; **not a SharedString** (that panics and aborts Discord) |
| `switch_into_div` | `&Switch` → `Div` |

`RichText` is a `Vec` of 0x38-byte segments. A plain one: the text as a `SharedString`, byte `0x18` = `0xff` (no link), zeros. Found by calling Discord's translator `+0x5f6065c` from lldb: `(key, key_len, hash, &{ptr, len, 1, 0} fallback, args, n_args)` → `Vec` in x8.

Button style byte `0x32c`: 0 blue, 1 grey, 2 red (3 likely red outline).

`Button.on_click` at `0x2c0` is an `Option<Rc<dyn Fn>>`; Vinny writes its own. `button_on_click` `+0x2c2f94` is compiled for one Discord closure, so don't call it. Discord's own use of the row: `+0x4beed0` (upload logs).

## UI builder addresses (this build)
From Sunbird's own `~/Library/Application Support/libdiscord/sunbird/locators.json`, converted with `offset = value - base + 0x8600`. Three are confirmed (`str_into_any`, the page setter, `entity_downgrade`); the rest are **unchecked**. Vinny must hash-check any it uses.

| what | offset | what | offset |
|---|---|---|---|
| div_new | `+0x688e108` | div_flex | `+0x68b17cc` |
| div_flex_col | `+0x68b1bb4` | div_child_div | `+0x6831e84` |
| div_push_any | `+0x682e544` | div_style_mut | `+0x68a1ec0` |
| div_into_any | `+0x67ce0a0` | div_child_button | `+0x4687af0` |
| str_into_any | `+0x67cded0` | text_block | `+0x2f71e4` |
| action_row | `+0x42d314` | button_new | `+0x53bc7fc` |
| button_on_click | `+0x2c2f94` | switch_new | `+0x44b8d44` |
| switch_label | `+0x2dbe7c` | switch_desc | `+0x371ed4` |
| switch_on_change | `+0x2dcdf0` | switch_into_div | `+0x2f9d64` |
| checkbox new / into_any | `+0x3c9a514` / `+0x57fd020` | segmented new | `+0x44ac054` |
| modal_new | `+0x586e0e4` | modal_child_div | `+0x50e9b14` |
| modal_footer_button | `+0x50e9b54` | modal_into_any | `+0x5c327e0` |
| text_input cx_new / new | `+0x435600` / in locators | clickable new | `+0x53bbea4` |
| img new | `+0x6065b38` | svg new | `+0x688e258` |

The file also has struct layouts (`gpui_layout`, `fields::text_fields`): read it before working out sizes by hand.

## Dead ends (don't retry)
- **Hooking the content wrapper without switching page:** text only shows on section pages (took 30 s or never on Account).
- **Reading the app as `[x3]` at the sidebar build:** `x3` is the app itself. Likewise the renderer's `args[4]` already *is* the `Context`.
- **A redraw alone:** a click needs a page switch; the old handoff's "set a flag and redraw" isn't enough.
- The old handoff said the settings render is `+0x4483c0` (~48 KB). Wrong: it's 156 bytes, and `+0x454258` is inside `+0x454204`.
- Forwarding a click to `+0x46150c` opens Messaging Permissions. Row bytes `0xa4`/`0xa5` don't choose the page.

## Research tools
- `lldb -p <Vinny Discord pid>` attaches. For a UI bug with an unknown cause, watch the value that changes and read the backtrace before writing a fix. Check first that what you watch is what's on screen.
- `VINNY_PAGE_LOG=1 target/release/vinny`: one log line per page change (numbers only).
- `VINNY_PROBE_ADDRS`, `VINNY_PROBE_LR=1`, `VINNY_MENU_DUMP=1` as before.
- `target/release/vinny-locate <binary> --fn <offset>` lists a function's strings.
- radare2 is installed. File offset = exe offset, so: `r2 -n -a arm -b 64 -q -c 's 0x41f548; pD 176' <binary>`. The binary is `~/Library/Application Support/Vinny/Vinny.app/Contents/MacOS/Discord Development`.
- A small caller/disassembly script is at `/private/tmp/claude-501/s/485083978662/scratchpad/re/re.py` (may be gone after a reboot).
- Privacy: crop screenshots to the area needed. Delete any that show account data.

See [[Log/2026-12-12]], [[Roadmap]].
