# Code

> [!warning] DONT CUT CORNERS!!!
> CUTTING CORNERS LEAD TO MORE WORK LATER. Do the real fix, not the shortcut that "works for now".
>
> **Working solo:** when the owner says "work solo/alone", ask for full system control (full-screen computer use) right away, since they will be away and can't accept or decline prompts, then do the full testing yourself on screen.
> **Research:** use the internet: GitHub (gpui/Zed source, Vencord's plugins), docs, and any Phoenix reference source the owner gives you, before grinding alone in lldb. Don't stop to ask about in-scope steps.

All Rust. The repo is the root of `vinny-vencord/` (this vault is its `vinny/` folder). See `README.md`.

## How it's built
All native Rust for macOS on Apple Silicon. No WebAssembly, no Sunbird (D12–D14).
- `vinny` (launcher) makes a signed copy of Phoenix (`Vinny.app`) whose Info.plist inserts `libvinny_loader.dylib`. Since 2026-12-13 Vinny runs on vanilla stable Phoenix with no Sunbird (2.0.101652 since 2026-12-17). The launcher keeps the newest three Discord builds, so a port can be compared with the build before it; `VINNY_PHOENIX` starts a given copy.
- `libvinny_loader.dylib` runs before Discord's `main()`: finds Vinny's hook points in this Phoenix build, hooks them, and starts Vinny's core + plugins natively on a "vinny" thread.

## Layout
- `crates/hook` (`vinny-hook`): Mach-O reader (LC_FUNCTION_STARTS), locator (strings → functions via ADRP+ADD and `&str` pointers in data), arm64 inline hooks (`chain` goes in front of Sunbird's) + probe hooks (save x0-x8/q0-q7, call Vinny, continue), `safe_read`, hook-point table `points.rs`. Tool: `vinny-locate <binary> <string>… | --fn <offset>… | --survey`.
- `crates/loader`:
  - `lib.rs` (on-load, hook install, probe/inspect modes), `builds.rs` (per-build address tables, JSON in `builds/`), `check.rs` (native core check outside Discord), `scrub.rs` (log privacy, D15).
  - `native.rs`: native `Host`, effects, settings storage (`Work` messages), the vinny thread, `LIVE` plugins.
  - `gateway.rs` (events from `gateway.apply`), `typing.rs` (SilentTyping on `ops.typing`), `rpc.rs` (CustomRPC over `discord-ipc`, Streaming patch).
  - `account.rs`: your account id, read from READY's user on every connect (no plugin needed).
  - `ready.rs`: READY for plugins, cut down to a list of allowed fields (no token, session, e-mail, phone) before any plugin sees it ([[Research/Ready For Plugins]]).
  - `send_hook.rs`: your message just before Discord sends it; plugins can change or hold back its text ([[Research/Message Send]]). `edit_hook.rs`: the same for saving an edit ([[Research/Message Edit Save]]). `question.rs`: a plugin's question before a message goes (FakeNitro's "Hold on!"), drawn over the window root; its confirm button runs Discord's own submit or save again inside the pane's update ([[Research/FakeNitro Hold On]]). Research switch, never on a plain launch: `VINNY_RESEARCH_DENY=embed,attach`.
  - `emoji_facts.rs`: what Discord knows about the emoji in a text, your Nitro and permissions, for FakeNitro. `emoji_unlock.rs`: the hook on Discord's "may you use this emoji" (the only owner of that address; the facts ask its original), so FakeNitro's picker, autocomplete and `:name:` work as Vencord's, plus the poll picker's opener, so polls ask as polls and stay locked ([[Research/FakeNitro Picker]]). `server_names.rs`: the name of a server you lost, read before Discord forgets it, for RelationshipNotifier ([[Research/Server Names]]).
  - `link_transform.rs`: FakeNitro's "transform emojis": Discord's caching parser gets the rewritten text when a drawer parses it, the image embed check hides a transformed link's picture, and the reply quote's "only a link to its picture" check and parse follow suit ([[Research/FakeNitro Transform]]). `link_stickers.rs`: "transform stickers": a probe at the chat preparer adds the stickers of a message's sticker links, and links to GIF stickers, and of someone else's GIF sticker attachments, to Discord's cached message, and takes those GIFs out of its attachments.
  - FakeNitro's stickers: `sticker_unlock.rs` (Discord's "stickers everywhere" feature check and "can you send this sticker", so the picker offers every sticker), `sticker_send.rs` (the one dispatch every picked sticker goes through: one Discord wouldn't send waits above the box, and an animated one's GIF is started, only where you may attach files; and the picker's handler, which then does Discord's own Enter so it still goes at once, marked so a question about it takes the sticker off the box again if it isn't sent), `sticker_facts.rs` (the staged sticker's record and your permissions, for the plugin), `sticker_file.rs` (the GIF made on its own thread, and Discord's own "pasted image" add). The send hook asks the plugins about a staged sticker and can take it off, or send it as a GIF with the text in one message ([[Research/FakeNitro Stickers Send]], [[Research/FakeNitro Stickers Upload]]). Research switches, never on a plain launch: `VINNY_RESEARCH_STICKER_APNG=<id>` (a server PNG sticker counts as animated, its GIF made from sticker `<id>`'s picture) and `VINNY_RESEARCH_STICKER_GIF_HOLD=1` (hold the message with the GIF, Vencord before 2026-12-05).
  - `crates/vinny/src/plugins/sticker_gif.rs`: APNG → GIF, a byte-for-byte port of the gifenc Vencord uses ([[Research/FakeNitro Stickers Vencord]]).
  - MessageLogger's side: per signed-in account (its log, and `message_row.rs`'s looks by (account, message), drawn for the account on screen: `gateway::screen_account`), `message_row.rs` (deleted/edited look on the message row), `own_delete.rs` (keeps your own deletes), `forget.rs` (drops messages from Discord's cache on a Vinny thread), `menus.rs` (plugin items in the server, channel, DM, group DM and message menus; taking Discord's own items out), `edit_last.rs` (Up arrow and `s/old/new` pass over kept deletes), `deleted_media.rs` (deleted media gray, the 150 ms fade, file cards in colour), `inject.rs` (hands Discord a MESSAGE_UPDATE Vinny built; since 2026-12-20 also stands in for Discord's local apply `+0xad3f43c` so its own MESSAGE_UPDATEs, e.g. Remove Attachment's answer, get the plugins' rewrite), `window_refresh.rs` (gpui's `Window::refresh` after a look change, so cached child views such as the reaction bar redraw).
  - RelationshipNotifier's side: `own_removal.rs` (probes on Discord's remove-friend, leave-server and leave-group request builders; the matching gateway event gets `"vinny_yours": true`), and `server_names.rs`'s `VINNY_SERVER_NAMES` (each account's server names once after its READY).
  - BetterSessions' side: `auth_sessions.rs` (a probe on Phoenix's reader of the `/auth/sessions` reply; `VINNY_AUTH_SESSIONS` with each login's `id_hash` and device, for the account on screen).
  - Plugin data: `Effect::Remember` / `Ctx::remembered()` keep a plugin's JSON in `plugin-data/<Plugin>.json` beside the settings (`native.rs`). `Effect::Notify`'s `about` names the account a notification is about; the title gets " · {name}" when that account isn't on screen.
  - `hover_bar.rs`: the message hover toolbar: plugins' buttons (generic, like menu items) and none of Discord's on a message drawn deleted.
  - UI: `ui.rs` (Discord's gpui builders: div, text, icons, buttons, switches, text boxes incl. filling them, hover/group styles), `settings_menu.rs` (sidebar rows), `settings_page.rs` (pages and popups), `composer.rs` (message bar button), `theme.rs` / `colours.rs` (themes).
  - Pages' back ends: `updater.rs`, `backup.rs`, `patch_helper.rs`.
- `crates/launcher`: the `vinny` command, including `menu` (terminal settings in `settings.rs`; the egui `vinny ui` window was removed 2026-12-13). Other commands include start (`--rebuild`, `--probe`, `--inspect`, `--where`), `plugins`, `enable <name>`, `disable <name>`.
- `crates/vinny/src/core.rs`: `Runtime`, the `Plugin` trait (incl. `undo` when switched off, hover-toolbar buttons), `Ctx`, the `Host` trait. Host-independent and unit-tested.
- `crates/vinny/src/menu.rs`, `themes.rs`: the Vinny menu (pure view tree) and themes. Not shown anywhere yet: the settings pages still show placeholders.
- `crates/vinny/src/plugins/`: 58 registered plugins, including 57 Vencord ports (see [[Vencord Parity]]).
- `crates/xtask`: `test | install | icons`.
- `wit/sunbird.wit`: reference copy of Sunbird's plugin API (not used by the build).

## Hook points (Phoenix build on disk, 2026-12-12)
| point | found by | offset | used for |
|---|---|---|---|
| gateway.apply | "panic while applying event" + "dispatch didn't apply" | +0x79533dc | gateway events → plugins (x1 = Vec of events; name = words 3-4, JSON = words 7-8) |
| ops.typing | "crates/client/src/ops/typing.rs" + "typing failed" | +0x78d04bc (dev) | SilentTyping: the task ends without sending |
| composer button lookup | function using `composer-send-fg`, `bl` before `bics wzr` | found at start | message bar button |
| activity check | "secrets cannot match the party id" | found at start | Streaming allowed (D20) |

Offsets above are from the Development build; stable's come from the same string finders or from `builds.rs`.

## Tests
See [[Claude Handoff 2026-12-13]] for the latest test results and the macOS permission setup.

## Running it
`cargo xtask install`, then `~/Library/Application Support/Vinny/vinny`. Log: `~/Library/Application Support/Vinny/loader.log`. Settings: `storage.json` next to it.
11 of 58 plugins are available (`vinny plugins` lists them). NewGuildSettings needs Discord API support. `notifications.rs` and `notifications/mac.rs` show Notify and Toast in Discord using AppKit on the main queue. Run `cargo run -p vinny-loader --example notification_check` to test the controls in a separate window with a simulated restart.

Settings are changed in Discord (Plugins page popups) or with the `vinny` command. The loader polls for changes every two seconds and preserves unrelated plugins’ state.

## Hooks a plugin can use (core `Ctx`; natively so far: `subscribe`, typing requests, `activity` for Rich Presence)
decorate (with render context: time, names, place) · profile_section · hook_send (with clock, UTC offset, place) · intercept requests (typing, send message: drop, rename uploads, no reply ping, silent) · intercept_responses (profiles, message history: rewrite JSON) · rewrite gateway events (drop, replace, enqueue) · subscribe to gateway events · command (async API calls) · menu_action / message_action · double_tap · tweak (incl. numbered tweaks)
Effects (also queueable from sync callbacks via take_later / Rewrite.later): enqueue gateway event, copy, toast, insert into composer, open URL, notify, redraw, Discord API request, outside fetch (http permission). Shared name cache (Discord's local SQLite).
