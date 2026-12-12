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

## D7: Vinny has its own menu (owner request, 2026-12-12)
Sunbird's settings for Vinny show one button, **Open Vinny** (with the logo). It opens a full Vinny page (`ui.open-page`) with Plugins, Themes and About tabs. Ctrl+Alt+V also opens it. There is **no donation page** (owner request).

## D8: Branding from `icons/`
The owner's art has a black background. `cargo xtask icons` removes it (alpha from brightness, un-premultiplied, so edges stay clean and the logo's eyes become cut-outs). Sunbird icons take SVG, so the PNGs are embedded in SVG `<image>` tags. *Unverified whether Phoenix's SVG renderer draws embedded PNGs; if not, the header still says "Vinny" in text.*

## D9: "All of Vencord": port what the API allows, track the rest
Vencord has 168 plugins. Each is tracked in [[Vencord Parity]]: ported, in Sunbird's catalog, queued, blocked (needs a hook Phoenix doesn't expose), or N/A (web/browser/DevTools/Electron). Vinny doesn't re-port what Sunbird's catalog already ships unless there's a reason to.
- Where Vencord uses a modal Phoenix can't draw, Vinny adapts: ViewRaw copies, ServerInfo is `/serverinfo`, FriendInvites commands are hyphenated (`/create-friend-invite`).

## D10: Test the real component, not just the logic
`crates/harness` runs `vinny.wasm` in wasmtime behind a fake Sunbird. It caught two real integration issues during development. It can't prove what Sunbird's real host does (which routes are named what, whether SVG images draw); only Discord can.

## D11: Vinny gets its own loader; Sunbird becomes optional (owner, 2026-12-12)
"Already in Sunbird's catalog" doesn't count: once Phoenix ships, Discord may not tolerate mods like Sunbird, so Vinny needs full control. Vinny now ships its own injection:
- `crates/launcher` (`vinny` binary): APFS-clones Phoenix to `~/Library/Application Support/Vinny/Vinny.app`, sets `LSEnvironment.DYLD_INSERT_LIBRARIES`, re-signs it ad hoc without the hardened runtime, then opens it. The original app is untouched and login/data are shared (same bundle id). It rebuilds the clone automatically when Phoenix or the loader changes.
- `crates/loader` (`libvinny_loader.dylib`): runs from `__mod_init_func` before Discord's `main`. **Verified 2026-12-12**: loaded into Phoenix via `open` and logged to `Vinny/loader.log`.
- Phoenix is **stripped** (1 exported text symbol), so hooks need byte-signature scanning plus per-build locator files, the same approach as Sunbird's `locators.json`.
- Plan: (1) ✅ inject; (2) embed wasmtime in the loader and run the same `vinny.wasm` behind Vinny's own implementation of the plugin WIT, so plugins work under either loader; (3) find and hook Phoenix functions (send, HTTP, gateway, UI) one interface at a time; (4) re-implement the 30 "🟦 Sunbird" plugins inside Vinny so nothing depends on Sunbird's catalog.
