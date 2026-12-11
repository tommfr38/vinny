# Roadmap

## Phase 0: Recon (in progress)
- [x] Understand Vencord ([[Research/Vencord]])
- [x] Understand Phoenix ([[Research/Discord Phoenix]])
- [x] Take apart the Sunbird launcher and loader ([[Research/Sunbird]])
- [x] Recover Sunbird's full plugin interface (WIT from all 70 plugins) → [[Research/Sunbird API]]
- [ ] Load `vinny.wasm` in real Discord: Reload All Plugins, turn on AccountAge
- [x] Read Sunbird's own JS plugin to learn the format ([[Research/Sunbird API]])
- [ ] Check Sunbird's license and terms, and whether a third-party plugin pack is welcome

## Phase 1: Vinny on Sunbird (MVP), 100% Rust (see [[Decisions]] D6)
- [x] Rust workspace: `crates/vinny` (wasm component) + `crates/xtask`, see [[Code]]
- [x] `definePlugin`, per-plugin switches, logger, start/stop cleanup
- [x] Build output installs as one Sunbird plugin (`vinny.wasm`). Installed locally 2026-12-12, not yet checked in Discord
- [x] First plugin: AccountAge
- [ ] Per-plugin settings (beyond on/off)
- [ ] `cargo xtask dev` that rebuilds and hot-reloads through the DevTools HTTP API
- [ ] Next plugins once the API is mapped: a local `/vinny` command, then ones Sunbird's catalog doesn't already have
- [ ] Vinny settings section (through whatever UI hooks Sunbird exposes)

## Phase 2: Product
- [ ] Themes (JSON tokens) + 2 built-in themes
- [ ] Updater (GitHub releases)
- [ ] Website + docs for plugin authors
- [ ] Branding: logos from the owner

## Phase 3: Independence (only if Sunbird limits us)
- [ ] `vinny-core` Rust dylib: rquickjs runtime + host API
- [ ] Hooking + signature scanner + `locators/` per build
- [ ] CI that pulls new Phoenix builds and reports broken hooks
- [ ] macOS launcher, then Windows injector
