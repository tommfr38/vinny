# Code

All Rust. The repo is the root of `vinny-vencord/` (this vault is its `vinny/` folder). See `README.md`.

## How it's built
All native Rust for macOS on Apple Silicon. No WebAssembly, no Sunbird (D12–D14).
- `vinny` (launcher) makes an ad-hoc-signed copy of Phoenix (`Vinny.app`) whose Info.plist inserts `libvinny_loader.dylib` (and Sunbird's `libphoenix.dylib` too, unless `VINNY_WITHOUT_SUNBIRD=1`).
- `libvinny_loader.dylib` runs before Discord's `main()`: finds Vinny's hook points in this Phoenix build, hooks them, and starts Vinny's core + plugins natively on a "vinny" thread.

## Layout
- `crates/hook` (`vinny-hook`): Mach-O reader (LC_FUNCTION_STARTS), locator (strings → functions via ADRP+ADD and `&str` pointers in data), arm64 inline hooks (`chain` goes in front of Sunbird's) + probe hooks (save x0-x8/q0-q7, call Vinny, continue), `safe_read`, hook-point table `points.rs`. Tool: `vinny-locate <binary> <string>… | --fn <offset>… | --survey`.
- `crates/loader`: `lib.rs` (on-load, hook install, probe/inspect modes), `gateway.rs` (reads events from `gateway.apply`), `native.rs` (native `Host`, effects, settings storage, the vinny thread), `settings_menu.rs` (the "Vinny Settings" rows in Discord's sidebar), `settings_page.rs` (Vinny's pages in the settings content area), `check.rs` (native core check outside Discord).
- `crates/launcher`: the `vinny` command, including `ui` (standalone egui settings window in `window.rs`) and `menu` (terminal settings in `settings.rs`). Other commands include start (`--rebuild`, `--probe`, `--inspect`, `--where`), `plugins`, `enable <name>`, `disable <name>`.
- `crates/vinny/src/core.rs`: `Runtime`, the `Plugin` trait, `Ctx`, the `Host` trait. Host-independent and unit-tested.
- `crates/vinny/src/menu.rs`, `themes.rs`: the Vinny menu (pure view tree) and themes. Not shown anywhere yet: the settings pages still show placeholders.
- `crates/vinny/src/plugins/`: 57 plugins (see [[Vencord Parity]]).
- `crates/xtask`: `test | install | icons`.
- `wit/sunbird.wit`: reference copy of Sunbird's plugin API (not used by the build).

## Hook points (Phoenix build on disk, 2026-12-12)
| point | found by | offset | used for |
|---|---|---|---|
| gateway.apply | "panic while applying event" + "dispatch didn't apply" | +0x79533dc | gateway events → plugins (x1 = Vec of events; name = words 3-4, JSON = words 7-8) |
| ops.typing | "crates/client/src/ops/typing.rs" + "typing failed" | +0x78d04bc | hooked (probe only), not used yet |

## Tests
`cargo xtask test` = 115 core/plugin tests + 3 launcher tests + 7 loader tests + 6 hook-engine tests + 5 native loader checks (all passing, 2026-12-12).

## Running it
`cargo xtask install`, then `~/Library/Application Support/Vinny/vinny`. Log: `~/Library/Application Support/Vinny/loader.log`. Settings: `storage.json` next to it.
BetterSessions and RelationshipNotifier are available (2 of 57). NewGuildSettings needs Discord API support. Notify and Toast use macOS notifications.

The launcher writes settings through `settings.rs` for both the standalone window and terminal. The loader polls for changes every two seconds and preserves unrelated plugins’ state.

## Hooks a plugin can use (core `Ctx`; natively only `subscribe` so far)
decorate (with render context: time, names, place) · profile_section · hook_send (with clock, UTC offset, place) · intercept requests (typing, send message: drop, rename uploads, no reply ping, silent) · intercept_responses (profiles, message history: rewrite JSON) · rewrite gateway events (drop, replace, enqueue) · subscribe to gateway events · command (async API calls) · menu_action / message_action · double_tap · tweak (incl. numbered tweaks)
Effects (also queueable from sync callbacks via take_later / Rewrite.later): enqueue gateway event, copy, toast, insert into composer, open URL, notify, redraw, Discord API request, outside fetch (http permission). Shared name cache (Discord's local SQLite).
