# Vinny

A client mod for **Discord Phoenix** (Discord's native Rust client), written **100% in Rust**. It gets into Phoenix with **its own launcher, loader and hook engine**; no Sunbird needed.

- **Vinny Settings** inside Discord's own settings: Vinny, Plugins, Themes, Updater, Backup & Restore and Patch Helper. Plugins can also be searched, switched and set up from the terminal.
- **70 plugins** (64 work so far, see [Plugin settings](#plugin-settings)), 69 of them ports of Vencord's: AccountAge, AlwaysExpandRoles, AnonymiseFileNames, BetterFolders, BetterSessions, BiggerStreamPreview, BlurNSFW, CallTimer, ClearURLs, ColorSighted, CopyEmojiMarkdown, CopyUserURLs, CustomRPC, Dearrow, DisableCallIdle, DontRoundMyTimestamps, FakeNitro, ForceOwnerCrown, FriendInvites, GameActivityToggle, GifPaste, GifProviderSwitcher, LoadingQuotes, MemberCount, MessageClickActions, MessageLatency, MessageLogger, MoreQuickReactions, MutualGroupDMs, NewGuildSettings, NoBlockedMessages, NoF1, NoOnboardingDelay, NoPendingCount, NoProfileThemes, NoReplyMention, NotificationVolume, NoTypingAnimation, PermissionsViewer, PinDMs, PlainFolderIcon, PlatformIndicators, QuickMention, ReadAllNotificationsButton, RelationshipNotifier, ReplaceGoogleSearch, ReverseImageSearch, ReviewDB, SendTimestamps, ServerInfo, ServerListIndicators, ShikiCodeblocks, ShowAllMessageButtons, ShowConnections, ShowHiddenChannels, ShowMeYourName, ShowTimeoutDuration, SilentMessageToggle, SilentTyping, SpotifyShareCommands, TextReplace, Translate, TypingIndicator, Unindent, UnsuppressEmbeds, UserMessagesPronouns, ValidUser, ViewIcons, ViewRaw, WhoReacted. Progress on all 168 of Vencord's plugins is tracked in `vault/Vencord Parity.md`.
- **Your branding**: `icons/` are the sources; `cargo xtask icons` removes the black background and writes `icons/out/` plus the small copies embedded in the plugin.

> Client mods break Discord's Terms of Service. Phoenix is staff-only and unreleased. Use at your own risk.

## Setup
Vinny builds with rustup's stable toolchain (macOS on Apple Silicon):
```sh
brew install rustup
rustup toolchain install stable                    # rust-toolchain.toml pins this
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"   # xtask also finds it on its own
```

## Develop
```sh
cargo xtask test      # core/plugin tests, hook engine tests, native core check
cargo xtask install   # the loader and the `vinny` launcher → ~/Library/Application Support/Vinny
```
Start Discord with Vinny using `"$HOME/Library/Application Support/Vinny/vinny"`.

### macOS permissions

Vinny uses its own app ID (`com.tommfr38.vinny`) so macOS can grant it access independently of Discord. To request microphone, camera and screen sharing permissions, quit Vinny and run

```sh
"$HOME/Library/Application Support/Vinny/vinny" --request-permissions
```

This requests consent without starting a recording. If you already declined a prompt, open **System Settings → Privacy & Security** and enable **Vinny** under the relevant category. macOS may require you to reopen Vinny after granting screen recording access.

## Plugin settings

Plugin settings are in Discord: User Settings → Vinny Settings → Plugins.

For the terminal menu, run `cargo run -p vinny-launcher -- menu` from the repo or use `vinny menu` after installing the updated launcher. Enter one command per line. Each command also works directly as `vinny <command>`.

```text
plugins privacy
settings RelationshipNotifier
enable RelationshipNotifier
set RelationshipNotifier friends off
reset RelationshipNotifier friends
quit
```

Search matches names, categories and descriptions. Use `settings NAME` to see keys, defaults and valid choices. For multiline values, pass a quoted argument to `vinny set` from the shell. The updated loader picks up saved changes within its normal two-second polling cycle.

**On** records your preference. **Available** means the plugin can start on the native host. 64 of the 70 are available: AccountAge, AlwaysExpandRoles, AnonymiseFileNames, BetterFolders, BetterSessions, BiggerStreamPreview, BlurNSFW, CallTimer, ClearURLs, ColorSighted, CopyEmojiMarkdown, CopyUserURLs, CustomRPC, Dearrow, DisableCallIdle, DontRoundMyTimestamps, FakeNitro, ForceOwnerCrown, GameActivityToggle, GifPaste, LoadingQuotes, MemberCount, MessageClickActions, MessageLatency, MessageLogger, MoreQuickReactions, MutualGroupDMs, NoBlockedMessages, NoF1, NoOnboardingDelay, NoPendingCount, NoProfileThemes, NoReplyMention, NoTypingAnimation, NotificationVolume, PermissionsViewer, PinDMs, PlainFolderIcon, PlatformIndicators, QuickMention, ReadAllNotificationsButton, RelationshipNotifier, ReplaceGoogleSearch, ReverseImageSearch, ReviewDB, SendTimestamps, ServerInfo, ServerListIndicators, ShowAllMessageButtons, ShowConnections, ShowHiddenChannels, ShowMeYourName, ShowTimeoutDuration, SilentMessageToggle, SilentTyping, TextReplace, Translate, TypingIndicator, Unindent, UnsuppressEmbeds, UserMessagesPronouns, ViewIcons, ViewRaw and WhoReacted. NewGuildSettings and ValidUser need Discord API access. The other 9 need additional hooks. You can configure them in advance. `vinny plugins` shows the current list.

LoadingQuotes shows only when Discord has a loading screen, which it skips when it can start from its cache. FixCodeblockGap isn't ported: this Discord has no such gap.

PinDMs puts DMs and group DMs in categories of your own above "Direct Messages": right click a DM, then Pin DMs. A category can be renamed, coloured, moved, collapsed and deleted from its header. Pins stay on this Mac, separate for each account.

ShowHiddenChannels lists the channels you can't view as "No Access". Discord no longer sends their names, so neither Vencord nor Vinny can show them, and a click opens a locked page, never messages. The page shows what Discord does send: the channel's type, category, creation date and, for a voice channel, who is connected.

Start command details: (`--rebuild` after a Discord update, `--probe` to count calls at Vinny's hook points). Logs: `~/Library/Application Support/Vinny/loader.log`.

Vinny is **not** a Sunbird plugin: it gets into Phoenix with its own loader and hooks (`crates/launcher`, `crates/loader`, `crates/hook`). Its features are being moved onto those hooks one at a time; see `vault/Roadmap.md`.

## Layout
- `wit/sunbird.wit`: Sunbird's plugin interface (`sunbird:plugin@0.1.0`), recovered by merging the WIT embedded in all 70 of Sunbird's published plugins
- `crates/vinny/src/core.rs`: plugin runtime behind a `Host` trait (tested natively)
- `crates/launcher/src/`: `main.rs` makes and starts the Vinny copy of Discord, `settings.rs` handles the terminal menu and settings commands
- `crates/loader/src/`: the part that runs inside Discord. `settings_menu.rs` and `settings_page.rs` draw Vinny Settings; most other files are one hook or feature each (see `vault/Code.md`)
- `crates/hook/src/`: finds Discord's functions and hooks them
- `crates/vinny/src/plugins/`: built-in plugins; register new ones in `mod.rs`
- `crates/vinny/src/menu.rs`, `themes.rs`: the Vinny menu and theme settings (pure, tested)
- `crates/xtask/` runs tests, installs the launcher and loader, and processes icons
- `crates/loader/src/check.rs` checks gateway delivery outside Discord
- `vault/`: design notes in Markdown (start at `Home.md`)

## Writing a plugin
```rust
use crate::core::{Config, Ctx, Decoration, Plugin, Slot};

pub struct Example;
impl Plugin for Example {
    fn name(&self) -> &'static str { "Example" }
    fn description(&self) -> &'static str { "..." }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.decorate(0, Slot::AuthorName, 0) // removed automatically on stop
    }
    fn render(&self, _tag: u16, user: u64, _now_ms: u64, _cfg: &Config) -> Option<Decoration> {
        Some(Decoration { text: format!("#{}", user % 100), color: None })
    }
}
```

Hooks a plugin can use through `Ctx`: `decorate`, `hook_send`, `intercept`, `command` (with async Discord requests via `Outcome::Request`; menu and message actions can do the same with `Effect::Request`), `menu_action`, `message_action`, `message_clicks`, `subscribe` (gateway events), `tweak`. Settings come from `options()` and show up in the Vinny menu automatically. Everything a plugin registers is released when it's turned off.

## Cannot add

- Unlocked streaming quality to FakeNitro
