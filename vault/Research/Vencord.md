# Vencord: what it is and how it works

Vencord is an open-source (GPL-3.0) client mod for the **Electron** Discord desktop app, written in TypeScript. It ships 100+ built-in plugins, a theme system (QuickCSS and online themes), and a settings UI added to Discord's own settings. There is also a browser extension build and **Vesktop**, a standalone Electron shell with Vencord built in.

## How it gets in (injection)
1. **Installer** (Go CLI/GUI, "Vencord Installer"): finds Discord's `resources/` folder, renames `app.asar` → `_app.asar`, and drops a small `app.asar`/`app` folder whose `index.js` loads Vencord's `patcher.js` and then hands off to the real `_app.asar`.
2. **Main process (`patcher.js`)**: runs in Electron's main process. It wraps `BrowserWindow` so every Discord window gets Vencord's **preload** script, strips CSP headers so themes and external resources load, and registers IPC handlers for native things (file access, QuickCSS file watching, updater, settings on disk).
3. **Preload (`preload.js`)**: runs before Discord's web code and exposes the `VencordNative` bridge via `contextBridge`, then injects `renderer.js` into the page.
4. **Renderer (`renderer.js`)**: the actual mod, running inside Discord's web page with full DOM/JS access.

## How it changes Discord (webpack patching)
Discord's UI is a React app bundled with **webpack**. Vencord:
- Hooks webpack's chunk loading (`webpackChunkdiscord_app.push`) so it sees every module factory **before** it runs.
- **Patches**: each plugin declares `{ find, replacement: { match: /regex/, replace: "..." } }`. When a module's source contains `find`, Vencord runs the regex on the factory's *source text* and re-evaluates it. That is how plugins inject code into Discord's minified functions.
- **Finders**: `findByProps`, `findByCode`, `findStore`, `findComponentByCode`, plus lazy versions. These locate Discord's internal modules (Flux stores, React components, utils) by shape, since names are minified.
- **Flux**: plugins subscribe to Discord's internal dispatcher events (`MESSAGE_CREATE`, etc.).
- **APIs**: shared plugin APIs (message events, context menus, chat bar buttons, badges, notices, commands, settings) so plugins don't all patch the same spots.

## Plugin shape
```ts
export default definePlugin({
  name: "Example", description: "...", authors: [Devs.X],
  settings: definePluginSettings({ ... }),
  patches: [{ find: "someUniqueString", replacement: { match: /.../, replace: "$&;$self.foo()" } }],
  start() {}, stop() {},
  flux: { MESSAGE_CREATE(e) {} },
});
```
Plugins are **built in** at compile time (esbuild). There is no runtime plugin store, a deliberate security choice. Third-party "userplugins" get compiled in from `src/userplugins`.

## Other pieces
- **Themes**: CSS injected into the page. It works because Discord *is* a web page.
- **Updater**: git pull + rebuild for dev installs, GitHub releases for standard ones.
- **Settings**: JSON on disk via the native bridge.

## Why this matters for Vinny
Almost all of it depends on Discord being **JavaScript + React + webpack in Chromium**. Phoenix is native Rust, so see [[Research/Discord Phoenix]]. What carries over is the *product design*: the plugin model, the settings UI, the safety stance, and the patch-by-pattern idea. The mechanism doesn't carry over.
