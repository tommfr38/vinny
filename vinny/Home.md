# Vinny

**Latest session → [[Claude Handoff 2026-12-13]]** · Screen sharing permissions, in-app notifications, local changes and verification.

A client mod for **Discord Phoenix**, Discord's new native Rust client. It plays the role Vencord plays for the old Electron client. Vinny runs natively with its own launcher and loader.

**As of 2026-12-13** · runs on vanilla Phoenix (stable 687742) with no Sunbird. 4 of 58 registered plugins started: BetterSessions, RelationshipNotifier, **SilentTyping** (with a keyboard button in the message bar) and **CustomRPC** (your own Rich Presence status, edited in its popup). Discord's settings has a "Vinny Settings" section: Vinny, Plugins, Themes, Updater (signed releases), Backup & Restore and the Patch Helper.

```sh
"$HOME/Library/Application Support/Vinny/vinny"
```

## Start here
- [[Handoff Plugins]]: **start here** for plugins: what works, how it reaches Discord, the functions used, what's next.
- [[Handoff Settings Pages]]: the settings pages inside Discord and how they're drawn.
- [[Handoff Themes]]: themes and the colour picker.
- [[Handoff 2026-12-12]] covers the native runtime. The [[Morning Summary 2026-12-13]] describes an earlier Sunbird build.

## Notes
- [[Research/Vencord]]: what Vencord is and how it works
- [[Research/Discord Phoenix]]: the new client and why Vencord's tricks don't carry over
- [[Research/Sunbird]]: the current Phoenix loader, taken apart on this machine
- [[Research/Sunbird API]]: the plugin API we build on
- [[Architecture]]: how Vinny works
- [[Code]]: what's in the repo
- [[Vencord Parity]]: all 168 Vencord plugins and where each one stands
- [[Roadmap]]: build order
- [[Decisions]]: open questions and choices made
- [[Risks]]: ToS, security, and breakage
- Log: [[Log/2026-12-12]] · [[Log/2026-12-13]]
