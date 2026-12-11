# Sunbird plugin API (what Vinny builds on)

## Plugin format (VERIFIED from Sunbird's own `show-me-your-name.js`)
One bundled `.js` file (Sunbird rejects TypeScript source) with header comments:
```
// @description ...
// @version 0.1.0
// @author ...
// @permissions gateway[, http, ...]
```
The code runs in QuickJS with a `phoenix` global. Sunbird also runs `.wasm` plugins (most of its catalog: message-logger, silent-typing, fakenitro, translate, ...). If a plugin has both builds, the `.wasm` one wins.

## `phoenix` API
VERIFIED (used in Sunbird's plugin):
- `phoenix.platform`: "macos" | "windows" | "linux" | ...
- `phoenix.sleep(ms)`
- `phoenix.settings.define({ key: { type: "switch"|"text"|"select", title, description, default, options?, onChange } })` returns live values
- `phoenix.stores.sql(query, ...params)`: SQLite over Discord's local cache. Tables `users` and `members`; `k` = id padded to 20 digits, `v` = JSON
- `phoenix.ui.addMemberDecoration({ render({userId}) → {text, color} | null })` and `addMessageHeaderDecoration`. These return a remover with `.update(userId?)`. Colors are 0xAARRGGBB.
- `phoenix.gateway.<hook>` (guildMemberUpdate, userUpdate) + `phoenix.on(hook, fn)`

SEEN in loader strings (shape unconfirmed):
- `phoenix.gateway.onSend(opcode, fn)`: outgoing opcodes. Identify (2) and Resume (6) can't be hooked.
- `phoenix.discord.request(...)`: REST as the user. Also `dispatch` (only inside a gateway hook), `enqueue`, `updateLocal(message)`
- an HTTP intercept with `pathPrefix` / `pathSuffix` / `pathIncludes` (probably how silent-typing works)
- commands: options of type text/integer/number/boolean/user/channel/role/mentionable/attachment, plus choices, autocomplete, subcommands
- `phoenix.log.info/error`, `storage` (must be JSON), `onUnload`, `onAccountSwitch`, themes
- Permissions mentioned: `gateway`, `http` (needed for images off Discord's CDN and external links), `hooks`

## Local DevTools HTTP API (from the loader's help text)
`GET /status, GET /plugins, POST /plugins/reload-all, GET|PUT|DELETE /plugins/<name>, POST /plugins/<name>/{reload,enable,disable,setting,press}, GET /catalog, POST /eval, GET /logs, GET /events, GET /http`
The address comes from Sunbird menu → "Copy DevTools URL". This could give us one-command install and reload, plus log tailing, from `npm run watch`.

## Install
Drop the `.js` into `~/Library/Application Support/libdiscord/sunbird/plugins/`, then Sunbird menu → Reload All Plugins. Plugins can also be installed from an https URL or a GitHub file/gist.

Next: run Vinny's **ApiProbe** dev plugin to replace the SEEN items with real shapes.

## WASM plugin ABI (what Vinny uses)
Sunbird's catalog plugins are **WebAssembly components** (component model, async exports via wit-bindgen, no WASI). Each embeds its WIT, so running `wasm-tools component wit` on all 70 and merging them recovered the full `sunbird:plugin@0.1.0` package: 33 interfaces. It's saved as `wit/sunbird.wit` in the repo.
- Imports: types, log, host (running-on, current-user, now, sleep, defer, local-offset), storage, settings (define/get), json, ui (decorate, toast, notify, menus, message actions, profile sections/tabs, pages, nodes...), tweaks, discord (get/send/intercept/observe/command/authorize), entities (message, attachment, embed, user...), gateway, stores, regex, rewrite, messages, http, appearance, commands, native
- Exports a plugin can implement: lifecycle (init, deferred), settings-handler, ui-handler (render, on-event, message actions), account-handler, gateway-handler, discord-write-handler, menu-handler, rewrite-handler, messages-handler, gif-handler, commands-handler, suggestions-handler, discord-handler
- Decorations: `ui.decorate(tag, where, priority)` returns a `decorator` resource (dropping it removes the decoration). Sunbird then calls `ui-handler.render(tag, id)` → `rendered { pieces: [{text, color, icons}], tint }`. Slots seen: `member-name`, `author-name`, `message-header`.
- Manifest: custom section `sunbird:manifest` = `{"description","version","author","platform"?:["desktop"],"warning"?}`
