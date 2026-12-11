# Decisions

## D1: Build on Sunbird first, own loader later (proposed)
Sunbird already handles injection, inline hooking, per-build locators, a QuickJS plugin runtime, DevTools, and safe mode ([[Research/Sunbird]]). Rebuilding all of that first would cost months, and keeping up with every Discord build is a full-time job.
→ Phase 1 ships Vinny as a TypeScript SDK + plugin pack running on Sunbird. The SDK hides the host, so a later `vinny-core` can replace Sunbird without changing any plugins.
**Started 2026-12-12** (owner said "start vinny").

## D2: TypeScript plugins, compiled in, no native plugins (proposed)
This mirrors Vencord's safety stance. Native code can read tokens and messages, so Vinny won't load it.

## D3: Themes are JSON tokens, not CSS
Phoenix renders through GPUI, so there is no DOM to style.

## Open questions
- Is Sunbird open source, and what are its plugin rules? (blocks D1)
- What exactly does `phoenix.discord` expose? (Phase 0 dump)
- Windows support: Sunbird has a Windows path too ("installing any Windows Discord build"). Does that need checking before we commit?

## D4: One Sunbird plugin that holds all of Vinny's plugins
Vinny ships as a single `vinny.js` with its own on/off switch per plugin, instead of N separate Sunbird plugins. That keeps Vinny one product with one update, the way Vencord works.

## D5: Don't duplicate Sunbird's catalog
Sunbird already ships about 70 WASM plugins (message-logger, silent-typing, translate, ...). Vinny should focus on plugins and features it doesn't have.

## D6: 100% Rust (owner requirement, 2026-12-12)
Vinny is written entirely in Rust. On Sunbird that means one **WebAssembly component** built against Sunbird's `sunbird:plugin@0.1.0` WIT, the same way Sunbird's own catalog is built. This replaced the first TypeScript version. If Vinny gets its own loader later (Phase 3), that's Rust too (a cdylib injected the way Sunbird does it).
- Supersedes D2 ("TypeScript plugins"). The safety stance still holds: plugins are compiled in, with no native plugins.
- The build tooling is Rust too (`cargo xtask`), not Node.
