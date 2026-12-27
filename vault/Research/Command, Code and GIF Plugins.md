# Command, Code and GIF Plugins

Four plugins that are ported but have no hooks, started 2026-12-27 for Discord stable 2.0.102170.

Goal: 68 of 70 plugins run, each as Vencord's, each on its own, Discord untouched when off.

| Part | Plugins | Who | Note | New files in `crates/loader/src` |
|---|---|---|---|---|
| A | FriendInvites, SpotifyShareCommands | solver agent, own worktree | [[Command Plugins]] | `commands.rs`, `friend_invites.rs`, `spotify_track.rs` |
| B | ShikiCodeblocks | solver agent, own worktree | [[Code Plugins - Shiki]] | `code_blocks.rs` (engine in `crates/vinny/src`) |
| C | GifProviderSwitcher | main session | [[GIF Plugins - Provider]] | `gif_provider.rs` |

Order: A, B and C side by side; the main session merges, runs every test and frozen-build check, installs, and tests on screen: each plugin alone, all with the owner's 17, and each switched off.

## What Vencord does (source read 2026-12-27)
- **FriendInvites:** `/create friend invite`, `/view friend invites`, `/revoke friend invites`. Answers are messages only you see.
- **SpotifyShareCommands:** `/track`, `/album`, `/artist` with an optional `message` before the link. Sent as a reply if one is pending. "You're not listening to any music." / "Failed to find the track on spotify."
- **ShikiCodeblocks:** code blocks with a language title and icon, line numbers, a VS Code theme's colours, Copy on hover. Options: `theme`, `customTheme`, `tryDiscordHighlighter`, `useDevIcon`, `bgOpacity`.
- **GifProviderSwitcher:** search, suggestions, trending and categories from Tenor (default) or Giphy; a provider select beside the picker's search box; "Search Tenor" as placeholder; share is registered with Tenor.

## Where Discord does it (strings, 2.0.102170)
- `ops/command_bar.rs`, `ops/command_input.rs`, `ops-interactions/src/command_literal_keys.rs`, `COMMAND_SHRUG_DESCRIPTION` (built-in commands).
- `crates/http/src/routes/invites.rs`, `/users/@me/invites`; `routes/spotify.rs`, `apps-model/src/spotify.rs`.
- `discord_common/rust/syntax_highlighting`; element ids `codeblock`, `code-copy-{}-{}`.
- `ops/gif_picker.rs`, `routes/gifs.rs`, `expression-picker-view/src/gif.rs`, `gif_categories.rs`, `chat-editor-view/src/gif_command.rs`, `SEARCH_KLIPY`.
