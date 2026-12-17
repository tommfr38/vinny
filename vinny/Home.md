# Vinny

> [!warning] DONT CUT CORNERS!!!
> CUTTING CORNERS LEAD TO MORE WORK LATER. Do the real fix, not the shortcut that "works for now".
>
> **Working solo:** when the owner says "work solo/alone", ask for full system control (full-screen computer use) right away, since they will be away and can't accept or decline prompts, then do the full testing yourself on screen.
> **Research:** use the internet: GitHub (gpui/Zed source, Vencord's plugins), docs, and any Phoenix reference source the owner gives you, before grinding alone in lldb. Don't stop to ask about in-scope steps.

**Read first → [[Master Prompt]]**: how to work on Vinny (the owner's rules, agents, finishing).
**Latest session → [[Log/2026-12-17]]** · Discord updated itself to 2.0.101652 and every hook was moved over; plugins can now change a message before it is sent or an edit is saved (ClearURLs, TextReplace, Unindent, SendTimestamps, FakeNitro). Before that: [[Log/2026-12-16]]. Older: [[Claude Handoff 2026-12-13]].

A client mod for **Discord Phoenix**, Discord's new native Rust client. It plays the role Vencord plays for the old Electron client. Vinny runs natively with its own launcher and loader.

**As of 2026-12-17** · runs on vanilla Phoenix (stable 2.0.101652) with no Sunbird. 11 of 58 registered plugins work, 5 are on: BetterSessions, RelationshipNotifier, **SilentTyping** (with a keyboard button in the message bar), **GameActivityToggle** (controller button next to mute) and **MessageLogger** (deleted messages stay red, edits keep their old versions, clear items in the context menus). **CustomRPC** (your own Rich Presence status) works but is switched off; nothing else needs it. So are the five that change what you send: **ClearURLs**, **TextReplace**, **Unindent**, **SendTimestamps** and **FakeNitro**. Discord's settings has a "Vinny Settings" section: Vinny, Plugins, Themes, Updater (signed releases), Backup & Restore and the Patch Helper.

```sh
"$HOME/Library/Application Support/Vinny/vinny"
```

## Start here
- [[Master Prompt]]: **read first**, every session and every agent.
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
- Log: [[Log/2026-12-12]] · [[Log/2026-12-13]] · [[Log/2026-12-14]] · [[Log/2026-12-15]] · [[Log/2026-12-16]] · [[Log/2026-12-17]]
