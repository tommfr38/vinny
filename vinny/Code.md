# Code

All Rust. The repo is the root of `vinny-vencord/` (this vault is its `vinny/` folder). See `README.md`.

## How it's built
Rust → `wasm32-unknown-unknown` (wit-bindgen 0.64, async exports) → `wit-component` turns it into a **component** → a `sunbird:manifest` section is added → `dist/vinny.wasm` (~430 KB). Sunbird loads it from `libdiscord/sunbird/plugins/`.

## Layout
- `wit/sunbird.wit`: Sunbird's full plugin interface (33 interfaces), recovered from its 70 plugins. See [[Research/Sunbird API]].
- `wit/vinny.wit`: what Vinny imports (log, host, storage, settings, ui, tweaks, messages, discord, discord-write, entities, commands, appearance, http) and exports (lifecycle, settings-handler, ui-handler, menu-handler, messages-handler, discord-write-handler, commands-handler)
- `crates/vinny/src/core.rs`: `Runtime`, the `Plugin` trait, `Ctx`, and the `Host` trait. Plugins register hooks through `Ctx`; the runtime owns every handle and releases them when the plugin stops. It also handles per-plugin `options()` → `Config`, plus save/load.
- `crates/vinny/src/menu.rs`: the **Vinny menu** as a pure view tree plus actions. Regions (Body, PluginList, ThemeStatus) let typing rebuild only what changed, so the cursor isn't lost.
- `crates/vinny/src/themes.rs`: theme files, QuickCSS, online themes (https only; GitHub blob links become raw links)
- `crates/vinny/src/sunbird.rs`: the only Sunbird-specific file. It covers the host, page renderer, theme application (`appearance`), async commands, upload renaming and gestures.
- `crates/vinny/src/plugins/`: 48 plugins (see [[Vencord Parity]])
- `crates/vinny/assets/`: logo and wordmark made by `cargo xtask icons` from `icons/`
- `crates/xtask`: `build | test | install | icons`
- `crates/harness`: loads the real `vinny.wasm` in **wasmtime** behind a fake Sunbird and drives it: init, opening the menu, toggles, search, QuickCSS, tweaks, decorations, commands with async requests, restart from storage, background theme download.

## Tests
`cargo xtask test` = 114 unit tests + build + component check + harness (all passing as of 2026-12-12).

## Entry points in Discord
- Sunbird settings → Vinny → **Open Vinny** (a button with the Vinny logo)
- **Ctrl+Alt+V**

## Hooks a plugin can use (core `Ctx`)
decorate (with render context: time, names, place) · profile_section · hook_send (with clock, UTC offset, place) · intercept requests (typing, send message: drop, rename uploads, no reply ping, silent) · intercept_responses (profiles, message history: rewrite JSON) · rewrite gateway events (drop, replace, enqueue) · subscribe to gateway events · command (async API calls) · menu_action / message_action · double_tap · tweak (incl. numbered tweaks)
Effects (also queueable from sync callbacks via take_later / Rewrite.later): enqueue gateway event, copy, toast, insert into composer, open URL, notify, redraw, Discord API request, outside fetch (http permission). Shared name cache (Discord's local SQLite).
