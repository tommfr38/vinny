# Vinny architecture

> **Update 2026-12-16:** what Vinny hooks today, all hash-guarded and found per build: `gateway.apply` and `gateway.parse` + its per-event dispatch (watch and rewrite events), READY's user (your account, for any plugin, `account.rs`), `ops.typing` (SilentTyping), the settings sidebar and headings (Vinny's pages), the message bar (buttons), Rich Presence (`discord-ipc`; the Streaming patch only while CustomRPC runs), the message row draw and message box (MessageLogger's look), Discord's own message drop (your deletes can stay), a cache remove run on a Vinny thread (`forget.rs`), and the server, channel, DM, group DM and message menu builders plus the quick-reaction row (`menus.rs`: plugins add items and take Discord's out). How to work on it: [[Master Prompt]].
>
> **Update 2026-12-13:** no Sunbird at all ([[Decisions]] D18). Vinny's UI is drawn with Discord's own gpui builders inside Discord's settings and message bar; see [[Handoff Plugins]] and [[Handoff Settings Pages]].
>
> **Update 2026-12-12:** Vinny is 100% native Rust and independent of Sunbird ([[Decisions]] D12–D14). Layers today: `vinny` launcher → `vinny-loader` (injected dylib) → `vinny-hook` (finds and hooks Phoenix functions) → native `Host` → `core` Runtime + plugins. The diagram below is the original plan; read "TypeScript SDK" as the Rust `core`, and "Host adapter" as `crates/loader/src/native.rs`. See [[Code]] and [[Handoff 2026-12-12]].

Goal: what Vencord gives Electron users (curated plugins, themes, a settings tab, safe updates), but for Phoenix. Built in layers so the fragile native part stays small and replaceable.

```
┌─────────────────────────────────────────────┐
│  Vinny plugins (TypeScript → JS)            │  ← most work happens here
│  definePlugin({ name, settings, start, ... })│
├─────────────────────────────────────────────┤
│  Vinny API (TS SDK, "@vinny/api")           │  messages, commands, gateway,
│  stable surface; hides host differences     │  settings, UI, themes, storage
├─────────────────────────────────────────────┤
│  Host adapter                               │
│   A) Sunbird: uses phoenix.* + Sunbird hooks │  ← phase 1
│   B) vinny-core: our own Rust dylib          │  ← phase 3 (optional)
├─────────────────────────────────────────────┤
│  Discord Phoenix (Rust + GPUI)              │
└─────────────────────────────────────────────┘
```

## Layer 1: Host (injection + hooks)
**Phase 1:** run *on* Sunbird. Vinny ships as a Sunbird plugin pack, the "Vinny" bundle, which uses `phoenix.discord` and `phoenix.gateway`. We don't own any native code yet.

**Phase 3 (if needed):** `vinny-core`, our own Rust `cdylib`, same technique as Sunbird:
- Launcher: clone the app, set `DYLD_INSERT_LIBRARIES`, ad-hoc sign without hardened runtime. On Windows, inject a DLL (proxy DLL such as `version.dll`, or `CreateRemoteThread`).
- Hooking: inline hooks (e.g. the `retour` or `frida-gum` crates) on functions found by **byte-signature scanning**, not fixed offsets.
- **Locators file per Discord build**: signature → function. CI downloads each new Phoenix build, runs the scanner, and flags broken signatures. This is the Phoenix equivalent of Vencord's `find:` strings and the core maintenance job.
- Embedded JS runtime: `rquickjs` (small, proven by Sunbird). Optionally `wasmtime` for sandboxed plugins.

## Layer 2: Vinny API (TypeScript SDK)
Same feel as Vencord, so plugin authors feel at home:
```ts
import { definePlugin, settings, messages, commands, gateway, ui } from "@vinny/api";

export default definePlugin({
  name: "SilentTyping",
  description: "Don't send typing indicators",
  settings: settings.define({ enabled: { type: "boolean", default: true } }),
  start() {
    this.off = gateway.intercept("TYPING_START", () => this.settings.enabled ? "drop" : "pass");
  },
  stop() { this.off(); },
});
```
Modules:
- `gateway`: observe and filter gateway events (the closest thing to Flux).
- `messages`: pre-send and pre-render hooks (edit, block, decorate).
- `commands`: slash/local commands.
- `settings`: typed per-plugin settings, persisted as JSON, with a UI generated automatically.
- `ui`: a **declarative** description (settings rows, buttons, badges, context menu items) that the host renders natively in GPUI. Plugins can't draw arbitrary GPUI.
- `themes`: token-based themes (colors, radii, fonts) mapped onto GPUI theme values. A Vinny theme is JSON, not CSS.
- `storage`, `log`, `net` (with permissions).

## Layer 3: Plugins
- Built-in plugins are compiled in at build time (esbuild bundles TS into one JS file), as Vencord does. No arbitrary remote code by default.
- Each plugin declares **permissions** (`gateway:read`, `messages:write`, `net:<host>`), shown to the user. Native plugins stay off-limits in Vinny by default.

## Repo layout (proposed)
```
vinny/
  packages/api/        @vinny/api: TS types + host adapter interface
  packages/host-sunbird/  adapter that maps @vinny/api → phoenix.*
  plugins/             built-in plugins
  themes/              built-in themes (JSON)
  scripts/build.ts     esbuild → dist/vinny.js (+ Sunbird plugin manifest)
  core/                (phase 3) Rust dylib: loader, hooks, rquickjs
  launcher/            (phase 3) macOS script / Windows injector
  locators/            (phase 3) per-build signatures + CI scanner
```
