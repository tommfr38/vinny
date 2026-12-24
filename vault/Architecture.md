# Vinny architecture

How Vinny works today (2026-12-22, Discord stable 2.0.101989). File by file: [[Code]]. How to work on it: [[Master Prompt]].

Goal: what Vencord gives Electron users (curated plugins, themes, a settings section, safe updates), but for Phoenix. All native Rust, macOS on Apple Silicon, no Sunbird ([[Decisions]] D6, D12–D14, D18). Built in layers so the part that depends on Discord's build stays separate from the plugins.

```
┌──────────────────────────────────────────────────┐
│ Plugins              crates/vinny/src/plugins    │  what each feature does
├──────────────────────────────────────────────────┤
│ Core                 crates/vinny/src/core.rs    │  Runtime, Plugin, Ctx, Host trait
├──────────────────────────────────────────────────┤
│ Native host + hooks  crates/loader               │  Discord's functions, UI, settings
├──────────────────────────────────────────────────┤
│ Hook engine          crates/hook                 │  finds functions, arm64 inline hooks
├──────────────────────────────────────────────────┤
│ Discord Phoenix (Rust + gpui)                    │
└──────────────────────────────────────────────────┘
  started by the launcher, crates/launcher (`vinny`)
```

## Starting
1. `vinny` makes its own copy of Discord's Phoenix app (`Vinny.app`, id `com.tommfr38.vinny`), adds `DYLD_INSERT_LIBRARIES` to its Info.plist and signs it again without the hardened runtime. Discord's own app is never changed.
2. `libvinny_loader.dylib` runs before Discord's `main()`, picks the address table for this build, puts the hooks in, and starts the core and plugins on a "vinny" thread.

## Hook engine
Finds functions by strings in the binary (`locate.rs`) or by their address for that build. Each build has a table (`builds.rs`, or a reviewed JSON file in `builds/`). Before hooking, the code there is checked against a hash: if it changed, that part stays off instead of crashing. After a Discord update the Patch Helper finds moved functions again.

## Native host
Carries out what plugins ask for, on Discord's own functions. What is hooked:
- **Gateway:** `gateway.apply` (watch events), `gateway.parse` and its per-event dispatch (change events), READY's user (your account, for any plugin).
- **Sending:** messages, edits, the first message of a thread or post, stickers, Drive uploads, typing (SilentTyping).
- **Drawing:** settings sidebar and pages, message bar, message rows, hover toolbar, context menus, reactions, server list and folders (and a second list), DM list, channel list and the locked page, status shapes, typing dots, role lists, relative times, count badges, theme colours. Vinny's UI uses Discord's own gpui builders (`ui.rs`).
- **Behaviour:** clicks on messages, which channels count as visible, the call and AFK timers, F1, the onboarding cover, loading quotes.
- **Other:** Rich Presence over `discord-ipc` (the Streaming patch only while CustomRPC runs), Discord's message cache.

## Core
Knows nothing about Discord's build, so it is unit-tested on its own. A plugin implements `Plugin`, asks for what it needs through `Ctx` in `start`, and answers with values (keep, replace, drop, or a list of `Effect`s) that the host carries out. A plugin whose hooks don't exist yet can't start and shows as "needs hooks". Everything it registered is released when it is switched off.

## Rules that shape it
- Every plugin works on its own ([[Decisions]] D25); off means Discord is untouched.
- Plugins are compiled in; there are no downloaded or native plugins.
- Logs hold no personal data ([[Decisions]] D15, D23).
- Updates are signed GitHub releases (ed25519). Signed, downloadable build tables are planned ([[Roadmap]]).

## The original plan
This page used to describe TypeScript plugins on Sunbird, with our own Rust loader as a later phase. That was dropped on 2026-12-12 and 2026-12-13; the reasons are in [[Decisions]] (D1, D2, D6, D12–D14, D18) and the old text is in git history.
