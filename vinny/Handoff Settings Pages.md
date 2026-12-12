# Handoff: Vinny settings pages inside Discord

Start the next session here. Goal: each Vinny row opens a Vinny page in Discord's settings, built from Discord's own UI pieces so it looks native (1:1 with the Vencord screenshots: Vinny, Plugins, Themes, Updater, Backup & Restore, Patch Helper; no Cloud, no Donate).

## Where it stands (2026-12-12, evening)
**Step 1, the content hook, works.** Clicking a Vinny row shows that page's placeholder line at once, the clicked row is highlighted, and Discord rows work as before.
- Tested live by the owner: "All instant and correct". The log shows all six rows switching. It has no line for the final click back to Account, so that rests on the owner's report.
- **Not tested:** closing and reopening Settings while a Vinny page is open, and switching between Sunbird rows and Vinny rows.
- The build is installed (`cargo xtask install`). `cargo xtask test` passed.
- **Not committed.** Changed: `crates/loader/src/{settings_page.rs (new), settings_menu.rs, lib.rs}`, `crates/launcher/src/main.rs`, `crates/xtask/src/main.rs`, and these notes.

**Title works** (night): the owner tested it live. loader.log says `hooked settings page title (in front of Sunbird's hook)`.

**UI builders:** `crates/loader/src/ui.rs` (text, column, settings row with a button) runs in Discord: each placeholder page has a "Test button" row, and its clicks reach Vinny (owner + log, no crash). How it looks (spacing, position) isn't confirmed yet. The crash handler is now skipped.

**Next:** check the look, then the pages (switch, modal and input builders are still untried).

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
- `VINNY_PAGE_LOG=1 target/release/vinny`: one log line per page change (numbers only).
- `VINNY_PROBE_ADDRS`, `VINNY_PROBE_LR=1`, `VINNY_MENU_DUMP=1` as before.
- `target/release/vinny-locate <binary> --fn <offset>` lists a function's strings.
- radare2 is installed. File offset = exe offset, so: `r2 -n -a arm -b 64 -q -c 's 0x41f548; pD 176' <binary>`. The binary is `~/Library/Application Support/Vinny/Vinny.app/Contents/MacOS/Discord Development`.
- A small caller/disassembly script is at `/private/tmp/claude-501/s/485083978662/scratchpad/re/re.py` (may be gone after a reboot).
- Privacy: crop screenshots to the area needed. Delete any that show account data.

See [[Log/2026-12-12]], [[Roadmap]].
