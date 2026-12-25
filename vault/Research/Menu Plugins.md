# Menu Plugins

Port of six Vencord plugins that live in right-click menus, started 2026-12-25. Discord stable 2.0.101989. **Status: done on 2026-12-25. All six are installed and were seen on screen, each alone and all together with the owner's 18 plugins. They are off for the owner.**

Goal: each matches Vencord 1:1, works with every other plugin off, switches on and off at once, leaves Discord as it was when off, and is seen on screen.

## Plan
| Stream | Plugins | Note and files (owned by the stream) |
|---|---|---|
| Main session | CopyUserURLs, ReplaceGoogleSearch, the shared menu parts | `menus.rs`, `core.rs`, `native.rs`, `lib.rs`, `copy_user_urls.rs`, `replace_google_search.rs` |
| Icons | ViewIcons | [[Menu Plugins - Icons]]; `image_viewer.rs`, `view_icons.rs` (loader and plugin) |
| Pictures and emoji | ReverseImageSearch, CopyEmojiMarkdown | [[Menu Plugins - Pictures and Emoji]]; `picture_menu.rs`, `emoji_menu.rs`, `reverse_image_search.rs`, `copy_emoji_markdown.rs` |
| Raw | ViewRaw | [[Menu Plugins - Raw]]; `raw_dialog.rs`, `raw_data.rs`, `view_raw.rs` |

Each agent works in its own copy of the repo and hands back its own files plus the lines it needs in the shared ones. The main session merges, builds, installs and tests on screen. A fresh agent reviews the result. Agents never launch Discord, use the screen or commit.

Order: research and shared menu parts at the same time; then the plugins; then review, all tests, and the screen.

## Shared menu parts (`menus.rs`)
- `Line`: a separator, an item (id, label, icon, colour, click) or a submenu of lines. Clicks run on Discord's UI thread with gpui's window and app.
- `Place`: where Vencord puts it: at the end, before the last group (`splice(-1, 0, …)`), at the end of the group that has an item with a given id, or in place of that item.
- `menus::add(out, place, lines)` puts them in the `Vec<MenuItem>` a builder returned.
- A module gives its lines for a menu through one function, asked when the menu opens, and only while its plugin is on.

## Main session's part: seen on screen
- `menus.rs`: `Line`, `Rich`, `Place`, `add`. `menu_plugins.rs`: which plugins' lines go in which menu, and the settings.
- An item pushed at the end (`Place::End`) is a child of its own, as in Vencord. "Before the last" therefore means before that item, when there is one. Two pushed items (Copy User URL, View Reviews) share one separator.
- "Search with Google" has the id `search-google`. `Place::InsteadOf` drops Discord's item with Discord's own drop, and adds nothing if that function isn't known.
- CopyUserURLs copies `<https://discord.com/users/ID>`, in angle brackets and without a toast, as Vencord does.
- ReplaceGoogleSearch: the engines in the submenu have no favicons. Vencord loads them from the web.
- Discord's icons by number: 0x50 bytes a piece, `Clock` (0x88) at 0x1a43a870.

## Found on screen, not by tests
- ViewIcons and ViewRaw each made Discord quit at first: a click message of a type Discord's handler didn't know, and a macOS method that doesn't exist. Both passed every test before. `macos_has_the_methods_called_on_it` now checks the method names `overlay.rs` calls.
- The media viewer ignores menu items of the usual kind, so its submenu uses `Line::Viewless`.
- `pbcopy` garbled everything outside ASCII, for every plugin that copies text. It now gets `LC_CTYPE=UTF-8`.

## Not seen on screen
- The large icon at the start of a DM, the reaction picker's menu, a custom emoji that doesn't move, embeds and videos, another person's large profile banner, menus with Developer Mode off, the search menu's "All" with seven tabs.
- What else differs from Vencord is in the three stream notes.

## Before testing
- Never run the loader's whole `--ignored` set: `drive::tests::live_upload_to_a_real_drive` uses the real Google Drive connected to Vinny. Add `--skip live_upload`. On 2026-12-25 it was started four times by mistake: once by the main session (passed; it passes too when it skips) and three times by agents (hung, stopped).
- Riskiest part after a Discord update: `icon_clicks.rs` (ViewIcons) hooks every click and every avatar Discord draws. If Discord misbehaves, leave out `icon_clicks::install` first; ViewIcons' menu items work without it.
