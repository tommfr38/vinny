# Code

All Rust. The repo is at the root of `vinny-vencord/` (this vault is its `vinny/` folder). See `README.md`.

## How it's built
Rust → `wasm32-unknown-unknown` core module (wit-bindgen 0.64, async exports) → `wit-component` turns it into a **component** → a `sunbird:manifest` custom section is added with `{"description","version","author"}` → `dist/vinny.wasm`. Sunbird loads it from `libdiscord/sunbird/plugins/`.

## Files
- `wit/sunbird.wit`: Sunbird's full plugin interface, recovered from its plugins ([[Research/Sunbird API]])
- `wit/vinny.wit`: world `vinny`. Imports log, host, settings, ui. Exports lifecycle, settings-handler, ui-handler.
- `crates/vinny/src/core.rs`: `Runtime`, `Plugin`, `Ctx`, `Host` trait. Decorations are owned by the runtime and removed on stop, so plugins can't leak them. Host tags are (plugin index << 16 | local tag).
- `crates/vinny/src/sunbird.rs`: `SunbirdHost` + the exports. One switch setting per plugin. Re-entrant calls are skipped instead of panicking. `host.now` is accepted in seconds or ms.
- `crates/vinny/src/plugins/account_age.rs`: **AccountAge** in the `member-name` slot ("3y", "5mo"; yellow under 30 days)
- `crates/xtask`: `cargo xtask build | test | install`. `test` = native unit tests + build + component check (decodes, has manifest, uses only `sunbird:plugin/*`).

## Status
- 10 unit tests pass; the component builds (77 KB) and passes the check.
- Its ABI matches Sunbird's own plugins (`[async-lift]` with callbacks).
- **Not yet loaded in real Discord.**
