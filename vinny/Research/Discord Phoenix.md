# Discord Phoenix

Codename for Discord's rewrite of its desktop (and mobile) client in **Rust**, with UI in **GPUI** (the GPU-accelerated UI framework from the Zed editor team) instead of Electron. Discord's CTO confirmed the rewrite on 2026-11-04. Early builds were reported at roughly 130–290 MB RAM versus 1–2 GB for the Electron client. There is no public release date, and it's staff-gated, so the community runs it through unlockers/loaders such as [[Research/Sunbird]].

## What's on this machine
- `~/Applications/Discord Development.app`: the Phoenix build (bundle executable "Discord Development").
- Main binary: a **326 MB arm64 Mach-O**. All of the app logic and UI is compiled Rust.
- It still bundles **Chromium Embedded Framework** with GPU/Renderer/Plugin helpers, probably for embedded web content (activities, auth, some web views). The main UI is not a web page.
- Native helpers: `libdiscord_media_core.dylib`, `libdiscord_app_intents.dylib`, `libdiscord_webauthn_signals.dylib`.
- Data lives in `~/Library/Application Support/libdiscord/` (accounts, logs, a local `app.port` control port).

- Vinny runs a copy of the **stable** build 687742 (`~/Library/Application Support/Vinny/Vinny.app`), not the Development app.
- The binary keeps Discord's own Rust source paths with line numbers (`crates/client/src/ops/messages.rs:1301`, `context_menu.rs:833`, …) for logs and panics: the fastest way to find a function by what it does. The owner also has an old uncompiled Phoenix source (location not known yet; ask).

## What this breaks from Vencord's playbook
| Vencord relies on | Phoenix reality |
|---|---|
| `app.asar` to swap | none: a single native binary |
| webpack modules to regex-patch | compiled machine code, no source text |
| React components / Flux stores | GPUI views and Rust structs |
| CSS themes | GPUI renders with its own theme structs, no CSS |
| DevTools | none built in |

So a Phoenix mod has to work like a **native game mod**. It injects a dynamic library and **hooks functions in compiled code**, then exposes a safe scripting layer on top. Every Discord update can move or change those functions, which makes keeping up with builds the main ongoing cost.

Sources: pcguide.com, windowslatest.com, notebookcheck.net (Nov 2026 coverage). The performance numbers are preliminary.
