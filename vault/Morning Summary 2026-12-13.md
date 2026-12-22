# Morning summary: overnight work (2026-12-12 → 13)

You asked for all of Vencord's features in Vinny: themes, plugins, a separate menu, no donation page, and your icons with the background removed. Here's where it landed.

## Done
- **Your icons**: background removed (`cargo xtask icons`). Transparent versions are in `icons/out/` (logo at 16–512 px, plus the wordmark). The logo's eyes are now cut-outs. Small copies are built into the plugin: the logo is on the **Open Vinny** button and the menu header, and the wordmark is on the About tab.
- **Separate menu**: its own Vinny page, with no donation page.
  - Open it from Sunbird settings → Vinny → **Open Vinny**, or press **Ctrl+Alt+V**.
  - **Plugins**: search, category filters (Chat / Privacy / Appearance / Utility), an "Enabled" filter, an on/off toggle for each plugin, and a **Settings** panel for each plugin (switches, text, multi-line, numbers, choices).
  - **Themes**: theme files from the themes folder (Open folder / Reload), a **QuickCSS** editor (Save & Apply, on/off), and **online themes** by URL (https; GitHub links work).
  - **About**: wordmark, version, credits.
- **18 plugins** (17 Vencord ports): AccountAge, AlwaysExpandRoles, AnonymiseFileNames, BetterSessions, ClearURLs, CopyUserURLs, FriendInvites, GifPaste, MessageClickActions, NoF1, NoReplyMention, QuickMention, ServerInfo, SilentTyping, TextReplace, Unindent, ViewIcons, ViewRaw.
- **All 168 Vencord plugins tracked** in [[Vencord Parity]]: 17 ported, 30 in Sunbird's catalog, 10 queued, 89 blocked (Phoenix doesn't expose the hook), 22 impossible on Phoenix (web/browser/DevTools/Electron).
- **Bugs fixed overnight**:
  - Unindent could crash the whole plugin on unusual whitespace.
  - ClearURLs missed uppercase trackers and hosts with ports.
  - Old menu content stayed on screen after switching tabs.
  - Online themes held up startup.
  - Number settings showed "30.0".
  - BetterSessions ignored its setting.
- **Tests**: 55 unit tests, plus a **harness** that runs the real `vinny.wasm` in wasmtime behind a fake Sunbird. It opens the menu, clicks toggles, types in search, applies QuickCSS, runs slash commands and restarts. Everything passes. `cargo xtask test` runs it all.
- Committed to git (7 commits) and installed to Sunbird's plugins folder as `vinny.wasm`.

## Honest limits
- **Not run in real Discord yet.** Nothing could be clicked in Phoenix overnight. Do this first: Sunbird menu → **Reload All Plugins** → Sunbird settings → Vinny → **Open Vinny**.
- **"100% of Vencord" isn't possible on Phoenix today.** 22 plugins only make sense in a browser or Electron. 89 need client hooks Sunbird doesn't offer yet (most of Vencord's UI tweaks patch React internals). They're all listed with reasons in [[Vencord Parity]].
- **Themes**: Phoenix isn't a browser. Sunbird maps CSS onto Discord's colors and fonts, so color-variable themes should work, but Vencord themes that target specific class names won't fully apply.
- **Guesses to check in Discord** (from Sunbird's plugins, not documentation):
  - the logo draws as a PNG inside an SVG
  - Ctrl+Alt+V works as written (`key: "v"`)
  - the typing route is called `typing`
  - the slot names `member-name` and `author-name`
  - the tweak IDs (`no-f1`, `expand-profile-roles`, `gif-paste`, `save-avatars`)
  - an empty `{}` body is enough to create a friend invite
- **Ported, but adapted to what Phoenix allows**:
  - ViewRaw copies the content instead of opening a modal.
  - ServerInfo is the `/serverinfo` command.
  - FriendInvites commands are hyphenated, e.g. `/create-friend-invite`.
  - MessageClickActions has no Backspace+click to delete.
  - BetterSessions can't rename sessions.

## If something breaks
Open Sunbird DevTools (Cmd+Shift+X) and look for `[Vinny:…]` lines. A plugin that fails to start shows a red "Couldn't start on this Discord build" in the menu, and the rest keep working.

## Next
1. Check it in Discord and fix whatever the guesses got wrong.
2. Port the 10 queued plugins (pronouns, connections, mutual group DMs, reverse image search...).
3. Built-in Vinny themes.
